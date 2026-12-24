// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IMachine`.
//!
//! One type serves four kinds of machine objects: a registered machine
//! (read-only, like VirtualBox's Machine outside a session), the session
//! machine of a locked session (edits go to a pending model committed by
//! `saveSettings`), a new machine from `createMachine`/`openMachine` not
//! registered yet (edited in memory, written on `saveSettings` or
//! `registerMachine`) and the read-only machine of a snapshot.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::core::{AttachMedium, AttachRequest, CleanupMode, ControllerSettings, StateDep};
use vbox_model::{Attachment, Machine, Uuid};

use crate::api::{self, IMachine};
use crate::impls::appliance::ApplianceObj;
use crate::impls::errorinfo::ErrorInfoObj;
use crate::impls::medium::MediumObj;
use crate::impls::network::NetworkAdapterObj;
use crate::impls::nvram::NvramStoreObj;
use crate::impls::progress::ProgressObj;
use crate::impls::session::{session_of, SessionInner};
use crate::impls::settings::*;
use crate::impls::snapshot::SnapshotObj;
use crate::impls::storage::StorageControllerObj;
use crate::impls::{a2m, m2a, obj, timestamp_ms};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc, E_ACCESSDENIED};
use crate::server::Server;

/// Legacy autostart extra data, still read and migrated into the model on save.
pub const AUTOSTART_KEY: &str = crate::core::machine::LEGACY_AUTOSTART_KEY;
pub const AUTOSTART_DELAY_KEY: &str = crate::core::machine::LEGACY_AUTOSTART_DELAY_KEY;
pub const AUTOSTOP_KEY: &str = crate::core::machine::LEGACY_AUTOSTOP_KEY;
const ICON_KEY: &str = "oxybox/Icon";
const DEFAULT_FRONTEND_KEY: &str = "oxybox/DefaultFrontend";

/// A machine created by `createMachine` or `openMachine`.
pub struct NewMachine {
    pub st: Mutex<NewSt>,
}

pub struct NewSt {
    pub model: Machine,
    pub path: PathBuf,
    pub registered: bool,
}

#[derive(Clone)]
pub enum Mode {
    Registered,
    Session(Arc<SessionInner>),
    New(Arc<NewMachine>),
    Snapshot(Uuid),
}

#[derive(Clone)]
pub struct MachineObj {
    pub id: Uuid,
    pub mode: Mode,
}

impl Identity for MachineObj {
    fn identity(&self) -> String {
        match &self.mode {
            Mode::Registered => format!("machine/{}", self.id),
            Mode::Session(s) => format!("machine/{}/session/{}", self.id, s.id),
            Mode::New(_) => format!("machine/{}", self.id),
            Mode::Snapshot(s) => format!("machine/{}/snapshot/{s}", self.id),
        }
    }
}

api::vbox_object!(MachineObj => IMachine);

fn not_mutable(state: crate::core::MachineState) -> ApiError {
    ApiError::code(crate::core::ResultCode::InvalidVmState, format!("The machine is not mutable (state is {})", state.as_str()))
}

/// The settings that a session changes through dedicated, immediate
/// operations keep the core's value; everything else comes from `pending`.
pub fn merge(core: &Machine, pending: &Machine) -> Machine {
    let mut m = pending.clone();
    m.uuid = core.uuid;
    m.state = core.state;
    m.state_file = core.state_file.clone();
    m.snapshot = core.snapshot.clone();
    m.current_snapshot = core.current_snapshot;
    m.current_state_modified = core.current_state_modified;
    m.last_state_change = core.last_state_change.clone();
    m.media = core.media.clone();
    m.hardware.storage_controllers = core.hardware.storage_controllers.clone();
    m.hardware.guest_properties = core.hardware.guest_properties.clone();
    m.hardware.shared_folders = core.hardware.shared_folders.clone();
    m.hardware.io.bandwidth_groups = core.hardware.io.bandwidth_groups.clone();
    let mut extra = core.extra_data.clone();
    for k in [AUTOSTART_KEY, AUTOSTART_DELAY_KEY, AUTOSTOP_KEY, ICON_KEY, DEFAULT_FRONTEND_KEY] {
        match pending.extra_data.get(k) {
            Some(v) => extra.insert(k.to_string(), v.clone()),
            None => extra.remove(k),
        };
    }
    m.extra_data = extra;
    m
}

/// `IMediumAttachment` for an attachment of `machine`.
pub fn attachment_struct(machine: &MachineObj, controller: &str, a: &Attachment) -> api::IMediumAttachment {
    let medium = a.medium.map(|u| Arc::new(MediumObj::by_id(u)) as ObjArc).or_else(|| {
        (!a.host_drive.is_empty()).then(|| Arc::new(MediumObj::host_drive(&a.host_drive, a.kind)) as ObjArc)
    });
    api::IMediumAttachment {
        machine: obj(machine.clone()),
        medium,
        controller: controller.to_string(),
        port: a.port as i32,
        device: a.device as i32,
        type_: m2a(a.kind),
        passthrough: a.passthrough,
        temporary_eject: a.temp_eject,
        is_ejected: false,
        non_rotational: a.non_rotational,
        discard: a.discard,
        hot_pluggable: a.hot_pluggable,
        bandwidth_group: (!a.bandwidth_group.is_empty()).then(|| Arc::new(BandwidthGroupObj { m: machine.clone(), name: a.bandwidth_group.clone() }) as ObjArc),
    }
}

fn medium_arg(m: &Option<ObjArc>) -> ApiResult<Option<&MediumObj>> {
    match m {
        None => Ok(None),
        Some(o) => o.as_any().downcast_ref::<MediumObj>().map(Some).ok_or_else(|| ApiError::invalid_arg("Not a medium")),
    }
}

/// What a medium argument puts into a slot.
fn attach_medium(ctx: &Ctx, m: Option<&MediumObj>) -> ApiResult<AttachMedium> {
    Ok(match m {
        None => AttachMedium::Empty,
        Some(m) => match m.host_drive_path() {
            Some(p) => AttachMedium::HostDrive(p),
            None => AttachMedium::Medium(m.uuid(ctx)?),
        },
    })
}

fn port(v: i32, what: &str) -> ApiResult<u32> {
    u32::try_from(v).map_err(|_| ApiError::invalid_arg(format!("Invalid {what} {v}")))
}

fn default_controller(bus: vbox_model::StorageBus) -> vbox_model::StorageControllerType {
    use vbox_model::StorageBus as B;
    use vbox_model::StorageControllerType as C;
    match bus {
        B::Ide => C::Piix4,
        B::Sata => C::IntelAhci,
        B::Scsi => C::LsiLogic,
        B::Floppy => C::I82078,
        B::Sas => C::LsiLogicSas,
        B::Usb => C::Usb,
        B::PciE => C::NVMe,
        B::VirtioScsi => C::VirtioScsi,
    }
}

/// Autostart settings: (enabled, delay, autostop type name). The model
/// fields, unless legacy extra data not yet migrated says otherwise.
pub fn autostart_of(m: &Machine, _settings: Option<&Path>) -> (bool, u32, String) {
    let mut m = m.clone();
    crate::core::machine::migrate_legacy_autostart(&mut m);
    (m.autostart.enabled, m.autostart.delay, m.autostart.autostop.as_str().to_string())
}

fn edit_autostart(o: &MachineObj, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::machine::Autostart)) -> ApiResult<()> {
    o.edit(ctx, StateDep::MutableOrSavedOrRunning, |m| {
        crate::core::machine::migrate_legacy_autostart(m);
        f(&mut m.autostart);
        Ok(())
    })
}

impl MachineObj {
    pub fn registered(id: Uuid) -> MachineObj {
        MachineObj { id, mode: Mode::Registered }
    }

    pub fn session(id: Uuid, s: Arc<SessionInner>) -> MachineObj {
        MachineObj { id, mode: Mode::Session(s) }
    }

    pub fn new_machine(model: Machine, path: PathBuf) -> MachineObj {
        let id = model.uuid;
        MachineObj { id, mode: Mode::New(Arc::new(NewMachine { st: Mutex::new(NewSt { model, path, registered: false }) })) }
    }

    pub fn of(o: &Option<ObjArc>) -> ApiResult<&MachineObj> {
        o.as_ref().and_then(|o| o.as_any().downcast_ref::<MachineObj>()).ok_or_else(|| ApiError::invalid_arg("Not a machine object"))
    }

    /// Still a not-yet-registered machine.
    fn unregistered(&self) -> Option<&Arc<NewMachine>> {
        match &self.mode {
            Mode::New(n) if !n.st.lock().unwrap().registered => Some(n),
            _ => None,
        }
    }

    pub fn is_registered(&self) -> bool {
        self.unregistered().is_none()
    }

