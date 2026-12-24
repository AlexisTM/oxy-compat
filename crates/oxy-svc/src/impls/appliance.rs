// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IAppliance` and `IVirtualSystemDescription`: read/interpret/import an
//! OVF or OVA through oxy-main, and export machines.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::core::{ExportOptions, ExportSystemInfo, ImportDisk, ImportOptions, ImportSystem};
use vbox_model::Uuid;
use vbox_settings::ovf::{self, MacExportPolicy, MacImportPolicy, ManifestAlgorithm, OvfVersion};

use crate::api::{self, IAppliance, IVirtualSystemDescription, VirtualSystemDescriptionType as T, VirtualSystemDescriptionValueType as VT};
use crate::impls::progress::ProgressObj;
use crate::impls::obj;
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct Entry {
    pub ty: T,
    pub reference: String,
    pub ovf: String,
    pub vbox: String,
    pub extra: String,
    pub enabled: bool,
    /// Index into the system's disks for hard disk entries.
    pub disk: Option<usize>,
}

impl Entry {
    fn new(ty: T, ovf: impl Into<String>, vbox: impl Into<String>) -> Entry {
        Entry { ty, reference: String::new(), ovf: ovf.into(), vbox: vbox.into(), extra: String::new(), enabled: true, disk: None }
    }
}

pub struct VsdInner {
    id: u64,
    pub entries: Mutex<Vec<Entry>>,
    /// Machine for an export description.
    pub machine: Option<Uuid>,
}

pub struct VsdObj {
    pub inner: Arc<VsdInner>,
}

impl Identity for VsdObj {
    fn identity(&self) -> String {
        format!("vsd/{}", self.inner.id)
    }
}

api::vbox_object!(VsdObj => IVirtualSystemDescription);

#[derive(Default)]
struct ApplSt {
    path: Option<PathBuf>,
    read: Option<ovf::Appliance>,
    descs: Vec<Arc<VsdInner>>,
    machines: Vec<String>,
    warnings: Vec<String>,
}

pub struct ApplianceObj {
    id: u64,
    st: Arc<Mutex<ApplSt>>,
}

impl ApplianceObj {
    pub fn new() -> ApplianceObj {
        ApplianceObj { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), st: Arc::new(Mutex::new(ApplSt::default())) }
    }

    /// `IMachine::exportTo`.
    pub fn add_export(&self, ctx: &Ctx, machine: Uuid, location: &str) -> ApiResult<Option<ObjArc>> {
        let m = ctx.core().machine_info(&machine)?.machine;
        let mut e = vec![
            Entry::new(T::Name, m.name.clone(), m.name.clone()),
            Entry::new(T::OS, ovf::cim_os_type(&m.os_type, true).to_string(), m.os_type.clone()),
            Entry::new(T::CPU, m.hardware.cpu.count.to_string(), m.hardware.cpu.count.to_string()),
            Entry::new(T::Memory, (u64::from(m.hardware.memory.size_mb) << 20).to_string(), m.hardware.memory.size_mb.to_string()),
        ];
        if !m.description.is_empty() {
            e.push(Entry::new(T::Description, m.description.clone(), m.description.clone()));
        }
        let inner = Arc::new(VsdInner { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), entries: Mutex::new(e), machine: Some(machine) });
        let mut st = self.st.lock().unwrap();
        if st.path.is_none() && !location.is_empty() {
            st.path = Some(PathBuf::from(location));
        }
        st.descs.push(inner.clone());
        Ok(obj(VsdObj { inner }))
    }
}

impl Default for ApplianceObj {
    fn default() -> Self {
        ApplianceObj::new()
    }
}

impl Identity for ApplianceObj {
    fn identity(&self) -> String {
        format!("appliance/{}", self.id)
    }
}

api::vbox_object!(ApplianceObj => IAppliance);

