// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! OVF 1.x descriptors as VMware tools write and read them (DSP0243 with the
//! `vmw:` extensions), through one neutral [`Appliance`] shape that converts
//! to and from a `.vmx`.

use std::fmt::Write as _;
use std::path::Path;

use crate::codec::{VmxFile, fmt_bool, parse_bool};
use crate::guestos;

const NS_OVF: &str = "http://schemas.dmtf.org/ovf/envelope/1";
const NS_RASD: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData";
const NS_VSSD: &str = "http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData";
const NS_VMW: &str = "http://www.vmware.com/schema/ovf";
pub const STREAM_FORMAT: &str = "http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtrlKind {
    Ide,
    Scsi,
    Sata,
    Nvme,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub instance: String,
    pub kind: CtrlKind,
    /// `lsilogic`, `lsilogicsas`, `VirtualSCSI`, `buslogic`, `vmware.sata.ahci`, ...
    pub subtype: String,
    /// Controller number on its bus (`scsi0` is 0).
    pub bus_number: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub disk_id: String,
    pub file_ref: Option<String>,
    pub capacity: u64,
    pub format: String,
    pub controller: String,
    pub unit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nic {
    pub subtype: String,
    pub connection: String,
    pub mac: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub id: String,
    pub href: String,
    pub size: Option<u64>,
    pub compression: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Appliance {
    pub name: String,
    pub annotation: String,
    /// vSphere guest id (`debian11_64Guest`), empty when unknown.
    pub os_type: String,
    pub cim_os: u32,
    /// `vmx-19`, `virtualbox-2.2`, ...
    pub families: Vec<String>,
    pub cpus: u32,
    pub cores_per_socket: Option<u32>,
    pub memory_mb: u64,
    pub controllers: Vec<Controller>,
    pub disks: Vec<Disk>,
    /// (controller instance, unit) of each optical drive.
    pub cdroms: Vec<(String, u32)>,
    pub nics: Vec<Nic>,
    pub networks: Vec<(String, String)>,
    pub files: Vec<FileRef>,
    /// `vmw:Config` pairs (`firmware`, `bootOptions.efiSecureBootEnabled`, ...).
    pub config: Vec<(String, String)>,
    /// `vmw:ExtraConfig` pairs.
    pub extra: Vec<(String, String)>,
    pub ovf_version: String,
}

impl Appliance {
    pub fn config(&self, key: &str) -> Option<&str> {
        self.config.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    pub fn vmx_family(&self) -> Option<u32> {
        self.families.iter().find_map(|f| f.strip_prefix("vmx-").and_then(|n| n.parse().ok()))
    }

    pub fn file(&self, id: &str) -> Option<&FileRef> {
        self.files.iter().find(|f| f.id == id)
    }

    /// `ddb.adapterType` of the VMDK written for disk `i`, from its controller.
    pub fn vmdk_adapter(&self, i: usize) -> &'static str {
        let ctrl = self.disks.get(i).and_then(|d| self.controllers.iter().find(|c| c.instance == d.controller));
        match ctrl {
            None => "ide",
            Some(c) if c.kind == CtrlKind::Ide => "ide",
            Some(c) if c.subtype.eq_ignore_ascii_case("buslogic") => "buslogic",
            Some(_) => "lsilogic",
        }
    }
}

fn attr<'a>(n: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == local).map(|a| a.value())
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, local: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == local)
}

fn text(n: roxmltree::Node, local: &str) -> Option<String> {
    child(n, local).and_then(|c| c.text()).map(|t| t.trim().to_string())
}

fn size_units(units: Option<&str>) -> u64 {
    let Some(u) = units else { return 1 };
    let u = u.replace(' ', "");
    if let Some(p) = u.strip_prefix("byte*2^") {
        return p.parse::<u32>().map(|e| 1u64 << e).unwrap_or(1);
    }
    match u.to_ascii_lowercase().as_str() {
        "kilobytes" | "kb" => 1 << 10,
        "megabytes" | "mb" => 1 << 20,
        "gigabytes" | "gb" => 1 << 30,
        _ => 1,
    }
}

