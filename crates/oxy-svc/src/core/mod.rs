// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The service core: VirtualBox's object model as the web service sees it,
//! kept in `vbox-cli`'s store (the same `VirtualBox.xml` and `.vbox` files
//! `VBoxManage` uses) and run on the oxy engine. Operations with a
//! `VBoxManage` counterpart run that command in-process, so both front ends
//! behave alike; the rest edits the model and pushes it to the engine.

pub mod error;
pub mod events;
pub mod media;
pub mod network;
pub mod progress;
pub mod state;
pub mod types;
pub mod util;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use oxy_client::Oxy;
use vbox_cli::store::Store;
use vbox_cli::{Captured, Cx};
use vbox_model::{DeviceType, GlobalConfig, Machine, Uuid};

pub use error::{Error, Result, ResultCode, api, bad_state, file_error, in_use, invalid_arg, io_err, not_found, vm_state};
pub use events::{Event, EventBus, NetChange, NetKind};
pub use network::*;
pub use progress::Progress;
pub use state::{LockType, MachineState, SessionState, StateDep};
pub use types::*;

/// Legacy autostart extra data keys, read and folded into the model on save.
pub mod machine {
    pub const LEGACY_AUTOSTART_KEY: &str = "oxybox/Autostart";
    pub const LEGACY_AUTOSTART_DELAY_KEY: &str = "oxybox/AutostartDelay";
    pub const LEGACY_AUTOSTOP_KEY: &str = "oxybox/Autostop";

    /// Moves the legacy keys into `m.autostart`; true when something moved.
    pub fn migrate_legacy_autostart(m: &mut vbox_model::Machine) -> bool {
        let mut moved = false;
        if let Some(v) = m.extra_data.remove(LEGACY_AUTOSTART_KEY) {
            m.autostart.enabled = matches!(v.as_str(), "1" | "true" | "on" | "yes");
            moved = true;
        }
        if let Some(v) = m.extra_data.remove(LEGACY_AUTOSTART_DELAY_KEY) {
            m.autostart.delay = v.parse().unwrap_or(0);
            moved = true;
        }
        if let Some(v) = m.extra_data.remove(LEGACY_AUTOSTOP_KEY) {
            if let Ok(t) = vbox_model::machine::AutostopType::parse_ci(&v) {
                m.autostart.autostop = t;
            }
            moved = true;
        }
        moved
    }
}

/// How a machine's settings are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFormat {
    Vbox,
}

impl SettingsFormat {
    pub fn extension(self) -> &'static str {
        "vbox"
    }

    pub fn of_path(_: &Path) -> SettingsFormat {
        SettingsFormat::Vbox
    }
}

/// `oxy disk` variants by their VirtualBox names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Dynamic,
    Fixed,
    Split2gDynamic,
    Split2gFixed,
    StreamOptimized,
}

impl Variant {
    /// `VBoxManage --variant` text.
    pub fn vbm(self) -> &'static str {
        match self {
            Variant::Dynamic => "Standard",
            Variant::Fixed => "Fixed",
            Variant::Split2gDynamic => "Split2G",
            Variant::Split2gFixed => "Split2G,Fixed",
            Variant::StreamOptimized => "Stream",
        }
    }

    /// The engine's variant name of an image layer.
    pub fn from_engine(s: &str) -> Variant {
        match s {
            "fixed" => Variant::Fixed,
            "stream" => Variant::StreamOptimized,
            "split2g" => Variant::Split2gDynamic,
            "split2g-fixed" => Variant::Split2gFixed,
            _ => Variant::Dynamic,
        }
    }
}

pub type Password = vbox_settings::Password;

#[derive(Default)]
struct Rt {
    /// Transient states during an operation, over the engine's state.
    states: HashMap<Uuid, MachineState>,
    /// Last state reported, to fire state change events once.
    seen: HashMap<Uuid, MachineState>,
    sessions: HashMap<Uuid, SessionRec>,
    next_session: u64,
    /// Machines whose last start failed before the guest ran: powered off, not aborted.
    failed_start: std::collections::HashSet<Uuid>,
}

struct SessionRec {
    id: u64,
    kind: LockType,
    shared: u32,
}

pub struct Core {
    cx: Mutex<Cx>,
    rt: Mutex<Rt>,
    events: EventBus,
    net: Mutex<network::NetRuntime>,
    host_net: Mutex<Option<Arc<dyn network::HostNet>>>,
}

/// An open session on a machine. Dropping it unlocks.
pub struct Session {
    core: Arc<Core>,
    machine: Uuid,
    kind: LockType,
    id: u64,
    owner: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("machine", &self.machine).field("kind", &self.kind).finish()
    }
}

impl Session {
    pub fn machine(&self) -> Uuid {
        self.machine
    }

    pub fn lock_type(&self) -> LockType {
        self.kind
    }

