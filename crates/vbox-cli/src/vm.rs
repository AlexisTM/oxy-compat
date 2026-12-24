// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Machine registry commands: list, createvm, registervm, unregistervm,
//! clonevm, movevm, extra data, setproperty, sharedfolder.

use std::path::{Path, PathBuf};

use serde_json::Value;
use vbox_manage::cmd::info::{List, ListKind};
use vbox_manage::cmd::vm as c;
use vbox_manage::output::list as lo;
use vbox_model::*;

use crate::api::*;
use crate::store::abs;
use crate::*;

const FILE: &str = "VBoxManageMisc.cpp";

pub fn list(cx: &mut Cx, l: &List) -> Res {
    if let Some(e) = &l.deferred_error {
        return Err(cx.cli(e));
    }
    for (i, r) in l.requests.iter().enumerate() {
        let mut out = String::new();
        if l.multiple {
            lo::multiple_header(&mut out, i == 0, &r.word);
        }
        cx.out(&out);
        list_one(cx, r)?;
    }
    Ok(())
}

fn list_one(cx: &mut Cx, r: &vbox_manage::cmd::info::ListRequest) -> Res {
    let mut out = String::new();
    match r.kind {
        ListKind::Vms | ListKind::RunningVms => {
            let mut entries = Vec::new();
            for e in cx.store.entries() {
                let p = PathBuf::from(&e.settings_file);
                match cx.store.load_machine(&p) {
                    Ok(m) => {
                        let vm = cx.attach_engine(m, p);
                        if r.kind == ListKind::RunningVms && !vm.is_running() {
                            continue;
                        }
                        let vi = if r.long { info::vm_info(cx, &vm) } else { info::short_info(&vm) };
                        entries.push(lo::VmEntry::Accessible(Box::new(vi)));
                    }
                    Err(_) => entries.push(lo::VmEntry::Inaccessible(vbox_manage::output::showvminfo::InaccessibleVm {
                        uuid: e.uuid.to_string(),
                        config_file: e.settings_file.clone(),
                        ..Default::default()
                    })),
                }
            }
            let mut rd = vbox_manage::error::Rendered::default();
            if r.kind == ListKind::Vms {
                lo::list_vms(&mut rd, &entries, r.long, r.sorted);
            } else {
                lo::list_running_vms(&mut rd, &entries, r.long);
            }
            cx.out(&rd.stdout);
            cx.err_text(&rd.stderr);
            return Ok(());
        }
        ListKind::OsTypes => {
            let types: Vec<lo::OsType> = vbox_model::ostype::all()
                .iter()
                .map(|t| lo::OsType {
                    id: t.id.to_string(),
                    description: t.description.to_string(),
                    family_id: t.family_id.to_string(),
                    family_description: t.family_description.to_string(),
                    subtype: t.subtype.to_string(),
                    arch: Some(vbox_manage::cmd::info::PlatformArch::X86),
                    is_64bit: t.is_64bit(),
                })
                .collect();
            lo::list_os_types(&mut out, &types, r.long, r.sorted, None);
        }
        ListKind::Hdds | ListKind::Dvds | ListKind::Floppies => {
            let kind = match r.kind {
                ListKind::Hdds => DeviceType::HardDisk,
                ListKind::Dvds => DeviceType::Dvd,
                _ => DeviceType::Floppy,
            };
            let roots: Vec<Medium> = cx.store.all_media().into_iter().filter(|(k, _)| *k == kind).map(|(_, m)| m).collect();
            fn node(m: &Medium) -> lo::MediumNode<Medium> {
                lo::MediumNode { uuid: m.uuid.to_string(), medium: m.clone(), children: m.children.iter().map(node).collect() }
            }
            let nodes: Vec<_> = roots.iter().map(node).collect();
            let top = if kind == DeviceType::HardDisk { Some(lo::HDD_BASE_PARENT) } else { None };
            let mut show = |o: &mut String, m: &Medium, parent: Option<&str>| {
                let mi = crate::media::medium_info(cx, m, kind, r.long);
                o.push_str(&vbox_manage::output::medium::show_medium_info(&mi, parent, r.long));
            };
            lo::list_media(&mut out, &nodes, top, &mut show);
        }
        ListKind::SystemProperties => {
            let s = &cx.store.cfg().system_properties;
            let props = lo::SystemProperties {
                api_version: "7_1".into(),
                min_guest_ram: 4,
                max_guest_ram: 4 * 1024 * 1024,
                min_guest_vram: 1,
                max_guest_vram: 256,
                max_guest_monitors: 16,
                min_guest_cpus: 1,
                max_guest_cpus: 255,
                info_vd_size: 2 * 1024 * 1024 * 1024 * 1024,
                default_machine_folder: cx.store.machine_folder().display().to_string(),
                raw_mode_supported: false,
                exclusive_hw_virt: s.exclusive_hw_virt,
                default_hard_disk_format: if s.default_hard_disk_format.is_empty() { "VDI".into() } else { s.default_hard_disk_format.clone() },
                vrde_auth_library: if s.vrde_auth_library.is_empty() { "VBoxAuth".into() } else { s.vrde_auth_library.clone() },
                web_service_auth_library: if s.web_service_auth_library.is_empty() { "VBoxAuth".into() } else { s.web_service_auth_library.clone() },
                log_history_count: if s.log_history_count == 0 { 3 } else { s.log_history_count },
                default_frontend: s.default_frontend.clone(),
                autostart_database_path: s.autostart_database_path.clone(),
                logging_level: s.logging_level.clone(),
                proxy_url: s.proxy_url.clone(),
                host_platform: platform_props(),
                platforms: vec![(vbox_manage::cmd::info::PlatformArch::X86, platform_props())],
                ..Default::default()
            };
            lo::list_system_properties(&mut out, &props);
        }
        ListKind::HostOnlyIfs => {
            let ifs: Vec<lo::HostNetworkInterface> = cx
                .store
                .cfg()
                .host_only_interfaces
                .iter()
                .map(|h| lo::HostNetworkInterface {
                    name: h.name.clone(),
                    guid: net::if_guid(&h.name),
                    ip_address: h.ipv4_address.clone(),
                    network_mask: h.ipv4_mask.clone(),
                    hardware_address: net::if_mac(&h.name),
                    status: lo::HostIfStatus::Up,
                    network_name: format!("HostInterfaceNetworking-{}", h.name),
                    ..Default::default()
                })
                .collect();
            lo::list_network_interfaces(&mut out, &ifs);
        }
        ListKind::BridgedIfs => {
            let ifs = net::host_interfaces();
            lo::list_network_interfaces(&mut out, &ifs);
        }
        ListKind::NatNetworks => {
            let nets: Vec<lo::NatNetwork> = cx.store.cfg().nat_networks.iter().map(net::nat_view).collect();
            lo::list_nat_networks(&mut out, &nets, r.long, r.sorted);
        }
        ListKind::DhcpServers => {
            let s: Vec<lo::DhcpServer> = cx.store.cfg().dhcp_servers.iter().map(net::dhcp_view).collect();
            lo::list_dhcp_servers(&mut out, &s);
        }
        ListKind::Groups => {
            let mut groups: Vec<String> = Vec::new();
            for e in cx.store.entries() {
                if let Ok(m) = cx.store.load_machine(Path::new(&e.settings_file)) {
                    let g = if m.groups.is_empty() { vec!["/".to_string()] } else { m.groups.clone() };
                    for x in g {
                        if !groups.contains(&x) {
                            groups.push(x);
                        }
                    }
                }
            }
            lo::list_groups(&mut out, &groups);
        }
        ListKind::IntNets => {
            let mut names: Vec<String> = Vec::new();
            for e in cx.store.entries() {
                if let Ok(m) = cx.store.load_machine(Path::new(&e.settings_file)) {
                    for a in &m.hardware.network_adapters {
                        if !a.internal_network.is_empty() && !names.contains(&a.internal_network) {
                            names.push(a.internal_network.clone());
                        }
                    }
                }
            }
            lo::list_internal_networks(&mut out, &names);
        }
        ListKind::ExtPacks => out.push_str("Extension Packs: 0\n"),
        ListKind::HostDvds | ListKind::HostFloppies | ListKind::UsbHost | ListKind::UsbFilters | ListKind::Webcams
        | ListKind::CloudProviders | ListKind::CloudProfiles | ListKind::CloudNets | ListKind::HostOnlyNets
        | ListKind::HostDrives | ListKind::HostPciDevices => {
            if r.kind == ListKind::UsbHost {
                lo::list_usb_host(&mut out, &crate::usb::host_devices(cx));
            } else if r.kind == ListKind::Webcams {
                lo::list_webcams(&mut out, &crate::usb::webcams());
            } else if r.kind == ListKind::UsbFilters {
                out.push_str("Global USB Device Filters:\n\n<none>\n\n");
            }
        }
        _ => {
            return Err(cx.fail(format!("'list {}' is not available with the oxy engine", r.word)));
        }
    }
    cx.out(&out);
    Ok(())
}

