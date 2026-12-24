// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Validation with the limits VirtualBox enforces (SchemaDefs, PlatformProperties,
//! param.h, GuestPropertySvc.h, settings.h).

use std::collections::HashSet;
use std::fmt;

use crate::enums::*;
use crate::global::GlobalConfig;
use crate::hardware::{Hardware, BOOT_POSITIONS};
use crate::machine::{Machine, Snapshot};
use crate::media::Medium;
use crate::Uuid;

pub const MIN_GUEST_RAM_MB: u32 = 4;
pub const MAX_GUEST_RAM_MB: u32 = 2_097_152;
pub const MIN_GUEST_RAM_EFI32_MB: u32 = 64;
pub const MIN_GUEST_RAM_EFI_MB: u32 = 80;
pub const MIN_GUEST_VRAM_MB: u32 = 0;
pub const MAX_GUEST_VRAM_MB: u32 = 256;
pub const MIN_CPU_COUNT: u32 = 1;
pub const MAX_CPU_COUNT: u32 = 64;
/// CPU hot plug is limited to 64 CPUs (64-bit attach masks).
pub const MAX_HOTPLUG_CPU_COUNT: u32 = 64;

/// Most CPUs a machine may have.
pub fn max_cpu_count(_profile: HardwareProfile) -> u32 {
    MAX_CPU_COUNT
}
pub const MAX_GUEST_MONITORS: u32 = 64;
pub const SERIAL_PORT_COUNT: u32 = 4;
pub const PARALLEL_PORT_COUNT: u32 = 2;
pub const MAX_BOOT_POSITION: usize = BOOT_POSITIONS;
pub const MAX_HOST_ONLY_ADAPTERS: usize = 8;
pub const GUEST_PROP_MAX_NAME_LEN: usize = 64;
pub const GUEST_PROP_MAX_VALUE_LEN: usize = 1024;
pub const SNAPSHOT_DEPTH_MAX: usize = 250;
pub const MEDIUM_DEPTH_MAX: usize = 300;

pub fn max_network_adapters(chipset: ChipsetType) -> u32 {
    match chipset {
        ChipsetType::Piix3 => 8,
        ChipsetType::Ich9 => 36,
        ChipsetType::Armv8Virtual => 64,
    }
}

/// VMware VMs have `ethernet0` to `ethernet9` whatever the chipset.
pub const VMWARE_MAX_NETWORK_ADAPTERS: u32 = 10;
/// VMware VMs have up to four `scsiN`, `sataN` and `nvmeN` controllers each.
pub const VMWARE_MAX_CONTROLLERS_PER_BUS: u32 = 4;

/// [`max_network_adapters`] for a machine of `profile`: the VMware profile is not bound to
/// the VirtualBox chipset limits.
pub fn max_network_adapters_for(profile: HardwareProfile, chipset: ChipsetType) -> u32 {
    match profile {
        HardwareProfile::Vmware => max_network_adapters(chipset).max(VMWARE_MAX_NETWORK_ADAPTERS),
        _ => max_network_adapters(chipset),
    }
}

/// [`max_instances`] for a machine of `profile`.
pub fn max_instances_for(profile: HardwareProfile, chipset: ChipsetType, bus: StorageBus) -> u32 {
    let base = max_instances(chipset, bus);
    match (profile, bus) {
        (HardwareProfile::Vmware, StorageBus::Scsi | StorageBus::Sas | StorageBus::Sata | StorageBus::PciE) => {
            base.max(VMWARE_MAX_CONTROLLERS_PER_BUS)
        }
        _ => base,
    }
}

pub fn min_port_count(bus: StorageBus) -> u32 {
    match bus {
        StorageBus::Sata | StorageBus::Sas | StorageBus::PciE | StorageBus::VirtioScsi => 1,
        StorageBus::Scsi => 16,
        StorageBus::Ide => 2,
        StorageBus::Floppy => 1,
        StorageBus::Usb => 8,
    }
}

