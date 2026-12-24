// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `.vbox` machine XML to the model, following MachineConfigFile::readMachine
//! and friends, including the pre-1.7 and pre-1.9 layouts.

use std::collections::BTreeMap;

use vbox_model::enums::*;
use vbox_model::hardware::*;
use vbox_model::network::{NetworkAdapter, PortForward};
use vbox_model::storage::{Attachment, StorageController};
use vbox_model::{ostype, Machine, Snapshot};

use super::PROFILE_KEY;
use crate::attr::Attrs;
use crate::error::{invalid, Result};
use crate::media;
use crate::version::SettingsVersion as V;
use crate::xml::Element;

pub(crate) fn read_machine(el: &Element, sv: V) -> Result<Machine> {
    let mut m = Machine {
        uuid: el.req_uuid("uuid")?,
        name: el.req_str("name")?,
        directory_includes_uuid: el.bool_or("directoryIncludesUUID", false)?,
        name_sync: el.bool_or("nameSync", true)?,
        description: el.str_or("Description", ""),
        ..Machine::default()
    };
    m.os_type = convert_os_type(&el.str_or("OSType", "Other"), sv);
    m.state_file = el.str_or("stateFile", "");
    m.encryption.state_key_id = el.str_or("stateKeyId", "");
    m.encryption.state_key_store = el.str_or("stateKeyStore", "");
    m.encryption.log_key_id = el.str_or("logKeyId", "");
    m.encryption.log_key_store = el.str_or("logKeyStore", "");
    m.current_snapshot = el.opt_uuid("currentSnapshot")?;
    m.snapshot_folder = el.str_or("snapshotFolder", "");
    m.current_state_modified = el.bool_or("currentStateModified", true)?;
    m.last_state_change = el.str_or("lastStateChange", "");
    let aborted = el.bool_or("aborted", false)?;
    m.state = match (aborted, m.state_file.is_empty()) {
        (true, false) => MachineState::AbortedSaved,
        (false, false) => MachineState::Saved,
        (true, true) => MachineState::Aborted,
        (false, true) => MachineState::PoweredOff,
    };

    let hw_el = el.child("Hardware").ok_or_else(|| invalid(&el.name, "required Hardware element is missing"))?;
    m.hardware = read_hardware_with_storage(el, hw_el, sv)?;

    for c in el.elements() {
        match c.name.as_str() {
            "ExtraData" => read_extra_data(c, &mut m.extra_data)?,
            "Description" => m.description = c.text(),
            "MediaRegistry" => m.media = media::read_registry(c, sv)?,
            "Groups" => m.groups = read_groups(c, sv)?,
            "Autostart" if sv >= V::V1_13 => m.autostart = read_autostart(c)?,
            "Snapshot" => {
                let cur = m
                    .current_snapshot
                    .ok_or_else(|| invalid(&el.name, "snapshots present but currentSnapshot attribute is missing"))?;
                let snap = read_snapshot_tree(c, sv)?;
                if snap.find(&cur).is_none() {
                    return Err(invalid(&el.name, "snapshots present but none matches currentSnapshot"));
                }
                m.snapshot = Some(Box::new(snap));
            }
            _ => {}
        }
    }
    if let Some(p) = m.extra_data.remove(PROFILE_KEY) {
        m.profile = p.parse().unwrap_or(HardwareProfile::Compat);
    }
    let mut extra = std::mem::take(&mut m.extra_data);
    super::apply_hardware_extra(&mut m.hardware, None, &mut extra);
    if let Some(s) = m.snapshot.as_deref_mut() {
        super::apply_snapshot_hardware_extra(s, &mut extra);
    }
    m.extra_data = extra;
    Ok(m)
}

fn convert_os_type(id: &str, sv: V) -> String {
    let mut id = id.to_string();
    if sv < V::V1_5
        && let Some(n) = ostype::legacy_id(&id) {
            id = n.to_string();
        }
    if sv == V::V1_20
        && let Some(base) = id.strip_suffix("_x64") {
            id = format!("{base}_64");
        }
    id
}

fn read_groups(el: &Element, sv: V) -> Result<Vec<String>> {
    if sv < V::V1_13 {
        return Ok(vec!["/".into()]);
    }
    let mut out = Vec::new();
    for g in el.children_named("Group") {
        out.push(g.req_str("name")?);
    }
    if out.is_empty() {
        out.push("/".into());
    }
    Ok(out)
}

pub(crate) fn read_extra_data(el: &Element, map: &mut BTreeMap<String, String>) -> Result<()> {
    for i in el.children_named("ExtraDataItem") {
        let (Some(n), Some(v)) = (i.attr("name"), i.attr("value")) else {
            return Err(invalid(&i.name, "required name or value attribute is missing"));
        };
        map.insert(n.to_string(), v.to_string());
    }
    Ok(())
}

/// Snapshot tree, iteratively to bound stack use (up to 250 levels).
fn read_snapshot_tree(el: &Element, sv: V) -> Result<Snapshot> {
    let max = vbox_model::validate::SNAPSHOT_DEPTH_MAX;
    // (element, depth, child index path)
    let mut root = read_snapshot_one(el, sv)?;
    let mut work: Vec<(&Element, Vec<usize>)> = vec![(el, Vec::new())];
    while let Some((e, path)) = work.pop() {
        if path.len() + 1 > max {
            return Err(invalid(&e.name, format!("maximum snapshot tree depth of {max} exceeded")));
        }
        let mut subs = e.children_named("Snapshots");
        let Some(list) = subs.next() else { continue };
        if subs.next().is_some() {
            return Err(invalid(&e.name, "just a single Snapshots element is allowed"));
        }
        let parent = path.iter().fold(&mut root, |s, &i| &mut s.children[i]);
        let base = parent.children.len();
        for (k, c) in list.children_named("Snapshot").enumerate() {
            parent.children.push(read_snapshot_one(c, sv)?);
            let mut p = path.clone();
            p.push(base + k);
            work.push((c, p));
        }
    }
    Ok(root)
}