fn platform_props() -> lo::PlatformProperties {
    lo::PlatformProperties {
        serial_port_count: 4,
        parallel_port_count: 2,
        max_boot_position: 4,
        floppy_ports: 1,
        floppy_devices_per_port: 2,
        virtio_scsi_ports: 256,
        virtio_scsi_devices_per_port: 1,
        ide_ports: 2,
        ide_devices_per_port: 2,
        sata_ports: 30,
        sata_devices_per_port: 1,
        scsi_ports: 16,
        scsi_devices_per_port: 1,
        sas_ports: 255,
        sas_devices_per_port: 1,
        nvme_ports: 255,
        nvme_devices_per_port: 1,
        chipsets: Vec::new(),
    }
}

/// Settings file of a new machine: `<base>/<group>/<name>/<name>.vbox`.
pub fn settings_path(cx: &Cx, name: &str, base: Option<&str>, groups: &[String]) -> PathBuf {
    let base = base.map(abs).unwrap_or_else(|| cx.store.machine_folder());
    let mut dir = base;
    if let Some(g) = groups.first()
        && g != "/"
    {
        dir = dir.join(g.trim_start_matches('/'));
    }
    let safe: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    dir.join(&safe).join(format!("{safe}.vbox"))
}

pub fn createvm(cx: &mut Cx, a: &c::CreateVm) -> Res {
    if a.cipher.is_some() || a.password.is_some() {
        return Err(cx.fail("Machine encryption is not supported by this VBoxManage"));
    }
    let os = a.ostype.clone().unwrap_or_else(|| "Other".into());
    let os = vbox_model::ostype::legacy_id(&os).map(str::to_string).unwrap_or(os);
    if vbox_model::ostype::find(&os).is_none() {
        let e = invalid_arg(format!("'{os}' is not a valid Guest OS type"));
        return Err({
            cx.com_error(&e, &Site::vbox("CreateMachine", FILE, 444));
            Exit::FAILURE
        });
    }
    let mut m = Machine::new(a.name.clone(), &os, HardwareProfile::Compat);
    if let Some(u) = &a.uuid {
        m.uuid = vbox_model::Uuid::from_bytes(u.0);
    }
    if !a.default {
        m.hardware.storage_controllers.clear();
    }
    m.groups = a.groups.clone();
    let path = settings_path(cx, &a.name, a.basefolder.as_deref(), &a.groups);
    if path.exists() {
        let e = file_error(format!(
            "Machine settings file '{}' already exists",
            path.display()
        ));
        cx.com_error(&e, &Site::vbox("CreateMachine(bstrSettingsFile.raw(), bstrName.raw(), ...)", FILE, 444));
        return Err(Exit::FAILURE);
    }
    if a.register && cx.store.find(&a.name).is_ok() {
        let e = file_error(format!("Machine settings file '{}' already exists", path.display()));
        cx.com_error(&e, &Site::vbox("CreateMachine", FILE, 444));
        return Err(Exit::FAILURE);
    }
    let r = cx.store.save_machine(&m, &path);
    cx.check(r, Site::machine("SaveSettings()", FILE, 452))?;
    if a.register {
        let r = cx.store.register(m.uuid, &path);
        cx.check(r, Site::vbox("RegisterMachine(machine)", FILE, 456))?;
        let mut vm = Vm { m: m.clone(), path: path.clone(), link: None, engine: None };
        let r = cx.push(&mut vm);
        if r.is_err() {
            let _ = cx.store.unregister(&m.uuid);
            let _ = std::fs::remove_file(&path);
            let _ = path.parent().map(std::fs::remove_dir);
        }
        cx.check(r, Site::vbox("RegisterMachine(machine)", FILE, 456))?;
    }
    let reg = if a.register { "created and registered" } else { "created" };
    cx.out(format!("Virtual machine '{}' is {reg}.\nUUID: {}\nSettings file: '{}'\n", a.name, m.uuid, path.display()));
    Ok(())
}

