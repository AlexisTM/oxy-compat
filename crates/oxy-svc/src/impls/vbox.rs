// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IVirtualBox`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::{CreateVm, SettingsFormat};
use vbox_model::{DeviceType, Uuid};

use crate::api::{self, IVirtualBox, VERSION_BUILD, VERSION_MAJOR, VERSION_MINOR};
use crate::impls::appliance::ApplianceObj;
use crate::impls::events::EventSourceObj;
use crate::impls::host::HostObj;
use crate::impls::machine::{read_settings, write_settings_in, MachineObj, Mode};
use crate::impls::medium::MediumObj;
use crate::impls::settings::SharedFolderObj;
use crate::impls::sysprops::{guest_os_type, PlatformPropertiesObj, SystemPropertiesObj};
use crate::impls::{a2m, netsvc, obj, parse_uuid};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};
use crate::server::Server;

pub struct VirtualBoxObj {
    events: Arc<crate::impls::events::EventSourceInner>,
}

impl VirtualBoxObj {
    pub fn new(srv: &Arc<Server>) -> VirtualBoxObj {
        VirtualBoxObj { events: srv.global_events() }
    }
}

impl Identity for VirtualBoxObj {
    fn identity(&self) -> String {
        "virtualbox".into()
    }
}

api::vbox_object!(VirtualBoxObj => IVirtualBox);

pub fn version_string() -> String {
    format!("{VERSION_MAJOR}.{VERSION_MINOR}.{VERSION_BUILD}")
}

fn device_of(d: api::DeviceType) -> ApiResult<DeviceType> {
    a2m(d).map_err(|_| ApiError::invalid_arg(format!("Invalid device type {}", d.name())))
}

/// `createMachine` flags: `UUID=...,forceOverwrite=1,directoryIncludesUUID=1`.
fn parse_flags(flags: &str) -> ApiResult<(Option<Uuid>, bool, bool)> {
    let (mut uuid, mut force, mut dir_uuid) = (None, false, false);
    for f in flags.split(',').map(str::trim).filter(|f| !f.is_empty()) {
        let (k, v) = f.split_once('=').unwrap_or((f, "1"));
        let on = matches!(v, "1" | "true" | "on" | "yes");
        match k {
            "UUID" => uuid = Some(parse_uuid(v)?),
            "forceOverwrite" => force = on,
            "directoryIncludesUUID" => dir_uuid = on,
            _ => return Err(ApiError::invalid_arg(format!("Invalid create flag '{k}'"))),
        }
    }
    Ok((uuid, force, dir_uuid))
}

fn compose(base: &Path, group: &str, name: &str, format: SettingsFormat) -> PathBuf {
    let n = crate::core::util::sanitise_machine_filename(name);
    let mut p = base.to_path_buf();
    for c in group.split('/').filter(|c| !c.is_empty()) {
        p.push(c);
    }
    p.push(&n);
    p.push(format!("{n}.{}", format.extension()));
    p
}

impl IVirtualBox for VirtualBoxObj {
    fn get_version(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(version_string())
    }

    fn get_version_normalized(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(version_string())
    }

    fn get_revision(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(0)
    }

    fn get_package_type(&self, _ctx: &Ctx) -> ApiResult<String> {
        let arch = if cfg!(target_pointer_width = "64") { "64BITS" } else { "32BITS" };
        Ok(format!("LINUX_{arch}_GENERIC"))
    }

    fn get_api_version(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(format!("{VERSION_MAJOR}_{VERSION_MINOR}"))
    }

    fn get_api_revision(&self, _ctx: &Ctx) -> ApiResult<i64> {
        Ok(((u64::from(VERSION_MAJOR) << 56) | (u64::from(VERSION_MINOR) << 48) | (u64::from(VERSION_BUILD) << 40) | 1) as i64)
    }

    fn get_home_folder(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(vbox_cli::store::store_dir().display().to_string())
    }

