// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! A VirtualBox machine in the engine's terms, and back.
//!
//! `to_engine` writes a complete engine machine file from the `.vbox` model:
//! every setting the engine has a key for, plus the hardware identity a
//! guest installed under VirtualBox expects (DMI, ACPI ids, drive strings,
//! PCI placement, MAC addresses). `absorb` reads an engine machine back into
//! the model, so changes made with `oxy set` show up in `showvminfo`.

use std::collections::BTreeMap;

use serde_json::Value;
use toml::Value as T;
use vbox_model::*;

#[derive(Default, Debug)]
pub struct Translation {
    pub toml: String,
    /// What has no effect on the engine, one line each, for the user.
    pub dropped: Vec<String>,
    /// Engine disk index for each (controller, port, device).
    pub disks: Vec<(String, u32, u32)>,
    /// Engine NIC index to VirtualBox slot.
    pub nics: Vec<u32>,
    /// Networks the machine needs: (engine name, kind).
    pub networks: Vec<(String, &'static str)>,
}

struct Tree(toml::Table);

impl Tree {
    fn put(&mut self, key: &str, v: T) {
        let parts: Vec<&str> = key.split('.').collect();
        let mut t = &mut self.0;
        for p in &parts[..parts.len() - 1] {
            t = t
                .entry(p.to_string())
                .or_insert_with(|| T::Table(toml::Table::new()))
                .as_table_mut()
                .expect("key tree branch");
        }
        t.insert(parts[parts.len() - 1].to_string(), v);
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
    /// VirtualBox's ids of a PCI function: vendor, device, subsystem vendor, subsystem.
    fn ids(&mut self, node: &str, (v, d, sv, sd): (u16, u16, u16, u16)) {
        for (k, x) in [("vendor", v), ("device", d), ("subsystem_vendor", sv), ("subsystem", sd)] {
            self.s(&format!("{node}.pci.{k}"), format!("0x{x:04x}"));
        }
    }
}

/// VirtualBox's PCI ids of a storage controller.
fn controller_ids(k: StorageControllerType) -> Option<(u16, u16, u16, u16)> {
    use StorageControllerType as S;
    Some(match k {
        S::Piix3 => (0x8086, 0x7010, 0, 0),
        S::Piix4 => (0x8086, 0x7111, 0, 0),
        S::Ich6 => (0x8086, 0x269e, 0, 0),
        S::IntelAhci => (0x8086, 0x2829, 0, 0),
        S::LsiLogic => (0x1000, 0x0030, 0x1000, 0x8000),
        S::LsiLogicSas => (0x1000, 0x0054, 0x1000, 0x8000),
        S::BusLogic => (0x104b, 0x1040, 0x104b, 0x1040),
        S::NVMe => (0x80ee, 0x4e56, 0, 0),
        _ => return None,
    })
}

/// VirtualBox's PCI ids of a NIC; virtio keeps the engine's, whose subsystem must stay at 0x40 or above.
fn nic_ids(k: NetworkAdapterType) -> Option<(u16, u16, u16, u16)> {
    use NetworkAdapterType::*;
    Some(match k {
        Am79C970A | Am79C973 => (0x1022, 0x2000, 0, 0),
        I82540EM => (0x8086, 0x100e, 0x8086, 0x001e),
        I82543GC => (0x8086, 0x1004, 0x8086, 0x1004),
        I82545EM => (0x8086, 0x100f, 0x15ad, 0x0750),
        _ => return None,
    })
}

/// The engine's name for the devices a filter takes: `VID:PID`, `VID:PID/SERIAL` for one unit,
/// or a host port path. The error says what the engine cannot match.
pub fn usb_filter_host(f: &UsbDeviceFilter) -> Result<String, &'static str> {
    let id = |s: &str| {
        let t = s.trim().trim_start_matches("0x");
        (t.len() == 4 && t.chars().all(|c| c.is_ascii_hexdigit())).then(|| t.to_ascii_lowercase())
    };
    if !matches!(f.remote.trim().to_ascii_lowercase().as_str(), "" | "0" | "no" | "false") {
        return Err("devices of a remote screen are not passed on");
    }
    let port = f.port.trim();
    if !port.is_empty() {
        let digits = |x: &str| !x.is_empty() && x.len() < 4 && x.bytes().all(|b| b.is_ascii_digit());
        return match port.split_once('-') {
            Some((bus, path)) if digits(bus) && path.split('.').all(digits) => Ok(port.to_string()),
            _ => Err("a port is taken as a path only, such as 1-2.3 (`VBoxManage list usbhost` shows it as the address)"),
        };
    }
    let Some((v, p)) = id(&f.vendor_id).zip(id(&f.product_id)) else { return Err("it needs one exact vendor id and one exact product id, or a port path") };
    match f.serial_number.trim() {
        "" => Ok(format!("{v}:{p}")),
        s if s.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '*' | '?' | '|')) => Err("the serial number has to be exact and without spaces"),
        s => Ok(format!("{v}:{p}/{s}")),
    }
}

const MAX_USB_HOSTS: usize = 8;

/// Controllers of one bus kind the engine runs.
const MAX_CONTROLLERS: u32 = 4;

/// Largest video memory the engine's VGA takes, as VirtualBox's own limit.
const MAX_ENGINE_VRAM_MB: u32 = 256;

/// The engine guest kind closest to a VirtualBox OS type id. FreeBSD has one
/// type for every release: `recent` says the machine has hardware only a
/// current release drives.
pub fn engine_os(os_type: &str, recent: bool) -> &'static str {
    let o = os_type.to_ascii_lowercase();
    let o = o.strip_suffix("_arm64").or_else(|| o.strip_suffix("_64")).unwrap_or(&o);
    let num = |p: &str| o.strip_prefix(p).map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|d| d.parse::<u32>().ok());
    let starts = |ps: &[&str]| ps.iter().any(|p| o.starts_with(p));
    match o {
        "dos" => "dos",
        "windows31" => "ms-dos",
        "windows95" | "windows98" | "windowsme" => "windows-9x",
        "windowsxp" | "windows2003" | "windows2000" | "windowsnt4" | "windowsnt3x" | "windowsnt" => "windows-xp",
        "windows7" | "windowsvista" | "windows2008" | "windows8" | "windows81" | "windows2012" => "windows-7",
        "windows10" | "windows2016" | "windows2019" => "windows-10",
        "windows11" | "windows2022" | "windows2025" => "windows-11",
        "linux22" | "linux24" => "linux-2.4",
        "linux26" | "turbolinux" | "mandriva" | "xandros" | "gentoo" | "jrockitve" => "linux-2.6",
        "freebsd" if recent => "freebsd-14",
        "freebsd" => "freebsd-old",
        "openbsd" => "openbsd-7",
        "netware" | "l4" | "qnx" => "old-pc",
        "archlinux" => "arch",
        _ if o.starts_with("os2") => "old-pc",
        _ if o.starts_with("debian") => match num("debian") {
            Some(31) => "linux-2.4",
            Some(13..) => "debian-13",
            Some(12) => "debian-12",
            Some(9..=11) | None => "linux",
            Some(_) => "linux-2.6",
        },
        // Ubuntu231 is 23.10.
        _ if starts(&["ubuntu", "lubuntu", "xubuntu"]) => match num("ubuntu").map(|n| if n > 99 { n / 10 } else { n }) {
            Some(24..) => "ubuntu-24.04",
            Some(22..=23) => "ubuntu-22.04",
            Some(16..=21) | None => "linux",
            Some(_) => "linux-2.6",
        },
        _ if starts(&["redhat", "oracle"]) => match num("redhat").or(num("oracle")) {
            Some(9..) => "rocky-9",
            Some(7..=8) | None => "linux",
            Some(_) => "linux-2.6",
        },
        _ if o.starts_with("fedora") => "fedora-41",
        _ if o.starts_with("opensuse") => "opensuse",
        _ if starts(&["linux", "suse", "openmandriva", "mageia", "pclinuxos"]) => "linux",
        _ => "other",
    }
}

