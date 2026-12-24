// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Machines to OVF descriptors, `.mf` manifests and OVA archives, following
//! `Machine::exportTo` and `Appliance::i_buildXML*`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use vbox_model::enums::*;
use vbox_model::{Machine, Uuid};

use super::manifest::{self, Digests, MultiHasher};
use super::{
    FORMAT_ISO, FORMAT_VHD, FORMAT_VMDK_SPARSE, FORMAT_VMDK_STREAM, Manifest, ManifestAlgorithm, ManifestEntry,
    OvfVersion, ProductInfo, VBOX_OVF_NAMESPACE, cim,
};
use crate::error::{Error, Result, io_err};
use crate::machine::required_version;
use crate::machine::write::{BuildOpts, build_machine};
use crate::version::SettingsVersion;
use crate::xml::{self, Document, Element};

const FORMAT_VDI: &str = "http://www.virtualbox.org/manual/ch05.html#vdidetails";
const FORMAT_RAW: &str = "http://www.virtualbox.org/manual/ch05.html#rawdisk";
const RASD_NS: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData";
const VSSD_NS: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData";
const EPASD_NS: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_EthernetPortAllocationSettingData.xsd";
const SASD_NS: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_StorageAllocationSettingData.xsd";
const XSI_NS: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// MAC addresses written into `<vbox:Machine>` (`ExportOptions_Strip*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MacExportPolicy {
    #[default]
    Keep,
    StripAll,
    /// Keep MACs of NAT adapters only.
    StripNonNat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportOptions {
    pub version: OvfVersion,
    /// `None` writes no manifest.
    pub manifest: Option<ManifestAlgorithm>,
    pub macs: MacExportPolicy,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            version: OvfVersion::V1_0,
            manifest: Some(ManifestAlgorithm::Sha256),
            macs: MacExportPolicy::Keep,
        }
    }
}

/// Source image for a medium attached to an exported machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDisk {
    pub medium: Uuid,
    pub source: PathBuf,
    /// Virtual size in bytes; read from the image header or the file size when `None`.
    pub capacity: Option<u64>,
}

/// One machine to export with its OVF-only metadata.
#[derive(Debug, Clone)]
pub struct ExportSystem<'a> {
    pub machine: &'a Machine,
    pub product: ProductInfo,
    pub license: Option<String>,
    /// NVRAM file to ship with an EFI machine.
    pub nvram: Option<PathBuf>,
}

impl<'a> ExportSystem<'a> {
    pub fn new(machine: &'a Machine) -> Self {
        ExportSystem { machine, product: ProductInfo::default(), license: None, nvram: None }
    }
}

impl<'a> From<&'a Machine> for ExportSystem<'a> {
    fn from(machine: &'a Machine) -> Self {
        ExportSystem::new(machine)
    }
}

/// A file that goes into the package next to the descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFile {
    /// Name inside the package (`ovf:href`).
    pub name: String,
    pub source: PathBuf,
    pub size: u64,
    /// Medium UUID, nil for NVRAM files.
    pub medium: Uuid,
}

/// Descriptor text and the files it references, before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPlan {
    pub descriptor_name: String,
    pub descriptor: String,
    pub files: Vec<ExportFile>,
}

/// Result of `export_ovf` or `export_ova`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// The `.ovf` or `.ova` written.
    pub path: PathBuf,
    pub plan: ExportPlan,
    pub manifest: Option<Manifest>,
}

#[derive(Default)]
struct ItemSpec {
    kind: u32,
    storage: bool,
    ethernet: bool,
    subtype: String,
    description: String,
    caption: String,
    parent: Option<u32>,
    virtual_quantity: Option<u64>,
    allocation_units: String,
    address: Option<u32>,
    bus_number: Option<u32>,
    address_on_parent: Option<u32>,
    automatic_allocation: Option<bool>,
    connection: String,
    host_resource: String,
}

fn text_el(name: &str, text: impl Into<String>) -> Element {
    let mut e = Element::new(name);
    e.push_text(text);
    e
}

fn section(kind: &str, v: OvfVersion) -> Element {
    if v == OvfVersion::V0_9 {
        Element::new("Section").with_attr("xsi:type", format!("ovf:{kind}_Type"))
    } else {
        Element::new(kind)
    }
}

