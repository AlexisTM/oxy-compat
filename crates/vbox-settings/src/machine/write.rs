// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Model to `.vbox` machine XML at a given settings version, following
//! MachineConfigFile::buildMachineXML. Values at the version's defaults are
//! left out the way VirtualBox leaves them out.

use vbox_model::enums::*;
use vbox_model::hardware::*;
use vbox_model::network::{NetworkAdapter, PortForward};
use vbox_model::storage::StorageController;
use vbox_model::{Machine, Snapshot};

use super::read::default_codec;
use super::PROFILE_KEY;
use crate::attr::{b, fmt_uuid};
use crate::media;
use crate::version::SettingsVersion as V;
use crate::xml::Element;

/// Options for building the Machine element.
#[derive(Clone, Copy)]
pub(crate) struct BuildOpts {
    pub include_snapshots: bool,
    pub media_registry: bool,
    pub suppress_state: bool,
    pub skip_removable_media: bool,
}

impl BuildOpts {
    pub const FILE: BuildOpts =
        BuildOpts { include_snapshots: true, media_registry: true, suppress_state: false, skip_removable_media: false };
    pub const OVF: BuildOpts =
        BuildOpts { include_snapshots: false, media_registry: false, suppress_state: true, skip_removable_media: true };
}

fn hex(v: u32) -> String {
    format!("0x{v:X}")
}

pub(crate) fn build_machine(m: &Machine, sv: V, opts: BuildOpts) -> Element {
    let mut e = Element::new("Machine");
    e.set_attr("uuid", fmt_uuid(&m.uuid));
    e.set_attr("name", m.name.clone());
    if m.directory_includes_uuid {
        e.set_attr("directoryIncludesUUID", "true");
    }
    if !m.name_sync {
        e.set_attr("nameSync", "false");
    }
    if !m.description.is_empty() {
        e.push(Element::new("Description")).push_text(m.description.clone());
    }
    e.set_attr("OSType", m.os_type.clone());
    if sv >= V::V1_19 {
        let k = &m.encryption;
        for (name, v) in [
            ("stateKeyId", &k.state_key_id),
            ("stateKeyStore", &k.state_key_store),
            ("logKeyId", &k.log_key_id),
            ("logKeyStore", &k.log_key_store),
        ] {
            if !v.is_empty() {
                e.set_attr(name, v.clone());
            }
        }
    }
    if !m.state_file.is_empty() && !opts.suppress_state {
        e.set_attr("stateFile", m.state_file.clone());
    }
    if opts.include_snapshots
        && let Some(cur) = m.current_snapshot.filter(|_| m.snapshot.is_some()) {
            e.set_attr("currentSnapshot", fmt_uuid(&cur));
        }
    if !m.snapshot_folder.is_empty() {
        e.set_attr("snapshotFolder", m.snapshot_folder.clone());
    }
    if !m.current_state_modified {
        e.set_attr("currentStateModified", "false");
    }
    if !m.last_state_change.is_empty() {
        e.set_attr("lastStateChange", m.last_state_change.clone());
    }
    if matches!(m.state, MachineState::Aborted | MachineState::AbortedSaved) {
        e.set_attr("aborted", "true");
    }

    if opts.media_registry && sv >= V::V1_11
        && let Some(r) = media::build_registry(&m.media) {
            e.push(r);
        }

    let mut extra = m.extra_data.clone();
    if m.profile != HardwareProfile::Compat {
        extra.insert(PROFILE_KEY.to_string(), m.profile.as_str().to_string());
    }
    super::hardware_extra(&m.hardware, None, &mut extra);
    if opts.include_snapshots
        && let Some(s) = m.snapshot.as_deref()
    {
        super::snapshot_hardware_extra(s, &mut extra);
    }
    if !extra.is_empty() {
        let x = e.push(Element::new("ExtraData"));
        for (k, v) in &extra {
            x.push(Element::new("ExtraDataItem").with_attr("name", k.clone()).with_attr("value", v.clone()));
        }
    }

    if opts.include_snapshots
        && let Some(s) = m.snapshot.as_deref() {
            e.push(build_snapshot_tree(s, sv));
        }

    build_hardware_into(&mut e, &m.hardware, sv, opts.skip_removable_media);
    build_autostart(&mut e, &m.autostart, sv);

    if sv >= V::V1_13 && !(m.groups.is_empty() || (m.groups.len() == 1 && m.groups[0] == "/")) {
        let g = e.push(Element::new("Groups"));
        for name in &m.groups {
            g.push(Element::new("Group").with_attr("name", name.clone()));
        }
    }

    if sv >= V::V1_20 {
        e.push(build_platform_element(&m.hardware, sv));
    }
    e
}

/// MachineConfigFile::buildAutostartXML: nothing before 1.13 or at defaults.
fn build_autostart(parent: &mut Element, a: &vbox_model::machine::Autostart, sv: V) {
    if sv < V::V1_13 || a.is_default() {
        return;
    }
    let e = parent.push(Element::new("Autostart"));
    e.set_attr("enabled", b(a.enabled));
    e.set_attr("delay", a.delay.to_string());
    e.set_attr("autostop", a.autostop.as_str());
}

