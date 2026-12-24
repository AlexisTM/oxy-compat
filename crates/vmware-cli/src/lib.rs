// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Shared parts of `vmrun`, `ovftool` and `vmware-vdiskmanager`: where the
//! `.vmx` to engine machine registry lives, and keeping an engine machine
//! in step with its `.vmx`.

use std::path::{Path, PathBuf};

use oxy_client::{Code, Error as OxyError, Oxy};
use oxy_vmware::{VmxFile, translate};
use serde_json::{Value, json};

pub mod disks;

#[derive(Debug)]
pub struct Failure(pub String);

impl From<OxyError> for Failure {
    fn from(e: OxyError) -> Self {
        match e.advice() {
            Some(a) => Failure(format!("{}\n{a}", e.message)),
            None => Failure(e.message),
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure(e.to_string())
    }
}

pub type Res<T> = Result<T, Failure>;

pub fn fail<T>(msg: impl Into<String>) -> Res<T> {
    Err(Failure(msg.into()))
}

/// The tools' own directory: `OXY_VMWARE_HOME`, else `oxy-vmware` next to
/// the engine's `OXY_HOME`, else `$XDG_CONFIG_HOME/oxy-vmware`.
pub fn home() -> PathBuf {
    if let Some(p) = std::env::var_os("OXY_VMWARE_HOME") {
        return PathBuf::from(p);
    }
    if let Some(h) = std::env::var_os("OXY_HOME")
        && let Some(parent) = Path::new(&h).parent()
    {
        return parent.join("oxy-vmware");
    }
    let cfg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    cfg.join("oxy-vmware")
}

pub fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| {
        if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().map(|d| d.join(p)).unwrap_or_else(|_| p.to_path_buf()) }
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub vmx: PathBuf,
    pub machine: String,
    /// `.vmx` disk file per engine disk index at the last apply.
    pub applied: Vec<Option<String>>,
    /// Notes said for the `.vmx` as it is; only new ones are said again.
    pub notes: Vec<String>,
}

/// `machines.json`: which engine machine runs which `.vmx`.
pub struct Registry {
    path: PathBuf,
    pub entries: Vec<Entry>,
}

impl Registry {
    pub fn load() -> Registry {
        let path = home().join("machines.json");
        let list = |e: &Value, k: &str| e.get(k).and_then(Value::as_array).cloned().unwrap_or_default().into_iter();
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|e| {
                Some(Entry {
                    vmx: PathBuf::from(e.get("vmx")?.as_str()?),
                    machine: e.get("machine")?.as_str()?.to_string(),
                    applied: list(e, "applied").map(|x| x.as_str().map(str::to_string)).collect(),
                    notes: list(e, "notes").filter_map(|x| x.as_str().map(str::to_string)).collect(),
                })
            })
            .collect();
        Registry { path, entries }
    }

    pub fn save(&self) -> Res<()> {
        let v: Vec<Value> = self.entries.iter().map(|e| json!({"vmx": e.vmx, "machine": e.machine, "applied": e.applied, "notes": e.notes})).collect();
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        oxy_vmware::atomic_write(&self.path, serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())?;
        Ok(())
    }

    pub fn find(&self, vmx: &Path) -> Option<&Entry> {
        let c = canonical(vmx);
        self.entries.iter().find(|e| e.vmx == c)
    }

    pub fn by_machine(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.machine == name)
    }

    pub fn put(&mut self, e: Entry) {
        self.entries.retain(|x| x.vmx != e.vmx && x.machine != e.machine);
        self.entries.push(e);
    }

    pub fn remove(&mut self, vmx: &Path) -> Option<Entry> {
        let c = canonical(vmx);
        let i = self.entries.iter().position(|e| e.vmx == c)?;
        Some(self.entries.remove(i))
    }
}