/// Hardware no release before FreeBSD 10 drives.
fn recent_hardware(m: &Machine) -> bool {
    let hw = &m.hardware;
    hw.firmware.kind.is_efi()
        || hw.usb.controllers.iter().any(|c| c.kind == UsbControllerType::Xhci)
        || hw.storage_controllers.iter().any(|c| matches!(c.kind, StorageControllerType::NVMe | StorageControllerType::VirtioScsi))
        || hw.network_adapters.iter().any(|n| n.enabled && n.kind == NetworkAdapterType::Virtio)
}

pub fn mac_colons(vbox: &str) -> Option<String> {
    let h: String = vbox.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if h.len() != 12 {
        return None;
    }
    let b: Vec<String> = (0..6).map(|i| h[i * 2..i * 2 + 2].to_ascii_lowercase()).collect();
    Some(b.join(":"))
}

pub fn mac_plain(engine: &str) -> String {
    engine.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase()
}

/// An engine name for a VirtualBox name: lower case, `[a-z0-9-]`, short
/// enough for the engine's 63 characters with a uniqueness suffix.
pub fn engine_name(vbox: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let mut s = String::new();
    for c in vbox.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let mut s = s.trim_matches('-').to_string();
    if s.is_empty() || !s.as_bytes()[0].is_ascii_alphanumeric() {
        s = format!("vm-{s}");
    }
    s.truncate(59);
    let s = s.trim_end_matches('-').to_string();
    if !taken(&s) {
        return s;
    }
    for n in 2.. {
        let c = format!("{s}-{n}");
        if !taken(&c) {
            return c;
        }
    }
    unreachable!()
}

/// A network name the engine accepts.
pub fn net_name(prefix: &str, vbox: &str) -> String {
    engine_name(&format!("{prefix}-{vbox}"), &|_| false)
}

/// Drive serial as VirtualBox derives it from the medium UUID.
pub fn drive_serial(uuid: &Uuid) -> String {
    let b = uuid.as_bytes();
    let w0 = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let w3 = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    format!("VB{w0:08x}-{w3:08x}")
}

fn nic_model(t: NetworkAdapterType) -> Option<&'static str> {
    use NetworkAdapterType::*;
    Some(match t {
        Am79C970A => "pcnet-pci",
        Am79C973 => "pcnet-fast",
        I82540EM => "e1000-82540em",
        I82543GC => "e1000-82543gc",
        I82545EM => "e1000-82545em",
        Virtio => "virtio-net",
        _ => return None,
    })
}

/// VirtualBox's slot for NIC `n` on the PIIX3 and ICH9 boards.
fn nic_slot(n: u32) -> Option<&'static str> {
    ["00:03.0", "00:08.0", "00:09.0", "00:0a.0", "00:10.0", "00:11.0", "00:12.0", "00:13.0"].get(n as usize).copied()
}

/// Resolves medium locations; given by the caller so this stays pure.
pub trait Media {
    fn location(&self, uuid: &Uuid) -> Option<String>;
}