fn controller_entry(c: &vbox_model::StorageController) -> Option<Entry> {
    use vbox_model::StorageBus as B;
    let ty = match c.bus() {
        B::Ide => T::HardDiskControllerIDE,
        B::Sata => T::HardDiskControllerSATA,
        B::Scsi => T::HardDiskControllerSCSI,
        B::Sas => T::HardDiskControllerSAS,
        B::VirtioScsi => T::HardDiskControllerVirtioSCSI,
        B::PciE => T::HardDiskControllerNVMe,
        _ => return None,
    };
    let mut e = Entry::new(ty, c.kind.as_str(), c.kind.as_str());
    e.reference = c.name.clone();
    Some(e)
}

/// Descriptions VirtualBox's `interpret()` produces, from what oxy-settings read.
fn interpret_system(vs: &ovf::VirtualSystem, base: &Path) -> Vec<Entry> {
    let m = &vs.machine;
    let mut v = Vec::new();
    let os = vs.vbox_os_type.clone().unwrap_or_else(|| m.os_type.clone());
    v.push(Entry::new(T::OS, vs.cim_os_type.map(|c| c.to_string()).unwrap_or_default(), os));
    v.push(Entry::new(T::Name, m.name.clone(), m.name.clone()));
    let p = &vs.product;
    for (ty, val) in [(T::Product, &p.product), (T::Vendor, &p.vendor), (T::Version, &p.version), (T::ProductUrl, &p.product_url), (T::VendorUrl, &p.vendor_url)] {
        if !val.is_empty() {
            v.push(Entry::new(ty, val.clone(), val.clone()));
        }
    }
    if let Some(a) = &vs.annotation {
        v.push(Entry::new(T::Description, a.clone(), a.clone()));
    }
    if let Some(l) = &vs.license {
        v.push(Entry::new(T::License, l.clone(), l.clone()));
    }
    v.push(Entry::new(T::CPU, m.hardware.cpu.count.to_string(), m.hardware.cpu.count.to_string()));
    v.push(Entry::new(T::Memory, (u64::from(m.hardware.memory.size_mb) << 20).to_string(), m.hardware.memory.size_mb.to_string()));
    for c in &m.hardware.storage_controllers {
        if let Some(e) = controller_entry(c) {
            v.push(e);
        }
    }
    let folder = base.join(crate::core::util::sanitise_machine_filename(&m.name));
    for (i, d) in vs.disks.iter().enumerate() {
        let ty = match d.device {
            vbox_model::DeviceType::HardDisk => T::HardDiskImage,
            vbox_model::DeviceType::Dvd => T::CDROM,
            vbox_model::DeviceType::Floppy => T::Floppy,
        };
        let name = d.href.as_deref().and_then(|h| Path::new(h).file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("disk{i}.vmdk"));
        let mut e = Entry::new(ty, d.href.clone().unwrap_or_default(), folder.join(name).display().to_string());
        e.reference = d.disk_id.clone();
        e.extra = format!("controller={};channel={}", d.controller, d.port);
        e.disk = Some(i);
        v.push(e);
    }
    for n in m.hardware.network_adapters.iter().filter(|n| n.enabled) {
        let mut e = Entry::new(T::NetworkAdapter, n.kind.as_str(), (crate::impls::m2a::<api::NetworkAdapterType, _>(n.kind).value()).to_string());
        e.extra = format!("slot={};type={}", n.slot, n.attachment.as_str());
        v.push(e);
    }
    if !m.hardware.usb.controllers.is_empty() {
        v.push(Entry::new(T::USBController, "", ""));
    }
    if m.hardware.audio.enabled {
        let c = m.hardware.audio.controller.as_str();
        v.push(Entry::new(T::SoundCard, vs.sound_card.clone().unwrap_or_else(|| c.to_string()), c));
    }
    v.push(Entry::new(T::BootingFirmware, m.hardware.firmware.kind.as_str(), m.hardware.firmware.kind.as_str()));
    v.push(Entry::new(T::BaseFolder, "", base.display().to_string()));
    v.push(Entry::new(T::PrimaryGroup, "", m.groups.first().cloned().unwrap_or_else(|| "/".into())));
    let settings = folder.join(format!("{}.vbox", crate::core::util::sanitise_machine_filename(&m.name)));
    v.push(Entry::new(T::SettingsFile, "", settings.display().to_string()));
    v
}