/// Engine machine name for a `.vmx`: its display name, then a short hash of
/// its path so two machines with one display name do not collide.
pub fn machine_name(vmx: &Path, v: &VmxFile) -> String {
    let c = canonical(vmx);
    let base = v
        .get("displayName")
        .map(str::to_string)
        .unwrap_or_else(|| c.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let mut h: u32 = 0x811c_9dc5;
    for b in c.to_string_lossy().bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    let s = translate::sanitize(&base);
    let s: String = s.chars().take(56).collect();
    format!("{}-{:06x}", s.trim_end_matches('-'), h & 0xff_ffff)
}

pub struct Ctx {
    pub oxy: Oxy,
    pub reg: Registry,
    /// Notes went to standard error in this run.
    pub said: bool,
}

/// Engine state of a machine, `None` when it does not exist.
pub fn state_of(show: &Value) -> String {
    show.get("state").and_then(Value::as_str).unwrap_or("stopped").to_string()
}

impl Ctx {
    pub fn new() -> Ctx {
        Ctx { oxy: Oxy::default(), reg: Registry::load(), said: false }
    }

    pub fn show(&self, machine: &str) -> Res<Option<Value>> {
        match self.oxy.show(machine) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.is(Code::NotFound) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load_vmx(path: &Path) -> Res<VmxFile> {
        if !path.is_file() {
            return fail(format!("Cannot open VM: {}, The virtual machine cannot be found", path.display()));
        }
        Ok(VmxFile::load(path)?)
    }

    /// Engine machine of a known `.vmx`, without creating one.
    pub fn machine_of(&self, vmx: &Path) -> Option<String> {
        self.reg.find(vmx).map(|e| e.machine.clone())
    }

    /// The engine machine for `vmx`, created or brought in step with the
    /// file. What the engine replaces or lacks goes to stderr when the machine is created, and
    /// again for what a changed `.vmx` adds.
    pub fn ensure(&mut self, vmx: &Path) -> Res<String> {
        let vmx = canonical(vmx);
        let v = Ctx::load_vmx(&vmx)?;
        let prior = self.reg.find(&vmx).cloned();
        let name = prior.as_ref().map(|e| e.machine.clone()).unwrap_or_else(|| machine_name(&vmx, &v));
        let shown = self.show(&name)?;
        let mut tr = translate::to_engine(&v, &vmx, &name);
        let notes: Vec<String> = tr.notes.iter().map(|n| format!("{}: {}", n.key, n.message)).collect();
        if std::env::var_os("OXY_VMWARE_QUIET").is_none() {
            let said = prior.as_ref().filter(|_| shown.is_some()).map_or(&[][..], |e| &e.notes);
            for n in notes.iter().filter(|n| !said.contains(n)) {
                eprintln!("note: {n}");
                self.said = true;
            }
        }
        for (net, kind) in &tr.networks {
            let _ = self.oxy.run(&["net", "create", net, "--kind", kind]);
        }
        let running = shown.as_ref().map(state_of).is_some_and(|s| s != "stopped" && s != "failed");
        if let Some(show) = &shown {
            self.keep_engine_disks(show, prior.as_ref(), &mut tr);
        }
        if tr.os == "other" {
            let kind = if running { shown.as_ref().and_then(|s| s.get("os")).and_then(Value::as_str).map(str::to_string) } else { self.detected_kind(&tr) };
            if let Some(k) = kind.filter(|k| k != "other")
                && let Ok(mut t) = tr.toml.parse::<toml::Table>()
            {
                t.insert("os".into(), toml::Value::String(k.clone()));
                tr.toml = toml::to_string(&t).unwrap_or_default();
                tr.os = k;
            }
        }
        self.oxy.apply_toml(&tr.toml, running)?;
        if !running && let Some(show) = &shown {
            self.enroll_keys(&name, show)?;
        }
        let applied = tr.disks.iter().map(|d| d.file.as_ref().map(|f| f.to_string_lossy().to_string())).collect();
        self.reg.put(Entry { vmx: vmx.clone(), machine: name.clone(), applied, notes });
        self.reg.save()?;
        Ok(name)
    }

    /// Secure boot turned on for an installed guest: its variable store gets the engine's keys
    /// and keeps what is in it, where a start would make a store without keys again.
    fn enroll_keys(&self, name: &str, before: &Value) -> Res<()> {
        let secure = |v: &Value| v.pointer("/spec/boot/secure").and_then(Value::as_bool).unwrap_or(false);
        if secure(before) || before.get("uefi_store").and_then(Value::as_bool) != Some(true) || !secure(&self.oxy.show(name)?) {
            return Ok(());
        }
        let vars = self.oxy.run(&["uefi", "ls", name])?;
        if !vars.as_array().into_iter().flatten().any(|v| v.get("name").and_then(Value::as_str) == Some("PK")) {
            self.oxy.run(&["uefi", "enroll", name])?;
        }
        Ok(())
    }

    /// What the engine finds installed on the first hard disk, for a `.vmx`
    /// whose guest id names no system.
    fn detected_kind(&self, tr: &translate::Translation) -> Option<String> {
        let file = tr.disks.iter().filter(|d| !d.cdrom).min_by_key(|d| d.index)?.file.as_ref()?;
        let info = self.oxy.run(&["disk", "show", &file.to_string_lossy()]).ok()?;
        info.get("guest_kind").and_then(Value::as_str).map(str::to_string)
    }

    /// A disk whose `.vmx` file did not change since the last apply keeps
    /// the file the engine uses now (a snapshot overlay or a clone's copy).
    fn keep_engine_disks(&self, show: &Value, prior: Option<&Entry>, tr: &mut translate::Translation) {
        let Some(e) = show.get("spec").and_then(|s| s.get("disk")) else { return };
        let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
        let Some(disks) = t.get_mut("disk").and_then(|d| d.as_table_mut()) else { return };
        for (idx, d) in disks.iter_mut() {
            let Some(ours) = d.get("file").and_then(|f| f.as_str()).map(str::to_string) else { continue };
            let Some(theirs) = e.get(idx).and_then(|x| x.get("file")).and_then(Value::as_str) else { continue };
            if theirs == ours {
                continue;
            }
            let i: usize = idx.parse().unwrap_or(usize::MAX);
            let same = prior.and_then(|p| p.applied.get(i).cloned().flatten()).is_some_and(|a| a == ours);
            let layered = || {
                self.oxy.run(&["disk", "show", theirs]).ok().and_then(|info| info.get("layers").and_then(Value::as_array).cloned()).is_some_and(|ls| {
                    ls.iter().any(|l| l.get("path").and_then(Value::as_str).is_some_and(|p| canonical(Path::new(p)) == canonical(Path::new(&ours))))
                })
            };
            if (same || layered())
                && let Some(tb) = d.as_table_mut()
            {
                tb.insert("file".into(), toml::Value::String(theirs.to_string()));
            }
        }
        tr.toml = toml::to_string(&t).unwrap_or_default();
    }
}

impl Default for Ctx {
    fn default() -> Self {
        Ctx::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_error_carries_its_command_or_its_hint() {
        let mut e = OxyError::new(Code::Conflict, "m");
        assert_eq!(Failure::from(e.clone()).0, "m");
        e.hint = Some("stop it first".into());
        assert_eq!(Failure::from(e.clone()).0, "m\nhint: stop it first");
        e.fix_command = Some("oxy stop x".into());
        assert_eq!(Failure::from(e).0, "m\nrun: oxy stop x");
    }
}
