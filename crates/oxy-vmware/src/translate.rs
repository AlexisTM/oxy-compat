// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! A `.vmx` machine as an engine machine file.
//!
//! The hardware a VMware guest observes is given to the engine as data: DMI
//! strings, ACPI ids, PCI ids, subsystem ids and slots, drive strings and the
//! MAC prefix. Devices the engine has no model for are replaced by a standard
//! device the guest is likely to drive, and each replacement is reported as a
//! [`Note`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toml::Value as T;

use crate::codec::{VmxFile, parse_bool};
use crate::guestos;
use crate::uuid::{format_standard, format_vmware_uuid, parse_vmware_uuid};

/// PCI vendor id of VMware's virtual devices.
pub const VMWARE_PCI_VENDOR: u16 = 0x15ad;
/// Subsystem id VMware gives its chipset functions and LSI adapters.
pub const VMWARE_SUBSYSTEM: u16 = 0x1976;
/// MAC prefix of generated addresses.
pub const GENERATED_MAC_PREFIX: [u8; 3] = [0x00, 0x0c, 0x29];
/// MAC prefix of static addresses.
pub const STATIC_MAC_PREFIX: [u8; 3] = [0x00, 0x50, 0x56];

/// Controllers of one bus kind the engine runs.
const MAX_CONTROLLERS: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The `.vmx` key the note is about.
    pub key: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskUse {
    /// Engine `disk.<n>` index.
    pub index: usize,
    /// `.vmx` node, `scsi0:0`.
    pub node: String,
    pub file: Option<PathBuf>,
    pub cdrom: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Translation {
    /// Full engine machine file.
    pub toml: String,
    pub disks: Vec<DiskUse>,
    /// Engine networks the machine uses, to create first: (name, kind).
    pub networks: Vec<(String, String)>,
    /// Shares in engine order: (`.vmx` share name, host path).
    pub shares: Vec<(String, String)>,
    pub notes: Vec<Note>,
    /// Engine `os` token.
    pub os: String,
    pub firmware_efi: bool,
}

struct Tree(toml::Table);

impl Tree {
    fn put(&mut self, key: &str, v: T) {
        let mut parts: Vec<&str> = key.split('.').collect();
        let last = parts.pop().unwrap_or_default();
        let mut t = &mut self.0;
        for p in parts {
            t = t.entry(p.to_string()).or_insert_with(|| T::Table(toml::Table::new())).as_table_mut().expect("branch");
        }
        t.insert(last.to_string(), v);
    }
    fn s(&mut self, key: &str, v: impl Into<String>) {
        self.put(key, T::String(v.into()));
    }
    fn i(&mut self, key: &str, v: i64) {
        self.put(key, T::Integer(v));
    }
    fn b(&mut self, key: &str, v: bool) {
        self.put(key, T::Boolean(v));
    }
    fn pci(&mut self, node: &str, slot: Option<&str>, ids: Option<(u16, u16)>, sub: Option<(u16, u16)>) {
        if let Some(s) = slot {
            self.s(&format!("{node}.pci.slot"), s);
        }
        if let Some((v, d)) = ids {
            self.s(&format!("{node}.pci.vendor"), format!("0x{v:04x}"));
            self.s(&format!("{node}.pci.device"), format!("0x{d:04x}"));
        }
        if let Some((v, d)) = sub {
            self.s(&format!("{node}.pci.subsystem_vendor"), format!("0x{v:04x}"));
            self.s(&format!("{node}.pci.subsystem"), format!("0x{d:04x}"));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BusKind {
    Scsi,
    Sata,
    Nvme,
    Ide,
}

impl BusKind {
    fn parse(head: &str) -> Option<(BusKind, u32)> {
        let l = head.to_ascii_lowercase();
        for (p, k) in [("scsi", BusKind::Scsi), ("sata", BusKind::Sata), ("nvme", BusKind::Nvme), ("ide", BusKind::Ide)] {
            if let Some(n) = l.strip_prefix(p).and_then(|n| n.parse().ok()) {
                return Some((k, n));
            }
        }
        None
    }
    fn engine(self) -> &'static str {
        match self {
            BusKind::Scsi => "scsi",
            BusKind::Sata => "sata",
            BusKind::Nvme => "nvme",
            BusKind::Ide => "ide",
        }
    }
}

/// A `.vmx` value that is true unless written false.
fn on(v: &VmxFile, key: &str) -> bool {
    v.get(key).and_then(parse_bool).unwrap_or(false)
}

fn present(v: &VmxFile, head: &str) -> bool {
    on(v, &format!("{head}.present"))
}

/// The machine's BIOS UUID (`uuid.bios`), if any.
pub fn bios_uuid(v: &VmxFile) -> Option<[u8; 16]> {
    v.get("uuid.bios").and_then(parse_vmware_uuid)
}

/// `aa:bb:cc:dd:ee:ff` from any spelling with 12 hex digits.
pub fn normalize_mac(s: &str) -> Option<String> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return None;
    }
    let l = hex.to_ascii_lowercase();
    Some((0..6).map(|i| &l[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":"))
}

/// The generated MAC of adapter `n`: the generated prefix, then the last
/// three bytes of the BIOS UUID with the adapter offset added.
pub fn generated_mac(uuid: &[u8; 16], offset: u32) -> String {
    let tail = (u32::from(uuid[13]) << 16 | u32::from(uuid[14]) << 8 | u32::from(uuid[15])).wrapping_add(offset) & 0xff_ffff;
    format!("00:0c:29:{:02x}:{:02x}:{:02x}", (tail >> 16) & 0xff, (tail >> 8) & 0xff, tail & 0xff)
}

struct Drive {
    bus: BusKind,
    ctrl: u32,
    unit: u32,
    node: String,
    cdrom: bool,
    floppy: bool,
    file: Option<PathBuf>,
}

fn drives(v: &VmxFile, dir: &Path, notes: &mut Vec<Note>) -> Vec<Drive> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for e in v.entries() {
        let Some(head) = e.key.strip_suffix(".present").or_else(|| e.key.strip_suffix(".PRESENT")) else { continue };
        let Some((ctrl, unit)) = head.split_once(':') else { continue };
        let Some((bus, n)) = BusKind::parse(ctrl) else { continue };
        let Ok(unit) = unit.parse::<u32>() else { continue };
        let node = format!("{}{}:{}", bus.engine(), n, unit);
        if !seen.insert(node.clone()) || !present(v, head) || !present(v, ctrl) && bus != BusKind::Ide {
            continue;
        }
        let dt = v.get(&format!("{head}.deviceType")).unwrap_or("").to_ascii_lowercase();
        let file = v.get(&format!("{head}.fileName")).unwrap_or("");
        let cdrom = dt.contains("cdrom") || file.to_ascii_lowercase().ends_with(".iso");
        let connected = v.get(&format!("{head}.startConnected")).and_then(parse_bool).unwrap_or(true);
        let host_device = matches!(dt.as_str(), "atapi-cdrom" | "cdrom-raw" | "scsi-passthru" | "rawdisk");
        if host_device {
            notes.push(Note {
                key: format!("{head}.deviceType"),
                message: format!("host device passthrough (`{dt}`) is not offered; the drive is presented with an empty tray"),
            });
        }
        let file = (!file.is_empty() && !host_device && connected).then(|| crate::vmdk::resolve_near(dir, file));
        out.push(Drive { bus, ctrl: n, unit, node, cdrom, floppy: false, file });
    }
    if present(v, "floppy0") {
        let ft = v.get("floppy0.fileType").unwrap_or("").to_ascii_lowercase();
        let f = v.get("floppy0.fileName").unwrap_or("");
        if ft == "file" && !f.is_empty() {
            out.push(Drive {
                bus: BusKind::Ide,
                ctrl: 99,
                unit: 0,
                node: "floppy0".into(),
                cdrom: false,
                floppy: true,
                file: Some(crate::vmdk::resolve_near(dir, f)),
            });
        }
    }
    // Hard disks first so the firmware's first disk is the boot disk.
    out.sort_by_key(|d| (d.cdrom || d.floppy, d.floppy, d.bus, d.ctrl, d.unit));
    out
}

fn scsi_model(dev: &str, notes: &mut Vec<Note>, key: &str) -> (&'static str, Option<(u16, u16)>) {
    match dev.to_ascii_lowercase().as_str() {
        "" | "lsilogic" => ("lsi-spi", Some((0x1000, 0x0030))),
        "lsisas1068" => ("lsi-sas", Some((0x1000, 0x0054))),
        "buslogic" => ("buslogic", None),
        "pvscsi" => {
            notes.push(Note {
                key: key.into(),
                message: "the paravirtual SCSI adapter (pvscsi) has no engine model; an LSI SAS1068 adapter (`lsi-sas`) is presented, which Linux (mptsas) and Windows drive in-box".into(),
            });
            ("lsi-sas", Some((0x1000, 0x0054)))
        }
        other => {
            notes.push(Note { key: key.into(), message: format!("unknown SCSI adapter `{other}`; an LSI 53C1030 (`lsi-spi`) is presented") });
            ("lsi-spi", Some((0x1000, 0x0030)))
        }
    }
}

fn nic_model(dev: &str, default_e1000: bool, notes: &mut Vec<Note>, key: &str) -> (&'static str, Option<(u16, u16)>) {
    let l = dev.to_ascii_lowercase();
    let e1000 = ("e1000-82545em", Some((VMWARE_PCI_VENDOR, 0x0750)));
    match l.as_str() {
        "e1000" => e1000,
        "" if default_e1000 => e1000,
        "" | "vlance" => ("pcnet-pci", None),
        "e1000e" => {
            notes.push(Note { key: key.into(), message: "the e1000e (82574L) adapter has no engine model; an Intel 82545EM (`e1000-82545em`) is presented".into() });
            e1000
        }
        "vmxnet" | "vmxnet2" | "vmxnet3" => {
            notes.push(Note {
                key: key.into(),
                message: format!("the paravirtual adapter `{l}` has no engine model; an Intel 82545EM (`e1000-82545em`) is presented, which every current guest drives in-box"),
            });
            e1000
        }
        other => {
            notes.push(Note { key: key.into(), message: format!("unknown adapter `{other}`; an Intel 82545EM is presented") });
            e1000
        }
    }
}

/// The interface of this computer that bridged adapters join: `OXY_VMWARE_BRIDGE`, else the one
/// with the default route, as the vendor's automatic bridging picks it. `nat` names none.
pub fn bridge_interface() -> Option<String> {
    if let Some(i) = std::env::var("OXY_VMWARE_BRIDGE").ok().filter(|i| !i.is_empty()) {
        return (i != "nat").then_some(i);
    }
    default_route(&std::fs::read_to_string("/proc/net/route").unwrap_or_default())
}

/// The interface of the default route with the lowest metric in `/proc/net/route`.
fn default_route(table: &str) -> Option<String> {
    let rows = table.lines().skip(1).map(|l| l.split_whitespace().collect::<Vec<_>>());
    rows.filter(|f| f.len() > 7 && f[1] == "00000000" && f[7] == "00000000").min_by_key(|f| f[6].parse::<u32>().unwrap_or(u32::MAX)).map(|f| f[0].to_string())
}

/// Engine network for a `.vmx` connection type.
fn network(v: &VmxFile, head: &str, bridge: Option<&str>, nets: &mut Vec<(String, String)>, notes: &mut Vec<Note>) -> String {
    let ct = v.get(&format!("{head}.connectionType")).unwrap_or("nat").to_ascii_lowercase();
    let vnet = v.get(&format!("{head}.vnet")).unwrap_or("").to_ascii_lowercase();
    let private = |name: String, nets: &mut Vec<(String, String)>| {
        if !nets.iter().any(|(n, _)| *n == name) {
            nets.push((name.clone(), "private".into()));
        }
        name
    };
    match ct.as_str() {
        "nat" => "nat".into(),
        "hostonly" => private("vmnet1".into(), nets),
        "custom" if vnet == "vmnet8" => "nat".into(),
        "custom" if vnet.starts_with("vmnet") && vnet[5..].chars().all(|c| c.is_ascii_digit()) && vnet.len() > 5 => private(vnet, nets),
        "bridged" => match bridge {
            Some(i) => format!("bridge:{i}"),
            None => {
                notes.push(Note {
                    key: format!("{head}.connectionType"),
                    message: "no interface of this computer to bridge to (set OXY_VMWARE_BRIDGE to one); the adapter is on the engine's NAT instead".into(),
                });
                "nat".into()
            }
        },
        "pvn" | "custom" => {
            let name = format!("vmw-{}", sanitize(&vnet).chars().take(20).collect::<String>());
            private(name, nets)
        }
        other => {
            notes.push(Note { key: format!("{head}.connectionType"), message: format!("unknown connection type `{other}`; NAT is used") });
            "nat".into()
        }
    }
}

enum Throughput {
    Iops(u64),
    Bytes(u64),
}

/// `sched.<node>.throughputCap`: `1000IOPS`, `512KBps`, `10MBps`.
fn throughput(s: &str) -> Option<Throughput> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let n: u64 = s[..split].parse().ok()?;
    match s[split..].trim().to_ascii_lowercase().as_str() {
        "iops" => Some(Throughput::Iops(n)),
        "kbps" => Some(Throughput::Bytes(n << 10)),
        "mbps" => Some(Throughput::Bytes(n << 20)),
        _ => None,
    }
}