pub fn max_port_count(bus: StorageBus) -> u32 {
    match bus {
        StorageBus::Sata => 30,
        StorageBus::Scsi => 16,
        StorageBus::Ide => 2,
        StorageBus::Floppy => 1,
        StorageBus::Sas | StorageBus::PciE => 255,
        StorageBus::Usb => 8,
        StorageBus::VirtioScsi => 256,
    }
}

pub fn max_devices_per_port(bus: StorageBus) -> u32 {
    match bus {
        StorageBus::Ide | StorageBus::Floppy => 2,
        _ => 1,
    }
}

pub fn max_instances(chipset: ChipsetType, bus: StorageBus) -> u32 {
    match bus {
        StorageBus::Sata | StorageBus::Scsi | StorageBus::Sas | StorageBus::PciE | StorageBus::VirtioScsi => {
            if matches!(chipset, ChipsetType::Ich9 | ChipsetType::Armv8Virtual) { 8 } else { 1 }
        }
        StorageBus::Usb | StorageBus::Ide | StorageBus::Floppy => 1,
    }
}

pub fn device_types_for_bus(bus: StorageBus) -> &'static [DeviceType] {
    match bus {
        StorageBus::Floppy => &[DeviceType::Floppy],
        StorageBus::PciE => &[DeviceType::HardDisk],
        _ => &[DeviceType::Dvd, DeviceType::HardDisk],
    }
}

pub fn min_guest_ram_mb(firmware: FirmwareType) -> u32 {
    match firmware {
        FirmwareType::Bios => MIN_GUEST_RAM_MB,
        FirmwareType::Efi32 => MIN_GUEST_RAM_EFI32_MB,
        FirmwareType::Efi | FirmwareType::Efi64 | FirmwareType::EfiDual => MIN_GUEST_RAM_EFI_MB,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Dotted path of the offending field, e.g. `hardware.cpu.count`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct ValidationError {
    pub issues: Vec<Issue>,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} validation issue(s)", self.issues.len())?;
        for i in &self.issues {
            write!(f, "; {i}")?;
        }
        Ok(())
    }
}

struct Ctx {
    issues: Vec<Issue>,
}

impl Ctx {
    fn err(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.issues.push(Issue { path: path.into(), message: message.into() });
    }

    fn range(&mut self, path: &str, v: u64, min: u64, max: u64) {
        if v < min || v > max {
            self.err(path, format!("{v} out of range {min}..={max}"));
        }
    }

    fn finish(self) -> Result<(), ValidationError> {
        if self.issues.is_empty() { Ok(()) } else { Err(ValidationError { issues: self.issues }) }
    }
}

/// MAC address in settings form: 12 hex digits, unicast.
pub fn is_valid_mac(mac: &str) -> bool {
    mac.len() == 12
        && mac.bytes().all(|b| b.is_ascii_hexdigit())
        && u8::from_str_radix(&mac[0..2], 16).is_ok_and(|b| b & 1 == 0)
}

/// Group path rules from `Machine::i_validateGroup`.
pub fn check_group(group: &str) -> Result<(), &'static str> {
    if !group.starts_with('/') {
        return Err("must start with '/'");
    }
    if group.len() > 1 && group.ends_with('/') {
        return Err("must not end with '/'");
    }
    if group.contains("//") {
        return Err("must not contain empty components");
    }
    if group.split('/').any(|c| c == "." || c == "..") {
        return Err("must not contain '.' or '..' components");
    }
    Ok(())
}

