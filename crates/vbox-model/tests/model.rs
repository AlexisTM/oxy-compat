// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_model::validate::*;
use vbox_model::*;

fn issue_paths(m: &Machine) -> Vec<String> {
    match validate_machine(m) {
        Ok(()) => Vec::new(),
        Err(e) => e.issues.into_iter().map(|i| i.path).collect(),
    }
}

#[test]
fn cpu_count_limits_per_profile() {
    let at = |profile, count, hotplug| {
        let mut m = Machine::new("v", "Ubuntu_64", profile);
        m.hardware.cpu.count = count;
        m.hardware.cpu.hotplug = hotplug;
        issue_paths(&m)
    };
    assert!(at(HardwareProfile::Compat, MAX_CPU_COUNT, false).is_empty());
    assert_eq!(at(HardwareProfile::Compat, MAX_CPU_COUNT + 1, false), ["hardware.cpu.count"], "compat stays at 64");
    assert!(at(HardwareProfile::Compat, MAX_HOTPLUG_CPU_COUNT, true).is_empty());
    assert_eq!(at(HardwareProfile::Compat, 0, false), ["hardware.cpu.count"]);
}

#[test]
fn validation_limits_match_virtualbox() {
    type Mutation = fn(&mut Machine);
    let mut base = Machine::new("v", "Ubuntu_64", HardwareProfile::Compat);
    base.hardware.storage_controllers = vec![
        StorageController::new("IDE", StorageControllerType::Piix4),
        StorageController { port_count: 1, ..StorageController::new("SATA", StorageControllerType::IntelAhci) },
    ];
    base.hardware.usb.controllers =
        vec![UsbController::new("OHCI", UsbControllerType::Ohci), UsbController::new("EHCI", UsbControllerType::Ehci)];
    assert!(issue_paths(&base).is_empty());
    let bad: Vec<(Mutation, &str)> = vec![
        (|m| m.name.clear(), "name"),
        (|m| m.hardware.memory.size_mb = 3, "hardware.memory.size_mb"),
        (|m| m.hardware.memory.size_mb = MAX_GUEST_RAM_MB + 1, "hardware.memory.size_mb"),
        (|m| {
            m.hardware.firmware.kind = FirmwareType::Efi;
            m.hardware.memory.size_mb = 79;
        }, "hardware.memory.size_mb"),
        (|m| {
            m.hardware.firmware.kind = FirmwareType::Efi32;
            m.hardware.memory.size_mb = 63;
        }, "hardware.memory.size_mb"),
        (|m| m.hardware.cpu.count = 0, "hardware.cpu.count"),
        (|m| m.hardware.cpu.count = 65, "hardware.cpu.count"),
        (|m| m.hardware.cpu.execution_cap = 0, "hardware.cpu.execution_cap"),
        (|m| m.hardware.cpu.execution_cap = 101, "hardware.cpu.execution_cap"),
        (|m| m.hardware.display.vram_mb = 257, "hardware.display.vram_mb"),
        (|m| m.hardware.display.monitors = 65, "hardware.display.monitors"),
        (|m| m.hardware.display.monitors = 0, "hardware.display.monitors"),
        (|m| m.hardware.boot_order.pop().map(drop).unwrap_or(()), "hardware.boot_order"),
        (|m| m.hardware.network_adapters.push(NetworkAdapter::new(8)), "hardware.network_adapters"),
        (|m| m.hardware.network_adapters[1].slot = 0, "hardware.network_adapters[1].slot"),
        (|m| m.hardware.network_adapters[0].mac_address = "090027000000".into(), "hardware.network_adapters[0].mac_address"),
        (|m| m.hardware.network_adapters[0].mac_address = "08002700000".into(), "hardware.network_adapters[0].mac_address"),
        (|m| m.hardware.serial_ports[0].slot = 4, "hardware.serial_ports[0].slot"),
        (|m| {
            m.hardware.serial_ports[0].enabled = true;
            m.hardware.serial_ports[0].mode = PortMode::Tcp;
        }, "hardware.serial_ports[0].path"),
        (|m| m.hardware.parallel_ports[1].slot = 2, "hardware.parallel_ports[1].slot"),
        (|m| m.hardware.storage_controllers[0].port_count = 3, "hardware.storage_controllers[0].port_count"),
        (|m| m.hardware.storage_controllers[1].port_count = 31, "hardware.storage_controllers[1].port_count"),
        (|m| m.hardware.storage_controllers[1].attachments.push(Attachment::disk(1, 0, Uuid::from_u128(1))), "hardware.storage_controllers[1].attachments[0].port"),
        (|m| m.hardware.storage_controllers[0].attachments.push(Attachment::dvd(0, 2, None)), "hardware.storage_controllers[0].attachments[0].device"),
        (|m| m.hardware.storage_controllers[0].attachments.push(Attachment { kind: DeviceType::HardDisk, ..Attachment::default() }), "hardware.storage_controllers[0].attachments[0].medium"),
        (|m| m.hardware.storage_controllers.push(StorageController::new("SATA2", StorageControllerType::IntelAhci)), "hardware.storage_controllers"),
        (|m| m.hardware.storage_controllers[1].name = "IDE".into(), "hardware.storage_controllers[1].name"),
        (|m| m.hardware.guest_properties.push(GuestProperty { name: "x".repeat(GUEST_PROP_MAX_NAME_LEN), ..Default::default() }), "hardware.guest_properties[0].name"),
        (|m| m.hardware.guest_properties.push(GuestProperty { name: "v".into(), value: "x".repeat(GUEST_PROP_MAX_VALUE_LEN), ..Default::default() }), "hardware.guest_properties[0].value"),
        (|m| m.hardware.usb.controllers.push(UsbController::new("OHCI2", UsbControllerType::Ohci)), "hardware.usb.controllers[2]"),
        (|m| m.hardware.platform.iommu = IommuType::Intel, "hardware.platform.iommu"),
        (|m| m.groups = vec!["nope".into()], "groups[0]"),
        (|m| m.groups = vec!["/a/".into()], "groups[0]"),
        (|m| m.current_snapshot = Some(Uuid::from_u128(5)), "current_snapshot"),
        (|m| m.last_state_change = "yesterday".into(), "last_state_change"),
        (|m| {
            m.state = MachineState::Saved;
            m.state_file.clear();
        }, "state_file"),
    ];
    for (mutate, path) in bad {
        let mut m = base.clone();
        mutate(&mut m);
        let issues = issue_paths(&m);
        assert!(issues.iter().any(|p| p == path), "expected an issue at {path}, got {issues:?}");
    }

    let mut ok = base.clone();
    ok.hardware.memory.size_mb = MIN_GUEST_RAM_MB;
    ok.hardware.cpu.count = MAX_CPU_COUNT;
    ok.hardware.display.vram_mb = MAX_GUEST_VRAM_MB;
    ok.hardware.display.monitors = MAX_GUEST_MONITORS;
    ok.hardware.storage_controllers[1].port_count = 30;
    ok.hardware.platform.chipset = ChipsetType::Ich9;
    ok.hardware.platform.iommu = IommuType::Intel;
    ok.hardware.storage_controllers.push(StorageController::new("SATA2", StorageControllerType::IntelAhci));
    while ok.hardware.network_adapters.len() < 36 {
        let slot = ok.hardware.network_adapters.len() as u32;
        ok.hardware.network_adapters.push(NetworkAdapter::new(slot));
    }
    ok.hardware.guest_properties.push(GuestProperty { name: "x".repeat(GUEST_PROP_MAX_NAME_LEN - 1), value: "y".repeat(GUEST_PROP_MAX_VALUE_LEN - 1), ..Default::default() });
    assert_eq!(issue_paths(&ok), Vec::<String>::new(), "values at the limits are accepted");
}

