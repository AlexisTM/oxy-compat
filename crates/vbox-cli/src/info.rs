// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `showvminfo` and the VmInfo builder shared with `list vms --long`.

use std::path::Path;

use serde_json::Value;
use vbox_manage::cmd;
use vbox_manage::output::showvminfo::{self as si, VmInfo, VmInfoDetails};
use vbox_manage::output::snapshot as snap_out;
use vbox_model::validate::{max_devices_per_port, max_network_adapters, max_port_count, PARALLEL_PORT_COUNT, SERIAL_PORT_COUNT};
use vbox_model::*;

use crate::{Cx, Res, Site, Vm};

const FILE: &str = "VBoxManageInfo.cpp";
const HIDDEN_PREFIX: &str = crate::modifyvm::HIDDEN_PREFIX;

fn hidden<'a>(m: &'a Machine, key: &str) -> Option<&'a str> {
    m.extra_data.get(&format!("{HIDDEN_PREFIX}{key}")).map(String::as_str)
}

pub fn machine_state(s: MachineState) -> si::MachineState {
    match s {
        MachineState::PoweredOff => si::MachineState::PoweredOff,
        MachineState::Saved => si::MachineState::Saved,
        MachineState::Teleported => si::MachineState::Teleported,
        MachineState::Aborted => si::MachineState::Aborted,
        MachineState::AbortedSaved => si::MachineState::AbortedSaved,
        MachineState::Running => si::MachineState::Running,
        MachineState::Paused => si::MachineState::Paused,
        MachineState::Stuck => si::MachineState::Stuck,
    }
}

fn snapshot_tree(s: &Snapshot) -> snap_out::Snapshot {
    snap_out::Snapshot {
        name: s.name.clone(),
        uuid: s.uuid.to_string(),
        description: s.description.clone(),
        children: s.children.iter().map(snapshot_tree).collect(),
    }
}

/// What the guest reported through the engine's agent.
fn guest_info(vm: &Vm) -> si::GuestInfo {
    let os = vm.engine.as_ref().and_then(|e| e.get("guest_os")).and_then(Value::as_str);
    si::GuestInfo { os_type_id: if os.is_some() { vm.m.os_type.clone() } else { String::new() }, ..Default::default() }
}

pub fn short_info(vm: &Vm) -> VmInfo {
    VmInfo { name: vm.m.name.clone(), uuid: vm.m.uuid.to_string(), state: machine_state(vm.vbox_state()), ..Default::default() }
}

pub fn vm_info(cx: &Cx, vm: &Vm) -> VmInfo {
    let mut v = build(cx, vm, None);
    v.console = None;
    v
}

/// One entry of the engine's log as text; what a guest had written into it stays on its line.
fn log_line(l: &Value) -> String {
    let f = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or_default();
    let message: String = f("message").chars().flat_map(|c| if c.is_control() { c.escape_default().collect() } else { vec![c] }).collect();
    format!("{} {} {}: {message}\n", f("time"), f("level"), f("component"))
}

pub fn showvminfo(cx: &mut Cx, c: &cmd::info::ShowVmInfo) -> Res {
    let site = Site::vbox("FindMachine(Bstr(VMNameOrUuid).raw(), machine.asOutParam())", FILE, 3248);
    let vm = cx.vm(&c.vm, site)?;
    if c.log.is_some() {
        let lines = vm.engine_ref().and_then(|e| cx.oxy.run(&["logs", e, "--stream", "host"]).ok());
        let text: String = lines.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(|l| l.get("line")).map(log_line).collect();
        cx.out(text);
        return Ok(());
    }
    let details = c.report_details();
    let v = build(cx, &vm, None);
    let mut out = String::new();
    si::show_vm_info_to(&mut out, &v, details);
    cx.out(out);
    Ok(())
}

/// `snapshot <vm> showvminfo <snapshot>`.
pub fn show_snapshot(cx: &mut Cx, vm: &Vm, s: &Snapshot) {
    let v = build(cx, vm, Some(s));
    let mut out = String::new();
    si::show_vm_info_to(&mut out, &v, VmInfoDetails::None);
    cx.out(out);
}

