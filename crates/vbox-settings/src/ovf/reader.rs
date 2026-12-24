// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Descriptor XML to raw per-system data, following `OVFReader`.

use std::collections::HashMap;

use vbox_model::enums::DeviceType;

use super::{
    Descriptor, DiskImage, FORMAT_ISO, FORMAT_VHD, FileRef, ImportOptions, Network, OVF10_NAMESPACE, OVF20_NAMESPACE,
    OvfVersion, ProductInfo, convert,
};
use crate::attr::parse_uuid;
use crate::error::{Error, Result};
use crate::xml::{self, Element};

const RT_PROCESSOR: u32 = 3;
const RT_MEMORY: u32 = 4;
const RT_IDE: u32 = 5;
const RT_SCSI: u32 = 6;
const RT_ETHERNET: u32 = 10;
const RT_FLOPPY: u32 = 14;
const RT_CD: u32 = 15;
const RT_DVD: u32 = 16;
const RT_HARD_DISK: u32 = 17;
const RT_OTHER_STORAGE: u32 = 20;
const RT_USB: u32 = 23;
const RT_SOUND: u32 = 35;
const RT_NVRAM: u32 = 0x8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CtrlKind {
    Ide,
    Sata,
    Scsi,
    VirtioScsi,
    NVMe,
}