#[test]
fn tree_depth_limits() {
    let mut m = Machine::new("d", "Other", HardwareProfile::Compat);
    let mut node = Snapshot { uuid: Uuid::from_u128(1000), name: "s".into(), timestamp: "2020-01-01T00:00:00Z".into(), ..Snapshot::default() };
    for i in 1..=SNAPSHOT_DEPTH_MAX as u128 {
        node = Snapshot { uuid: Uuid::from_u128(1000 + i), name: "s".into(), timestamp: "2020-01-01T00:00:00Z".into(), children: vec![node], ..Snapshot::default() };
    }
    m.current_snapshot = Some(Uuid::from_u128(1000));
    m.snapshot = Some(Box::new(node));
    assert_eq!(m.snapshot.as_ref().unwrap().depth(), SNAPSHOT_DEPTH_MAX + 1);
    assert!(issue_paths(&m).iter().any(|p| p == "snapshot"));

    let mut medium = Medium::new(Uuid::from_u128(1), "x", "VDI");
    for i in 2..=(MEDIUM_DEPTH_MAX as u128 + 1) {
        medium = Medium { children: vec![medium], ..Medium::new(Uuid::from_u128(i), "x", "VDI") };
    }
    let mut m = Machine::new("d", "Other", HardwareProfile::Compat);
    m.media.hard_disks.push(medium);
    assert!(issue_paths(&m).iter().any(|p| p == "media.hard_disks[0]"));
}

#[test]
fn timestamps() {
    assert_eq!(timestamp_from_unix(0), "1970-01-01T00:00:00Z");
    assert_eq!(timestamp_from_unix(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(timestamp_from_unix(1_700_000_000), "2023-11-14T22:13:20Z");
    assert!(is_timestamp(&timestamp_now()));
}

#[test]
fn dhcp_group_condition_codes() {
    use vbox_model::network::DhcpGroupConditionType;
    assert_eq!(DhcpGroupConditionType::from_int(3), Some(DhcpGroupConditionType::VendorClassIdWildcard));
    assert_eq!(DhcpGroupConditionType::UserClassId.to_int(), 4);
    assert_eq!(DhcpGroupConditionType::from_int(6), None);
}

#[test]
fn vmware_profile_limits_and_identities() {
    let mut m = Machine::new("v", "Ubuntu_64", HardwareProfile::Vmware);
    assert_eq!(m.hardware.platform.chipset, ChipsetType::Piix3);
    assert_eq!(m.hardware.display.controller, GraphicsControllerType::VmSvga);
    assert_eq!(m.hardware.network_adapters.len(), 1);
    m.hardware.storage_controllers = (0..4)
        .map(|i| StorageController { vmware_device: (i == 1).then_some(VmwareDevice::PvScsi), ..StorageController::new(format!("scsi{i}"), StorageControllerType::LsiLogic) })
        .collect();
    m.hardware.network_adapters = (0..10).map(|s| NetworkAdapter { enabled: true, ..NetworkAdapter::new(s) }).collect();
    validate_machine(&m).unwrap();
    let mut c = m.clone();
    c.profile = HardwareProfile::Compat;
    let e = validate_machine(&c).unwrap_err().to_string();
    assert!(e.contains("SCSI controllers") && e.contains("adapters"), "{e}");
    m.hardware.storage_controllers.push(StorageController::new("scsi4", StorageControllerType::LsiLogic));
    assert!(validate_machine(&m).is_err());
    assert_eq!(max_network_adapters_for(HardwareProfile::Vmware, ChipsetType::Piix3), 10);
    assert_eq!(max_instances_for(HardwareProfile::Vmware, ChipsetType::Piix3, StorageBus::Sata), 4);
}