    /// The current model of this machine object.
    pub fn view(&self, ctx: &Ctx) -> ApiResult<Machine> {
        if let Some(n) = self.unregistered() {
            return Ok(n.st.lock().unwrap().model.clone());
        }
        match &self.mode {
            Mode::Session(s) => {
                s.check_machine(&self.id)?;
                let core = ctx.core().machine_info(&self.id)?.machine;
                let st = s.state();
                Ok(match &st.pending {
                    Some(p) => merge(&core, p),
                    None => core,
                })
            }
            Mode::Snapshot(snap) => {
                let mut m = ctx.core().machine_info(&self.id)?.machine;
                let s = m.find_snapshot(snap).cloned().ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Snapshot {{{snap}}} not found")))?;
                m.hardware = s.hardware;
                Ok(m)
            }
            _ => Ok(ctx.core().machine_info(&self.id)?.machine),
        }
    }

    fn registered_for_encryption(&self) -> ApiResult<Uuid> {
        if self.unregistered().is_some() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        Ok(self.id)
    }

    pub fn info(&self, ctx: &Ctx) -> ApiResult<Option<crate::core::MachineInfo>> {
        if self.unregistered().is_some() {
            return Ok(None);
        }
        Ok(Some(ctx.core().machine_info(&self.id)?))
    }

    pub fn state(&self, ctx: &Ctx) -> ApiResult<crate::core::MachineState> {
        if self.unregistered().is_some() {
            return Ok(crate::core::MachineState::PoweredOff);
        }
        Ok(ctx.core().machine_state(&self.id)?)
    }

    pub fn settings_path(&self, ctx: &Ctx) -> ApiResult<PathBuf> {
        if let Some(n) = self.unregistered() {
            return Ok(n.st.lock().unwrap().path.clone());
        }
        Ok(ctx.core().machine_info(&self.id)?.settings_file)
    }

    pub fn folder(&self, ctx: &Ctx) -> ApiResult<PathBuf> {
        Ok(self.settings_path(ctx)?.parent().map(Path::to_path_buf).unwrap_or_default())
    }

    /// Check that this object may change settings needing `dep`.
    pub fn check_mutable(&self, ctx: &Ctx, dep: StateDep) -> ApiResult<()> {
        if self.unregistered().is_some() {
            return Ok(());
        }
        let state = ctx.core().machine_state(&self.id)?;
        match &self.mode {
            Mode::Session(s) => {
                s.check_machine(&self.id)?;
                let name = ctx.core().machine_info(&self.id)?.name;
                dep.check(state, &name).map_err(ApiError::from)
            }
            _ => Err(not_mutable(state)),
        }
    }

    /// A setting oxy-model does not carry: only its off value is accepted.
    fn fixed<T: PartialEq>(&self, ctx: &Ctx, v: T, off: T, what: &str) -> ApiResult<()> {
        self.check_mutable(ctx, StateDep::MutableOrSavedOrRunning)?;
        if v == off { Ok(()) } else { Err(ApiError::new(crate::rt::E_NOTIMPL, format!("the oxy engine does not support {what}"))) }
    }

    /// Change a setting through the pending model.
    pub fn edit(&self, ctx: &Ctx, dep: StateDep, f: impl FnOnce(&mut Machine) -> ApiResult<()>) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            return f(&mut n.st.lock().unwrap().model);
        }
        self.check_mutable(ctx, dep)?;
        let Mode::Session(s) = &self.mode else { unreachable!("check_mutable accepts only sessions") };
        let core = ctx.core().machine_info(&self.id)?.machine;
        let mut st = s.state();
        let base = match &st.pending {
            Some(p) => merge(&core, p),
            None => core,
        };
        let mut m = base;
        f(&mut m)?;
        st.pending = Some(m);
        Ok(())
    }

    /// Change shared folders and other immediate settings on the core.
    pub fn edit_now(&self, ctx: &Ctx, dep: StateDep, f: impl FnOnce(&mut Machine) -> ApiResult<()>) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            return f(&mut n.st.lock().unwrap().model);
        }
        self.check_mutable(ctx, dep)?;
        let mut err = None;
        let r = ctx.core().modify_machine(&self.id, |m| {
            f(m).map_err(|e| {
                let msg = e.text.clone();
                err = Some(e);
                crate::core::Error::Api { code: crate::core::ResultCode::Fail, message: msg }
            })
        });
        match (r, err) {
            (_, Some(e)) => Err(e),
            (Err(e), None) => Err(e.into()),
            (Ok(()), None) => Ok(()),
        }
    }

    /// Run a core operation that requires a mutable session machine.
    fn core_op<R>(&self, ctx: &Ctx, dep: StateDep, f: impl FnOnce(&crate::core::Core) -> crate::core::Result<R>) -> ApiResult<R> {
        if self.unregistered().is_some() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        self.check_mutable(ctx, dep)?;
        Ok(f(ctx.core())?)
    }

    fn srv(&self, ctx: &Ctx) -> Arc<Server> {
        ctx.srv.clone()
    }

    fn require_session(&self) -> ApiResult<&Arc<SessionInner>> {
        match &self.mode {
            Mode::Session(s) => Ok(s),
            _ => Err(ApiError::new(E_ACCESSDENIED, "This operation needs the session machine of a locked session")),
        }
    }

    pub fn save(&self, ctx: &Ctx) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            let st = n.st.lock().unwrap();
            write_settings_in(ctx.core(), &st.model, &st.path)?;
            return Ok(());
        }
        let s = match &self.mode {
            Mode::Session(s) => s,
            _ => return Err(not_mutable(self.state(ctx)?)),
        };
        s.check_machine(&self.id)?;
        let pending = s.state().pending.clone();
        if let Some(p) = pending {
            ctx.core().modify_machine(&self.id, |m| {
                *m = merge(m, &p);
                Ok(())
            })?;
            s.state().pending = None;
        }
        Ok(())
    }

    fn ctl_settings(&self, ctx: &Ctx, name: &str) -> ApiResult<vbox_model::StorageController> {
        self.view(ctx)?
            .hardware
            .controller(name)
            .cloned()
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a storage controller named '{name}'")))
    }

    fn attachment(&self, ctx: &Ctx, name: &str, p: i32, d: i32) -> ApiResult<Attachment> {
        let c = self.ctl_settings(ctx, name)?;
        c.attachment(port(p, "port")?, port(d, "device")?).cloned().ok_or_else(|| {
            ApiError::code(
                crate::core::ResultCode::ObjectNotFound,
                format!("No storage device attached to device slot {d} on port {p} of controller '{name}'"),
            )
        })
    }

    fn flags(&self, ctx: &Ctx, name: &str, p: i32, d: i32, f: impl FnOnce(&mut Attachment)) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            let a = st
                .model
                .hardware
                .controller_mut(name)
                .and_then(|c| c.attachments.iter_mut().find(|a| a.port as i32 == p && a.device as i32 == d))
                .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "No such storage device"))?;
            f(a);
            return Ok(());
        }
        let (pp, dd) = (port(p, "port")?, port(d, "device")?);
        self.core_op(ctx, StateDep::MutableOrRunning, |c| c.set_attachment_flags(&self.id, name, pp, dd, f))
    }
}

/// Read a settings file of either format.
pub fn read_settings(path: &Path) -> ApiResult<Machine> {
    let r = match crate::core::SettingsFormat::of_path(path) {
        crate::core::SettingsFormat::Vbox => vbox_settings::MachineFile::load(path).map(|f| f.machine).map_err(|e| e.to_string()),
    };
    r.map_err(|e| ApiError::code(crate::core::ResultCode::FileError, e))
}

/// Write a machine that is not registered (yet), sealing an encrypted one
/// with the password registered for its key id.
pub fn write_settings_in(core: &crate::core::Core, m: &Machine, path: &Path) -> ApiResult<()> {
    if !m.encryption.is_encrypted() {
        return write_settings(m, path);
    }
    let pw = core.encryption_password(&m.encryption.key_id);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| ApiError::code(crate::core::ResultCode::FileError, format!("Could not create the directory '{}' ({e})", d.display())))?;
    }
    if crate::core::SettingsFormat::of_path(path) != crate::core::SettingsFormat::Vbox {
        return Err(ApiError::code(crate::core::ResultCode::NotSupported, "Encrypted machines need a .vbox settings file"));
    }
    let mut f = vbox_settings::MachineFile::new(m.clone());
    f.set_password(pw);
    f.save(path).map_err(|e| ApiError::code(crate::core::ResultCode::FileError, e.to_string()))
}