/// Per-system import overrides from the (possibly edited) descriptions.
fn import_system(entries: &[Entry]) -> ImportSystem {
    let mut s = ImportSystem::default();
    for e in entries {
        if !e.enabled {
            match e.ty {
                T::HardDiskImage | T::CDROM | T::Floppy => {
                    if let Some(i) = e.disk {
                        s.disks.push(ImportDisk { index: i, ignore: true, ..ImportDisk::default() });
                    }
                }
                T::Ignore | T::Name => s.ignore = true,
                _ => {}
            }
            continue;
        }
        match e.ty {
            T::Ignore => s.ignore = true,
            T::Name => s.name = Some(e.vbox.clone()),
            T::OS => s.os_type = Some(e.vbox.clone()),
            T::Description => s.description = Some(e.vbox.clone()),
            T::Memory => s.memory_mb = e.vbox.parse().ok(),
            T::CPU => s.cpus = e.vbox.parse().ok(),
            T::BaseFolder if !e.vbox.is_empty() => s.base_folder = Some(PathBuf::from(&e.vbox)),
            T::PrimaryGroup if !e.vbox.is_empty() => s.group = Some(e.vbox.clone()),
            T::SettingsFile if !e.vbox.is_empty() => s.settings_file = Some(PathBuf::from(&e.vbox)),
            T::HardDiskImage | T::CDROM | T::Floppy => {
                if let Some(i) = e.disk {
                    let mut d = ImportDisk { index: i, target: (!e.vbox.is_empty()).then(|| PathBuf::from(&e.vbox)), ..ImportDisk::default() };
                    for kv in e.extra.split(';') {
                        match kv.split_once('=') {
                            Some(("controller", c)) if !c.is_empty() => d.controller = Some(c.to_string()),
                            Some(("channel", c)) => d.port = c.parse().ok(),
                            _ => {}
                        }
                    }
                    s.disks.push(d);
                }
            }
            _ => {}
        }
    }
    s
}