fn read_snapshot_one(el: &Element, sv: V) -> Result<Snapshot> {
    let hw_el = el.child("Hardware").ok_or_else(|| invalid(&el.name, "required Hardware element is missing"))?;
    let mut s = Snapshot {
        uuid: el.req_uuid("uuid")?,
        name: el.req_str("name")?,
        description: el.str_or("Description", ""),
        timestamp: el.req_str("timeStamp")?,
        state_file: el.str_or("stateFile", ""),
        hardware: read_hardware_with_storage(el, hw_el, sv)?,
        children: Vec::new(),
        autostart: vbox_model::machine::Autostart::default(),
    };
    if let Some(d) = el.child("Description") {
        s.description = d.text();
    }
    if sv >= V::V1_13
        && let Some(a) = el.child("Autostart")
    {
        s.autostart = read_autostart(a)?;
    }
    Ok(s)
}

/// `<Autostart>` of a Machine or Snapshot, as MachineConfigFile::readAutostart.
fn read_autostart(el: &Element) -> Result<vbox_model::machine::Autostart> {
    let stop = el.str_or("autostop", "");
    let autostop = stop
        .parse::<vbox_model::machine::AutostopType>()
        .map_err(|_| invalid(&el.name, format!("Invalid value '{stop}' for Autostart/@autostop attribute")))?;
    Ok(vbox_model::machine::Autostart { enabled: el.bool_or("enabled", false)?, delay: el.u32_or("delay", 0)?, autostop })
}

/// Hardware plus the storage layout of the owning Machine or Snapshot.
fn read_hardware_with_storage(owner: &Element, hw_el: &Element, sv: V) -> Result<Hardware> {
    let platform_el = if sv >= V::V1_20 {
        Some(owner.child("Platform").ok_or_else(|| invalid(&owner.name, "required Platform element is missing"))?)
    } else {
        None
    };
    let mut hw = read_hardware(hw_el, platform_el, sv)?;
    if sv < V::V1_7 {
        if let Some(att) = owner.child("HardDiskAttachments") {
            read_hard_disk_attachments_pre1_7(att, &mut hw.storage_controllers)?;
        }
    } else if let Some(sc) = owner.child("StorageControllers") {
        read_storage_controllers(sc, sv, &mut hw.storage_controllers)?;
    }
    if sv < V::V1_9 {
        read_dvd_and_floppies_pre1_9(hw_el, &mut hw.storage_controllers)?;
    }
    Ok(hw)
}

fn version_defaults(sv: V) -> Hardware {
    let mut hw = Hardware { version: if sv < V::V1_7 { "1".into() } else { "2".into() }, ..Hardware::default() };
    if sv < V::V1_16 {
        hw.paravirt.provider = ParavirtProvider::Legacy;
        hw.vrde.enabled = true;
        hw.audio.enabled = true;
    }
    if sv < V::V1_17 {
        hw.audio.enabled_in = true;
        hw.audio.enabled_out = true;
    }
    hw.audio.driver = AudioDriverType::Null;
    hw
}