pub fn registervm(cx: &mut Cx, a: &c::RegisterVm) -> Res {
    let Some(f) = &a.file else { return Err(cx.fail("No settings file given")) };
    if a.password.is_some() {
        return Err(cx.fail("Machine encryption is not supported by this VBoxManage"));
    }
    let path = abs(f);
    let r = cx.store.load_machine(&path).map_err(|e| VError::new(ResultCode::FileError, format!("Could not load the settings file '{}' ({e})", path.display())));
    let m = cx.check(r, Site::vbox("OpenMachine(Bstr(a->argv[0]).raw(), machine.asOutParam())", FILE, 210))?;
    // Media the machine names in its own registry join the global one.
    for (kind, list) in [(DeviceType::HardDisk, &m.media.hard_disks), (DeviceType::Dvd, &m.media.dvd_images), (DeviceType::Floppy, &m.media.floppy_images)] {
        for med in list {
            let mut med = med.clone();
            fn fix(x: &mut Medium, dir: &Path) {
                if !Path::new(&x.location).is_absolute() {
                    x.location = dir.join(&x.location).display().to_string();
                }
                for ch in x.children.iter_mut() {
                    fix(ch, dir);
                }
            }
            fix(&mut med, path.parent().unwrap_or(Path::new("/")));
            if cx.store.medium(&med.uuid).is_none() {
                cx.store.add_medium(kind, med, None);
            }
        }
    }
    let r = cx.store.register(m.uuid, &path);
    cx.check(r, Site::vbox("RegisterMachine(machine)", FILE, 218))?;
    let mut vm = Vm { m, path, link: None, engine: None };
    vm.m.media = MediaRegistry::default();
    let r = cx.sync(&mut vm);
    if let Err(e) = r {
        let _ = cx.store.unregister(&vm.m.uuid);
        cx.com_error(&e, &Site::vbox("RegisterMachine(machine)", FILE, 218));
        return Err(Exit::FAILURE);
    }
    Ok(())
}