impl IAppliance for ApplianceObj {
    fn get_path(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.st.lock().unwrap().path.as_ref().map(|p| p.display().to_string()).unwrap_or_default())
    }

    fn get_disks(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        let st = self.st.lock().unwrap();
        let Some(a) = &st.read else { return Ok(Vec::new()) };
        Ok(a.descriptor
            .disks
            .iter()
            .map(|d| {
                let f = d.file_ref.as_deref().and_then(|r| a.descriptor.file(r));
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    d.disk_id,
                    d.capacity,
                    d.populated_size.map_or(-1, |p| p as i64),
                    d.format_uri,
                    d.href.clone().unwrap_or_default(),
                    f.and_then(|f| f.size).map_or(-1, |s| s as i64),
                    f.and_then(|f| f.chunk_size).map_or(-1, |s| s as i64),
                    d.compression.clone().unwrap_or_default()
                )
            })
            .collect())
    }

    fn get_virtual_system_descriptions(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(self.st.lock().unwrap().descs.iter().map(|d| obj(VsdObj { inner: d.clone() })).collect())
    }

    fn get_machines(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.st.lock().unwrap().machines.clone())
    }

    fn read(&self, ctx: &Ctx, file: String) -> ApiResult<Option<ObjArc>> {
        let path = crate::core::util::absolute(Path::new(&file), &std::env::current_dir().unwrap_or_default());
        {
            let mut st = self.st.lock().unwrap();
            if st.read.is_some() {
                return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot read the appliance file twice"));
            }
            st.path = Some(path.clone());
        }
        let core = ctx.core().clone();
        let st = self.st.clone();
        Ok(Some(ProgressObj::spawn(&ctx.srv, &format!("Reading appliance '{}'", path.display()), 1, None, move |_| {
            let a = core.read_appliance(&path, true)?;
            st.lock().unwrap().read = Some(a);
            Ok(())
        }) as ObjArc))
    }

    fn interpret(&self, ctx: &Ctx) -> ApiResult<()> {
        let base = ctx.core().default_machine_folder()?;
        let mut st = self.st.lock().unwrap();
        let a = st.read.as_ref().ok_or_else(|| ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot interpret the appliance before reading it"))?;
        let mut descs = Vec::new();
        let mut warnings = Vec::new();
        for vs in a.systems() {
            warnings.extend(vs.warnings.iter().cloned());
            descs.push(Arc::new(VsdInner {
                id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                entries: Mutex::new(interpret_system(vs, &base)),
                machine: None,
            }));
        }
        st.descs = descs;
        st.warnings = warnings;
        Ok(())
    }

    fn import_machines(&self, ctx: &Ctx, options: Vec<api::ImportOptions>) -> ApiResult<Option<ObjArc>> {
        let (path, systems) = {
            let st = self.st.lock().unwrap();
            let path = st.path.clone().ok_or_else(|| ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot import machines before reading an appliance"))?;
            if st.read.is_none() {
                return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Cannot import machines before reading an appliance"));
            }
            let systems: Vec<ImportSystem> = st.descs.iter().map(|d| import_system(&d.entries.lock().unwrap())).collect();
            (path, systems)
        };
        let mut opts = ImportOptions { systems, ..ImportOptions::default() };
        opts.macs = MacImportPolicy::Regenerate;
        for o in options {
            match o {
                api::ImportOptions::KeepAllMACs => opts.macs = MacImportPolicy::KeepAll,
                api::ImportOptions::KeepNATMACs => opts.macs = MacImportPolicy::KeepNat,
                api::ImportOptions::ImportToVDI => opts.disk_format = "VDI".into(),
                api::ImportOptions::KeepExtraData => {}
            }
        }
        let core = ctx.core().clone();
        let st = self.st.clone();
        Ok(Some(ProgressObj::spawn(&ctx.srv, &format!("Importing appliance '{}'", path.display()), 1, None, move |p| {
            let ids = core.import_appliance(&path, &opts, p)?;
            st.lock().unwrap().machines = ids.iter().map(Uuid::to_string).collect();
            Ok(())
        }) as ObjArc))
    }

    fn write(&self, ctx: &Ctx, format: String, options: Vec<api::ExportOptions>, path: String) -> ApiResult<Option<ObjArc>> {
        let version = match format.as_str() {
            "ovf-0.9" => OvfVersion::V0_9,
            "ovf-1.0" | "" => OvfVersion::V1_0,
            "ovf-2.0" | "opc-1.0" => OvfVersion::V2_0,
            f => return Err(ApiError::invalid_arg(format!("Invalid format '{f}'"))),
        };
        let mut opts = ExportOptions { version, manifest: None, macs: MacExportPolicy::Keep, systems: Vec::new() };
        for o in options {
            match o {
                api::ExportOptions::CreateManifest => opts.manifest = Some(if version == OvfVersion::V2_0 { ManifestAlgorithm::Sha256 } else { ManifestAlgorithm::Sha1 }),
                api::ExportOptions::StripAllMACs => opts.macs = MacExportPolicy::StripAll,
                api::ExportOptions::StripAllNonNATMACs => opts.macs = MacExportPolicy::StripNonNat,
                api::ExportOptions::ExportDVDImages => {}
            }
        }
        let mut machines = Vec::new();
        {
            let st = self.st.lock().unwrap();
            for d in &st.descs {
                let Some(m) = d.machine else { continue };
                let mut info = ExportSystemInfo::default();
                for e in d.entries.lock().unwrap().iter().filter(|e| e.enabled) {
                    match e.ty {
                        T::Product => info.product.product = e.vbox.clone(),
                        T::Vendor => info.product.vendor = e.vbox.clone(),
                        T::Version => info.product.version = e.vbox.clone(),
                        T::ProductUrl => info.product.product_url = e.vbox.clone(),
                        T::VendorUrl => info.product.vendor_url = e.vbox.clone(),
                        T::License => info.license = Some(e.vbox.clone()),
                        _ => {}
                    }
                }
                machines.push(m);
                opts.systems.push(info);
            }
        }
        if machines.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "There are no machines to export; use IMachine::exportTo first"));
        }
        let target = PathBuf::from(&path);
        self.st.lock().unwrap().path = Some(target.clone());
        let core = ctx.core().clone();
        Ok(Some(ProgressObj::spawn(&ctx.srv, &format!("Exporting to '{path}'"), 1, None, move |p| {
            core.export_appliance(&machines, &target, &opts, p).map(|_| ()).map_err(ApiError::from)
        }) as ObjArc))
    }

    fn get_warnings(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.st.lock().unwrap().warnings.clone())
    }

    fn get_password_ids(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(Vec::new())
    }

    fn create_virtual_system_descriptions(&self, _ctx: &Ctx, requested: u32) -> ApiResult<u32> {
        let mut st = self.st.lock().unwrap();
        for _ in 0..requested {
            st.descs.push(Arc::new(VsdInner { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), entries: Mutex::new(Vec::new()), machine: None }));
        }
        Ok(requested)
    }
}