fn read_hardware(el: &Element, platform_el: Option<&Element>, sv: V) -> Result<Hardware> {
    let mut hw = version_defaults(sv);
    if let Some(v) = el.attr("version") {
        hw.version = v.to_string();
    }
    hw.hardware_uuid = el.opt_uuid("uuid")?;
    let mut ram: Option<u32> = None;
    let mut firmware_type_seen = false;

    for c in el.elements() {
        match c.name.as_str() {
            "Memory" => {
                ram = c.opt_u32("RAMSize")?;
                hw.memory.page_fusion = c.bool_or("PageFusion", false)?;
            }
            "HID" => {
                if let Some(k) = c.attr("Keyboard") {
                    hw.hid.keyboard = k.parse().map_err(|_| invalid("HID", format!("invalid value '{k}' in Keyboard")))?;
                }
                if let Some(p) = c.attr("Pointing") {
                    hw.hid.pointing = p.parse().map_err(|_| invalid("HID", format!("invalid value '{p}' in Pointing")))?;
                }
            }
            "Paravirt" => {
                if let Some(p) = c.opt_enum("provider")? {
                    hw.paravirt.provider = p;
                }
                hw.paravirt.debug = c.str_or("debug", "");
            }
            "Boot" => hw.boot_order = read_boot(c)?,
            "Display" => read_display(c, &mut hw.display)?,
            "RemoteDisplay" => read_vrde(c, &mut hw.vrde)?,
            "BIOS" | "Firmware" => {
                if c.name == "Firmware"
                    && let Some(t) = c.attr("type") {
                        hw.firmware.kind = t.parse().map_err(|_| invalid("Firmware", format!("invalid value '{t}' in type")))?;
                        firmware_type_seen = true;
                    }
                let settings_here = (c.name == "Firmware" && sv >= V::V1_20) || (c.name == "BIOS" && sv < V::V1_20);
                if settings_here {
                    read_firmware_settings(c, sv, &mut hw)?;
                }
            }
            "USBController" if sv <= V::V1_14 => {
                if c.bool_or("enabled", false)? {
                    hw.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
                }
                if c.bool_or("enabledEhci", false)? {
                    hw.usb.controllers.push(UsbController::new("EHCI", UsbControllerType::Ehci));
                }
                hw.usb.device_filters = read_usb_filters(c)?;
            }
            "USB" => {
                if let Some(ctrls) = c.child("Controllers") {
                    for ct in ctrls.children_named("Controller") {
                        let kind = ct
                            .opt_enum("type")?
                            .ok_or_else(|| invalid("Controller", "required attribute 'type' is missing"))?;
                        hw.usb.controllers.push(UsbController::new(ct.str_or("name", ""), kind));
                    }
                }
                if let Some(f) = c.child("DeviceFilters") {
                    hw.usb.device_filters = read_usb_filters(f)?;
                }
            }
            "SATAController" if sv < V::V1_7 => {
                if c.bool_or("enabled", false)? {
                    let mut sc = StorageController {
                        name: "SATA Controller".into(),
                        kind: StorageControllerType::IntelAhci,
                        ..StorageController::default()
                    };
                    sc.port_count = c.u32_or("PortCount", sc.port_count)?;
                    sc.use_host_io_cache = c.bool_or("useHostIOCache", true)?;
                    hw.storage_controllers.push(sc);
                }
            }
            "Network" => hw.network_adapters = read_network(c, sv)?,
            "UART" | "Uart" => hw.serial_ports = read_serial(c, sv)?,
            "LPT" | "Lpt" => hw.parallel_ports = read_parallel(c)?,
            "AudioAdapter" => read_audio(c, sv, &mut hw.audio)?,
            "SharedFolders" => hw.shared_folders = read_shared_folders(c)?,
            "Clipboard" => {
                if let Some(m) = c.opt_enum("mode")? {
                    hw.clipboard_mode = m;
                }
                hw.clipboard_file_transfers = c.bool_or("fileTransfersEnabled", false)?;
            }
            "DragAndDrop" => {
                if let Some(m) = c.opt_enum("mode")? {
                    hw.drag_and_drop = m;
                }
            }
            "Guest" => {
                hw.memory_balloon_mb = match c.opt_u32("memoryBalloonSize")? {
                    Some(v) => v,
                    None => c.u32_or("MemoryBalloonSize", 0)?,
                }
            }
            "GuestProperties" => {
                for p in c.children_named("GuestProperty") {
                    hw.guest_properties.push(GuestProperty {
                        name: p.str_or("name", ""),
                        value: p.str_or("value", ""),
                        timestamp: p.opt_u64("timestamp")?.unwrap_or(0),
                        flags: p.str_or("flags", ""),
                    });
                }
            }
            "IO" => read_io(c, &mut hw.io)?,
            "StorageControllers" => read_storage_controllers(c, sv, &mut hw.storage_controllers)?,
            _ => {}
        }
    }

    match platform_el {
        Some(p) => read_platform(p, sv, &mut hw)?,
        None => read_platform(el, sv, &mut hw)?,
    }
    if !firmware_type_seen && hw.platform.architecture == PlatformArchitecture::Arm {
        hw.firmware.kind = FirmwareType::Efi64;
    }
    hw.memory.size_mb = ram.ok_or_else(|| invalid(&el.name, "required Memory/@RAMSize is missing"))?;
    Ok(hw)
}

fn read_boot(el: &Element) -> Result<Vec<BootDevice>> {
    let mut order = vec![BootDevice::None; BOOT_POSITIONS];
    let mut seen = [false; BOOT_POSITIONS];
    for o in el.children_named("Order") {
        let pos = o.req_u32("position")? as usize;
        if !(1..=BOOT_POSITIONS).contains(&pos) {
            return Err(invalid("Order", format!("invalid position {pos}: must be 1..={BOOT_POSITIONS}")));
        }
        if seen[pos - 1] {
            return Err(invalid("Order", format!("position {pos} is not unique")));
        }
        seen[pos - 1] = true;
        let dev = o.req_str("device")?;
        order[pos - 1] = dev.parse().map_err(|_| invalid("Order", format!("invalid device '{dev}'")))?;
    }
    Ok(order)
}

fn read_display(c: &Element, d: &mut Display) -> Result<()> {
    if let Some(ctl) = c.attr("controller") {
        d.controller = GraphicsControllerType::parse_ci(ctl)
            .map_err(|_| invalid("Display", format!("invalid value '{ctl}' in controller")))?;
    }
    d.vram_mb = c.u32_or("VRAMSize", d.vram_mb)?;
    d.monitors = match c.opt_u32("monitorCount")? {
        Some(v) => v,
        None => c.u32_or("MonitorCount", d.monitors)?,
    };
    d.accelerate_3d = match c.opt_bool("accelerate3D")? {
        Some(v) => v,
        None => c.bool_or("Accelerate3D", false)?,
    };
    d.accelerate_2d_video = c.bool_or("accelerate2DVideo", false)?;
    Ok(())
}

fn read_vrde(c: &Element, v: &mut Vrde) -> Result<()> {
    v.enabled = c.bool_or("enabled", v.enabled)?;
    if let Some(p) = c.attr("port") {
        v.properties.insert("TCP/Ports".into(), p.into());
    }
    if let Some(a) = c.attr("netAddress") {
        v.properties.insert("TCP/Address".into(), a.into());
    }
    if let Some(a) = c.attr("authType") {
        v.auth_type = AuthType::parse_ci(a).map_err(|_| invalid("RemoteDisplay", format!("invalid value '{a}' in authType")))?;
    }
    v.auth_library = c.str_or("authLibrary", "");
    v.auth_timeout_ms = c.u32_or("authTimeout", v.auth_timeout_ms)?;
    v.allow_multi_connection = c.bool_or("allowMultiConnection", false)?;
    v.reuse_single_connection = c.bool_or("reuseSingleConnection", false)?;
    if let Some(vc) = c.child("VideoChannel") {
        let en = vc.bool_or("enabled", false)?;
        v.properties.insert("VideoChannel/Enabled".into(), if en { "true" } else { "false" }.into());
        let q = vc.u32_or("quality", 75)?.clamp(10, 100);
        v.properties.insert("VideoChannel/Quality".into(), q.to_string());
    }
    v.ext_pack = c.str_or("VRDEExtPack", "");
    if let Some(props) = c.child("VRDEProperties") {
        for p in props.children_named("Property") {
            let (Some(n), Some(val)) = (p.attr("name"), p.attr("value")) else {
                return Err(invalid("Property", "required VRDE Property name or value attribute is missing"));
            };
            v.properties.insert(n.into(), val.into());
        }
    }
    Ok(())
}