/// `VID:PID` of `usb.autoConnect.deviceN = "vid:0x0781 pid:0x5567"`, with `/SERIAL` when the
/// entry names one unit (`serialnum:...`).
fn autoconnect_id(s: &str) -> Option<String> {
    let (mut vid, mut pid, mut serial) = (None, None, None);
    for (k, x) in s.split_whitespace().filter_map(|w| w.split_once(':')) {
        let hex = u16::from_str_radix(x.trim_start_matches("0x").trim_start_matches("0X"), 16).ok();
        match k.to_ascii_lowercase().as_str() {
            "vid" => vid = hex,
            "pid" => pid = hex,
            "serialnum" if !x.is_empty() => serial = Some(x),
            _ => {}
        }
    }
    let id = format!("{:04x}:{:04x}", vid?, pid?);
    Some(serial.map_or(id.clone(), |s| format!("{id}/{s}")))
}

/// The last vCPU's APIC id: the engine packs core and socket numbers into fields rounded up to a power of two.
fn highest_apic_id(sockets: u64, cores: u64) -> u64 {
    let bits = |n: u64| if n <= 1 { 0 } else { 64 - (n - 1).leading_zeros() };
    ((sockets.max(1) - 1) << bits(cores)) | (cores.max(1) - 1)
}

/// One contiguous range `a-b` (or one CPU) for a `sched.cpu.affinity` list.
fn cpu_range(s: &str) -> Option<String> {
    let mut cpus = Vec::new();
    for part in s.split(',') {
        let (a, b) = match part.trim().split_once('-') {
            Some((a, b)) => (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?),
            None => {
                let n = part.trim().parse::<u32>().ok()?;
                (n, n)
            }
        };
        cpus.extend(a..=b);
    }
    cpus.sort_unstable();
    cpus.dedup();
    let (first, last) = (*cpus.first()?, *cpus.last()?);
    (last - first + 1 == cpus.len() as u32).then(|| if first == last { first.to_string() } else { format!("{first}-{last}") })
}