pub fn unregistervm(cx: &mut Cx, a: &c::UnregisterVm) -> Res {
    let vm = cx.vm(&a.vm, Site::find_machine(FILE, 160))?;
    if vm.is_running() {
        let e = vm_state(format!("Cannot unregister the machine '{}' while it is locked", vm.m.name));
        cx.com_error(&e, &Site::machine("Unregister(CleanupMode_DetachAllReturnHardDisksOnly, ...)", FILE, 177));
        return Err(Exit::FAILURE);
    }
    if let Some(l) = &vm.link {
        let r = cx.oxy.run(&["rm", &l.engine_uuid, "--force"]).map_err(VError::from);
        cx.check(r, Site::machine("Unregister", FILE, 177))?;
    }
    let r = cx.store.unregister(&vm.m.uuid);
    cx.check(r, Site::machine("Unregister", FILE, 177))?;
    if a.delete || a.delete_all {
        let mut files: Vec<PathBuf> = Vec::new();
        for c in &vm.m.hardware.storage_controllers {
            for at in &c.attachments {
                if at.kind == DeviceType::HardDisk
                    && let Some(u) = at.medium
                    && let Some(loc) = cx.store.location(&vm.m, &u)
                {
                    files.push(PathBuf::from(loc));
                    cx.store.remove_medium(&u);
                }
            }
        }
        let _ = cx.store.save_global();
        cx.progress_done(Ok(()));
        for f in files {
            let _ = std::fs::remove_file(&f);
        }
        let _ = std::fs::remove_file(&vm.path);
        let _ = std::fs::remove_file(vm.path.with_extension("vbox-prev"));
        for f in crate::nvram::key_files(&vm.path) {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(cx.store.kv_path(&vm.m.uuid));
        if let Some(d) = vm.path.parent() {
            let _ = std::fs::remove_dir_all(d.join("Logs"));
            let _ = std::fs::remove_dir(d);
        }
    }
    Ok(())
}

pub fn clonevm(cx: &mut Cx, a: &c::CloneVm) -> Res {
    let src = cx.vm(&a.vm, Site::find_machine(FILE, 640))?;
    let name = a.name.clone().unwrap_or_else(|| format!("{} Clone", src.m.name));
    let link = a.options.contains(&c::CloneOption::Link);
    let path = settings_path(cx, &name, a.basefolder.as_deref(), &a.groups);
    if path.exists() {
        let e = file_error(format!("Machine settings file '{}' already exists", path.display()));
        cx.com_error(&e, &Site::vbox("CreateMachine", FILE, 680));
        return Err(Exit::FAILURE);
    }
    let dir = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let _ = std::fs::create_dir_all(&dir);
    let mut m = src.m.clone();
    m.uuid = a.uuid.as_ref().map(|u| vbox_model::Uuid::from_bytes(u.0)).unwrap_or_else(vbox_model::Uuid::new_v4);
    m.name = name.clone();
    m.groups = a.groups.clone();
    m.snapshot = None;
    m.current_snapshot = None;
    m.state = MachineState::PoweredOff;
    m.state_file.clear();
    m.hardware.hardware_uuid = None;
    if !a.options.contains(&c::CloneOption::KeepAllMacs) {
        for n in m.hardware.network_adapters.iter_mut() {
            if !(a.options.contains(&c::CloneOption::KeepNatMacs) && n.attachment == NetworkAttachmentType::Nat) {
                n.mac_address = vbox_model::profile::generate_mac();
            }
        }
    }
    let mut res: VResult<()> = Ok(());
    'outer: for c in m.hardware.storage_controllers.iter_mut() {
        for at in c.attachments.iter_mut() {
            if at.kind != DeviceType::HardDisk {
                continue;
            }
            let Some(u) = at.medium else { continue };
            let Some(loc) = cx.store.location(&src.m, &u) else { continue };
            let stem = Path::new(&loc).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "disk".into());
            let target = if link {
                dir.join(format!("{stem}-link.qcow2"))
            } else {
                dir.join(format!("{name}-{stem}.vdi").replace(' ', "_"))
            };
            let ts = target.display().to_string();
            let r = if link {
                cx.oxy.run(&["disk", "create", &ts, "--backing", &loc, "--format", "qcow2"])
            } else {
                cx.oxy.run(&["disk", "convert", &loc, &ts, "--format", "vdi"])
            };
            if let Err(e) = r {
                res = Err(e.into());
                break 'outer;
            }
            let nu = crate::media::file_uuid(cx, &target).unwrap_or_else(vbox_model::Uuid::new_v4);
            let fmt = if link { "QCOW2" } else { "VDI" };
            cx.store.add_medium(DeviceType::HardDisk, Medium::new(nu, ts.clone(), fmt), link.then_some(&u));
            at.medium = Some(nu);
        }
    }
    cx.progress_done(res.as_ref().map(|_| ()));
    if let Err(e) = res {
        cx.com_error(&e, &Site::machine("CloneTo(clonedMachine, CloneMode_MachineState, options, progress)", FILE, 700));
        return Err(Exit::FAILURE);
    }
    let _ = cx.store.save_global();
    let r = cx.store.save_machine(&m, &path);
    cx.check(r, Site::machine("SaveSettings()", FILE, 700))?;
    for (f, t) in crate::nvram::key_files(&src.path).iter().zip(crate::nvram::key_files(&path)).filter(|(f, _)| f.exists()) {
        let r = std::fs::copy(f, &t).map(drop).map_err(|e| file_error(format!("{}: {e}", t.display())));
        cx.check(r, Site::machine("CloneTo", FILE, 700))?;
    }
    if a.register {
        let r = cx.store.register(m.uuid, &path);
        cx.check(r, Site::vbox("RegisterMachine(trgMachine)", FILE, 710))?;
        let mut vm = Vm { m: m.clone(), path: path.clone(), link: None, engine: None };
        let r = cx.push(&mut vm).and_then(|_| crate::nvram::copy_store(cx, &src, &mut vm));
        cx.check(r, Site::vbox("RegisterMachine(trgMachine)", FILE, 710))?;
    }
    cx.out(format!("Machine has been successfully cloned as \"{name}\"\n"));
    Ok(())
}