fn read_firmware_settings(c: &Element, sv: V, hw: &mut Hardware) -> Result<()> {
    let f = &mut hw.firmware;
    if let Some(x) = c.child("ACPI") {
        f.acpi = x.bool_or("enabled", f.acpi)?;
    }
    if let Some(x) = c.child("IOAPIC") {
        f.ioapic = x.bool_or("enabled", f.ioapic)?;
    }
    if let Some(x) = c.child("APIC")
        && let Some(mode) = x.attr("mode") {
            f.apic_mode = ApicMode::parse_ci(mode).map_err(|_| invalid("APIC", format!("invalid value '{mode}' in mode")))?;
        }
    if let Some(x) = c.child("Logo") {
        f.logo_fade_in = x.bool_or("fadeIn", f.logo_fade_in)?;
        f.logo_fade_out = x.bool_or("fadeOut", f.logo_fade_out)?;
        f.logo_display_time_ms = x.u32_or("displayTime", f.logo_display_time_ms)?;
        f.logo_image_path = x.str_or("imagePath", "");
    }
    if let Some(x) = c.child("BootMenu")
        && let Some(mode) = x.attr("mode") {
            f.boot_menu = BootMenuMode::parse_ci(mode).map_err(|_| invalid("BootMenu", format!("invalid value '{mode}' in mode")))?;
        }
    if let Some(x) = c.child("PXEDebug") {
        f.pxe_debug = x.bool_or("enabled", false)?;
    }
    if let Some(x) = c.child("TimeOffset") {
        f.time_offset_ms = x.opt_i64("value")?.unwrap_or(0);
    }
    if let Some(x) = c.child("NVRAM") {
        f.nvram_path = x.str_or("path", "");
        f.nvram_key_id = x.str_or("keyId", "");
        f.nvram_key_store = x.str_or("keyStore", "");
    }
    f.smbios_uuid_little_endian = match c.child("SmbiosUuidLittleEndian") {
        Some(x) => x.bool_or("enabled", false)?,
        None => false,
    };
    f.auto_serial_number = match c.child("AutoSerialNumGen") {
        Some(x) => x.bool_or("enabled", false)?,
        None => false,
    };
    if sv < V::V1_7
        && let Some(ide) = c.child("IDEController") {
            let kind = match ide.attr("type") {
                None | Some("PIIX3") => StorageControllerType::Piix3,
                Some("PIIX4") => StorageControllerType::Piix4,
                Some("ICH6") => StorageControllerType::Ich6,
                Some(t) => return Err(invalid("IDEController", format!("invalid value '{t}' in type"))),
            };
            hw.storage_controllers.push(StorageController {
                name: "IDE Controller".into(),
                kind,
                port_count: 2,
                ..StorageController::default()
            });
        }
    Ok(())
}

pub(crate) fn read_usb_filters(el: &Element) -> Result<Vec<UsbDeviceFilter>> {
    let mut out = Vec::new();
    for f in el.children_named("DeviceFilter") {
        let (Some(name), Some(active)) = (f.attr("name"), f.opt_bool("active")?) else {
            continue;
        };
        let alt = |a: &str, b: &str| f.attr(a).or(f.attr(b)).unwrap_or("").to_string();
        out.push(UsbDeviceFilter {
            name: name.to_string(),
            active,
            vendor_id: alt("vendorId", "vendorid"),
            product_id: alt("productId", "productid"),
            revision: f.str_or("revision", ""),
            manufacturer: f.str_or("manufacturer", ""),
            product: f.str_or("product", ""),
            serial_number: alt("serialNumber", "serialnumber"),
            port: f.str_or("port", ""),
            remote: f.str_or("remote", ""),
            masked_interfaces: f.u32_or("maskedInterfaces", 0)?,
            action: f.opt_enum("action")?,
        });
    }
    Ok(out)
}

fn read_network(el: &Element, sv: V) -> Result<Vec<NetworkAdapter>> {
    let mut out: Vec<NetworkAdapter> = Vec::new();
    for a in el.children_named("Adapter") {
        let mut nic = adapter_defaults(sv);
        nic.slot = a.req_u32("slot")?;
        if let Some(t) = a.attr("type") {
            nic.kind = t.parse().map_err(|_| invalid("Adapter", format!("invalid value '{t}' in type")))?;
        }
        nic.enabled = a.bool_or("enabled", false)?;
        nic.mac_address = a.str_or("MACAddress", "");
        nic.cable_connected = a.bool_or("cable", nic.cable_connected)?;
        nic.line_speed_kbps = a.u32_or("speed", 0)?;
        if let Some(p) = a.attr("promiscuousModePolicy") {
            nic.promisc_policy = p.parse().map_err(|_| invalid("Adapter", format!("invalid value '{p}' in promiscuousModePolicy")))?;
        }
        nic.trace_enabled = a.bool_or("trace", false)?;
        nic.trace_file = a.str_or("tracefile", "");
        nic.boot_priority = a.u32_or("bootPriority", 0)?;
        nic.bandwidth_group = a.str_or("bandwidthGroup", "");
        let modes: Vec<&Element> = a.elements().collect();
        if modes.len() > 2 {
            return Err(invalid("Adapter", format!("invalid number of modes ({}) attached to adapter", modes.len())));
        }
        for m in modes {
            if m.name == "DisabledModes" {
                for d in m.elements() {
                    read_attachment_mode(d, false, &mut nic)?;
                }
            } else {
                read_attachment_mode(m, true, &mut nic)?;
            }
        }
        if out.iter().any(|o| o.slot == nic.slot) {
            return Err(invalid("Adapter", format!("slot {} is not unique", nic.slot)));
        }
        out.push(nic);
    }
    out.sort_by_key(|n| n.slot);
    Ok(out)
}