/// Snapshot tree, iteratively: trees may be up to 250 levels deep.
fn build_snapshot_tree(root: &Snapshot, sv: V) -> Element {
    fn one(s: &Snapshot, sv: V) -> Element {
        let mut e = Element::new("Snapshot");
        e.set_attr("uuid", fmt_uuid(&s.uuid));
        e.set_attr("name", s.name.clone());
        e.set_attr("timeStamp", s.timestamp.clone());
        if !s.state_file.is_empty() {
            e.set_attr("stateFile", s.state_file.clone());
        }
        if !s.description.is_empty() {
            e.push(Element::new("Description")).push_text(s.description.clone());
        }
        build_hardware_into(&mut e, &s.hardware, sv, false);
        build_autostart(&mut e, &s.autostart, sv);
        if sv >= V::V1_20 {
            e.push(build_platform_element(&s.hardware, sv));
        }
        e
    }
    // Build bottom-up: post-order over an explicit stack.
    let mut stack: Vec<(&Snapshot, bool)> = vec![(root, false)];
    let mut done: Vec<Element> = Vec::new();
    while let Some((s, expanded)) = stack.pop() {
        if !expanded {
            stack.push((s, true));
            for c in s.children.iter().rev() {
                stack.push((c, false));
            }
        } else {
            let mut e = one(s, sv);
            if !s.children.is_empty() {
                let kids = done.split_off(done.len() - s.children.len());
                let list = e.push(Element::new("Snapshots"));
                for k in kids {
                    list.push(k);
                }
            }
            done.push(e);
        }
    }
    done.pop().expect("root built")
}

/// Appends `<Hardware>` (and, before 1.17, the sibling `<StorageControllers>`)
/// to `parent`.
fn build_hardware_into(parent: &mut Element, hw: &Hardware, sv: V, skip_removable: bool) {
    let mut h = Element::new("Hardware");
    let default_version = if sv < V::V1_7 { "1" } else { "2" };
    if sv >= V::V1_4 && hw.version != default_version {
        h.set_attr("version", hw.version.clone());
    }
    if sv >= V::V1_9
        && let Some(u) = hw.hardware_uuid.filter(|u| !u.is_nil()) {
            h.set_attr("uuid", fmt_uuid(&u));
        }

    let mem = h.push(Element::new("Memory").with_attr("RAMSize", hw.memory.size_mb.to_string()));
    if sv >= V::V1_10 && hw.memory.page_fusion {
        mem.set_attr("PageFusion", "true");
    }

    if sv >= V::V1_10 && (hw.hid.pointing != PointingHidType::Ps2Mouse || hw.hid.keyboard != KeyboardHidType::Ps2Keyboard) {
        let hid = h.push(Element::new("HID"));
        if hw.hid.pointing != PointingHidType::Ps2Mouse {
            hid.set_attr("Pointing", hw.hid.pointing.as_str());
        }
        if hw.hid.keyboard != KeyboardHidType::Ps2Keyboard {
            hid.set_attr("Keyboard", hw.hid.keyboard.as_str());
        }
    }

    let paravirt_default = if sv >= V::V1_16 { ParavirtProvider::Default } else { ParavirtProvider::Legacy };
    if sv >= V::V1_15 && !(hw.paravirt.provider == paravirt_default && hw.paravirt.debug.is_empty()) {
        let p = h.push(Element::new("Paravirt").with_attr("provider", hw.paravirt.provider.as_str()));
        if sv >= V::V1_16 && !hw.paravirt.debug.is_empty() {
            p.set_attr("debug", hw.paravirt.debug.clone());
        }
    }

    if !boot_order_is_default(&hw.boot_order) {
        let boot = h.push(Element::new("Boot"));
        for (i, d) in hw.boot_order.iter().enumerate() {
            boot.push(Element::new("Order").with_attr("position", (i + 1).to_string()).with_attr("device", d.as_str()));
        }
    }

    let d = &hw.display;
    let display_default = d.controller == GraphicsControllerType::VBoxVga
        && d.vram_mb == 8
        && d.monitors <= 1
        && !d.accelerate_3d
        && !d.accelerate_2d_video;
    if !display_default {
        let de = h.push(Element::new("Display"));
        if d.controller != GraphicsControllerType::VBoxVga {
            de.set_attr("controller", d.controller.as_str());
        }
        if d.vram_mb != 8 {
            de.set_attr("VRAMSize", d.vram_mb.to_string());
        }
        if d.monitors > 1 {
            de.set_attr("monitorCount", d.monitors.to_string());
        }
        if d.accelerate_3d {
            de.set_attr("accelerate3D", "true");
        }
        if sv >= V::V1_8 && d.accelerate_2d_video {
            de.set_attr("accelerate2DVideo", "true");
        }
    }

    build_vrde(&mut h, &hw.vrde, sv);
    build_firmware(&mut h, hw, sv);

    if sv < V::V1_9 {
        build_drives_pre1_9(&mut h, &hw.storage_controllers);
    }
    build_usb(&mut h, &hw.usb, sv);
    build_network(&mut h, &hw.network_adapters, sv);

    if !hw.serial_ports.is_empty() {
        let ports = h.push(Element::new("UART"));
        for p in &hw.serial_ports {
            let pe = ports.push(Element::new("Port"));
            pe.set_attr("slot", p.slot.to_string());
            pe.set_attr("enabled", b(p.enabled));
            pe.set_attr(if sv >= V::V1_20 { "IOAddress" } else { "IOBase" }, hex(p.io_address));
            pe.set_attr("IRQ", p.irq.to_string());
            match p.mode {
                PortMode::Tcp | PortMode::HostPipe => {
                    pe.set_attr("server", b(p.server));
                    pe.set_attr("path", p.path.clone());
                }
                PortMode::HostDevice | PortMode::RawFile => {
                    pe.set_attr("path", p.path.clone());
                }
                PortMode::Disconnected => {}
            }
            pe.set_attr("hostMode", p.mode.as_str());
            if sv >= V::V1_17 && p.uart != UartType::U16550A {
                pe.set_attr("uartType", p.uart.as_str());
            }
        }
    }
    if !hw.parallel_ports.is_empty() {
        let ports = h.push(Element::new("LPT"));
        for p in &hw.parallel_ports {
            let pe = ports.push(Element::new("Port"));
            pe.set_attr("slot", p.slot.to_string());
            pe.set_attr("enabled", b(p.enabled));
            pe.set_attr("IOBase", hex(p.io_base));
            pe.set_attr("IRQ", p.irq.to_string());
            if !p.path.is_empty() {
                pe.set_attr("path", p.path.clone());
            }
        }
    }

    build_audio(&mut h, &hw.audio, sv);

    if !hw.shared_folders.is_empty() {
        let sfs = h.push(Element::new("SharedFolders"));
        for f in &hw.shared_folders {
            let fe = sfs.push(Element::new("SharedFolder"));
            fe.set_attr("name", f.name.clone());
            fe.set_attr("hostPath", f.host_path.clone());
            fe.set_attr("writable", b(f.writable));
            fe.set_attr("autoMount", b(f.auto_mount));
            if !f.auto_mount_point.is_empty() {
                fe.set_attr("autoMountPoint", f.auto_mount_point.clone());
            }
            if let Some(p) = f.symlink_policy {
                fe.set_attr("symlinkPolicy", p.as_str());
            }
        }
    }

    let io = &hw.io;
    if sv >= V::V1_10 && !(io.cache_enabled && io.cache_size_mb == 5 && io.bandwidth_groups.is_empty()) {
        let ioe = h.push(Element::new("IO"));
        let c = ioe.push(Element::new("IoCache"));
        if !io.cache_enabled {
            c.set_attr("enabled", "false");
        }
        if io.cache_size_mb != 5 {
            c.set_attr("size", io.cache_size_mb.to_string());
        }
        if sv >= V::V1_11 && !io.bandwidth_groups.is_empty() {
            let groups = ioe.push(Element::new("BandwidthGroups"));
            for g in &io.bandwidth_groups {
                let ge = groups.push(Element::new("BandwidthGroup"));
                ge.set_attr("name", g.name.clone());
                ge.set_attr("type", g.kind.as_str());
                if sv >= V::V1_13 {
                    ge.set_attr("maxBytesPerSec", g.max_bytes_per_sec.to_string());
                } else {
                    ge.set_attr("maxMbPerSec", (g.max_bytes_per_sec / (1024 * 1024)).to_string());
                }
            }
        }
    }

    if hw.clipboard_mode != TransferMode::Disabled || hw.clipboard_file_transfers {
        let c = h.push(Element::new("Clipboard").with_attr("mode", hw.clipboard_mode.as_str()));
        if hw.clipboard_file_transfers {
            c.set_attr("fileTransfersEnabled", "true");
        }
    }
    if hw.drag_and_drop != TransferMode::Disabled {
        h.push(Element::new("DragAndDrop").with_attr("mode", hw.drag_and_drop.as_str()));
    }

    if hw.memory_balloon_mb != 0 {
        h.push(Element::new("Guest").with_attr("memoryBalloonSize", hw.memory_balloon_mb.to_string()));
    }

    if !hw.guest_properties.is_empty() {
        let gps = h.push(Element::new("GuestProperties"));
        for p in &hw.guest_properties {
            gps.push(
                Element::new("GuestProperty")
                    .with_attr("name", p.name.clone())
                    .with_attr("value", p.value.clone())
                    .with_attr("timestamp", p.timestamp.to_string())
                    .with_attr("flags", p.flags.clone()),
            );
        }
    }

    let storage = build_storage(&hw.storage_controllers, sv, skip_removable);
    if sv >= V::V1_17 {
        if let Some(s) = storage {
            h.push(s);
        }
        if sv < V::V1_20 {
            build_platform_into(&mut h, hw, sv);
        }
        parent.push(h);
    } else {
        build_platform_into(&mut h, hw, sv);
        parent.push(h);
        if let Some(s) = storage {
            parent.push(s);
        }
    }
}