type Desc = (Vec<T>, Vec<String>, Vec<String>, Vec<String>, Vec<String>);

fn describe<'a>(it: impl Iterator<Item = &'a Entry>) -> Desc {
    let mut d: Desc = Default::default();
    for e in it {
        d.0.push(e.ty);
        d.1.push(e.reference.clone());
        d.2.push(e.ovf.clone());
        d.3.push(e.vbox.clone());
        d.4.push(e.extra.clone());
    }
    d
}

impl IVirtualSystemDescription for VsdObj {
    fn get_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.inner.entries.lock().unwrap().len() as u32)
    }

    fn get_description(&self, _ctx: &Ctx) -> ApiResult<Desc> {
        Ok(describe(self.inner.entries.lock().unwrap().iter()))
    }

    fn get_description_by_type(&self, _ctx: &Ctx, type_: T) -> ApiResult<Desc> {
        Ok(describe(self.inner.entries.lock().unwrap().iter().filter(|e| e.ty == type_)))
    }

    fn remove_description_by_type(&self, _ctx: &Ctx, type_: T) -> ApiResult<()> {
        self.inner.entries.lock().unwrap().retain(|e| e.ty != type_);
        Ok(())
    }

    fn get_values_by_type(&self, _ctx: &Ctx, type_: T, which: VT) -> ApiResult<Vec<String>> {
        Ok(self
            .inner
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.ty == type_)
            .map(|e| match which {
                VT::Reference => e.reference.clone(),
                VT::Original => e.ovf.clone(),
                VT::Auto => e.vbox.clone(),
                VT::ExtraConfig => e.extra.clone(),
            })
            .collect())
    }

    fn set_final_values(&self, _ctx: &Ctx, enabled: Vec<bool>, vbox_values: Vec<String>, extra_config_values: Vec<String>) -> ApiResult<()> {
        let mut es = self.inner.entries.lock().unwrap();
        if enabled.len() != es.len() || vbox_values.len() != es.len() || extra_config_values.len() != es.len() {
            return Err(ApiError::invalid_arg(format!("Internal error: argument arrays must have {} entries", es.len())));
        }
        for (i, e) in es.iter_mut().enumerate() {
            e.enabled = enabled[i];
            e.vbox = vbox_values[i].clone();
            e.extra = extra_config_values[i].clone();
        }
        Ok(())
    }

    fn add_description(&self, _ctx: &Ctx, type_: T, vbox_value: String, extra_config_value: String) -> ApiResult<()> {
        let mut e = Entry::new(type_, "", vbox_value);
        e.extra = extra_config_value;
        self.inner.entries.lock().unwrap().push(e);
        Ok(())
    }
}
