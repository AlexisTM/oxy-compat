// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `ISession` and `IConsole`.
//!
//! A session holds an oxy-main lock (`lockMachine` Write or Shared) or
//! refers to a VM this server launched (`launchVMProcess`, a "Remote"
//! session). Settings changed through the session machine are kept in a
//! pending model until `saveSettings`, as VirtualBox's SessionMachine does.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::core::{Core, LockType, StartOptions};
use vbox_model::{Machine, Uuid};

use crate::api::{self, IConsole, ISession, SessionType};
use crate::impls::events::EventSourceObj;
use crate::impls::machine::MachineObj;
use crate::impls::obj;
use crate::impls::progress::ProgressObj;
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc, E_ACCESSDENIED, E_UNEXPECTED};
use crate::server::Server;

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Null,
    Write,
    Shared,
    Remote,
}

pub struct SessSt {
    pub machine: Option<Uuid>,
    pub kind: Kind,
    lock: Option<crate::core::Session>,
    pub pending: Option<Machine>,
    pub name: String,
    pub transient_folders: Vec<vbox_model::SharedFolder>,
}

impl SessSt {
    pub fn take_lock(&mut self) -> Option<crate::core::Session> {
        self.lock.take()
    }

    pub fn put_lock(&mut self, s: crate::core::Session) {
        self.lock = Some(s);
    }
}

pub struct SessionInner {
    pub id: u64,
    pub core: Arc<Core>,
    pub srv: Weak<Server>,
    st: Mutex<SessSt>,
}

impl SessionInner {
    pub fn state(&self) -> MutexGuard<'_, SessSt> {
        self.st.lock().unwrap()
    }

    /// The locked machine, refreshing a Remote session whose VM ended.
    pub fn machine(&self) -> Option<Uuid> {
        let mut st = self.state();
        if st.kind == Kind::Remote
            && let Some(m) = st.machine
        {
            let alive = self.core.machine_state(&m).map(|s| s.is_online() || s.is_transient()).unwrap_or(false);
            if !alive {
                st.machine = None;
                st.kind = Kind::Null;
                st.pending = None;
            }
        }
        st.machine
    }

    pub fn kind(&self) -> Kind {
        self.machine();
        self.state().kind
    }

    pub fn check_open(&self) -> ApiResult<Uuid> {
        self.machine().ok_or_else(|| ApiError::new(E_UNEXPECTED, "The session is not locked (session state: Unlocked)"))
    }

    /// Ensure the session still holds `id` (for session machine objects).
    pub fn check_machine(&self, id: &Uuid) -> ApiResult<()> {
        match self.machine() {
            Some(m) if m == *id => Ok(()),
            _ => Err(ApiError::new(E_ACCESSDENIED, "The session machine is not ready: the session was unlocked")),
        }
    }

    fn unlock_inner(&self) -> ApiResult<()> {
        let lock = {
            let mut st = self.state();
            st.machine = None;
            st.kind = Kind::Null;
            st.pending = None;
            st.transient_folders.clear();
            st.lock.take()
        };
        if let Some(l) = lock {
            l.unlock()?;
        }
        Ok(())
    }

    /// `IMachine::lockMachine`.
    pub fn lock(&self, id: Uuid, lock_type: api::LockType) -> ApiResult<()> {
        if self.machine().is_some() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The given session is busy"));
        }
        let lt = match lock_type {
            api::LockType::Shared => LockType::Shared,
            api::LockType::Write | api::LockType::VM => LockType::Write,
            api::LockType::Null => return Err(ApiError::invalid_arg("Invalid lock type Null")),
        };
        let s = self.core.lock_machine(&id, lt)?;
        let kind = if s.lock_type() == LockType::Shared { Kind::Shared } else { Kind::Write };
        let mut st = self.state();
        st.machine = Some(id);
        st.kind = kind;
        st.lock = Some(s);
        st.pending = None;
        Ok(())
    }

    /// Start the VM with this server's runtime; the session becomes Remote.
    pub fn launch(self: &Arc<Self>, srv: &Server, id: Uuid, name: &str, paused: bool, initiator: Option<ObjArc>) -> ApiResult<Arc<ProgressObj>> {
        if self.machine().is_some() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The given session is busy"));
        }
        let info = self.core.machine_info(&id)?;
        if info.session.is_some() {
            return Err(ApiError::code(
                crate::core::ResultCode::InvalidObjectState,
                format!("The machine '{}' is already locked by a session (or being locked or unlocked)", info.name),
            ));
        }
        if !matches!(
            info.state,
            crate::core::MachineState::PoweredOff
                | crate::core::MachineState::Saved
                | crate::core::MachineState::Aborted
                | crate::core::MachineState::AbortedSaved
                | crate::core::MachineState::Teleported
        ) {
            return Err(ApiError::code(
                crate::core::ResultCode::InvalidVmState,
                format!("The machine is not powered off (state is {})", info.state.as_str()),
            ));
        }
        {
            let mut st = self.state();
            st.machine = Some(id);
            st.kind = Kind::Remote;
            st.name = name.to_string();
            st.pending = None;
        }
        let me = self.clone();
        let core = self.core.clone();
        let desc = format!("Starting virtual machine '{}'", info.name);
        Ok(ProgressObj::spawn(srv, &desc, 1, initiator, move |p| {
            p.set_operation(0, "Starting the virtual machine");
            let r = core.start_vm(&id, StartOptions { paused });
            if r.is_err() {
                let mut st = me.state();
                if st.machine == Some(id) && st.kind == Kind::Remote {
                    st.machine = None;
                    st.kind = Kind::Null;
                }
            }
            r.map_err(ApiError::from)
        }))
    }
}