pub fn movevm(cx: &mut Cx, a: &c::MoveVm) -> Res {
    let mut vm = cx.vm(&a.vm, Site::find_machine(FILE, 760))?;
    if vm.is_running() {
        let e = vm_state("Machine must be powered off to be moved");
        cx.com_error(&e, &Site::machine("MoveTo", FILE, 780));
        return Err(Exit::FAILURE);
    }
    let Some(folder) = &a.folder else { return Err(cx.fail("Missing target folder")) };
    let dest_dir = abs(folder).join(vm.path.parent().and_then(|p| p.file_name()).unwrap_or_default());
    let _ = std::fs::create_dir_all(&dest_dir);
    let old_dir = vm.path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let mut res: VResult<()> = Ok(());
    for med in cx.store.all_media().into_iter().map(|(_, m)| m).collect::<Vec<_>>() {
        let p = PathBuf::from(&med.location);
        if p.starts_with(&old_dir) && cx.store.users_of(&med.uuid).iter().any(|(_, u)| *u == vm.m.uuid) {
            let to = dest_dir.join(p.strip_prefix(&old_dir).unwrap_or(&p));
            if let Err(e) = std::fs::rename(&p, &to) {
                res = Err(file_error(e.to_string()));
                break;
            }
            fn relocate(list: &mut [Medium], u: &vbox_model::Uuid, to: &str) {
                for x in list.iter_mut() {
                    if &x.uuid == u {
                        x.location = to.to_string();
                    }
                    relocate(&mut x.children, u, to);
                }
            }
            relocate(&mut cx.store.cfg_mut().media.hard_disks, &med.uuid, &to.display().to_string());
        }
    }
    let new_path = dest_dir.join(vm.path.file_name().unwrap_or_default());
    if res.is_ok() {
        res = std::fs::rename(&vm.path, &new_path).map_err(|e| file_error(e.to_string()));
    }
    if res.is_ok() {
        res = crate::nvram::key_files(&vm.path)
            .iter()
            .zip(crate::nvram::key_files(&new_path))
            .filter(|(f, _)| f.exists())
            .try_for_each(|(f, t)| std::fs::rename(f, t))
            .map_err(|e| file_error(e.to_string()));
    }
    cx.progress_done(res.as_ref().map(|_| ()));
    if let Err(e) = res {
        cx.com_error(&e, &Site::machine("MoveTo", FILE, 780));
        return Err(Exit::FAILURE);
    }
    for e in cx.store.cfg_mut().machines.iter_mut() {
        if e.uuid == vm.m.uuid {
            e.settings_file = new_path.display().to_string();
        }
    }
    let _ = cx.store.save_global();
    vm.path = new_path;
    let _ = std::fs::remove_dir(&old_dir);
    let r = cx.sync(&mut vm);
    cx.check(r, Site::machine("MoveTo", FILE, 780))?;
    cx.out(format!("Machine has been successfully moved into {}\n", dest_dir.display()));
    Ok(())
}