/// Reads an OVF descriptor.
pub fn read(xml: &str) -> Result<Appliance, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("the descriptor is not valid XML: {e}"))?;
    let env = doc.root_element();
    if env.tag_name().name() != "Envelope" {
        return Err("the descriptor has no OVF Envelope".into());
    }
    let mut a = Appliance { ovf_version: if env.tag_name().namespace() == Some(NS_OVF) { "1.0".into() } else { "2.0".into() }, cpus: 1, ..Default::default() };
    if let Some(refs) = child(env, "References") {
        for f in refs.children().filter(|c| c.tag_name().name() == "File") {
            a.files.push(FileRef {
                id: attr(f, "id").unwrap_or_default().into(),
                href: attr(f, "href").unwrap_or_default().into(),
                size: attr(f, "size").and_then(|s| s.parse().ok()),
                compression: attr(f, "compression").map(str::to_string),
            });
        }
    }
    if let Some(ds) = child(env, "DiskSection") {
        for d in ds.children().filter(|c| c.tag_name().name() == "Disk") {
            let cap: u64 = attr(d, "capacity").and_then(|s| s.parse().ok()).unwrap_or(0);
            a.disks.push(Disk {
                disk_id: attr(d, "diskId").unwrap_or_default().into(),
                file_ref: attr(d, "fileRef").map(str::to_string),
                capacity: cap * size_units(attr(d, "capacityAllocationUnits")),
                format: attr(d, "format").unwrap_or_default().into(),
                controller: String::new(),
                unit: 0,
            });
        }
    }
    if let Some(ns) = child(env, "NetworkSection") {
        for n in ns.children().filter(|c| c.tag_name().name() == "Network") {
            a.networks.push((attr(n, "name").unwrap_or_default().into(), text(n, "Description").unwrap_or_default()));
        }
    }
    let vs = env
        .descendants()
        .find(|n| n.tag_name().name() == "VirtualSystem")
        .ok_or("the descriptor has no VirtualSystem")?;
    a.name = text(vs, "Name").unwrap_or_else(|| attr(vs, "id").unwrap_or("vm").to_string());
    if let Some(an) = child(vs, "AnnotationSection") {
        a.annotation = text(an, "Annotation").unwrap_or_default();
    }
    if let Some(os) = child(vs, "OperatingSystemSection") {
        a.cim_os = attr(os, "id").and_then(|s| s.parse().ok()).unwrap_or(0);
        a.os_type = os.attributes().find(|x| x.name() == "osType").map(|x| x.value().to_string()).unwrap_or_default();
    }
    let hw = child(vs, "VirtualHardwareSection").ok_or("the VirtualSystem has no VirtualHardwareSection")?;
    if let Some(sys) = child(hw, "System")
        && let Some(t) = text(sys, "VirtualSystemType")
    {
        a.families = t.split([' ', ',']).filter(|s| !s.is_empty()).map(str::to_string).collect();
    }
    let mut disk_items = Vec::new();
    for it in hw.children().filter(|c| c.is_element()) {
        match it.tag_name().name() {
            "Config" | "ExtraConfig" => {
                let k = it.attributes().find(|x| x.name() == "key").map(|x| x.value().to_string()).unwrap_or_default();
                let v = it.attributes().find(|x| x.name() == "value").map(|x| x.value().to_string()).unwrap_or_default();
                if it.tag_name().name() == "Config" { a.config.push((k, v)) } else { a.extra.push((k, v)) }
                continue;
            }
            "Item" | "StorageItem" | "EthernetPortItem" => {}
            _ => continue,
        }
        let rt: u32 = text(it, "ResourceType").and_then(|s| s.parse().ok()).unwrap_or(0);
        let inst = text(it, "InstanceID").unwrap_or_default();
        let sub = text(it, "ResourceSubType").unwrap_or_default();
        let addr: u32 = text(it, "Address").and_then(|s| s.parse().ok()).unwrap_or(0);
        let aop: u32 = text(it, "AddressOnParent").and_then(|s| s.parse().ok()).unwrap_or(0);
        let parent = text(it, "Parent").unwrap_or_default();
        let qty: u64 = text(it, "VirtualQuantity").and_then(|s| s.parse().ok()).unwrap_or(0);
        match rt {
            3 => {
                a.cpus = qty.max(1) as u32;
                a.cores_per_socket = it.children().find(|c| c.tag_name().name() == "CoresPerSocket").and_then(|c| c.text()).and_then(|t| t.trim().parse().ok());
            }
            4 => {
                let units = text(it, "AllocationUnits");
                a.memory_mb = (qty * size_units(units.as_deref().or(Some("byte*2^20")))) >> 20;
            }
            5 | 6 | 20 => {
                let kind = match (rt, sub.to_ascii_lowercase().as_str()) {
                    (5, _) => CtrlKind::Ide,
                    (6, _) => CtrlKind::Scsi,
                    (_, s) if s.contains("nvme") => CtrlKind::Nvme,
                    _ => CtrlKind::Sata,
                };
                a.controllers.push(Controller { instance: inst, kind, subtype: sub, bus_number: addr });
            }
            17 => {
                let host = text(it, "HostResource").unwrap_or_default();
                let id = host.rsplit('/').next().unwrap_or("").to_string();
                disk_items.push((id, parent, aop));
            }
            15 | 16 => a.cdroms.push((parent, aop)),
            10 => {
                let mac = text(it, "Address").filter(|s| !s.is_empty());
                a.nics.push(Nic { subtype: sub, connection: text(it, "Connection").unwrap_or_default(), mac });
            }
            _ => {}
        }
    }
    for (id, parent, unit) in disk_items {
        if let Some(d) = a.disks.iter_mut().find(|d| d.disk_id == id) {
            d.controller = parent;
            d.unit = unit;
        }
    }
    Ok(a)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Writes an OVF 1.0 descriptor with the `vmw:` extensions.