/// Engine machine name text: lower case, `[a-z0-9-]`, no leading or trailing dash.
pub fn sanitize(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "vm".into() } else { out }
}

/// Translates a `.vmx` into an engine machine file for machine `name`.
pub fn to_engine(v: &VmxFile, vmx_path: &Path, name: &str) -> Translation {
    to_engine_on(v, vmx_path, name, bridge_interface().as_deref())
}

/// As [`to_engine`], with bridged adapters on the host interface `bridge`.
pub fn to_engine_on(v: &VmxFile, vmx_path: &Path, name: &str, bridge: Option<&str>) -> Translation {
    let dir = vmx_path.parent().unwrap_or(Path::new("."));
    let mut notes = Vec::new();
    let mut t = Tree(toml::Table::new());
    t.s("name", name);
    let guest = v.get("guestOS").unwrap_or("other");
    let model_id = guestos::model_os_type(guest).model_id;
    let efi = v.get("firmware").is_some_and(|f| f.eq_ignore_ascii_case("efi"));
    // Only FreeBSD 11 and later have a numbered guest id.
    let recent = efi || guest.to_ascii_lowercase().trim_start_matches("freebsd").starts_with(|c: char| c.is_ascii_digit());
    let os = guestos::engine_os(model_id, recent);
    t.s("os", os);
    if let Some(a) = v.get("annotation") {
        t.s("description", a.replace('\n', " "));
    }
    t.s("firmware", if efi { "uefi" } else { "bios" });
    if efi && on(v, "uefi.secureBoot.enabled") {
        t.b("boot.secure", true);
    }
    // VMware's board is a 440BX with a PIIX4 south bridge: the engine's PIIX
    // platform is the closest the guest drivers know.
    t.s("platform.kind", "pc-piix3");
    let sub = Some((VMWARE_PCI_VENDOR, VMWARE_SUBSYSTEM));
    t.pci("platform.host_bridge", None, None, sub);
    t.pci("platform.isa_bridge", None, None, sub);
    t.pci("platform.pm", None, None, sub);

    let mem = v.get_u64("memsize").unwrap_or(256).max(4);
    t.s("memory", format!("{mem}M"));
    let asked = v.get_u64("numvcpus").unwrap_or(1).max(1);
    if asked > 255 {
        notes.push(Note { key: "numvcpus".into(), message: format!("{asked} vCPUs; the engine runs at most 255") });
    }
    let cpus = asked.min(255);
    t.i("cpu.count", cpus as i64);
    // Without the key every vCPU is a socket of its own.
    let cps = v.get_u64("cpuid.coresPerSocket").filter(|c| *c >= 1).unwrap_or(1);
    if !cpus.is_multiple_of(cps) {
        notes.push(Note { key: "cpuid.coresPerSocket".into(), message: format!("{cps} cores per socket does not divide {cpus} vCPUs; the engine picks the topology") });
    } else if highest_apic_id(cpus / cps, cps) > 254 {
        notes.push(Note {
            key: "cpuid.coresPerSocket".into(),
            message: format!("{} sockets of {cps} cores needs APIC ids above 254; the engine picks the topology", cpus / cps),
        });
    } else {
        t.i("cpu.sockets", (cpus / cps) as i64);
        t.i("cpu.cores", cps as i64);
        t.i("cpu.threads", 1);
    }
    if on(v, "vhv.enable") {
        notes.push(Note { key: "vhv.enable".into(), message: "nested virtualization is not switched per machine; the host CPU model decides".into() });
    }
    notes.push(Note {
        key: "hypervisor.cpuid.v0".into(),
        message: "the vendor's hypervisor CPUID leaves and backdoor port are not presented; the engine's paravirtual interfaces for this guest kind are".into(),
    });

    if let Some(order) = v.get("bios.bootOrder") {
        let mut out: Vec<&str> = Vec::new();
        for w in order.split(',').map(|w| w.trim().to_ascii_lowercase()) {
            let e = match w.as_str() {
                "hdd" => "disk",
                "cdrom" => "cdrom",
                "floppy" => "floppy",
                "ethernet" | "ethernet0" | "net" => "network",
                _ => continue,
            };
            if !out.contains(&e) {
                out.push(e);
            }
        }
        if !out.is_empty() {
            t.put("boot.order", T::Array(out.into_iter().map(|s| T::String(s.into())).collect()));
        }
    }

    // Storage.
    let ds = drives(v, dir, &mut notes);
    let mut disks = Vec::new();
    let mut scsi_ctrl: Option<u32> = None;
    let mut sata_used = std::collections::BTreeSet::new();
    // Each controller of a bus kind is its own engine controller, in order of appearance.
    let mut ctrl_index: BTreeMap<(&'static str, u32), u32> = BTreeMap::new();
    let mut scsi_models: BTreeMap<u32, String> = BTreeMap::new();
    for (i, d) in ds.iter().enumerate() {
        let k = format!("disk.{i}");
        let bus = if d.floppy { "floppy" } else { d.bus.engine() };
        t.s(&format!("{k}.kind"), if d.floppy { "floppy" } else if d.cdrom { "cdrom" } else { "disk" });
        t.s(&format!("{k}.bus"), bus);
        match &d.file {
            Some(f) => t.s(&format!("{k}.file"), f.to_string_lossy()),
            None if !d.cdrom && !d.floppy => {
                notes.push(Note { key: format!("{}.fileName", d.node), message: "a hard disk without a file is left out".into() });
            }
            None => {}
        }
        let mut ctl = 0;
        if !d.floppy && d.bus != BusKind::Ide {
            let n = ctrl_index.keys().filter(|(b, _)| *b == bus).count() as u32;
            ctl = *ctrl_index.entry((bus, d.ctrl)).or_insert(n);
            if ctl >= MAX_CONTROLLERS {
                notes.push(Note {
                    key: d.node.clone(),
                    message: format!("the engine has {MAX_CONTROLLERS} {bus} controllers at most; this drive joins the last one"),
                });
                ctl = MAX_CONTROLLERS - 1;
            }
            if d.bus == BusKind::Scsi {
                scsi_models.entry(d.ctrl).or_insert_with(|| v.get(&format!("scsi{}.virtualDev", d.ctrl)).unwrap_or("").to_ascii_lowercase());
            }
        }
        if ctl > 0 {
            t.i(&format!("{k}.controller"), i64::from(ctl));
        }
        let port = match d.bus {
            _ if d.floppy => Some(0),
            BusKind::Ide => Some(d.ctrl * 2 + d.unit),
            BusKind::Scsi => Some(d.unit).filter(|p| *p < 16),
            BusKind::Sata => Some(d.unit).filter(|p| *p < 30 && sata_used.insert((ctl, *p))),
            BusKind::Nvme => Some(d.unit).filter(|p| *p < 64),
        };
        if let Some(p) = port {
            t.i(&format!("{k}.port"), i64::from(p));
        }
        if d.cdrom {
            t.b(&format!("{k}.readonly"), true);
        }
        let (model, firmware, vendor) = match (d.bus, d.cdrom) {
            (BusKind::Ide, false) => ("VMware Virtual IDE Hard Drive", "00000001", None),
            (BusKind::Ide, true) => ("VMware Virtual IDE CDROM Drive", "00000001", None),
            (BusKind::Sata, false) => ("VMware Virtual SATA Hard Drive", "00000001", None),
            (BusKind::Sata, true) => ("VMware Virtual SATA CDRW Drive", "00000001", None),
            (BusKind::Scsi, false) => ("VMware Virtual S", "1.0", Some("VMware,")),
            (BusKind::Scsi, true) => ("VMware SATA CD00", "1.00", Some("NECVMWar")),
            (BusKind::Nvme, _) => ("VMware Virtual NVMe Disk", "1.3", None),
        };
        if !d.floppy {
            t.s(&format!("{k}.ident.model"), model);
            t.s(&format!("{k}.ident.firmware"), firmware);
            if let Some(vn) = vendor {
                t.s(&format!("{k}.ident.vendor"), vn);
            }
            if matches!(d.bus, BusKind::Ide | BusKind::Sata) && !d.cdrom {
                t.s(&format!("{k}.ident.serial"), format!("{:020}", i + 1));
            }
            // A spinning disk unless the file says otherwise, as VMware reports.
            let ssd = v.get(&format!("{}.virtualSSD", d.node)).and_then(parse_bool).unwrap_or(false);
            t.b(&format!("{k}.ssd"), ssd);
        }
        if d.bus == BusKind::Scsi && !d.floppy && scsi_ctrl.is_none() {
            scsi_ctrl = Some(d.ctrl);
        }
        if let Some(cap) = v.get(&format!("sched.{}.throughputCap", d.node)) {
            match throughput(cap) {
                Some(Throughput::Iops(n)) => t.i(&format!("{k}.iops"), n.clamp(1, 10_000_000) as i64),
                Some(Throughput::Bytes(b)) => t.s(&format!("{k}.bps"), format!("{}B", b.clamp(4096, 1 << 40))),
                None => notes.push(Note { key: format!("sched.{}.throughputCap", d.node), message: format!("`{cap}` is not a limit in IOPS or bytes per second; the disk runs unlimited") }),
            }
        }
        disks.push(DiskUse { index: i, node: d.node.clone(), file: d.file.clone(), cdrom: d.cdrom });
    }
    if let Some(c) = scsi_ctrl {
        let key = format!("scsi{c}.virtualDev");
        if let Some(first) = scsi_models.get(&c)
            && scsi_models.values().any(|m| m != first)
        {
            notes.push(Note { key: key.clone(), message: "the engine gives every SCSI controller the first one's model".into() });
        }
        let (model, ids) = scsi_model(v.get(&key).unwrap_or(""), &mut notes, &key);
        t.s("storage.scsi.model", model);
        let sub = if model == "buslogic" { None } else { Some((VMWARE_PCI_VENDOR, VMWARE_SUBSYSTEM)) };
        t.pci("storage.scsi", Some("00:10.0"), ids, sub);
    }
    if ds.iter().any(|d| d.bus == BusKind::Sata) {
        t.pci("storage.sata", Some("00:11.0"), Some((VMWARE_PCI_VENDOR, 0x07e0)), Some((VMWARE_PCI_VENDOR, 0x07e0)));
    }
    if ds.iter().any(|d| d.bus == BusKind::Nvme) {
        t.pci("storage.nvme", Some("00:12.0"), Some((VMWARE_PCI_VENDOR, 0x07f0)), Some((VMWARE_PCI_VENDOR, 0x07f0)));
    }
    if ds.iter().any(|d| d.bus == BusKind::Ide && !d.floppy) {
        t.s("storage.ide.model", "piix4");
        t.pci("storage.ide", None, None, sub);
    }

    // Network adapters.
    let uuid = bios_uuid(v);
    let mut networks = Vec::new();
    let mut nic = 0usize;
    for n in 0..10u32 {
        let head = format!("ethernet{n}");
        if !present(v, &head) {
            continue;
        }
        let k = format!("net.{nic}");
        let dkey = format!("{head}.virtualDev");
        let default_e1000 = guestos::is_64bit_id(guest) || matches!(os, "windows-7" | "windows-10" | "windows-11");
        let (model, ids) = nic_model(v.get(&dkey).unwrap_or(""), default_e1000, &mut notes, &dkey);
        t.s(&format!("{k}.model"), model);
        t.s(&format!("{k}.network"), network(v, &head, bridge, &mut networks, &mut notes));
        let at = v.get(&format!("{head}.addressType")).unwrap_or("generated").to_ascii_lowercase();
        let mac = match at.as_str() {
            "static" => v.get(&format!("{head}.address")).and_then(normalize_mac),
            _ => v.get(&format!("{head}.generatedAddress")).and_then(normalize_mac).or_else(|| {
                let off = v.get_u64(&format!("{head}.generatedAddressOffset")).unwrap_or(u64::from(n) * 10) as u32;
                uuid.map(|u| generated_mac(&u, off))
            }),
        };
        if let Some(m) = mac {
            t.s(&format!("{k}.mac"), m);
        }
        if v.get(&format!("{head}.startConnected")).and_then(parse_bool) == Some(false) {
            t.b(&format!("{k}.link"), false);
        }
        let slot = format!("00:{:02x}.0", 0x14 + nic);
        t.pci(&k, Some(&slot), ids.map(|_| (0x8086, 0x100f)), ids);
        nic += 1;
    }
    if nic == 0 {
        t.put("net", T::Table(toml::Table::new()));
    }

    // Display.
    let svga = v.get("svga.present").and_then(parse_bool).unwrap_or(true);
    if svga {
        t.s("display.model", "vga");
        t.s("display.pci.slot", "00:0f.0");
        t.s("display.pci.subsystem_vendor", "0x15ad");
        t.s("display.pci.subsystem", "0x0405");
        if let Some(vram) = v.get_u64("svga.vramSize") {
            let mb = (vram / (1 << 20)).clamp(1, 256);
            t.s("display.memory", format!("{mb}M"));
        }
        notes.push(Note {
            key: "svga.present".into(),
            message: "the vendor's SVGA II adapter has no engine model; the engine's standard VGA (Bochs VBE interface) is presented with its own ids".into(),
        });
    } else {
        t.s("display.model", "none");
    }
    if on(v, "RemoteDisplay.vnc.enabled") {
        let port = v.get_u64("RemoteDisplay.vnc.port").unwrap_or(5900);
        let ip = v.get("RemoteDisplay.vnc.ip").filter(|s| !s.is_empty()).unwrap_or("127.0.0.1");
        t.s("screen.listen", format!("{ip}:{port}"));
        if let Some(p) = v.get("RemoteDisplay.vnc.password").filter(|s| !s.is_empty()) {
            t.s("screen.password", p);
        }
    }

    // USB and input.
    let usb = if on(v, "usb_xhci.present") {
        Some(("xhci", 0x0779u16))
    } else if on(v, "ehci.present") {
        Some(("ehci", 0x0770))
    } else if on(v, "usb.present") {
        notes.push(Note { key: "usb.present".into(), message: "the UHCI controller has no engine model; an OHCI controller is presented".into() });
        Some(("ohci", 0))
    } else {
        None
    };
    if let Some((c, dev)) = usb {
        t.s("usb.controller", c);
        t.pci("usb", Some("00:13.0"), (dev != 0).then_some((VMWARE_PCI_VENDOR, dev)), (dev != 0).then_some((VMWARE_PCI_VENDOR, dev)));
        // Without the setting the pointer is the engine's choice for the guest kind.
        if on(v, "mouse.vusb.enable") {
            t.s("input.pointer", "usb-tablet");
        }
        if on(v, "keyboard.vusb.enable") {
            t.s("input.keyboard", "usb");
        }
    }

    // Sound.
    if present(v, "sound") {
        let dev = v.get("sound.virtualDev").unwrap_or("es1371").to_ascii_lowercase();
        let model = match dev.as_str() {
            "hdaudio" => "hda",
            "sb16" => "sb16",
            _ => {
                notes.push(Note { key: "sound.virtualDev".into(), message: format!("the `{dev}` sound card has no engine model; an Intel HD Audio controller is presented") });
                "hda"
            }
        };
        t.s("audio.model", model);
        let connected = !v.get("sound.startConnected").is_some_and(|c| c.eq_ignore_ascii_case("false"));
        t.b("audio.output", connected);
        t.b("audio.input", connected);
        if model == "hda" {
            t.pci("audio", Some("00:0e.0"), Some((VMWARE_PCI_VENDOR, 0x1977)), Some((VMWARE_PCI_VENDOR, 0x1977)));
        }
    }

    // Serial ports.
    for n in 0..4u32 {
        let head = format!("serial{n}");
        if !present(v, &head) {
            continue;
        }
        let ft = v.get(&format!("{head}.fileType")).unwrap_or("").to_ascii_lowercase();
        let file = v.get(&format!("{head}.fileName")).unwrap_or("");
        let k = format!("serial.{n}");
        match ft.as_str() {
            "file" if !file.is_empty() => {
                t.s(&format!("{k}.mode"), "file");
                t.s(&format!("{k}.path"), crate::vmdk::resolve_near(dir, file).to_string_lossy());
            }
            "pipe" | "network" if !file.is_empty() && !file.contains("://") => {
                t.s(&format!("{k}.mode"), "socket");
                t.s(&format!("{k}.path"), crate::vmdk::resolve_near(dir, file).to_string_lossy());
            }
            _ => {
                notes.push(Note { key: format!("{head}.fileType"), message: format!("serial backend `{ft}` is not offered; the port output goes to the machine log") });
                t.s(&format!("{k}.mode"), "log");
            }
        }
    }

    // Parallel ports.
    for n in 0..2u32 {
        let head = format!("parallel{n}");
        let k = format!("parallel.{n}");
        if !present(v, &head) {
            continue;
        }
        let ft = v.get(&format!("{head}.fileType")).unwrap_or("").to_ascii_lowercase();
        let file = v.get(&format!("{head}.fileName")).unwrap_or("");
        if ft == "file" && !file.is_empty() {
            t.s(&format!("{k}.mode"), "file");
            t.s(&format!("{k}.path"), crate::vmdk::resolve_near(dir, file).to_string_lossy());
        } else {
            notes.push(Note { key: format!("{head}.fileType"), message: format!("parallel backend `{ft}` is not offered; the port output goes to the machine log") });
            t.s(&format!("{k}.mode"), "log");
        }
    }

    // Shared folders.
    let mut shares = Vec::new();
    if !v.get("isolation.tools.hgfs.disable").and_then(parse_bool).unwrap_or(false) {
        for n in 0..64u32 {
            let head = format!("sharedFolder{n}");
            if !present(v, &head) || v.get(&format!("{head}.enabled")).and_then(parse_bool) == Some(false) {
                continue;
            }
            let Some(host) = v.get(&format!("{head}.hostPath")).filter(|p| !p.is_empty()) else { continue };
            let gname = v.get(&format!("{head}.guestName")).unwrap_or(host).to_string();
            let k = format!("share.{}", shares.len());
            t.s(&format!("{k}.host"), host);
            t.s(&format!("{k}.guest"), format!("/mnt/hgfs/{gname}"));
            t.s(&format!("{k}.tag"), gname.chars().filter(|c| c.is_ascii_graphic()).take(36).collect::<String>());
            if !on(v, &format!("{head}.writeAccess")) {
                t.b(&format!("{k}.readonly"), true);
            }
            shares.push((gname, host.to_string()));
        }
    }

    // TPM, host USB devices, CPU affinity, clock.
    if on(v, "vtpm.present") {
        t.s("tpm.model", "tis");
    }
    if on(v, "vwdt.present") {
        notes.push(Note { key: "vwdt.present".into(), message: "the vendor's ACPI watchdog has no engine model; no watchdog is presented".into() });
    }
    let mut host_usb = 0;
    for n in 0..16 {
        let key = format!("usb.autoConnect.device{n}");
        let Some(val) = v.get(&key) else { continue };
        match autoconnect_id(val) {
            Some(id) if usb.is_some() && host_usb < 8 => {
                t.s(&format!("usb.{host_usb}.host"), id);
                t.b(&format!("usb.{host_usb}.optional"), true);
                host_usb += 1;
            }
            _ => notes.push(Note { key, message: "only a vendor and product id, with a serial number for one unit, is taken, on a machine with a USB controller and at most 8".into() }),
        }
    }
    if let Some(aff) = v.get("sched.cpu.affinity").filter(|a| !a.eq_ignore_ascii_case("all") && !a.trim().is_empty()) {
        match cpu_range(aff) {
            Some(r) => t.s("cpu.pinning", r),
            None => notes.push(Note { key: "sched.cpu.affinity".into(), message: format!("`{aff}` is not one contiguous range of host CPUs; the vCPUs are not pinned") }),
        }
    }
    if let Some(secs) = v.get("rtc.diffFromUTC").and_then(|x| x.trim().parse::<i64>().ok()) {
        t.s("clock.rtc", "utc");
        t.i("clock.offset_ms", secs.saturating_mul(1000));
    }

    // Text only, and dormant without the agent. Written when the file has a word on it: a machine
    // that says nothing keeps the engine's default, which shares none.
    let barred = |what: &str| v.get(&format!("isolation.tools.{what}.disable")).and_then(parse_bool);
    let (copy, paste) = (barred("copy"), barred("paste"));
    if copy.is_some() || paste.is_some() {
        t.s("agent.clipboard", match (copy.unwrap_or(false), paste.unwrap_or(false)) {
            (false, false) => "both",
            (true, false) => "to-guest",
            (false, true) => "to-host",
            (true, true) => "off",
        });
    }

    // No virtio RNG or balloon on this vendor's hardware; the agent channel
    // stays, since guest operations go through it.
    t.b("rng.enabled", false);
    t.b("balloon.enabled", false);
    notes.push(Note {
        key: "tools.syncTime".into(),
        message: "the vendor's tools backdoor and VMCI device are not presented; guest operations use the engine's agent over its own virtio channel".into(),
    });

    // Firmware identity, as guests of this vendor observe it.
    let hw = v.get_u64("virtualHW.version").unwrap_or(19);
    if efi {
        t.s("identity.dmi.bios.vendor", "VMware, Inc.");
        t.s("identity.dmi.bios.version", format!("VMW{hw}1.00V.0.B64.0000000000"));
        t.s("identity.dmi.bios.date", "01/01/2023");
        t.s("identity.dmi.system.product", format!("VMware{hw},1"));
    } else {
        t.s("identity.dmi.bios.vendor", "Phoenix Technologies LTD");
        t.s("identity.dmi.bios.version", "6.00");
        t.s("identity.dmi.bios.date", "11/12/2020");
        t.s("identity.dmi.system.product", "VMware Virtual Platform");
    }
    t.s("identity.dmi.system.manufacturer", "VMware, Inc.");
    t.s("identity.dmi.system.version", "None");
    t.s("identity.dmi.system.family", "");
    if let Some(u) = uuid {
        t.s("identity.dmi.system.uuid", format_standard(&u));
        t.s("identity.dmi.system.serial", format!("VMware-{}", format_vmware_uuid(&u)));
    }
    t.s("identity.dmi.board.manufacturer", "Intel Corporation");
    t.s("identity.dmi.board.product", "440BX Desktop Reference Platform");
    t.s("identity.dmi.board.version", "None");
    t.s("identity.dmi.board.serial", "None");
    t.s("identity.dmi.chassis.manufacturer", "No Enclosure");
    t.i("identity.dmi.chassis.type", 1);
    t.s("identity.dmi.chassis.version", "N/A");
    t.s("identity.dmi.chassis.serial", "None");
    t.s("identity.dmi.chassis.asset_tag", "No Asset Tag");
    t.s("identity.dmi.oem.0", "[MS_VM_CERT/SHA1/27d66596a61c48dd3dc7216fd715126e33f59ae7]");
    t.s("identity.dmi.oem.1", "Welcome to the Virtual Machine");
    t.s("identity.acpi.oem_id", "INTEL");
    t.s("identity.acpi.oem_table_id", "440BX");
    t.i("identity.acpi.oem_revision", 0x0604_0000);
    t.s("identity.acpi.creator_id", "VMW");
    t.i("identity.acpi.creator_revision", 0x0132_4272);
    notes.push(Note {
        key: "virtualHW.version".into(),
        message: "the host bridge, ISA bridge and power management functions keep the engine's ids and slots, which its firmware identifies the platform by; they carry the vendor's subsystem id".into(),
    });

    Translation {
        toml: toml::to_string(&T::Table(t.0)).unwrap_or_default(),
        disks,
        networks,
        shares,
        notes,
        os: os.to_string(),
        firmware_efi: efi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(text: &str) -> (toml::Table, Translation) {
        let v = VmxFile::parse(text.as_bytes());
        let t = to_engine_on(&v, Path::new("/vms/a/a.vmx"), "a", None);
        (t.toml.parse().unwrap(), t)
    }

    #[test]
    fn a_workstation_linux_guest_becomes_engine_keys_with_its_identity() {
        let (t, tr) = tr(concat!(
            "guestOS = \"debian12-64\"\nmemsize = \"1024\"\nnumvcpus = \"2\"\ncpuid.coresPerSocket = \"2\"\n",
            "uuid.bios = \"56 4d 12 34 56 78 9a bc-de f0 11 22 33 44 55 66\"\n",
            "scsi0.present = \"TRUE\"\nscsi0.virtualDev = \"pvscsi\"\nscsi0:0.present = \"TRUE\"\nscsi0:0.fileName = \"a.vmdk\"\n",
            "sata0.present = \"TRUE\"\nsata0:1.present = \"TRUE\"\nsata0:1.deviceType = \"cdrom-image\"\nsata0:1.fileName = \"/iso/d.iso\"\n",
            "ethernet0.present = \"TRUE\"\nethernet0.virtualDev = \"vmxnet3\"\nethernet0.connectionType = \"nat\"\nethernet0.addressType = \"generated\"\n",
            "RemoteDisplay.vnc.enabled = \"TRUE\"\nRemoteDisplay.vnc.port = \"5937\"\n",
        ));
        assert_eq!(t["os"].as_str(), Some("debian-12"));
        assert_eq!(t["memory"].as_str(), Some("1024M"));
        assert_eq!(t["cpu"]["cores"].as_integer(), Some(2));
        assert_eq!(t["disk"]["0"]["file"].as_str(), Some("/vms/a/a.vmdk"));
        assert_eq!(t["disk"]["0"]["bus"].as_str(), Some("scsi"));
        assert_eq!(t["disk"]["0"]["ident"]["vendor"].as_str(), Some("VMware,"));
        assert_eq!(t["disk"]["1"]["kind"].as_str(), Some("cdrom"));
        assert_eq!(t["disk"]["1"]["port"].as_integer(), Some(1));
        assert_eq!(t["storage"]["scsi"]["model"].as_str(), Some("lsi-sas"));
        assert_eq!(t["storage"]["sata"]["pci"]["vendor"].as_str(), Some("0x15ad"));
        assert_eq!(t["net"]["0"]["model"].as_str(), Some("e1000-82545em"));
        assert_eq!(t["net"]["0"]["mac"].as_str(), Some("00:0c:29:44:55:66"));
        assert_eq!(t["net"]["0"]["pci"]["subsystem"].as_str(), Some("0x0750"));
        assert_eq!(t["screen"]["listen"].as_str(), Some("127.0.0.1:5937"));
        assert_eq!(t["identity"]["dmi"]["system"]["serial"].as_str(), Some("VMware-56 4d 12 34 56 78 9a bc-de f0 11 22 33 44 55 66"));
        assert_eq!(t["identity"]["dmi"]["system"]["uuid"].as_str(), Some("564d1234-5678-9abc-def0-112233445566"));
        assert!(tr.notes.iter().any(|n| n.message.contains("pvscsi")));
        assert!(tr.notes.iter().any(|n| n.message.contains("vmxnet3")));
        assert!(tr.notes.iter().any(|n| n.message.contains("SVGA")));
    }

    #[test]
    fn tpm_usb_devices_affinity_rate_caps_and_clock_reach_the_engine() {
        let (t, tr) = tr(concat!(
            "guestOS = \"windows11-64\"\nfirmware = \"efi\"\nnumvcpus = \"2\"\nvtpm.present = \"TRUE\"\nvwdt.present = \"TRUE\"\n",
            "usb_xhci.present = \"TRUE\"\nusb.autoConnect.device0 = \"vid:0x0781 pid:0x5567\"\nusb.autoConnect.device1 = \"path:1/0/2\"\n",
            "sched.cpu.affinity = \"2,3\"\nrtc.diffFromUTC = \"-3600\"\n",
            "nvme0.present = \"TRUE\"\nnvme0:0.present = \"TRUE\"\nnvme0:0.fileName = \"a.vmdk\"\nsched.nvme0:0.throughputCap = \"500IOPS\"\n",
        ));
        assert_eq!(t["tpm"]["model"].as_str(), Some("tis"));
        assert_eq!(t["usb"]["0"]["host"].as_str(), Some("0781:5567"));
        assert_eq!(t["usb"]["0"]["optional"].as_bool(), Some(true));
        assert!(t["usb"].get("1").is_none());
        assert_eq!(t["cpu"]["pinning"].as_str(), Some("2-3"));
        assert_eq!(t["clock"]["offset_ms"].as_integer(), Some(-3_600_000));
        assert_eq!(t["clock"]["rtc"].as_str(), Some("utc"));
        assert_eq!(t["disk"]["0"]["iops"].as_integer(), Some(500));
        assert!(tr.notes.iter().any(|n| n.key == "vwdt.present"));
        assert!(t.get("audio").is_none());
        let (t, _) = self::tr("guestOS = \"windows10-64\"\nsound.present = \"TRUE\"\nsound.virtualDev = \"hdaudio\"\n");
        assert_eq!((t["audio"]["output"].as_bool(), t["audio"]["input"].as_bool()), (Some(true), Some(true)));
        let (t, _) = self::tr("guestOS = \"windows10-64\"\nsound.present = \"TRUE\"\nsound.startConnected = \"FALSE\"\n");
        assert_eq!((t["audio"]["output"].as_bool(), t["audio"]["input"].as_bool()), (Some(false), Some(false)));
        assert!(tr.notes.iter().any(|n| n.key == "usb.autoConnect.device1"));
        assert_eq!(throughput("4MBps").map(|x| matches!(x, Throughput::Bytes(4194304))), Some(true));
        assert_eq!(cpu_range("0,2"), None);
    }

    #[test]
    fn a_bridged_adapter_joins_the_interface_of_the_default_route() {
        let table = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\nwlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\neth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\neth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\n";
        assert_eq!(default_route(table).as_deref(), Some("eth0"));
        assert_eq!(default_route("Iface\n"), None);
        let v = VmxFile::parse(b"ethernet0.present = \"TRUE\"\nethernet0.connectionType = \"bridged\"\n");
        let on = |b| to_engine_on(&v, Path::new("/a.vmx"), "a", b);
        assert!(on(Some("br0")).toml.contains("network = \"bridge:br0\""));
        assert!(on(None).toml.contains("network = \"nat\"") && on(None).notes.iter().any(|n| n.message.contains("OXY_VMWARE_BRIDGE")));
    }

    #[test]
    fn ide_slaves_fold_and_custom_networks_are_private() {
        let (t, tr) = tr(concat!(
            "guestOS = \"winxppro\"\nide1:0.present = \"TRUE\"\nide1:0.fileName = \"x.iso\"\nide1:0.deviceType = \"cdrom-image\"\n",
            "ide0:1.present = \"TRUE\"\nide0:1.fileName = \"d.vmdk\"\n",
            "ethernet0.present = \"TRUE\"\nethernet0.connectionType = \"custom\"\nethernet0.vnet = \"vmnet2\"\nethernet0.addressType = \"static\"\nethernet0.address = \"00:50:56:01:02:03\"\n",
        ));
        assert_eq!(t["os"].as_str(), Some("windows-xp"));
        assert_eq!(t["disk"]["0"]["port"].as_integer(), Some(1));
        assert_eq!(t["disk"]["1"]["port"].as_integer(), Some(2));
        assert_eq!(t["net"]["0"]["network"].as_str(), Some("vmnet2"));
        assert_eq!(t["net"]["0"]["model"].as_str(), Some("pcnet-pci"));
        assert_eq!(t["net"]["0"]["mac"].as_str(), Some("00:50:56:01:02:03"));
        assert_eq!(tr.networks, [("vmnet2".to_string(), "private".to_string())]);
    }

    #[test]
    fn old_guest_ids_map_to_the_engine_kinds_for_old_systems() {
        for (guest, extra, kind) in [
            ("dos", "", "ms-dos"),
            ("win31", "", "ms-dos"),
            ("win98", "", "windows-9x"),
            ("winMe", "", "windows-9x"),
            ("winNT", "", "windows-xp"),
            ("os2", "", "old-pc"),
            ("netware5", "", "old-pc"),
            ("freebsd", "", "freebsd-old"),
            ("freebsd-64", "firmware = \"efi\"\n", "freebsd-14"),
            ("freebsd13-64", "", "freebsd-14"),
            ("other26xlinux", "", "linux"),
            ("other", "", "other"),
        ] {
            let (t, _) = tr(&format!("guestOS = \"{guest}\"\n{extra}"));
            assert_eq!(t["os"].as_str(), Some(kind), "{guest}");
        }
    }

    #[test]
    fn the_pointer_is_the_engines_unless_the_vmx_asks_for_a_tablet() {
        let (t, _) = tr("guestOS = \"windows9-64\"\nusb_xhci.present = \"TRUE\"\n");
        assert!(t.get("input").is_none_or(|i| i.get("pointer").is_none()));
        let (t, _) = tr("guestOS = \"windows9-64\"\nusb_xhci.present = \"TRUE\"\nmouse.vusb.enable = \"TRUE\"\n");
        assert_eq!(t["input"]["pointer"].as_str(), Some("usb-tablet"));
    }

    #[test]
    fn every_cpu_shape_the_vmx_gives_reaches_the_engine_and_secure_boot_is_kept() {
        let shape = |extra: &str| {
            let (t, tr) = tr(&format!("guestOS = \"debian12-64\"\n{extra}"));
            let c = &t["cpu"];
            let n = |k: &str| c.get(k).and_then(|v| v.as_integer());
            ((n("count"), n("sockets"), n("cores"), n("threads")), tr.notes.iter().map(|n| n.key.clone()).collect::<Vec<_>>())
        };
        assert_eq!(shape("numvcpus = \"6\"\ncpuid.coresPerSocket = \"3\"\n").0, (Some(6), Some(2), Some(3), Some(1)));
        assert_eq!(shape("numvcpus = \"5\"\ncpuid.coresPerSocket = \"5\"\n").0, (Some(5), Some(1), Some(5), Some(1)));
        assert_eq!(shape("numvcpus = \"12\"\ncpuid.coresPerSocket = \"6\"\n").0, (Some(12), Some(2), Some(6), Some(1)));
        assert_eq!(shape("numvcpus = \"3\"\n").0, (Some(3), Some(3), Some(1), Some(1)), "one socket per vCPU without the key");
        let (c, notes) = shape("numvcpus = \"4\"\ncpuid.coresPerSocket = \"3\"\n");
        assert_eq!(c, (Some(4), None, None, None));
        assert!(notes.contains(&"cpuid.coresPerSocket".to_string()));
        let (c, notes) = shape("numvcpus = \"204\"\ncpuid.coresPerSocket = \"68\"\n");
        assert_eq!(c, (Some(204), None, None, None), "3 x 68 gives the last CPU id 323");
        assert!(notes.contains(&"cpuid.coresPerSocket".to_string()));
        let (c, notes) = shape("numvcpus = \"300\"\ncpuid.coresPerSocket = \"300\"\n");
        assert_eq!(c.0, Some(255));
        assert!(notes.contains(&"numvcpus".to_string()));
        assert_eq!(highest_apic_id(2, 3), 6);
        assert_eq!(highest_apic_id(1, 255), 254);

        let (t, _) = tr("guestOS = \"windows11-64\"\nfirmware = \"efi\"\nuefi.secureBoot.enabled = \"TRUE\"\n");
        assert_eq!(t["boot"]["secure"].as_bool(), Some(true));
        let (t, _) = tr("guestOS = \"windows11-64\"\nuefi.secureBoot.enabled = \"TRUE\"\n");
        assert!(t.get("boot").and_then(|b| b.get("secure")).is_none(), "secure boot only with UEFI");
    }
}