pub fn validate_machine(m: &Machine) -> Result<(), ValidationError> {
    let mut c = Ctx { issues: Vec::new() };
    if m.name.trim().is_empty() {
        c.err("name", "must not be empty");
    }
    if m.uuid.is_nil() {
        c.err("uuid", "must not be the nil UUID");
    }
    if m.groups.is_empty() {
        c.err("groups", "must contain at least '/'");
    }
    let mut seen = HashSet::new();
    for (i, g) in m.groups.iter().enumerate() {
        if let Err(e) = check_group(g) {
            c.err(format!("groups[{i}]"), format!("'{g}' {e}"));
        }
        if !seen.insert(g) {
            c.err(format!("groups[{i}]"), format!("duplicate group '{g}'"));
        }
    }
    if !m.last_state_change.is_empty() && !is_timestamp(&m.last_state_change) {
        c.err("last_state_change", "must be YYYY-MM-DDTHH:MM:SSZ");
    }
    if matches!(m.state, MachineState::Saved | MachineState::AbortedSaved) && m.state_file.is_empty() {
        c.err("state_file", "required in the saved state");
    }
    validate_hardware(&mut c, "hardware", &m.hardware, m.profile);

    if let Some(root) = m.snapshot.as_deref() {
        if root.depth() > SNAPSHOT_DEPTH_MAX {
            c.err("snapshot", format!("tree deeper than {SNAPSHOT_DEPTH_MAX}"));
        }
        let mut ids = HashSet::new();
        validate_snapshot(&mut c, "snapshot", root, m.profile, &mut ids);
        match m.current_snapshot {
            None => c.err("current_snapshot", "required when snapshots exist"),
            Some(cur) if root.find(&cur).is_none() => c.err("current_snapshot", format!("{cur} is not in the snapshot tree")),
            _ => {}
        }
    } else if let Some(cur) = m.current_snapshot {
        c.err("current_snapshot", format!("{cur} set but there are no snapshots"));
    }

    validate_media(&mut c, "media", &m.media.hard_disks, &m.media.dvd_images, &m.media.floppy_images);
    c.finish()
}

fn validate_snapshot(c: &mut Ctx, path: &str, s: &Snapshot, profile: HardwareProfile, ids: &mut HashSet<Uuid>) {
    if s.uuid.is_nil() {
        c.err(format!("{path}.uuid"), "must not be nil");
    }
    if !ids.insert(s.uuid) {
        c.err(format!("{path}.uuid"), format!("duplicate snapshot {}", s.uuid));
    }
    if s.name.is_empty() {
        c.err(format!("{path}.name"), "must not be empty");
    }
    if !is_timestamp(&s.timestamp) {
        c.err(format!("{path}.timestamp"), "must be YYYY-MM-DDTHH:MM:SSZ");
    }
    validate_hardware(c, &format!("{path}.hardware"), &s.hardware, profile);
    for (i, ch) in s.children.iter().enumerate() {
        validate_snapshot(c, &format!("{path}.children[{i}]"), ch, profile, ids);
    }
}

