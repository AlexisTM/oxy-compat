// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! This tool's own store: `VirtualBox.xml` (registry of machines and media,
//! global extra data, NAT networks, DHCP servers, host-only interfaces),
//! one `.vbox` file per machine for the VirtualBox-only settings, and
//! `engine/<engine-uuid>.json` linking each machine to the engine's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vbox_model::{GlobalConfig, Machine, MachineEntry, Medium, Uuid};
use vbox_settings::{GlobalFile, MachineFile};

use crate::api::*;

pub struct Store {
    pub dir: PathBuf,
    pub global: GlobalFile,
    pub home: PathBuf,
    /// Passwords of encrypted machines by password id, as `encryptvm addpassword` gives them.
    pub passwords: BTreeMap<String, String>,
    /// Where `passwords` are kept between commands, `None` to keep them in memory.
    pub password_file: Option<PathBuf>,
    /// Keys a running machine holds after its passwords were removed.
    pub held: BTreeMap<String, String>,
}

/// Passwords live in the user's runtime directory, which only the user can
/// read and which goes away at logout, as the server keeping them in
/// VirtualBox goes away when idle.
pub fn password_file() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("oxy-vbox").join("passwords.json"))
}

/// The engine machine that runs a VirtualBox machine: it is created with the
/// VirtualBox machine's UUID, so nothing is stored to find it.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub engine_uuid: String,
    pub engine_name: String,
}

/// Where the store lives: `VBOX_USER_HOME`, else `oxy-vbox` next to the
/// engine's `OXY_HOME`, else `$XDG_CONFIG_HOME/oxy-vbox`.
pub fn store_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("VBOX_USER_HOME") {
        return PathBuf::from(p);
    }
    if let Some(h) = std::env::var_os("OXY_HOME") {
        let h = PathBuf::from(h);
        let parent = h.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        return parent.join("oxy-vbox");
    }
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("oxy-vbox");
    }
    home_dir().join(".config/oxy-vbox")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> VError + '_ {
    move |e| file_error(format!("{}: {e}", path.display()))
}

impl Store {
    pub fn open() -> VResult<Store> {
        Store::open_at(store_dir())
    }