pub struct SessionObj {
    pub inner: Arc<SessionInner>,
}

impl SessionObj {
    pub fn new(srv: &Arc<Server>) -> SessionObj {
        let st = SessSt { machine: None, kind: Kind::Null, lock: None, pending: None, name: String::new(), transient_folders: Vec::new() };
        SessionObj {
            inner: Arc::new(SessionInner {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                core: srv.core.clone(),
                srv: Arc::downgrade(srv),
                st: Mutex::new(st),
            }),
        }
    }
}

/// The session behind an `ISession` argument.
pub fn session_of(o: &Option<ObjArc>) -> ApiResult<Arc<SessionInner>> {
    o.as_ref()
        .and_then(|o| o.as_any().downcast_ref::<SessionObj>())
        .map(|s| s.inner.clone())
        .ok_or_else(|| ApiError::invalid_arg("Invalid session object"))
}

impl Identity for SessionObj {
    fn identity(&self) -> String {
        format!("session/{}", self.inner.id)
    }
}

api::vbox_object!(SessionObj => ISession);

impl ISession for SessionObj {
    fn get_state(&self, _ctx: &Ctx) -> ApiResult<api::SessionState> {
        Ok(if self.inner.machine().is_some() { api::SessionState::Locked } else { api::SessionState::Unlocked })
    }

    fn get_type(&self, _ctx: &Ctx) -> ApiResult<SessionType> {
        Ok(match self.inner.kind() {
            Kind::Null => SessionType::Null,
            Kind::Write => SessionType::WriteLock,
            Kind::Shared => SessionType::Shared,
            Kind::Remote => SessionType::Remote,
        })
    }

    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.inner.state().name.clone())
    }

    fn set_name(&self, _ctx: &Ctx, name: String) -> ApiResult<()> {
        if self.inner.machine().is_some() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Trying to set the session name while the session is locked"));
        }
        self.inner.state().name = name;
        Ok(())
    }

    fn get_machine(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let id = self.inner.check_open()?;
        Ok(obj(MachineObj::session(id, self.inner.clone())))
    }

    fn get_console(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        self.inner.check_open()?;
        Ok(obj(ConsoleObj { session: self.inner.clone() }))
    }

    fn unlock_machine(&self, _ctx: &Ctx) -> ApiResult<()> {
        self.inner.check_open()?;
        self.inner.unlock_inner()
    }
}

pub struct ConsoleObj {
    pub session: Arc<SessionInner>,
}

impl Identity for ConsoleObj {
    fn identity(&self) -> String {
        format!("console/{}", self.session.id)
    }
}

api::vbox_object!(ConsoleObj => IConsole);

impl ConsoleObj {
    fn machine(&self) -> ApiResult<Uuid> {
        self.session.check_open()
    }

    fn srv(&self) -> ApiResult<Arc<Server>> {
        self.session.srv.upgrade().ok_or_else(|| ApiError::fail("server is shutting down"))
    }