fn boot_order_is_default(order: &[BootDevice]) -> bool {
    order == [BootDevice::Floppy, BootDevice::Dvd, BootDevice::HardDisk, BootDevice::None]
        || order == [BootDevice::Floppy, BootDevice::Dvd, BootDevice::HardDisk]
}

fn build_vrde(h: &mut Element, v: &Vrde, sv: V) {
    let enabled_default = if sv < V::V1_16 { v.enabled } else { !v.enabled };
    let is_default = enabled_default
        && v.auth_type == AuthType::Null
        && (v.auth_timeout_ms == 5000 || v.auth_timeout_ms == 0)
        && v.auth_library.is_empty()
        && !v.allow_multi_connection
        && !v.reuse_single_connection
        && v.ext_pack.is_empty()
        && v.properties.is_empty();
    if is_default {
        return;
    }
    let r = h.push(Element::new("RemoteDisplay"));
    if if sv < V::V1_16 { !v.enabled } else { v.enabled } {
        r.set_attr("enabled", b(v.enabled));
    }
    if sv < V::V1_11 {
        // VirtualBox writes 3389 when unset; leaving it out reads back the same.
        if let Some(p) = v.properties.get("TCP/Ports").filter(|p| !p.is_empty()) {
            r.set_attr("port", p.clone());
        }
        if let Some(a) = v.properties.get("TCP/Address").filter(|a| !a.is_empty()) {
            r.set_attr("netAddress", a.clone());
        }
    }
    if v.auth_type != AuthType::Null {
        r.set_attr("authType", v.auth_type.as_str());
    }
    if v.auth_timeout_ms != 0 && v.auth_timeout_ms != 5000 {
        r.set_attr("authTimeout", v.auth_timeout_ms.to_string());
    }
    if v.allow_multi_connection {
        r.set_attr("allowMultiConnection", "true");
    }
    if v.reuse_single_connection {
        r.set_attr("reuseSingleConnection", "true");
    }
    let has_vc = v.properties.contains_key("VideoChannel/Enabled") || v.properties.contains_key("VideoChannel/Quality");
    if sv == V::V1_10 && has_vc {
        let en = v.properties.get("VideoChannel/Enabled").is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1");
        let q: u32 = v.properties.get("VideoChannel/Quality").and_then(|s| s.parse().ok()).unwrap_or(0);
        let q = if q == 0 { 75 } else { q.clamp(10, 100) };
        r.push(Element::new("VideoChannel").with_attr("enabled", b(en)).with_attr("quality", q.to_string()));
    }
    if sv >= V::V1_11 {
        if !v.auth_library.is_empty() {
            r.set_attr("authLibrary", v.auth_library.clone());
        }
        if !v.ext_pack.is_empty() {
            r.set_attr("VRDEExtPack", v.ext_pack.clone());
        }
        if !v.properties.is_empty() {
            let props = r.push(Element::new("VRDEProperties"));
            for (k, val) in &v.properties {
                props.push(Element::new("Property").with_attr("name", k.clone()).with_attr("value", val.clone()));
            }
        }
    }
}