fn validate_hardware(c: &mut Ctx, p: &str, hw: &Hardware, profile: HardwareProfile) {
    let plat = &hw.platform;
    match (plat.architecture, plat.chipset) {
        (PlatformArchitecture::Arm, ChipsetType::Piix3 | ChipsetType::Ich9) => {
            c.err(format!("{p}.platform.chipset"), "ARM requires ARMv8Virtual")
        }
        (PlatformArchitecture::X86, ChipsetType::Armv8Virtual) => {
            c.err(format!("{p}.platform.chipset"), "ARMv8Virtual requires the ARM architecture")
        }
        _ => {}
    }
    if plat.iommu != IommuType::None && plat.chipset != ChipsetType::Ich9 {
        c.err(format!("{p}.platform.iommu"), "an IOMMU requires the ICH9 chipset");
    }

    c.range(&format!("{p}.cpu.count"), hw.cpu.count.into(), MIN_CPU_COUNT.into(), max_cpu_count(profile).into());
    if hw.cpu.hotplug && hw.cpu.count > MAX_HOTPLUG_CPU_COUNT {
        c.err(format!("{p}.cpu.hotplug"), format!("CPU hot plug supports at most {MAX_HOTPLUG_CPU_COUNT} CPUs"));
    }
    c.range(&format!("{p}.cpu.execution_cap"), hw.cpu.execution_cap.into(), 1, 100);
    for (i, id) in hw.cpu.attached.iter().enumerate() {
        if *id >= hw.cpu.count.max(1) {
            c.err(format!("{p}.cpu.attached[{i}]"), format!("CPU id {id} not below CPU count {}", hw.cpu.count));
        }
    }

    let min_ram = min_guest_ram_mb(hw.firmware.kind);
    c.range(&format!("{p}.memory.size_mb"), hw.memory.size_mb.into(), min_ram.into(), MAX_GUEST_RAM_MB.into());
    if hw.memory_balloon_mb > hw.memory.size_mb {
        c.err(format!("{p}.memory_balloon_mb"), "larger than guest RAM");
    }

    if hw.boot_order.len() != MAX_BOOT_POSITION {
        c.err(format!("{p}.boot_order"), format!("must have exactly {MAX_BOOT_POSITION} positions"));
    }

    let d = &hw.display;
    c.range(&format!("{p}.display.vram_mb"), d.vram_mb.into(), MIN_GUEST_VRAM_MB.into(), MAX_GUEST_VRAM_MB.into());
    c.range(&format!("{p}.display.monitors"), d.monitors.into(), 1, MAX_GUEST_MONITORS.into());

    validate_storage(c, p, hw, profile);
    validate_network(c, p, hw, profile);

    let mut slots = HashSet::new();
    for (i, s) in hw.serial_ports.iter().enumerate() {
        let sp = format!("{p}.serial_ports[{i}]");
        if s.slot >= SERIAL_PORT_COUNT {
            c.err(format!("{sp}.slot"), format!("must be below {SERIAL_PORT_COUNT}"));
        }
        if !slots.insert(s.slot) {
            c.err(format!("{sp}.slot"), format!("slot {} is not unique", s.slot));
        }
        c.range(&format!("{sp}.irq"), s.irq.into(), 0, 255);
        c.range(&format!("{sp}.io_address"), s.io_address.into(), 0, 0xffff);
        if s.enabled && s.mode != PortMode::Disconnected && s.path.is_empty() {
            c.err(format!("{sp}.path"), format!("required for mode {}", s.mode));
        }
    }
    slots.clear();
    for (i, s) in hw.parallel_ports.iter().enumerate() {
        let sp = format!("{p}.parallel_ports[{i}]");
        if s.slot >= PARALLEL_PORT_COUNT {
            c.err(format!("{sp}.slot"), format!("must be below {PARALLEL_PORT_COUNT}"));
        }
        if !slots.insert(s.slot) {
            c.err(format!("{sp}.slot"), format!("slot {} is not unique", s.slot));
        }
        c.range(&format!("{sp}.irq"), s.irq.into(), 0, 255);
        c.range(&format!("{sp}.io_base"), s.io_base.into(), 0, 0xffff);
    }

    let mut usb_kinds = HashSet::new();
    let mut usb_names = HashSet::new();
    for (i, u) in hw.usb.controllers.iter().enumerate() {
        if !usb_kinds.insert(u.kind) {
            c.err(format!("{p}.usb.controllers[{i}]"), format!("only one {} controller is allowed", u.kind));
        }
        if u.name.is_empty() || !usb_names.insert(&u.name) {
            c.err(format!("{p}.usb.controllers[{i}].name"), "must be non-empty and unique");
        }
    }

    let mut names = HashSet::new();
    for (i, f) in hw.shared_folders.iter().enumerate() {
        if f.name.is_empty() || !names.insert(&f.name) {
            c.err(format!("{p}.shared_folders[{i}].name"), "must be non-empty and unique");
        }
        if f.host_path.is_empty() {
            c.err(format!("{p}.shared_folders[{i}].host_path"), "must not be empty");
        }
    }

    names.clear();
    for (i, g) in hw.guest_properties.iter().enumerate() {
        let gp = format!("{p}.guest_properties[{i}]");
        if g.name.is_empty() || g.name.len() >= GUEST_PROP_MAX_NAME_LEN {
            c.err(format!("{gp}.name"), format!("length must be 1..{GUEST_PROP_MAX_NAME_LEN}"));
        }
        if g.name.chars().any(|ch| ch == '*' || ch == '?' || ch == '|') {
            c.err(format!("{gp}.name"), "must not contain pattern characters");
        }
        if g.value.len() >= GUEST_PROP_MAX_VALUE_LEN {
            c.err(format!("{gp}.value"), format!("length must be below {GUEST_PROP_MAX_VALUE_LEN}"));
        }
        if !names.insert(&g.name) {
            c.err(format!("{gp}.name"), format!("duplicate property '{}'", g.name));
        }
    }

    names.clear();
    for (i, g) in hw.io.bandwidth_groups.iter().enumerate() {
        if g.name.is_empty() || !names.insert(&g.name) {
            c.err(format!("{p}.io.bandwidth_groups[{i}].name"), "must be non-empty and unique");
        }
    }
}