/// Adapter fields VirtualBox assumes when they are absent, per version.
pub(crate) fn adapter_defaults(sv: V) -> NetworkAdapter {
    let mut nic = NetworkAdapter::default();
    if sv < V::V1_16 {
        nic.cable_connected = false;
        nic.kind = NetworkAdapterType::Am79C970A;
    }
    // VirtualBox 7 leaves the attribute out when false (its new-VM default)
    // but reads a missing one as true; we read it as written.
    nic.nat.localhost_reachable = sv < V::V1_19;
    nic
}

fn read_attachment_mode(el: &Element, active: bool, nic: &mut NetworkAdapter) -> Result<()> {
    let mode = match el.name.as_str() {
        "NAT" => {
            let n = &mut nic.nat;
            n.network = el.str_or("network", "");
            n.bind_ip = el.str_or("hostip", "");
            n.mtu = el.u32_or("mtu", 0)?;
            n.sock_rcv = el.u32_or("sockrcv", 0)?;
            n.sock_snd = el.u32_or("socksnd", 0)?;
            n.tcp_rcv = el.u32_or("tcprcv", 0)?;
            n.tcp_snd = el.u32_or("tcpsnd", 0)?;
            n.localhost_reachable = el.bool_or("localhost-reachable", n.localhost_reachable)?;
            n.forward_broadcast = el.bool_or("forward-broadcast", false)?;
            n.enable_tftp = el.bool_or("enable-tftp", false)?;
            if let Some(d) = el.child("DNS") {
                n.dns_pass_domain = d.bool_or("pass-domain", n.dns_pass_domain)?;
                n.dns_proxy = d.bool_or("use-proxy", false)?;
                n.dns_use_host_resolver = d.bool_or("use-host-resolver", false)?;
            }
            if let Some(d) = el.child("Alias") {
                n.alias_log = d.bool_or("logging", false)?;
                n.alias_proxy_only = d.bool_or("proxy-only", false)?;
                n.alias_use_same_ports = d.bool_or("use-same-ports", false)?;
            }
            if let Some(d) = el.child("TFTP") {
                n.tftp_prefix = d.str_or("prefix", "");
                n.tftp_boot_file = d.str_or("boot-file", "");
                n.tftp_next_server = d.str_or("next-server", "");
            }
            n.port_forwards = read_forwards(el)?;
            NetworkAttachmentType::Nat
        }
        "HostInterface" | "BridgedInterface" => {
            nic.bridged_interface = el.str_or("name", "");
            NetworkAttachmentType::Bridged
        }
        "InternalNetwork" => {
            nic.internal_network = el.str_or("name", "");
            NetworkAttachmentType::Internal
        }
        "HostOnlyInterface" => {
            nic.host_only_interface = el.str_or("name", "");
            NetworkAttachmentType::HostOnly
        }
        "HostOnlyNetwork" => {
            nic.host_only_network = el.str_or("name", "");
            NetworkAttachmentType::HostOnlyNetwork
        }
        "GenericInterface" => {
            nic.generic_driver = el.str_or("driver", "");
            for p in el.children_named("Property") {
                let (Some(k), Some(v)) = (p.attr("name"), p.attr("value")) else {
                    return Err(invalid("Property", "required GenericInterface Property name or value attribute is missing"));
                };
                nic.generic_properties.insert(k.into(), v.into());
            }
            NetworkAttachmentType::Generic
        }
        "NATNetwork" => {
            nic.nat_network = el.str_or("name", "");
            NetworkAttachmentType::NatNetwork
        }
        "CloudNetwork" => {
            nic.cloud_network = el.str_or("name", "");
            NetworkAttachmentType::Cloud
        }
        "VDE" => {
            nic.generic_driver = "VDE".into();
            nic.generic_properties.insert("network".into(), el.str_or("network", ""));
            NetworkAttachmentType::Generic
        }
        _ => NetworkAttachmentType::Null,
    };
    if active && mode != NetworkAttachmentType::Null {
        nic.attachment = mode;
    }
    Ok(())
}

/// NAT port forwarding rules, sorted by name like VirtualBox's rule map.
pub(crate) fn read_forwards(el: &Element) -> Result<Vec<PortForward>> {
    let mut map: BTreeMap<String, PortForward> = BTreeMap::new();
    for f in el.children_named("Forwarding") {
        let proto = f.u32_or("proto", 1)?;
        let rule = PortForward {
            name: f.str_or("name", ""),
            protocol: NatProtocol::from_number(proto)
                .ok_or_else(|| invalid("Forwarding", format!("invalid protocol {proto}")))?,
            host_ip: f.str_or("hostip", ""),
            host_port: f.u32_or("hostport", 0)? as u16,
            guest_ip: f.str_or("guestip", ""),
            guest_port: f.u32_or("guestport", 0)? as u16,
        };
        map.entry(rule.name.clone()).or_insert(rule);
    }
    Ok(map.into_values().collect())
}