fn build_firmware(h: &mut Element, hw: &Hardware, sv: V) {
    let f = &hw.firmware;
    let default_kind = if hw.platform.architecture == PlatformArchitecture::Arm { FirmwareType::Efi64 } else { FirmwareType::Bios };
    let is_default = f.kind == default_kind
        && f.acpi
        && !f.ioapic
        && f.logo_fade_in
        && f.logo_fade_out
        && !f.pxe_debug
        && f.smbios_uuid_little_endian
        && f.auto_serial_number
        && f.logo_display_time_ms == 0
        && f.boot_menu == BootMenuMode::MessageAndMenu
        && f.apic_mode == ApicMode::Apic
        && f.time_offset_ms == 0
        && f.logo_image_path.is_empty()
        && f.nvram_path.is_empty();
    if is_default {
        return;
    }
    // Absent <BIOS> reads back as SMBIOS LE and serial generation on, so
    // that is the omittable state.
    let mut fw = Element::new("Firmware");
    if sv >= V::V1_9 && f.kind != FirmwareType::Bios {
        fw.set_attr("type", f.kind.as_str());
    }
    let mut s = if sv >= V::V1_20 { fw } else { h.push(fw); Element::new("BIOS") };
    if !f.acpi {
        s.push(Element::new("ACPI").with_attr("enabled", "false"));
    }
    if f.ioapic {
        s.push(Element::new("IOAPIC").with_attr("enabled", "true"));
    }
    if f.apic_mode != ApicMode::Apic {
        s.push(Element::new("APIC").with_attr("mode", f.apic_mode.as_str()));
    }
    if !f.logo_fade_in || !f.logo_fade_out || f.logo_display_time_ms != 0 || !f.logo_image_path.is_empty() {
        let l = s.push(
            Element::new("Logo")
                .with_attr("fadeIn", b(f.logo_fade_in))
                .with_attr("fadeOut", b(f.logo_fade_out))
                .with_attr("displayTime", f.logo_display_time_ms.to_string()),
        );
        if !f.logo_image_path.is_empty() {
            l.set_attr("imagePath", f.logo_image_path.clone());
        }
    }
    if f.boot_menu != BootMenuMode::MessageAndMenu {
        s.push(Element::new("BootMenu").with_attr("mode", f.boot_menu.as_str()));
    }
    if f.time_offset_ms != 0 {
        s.push(Element::new("TimeOffset").with_attr("value", f.time_offset_ms.to_string()));
    }
    if f.pxe_debug {
        s.push(Element::new("PXEDebug").with_attr("enabled", "true"));
    }
    if !f.nvram_path.is_empty() {
        let n = s.push(Element::new("NVRAM").with_attr("path", f.nvram_path.clone()));
        if !f.nvram_key_id.is_empty() {
            n.set_attr("keyId", f.nvram_key_id.clone());
        }
        if !f.nvram_key_store.is_empty() {
            n.set_attr("keyStore", f.nvram_key_store.clone());
        }
    }
    if f.smbios_uuid_little_endian {
        s.push(Element::new("SmbiosUuidLittleEndian").with_attr("enabled", "true"));
    }
    if f.auto_serial_number {
        s.push(Element::new("AutoSerialNumGen").with_attr("enabled", "true"));
    }
    h.push(s);
}

fn build_drives_pre1_9(h: &mut Element, ctrls: &[StorageController]) {
    let mut dvd = Element::new("DVDDrive");
    let mut floppy = Element::new("FloppyDrive");
    let mut floppies = 0;
    for sc in ctrls {
        match sc.bus() {
            StorageBus::Ide => {
                if let Some(a) = sc.attachments.iter().find(|a| a.kind == DeviceType::Dvd) {
                    dvd.set_attr("passthrough", b(a.passthrough));
                    if a.temp_eject {
                        dvd.set_attr("tempeject", "true");
                    }
                    if let Some(u) = a.medium {
                        dvd.push(Element::new("Image").with_attr("uuid", fmt_uuid(&u)));
                    } else if !a.host_drive.is_empty() {
                        dvd.push(Element::new("HostDrive").with_attr("src", a.host_drive.clone()));
                    }
                }
            }
            StorageBus::Floppy => {
                if let Some(a) = sc.attachments.first() {
                    floppy.set_attr("enabled", "true");
                    if let Some(u) = a.medium {
                        floppy.push(Element::new("Image").with_attr("uuid", fmt_uuid(&u)));
                    } else if !a.host_drive.is_empty() {
                        floppy.push(Element::new("HostDrive").with_attr("src", a.host_drive.clone()));
                    }
                }
                floppies += sc.attachments.len();
            }
            _ => {}
        }
    }
    if floppies == 0 {
        floppy.set_attr("enabled", "false");
    }
    h.push(dvd);
    h.push(floppy);
}