/// Write a machine that is not registered (yet).
pub fn write_settings(m: &Machine, path: &Path) -> ApiResult<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| ApiError::code(crate::core::ResultCode::FileError, format!("Could not create the directory '{}' ({e})", d.display())))?;
    }
    let mut f = vbox_settings::MachineFile::new(m.clone());
    f.save(path).map_err(|e| ApiError::code(crate::core::ResultCode::FileError, e.to_string()))
}

macro_rules! rw {
    ($get:ident, $set:ident, $t:ty, |$m:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $m = self.view(ctx)?;
            Ok($read)
        }
        fn $set(&self, ctx: &Ctx, $v: $t) -> ApiResult<()> {
            self.edit(ctx, StateDep::Mutable, |$w| {
                $write;
                Ok(())
            })
        }
    };
    ($get:ident, $set:ident, $t:ty, $dep:expr, |$m:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $m = self.view(ctx)?;
            Ok($read)
        }
        fn $set(&self, ctx: &Ctx, $v: $t) -> ApiResult<()> {
            self.edit(ctx, $dep, |$w| {
                $write;
                Ok(())
            })
        }
    };
}

impl IMachine for MachineObj {
    fn get_parent(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(Some(ctx.srv.vbox()))
    }

    fn get_icon(&self, ctx: &Ctx) -> ApiResult<Vec<u8>> {
        let m = self.view(ctx)?;
        Ok(m.extra_data.get(ICON_KEY).and_then(|s| crate::rt::base64::decode(s)).unwrap_or_default())
    }

    fn set_icon(&self, ctx: &Ctx, icon: Vec<u8>) -> ApiResult<()> {
        self.edit(ctx, StateDep::MutableOrSavedOrRunning, |m| {
            if icon.is_empty() {
                m.extra_data.remove(ICON_KEY);
            } else {
                m.extra_data.insert(ICON_KEY.into(), crate::rt::base64::encode(&icon));
            }
            Ok(())
        })
    }