fn bandwidth_group_ok(hw: &Hardware, name: &str, kind: BandwidthGroupType) -> bool {
    hw.io.bandwidth_groups.iter().any(|g| g.name == name && g.kind == kind)
}

fn validate_storage(c: &mut Ctx, p: &str, hw: &Hardware, profile: HardwareProfile) {
    let mut names = HashSet::new();
    let mut per_bus: Vec<(StorageBus, u32)> = Vec::new();
    for (i, sc) in hw.storage_controllers.iter().enumerate() {
        let sp = format!("{p}.storage_controllers[{i}]");
        let bus = sc.bus();
        if sc.name.is_empty() || !names.insert(&sc.name) {
            c.err(format!("{sp}.name"), "must be non-empty and unique");
        }
        c.range(&format!("{sp}.port_count"), sc.port_count.into(), min_port_count(bus).into(), max_port_count(bus).into());
        match per_bus.iter_mut().find(|(b, _)| *b == bus) {
            Some((_, n)) => *n += 1,
            None => per_bus.push((bus, 1)),
        }
        let mut used = HashSet::new();
        for (j, a) in sc.attachments.iter().enumerate() {
            let ap = format!("{sp}.attachments[{j}]");
            if a.port >= sc.port_count {
                c.err(format!("{ap}.port"), format!("port {} not below port count {}", a.port, sc.port_count));
            }
            if a.device >= max_devices_per_port(bus) {
                c.err(format!("{ap}.device"), format!("device {} not below {}", a.device, max_devices_per_port(bus)));
            }
            if !device_types_for_bus(bus).contains(&a.kind) {
                c.err(format!("{ap}.kind"), format!("{} cannot be attached to a {} controller", a.kind, bus));
            }
            if !used.insert((a.port, a.device)) {
                c.err(ap.clone(), format!("port {} device {} used twice", a.port, a.device));
            }
            if a.kind == DeviceType::HardDisk && a.medium.is_none() {
                c.err(format!("{ap}.medium"), "a hard disk attachment needs a medium");
            }
            if a.kind == DeviceType::HardDisk && !a.host_drive.is_empty() {
                c.err(format!("{ap}.host_drive"), "hard disks cannot use a host drive");
            }
            if !a.bandwidth_group.is_empty() && !bandwidth_group_ok(hw, &a.bandwidth_group, BandwidthGroupType::Disk) {
                c.err(format!("{ap}.bandwidth_group"), format!("no disk bandwidth group '{}'", a.bandwidth_group));
            }
        }
    }
    for (bus, n) in per_bus {
        let max = max_instances_for(profile, hw.platform.chipset, bus);
        if n > max {
            c.err(format!("{p}.storage_controllers"), format!("{n} {bus} controllers, at most {max} with {}", hw.platform.chipset));
        }
    }
}

