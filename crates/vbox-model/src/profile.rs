// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Building new machines: VirtualBox's recommended defaults (compat) or
//! the device set VMware sets up (vmware).

use crate::enums::*;
use crate::hardware::*;
use crate::machine::Machine;
use crate::network::NetworkAdapter;
use crate::ostype::{self, controller_name_for_bus, hint, GuestOsType};
use crate::storage::StorageController;
use crate::validate::{max_network_adapters, PARALLEL_PORT_COUNT, SERIAL_PORT_COUNT};
use crate::Uuid;

/// Random unicast MAC with the VirtualBox OUI 08:00:27, settings form.
pub fn generate_mac() -> String {
    let b = Uuid::new_v4();
    let r = b.as_bytes();
    format!("080027{:02X}{:02X}{:02X}", r[0], r[1], r[2])
}

impl Machine {
    /// A new machine with the profile's defaults for `os_type`.
    pub fn new(name: impl Into<String>, os_type: &str, profile: HardwareProfile) -> Machine {
        let t = ostype::find_or_other(os_type);
        let hardware = match profile {
            HardwareProfile::Compat => compat_hardware(t),
            HardwareProfile::Vmware => vmware_hardware(t),
        };
        Machine {
            uuid: Uuid::new_v4(),
            name: name.into(),
            os_type: ostype::find(os_type).map_or_else(|| os_type.to_string(), |t| t.id.to_string()),
            profile,
            snapshot_folder: "Snapshots".into(),
            last_state_change: crate::machine::timestamp_now(),
            hardware,
            ..Machine::default()
        }
    }
}

fn x86_from_hints(t: &GuestOsType) -> CpuX86 {
    CpuX86 {
        pae: t.has(hint::X86_PAE) || t.is_64bit(),
        long_mode: Some(t.is_64bit()),
        x2apic: t.has(hint::X86_X2APIC),
        triple_fault_reset: t.has(hint::TRIPLE_FAULT_RESET),
        ..CpuX86::default()
    }
}

/// A new VM of the VMware profile: the compat defaults on a 440BX-class chipset with
/// one E1000 NIC and the VMware SVGA II display, as VMware Workstation sets up a VM.
pub fn vmware_hardware(t: &GuestOsType) -> Hardware {
    let mut hw = compat_hardware(t);
    if t.architecture == PlatformArchitecture::X86 {
        hw.platform.chipset = ChipsetType::Piix3;
        hw.platform.iommu = IommuType::None;
    }
    hw.display.controller = GraphicsControllerType::VmSvga;
    hw.network_adapters.truncate(1);
    for a in &mut hw.network_adapters {
        a.kind = NetworkAdapterType::I82545EM;
    }
    hw
}