/// Milliseconds of a settings timestamp `YYYY-MM-DDTHH:MM:SS[.fff]Z`.
pub fn timestamp_ms(s: &str) -> i64 {
    let num = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) =
        (num(0, 4), num(5, 7), num(8, 10), num(11, 13), num(14, 16), num(17, 19))
    else {
        return 0;
    };
    let ms = if s.as_bytes().get(19) == Some(&b'.') {
        let frac: String = s[20..].chars().take_while(|c| c.is_ascii_digit()).collect();
        format!("{frac:0<3}")[..3].parse::<i64>().unwrap_or(0)
    } else {
        0
    };
    let (yy, m) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 86_400 + h * 3600 + mi * 60 + se) * 1000) + ms
}

fn resolve(dir: &Path, p: &str) -> String {
    if p.is_empty() {
        return String::new();
    }
    dir.join(p).display().to_string()
}

fn chipset(c: ChipsetType) -> si::Chipset {
    match c {
        ChipsetType::Piix3 => si::Chipset::Piix3,
        ChipsetType::Ich9 => si::Chipset::Ich9,
        ChipsetType::Armv8Virtual => si::Chipset::ArmV8Virtual,
    }
}

fn effective_paravirt(p: ParavirtProvider, os: &str) -> ParavirtProvider {
    match p {
        ParavirtProvider::None | ParavirtProvider::HyperV | ParavirtProvider::Kvm | ParavirtProvider::Minimal => p,
        _ => {
            let Some(t) = ostype::find(os) else { return ParavirtProvider::None };
            let osx = t.family_id == "MacOS";
            if p == ParavirtProvider::Legacy {
                return if osx { ParavirtProvider::Minimal } else { ParavirtProvider::None };
            }
            const HYPERV: [&str; 16] = [
                "Windows11_64", "Windows10", "Windows10_64", "Windows81", "Windows81_64", "Windows8", "Windows8_64", "Windows7",
                "Windows7_64", "WindowsVista", "WindowsVista_64", "Windows2012", "Windows2012_64", "Windows2008",
                "Windows2008_64", "",
            ];
            if osx {
                ParavirtProvider::Minimal
            } else if HYPERV.iter().any(|h| !h.is_empty() && *h == os)
                || ((os.starts_with("Windows202") || os.starts_with("Windows201")) && os.ends_with("_64"))
            {
                ParavirtProvider::HyperV
            } else if t.family_id == "Linux" && !matches!(os, "Linux22" | "Linux24" | "Linux24_64") {
                ParavirtProvider::Kvm
            } else {
                ParavirtProvider::None
            }
        }
    }
}

fn paravirt(p: ParavirtProvider) -> si::Paravirt {
    match p {
        ParavirtProvider::None => si::Paravirt::None,
        ParavirtProvider::Default => si::Paravirt::Default,
        ParavirtProvider::Legacy => si::Paravirt::Legacy,
        ParavirtProvider::Minimal => si::Paravirt::Minimal,
        ParavirtProvider::HyperV => si::Paravirt::HyperV,
        ParavirtProvider::Kvm => si::Paravirt::Kvm,
    }
}

fn controller_type(t: StorageControllerType) -> si::StorageControllerType {
    use si::StorageControllerType as F;
    match t {
        StorageControllerType::Piix3 => F::Piix3,
        StorageControllerType::Piix4 => F::Piix4,
        StorageControllerType::Ich6 => F::Ich6,
        StorageControllerType::IntelAhci => F::IntelAhci,
        StorageControllerType::LsiLogic => F::LsiLogic,
        StorageControllerType::BusLogic => F::BusLogic,
        StorageControllerType::I82078 => F::I82078,
        StorageControllerType::LsiLogicSas => F::LsiLogicSas,
        StorageControllerType::Usb => F::Usb,
        StorageControllerType::NVMe => F::NVMe,
        StorageControllerType::VirtioScsi => F::VirtioScsi,
    }
}

fn device_type(d: DeviceType) -> si::DeviceType {
    match d {
        DeviceType::HardDisk => si::DeviceType::HardDisk,
        DeviceType::Dvd => si::DeviceType::Dvd,
        DeviceType::Floppy => si::DeviceType::Floppy,
    }
}