pub fn write(a: &Appliance) -> String {
    let mut x = String::new();
    let _ = writeln!(x, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        x,
        "<Envelope vmw:buildId=\"oxy-vmware\" xmlns=\"{NS_OVF}\" xmlns:cim=\"http://schemas.dmtf.org/wbem/wscim/1/common\" xmlns:ovf=\"{NS_OVF}\" xmlns:rasd=\"{NS_RASD}\" xmlns:vmw=\"{NS_VMW}\" xmlns:vssd=\"{NS_VSSD}\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
    );
    let _ = writeln!(x, "  <References>");
    for f in &a.files {
        let size = f.size.map(|s| format!(" ovf:size=\"{s}\"")).unwrap_or_default();
        let _ = writeln!(x, "    <File ovf:href=\"{}\" ovf:id=\"{}\"{size}/>", esc(&f.href), esc(&f.id));
    }
    let _ = writeln!(x, "  </References>");
    let _ = writeln!(x, "  <DiskSection>\n    <Info>Virtual disk information</Info>");
    for d in &a.disks {
        let fr = d.file_ref.as_ref().map(|f| format!(" ovf:fileRef=\"{}\"", esc(f))).unwrap_or_default();
        let _ = writeln!(
            x,
            "    <Disk ovf:capacity=\"{}\" ovf:capacityAllocationUnits=\"byte\" ovf:diskId=\"{}\"{fr} ovf:format=\"{}\"/>",
            d.capacity,
            esc(&d.disk_id),
            esc(&d.format)
        );
    }
    let _ = writeln!(x, "  </DiskSection>");
    let _ = writeln!(x, "  <NetworkSection>\n    <Info>The list of logical networks</Info>");
    for (n, desc) in &a.networks {
        let _ = writeln!(x, "    <Network ovf:name=\"{}\">\n      <Description>{}</Description>\n    </Network>", esc(n), esc(desc));
    }
    let _ = writeln!(x, "  </NetworkSection>");
    let _ = writeln!(x, "  <VirtualSystem ovf:id=\"{}\">\n    <Info>A virtual machine</Info>\n    <Name>{}</Name>", esc(&a.name), esc(&a.name));
    if !a.annotation.is_empty() {
        let _ = writeln!(x, "    <AnnotationSection ovf:required=\"false\">\n      <Info>A human-readable annotation</Info>\n      <Annotation>{}</Annotation>\n    </AnnotationSection>", esc(&a.annotation));
    }
    let _ = writeln!(
        x,
        "    <OperatingSystemSection ovf:id=\"{}\" vmw:osType=\"{}\">\n      <Info>The kind of installed guest operating system</Info>\n    </OperatingSystemSection>",
        a.cim_os,
        esc(&a.os_type)
    );
    let _ = writeln!(x, "    <VirtualHardwareSection>\n      <Info>Virtual hardware requirements</Info>");
    let _ = writeln!(
        x,
        "      <System>\n        <vssd:ElementName>Virtual Hardware Family</vssd:ElementName>\n        <vssd:InstanceID>0</vssd:InstanceID>\n        <vssd:VirtualSystemIdentifier>{}</vssd:VirtualSystemIdentifier>\n        <vssd:VirtualSystemType>{}</vssd:VirtualSystemType>\n      </System>",
        esc(&a.name),
        esc(&a.families.join(" "))
    );
    let item = |x: &mut String, fields: &[(&str, String)], extra: &str| {
        let _ = writeln!(x, "      <Item>");
        let mut fs: Vec<&(&str, String)> = fields.iter().collect();
        fs.sort_by_key(|f| f.0);
        for (k, v) in fs {
            let _ = writeln!(x, "        <rasd:{k}>{}</rasd:{k}>", esc(v));
        }
        x.push_str(extra);
        let _ = writeln!(x, "      </Item>");
    };
    let cps = a.cores_per_socket.map(|c| format!("        <vmw:CoresPerSocket ovf:required=\"false\">{c}</vmw:CoresPerSocket>\n")).unwrap_or_default();
    item(
        &mut x,
        &[
            ("AllocationUnits", "hertz * 10^6".into()),
            ("Description", "Number of Virtual CPUs".into()),
            ("ElementName", format!("{} virtual CPU(s)", a.cpus)),
            ("InstanceID", "1".into()),
            ("ResourceType", "3".into()),
            ("VirtualQuantity", a.cpus.to_string()),
        ],
        &cps,
    );
    item(
        &mut x,
        &[
            ("AllocationUnits", "byte * 2^20".into()),
            ("Description", "Memory Size".into()),
            ("ElementName", format!("{}MB of memory", a.memory_mb)),
            ("InstanceID", "2".into()),
            ("ResourceType", "4".into()),
            ("VirtualQuantity", a.memory_mb.to_string()),
        ],
        "",
    );
    for c in &a.controllers {
        let (rt, name) = match c.kind {
            CtrlKind::Ide => ("5", "IDE Controller"),
            CtrlKind::Scsi => ("6", "SCSI Controller"),
            CtrlKind::Sata => ("20", "SATA Controller"),
            CtrlKind::Nvme => ("20", "NVME Controller"),
        };
        let mut f = vec![
            ("Address", c.bus_number.to_string()),
            ("ElementName", format!("{name} {}", c.bus_number)),
            ("InstanceID", c.instance.clone()),
            ("ResourceType", rt.into()),
        ];
        if !c.subtype.is_empty() {
            f.push(("ResourceSubType", c.subtype.clone()));
        }
        item(&mut x, &f, "");
    }
    let mut next = 100 + a.controllers.len() as u32;
    for (i, d) in a.disks.iter().enumerate() {
        next += 1;
        item(
            &mut x,
            &[
                ("AddressOnParent", d.unit.to_string()),
                ("ElementName", format!("Hard Disk {}", i + 1)),
                ("HostResource", format!("ovf:/disk/{}", d.disk_id)),
                ("InstanceID", next.to_string()),
                ("Parent", d.controller.clone()),
                ("ResourceType", "17".into()),
            ],
            "",
        );
    }
    for (i, (p, u)) in a.cdroms.iter().enumerate() {
        next += 1;
        item(
            &mut x,
            &[
                ("AddressOnParent", u.to_string()),
                ("AutomaticAllocation", "false".into()),
                ("ElementName", format!("CD/DVD Drive {}", i + 1)),
                ("InstanceID", next.to_string()),
                ("Parent", p.clone()),
                ("ResourceType", "15".into()),
            ],
            "",
        );
    }
    for (i, n) in a.nics.iter().enumerate() {
        next += 1;
        let mut f = vec![
            ("AddressOnParent", (7 + i).to_string()),
            ("AutomaticAllocation", "true".into()),
            ("Connection", n.connection.clone()),
            ("Description", format!("{} ethernet adapter on \"{}\"", n.subtype, n.connection)),
            ("ElementName", format!("Network adapter {}", i + 1)),
            ("InstanceID", next.to_string()),
            ("ResourceSubType", n.subtype.clone()),
            ("ResourceType", "10".into()),
        ];
        if let Some(m) = &n.mac {
            f.push(("Address", m.clone()));
        }
        item(&mut x, &f, "");
    }
    for (k, v) in &a.config {
        let _ = writeln!(x, "      <vmw:Config ovf:required=\"false\" vmw:key=\"{}\" vmw:value=\"{}\"/>", esc(k), esc(v));
    }
    for (k, v) in &a.extra {
        let _ = writeln!(x, "      <vmw:ExtraConfig ovf:required=\"false\" vmw:key=\"{}\" vmw:value=\"{}\"/>", esc(k), esc(v));
    }
    let _ = writeln!(x, "    </VirtualHardwareSection>\n  </VirtualSystem>\n</Envelope>");
    x
}