fn build_usb(h: &mut Element, usb: &Usb, sv: V) {
    if sv < V::V1_14 {
        let ohci = usb.controllers.iter().any(|c| c.kind == UsbControllerType::Ohci);
        let ehci = usb.controllers.iter().any(|c| c.kind == UsbControllerType::Ehci);
        let u = h.push(Element::new("USBController").with_attr("enabled", b(ohci)).with_attr("enabledEhci", b(ehci)));
        build_usb_filters(u, &usb.device_filters, false);
        return;
    }
    if usb.controllers.is_empty() && usb.device_filters.is_empty() {
        return;
    }
    let u = h.push(Element::new("USB"));
    if !usb.controllers.is_empty() {
        let cs = u.push(Element::new("Controllers"));
        for c in &usb.controllers {
            cs.push(Element::new("Controller").with_attr("name", c.name.clone()).with_attr("type", c.kind.as_str()));
        }
    }
    if !usb.device_filters.is_empty() {
        build_usb_filters(u.push(Element::new("DeviceFilters")), &usb.device_filters, false);
    }
}

pub(crate) fn build_usb_filters(parent: &mut Element, filters: &[UsbDeviceFilter], host_mode: bool) {
    for f in filters {
        let e = parent.push(Element::new("DeviceFilter"));
        e.set_attr("name", f.name.clone());
        e.set_attr("active", b(f.active));
        for (k, v) in [
            ("vendorId", &f.vendor_id),
            ("productId", &f.product_id),
            ("revision", &f.revision),
            ("manufacturer", &f.manufacturer),
            ("product", &f.product),
            ("serialNumber", &f.serial_number),
            ("port", &f.port),
        ] {
            if !v.is_empty() {
                e.set_attr(k, v.clone());
            }
        }
        if host_mode {
            let action = f.action.unwrap_or(UsbFilterAction::Hold);
            e.set_attr("action", action.as_str());
        } else {
            if !f.remote.is_empty() {
                e.set_attr("remote", f.remote.clone());
            }
            if f.masked_interfaces != 0 {
                e.set_attr("maskedInterfaces", f.masked_interfaces.to_string());
            }
        }
    }
}

pub(crate) fn nat_is_default(n: &vbox_model::Nat, sv: V) -> bool {
    let lh_default = if sv < V::V1_19 { n.localhost_reachable } else { !n.localhost_reachable };
    n.network.is_empty()
        && n.bind_ip.is_empty()
        && n.mtu == 0
        && n.sock_rcv == 0
        && n.sock_snd == 0
        && n.tcp_rcv == 0
        && n.tcp_snd == 0
        && n.dns_pass_domain
        && !n.dns_proxy
        && !n.dns_use_host_resolver
        && !n.alias_log
        && !n.alias_proxy_only
        && !n.alias_use_same_ports
        && n.tftp_prefix.is_empty()
        && n.tftp_boot_file.is_empty()
        && n.tftp_next_server.is_empty()
        && n.port_forwards.is_empty()
        && lh_default
        && !n.forward_broadcast
        && !n.enable_tftp
}

fn generic_is_default(a: &NetworkAdapter) -> bool {
    a.generic_driver.is_empty() && a.generic_properties.is_empty()
}

/// Unlike VirtualBox, adapters at their defaults are still written when the
/// model lists them, so the model's slot list survives a round trip.
fn build_network(h: &mut Element, adapters: &[NetworkAdapter], sv: V) {
    if adapters.is_empty() {
        return;
    }
    let net = h.push(Element::new("Network"));
    for a in adapters {
        let e = net.push(Element::new("Adapter"));
        e.set_attr("slot", a.slot.to_string());
        if a.enabled {
            e.set_attr("enabled", "true");
        }
        if !a.mac_address.is_empty() {
            e.set_attr("MACAddress", a.mac_address.clone());
        }
        if (sv >= V::V1_16 && !a.cable_connected) || (sv < V::V1_16 && a.cable_connected) {
            e.set_attr("cable", b(a.cable_connected));
        }
        if a.line_speed_kbps != 0 {
            e.set_attr("speed", a.line_speed_kbps.to_string());
        }
        if a.boot_priority != 0 {
            e.set_attr("bootPriority", a.boot_priority.to_string());
        }
        if a.trace_enabled || !a.trace_file.is_empty() {
            e.set_attr("trace", b(a.trace_enabled));
            e.set_attr("tracefile", a.trace_file.clone());
        }
        if !a.bandwidth_group.is_empty() {
            e.set_attr("bandwidthGroup", a.bandwidth_group.clone());
        }
        if a.promisc_policy != PromiscModePolicy::Deny {
            e.set_attr("promiscuousModePolicy", a.promisc_policy.as_str());
        }
        let default_kind = if sv >= V::V1_16 { NetworkAdapterType::Am79C973 } else { NetworkAdapterType::Am79C970A };
        if a.kind != default_kind {
            e.set_attr("type", a.kind.as_str());
        }
        if sv < V::V1_10 {
            match a.attachment {
                NetworkAttachmentType::Nat => {
                    let n = e.push(Element::new("NAT"));
                    if !a.nat.network.is_empty() {
                        n.set_attr("network", a.nat.network.clone());
                    }
                }
                NetworkAttachmentType::Bridged => {
                    e.push(Element::new("BridgedInterface").with_attr("name", a.bridged_interface.clone()));
                }
                NetworkAttachmentType::Internal => {
                    e.push(Element::new("InternalNetwork").with_attr("name", a.internal_network.clone()));
                }
                NetworkAttachmentType::HostOnly => {
                    e.push(Element::new("HostOnlyInterface").with_attr("name", a.host_only_interface.clone()));
                }
                _ => {}
            }
            continue;
        }
        const MODES: [NetworkAttachmentType; 8] = [
            NetworkAttachmentType::Nat,
            NetworkAttachmentType::Bridged,
            NetworkAttachmentType::Internal,
            NetworkAttachmentType::HostOnly,
            NetworkAttachmentType::Generic,
            NetworkAttachmentType::NatNetwork,
            NetworkAttachmentType::Cloud,
            NetworkAttachmentType::HostOnlyNetwork,
        ];
        let mut disabled = Element::new("DisabledModes");
        for m in MODES {
            if m != a.attachment {
                build_mode(m, false, &mut disabled, a, sv);
            }
        }
        if !disabled.children.is_empty() {
            e.push(disabled);
        }
        build_mode(a.attachment, true, e, a, sv);
    }
}

