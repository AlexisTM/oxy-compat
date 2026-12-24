// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::path::PathBuf;

use vbox_model::enums::*;
use vbox_model::global::*;
use vbox_model::hardware::*;
use vbox_model::network::{NetworkAdapter, PortForward};
use vbox_model::storage::{Attachment, StorageController};
use vbox_model::machine::{Autostart, AutostopType};
use vbox_model::network::{DhcpGroupCondition, DhcpGroupConditionType, DhcpGroupConfig};
use vbox_model::{Machine, MediaRegistry, Medium, Snapshot, Uuid};
use vbox_settings::xml;
use vbox_settings::{GlobalFile, MachineFile, SettingsVersion as V};

const SAMPLES: [&str; 3] = ["global-1.2.xml", "machine-1.2-linux.xml", "machine-1.2-windows.xml"];

fn sample(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(name)
}

/// Model equality with a short line diff instead of two huge Debug dumps.
fn same<T: PartialEq + std::fmt::Debug>(a: &T, b: &T, ctx: &str) {
    if a == b {
        return;
    }
    let (la, lb) = (format!("{a:#?}"), format!("{b:#?}"));
    let (va, vb): (Vec<_>, Vec<_>) = (la.lines().collect(), lb.lines().collect());
    let mut diff = String::new();
    for i in 0..va.len().max(vb.len()) {
        let (x, y) = (va.get(i).copied().unwrap_or(""), vb.get(i).copied().unwrap_or(""));
        if x != y {
            diff.push_str(&format!("line {i}:\n  - {x}\n  + {y}\n"));
            if diff.len() > 1500 {
                break;
            }
        }
    }
    panic!("{ctx}: models differ\n{diff}");
}