fn read_serial(el: &Element, sv: V) -> Result<Vec<SerialPort>> {
    let mut out: Vec<SerialPort> = Vec::new();
    for p in el.children_named("Port") {
        let mut port = SerialPort { slot: p.req_u32("slot")?, ..SerialPort::default() };
        if out.iter().any(|o| o.slot == port.slot) {
            return Err(invalid("Port", format!("slot {} is not unique", port.slot)));
        }
        port.enabled = p.opt_bool("enabled")?.ok_or_else(|| invalid("Port", "required attribute 'enabled' is missing"))?;
        let io = if sv >= V::V1_20 { "IOAddress" } else { "IOBase" };
        port.io_address = p.req_u32(io)?;
        port.irq = p.req_u32("IRQ")?;
        let mode = p.req_str("hostMode")?;
        port.mode = mode.parse().map_err(|_| invalid("Port", format!("invalid value '{mode}' in hostMode")))?;
        port.path = p.str_or("path", "");
        port.server = p.bool_or("server", false)?;
        if let Some(u) = p.attr("uartType") {
            port.uart = u.parse().map_err(|_| invalid("Port", format!("invalid value '{u}' in uartType")))?;
        }
        out.push(port);
    }
    Ok(out)
}

fn read_parallel(el: &Element) -> Result<Vec<ParallelPort>> {
    let mut out: Vec<ParallelPort> = Vec::new();
    for p in el.children_named("Port") {
        let port = ParallelPort {
            slot: p.req_u32("slot")?,
            enabled: p.opt_bool("enabled")?.ok_or_else(|| invalid("Port", "required attribute 'enabled' is missing"))?,
            io_base: p.req_u32("IOBase")?,
            irq: p.req_u32("IRQ")?,
            path: p.str_or("path", ""),
        };
        if out.iter().any(|o| o.slot == port.slot) {
            return Err(invalid("Port", format!("slot {} is not unique", port.slot)));
        }
        out.push(port);
    }
    Ok(out)
}

pub(crate) fn default_codec(c: AudioControllerType) -> AudioCodecType {
    match c {
        AudioControllerType::Ac97 => AudioCodecType::Stac9700,
        AudioControllerType::Sb16 => AudioCodecType::Sb16,
        AudioControllerType::Hda => AudioCodecType::Stac9221,
        AudioControllerType::VirtioSound => AudioCodecType::Null,
    }
}

fn read_audio(el: &Element, sv: V, a: &mut Audio) -> Result<()> {
    if sv >= V::V1_15 {
        for p in el.children_named("Property") {
            let (Some(k), Some(v)) = (p.attr("name"), p.attr("value")) else {
                return Err(invalid("Property", "required AudioAdapter Property name or value attribute is missing"));
            };
            a.properties.insert(k.into(), v.into());
        }
    }
    a.enabled = el.bool_or("enabled", a.enabled)?;
    a.enabled_in = el.bool_or("enabledIn", a.enabled_in)?;
    a.enabled_out = el.bool_or("enabledOut", a.enabled_out)?;
    if let Some(c) = el.attr("controller") {
        a.controller = c.parse().map_err(|_| invalid("AudioAdapter", format!("invalid value '{c}' in controller")))?;
    }
    a.codec = match el.attr("codec") {
        Some(c) => c.parse().map_err(|_| invalid("AudioAdapter", format!("invalid value '{c}' in codec")))?,
        None => default_codec(a.controller),
    };
    if let Some(d) = el.attr("driver") {
        // Unknown drivers fall back to the host default, as VirtualBox does.
        a.driver = AudioDriverType::parse_ci(d).unwrap_or(AudioDriverType::Default);
        if el.bool_or("useDefault", false)? {
            a.driver = AudioDriverType::Default;
        }
    }
    Ok(())
}

pub(crate) fn read_shared_folders(el: &Element) -> Result<Vec<SharedFolder>> {
    let mut out = Vec::new();
    for f in el.children_named("SharedFolder") {
        out.push(SharedFolder {
            name: f.str_or("name", ""),
            host_path: f.str_or("hostPath", ""),
            writable: f.bool_or("writable", false)?,
            auto_mount: f.bool_or("autoMount", false)?,
            auto_mount_point: f.str_or("autoMountPoint", ""),
            symlink_policy: f.opt_enum("symlinkPolicy")?,
        });
    }
    Ok(out)
}

fn read_io(el: &Element, io: &mut Io) -> Result<()> {
    if let Some(c) = el.child("IoCache") {
        io.cache_enabled = c.bool_or("enabled", io.cache_enabled)?;
        io.cache_size_mb = c.u32_or("size", io.cache_size_mb)?;
    }
    if let Some(groups) = el.child("BandwidthGroups") {
        for g in groups.children_named("BandwidthGroup") {
            let kind = g.opt_enum("type")?.ok_or_else(|| invalid("BandwidthGroup", "missing type attribute"))?;
            let max = match g.opt_u64("maxBytesPerSec")? {
                Some(v) => v,
                None => g.opt_u64("maxMbPerSec")?.unwrap_or(0) * 1024 * 1024,
            };
            io.bandwidth_groups.push(BandwidthGroup { name: g.str_or("name", ""), kind, max_bytes_per_sec: max });
        }
    }
    Ok(())
}