fn build_mode(mode: NetworkAttachmentType, active: bool, parent: &mut Element, a: &NetworkAdapter, sv: V) {
    let named = |parent: &mut Element, el: &str, name: &str| {
        if active || !name.is_empty() {
            let e = parent.push(Element::new(el));
            if !name.is_empty() {
                e.set_attr("name", name.to_string());
            }
        }
    };
    match mode {
        NetworkAttachmentType::Nat => {
            let n = &a.nat;
            let default = nat_is_default(n, sv);
            if !(active || !default) {
                return;
            }
            let e = parent.push(Element::new("NAT"));
            if default {
                return;
            }
            for (k, v) in [("network", &n.network), ("hostip", &n.bind_ip)] {
                if !v.is_empty() {
                    e.set_attr(k, v.clone());
                }
            }
            for (k, v) in [("mtu", n.mtu), ("sockrcv", n.sock_rcv), ("socksnd", n.sock_snd), ("tcprcv", n.tcp_rcv), ("tcpsnd", n.tcp_snd)] {
                if v != 0 {
                    e.set_attr(k, v.to_string());
                }
            }
            let lh_default = if sv < V::V1_19 { n.localhost_reachable } else { !n.localhost_reachable };
            if !lh_default {
                e.set_attr("localhost-reachable", b(n.localhost_reachable));
            }
            if n.forward_broadcast {
                e.set_attr("forward-broadcast", "true");
            }
            if n.enable_tftp {
                e.set_attr("enable-tftp", "true");
            }
            if !(n.dns_pass_domain && !n.dns_proxy && !n.dns_use_host_resolver) {
                let d = e.push(Element::new("DNS"));
                if !n.dns_pass_domain {
                    d.set_attr("pass-domain", "false");
                }
                if n.dns_proxy {
                    d.set_attr("use-proxy", "true");
                }
                if n.dns_use_host_resolver {
                    d.set_attr("use-host-resolver", "true");
                }
            }
            if n.alias_log || n.alias_proxy_only || n.alias_use_same_ports {
                let d = e.push(Element::new("Alias"));
                if n.alias_log {
                    d.set_attr("logging", "true");
                }
                if n.alias_proxy_only {
                    d.set_attr("proxy-only", "true");
                }
                if n.alias_use_same_ports {
                    d.set_attr("use-same-ports", "true");
                }
            }
            if !(n.tftp_prefix.is_empty() && n.tftp_boot_file.is_empty() && n.tftp_next_server.is_empty()) {
                let d = e.push(Element::new("TFTP"));
                for (k, v) in [("prefix", &n.tftp_prefix), ("boot-file", &n.tftp_boot_file), ("next-server", &n.tftp_next_server)] {
                    if !v.is_empty() {
                        d.set_attr(k, v.clone());
                    }
                }
            }
            build_forwards(e, &n.port_forwards);
        }
        NetworkAttachmentType::Bridged => named(parent, "BridgedInterface", &a.bridged_interface),
        NetworkAttachmentType::Internal => named(parent, "InternalNetwork", &a.internal_network),
        NetworkAttachmentType::HostOnly => named(parent, "HostOnlyInterface", &a.host_only_interface),
        NetworkAttachmentType::HostOnlyNetwork => named(parent, "HostOnlyNetwork", &a.host_only_network),
        NetworkAttachmentType::NatNetwork => named(parent, "NATNetwork", &a.nat_network),
        NetworkAttachmentType::Cloud => named(parent, "CloudNetwork", &a.cloud_network),
        NetworkAttachmentType::Generic => {
            if active || !generic_is_default(a) {
                let e = parent.push(Element::new("GenericInterface"));
                if !generic_is_default(a) {
                    e.set_attr("driver", a.generic_driver.clone());
                    for (k, v) in &a.generic_properties {
                        e.push(Element::new("Property").with_attr("name", k.clone()).with_attr("value", v.clone()));
                    }
                }
            }
        }
        NetworkAttachmentType::Null => {}
    }
}

/// Rules in name order, as VirtualBox's rule map iterates them.
pub(crate) fn build_forwards(parent: &mut Element, rules: &[PortForward]) {
    let mut sorted: Vec<&PortForward> = rules.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    for r in sorted {
        let e = parent.push(Element::new("Forwarding"));
        if !r.name.is_empty() {
            e.set_attr("name", r.name.clone());
        }
        e.set_attr("proto", r.protocol.as_number().to_string());
        if !r.host_ip.is_empty() {
            e.set_attr("hostip", r.host_ip.clone());
        }
        if r.host_port != 0 {
            e.set_attr("hostport", r.host_port.to_string());
        }
        if !r.guest_ip.is_empty() {
            e.set_attr("guestip", r.guest_ip.clone());
        }
        if r.guest_port != 0 {
            e.set_attr("guestport", r.guest_port.to_string());
        }
    }
}

