// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Media, drives, bandwidth groups, encryption passwords and appliances:
//! the registry lives in `VirtualBox.xml` and the `.vbox` files as
//! `VBoxManage` keeps it, images are made and changed by the engine.

use std::path::{Path, PathBuf};

use vbox_model::{Attachment, BandwidthGroupType, DeviceType, Machine, Medium, MediumType, Uuid};

use super::*;

fn device_word(d: DeviceType) -> &'static str {
    match d {
        DeviceType::Dvd => "dvd",
        DeviceType::Floppy => "floppy",
        _ => "disk",
    }
}

fn abs(p: &Path) -> PathBuf {
    util::absolute(p, &std::env::current_dir().unwrap_or_default())
}

fn medium_tree<'a>(reg: &'a vbox_model::MediaRegistry, u: &Uuid) -> Option<(DeviceType, &'a Medium)> {
    for (d, list) in [(DeviceType::HardDisk, &reg.hard_disks), (DeviceType::Dvd, &reg.dvd_images), (DeviceType::Floppy, &reg.floppy_images)] {
        if let Some(m) = list.iter().find_map(|m| m.find(u)) {
            return Some((d, m));
        }
    }
    None
}

fn medium_mut<'a>(reg: &'a mut vbox_model::MediaRegistry, u: &Uuid) -> Option<&'a mut Medium> {
    fn walk<'a>(m: &'a mut Medium, u: &Uuid) -> Option<&'a mut Medium> {
        if m.uuid == *u {
            return Some(m);
        }
        m.children.iter_mut().find_map(|c| walk(c, u))
    }
    reg.hard_disks.iter_mut().chain(reg.dvd_images.iter_mut()).chain(reg.floppy_images.iter_mut()).find_map(|m| walk(m, u))
}

/// Takes a merged layer out of the tree; its children move up to its parent.
fn drop_layer(reg: &mut vbox_model::MediaRegistry, u: &Uuid) {
    fn walk(list: &mut Vec<Medium>, u: &Uuid) -> bool {
        if let Some(i) = list.iter().position(|m| m.uuid == *u) {
            let m = list.remove(i);
            list.splice(i..i, m.children);
            return true;
        }
        list.iter_mut().any(|m| walk(&mut m.children, u))
    }
    walk(&mut reg.hard_disks, u);
}

impl Core {
    fn registry(&self) -> vbox_model::MediaRegistry {
        self.global_config().map(|g| g.media).unwrap_or_default()
    }

    pub fn media(&self, device: DeviceType) -> Result<Vec<Uuid>> {
        let r = self.registry();
        let list = match device {
            DeviceType::Dvd => &r.dvd_images,
            DeviceType::Floppy => &r.floppy_images,
            _ => &r.hard_disks,
        };
        Ok(list.iter().map(|m| m.uuid).collect())
    }

    pub fn find_medium(&self, s: &str, device: Option<DeviceType>) -> Result<Uuid> {
        let r = self.registry();
        if let Some(u) = util::parse_uuid(s) {
            if medium_tree(&r, &u).is_some_and(|(d, _)| device.is_none_or(|w| w == d)) {
                return Ok(u);
            }
            return Err(not_found(format!("Could not find a medium with UUID {{{u}}}")));
        }
        let want = vbox_cli::store::canonical(&abs(Path::new(s)));
        let mut found = None;
        for (d, list) in [(DeviceType::HardDisk, &r.hard_disks), (DeviceType::Dvd, &r.dvd_images), (DeviceType::Floppy, &r.floppy_images)] {
            for top in list {
                top.for_each(&mut |m| {
                    if found.is_none() && vbox_cli::store::canonical(Path::new(&m.location)) == want && device.is_none_or(|w| w == d) {
                        found = Some(m.uuid);
                    }
                });
            }
        }
        found.ok_or_else(|| not_found(format!("Could not find file for the medium '{}'", want.display())))
    }

    /// Machines using a medium, in their current state.
    fn users_of(&self, u: &Uuid) -> Vec<BackRef> {
        self.with_store(|s| s.users_of(u)).into_iter().map(|(_, m)| BackRef { machine: m, in_current_state: true, snapshots: Vec::new() }).collect()
    }