pub fn getextradata(cx: &mut Cx, a: &c::GetExtraData) -> Res {
    use vbox_manage::output::extradata as ed;
    let map = match &a.target {
        c::Target::Global => cx.store.cfg().extra_data.clone(),
        c::Target::Vm(v) => cx.vm(v, Site::find_machine(FILE, 1000))?.m.extra_data,
    };
    match &a.query {
        c::ExtraDataQuery::Enumerate => {
            let items: Vec<ed::ExtraDataItem> = map.iter().map(|(k, v)| ed::ExtraDataItem { key: k.clone(), value: v.clone() }).collect();
            cx.out(ed::enumerate(&items));
        }
        c::ExtraDataQuery::Key(k) => cx.out(ed::value(map.get(k).map(String::as_str))),
    }
    Ok(())
}

pub fn setextradata(cx: &mut Cx, a: &c::SetExtraData) -> Res {
    match &a.target {
        c::Target::Global => {
            match &a.value {
                Some(v) => cx.store.cfg_mut().extra_data.insert(a.key.clone(), v.clone()),
                None => cx.store.cfg_mut().extra_data.remove(&a.key),
            };
            let r = cx.store.save_global();
            cx.check(r, Site::vbox("SetExtraData", FILE, 1080))
        }
        c::Target::Vm(v) => {
            let mut vm = cx.vm(v, Site::find_machine(FILE, 1090))?;
            match &a.value {
                Some(v) => vm.m.extra_data.insert(a.key.clone(), v.clone()),
                None => vm.m.extra_data.remove(&a.key),
            };
            let r = cx.sync(&mut vm);
            cx.check(r, Site::machine("SetExtraData", FILE, 1100))
        }
    }
}