fn build_audio(h: &mut Element, a: &Audio, sv: V) {
    // Always written, so the host driver is never re-detected silently.
    let e = h.push(Element::new("AudioAdapter"));
    let controller = match a.controller {
        AudioControllerType::VirtioSound if sv >= V::V1_20 => Some("Virtio-Sound"),
        AudioControllerType::Sb16 => Some("SB16"),
        AudioControllerType::Hda if sv >= V::V1_11 => Some("HDA"),
        _ => None,
    };
    if let Some(c) = controller {
        e.set_attr("controller", c);
    }
    if a.codec != default_codec(a.controller) {
        e.set_attr("codec", a.codec.as_str());
    }
    let mut driver = a.driver;
    if driver == AudioDriverType::Default {
        e.set_attr("useDefault", "true");
        // Older VirtualBox needs a concrete driver: the Linux host default.
        driver = AudioDriverType::Pulse;
    }
    e.set_attr("driver", driver.as_str());
    if a.enabled || sv < V::V1_16 {
        e.set_attr("enabled", b(a.enabled));
    }
    if (sv <= V::V1_16 && !a.enabled_in) || (sv > V::V1_16 && a.enabled_in) {
        e.set_attr("enabledIn", b(a.enabled_in));
    }
    if (sv <= V::V1_16 && !a.enabled_out) || (sv > V::V1_16 && a.enabled_out) {
        e.set_attr("enabledOut", b(a.enabled_out));
    }
    if sv >= V::V1_15 {
        for (k, v) in &a.properties {
            e.push(Element::new("Property").with_attr("name", k.clone()).with_attr("value", v.clone()));
        }
    }
}

fn build_storage(ctrls: &[StorageController], sv: V, skip_removable: bool) -> Option<Element> {
    if ctrls.is_empty() {
        return None;
    }
    let mut list = Element::new("StorageControllers");
    for sc in ctrls {
        if sv < V::V1_9 && sc.kind == StorageControllerType::I82078 {
            continue;
        }
        let e = list.push(Element::new("StorageController"));
        e.set_attr("name", sc.name.clone());
        e.set_attr("type", sc.kind.as_str());
        e.set_attr("PortCount", sc.port_count.to_string());
        if sv >= V::V1_9 && sc.instance != 0 {
            e.set_attr("Instance", sc.instance.to_string());
        }
        if sv >= V::V1_10 {
            e.set_attr("useHostIOCache", b(sc.use_host_io_cache));
        }
        if sv >= V::V1_11 {
            e.set_attr("Bootable", b(sc.bootable));
        }
        if sc.kind == StorageControllerType::IntelAhci {
            e.set_attr("IDE0MasterEmulationPort", "0");
            e.set_attr("IDE0SlaveEmulationPort", "1");
            e.set_attr("IDE1MasterEmulationPort", "2");
            e.set_attr("IDE1SlaveEmulationPort", "3");
        }
        for a in &sc.attachments {
            if a.kind == DeviceType::Dvd && sv < V::V1_9 {
                continue;
            }
            let d = e.push(Element::new("AttachedDevice"));
            match a.kind {
                DeviceType::HardDisk => {
                    if a.non_rotational {
                        d.set_attr("nonrotational", "true");
                    }
                    if a.discard {
                        d.set_attr("discard", "true");
                    }
                }
                DeviceType::Dvd => {
                    d.set_attr("passthrough", b(a.passthrough));
                    if a.temp_eject {
                        d.set_attr("tempeject", "true");
                    }
                }
                DeviceType::Floppy => {}
            }
            d.set_attr("type", a.kind.as_str());
            if sv >= V::V1_15 {
                d.set_attr("hotpluggable", b(a.hot_pluggable));
            }
            d.set_attr("port", a.port.to_string());
            d.set_attr("device", a.device.to_string());
            if !a.bandwidth_group.is_empty() {
                d.set_attr("bandwidthGroup", a.bandwidth_group.clone());
            }
            match a.medium {
                Some(u) if a.kind == DeviceType::HardDisk || !skip_removable => {
                    d.push(Element::new("Image").with_attr("uuid", fmt_uuid(&u)));
                }
                _ => {
                    if sv >= V::V1_9 && !a.host_drive.is_empty() {
                        d.push(Element::new("HostDrive").with_attr("src", a.host_drive.clone()));
                    }
                }
            }
        }
    }
    Some(list)
}

/// Settings >= 1.20: a separate `<Platform>` element.
fn build_platform_element(hw: &Hardware, sv: V) -> Element {
    let mut p = Element::new("Platform");
    p.set_attr("architecture", hw.platform.architecture.as_str());
    build_platform_into(&mut p, hw, sv);
    p
}