/// CIM operating system id for a `.vmx` guest id (DSP1041 values VMware writes).
fn cim_os(vmx_id: &str) -> u32 {
    let l = vmx_id.to_ascii_lowercase();
    let b64 = guestos::is_64bit_id(&l);
    if l.starts_with("debian") {
        if b64 { 96 } else { 95 }
    } else if l.starts_with("ubuntu") {
        if b64 { 94 } else { 93 }
    } else if l.starts_with("rhel") || l.starts_with("centos") {
        if b64 { 80 } else { 79 }
    } else if l.starts_with("freebsd") {
        if b64 { 78 } else { 42 }
    } else if l.starts_with("win") || l.starts_with("longhorn") {
        if b64 { 103 } else { 1 }
    } else if l.contains("linux") || l.starts_with("fedora") || l.starts_with("opensuse") || l.starts_with("sles") {
        if b64 { 101 } else { 36 }
    } else if b64 {
        102
    } else {
        1
    }
}

/// Disk a `.vmx` drive points at, for export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDisk {
    pub node: String,
    pub source: std::path::PathBuf,
}

/// Builds the appliance for a `.vmx`. Disk ids, file names and capacities
/// are filled by the caller once the disks are converted.
pub fn from_vmx(v: &VmxFile, vmx_path: &Path, name: Option<&str>) -> (Appliance, Vec<ExportDisk>) {
    let dir = vmx_path.parent().unwrap_or(Path::new("."));
    let name = name.map(str::to_string).or_else(|| v.get("displayName").map(str::to_string)).unwrap_or_else(|| {
        vmx_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "vm".into())
    });
    let guest = v.get("guestOS").unwrap_or("other");
    let mut a = Appliance {
        name: name.clone(),
        annotation: v.get("annotation").unwrap_or("").to_string(),
        os_type: guestos::vmx_to_vsphere(guest),
        cim_os: cim_os(guest),
        families: vec![format!("vmx-{:02}", v.get_u64("virtualHW.version").unwrap_or(19))],
        cpus: v.get_u64("numvcpus").unwrap_or(1).max(1) as u32,
        cores_per_socket: v.get_u64("cpuid.coresPerSocket").map(|c| c as u32),
        memory_mb: v.get_u64("memsize").unwrap_or(256),
        ovf_version: "1.0".into(),
        ..Default::default()
    };
    if let Some(f) = v.get("firmware") {
        a.config.push(("firmware".into(), f.to_string()));
    }
    if v.get("uefi.secureBoot.enabled").and_then(parse_bool) == Some(true) {
        a.config.push(("bootOptions.efiSecureBootEnabled".into(), "true".into()));
    }
    let on = |k: &str| v.get(k).and_then(parse_bool).unwrap_or(false);
    let mut disks = Vec::new();
    let mut inst = 3;
    for (bus, kind, count) in [("ide", CtrlKind::Ide, 2u32), ("scsi", CtrlKind::Scsi, 4), ("sata", CtrlKind::Sata, 4), ("nvme", CtrlKind::Nvme, 4)] {
        for c in 0..count {
            let head = format!("{bus}{c}");
            let units: Vec<u32> = (0..30).filter(|u| on(&format!("{head}:{u}.present"))).collect();
            if units.is_empty() || (kind != CtrlKind::Ide && !on(&format!("{head}.present"))) {
                continue;
            }
            let subtype = match kind {
                CtrlKind::Ide => "PIIX4".to_string(),
                CtrlKind::Scsi => match v.get(&format!("{head}.virtualDev")).unwrap_or("lsilogic").to_ascii_lowercase().as_str() {
                    "pvscsi" => "VirtualSCSI".into(),
                    "lsisas1068" => "lsilogicsas".into(),
                    "buslogic" => "buslogic".into(),
                    _ => "lsilogic".into(),
                },
                CtrlKind::Sata => "vmware.sata.ahci".into(),
                CtrlKind::Nvme => "vmware.nvme.controller".into(),
            };
            let id = inst.to_string();
            inst += 1;
            a.controllers.push(Controller { instance: id.clone(), kind: kind.clone(), subtype, bus_number: c });
            for u in units {
                let node = format!("{head}:{u}");
                let dt = v.get(&format!("{node}.deviceType")).unwrap_or("").to_ascii_lowercase();
                let file = v.get(&format!("{node}.fileName")).unwrap_or("");
                if dt.contains("cdrom") || file.to_ascii_lowercase().ends_with(".iso") {
                    a.cdroms.push((id.clone(), u));
                    continue;
                }
                if file.is_empty() {
                    continue;
                }
                let n = disks.len() + 1;
                a.disks.push(Disk {
                    disk_id: format!("vmdisk{n}"),
                    file_ref: Some(format!("file{n}")),
                    capacity: 0,
                    format: STREAM_FORMAT.into(),
                    controller: id.clone(),
                    unit: u,
                });
                disks.push(ExportDisk { node, source: crate::vmdk::resolve_near(dir, file) });
            }
        }
    }
    for n in 0..10 {
        let head = format!("ethernet{n}");
        if !on(&format!("{head}.present")) {
            continue;
        }
        let subtype = match v.get(&format!("{head}.virtualDev")).unwrap_or("e1000").to_ascii_lowercase().as_str() {
            "vmxnet3" => "VmxNet3",
            "vmxnet" | "vmxnet2" => "VmxNet2",
            "e1000e" => "E1000e",
            "vlance" => "PCNet32",
            _ => "E1000",
        }
        .to_string();
        let ct = v.get(&format!("{head}.connectionType")).unwrap_or("nat").to_ascii_lowercase();
        let connection = match ct.as_str() {
            "bridged" => "bridged".into(),
            "hostonly" => "hostonly".into(),
            "custom" => v.get(&format!("{head}.vnet")).unwrap_or("custom").to_string(),
            _ => "nat".into(),
        };
        if !a.networks.iter().any(|(n, _)| *n == connection) {
            a.networks.push((connection.clone(), format!("The {connection} network")));
        }
        let mac = (v.get(&format!("{head}.addressType")).is_some_and(|t| t.eq_ignore_ascii_case("static")))
            .then(|| v.get(&format!("{head}.address")).map(str::to_string))
            .flatten();
        a.nics.push(Nic { subtype, connection, mac });
    }
    (a, disks)
}

