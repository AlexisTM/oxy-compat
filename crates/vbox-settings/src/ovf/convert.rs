// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Raw virtual systems to `Machine`s: `<vbox:Machine>` when present
//! (`Appliance::i_importVBoxMachine`), else the generic OVF path
//! (`Appliance::interpret` and `i_importMachineGeneric`).

use std::collections::HashMap;

use vbox_model::enums::*;
use vbox_model::hardware::UsbController;
use vbox_model::ostype::{self, GuestOsType};
use vbox_model::profile::generate_mac;
use vbox_model::storage::{Attachment, StorageController};
use vbox_model::validate::{MAX_CPU_COUNT, MAX_GUEST_RAM_MB, MIN_GUEST_RAM_MB, max_instances, max_network_adapters, max_port_count};
use vbox_model::{Machine, Medium, Uuid};

use super::reader::{CtrlKind, RawController, RawNic, RawSystem};
use super::{DiskImage, DiskRef, ImportOptions, MacImportPolicy, VirtualSystem, cim};
use crate::error::{Error, Result};
use crate::machine::read::{default_codec, read_machine};
use crate::version::SettingsVersion;
use crate::xml::Element;

/// Disk id to medium UUID, shared by all systems of one import.
pub(super) type UuidMap = HashMap<String, Uuid>;

fn medium_uuid(disk: &DiskImage, uuids: &mut UuidMap) -> Uuid {
    *uuids.entry(disk.disk_id.clone()).or_insert_with(|| disk.vbox_uuid.unwrap_or_else(Uuid::new_v4))
}

pub(super) fn to_system(
    raw: RawSystem,
    disks: &[DiskImage],
    uuids: &mut UuidMap,
    opts: &ImportOptions,
) -> Result<VirtualSystem> {
    let mut vs = VirtualSystem {
        id: raw.id.clone(),
        machine: Machine::default(),
        vbox_machine: raw.vbox_machine.is_some(),
        cim_os_type: raw.cim,
        cim_os_description: raw.cim_desc.clone(),
        vbox_os_type: raw.vbox_os.clone(),
        virtual_system_type: raw.system_type.clone(),
        product: raw.product.clone(),
        license: raw.license.clone(),
        annotation: raw.annotation.clone(),
        sound_card: raw.sound.clone(),
        nvram_href: raw.nvram.clone(),
        disks: Vec::new(),
        warnings: Vec::new(),
    };
    match &raw.vbox_machine {
        Some(el) => from_vbox_machine(el, &raw, disks, uuids, opts, &mut vs)?,
        None => generic(&raw, disks, uuids, &mut vs)?,
    }
    Ok(vs)
}

fn os_type_of(raw: &RawSystem) -> String {
    match &raw.vbox_os {
        Some(o) => o.clone(),
        None => cim::vbox_os_type(raw.cim.unwrap_or(0), &raw.cim_desc).to_string(),
    }
}

fn disk_ref(d: &DiskImage, medium: Uuid, device: DeviceType, controller: &str, port: u32, slot: u32) -> DiskRef {
    DiskRef {
        disk_id: d.disk_id.clone(),
        href: d.href.clone(),
        file_size: d.file_size,
        capacity: d.capacity,
        populated_size: d.populated_size,
        format_uri: d.format_uri.clone(),
        format: d.format.clone(),
        medium,
        device,
        controller: controller.to_string(),
        port,
        device_slot: slot,
    }
}

fn is_iso(d: &DiskImage) -> bool {
    d.format_uri.eq_ignore_ascii_case(super::FORMAT_ISO)
        || d.href.as_deref().is_some_and(|h| h.to_ascii_lowercase().ends_with(".iso"))
}

/// Medium location: the href, or "<disk id>.vmdk" for disks to be created.
fn location(d: &DiskImage) -> String {
    d.href.clone().unwrap_or_else(|| format!("{}.vmdk", d.disk_id))
}

fn register_medium(m: &mut Machine, d: &DiskImage, uuid: Uuid, device: DeviceType) {
    let list = match device {
        DeviceType::HardDisk => &mut m.media.hard_disks,
        DeviceType::Dvd => &mut m.media.dvd_images,
        DeviceType::Floppy => &mut m.media.floppy_images,
    };
    if !list.iter().any(|x| x.uuid == uuid) {
        list.push(Medium::new(uuid, location(d), d.format.clone()));
    }
}