#[derive(Debug, Clone)]
pub(super) struct RawController {
    pub instance_id: String,
    pub kind: CtrlKind,
    pub subtype: String,
    pub address: Option<i64>,
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub(super) struct RawDevice {
    pub device: DeviceType,
    /// InstanceID of the controller, empty for a CD without parent.
    pub parent: String,
    pub address_on_parent: u32,
    pub disk_id: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct RawNic {
    pub subtype: String,
    pub connection: String,
}

#[derive(Debug, Clone, Default)]
pub(super) struct RawSystem {
    pub id: String,
    pub vbox_machine: Option<Element>,
    pub cim: Option<u32>,
    pub cim_desc: String,
    pub vbox_os: Option<String>,
    pub product: ProductInfo,
    pub license: Option<String>,
    pub annotation: Option<String>,
    pub system_type: String,
    pub cpus: u64,
    pub memory_bytes: u64,
    pub controllers: Vec<RawController>,
    pub devices: Vec<RawDevice>,
    pub nics: Vec<RawNic>,
    pub floppy: bool,
    pub usb: bool,
    pub sound: Option<String>,
    pub nvram: Option<String>,
}

pub(super) fn parse(text: &str, opts: &ImportOptions) -> Result<Descriptor> {
    let doc = xml::parse(text)?;
    let root = &doc.root;
    if root.local_name() != "Envelope" {
        return Err(Error::Ovf("root element of an OVF descriptor must be 'Envelope'".into()));
    }
    let ns = namespace_of(root).ok_or_else(|| Error::Ovf("cannot determine the namespace of 'Envelope'".into()))?;
    let ns = ns.trim_end_matches('/');
    let version = if ns == OVF20_NAMESPACE {
        OvfVersion::V2_0
    } else if ns == OVF10_NAMESPACE {
        OvfVersion::V1_0
    } else {
        OvfVersion::V0_9
    };
    let lang = root.attr("xml:lang").unwrap_or("").to_string();

    let files = match root.child_local("References") {
        Some(r) => read_files(r)?,
        None => Vec::new(),
    };
    let mut disks = Vec::new();
    let mut networks = Vec::new();
    collect_sections(root, &files, &mut disks, &mut networks)?;

    let mut raws = Vec::new();
    collect_systems(root, &files, &disks, &mut raws)?;

    let mut uuids = HashMap::new();
    let mut systems = Vec::with_capacity(raws.len());
    for raw in raws {
        systems.push(convert::to_system(raw, &disks, &mut uuids, opts)?);
    }
    Ok(Descriptor { version, lang, files, disks, networks, systems })
}

/// Namespace URI of an element from its own `xmlns` declarations.
fn namespace_of(e: &Element) -> Option<&str> {
    match e.name.split_once(':') {
        Some((prefix, _)) => e.attr(&format!("xmlns:{prefix}")),
        None => e.attr("xmlns"),
    }
}

/// Kind of a section or content element, from its name or (OVF 0.9) its
/// `xsi:type`, without the "_Type" suffix.
fn kind_of(e: &Element) -> &str {
    match e.local_name() {
        "Section" | "Content" => {
            let t = e.attr_local("type").unwrap_or("");
            let t = xml::local(t);
            t.strip_suffix("_Type").unwrap_or(t)
        }
        n => n,
    }
}

fn text_of(e: &Element) -> String {
    e.text().trim().to_string()
}

fn child_text(e: &Element, name: &str) -> Option<String> {
    e.child_local(name).map(text_of)
}

fn read_files(refs: &Element) -> Result<Vec<FileRef>> {
    let mut out = Vec::new();
    for f in refs.children_local("File") {
        let id = f.attr_local("id").ok_or_else(|| Error::Ovf("References/File without ovf:id".into()))?;
        let href =
            f.attr_local("href").ok_or_else(|| Error::Ovf(format!("References/File '{id}' without ovf:href")))?;
        check_href(href)?;
        out.push(FileRef {
            id: id.to_string(),
            href: href.to_string(),
            size: opt_u64(f, "size")?,
            compression: f.attr_local("compression").map(str::to_string),
            chunk_size: opt_u64(f, "chunkSize")?,
        });
    }
    Ok(out)
}

/// Hrefs must stay inside the package: relative, no "..", no URL.
pub(super) fn check_href(href: &str) -> Result<()> {
    let bad = href.is_empty()
        || href.starts_with('/')
        || href.starts_with('\\')
        || href.contains("://")
        || href.split(['/', '\\']).any(|c| c == "..");
    if bad {
        return Err(Error::Ovf(format!("file reference '{href}' points outside the package")));
    }
    Ok(())
}

fn opt_u64(e: &Element, name: &str) -> Result<Option<u64>> {
    match e.attr_local(name) {
        None => Ok(None),
        Some(v) => {
            v.trim().parse::<u64>().map(Some).map_err(|_| Error::Ovf(format!("<{}>: invalid {name} '{v}'", e.name)))
        }
    }
}

fn collect_sections(
    parent: &Element,
    files: &[FileRef],
    disks: &mut Vec<DiskImage>,
    networks: &mut Vec<Network>,
) -> Result<()> {
    for e in parent.elements() {
        match kind_of(e) {
            "DiskSection" => read_disk_section(e, files, disks)?,
            "NetworkSection" => {
                for n in e.children_local("Network") {
                    networks.push(Network {
                        name: n.attr_local("name").unwrap_or("").to_string(),
                        description: child_text(n, "Description").unwrap_or_default(),
                    });
                }
            }
            "VirtualSystemCollection" => collect_sections(e, files, disks, networks)?,
            _ => {}
        }
    }
    Ok(())
}

fn read_disk_section(section: &Element, files: &[FileRef], disks: &mut Vec<DiskImage>) -> Result<()> {
    for d in section.children_local("Disk") {
        let disk_id = d.attr_local("diskId").ok_or_else(|| Error::Ovf("DiskSection/Disk without ovf:diskId".into()))?;
        let format_uri = d
            .attr_local("format")
            .ok_or_else(|| Error::Ovf(format!("disk '{disk_id}' has no ovf:format")))?
            .to_string();
        let cap_str =
            d.attr_local("capacity").ok_or_else(|| Error::Ovf(format!("disk '{disk_id}' has no ovf:capacity")))?;
        let cap: u64 = cap_str
            .trim()
            .parse()
            .map_err(|_| Error::Ovf(format!("disk '{disk_id}': unsupported capacity '{cap_str}'")))?;
        let units = d.attr_local("capacityAllocationUnits").unwrap_or("");
        let mult = unit_multiplier(units)
            .ok_or_else(|| Error::Ovf(format!("disk '{disk_id}': unsupported capacity units '{units}'")))?;
        let capacity =
            cap.checked_mul(mult).ok_or_else(|| Error::Ovf(format!("disk '{disk_id}': capacity overflows")))?;
        let populated_size = opt_u64(d, "populatedSize")?;
        let vbox_uuid = d
            .attrs
            .iter()
            .find(|(k, _)| k.starts_with("vbox:") && xml::local(k) == "uuid")
            .and_then(|(_, v)| parse_uuid(v));

        let mut href = None;
        let mut file_size = None;
        let mut compression = None;
        let file_ref = d.attr_local("fileRef").map(str::to_string);
        if let Some(fr) = &file_ref {
            let f = files
                .iter()
                .find(|f| &f.id == fr)
                .ok_or_else(|| Error::Ovf(format!("disk '{disk_id}' references unknown file '{fr}'")))?;
            if f.href.ends_with(".nvram") {
                continue;
            }
            href = Some(f.href.clone());
            file_size = f.size;
            compression = f.compression.clone();
        }
        let format = format_name(&format_uri, href.as_deref(), compression.as_deref())
            .ok_or_else(|| Error::Ovf(format!("disk '{disk_id}': cannot tell the image format from '{format_uri}'")))?;
        disks.push(DiskImage {
            disk_id: disk_id.to_string(),
            file_ref,
            href,
            file_size,
            capacity,
            populated_size,
            format_uri,
            format,
            compression,
            vbox_uuid,
        });
    }
    Ok(())
}

/// Bytes per unit for DSP0004 programmatic units ("byte * 2^30") and the
/// legacy names. Empty means bytes.
pub(super) fn unit_multiplier(units: &str) -> Option<u64> {
    let u = units.trim();
    let lower = u.to_ascii_lowercase();
    let named = match lower.as_str() {
        "" | "byte" | "bytes" => Some(1),
        "kilobytes" | "kb" | "kib" => Some(1 << 10),
        "megabytes" | "mb" | "mib" => Some(1 << 20),
        "gigabytes" | "gb" | "gib" => Some(1 << 30),
        "terabytes" | "tb" | "tib" => Some(1 << 40),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let mut parts = lower.split('*').map(str::trim);
    if !matches!(parts.next(), Some("byte" | "bytes")) {
        return None;
    }
    let mut mult: u64 = 1;
    for p in parts {
        let factor = match p.split_once('^') {
            Some((b, e)) => b.trim().parse::<u64>().ok()?.checked_pow(e.trim().parse::<u32>().ok()?)?,
            None => p.parse::<u64>().ok()?,
        };
        mult = mult.checked_mul(factor)?;
    }
    Some(mult)
}

/// VirtualBox backend name from the format URI, falling back to the file
/// extension as `Appliance::i_findMediumFormatFromDiskImage` does.
pub(super) fn format_name(uri: &str, href: Option<&str>, compression: Option<&str>) -> Option<String> {
    let u = uri.to_ascii_lowercase();
    if u.contains("vmdk") {
        return Some("VMDK".into());
    }
    if uri.eq_ignore_ascii_case(FORMAT_VHD) {
        return Some("VHD".into());
    }
    if uri.eq_ignore_ascii_case(FORMAT_ISO) || u.contains("ecma-119") {
        return Some("RAW".into());
    }
    let mut name = href.unwrap_or("").to_ascii_lowercase();
    if compression == Some("gzip")
        && let Some((stem, _)) = name.rsplit_once('.')
    {
        name = stem.to_string();
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    format_from_extension(ext).map(str::to_string)
}

pub(super) fn format_from_extension(ext: &str) -> Option<&'static str> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "vmdk" => "VMDK",
        "vdi" => "VDI",
        "vhd" => "VHD",
        "vhdx" => "VHDX",
        "iso" | "img" | "raw" | "dmg" => "RAW",
        "qcow" | "qcow2" => "QCOW",
        "qed" => "QED",
        "hdd" => "Parallels",
        _ => return None,
    })
}

fn collect_systems(parent: &Element, files: &[FileRef], disks: &[DiskImage], out: &mut Vec<RawSystem>) -> Result<()> {
    for e in parent.elements() {
        match kind_of(e) {
            "VirtualSystem" => out.push(read_system(e, files, disks)?),
            "VirtualSystemCollection" => collect_systems(e, files, disks, out)?,
            _ => {}
        }
    }
    Ok(())
}

fn read_system(vs: &Element, files: &[FileRef], disks: &[DiskImage]) -> Result<RawSystem> {
    let mut sys = RawSystem {
        id: vs.attr_local("id").unwrap_or("").to_string(),
        vbox_machine: vs.elements().find(|c| c.name.contains(':') && c.local_name() == "Machine").cloned(),
        ..RawSystem::default()
    };
    for s in vs.elements() {
        if s.local_name() == "Section" && s.attr_local("type").is_none() {
            return Err(Error::Ovf(format!("virtual system '{}': 'Section' element without type", sys.id)));
        }
        match kind_of(s) {
            "EulaSection" => {
                if let Some(l) = child_text(s, "License") {
                    sys.license = Some(l);
                }
            }
            "ProductSection" => {
                let p = &mut sys.product;
                p.product = child_text(s, "Product").unwrap_or_default();
                p.vendor = child_text(s, "Vendor").unwrap_or_default();
                p.version = child_text(s, "Version").unwrap_or_default();
                p.product_url = child_text(s, "ProductUrl").unwrap_or_default();
                p.vendor_url = child_text(s, "VendorUrl").unwrap_or_default();
            }
            "VirtualHardwareSection" => read_hardware(s, files, disks, &mut sys)?,
            "OperatingSystemSection" => {
                let id = s.attr_local("id").ok_or_else(|| {
                    Error::Ovf(format!("virtual system '{}': OperatingSystemSection without ovf:id", sys.id))
                })?;
                let cim: u32 = id
                    .trim()
                    .parse()
                    .map_err(|_| Error::Ovf(format!("virtual system '{}': invalid OS id '{id}'", sys.id)))?;
                sys.cim = Some(cim);
                sys.cim_desc = child_text(s, "Description").unwrap_or_default();
                let os = s
                    .elements()
                    .find(|c| c.name.starts_with("vbox:") && c.local_name() == "OSType")
                    .map(text_of)
                    .or_else(|| {
                        s.attrs
                            .iter()
                            .find(|(k, _)| k.starts_with("vbox:") && xml::local(k).eq_ignore_ascii_case("OSType"))
                            .map(|(_, v)| v.clone())
                    });
                sys.vbox_os = os.filter(|o| !o.is_empty());
            }
            "AnnotationSection" => {
                if let Some(a) = child_text(s, "Annotation") {
                    sys.annotation = Some(a);
                }
            }
            _ => {}
        }
    }
    Ok(sys)
}

#[derive(Debug, Default)]
struct Item {
    kind: u32,
    has_kind: bool,
    required: bool,
    instance_id: String,
    subtype: String,
    parent: String,
    address: Option<i64>,
    address_on_parent: String,
    host_resource: String,
    connection: String,
    allocation_units: String,
    virtual_quantity: u64,
}

fn read_item(e: &Element) -> Result<Item> {
    let mut it = Item::default();
    for c in e.elements() {
        let v = text_of(c);
        match c.local_name() {
            "InstanceID" | "InstanceId" => it.instance_id = v,
            "HostResource" => it.host_resource = v,
            "ResourceType" => {
                let n: u64 = v.parse().map_err(|_| Error::Ovf(format!("invalid ResourceType '{v}'")))?;
                it.kind = n.min(0xffff) as u32;
                it.has_kind = true;
                it.required = e.attr_local("required") != Some("false");
            }
            "ResourceSubType" => it.subtype = v,
            "Parent" => it.parent = v,
            "Connection" => it.connection = v,
            "Address" => it.address = v.parse().ok(),
            "AddressOnParent" => it.address_on_parent = v,
            "AllocationUnits" => it.allocation_units = v,
            "VirtualQuantity" => it.virtual_quantity = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    if !it.has_kind || it.kind == 0 {
        return Err(Error::Ovf(format!("<{}> without ResourceType", e.name)));
    }
    if it.instance_id.is_empty() && matches!(it.kind, RT_IDE | RT_SCSI | RT_OTHER_STORAGE | 8 | 9) {
        return Err(Error::Ovf(format!("controller <{}> without InstanceID", e.name)));
    }
    Ok(it)
}

fn disk_id_from_host_resource(hr: &str) -> Option<&str> {
    ["ovf://disk/", "ovf:/disk/", "/disk/"].iter().find_map(|p| hr.strip_prefix(p)).filter(|s| !s.is_empty())
}

fn read_hardware(section: &Element, files: &[FileRef], disks: &[DiskImage], sys: &mut RawSystem) -> Result<()> {
    if let Some(t) = section.child_local("System").and_then(|s| child_text(s, "VirtualSystemType")) {
        sys.system_type = t;
    }
    let mut items = Vec::new();
    for e in section.elements() {
        if matches!(e.local_name(), "Item" | "StorageItem" | "EthernetPortItem") {
            items.push(read_item(e)?);
        }
    }
    let who = sys.id.clone();
    let mut primary_ide: Option<usize> = None;
    for i in &items {
        match i.kind {
            RT_PROCESSOR => {
                if i.virtual_quantity >= u64::from(u16::MAX) {
                    return Err(Error::Ovf(format!(
                        "virtual system '{who}': CPU count {} is too large",
                        i.virtual_quantity
                    )));
                }
                sys.cpus = i.virtual_quantity;
            }
            RT_MEMORY => {
                let units = if i.allocation_units.is_empty() { "MegaBytes" } else { &i.allocation_units };
                let mult = unit_multiplier(units).ok_or_else(|| {
                    Error::Ovf(format!("virtual system '{who}': invalid memory allocation unit '{units}'"))
                })?;
                sys.memory_bytes = i.virtual_quantity.saturating_mul(mult);
            }
            RT_IDE => {
                let mut c = RawController {
                    instance_id: i.instance_id.clone(),
                    kind: CtrlKind::Ide,
                    subtype: i.subtype.clone(),
                    address: i.address,
                    primary: false,
                };
                match primary_ide {
                    None => {
                        c.primary = true;
                        primary_ide = Some(sys.controllers.len());
                    }
                    Some(p) => {
                        let first = &mut sys.controllers[p];
                        if first.address == Some(0) && c.address == Some(1) {
                            first.primary = true;
                        } else if first.address == Some(1) && c.address == Some(0) {
                            first.primary = false;
                            c.primary = true;
                        }
                    }
                }
                sys.controllers.push(c);
            }
            RT_SCSI => {
                let kind =
                    if i.subtype.eq_ignore_ascii_case("VirtioSCSI") || i.subtype.eq_ignore_ascii_case("virtio-scsi") {
                        CtrlKind::VirtioScsi
                    } else {
                        CtrlKind::Scsi
                    };
                sys.controllers.push(RawController {
                    instance_id: i.instance_id.clone(),
                    kind,
                    subtype: i.subtype.clone(),
                    address: i.address,
                    primary: false,
                });
            }
            RT_OTHER_STORAGE => {
                let s = i.subtype.to_ascii_lowercase();
                let kind = match s.as_str() {
                    "ahci" | "vmware.sata.ahci" => CtrlKind::Sata,
                    "virtioscsi" | "virtio-scsi" => CtrlKind::VirtioScsi,
                    "nvme" | "vmware.nvme.controller" => CtrlKind::NVMe,
                    _ => {
                        return Err(Error::Ovf(format!(
                            "virtual system '{who}': storage controller subtype '{}' is not supported (AHCI, VirtioSCSI or NVMe)",
                            i.subtype
                        )));
                    }
                };
                sys.controllers.push(RawController {
                    instance_id: i.instance_id.clone(),
                    kind,
                    subtype: i.subtype.clone(),
                    address: i.address,
                    primary: false,
                });
            }
            RT_ETHERNET => sys.nics.push(RawNic { subtype: i.subtype.clone(), connection: i.connection.clone() }),
            RT_FLOPPY => sys.floppy = true,
            RT_CD | RT_DVD | RT_HARD_DISK => {}
            RT_USB => sys.usb = true,
            RT_SOUND => sys.sound = Some(i.subtype.clone()),
            RT_NVRAM => {
                let r = &i.host_resource;
                let id = ["ovf://file/", "ovf:/file/", "/file/"].iter().find_map(|p| r.strip_prefix(p));
                if let Some(id) = id {
                    let f = files.iter().find(|f| f.id == id).ok_or_else(|| {
                        Error::Ovf(format!("virtual system '{who}': NVRAM item references unknown file '{id}'"))
                    })?;
                    sys.nvram = Some(f.href.clone());
                }
            }
            k => {
                if i.required {
                    return Err(Error::Ovf(format!("virtual system '{who}': unknown required resource type {k}")));
                }
            }
        }
    }

    for i in &items {
        let device = match i.kind {
            RT_CD | RT_DVD => DeviceType::Dvd,
            RT_HARD_DISK => DeviceType::HardDisk,
            _ => continue,
        };
        let has_parent = sys.controllers.iter().any(|c| c.instance_id == i.parent);
        if !has_parent && !(device == DeviceType::Dvd && i.parent.is_empty()) {
            return Err(Error::Ovf(format!(
                "virtual system '{who}': item '{}' has invalid parent '{}'",
                i.instance_id, i.parent
            )));
        }
        let disk_id = disk_id_from_host_resource(&i.host_resource).map(str::to_string);
        let known = disk_id.as_deref().is_some_and(|d| disks.iter().any(|x| x.disk_id == d));
        if device == DeviceType::HardDisk && !known {
            return Err(Error::Ovf(format!(
                "virtual system '{who}': disk item '{}' has invalid host resource '{}'",
                i.instance_id, i.host_resource
            )));
        }
        sys.devices.push(RawDevice {
            device,
            parent: i.parent.clone(),
            address_on_parent: i.address_on_parent.trim().parse().unwrap_or(0),
            disk_id: disk_id.filter(|_| known),
        });
    }
    Ok(())
}