/// The `.vmx` for an appliance. `disk_files[i]` is the file name, relative to
/// the `.vmx`, of `a.disks[i]`.
pub fn to_vmx(a: &Appliance, disk_files: &[String], extra_config: bool) -> VmxFile {
    let mut v = VmxFile::new();
    v.set(".encoding", "UTF-8");
    v.set("config.version", "8");
    v.set("virtualHW.version", &a.vmx_family().unwrap_or(19).to_string());
    v.set("displayName", &a.name);
    if !a.annotation.is_empty() {
        v.set("annotation", &a.annotation);
    }
    let guest = if a.os_type.is_empty() { cim_fallback(a.cim_os).to_string() } else { guestos::vsphere_to_vmx(&a.os_type) };
    v.set("guestOS", &guest);
    v.set("memsize", &a.memory_mb.max(4).to_string());
    v.set("numvcpus", &a.cpus.max(1).to_string());
    if let Some(c) = a.cores_per_socket {
        v.set("cpuid.coresPerSocket", &c.to_string());
    }
    if let Some(f) = a.config("firmware") {
        v.set("firmware", f);
    }
    if a.config("bootOptions.efiSecureBootEnabled").and_then(parse_bool) == Some(true) {
        v.set("uefi.secureBoot.enabled", "TRUE");
    }
    let mut counters = [0u32; 4];
    let mut heads = Vec::new();
    for c in &a.controllers {
        let (bus, i) = match c.kind {
            CtrlKind::Ide => ("ide", 0),
            CtrlKind::Scsi => ("scsi", 1),
            CtrlKind::Sata => ("sata", 2),
            CtrlKind::Nvme => ("nvme", 3),
        };
        let n = if c.kind == CtrlKind::Ide { c.bus_number.min(1) } else { counters[i] };
        counters[i] += 1;
        let head = format!("{bus}{n}");
        v.set(&format!("{head}.present"), "TRUE");
        if c.kind == CtrlKind::Scsi {
            let dev = match c.subtype.to_ascii_lowercase().as_str() {
                "virtualscsi" => "pvscsi",
                "lsilogicsas" => "lsisas1068",
                "buslogic" => "buslogic",
                _ => "lsilogic",
            };
            v.set(&format!("{head}.virtualDev"), dev);
        }
        heads.push((c.instance.clone(), c.kind.clone(), head));
    }
    let head_of = |inst: &str| heads.iter().find(|(i, _, _)| i == inst).map(|(_, k, h)| (k.clone(), h.clone()));
    for (i, d) in a.disks.iter().enumerate() {
        let (kind, head) = head_of(&d.controller).unwrap_or((CtrlKind::Scsi, "scsi0".into()));
        if !v.contains(&format!("{head}.present")) {
            v.set(&format!("{head}.present"), "TRUE");
            v.set(&format!("{head}.virtualDev"), "lsilogic");
        }
        let unit = if kind == CtrlKind::Ide { d.unit.min(1) } else { d.unit };
        let node = format!("{head}:{unit}");
        v.set(&format!("{node}.present"), "TRUE");
        v.set(&format!("{node}.fileName"), disk_files.get(i).map(String::as_str).unwrap_or(""));
    }
    for (p, u) in &a.cdroms {
        let Some((kind, head)) = head_of(p) else { continue };
        let unit = if kind == CtrlKind::Ide { (*u).min(1) } else { *u };
        let node = format!("{head}:{unit}");
        v.set(&format!("{node}.present"), "TRUE");
        v.set(&format!("{node}.deviceType"), "cdrom-raw");
        v.set(&format!("{node}.startConnected"), fmt_bool(false));
    }
    for (i, n) in a.nics.iter().enumerate() {
        let head = format!("ethernet{i}");
        v.set(&format!("{head}.present"), "TRUE");
        let dev = match n.subtype.to_ascii_lowercase().as_str() {
            "vmxnet3" => "vmxnet3",
            "vmxnet2" | "vmxnet" => "vmxnet",
            "e1000e" => "e1000e",
            "pcnet32" | "pcnet" | "am79c970a" | "am79c973" => "vlance",
            _ => "e1000",
        };
        v.set(&format!("{head}.virtualDev"), dev);
        v.set(&format!("{head}.connectionType"), match n.connection.to_ascii_lowercase().as_str() {
            "bridged" => "bridged",
            "hostonly" | "host-only" => "hostonly",
            _ => "nat",
        });
        match &n.mac {
            Some(m) => {
                v.set(&format!("{head}.addressType"), "static");
                v.set(&format!("{head}.address"), m);
            }
            None => v.set(&format!("{head}.addressType"), "generated"),
        }
    }
    v.set("floppy0.present", "FALSE");
    if extra_config {
        for (k, val) in &a.extra {
            v.set(k, val);
        }
    }
    v
}