pub fn to_engine(m: &Machine, name: &str, media: &dyn Media) -> Translation {
    let mut tr = Translation::default();
    let mut t = Tree(toml::Table::new());
    let hw = &m.hardware;
    let os = engine_os(&m.os_type, recent_hardware(m));
    t.s("name", name);
    t.s("uuid", m.uuid.to_string());
    t.s("os", os);
    if !m.description.is_empty() {
        t.s("description", m.description.clone());
    }
    t.b("autostart", m.autostart.enabled);

    // CPU and memory.
    let max = hw.cpu.count.max(1);
    let online = if hw.cpu.hotplug && !hw.cpu.attached.is_empty() { hw.cpu.attached.len() as u32 } else { max };
    t.i("cpu.count", online.clamp(1, max) as i64);
    t.i("cpu.max", max as i64);
    // Which CPUs are plugged in, where it is not the first ones. CPU 0 always is.
    if online < max && (0..online).any(|n| !hw.cpu.attached.contains(&n)) {
        for n in 1..max {
            t.b(&format!("cpu.{n}.online"), hw.cpu.attached.contains(&n));
        }
    }
    t.i("cpu.cap", hw.cpu.execution_cap.clamp(1, 100) as i64);
    t.b("cpu.x2apic", hw.cpu.x86.x2apic);
    let windows = m.os_type.to_ascii_lowercase().starts_with("windows");
    let hv = match hw.paravirt.provider {
        ParavirtProvider::Kvm => "kvm",
        ParavirtProvider::HyperV => "hyperv",
        ParavirtProvider::Default if windows => "hyperv",
        ParavirtProvider::Default if matches!(os, "dos" | "ms-dos" | "windows-9x" | "old-pc" | "freebsd-old" | "other") => "none",
        ParavirtProvider::Default => "kvm",
        _ => "none",
    };
    t.s("cpu.hypervisor", hv);
    t.s("memory", format!("{}M", hw.memory.size_mb.max(1)));
    if hw.memory.page_fusion {
        tr.dropped.push("--pagefusion: the engine has no page merging setting".into());
    }

    // Firmware and boot.
    let efi = hw.firmware.kind.is_efi();
    t.s("firmware", if efi { "uefi" } else { "bios" });
    let mut order: Vec<T> = Vec::new();
    for d in &hw.boot_order {
        let tok = match d {
            BootDevice::HardDisk => "disk",
            BootDevice::Dvd => "cdrom",
            BootDevice::Floppy => "floppy",
            BootDevice::Network => "network",
            BootDevice::None => continue,
        };
        if !order.iter().any(|x| x.as_str() == Some(tok)) {
            order.push(T::String(tok.into()));
        }
    }
    if order.is_empty() {
        order.push(T::String("disk".into()));
    }
    t.put("boot.order", T::Array(order));
    t.b("boot.menu", hw.firmware.boot_menu != BootMenuMode::Disabled);
    if efi {
        t.b("boot.secure", hw.firmware.secure_boot);
    }

    // Platform.
    let ich9 = hw.platform.chipset == ChipsetType::Ich9;
    t.s("platform.kind", if ich9 { "pc-ich9" } else { "pc-piix3" });
    t.b("platform.acpi", hw.firmware.acpi);
    t.b("platform.ioapic", hw.firmware.ioapic);
    t.b("platform.hpet", hw.platform.hpet);
    t.i("platform.hotplug_ports", 0);
    // Their ids, which the firmware knows the board by, are VirtualBox's already.
    let functions: &[&str] = if ich9 { &["platform.host_bridge", "platform.isa_bridge"] } else { &["platform.host_bridge", "platform.isa_bridge", "platform.pm"] };
    for f in functions {
        t.s(&format!("{f}.pci.subsystem_vendor"), "0x0000");
        t.s(&format!("{f}.pci.subsystem"), "0x0000");
    }
    if hw.platform.iommu != IommuType::None {
        tr.dropped.push("--iommu: the engine has no IOMMU".into());
    }

    // Storage.
    let mut disk = 0usize;
    // Buses where the engine has one controller: later controllers' drives follow the first's.
    let mut seen: BTreeMap<String, (String, u32)> = BTreeMap::new();
    // Buses with several controllers: (count, first controller's name and model).
    let mut multi: BTreeMap<&'static str, (u32, String, Option<&'static str>)> = BTreeMap::new();
    for c in &hw.storage_controllers {
        use StorageControllerType as S;
        let (bus, model): (&'static str, Option<(&str, &str)>) = match c.kind {
            S::Piix3 => ("ide", Some(("storage.ide.model", "piix3"))),
            S::Piix4 => ("ide", Some(("storage.ide.model", "piix4"))),
            S::Ich6 => ("ide", Some(("storage.ide.model", "ich6"))),
            S::IntelAhci => ("sata", None),
            S::LsiLogic => ("scsi", Some(("storage.scsi.model", "lsi-spi"))),
            S::LsiLogicSas => ("scsi", Some(("storage.scsi.model", "lsi-sas"))),
            S::BusLogic => ("scsi", Some(("storage.scsi.model", "buslogic"))),
            S::VirtioScsi => ("scsi", Some(("storage.scsi.model", "virtio-scsi"))),
            S::NVMe => ("nvme", None),
            S::I82078 => ("floppy", None),
            S::Usb => ("usb", None),
        };
        let several = matches!(bus, "sata" | "scsi" | "nvme");
        let mut ctl = 0u32;
        let offset = if several {
            let model_v = model.map(|m| m.1);
            match multi.get_mut(bus) {
                Some((n, first, first_model)) if *n < MAX_CONTROLLERS => {
                    ctl = *n;
                    *n += 1;
                    if model_v != *first_model {
                        tr.dropped.push(format!("controller \"{}\": the engine gives every {bus} controller the model of \"{first}\"", c.name));
                    }
                }
                Some((_, first, _)) => {
                    ctl = MAX_CONTROLLERS - 1;
                    tr.dropped.push(format!(
                        "controller \"{}\": the engine has {MAX_CONTROLLERS} {bus} controllers at most; its drives go on the last one after those of \"{first}\"",
                        c.name
                    ));
                }
                None => {
                    multi.insert(bus, (1, c.name.clone(), model_v));
                }
            }
            seen.get(&format!("{bus}.{ctl}")).map(|x| x.1).unwrap_or(0)
        } else {
            match seen.get(bus) {
                Some((other, used)) => {
                    tr.dropped.push(format!(
                        "controller \"{}\": the engine has one {bus} controller; its drives follow those of \"{other}\"",
                        c.name
                    ));
                    *used
                }
                None => 0,
            }
        };
        if let Some((k, v)) = model
            && offset == 0
            && ctl == 0
        {
            t.s(k, v);
        }
        let slot = match c.kind {
            S::Piix3 | S::Piix4 | S::Ich6 if !ich9 => Some("00:01.1"),
            S::IntelAhci => Some("00:0d.0"),
            S::LsiLogic => Some("00:14.0"),
            S::BusLogic => Some("00:15.0"),
            S::LsiLogicSas => Some("00:16.0"),
            S::NVMe => Some("00:0e.0"),
            _ => None,
        };
        if offset == 0 && ctl == 0 {
            if let Some(s) = slot {
                let node = match bus {
                    "ide" => Some("storage.ide.pci.slot"),
                    "sata" => Some("storage.sata.pci.slot"),
                    "scsi" => Some("storage.scsi.pci.slot"),
                    "nvme" => Some("storage.nvme.pci.slot"),
                    _ => None,
                };
                if let Some(n) = node {
                    t.s(n, s);
                }
            }
            if let (Some(ids), Some(node)) = (controller_ids(c.kind), ["ide", "sata", "scsi", "nvme"].contains(&bus).then(|| format!("storage.{bus}"))) {
                t.ids(&node, ids);
            }
            if bus == "sata" {
                t.i("storage.sata.ports", c.port_count.clamp(1, 30) as i64);
            }
        }
        let mut used = offset;
        for a in &c.attachments {
            let kind = match a.kind {
                DeviceType::HardDisk => "disk",
                DeviceType::Dvd => "cdrom",
                DeviceType::Floppy => "floppy",
            };
            let file = a.medium.as_ref().and_then(|u| media.location(u));
            if kind == "disk" && file.is_none() {
                tr.dropped.push(format!("{} port {} device {}: hard disk without a medium", c.name, a.port, a.device));
                continue;
            }
            if !a.host_drive.is_empty() {
                tr.dropped.push(format!("{} port {}: host drive passthrough is not available", c.name, a.port));
            }
            let port = if bus == "ide" { a.port * 2 + a.device } else { a.port } + offset;
            used = used.max(port + 1);
            let k = format!("disk.{disk}");
            t.s(&format!("{k}.kind"), kind);
            t.s(&format!("{k}.bus"), bus);
            if bus != "virtio" {
                t.i(&format!("{k}.port"), port as i64);
            }
            if ctl > 0 {
                t.i(&format!("{k}.controller"), ctl as i64);
            }
            if let Some(f) = file {
                t.s(&format!("{k}.file"), f);
            }
            if kind == "disk" {
                t.b(&format!("{k}.ssd"), a.non_rotational);
                t.s(&format!("{k}.discard"), if a.discard { "on" } else { "off" });
            }
            t.s(&format!("{k}.cache"), if c.use_host_io_cache { "host" } else { "direct" });
            if !a.bandwidth_group.is_empty() {
                match hw.io.bandwidth_groups.iter().find(|g| g.name == a.bandwidth_group && g.kind == BandwidthGroupType::Disk) {
                    Some(g) if g.max_bytes_per_sec >= 4096 && g.max_bytes_per_sec < 1 << 40 => t.s(&format!("{k}.bps"), format!("{}B", g.max_bytes_per_sec)),
                    Some(_) => {}
                    None => tr.dropped.push(format!("{} port {}: no disk bandwidth group \"{}\"", c.name, a.port, a.bandwidth_group)),
                }
            }
            if matches!(bus, "ide" | "sata" | "scsi" | "usb") {
                let model = if kind == "cdrom" { "VBOX CD-ROM" } else { "VBOX HARDDISK" };
                t.s(&format!("{k}.ident.model"), model);
                t.s(&format!("{k}.ident.firmware"), "1.0");
                if let Some(u) = a.medium {
                    t.s(&format!("{k}.ident.serial"), drive_serial(&u));
                }
                if matches!(bus, "scsi" | "usb") {
                    t.s(&format!("{k}.ident.vendor"), "VBOX");
                }
            }
            tr.disks.push((c.name.clone(), a.port, a.device));
            disk += 1;
        }
        let key = if several { format!("{bus}.{ctl}") } else { bus.to_string() };
        seen.entry(key).or_insert((c.name.clone(), used)).1 = used;
    }

    // Network adapters, in slot order.
    let mut fwd = 0usize;
    for (nic, a) in hw.network_adapters.iter().filter(|a| a.enabled).enumerate() {
        let k = format!("net.{nic}");
        let network = match a.attachment {
            NetworkAttachmentType::Nat => "nat".to_string(),
            NetworkAttachmentType::Null => "none".to_string(),
            NetworkAttachmentType::Bridged if !a.bridged_interface.is_empty() => format!("bridge:{}", a.bridged_interface),
            NetworkAttachmentType::HostOnly if !a.host_only_interface.is_empty() => {
                let n = net_name("hostonly", &a.host_only_interface);
                tr.networks.push((n.clone(), "host"));
                n
            }
            NetworkAttachmentType::HostOnlyNetwork if !a.host_only_network.is_empty() => {
                let n = net_name("hostonly", &a.host_only_network);
                tr.networks.push((n.clone(), "host"));
                n
            }
            NetworkAttachmentType::Internal => {
                let n = net_name("intnet", if a.internal_network.is_empty() { "intnet" } else { &a.internal_network });
                tr.networks.push((n.clone(), "private"));
                n
            }
            NetworkAttachmentType::NatNetwork if !a.nat_network.is_empty() => {
                let n = net_name("natnet", &a.nat_network);
                tr.networks.push((n.clone(), "private"));
                n
            }
            other => {
                tr.dropped.push(format!("NIC {}: attachment {} is not available, left unplugged", a.slot + 1, other.as_str()));
                "none".to_string()
            }
        };
        t.s(&format!("{k}.network"), network);
        match nic_model(a.kind) {
            Some(mdl) => t.s(&format!("{k}.model"), mdl),
            None => {
                tr.dropped.push(format!("NIC {}: adapter type {} has no engine model, using 82540EM", a.slot + 1, a.kind.as_str()));
                t.s(&format!("{k}.model"), "e1000-82540em");
            }
        }
        if let Some(mac) = mac_colons(&a.mac_address) {
            t.s(&format!("{k}.mac"), mac);
        }
        t.b(&format!("{k}.link"), a.cable_connected);
        if let Some(s) = nic_slot(a.slot) {
            t.s(&format!("{k}.pci.slot"), s);
        }
        if let Some(ids) = nic_model(a.kind).and(nic_ids(a.kind)) {
            t.ids(&k, ids);
        }
        if a.attachment == NetworkAttachmentType::Nat {
            for r in &a.nat.port_forwards {
                let f = format!("forward.{fwd}");
                t.i(&format!("{f}.host"), r.host_port as i64);
                t.i(&format!("{f}.guest"), r.guest_port as i64);
                t.s(&format!("{f}.proto"), if r.protocol == NatProtocol::Udp { "udp" } else { "tcp" });
                t.s(&format!("{f}.address"), if r.host_ip.is_empty() { "0.0.0.0".to_string() } else { r.host_ip.clone() });
                t.i(&format!("{f}.net"), nic as i64);
                fwd += 1;
            }
        }
        tr.nics.push(a.slot);
    }

    // Shared folders.
    for (i, f) in hw.shared_folders.iter().enumerate() {
        let k = format!("share.{i}");
        t.s(&format!("{k}.host"), f.host_path.clone());
        let guest = if f.auto_mount_point.is_empty() { format!("/media/sf_{}", f.name) } else { f.auto_mount_point.clone() };
        t.s(&format!("{k}.guest"), guest);
        t.b(&format!("{k}.readonly"), !f.writable);
        let tag: String = f.name.chars().filter(|c| c.is_ascii_graphic()).take(36).collect();
        if !tag.is_empty() {
            t.s(&format!("{k}.tag"), tag);
        }
    }

    // Display and screen. A current Linux drives the engine's virtio card, the only one with 3D
    // and several monitors; it is given when the machine asks for either.
    let svga = matches!(hw.display.controller, GraphicsControllerType::VmSvga | GraphicsControllerType::VBoxSvga);
    let linux = ["linux", "debian-", "ubuntu-", "rocky-", "fedora-", "opensuse", "arch"].iter().any(|p| os.starts_with(p)) && !os.starts_with("linux-2");
    let dm = match hw.display.controller {
        GraphicsControllerType::None => "none",
        _ if svga && linux && (hw.display.accelerate_3d || hw.display.monitors > 1) => "virtio-gpu",
        _ => "vga",
    };
    t.s("display.model", dm);
    if dm == "vga" {
        t.s("display.memory", format!("{}M", hw.display.vram_mb.clamp(1, MAX_ENGINE_VRAM_MB)));
        t.s("display.pci.slot", "00:02.0");
        let (sv, sd) = if svga { (0x15ad, 0x0405) } else { (0, 0) };
        t.s("display.pci.subsystem_vendor", format!("0x{sv:04x}"));
        t.s("display.pci.subsystem", format!("0x{sd:04x}"));
        if svga {
            tr.dropped.push(format!("graphics {}: shown as a standard VGA adapter", hw.display.controller.as_str()));
        }
    } else if dm == "virtio-gpu" {
        t.s("display.pci.slot", "00:02.0");
        t.i("display.monitors", hw.display.monitors.clamp(1, 16) as i64);
        t.b("display.acceleration", hw.display.accelerate_3d);
        tr.dropped.push(format!("graphics {}: shown as a virtio GPU, which the drivers of Linux know", hw.display.controller.as_str()));
        if hw.display.accelerate_3d {
            tr.dropped.push("--accelerate3d: a machine that draws with this computer's graphics card cannot be saved or snapshotted while it runs".into());
        }
    }
    if dm == "vga" {
        for (asked, what) in [(hw.display.accelerate_3d, "--accelerate3d"), (hw.display.monitors > 1, "--monitorcount")] {
            if asked {
                tr.dropped.push(format!("{what}: no effect on this guest's VGA adapter; the engine has it for current Linux guests with the graphics controller VMSVGA"));
            }
        }
    }
    if dm != "none" && hw.vrde.enabled {
        let port = hw.vrde.properties.get("TCP/Ports").and_then(|p| p.split([',', '-']).next()).and_then(|p| p.trim().parse::<u16>().ok());
        let addr = hw.vrde.properties.get("TCP/Address").filter(|a| !a.is_empty()).cloned().unwrap_or_else(|| "127.0.0.1".into());
        if let Some(p) = port {
            t.s("screen.listen", format!("{addr}:{p}"));
        }
        if let Some(pw) = hw.vrde.properties.get("VNCPassword").filter(|p| !p.is_empty()) {
            t.s("screen.password", pw.clone());
        }
    }

    // USB, input, audio.
    let usb = if hw.usb.controllers.iter().any(|c| c.kind == UsbControllerType::Xhci) {
        "xhci"
    } else if hw.usb.controllers.iter().any(|c| c.kind == UsbControllerType::Ehci) {
        "ehci"
    } else if hw.usb.controllers.iter().any(|c| c.kind == UsbControllerType::Ohci) {
        "ohci"
    } else {
        "none"
    };
    t.s("usb.controller", usb);
    let filters: Vec<_> = hw.usb.device_filters.iter().filter(|f| f.active).map(|f| (f, usb_filter_host(f))).collect();
    for (f, why) in filters.iter().filter_map(|(f, h)| Some((f, h.as_ref().err()?))) {
        tr.dropped.push(format!("USB filter \"{}\" takes no device: {why}", f.name));
    }
    if usb != "none" {
        let mut ids: Vec<&String> = Vec::new();
        for h in filters.iter().filter_map(|(_, h)| h.as_ref().ok()) {
            if !ids.contains(&h) {
                ids.push(h);
            }
        }
        for (n, id) in ids.into_iter().enumerate() {
            if n == MAX_USB_HOSTS {
                tr.dropped.push(format!("USB filters: the engine passes {MAX_USB_HOSTS} host devices at most"));
                break;
            }
            t.s(&format!("usb.{n}.host"), id.clone());
            t.b(&format!("usb.{n}.optional"), true);
        }
        let (slot, ids) = match usb {
            "ohci" => ("00:06.0", (0x106b, 0x003f, 0, 0)),
            "ehci" => ("00:0b.0", (0x8086, 0x265c, 0, 0)),
            _ => ("00:0c.0", (0x8086, 0x1e31, 0, 0)),
        };
        t.s("usb.pci.slot", slot);
        t.ids("usb", ids);
    }
    let kb = match hw.hid.keyboard {
        KeyboardHidType::None => "none",
        KeyboardHidType::UsbKeyboard if usb != "none" => "usb",
        _ => "ps2",
    };
    t.s("input.keyboard", kb);
    let ptr = match hw.hid.pointing {
        PointingHidType::None => "none",
        PointingHidType::UsbMouse if usb != "none" => "usb-mouse",
        PointingHidType::UsbTablet | PointingHidType::UsbMultiTouch | PointingHidType::UsbMultiTouchScreenPlusPad if usb != "none" => "usb-tablet",
        _ => "ps2",
    };
    t.s("input.pointer", if dm == "none" && ptr != "none" { "ps2" } else { ptr });
    let audio = if hw.audio.enabled {
        match hw.audio.controller {
            AudioControllerType::Ac97 => "ac97",
            AudioControllerType::Hda => "hda",
            AudioControllerType::Sb16 => "sb16",
            _ => {
                tr.dropped.push("audio: virtio sound is not available".into());
                "none"
            }
        }
    } else {
        "none"
    };
    t.s("audio.model", audio);
    match audio {
        "hda" => {
            t.s("audio.pci.slot", "00:05.0");
            t.ids("audio", (0x8086, 0x2668, 0x8384, 0x7680));
        }
        "ac97" => {
            t.s("audio.pci.slot", "00:05.0");
            t.ids("audio", (0x8086, 0x2415, 0x8086, 0));
        }
        _ => {}
    }
    if audio != "none" {
        let host = hw.audio.driver != AudioDriverType::Null;
        t.b("audio.output", host && hw.audio.enabled_out);
        t.b("audio.input", host && hw.audio.enabled_in);
        t.b("audio.mute", !hw.audio.enabled_out);
    }

    // TPM and host PCI functions.
    let hidden = |k: &str| m.extra_data.get(&format!("{}{k}", crate::modifyvm::HIDDEN_PREFIX)).map(String::as_str);
    match hidden("TPM/Type") {
        Some("v2_0") => t.s("tpm.model", "tis"),
        Some("Swtpm") => {
            t.s("tpm.model", "tis");
            tr.dropped.push("TPM: the engine starts its own swtpm; the configured location is not used".into());
        }
        Some(other) => tr.dropped.push(format!("TPM {other}: the engine offers a TPM 2.0 only")),
        None => {}
    }
    let mut pci = 0;
    for (k, v) in &m.extra_data {
        let Some(host) = k.strip_prefix(crate::modifyvm::HIDDEN_PREFIX).and_then(|k| k.strip_prefix("PCI/")) else { continue };
        let Ok(a) = u32::from_str_radix(host, 16) else { continue };
        t.s(&format!("pci.{pci}.host"), format!("{:04x}:{:02x}:{:02x}.{}", a >> 16, (a >> 8) & 0xff, (a >> 3) & 0x1f, a & 7));
        pci += 1;
        if !v.is_empty() {
            tr.dropped.push(format!("host PCI {host}: the engine places the function itself"));
        }
    }

    // Serial ports.
    for p in hw.serial_ports.iter().filter(|p| p.slot < 4) {
        let k = format!("serial.{}", p.slot);
        if !p.enabled {
            t.s(&format!("{k}.mode"), "none");
            continue;
        }
        let (mode, path) = match p.mode {
            PortMode::RawFile if !p.path.is_empty() => ("file", Some(p.path.clone())),
            PortMode::HostPipe if !p.path.is_empty() => ("socket", Some(p.path.clone())),
            PortMode::Disconnected => ("log", None),
            other => {
                tr.dropped.push(format!("UART {}: mode {} is not available, output goes to the log", p.slot + 1, other.as_str()));
                ("log", None)
            }
        };
        t.s(&format!("{k}.mode"), mode);
        if let Some(pa) = path {
            t.s(&format!("{k}.path"), pa);
        }
        t.s(&format!("{k}.io_base"), format!("0x{:x}", p.io_address));
        t.i(&format!("{k}.irq"), p.irq as i64);
    }
    for p in hw.parallel_ports.iter().filter(|p| p.slot < 2) {
        let k = format!("parallel.{}", p.slot);
        if !p.enabled {
            t.s(&format!("{k}.mode"), "none");
            continue;
        }
        if p.path.is_empty() {
            t.s(&format!("{k}.mode"), "log");
        } else {
            t.s(&format!("{k}.mode"), "file");
            t.s(&format!("{k}.path"), p.path.clone());
        }
        t.s(&format!("{k}.io_base"), format!("0x{:x}", p.io_base));
        t.i(&format!("{k}.irq"), p.irq as i64);
    }
    t.i("clock.offset_ms", hw.firmware.time_offset_ms);
    t.s("clock.rtc", if hw.platform.rtc_use_utc { "utc" } else { "local" });

    // Balloon and agent port follow the engine's guest kind unless the machine asks for one.
    if hw.memory_balloon_mb > 0 && hw.memory_balloon_mb < hw.memory.size_mb {
        t.b("balloon.enabled", true);
        t.s("balloon.target", format!("{}M", hw.memory_balloon_mb));
    }
    t.b("rng.enabled", false);
    let clip = match hw.clipboard_mode {
        TransferMode::Disabled => None,
        TransferMode::HostToGuest => Some("to-guest"),
        TransferMode::GuestToHost => Some("to-host"),
        TransferMode::Bidirectional => Some("both"),
    };
    // Dormant on a kind without the agent port.
    if let Some(clip) = clip {
        t.s("agent.clipboard", clip);
    }

    // Identity a VirtualBox guest was installed on.
    let ed = |k: &str| m.extra_data.get(&format!("VBoxInternal/Devices/{}/0/Config/{k}", if efi { "efi" } else { "pcbios" })).cloned();
    let d = |k: &str, def: &str| ed(k).unwrap_or_else(|| def.to_string());
    t.s("identity.dmi.bios.vendor", d("DmiBIOSVendor", "innotek GmbH"));
    t.s("identity.dmi.bios.version", d("DmiBIOSVersion", "VirtualBox"));
    t.s("identity.dmi.bios.date", d("DmiBIOSReleaseDate", "12/01/2006"));
    t.s("identity.dmi.system.manufacturer", d("DmiSystemVendor", "innotek GmbH"));
    t.s("identity.dmi.system.product", d("DmiSystemProduct", "VirtualBox"));
    t.s("identity.dmi.system.version", d("DmiSystemVersion", "1.2"));
    t.s("identity.dmi.system.serial", d("DmiSystemSerial", "0"));
    t.s("identity.dmi.system.family", d("DmiSystemFamily", "Virtual Machine"));
    t.s("identity.dmi.system.sku", d("DmiSystemSKU", ""));
    let sys_uuid = hw.hardware_uuid.unwrap_or(m.uuid);
    t.s("identity.dmi.system.uuid", d("DmiSystemUuid", &sys_uuid.to_string()));
    t.s("identity.dmi.board.manufacturer", d("DmiBoardVendor", "Oracle Corporation"));
    t.s("identity.dmi.board.product", d("DmiBoardProduct", "VirtualBox"));
    t.s("identity.dmi.board.version", d("DmiBoardVersion", "1.2"));
    t.s("identity.dmi.board.serial", d("DmiBoardSerial", "0"));
    t.s("identity.dmi.chassis.manufacturer", d("DmiChassisVendor", "Oracle Corporation"));
    t.i("identity.dmi.chassis.type", ed("DmiChassisType").and_then(|v| v.parse().ok()).unwrap_or(1));
    t.s("identity.dmi.oem.0", d("DmiOEMVBoxVer", &format!("vboxVer_{}", crate::VBOX_VERSION)));
    t.s("identity.dmi.oem.1", d("DmiOEMVBoxRev", &format!("vboxRev_{}", crate::VBOX_REVISION)));
    t.s("identity.acpi.oem_id", "VBOX");
    t.s("identity.acpi.oem_table_id", "VBOX");
    t.b("identity.acpi.oem_table_id_signature", true);
    t.s("identity.acpi.creator_id", "ASL ");
    t.i("identity.acpi.creator_revision", 0x61);
    t.i("identity.acpi.oem_revision", 1);

    // Settings with no engine key at all.
    if hw.vrde.enabled && dm == "none" {
        tr.dropped.push("VRDE: the machine has no display to serve".into());
    }

    tr.toml = toml::to_string(&T::Table(t.0)).unwrap_or_default();
    tr
}