/// What `IMachine::applyDefaults` produces for this OS type.
pub fn compat_hardware(t: &GuestOsType) -> Hardware {
    let mut hw = Hardware {
        platform: Platform {
            architecture: t.architecture,
            chipset: t.chipset,
            iommu: t.iommu,
            rtc_use_utc: t.has(hint::RTC_UTC),
            hpet: t.has(hint::X86_HPET),
        },
        ..Hardware::default()
    };
    hw.cpu.count = t.cpu_count;
    hw.cpu.x86 = x86_from_hints(t);
    hw.memory.size_mb = t.ram_mb;
    hw.firmware.kind = match (t.architecture, t.has(hint::EFI)) {
        (PlatformArchitecture::Arm, _) => FirmwareType::Efi64,
        (_, true) => FirmwareType::Efi,
        _ => FirmwareType::Bios,
    };
    hw.firmware.ioapic = t.has(hint::X86_IOAPIC) || t.cpu_count > 1;
    hw.display = Display {
        controller: t.graphics,
        vram_mb: t.vram_mb,
        monitors: 1,
        accelerate_3d: t.has(hint::ACCEL_3D),
        accelerate_2d_video: t.has(hint::ACCEL_2D),
    };

    let nics = max_network_adapters(t.chipset);
    hw.network_adapters = (0..nics)
        .map(|slot| NetworkAdapter {
            slot,
            kind: t.nic,
            mac_address: generate_mac(),
            enabled: slot == 0,
            attachment: if slot == 0 { NetworkAttachmentType::Nat } else { NetworkAttachmentType::Null },
            ..NetworkAdapter::default()
        })
        .collect();
    hw.serial_ports = (0..SERIAL_PORT_COUNT)
        .map(|slot| SerialPort { enabled: slot < t.serial_ports, ..SerialPort::standard(slot) })
        .collect();
    hw.parallel_ports = (0..PARALLEL_PORT_COUNT)
        .map(|slot| {
            let (io_base, irq) = if slot == 0 { (0x378, 7) } else { (0x278, 5) };
            ParallelPort { slot, io_base, irq, ..ParallelPort::default() }
        })
        .collect();
    hw.audio = Audio {
        enabled: true,
        enabled_in: false,
        enabled_out: true,
        controller: t.audio_controller,
        codec: t.audio_codec,
        driver: AudioDriverType::Default,
        ..Audio::default()
    };

    if t.has(hint::FLOPPY) {
        hw.storage_controllers.push(StorageController::new("Floppy", StorageControllerType::I82078));
    }
    let mut dvd = StorageController::new(controller_name_for_bus(t.dvd_bus), t.dvd_controller);
    let separate_hd = t.hd_bus != t.dvd_bus && t.hd_controller != t.dvd_controller;
    let hd_ahci = t.hd_controller == StorageControllerType::IntelAhci;
    let dvd_ahci = t.dvd_controller == StorageControllerType::IntelAhci;
    if separate_hd {
        let mut hd = StorageController::new(controller_name_for_bus(t.hd_bus), t.hd_controller);
        if hd_ahci {
            hd.port_count = 1 + u32::from(dvd_ahci);
        } else if dvd_ahci {
            hd.port_count = 1;
        }
        if t.hd_controller == StorageControllerType::VirtioScsi {
            hd.port_count = 2;
        }
        hw.storage_controllers.push(dvd);
        hw.storage_controllers.push(hd);
    } else {
        if hd_ahci {
            dvd.port_count = 1 + u32::from(dvd_ahci);
        } else if dvd_ahci {
            dvd.port_count = 1;
        }
        if t.hd_controller == StorageControllerType::VirtioScsi {
            dvd.port_count = 2;
        }
        hw.storage_controllers.push(dvd);
    }

    let mut ohci = false;
    if t.has(hint::USB3) {
        hw.usb.controllers.push(UsbController::new("XHCI", UsbControllerType::Xhci));
        ohci = true;
    }
    if !ohci && !t.has(hint::NO_USB) {
        hw.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
        hw.usb.controllers.push(UsbController::new("EHCI", UsbControllerType::Ehci));
        ohci = true;
    }
    if t.has(hint::USB_HID) {
        hw.hid = Hid { pointing: PointingHidType::UsbMouse, keyboard: KeyboardHidType::UsbKeyboard };
        if !ohci {
            hw.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
            ohci = true;
        }
    }
    if t.has(hint::USB_TABLET) {
        hw.hid.pointing = PointingHidType::UsbTablet;
        if !ohci {
            hw.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
        }
    }
    hw
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::validate_machine;

    #[test]
    fn compat_defaults_follow_os_table() {
        let m = Machine::new("u", "Ubuntu_64", HardwareProfile::Compat);
        assert_eq!(m.hardware.memory.size_mb, 4096);
        assert_eq!(m.hardware.display.controller, GraphicsControllerType::VmSvga);
        assert_eq!(m.hardware.network_adapters.len(), 8);
        assert_eq!(m.hardware.network_adapters[0].kind, NetworkAdapterType::I82540EM);
        assert!(m.hardware.platform.rtc_use_utc);
        let names: Vec<_> = m.hardware.storage_controllers.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SATA"]);
        assert_eq!(m.hardware.storage_controllers[0].port_count, 2);
        validate_machine(&m).unwrap();
    }
}