fn cim_fallback(cim: u32) -> &'static str {
    match cim {
        95 => "debian10",
        96 => "debian10-64",
        93 => "ubuntu",
        94 => "ubuntu-64",
        79 => "rhel7",
        80 => "rhel7-64",
        42 => "freebsd",
        78 => "freebsd-64",
        36 => "otherLinux",
        101 | 100 => "otherLinux-64",
        103 => "windows9-64",
        102 => "other-64",
        n if (2..=40).contains(&n) && n != 36 => "winNetEnterprise",
        _ => "other",
    }
}

/// `SHA256(file)= hex` lines; `algo` is `SHA1`, `SHA256` or `SHA512`.
pub fn manifest_line(algo: &str, file: &str, hex: &str) -> String {
    format!("{algo}({file})= {hex}\n")
}

/// Parses manifest lines into (algorithm, file, hex digest).
pub fn parse_manifest(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let (left, hex) = l.split_once(")=")?;
            let (algo, file) = left.split_once('(')?;
            Some((algo.trim().to_string(), file.to_string(), hex.trim().to_ascii_lowercase()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vmx_round_trips_through_an_ovf_descriptor() {
        let v = VmxFile::parse(
            b"displayName = \"web\"\nguestOS = \"debian11-64\"\nmemsize = \"512\"\nnumvcpus = \"2\"\nfirmware = \"efi\"\nscsi0.present = \"TRUE\"\nscsi0.virtualDev = \"pvscsi\"\nscsi0:0.present = \"TRUE\"\nscsi0:0.fileName = \"web.vmdk\"\nethernet0.present = \"TRUE\"\nethernet0.virtualDev = \"vmxnet3\"\nethernet0.connectionType = \"nat\"\n",
        );
        let (mut a, disks) = from_vmx(&v, Path::new("/x/web.vmx"), None);
        assert_eq!(disks[0].source, Path::new("/x/web.vmdk"));
        a.disks[0].capacity = 1 << 20;
        a.files.push(FileRef { id: "file1".into(), href: "web-disk1.vmdk".into(), size: Some(10), compression: None });
        let xml = write(&a);
        let b = read(&xml).unwrap();
        assert_eq!(b.os_type, "debian11_64Guest");
        assert_eq!(b.families, ["vmx-19"]);
        assert_eq!(b.disks[0].controller, b.controllers[0].instance);
        assert_eq!(b.config("firmware"), Some("efi"));
        let back = to_vmx(&b, &["web-disk1.vmdk".into()], false);
        assert_eq!(back.get("guestOS"), Some("debian11-64"));
        assert_eq!(back.get("scsi0.virtualDev"), Some("pvscsi"));
        assert_eq!(back.get("scsi0:0.fileName"), Some("web-disk1.vmdk"));
        assert_eq!(back.get("ethernet0.virtualDev"), Some("vmxnet3"));
        assert_eq!(back.get("numvcpus"), Some("2"));
        assert_eq!(back.get("firmware"), Some("efi"));
    }

    #[test]
    fn manifests_parse() {
        let m = parse_manifest("SHA256(a.ovf)= AB12\nSHA1(b.vmdk)= cd\n");
        assert_eq!(m[0], ("SHA256".into(), "a.ovf".into(), "ab12".into()));
        assert_eq!(m[1].0, "SHA1");
    }
}