    pub fn owns_lock(&self) -> bool {
        self.owner
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    pub fn modify(&self, f: impl FnOnce(&mut Machine) -> Result<()>) -> Result<()> {
        self.core.modify_machine(&self.machine, f)
    }

    /// Turns a write session into the session of a running VM.
    pub fn become_vm(&mut self) {
        self.kind = LockType::Vm;
        if let Some(s) = self.core.rt().sessions.get_mut(&self.machine)
            && s.id == self.id
        {
            s.kind = LockType::Vm;
        }
    }

    pub fn unlock(mut self) -> Result<()> {
        self.release();
        Ok(())
    }

    fn release(&mut self) {
        if self.id == 0 {
            return;
        }
        let id = std::mem::replace(&mut self.id, 0);
        let mut rt = self.core.rt();
        let gone = match rt.sessions.get_mut(&self.machine) {
            Some(s) if !self.owner => {
                s.shared = s.shared.saturating_sub(1);
                false
            }
            Some(s) => s.id == id,
            None => false,
        };
        if gone {
            rt.sessions.remove(&self.machine);
            drop(rt);
            self.core.events.fire(Event::SessionStateChanged { machine: self.machine, state: SessionState::Unlocked });
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.release();
    }
}

fn engine_state(s: &MachineState) -> bool {
    matches!(s, MachineState::Running | MachineState::Paused | MachineState::Stuck)
}

fn from_persisted(p: vbox_model::MachineState) -> MachineState {
    use vbox_model::MachineState as P;
    match p {
        P::Running => MachineState::Running,
        P::Paused => MachineState::Paused,
        P::Stuck => MachineState::Stuck,
        P::Saved => MachineState::Saved,
        P::AbortedSaved => MachineState::AbortedSaved,
        P::Aborted => MachineState::Aborted,
        P::Teleported => MachineState::Teleported,
        P::PoweredOff => MachineState::PoweredOff,
    }
}

/// The VirtualBox result code and message of a failed `VBoxManage` run.
fn vbm_error(c: &Captured) -> Error {
    let mut code = ResultCode::Fail;
    let mut msg = String::new();
    for l in c.stderr.lines() {
        let Some(l) = l.strip_prefix("VBoxManage: error: ").map(str::trim) else { continue };
        if let Some(rest) = l.strip_prefix("Details: code ") {
            code = ResultCode::from_name(rest.split_whitespace().next().unwrap_or(""));
        } else if !l.is_empty() && !l.starts_with("Context:") && msg.is_empty() {
            msg = l.to_string();
        }
    }
    if c.exit == 2 && code == ResultCode::Fail {
        code = ResultCode::InvalidArg;
    }
    if msg.is_empty() {
        msg = c.stdout.trim().to_string();
    }
    api(code, msg)
}

impl Core {
    /// A core on the store in `dir` with `oxy`.
    pub fn open_at(dir: PathBuf, oxy: Oxy) -> Result<Arc<Core>> {
        let mut store = Store::open_at(dir).map_err(Error::from)?;
        store.password_file = None;
        store.passwords.clear();
        Core::from_store(store, oxy)
    }

    fn from_store(store: Store, oxy: Oxy) -> Result<Arc<Core>> {
        let globals = vbox_manage::GlobalOptions::default();
        let mut cx = Cx::new(store, oxy, globals, "VBoxManage".into());
        // Left for `VBoxManage` to say to a person.
        cx.notes = false;
        Ok(Arc::new(Core { cx: Mutex::new(cx), rt: Mutex::new(Rt::default()), events: EventBus::default(), net: Mutex::default(), host_net: Mutex::new(None) }))
    }

    /// The store `VBoxManage` uses, and `oxy` as it finds it.
    pub fn open_default() -> Result<Arc<Core>> {
        let store = Store::open().map_err(Error::from)?;
        Core::from_store(store, Oxy::default())
    }

    fn cx(&self) -> MutexGuard<'_, Cx> {
        self.cx.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rt(&self) -> MutexGuard<'_, Rt> {
        self.rt.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    /// Engine environment for every `oxy` call (tests set the simulated runtime's knobs).
    pub fn set_engine_env(&self, key: &str, value: &str) {
        let mut cx = self.cx();
        let oxy = std::mem::take(&mut cx.oxy);
        cx.oxy = oxy.with_env(key, value);
    }

    pub fn oxy(&self) -> Oxy {
        self.cx().oxy.clone()
    }

    /// Runs one `VBoxManage` command line in-process.
    pub fn vbm(&self, args: &[&str]) -> Result<String> {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let c = vbox_cli::run_captured(&mut self.cx(), &a);
        if c.exit != 0 {
            return Err(vbm_error(&c));
        }
        Ok(c.stdout)
    }

    // Global settings.

    pub fn global_config(&self) -> Result<GlobalConfig> {
        Ok(self.cx().store.cfg().clone())
    }

    pub fn modify_global(&self, f: impl FnOnce(&mut GlobalConfig) -> Result<()>) -> Result<()> {
        let mut cx = self.cx();
        let mut g = cx.store.cfg().clone();
        f(&mut g)?;
        *cx.store.cfg_mut() = g;
        cx.store.save_global().map_err(Error::from)
    }

    pub fn global_extra_data(&self, key: &str) -> Result<Option<String>> {
        Ok(self.cx().store.cfg().extra_data.get(key).cloned())
    }

    pub fn set_global_extra_data(&self, key: &str, value: &str) -> Result<()> {
        util::check_name(key, "Extra data key")?;
        self.modify_global(|g| {
            if value.is_empty() {
                g.extra_data.remove(key);
            } else {
                g.extra_data.insert(key.to_string(), value.to_string());
            }
            Ok(())
        })?;
        self.events.fire(Event::ExtraDataChanged { machine: None, key: key.into(), value: value.into() });
        Ok(())
    }

    pub fn default_machine_folder(&self) -> Result<PathBuf> {
        Ok(self.cx().store.machine_folder())
    }

    pub fn set_default_machine_folder(&self, p: &Path) -> Result<()> {
        self.modify_global(|g| {
            g.system_properties.default_machine_folder = p.to_string_lossy().into_owned();
            Ok(())
        })
    }

    // Machines.

    pub fn machines(&self) -> Result<Vec<Uuid>> {
        Ok(self.cx().store.entries().iter().map(|e| e.uuid).collect())
    }

    fn load(cx: &Cx, id: &Uuid) -> Result<(Machine, PathBuf)> {
        let path = cx.store.settings_of(id).ok_or_else(|| not_found(format!("Could not find a registered machine with UUID {{{id}}}")))?;
        let m = cx.store.load_machine(&path).map_err(Error::from)?;
        Ok((m, path))
    }

    pub fn find_machine(&self, name_or_id: &str) -> Result<Uuid> {
        let cx = self.cx();
        if let Some(u) = util::parse_uuid(name_or_id) {
            return cx.store.settings_of(&u).map(|_| u).ok_or_else(|| not_found(format!("Could not find a registered machine with UUID {{{u}}}")));
        }
        cx.store.find(name_or_id).map(|(m, _)| m.uuid).map_err(|_| not_found(format!("Could not find a registered machine named '{name_or_id}'")))
    }

    /// The machine with the engine's view folded in.
    pub fn machine_info(&self, id: &Uuid) -> Result<MachineInfo> {
        let (vm, state) = {
            let cx = self.cx();
            let path = cx.store.settings_of(id).ok_or_else(|| not_found(format!("Could not find a registered machine with UUID {{{id}}}")))?;
            let (m, path) = match cx.store.load_machine(&path) {
                Ok(m) => (m, path),
                Err(e) => {
                    let engine = cx
                        .engine_of(id)
                        .map(|x| x.1)
                        .and_then(|v| v.get("state").and_then(serde_json::Value::as_str).map(vbox_cli::translate::vbox_state))
                        .map(from_persisted)
                        .unwrap_or(MachineState::PoweredOff);
                    let state = self.rt().states.get(id).copied().unwrap_or(engine);
                    let session = self.session_info(id);
                    let m = Machine {
                        uuid: *id,
                        name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                        ..Machine::default()
                    };
                    return Ok(MachineInfo {
                        uuid: *id,
                        name: m.name.clone(),
                        settings_file: path,
                        format: SettingsFormat::Vbox,
                        accessible: false,
                        access_error: Some(e.message),
                        state,
                        session_state: if session.is_some() { SessionState::Locked } else { SessionState::Unlocked },
                        session,
                        machine: m,
                    });
                }
            };
            let mut vm = cx.attach_engine(m, path);
            vm.m.media = cx.store.cfg().media.clone();
            let st = from_persisted(vm.m.state);
            (vm, st)
        };
        let state = self.effective_state(id, state);
        let session = self.session_info(id);
        let session_state = if session.is_some() { SessionState::Locked } else { SessionState::Unlocked };
        Ok(MachineInfo {
            uuid: *id,
            name: vm.m.name.clone(),
            settings_file: vm.path.clone(),
            format: SettingsFormat::Vbox,
            accessible: true,
            access_error: None,
            state,
            session_state,
            session,
            machine: vm.m,
        })
    }

    fn effective_state(&self, id: &Uuid, engine: MachineState) -> MachineState {
        let mut rt = self.rt();
        if let Some(s) = rt.states.get(id) {
            return *s;
        }
        let engine = if engine == MachineState::Aborted && rt.failed_start.contains(id) { MachineState::PoweredOff } else { engine };
        let prev = rt.seen.insert(*id, engine);
        drop(rt);
        if prev.is_some_and(|p| p != engine) {
            self.events.fire(Event::MachineStateChanged { machine: *id, state: engine });
            if !engine_state(&engine) {
                self.end_vm_session(id);
            }
        }
        engine
    }

    pub fn machine_state(&self, id: &Uuid) -> Result<MachineState> {
        Ok(self.machine_info(id)?.state)
    }

    fn set_transient(&self, id: &Uuid, s: Option<MachineState>) {
        let mut rt = self.rt();
        match s {
            Some(s) => {
                rt.states.insert(*id, s);
                rt.seen.insert(*id, s);
            }
            None => {
                rt.states.remove(id);
            }
        }
        drop(rt);
        if let Some(s) = s {
            self.events.fire(Event::MachineStateChanged { machine: *id, state: s });
        }
    }

    /// Records the final state of an operation and fires its event.
    fn settle(&self, id: &Uuid, s: MachineState) {
        let mut rt = self.rt();
        rt.states.remove(id);
        rt.seen.insert(*id, s);
        drop(rt);
        self.events.fire(Event::MachineStateChanged { machine: *id, state: s });
    }

    /// Edits a registered machine, writes its `.vbox` and pushes it to the engine.
    pub fn modify_machine(&self, id: &Uuid, f: impl FnOnce(&mut Machine) -> Result<()>) -> Result<()> {
        let mut cx = self.cx();
        let (mut m, path) = Core::load(&cx, id)?;
        f(&mut m)?;
        machine::migrate_legacy_autostart(&mut m);
        cx.store.save_machine(&m, &path).map_err(Error::from)?;
        let mut vm = cx.attach_engine(m.clone(), path);
        let state = vm.m.state;
        vm.m = m;
        vm.m.state = state;
        if !vm.is_running() {
            cx.push(&mut vm).map_err(Error::from)?;
        }
        drop(cx);
        self.events.fire(Event::MachineDataChanged { machine: *id });
        Ok(())
    }

    /// Replaces a machine's settings with `m` (the session machine's `saveSettings`).
    pub fn save_machine(&self, m: &Machine) -> Result<()> {
        let pending = m.clone();
        self.modify_machine(&m.uuid, move |cur| {
            let keep_snap = cur.snapshot.clone();
            let keep_current = cur.current_snapshot;
            *cur = pending;
            cur.snapshot = keep_snap;
            cur.current_snapshot = keep_current;
            Ok(())
        })
    }

    pub fn extra_data(&self, id: &Uuid, key: &str) -> Result<Option<String>> {
        let cx = self.cx();
        Ok(Core::load(&cx, id)?.0.extra_data.get(key).cloned())
    }

    pub fn set_extra_data(&self, id: &Uuid, key: &str, value: &str) -> Result<()> {
        util::check_name(key, "Extra data key")?;
        let (k, v) = (key.to_string(), value.to_string());
        self.modify_machine(id, |m| {
            if v.is_empty() {
                m.extra_data.remove(&k);
            } else {
                m.extra_data.insert(k.clone(), v.clone());
            }
            Ok(())
        })?;
        self.events.fire(Event::ExtraDataChanged { machine: Some(*id), key: key.into(), value: value.into() });
        Ok(())
    }

    /// Settings file of a new machine, as `createvm` lays it out.
    pub fn compose_settings_path(&self, name: &str, groups: &[String], base: Option<&Path>) -> PathBuf {
        let cx = self.cx();
        let base = base.map(Path::to_path_buf).unwrap_or_else(|| cx.store.machine_folder());
        let group = groups.first().map(|g| g.trim_start_matches('/').to_string()).filter(|g| !g.is_empty());
        let dir = match group {
            Some(g) => base.join(g),
            None => base,
        };
        let file = util::sanitise_machine_filename(name);
        dir.join(&file).join(format!("{file}.vbox"))
    }

    /// A new machine in memory with VirtualBox's defaults for its OS type, not saved.
    pub fn new_machine(&self, opts: &CreateVm) -> Result<(Machine, PathBuf)> {
        util::check_name(&opts.name, "Machine")?;
        let path = match &opts.settings_file {
            Some(p) => p.clone(),
            None => self.compose_settings_path(&opts.name, &opts.groups, opts.base_folder.as_deref()),
        };
        let os = opts.os_type.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Other".into());
        let mut m = Machine::new(opts.name.clone(), &os, vbox_model::HardwareProfile::Compat);
        if !opts.default_hardware {
            m.hardware.storage_controllers.clear();
            m.hardware.memory = Default::default();
        }
        if let Some(u) = opts.uuid {
            m.uuid = u;
        }
        m.groups = if opts.groups.is_empty() { vec!["/".into()] } else { opts.groups.clone() };
        Ok((m, path))
    }

    /// Writes a new machine's file (and registers it when asked).
    pub fn write_new_machine(&self, m: &Machine, path: &Path, register: bool) -> Result<()> {
        let mut cx = self.cx();
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(io_err(d))?;
        }
        cx.store.save_machine(m, path).map_err(Error::from)?;
        if register {
            if cx.store.settings_of(&m.uuid).is_some() {
                return Err(api(ResultCode::FileError, format!("A machine with UUID {{{}}} is already registered", m.uuid)));
            }
            if cx.store.entries().iter().any(|e| cx.store.load_machine(Path::new(&e.settings_file)).is_ok_and(|x| x.name == m.name)) {
                return Err(api(ResultCode::FileError, format!("A machine named '{}' is already registered", m.name)));
            }
            cx.store.register(m.uuid, path).map_err(Error::from)?;
            let mut vm = cx.attach_engine(m.clone(), path.to_path_buf());
            cx.push(&mut vm).map_err(Error::from)?;
            drop(cx);
            self.events.fire(Event::MachineRegistered { machine: m.uuid, registered: true });
        }
        Ok(())
    }

    pub fn create_vm(&self, opts: &CreateVm) -> Result<(Uuid, PathBuf)> {
        let (m, path) = self.new_machine(opts)?;
        if path.exists() {
            return Err(file_error(format!("Machine settings file '{}' already exists", path.display())));
        }
        self.write_new_machine(&m, &path, opts.register)?;
        Ok((m.uuid, path))
    }

    pub fn register_vm(&self, settings: &Path) -> Result<Uuid> {
        let out = self.vbm(&["registervm", &settings.to_string_lossy()])?;
        let _ = out;
        let m = self.cx().store.load_machine(settings).map_err(Error::from)?;
        self.events.fire(Event::MachineRegistered { machine: m.uuid, registered: true });
        Ok(m.uuid)
    }

    pub fn unregister_machine(&self, id: &Uuid, mode: CleanupMode) -> Result<Unregistered> {
        if self.rt().sessions.contains_key(id) {
            return Err(vm_state("Cannot unregister the machine because it is locked by a session"));
        }
        let info = self.machine_info(id)?;
        if engine_state(&info.state) {
            return Err(vm_state(format!("Cannot unregister the machine '{}' while it is {}", info.name, info.state.as_str())));
        }
        let m = &info.machine;
        let mut media = Vec::new();
        if mode != CleanupMode::UnregisterOnly {
            for c in &m.hardware.storage_controllers {
                for a in &c.attachments {
                    let Some(u) = a.medium else { continue };
                    let keep = match mode {
                        CleanupMode::DetachAllReturnHardDisksOnly => a.kind == DeviceType::HardDisk,
                        CleanupMode::DetachAllReturnNone => false,
                        _ => true,
                    };
                    if keep && let Some(loc) = self.cx().store.location(m, &u) {
                        media.push(DetachedMedium { uuid: u, location: PathBuf::from(loc), device: a.kind });
                    }
                }
            }
        }
        let path = info.settings_file.clone();
        {
            let mut cx = self.cx();
            if let Some(l) = cx.link_of(id) {
                let _ = cx.oxy.run(&["rm", &l.engine_uuid, "--force"]);
            }
            cx.store.unregister(id).map_err(Error::from)?;
        }
        self.events.fire(Event::MachineRegistered { machine: *id, registered: false });
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let snapshot_folder = dir.join(if m.snapshot_folder.is_empty() { "Snapshots" } else { &m.snapshot_folder });
        let files = ["nvram", "vbox-prev", "vbox-tmp", "uefi-keys.json", "uefi-vars.fd"].iter().map(|e| path.with_extension(e)).filter(|p| p.exists()).collect();
        Ok(Unregistered { uuid: *id, name: m.name.clone(), settings_file: path, media, files, snapshot_folder })
    }

    pub fn delete_config(&self, un: &Unregistered, progress: &Progress) -> Result<()> {
        let res = (|| -> Result<()> {
            for d in &un.media {
                if d.device == DeviceType::HardDisk {
                    let _ = self.vbm(&["closemedium", "disk", &d.uuid.to_string(), "--delete"]);
                    let _ = std::fs::remove_file(&d.location);
                }
            }
            for f in &un.files {
                let _ = std::fs::remove_file(f);
            }
            util::remove_file_quiet(&un.settings_file)?;
            let _ = std::fs::remove_dir(&un.snapshot_folder);
            if let Some(dir) = un.settings_file.parent() {
                let logs = dir.join("Logs");
                let _ = std::fs::remove_dir_all(logs);
                let _ = std::fs::remove_dir(dir);
            }
            Ok(())
        })();
        progress.complete(&res);
        res
    }

    // Sessions.

    pub fn session_info(&self, id: &Uuid) -> Option<SessionInfo> {
        self.rt().sessions.get(id).map(|s| SessionInfo { pid: std::process::id(), lock_type: s.kind, state: None, local: true })
    }

    pub fn session_state(&self, id: &Uuid) -> Result<SessionState> {
        Ok(if self.rt().sessions.contains_key(id) { SessionState::Locked } else { SessionState::Unlocked })
    }

    pub fn lock_machine(self: &Arc<Self>, id: &Uuid, kind: LockType) -> Result<Session> {
        let info = self.machine_info(id)?;
        let mut rt = self.rt();
        rt.next_session += 1;
        let sid = rt.next_session;
        let (eff, owner) = match (rt.sessions.get_mut(id), kind) {
            (None, LockType::Shared) if engine_state(&info.state) => {
                rt.sessions.insert(*id, SessionRec { id: sid, kind: LockType::Vm, shared: 1 });
                (LockType::Shared, false)
            }
            (None, k) => {
                rt.sessions.insert(*id, SessionRec { id: sid, kind: if k == LockType::Shared { LockType::Write } else { k }, shared: 0 });
                (if k == LockType::Shared { LockType::Write } else { k }, true)
            }
            (Some(s), LockType::Shared) => {
                s.shared += 1;
                (LockType::Shared, false)
            }
            (Some(_), _) => return Err(vm_state(format!("The machine '{}' is already locked by a session (or being locked or unlocked)", info.name))),
        };
        drop(rt);
        if owner {
            self.events.fire(Event::SessionStateChanged { machine: *id, state: SessionState::Locked });
        }
        Ok(Session { core: self.clone(), machine: *id, kind: eff, id: sid, owner })
    }

    fn end_vm_session(&self, id: &Uuid) {
        {
            let mut cx = self.cx();
            if let Some(p) = cx.store.settings_of(id)
                && let Ok(t) = std::fs::read_to_string(&p)
                && let Ok(Some(h)) = vbox_settings::encryption_header(&t)
            {
                cx.store.held.remove(&h.key_id);
            }
        }
        let _ = self.write(|st| {
            st.release_vm_networks(*id);
            Ok(())
        });
        let mut rt = self.rt();
        let ended = rt.sessions.get(id).is_some_and(|s| s.kind == LockType::Vm);
        if ended {
            rt.sessions.remove(id);
        }
        drop(rt);
        if ended {
            self.events.fire(Event::SessionStateChanged { machine: *id, state: SessionState::Unlocked });
        }
    }

    /// Polls the engine for machines that stopped on their own.
    pub fn poll_vms(&self) -> Result<Vec<Uuid>> {
        let ids: Vec<Uuid> = self.rt().sessions.iter().filter(|(_, s)| s.kind == LockType::Vm).map(|(u, _)| *u).collect();
        let mut ended = Vec::new();
        for id in ids {
            if self.rt().states.contains_key(&id) {
                continue;
            }
            if let Ok(i) = self.machine_info(&id)
                && !engine_state(&i.state)
            {
                ended.push(id);
            }
        }
        Ok(ended)
    }

    // Running machines.

    fn engine_ref(&self, id: &Uuid) -> Result<String> {
        self.cx().link_of(id).map(|l| l.engine_uuid).ok_or_else(|| vm_state("The machine is not running"))
    }

    fn require(&self, id: &Uuid, allowed: &[MachineState], what: &str) -> Result<MachineState> {
        let s = self.machine_state(id)?;
        if allowed.contains(&s) {
            Ok(s)
        } else {
            Err(vm_state(format!("Invalid machine state: {} (must be {what})", s.as_str())))
        }
    }

    /// `launchVMProcess`: start through `VBoxManage startvm`, so stored guest
    /// properties and the engine apply happen as they do there.
    pub fn start_vm(&self, id: &Uuid, opts: StartOptions) -> Result<()> {
        let from = self.require(id, &[MachineState::PoweredOff, MachineState::Saved, MachineState::Aborted, MachineState::AbortedSaved, MachineState::Teleported], "PoweredOff, Saved or Aborted")?;
        self.set_transient(id, Some(if from.has_saved_state() { MachineState::Restoring } else { MachineState::Starting }));
        let r = self.vbm(&["startvm", &id.to_string(), "--type", "headless"]);
        let r = r.and_then(|_| if opts.paused { self.oxy_on(id, &["pause"]) } else { Ok(()) });
        match &r {
            Ok(()) => {
                self.rt().failed_start.remove(id);
                let mut cx = self.cx();
                if let Some(p) = cx.store.settings_of(id)
                    && let Ok(t) = std::fs::read_to_string(&p)
                    && let Ok(Some(h)) = vbox_settings::encryption_header(&t)
                    && let Some(pw) = cx.store.passwords.get(&h.key_id).cloned()
                {
                    cx.store.held.insert(h.key_id, pw);
                }
                drop(cx);
                let _ = self.write(|st| {
                    st.acquire_vm_networks(*id);
                    Ok(())
                });
                self.settle(id, if opts.paused { MachineState::Paused } else { MachineState::Running })
            }
            Err(_) => {
                self.rt().failed_start.insert(*id);
                self.settle(id, from)
            }
        }
        r.map_err(|e| match e {
            Error::Api { code: ResultCode::Fail, message } => api(ResultCode::VmError, message),
            e => e,
        })
    }

    fn oxy_on(&self, id: &Uuid, verb: &[&str]) -> Result<()> {
        let e = self.engine_ref(id)?;
        let mut a: Vec<&str> = vec![verb[0], e.as_str()];
        a.extend_from_slice(&verb[1..]);
        self.cx().oxy.run(&a)?;
        Ok(())
    }

    pub fn pause_vm(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Running], "Running")?;
        self.oxy_on(id, &["pause"])?;
        self.settle(id, MachineState::Paused);
        Ok(())
    }

    pub fn resume_vm(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Paused], "Paused")?;
        self.oxy_on(id, &["resume"])?;
        self.settle(id, MachineState::Running);
        Ok(())
    }

    pub fn reset_vm(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Running, MachineState::Paused, MachineState::Stuck], "Running, Paused or Stuck")?;
        self.vbm(&["controlvm", &id.to_string(), "reset"])?;
        Ok(())
    }

    /// Host USB devices as `VBoxManage list usbhost` sees them.
    pub fn host_usb_devices(&self) -> Vec<vbox_manage::output::list::HostUsbDevice> {
        vbox_cli::usb::host_devices(&self.cx())
    }

    /// The host USB devices a machine holds now.
    pub fn machine_usb_devices(&self, id: &Uuid) -> Vec<vbox_manage::output::list::HostUsbDevice> {
        let spec = self.oxy().show(&id.to_string()).ok().and_then(|v| v.get("spec").and_then(|s| s.get("usb")).cloned()).unwrap_or_default();
        let held: Vec<String> = spec.as_object().into_iter().flatten().filter_map(|(_, v)| v.get("host").and_then(serde_json::Value::as_str).map(str::to_string)).collect();
        self.host_usb_devices()
            .into_iter()
            .filter(|d| held.iter().any(|h| *h == d.address || *h == format!("{:04x}:{:04x}", d.vendor_id, d.product_id)))
            .collect()
    }

    /// Gives a host USB device (by UUID or address) to a running machine, or takes it back.
    pub fn usb_attach(&self, id: &Uuid, device: &str, attach: bool) -> Result<()> {
        self.require(id, &[MachineState::Running, MachineState::Paused], "Running or Paused")?;
        self.vbm(&["controlvm", &id.to_string(), if attach { "usbattach" } else { "usbdetach" }, device])?;
        Ok(())
    }

    pub fn power_button(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Running], "Running")?;
        self.vbm(&["controlvm", &id.to_string(), "acpipowerbutton"])?;
        Ok(())
    }

    pub fn sleep_button(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Running], "Running")?;
        self.vbm(&["controlvm", &id.to_string(), "acpisleepbutton"])?;
        Ok(())
    }

    pub fn power_off_vm(&self, id: &Uuid) -> Result<()> {
        self.require(id, &[MachineState::Running, MachineState::Paused, MachineState::Stuck], "Running, Paused or Stuck")?;
        self.set_transient(id, Some(MachineState::Stopping));
        let r = self.vbm(&["controlvm", &id.to_string(), "poweroff"]);
        self.settle(id, if r.is_ok() { MachineState::PoweredOff } else { MachineState::Running });
        if r.is_ok() {
            self.end_vm_session(id);
        }
        r.map(drop)
    }

    pub fn save_state(&self, id: &Uuid, progress: &Progress) -> Result<()> {
        let res = (|| {
            self.require(id, &[MachineState::Running, MachineState::Paused], "Running or Paused")?;
            self.set_transient(id, Some(MachineState::Saving));
            let r = self.vbm(&["controlvm", &id.to_string(), "savestate"]);
            self.settle(id, if r.is_ok() { MachineState::Saved } else { MachineState::Running });
            if r.is_ok() {
                self.end_vm_session(id);
            }
            r.map(drop)
        })();
        progress.complete(&res);
        res
    }

    pub fn discard_saved_state(&self, id: &Uuid, _delete_file: bool) -> Result<()> {
        self.require(id, &[MachineState::Saved, MachineState::AbortedSaved], "Saved")?;
        self.vbm(&["discardstate", &id.to_string()])?;
        self.settle(id, MachineState::PoweredOff);
        Ok(())
    }

    // Guest properties.

    pub fn guest_property(&self, id: &Uuid, name: &str) -> Result<Option<vbox_model::GuestProperty>> {
        let out = self.vbm(&["guestproperty", "get", &id.to_string(), name, "--verbose"]);
        let Ok(out) = out else { return Ok(None) };
        let mut p = vbox_model::GuestProperty { name: name.to_string(), ..Default::default() };
        for l in out.lines() {
            if let Some(v) = l.strip_prefix("Value: ") {
                p.value = v.to_string();
            } else if let Some(v) = l.strip_prefix("Timestamp: ") {
                p.timestamp = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = l.strip_prefix("Flags: ") {
                p.flags = v.to_string();
            }
        }
        Ok((!out.starts_with("No value set")).then_some(p))
    }

    pub fn set_guest_property(&self, id: &Uuid, name: &str, value: &str, flags: Option<&str>) -> Result<()> {
        let ids = id.to_string();
        let mut a = vec!["guestproperty", "set", ids.as_str(), name, value];
        if let Some(f) = flags.filter(|f| !f.is_empty()) {
            a.push("--flags");
            a.push(f);
        }
        self.vbm(&a)?;
        self.events.fire(Event::GuestPropertyChanged { machine: *id, name: name.into(), value: value.into(), flags: flags.unwrap_or("").into(), deleted: false });
        Ok(())
    }

    pub fn delete_guest_property(&self, id: &Uuid, name: &str) -> Result<()> {
        self.vbm(&["guestproperty", "delete", &id.to_string(), name])?;
        self.events.fire(Event::GuestPropertyChanged { machine: *id, name: name.into(), value: String::new(), flags: String::new(), deleted: true });
        Ok(())
    }

    pub fn enumerate_guest_properties(&self, id: &Uuid, patterns: &str) -> Result<Vec<vbox_model::GuestProperty>> {
        let ids = id.to_string();
        let mut a = vec!["guestproperty", "enumerate", ids.as_str(), "--no-timestamp", "--no-flags"];
        if !patterns.is_empty() {
            a.push(patterns);
        }
        let out = self.vbm(&a)?;
        let mut v = Vec::new();
        for l in out.lines() {
            if let Some((n, val)) = l.trim().split_once(" = '") {
                v.push(vbox_model::GuestProperty { name: n.trim().to_string(), value: val.trim_end_matches('\'').to_string(), ..Default::default() });
            }
        }
        Ok(v)
    }

    // Snapshots.

    pub fn snapshot_tree(&self, id: &Uuid) -> Result<Option<SnapshotInfo>> {
        let m = self.machine_info(id)?.machine;
        fn tree(s: &vbox_model::Snapshot, cur: Option<Uuid>) -> SnapshotInfo {
            SnapshotInfo {
                uuid: s.uuid,
                name: s.name.clone(),
                description: s.description.clone(),
                timestamp: s.timestamp.clone(),
                online: !s.state_file.is_empty(),
                current: Some(s.uuid) == cur,
                children: s.children.iter().map(|c| tree(c, cur)).collect(),
            }
        }
        Ok(m.snapshot.as_deref().map(|s| tree(s, m.current_snapshot)))
    }

    pub fn find_snapshot(&self, id: &Uuid, name_or_id: &str) -> Result<Uuid> {
        let tree = self.snapshot_tree(id)?;
        fn find(s: &SnapshotInfo, k: &str, u: Option<Uuid>) -> Option<Uuid> {
            if Some(s.uuid) == u || s.name == k {
                return Some(s.uuid);
            }
            s.children.iter().find_map(|c| find(c, k, u))
        }
        let u = util::parse_uuid(name_or_id);
        if name_or_id.is_empty() {
            let m = self.machine_info(id)?.machine;
            return m.current_snapshot.ok_or_else(|| not_found("This machine does not have any snapshots"));
        }
        tree.as_ref().and_then(|t| find(t, name_or_id, u)).ok_or_else(|| not_found(format!("Could not find a snapshot named '{name_or_id}'")))
    }

    pub fn snapshot(&self, id: &Uuid, snap: &Uuid) -> Result<vbox_model::Snapshot> {
        let m = self.machine_info(id)?.machine;
        m.snapshot.as_deref().and_then(|s| s.find(snap)).cloned().ok_or_else(|| not_found(format!("Could not find a snapshot with UUID {{{snap}}}")))
    }

    pub fn take_snapshot(&self, id: &Uuid, name: &str, description: &str, pause: bool, progress: &Progress) -> Result<Uuid> {
        util::check_name(name, "Snapshot")?;
        let ids = id.to_string();
        let res = (|| {
            let mut a = vec!["snapshot", ids.as_str(), "take", name, "--description", description];
            if !pause {
                a.push("--live");
            }
            let out = self.vbm(&a)?;
            let uuid = out
                .split("UUID: ")
                .nth(1)
                .and_then(|s| util::parse_uuid(s.split_whitespace().next().unwrap_or("").trim_end_matches(')')))
                .or_else(|| self.machine_info(id).ok().and_then(|i| i.machine.current_snapshot))
                .ok_or_else(|| api(ResultCode::Fail, "The snapshot was taken but its UUID is unknown"))?;
            Ok(uuid)
        })();
        progress.complete(&res);
        if let Ok(s) = &res {
            self.events.fire(Event::SnapshotTaken { machine: *id, snapshot: *s });
        }
        res
    }

    pub fn delete_snapshot(&self, id: &Uuid, snap: &Uuid, progress: &Progress) -> Result<()> {
        let res = self.vbm(&["snapshot", &id.to_string(), "delete", &snap.to_string()]).map(drop);
        progress.complete(&res);
        if res.is_ok() {
            self.events.fire(Event::SnapshotDeleted { machine: *id, snapshot: *snap });
        }
        res
    }

    pub fn restore_snapshot(&self, id: &Uuid, snap: &Uuid) -> Result<()> {
        self.vbm(&["snapshot", &id.to_string(), "restore", &snap.to_string()])?;
        self.events.fire(Event::SnapshotRestored { machine: *id, snapshot: *snap });
        Ok(())
    }

    pub fn set_snapshot_text(&self, id: &Uuid, snap: &Uuid, name: Option<&str>, description: Option<&str>) -> Result<()> {
        let ids = id.to_string();
        let ss = snap.to_string();
        let mut a = vec!["snapshot", ids.as_str(), "edit", ss.as_str()];
        if let Some(n) = name {
            a.push("--name");
            a.push(n);
        }
        if let Some(d) = description {
            a.push("--description");
            a.push(d);
        }
        self.vbm(&a)?;
        self.events.fire(Event::SnapshotChanged { machine: *id, snapshot: *snap });
        Ok(())
    }

    // Cloning, moving.

    pub fn clone_vm(&self, src: &Uuid, opts: &CloneOptions, progress: &Progress) -> Result<Uuid> {
        let res = (|| {
            let ids = src.to_string();
            let mut a: Vec<String> = vec!["clonevm".into(), ids, "--name".into(), opts.name.clone()];
            if let Some(s) = &opts.snapshot {
                a.push("--snapshot".into());
                a.push(s.to_string());
            }
            let mode = match opts.mode {
                CloneMode::MachineState => "machine",
                CloneMode::MachineAndChildStates => "machineandchildren",
                CloneMode::AllStates => "all",
            };
            a.extend(["--mode".into(), mode.into()]);
            if let Some(u) = opts.uuid {
                a.push("--uuid".into());
                a.push(u.to_string());
            }
            if let Some(b) = &opts.base_folder {
                a.push("--basefolder".into());
                a.push(b.to_string_lossy().into_owned());
            }
            if !opts.groups.is_empty() {
                a.push("--groups".into());
                a.push(opts.groups.join(","));
            }
            let mut o = Vec::new();
            if opts.linked {
                o.push("Link");
            }
            if opts.keep_all_macs {
                o.push("KeepAllMACs");
            }
            if opts.keep_nat_macs {
                o.push("KeepNATMACs");
            }
            if opts.keep_disk_names {
                o.push("KeepDiskNames");
            }
            if opts.keep_hw_uuids {
                o.push("KeepHwUUIDs");
            }
            if !o.is_empty() {
                a.push("--options".into());
                a.push(o.join(","));
            }
            if opts.register {
                a.push("--register".into());
            }
            let refs: Vec<&str> = a.iter().map(String::as_str).collect();
            let out = self.vbm(&refs)?;
            let u = out.split("UUID: ").nth(1).and_then(|s| util::parse_uuid(s.split_whitespace().next().unwrap_or(""))).or(opts.uuid);
            match u {
                Some(u) => Ok(u),
                None if opts.register => self.find_machine(&opts.name),
                None => Err(api(ResultCode::Fail, "The clone was made but its UUID is unknown")),
            }
        })();
        progress.complete(&res);
        res
    }

    /// Settings file and model of an unregistered machine written by a clone.
    pub fn load_settings(&self, path: &Path) -> Result<Machine> {
        self.cx().store.load_machine(path).map_err(Error::from)
    }

    pub fn move_vm(&self, id: &Uuid, folder: &Path, progress: &Progress) -> Result<()> {
        let res = self.vbm(&["movevm", &id.to_string(), "--type", "basic", "--folder", &folder.to_string_lossy()]).map(drop);
        progress.complete(&res);
        res
    }

    // Shared folders.

    pub fn add_shared_folder(&self, id: &Uuid, f: &vbox_model::SharedFolder, transient: bool) -> Result<()> {
        util::check_name(&f.name, "Shared folder")?;
        if !Path::new(&f.host_path).is_absolute() {
            return Err(invalid_arg(format!("Shared folder path '{}' is not absolute", f.host_path)));
        }
        let ids = id.to_string();
        let mut a = vec!["sharedfolder", "add", ids.as_str(), "--name", f.name.as_str(), "--hostpath", f.host_path.as_str()];
        if !f.writable {
            a.push("--readonly");
        }
        if f.auto_mount {
            a.push("--automount");
        }
        if !f.auto_mount_point.is_empty() {
            a.push("--auto-mount-point");
            a.push(f.auto_mount_point.as_str());
        }
        if transient {
            a.push("--transient");
        }
        self.vbm(&a)?;
        Ok(())
    }

    pub fn remove_shared_folder(&self, id: &Uuid, name: &str, transient: bool) -> Result<()> {
        let ids = id.to_string();
        let mut a = vec!["sharedfolder", "remove", ids.as_str(), "--name", name];
        if transient {
            a.push("--transient");
        }
        self.vbm(&a)?;
        Ok(())
    }

    // Storage.

    pub fn add_storage_controller(&self, id: &Uuid, name: &str, kind: vbox_model::StorageControllerType, s: &ControllerSettings) -> Result<()> {
        util::check_name(name, "Storage controller")?;
        let s = s.clone();
        self.modify_machine(id, |m| {
            if m.hardware.controller(name).is_some() {
                return Err(api(ResultCode::ObjectInUse, format!("Storage controller named '{name}' already exists")));
            }
            let mut c = vbox_model::StorageController::new(name, kind);
            if let Some(p) = s.port_count {
                c.port_count = p;
            }
            if let Some(h) = s.host_io_cache {
                c.use_host_io_cache = h;
            }
            if let Some(b) = s.bootable {
                c.bootable = b;
            }
            m.hardware.storage_controllers.push(c);
            Ok(())
        })
    }

    // Encryption passwords held for the session of this process.

    pub fn add_encryption_password(&self, id: &str, password: &Password) -> Result<()> {
        let password = password.0.as_str();
        if id.is_empty() || password.is_empty() {
            return Err(api(ResultCode::Fail, "The ID and password must be both valid"));
        }
        let mut cx = self.cx();
        if cx.store.passwords.get(id).is_some_and(|p| p != password) {
            return Err(api(ResultCode::ObjectInUse, format!("A password with the ID '{id}' already exists")));
        }
        cx.store.add_password(id, password).map_err(Error::from)
    }

    pub fn encryption_password(&self, id: &str) -> Option<Password> {
        self.cx().store.passwords.get(id).map(|p| vbox_settings::Password(p.clone()))
    }

    pub fn has_encryption_password(&self, id: &str) -> bool {
        self.cx().store.passwords.contains_key(id)
    }

    pub fn remove_encryption_password(&self, id: &str) -> bool {
        self.cx().store.remove_password(id).unwrap_or(false)
    }

    pub fn clear_encryption_passwords(&self) {
        let mut cx = self.cx();
        let ids: Vec<String> = cx.store.passwords.keys().cloned().collect();
        for i in ids {
            let _ = cx.store.remove_password(&i);
        }
    }

    pub fn set_host_net(&self, h: Arc<dyn network::HostNet>) {
        *self.host_net.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
    }

    pub(crate) fn host_net(&self) -> Arc<dyn network::HostNet> {
        if let Some(h) = self.host_net.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return h;
        }
        Arc::new(network::SystemHostNet { oxy: self.oxy() })
    }

    fn net_state(&self) -> network::State {
        let cx = self.cx();
        let mut machines = HashMap::new();
        let mut order = Vec::new();
        for e in cx.store.entries() {
            if let Ok(m) = cx.store.load_machine(Path::new(&e.settings_file)) {
                order.push(m.uuid);
                machines.insert(m.uuid, network::MRec { m, accessible: true });
            }
        }
        let net = std::mem::take(&mut *self.net.lock().unwrap_or_else(|e| e.into_inner()));
        network::State {
            global: cx.store.cfg().clone(),
            machines,
            order,
            rt: network::StRt { net },
            events: Vec::new(),
            dirty_global: false,
            home_root: cx.store.dir.clone(),
            oxy: cx.oxy.clone(),
        }
    }

    fn net_done(&self, st: network::State, save: bool) -> Result<()> {
        *self.net.lock().unwrap_or_else(|e| e.into_inner()) = st.rt.net;
        if save {
            let mut cx = self.cx();
            if *cx.store.cfg() != st.global {
                *cx.store.cfg_mut() = st.global;
                cx.store.save_global().map_err(Error::from)?;
            }
        }
        self.events.fire_all(st.events);
        Ok(())
    }

    pub(crate) fn read<R>(&self, f: impl FnOnce(&network::State) -> Result<R>) -> Result<R> {
        let st = self.net_state();
        let r = f(&st);
        self.net_done(st, false)?;
        r
    }

    pub(crate) fn write<R>(&self, f: impl FnOnce(&mut network::State) -> Result<R>) -> Result<R> {
        let mut st = self.net_state();
        let r = f(&mut st);
        if r.is_err() {
            st.events.clear();
            let keep = st.rt.net;
            *self.net.lock().unwrap_or_else(|e| e.into_inner()) = keep;
            return r;
        }
        self.net_done(st, true)?;
        r
    }

    pub(crate) fn local<R>(&self, f: impl FnOnce(&mut network::State) -> R) -> R {
        let mut st = self.net_state();
        let r = f(&mut st);
        let _ = self.net_done(st, false);
        r
    }

    pub(crate) fn with_store<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        f(&mut self.cx().store)
    }

    pub(crate) fn with_store_cx<R>(&self, f: impl FnOnce(&mut Cx) -> R) -> R {
        f(&mut self.cx())
    }
}