fn read_platform(el: &Element, sv: V, hw: &mut Hardware) -> Result<()> {
    for c in el.elements() {
        match c.name.as_str() {
            "CPU" => {
                let cpu = &mut hw.cpu;
                cpu.count = match c.opt_u32("count")? {
                    Some(v) => v,
                    None => c.child("CPUCount").map(|x| x.u32_or("count", 1)).transpose()?.unwrap_or(1),
                };
                cpu.hotplug = c.bool_or("hotplug", false)?;
                cpu.execution_cap = c.u32_or("executionCap", 100)?;
                {
                    if let Some(tree) = c.child("CpuTree") {
                        for x in tree.children_named("Cpu") {
                            cpu.attached.push(x.req_u32("id")?);
                        }
                    }
                }
                if let Some(s) = c.child("SyntheticCpu") {
                    cpu.cpuid_portability_level = u32::from(s.bool_or("enabled", false)?);
                }
                cpu.cpuid_portability_level = c.u32_or("CpuIdPortabilityLevel", cpu.cpuid_portability_level)?;
                cpu.profile = c.str_or("CpuProfile", &cpu.profile);
            }
            "Chipset" => {
                if let Some(t) = c.attr("type") {
                    hw.platform.chipset = t.parse().map_err(|_| invalid("Chipset", format!("invalid value '{t}' in type")))?;
                }
            }
            "Iommu" => {
                if let Some(t) = c.attr("type") {
                    hw.platform.iommu = t.parse().map_err(|_| invalid("Iommu", format!("invalid value '{t}' in type")))?;
                }
            }
            "RTC" => hw.platform.rtc_use_utc = c.attr("localOrUTC") == Some("UTC"),
            _ => {}
        }
    }
    if sv >= V::V1_20 {
        let arch = el.req_str("architecture")?;
        hw.platform.architecture =
            PlatformArchitecture::parse_ci(&arch).map_err(|_| invalid("Platform", format!("architecture '{arch}' invalid")))?;
    }
    match hw.platform.architecture {
        PlatformArchitecture::X86 => {
            let x86_el = if sv >= V::V1_20 {
                el.child("x86").ok_or_else(|| invalid("Platform", "required x86 element is missing"))?
            } else {
                el
            };
            read_x86(x86_el, sv, hw)?;
        }
        PlatformArchitecture::Arm => {
            if let Some(cpu) = el.child("arm").and_then(|a| a.child("CPU")) {
                if let Some(x) = cpu.child("NestedHWVirt") {
                    hw.cpu.arm.nested_hw_virt = x.bool_or("enabled", false)?;
                }
                if let Some(x) = cpu.child("GicIts") {
                    hw.cpu.arm.gic_its = x.bool_or("enabled", false)?;
                }
            }
        }
    }
    Ok(())
}

fn read_x86(el: &Element, sv: V, hw: &mut Hardware) -> Result<()> {
    if let Some(h) = el.child("HPET") {
        hw.platform.hpet = h.bool_or("enabled", false)?;
    }
    let Some(cpu) = el.child("CPU") else {
        return Ok(());
    };
    let x = &mut hw.cpu.x86;
    let flag = |name: &str, cur: bool| -> Result<bool> {
        match cpu.child(name) {
            Some(c) => c.bool_or("enabled", cur),
            None => Ok(cur),
        }
    };
    x.hw_virt_ex = flag("HardwareVirtEx", x.hw_virt_ex)?;
    x.nested_paging = flag("HardwareVirtExNestedPaging", x.nested_paging)?;
    x.large_pages = flag("HardwareVirtExLargePages", x.large_pages)?;
    x.vpid = flag("HardwareVirtExVPID", x.vpid)?;
    x.unrestricted_execution = flag("HardwareVirtExUX", x.unrestricted_execution)?;
    x.hw_virt_force = flag("HardwareVirtForce", x.hw_virt_force)?;
    x.use_native_api = flag("HardwareVirtExUseNativeApi", x.use_native_api)?;
    x.virt_vmsave_vmload = flag("HardwareVirtExVirtVmsaveVmload", x.virt_vmsave_vmload)?;
    match cpu.child("PAE") {
        Some(c) => x.pae = c.bool_or("enabled", x.pae)?,
        None if sv < V::V1_9 => x.pae = false,
        None => {}
    }
    x.long_mode = match cpu.child("LongMode") {
        Some(c) => c.opt_bool("enabled")?,
        None => None,
    };
    x.triple_fault_reset = flag("TripleFaultReset", x.triple_fault_reset)?;
    x.apic = flag("APIC", x.apic)?;
    x.x2apic = flag("X2APIC", x.x2apic)?;
    if let Some(c) = cpu.child("IBPBOn") {
        x.ibpb_on_vm_exit = c.bool_or("vmexit", false)?;
        x.ibpb_on_vm_entry = c.bool_or("vmentry", false)?;
    }
    x.spec_ctrl = flag("SpecCtrl", x.spec_ctrl)?;
    x.spec_ctrl_by_host = flag("SpecCtrlByHost", x.spec_ctrl_by_host)?;
    if let Some(c) = cpu.child("L1DFlushOn") {
        x.l1d_flush_on_sched = c.bool_or("scheduling", true)?;
        x.l1d_flush_on_vm_entry = c.bool_or("vmentry", false)?;
    }
    if let Some(c) = cpu.child("MDSClearOn") {
        x.mds_clear_on_sched = c.bool_or("scheduling", true)?;
        x.mds_clear_on_vm_entry = c.bool_or("vmentry", false)?;
    }
    x.nested_hw_virt = flag("NestedHWVirt", x.nested_hw_virt)?;
    if let Some(tree) = cpu.child("CpuIdTree") {
        for l in tree.children_named("CpuIdLeaf") {
            x.cpuid_leaves.push(CpuIdLeaf {
                leaf: l.req_u32("id")?,
                subleaf: l.u32_or("subleaf", 0)?,
                eax: l.u32_or("eax", 0)?,
                ebx: l.u32_or("ebx", 0)?,
                ecx: l.u32_or("ecx", 0)?,
                edx: l.u32_or("edx", 0)?,
            });
        }
    }
    Ok(())
}