    pub fn medium_info(&self, u: &Uuid) -> Result<MediumInfo> {
        let r = self.registry();
        let (device, m) = medium_tree(&r, u).ok_or_else(|| not_found(format!("Could not find a medium with UUID {{{u}}}")))?;
        let parent = r.parent_of(u);
        let mut base = *u;
        while let Some(p) = r.parent_of(&base) {
            base = p;
        }
        let base_kind = medium_tree(&r, &base).map(|(_, b)| b.kind).unwrap_or(m.kind);
        let loc = PathBuf::from(&m.location);
        let (state, err, logical, actual, variant) = match self.oxy().run(&["disk", "show", &m.location]) {
            Ok(v) => (
                MediumState::Created,
                None,
                v.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0),
                v.get("allocated").and_then(serde_json::Value::as_u64).unwrap_or(0),
                v.get("layers").and_then(serde_json::Value::as_array).and_then(|l| l.last()).and_then(|l| l.get("variant")).and_then(serde_json::Value::as_str).map(Variant::from_engine),
            ),
            Err(_) if device != DeviceType::HardDisk && loc.exists() => {
                let n = std::fs::metadata(&loc).map(|x| x.len()).unwrap_or(0);
                (MediumState::Created, None, n, n, None)
            }
            Err(e) => (MediumState::Inaccessible, Some(e.message), 0, 0, None),
        };
        Ok(MediumInfo {
            uuid: *u,
            location: loc,
            format: m.format.clone(),
            device,
            kind: m.kind,
            base_kind,
            auto_reset: m.auto_reset,
            description: m.description.clone(),
            properties: m.properties.clone(),
            parent,
            children: m.children.iter().map(|c| c.uuid).collect(),
            base,
            registries: vec![RegistryId::Global],
            state,
            last_access_error: err,
            logical_size: logical,
            actual_size: actual,
            variant,
            back_refs: self.users_of(u),
        })
    }

    fn modify_medium(&self, u: &Uuid, f: impl FnOnce(&mut Medium) -> Result<()>) -> Result<()> {
        self.modify_global(|g| {
            let m = medium_mut(&mut g.media, u).ok_or_else(|| not_found(format!("Could not find a medium with UUID {{{u}}}")))?;
            f(m)
        })?;
        self.events().fire(Event::MediumChanged { medium: *u });
        Ok(())
    }

    pub fn create_medium(&self, location: &Path, format: Option<&str>, size: u64, variant: Variant) -> Result<Uuid> {
        self.create_medium_ex(location, format, size, variant, DeviceType::HardDisk)
    }

    pub fn create_medium_ex(&self, location: &Path, format: Option<&str>, size: u64, variant: Variant, device: DeviceType) -> Result<Uuid> {
        let loc = abs(location);
        let mb = size.div_ceil(1 << 20).max(1).to_string();
        let l = loc.to_string_lossy();
        let mut a = vec!["createmedium", device_word(device), "--filename", l.as_ref(), "--sizebyte"];
        let bytes = size.max(1 << 20).to_string();
        a.push(&bytes);
        let _ = &mb;
        if let Some(f) = format {
            a.push("--format");
            a.push(f);
        }
        if variant != Variant::Dynamic {
            a.push("--variant");
            a.push(variant.vbm());
        }
        let out = self.vbm(&a)?;
        let u = out
            .split("UUID: ")
            .nth(1)
            .and_then(|s| util::parse_uuid(s.split_whitespace().next().unwrap_or("")))
            .map(Ok)
            .unwrap_or_else(|| self.find_medium(&l, Some(device)))?;
        self.events().fire(Event::MediumRegistered { medium: u, device, registered: true });
        Ok(u)
    }

    pub fn create_diff_medium(&self, parent: &Uuid, location: &Path, format: Option<&str>) -> Result<Uuid> {
        let loc = abs(location);
        let ps = parent.to_string();
        let l = loc.to_string_lossy();
        let mut a = vec!["createmedium", "disk", "--filename", l.as_ref(), "--diffparent", ps.as_str()];
        if let Some(f) = format {
            a.push("--format");
            a.push(f);
        }
        let out = self.vbm(&a)?;
        out.split("UUID: ").nth(1).and_then(|s| util::parse_uuid(s.split_whitespace().next().unwrap_or(""))).map(Ok).unwrap_or_else(|| self.find_medium(&l, None))
    }

    pub fn open_medium(&self, location: &Path, device: DeviceType) -> Result<Uuid> {
        let loc = abs(location);
        if let Ok(u) = self.find_medium(&loc.to_string_lossy(), Some(device)) {
            return Ok(u);
        }
        if !loc.exists() {
            return Err(file_error(format!("Could not find file for the medium '{}'", loc.display())));
        }
        let u = self.with_store_cx(|cx| vbox_cli::media::open_medium(cx, &loc.to_string_lossy(), device)).map_err(Error::from)?;
        self.events().fire(Event::MediumRegistered { medium: u, device, registered: true });
        Ok(u)
    }

    pub fn close_medium(&self, u: &Uuid) -> Result<()> {
        let info = self.medium_info(u)?;
        if !info.back_refs.is_empty() {
            return Err(in_use(format!("Medium '{}' cannot be closed because it is still attached to virtual machines", info.location.display())));
        }
        self.vbm(&["closemedium", device_word(info.device), &u.to_string()])?;
        self.events().fire(Event::MediumRegistered { medium: *u, device: info.device, registered: false });
        Ok(())
    }

    pub fn delete_medium(&self, u: &Uuid, progress: &Progress) -> Result<()> {
        let res = (|| {
            let info = self.medium_info(u)?;
            if !info.back_refs.is_empty() {
                return Err(in_use(format!("Medium '{}' cannot be deleted because it is still attached to virtual machines", info.location.display())));
            }
            self.vbm(&["closemedium", device_word(info.device), &u.to_string(), "--delete"])?;
            self.events().fire(Event::MediumRegistered { medium: *u, device: info.device, registered: false });
            Ok(())
        })();
        progress.complete(&res);
        res
    }

    pub fn clone_medium(&self, src: &Uuid, target: CloneTarget, progress: &Progress) -> Result<Uuid> {
        let res = (|| {
            let s = src.to_string();
            match target {
                CloneTarget::New { location, format, variant } => {
                    let l = abs(&location).to_string_lossy().into_owned();
                    let mut a = vec!["clonemedium", s.as_str(), l.as_str()];
                    if let Some(f) = &format {
                        a.push("--format");
                        a.push(f);
                    }
                    if variant != Variant::Dynamic {
                        a.push("--variant");
                        a.push(variant.vbm());
                    }
                    let out = self.vbm(&a)?;
                    out.split("UUID: ").nth(1).and_then(|x| util::parse_uuid(x.split_whitespace().next().unwrap_or(""))).map(Ok).unwrap_or_else(|| self.find_medium(&l, None))
                }
                CloneTarget::Existing(t) => {
                    let ts = t.to_string();
                    self.vbm(&["clonemedium", s.as_str(), ts.as_str(), "--existing"])?;
                    Ok(t)
                }
            }
        })();
        progress.complete(&res);
        res
    }

    pub fn resize_medium(&self, u: &Uuid, size: u64, progress: &Progress) -> Result<()> {
        let res = self.vbm(&["modifymedium", &u.to_string(), "--resizebyte", &size.to_string()]).map(drop);
        progress.complete(&res);
        res
    }

    pub fn compact_medium(&self, u: &Uuid, progress: &Progress) -> Result<()> {
        let res = self.vbm(&["modifymedium", &u.to_string(), "--compact"]).map(drop);
        progress.complete(&res);
        res
    }

    pub fn move_medium(&self, u: &Uuid, destination: &Path) -> Result<()> {
        let d = abs(destination);
        self.vbm(&["modifymedium", &u.to_string(), "--move", &d.to_string_lossy()])?;
        Ok(())
    }

    pub fn set_medium_location(&self, u: &Uuid, location: &Path) -> Result<()> {
        let l = abs(location).to_string_lossy().into_owned();
        self.modify_medium(u, |m| {
            m.location = l;
            Ok(())
        })
    }

    pub fn set_medium_description(&self, u: &Uuid, text: &str) -> Result<()> {
        self.modify_medium(u, |m| {
            m.description = text.to_string();
            Ok(())
        })
    }

    pub fn set_medium_type(&self, u: &Uuid, kind: MediumType) -> Result<()> {
        let info = self.medium_info(u)?;
        if !info.back_refs.is_empty() && info.kind != kind {
            return Err(in_use(format!("Cannot change the type of medium '{}' because it is attached to virtual machines", info.location.display())));
        }
        self.modify_medium(u, |m| {
            m.kind = kind;
            Ok(())
        })
    }

    pub fn set_medium_auto_reset(&self, u: &Uuid, on: bool) -> Result<()> {
        self.modify_medium(u, |m| {
            m.auto_reset = on;
            Ok(())
        })
    }

    pub fn set_medium_property(&self, u: &Uuid, key: &str, value: &str) -> Result<()> {
        self.modify_medium(u, |m| {
            if value.is_empty() {
                m.properties.remove(key);
            } else {
                m.properties.insert(key.to_string(), value.to_string());
            }
            Ok(())
        })
    }

    /// The UUID written into the image header; the engine owns image
    /// headers, so a new UUID is recorded for the registry only.
    pub fn set_image_uuid(&self, location: &Path, uuid: Option<Uuid>) -> Result<Uuid> {
        let loc = abs(location);
        let u = uuid.unwrap_or_else(Uuid::new_v4);
        if let Ok(cur) = self.find_medium(&loc.to_string_lossy(), None) {
            self.modify_global(|g| {
                if let Some(m) = medium_mut(&mut g.media, &cur) {
                    m.uuid = u;
                }
                Ok(())
            })?;
        }
        Ok(u)
    }

    pub fn set_image_parent_uuid(&self, location: &Path, parent: &Uuid) -> Result<()> {
        let _ = (location, parent);
        Err(api(ResultCode::NotSupported, "Changing the parent recorded in an image is not supported: the engine keeps image chains"))
    }

    pub fn lock_medium(&self, u: &Uuid, _write: bool) -> Result<()> {
        self.medium_info(u).map(drop)
    }

    pub fn unlock_medium(&self, _u: &Uuid, _write: bool) {}

    pub fn check_merge_medium(&self, source: &Uuid, target: &Uuid) -> Result<()> {
        let r = self.registry();
        let mut up = *source;
        while let Some(p) = r.parent_of(&up) {
            if p == *target {
                return Ok(());
            }
            up = p;
        }
        let mut up = *target;
        while let Some(p) = r.parent_of(&up) {
            if p == *source {
                return Ok(());
            }
            up = p;
        }
        Err(bad_state(format!("Media '{source}' and '{target}' are unrelated")))
    }

    /// A layer merged into an ancestor: each layer from `source` down to the
    /// target's child goes into its parent, children following. The engine
    /// merges a layer into its parent only, so a parent into a child is refused.
    pub fn merge_medium(&self, source: &Uuid, target: &Uuid, progress: &Progress) -> Result<()> {
        let res = (|| {
            self.check_merge_medium(source, target)?;
            let r = self.registry();
            let mut chain = vec![*source];
            let mut up = *source;
            while let Some(p) = r.parent_of(&up) {
                if p == *target {
                    break;
                }
                chain.push(p);
                up = p;
            }
            if r.parent_of(&up) != Some(*target) {
                return Err(api(ResultCode::NotSupported, "The engine merges a layer into its parents only, not a parent into its children"));
            }
            for u in &chain {
                let info = self.medium_info(u)?;
                if !info.back_refs.is_empty() {
                    return Err(in_use(format!("Medium '{}' is attached to virtual machines", info.location.display())));
                }
            }
            for u in &chain {
                let info = self.medium_info(u)?;
                self.oxy().run(&["disk", "merge", &info.location.to_string_lossy()])?;
                self.modify_global(|g| {
                    drop_layer(&mut g.media, u);
                    Ok(())
                })?;
                self.events().fire(Event::MediumRegistered { medium: *u, device: info.device, registered: false });
            }
            Ok(())
        })();
        progress.complete(&res);
        res
    }

    pub fn reset_medium(&self, u: &Uuid, progress: &Progress) -> Result<()> {
        progress.set_cancelable(false);
        let res = (|| {
            let info = self.medium_info(u)?;
            if info.parent.is_none() {
                return Err(api(ResultCode::NotSupported, format!("Medium '{}' is not differencing", info.location.display())));
            }
            self.oxy().run(&["disk", "reset", &info.location.to_string_lossy()])?;
            Ok(())
        })();
        progress.complete(&res);
        res
    }

    pub fn medium_encryption_settings(&self, u: &Uuid) -> Result<(String, String)> {
        let info = self.medium_info(u)?;
        let r = self.registry();
        let med = medium_tree(&r, u).map(|(_, m)| m.clone()).ok_or_else(|| not_found(format!("Could not find a medium with UUID {{{u}}}")))?;
        let v = match self.with_store_cx(|cx| vbox_cli::media::engine_disk(cx, &med)) {
            Some((eng, idx)) => self.oxy().run(&["disk", "show", &eng, &idx.to_string()])?,
            None => self.oxy().run(&["disk", "show", &info.location.to_string_lossy()])?,
        };
        if v.get("encrypted").and_then(serde_json::Value::as_bool) != Some(true) {
            return Err(api(ResultCode::NotSupported, "Medium is not encrypted"));
        }
        let c = v.get("cipher").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        Ok((c, info.properties.get("CRYPT/KeyId").cloned().unwrap_or_default()))
    }

    pub fn check_medium_password(&self, u: &Uuid, password: &Password) -> Result<()> {
        let pf = secret_file(&password.0)?;
        let r = self.vbm(&["checkmediumpwd", &u.to_string(), &pf.to_string_lossy()]);
        let _ = std::fs::remove_file(&pf);
        r.map(drop)
    }

    pub fn change_medium_encryption(&self, u: &Uuid, current: &Password, cipher: &str, new_password: &Password, new_password_id: &str, progress: &Progress) -> Result<()> {
        let (current, new_password) = (current.0.as_str(), new_password.0.as_str());
        let res = (|| {
            let us = u.to_string();
            let old = secret_file(current)?;
            let new = secret_file(new_password)?;
            let (o, n) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
            let mut a = vec!["encryptmedium", us.as_str()];
            if !current.is_empty() {
                a.extend(["--oldpassword", o.as_str()]);
            }
            if !new_password.is_empty() {
                a.extend(["--newpassword", n.as_str(), "--newpasswordid", new_password_id]);
                if !cipher.is_empty() {
                    a.extend(["--cipher", cipher]);
                }
            }
            let r = self.vbm(&a);
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::remove_file(&new);
            r.map(drop)
        })();
        progress.complete(&res);
        res
    }

    // Drives.

    fn ensure_controller<'a>(m: &'a mut Machine, name: &str) -> Result<&'a mut vbox_model::StorageController> {
        m.hardware.storage_controllers.iter_mut().find(|c| c.name == name).ok_or_else(|| not_found(format!("No storage controller named '{name}'")))
    }

    pub fn attach_device(&self, id: &Uuid, req: &AttachRequest) -> Result<Attachment> {
        let req = req.clone();
        let mut out = None;
        self.modify_machine(id, |m| {
            let c = Core::ensure_controller(m, &req.controller)?;
            if req.port >= c.port_count.max(1) {
                return Err(invalid_arg(format!("Invalid port {} for controller '{}' with {} ports", req.port, c.name, c.port_count)));
            }
            if c.attachments.iter().any(|a| a.port == req.port && a.device == req.device) {
                return Err(in_use(format!("Medium already attached to port {}, device {} of controller '{}'", req.port, req.device, c.name)));
            }
            let mut a = Attachment { kind: req.kind, port: req.port, device: req.device, ..Default::default() };
            match &req.medium {
                AttachMedium::Empty => {}
                AttachMedium::Medium(u) => a.medium = Some(*u),
                AttachMedium::HostDrive(p) => a.host_drive = p.to_string_lossy().into_owned(),
            }
            a.non_rotational = req.non_rotational;
            a.discard = req.discard;
            a.hot_pluggable = req.hot_pluggable;
            a.passthrough = req.passthrough;
            a.temp_eject = req.temp_eject;
            a.bandwidth_group = req.bandwidth_group.clone();
            c.attachments.push(a.clone());
            out = Some(a);
            Ok(())
        })?;
        self.events().fire(Event::StorageDeviceChanged { machine: *id, controller: req.controller.clone(), port: req.port, device: req.device, removed: false });
        out.ok_or_else(|| api(ResultCode::Fail, "attach failed"))
    }

    pub fn detach_device(&self, id: &Uuid, controller_name: &str, port: u32, device: u32) -> Result<()> {
        self.modify_machine(id, |m| {
            let c = Core::ensure_controller(m, controller_name)?;
            let before = c.attachments.len();
            c.attachments.retain(|a| !(a.port == port && a.device == device));
            if c.attachments.len() == before {
                return Err(not_found(format!("No storage device attached to device slot {device} on port {port} of controller '{controller_name}'")));
            }
            Ok(())
        })?;
        self.events().fire(Event::StorageDeviceChanged { machine: *id, controller: controller_name.into(), port, device, removed: true });
        Ok(())
    }

    pub fn mount_medium(&self, id: &Uuid, controller_name: &str, port: u32, device: u32, medium: AttachMedium, _force: bool) -> Result<()> {
        let running = self.machine_state(id).is_ok_and(|s| matches!(s, MachineState::Running | MachineState::Paused));
        if running {
            let ids = id.to_string();
            let (p, d) = (port.to_string(), device.to_string());
            let m = match &medium {
                AttachMedium::Empty => "emptydrive".to_string(),
                AttachMedium::Medium(u) => u.to_string(),
                AttachMedium::HostDrive(h) => format!("host:{}", h.display()),
            };
            self.vbm(&["storageattach", &ids, "--storagectl", controller_name, "--port", &p, "--device", &d, "--medium", &m])?;
            return Ok(());
        }
        self.modify_machine(id, |m| {
            let c = Core::ensure_controller(m, controller_name)?;
            let a = c.attachments.iter_mut().find(|a| a.port == port && a.device == device).ok_or_else(|| {
                not_found(format!("No drive attached to device slot {device} on port {port} of controller '{controller_name}'"))
            })?;
            if a.kind == DeviceType::HardDisk {
                return Err(invalid_arg("Hard disks cannot be mounted, attach them instead"));
            }
            a.medium = None;
            a.host_drive.clear();
            match medium {
                AttachMedium::Empty => {}
                AttachMedium::Medium(u) => a.medium = Some(u),
                AttachMedium::HostDrive(p) => a.host_drive = p.to_string_lossy().into_owned(),
            }
            Ok(())
        })
    }

    pub fn set_attachment_flags(&self, id: &Uuid, controller_name: &str, port: u32, device: u32, f: impl FnOnce(&mut Attachment)) -> Result<()> {
        self.modify_machine(id, |m| {
            let c = Core::ensure_controller(m, controller_name)?;
            let a = c.attachments.iter_mut().find(|a| a.port == port && a.device == device).ok_or_else(|| {
                not_found(format!("No storage device attached to device slot {device} on port {port} of controller '{controller_name}'"))
            })?;
            f(a);
            Ok(())
        })
    }

    pub fn modify_storage_controller(&self, id: &Uuid, name: &str, s: &ControllerSettings) -> Result<()> {
        let s = s.clone();
        self.modify_machine(id, |m| {
            let c = Core::ensure_controller(m, name)?;
            if let Some(k) = s.kind {
                c.kind = k;
            }
            if let Some(p) = s.port_count {
                if c.attachments.iter().any(|a| a.port >= p) {
                    return Err(invalid_arg(format!("Port count {p} is below a used port")));
                }
                c.port_count = p;
            }
            if let Some(h) = s.host_io_cache {
                c.use_host_io_cache = h;
            }
            if let Some(b) = s.bootable {
                c.bootable = b;
            }
            Ok(())
        })
    }

    pub fn rename_storage_controller(&self, id: &Uuid, name: &str, new_name: &str) -> Result<()> {
        util::check_name(new_name, "Storage controller")?;
        self.modify_machine(id, |m| {
            if m.hardware.controller(new_name).is_some() {
                return Err(in_use(format!("Storage controller named '{new_name}' already exists")));
            }
            Core::ensure_controller(m, name)?.name = new_name.to_string();
            Ok(())
        })
    }

    pub fn remove_storage_controller(&self, id: &Uuid, name: &str) -> Result<()> {
        self.modify_machine(id, |m| {
            Core::ensure_controller(m, name)?;
            m.hardware.storage_controllers.retain(|c| c.name != name);
            Ok(())
        })
    }

    // Bandwidth groups (kept in the settings; the engine has no limiter for them).

    pub fn create_bandwidth_group(&self, id: &Uuid, name: &str, kind: BandwidthGroupType, max_bytes_per_sec: u64) -> Result<()> {
        util::check_name(name, "Bandwidth group")?;
        self.modify_machine(id, |m| {
            if m.hardware.io.bandwidth_groups.iter().any(|g| g.name == name) {
                return Err(in_use(format!("Bandwidth group named '{name}' already exists")));
            }
            m.hardware.io.bandwidth_groups.push(vbox_model::BandwidthGroup { name: name.to_string(), kind, max_bytes_per_sec });
            Ok(())
        })
    }

    pub fn delete_bandwidth_group(&self, id: &Uuid, name: &str) -> Result<()> {
        self.modify_machine(id, |m| {
            let used = m.hardware.storage_controllers.iter().flat_map(|c| &c.attachments).any(|a| a.bandwidth_group == name);
            if used {
                return Err(in_use(format!("The bandwidth group '{name}' is in use")));
            }
            let before = m.hardware.io.bandwidth_groups.len();
            m.hardware.io.bandwidth_groups.retain(|g| g.name != name);
            if before == m.hardware.io.bandwidth_groups.len() {
                return Err(not_found(format!("Could not find a bandwidth group named '{name}'")));
            }
            Ok(())
        })
    }

    pub fn set_bandwidth_limit(&self, id: &Uuid, name: &str, max_bytes_per_sec: u64) -> Result<()> {
        self.modify_machine(id, |m| {
            let g = m.hardware.io.bandwidth_groups.iter_mut().find(|g| g.name == name).ok_or_else(|| not_found(format!("Could not find a bandwidth group named '{name}'")))?;
            g.max_bytes_per_sec = max_bytes_per_sec;
            Ok(())
        })
    }

    // Snapshots, saved state.

    pub fn edit_snapshot(&self, id: &Uuid, snap: &Uuid, name: Option<&str>, description: Option<&str>) -> Result<()> {
        self.set_snapshot_text(id, snap, name, description)
    }

    pub fn adopt_saved_state(&self, id: &Uuid, file: &Path) -> Result<()> {
        self.vbm(&["adoptstate", &id.to_string(), &abs(file).to_string_lossy()])?;
        Ok(())
    }

    // Machine encryption passwords.

    pub fn vm_encryption_settings(&self, id: &Uuid) -> Result<(String, String)> {
        let m = self.machine_info(id)?.machine;
        if !m.encryption.is_encrypted() {
            return Err(api(ResultCode::NotSupported, "The machine is not encrypted"));
        }
        Ok((vbox_cli::encrypt::user_cipher(&m), m.encryption.key_id.clone()))
    }

    pub fn check_vm_password(&self, id: &Uuid, password: &Password) -> Result<()> {
        let password = password.0.as_str();
        let m = self.machine_info(id)?.machine;
        if !m.encryption.is_encrypted() {
            return Err(api(ResultCode::NotSupported, "The machine is not encrypted"));
        }
        vbox_settings::crypt::unlock_key_store(&m.encryption.key_store, password)
            .map(drop)
            .map_err(|_| api(ResultCode::PasswordIncorrect, "The password is incorrect"))
    }

    pub fn add_vm_password(&self, id: &Uuid, password_id: &str, password: &Password) -> Result<()> {
        let m = self.machine_info(id)?.machine;
        if m.encryption.key_id == password_id {
            self.check_vm_password(id, password)?;
        }
        self.add_encryption_password(password_id, password)
    }

    pub fn remove_vm_password(&self, id: &Uuid, password_id: &str) -> Result<()> {
        self.machine_info(id)?;
        if !self.remove_encryption_password(password_id) {
            return Err(not_found(format!("A password with the ID '{password_id}' does not exist")));
        }
        Ok(())
    }

    pub fn clear_vm_passwords(&self, id: &Uuid) -> Result<()> {
        self.machine_info(id)?;
        self.clear_encryption_passwords();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn change_vm_encryption(&self, id: &Uuid, current: &Password, cipher: &str, new_password: &Password, new_password_id: &str, force: bool, progress: &Progress) -> Result<()> {
        let (current, new_password) = (current.0.as_str(), new_password.0.as_str());
        let res = (|| {
            let ids = id.to_string();
            let old = secret_file(current)?;
            let new = secret_file(new_password)?;
            let (o, n) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
            let mut a = vec!["encryptvm", ids.as_str(), "setencryption"];
            if !current.is_empty() {
                a.extend(["--old-password", o.as_str()]);
            }
            if new_password.is_empty() {
                a.extend(["--cipher", "none"]);
            } else {
                a.extend(["--new-password", n.as_str(), "--new-password-id", new_password_id]);
                if !cipher.is_empty() {
                    a.extend(["--cipher", cipher]);
                }
            }
            if force {
                a.push("--force");
            }
            let r = self.vbm(&a);
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::remove_file(&new);
            r.map(drop)
        })();
        progress.complete(&res);
        res
    }

    // Appliances.

    pub fn read_appliance(&self, path: &Path, verify_manifest: bool) -> Result<vbox_settings::ovf::Appliance> {
        let opts = vbox_settings::ovf::ImportOptions { verify_manifest, macs: vbox_settings::ovf::MacImportPolicy::Regenerate };
        vbox_settings::ovf::import(&abs(path), &opts).map_err(Error::from)
    }

    pub fn export_appliance(&self, machines: &[Uuid], path: &Path, opts: &ExportOptions, progress: &Progress) -> Result<()> {
        let run = || {
            let mut a: Vec<String> = vec!["export".into()];
            a.extend(machines.iter().map(Uuid::to_string));
            a.push("--output".into());
            a.push(abs(path).to_string_lossy().into_owned());
            a.push(
                match opts.version {
                    vbox_settings::ovf::OvfVersion::V0_9 => "--legacy09",
                    vbox_settings::ovf::OvfVersion::V2_0 => "--ovf20",
                    _ => "--ovf10",
                }
                .into(),
            );
            if opts.manifest.is_some() {
                a.push("--manifest".into());
            }
            let macs = match opts.macs {
                vbox_settings::ovf::MacExportPolicy::StripAll => Some("nomacs"),
                vbox_settings::ovf::MacExportPolicy::StripNonNat => Some("nomacsbutnat"),
                _ => None,
            };
            if let Some(m) = macs {
                a.push("--options".into());
                a.push(m.into());
            }
            for (i, s) in opts.systems.iter().enumerate() {
                let p = &s.product;
                for (flag, v) in [
                    ("--product", &p.product),
                    ("--producturl", &p.product_url),
                    ("--vendor", &p.vendor),
                    ("--vendorurl", &p.vendor_url),
                    ("--version", &p.version),
                ] {
                    if !v.is_empty() {
                        a.extend(["--vsys".into(), i.to_string(), flag.into(), v.clone()]);
                    }
                }
                if let Some(l) = &s.license {
                    a.extend(["--vsys".into(), i.to_string(), "--eula".into(), l.clone()]);
                }
            }
            let refs: Vec<&str> = a.iter().map(String::as_str).collect();
            self.vbm(&refs).map(drop)
        };
        let res = run();
        progress.complete(&res);
        res
    }

    pub fn import_appliance(&self, path: &Path, opts: &ImportOptions, progress: &Progress) -> Result<Vec<Uuid>> {
        let res = (|| {
            let before: std::collections::BTreeSet<Uuid> = self.machines()?.into_iter().collect();
            let mut a: Vec<String> = vec!["import".into(), abs(path).to_string_lossy().into_owned()];
            for (i, s) in opts.systems.iter().enumerate() {
                let v = |a: &mut Vec<String>, f: &str, x: String| a.extend(["--vsys".into(), i.to_string(), f.into(), x]);
                if s.ignore {
                    continue;
                }
                if let Some(n) = &s.name {
                    v(&mut a, "--vmname", n.clone());
                }
                if let Some(x) = &s.os_type {
                    v(&mut a, "--ostype", x.clone());
                }
                if let Some(x) = &s.description {
                    v(&mut a, "--description", x.clone());
                }
                if let Some(x) = s.memory_mb {
                    v(&mut a, "--memory", x.to_string());
                }
                if let Some(x) = s.cpus {
                    v(&mut a, "--cpus", x.to_string());
                }
                if let Some(x) = &s.base_folder {
                    v(&mut a, "--basefolder", x.to_string_lossy().into_owned());
                }
                if let Some(x) = &s.group {
                    v(&mut a, "--group", x.clone());
                }
                if let Some(x) = &s.settings_file {
                    v(&mut a, "--settingsfile", x.to_string_lossy().into_owned());
                }
                for d in &s.disks {
                    if d.ignore {
                        a.extend(["--vsys".into(), i.to_string(), "--unit".into(), d.index.to_string(), "--ignore".into()]);
                    } else if let Some(t) = &d.target {
                        a.extend(["--vsys".into(), i.to_string(), "--unit".into(), d.index.to_string(), "--disk".into(), t.to_string_lossy().into_owned()]);
                    }
                }
            }
            let mut o = Vec::new();
            match opts.macs {
                vbox_settings::ovf::MacImportPolicy::KeepAll => o.push("keepallmacs"),
                vbox_settings::ovf::MacImportPolicy::KeepNat => o.push("keepnatmacs"),
                _ => {}
            }
            if opts.disk_format.eq_ignore_ascii_case("vdi") {
                o.push("importtovdi");
            }
            if !o.is_empty() {
                a.push("--options".into());
                a.push(o.join(","));
            }
            let refs: Vec<&str> = a.iter().map(String::as_str).collect();
            self.vbm(&refs)?;
            Ok(self.machines()?.into_iter().filter(|u| !before.contains(u)).collect())
        })();
        progress.complete(&res);
        res
    }
}

/// A password in a private temporary file, for the `VBoxManage` options that read one.
fn secret_file(password: &str) -> Result<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let p = std::env::temp_dir().join(format!("oxy-svc-{}-{}.pw", std::process::id(), Uuid::new_v4().simple()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p).map_err(io_err(&p))?;
    f.write_all(password.as_bytes()).map_err(io_err(&p))?;
    Ok(p)
}