pub fn setproperty(cx: &mut Cx, a: &c::SetProperty) -> Res {
    let s = &mut cx.store.cfg_mut().system_properties;
    match a {
        c::SetProperty::MachineFolder(v) => s.default_machine_folder = v.clone().map(|p| abs(&p).display().to_string()).unwrap_or_default(),
        c::SetProperty::HwVirtExclusive(v) => s.exclusive_hw_virt = *v,
        c::SetProperty::VrdeAuthLibrary { value, .. } => s.vrde_auth_library = value.clone().unwrap_or_default(),
        c::SetProperty::WebSrvAuthLibrary(v) => s.web_service_auth_library = v.clone().unwrap_or_default(),
        c::SetProperty::VrdeExtPack(v) => s.default_vrde_ext_pack = v.clone().unwrap_or_default(),
        c::SetProperty::LogHistoryCount(v) => s.log_history_count = *v,
        c::SetProperty::AutostartDbPath(v) => s.autostart_database_path = v.clone().unwrap_or_default(),
        c::SetProperty::DefaultFrontend(v) => s.default_frontend = v.clone().unwrap_or_default(),
        c::SetProperty::LoggingLevel(v) => s.logging_level = v.clone().unwrap_or_default(),
        c::SetProperty::ProxyMode(m) => {
            s.proxy_mode = match m {
                c::ProxyMode::System => 0,
                c::ProxyMode::NoProxy => 1,
                c::ProxyMode::Manual => 2,
            }
        }
        c::SetProperty::ProxyUrl(v) => s.proxy_url = v.clone(),
        c::SetProperty::Language(v) => s.language_id = v.clone(),
    }
    let r = cx.store.save_global();
    cx.check(r, Site::vbox("SetProperty", FILE, 1200))
}