/// The VirtualBox state for an engine lifecycle state.
pub fn vbox_state(engine: &str) -> MachineState {
    match engine {
        "running" | "starting" | "stopping" => MachineState::Running,
        "paused" | "saving" => MachineState::Paused,
        "saved" => MachineState::Saved,
        "failed" => MachineState::Aborted,
        _ => MachineState::PoweredOff,
    }
}

fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for p in path.split('.') {
        cur = cur.get(p)?;
    }
    Some(cur)
}

fn size_mb(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n.as_u64().map(|b| (b >> 20) as u32),
        Value::String(s) => {
            let s = s.trim();
            let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
            let n: u64 = num.parse().ok()?;
            let mul: u64 = match unit.trim_end_matches("iB").trim_end_matches('B') {
                "" => 1,
                "K" => 1 << 10,
                "M" => 1 << 20,
                "G" => 1 << 30,
                "T" => 1 << 40,
                _ => return None,
            };
            Some(((n * mul) >> 20) as u32)
        }
        _ => None,
    }
}

/// Takes the engine's view of the hardware into the model: what `oxy set`
/// may have changed behind this tool's back. `spec` is `oxy show --full`'s
/// `spec` object; `nics` maps engine NIC indices to VirtualBox slots.
pub fn absorb(spec: &Value, m: &mut Machine, nics: &[u32]) {
    let hw = &mut m.hardware;
    if let Some(mb) = get(spec, "memory").and_then(size_mb) {
        hw.memory.size_mb = mb;
    }
    if let Some(n) = get(spec, "cpu.max").and_then(Value::as_u64) {
        hw.cpu.count = n as u32;
    }
    if let (Some(c), Some(mx)) = (get(spec, "cpu.count").and_then(Value::as_u64), get(spec, "cpu.max").and_then(Value::as_u64))
        && c < mx
    {
        hw.cpu.hotplug = true;
        hw.cpu.attached = (0..mx as u32).filter(|n| get(spec, &format!("cpu.{n}.online")).and_then(Value::as_bool).unwrap_or(u64::from(*n) < c)).collect();
    }
    if let Some(c) = get(spec, "cpu.cap").and_then(Value::as_u64) {
        hw.cpu.execution_cap = c as u32;
    }
    if let Some(d) = get(spec, "description").and_then(Value::as_str) {
        m.description = d.to_string();
    }
    match get(spec, "firmware").and_then(Value::as_str) {
        Some("uefi") if !hw.firmware.kind.is_efi() => hw.firmware.kind = FirmwareType::Efi,
        Some("bios") => hw.firmware.kind = FirmwareType::Bios,
        _ => {}
    }
    match get(spec, "platform.kind").and_then(Value::as_str) {
        Some("pc-ich9") => hw.platform.chipset = ChipsetType::Ich9,
        Some("pc-piix3") => hw.platform.chipset = ChipsetType::Piix3,
        _ => {}
    }
    if let Some(v) = get(spec, "platform.acpi").and_then(Value::as_bool) {
        hw.firmware.acpi = v;
    }
    if let Some(v) = get(spec, "platform.ioapic").and_then(Value::as_bool) {
        hw.firmware.ioapic = v;
    }
    if let Some(v) = get(spec, "clock.offset_ms").and_then(Value::as_i64) {
        hw.firmware.time_offset_ms = v;
    }
    match get(spec, "clock.rtc").and_then(Value::as_str) {
        Some("utc") => hw.platform.rtc_use_utc = true,
        Some("local") => hw.platform.rtc_use_utc = false,
        _ => {}
    }
    if let Some(nets) = get(spec, "net").and_then(Value::as_object) {
        for (idx, n) in nets {
            let Ok(i) = idx.parse::<usize>() else { continue };
            let Some(&slot) = nics.get(i) else { continue };
            let Some(a) = hw.network_adapters.iter_mut().find(|a| a.slot == slot) else { continue };
            if let Some(mac) = n.get("mac").and_then(Value::as_str) {
                a.mac_address = mac_plain(mac);
            }
            if let Some(l) = n.get("link").and_then(Value::as_bool) {
                a.cable_connected = l;
            }
            let model = n.get("model").and_then(Value::as_str);
            let k = match model {
                Some("pcnet-pci") => Some(NetworkAdapterType::Am79C970A),
                Some("pcnet-fast") => Some(NetworkAdapterType::Am79C973),
                Some("e1000-82540em") => Some(NetworkAdapterType::I82540EM),
                Some("e1000-82543gc") => Some(NetworkAdapterType::I82543GC),
                Some("e1000-82545em") => Some(NetworkAdapterType::I82545EM),
                Some("virtio-net") => Some(NetworkAdapterType::Virtio),
                _ => None,
            };
            if let Some(k) = k
                && nic_model(a.kind) != model
            {
                a.kind = k;
            }
        }
    }
    match get(spec, "display.model").and_then(Value::as_str) {
        Some("none") => hw.display.controller = GraphicsControllerType::None,
        Some("vga") if hw.display.controller == GraphicsControllerType::None => {
            hw.display.controller = GraphicsControllerType::VBoxVga
        }
        _ => {}
    }
    if let Some(mb) = get(spec, "display.memory").and_then(size_mb)
        && mb != hw.display.vram_mb.clamp(1, MAX_ENGINE_VRAM_MB)
    {
        hw.display.vram_mb = mb;
    }
    if let Some(a) = get(spec, "audio.model").and_then(Value::as_str) {
        match a {
            "none" => hw.audio.enabled = false,
            "ac97" => {
                hw.audio.enabled = true;
                hw.audio.controller = AudioControllerType::Ac97
            }
            "hda" => {
                hw.audio.enabled = true;
                hw.audio.controller = AudioControllerType::Hda
            }
            "sb16" => {
                hw.audio.enabled = true;
                hw.audio.controller = AudioControllerType::Sb16
            }
            _ => {}
        }
    }
    if let Some(mute) = get(spec, "audio.mute").and_then(Value::as_bool)
        && hw.audio.enabled
    {
        hw.audio.enabled_out = !mute;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoMedia;
    impl Media for NoMedia {
        fn location(&self, _: &Uuid) -> Option<String> {
            Some("/disks/a.vdi".into())
        }
    }

    fn table(tr: &Translation) -> toml::Table {
        tr.toml.parse().unwrap()
    }

    #[test]
    fn names_follow_the_engine_rules() {
        assert_eq!(engine_name("FreeDOS VM", &|_| false), "freedos-vm");
        assert_eq!(engine_name("__x__", &|n| n == "x"), "x-2");
        assert_eq!(engine_name("---", &|_| false), "vm");
        assert_eq!(engine_name(&"a".repeat(100), &|_| false).len(), 59);
    }

    #[test]
    fn a_vbox_machine_becomes_engine_keys_with_its_identity() {
        let mut m = Machine::new("Packer Box", "Ubuntu_64", HardwareProfile::Compat);
        let mut c = StorageController::new("SATA Controller", StorageControllerType::IntelAhci);
        c.attachments.push(Attachment::disk(0, 0, Uuid::new_v4()));
        m.hardware.storage_controllers.push(c);
        m.hardware.network_adapters[0].mac_address = "080027AABBCC".into();
        m.hardware.network_adapters[0].nat.port_forwards.push(PortForward {
            name: "ssh".into(),
            protocol: NatProtocol::Tcp,
            host_ip: "127.0.0.1".into(),
            host_port: 2222,
            guest_ip: String::new(),
            guest_port: 22,
        });
        let tr = to_engine(&m, "packer-box", &NoMedia);
        let t = table(&tr);
        assert_eq!(t["name"].as_str(), Some("packer-box"));
        assert_eq!(t["os"].as_str(), Some("linux"));
        assert_eq!(t["net"]["0"]["mac"].as_str(), Some("08:00:27:aa:bb:cc"));
        assert_eq!(t["net"]["0"]["pci"]["slot"].as_str(), Some("00:03.0"));
        assert_eq!(t["forward"]["0"]["host"].as_integer(), Some(2222));
        assert_eq!(t["disk"]["0"]["bus"].as_str(), Some("sata"));
        assert_eq!(t["disk"]["0"]["ident"]["model"].as_str(), Some("VBOX HARDDISK"));
        assert_eq!(t["storage"]["sata"]["pci"]["device"].as_str(), Some("0x2829"));
        assert_eq!(t["net"]["0"]["pci"]["subsystem"].as_str(), Some("0x001e"));
        assert_eq!(t["identity"]["dmi"]["system"]["product"].as_str(), Some("VirtualBox"));
        assert_eq!(tr.disks, vec![("SATA Controller".to_string(), 0, 0)]);
    }

    #[test]
    fn ide_ports_fold_master_and_slave() {
        let mut m = Machine::new("dos", "DOS", HardwareProfile::Compat);
        let mut c = StorageController::new("IDE", StorageControllerType::Piix4);
        c.attachments.push(Attachment::dvd(1, 0, None));
        c.attachments.push(Attachment::disk(0, 1, Uuid::new_v4()));
        m.hardware.storage_controllers.push(c);
        let t = table(&to_engine(&m, "dos", &NoMedia));
        assert_eq!(t["disk"]["0"]["port"].as_integer(), Some(2));
        assert_eq!(t["disk"]["1"]["port"].as_integer(), Some(1));
        assert_eq!(t["storage"]["ide"]["model"].as_str(), Some("piix4"));
        assert_eq!(t["os"].as_str(), Some("dos"));
    }

    #[test]
    fn os_types_map_to_engine_guest_kinds() {
        for (ty, kind) in [
            ("DOS", "dos"),
            ("Windows31", "ms-dos"),
            ("Windows98", "windows-9x"),
            ("WindowsMe", "windows-9x"),
            ("WindowsNT4", "windows-xp"),
            ("WindowsXP_64", "windows-xp"),
            ("Windows2012_64", "windows-7"),
            ("Windows11_64", "windows-11"),
            ("Linux24_64", "linux-2.4"),
            ("Linux26", "linux-2.6"),
            ("Debian31", "linux-2.4"),
            ("Debian6_64", "linux-2.6"),
            ("Debian11_64", "linux"),
            ("Debian12_64", "debian-12"),
            ("Debian13_arm64", "debian-13"),
            ("Ubuntu10_LTS", "linux-2.6"),
            ("Ubuntu20_LTS_64", "linux"),
            ("Ubuntu22_LTS_64", "ubuntu-22.04"),
            ("Ubuntu231_64", "ubuntu-22.04"),
            ("Ubuntu24_LTS_64", "ubuntu-24.04"),
            ("Xubuntu_64", "linux"),
            ("RedHat5", "linux-2.6"),
            ("RedHat9_64", "rocky-9"),
            ("Oracle8_64", "linux"),
            ("Fedora_64", "fedora-41"),
            ("OpenSUSE_Leap_64", "opensuse"),
            ("ArchLinux_64", "arch"),
            ("OpenBSD_64", "openbsd-7"),
            ("OS2Warp45", "old-pc"),
            ("Netware", "old-pc"),
            ("Solaris11_64", "other"),
            ("Other", "other"),
        ] {
            assert_eq!(engine_os(ty, false), kind, "{ty}");
        }
        assert_eq!(engine_os("FreeBSD_64", false), "freebsd-old");
        assert_eq!(engine_os("FreeBSD_64", true), "freebsd-14");
    }

    #[test]
    fn balloon_and_agent_port_are_left_to_the_guest_kind() {
        let mut m = Machine::new("x", "Debian_64", HardwareProfile::Compat);
        let t = table(&to_engine(&m, "x", &NoMedia));
        assert!(t.get("agent").is_none() && t.get("balloon").is_none());
        m.hardware.clipboard_mode = TransferMode::Bidirectional;
        m.hardware.memory_balloon_mb = 64;
        let t = table(&to_engine(&m, "x", &NoMedia));
        assert!(t["agent"].get("enabled").is_none());
        assert_eq!(t["agent"]["clipboard"].as_str(), Some("both"));
        assert_eq!(t["balloon"]["target"].as_str(), Some("64M"));
    }

    #[test]
    fn engine_changes_come_back() {
        let mut m = Machine::new("x", "Linux_64", HardwareProfile::Compat);
        let spec = serde_json::json!({"memory": 1073741824u64, "cpu": {"count": 2, "max": 4, "cap": 50}, "net": {"0": {"mac": "0a:0e:78:00:00:01", "link": false}}});
        absorb(&spec, &mut m, &[0]);
        assert_eq!(m.hardware.memory.size_mb, 1024);
        assert_eq!(m.hardware.cpu.count, 4);
        assert!(m.hardware.cpu.hotplug);
        assert_eq!(m.hardware.cpu.attached, [0, 1]);
        let mut gaps = spec.clone();
        gaps["cpu"]["1"] = serde_json::json!({"online": false});
        gaps["cpu"]["3"] = serde_json::json!({"online": true});
        absorb(&gaps, &mut m, &[0]);
        assert_eq!(m.hardware.cpu.attached, [0, 3]);
        let t = table(&to_engine(&m, "x", &NoMedia));
        assert_eq!((t["cpu"]["count"].as_integer(), t["cpu"]["1"]["online"].as_bool(), t["cpu"]["3"]["online"].as_bool()), (Some(2), Some(false), Some(true)));
        m.hardware.cpu.attached = vec![0, 1];
        assert!(table(&to_engine(&m, "x", &NoMedia))["cpu"].get("1").is_none());
        assert_eq!(m.hardware.network_adapters[0].mac_address, "0A0E78000001");
        assert!(!m.hardware.network_adapters[0].cable_connected);
    }

    #[test]
    fn controllers_ports_clock_and_small_machines_reach_the_engine() {
        let mut m = Machine::new("old", "DOS", HardwareProfile::Compat);
        m.hardware.memory.size_mb = 16;
        m.hardware.display.vram_mb = 256;
        m.hardware.firmware.time_offset_ms = -3_600_000;
        m.hardware.platform.rtc_use_utc = false;
        m.hardware.parallel_ports[0].enabled = true;
        m.hardware.parallel_ports[0].path = "/tmp/lpt.out".into();
        m.hardware.storage_controllers.clear();
        for name in ["SATA", "SATA 2"] {
            let mut c = StorageController::new(name, StorageControllerType::IntelAhci);
            c.attachments.push(Attachment::disk(0, 0, Uuid::new_v4()));
            m.hardware.storage_controllers.push(c);
        }
        let tr = to_engine(&m, "old", &NoMedia);
        let t = table(&tr);
        assert_eq!(t["uuid"].as_str(), Some(m.uuid.to_string().as_str()));
        assert_eq!(t["memory"].as_str(), Some("16M"));
        assert_eq!(t["display"]["memory"].as_str(), Some("256M"));
        assert_eq!(t["clock"]["offset_ms"].as_integer(), Some(-3_600_000));
        assert_eq!(t["clock"]["rtc"].as_str(), Some("local"));
        assert_eq!(t["parallel"]["0"]["mode"].as_str(), Some("file"));
        assert_eq!(t["parallel"]["1"]["mode"].as_str(), Some("none"));
        assert_eq!(t["disk"]["0"]["port"].as_integer(), Some(0));
        assert!(t["disk"]["0"].get("controller").is_none());
        assert_eq!(t["disk"]["1"]["controller"].as_integer(), Some(1));
        assert_eq!(t["disk"]["1"]["port"].as_integer(), Some(0));
        assert_eq!(t["identity"]["acpi"]["oem_table_id_signature"].as_bool(), Some(true));
        assert!(tr.dropped.is_empty(), "{:?}", tr.dropped);
    }

    #[test]
    fn tpm_sound_output_usb_filters_and_host_pci_reach_the_engine() {
        let mut m = Machine::new("w11", "Windows11_64", HardwareProfile::Compat);
        let h = crate::modifyvm::HIDDEN_PREFIX;
        m.extra_data.insert(format!("{h}TPM/Type"), "v2_0".into());
        m.extra_data.insert(format!("{h}PCI/00000308"), String::new());
        m.hardware.audio.enabled = true;
        m.hardware.audio.controller = AudioControllerType::Hda;
        m.hardware.audio.enabled_out = false;
        m.hardware.audio.enabled_in = true;
        m.hardware.usb.controllers.push(UsbController { name: "xHCI".into(), kind: UsbControllerType::Xhci });
        let f = UsbDeviceFilter { name: "key".into(), active: true, vendor_id: "0x1D6B".into(), product_id: "0002".into(), ..UsbDeviceFilter::default() };
        m.hardware.usb.device_filters.push(f);
        let tr = to_engine(&m, "w11", &NoMedia);
        let t = table(&tr);
        assert_eq!(t["tpm"]["model"].as_str(), Some("tis"));
        assert!(tr.dropped.iter().all(|d| !d.contains("TPM") && !d.contains("audio")), "{:?}", tr.dropped);
        assert_eq!(t["audio"]["mute"].as_bool(), Some(true));
        assert_eq!(t["audio"]["output"].as_bool(), Some(false));
        assert_eq!(t["audio"]["input"].as_bool(), Some(true));
        let mut quiet = m.clone();
        quiet.hardware.audio.driver = AudioDriverType::Null;
        quiet.hardware.audio.enabled_out = true;
        let q = table(&to_engine(&quiet, "w11", &NoMedia));
        assert_eq!((q["audio"]["output"].as_bool(), q["audio"]["input"].as_bool()), (Some(false), Some(false)));
        assert_eq!(t["usb"]["0"]["host"].as_str(), Some("1d6b:0002"));
        assert_eq!(t["usb"]["0"]["optional"].as_bool(), Some(true));
        assert_eq!(t["pci"]["0"]["host"].as_str(), Some("0000:03:01.0"));
        assert_eq!(t["platform"]["hotplug_ports"].as_integer(), Some(0));
        assert_eq!(t["audio"]["pci"]["subsystem_vendor"].as_str(), Some("0x8384"));
        assert_eq!(t["usb"]["pci"]["device"].as_str(), Some("0x1e31"));
        assert_eq!(t["platform"]["host_bridge"]["pci"]["subsystem"].as_str(), Some("0x0000"));
        let mut back = m.clone();
        absorb(&serde_json::json!({"audio": {"model": "hda", "mute": false}}), &mut back, &[]);
        assert!(back.hardware.audio.enabled_out);
    }

    #[test]
    fn an_old_freebsd_with_a_sata_disk_keeps_its_io_apic_setting() {
        let mut m = Machine::new("fb", "FreeBSD", HardwareProfile::Compat);
        m.hardware.firmware.ioapic = false;
        m.hardware.usb.controllers.clear();
        m.hardware.storage_controllers.clear();
        m.hardware.network_adapters.iter_mut().for_each(|n| n.enabled = false);
        m.hardware.storage_controllers.push(StorageController { name: "SATA".into(), kind: StorageControllerType::IntelAhci, ..StorageController::default() });
        let tr = to_engine(&m, "fb", &NoMedia);
        assert_eq!(table(&tr)["os"].as_str(), Some("freebsd-old"));
        assert_eq!(table(&tr)["platform"]["ioapic"].as_bool(), Some(false));
        assert!(!tr.dropped.iter().any(|d| d.contains("I/O APIC")), "{:?}", tr.dropped);
        absorb(&serde_json::json!({"platform": {"ioapic": true}}), &mut m, &[]);
        assert!(m.hardware.firmware.ioapic);
    }

    #[test]
    fn serial_matches_the_vbox_layout() {
        let u = Uuid::parse_str("01020304-0506-0708-090a-0b0c0d0e0f10").unwrap();
        assert_eq!(drive_serial(&u), "VB01020304-100f0e0d");
        // What a FreeBSD 7 guest recorded for this medium in its ZFS pool label.
        let u = Uuid::parse_str("59514f35-7148-4e9e-bbab-1383d131f6d5").unwrap();
        assert_eq!(drive_serial(&u), "VB59514f35-d5f631d1");
    }
}