    fn change_encryption(
        &self,
        ctx: &Ctx,
        current_password: String,
        cipher: String,
        new_password: String,
        new_password_id: String,
        force: bool,
    ) -> ApiResult<Option<ObjArc>> {
        let id = self.registered_for_encryption()?;
        let core = ctx.core().clone();
        if !core.machine_info(&id)?.accessible && current_password.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::AccessDenied, "Machine is inaccessible"));
        }
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Change encryption", 1, Some(me), move |p| {
            core.change_vm_encryption(
                &id,
                &current_password.as_str().into(),
                &cipher,
                &new_password.as_str().into(),
                &new_password_id,
                force,
                p,
            )
            .map_err(ApiError::from)
        });
        Ok(Some(p as ObjArc))
    }

    fn get_encryption_settings(&self, ctx: &Ctx) -> ApiResult<(String, String)> {
        let id = self.registered_for_encryption()?;
        Ok(ctx.core().vm_encryption_settings(&id)?)
    }

    fn check_encryption_password(&self, ctx: &Ctx, password: String) -> ApiResult<()> {
        let id = self.registered_for_encryption()?;
        Ok(ctx.core().check_vm_password(&id, &password.as_str().into())?)
    }

    fn add_encryption_password(&self, ctx: &Ctx, id: String, password: String) -> ApiResult<()> {
        let m = self.registered_for_encryption()?;
        Ok(ctx.core().add_vm_password(&m, &id, &password.as_str().into())?)
    }

    fn add_encryption_passwords(&self, ctx: &Ctx, ids: Vec<String>, passwords: Vec<String>) -> ApiResult<()> {
        if ids.len() != passwords.len() {
            return Err(ApiError::invalid_arg("Id and passwords arrays must have the same size"));
        }
        for (i, p) in ids.into_iter().zip(passwords) {
            self.add_encryption_password(ctx, i, p)?;
        }
        Ok(())
    }

    fn remove_encryption_password(&self, ctx: &Ctx, id: String) -> ApiResult<()> {
        let m = self.registered_for_encryption()?;
        Ok(ctx.core().remove_vm_password(&m, &id)?)
    }

    fn clear_all_encryption_passwords(&self, ctx: &Ctx) -> ApiResult<()> {
        let m = self.registered_for_encryption()?;
        Ok(ctx.core().clear_vm_passwords(&m)?)
    }

    fn get_accessible(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.info(ctx)?.is_none_or(|i| i.accessible))
    }

    fn get_access_error(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let Some(i) = self.info(ctx)? else { return Ok(None) };
        Ok(i.access_error.map(|t| Arc::new(ErrorInfoObj::new(ApiError::code(crate::core::ResultCode::FileError, t).within("IMachine"))) as ObjArc))
    }

    rw!(get_name, set_name, String, StateDep::MutableOrSaved, |m| m.name, |w, v| w.name = v);
    rw!(get_description, set_description, String, StateDep::MutableOrSavedOrRunning, |m| m.description, |w, v| w.description = v);

    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.id.to_string())
    }

    rw!(get_groups, set_groups, Vec<String>, StateDep::MutableOrSavedOrRunning, |m| m.groups, |w, v| w.groups = if v.is_empty() { vec!["/".into()] } else { v });

    fn get_os_type_id(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.view(ctx)?.os_type)
    }

    fn set_os_type_id(&self, ctx: &Ctx, os_type_id: String) -> ApiResult<()> {
        let t = vbox_model::ostype::find(&os_type_id).ok_or_else(|| ApiError::invalid_arg(format!("'{os_type_id}' is not a valid Guest OS type")))?;
        self.edit(ctx, StateDep::Mutable, |m| {
            m.os_type = t.id.to_string();
            Ok(())
        })
    }

    rw!(get_hardware_version, set_hardware_version, String, |m| m.hardware.version, |w, v| w.hardware.version = v);

    fn get_hardware_uuid(&self, ctx: &Ctx) -> ApiResult<String> {
        let m = self.view(ctx)?;
        Ok(m.hardware.hardware_uuid.unwrap_or(m.uuid).to_string())
    }

    fn set_hardware_uuid(&self, ctx: &Ctx, hardware_uuid: String) -> ApiResult<()> {
        let u = crate::impls::parse_uuid(&hardware_uuid)?;
        let id = self.id;
        self.edit(ctx, StateDep::Mutable, |m| {
            m.hardware.hardware_uuid = (u != id).then_some(u);
            Ok(())
        })
    }

    rw!(get_cpu_count, set_cpu_count, u32, |m| m.hardware.cpu.count, |w, v| w.hardware.cpu.count = v);
    rw!(get_cpu_hot_plug_enabled, set_cpu_hot_plug_enabled, bool, |m| m.hardware.cpu.hotplug, |w, v| w.hardware.cpu.hotplug = v);
    rw!(get_cpu_execution_cap, set_cpu_execution_cap, u32, StateDep::MutableOrRunning, |m| m.hardware.cpu.execution_cap, |w, v| {
        if !(1..=100).contains(&v) {
            return Err(ApiError::invalid_arg(format!("Invalid CPU execution cap value: {v} (must be in range [1, 100])")));
        }
        w.hardware.cpu.execution_cap = v
    });
    rw!(get_cpuid_portability_level, set_cpuid_portability_level, u32, |m| m.hardware.cpu.cpuid_portability_level, |w, v| w.hardware.cpu.cpuid_portability_level = v);
    rw!(get_memory_size, set_memory_size, u32, |m| m.hardware.memory.size_mb, |w, v| w.hardware.memory.size_mb = v);
    rw!(get_memory_balloon_size, set_memory_balloon_size, u32, StateDep::MutableOrRunning, |m| m.hardware.memory_balloon_mb, |w, v| w.hardware.memory_balloon_mb = v);
    rw!(get_page_fusion_enabled, set_page_fusion_enabled, bool, |m| m.hardware.memory.page_fusion, |w, v| w.hardware.memory.page_fusion = v);

    fn get_graphics_adapter(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(GraphicsAdapterObj { m: self.clone() }))
    }

    fn get_platform(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(PlatformObj { m: self.clone() }))
    }

    fn get_firmware_settings(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(FirmwareSettingsObj { m: self.clone() }))
    }

    fn get_non_volatile_store(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(NvramStoreObj { m: self.clone() }))
    }

    fn get_pointing_hid_type(&self, ctx: &Ctx) -> ApiResult<api::PointingHIDType> {
        Ok(m2a(self.view(ctx)?.hardware.hid.pointing))
    }

    fn set_pointing_hid_type(&self, ctx: &Ctx, v: api::PointingHIDType) -> ApiResult<()> {
        let p = a2m(v)?;
        self.edit(ctx, StateDep::Mutable, |m| {
            m.hardware.hid.pointing = p;
            Ok(())
        })
    }

    fn get_keyboard_hid_type(&self, ctx: &Ctx) -> ApiResult<api::KeyboardHIDType> {
        Ok(m2a(self.view(ctx)?.hardware.hid.keyboard))
    }

    fn set_keyboard_hid_type(&self, ctx: &Ctx, v: api::KeyboardHIDType) -> ApiResult<()> {
        let p = a2m(v)?;
        self.edit(ctx, StateDep::Mutable, |m| {
            m.hardware.hid.keyboard = p;
            Ok(())
        })
    }

    fn get_snapshot_folder(&self, ctx: &Ctx) -> ApiResult<String> {
        let m = self.view(ctx)?;
        let f = if m.snapshot_folder.is_empty() { "Snapshots" } else { m.snapshot_folder.as_str() };
        Ok(crate::core::util::absolute(Path::new(f), &self.folder(ctx)?).display().to_string())
    }

    fn set_snapshot_folder(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, StateDep::Mutable, |m| {
            m.snapshot_folder = v;
            Ok(())
        })
    }

    fn get_vrde_server(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(VrdeServerObj { m: self.clone() }))
    }

    fn get_emulated_usb_card_reader_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        self.view(ctx)?;
        Ok(false)
    }

    fn set_emulated_usb_card_reader_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.fixed(ctx, v, false, "emulated USB card readers")
    }

    fn get_dn_d_mode(&self, ctx: &Ctx) -> ApiResult<api::DnDMode> {
        self.view(ctx)?;
        Ok(api::DnDMode::Disabled)
    }

    fn set_dn_d_mode(&self, ctx: &Ctx, v: api::DnDMode) -> ApiResult<()> {
        self.fixed(ctx, v, api::DnDMode::Disabled, "drag and drop")
    }

    fn get_teleporter_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        self.view(ctx)?;
        Ok(false)
    }

    fn set_teleporter_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.fixed(ctx, v, false, "teleportation")
    }

    fn get_teleporter_port(&self, ctx: &Ctx) -> ApiResult<u32> {
        self.view(ctx)?;
        Ok(0)
    }

    fn set_teleporter_port(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
        self.fixed(ctx, v, 0, "teleportation")
    }

    fn get_teleporter_address(&self, ctx: &Ctx) -> ApiResult<String> {
        self.view(ctx)?;
        Ok(String::new())
    }

    fn set_teleporter_address(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.fixed(ctx, v, String::new(), "teleportation")
    }

    fn get_teleporter_password(&self, ctx: &Ctx) -> ApiResult<String> {
        self.view(ctx)?;
        Ok(String::new())
    }

    fn set_teleporter_password(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.fixed(ctx, v, String::new(), "teleportation")
    }

    fn get_tracing_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        self.view(ctx)?;
        Ok(false)
    }

    fn set_tracing_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.fixed(ctx, v, false, "VM tracing")
    }

    fn get_tracing_config(&self, ctx: &Ctx) -> ApiResult<String> {
        self.view(ctx)?;
        Ok(String::new())
    }

    fn set_tracing_config(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.fixed(ctx, v, String::new(), "VM tracing")
    }

    fn get_allow_tracing_to_access_vm(&self, ctx: &Ctx) -> ApiResult<bool> {
        self.view(ctx)?;
        Ok(false)
    }

    fn set_allow_tracing_to_access_vm(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.fixed(ctx, v, false, "VM tracing")
    }

    fn get_vm_process_priority(&self, ctx: &Ctx) -> ApiResult<api::VMProcPriority> {
        self.view(ctx)?;
        Ok(api::VMProcPriority::Default)
    }

    fn set_vm_process_priority(&self, ctx: &Ctx, v: api::VMProcPriority) -> ApiResult<()> {
        self.fixed(ctx, v, api::VMProcPriority::Default, "VM process priorities")
    }

    fn get_vm_execution_engine(&self, ctx: &Ctx) -> ApiResult<api::VMExecutionEngine> {
        self.view(ctx)?;
        Ok(api::VMExecutionEngine::Default)
    }

    fn set_vm_execution_engine(&self, ctx: &Ctx, v: api::VMExecutionEngine) -> ApiResult<()> {
        if v == api::VMExecutionEngine::HwVirt {
            self.view(ctx)?;
            return Ok(());
        }
        self.fixed(ctx, v, api::VMExecutionEngine::Default, "execution engines other than KVM")
    }

    fn get_medium_attachments(&self, ctx: &Ctx) -> ApiResult<Vec<api::IMediumAttachment>> {
        let m = self.view(ctx)?;
        Ok(m.hardware
            .storage_controllers
            .iter()
            .flat_map(|c| c.attachments.iter().map(move |a| (c.name.clone(), a.clone())))
            .map(|(c, a)| attachment_struct(self, &c, &a))
            .collect())
    }

    fn get_usb_controllers(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let m = self.view(ctx)?;
        Ok(m.hardware.usb.controllers.iter().map(|c| obj(UsbControllerObj { m: self.clone(), name: c.name.clone() })).collect())
    }

    fn get_usb_device_filters(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(UsbDeviceFiltersObj { m: self.clone() }))
    }

    fn get_audio_settings(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(AudioSettingsObj { m: self.clone() }))
    }

    fn get_storage_controllers(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let m = self.view(ctx)?;
        Ok(m.hardware.storage_controllers.iter().map(|c| obj(StorageControllerObj { m: self.clone(), name: c.name.clone() })).collect())
    }

    fn get_settings_file_path(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.settings_path(ctx)?.display().to_string())
    }

    fn get_settings_aux_file_path(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(String::new())
    }

    fn get_settings_modified(&self, ctx: &Ctx) -> ApiResult<bool> {
        if let Some(n) = self.unregistered() {
            return Ok(!n.st.lock().unwrap().path.exists());
        }
        match &self.mode {
            Mode::Session(s) => {
                s.check_machine(&self.id)?;
                Ok(s.state().pending.is_some())
            }
            _ => {
                self.view(ctx)?;
                Ok(false)
            }
        }
    }

    fn get_session_state(&self, ctx: &Ctx) -> ApiResult<api::SessionState> {
        Ok(match self.info(ctx)? {
            Some(i) => api::SessionState::from_value(i.session_state as i64).unwrap_or(api::SessionState::Null),
            None => api::SessionState::Unlocked,
        })
    }

    fn get_session_name(&self, ctx: &Ctx) -> ApiResult<String> {
        let Some(i) = self.info(ctx)? else { return Ok(String::new()) };
        Ok(match i.session {
            Some(s) if s.is_vm() => "headless".into(),
            Some(_) => "GUI/Qt".into(),
            None => String::new(),
        })
    }

    fn get_session_pid(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.info(ctx)?.and_then(|i| i.session).map_or(0, |s| s.pid))
    }

    fn get_state(&self, ctx: &Ctx) -> ApiResult<api::MachineState> {
        Ok(api::MachineState::from_value(self.state(ctx)? as i64).unwrap_or(api::MachineState::Null))
    }

    fn get_last_state_change(&self, ctx: &Ctx) -> ApiResult<i64> {
        Ok(timestamp_ms(&self.view(ctx)?.last_state_change))
    }

    fn get_state_file_path(&self, ctx: &Ctx) -> ApiResult<String> {
        let m = self.view(ctx)?;
        if m.state_file.is_empty() {
            return Ok(String::new());
        }
        Ok(crate::core::util::absolute(Path::new(&m.state_file), &self.folder(ctx)?).display().to_string())
    }

    fn get_log_folder(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.folder(ctx)?.join("Logs").display().to_string())
    }

    fn get_current_snapshot(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let m = self.view(ctx)?;
        Ok(m.current_snapshot.and_then(|s| obj(SnapshotObj { machine: self.id, id: s })))
    }

    fn get_snapshot_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.view(ctx)?.snapshot_count() as u32)
    }

    fn get_current_state_modified(&self, ctx: &Ctx) -> ApiResult<bool> {
        let m = self.view(ctx)?;
        Ok(m.snapshot.is_some() && m.current_state_modified)
    }

    fn get_shared_folders(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let m = self.view(ctx)?;
        Ok(m.hardware.shared_folders.iter().map(|f| obj(SharedFolderObj::machine(self.clone(), &f.name))).collect())
    }

    fn get_paravirt_provider(&self, ctx: &Ctx) -> ApiResult<api::ParavirtProvider> {
        Ok(m2a(self.view(ctx)?.hardware.paravirt.provider))
    }

    fn set_paravirt_provider(&self, ctx: &Ctx, v: api::ParavirtProvider) -> ApiResult<()> {
        let p = a2m(v)?;
        self.edit(ctx, StateDep::Mutable, |m| {
            m.hardware.paravirt.provider = p;
            Ok(())
        })
    }

    rw!(get_io_cache_enabled, set_io_cache_enabled, bool, |m| m.hardware.io.cache_enabled, |w, v| w.hardware.io.cache_enabled = v);
    rw!(get_io_cache_size, set_io_cache_size, u32, |m| m.hardware.io.cache_size_mb, |w, v| w.hardware.io.cache_size_mb = v);

    fn get_pci_device_assignments(&self, ctx: &Ctx) -> ApiResult<Vec<api::IPCIDeviceAttachment>> {
        self.view(ctx)?;
        Ok(Vec::new())
    }

    fn get_bandwidth_control(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(BandwidthControlObj { m: self.clone() }))
    }

    fn get_autostart_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        let m = self.view(ctx)?;
        Ok(autostart_of(&m, self.settings_path(ctx).ok().as_deref()).0)
    }

    fn set_autostart_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        edit_autostart(self, ctx, |a| a.enabled = v)
    }

    fn get_autostart_delay(&self, ctx: &Ctx) -> ApiResult<u32> {
        let m = self.view(ctx)?;
        Ok(autostart_of(&m, self.settings_path(ctx).ok().as_deref()).1)
    }

    fn set_autostart_delay(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
        edit_autostart(self, ctx, |a| a.delay = v)
    }

    fn get_autostop_type(&self, ctx: &Ctx) -> ApiResult<api::AutostopType> {
        let m = self.view(ctx)?;
        Ok(api::AutostopType::from_name(&autostart_of(&m, self.settings_path(ctx).ok().as_deref()).2).unwrap_or(api::AutostopType::Disabled))
    }

    fn set_autostop_type(&self, ctx: &Ctx, v: api::AutostopType) -> ApiResult<()> {
        let t = v.name().parse::<vbox_model::machine::AutostopType>().map_err(|_| ApiError::invalid_arg(format!("Invalid autostop type {}", v.name())))?;
        edit_autostart(self, ctx, |a| a.autostop = t)
    }

    fn get_default_frontend(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.view(ctx)?.extra_data.get(DEFAULT_FRONTEND_KEY).cloned().unwrap_or_default())
    }

    fn set_default_frontend(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, StateDep::MutableOrSavedOrRunning, |m| {
            if v.is_empty() {
                m.extra_data.remove(DEFAULT_FRONTEND_KEY);
            } else {
                m.extra_data.insert(DEFAULT_FRONTEND_KEY.into(), v);
            }
            Ok(())
        })
    }

    fn get_usb_proxy_available(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }

    rw!(get_paravirt_debug, set_paravirt_debug, String, |m| m.hardware.paravirt.debug, |w, v| w.hardware.paravirt.debug = v);
    rw!(get_cpu_profile, set_cpu_profile, String, |m| m.hardware.cpu.profile, |w, v| w.hardware.cpu.profile = v);

    fn get_state_key_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(String::new())
    }

    fn get_state_key_store(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(String::new())
    }

    fn get_log_key_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(String::new())
    }

    fn get_log_key_store(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(String::new())
    }

    fn lock_machine(&self, ctx: &Ctx, session: Option<ObjArc>, lock_type: api::LockType) -> ApiResult<()> {
        let s = session_of(&session)?;
        if !self.is_registered() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        ctx.core().machine_info(&self.id)?;
        s.lock(self.id, lock_type)
    }

    fn launch_vm_process(&self, ctx: &Ctx, session: Option<ObjArc>, name: String, _environment_changes: Vec<String>) -> ApiResult<Option<ObjArc>> {
        let s = session_of(&session)?;
        if !self.is_registered() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        let me: ObjArc = Arc::new(self.clone());
        let p = s.launch(&self.srv(ctx), self.id, &name, false, Some(me))?;
        Ok(Some(p as ObjArc))
    }

    fn set_boot_order(&self, ctx: &Ctx, position: u32, device: api::DeviceType) -> ApiResult<()> {
        if position < 1 || position as usize > vbox_model::BOOT_POSITIONS {
            return Err(ApiError::invalid_arg(format!("Invalid boot position: {position} (must be in range [1, {}])", vbox_model::BOOT_POSITIONS)));
        }
        let d: vbox_model::BootDevice = a2m(device)?;
        self.edit(ctx, StateDep::Mutable, |m| {
            let bo = &mut m.hardware.boot_order;
            bo.resize(vbox_model::BOOT_POSITIONS, vbox_model::BootDevice::None);
            bo[position as usize - 1] = d;
            Ok(())
        })
    }

    fn get_boot_order(&self, ctx: &Ctx, position: u32) -> ApiResult<api::DeviceType> {
        if position < 1 || position as usize > vbox_model::BOOT_POSITIONS {
            return Err(ApiError::invalid_arg(format!("Invalid boot position: {position} (must be in range [1, {}])", vbox_model::BOOT_POSITIONS)));
        }
        let m = self.view(ctx)?;
        Ok(m.hardware.boot_order.get(position as usize - 1).map_or(api::DeviceType::Null, |d| m2a(*d)))
    }

    fn attach_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, type_: api::DeviceType, medium: Option<ObjArc>) -> ApiResult<()> {
        let kind: vbox_model::DeviceType = a2m(type_)?;
        let med = attach_medium(ctx, medium_arg(&medium)?)?;
        if kind == vbox_model::DeviceType::HardDisk && med == AttachMedium::Empty {
            return Err(ApiError::invalid_arg("No medium specified for a hard disk attachment"));
        }
        let (p, d) = (port(controller_port, "port")?, port(device, "device")?);
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            let c = st
                .model
                .hardware
                .controller_mut(&name)
                .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a storage controller named '{name}'")))?;
            if c.attachment(p, d).is_some() {
                return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Medium already attached to port {p}, device {d} of controller '{name}'")));
            }
            let mut a = Attachment { kind, port: p, device: d, ..Default::default() };
            match med {
                AttachMedium::Medium(u) => a.medium = Some(u),
                AttachMedium::HostDrive(h) => a.host_drive = h.display().to_string(),
                AttachMedium::Empty => {}
            }
            c.attachments.push(a);
            return Ok(());
        }
        let req = AttachRequest::new(name, p, d, kind, med);
        self.core_op(ctx, StateDep::MutableOrRunning, |c| c.attach_device(&self.id, &req)).map(|_| ())
    }

    fn attach_device_without_medium(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, type_: api::DeviceType) -> ApiResult<()> {
        if type_ == api::DeviceType::HardDisk {
            return Err(ApiError::invalid_arg("Cannot attach a hard disk without a medium"));
        }
        self.attach_device(ctx, name, controller_port, device, type_, None)
    }

    fn detach_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32) -> ApiResult<()> {
        let (p, d) = (port(controller_port, "port")?, port(device, "device")?);
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            let c = st.model.hardware.controller_mut(&name).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "No such controller"))?;
            let before = c.attachments.len();
            c.attachments.retain(|a| !(a.port == p && a.device == d));
            if c.attachments.len() == before {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, "No storage device attached there"));
            }
            return Ok(());
        }
        self.core_op(ctx, StateDep::MutableOrRunning, |c| c.detach_device(&self.id, &name, p, d))
    }

    fn passthrough_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, passthrough: bool) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.passthrough = passthrough)
    }

    fn temporary_eject_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, temporary_eject: bool) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.temp_eject = temporary_eject)
    }

    fn non_rotational_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, non_rotational: bool) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.non_rotational = non_rotational)
    }

    fn set_auto_discard_for_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, discard: bool) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.discard = discard)
    }

    fn set_hot_pluggable_for_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, hot_pluggable: bool) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.hot_pluggable = hot_pluggable)
    }

    fn set_bandwidth_group_for_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, bandwidth_group: Option<ObjArc>) -> ApiResult<()> {
        let g = bandwidth_group
            .as_ref()
            .and_then(|o| o.as_any().downcast_ref::<BandwidthGroupObj>())
            .map(|g| g.name.clone())
            .ok_or_else(|| ApiError::invalid_arg("Not a bandwidth group"))?;
        self.flags(ctx, &name, controller_port, device, |a| a.bandwidth_group = g)
    }

    fn set_no_bandwidth_group_for_device(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32) -> ApiResult<()> {
        self.flags(ctx, &name, controller_port, device, |a| a.bandwidth_group.clear())
    }

    fn unmount_medium(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, force: bool) -> ApiResult<()> {
        let (p, d) = (port(controller_port, "port")?, port(device, "device")?);
        self.core_op(ctx, StateDep::MutableOrRunning, |c| c.mount_medium(&self.id, &name, p, d, AttachMedium::Empty, force))
    }

    fn mount_medium(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32, medium: Option<ObjArc>, force: bool) -> ApiResult<()> {
        let (p, d) = (port(controller_port, "port")?, port(device, "device")?);
        let med = attach_medium(ctx, medium_arg(&medium)?)?;
        self.core_op(ctx, StateDep::MutableOrRunning, |c| c.mount_medium(&self.id, &name, p, d, med, force))
    }

    fn get_medium(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32) -> ApiResult<Option<ObjArc>> {
        let a = self.attachment(ctx, &name, controller_port, device)?;
        Ok(attachment_struct(self, &name, &a).medium)
    }

    fn get_medium_attachments_of_controller(&self, ctx: &Ctx, name: String) -> ApiResult<Vec<api::IMediumAttachment>> {
        let c = self.ctl_settings(ctx, &name)?;
        Ok(c.attachments.iter().map(|a| attachment_struct(self, &name, a)).collect())
    }

    fn get_medium_attachment(&self, ctx: &Ctx, name: String, controller_port: i32, device: i32) -> ApiResult<api::IMediumAttachment> {
        let a = self.attachment(ctx, &name, controller_port, device)?;
        Ok(attachment_struct(self, &name, &a))
    }

    fn get_network_adapter(&self, ctx: &Ctx, slot: u32) -> ApiResult<Option<ObjArc>> {
        let m = self.view(ctx)?;
        let max = vbox_model::validate::max_network_adapters(m.hardware.platform.chipset);
        if slot >= max {
            return Err(ApiError::invalid_arg(format!("Invalid slot number: {slot} (must be in range [0, {}])", max - 1)));
        }
        Ok(obj(NetworkAdapterObj { m: self.clone(), slot }))
    }

    fn add_storage_controller(&self, ctx: &Ctx, name: String, connection_type: api::StorageBus) -> ApiResult<Option<ObjArc>> {
        let bus: vbox_model::StorageBus = a2m(connection_type)?;
        let kind = default_controller(bus);
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            if st.model.hardware.controller(&name).is_some() {
                return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Storage controller named '{name}' already exists")));
            }
            let instance = st.model.hardware.storage_controllers.iter().filter(|c| c.bus() == bus).count() as u32;
            let mut c = vbox_model::StorageController::new(name.clone(), kind);
            c.instance = instance;
            st.model.hardware.storage_controllers.push(c);
        } else {
            self.core_op(ctx, StateDep::Mutable, |c| c.add_storage_controller(&self.id, &name, kind, &ControllerSettings::default()))?;
        }
        Ok(obj(StorageControllerObj { m: self.clone(), name }))
    }

    fn get_storage_controller_by_name(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        self.ctl_settings(ctx, &name)?;
        Ok(obj(StorageControllerObj { m: self.clone(), name }))
    }

    fn get_storage_controller_by_instance(&self, ctx: &Ctx, connection_type: api::StorageBus, instance: u32) -> ApiResult<Option<ObjArc>> {
        let bus: vbox_model::StorageBus = a2m(connection_type)?;
        let m = self.view(ctx)?;
        let c = m
            .hardware
            .storage_controllers
            .iter()
            .find(|c| c.bus() == bus && c.instance == instance)
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a storage controller with instance number '{instance}'")))?;
        Ok(obj(StorageControllerObj { m: self.clone(), name: c.name.clone() }))
    }

    fn remove_storage_controller(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            let before = st.model.hardware.storage_controllers.len();
            st.model.hardware.storage_controllers.retain(|c| c.name != name);
            if st.model.hardware.storage_controllers.len() == before {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a storage controller named '{name}'")));
            }
            return Ok(());
        }
        self.core_op(ctx, StateDep::Mutable, |c| c.remove_storage_controller(&self.id, &name))
    }

    fn set_storage_controller_bootable(&self, ctx: &Ctx, name: String, bootable: bool) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            let c = st.model.hardware.controller_mut(&name).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "No such controller"))?;
            c.bootable = bootable;
            return Ok(());
        }
        let s = ControllerSettings { bootable: Some(bootable), ..Default::default() };
        self.core_op(ctx, StateDep::Mutable, |c| c.modify_storage_controller(&self.id, &name, &s))
    }

    fn add_usb_controller(&self, ctx: &Ctx, name: String, type_: api::USBControllerType) -> ApiResult<Option<ObjArc>> {
        let kind = a2m(type_)?;
        let n2 = name.clone();
        self.edit(ctx, StateDep::Mutable, |m| {
            if m.hardware.usb.controllers.iter().any(|c| c.name == n2) {
                return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("USB controller named '{n2}' already exists")));
            }
            m.hardware.usb.controllers.push(vbox_model::UsbController { name: n2, kind });
            Ok(())
        })?;
        Ok(obj(UsbControllerObj { m: self.clone(), name }))
    }

    fn remove_usb_controller(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        self.edit(ctx, StateDep::Mutable, |m| {
            let before = m.hardware.usb.controllers.len();
            m.hardware.usb.controllers.retain(|c| c.name != name);
            if before == m.hardware.usb.controllers.len() {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("USB controller named '{name}' is not found")));
            }
            Ok(())
        })
    }

    fn get_usb_controller_by_name(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        let m = self.view(ctx)?;
        if !m.hardware.usb.controllers.iter().any(|c| c.name == name) {
            return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a USB controller named '{name}'")));
        }
        Ok(obj(UsbControllerObj { m: self.clone(), name }))
    }

    fn get_usb_controller_count_by_type(&self, ctx: &Ctx, type_: api::USBControllerType) -> ApiResult<u32> {
        let kind: vbox_model::UsbControllerType = a2m(type_)?;
        Ok(self.view(ctx)?.hardware.usb.controllers.iter().filter(|c| c.kind == kind).count() as u32)
    }

    fn get_serial_port(&self, _ctx: &Ctx, slot: u32) -> ApiResult<Option<ObjArc>> {
        if slot >= vbox_model::validate::SERIAL_PORT_COUNT {
            return Err(ApiError::invalid_arg(format!("Invalid slot number: {slot} (must be in range [0, {}])", vbox_model::validate::SERIAL_PORT_COUNT - 1)));
        }
        Ok(obj(SerialPortObj { m: self.clone(), slot }))
    }

    fn get_parallel_port(&self, _ctx: &Ctx, slot: u32) -> ApiResult<Option<ObjArc>> {
        if slot >= vbox_model::validate::PARALLEL_PORT_COUNT {
            return Err(ApiError::invalid_arg(format!("Invalid slot number: {slot} (must be in range [0, {}])", vbox_model::validate::PARALLEL_PORT_COUNT - 1)));
        }
        Ok(obj(ParallelPortObj { m: self.clone(), slot }))
    }

    fn get_extra_data_keys(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.view(ctx)?.extra_data.keys().cloned().collect())
    }

    fn get_extra_data(&self, ctx: &Ctx, key: String) -> ApiResult<String> {
        Ok(self.view(ctx)?.extra_data.get(&key).cloned().unwrap_or_default())
    }

    fn set_extra_data(&self, ctx: &Ctx, key: String, value: String) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            let mut st = n.st.lock().unwrap();
            if value.is_empty() {
                st.model.extra_data.remove(&key);
            } else {
                st.model.extra_data.insert(key, value);
            }
            return Ok(());
        }
        Ok(ctx.core().set_extra_data(&self.id, &key, &value)?)
    }

    fn save_settings(&self, ctx: &Ctx) -> ApiResult<()> {
        self.save(ctx)
    }

    fn discard_settings(&self, ctx: &Ctx) -> ApiResult<()> {
        match &self.mode {
            Mode::Session(s) => {
                s.check_machine(&self.id)?;
                s.state().pending = None;
                Ok(())
            }
            _ if self.unregistered().is_some() => Ok(()),
            _ => Err(not_mutable(self.state(ctx)?)),
        }
    }

    fn unregister(&self, ctx: &Ctx, cleanup_mode: api::CleanupMode) -> ApiResult<Vec<Option<ObjArc>>> {
        if !self.is_registered() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        let mode = match cleanup_mode {
            api::CleanupMode::UnregisterOnly => CleanupMode::UnregisterOnly,
            api::CleanupMode::DetachAllReturnNone => CleanupMode::DetachAllReturnNone,
            api::CleanupMode::DetachAllReturnHardDisksOnly => CleanupMode::DetachAllReturnHardDisksOnly,
            api::CleanupMode::Full => CleanupMode::Full,
            api::CleanupMode::DetachAllReturnHardDisksAndVMRemovable => CleanupMode::DetachAllReturnHardDisksAndVmRemovable,
        };
        let un = ctx.core().unregister_machine(&self.id, mode)?;
        let media = un.media.iter().map(|d| obj(MediumObj::detached(d.clone()))).collect();
        ctx.srv.unregistered.lock().unwrap().insert(self.id, un);
        Ok(media)
    }

    fn delete_config(&self, ctx: &Ctx, media: Vec<Option<ObjArc>>) -> ApiResult<Option<ObjArc>> {
        let mut un = ctx
            .srv
            .unregistered
            .lock()
            .unwrap()
            .remove(&self.id)
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot delete settings of a registered machine"))?;
        let mut keep = Vec::new();
        for m in media.iter().flatten() {
            if let Some(mo) = m.as_any().downcast_ref::<MediumObj>()
                && let Ok(u) = mo.uuid(ctx)
            {
                keep.push(u);
            }
        }
        un.media.retain(|d| keep.contains(&d.uuid));
        let core = ctx.core().clone();
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Deleting files", (un.media.len() as u32).max(1), Some(me), move |p| {
            core.delete_config(&un, p).map_err(ApiError::from)
        });
        Ok(Some(p as ObjArc))
    }

    fn export_to(&self, ctx: &Ctx, appliance: Option<ObjArc>, location: String) -> ApiResult<Option<ObjArc>> {
        let a = appliance.as_ref().and_then(|o| o.as_any().downcast_ref::<ApplianceObj>()).ok_or_else(|| ApiError::invalid_arg("Not an appliance"))?;
        if !self.is_registered() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is not registered"));
        }
        a.add_export(ctx, self.id, &location)
    }

    fn find_snapshot(&self, ctx: &Ctx, name_or_id: String) -> ApiResult<Option<ObjArc>> {
        if name_or_id.is_empty() {
            let m = self.view(ctx)?;
            let root = m.snapshot.as_ref().ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "This machine does not have any snapshots"))?;
            return Ok(obj(SnapshotObj { machine: self.id, id: root.uuid }));
        }
        let s = ctx.core().find_snapshot(&self.id, &name_or_id)?;
        Ok(obj(SnapshotObj { machine: self.id, id: s }))
    }

    fn create_shared_folder(&self, ctx: &Ctx, name: String, host_path: String, writable: bool, automount: bool, auto_mount_point: String) -> ApiResult<()> {
        let f = vbox_model::SharedFolder { name, host_path, writable, auto_mount: automount, auto_mount_point, symlink_policy: None };
        if let Some(n) = self.unregistered() {
            n.st.lock().unwrap().model.hardware.shared_folders.push(f);
            return Ok(());
        }
        self.core_op(ctx, StateDep::MutableOrSavedOrRunning, |c| c.add_shared_folder(&self.id, &f, false))
    }

    fn remove_shared_folder(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        if let Some(n) = self.unregistered() {
            n.st.lock().unwrap().model.hardware.shared_folders.retain(|f| f.name != name);
            return Ok(());
        }
        self.core_op(ctx, StateDep::MutableOrSavedOrRunning, |c| c.remove_shared_folder(&self.id, &name, false))
    }

    fn can_show_console_window(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }

    fn get_guest_property(&self, ctx: &Ctx, name: String) -> ApiResult<(String, i64, String)> {
        Ok(match ctx.core().guest_property(&self.id, &name)? {
            Some(p) => (p.value, p.timestamp as i64, p.flags),
            None => (String::new(), 0, String::new()),
        })
    }

    fn get_guest_property_value(&self, ctx: &Ctx, property: String) -> ApiResult<String> {
        Ok(ctx.core().guest_property(&self.id, &property)?.map(|p| p.value).unwrap_or_default())
    }

    fn get_guest_property_timestamp(&self, ctx: &Ctx, property: String) -> ApiResult<i64> {
        Ok(ctx.core().guest_property(&self.id, &property)?.map_or(0, |p| p.timestamp as i64))
    }

    fn set_guest_property(&self, ctx: &Ctx, property: String, value: String, flags: String) -> ApiResult<()> {
        if value.is_empty() {
            return Ok(ctx.core().delete_guest_property(&self.id, &property)?);
        }
        Ok(ctx.core().set_guest_property(&self.id, &property, &value, Some(&flags))?)
    }

    fn set_guest_property_value(&self, ctx: &Ctx, property: String, value: String) -> ApiResult<()> {
        if value.is_empty() {
            return Ok(ctx.core().delete_guest_property(&self.id, &property)?);
        }
        Ok(ctx.core().set_guest_property(&self.id, &property, &value, None)?)
    }

    fn delete_guest_property(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        Ok(ctx.core().delete_guest_property(&self.id, &name)?)
    }

    fn enumerate_guest_properties(&self, ctx: &Ctx, patterns: String) -> ApiResult<(Vec<String>, Vec<String>, Vec<i64>, Vec<String>)> {
        let props = ctx.core().enumerate_guest_properties(&self.id, &patterns)?;
        let mut out = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for p in props {
            out.0.push(p.name);
            out.1.push(p.value);
            out.2.push(p.timestamp as i64);
            out.3.push(p.flags);
        }
        Ok(out)
    }

    fn hot_plug_cpu(&self, ctx: &Ctx, cpu: u32) -> ApiResult<()> {
        self.edit(ctx, StateDep::MutableOrRunning, |m| {
            if !m.hardware.cpu.hotplug {
                return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "CPU hotplugging is not enabled"));
            }
            if cpu >= m.hardware.cpu.count {
                return Err(ApiError::invalid_arg(format!("CPU id exceeds number of possible CPUs [0:{}]", m.hardware.cpu.count - 1)));
            }
            if m.hardware.cpu.attached.contains(&cpu) {
                return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("CPU {cpu} is already attached")));
            }
            m.hardware.cpu.attached.push(cpu);
            m.hardware.cpu.attached.sort_unstable();
            Ok(())
        })
    }

    fn hot_unplug_cpu(&self, ctx: &Ctx, cpu: u32) -> ApiResult<()> {
        self.edit(ctx, StateDep::MutableOrRunning, |m| {
            if !m.hardware.cpu.hotplug {
                return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "CPU hotplugging is not enabled"));
            }
            if cpu == 0 {
                return Err(ApiError::invalid_arg("It is not possible to detach CPU 0"));
            }
            if !m.hardware.cpu.attached.contains(&cpu) {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("CPU {cpu} is not attached")));
            }
            m.hardware.cpu.attached.retain(|c| *c != cpu);
            Ok(())
        })
    }

    fn get_cpu_status(&self, ctx: &Ctx, cpu: u32) -> ApiResult<bool> {
        let m = self.view(ctx)?;
        Ok(if m.hardware.cpu.hotplug { m.hardware.cpu.attached.contains(&cpu) || cpu == 0 } else { cpu < m.hardware.cpu.count })
    }

    fn get_effective_paravirt_provider(&self, ctx: &Ctx) -> ApiResult<api::ParavirtProvider> {
        use vbox_model::ParavirtProvider as P;
        let m = self.view(ctx)?;
        let t = vbox_model::ostype::find_or_other(&m.os_type);
        Ok(match m.hardware.paravirt.provider {
            P::Default if t.is_windows() => api::ParavirtProvider::HyperV,
            P::Default if t.is_linux() => api::ParavirtProvider::KVM,
            P::Default => api::ParavirtProvider::None,
            P::Legacy if t.id.starts_with("MacOS") => api::ParavirtProvider::Minimal,
            P::Legacy => api::ParavirtProvider::None,
            p => m2a(p),
        })
    }

    fn query_log_filename(&self, ctx: &Ctx, idx: u32) -> ApiResult<String> {
        let dir = self.folder(ctx)?.join("Logs");
        let name = if idx == 0 { "VBox.log".to_string() } else { format!("VBox.log.{idx}") };
        let p = dir.join(&name);
        if p.exists() {
            return Ok(p.display().to_string());
        }
        let alt = dir.join(if idx == 0 { "oxyvm.log".to_string() } else { format!("oxyvm.log.{idx}") });
        Ok(if alt.exists() { alt.display().to_string() } else { String::new() })
    }

    fn read_log(&self, ctx: &Ctx, idx: u32, offset: i64, size: i64) -> ApiResult<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let f = self.query_log_filename(ctx, idx)?;
        if f.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::IprtError, format!("Could not open log file {idx}")));
        }
        let size = size.clamp(0, 32 * 1024 * 1024) as usize;
        let mut file = std::fs::File::open(&f).map_err(|e| ApiError::code(crate::core::ResultCode::IprtError, format!("Could not open log file '{f}' ({e})")))?;
        file.seek(SeekFrom::Start(offset.max(0) as u64)).map_err(|e| ApiError::code(crate::core::ResultCode::IprtError, e.to_string()))?;
        let mut buf = vec![0u8; size];
        let n = file.read(&mut buf).map_err(|e| ApiError::code(crate::core::ResultCode::IprtError, e.to_string()))?;
        buf.truncate(n);
        Ok(buf)
    }

    fn clone_to(&self, ctx: &Ctx, target: Option<ObjArc>, mode: api::CloneMode, options: Vec<api::CloneOptions>) -> ApiResult<Option<ObjArc>> {
        let t = MachineObj::of(&target)?;
        let tn = t.unregistered().cloned().ok_or_else(|| ApiError::invalid_arg("The clone target must be a new machine from createMachine"))?;
        let (name, path) = {
            let st = tn.st.lock().unwrap();
            (st.model.name.clone(), st.path.clone())
        };
        let mut o = crate::core::CloneOptions::new(name);
        o.mode = match mode {
            api::CloneMode::MachineState => crate::core::CloneMode::MachineState,
            api::CloneMode::MachineAndChildStates => crate::core::CloneMode::MachineAndChildStates,
            api::CloneMode::AllStates => crate::core::CloneMode::AllStates,
        };
        o.uuid = Some(t.id);
        o.register = false;
        o.base_folder = path.parent().and_then(Path::parent).map(Path::to_path_buf);
        o.format = Some(crate::core::SettingsFormat::of_path(&path));
        if let Mode::Snapshot(s) = &self.mode {
            o.snapshot = Some(*s);
        }
        for op in options {
            match op {
                api::CloneOptions::Link => o.linked = true,
                api::CloneOptions::KeepAllMACs => o.keep_all_macs = true,
                api::CloneOptions::KeepNATMACs => o.keep_nat_macs = true,
                api::CloneOptions::KeepDiskNames => o.keep_disk_names = true,
                api::CloneOptions::KeepHwUUIDs => o.keep_hw_uuids = true,
            }
        }
        if o.linked && o.snapshot.is_none() {
            return Err(ApiError::invalid_arg("Linked clone can only be created from a snapshot"));
        }
        let core = ctx.core().clone();
        let src = self.id;
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Cloning machine", 1, Some(me), move |p| {
            core.clone_vm(&src, &o, p)?;
            let f = read_settings(&path)?;
            tn.st.lock().unwrap().model = f;
            Ok(())
        });
        Ok(Some(p as ObjArc))
    }

    fn move_to(&self, ctx: &Ctx, folder: String, _type: String) -> ApiResult<Option<ObjArc>> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let core = ctx.core().clone();
        let id = self.id;
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Moving machine", 1, Some(me), move |p| core.move_vm(&id, Path::new(&folder), p).map_err(ApiError::from));
        Ok(Some(p as ObjArc))
    }

    fn save_state(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let st = ctx.core().machine_state(&self.id)?;
        if !matches!(st, crate::core::MachineState::Running | crate::core::MachineState::Paused) {
            return Err(ApiError::code(
                crate::core::ResultCode::InvalidVmState,
                format!("Cannot save the execution state as the machine is not running or paused (machine state: {})", st.as_str()),
            ));
        }
        let core = ctx.core().clone();
        let id = self.id;
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Saving the execution state of the virtual machine", 1, Some(me), move |p| {
            core.save_state(&id, p).map_err(ApiError::from)
        });
        Ok(Some(p as ObjArc))
    }

    fn adopt_saved_state(&self, ctx: &Ctx, saved_state_file: String) -> ApiResult<()> {
        self.require_session()?.check_machine(&self.id)?;
        Ok(ctx.core().adopt_saved_state(&self.id, Path::new(&saved_state_file))?)
    }

    fn discard_saved_state(&self, ctx: &Ctx, f_remove_file: bool) -> ApiResult<()> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        // oxy-main refuses while any session holds the machine; release ours around it.
        let st = ctx.core().machine_state(&self.id)?;
        if !st.has_saved_state() {
            return Err(ApiError::code(
                crate::core::ResultCode::InvalidVmState,
                format!("Cannot discard the saved state as the machine is not in the saved state (machine state: {})", st.as_str()),
            ));
        }
        let mut sst = s.state();
        let kind = sst.kind;
        let lock = sst.take_lock();
        drop(sst);
        drop(lock);
        let r = ctx.core().discard_saved_state(&self.id, f_remove_file);
        if matches!(kind, crate::impls::session::Kind::Write) {
            let relock = ctx.core().lock_machine(&self.id, crate::core::LockType::Write)?;
            s.state().put_lock(relock);
        }
        Ok(r?)
    }

    fn take_snapshot(&self, ctx: &Ctx, name: String, description: String, pause: bool) -> ApiResult<(String, Option<ObjArc>)> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::new(&ctx.srv, &format!("Taking a snapshot of the virtual machine '{}'", ctx.core().machine_info(&self.id)?.name), 1, Some(me));
        let r = ctx.core().take_snapshot(&self.id, &name, &description, pause, &p.p);
        match r {
            Ok(u) => {
                p.finish(Ok(()));
                Ok((u.to_string(), Some(p as ObjArc)))
            }
            Err(e) => Err(e.into()),
        }
    }

    fn delete_snapshot(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let snap = crate::impls::parse_uuid(&id)?;
        ctx.core().snapshot(&self.id, &snap)?;
        let core = ctx.core().clone();
        let mid = self.id;
        let me: ObjArc = Arc::new(self.clone());
        let p = ProgressObj::spawn(&ctx.srv, "Deleting snapshot", 1, Some(me), move |p| core.delete_snapshot(&mid, &snap, p).map_err(ApiError::from));
        Ok(Some(p as ObjArc))
    }

    fn delete_snapshot_and_all_children(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let snap = crate::impls::parse_uuid(&id)?;
        let tree = ctx.core().snapshot(&self.id, &snap)?;
        let mut order = Vec::new();
        fn post(s: &vbox_model::Snapshot, out: &mut Vec<Uuid>) {
            for c in &s.children {
                post(c, out);
            }
            out.push(s.uuid);
        }
        post(&tree, &mut order);
        let _ = &tree;
        let core = ctx.core().clone();
        let mid = self.id;
        let me: ObjArc = Arc::new(self.clone());
        let n = order.len() as u32;
        let p = ProgressObj::spawn(&ctx.srv, "Deleting snapshots", n, Some(me), move |p| {
            for (i, u) in order.iter().enumerate() {
                p.set_operation(i as u32, format!("Deleting snapshot {{{u}}}"));
                core.delete_snapshot(&mid, u, &crate::core::Progress::default())?;
            }
            Ok(())
        });
        Ok(Some(p as ObjArc))
    }

    fn delete_snapshot_range(&self, ctx: &Ctx, start_id: String, end_id: String) -> ApiResult<Option<ObjArc>> {
        if start_id != end_id {
            return Err(ApiError::new(crate::rt::E_NOTIMPL, "The snapshot range deletion is not implemented (start and end must be the same snapshot)"));
        }
        self.delete_snapshot(ctx, start_id)
    }

    fn restore_snapshot(&self, ctx: &Ctx, snapshot: Option<ObjArc>) -> ApiResult<Option<ObjArc>> {
        let s = self.require_session()?;
        s.check_machine(&self.id)?;
        let snap = snapshot
            .as_ref()
            .and_then(|o| o.as_any().downcast_ref::<SnapshotObj>())
            .ok_or_else(|| ApiError::invalid_arg("Not a snapshot"))?;
        if snap.machine != self.id {
            return Err(ApiError::invalid_arg("The snapshot belongs to another machine"));
        }
        let r = ctx.core().restore_snapshot(&self.id, &snap.id).map_err(ApiError::from);
        let me: ObjArc = Arc::new(self.clone());
        r?;
        Ok(Some(ProgressObj::completed(&ctx.srv, "Restoring snapshot", Some(me), Ok(())) as ObjArc))
    }

    fn apply_defaults(&self, ctx: &Ctx, _flags: String) -> ApiResult<()> {
        let m = self.view(ctx)?;
        if !m.hardware.storage_controllers.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot apply defaults to a machine which already has storage controllers"));
        }
        let t = vbox_model::ostype::find_or_other(&m.os_type);
        let rec = vbox_model::profile::compat_hardware(t);
        let ctls = rec.storage_controllers.clone();
        self.edit(ctx, StateDep::Mutable, |w| {
            let mut hw = rec.clone();
            hw.storage_controllers = w.hardware.storage_controllers.clone();
            hw.shared_folders = w.hardware.shared_folders.clone();
            hw.guest_properties = w.hardware.guest_properties.clone();
            hw.hardware_uuid = w.hardware.hardware_uuid;
            w.hardware = hw;
            Ok(())
        })?;
        for c in ctls {
            if let Some(n) = self.unregistered() {
                let mut c2 = c.clone();
                c2.attachments.clear();
                n.st.lock().unwrap().model.hardware.storage_controllers.push(c2);
            } else {
                let s = ControllerSettings { port_count: Some(c.port_count), host_io_cache: Some(c.use_host_io_cache), bootable: Some(c.bootable), ..Default::default() };
                self.core_op(ctx, StateDep::Mutable, |core| core.add_storage_controller(&self.id, &c.name, c.kind, &s))?;
            }
        }
        Ok(())
    }
}