fn generic(raw: &RawSystem, disks: &[DiskImage], uuids: &mut UuidMap, vs: &mut VirtualSystem) -> Result<()> {
    let os_type = os_type_of(raw);
    let name = if raw.id.is_empty() { os_type.clone() } else { raw.id.clone() };
    let t = ostype::find_or_other(&os_type);
    let mut m = Machine::new(name, &os_type, HardwareProfile::Compat);
    if let Some(a) = &raw.annotation {
        m.description = a.clone();
    }

    let mut cpus = u32::try_from(raw.cpus).unwrap_or(u32::MAX);
    if cpus > MAX_CPU_COUNT {
        vs.warnings.push(format!("{cpus} CPUs requested, limited to {MAX_CPU_COUNT}"));
        cpus = MAX_CPU_COUNT;
    }
    m.hardware.cpu.count = cpus.max(1);

    let mut ram_mb = u32::try_from(raw.memory_bytes >> 20).unwrap_or(u32::MAX);
    if raw.memory_bytes == 0 {
        ram_mb = t.ram_mb;
    } else if !(MIN_GUEST_RAM_MB..=MAX_GUEST_RAM_MB).contains(&ram_mb) {
        let clamped = ram_mb.clamp(MIN_GUEST_RAM_MB, MAX_GUEST_RAM_MB);
        vs.warnings.push(format!("{ram_mb} MB of RAM requested, using {clamped} MB"));
        ram_mb = clamped;
    }
    m.hardware.memory.size_mb = ram_mb;
    if t.is_windows() || m.hardware.cpu.count > 1 {
        m.hardware.firmware.ioapic = true;
    }

    let hw = &mut m.hardware;
    hw.audio.enabled = raw.sound.is_some();
    if raw.sound.is_some() {
        hw.audio.controller = AudioControllerType::Ac97;
        hw.audio.codec = default_codec(AudioControllerType::Ac97);
        hw.audio.enabled_out = true;
    }
    hw.usb.controllers.clear();
    if raw.usb {
        hw.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
    }

    configure_nics(&mut m, raw, t, vs);
    build_storage(&mut m, raw, disks, uuids, vs)?;
    vs.machine = m;
    Ok(())
}

fn configure_nics(m: &mut Machine, raw: &RawSystem, t: &GuestOsType, vs: &mut VirtualSystem) {
    for a in &mut m.hardware.network_adapters {
        a.enabled = false;
        a.attachment = NetworkAttachmentType::Null;
    }
    if raw.nics.len() > max_network_adapters(m.hardware.platform.chipset) as usize
        && raw.nics.len() <= max_network_adapters(ChipsetType::Ich9) as usize
        && m.hardware.platform.chipset == ChipsetType::Piix3
    {
        m.hardware.platform.chipset = ChipsetType::Ich9;
        vs.warnings.push(format!("{} network adapters requested; the chipset is set to ICH9 to hold them", raw.nics.len()));
    }
    let max = max_network_adapters(m.hardware.platform.chipset) as usize;
    if raw.nics.len() > max {
        vs.warnings.push(format!("{} network adapters requested, only {max} supported", raw.nics.len()));
    }
    let from_vbox = raw.system_type.to_ascii_lowercase().contains("virtualbox");
    for (slot, nic) in raw.nics.iter().take(max).enumerate() {
        let kind = adapter_type(nic, t.nic, from_vbox);
        let attachment = attachment_type(&nic.connection);
        let a = match m.hardware.network_adapters.iter_mut().find(|a| a.slot == slot as u32) {
            Some(a) => a,
            None => {
                m.hardware.network_adapters.push(vbox_model::NetworkAdapter {
                    mac_address: generate_mac(),
                    ..vbox_model::NetworkAdapter::new(slot as u32)
                });
                m.hardware.network_adapters.last_mut().expect("just pushed")
            }
        };
        a.enabled = true;
        a.kind = kind;
        a.vmware_device = vmware_adapter_type(&nic.subtype).and_then(|(_, d)| d);
        a.attachment = attachment;
        if attachment == NetworkAttachmentType::Internal && a.internal_network.is_empty() {
            a.internal_network = "intnet".into();
        }
    }
}

/// VMware `ResourceSubType` values: the closest adapter type and the VMware identity.
fn vmware_adapter_type(s: &str) -> Option<(NetworkAdapterType, Option<VmwareDevice>)> {
    use NetworkAdapterType as N;
    Some(match s.to_ascii_lowercase().as_str() {
        "virtuale1000" => (N::I82545EM, None),
        "virtuale1000e" | "e1000e" => (N::I82574, None),
        "vmxnet3" | "virtualvmxnet3" => (N::I82545EM, Some(VmwareDevice::Vmxnet3)),
        "vmxnet2" | "virtualvmxnet2" => (N::I82545EM, Some(VmwareDevice::Vmxnet2)),
        "vmxnet" | "virtualvmxnet" => (N::I82545EM, Some(VmwareDevice::Vmxnet)),
        "virtualpcnet32" => (N::Am79C970A, None),
        _ => return None,
    })
}