fn write_item(hw: &mut Element, spec: &ItemSpec, instance_id: u32, v: OvfVersion) {
    let (name, prefix) = match (v, spec.storage, spec.ethernet) {
        (OvfVersion::V2_0, true, _) => ("StorageItem", "sasd:"),
        (OvfVersion::V2_0, _, true) => ("EthernetPortItem", "epasd:"),
        _ => ("Item", "rasd:"),
    };
    let mut it = Element::new(name);
    let mut add = |field: &str, val: String| {
        it.push(text_el(&format!("{prefix}{field}"), val));
    };
    if let Some(a) = spec.address {
        add("Address", a.to_string());
    }
    if let Some(a) = spec.address_on_parent {
        add("AddressOnParent", a.to_string());
    }
    if !spec.allocation_units.is_empty() {
        add("AllocationUnits", spec.allocation_units.clone());
    }
    if let Some(a) = spec.automatic_allocation {
        add("AutomaticAllocation", if a { "true" } else { "false" }.to_string());
    }
    if let (Some(b), OvfVersion::V0_9) = (spec.bus_number, v) {
        add("BusNumber", b.to_string());
    }
    if !spec.caption.is_empty() {
        add("Caption", spec.caption.clone());
    }
    if !spec.connection.is_empty() {
        add("Connection", spec.connection.clone());
    }
    if !spec.description.is_empty() {
        add("Description", spec.description.clone());
    }
    if !spec.caption.is_empty() && v == OvfVersion::V1_0 {
        add("ElementName", spec.caption.clone());
    }
    if !spec.host_resource.is_empty() {
        add("HostResource", spec.host_resource.clone());
    }
    add(if v == OvfVersion::V0_9 { "InstanceId" } else { "InstanceID" }, instance_id.to_string());
    if let Some(p) = spec.parent {
        add("Parent", p.to_string());
    }
    if !spec.subtype.is_empty() {
        add("ResourceSubType", spec.subtype.clone());
    }
    add("ResourceType", spec.kind.to_string());
    if let Some(q) = spec.virtual_quantity {
        add("VirtualQuantity", q.to_string());
    }
    hw.push(it);
}

/// Disk format URI and capacity from the image itself.
fn probe_image(path: &Path, v: OvfVersion) -> Result<(&'static str, u64)> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut f = File::open(path).map_err(io_err(path))?;
    let len = f.metadata().map_err(io_err(path))?.len();
    let mut head = [0u8; 512];
    let n = read_full(&mut f, &mut head).map_err(io_err(path))?;
    let head = &head[..n];
    let le64 = |b: &[u8], o: usize| b.get(o..o + 8).map(|s| u64::from_le_bytes(s.try_into().expect("8 bytes")));
    match ext.as_str() {
        "vmdk" => {
            if head.get(..4) == Some(b"KDMV") {
                let cap = le64(head, 12).map_or(len, |s| s.saturating_mul(512));
                let compressed = head.get(77..79).is_some_and(|c| u16::from_le_bytes([c[0], c[1]]) == 1);
                let uri = if compressed && v != OvfVersion::V0_9 { FORMAT_VMDK_STREAM } else { FORMAT_VMDK_SPARSE };
                Ok((uri, cap))
            } else {
                Ok((FORMAT_VMDK_SPARSE, len))
            }
        }
        "vdi" => {
            let sig = head.get(0x40..0x44).map(|s| u32::from_le_bytes(s.try_into().expect("4 bytes")));
            let ver = head.get(0x44..0x48).map(|s| u32::from_le_bytes(s.try_into().expect("4 bytes")));
            let cap = match (sig, ver) {
                (Some(0xbeda_107f), Some(v)) if v >> 16 == 1 => le64(head, 0x170).unwrap_or(len),
                _ => len,
            };
            Ok((FORMAT_VDI, cap))
        }
        "vhd" => {
            let mut cap = len;
            if len >= 512 {
                let mut foot = [0u8; 512];
                f.seek(SeekFrom::Start(len - 512)).map_err(io_err(path))?;
                let n = read_full(&mut f, &mut foot).map_err(io_err(path))?;
                if n == 512 && &foot[..8] == b"conectix" {
                    cap = u64::from_be_bytes(foot[48..56].try_into().expect("8 bytes"));
                }
            }
            Ok((FORMAT_VHD, cap))
        }
        "iso" => Ok((FORMAT_ISO, len)),
        "img" | "raw" => Ok((FORMAT_RAW, len)),
        _ => Err(Error::Ovf(format!("{}: cannot export an image of unknown format", path.display()))),
    }
}

fn read_full(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '\0') { '_' } else { c }).collect();
    if s.is_empty() || s == "." || s == ".." { "vm".to_string() } else { s }
}

struct DiskEntry {
    disk_id: String,
    file_id: String,
    name: String,
    source: PathBuf,
    size: u64,
    capacity: u64,
    format_uri: &'static str,
    medium: Uuid,
}