    pub fn open_at(dir: PathBuf) -> VResult<Store> {
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
        let gpath = dir.join("VirtualBox.xml");
        let global = if gpath.exists() { GlobalFile::load(&gpath)? } else { GlobalFile::new(GlobalConfig::default()) };
        let password_file = password_file();
        let passwords = password_file
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<BTreeMap<String, String>>(&b).ok())
            .unwrap_or_default();
        Ok(Store { dir, global, home: home_dir(), passwords, password_file, held: BTreeMap::new() })
    }

    /// Keeps a machine password for later commands.
    pub fn add_password(&mut self, id: &str, password: &str) -> VResult<()> {
        self.passwords.insert(id.to_string(), password.to_string());
        self.save_passwords()
    }

    pub fn remove_password(&mut self, id: &str) -> VResult<bool> {
        let had = self.passwords.remove(id).is_some();
        self.save_passwords()?;
        Ok(had)
    }

    fn save_passwords(&self) -> VResult<()> {
        let Some(p) = &self.password_file else { return Ok(()) };
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        if let Some(d) = p.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(io(d))?;
        }
        let tmp = p.with_extension("tmp");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(io(&tmp))?;
        f.write_all(serde_json::to_string(&self.passwords).unwrap_or_default().as_bytes()).map_err(io(&tmp))?;
        std::fs::rename(&tmp, p).map_err(io(p))?;
        Ok(())
    }

    /// A settings file, opened with a known password when it is encrypted.
    pub fn load_file(&self, settings: &Path) -> VResult<MachineFile> {
        match MachineFile::load(settings) {
            Err(vbox_settings::Error::PasswordRequired { uuid, key_id }) => match self.passwords.get(&key_id).or_else(|| self.held.get(&key_id)) {
                Some(pw) => Ok(MachineFile::load_with_password(settings, &vbox_settings::Password(pw.clone()))?),
                None => Err(VError::new(
                    ResultCode::ObjectNotFound,
                    format!("The machine {uuid} is encrypted and the password with the ID '{key_id}' is missing; add it with `VBoxManage encryptvm <vm> addpassword`"),
                )),
            },
            r => Ok(r?),
        }
    }

    pub fn cfg(&self) -> &GlobalConfig {
        &self.global.config
    }

    pub fn cfg_mut(&mut self) -> &mut GlobalConfig {
        &mut self.global.config
    }

    pub fn save_global(&mut self) -> VResult<()> {
        let p = self.dir.join("VirtualBox.xml");
        self.global.save(&p)?;
        Ok(())
    }

    pub fn machine_folder(&self) -> PathBuf {
        let f = &self.cfg().system_properties.default_machine_folder;
        if f.is_empty() { self.home.join("VirtualBox VMs") } else { PathBuf::from(f) }
    }

    // Machines.

    pub fn entries(&self) -> Vec<MachineEntry> {
        self.cfg().machines.clone()
    }

    pub fn load_machine(&self, settings: &Path) -> VResult<Machine> {
        Ok(self.load_file(settings)?.machine)
    }

    pub fn settings_of(&self, uuid: &Uuid) -> Option<PathBuf> {
        self.cfg().machines.iter().find(|e| &e.uuid == uuid).map(|e| PathBuf::from(&e.settings_file))
    }

    /// Writes the machine's `.vbox`, keeping what the file had that the model does not.
    pub fn save_machine(&self, m: &Machine, settings: &Path) -> VResult<()> {
        if let Some(d) = settings.parent() {
            std::fs::create_dir_all(d).map_err(io(d))?;
        }
        let mut f = match self.load_file(settings) {
            Ok(mut f) => {
                f.machine = m.clone();
                f
            }
            Err(_) => MachineFile::new(m.clone()),
        };
        if m.encryption.is_encrypted() {
            let pw = self.passwords.get(&m.encryption.key_id).or_else(|| self.held.get(&m.encryption.key_id)).ok_or_else(|| {
                VError::new(ResultCode::ObjectNotFound, format!("The password with the ID '{}' is missing", m.encryption.key_id))
            })?;
            f.set_password(Some(vbox_settings::Password(pw.clone())));
        } else {
            f.set_password(None);
        }
        f.save(settings)?;
        Ok(())
    }

    /// Finds a registered machine by name or UUID (with or without braces).
    pub fn find(&self, name_or_uuid: &str) -> VResult<(Machine, PathBuf)> {
        let want = parse_uuid(name_or_uuid);
        for e in &self.cfg().machines {
            if want.as_ref() == Some(&e.uuid) {
                let p = PathBuf::from(&e.settings_file);
                return Ok((self.load_machine(&p)?, p));
            }
        }
        let mut locked = None;
        for e in &self.cfg().machines {
            let p = PathBuf::from(&e.settings_file);
            match self.load_machine(&p) {
                Ok(m) if m.name == name_or_uuid => return Ok((m, p)),
                Err(err) if p.file_stem().is_some_and(|s| s.to_string_lossy() == name_or_uuid) => locked = Some(err),
                _ => {}
            }
        }
        if let Some(err) = locked {
            return Err(err);
        }
        Err(not_found(format!("Could not find a registered machine named '{name_or_uuid}'")))
    }

    pub fn register(&mut self, uuid: Uuid, settings: &Path) -> VResult<()> {
        if self.cfg().machines.iter().any(|e| e.uuid == uuid) {
            return Err(file_error(format!(
                "Cannot register the VM '{}' {{{uuid}}} because a VM with UUID {{{uuid}}} already exists",
                settings.display()
            )));
        }
        self.cfg_mut().machines.push(MachineEntry { uuid, settings_file: settings.display().to_string() });
        self.save_global()
    }

    pub fn unregister(&mut self, uuid: &Uuid) -> VResult<()> {
        self.cfg_mut().machines.retain(|e| &e.uuid != uuid);
        self.save_global()
    }

    // Media.

    pub fn all_media(&self) -> Vec<(vbox_model::DeviceType, Medium)> {
        use vbox_model::DeviceType as D;
        let r = &self.cfg().media;
        let mut v: Vec<(D, Medium)> = r.hard_disks.iter().map(|m| (D::HardDisk, m.clone())).collect();
        v.extend(r.dvd_images.iter().map(|m| (D::Dvd, m.clone())));
        v.extend(r.floppy_images.iter().map(|m| (D::Floppy, m.clone())));
        v
    }

    /// A medium anywhere in the registry (children included), with its parent.
    pub fn medium(&self, uuid: &Uuid) -> Option<Medium> {
        self.cfg().media.find(uuid).cloned()
    }

    pub fn medium_by_location(&self, path: &Path) -> Option<(vbox_model::DeviceType, Medium)> {
        let want = canonical(path);
        let mut found = None;
        for (k, m) in self.all_media() {
            m.for_each(&mut |c: &Medium| {
                if found.is_none() && canonical(Path::new(&c.location)) == want {
                    found = Some((k, c.clone()));
                }
            });
        }
        found
    }

    pub fn add_medium(&mut self, kind: vbox_model::DeviceType, m: Medium, parent: Option<&Uuid>) {
        use vbox_model::DeviceType as D;
        let reg = &mut self.cfg_mut().media;
        if let Some(p) = parent {
            fn ins(list: &mut [Medium], p: &Uuid, m: &Medium) -> bool {
                for x in list.iter_mut() {
                    if &x.uuid == p {
                        x.children.push(m.clone());
                        return true;
                    }
                    if ins(&mut x.children, p, m) {
                        return true;
                    }
                }
                false
            }
            if ins(&mut reg.hard_disks, p, &m) {
                return;
            }
        }
        match kind {
            D::HardDisk => reg.hard_disks.push(m),
            D::Dvd => reg.dvd_images.push(m),
            D::Floppy => reg.floppy_images.push(m),
        }
    }

    /// Sets (or with `None` removes) a property of a registered medium.
    pub fn set_medium_property(&mut self, uuid: &Uuid, key: &str, value: Option<&str>) {
        fn walk(m: &mut Medium, u: &Uuid, key: &str, value: Option<&str>) -> bool {
            if m.uuid == *u {
                match value {
                    Some(v) => m.properties.insert(key.to_string(), v.to_string()),
                    None => m.properties.remove(key),
                };
                return true;
            }
            m.children.iter_mut().any(|c| walk(c, u, key, value))
        }
        let media = &mut self.cfg_mut().media;
        for m in media.hard_disks.iter_mut().chain(media.dvd_images.iter_mut()).chain(media.floppy_images.iter_mut()) {
            if walk(m, uuid, key, value) {
                return;
            }
        }
    }

    pub fn remove_medium(&mut self, uuid: &Uuid) {
        fn rm(list: &mut Vec<Medium>, u: &Uuid) {
            list.retain(|m| &m.uuid != u);
            for m in list.iter_mut() {
                rm(&mut m.children, u);
            }
        }
        let reg = &mut self.cfg_mut().media;
        rm(&mut reg.hard_disks, uuid);
        rm(&mut reg.dvd_images, uuid);
        rm(&mut reg.floppy_images, uuid);
    }

    /// Location of a medium, from the global registry or the machine's own.
    pub fn location(&self, m: &Machine, uuid: &Uuid) -> Option<String> {
        self.medium(uuid).or_else(|| m.media.find(uuid).cloned()).map(|x| x.location)
    }

    /// Every machine (name, uuid) that attaches a medium.
    pub fn users_of(&self, uuid: &Uuid) -> Vec<(String, Uuid)> {
        let mut out = Vec::new();
        for e in &self.cfg().machines {
            if let Ok(m) = self.load_machine(Path::new(&e.settings_file))
                && m.hardware.storage_controllers.iter().any(|c| c.attachments.iter().any(|a| a.medium.as_ref() == Some(uuid)))
            {
                out.push((m.name.clone(), m.uuid));
            }
        }
        out
    }

    // Values kept for machines that have no field in the model.

    pub fn kv_path(&self, vbox: &Uuid) -> PathBuf {
        self.dir.join("state").join(format!("{vbox}.json"))
    }

    pub fn kv(&self, vbox: &Uuid) -> BTreeMap<String, String> {
        std::fs::read_to_string(self.kv_path(vbox))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn set_kv(&self, vbox: &Uuid, key: &str, value: Option<&str>) {
        let mut m = self.kv(vbox);
        match value {
            Some(v) => {
                m.insert(key.to_string(), v.to_string());
            }
            None => {
                m.remove(key);
            }
        }
        let p = self.kv_path(vbox);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, serde_json::to_string_pretty(&m).unwrap_or_default());
    }
}

pub fn parse_uuid(s: &str) -> Option<Uuid> {
    let t = s.trim().trim_start_matches('{').trim_end_matches('}');
    if t.len() != 36 {
        return None;
    }
    Uuid::parse_str(t).ok()
}

pub fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A path typed on the command line, made absolute.
pub fn abs(p: &str) -> PathBuf {
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        std::env::current_dir().unwrap_or_default().join(pb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_survive_a_reopen() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open_at(d.path().to_path_buf()).unwrap();
        let m = Machine { name: "web one".into(), ..Machine::default() };
        let p = d.path().join("vms/web one/web one.vbox");
        s.save_machine(&m, &p).unwrap();
        s.register(m.uuid, &p).unwrap();
        let s = Store::open_at(d.path().to_path_buf()).unwrap();
        let (back, _) = s.find("web one").unwrap();
        assert_eq!(back.uuid, m.uuid);
        assert_eq!(s.find(&format!("{{{}}}", m.uuid)).unwrap().0.name, "web one");
        assert!(s.find("nope").is_err());
    }
}