/// `ResourceSubType` to adapter type, as `Appliance::interpret` decides it.
fn adapter_type(nic: &RawNic, default: NetworkAdapterType, from_vbox: bool) -> NetworkAdapterType {
    use NetworkAdapterType as N;
    let s = nic.subtype.as_str();
    if let Some((k, _)) = vmware_adapter_type(s) {
        return k;
    }
    if s.eq_ignore_ascii_case("PCNet32") {
        if matches!(default, N::Am79C970A | N::Am79C973) { default } else { N::Am79C970A }
    } else if s.eq_ignore_ascii_case("E10000") {
        N::I82545EM
    } else if s.eq_ignore_ascii_case("E1000") {
        if !from_vbox {
            N::I82545EM
        } else if matches!(default, N::I82540EM | N::I82543GC | N::I82545EM) {
            default
        } else {
            N::I82540EM
        }
    } else if s.eq_ignore_ascii_case("VirtioNet") || s.eq_ignore_ascii_case("virtio-net") || s == "3" {
        N::Virtio
    } else {
        s.parse().unwrap_or(default)
    }
}

/// Connection name to attachment: VirtualBox's keywords, anything else is a
/// foreign network name, which VirtualBox bridges.
fn attachment_type(connection: &str) -> NetworkAttachmentType {
    use NetworkAttachmentType as A;
    let c = connection.to_ascii_lowercase();
    match c.as_str() {
        "nat" => A::Nat,
        "bridged" => A::Bridged,
        "internal" => A::Internal,
        "hostonly" => A::HostOnly,
        "generic" => A::Generic,
        "null" => A::Null,
        _ => A::Bridged,
    }
}

struct CtrlTarget {
    name: &'static str,
    kind: StorageControllerType,
}

fn target_for(c: &RawController, first_ide: Option<&RawController>) -> CtrlTarget {
    match c.kind {
        CtrlKind::Ide => {
            let sub = first_ide.map_or("", |f| f.subtype.as_str());
            let kind = if sub.eq_ignore_ascii_case("PIIX3") {
                StorageControllerType::Piix3
            } else if sub.eq_ignore_ascii_case("ICH6") {
                StorageControllerType::Ich6
            } else {
                StorageControllerType::Piix4
            };
            CtrlTarget { name: "IDE", kind }
        }
        CtrlKind::Sata => CtrlTarget { name: "SATA", kind: StorageControllerType::IntelAhci },
        CtrlKind::Scsi => {
            if c.subtype.eq_ignore_ascii_case("lsilogicsas") {
                CtrlTarget { name: "SAS", kind: StorageControllerType::LsiLogicSas }
            } else if c.subtype.eq_ignore_ascii_case("BusLogic") {
                CtrlTarget { name: "SCSI", kind: StorageControllerType::BusLogic }
            } else {
                CtrlTarget { name: "SCSI", kind: StorageControllerType::LsiLogic }
            }
        }
        CtrlKind::VirtioScsi => CtrlTarget { name: "VirtioSCSI", kind: StorageControllerType::VirtioScsi },
        CtrlKind::NVMe => CtrlTarget { name: "NVMe", kind: StorageControllerType::NVMe },
    }
}

/// `AddStorageController` defaults.
fn new_controller(name: &str, kind: StorageControllerType) -> StorageController {
    let bus = kind.bus();
    let port_count = match bus {
        StorageBus::Ide => 2,
        StorageBus::Sata => 30,
        StorageBus::Scsi => 16,
        StorageBus::Sas | StorageBus::Usb => 8,
        _ => 1,
    };
    StorageController {
        name: name.to_string(),
        kind,
        port_count,
        use_host_io_cache: matches!(bus, StorageBus::Ide | StorageBus::Floppy),
        ..StorageController::default()
    }
}