fn validate_network(c: &mut Ctx, p: &str, hw: &Hardware, profile: HardwareProfile) {
    let max = max_network_adapters_for(profile, hw.platform.chipset);
    if hw.network_adapters.len() as u32 > max {
        c.err(format!("{p}.network_adapters"), format!("at most {max} adapters with {}", hw.platform.chipset));
    }
    let mut slots = HashSet::new();
    let mut host_only = 0usize;
    for (i, a) in hw.network_adapters.iter().enumerate() {
        let ap = format!("{p}.network_adapters[{i}]");
        if a.slot >= max {
            c.err(format!("{ap}.slot"), format!("must be below {max}"));
        }
        if !slots.insert(a.slot) {
            c.err(format!("{ap}.slot"), format!("slot {} is not unique", a.slot));
        }
        if !a.mac_address.is_empty() && !is_valid_mac(&a.mac_address) {
            c.err(format!("{ap}.mac_address"), format!("'{}' is not 12 hex digits of a unicast address", a.mac_address));
        }
        if a.enabled && a.attachment == NetworkAttachmentType::HostOnly {
            host_only += 1;
        }
        if !a.bandwidth_group.is_empty() && !bandwidth_group_ok(hw, &a.bandwidth_group, BandwidthGroupType::Network) {
            c.err(format!("{ap}.bandwidth_group"), format!("no network bandwidth group '{}'", a.bandwidth_group));
        }
        if a.boot_priority > 4 {
            c.err(format!("{ap}.boot_priority"), "must be 0..=4");
        }
        let mut names = HashSet::new();
        for (j, r) in a.nat.port_forwards.iter().enumerate() {
            if r.name.is_empty() || !names.insert(&r.name) {
                c.err(format!("{ap}.nat.port_forwards[{j}].name"), "must be non-empty and unique");
            }
            if r.name.contains(',') {
                c.err(format!("{ap}.nat.port_forwards[{j}].name"), "must not contain ','");
            }
        }
    }
    if host_only > MAX_HOST_ONLY_ADAPTERS {
        c.err(format!("{p}.network_adapters"), format!("at most {MAX_HOST_ONLY_ADAPTERS} host-only adapters"));
    }
}

fn validate_media(c: &mut Ctx, p: &str, hds: &[Medium], dvds: &[Medium], fds: &[Medium]) {
    let mut ids = HashSet::new();
    for (list, name) in [(hds, "hard_disks"), (dvds, "dvd_images"), (fds, "floppy_images")] {
        for (i, m) in list.iter().enumerate() {
            let mp = format!("{p}.{name}[{i}]");
            if m.depth() > MEDIUM_DEPTH_MAX {
                c.err(mp.clone(), format!("medium tree deeper than {MEDIUM_DEPTH_MAX}"));
            }
            if name != "hard_disks" && !m.children.is_empty() {
                c.err(mp.clone(), "only hard disks can have children");
            }
            m.for_each(&mut |x| {
                if x.uuid.is_nil() {
                    c.err(mp.clone(), "medium with nil UUID");
                }
                if !ids.insert(x.uuid) {
                    c.err(mp.clone(), format!("duplicate medium {}", x.uuid));
                }
                if x.location.is_empty() {
                    c.err(mp.clone(), format!("medium {} has no location", x.uuid));
                }
            });
        }
    }
}

pub fn validate_global(g: &GlobalConfig) -> Result<(), ValidationError> {
    let mut c = Ctx { issues: Vec::new() };
    let mut ids = HashSet::new();
    for (i, m) in g.machines.iter().enumerate() {
        if !ids.insert(m.uuid) {
            c.err(format!("machines[{i}]"), format!("machine {} registered twice", m.uuid));
        }
        if m.settings_file.is_empty() {
            c.err(format!("machines[{i}].settings_file"), "must not be empty");
        }
    }
    validate_media(&mut c, "media", &g.media.hard_disks, &g.media.dvd_images, &g.media.floppy_images);
    let mut names = HashSet::new();
    for (i, n) in g.nat_networks.iter().enumerate() {
        if n.name.is_empty() || !names.insert(&n.name) {
            c.err(format!("nat_networks[{i}].name"), "must be non-empty and unique");
        }
    }
    names.clear();
    for (i, d) in g.dhcp_servers.iter().enumerate() {
        if d.network_name.is_empty() || !names.insert(&d.network_name) {
            c.err(format!("dhcp_servers[{i}].network_name"), "must be non-empty and unique");
        }
    }
    names.clear();
    for (i, h) in g.host_only_networks.iter().enumerate() {
        if h.name.is_empty() || !names.insert(&h.name) {
            c.err(format!("host_only_networks[{i}].name"), "must be non-empty and unique");
        }
    }
    c.finish()
}

/// `YYYY-MM-DDTHH:MM:SSZ`, the only form VirtualBox writes.
pub fn is_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 20 || b[19] != b'Z' {
        return false;
    }
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    digits.iter().all(|&i| b[i].is_ascii_digit())
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
}