fn nic_type(t: NetworkAdapterType) -> si::NicType {
    use si::NicType as F;
    match t {
        NetworkAdapterType::Am79C970A => F::Am79C970A,
        NetworkAdapterType::Am79C973 => F::Am79C973,
        NetworkAdapterType::Am79C960 => F::Am79C960,
        NetworkAdapterType::I82540EM => F::I82540EM,
        NetworkAdapterType::I82543GC => F::I82543GC,
        NetworkAdapterType::I82545EM => F::I82545EM,
        NetworkAdapterType::I82583V => F::I82583V,
        NetworkAdapterType::I82574 => F::I82574,
        NetworkAdapterType::Virtio => F::Virtio,
        NetworkAdapterType::Ne1000 => F::Ne1000,
        NetworkAdapterType::Ne2000 => F::Ne2000,
        NetworkAdapterType::Wd8003 => F::Wd8003,
        NetworkAdapterType::Wd8013 => F::Wd8013,
        NetworkAdapterType::Elnk2 => F::Elnk2,
        NetworkAdapterType::Elnk1 => F::Elnk1,
        NetworkAdapterType::UsbNet => F::UsbNet,
    }
}

fn nic(a: &NetworkAdapter) -> si::Nic {
    let attachment = match a.attachment {
        NetworkAttachmentType::Null => si::NicAttachment::Null,
        NetworkAttachmentType::Nat => si::NicAttachment::Nat(si::NatEngine {
            network: a.nat.network.clone(),
            rules: a
                .nat
                .port_forwards
                .iter()
                .map(|r| si::NatRule {
                    name: r.name.clone(),
                    protocol: match r.protocol {
                        NatProtocol::Tcp => si::NatProtocol::Tcp,
                        NatProtocol::Udp => si::NatProtocol::Udp,
                    },
                    host_ip: r.host_ip.clone(),
                    host_port: r.host_port.to_string(),
                    guest_ip: r.guest_ip.clone(),
                    guest_port: r.guest_port.to_string(),
                })
                .collect(),
            mtu: a.nat.mtu,
            sock_snd: a.nat.sock_snd,
            sock_rcv: a.nat.sock_rcv,
            tcp_wnd_snd: a.nat.tcp_snd,
            tcp_wnd_rcv: a.nat.tcp_rcv,
            localhost_reachable: a.nat.localhost_reachable,
            forward_broadcast: a.nat.forward_broadcast,
            enable_tftp: a.nat.enable_tftp,
        }),
        NetworkAttachmentType::Bridged => si::NicAttachment::Bridged(a.bridged_interface.clone()),
        NetworkAttachmentType::Internal => si::NicAttachment::Internal(a.internal_network.clone()),
        NetworkAttachmentType::HostOnly => si::NicAttachment::HostOnly(a.host_only_interface.clone()),
        NetworkAttachmentType::Generic => si::NicAttachment::Generic {
            driver: a.generic_driver.clone(),
            properties: a.generic_properties.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        },
        NetworkAttachmentType::NatNetwork => si::NicAttachment::NatNetwork(a.nat_network.clone()),
        NetworkAttachmentType::Cloud => si::NicAttachment::Cloud(a.cloud_network.clone()),
        NetworkAttachmentType::HostOnlyNetwork => si::NicAttachment::HostOnlyNetwork(a.host_only_network.clone()),
    };
    si::Nic {
        enabled: a.enabled,
        mac: a.mac_address.clone(),
        attachment,
        cable_connected: a.cable_connected,
        promisc: match a.promisc_policy {
            PromiscModePolicy::Deny => si::PromiscPolicy::Deny,
            PromiscModePolicy::AllowNetwork => si::PromiscPolicy::AllowNetwork,
            PromiscModePolicy::AllowAll => si::PromiscPolicy::AllowAll,
        },
        trace_enabled: a.trace_enabled,
        trace_file: a.trace_file.clone(),
        adapter_type: nic_type(a.kind),
        line_speed: a.line_speed_kbps,
        boot_priority: a.boot_priority,
        bandwidth_group: a.bandwidth_group.clone(),
    }
}

fn shared_folder(f: &SharedFolder) -> si::SharedFolder {
    si::SharedFolder {
        name: f.name.clone(),
        host_path: f.host_path.clone(),
        writable: f.writable,
        auto_mount: f.auto_mount,
        auto_mount_point: f.auto_mount_point.clone(),
        symlink_policy: symlink(f.symlink_policy),
    }
}