/// `Appliance::i_convertDiskAttachmentValues`: OVF address to port/device.
fn slot_for(c: &RawController, address: u32) -> Result<(u32, u32)> {
    if c.kind != CtrlKind::Ide {
        return Ok((address, 0));
    }
    match (address, c.primary) {
        (0, true) => Ok((0, 0)),
        (1, true) => Ok((0, 1)),
        (0, false) | (2, _) => Ok((1, 0)),
        (1, false) | (3, _) => Ok((1, 1)),
        _ => Err(Error::Ovf(format!("invalid IDE channel {address}; IDE controllers support 0 to 3"))),
    }
}

fn controller_order(name: &str) -> u32 {
    match name.split(' ').next().unwrap_or(name) {
        "IDE" => 0,
        "SATA" => 1,
        "SCSI" => 2,
        "SAS" => 3,
        "VirtioSCSI" => 4,
        "NVMe" => 5,
        _ => 6,
    }
}

fn attach(ctrls: &mut [StorageController], name: &str, att: Attachment) -> Result<()> {
    let c = ctrls.iter_mut().find(|c| c.name == name).expect("controller created before attaching");
    if c.attachment(att.port, att.device).is_some() {
        return Err(Error::Ovf(format!("two devices at port {} device {} of controller {name}", att.port, att.device)));
    }
    let max = max_port_count(c.bus());
    if att.port >= max {
        return Err(Error::Ovf(format!(
            "port {} is out of range for controller {name} (maximum {max} ports)",
            att.port
        )));
    }
    c.port_count = c.port_count.max(att.port + 1);
    c.attachments.push(att);
    Ok(())
}

fn build_storage(
    m: &mut Machine,
    raw: &RawSystem,
    disks: &[DiskImage],
    uuids: &mut UuidMap,
    vs: &mut VirtualSystem,
) -> Result<()> {
    let ide_count = raw.controllers.iter().filter(|c| c.kind == CtrlKind::Ide).count();
    if ide_count > 2 {
        return Err(Error::Ovf("too many IDE controllers; at most two are supported".into()));
    }
    let first_ide = raw.controllers.iter().find(|c| c.kind == CtrlKind::Ide);
    let mut ctrls: Vec<StorageController> = Vec::new();
    let mut names: Vec<String> = Vec::with_capacity(raw.controllers.len());
    for c in &raw.controllers {
        let t = target_for(c, first_ide);
        let name = if c.kind == CtrlKind::Ide || !ctrls.iter().any(|x| x.name == t.name) {
            t.name.to_string()
        } else {
            let n = (1..).find(|n| !ctrls.iter().any(|x| x.name == format!("{} {n}", t.name))).unwrap_or(1);
            format!("{} {n}", t.name)
        };
        if !ctrls.iter().any(|x| x.name == name) {
            let mut nc = new_controller(&name, t.kind);
            nc.vmware_device = match c.subtype.to_ascii_lowercase().as_str() {
                "virtualscsi" => Some(VmwareDevice::PvScsi),
                "vmware.sata.ahci" => Some(VmwareDevice::SataAhci),
                "vmware.nvme.controller" => Some(VmwareDevice::Nvme),
                _ => None,
            };
            ctrls.push(nc);
        }
        names.push(name);
    }
    let mut per_bus: HashMap<StorageBus, u32> = HashMap::new();
    for c in &ctrls {
        *per_bus.entry(c.bus()).or_default() += 1;
    }
    if m.hardware.platform.chipset == ChipsetType::Piix3
        && per_bus.iter().any(|(b, n)| *n > max_instances(ChipsetType::Piix3, *b))
    {
        m.hardware.platform.chipset = ChipsetType::Ich9;
        vs.warnings.push("several controllers of one type; the chipset is set to ICH9 to hold them".into());
    }

    for d in &raw.devices {
        let (name, port, device) = match raw.controllers.iter().position(|c| c.instance_id == d.parent) {
            Some(i) => {
                let c = &raw.controllers[i];
                let (p, dev) = slot_for(c, d.address_on_parent)?;
                (names[i].as_str(), p, dev)
            }
            None => {
                if !ctrls.iter().any(|c| c.name == "IDE") {
                    ctrls.push(new_controller("IDE", StorageControllerType::Piix4));
                }
                ("IDE", 1, 0)
            }
        };
        let disk = d.disk_id.as_deref().and_then(|id| disks.iter().find(|x| x.disk_id == id));
        let medium = disk.map(|x| medium_uuid(x, uuids));
        if let (Some(x), Some(u)) = (disk, medium) {
            register_medium(m, x, u, d.device);
            vs.disks.push(disk_ref(x, u, d.device, name, port, device));
        }
        let att = Attachment { kind: d.device, port, device, medium, ..Attachment::default() };
        attach(&mut ctrls, name, att)?;
    }

    ctrls.sort_by_key(|c| controller_order(&c.name));
    if raw.floppy {
        let mut f = new_controller("Floppy", StorageControllerType::I82078);
        f.attachments.push(Attachment { kind: DeviceType::Floppy, ..Attachment::default() });
        ctrls.push(f);
    }
    m.hardware.storage_controllers = ctrls;
    Ok(())
}