fn read_storage_controllers(el: &Element, sv: V, out: &mut Vec<StorageController>) -> Result<()> {
    for c in el.children_named("StorageController") {
        let mut name = c.req_str("name")?;
        if sv < V::V1_9 {
            name = match name.as_str() {
                "IDE" => "IDE Controller".into(),
                "SATA" => "SATA Controller".into(),
                "SCSI" => "SCSI Controller".into(),
                _ => name,
            };
        }
        let t = c.req_str("type")?;
        let kind: StorageControllerType = t.parse().map_err(|_| invalid("StorageController", format!("invalid value '{t}' in type")))?;
        if kind == StorageControllerType::I82078 && sv < V::V1_9 {
            return Err(invalid("StorageController", "I82078 controllers need settings 1.9"));
        }
        let mut sc = StorageController { name, kind, ..StorageController::default() };
        sc.instance = c.u32_or("Instance", 0)?;
        sc.bootable = c.bool_or("Bootable", true)?;
        sc.port_count = c.u32_or("PortCount", sc.port_count)?;
        sc.use_host_io_cache = c.bool_or("useHostIOCache", true)?;
        for a in c.children_named("AttachedDevice") {
            let kind = match a.attr("type") {
                Some("HardDisk") => DeviceType::HardDisk,
                Some("DVD") if sv >= V::V1_9 => DeviceType::Dvd,
                Some("Floppy") if sv >= V::V1_9 => DeviceType::Floppy,
                _ => continue,
            };
            let mut att = Attachment { kind, ..Attachment::default() };
            match kind {
                DeviceType::HardDisk => {
                    att.non_rotational = a.bool_or("nonrotational", false)?;
                    att.discard = a.bool_or("discard", false)?;
                }
                DeviceType::Dvd => {
                    att.passthrough = a.bool_or("passthrough", false)?;
                    att.temp_eject = a.bool_or("tempeject", false)?;
                }
                DeviceType::Floppy => {}
            }
            match a.child("Image") {
                Some(img) => att.medium = Some(img.req_uuid("uuid")?),
                None if kind == DeviceType::HardDisk => {
                    return Err(invalid("AttachedDevice", "required Image element is missing"));
                }
                None => {
                    if let Some(h) = a.child("HostDrive") {
                        att.host_drive = h.req_str("src")?;
                    }
                }
            }
            att.port = a.req_u32("port")?;
            att.device = a.req_u32("device")?;
            att.hot_pluggable = if sv >= V::V1_15 {
                a.bool_or("hotpluggable", false)?
            } else {
                sc.kind == StorageControllerType::IntelAhci
            };
            att.bandwidth_group = a.str_or("bandwidthGroup", "");
            sc.attachments.push(att);
        }
        out.push(sc);
    }
    Ok(())
}

fn ensure_ide(ctrls: &mut Vec<StorageController>) -> &mut StorageController {
    if let Some(i) = ctrls.iter().position(|c| c.bus() == StorageBus::Ide) {
        return &mut ctrls[i];
    }
    // innotek 1.x files may omit the controller; it was always there.
    ctrls.push(StorageController { name: "IDE Controller".into(), kind: StorageControllerType::Piix3, ..Default::default() });
    ctrls.last_mut().expect("just pushed")
}

fn read_hard_disk_attachments_pre1_7(el: &Element, ctrls: &mut Vec<StorageController>) -> Result<()> {
    for a in el.children_named("HardDiskAttachment") {
        let uuid = a.req_uuid("hardDisk")?;
        let bus = a.req_str("bus")?;
        // 1.3+: bus IDE/SATA, channel and device numbers. 1.0-1.2: bus ide0/ide1
        // and device master/slave.
        let (bus_kind, port, device) = match bus.as_str() {
            "IDE" | "SATA" => (bus.clone(), a.req_u32("channel")?, a.req_u32("device")?),
            "ide0" | "ide1" => {
                let port = u32::from(bus == "ide1");
                let device = match a.attr("device") {
                    Some("master") | None => 0,
                    Some("slave") => 1,
                    Some(d) => d.parse().map_err(|_| invalid("HardDiskAttachment", format!("invalid device '{d}'")))?,
                };
                ("IDE".to_string(), port, device)
            }
            other => return Err(invalid("HardDiskAttachment", format!("bus attribute has illegal value '{other}'"))),
        };
        let att = Attachment::disk(port, device, uuid);
        if bus_kind == "IDE" {
            ensure_ide(ctrls).attachments.push(att);
        } else {
            let sata = ctrls
                .iter_mut()
                .find(|c| c.bus() == StorageBus::Sata)
                .ok_or_else(|| invalid("HardDiskAttachment", "bus is 'SATA' but there is no SATA controller"))?;
            let mut att = att;
            att.hot_pluggable = true;
            sata.attachments.push(att);
        }
    }
    Ok(())
}

fn read_dvd_and_floppies_pre1_9(hw_el: &Element, ctrls: &mut Vec<StorageController>) -> Result<()> {
    for c in hw_el.elements() {
        match c.name.as_str() {
            "DVDDrive" => {
                let mut att = Attachment::dvd(1, 0, None);
                att.passthrough = c.bool_or("passthrough", false)?;
                att.temp_eject = c.bool_or("tempeject", false)?;
                if let Some(img) = c.child("Image").filter(|i| i.has_attr("uuid")) {
                    att.medium = img.opt_uuid("uuid")?;
                } else if let Some(h) = c.child("HostDrive") {
                    att.host_drive = h.str_or("src", "");
                }
                ensure_ide(ctrls).attachments.push(att);
            }
            "FloppyDrive" => {
                if !c.bool_or("enabled", false)? {
                    continue;
                }
                let mut att = Attachment { kind: DeviceType::Floppy, ..Attachment::default() };
                if let Some(img) = c.child("Image").filter(|i| i.has_attr("uuid")) {
                    att.medium = img.opt_uuid("uuid")?;
                } else if let Some(h) = c.child("HostDrive") {
                    att.host_drive = h.str_or("src", "");
                }
                ctrls.push(StorageController {
                    name: "Floppy Controller".into(),
                    kind: StorageControllerType::I82078,
                    port_count: 1,
                    attachments: vec![att],
                    ..StorageController::default()
                });
            }
            _ => {}
        }
    }
    Ok(())
}