fn symlink(p: Option<SymlinkPolicy>) -> si::SymlinkPolicy {
    match p {
        None => si::SymlinkPolicy::None,
        Some(SymlinkPolicy::Forbidden) => si::SymlinkPolicy::Forbidden,
        Some(SymlinkPolicy::AllowedInShareSubtree) => si::SymlinkPolicy::AllowedInShareSubtree,
        Some(SymlinkPolicy::AllowedToRelativeTargets) => si::SymlinkPolicy::AllowedToRelativeTargets,
        Some(SymlinkPolicy::AllowedToAnyTarget) => si::SymlinkPolicy::AllowedToAnyTarget,
    }
}

fn transfer_mode(v: &str) -> si::TransferMode {
    match v {
        "HostToGuest" => si::TransferMode::HostToGuest,
        "GuestToHost" => si::TransferMode::GuestToHost,
        "Bidirectional" => si::TransferMode::Bidirectional,
        _ => si::TransferMode::Disabled,
    }
}

pub fn build(cx: &Cx, vm: &Vm, snapshot: Option<&Snapshot>) -> VmInfo {
    let m = &vm.m;
    let hw = snapshot.map_or(&m.hardware, |s| &s.hardware);
    let dir = vm.path.parent().unwrap_or(Path::new("/")).to_path_buf();
    let global = cx.store.cfg().clone();
    let os = ostype::find(&m.os_type);
    let x = &hw.cpu.x86;

    let (state, state_change_ms, state_file) = match snapshot {
        Some(s) => (
            if s.state_file.is_empty() { si::MachineState::PoweredOff } else { si::MachineState::Saved },
            timestamp_ms(&s.timestamp),
            resolve(&dir, &s.state_file),
        ),
        None => (
            machine_state(vm.vbox_state()),
            timestamp_ms(&m.last_state_change),
            if vm.state() == "saved" { resolve(&dir, &m.state_file) } else { String::new() },
        ),
    };

    let storage_controllers = hw
        .storage_controllers
        .iter()
        .map(|c| si::StorageController {
            name: c.name.clone(),
            controller_type: controller_type(c.kind),
            instance: c.instance,
            max_port_count: max_port_count(c.bus()),
            port_count: c.port_count,
            max_devices_per_port: max_devices_per_port(c.bus()),
            bootable: c.bootable,
            attachments: c
                .attachments
                .iter()
                .map(|a| {
                    let medium = if let Some(u) = a.medium {
                        Some((cx.store.location(m, &u).unwrap_or_default(), u.to_string()))
                    } else if !a.host_drive.is_empty() {
                        Some((a.host_drive.clone(), String::new()))
                    } else {
                        None
                    };
                    si::MediumAttachment {
                        port: a.port,
                        device: a.device,
                        device_type: device_type(a.kind),
                        medium,
                        passthrough: a.passthrough,
                        temp_eject: a.temp_eject,
                        is_ejected: false,
                        hot_pluggable: a.hot_pluggable,
                        non_rotational: a.non_rotational,
                        discard: a.discard,
                    }
                })
                .collect(),
        })
        .collect();

    let nics = (0..max_network_adapters(hw.platform.chipset))
        .map(|slot| hw.adapter(slot).map_or_else(|| nic(&NetworkAdapter::new(slot)), nic))
        .collect();
    let uarts = (0..SERIAL_PORT_COUNT)
        .map(|slot| {
            let p = hw.serial_ports.iter().find(|p| p.slot == slot).cloned().unwrap_or_else(|| SerialPort::standard(slot));
            si::Uart {
                enabled: p.enabled,
                io_address: p.io_address,
                irq: p.irq,
                path: p.path.clone(),
                server: p.server,
                mode: match p.mode {
                    PortMode::Disconnected => si::PortMode::Disconnected,
                    PortMode::HostPipe => si::PortMode::HostPipe,
                    PortMode::HostDevice => si::PortMode::HostDevice,
                    PortMode::RawFile => si::PortMode::RawFile,
                    PortMode::Tcp => si::PortMode::Tcp,
                },
                uart_type: match p.uart {
                    UartType::U16450 => si::UartType::U16450,
                    UartType::U16550A => si::UartType::U16550A,
                    UartType::U16750 => si::UartType::U16750,
                },
            }
        })
        .collect();
    let lpts = (0..PARALLEL_PORT_COUNT)
        .map(|slot| {
            let p = hw.parallel_ports.iter().find(|p| p.slot == slot);
            let (io, irq) = if slot == 0 { (0x378, 7) } else { (0x278, 5) };
            si::Lpt {
                enabled: p.is_some_and(|p| p.enabled),
                io_base: p.map_or(io, |p| p.io_base),
                irq: p.map_or(irq, |p| p.irq),
                path: p.map(|p| p.path.clone()).unwrap_or_default(),
            }
        })
        .collect();

    let vprop = |k: &str| hw.vrde.properties.get(k).cloned().unwrap_or_default();
    let ports = vprop("TCP/Ports");
    let vrde = si::Vrde {
        enabled: hw.vrde.enabled,
        ports: if ports.is_empty() { "3389".into() } else { ports.clone() },
        address: vprop("TCP/Address"),
        allow_multi_connection: hw.vrde.allow_multi_connection,
        reuse_single_connection: hw.vrde.reuse_single_connection,
        video_channel: vprop("VideoChannel/Enabled"),
        video_channel_quality: {
            let q = vprop("VideoChannel/Quality");
            if q.is_empty() { "75".into() } else { q }
        },
        auth_type: match hw.vrde.auth_type {
            AuthType::Null => si::AuthType::Null,
            AuthType::External => si::AuthType::External,
            AuthType::Guest => si::AuthType::Guest,
        },
        properties: if hw.vrde.enabled {
            hw.vrde.properties.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        } else {
            Vec::new()
        },
    };

    let hid = |k: &str| hidden(m, k).unwrap_or_default().to_string();
    let hid_on = |k: &str| hidden(m, k).is_some_and(|v| v == "true" || v == "1");
    let settings_stem = vm.path.with_extension("");
    let rec_screens = hid("Recording/Screens");
    let rec_num = |k: &str, d: u32| hid(k).parse().unwrap_or(d);
    let rec_options = hid("Recording/Options");
    let rec_file = hid("Recording/File");
    let recording = si::Recording {
        started: false,
        enabled: hid_on("Recording/Enabled"),
        screens: (0..hw.display.monitors.max(1))
            .map(|i| si::RecordingScreen {
                enabled: match rec_screens.as_str() {
                    "" => i == 0,
                    "all" => true,
                    "none" => false,
                    l => l.split(',').any(|x| x.trim().parse::<u32>().ok() == Some(i)),
                },
                id: i,
                video: !rec_options.contains("vc_enabled=false"),
                audio: rec_options.contains("ac_enabled=true"),
                destination: si::RecordingDestination::File,
                filename: if rec_file.is_empty() { format!("{}-screen{i}.webm", settings_stem.display()) } else { rec_file.clone() },
                options: if rec_options.is_empty() { "ac_profile=med".into() } else { rec_options.clone() },
                width: rec_num("Recording/Width", 1024),
                height: rec_num("Recording/Height", 768),
                rate_kbps: rec_num("Recording/Rate", 512),
                fps: rec_num("Recording/FPS", 25),
            })
            .collect(),
    };

    let ed = |k: &str| m.extra_data.get(k).cloned().unwrap_or_default();
    let vmmdev_testing = si::VmmDevTesting {
        enabled: ed("VBoxInternal/Devices/VMMDev/0/Config/TestingEnabled"),
        mmio: ed("VBoxInternal/Devices/VMMDev/0/Config/TestingMMIO"),
        cfg_dwords: (0..10).map(|i| ed(&format!("VBoxInternal/Devices/VMMDev/0/Config/TestingCfgDword{i}"))).collect(),
    };

    let snapshots = m.snapshot.as_ref().map(|t| si::Snapshots { root: snapshot_tree(t), current_uuid: m.current_snapshot.map(|u| u.to_string()) });

    let online = snapshot.is_none() && vm.is_running();
    let console = if online {
        let transient: Vec<si::SharedFolder> = Vec::new();
        let vrde_port = if hw.vrde.enabled {
            vrde.ports.split([',', '-']).next().and_then(|p| p.trim().parse::<i32>().ok()).unwrap_or(-1)
        } else {
            -1
        };
        Some(si::ConsoleInfo {
            video_mode: None,
            vrde_port,
            remote_usb_devices: Vec::new(),
            attached_usb_devices: Vec::new(),
            transient_shared_folders: transient,
            vrde_server_info: si::VrdeServerInfo::default(),
            guest: Some(guest_info(vm)),
        })
    } else {
        None
    };

    let platform = match hw.platform.architecture {
        PlatformArchitecture::X86 => si::PlatformSettings::X86(si::X86Settings {
            hpet: hw.platform.hpet,
            pae: x.pae,
            long_mode: x.long_mode.unwrap_or_else(|| os.is_some_and(|t| t.is_64bit())),
            triple_fault_reset: x.triple_fault_reset,
            apic: x.apic,
            x2apic: x.x2apic,
            nested_hw_virt: x.nested_hw_virt,
            cpuid_overrides: x
                .cpuid_leaves
                .iter()
                .map(|l| si::CpuIdLeaf { leaf: l.leaf, sub_leaf: l.subleaf, eax: l.eax, ebx: l.ebx, ecx: l.ecx, edx: l.edx })
                .collect(),
            hw_virt_ex: x.hw_virt_ex,
            nested_paging: x.nested_paging,
            large_pages: x.large_pages,
            vtx_vpid: x.vpid,
            vtx_ux: x.unrestricted_execution,
            virt_vmsave_vmload: x.virt_vmsave_vmload,
        }),
        PlatformArchitecture::Arm => si::PlatformSettings::Arm { gic_its: hw.cpu.arm.gic_its },
    };

    let nvram = if hw.firmware.nvram_path.is_empty() {
        format!("{}.nvram", settings_stem.display())
    } else {
        resolve(&dir, &hw.firmware.nvram_path)
    };
    let snapshot_folder = if m.snapshot_folder.is_empty() { dir.join("Snapshots").display().to_string() } else { resolve(&dir, &m.snapshot_folder) };
    let usb_has = |k: UsbControllerType| hw.usb.controllers.iter().any(|c| c.kind == k);

    VmInfo {
        name: m.name.clone(),
        encryption: None,
        groups: m.groups.clone(),
        os_type: os.map_or_else(|| m.os_type.clone(), |t| t.description.to_string()),
        uuid: m.uuid.to_string(),
        config_file: vm.path.display().to_string(),
        snapshot_folder,
        log_folder: dir.join("Logs").display().to_string(),
        hardware_uuid: hw.hardware_uuid.unwrap_or(m.uuid).to_string(),
        memory_mb: hw.memory.size_mb,
        page_fusion: hw.memory.page_fusion,
        vram_mb: hw.display.vram_mb,
        cpu_execution_cap: hw.cpu.execution_cap,
        cpu_profile: if hw.cpu.profile.is_empty() { "host".into() } else { hw.cpu.profile.clone() },
        chipset: chipset(hw.platform.chipset),
        firmware: match hw.firmware.kind {
            FirmwareType::Bios => si::Firmware::Bios,
            FirmwareType::Efi => si::Firmware::Efi,
            FirmwareType::Efi32 => si::Firmware::Efi32,
            FirmwareType::Efi64 => si::Firmware::Efi64,
            FirmwareType::EfiDual => si::Firmware::EfiDual,
        },
        cpus: hw.cpu.count,
        platform,
        cpuid_portability_level: hw.cpu.cpuid_portability_level,
        boot_menu: match hw.firmware.boot_menu {
            BootMenuMode::Disabled => si::BootMenu::Disabled,
            BootMenuMode::MenuOnly => si::BootMenu::MenuOnly,
            BootMenuMode::MessageAndMenu => si::BootMenu::MessageAndMenu,
        },
        boot_order: (0..BOOT_POSITIONS)
            .map(|i| match hw.boot_order.get(i).copied().unwrap_or(BootDevice::None) {
                BootDevice::None => si::DeviceType::Null,
                BootDevice::Floppy => si::DeviceType::Floppy,
                BootDevice::Dvd => si::DeviceType::Dvd,
                BootDevice::HardDisk => si::DeviceType::HardDisk,
                BootDevice::Network => si::DeviceType::Network,
            })
            .collect(),
        acpi: hw.firmware.acpi,
        ioapic: hw.firmware.ioapic,
        bios_apic: match hw.firmware.apic_mode {
            ApicMode::Disabled => si::ApicMode::Disabled,
            ApicMode::Apic => si::ApicMode::Apic,
            ApicMode::X2Apic => si::ApicMode::X2Apic,
        },
        time_offset_ms: hw.firmware.time_offset_ms,
        nvram_file: nvram,
        secure_boot: Some(hw.firmware.secure_boot),
        rtc_use_utc: hw.platform.rtc_use_utc,
        iommu: match hw.platform.iommu {
            IommuType::None => si::Iommu::None,
            IommuType::Automatic => si::Iommu::Automatic,
            IommuType::Amd => si::Iommu::Amd,
            IommuType::Intel => si::Iommu::Intel,
        },
        paravirt_provider: paravirt(hw.paravirt.provider),
        effective_paravirt_provider: paravirt(effective_paravirt(hw.paravirt.provider, &m.os_type)),
        paravirt_debug: hw.paravirt.debug.clone(),
        state,
        state_change_ms,
        state_file,
        graphics_controller: match hw.display.controller {
            GraphicsControllerType::None => si::GraphicsController::Null,
            GraphicsControllerType::VBoxVga => si::GraphicsController::VBoxVga,
            GraphicsControllerType::VmSvga => si::GraphicsController::VmSvga,
            GraphicsControllerType::VBoxSvga => si::GraphicsController::VBoxSvga,
            GraphicsControllerType::QemuRamFb => si::GraphicsController::QemuRamFb,
        },
        monitor_count: hw.display.monitors,
        accelerate_3d: hw.display.accelerate_3d,
        teleporter_enabled: hid_on("Teleporter/Enabled"),
        teleporter_port: hid("Teleporter/Port").parse().unwrap_or(0),
        teleporter_address: hid("Teleporter/Address"),
        teleporter_password: hid("Teleporter/Password"),
        tracing_enabled: hid_on("Tracing/Enabled"),
        tracing_allow_vm_access: hid_on("Tracing/AllowVMAccess"),
        tracing_config: hid("Tracing/Config"),
        autostart_enabled: snapshot.map_or(&m.autostart, |s| &s.autostart).enabled || hid_on("Autostart/Enabled"),
        autostart_delay: match snapshot.map_or(&m.autostart, |s| &s.autostart).delay {
            0 => hid("Autostart/Delay").parse().unwrap_or(0),
            d => d,
        },
        default_frontend: hid("DefaultFrontend"),
        vm_process_priority: match hid("VMProcessPriority").as_str() {
            "Flat" => si::VmProcPriority::Flat,
            "Low" => si::VmProcPriority::Low,
            "Normal" => si::VmProcPriority::Normal,
            "High" => si::VmProcPriority::High,
            _ => si::VmProcPriority::Default,
        },
        storage_controllers,
        nics,
        pointing_hid: match hw.hid.pointing {
            PointingHidType::None => si::PointingHid::None,
            PointingHidType::Ps2Mouse => si::PointingHid::Ps2Mouse,
            PointingHidType::UsbMouse => si::PointingHid::UsbMouse,
            PointingHidType::UsbTablet => si::PointingHid::UsbTablet,
            PointingHidType::ComboMouse => si::PointingHid::ComboMouse,
            PointingHidType::UsbMultiTouch => si::PointingHid::UsbMultiTouch,
            PointingHidType::UsbMultiTouchScreenPlusPad => si::PointingHid::Unknown,
        },
        keyboard_hid: match hw.hid.keyboard {
            KeyboardHidType::None => si::KeyboardHid::None,
            KeyboardHidType::Ps2Keyboard => si::KeyboardHid::Ps2Keyboard,
            KeyboardHidType::UsbKeyboard => si::KeyboardHid::UsbKeyboard,
            KeyboardHidType::ComboKeyboard => si::KeyboardHid::ComboKeyboard,
        },
        uarts,
        lpts,
        audio: si::Audio {
            enabled: hw.audio.enabled,
            driver: match hw.audio.driver {
                AudioDriverType::Default => si::AudioDriver::Default,
                AudioDriverType::Null => si::AudioDriver::Null,
                AudioDriverType::Oss => si::AudioDriver::Oss,
                AudioDriverType::Alsa => si::AudioDriver::Alsa,
                AudioDriverType::Pulse => si::AudioDriver::Pulse,
                AudioDriverType::Was => si::AudioDriver::Was,
                AudioDriverType::DirectSound => si::AudioDriver::DirectSound,
                AudioDriverType::CoreAudio => si::AudioDriver::CoreAudio,
                AudioDriverType::Mmpm => si::AudioDriver::Mmpm,
                AudioDriverType::SolAudio => si::AudioDriver::SolAudio,
            },
            controller: match hw.audio.controller {
                AudioControllerType::Ac97 => si::AudioController::Ac97,
                AudioControllerType::Sb16 => si::AudioController::Sb16,
                AudioControllerType::Hda => si::AudioController::Hda,
                AudioControllerType::VirtioSound => si::AudioController::Unknown,
            },
            codec: match hw.audio.codec {
                AudioCodecType::Null => si::AudioCodec::Null,
                AudioCodecType::Sb16 => si::AudioCodec::Sb16,
                AudioCodecType::Stac9700 => si::AudioCodec::Stac9700,
                AudioCodecType::Ad1980 => si::AudioCodec::Ad1980,
                AudioCodecType::Stac9221 => si::AudioCodec::Stac9221,
            },
            enabled_out: hw.audio.enabled_out,
            enabled_in: hw.audio.enabled_in,
        },
        // The settings element, else the value an older oxybox kept in hidden extra data.
        clipboard_mode: match hw.clipboard_mode {
            TransferMode::Disabled => transfer_mode(&hid("Clipboard")),
            t => transfer_mode(t.as_str()),
        },
        clipboard_file_transfers: hw.clipboard_file_transfers || hid_on("ClipboardFileTransfers"),
        dnd_mode: match hw.drag_and_drop {
            TransferMode::Disabled => transfer_mode(&hid("DnD")),
            t => transfer_mode(t.as_str()),
        },
        session_name: if snapshot.is_none() && vm.is_running() { Some("headless".to_string()) } else { None },
        vrde,
        usb_ohci: usb_has(UsbControllerType::Ohci),
        usb_ehci: usb_has(UsbControllerType::Ehci),
        usb_xhci: usb_has(UsbControllerType::Xhci),
        usb_filters: hw
            .usb
            .device_filters
            .iter()
            .map(|f| si::UsbFilter {
                active: f.active,
                name: f.name.clone(),
                vendor_id: f.vendor_id.clone(),
                product_id: f.product_id.clone(),
                revision: f.revision.clone(),
                manufacturer: f.manufacturer.clone(),
                product: f.product.clone(),
                remote: f.remote.clone(),
                serial_number: f.serial_number.clone(),
                masked_interfaces: f.masked_interfaces,
            })
            .collect(),
        pci_assignments: m
            .extra_data
            .iter()
            .filter_map(|(k, v)| {
                let host = k.strip_prefix(HIDDEN_PREFIX)?.strip_prefix("PCI/")?;
                Some(si::PciAssignment {
                    name: String::new(),
                    host_address: u32::from_str_radix(host, 16).ok()?,
                    guest_address: u32::from_str_radix(v, 16).ok()?,
                })
            })
            .collect(),
        bandwidth_groups: hw
            .io
            .bandwidth_groups
            .iter()
            .map(|g| si::BandwidthGroup {
                name: g.name.clone(),
                kind: match g.kind {
                    BandwidthGroupType::Disk => si::BandwidthGroupType::Disk,
                    BandwidthGroupType::Network => si::BandwidthGroupType::Network,
                },
                max_bytes_per_sec: g.max_bytes_per_sec as i64,
            })
            .collect(),
        global_shared_folders: global.shared_folders.iter().map(shared_folder).collect(),
        shared_folders: hw.shared_folders.iter().map(shared_folder).collect(),
        recording,
        description: snapshot.map_or_else(|| m.description.clone(), |s| s.description.clone()),
        vmmdev_testing,
        snapshots,
        memory_balloon_mb: hw.memory_balloon_mb,
        console,
    }
}