pub fn sharedfolder(cx: &mut Cx, a: &c::SharedFolder) -> Res {
    match a {
        c::SharedFolder::Add { target: c::Target::Vm(v), name, host_path, readonly, transient, automount, auto_mount_point } => {
            let mut vm = cx.vm(v, Site::find_machine(FILE, 1300))?;
            let hp = abs(host_path).display().to_string();
            if *transient {
                let Some(e) = vm.engine_ref().map(str::to_string) else { return Err(cx.fail("Machine is not running")) };
                let guest = if auto_mount_point.is_empty() { format!("/media/sf_{name}") } else { auto_mount_point.clone() };
                let mut args = vec!["share", e.as_str(), hp.as_str(), guest.as_str(), "--transient"];
                if *readonly {
                    args.push("--ro");
                }
                let r = cx.oxy.run(&args).map_err(VError::from).map(|_| ());
                return cx.check(r, Site::console("CreateSharedFolder", FILE, 1330));
            }
            if vm.m.hardware.shared_folders.iter().any(|f| &f.name == name) {
                let e = VError::new(ResultCode::ObjectInUse, format!("Shared folder named '{name}' already exists"));
                cx.com_error(&e, &Site::machine("CreateSharedFolder", FILE, 1340));
                return Err(Exit::FAILURE);
            }
            vm.m.hardware.shared_folders.push(SharedFolder {
                name: name.clone(),
                host_path: hp,
                writable: !readonly,
                auto_mount: *automount,
                auto_mount_point: auto_mount_point.clone(),
                symlink_policy: None,
            });
            let r = cx.sync(&mut vm);
            cx.check(r, Site::machine("CreateSharedFolder", FILE, 1340))
        }
        c::SharedFolder::Remove { target: c::Target::Vm(v), name, transient } => {
            let mut vm = cx.vm(v, Site::find_machine(FILE, 1400))?;
            if *transient {
                let Some(e) = vm.engine_ref().map(str::to_string) else { return Err(cx.fail("Machine is not running")) };
                let host = vm.engine.as_ref().and_then(|x| x.get("shares")).and_then(Value::as_array).and_then(|a| {
                    a.iter().find(|s| s.get("tag").and_then(Value::as_str) == Some(name.as_str())).and_then(|s| s.get("host")).and_then(Value::as_str).map(str::to_string)
                });
                let Some(h) = host else { return Err(cx.fail(format!("No transient shared folder named '{name}'"))) };
                let r = cx.oxy.run(&["unshare", &e, &h]).map_err(VError::from).map(|_| ());
                return cx.check(r, Site::console("RemoveSharedFolder", FILE, 1420));
            }
            let before = vm.m.hardware.shared_folders.len();
            vm.m.hardware.shared_folders.retain(|f| &f.name != name);
            if before == vm.m.hardware.shared_folders.len() {
                let e = not_found(format!("Could not find a shared folder named '{name}'."));
                cx.com_error(&e, &Site::machine("RemoveSharedFolder", FILE, 1430));
                return Err(Exit::FAILURE);
            }
            let r = cx.sync(&mut vm);
            cx.check(r, Site::machine("RemoveSharedFolder", FILE, 1430))
        }
        c::SharedFolder::Modify { vm, name, readonly, automount, auto_mount_point, .. } => {
            let mut v = cx.vm(vm, Site::find_machine(FILE, 1500))?;
            let Some(f) = v.m.hardware.shared_folders.iter_mut().find(|f| &f.name == name) else {
                let e = not_found(format!("Could not find a shared folder named '{name}'."));
                cx.com_error(&e, &Site::machine("FindSharedFolder", FILE, 1510));
                return Err(Exit::FAILURE);
            };
            if let Some(r) = readonly {
                f.writable = !r;
            }
            if let Some(a) = automount {
                f.auto_mount = *a;
            }
            if let Some(p) = auto_mount_point {
                f.auto_mount_point = p.clone();
            }
            let r = cx.sync(&mut v);
            cx.check(r, Site::machine("SaveSettings", FILE, 1520))
        }
        _ => Err(cx.fail("Global shared folders are not supported by the oxy engine")),
    }
}