    fn get_settings_file_path(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(vbox_cli::store::store_dir().join("VirtualBox.xml").display().to_string())
    }

    fn get_host(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(HostObj))
    }

    fn get_system_properties(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(SystemPropertiesObj))
    }

    fn get_machines(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().machines()?.into_iter().map(|u| obj(MachineObj::registered(u))).collect())
    }

    fn get_machine_groups(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        let mut g = BTreeSet::new();
        for u in ctx.core().machines()? {
            if let Ok(i) = ctx.core().machine_info(&u) {
                g.extend(i.machine.groups);
            }
        }
        Ok(g.into_iter().collect())
    }

    fn get_hard_disks(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        self.media(ctx, DeviceType::HardDisk)
    }

    fn get_dvd_images(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        self.media(ctx, DeviceType::Dvd)
    }

    fn get_floppy_images(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        self.media(ctx, DeviceType::Floppy)
    }

    fn get_progress_operations(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let m = ctx.srv.progresses.lock().unwrap();
        Ok(m.values().filter_map(|w| w.upgrade()).filter(|p| !p.is_done()).map(|p| Some(p as ObjArc)).collect())
    }

    fn get_guest_os_types(&self, _ctx: &Ctx) -> ApiResult<Vec<api::IGuestOSType>> {
        Ok(vbox_model::ostype::all().iter().map(guest_os_type).collect())
    }

    fn get_guest_os_families(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        let mut v: Vec<String> = Vec::new();
        for t in vbox_model::ostype::all() {
            if !v.iter().any(|f| f == t.family_id) {
                v.push(t.family_id.to_string());
            }
        }
        Ok(v)
    }

    fn get_shared_folders(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().global_config()?.shared_folders.iter().map(|f| obj(SharedFolderObj::global(&f.name))).collect())
    }

    fn get_event_source(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(EventSourceObj::new(self.events.clone())))
    }

    fn get_internal_networks(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(ctx.core().internal_networks()?)
    }

    fn get_dhcp_servers(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().dhcp_servers()?.iter().map(|s| netsvc::dhcp_obj(&s.network_name)).collect())
    }

    fn get_nat_networks(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().nat_networks()?.iter().map(|n| netsvc::nat_obj(&n.name)).collect())
    }

    fn get_host_only_networks(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().host_only_networks()?.iter().map(|h| netsvc::host_only_obj(h.id)).collect())
    }

    fn create_dhcp_server(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        ctx.core().create_dhcp_server(&name)?;
        Ok(netsvc::dhcp_obj(&name))
    }

    fn find_dhcp_server_by_network_name(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        ctx.core().find_dhcp_server(&name)?;
        Ok(netsvc::dhcp_obj(&name))
    }

    fn remove_dhcp_server(&self, ctx: &Ctx, server: Option<ObjArc>) -> ApiResult<()> {
        Ok(ctx.core().remove_dhcp_server(&netsvc::dhcp_server_of(&server)?)?)
    }

    fn create_nat_network(&self, ctx: &Ctx, network_name: String) -> ApiResult<Option<ObjArc>> {
        ctx.core().create_nat_network(&network_name)?;
        Ok(netsvc::nat_obj(&network_name))
    }

    fn find_nat_network_by_name(&self, ctx: &Ctx, network_name: String) -> ApiResult<Option<ObjArc>> {
        ctx.core().find_nat_network(&network_name)?;
        Ok(netsvc::nat_obj(&network_name))
    }

    fn remove_nat_network(&self, ctx: &Ctx, network: Option<ObjArc>) -> ApiResult<()> {
        Ok(ctx.core().remove_nat_network(&netsvc::nat_network_of(&network)?)?)
    }

    fn create_host_only_network(&self, ctx: &Ctx, network_name: String) -> ApiResult<Option<ObjArc>> {
        Ok(netsvc::host_only_obj(ctx.core().create_host_only_network(&network_name)?))
    }

    fn find_host_only_network_by_name(&self, ctx: &Ctx, network_name: String) -> ApiResult<Option<ObjArc>> {
        let h = ctx.core().host_only_networks()?.into_iter().find(|h| h.name == network_name).ok_or_else(|| {
            ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a host-only network named '{network_name}'"))
        })?;
        Ok(netsvc::host_only_obj(h.id))
    }

    fn find_host_only_network_by_id(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let u = parse_uuid(&id)?;
        let h = ctx.core().host_only_networks()?.into_iter().find(|h| h.id == u).ok_or_else(|| {
            ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a host-only network with UUID {{{u}}}"))
        })?;
        Ok(netsvc::host_only_obj(h.id))
    }

    fn remove_host_only_network(&self, ctx: &Ctx, network: Option<ObjArc>) -> ApiResult<()> {
        Ok(ctx.core().remove_host_only_network(&netsvc::host_only_network_of(&network)?.to_string())?)
    }

    fn get_generic_network_drivers(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        let mut s = BTreeSet::new();
        for u in ctx.core().machines()? {
            if let Ok(i) = ctx.core().machine_info(&u) {
                s.extend(i.machine.hardware.network_adapters.iter().filter(|n| !n.generic_driver.is_empty()).map(|n| n.generic_driver.clone()));
            }
        }
        Ok(s.into_iter().collect())
    }

    fn compose_machine_filename(&self, ctx: &Ctx, name: String, group: String, create_flags: String, base_folder: String) -> ApiResult<String> {
        let (uuid, _, dir_uuid) = parse_flags(&create_flags)?;
        let base = if base_folder.is_empty() { ctx.core().default_machine_folder()? } else { PathBuf::from(base_folder) };
        let dir_name = match (dir_uuid, uuid) {
            (true, Some(u)) => format!("{name} ({u})"),
            _ => name.clone(),
        };
        let mut p = compose(&base, &group, &dir_name, SettingsFormat::Vbox);
        if dir_uuid {
            p.set_file_name(format!("{}.vbox", crate::core::util::sanitise_machine_filename(&name)));
        }
        Ok(p.display().to_string())
    }

    fn get_platform_properties(&self, _ctx: &Ctx, architecture: api::PlatformArchitecture) -> ApiResult<Option<ObjArc>> {
        let arch = a2m(architecture)?;
        Ok(obj(PlatformPropertiesObj { arch }))
    }

    fn create_machine(
        &self,
        ctx: &Ctx,
        settings_file: String,
        name: String,
        platform: api::PlatformArchitecture,
        groups: Vec<String>,
        os_type_id: String,
        flags: String,
        cipher: String,
        password_id: String,
        password: String,
    ) -> ApiResult<Option<ObjArc>> {
        let keys = if !password.is_empty() && !password_id.is_empty() {
            let k = new_vm_key_stores(&cipher, &password, &password_id)?;
            ctx.core().add_encryption_password(&password_id, &vbox_settings::Password(password.clone()))?;
            Some(k)
        } else {
            None
        };
        let (uuid, force, dir_uuid) = parse_flags(&flags)?;
        let mut o = CreateVm::new(name.clone());
        o.groups = groups.iter().filter(|g| !g.is_empty()).cloned().collect();
        o.os_type = (!os_type_id.is_empty()).then(|| os_type_id.clone());
        o.uuid = uuid;
        o.register = false;
        let path = if settings_file.is_empty() {
            let base = ctx.core().default_machine_folder()?;
            let group = o.groups.first().cloned().unwrap_or_default();
            let mut p = compose(&base, &group, &name, SettingsFormat::Vbox);
            if dir_uuid && let Some(u) = uuid {
                let dir = p.parent().and_then(Path::parent).map(|d| d.join(format!("{} ({u})", crate::core::util::sanitise_machine_filename(&name)))).unwrap_or_default();
                p = dir.join(p.file_name().unwrap_or_default());
            }
            p
        } else {
            PathBuf::from(&settings_file)
        };
        if path.exists() {
            if !force {
                return Err(ApiError::code(crate::core::ResultCode::FileError, format!("Machine settings file '{}' already exists", path.display())));
            }
            let _ = std::fs::remove_file(&path);
        }
        if platform != api::PlatformArchitecture::None && a2m::<vbox_model::PlatformArchitecture, _>(platform)? != crate::impls::sysprops::host_architecture() {
            return Err(ApiError::code(crate::core::ResultCode::NotSupported, format!("Platform architecture {} is not supported on this host", platform.name())));
        }
        // oxy-main writes the file at creation; VirtualBox only does on saveSettings, so undo it.
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut new_dirs = Vec::new();
        let mut d = Some(dir.as_path());
        while let Some(x) = d {
            if x.exists() {
                break;
            }
            new_dirs.push(x.to_path_buf());
            d = x.parent();
        }
        o.settings_file = Some(path.clone());
        let (_, written) = ctx.core().create_vm(&o)?;
        let model = read_settings(&written);
        let _ = std::fs::remove_file(&written);
        for x in &new_dirs {
            let _ = std::fs::remove_dir(x);
        }
        let mut model = model?;
        model.directory_includes_uuid = dir_uuid;
        if let Some((enc, nvram)) = keys {
            model.hardware.firmware.nvram_key_id = enc.key_id.clone();
            model.hardware.firmware.nvram_key_store = nvram;
            if model.hardware.firmware.nvram_path.is_empty() {
                model.hardware.firmware.nvram_path = format!("{}.nvram", model.name);
            }
            model.encryption = enc;
        }
        Ok(obj(MachineObj::new_machine(model, written)))
    }

    fn open_machine(&self, ctx: &Ctx, settings_file: String, password: String) -> ApiResult<Option<ObjArc>> {
        let path = crate::core::util::absolute(Path::new(&settings_file), &std::env::current_dir().unwrap_or_default());
        let header = std::fs::read_to_string(&path).ok().and_then(|t| vbox_settings::encryption_header(&t).ok().flatten());
        let m = match header {
            Some(h) => {
                if password.is_empty() {
                    return Err(ApiError::code(
                        crate::core::ResultCode::PasswordIncorrect,
                        format!("Decryption of the machine {{{}}} failed. Incorrect or unknown password", h.uuid),
                    ));
                }
                let f = vbox_settings::MachineFile::load_with_password(&path, &vbox_settings::Password::from(password.as_str())).map_err(|e| match e {
                    vbox_settings::Error::PasswordIncorrect { .. } => ApiError::code(
                        crate::core::ResultCode::PasswordIncorrect,
                        format!("Decryption of the machine {{{}}} failed. Incorrect or unknown password", h.uuid),
                    ),
                    e => ApiError::code(crate::core::ResultCode::FileError, e.to_string()),
                })?;
                ctx.core().add_encryption_password(&h.key_id, &vbox_settings::Password(password.clone()))?;
                f.machine
            }
            None => read_settings(&path)?,
        };
        Ok(obj(MachineObj::new_machine(m, path)))
    }

    fn register_machine(&self, ctx: &Ctx, machine: Option<ObjArc>) -> ApiResult<()> {
        let m = MachineObj::of(&machine)?;
        let Mode::New(n) = &m.mode else {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is already registered"));
        };
        let mut st = n.st.lock().unwrap();
        if st.registered {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The machine is already registered"));
        }
        write_settings_in(ctx.core(), &st.model, &st.path)?;
        ctx.core().register_vm(&st.path)?;
        st.registered = true;
        Ok(())
    }

    fn find_machine(&self, ctx: &Ctx, name_or_id: String) -> ApiResult<Option<ObjArc>> {
        let u = ctx.core().find_machine(&name_or_id)?;
        Ok(obj(MachineObj::registered(u)))
    }

    fn get_machines_by_groups(&self, ctx: &Ctx, groups: Vec<String>) -> ApiResult<Vec<Option<ObjArc>>> {
        let mut out = Vec::new();
        for u in ctx.core().machines()? {
            if let Ok(i) = ctx.core().machine_info(&u)
                && i.machine.groups.iter().any(|g| groups.contains(g))
            {
                out.push(obj(MachineObj::registered(u)));
            }
        }
        Ok(out)
    }

    fn get_machine_states(&self, ctx: &Ctx, machines: Vec<Option<ObjArc>>) -> ApiResult<Vec<api::MachineState>> {
        machines
            .iter()
            .map(|m| {
                let mo = MachineObj::of(m)?;
                let s = mo.state(ctx)?;
                Ok(api::MachineState::from_value(s as i64).unwrap_or(api::MachineState::Null))
            })
            .collect()
    }

    fn create_appliance(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(ApplianceObj::new()))
    }

    fn create_unattended_installer(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Err(ApiError::code(crate::core::ResultCode::NotSupported, "Unattended installation is not offered by this service"))
    }

    fn create_medium(&self, ctx: &Ctx, format: String, location: String, _access_mode: api::AccessMode, a_device_type_type: api::DeviceType) -> ApiResult<Option<ObjArc>> {
        let dev = device_of(a_device_type_type)?;
        if dev == DeviceType::Dvd {
            return Err(ApiError::invalid_arg("Cannot create DVD images"));
        }
        let loc = crate::core::util::absolute(Path::new(&location), &std::env::current_dir().unwrap_or_default());
        if ctx.core().find_medium(&loc.display().to_string(), None).is_ok() {
            return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Medium '{}' is already registered", loc.display())));
        }
        let fmt = if format.is_empty() && dev == DeviceType::HardDisk {
            let f = ctx.core().global_config()?.system_properties.default_hard_disk_format;
            if f.is_empty() { "VDI".into() } else { f }
        } else if format.is_empty() {
            "RAW".into()
        } else {
            format
        };
        Ok(obj(MediumObj::new_medium(loc, fmt, dev)))
    }

    fn open_medium(&self, ctx: &Ctx, location: String, device_type: api::DeviceType, _access_mode: api::AccessMode, force_new_uuid: bool) -> ApiResult<Option<ObjArc>> {
        let dev = device_of(device_type)?;
        if let Ok(u) = ctx.core().find_medium(&location, Some(dev)) {
            if force_new_uuid {
                return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Cannot assign a new UUID to the registered medium '{location}'")));
            }
            return Ok(obj(MediumObj::by_id(u)));
        }
        let loc = crate::core::util::absolute(Path::new(&location), &std::env::current_dir().unwrap_or_default());
        if force_new_uuid {
            ctx.core().set_image_uuid(&loc, None)?;
        }
        let u = ctx.core().open_medium(&loc, dev)?;
        Ok(obj(MediumObj::by_id(u)))
    }

    fn get_guest_os_type(&self, _ctx: &Ctx, id: String) -> ApiResult<api::IGuestOSType> {
        vbox_model::ostype::find(&id)
            .map(guest_os_type)
            .ok_or_else(|| ApiError::invalid_arg(format!("'{id}' is not a valid Guest OS type")))
    }

    fn get_guest_os_subtypes_by_family_id(&self, _ctx: &Ctx, family: String) -> ApiResult<Vec<String>> {
        let mut v: Vec<String> = Vec::new();
        for t in vbox_model::ostype::all().iter().filter(|t| t.family_id == family) {
            if !t.subtype.is_empty() && !v.iter().any(|s| s == t.subtype) {
                v.push(t.subtype.to_string());
            }
        }
        Ok(v)
    }

    fn get_guest_os_descs_by_subtype(&self, _ctx: &Ctx, os_subtype: String) -> ApiResult<Vec<String>> {
        Ok(vbox_model::ostype::all().iter().filter(|t| t.subtype == os_subtype).map(|t| t.description.to_string()).collect())
    }

    fn create_shared_folder(&self, ctx: &Ctx, name: String, host_path: String, writable: bool, automount: bool, auto_mount_point: String) -> ApiResult<()> {
        let mut dup = false;
        ctx.core().modify_global(|g| {
            if g.shared_folders.iter().any(|f| f.name == name) {
                dup = true;
                return Ok(());
            }
            g.shared_folders.push(vbox_model::SharedFolder { name: name.clone(), host_path, writable, auto_mount: automount, auto_mount_point, symlink_policy: None });
            Ok(())
        })?;
        if dup {
            return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Shared folder named '{name}' already exists")));
        }
        Ok(())
    }

    fn remove_shared_folder(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        let mut found = false;
        ctx.core().modify_global(|g| {
            let n = g.shared_folders.len();
            g.shared_folders.retain(|f| f.name != name);
            found = n != g.shared_folders.len();
            Ok(())
        })?;
        if !found {
            return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a shared folder named '{name}'")));
        }
        Ok(())
    }

    fn get_extra_data_keys(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(ctx.core().global_config()?.extra_data.keys().cloned().collect())
    }

    fn get_extra_data(&self, ctx: &Ctx, key: String) -> ApiResult<String> {
        Ok(ctx.core().global_extra_data(&key)?.unwrap_or_default())
    }

    fn set_extra_data(&self, ctx: &Ctx, key: String, value: String) -> ApiResult<()> {
        Ok(ctx.core().set_global_extra_data(&key, &value)?)
    }

    fn check_firmware_present(&self, _ctx: &Ctx, _arch: api::PlatformArchitecture, firmware_type: api::FirmwareType, _version: String) -> ApiResult<(String, String, bool)> {
        if firmware_type == api::FirmwareType::BIOS {
            return Ok((String::new(), String::new(), true));
        }
        const OVMF: &[&str] = &[
            "/usr/share/OVMF/OVMF_CODE.fd",
            "/usr/share/OVMF/OVMF_CODE_4M.fd",
            "/usr/share/ovmf/OVMF.fd",
            "/usr/share/edk2/ovmf/OVMF_CODE.fd",
            "/usr/share/edk2/x64/OVMF_CODE.fd",
            "/usr/share/qemu/OVMF.fd",
        ];
        Ok(match OVMF.iter().find(|p| Path::new(p).exists()) {
            Some(p) => (String::new(), p.to_string(), true),
            None => (String::new(), String::new(), false),
        })
    }

    fn find_progress_by_id(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let u = parse_uuid(&id)?;
        let m = ctx.srv.progresses.lock().unwrap();
        m.get(&u)
            .and_then(|w| w.upgrade())
            .map(|p| Some(p as ObjArc))
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Failed to find a progress object with an ID {{{id}}}")))
    }
}

impl VirtualBoxObj {
    fn media(&self, ctx: &Ctx, d: DeviceType) -> ApiResult<Vec<Option<ObjArc>>> {
        let mut out = Vec::new();
        for u in ctx.core().media(d)? {
            if ctx.core().medium_info(&u).map(|i| i.parent.is_none()).unwrap_or(false) {
                out.push(obj(MediumObj::by_id(u)));
            }
        }
        Ok(out)
    }
}

/// Key stores of a new encrypted machine: (encryption settings, NVRAM key store).
fn new_vm_key_stores(cipher: &str, password: &str, id: &str) -> ApiResult<(vbox_model::MachineEncryption, String)> {
    vbox_settings::crypt::new_vm_key_stores(cipher, password, id).map_err(|e| ApiError::code(crate::core::ResultCode::InvalidArg, e.to_string()))
}