fn u(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn rich_hardware(seed: u128) -> Hardware {
    let mut hw = Hardware { hardware_uuid: Some(u(0xAA00 + seed)), ..Hardware::default() };
    hw.platform.chipset = ChipsetType::Ich9;
    hw.platform.iommu = IommuType::Amd;
    hw.platform.rtc_use_utc = true;
    hw.platform.hpet = true;
    hw.cpu.count = 4;
    hw.cpu.execution_cap = 80;
    hw.cpu.hotplug = true;
    hw.cpu.attached = vec![0, 1, 2];
    hw.cpu.profile = "Intel Core i7-6700K".into();
    hw.cpu.x86.nested_hw_virt = true;
    hw.cpu.x86.x2apic = true;
    hw.cpu.x86.large_pages = true;
    hw.cpu.x86.spec_ctrl = true;
    hw.cpu.x86.l1d_flush_on_vm_entry = true;
    hw.cpu.x86.cpuid_leaves = vec![CpuIdLeaf { leaf: 7, subleaf: 1, eax: 1, ebx: 2, ecx: 3, edx: 4 }];
    hw.memory = Memory { size_mb: 4096, page_fusion: true };
    hw.firmware.kind = FirmwareType::Efi;
    hw.firmware.ioapic = true;
    hw.firmware.boot_menu = BootMenuMode::Disabled;
    hw.firmware.time_offset_ms = -3600000;
    hw.firmware.nvram_path = "vm.nvram".into();
    hw.firmware.logo_display_time_ms = 500;
    hw.boot_order = vec![BootDevice::HardDisk, BootDevice::Dvd, BootDevice::Network, BootDevice::None];
    hw.paravirt = Paravirt { provider: ParavirtProvider::Kvm, debug: "enabled=1".into() };
    hw.hid = Hid { pointing: PointingHidType::UsbTablet, keyboard: KeyboardHidType::UsbKeyboard };
    hw.display = Display { controller: GraphicsControllerType::VmSvga, vram_mb: 128, monitors: 2, accelerate_3d: true, accelerate_2d_video: false };
    hw.vrde.enabled = true;
    hw.vrde.auth_type = AuthType::External;
    hw.vrde.auth_timeout_ms = 10000;
    hw.vrde.properties.insert("TCP/Ports".into(), "5000-5010".into());
    hw.vrde.properties.insert("Security/Method".into(), "TLS".into());
    hw.audio = Audio {
        enabled: true,
        enabled_in: false,
        enabled_out: true,
        controller: AudioControllerType::Hda,
        codec: AudioCodecType::Stac9221,
        driver: AudioDriverType::Pulse,
        properties: [("Debug/Enabled".to_string(), "true".to_string())].into(),
        vmware_device: None,
    };
    hw.usb.controllers = vec![UsbController::new("xHCI", UsbControllerType::Xhci)];
    hw.usb.device_filters = vec![UsbDeviceFilter {
        name: "stick".into(),
        active: true,
        vendor_id: "0781".into(),
        product_id: "5567".into(),
        masked_interfaces: 2,
        ..UsbDeviceFilter::default()
    }];
    hw.io.cache_enabled = false;
    hw.io.cache_size_mb = 32;
    hw.io.bandwidth_groups = vec![
        BandwidthGroup { name: "disk".into(), kind: BandwidthGroupType::Disk, max_bytes_per_sec: 10 * 1024 * 1024 },
        BandwidthGroup { name: "net".into(), kind: BandwidthGroupType::Network, max_bytes_per_sec: 1234567 },
    ];
    hw.memory_balloon_mb = 256;

    let mut sata = StorageController::new("SATA", StorageControllerType::IntelAhci);
    sata.port_count = 4;
    sata.use_host_io_cache = false;
    sata.attachments = vec![
        Attachment { non_rotational: true, discard: true, hot_pluggable: true, bandwidth_group: "disk".into(), ..Attachment::disk(0, 0, u(0xD1)) },
        Attachment { hot_pluggable: false, ..Attachment::dvd(1, 0, Some(u(0xC1))) },
    ];
    let mut nvme = StorageController::new("NVMe", StorageControllerType::NVMe);
    nvme.port_count = 2;
    nvme.attachments = vec![Attachment::disk(0, 0, u(0xD2))];
    let mut vscsi = StorageController::new("VirtioSCSI", StorageControllerType::VirtioScsi);
    vscsi.attachments = vec![Attachment::dvd(0, 0, None)];
    let mut fd = StorageController::new("Floppy", StorageControllerType::I82078);
    fd.attachments = vec![Attachment { kind: DeviceType::Floppy, host_drive: "/dev/fd0".into(), ..Attachment::default() }];
    hw.storage_controllers = vec![sata, nvme, vscsi, fd];

    hw.network_adapters = (0..8)
        .map(|slot| NetworkAdapter { slot, mac_address: format!("0800270000{slot:02X}"), kind: NetworkAdapterType::I82540EM, ..NetworkAdapter::default() })
        .collect();
    let a0 = &mut hw.network_adapters[0];
    a0.enabled = true;
    a0.kind = NetworkAdapterType::Virtio;
    a0.attachment = NetworkAttachmentType::Nat;
    a0.bridged_interface = "eth0".into();
    a0.boot_priority = 1;
    a0.nat.network = "10.9.0.0/24".into();
    a0.nat.dns_proxy = true;
    a0.nat.localhost_reachable = false;
    a0.nat.tftp_boot_file = "pxe.0".into();
    a0.nat.port_forwards = vec![
        PortForward { name: "http".into(), protocol: NatProtocol::Tcp, host_port: 8080, guest_port: 80, ..PortForward::default() },
        PortForward { name: "dns".into(), protocol: NatProtocol::Udp, host_ip: "127.0.0.1".into(), host_port: 5353, guest_ip: "10.9.0.15".into(), guest_port: 53 },
    ];
    a0.nat.port_forwards.sort_by(|a, b| a.name.cmp(&b.name));
    let a1 = &mut hw.network_adapters[1];
    a1.enabled = true;
    a1.attachment = NetworkAttachmentType::Bridged;
    a1.bridged_interface = "br0".into();
    a1.promisc_policy = PromiscModePolicy::AllowAll;
    a1.cable_connected = false;
    a1.line_speed_kbps = 1000000;
    a1.bandwidth_group = "net".into();
    let a2 = &mut hw.network_adapters[2];
    a2.enabled = true;
    a2.attachment = NetworkAttachmentType::Generic;
    a2.generic_driver = "UDPTunnel".into();
    a2.generic_properties.insert("dest".into(), "10.0.0.1".into());
    let a3 = &mut hw.network_adapters[3];
    a3.attachment = NetworkAttachmentType::NatNetwork;
    a3.nat_network = "natnet1".into();
    a3.internal_network = "intnet".into();
    hw.network_adapters[4].attachment = NetworkAttachmentType::HostOnly;
    hw.network_adapters[4].host_only_interface = "vboxnet0".into();

    hw.serial_ports = vec![
        SerialPort { enabled: true, mode: PortMode::Tcp, path: "127.0.0.1:2023".into(), server: true, uart: UartType::U16750, ..SerialPort::standard(0) },
        SerialPort { enabled: true, mode: PortMode::RawFile, path: "/tmp/com2.log".into(), ..SerialPort::standard(1) },
        SerialPort::standard(2),
        SerialPort::standard(3),
    ];
    hw.parallel_ports = vec![
        ParallelPort { slot: 0, enabled: true, io_base: 0x378, irq: 7, path: "/dev/parport0".into() },
        ParallelPort { slot: 1, enabled: false, io_base: 0x278, irq: 5, path: String::new() },
    ];
    hw.shared_folders = vec![SharedFolder {
        name: "share".into(),
        host_path: "/srv/share".into(),
        writable: true,
        auto_mount: true,
        auto_mount_point: "/mnt/share".into(),
        symlink_policy: Some(SymlinkPolicy::AllowedInShareSubtree),
    }];
    hw.guest_properties = vec![GuestProperty {
        name: "/VirtualBox/GuestInfo/OS/Product".into(),
        value: "Linux".into(),
        timestamp: 1_700_000_000_000_000_000,
        flags: "TRANSIENT".into(),
    }];
    hw
}

fn rich_machine() -> Machine {
    let snap = |id: u128, name: &str, children: Vec<Snapshot>| Snapshot {
        uuid: u(id),
        name: name.into(),
        description: format!("about {name}\nsecond line"),
        timestamp: "2024-01-02T03:04:05Z".into(),
        state_file: if id == 0x52 { "Snapshots/{s2}.sav".into() } else { String::new() },
        hardware: rich_hardware(id),
        children,
        autostart: if id == 0x53 { Autostart { enabled: true, delay: 5, autostop: AutostopType::SaveState } } else { Autostart::default() },
    };
    let tree = snap(0x51, "base", vec![snap(0x52, "online", vec![snap(0x54, "deep", vec![])]), snap(0x53, "branch", vec![])]);
    let mut m = Machine {
        uuid: u(0x1234),
        name: "Rich & <Famous>".into(),
        groups: vec!["/work".into(), "/test/linux".into()],
        os_type: "Ubuntu_64".into(),
        description: "multi\nline \"quoted\" description".into(),
        profile: HardwareProfile::Compat,
        state: MachineState::Saved,
        state_file: "Snapshots/{x}.sav".into(),
        snapshot_folder: "Snapshots".into(),
        current_snapshot: Some(u(0x54)),
        current_state_modified: false,
        last_state_change: "2024-05-06T07:08:09Z".into(),
        name_sync: false,
        directory_includes_uuid: true,
        hardware: rich_hardware(0),
        snapshot: Some(Box::new(tree)),
        media: MediaRegistry {
            hard_disks: vec![Medium {
                uuid: u(0xD1),
                location: "disk.vdi".into(),
                format: "VDI".into(),
                description: "system".into(),
                kind: MediumType::Normal,
                children: vec![Medium {
                    uuid: u(0xD3),
                    location: "Snapshots/{d3}.vdi".into(),
                    format: "VDI".into(),
                    auto_reset: true,
                    children: vec![Medium::new(u(0xD4), "Snapshots/{d4}.vdi", "VDI")],
                    ..Medium::default()
                }],
                ..Medium::default()
            }, Medium {
                uuid: u(0xD2),
                location: "data.vmdk".into(),
                format: "VMDK".into(),
                kind: MediumType::Shareable,
                properties: [("AllocationBlockSize".to_string(), "1048576".to_string())].into(),
                ..Medium::default()
            }],
            dvd_images: vec![Medium { uuid: u(0xC1), location: "/iso/ubuntu.iso".into(), format: "RAW".into(), kind: MediumType::Readonly, ..Medium::default() }],
            floppy_images: vec![Medium { uuid: u(0xF1), location: "boot.img".into(), format: "RAW".into(), kind: MediumType::Writethrough, ..Medium::default() }],
        },
        extra_data: [("GUI/LastCloseAction".to_string(), "PowerOff".to_string())].into(),
        autostart: Autostart { enabled: true, delay: 30, autostop: AutostopType::AcpiShutdown },
        encryption: Default::default(),
    };
    m.hardware.firmware.smbios_uuid_little_endian = true;
    m
}

#[test]
fn sample_contents_are_understood() {
    let win = MachineFile::load(&sample("machine-1.2-windows.xml")).unwrap();
    let m = &win.machine;
    assert_eq!(win.version, V::V1_2);
    assert_eq!(m.os_type, "DOS");
    assert_eq!(m.state, MachineState::Aborted);
    assert_eq!(m.description.trim(), "Cash register of the shop.");
    assert_eq!(m.hardware.memory.size_mb, 96);
    assert_eq!(m.hardware.display.vram_mb, 6);
    assert!(!m.hardware.vrde.enabled);
    assert!(!m.hardware.firmware.acpi);
    assert_eq!(m.hardware.boot_order[1], BootDevice::HardDisk);
    let ide = m.hardware.storage_controllers.iter().find(|c| c.bus() == StorageBus::Ide).unwrap();
    assert!(ide.attachment(0, 0).is_some_and(|a| a.kind == DeviceType::HardDisk));
    assert!(ide.attachment(1, 0).is_some_and(|a| a.kind == DeviceType::Dvd));
    let bridged = m.hardware.adapter(2).unwrap();
    assert_eq!(bridged.attachment, NetworkAttachmentType::Bridged);
    assert_eq!(bridged.bridged_interface, "Office");
    assert_eq!(m.hardware.audio.driver, AudioDriverType::Was);
    assert_eq!(m.snapshot_count(), 3);
    assert_eq!(m.find_snapshot(&m.current_snapshot.unwrap()).unwrap().name, "installed");
    assert_eq!(m.extra_data.get("GUI/LastCloseAction").map(String::as_str), Some("shutdown"));

    let lin = MachineFile::load(&sample("machine-1.2-linux.xml")).unwrap();
    assert_eq!(lin.machine.state, MachineState::Saved);
    let nat = lin.machine.hardware.adapter(0).unwrap();
    assert!(nat.enabled && nat.cable_connected);
    assert_eq!(nat.attachment, NetworkAttachmentType::Nat);
    assert_eq!(lin.machine.hardware.adapter(1).unwrap().attachment, NetworkAttachmentType::Bridged);
    assert_eq!(lin.machine.hardware.boot_order, vec![BootDevice::HardDisk, BootDevice::None, BootDevice::Floppy, BootDevice::None]);
    assert_eq!(lin.machine.hardware.audio.driver, AudioDriverType::Alsa);
    assert_eq!(lin.machine.hardware.shared_folders.len(), 2);

    let g = GlobalFile::load(&sample("global-1.2.xml")).unwrap();
    let c = &g.config;
    assert_eq!(c.machines.len(), 2);
    assert_eq!(c.media.hard_disks.len(), 3);
    assert_eq!(c.media.hard_disks[0].format, "VDI");
    assert_eq!(c.media.hard_disks[0].children.len(), 2);
    assert_eq!(c.media.hard_disks[0].children[1].children.len(), 1);
    assert_eq!(c.media.hard_disks[1].format, "iSCSI");
    assert_eq!(c.media.hard_disks[1].location, "iscsi://san.example/lun4");
    assert_eq!(c.media.hard_disks[1].kind, MediumType::Immutable);
    assert_eq!(c.media.dvd_images[0].location, "d:/discs/setup.iso");
    assert_eq!(c.usb_device_filters[1].vendor_id, "ExampleCorp");
    assert_eq!(c.usb_device_filters[1].action, Some(UsbFilterAction::Ignore));
    assert_eq!(c.dhcp_servers.len(), 1, "pre-1.7 files get the default DHCP server");
}

/// parse, write, parse: same model; a second write is byte identical.
fn assert_round_trip_machine(text: &str) -> (MachineFile, String) {
    let first = MachineFile::parse(text).unwrap();
    let out1 = first.to_xml();
    let second = MachineFile::parse(&out1).unwrap_or_else(|e| panic!("{e}\n{out1}"));
    same(&first.machine, &second.machine, "round trip");
    let out2 = second.to_xml();
    assert_eq!(out1, out2, "second write is not byte stable");
    (second, out1)
}

#[test]
fn samples_round_trip() {
    for p in SAMPLES.map(sample) {
        let text = std::fs::read_to_string(&p).unwrap();
        let root = xml::parse(&text).unwrap().root;
        if root.child("Global").is_some() {
            let a = GlobalFile::parse(&text).unwrap();
            let out1 = a.to_xml();
            let b = GlobalFile::parse(&out1).unwrap();
            assert_eq!(a.config, b.config, "{}", p.display());
            assert_eq!(out1, b.to_xml(), "{}", p.display());
        } else {
            let (mf, out) = assert_round_trip_machine(&text);
            assert!(mf.version >= V::V1_7, "{}", p.display());
            assert!(out.contains("version=\"1."), "{}", p.display());
        }
    }
}

#[test]
fn rich_machine_survives_every_version() {
    let m = rich_machine();
    vbox_model::validate_machine(&m).unwrap();
    for minor in 3..=22 {
        let v = V::from_minor(minor);
        let f = MachineFile::with_version(m.clone(), v);
        let text = f.to_xml();
        let back = MachineFile::parse(&text).unwrap_or_else(|e| panic!("1.{minor}: {e}\n{text}"));
        same(&back.machine, &m, &format!("written from 1.{minor}"));
        assert_eq!(back.to_xml(), text, "1.{minor}: second write not byte stable");
        assert!(back.version >= V::V1_20, "symlink policy needs 1.20, got {}", back.version);
    }
}

fn minimal_machine() -> Machine {
    let mut m = Machine { uuid: u(0x77), name: "min".into(), os_type: "WindowsXP".into(), ..Machine::default() };
    m.hardware.paravirt.provider = ParavirtProvider::Legacy;
    m.hardware.audio.driver = AudioDriverType::Alsa;
    m.hardware.cpu.x86.long_mode = None;
    m.hardware.firmware.smbios_uuid_little_endian = false;
    m.hardware.firmware.auto_serial_number = false;
    let mut ide = StorageController::new("IDE Controller", StorageControllerType::Piix3);
    ide.attachments = vec![Attachment::disk(0, 0, u(0xD1)), Attachment::dvd(1, 0, None)];
    m.hardware.storage_controllers = vec![ide];
    m
}

#[test]
fn clipboard_and_drag_and_drop_settings() {
    let mut m = minimal_machine();
    m.hardware.clipboard_mode = TransferMode::HostToGuest;
    m.hardware.clipboard_file_transfers = true;
    m.hardware.drag_and_drop = TransferMode::GuestToHost;
    let out = MachineFile::new(m.clone()).to_xml();
    assert!(out.contains("<Clipboard mode=\"HostToGuest\" fileTransfersEnabled=\"true\"/>"), "{out}");
    assert!(out.contains("<DragAndDrop mode=\"GuestToHost\"/>"), "{out}");
    let (f, _) = assert_round_trip_machine(&out);
    assert_eq!(f.machine.hardware.clipboard_mode, TransferMode::HostToGuest);
    assert!(f.machine.hardware.clipboard_file_transfers);
    assert_eq!(f.machine.hardware.drag_and_drop, TransferMode::GuestToHost);
}

#[test]
fn version_stays_when_no_feature_needs_more() {
    let m = minimal_machine();
    assert_eq!(MachineFile::with_version(m.clone(), V::V1_7).write_version(), V::V1_7);
    assert_eq!(MachineFile::with_version(m.clone(), V::V1_12).write_version(), V::V1_12);
    assert_eq!(MachineFile::with_version(m, V::V1_3).write_version(), V::V1_7, "nothing older than 1.7 is written");
}

#[test]
fn version_bumps_follow_features() {
    type Mutation = fn(&mut Machine);
    let cases: Vec<(&str, Mutation, V)> = vec![
        ("2D video", |m| m.hardware.display.accelerate_2d_video = true, V::V1_8),
        ("EFI", |m| m.hardware.firmware.kind = FirmwareType::Efi, V::V1_9),
        ("second DVD", |m| m.hardware.storage_controllers[0].attachments.push(Attachment::dvd(1, 1, None)), V::V1_9),
        ("host cache off", |m| m.hardware.storage_controllers[0].use_host_io_cache = false, V::V1_10),
        ("RTC UTC", |m| m.hardware.platform.rtc_use_utc = true, V::V1_10),
        ("HPET", |m| m.hardware.platform.hpet = true, V::V1_10),
        ("NAT tuning", |m| {
            let mut a = NetworkAdapter::new(0);
            a.enabled = true;
            a.attachment = NetworkAttachmentType::Nat;
            a.nat.mtu = 1400;
            a.nat.localhost_reachable = true;
            m.hardware.network_adapters.push(a);
        }, V::V1_10),
        ("ICH9", |m| m.hardware.platform.chipset = ChipsetType::Ich9, V::V1_11),
        ("HDA", |m| m.hardware.audio.controller = AudioControllerType::Hda, V::V1_11),
        ("machine media registry", |m| m.media.hard_disks.push(Medium::new(u(0xD1), "a.vdi", "VDI")), V::V1_11),
        ("execution cap", |m| m.hardware.cpu.execution_cap = 50, V::V1_11),
        ("promiscuous", |m| {
            let mut a = NetworkAdapter::new(1);
            a.promisc_policy = PromiscModePolicy::AllowNetwork;
            m.hardware.network_adapters.push(a);
        }, V::V1_12),
        ("groups", |m| m.groups = vec!["/lab".into()], V::V1_13),
        ("odd bandwidth", |m| {
            m.hardware.io.bandwidth_groups.push(BandwidthGroup { name: "b".into(), kind: BandwidthGroupType::Disk, max_bytes_per_sec: 1500 })
        }, V::V1_13),
        ("VMSVGA", |m| m.hardware.display.controller = GraphicsControllerType::VmSvga, V::V1_14),
        ("long mode", |m| m.hardware.cpu.x86.long_mode = Some(true), V::V1_14),
        ("KVM paravirt", |m| m.hardware.paravirt.provider = ParavirtProvider::Kvm, V::V1_15),
        ("xHCI", |m| m.hardware.usb.controllers.push(UsbController::new("XHCI", UsbControllerType::Xhci)), V::V1_15),
        ("hot-pluggable IDE disk", |m| m.hardware.storage_controllers[0].attachments[0].hot_pluggable = true, V::V1_15),
        ("NVMe", |m| m.hardware.storage_controllers.push(StorageController::new("NVMe", StorageControllerType::NVMe)), V::V1_16),
        ("X2APIC", |m| m.hardware.cpu.x86.x2apic = true, V::V1_16),
        ("nested HW virt", |m| m.hardware.cpu.x86.nested_hw_virt = true, V::V1_17),
        ("16750 UART", |m| m.hardware.serial_ports.push(SerialPort { uart: UartType::U16750, ..SerialPort::standard(0) }), V::V1_17),
        ("virtio-scsi", |m| m.hardware.storage_controllers.push(StorageController::new("VirtioSCSI", StorageControllerType::VirtioScsi)), V::V1_18),
        ("NVRAM path", |m| m.hardware.firmware.nvram_path = "x.nvram".into(), V::V1_18),
        ("IOMMU", |m| m.hardware.platform.iommu = IommuType::Automatic, V::V1_19),
        ("default audio driver", |m| m.hardware.audio.driver = AudioDriverType::Default, V::V1_19),
        ("ARM", |m| {
            m.hardware.platform.architecture = PlatformArchitecture::Arm;
            m.hardware.platform.chipset = ChipsetType::Armv8Virtual;
            m.hardware.firmware.kind = FirmwareType::Efi64;
            m.hardware.cpu.x86 = CpuX86::default();
        }, V::V1_20),
        ("symlink policy", |m| m.hardware.shared_folders.push(SharedFolder {
            name: "s".into(),
            host_path: "/s".into(),
            symlink_policy: Some(SymlinkPolicy::Forbidden),
            ..SharedFolder::default()
        }), V::V1_20),
        ("NAT TFTP", |m| {
            let mut a = NetworkAdapter::new(0);
            a.enabled = true;
            a.attachment = NetworkAttachmentType::Nat;
            a.nat.enable_tftp = true;
            a.nat.localhost_reachable = true;
            m.hardware.network_adapters.push(a);
        }, V::V1_21),
    ];
    for (what, mutate, expect) in cases {
        let mut m = minimal_machine();
        mutate(&mut m);
        let f = MachineFile::with_version(m.clone(), V::V1_7);
        assert_eq!(f.write_version(), expect, "{what}");
        let back = MachineFile::parse(&f.to_xml()).unwrap();
        assert_eq!(back.version, expect, "{what}");
        same(&back.machine, &m, what);
        // Starting newer than needed never lowers the version.
        assert_eq!(MachineFile::with_version(m, V::V1_22).write_version(), V::V1_22, "{what}");
    }
}

#[test]
fn snapshot_hardware_drives_bumps_too() {
    let mut m = minimal_machine();
    let mut hw = m.hardware.clone();
    hw.platform.chipset = ChipsetType::Ich9;
    m.snapshot = Some(Box::new(Snapshot { uuid: u(9), name: "s".into(), timestamp: "2020-01-01T00:00:00Z".into(), hardware: hw, ..Snapshot::default() }));
    m.current_snapshot = Some(u(9));
    assert_eq!(MachineFile::with_version(m, V::V1_7).write_version(), V::V1_11);
}

const LEGACY_1_3: &str = r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.innotek.de/VirtualBox-settings" version="1.3-linux">
  <Machine uuid="{c0ffee00-0000-4000-8000-000000000001}" name="old" OSType="winxp" lastStateChange="2008-08-01T10:00:00Z">
    <Hardware>
      <CPU><CPUCount count="2"/></CPU>
      <Memory RAMSize="512"/>
      <Boot><Order position="1" device="DVD"/><Order position="2" device="HardDisk"/></Boot>
      <Display VRAMSize="12" MonitorCount="2" Accelerate3D="true"/>
      <RemoteDisplay enabled="false" port="3390" authType="external"/>
      <BIOS>
        <ACPI enabled="true"/>
        <IOAPIC enabled="true"/>
        <BootMenu mode="menuonly"/>
        <IDEController type="PIIX4"/>
      </BIOS>
      <SATAController enabled="true" PortCount="3"/>
      <DVDDrive passthrough="false"><HostDrive src="/dev/cdrom"/></DVDDrive>
      <FloppyDrive enabled="true"><Image uuid="{c0ffee00-0000-4000-8000-0000000000f1}"/></FloppyDrive>
      <USBController enabled="true" enabledEhci="true">
        <DeviceFilter name="f" active="true" vendorid="1234" productid="abcd"/>
      </USBController>
      <Network>
        <Adapter slot="0" enabled="true" MACAddress="080027AABBCC" cable="true" type="82540EM"><NAT/></Adapter>
        <Adapter slot="1" enabled="true" MACAddress="080027AABBCD" cable="true"><HostInterface name="eth1"/></Adapter>
      </Network>
      <Uart><Port slot="0" enabled="true" IOBase="0x3f8" IRQ="4" hostMode="HostPipe" path="/tmp/pipe" server="true"/></Uart>
      <Lpt><Port slot="0" enabled="false" IOBase="0x378" IRQ="7"/></Lpt>
      <AudioAdapter controller="SB16" driver="oss" enabled="true"/>
      <Guest MemoryBalloonSize="64"/>
    </Hardware>
    <HardDiskAttachments>
      <HardDiskAttachment hardDisk="{c0ffee00-0000-4000-8000-0000000000d1}" bus="IDE" channel="0" device="0"/>
      <HardDiskAttachment hardDisk="{c0ffee00-0000-4000-8000-0000000000d2}" bus="SATA" channel="2" device="0"/>
    </HardDiskAttachments>
  </Machine>
</VirtualBox>
"#;

#[test]
fn legacy_1_3_layout_is_converted() {
    let f = MachineFile::parse(LEGACY_1_3).unwrap();
    let m = &f.machine;
    assert_eq!(m.os_type, "WindowsXP");
    assert_eq!(m.hardware.version, "1");
    assert_eq!(m.hardware.cpu.count, 2);
    assert_eq!(m.hardware.display.monitors, 2);
    assert!(m.hardware.display.accelerate_3d);
    assert_eq!(m.hardware.vrde.auth_type, AuthType::External);
    assert_eq!(m.hardware.vrde.properties["TCP/Ports"], "3390");
    assert_eq!(m.hardware.firmware.boot_menu, BootMenuMode::MenuOnly);
    assert!(!m.hardware.cpu.x86.pae, "PAE defaulted off before 1.9");
    let names: Vec<_> = m.hardware.storage_controllers.iter().map(|c| (c.name.as_str(), c.kind)).collect();
    assert_eq!(
        names,
        [("IDE Controller", StorageControllerType::Piix4), ("SATA Controller", StorageControllerType::IntelAhci), ("Floppy Controller", StorageControllerType::I82078)]
    );
    let ide = &m.hardware.storage_controllers[0];
    assert_eq!(ide.attachment(1, 0).unwrap().host_drive, "/dev/cdrom");
    let sata = &m.hardware.storage_controllers[1];
    assert_eq!(sata.port_count, 3);
    assert!(sata.attachment(2, 0).unwrap().hot_pluggable, "AHCI ports were hot-pluggable");
    assert_eq!(m.hardware.usb.controllers.len(), 2);
    assert_eq!(m.hardware.usb.device_filters[0].product_id, "abcd");
    assert_eq!(m.hardware.adapter(0).unwrap().kind, NetworkAdapterType::I82540EM);
    assert_eq!(m.hardware.adapter(1).unwrap().attachment, NetworkAttachmentType::Bridged);
    assert_eq!(m.hardware.serial_ports[0].mode, PortMode::HostPipe);
    assert_eq!(m.hardware.audio.driver, AudioDriverType::Oss);
    assert_eq!(m.hardware.memory_balloon_mb, 64);
    let (back, out) = assert_round_trip_machine(LEGACY_1_3);
    assert_eq!(back.version, V::V1_7);
    assert!(out.contains("<StorageControllers>") && !out.contains("HardDiskAttachments"));
    assert!(out.contains("<DVDDrive"), "1.7 keeps DVD drives under Hardware");
}

const MODERN_UNKNOWN: &str = r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.19-linux" futureRoot="r">
  <Machine uuid="{c0ffee00-0000-4000-8000-000000000002}" name="vm" OSType="Ubuntu_64" snapshotFolder="Snapshots" lastStateChange="2024-01-01T00:00:00Z" processPriority="High" icon="QUJD">
    <!-- keep me -->
    <MediaRegistry>
      <HardDisks>
        <HardDisk uuid="{c0ffee00-0000-4000-8000-0000000000d1}" location="vm.vdi" format="VDI" type="Normal" futureMedium="1">
          <FutureMediumChild a="b"/>
        </HardDisk>
      </HardDisks>
    </MediaRegistry>
    <ExtraData>
      <ExtraDataItem name="GUI/Geometry" value="1,2,3,4"/>
    </ExtraData>
    <Hardware clipboardMode="Bidirectional">
      <Memory RAMSize="2048"/>
      <Display controller="VMSVGA" VRAMSize="16"/>
      <BIOS>
        <IOAPIC enabled="true"/>
        <NVRAM path="vm.nvram" keyId="k1" keyStore="s1"/>
        <SmbiosUuidLittleEndian enabled="true"/>
      </BIOS>
      <TrustedPlatformModule type="v2_0" location=""/>
      <Network>
        <Adapter slot="0" enabled="true" MACAddress="080027000001" type="82540EM" futureNic="x">
          <NAT localhost-reachable="false"/>
        </Adapter>
      </Network>
      <AudioAdapter driver="Pulse" enabled="true" enabledOut="true" useDefault="true"/>
      <DragAndDrop mode="Bidirectional"/>
      <StorageControllers>
        <StorageController name="SATA" type="AHCI" PortCount="1" useHostIOCache="false" Bootable="true" IDE0MasterEmulationPort="0" IDE0SlaveEmulationPort="1" IDE1MasterEmulationPort="2" IDE1SlaveEmulationPort="3" futureCtl="y">
          <AttachedDevice type="HardDisk" hotpluggable="false" port="0" device="0" futureAtt="z">
            <Image uuid="{c0ffee00-0000-4000-8000-0000000000d1}"/>
          </AttachedDevice>
        </StorageController>
      </StorageControllers>
      <RTC localOrUTC="UTC"/>
      <CPU count="2">
        <HardwareVirtExLargePages enabled="false"/>
        <PAE enabled="true"/>
        <LongMode enabled="true"/>
        <X2APIC enabled="true"/>
        <FutureCpuFeature enabled="true"/>
      </CPU>
    </Hardware>
    <Debugging><Tracing enabled="false" allowTracingToAccessVM="false" config=""/></Debugging>
    <Recording enabled="false"><Screen id="0" enabled="true"/></Recording>
  </Machine>
</VirtualBox>
"#;

#[test]
fn unknown_elements_and_attributes_survive() {
    let (f, out) = assert_round_trip_machine(MODERN_UNKNOWN);
    assert_eq!(f.version, V::V1_19);
    for needle in [
        "futureRoot=\"r\"",
        "processPriority=\"High\"",
        "icon=\"QUJD\"",
        "<!-- keep me -->",
        "futureMedium=\"1\"",
        "<FutureMediumChild a=\"b\"/>",
        "clipboardMode=\"Bidirectional\"",
        "keyId=\"k1\" keyStore=\"s1\"",
        "<TrustedPlatformModule type=\"v2_0\" location=\"\"/>",
        "futureNic=\"x\"",
        "<DragAndDrop mode=\"Bidirectional\"/>",
        "futureCtl=\"y\"",
        "futureAtt=\"z\"",
        "<FutureCpuFeature enabled=\"true\"/>",
        "<Debugging>",
        "<Screen id=\"0\" enabled=\"true\"/>",
    ] {
        assert!(out.contains(needle), "lost {needle}\n{out}");
    }
    let m = &f.machine;
    assert_eq!(m.hardware.drag_and_drop, TransferMode::Bidirectional, "stored setting read into the model");
    assert_eq!(m.hardware.firmware.nvram_path, "vm.nvram");
    assert!(!m.hardware.adapter(0).unwrap().nat.localhost_reachable);
    assert_eq!(m.hardware.audio.driver, AudioDriverType::Default);
    // Unknown siblings keep their place relative to known ones.
    let tpm = out.find("<TrustedPlatformModule").unwrap();
    assert!(out.find("<BIOS>").unwrap() < tpm && tpm < out.find("<Network>").unwrap());
}

#[test]
fn unknown_content_survives_model_edits_and_bumps() {
    let mut f = MachineFile::parse(MODERN_UNKNOWN).unwrap();
    f.machine.hardware.memory.size_mb = 8192;
    f.machine.hardware.display.controller = GraphicsControllerType::VBoxVga;
    f.machine.hardware.display.vram_mb = 8;
    // Symlink policy forces 1.20: CPU and friends move into <Platform>.
    f.machine.hardware.shared_folders.push(SharedFolder {
        name: "s".into(),
        host_path: "/s".into(),
        symlink_policy: Some(SymlinkPolicy::AllowedToAnyTarget),
        ..SharedFolder::default()
    });
    let out = f.to_xml();
    let back = MachineFile::parse(&out).unwrap();
    assert_eq!(back.version, V::V1_20);
    assert_eq!(back.machine, f.machine);
    assert!(out.contains("RAMSize=\"8192\""));
    assert!(!out.contains("<Display"), "default display is omitted\n{out}");
    assert!(out.contains("<FutureCpuFeature enabled=\"true\"/>"));
    let platform = out.find("<Platform architecture=\"x86\">").expect("platform element");
    assert!(out.find("<FutureCpuFeature").unwrap() > platform, "CPU extras moved with the CPU\n{out}");
    assert!(out.contains("futureCtl=\"y\"") && out.contains("<Debugging>"));

    // Removing an item drops its unknown attributes with it.
    let mut g = MachineFile::parse(MODERN_UNKNOWN).unwrap();
    g.machine.hardware.storage_controllers.clear();
    g.machine.media = MediaRegistry::default();
    let out = g.to_xml();
    assert!(!out.contains("futureCtl") && !out.contains("futureMedium"));
}

#[test]
fn save_is_atomic_and_backs_up_on_first_bump() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vm.vbox");
    std::fs::write(&path, LEGACY_1_3).unwrap();
    let mut f = MachineFile::load(&path).unwrap();
    f.machine.hardware.platform.chipset = ChipsetType::Ich9;
    f.save(&path).unwrap();
    assert!(dir.path().join("vm-1.3-linux.vbox").exists(), "VirtualBox style backup of the old version");
    let saved = MachineFile::load(&path).unwrap();
    assert_eq!(saved.version, V::V1_11);
    assert_eq!(saved.machine, f.machine);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp")).collect();
    assert!(leftovers.is_empty());
    // A save without a bump does not create more backups.
    let mut again = saved;
    again.save(&path).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn compat_defaults_round_trip_for_every_os_type() {
    for t in vbox_model::ostype::all() {
        let m = Machine::new("vm", t.id, HardwareProfile::Compat);
        vbox_model::validate_machine(&m).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        let text = MachineFile::new(m.clone()).to_xml();
        let back = MachineFile::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        same(&back.machine, &m, t.id);
    }
}

#[test]
fn encrypted_and_broken_files_are_rejected() {
    let enc = r#"<VirtualBox version="1.19-linux"><MachineEncrypted uuid="{c0ffee00-0000-4000-8000-000000000002}"/></VirtualBox>"#;
    assert!(MachineFile::parse(enc).unwrap_err().to_string().contains("Required MachineEncrypted/@keyId attribute is missing"));
    assert!(MachineFile::parse(r#"<VirtualBox version="0.9"><Machine/></VirtualBox>"#).is_err());
    assert!(MachineFile::parse(r#"<VirtualBox version="1.19-linux"><Machine uuid="{c0ffee00-0000-4000-8000-000000000002}" name="x"/></VirtualBox>"#)
        .unwrap_err()
        .to_string()
        .contains("Hardware"));
    let no_cur = r#"<VirtualBox version="1.19-linux"><Machine uuid="{c0ffee00-0000-4000-8000-000000000002}" name="x"><Hardware><Memory RAMSize="64"/></Hardware><Snapshot uuid="{c0ffee00-0000-4000-8000-000000000003}" name="s" timeStamp="2020-01-01T00:00:00Z"><Hardware><Memory RAMSize="64"/></Hardware></Snapshot></Machine></VirtualBox>"#;
    assert!(MachineFile::parse(no_cur).unwrap_err().to_string().contains("currentSnapshot"));
}

#[test]
fn deep_snapshot_tree_round_trips() {
    let mut m = minimal_machine();
    let mut node = Snapshot { uuid: u(0x10_000 + 249), name: "s249".into(), timestamp: "2020-01-01T00:00:00Z".into(), hardware: m.hardware.clone(), ..Snapshot::default() };
    for i in (0..249u128).rev() {
        node = Snapshot { uuid: u(0x10_000 + i), name: format!("s{i}"), timestamp: "2020-01-01T00:00:00Z".into(), hardware: m.hardware.clone(), children: vec![node], ..Snapshot::default() };
    }
    m.snapshot = Some(Box::new(node));
    m.current_snapshot = Some(u(0x10_000 + 249));
    let text = MachineFile::with_version(m.clone(), V::V1_7).to_xml();
    let back = MachineFile::parse(&text).unwrap();
    assert_eq!(back.machine.snapshot_count(), 250);
    assert_eq!(back.machine, m);
}

fn rich_global() -> GlobalConfig {
    GlobalConfig {
        system_properties: SystemProperties {
            default_machine_folder: "/home/u/VirtualBox VMs".into(),
            default_hard_disk_format: "VDI".into(),
            log_history_count: 5,
            exclusive_hw_virt: true,
            proxy_mode: 2,
            proxy_url: "http://proxy:3128".into(),
            ..SystemProperties::default()
        },
        machines: vec![MachineEntry { uuid: u(1), settings_file: "/vms/a/a.vbox".into() }],
        media: MediaRegistry {
            hard_disks: vec![Medium { children: vec![Medium::new(u(0xE2), "/d/child.vdi", "VDI")], ..Medium::new(u(0xE1), "/d/base.vdi", "VDI") }],
            ..MediaRegistry::default()
        },
        dhcp_servers: vec![DhcpServer {
            network_name: "HostInterfaceNetworking-vboxnet0".into(),
            ip_address: "192.168.56.100".into(),
            network_mask: "255.255.255.0".into(),
            lower_ip: "192.168.56.101".into(),
            upper_ip: "192.168.56.254".into(),
            enabled: true,
            global: DhcpConfig {
                default_lease_secs: 600,
                options: [(6, DhcpOption { value: "8.8.8.8".into(), encoding: DhcpOptionEncoding::Normal })].into(),
                ..DhcpConfig::default()
            },
            hosts: vec![DhcpHostConfig { vm_name: "a".into(), slot: 0, fixed_address: "192.168.56.10".into(), ..DhcpHostConfig::default() }],
            groups: vec![DhcpGroupConfig {
                name: "lab".into(),
                conditions: vec![
                    DhcpGroupCondition { inclusive: true, kind: DhcpGroupConditionType::MacWildcard, value: "08:00:27:*".into() },
                    DhcpGroupCondition { inclusive: false, kind: DhcpGroupConditionType::VendorClassId, value: "MSFT 5.0".into() },
                ],
                config: DhcpConfig { max_lease_secs: 900, ..DhcpConfig::default() },
            }],
        }],
        nat_networks: vec![NatNetwork {
            name: "natnet1".into(),
            network: "10.0.5.0/24".into(),
            port_forwards4: vec![PortForward { name: "ssh".into(), host_port: 2222, guest_ip: "10.0.5.4".into(), guest_port: 22, ..PortForward::default() }],
            loopback_mappings: vec![LoopbackMapping { address: "127.0.0.1".into(), offset: 2 }],
            ..NatNetwork::default()
        }],
        host_only_networks: vec![HostOnlyNetwork { name: "HostOnly1".into(), id: u(0x40), ..HostOnlyNetwork::default() }],
        host_only_interfaces: vec![HostOnlyInterface { name: "vboxnet0".into(), ipv4_address: "192.168.56.1".into(), ipv4_mask: "255.255.255.0".into(), ..Default::default() }],
        shared_folders: vec![],
        usb_device_filters: vec![UsbDeviceFilter { name: "hold".into(), active: true, action: Some(UsbFilterAction::Hold), ..UsbDeviceFilter::default() }],
        extra_data: [("GUI/Language".to_string(), "en".to_string())].into(),
    }
}

#[test]
fn global_config_round_trips_and_bumps() {
    let g = rich_global();
    vbox_model::validate_global(&g).unwrap();
    for minor in [7u32, 14, 19, 22] {
        let f = GlobalFile::with_version(g.clone(), V::from_minor(minor));
        assert_eq!(f.write_version(), V::from_minor(minor.max(19)), "host-only networks need 1.19");
        let text = f.to_xml();
        let back = GlobalFile::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(back.config, g, "1.{minor}\n{text}");
        assert_eq!(back.to_xml(), text);
        assert!(text.contains("name=\"HostOnly/vboxnet0/IPAddress\""));
    }
    let mut plain = g.clone();
    plain.host_only_networks.clear();
    plain.nat_networks.clear();
    assert_eq!(GlobalFile::with_version(plain.clone(), V::V1_12).write_version(), V::V1_12);
    plain.system_properties.exclusive_hw_virt = false;
    assert_eq!(GlobalFile::with_version(plain.clone(), V::V1_12).write_version(), V::V1_20);
    plain.shared_folders.push(SharedFolder { name: "g".into(), host_path: "/g".into(), ..SharedFolder::default() });
    assert_eq!(GlobalFile::with_version(plain, V::V1_12).write_version(), V::V1_21);
}

#[test]
fn global_unknown_content_survives() {
    let text = r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.12-linux">
  <Global>
    <ExtraData><ExtraDataItem name="a" value="b"/></ExtraData>
    <MachineRegistry><MachineEntry uuid="{c0ffee00-0000-4000-8000-000000000001}" src="/v/a.vbox" pinned="yes"/></MachineRegistry>
    <NetserviceRegistry>
      <DHCPServers>
        <DHCPServer networkName="n" IPAddress="10.0.0.1" networkMask="255.0.0.0" lowerIP="10.0.0.2" upperIP="10.0.0.9" enabled="1">
          <Group name="g1"><Condition inclusive="true" type="0" value="08:00:27:*"/></Group>
        </DHCPServer>
      </DHCPServers>
    </NetserviceRegistry>
    <SystemProperties defaultMachineFolder="/v" LogHistoryCount="3" proxyMode="0" exclusiveHwVirt="true" defaultVDIFolder="old"/>
    <USBDeviceFilters/>
    <USBDeviceSources><USBDeviceSource name="usbip" backend="USBIP" address="h" id="1"/></USBDeviceSources>
    <Updates enabled="true"><Host enabled="true" channel="0" checkFreqSec="86400" checkCount="2"/></Updates>
  </Global>
</VirtualBox>
"#;
    let a = GlobalFile::parse(text).unwrap();
    let out = a.to_xml();
    for needle in ["pinned=\"yes\"", "<Group name=\"g1\">", "defaultVDIFolder=\"old\"", "<USBDeviceSource name=\"usbip\"", "checkFreqSec=\"86400\""] {
        assert!(out.contains(needle), "lost {needle}\n{out}");
    }
    let b = GlobalFile::parse(&out).unwrap();
    assert_eq!(a.config, b.config);
    assert_eq!(out, b.to_xml());
}

#[test]
fn unknown_content_follows_layout_moves() {
    let text = r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.12-linux">
  <Machine uuid="{c0ffee00-0000-4000-8000-000000000009}" name="mv" OSType="Debian" lastStateChange="2012-01-01T00:00:00Z">
    <Hardware>
      <Memory RAMSize="256"/>
      <BIOS>
        <IOAPIC enabled="true"/>
        <FutureBios x="1"/>
      </BIOS>
      <CPU count="1">
        <HardwareVirtExLargePages enabled="false"/>
        <PAE enabled="true"/>
      </CPU>
    </Hardware>
    <StorageControllers>
      <StorageController name="IDE Controller" type="PIIX4" PortCount="2" useHostIOCache="true" Bootable="true" futureCtl="kept"/>
    </StorageControllers>
  </Machine>
</VirtualBox>
"#;
    let mut f = MachineFile::parse(text).unwrap();
    assert_eq!(f.version, V::V1_12);
    f.machine.hardware.cpu.x86.nested_hw_virt = true;
    let out = f.to_xml();
    assert!(out.contains("version=\"1.17-linux\""), "{out}");
    let hw = out.find("<Hardware").unwrap();
    let ctl = out.find("futureCtl=\"kept\"").expect("controller extras kept");
    assert!(ctl > hw && ctl < out.find("</Hardware>").unwrap(), "controllers moved under Hardware\n{out}");
    assert_eq!(out.matches("<StorageControllers>").count(), 1);

    f.machine.hardware.audio.controller = AudioControllerType::VirtioSound;
    let out = f.to_xml();
    assert!(out.contains("version=\"1.20-linux\""));
    let fw = out.find("<Firmware>").expect("settings live in Firmware from 1.20");
    assert!(out.find("<FutureBios x=\"1\"/>").is_some_and(|i| i > fw), "{out}");
    assert_eq!(out.matches("FutureBios").count(), 1, "{out}");
    let back = MachineFile::parse(&out).unwrap();
    assert_eq!(back.machine, f.machine);
}

fn autostart_doc(version: &str, autostart: &str) -> String {
    format!(
        r#"<VirtualBox xmlns="http://www.virtualbox.org/" version="{version}-linux"><Machine uuid="{{c0ffee00-0000-4000-8000-000000000009}}" name="auto" OSType="Linux26"><Hardware><Memory RAMSize="64"/></Hardware>{autostart}</Machine></VirtualBox>"#
    )
}

#[test]
fn autostart_follows_version_rules() {
    let el = r#"<Autostart enabled="true" delay="12" autostop="AcpiShutdown"/>"#;
    let want = Autostart { enabled: true, delay: 12, autostop: AutostopType::AcpiShutdown };
    for v in ["1.13", "1.15", "1.17", "1.19"] {
        let (f, out) = assert_round_trip_machine(&autostart_doc(v, el));
        assert_eq!(f.machine.autostart, want, "{v}");
        assert!(f.version >= V::parse(v).unwrap());
        assert!(out.contains(r#"<Autostart enabled="true" delay="12" autostop="AcpiShutdown"/>"#), "{v}\n{out}");
    }
    // VirtualBox ignores the element before 1.13 and so do we.
    let old = MachineFile::parse(&autostart_doc("1.12", el)).unwrap();
    assert!(old.machine.autostart.is_default());
    assert!(!old.to_xml().contains("Autostart"));

    let mut m = minimal_machine();
    m.autostart = want;
    let f = MachineFile::with_version(m.clone(), V::V1_12);
    assert_eq!(f.write_version(), V::V1_13, "non-default autostart needs 1.13");
    let back = MachineFile::parse(&f.to_xml()).unwrap();
    assert_eq!(back.machine.autostart, want);
    m.autostart = Autostart::default();
    assert!(!MachineFile::with_version(m, V::V1_19).to_xml().contains("Autostart"), "defaults are left out");

    // Turning autostart off on a file that had it drops the element.
    let mut f = MachineFile::parse(&autostart_doc("1.19", el)).unwrap();
    f.machine.autostart = Autostart::default();
    assert!(!f.to_xml().contains("Autostart"));

    let bad = MachineFile::parse(&autostart_doc("1.19", r#"<Autostart enabled="true" autostop="Hibernate"/>"#)).unwrap_err();
    assert!(bad.to_string().contains("Invalid value 'Hibernate' for Autostart/@autostop attribute"), "{bad}");
}

#[test]
fn snapshot_autostart_round_trips_and_bumps() {
    let mut m = minimal_machine();
    let s = Snapshot { uuid: u(9), name: "s".into(), timestamp: "2020-01-01T00:00:00Z".into(), hardware: m.hardware.clone(), autostart: Autostart { enabled: false, delay: 3, autostop: AutostopType::PowerOff }, ..Snapshot::default() };
    m.snapshot = Some(Box::new(s));
    m.current_snapshot = Some(u(9));
    let f = MachineFile::with_version(m.clone(), V::V1_12);
    assert_eq!(f.write_version(), V::V1_13, "a snapshot's autostart needs 1.13 too");
    let text = f.to_xml();
    let back = MachineFile::parse(&text).unwrap();
    same(&back.machine, &m, "snapshot autostart");
    assert_eq!(back.to_xml(), text);
}

#[test]
fn vmware_identities_round_trip_through_extra_data() {
    let mut m = Machine::new("vmw", "Ubuntu_64", HardwareProfile::Vmware);
    let mut scsi = StorageController::new("scsi0", StorageControllerType::LsiLogic);
    scsi.vmware_device = Some(VmwareDevice::PvScsi);
    let mut scsi1 = StorageController::new("scsi1", StorageControllerType::LsiLogic);
    scsi1.vmware_device = Some(VmwareDevice::Default);
    m.hardware.storage_controllers = vec![scsi, scsi1];
    m.hardware.network_adapters = (0..10)
        .map(|slot| NetworkAdapter { slot, enabled: true, kind: NetworkAdapterType::I82545EM, mac_address: format!("000C2900000{slot}"), ..NetworkAdapter::new(slot) })
        .collect();
    m.hardware.network_adapters[9].vmware_device = Some(VmwareDevice::Vmxnet3);
    m.hardware.audio.enabled = true;
    m.hardware.audio.vmware_device = Some(VmwareDevice::Es1371);
    m.hardware.usb.controllers = vec![UsbController::new("usb", UsbControllerType::Ohci)];
    m.hardware.usb.vmware_devices.insert("usb".into(), VmwareDevice::Uhci);
    m.hardware.firmware.kind = FirmwareType::Efi;
    m.hardware.firmware.secure_boot = true;
    let mut snap_hw = m.hardware.clone();
    snap_hw.network_adapters[9].vmware_device = Some(VmwareDevice::Vmxnet2);
    snap_hw.firmware.secure_boot = false;
    m.snapshot = Some(Box::new(Snapshot { uuid: u(0x77), name: "s".into(), timestamp: "2020-01-01T00:00:00Z".into(), hardware: snap_hw, ..Snapshot::default() }));
    m.current_snapshot = Some(u(0x77));
    vbox_model::validate_machine(&m).unwrap();
    let text = MachineFile::new(m.clone()).to_xml();
    for key in [
        r#"name="oxybox/vmware/device/scsi0" value="pvscsi""#,
        r#"name="oxybox/vmware/device/ethernet9" value="vmxnet3""#,
        r#"name="oxybox/vmware/device/sound" value="es1371""#,
        r#"name="oxybox/vmware/device/usb" value="uhci""#,
        r#"name="oxybox/SecureBoot" value="1""#,
        r#"name="oxybox/HardwareProfile" value="vmware""#,
    ] {
        assert!(text.contains(key), "{key} missing:\n{text}");
    }
    assert!(text.contains(&format!(r#"name="oxybox/vmware/snapdevice/{}/ethernet9" value="vmxnet2""#, u(0x77))));
    // VirtualBox sees ordinary LsiLogic controllers and E1000 adapters.
    assert!(text.contains(r#"type="LsiLogic""#));
    let back = MachineFile::parse(&text).unwrap();
    assert_eq!(back.machine, m);
    assert!(back.machine.extra_data.is_empty(), "{:?}", back.machine.extra_data);
}