    fn power_up_impl(&self, ctx: &Ctx, paused: bool) -> ApiResult<Option<ObjArc>> {
        let id = self.machine()?;
        let srv = self.srv()?;
        match self.session.kind() {
            Kind::Write => {
                self.session.unlock_inner()?;
                let p = self.session.clone().launch(&srv, id, "", paused, None)?;
                let _ = ctx;
                Ok(Some(p as ObjArc))
            }
            _ => Err(ApiError::code(
                crate::core::ResultCode::InvalidVmState,
                format!("Cannot power up the machine as it is already running (machine state: {})", self.session.core.machine_state(&id)?.as_str()),
            )),
        }
    }
}

impl IConsole for ConsoleObj {
    fn add_encryption_password(&self, _ctx: &Ctx, id: String, password: String, _clear_on_suspend: bool) -> ApiResult<()> {
        self.machine()?;
        if id.is_empty() || password.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::Fail, "The ID and password must be both valid"));
        }
        let core = &self.session.core;
        if core.has_encryption_password(&id) {
            return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, "A password with the given ID already exists"));
        }
        Ok(core.add_encryption_password(&id, &password.as_str().into())?)
    }

    fn add_encryption_passwords(&self, ctx: &Ctx, ids: Vec<String>, passwords: Vec<String>, clear_on_suspend: bool) -> ApiResult<()> {
        if ids.len() != passwords.len() {
            return Err(ApiError::invalid_arg("The ID and password arrays must have the same size"));
        }
        for (i, p) in ids.into_iter().zip(passwords) {
            self.add_encryption_password(ctx, i, p, clear_on_suspend)?;
        }
        Ok(())
    }

    fn remove_encryption_password(&self, _ctx: &Ctx, id: String) -> ApiResult<()> {
        self.machine()?;
        if id.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::Fail, "The ID must be valid"));
        }
        if !self.session.core.remove_encryption_password(&id) {
            return Err(ApiError::code(
                crate::core::ResultCode::ObjectNotFound,
                format!("A password with the ID \"{id}\" does not exist"),
            ));
        }
        Ok(())
    }

    fn clear_all_encryption_passwords(&self, _ctx: &Ctx) -> ApiResult<()> {
        self.machine()?;
        self.session.core.clear_encryption_passwords();
        Ok(())
    }

    fn get_machine(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let id = self.machine()?;
        Ok(obj(MachineObj::session(id, self.session.clone())))
    }

    fn get_state(&self, _ctx: &Ctx) -> ApiResult<api::MachineState> {
        let id = self.machine()?;
        let s = self.session.core.machine_state(&id)?;
        Ok(api::MachineState::from_value(s as i64).unwrap_or(api::MachineState::Null))
    }

    fn get_shared_folders(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let id = self.machine()?;
        let folders = self.session.state().transient_folders.clone();
        Ok(folders.into_iter().map(|f| obj(crate::impls::settings::SharedFolderObj::transient(id, f))).collect())
    }

    fn get_vrde_server_info(&self, _ctx: &Ctx) -> ApiResult<api::IVRDEServerInfo> {
        self.machine()?;
        Ok(api::IVRDEServerInfo { port: -1, ..Default::default() })
    }

    fn get_event_source(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let id = self.machine()?;
        let srv = self.srv()?;
        Ok(obj(EventSourceObj::new(srv.events.console(id))))
    }

    fn get_attached_pci_devices(&self, _ctx: &Ctx) -> ApiResult<Vec<api::IPCIDeviceAttachment>> {
        self.machine()?;
        Ok(Vec::new())
    }

    fn power_up(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        self.power_up_impl(ctx, false)
    }

    fn power_up_paused(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        self.power_up_impl(ctx, true)
    }

    fn power_down(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let id = self.machine()?;
        let srv = self.srv()?;
        let st = self.session.core.machine_state(&id)?;
        if !matches!(st, crate::core::MachineState::Running | crate::core::MachineState::Paused | crate::core::MachineState::Stuck) {
            return Err(ApiError::code(
                crate::core::ResultCode::InvalidVmState,
                format!("Invalid machine state: {} (must be Running, Paused or Stuck)", st.as_str()),
            ));
        }
        let core = self.session.core.clone();
        let p = ProgressObj::spawn(&srv, "Powering off the machine", 1, None, move |_| core.power_off_vm(&id).map_err(ApiError::from));
        Ok(Some(p as ObjArc))
    }

    fn reset(&self, _ctx: &Ctx) -> ApiResult<()> {
        let id = self.machine()?;
        Ok(self.session.core.reset_vm(&id)?)
    }

    fn get_usb_devices(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let id = self.machine()?;
        Ok(self.session.core.machine_usb_devices(&id).into_iter().map(|d| crate::impls::obj(crate::impls::host::HostUsbDeviceObj { id: d.id })).collect())
    }

    fn attach_usb_device(&self, _ctx: &Ctx, id: String, _capture_filename: String) -> ApiResult<()> {
        let m = self.machine()?;
        let u = crate::impls::parse_uuid(&id)?;
        Ok(self.session.core.usb_attach(&m, &u.to_string(), true)?)
    }

    fn detach_usb_device(&self, _ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let m = self.machine()?;
        let u = crate::impls::parse_uuid(&id)?.to_string();
        if !self.session.core.machine_usb_devices(&m).iter().any(|d| d.id.eq_ignore_ascii_case(&u)) {
            return Err(ApiError::invalid_arg(format!("USB device with UUID {{{u}}} is not attached to this machine")));
        }
        self.session.core.usb_attach(&m, &u, false)?;
        Ok(crate::impls::obj(crate::impls::host::HostUsbDeviceObj { id: u }))
    }

    fn find_usb_device_by_address(&self, _ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        let m = self.machine()?;
        crate::impls::host::usb_lookup(self.session.core.machine_usb_devices(&m), |d| d.address == name, format!("Could not find a USB device with address '{name}'"))
    }

    fn find_usb_device_by_id(&self, _ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let m = self.machine()?;
        let u = crate::impls::parse_uuid(&id)?.to_string();
        crate::impls::host::usb_lookup(self.session.core.machine_usb_devices(&m), |d| d.id.eq_ignore_ascii_case(&u), format!("Could not find a USB device with uuid {{{u}}}"))
    }

    fn pause(&self, _ctx: &Ctx) -> ApiResult<()> {
        let id = self.machine()?;
        Ok(self.session.core.pause_vm(&id)?)
    }

    fn resume(&self, _ctx: &Ctx) -> ApiResult<()> {
        let id = self.machine()?;
        Ok(self.session.core.resume_vm(&id)?)
    }

    fn power_button(&self, _ctx: &Ctx) -> ApiResult<()> {
        let id = self.machine()?;
        Ok(self.session.core.power_button(&id)?)
    }

    fn sleep_button(&self, _ctx: &Ctx) -> ApiResult<()> {
        let id = self.machine()?;
        Ok(self.session.core.sleep_button(&id)?)
    }

    fn get_power_button_handled(&self, _ctx: &Ctx) -> ApiResult<bool> {
        let id = self.machine()?;
        let st = self.session.core.machine_state(&id)?;
        if st != crate::core::MachineState::Running {
            return Err(ApiError::code(crate::core::ResultCode::InvalidVmState, format!("Invalid machine state: {}", st.as_str())));
        }
        Ok(false)
    }

    fn get_guest_entered_acpi_mode(&self, _ctx: &Ctx) -> ApiResult<bool> {
        let id = self.machine()?;
        let st = self.session.core.machine_state(&id)?;
        if !st.is_online() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidVmState, format!("Invalid machine state {} when checking if the guest entered the ACPI mode", st.as_str())));
        }
        Ok(true)
    }

    fn get_device_activity(&self, _ctx: &Ctx, type_: Vec<api::DeviceType>) -> ApiResult<Vec<api::DeviceActivity>> {
        let id = self.machine()?;
        let online = self.session.core.machine_state(&id)?.is_online();
        Ok(type_.iter().map(|_| if online { api::DeviceActivity::Idle } else { api::DeviceActivity::Null }).collect())
    }

    fn create_shared_folder(&self, _ctx: &Ctx, name: String, host_path: String, writable: bool, automount: bool, auto_mount_point: String) -> ApiResult<()> {
        let id = self.machine()?;
        let f = vbox_model::SharedFolder { name, host_path, writable, auto_mount: automount, auto_mount_point, symlink_policy: None };
        self.session.core.add_shared_folder(&id, &f, true)?;
        self.session.state().transient_folders.push(f);
        Ok(())
    }

    fn remove_shared_folder(&self, _ctx: &Ctx, name: String) -> ApiResult<()> {
        let id = self.machine()?;
        self.session.core.remove_shared_folder(&id, &name, true)?;
        self.session.state().transient_folders.retain(|f| f.name != name);
        Ok(())
    }
}