fn from_vbox_machine(
    el: &Element,
    raw: &RawSystem,
    disks: &[DiskImage],
    uuids: &mut UuidMap,
    opts: &ImportOptions,
    vs: &mut VirtualSystem,
) -> Result<()> {
    let sv = match el.attr("version") {
        Some(v) => SettingsVersion::parse(v)?,
        None => SettingsVersion::V1_7,
    };
    let mut m = read_machine(el, sv)?;
    if m.os_type.is_empty() {
        m.os_type = os_type_of(raw);
    }
    if m.name.is_empty() {
        m.name = raw.id.clone();
    }
    m.state = MachineState::PoweredOff;
    m.state_file.clear();
    m.snapshot = None;
    m.current_snapshot = None;
    m.media = Default::default();
    if m.hardware.cpu.count == 0 {
        m.hardware.cpu.count = u32::try_from(raw.cpus).unwrap_or(1).max(1);
    }
    if m.hardware.memory.size_mb == 0 {
        m.hardware.memory.size_mb = u32::try_from(raw.memory_bytes >> 20).unwrap_or(0).max(MIN_GUEST_RAM_MB);
    }
    if raw.usb && m.hardware.usb.controllers.is_empty() {
        m.hardware.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
    }

    for a in &mut m.hardware.network_adapters {
        let keep = match opts.macs {
            MacImportPolicy::KeepAll => true,
            MacImportPolicy::KeepNat => {
                matches!(a.attachment, NetworkAttachmentType::Nat | NetworkAttachmentType::NatNetwork)
            }
            MacImportPolicy::Regenerate => false,
        };
        if !keep || a.mac_address.is_empty() {
            a.mac_address = generate_mac();
        }
    }

    let referenced: Vec<&DiskImage> = {
        let ids: Vec<&str> = raw
            .devices
            .iter()
            .filter(|d| d.device == DeviceType::HardDisk)
            .filter_map(|d| d.disk_id.as_deref())
            .collect();
        if ids.is_empty() {
            disks.iter().filter(|d| !is_iso(d)).collect()
        } else {
            ids.iter().filter_map(|id| disks.iter().find(|d| d.disk_id == *id)).collect()
        }
    };
    let mut used: Vec<&str> = Vec::new();
    let mut media_to_register: Vec<(DiskImage, Uuid, DeviceType)> = Vec::new();
    for c in &mut m.hardware.storage_controllers {
        let cname = c.name.clone();
        for a in &mut c.attachments {
            match a.kind {
                DeviceType::HardDisk => {
                    let by_uuid = a.medium.and_then(|u| {
                        disks.iter().find(|d| d.vbox_uuid == Some(u) && !used.contains(&d.disk_id.as_str()))
                    });
                    let disk =
                        by_uuid.or_else(|| referenced.iter().copied().find(|d| !used.contains(&d.disk_id.as_str())));
                    let Some(disk) = disk else {
                        return Err(Error::Ovf(format!(
                            "virtual system '{}': no disk in the package for the hard disk at {cname} port {} device {}",
                            raw.id, a.port, a.device
                        )));
                    };
                    used.push(&disk.disk_id);
                    let u = medium_uuid(disk, uuids);
                    a.medium = Some(u);
                    media_to_register.push((disk.clone(), u, DeviceType::HardDisk));
                    vs.disks.push(disk_ref(disk, u, DeviceType::HardDisk, &cname, a.port, a.device));
                }
                DeviceType::Dvd | DeviceType::Floppy => {
                    let disk = a.medium.and_then(|u| disks.iter().find(|d| d.vbox_uuid == Some(u)));
                    match disk {
                        Some(d) => {
                            let u = medium_uuid(d, uuids);
                            a.medium = Some(u);
                            media_to_register.push((d.clone(), u, a.kind));
                            vs.disks.push(disk_ref(d, u, a.kind, &cname, a.port, a.device));
                        }
                        None => a.medium = None,
                    }
                }
            }
        }
    }
    for (d, u, kind) in &media_to_register {
        register_medium(&mut m, d, *u, *kind);
    }
    vs.machine = m;
    Ok(())
}