#[derive(Default)]
struct Builder {
    files: Vec<Element>,
    disks: Vec<Element>,
    networks: BTreeMap<String, ()>,
    plan_files: Vec<ExportFile>,
    exported: BTreeMap<Uuid, String>,
    disk_count: u32,
    file_count: u32,
}

fn nic_subtype(t: NetworkAdapterType) -> &'static str {
    use NetworkAdapterType as N;
    match t {
        N::Am79C970A | N::Am79C973 => "PCNet32",
        N::I82540EM | N::I82545EM | N::I82583V | N::I82574 | N::I82543GC => "E1000",
        N::Virtio => "VirtioNet",
        _ => "",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OvfCtrl {
    IdePrimary,
    IdeSecondary,
    Sata,
    Scsi,
    Sas,
    VirtioScsi,
    NVMe,
}

impl Builder {
    fn add_disk(
        &mut self,
        vm: &str,
        medium: Uuid,
        src: &ExportDisk,
        device: DeviceType,
        v: OvfVersion,
    ) -> Result<String> {
        if let Some(id) = self.exported.get(&medium) {
            return Ok(id.clone());
        }
        let (format_uri, probed) = probe_image(&src.source, v)?;
        let size = fs::metadata(&src.source).map_err(io_err(&src.source))?.len();
        self.disk_count += 1;
        self.file_count += 1;
        let ext = src.source.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let (disk_id, format_uri) = match device {
            DeviceType::Dvd => (format!("iso{}", self.disk_count), FORMAT_ISO),
            _ => (format!("vmdisk{}", self.disk_count), format_uri),
        };
        let e = DiskEntry {
            disk_id: disk_id.clone(),
            file_id: format!("file{}", self.file_count),
            name: format!("{}-disk{:03}.{}", safe_name(vm), self.disk_count, ext),
            source: src.source.clone(),
            size,
            capacity: src.capacity.unwrap_or(probed),
            format_uri,
            medium,
        };
        self.files.push(
            Element::new("File")
                .with_attr("ovf:id", e.file_id.clone())
                .with_attr("ovf:href", e.name.clone())
                .with_attr("ovf:size", e.size.to_string()),
        );
        self.disks.push(
            Element::new("Disk")
                .with_attr("ovf:capacity", e.capacity.to_string())
                .with_attr("ovf:diskId", e.disk_id.clone())
                .with_attr("ovf:fileRef", e.file_id.clone())
                .with_attr("ovf:format", e.format_uri)
                .with_attr("vbox:uuid", e.medium.hyphenated().to_string()),
        );
        self.plan_files.push(ExportFile { name: e.name, source: e.source, size: e.size, medium: e.medium });
        self.exported.insert(medium, disk_id.clone());
        Ok(disk_id)
    }

    fn system(&mut self, sys: &ExportSystem<'_>, disks: &[ExportDisk], opts: &ExportOptions) -> Result<Element> {
        let v = opts.version;
        let mut m = sys.machine.clone();
        m.snapshot = None;
        m.current_snapshot = None;
        m.state = MachineState::PoweredOff;
        m.state_file.clear();
        m.media = Default::default();
        for a in &mut m.hardware.network_adapters {
            let strip = match opts.macs {
                MacExportPolicy::Keep => false,
                MacExportPolicy::StripAll => true,
                MacExportPolicy::StripNonNat => a.attachment != NetworkAttachmentType::Nat,
            };
            if strip {
                a.mac_address.clear();
            }
        }
        let name = m.name.clone();

        let mut vs = Element::new(if v == OvfVersion::V0_9 { "Content" } else { "VirtualSystem" });
        if v == OvfVersion::V0_9 {
            vs.set_attr("xsi:type", "ovf:VirtualSystem_Type");
        }
        vs.set_attr("ovf:id", name.clone());
        vs.push(text_el("Info", "A virtual machine"));

        if !sys.product.is_empty() {
            let mut s = section("ProductSection", v);
            s.push(text_el("Info", "Meta-information about the installed software"));
            let p = &sys.product;
            for (tag, val) in [
                ("Product", &p.product),
                ("Vendor", &p.vendor),
                ("Version", &p.version),
                ("ProductUrl", &p.product_url),
                ("VendorUrl", &p.vendor_url),
            ] {
                if !val.is_empty() {
                    s.push(text_el(tag, val.clone()));
                }
            }
            vs.push(s);
        }
        if !m.description.is_empty() {
            let mut s = section("AnnotationSection", v);
            s.push(text_el("Info", "A human-readable annotation"));
            s.push(text_el("Annotation", m.description.clone()));
            vs.push(s);
        }
        if let Some(l) = sys.license.as_ref().filter(|l| !l.is_empty()) {
            let mut s = section("EulaSection", v);
            s.push(text_el("Info", "License agreement for the virtual system"));
            s.push(text_el("License", l.clone()));
            vs.push(s);
        }

        let long_mode =
            m.hardware.platform.architecture == PlatformArchitecture::X86 && m.hardware.cpu.x86.long_mode == Some(true);
        let cim_id = cim::cim_os_type(&m.os_type, long_mode);
        let mut os = section("OperatingSystemSection", v);
        os.set_attr("ovf:id", cim_id.to_string());
        os.push(text_el("Info", "The kind of installed guest operating system"));
        os.push(text_el("Description", cim::vbox_os_type(cim_id, "")));
        os.push(text_el("vbox:OSType", m.os_type.clone()).with_attr("ovf:required", "false"));
        vs.push(os);

        let mut hw = section("VirtualHardwareSection", v);
        hw.push(text_el("Info", "Virtual hardware requirements for a virtual machine"));
        let mut system = Element::new("System");
        system.push(text_el("vssd:ElementName", "Virtual Hardware Family"));
        system.push(text_el(if v == OvfVersion::V0_9 { "vssd:InstanceId" } else { "vssd:InstanceID" }, "0"));
        system.push(text_el("vssd:VirtualSystemIdentifier", name.clone()));
        system.push(text_el("vssd:VirtualSystemType", if v == OvfVersion::V0_9 { "vmx-6" } else { "virtualbox-2.2" }));
        hw.push(system);

        let mut next_id = 1u32;
        let mut emit = |hw: &mut Element, spec: ItemSpec| -> u32 {
            let id = next_id;
            write_item(hw, &spec, id, v);
            next_id += 1;
            id
        };

        let cpus = u64::from(m.hardware.cpu.count);
        emit(
            &mut hw,
            ItemSpec {
                kind: 3,
                description: "Number of virtual CPUs".into(),
                caption: format!("{cpus} virtual CPU{}", if cpus > 1 { "s" } else { "" }),
                virtual_quantity: Some(cpus),
                ..ItemSpec::default()
            },
        );
        let ram = u64::from(m.hardware.memory.size_mb);
        emit(
            &mut hw,
            ItemSpec {
                kind: 4,
                description: "Memory Size".into(),
                caption: format!("{ram} MB of memory"),
                allocation_units: "MegaBytes".into(),
                virtual_quantity: Some(ram),
                ..ItemSpec::default()
            },
        );
        if let Some(nv) = sys.nvram.as_ref().filter(|_| m.hardware.firmware.kind.is_efi()) {
            self.file_count += 1;
            let file_id = format!("file{}", self.file_count);
            let nv_name = format!("{}.nvram", safe_name(&name));
            let size = fs::metadata(nv).map_err(io_err(nv))?.len();
            emit(
                &mut hw,
                ItemSpec {
                    kind: 0x8000,
                    caption: "NVRAM".into(),
                    description: "NVRAM pathname".into(),
                    host_resource: format!("ovf:/file/{file_id}"),
                    ..ItemSpec::default()
                },
            );
            self.files.push(
                Element::new("File")
                    .with_attr("ovf:id", file_id)
                    .with_attr("ovf:href", nv_name.clone())
                    .with_attr("ovf:size", size.to_string()),
            );
            self.plan_files.push(ExportFile { name: nv_name, source: nv.clone(), size, medium: Uuid::nil() });
        }

        let first = |bus: StorageBus| m.hardware.storage_controllers.iter().find(|c| c.bus() == bus);
        let mut ctrl_ids: Vec<(OvfCtrl, u32)> = Vec::new();
        if let Some(ide) = first(StorageBus::Ide) {
            for (i, kind) in [OvfCtrl::IdePrimary, OvfCtrl::IdeSecondary].into_iter().enumerate() {
                let id = emit(
                    &mut hw,
                    ItemSpec {
                        kind: 5,
                        description: "IDE Controller".into(),
                        caption: format!("ideController{i}"),
                        subtype: ide.kind.as_str().into(),
                        address: Some(i as u32),
                        bus_number: Some(i as u32),
                        ..ItemSpec::default()
                    },
                );
                ctrl_ids.push((kind, id));
            }
        }
        if first(StorageBus::Sata).is_some() {
            let id = emit(
                &mut hw,
                ItemSpec {
                    kind: 20,
                    description: "SATA Controller".into(),
                    caption: "sataController0".into(),
                    subtype: "AHCI".into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
            ctrl_ids.push((OvfCtrl::Sata, id));
        }
        if let Some(scsi) = first(StorageBus::Scsi) {
            let subtype = if scsi.kind == StorageControllerType::BusLogic { "buslogic" } else { "lsilogic" };
            let id = emit(
                &mut hw,
                ItemSpec {
                    kind: 6,
                    description: "SCSI Controller".into(),
                    caption: "scsiController0".into(),
                    subtype: subtype.into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
            ctrl_ids.push((OvfCtrl::Scsi, id));
        }
        if first(StorageBus::Sas).is_some() {
            let id = emit(
                &mut hw,
                ItemSpec {
                    kind: 6,
                    description: "SCSI Controller".into(),
                    caption: "scsiController0".into(),
                    subtype: "lsilogicsas".into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
            ctrl_ids.push((OvfCtrl::Sas, id));
        }
        if first(StorageBus::VirtioScsi).is_some() {
            let id = emit(
                &mut hw,
                ItemSpec {
                    kind: 20,
                    description: "VirtioSCSI Controller".into(),
                    caption: "virtioSCSIController0".into(),
                    subtype: "VirtioSCSI".into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
            ctrl_ids.push((OvfCtrl::VirtioScsi, id));
        }
        if first(StorageBus::PciE).is_some() {
            let id = emit(
                &mut hw,
                ItemSpec {
                    kind: 20,
                    description: "NVMe Controller".into(),
                    caption: "nvmeController0".into(),
                    subtype: "NVMe".into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
            ctrl_ids.push((OvfCtrl::NVMe, id));
        }
        let parent_of = |k: OvfCtrl| ctrl_ids.iter().find(|(c, _)| *c == k).map(|(_, id)| *id);

        let mut loop2: Vec<ItemSpec> = Vec::new();
        let mut dvd_count = 0u32;
        for c in &mut m.hardware.storage_controllers {
            let bus = c.bus();
            for a in &mut c.attachments {
                if a.kind == DeviceType::Floppy {
                    a.medium = None;
                    emit(
                        &mut hw,
                        ItemSpec {
                            kind: 14,
                            description: "Floppy Drive".into(),
                            caption: "floppy0".into(),
                            automatic_allocation: Some(false),
                            address_on_parent: Some(0),
                            ..ItemSpec::default()
                        },
                    );
                    continue;
                }
                let (ctrl, channel) = match bus {
                    StorageBus::Ide => match (a.port, a.device) {
                        (0, d) if d < 2 => (OvfCtrl::IdePrimary, d),
                        (1, d) if d < 2 => (OvfCtrl::IdeSecondary, d),
                        (p, d) => {
                            return Err(Error::Ovf(format!(
                                "{name}: cannot export IDE attachment at port {p} device {d}"
                            )));
                        }
                    },
                    StorageBus::Sata => (OvfCtrl::Sata, a.port),
                    StorageBus::Scsi => (OvfCtrl::Scsi, a.port),
                    StorageBus::Sas => (OvfCtrl::Sas, a.port),
                    StorageBus::VirtioScsi => (OvfCtrl::VirtioScsi, a.port),
                    StorageBus::PciE => (OvfCtrl::NVMe, a.port),
                    StorageBus::Usb | StorageBus::Floppy => {
                        return Err(Error::Ovf(format!(
                            "{name}: cannot export a device on {} controller '{}'",
                            bus.as_str(),
                            c.name
                        )));
                    }
                };
                let parent = parent_of(ctrl).expect("controller item emitted for every bus in use");
                match a.kind {
                    DeviceType::HardDisk => {
                        let u = a.medium.ok_or_else(|| {
                            Error::Ovf(format!("{name}: hard disk at {} port {} has no medium", c.name, a.port))
                        })?;
                        let src = disks
                            .iter()
                            .find(|d| d.medium == u)
                            .ok_or_else(|| Error::Ovf(format!("{name}: no source image given for medium {u}")))?;
                        let disk_id = self.add_disk(&name, u, src, DeviceType::HardDisk, v)?;
                        loop2.push(ItemSpec {
                            kind: 17,
                            storage: true,
                            description: "Disk Image".into(),
                            caption: format!("disk{}", disk_id.trim_start_matches("vmdisk")),
                            host_resource: format!("ovf:/disk/{disk_id}"),
                            parent: Some(parent),
                            address_on_parent: Some(channel),
                            ..ItemSpec::default()
                        });
                    }
                    DeviceType::Dvd => {
                        dvd_count += 1;
                        let src = a.medium.and_then(|u| disks.iter().find(|d| d.medium == u));
                        let host_resource = match src {
                            Some(src) => {
                                format!("ovf:/disk/{}", self.add_disk(&name, src.medium, src, DeviceType::Dvd, v)?)
                            }
                            None => {
                                a.medium = None;
                                String::new()
                            }
                        };
                        loop2.push(ItemSpec {
                            kind: 15,
                            storage: true,
                            description: "CD-ROM Drive".into(),
                            caption: format!("cdrom{dvd_count}"),
                            automatic_allocation: Some(true),
                            host_resource,
                            parent: Some(parent),
                            address_on_parent: Some(channel),
                            ..ItemSpec::default()
                        });
                    }
                    DeviceType::Floppy => {}
                }
            }
        }

        if !m.hardware.usb.controllers.is_empty() {
            emit(
                &mut hw,
                ItemSpec {
                    kind: 23,
                    description: "USB Controller".into(),
                    caption: "usb".into(),
                    address: Some(0),
                    bus_number: Some(0),
                    ..ItemSpec::default()
                },
            );
        }
        if m.hardware.audio.enabled {
            emit(
                &mut hw,
                ItemSpec {
                    kind: 35,
                    description: "Sound Card".into(),
                    caption: "sound".into(),
                    subtype: "ensoniq1371".into(),
                    automatic_allocation: Some(false),
                    address_on_parent: Some(3),
                    ..ItemSpec::default()
                },
            );
        }
        for spec in loop2 {
            emit(&mut hw, spec);
        }
        let mut adapters: Vec<_> = m.hardware.network_adapters.iter().filter(|a| a.enabled).collect();
        adapters.sort_by_key(|a| a.slot);
        for a in adapters {
            let conn = a.attachment.as_str().to_string();
            self.networks.insert(conn.clone(), ());
            emit(
                &mut hw,
                ItemSpec {
                    kind: 10,
                    ethernet: true,
                    caption: format!("Ethernet adapter on '{conn}'"),
                    automatic_allocation: Some(true),
                    subtype: nic_subtype(a.kind).into(),
                    connection: conn,
                    ..ItemSpec::default()
                },
            );
        }
        vs.push(hw);

        let sv = required_version(&m, SettingsVersion::V1_7).writable();
        let opts_build = BuildOpts { skip_removable_media: false, ..BuildOpts::OVF };
        let built = build_machine(&m, sv, opts_build);
        let mut vm = Element::new("vbox:Machine");
        vm.attrs.push(("ovf:required".into(), "false".into()));
        vm.attrs.push(("version".into(), sv.full_string()));
        vm.attrs.extend(built.attrs);
        vm.push(text_el("ovf:Info", "Complete VirtualBox machine configuration in VirtualBox format"));
        vm.children.extend(built.children);
        vs.push(vm);
        Ok(vs)
    }
}

/// Build the descriptor for `systems` without writing anything.
/// `descriptor_name` is the `.ovf` file name inside the package.
pub fn build_export(
    systems: &[ExportSystem<'_>],
    disks: &[ExportDisk],
    descriptor_name: &str,
    opts: &ExportOptions,
) -> Result<ExportPlan> {
    let v = opts.version;
    if systems.is_empty() {
        return Err(Error::Ovf("nothing to export".into()));
    }
    if systems.len() > 1 && v == OvfVersion::V0_9 {
        return Err(Error::Ovf("cannot export more than one virtual system with OVF 0.9, use OVF 1.0".into()));
    }
    let mut b = Builder::default();
    let mut vss = Vec::with_capacity(systems.len());
    for s in systems {
        vss.push(b.system(s, disks, opts)?);
    }

    let mut root = Element::new("Envelope");
    root.set_attr("ovf:version", v.as_str());
    root.set_attr("xml:lang", "en-US");
    root.set_attr("xmlns", v.namespace());
    root.set_attr("xmlns:ovf", v.namespace());
    root.set_attr("xmlns:rasd", RASD_NS);
    root.set_attr("xmlns:vssd", VSSD_NS);
    root.set_attr("xmlns:xsi", XSI_NS);
    root.set_attr("xmlns:vbox", VBOX_OVF_NAMESPACE);
    if v == OvfVersion::V2_0 {
        root.set_attr("xmlns:epasd", EPASD_NS);
        root.set_attr("xmlns:sasd", SASD_NS);
    }
    let refs = root.push(Element::new("References"));
    refs.children.extend(b.files.into_iter().map(xml::Node::Element));

    let mut ds = section("DiskSection", v);
    ds.push(text_el("Info", "List of the virtual disks used in the package"));
    ds.children.extend(b.disks.into_iter().map(xml::Node::Element));
    root.push(ds);

    let mut ns = section("NetworkSection", v);
    ns.push(text_el("Info", "Logical networks used in the package"));
    for n in b.networks.keys() {
        let mut net = Element::new("Network").with_attr("ovf:name", n.clone());
        net.push(text_el("Description", "Logical network used by this appliance."));
        ns.push(net);
    }
    root.push(ns);

    if vss.len() > 1 {
        let mut coll = Element::new("VirtualSystemCollection").with_attr("ovf:name", "ExportedVirtualBoxMachines");
        coll.children.extend(vss.into_iter().map(xml::Node::Element));
        root.push(coll);
    } else {
        root.children.extend(vss.into_iter().map(xml::Node::Element));
    }

    let descriptor = xml::write_document(&Document { prolog: Vec::new(), root });
    Ok(ExportPlan { descriptor_name: descriptor_name.to_string(), descriptor, files: b.plan_files })
}

fn digest_of(d: &Digests, alg: ManifestAlgorithm) -> String {
    d.0.get(&alg).cloned().expect("requested digest computed")
}

fn algs_of(opts: &ExportOptions) -> Vec<ManifestAlgorithm> {
    opts.manifest.into_iter().collect()
}

fn manifest_for(
    plan: &ExportPlan,
    ovf: &Digests,
    files: &[Digests],
    alg: ManifestAlgorithm,
    ovf_name: &str,
) -> Manifest {
    let mut entries =
        vec![ManifestEntry { algorithm: alg, file: plan.descriptor_name.clone(), digest: digest_of(ovf, alg) }];
    for (f, d) in plan.files.iter().zip(files) {
        entries.push(ManifestEntry { algorithm: alg, file: f.name.clone(), digest: digest_of(d, alg) });
    }
    Manifest { name: format!("{}.mf", ovf_name.rsplit_once('.').map_or(ovf_name, |(s, _)| s)), entries }
}

fn stem_of(path: &Path) -> Result<String> {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Ovf(format!("{}: no file name", path.display())))
}

fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Copy through a ".part" file, returning the digests of what was copied.
fn copy_hashed(src: &Path, dest: &Path, algs: &[ManifestAlgorithm]) -> Result<Digests> {
    let mut h = MultiHasher::new(algs);
    let f = File::open(src).map_err(io_err(src))?;
    let mut r = BufReader::with_capacity(manifest::COPY_BUF, f);
    if same_file(src, dest) {
        manifest::pump(&mut r, &mut h, |_| Ok(())).map_err(io_err(src))?;
        return Ok(h.finish());
    }
    let mut tmp_name = dest.as_os_str().to_owned();
    tmp_name.push(".part");
    let tmp = PathBuf::from(tmp_name);
    let res = (|| {
        let mut out = File::create(&tmp).map_err(io_err(&tmp))?;
        manifest::pump(&mut r, &mut h, |b| out.write_all(b)).map_err(io_err(&tmp))?;
        out.sync_all().map_err(io_err(&tmp))?;
        fs::rename(&tmp, dest).map_err(io_err(dest))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res.map(|_| h.finish())
}

/// Write `<dir>/<name>.ovf`, the copied images next to it and, unless
/// disabled, `<name>.mf`.
pub fn export_ovf(
    systems: &[ExportSystem<'_>],
    disks: &[ExportDisk],
    ovf_path: &Path,
    opts: &ExportOptions,
) -> Result<ExportReport> {
    let stem = stem_of(ovf_path)?;
    let plan = build_export(systems, disks, &format!("{stem}.ovf"), opts)?;
    export_ovf_plan(plan, ovf_path, opts)
}

/// [`export_ovf`] from a plan made by [`build_export`], whose descriptor the caller may
/// have extended (VMware `vmw:` sections).
pub fn export_ovf_plan(plan: ExportPlan, ovf_path: &Path, opts: &ExportOptions) -> Result<ExportReport> {
    let ovf_name = plan.descriptor_name.clone();
    let dir = parent_dir(ovf_path);
    fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    let algs = algs_of(opts);
    let mut digests = Vec::with_capacity(plan.files.len());
    for f in &plan.files {
        digests.push(copy_hashed(&f.source, &dir.join(&f.name), &algs)?);
    }
    let ovf_path = dir.join(&ovf_name);
    crate::fsutil::atomic_write(&ovf_path, plan.descriptor.as_bytes()).map_err(io_err(&ovf_path))?;
    let manifest = match opts.manifest {
        Some(alg) => {
            let mut h = MultiHasher::new(&algs);
            h.update(plan.descriptor.as_bytes());
            let m = manifest_for(&plan, &h.finish(), &digests, alg, &ovf_name);
            let mf_path = dir.join(&m.name);
            crate::fsutil::atomic_write(&mf_path, super::format_manifest(&m.entries).as_bytes())
                .map_err(io_err(&mf_path))?;
            Some(m)
        }
        None => None,
    };
    Ok(ExportReport { path: ovf_path, plan, manifest })
}

struct HashingReader<R> {
    inner: R,
    hasher: MultiHasher,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

fn tar_header(size: u64, mtime: u64) -> tar::Header {
    let mut h = tar::Header::new_ustar();
    h.set_size(size);
    h.set_mode(0o644);
    h.set_mtime(mtime);
    h.set_uid(0);
    h.set_gid(0);
    h.set_entry_type(tar::EntryType::Regular);
    h
}

/// Write an `.ova`: the descriptor first, then the manifest, then the images,
/// into a temporary file that is synced and renamed over `ova_path`.
pub fn export_ova(
    systems: &[ExportSystem<'_>],
    disks: &[ExportDisk],
    ova_path: &Path,
    opts: &ExportOptions,
) -> Result<ExportReport> {
    let stem = stem_of(ova_path)?;
    let plan = build_export(systems, disks, &format!("{stem}.ovf"), opts)?;
    export_ova_plan(plan, ova_path, opts)
}

/// [`export_ova`] from a plan made by [`build_export`].
pub fn export_ova_plan(plan: ExportPlan, ova_path: &Path, opts: &ExportOptions) -> Result<ExportReport> {
    let ovf_name = plan.descriptor_name.clone();
    let algs = algs_of(opts);

    let mut pre = Vec::with_capacity(plan.files.len());
    if !algs.is_empty() {
        for f in &plan.files {
            let file = File::open(&f.source).map_err(io_err(&f.source))?;
            let mut r = BufReader::with_capacity(manifest::COPY_BUF, file);
            let mut h = MultiHasher::new(&algs);
            manifest::pump(&mut r, &mut h, |_| Ok(())).map_err(io_err(&f.source))?;
            pre.push(h.finish());
        }
    }
    let manifest = opts.manifest.map(|alg| {
        let mut h = MultiHasher::new(&algs);
        h.update(plan.descriptor.as_bytes());
        manifest_for(&plan, &h.finish(), &pre, alg, &ovf_name)
    });

    let dir = parent_dir(ova_path);
    fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(ova_path.file_name().unwrap_or_default());
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = dir.join(tmp_name);
    let mtime = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());

    let res = (|| -> Result<()> {
        let out = File::create(&tmp).map_err(io_err(&tmp))?;
        let mut tb = tar::Builder::new(BufWriter::with_capacity(manifest::COPY_BUF, out));
        let mut h = tar_header(plan.descriptor.len() as u64, mtime);
        tb.append_data(&mut h, &ovf_name, plan.descriptor.as_bytes()).map_err(io_err(&tmp))?;
        if let Some(m) = &manifest {
            let text = super::format_manifest(&m.entries);
            let mut h = tar_header(text.len() as u64, mtime);
            tb.append_data(&mut h, &m.name, text.as_bytes()).map_err(io_err(&tmp))?;
        }
        for (i, f) in plan.files.iter().enumerate() {
            let file = File::open(&f.source).map_err(io_err(&f.source))?;
            let size = file.metadata().map_err(io_err(&f.source))?.len();
            let mut r = HashingReader {
                inner: BufReader::with_capacity(manifest::COPY_BUF, file),
                hasher: MultiHasher::new(&algs),
            };
            let mut h = tar_header(size, mtime);
            tb.append_data(&mut h, &f.name, &mut r).map_err(io_err(&tmp))?;
            if let Some(alg) = opts.manifest
                && digest_of(&r.hasher.finish(), alg) != digest_of(&pre[i], alg)
            {
                return Err(Error::Ovf(format!("{}: file changed while exporting", f.source.display())));
            }
        }
        let w = tb.into_inner().map_err(io_err(&tmp))?;
        let file = w.into_inner().map_err(|e| Error::Io { path: tmp.clone(), source: e.into_error() })?;
        file.sync_all().map_err(io_err(&tmp))?;
        drop(file);
        fs::rename(&tmp, ova_path).map_err(io_err(ova_path))?;
        File::open(&dir).and_then(|d| d.sync_all()).map_err(io_err(&dir))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res?;
    Ok(ExportReport { path: ova_path.to_path_buf(), plan, manifest })
}