/// Platform content into `target`: `<Platform>` for >= 1.20, `<Hardware>` before.
fn build_platform_into(target: &mut Element, hw: &Hardware, sv: V) {
    let plat = &hw.platform;
    if sv >= V::V1_10 && plat.rtc_use_utc {
        target.push(Element::new("RTC").with_attr("localOrUTC", "UTC"));
    }
    if sv >= V::V1_11 && plat.chipset != ChipsetType::Piix3 {
        target.push(Element::new("Chipset").with_attr("type", plat.chipset.as_str()));
    }
    if sv >= V::V1_19 && plat.iommu != IommuType::None {
        target.push(Element::new("Iommu").with_attr("type", plat.iommu.as_str()));
    }
    let cpu = &hw.cpu;
    let mut ce = Element::new("CPU");
    if cpu.count > 1 {
        ce.set_attr("count", cpu.count.to_string());
    }
    if cpu.execution_cap != 100 {
        ce.set_attr("executionCap", cpu.execution_cap.to_string());
    }
    if cpu.cpuid_portability_level != 0 {
        ce.set_attr("CpuIdPortabilityLevel", cpu.cpuid_portability_level.to_string());
    }
    if cpu.profile != "host" && !cpu.profile.is_empty() {
        ce.set_attr("CpuProfile", cpu.profile.clone());
    }
    if sv >= V::V1_10 {
        if cpu.hotplug {
            ce.set_attr("hotplug", "true");
        }
        if !cpu.attached.is_empty() {
            let t = ce.push(Element::new("CpuTree"));
            for id in &cpu.attached {
                t.push(Element::new("Cpu").with_attr("id", id.to_string()));
            }
        }
    }
    match plat.architecture {
        PlatformArchitecture::X86 => {
            if sv >= V::V1_20 {
                target.push(ce);
                let x86 = target.push(Element::new("x86"));
                let mut xcpu = Element::new("CPU");
                build_x86_cpu(&mut xcpu, &cpu.x86, sv);
                x86.push(xcpu);
                if plat.hpet {
                    x86.push(Element::new("HPET").with_attr("enabled", "true"));
                }
            } else {
                build_x86_cpu(&mut ce, &cpu.x86, sv);
                target.push(ce);
                if sv >= V::V1_10 && plat.hpet {
                    target.push(Element::new("HPET").with_attr("enabled", "true"));
                }
            }
        }
        PlatformArchitecture::Arm => {
            target.push(ce);
            let arm = target.push(Element::new("arm"));
            let acpu = arm.push(Element::new("CPU"));
            if cpu.arm.nested_hw_virt {
                acpu.push(Element::new("NestedHWVirt").with_attr("enabled", "true"));
            }
            if cpu.arm.gic_its {
                acpu.push(Element::new("GicIts").with_attr("enabled", "true"));
            }
        }
    }
}

fn build_x86_cpu(c: &mut Element, x: &CpuX86, sv: V) {
    let flag = |c: &mut Element, name: &str, v: bool| {
        c.push(Element::new(name).with_attr("enabled", b(v)));
    };
    flag(c, "HardwareVirtExLargePages", x.large_pages);
    if sv >= V::V1_9 && x.hw_virt_force {
        flag(c, "HardwareVirtForce", true);
    }
    if sv >= V::V1_9 && x.use_native_api {
        flag(c, "HardwareVirtExUseNativeApi", true);
    }
    if !x.hw_virt_ex {
        flag(c, "HardwareVirtEx", false);
    }
    if !x.nested_paging {
        flag(c, "HardwareVirtExNestedPaging", false);
    }
    if !x.vpid {
        flag(c, "HardwareVirtExVPID", false);
    }
    if !x.unrestricted_execution {
        flag(c, "HardwareVirtExUX", false);
    }
    flag(c, "PAE", x.pae);
    if sv >= V::V1_16 {
        if x.ibpb_on_vm_entry || x.ibpb_on_vm_exit {
            let e = c.push(Element::new("IBPBOn"));
            if x.ibpb_on_vm_exit {
                e.set_attr("vmexit", "true");
            }
            if x.ibpb_on_vm_entry {
                e.set_attr("vmentry", "true");
            }
        }
        if x.spec_ctrl {
            flag(c, "SpecCtrl", true);
        }
        if x.spec_ctrl_by_host {
            flag(c, "SpecCtrlByHost", true);
        }
        if !x.l1d_flush_on_sched || x.l1d_flush_on_vm_entry {
            let e = c.push(Element::new("L1DFlushOn"));
            if !x.l1d_flush_on_sched {
                e.set_attr("scheduling", "false");
            }
            if x.l1d_flush_on_vm_entry {
                e.set_attr("vmentry", "true");
            }
        }
        if !x.mds_clear_on_sched || x.mds_clear_on_vm_entry {
            let e = c.push(Element::new("MDSClearOn"));
            if !x.mds_clear_on_sched {
                e.set_attr("scheduling", "false");
            }
            if x.mds_clear_on_vm_entry {
                e.set_attr("vmentry", "true");
            }
        }
    }
    if sv >= V::V1_17 && x.nested_hw_virt {
        flag(c, "NestedHWVirt", true);
    }
    if sv >= V::V1_18 && !x.virt_vmsave_vmload {
        flag(c, "HardwareVirtExVirtVmsaveVmload", false);
    }
    if sv >= V::V1_14
        && let Some(lm) = x.long_mode {
            flag(c, "LongMode", lm);
        }
    if x.triple_fault_reset {
        flag(c, "TripleFaultReset", true);
    }
    if sv >= V::V1_14 {
        if x.x2apic {
            flag(c, "X2APIC", true);
        } else if !x.apic {
            flag(c, "APIC", false);
        }
    }
    if !x.cpuid_leaves.is_empty() {
        let t = c.push(Element::new("CpuIdTree"));
        for l in &x.cpuid_leaves {
            let e = t.push(Element::new("CpuIdLeaf").with_attr("id", l.leaf.to_string()));
            if l.subleaf != 0 {
                e.set_attr("subleaf", l.subleaf.to_string());
            }
            e.set_attr("eax", l.eax.to_string());
            e.set_attr("ebx", l.ebx.to_string());
            e.set_attr("ecx", l.ecx.to_string());
            e.set_attr("edx", l.edx.to_string());
        }
    }
}
