// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::enums::*;
use crate::network::NetworkAdapter;
use crate::storage::StorageController;
use crate::Uuid;

/// Number of boot order slots (`SchemaDefs::MaxBootPosition`).
pub const BOOT_POSITIONS: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hardware {
    /// Hardware version string; VirtualBox uses "1" (pre-2.1 VMs) or "2".
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware_uuid: Option<Uuid>,
    pub platform: Platform,
    pub cpu: Cpu,
    pub memory: Memory,
    pub firmware: Firmware,
    /// Always `BOOT_POSITIONS` entries, unused positions are `None`.
    pub boot_order: Vec<BootDevice>,
    pub paravirt: Paravirt,
    pub hid: Hid,
    pub display: Display,
    pub vrde: Vrde,
    pub audio: Audio,
    pub usb: Usb,
    pub io: Io,
    pub memory_balloon_mb: u32,
    pub storage_controllers: Vec<StorageController>,
    pub network_adapters: Vec<NetworkAdapter>,
    pub serial_ports: Vec<SerialPort>,
    pub parallel_ports: Vec<ParallelPort>,
    pub shared_folders: Vec<SharedFolder>,
    pub guest_properties: Vec<GuestProperty>,
    pub clipboard_mode: TransferMode,
    pub clipboard_file_transfers: bool,
    pub drag_and_drop: TransferMode,
}

impl Default for Hardware {
    fn default() -> Self {
        Hardware {
            version: "2".into(),
            hardware_uuid: None,
            platform: Platform::default(),
            cpu: Cpu::default(),
            memory: Memory::default(),
            firmware: Firmware::default(),
            boot_order: default_boot_order(),
            paravirt: Paravirt::default(),
            hid: Hid::default(),
            display: Display::default(),
            vrde: Vrde::default(),
            audio: Audio::default(),
            usb: Usb::default(),
            io: Io::default(),
            memory_balloon_mb: 0,
            storage_controllers: Vec::new(),
            clipboard_mode: TransferMode::Disabled,
            clipboard_file_transfers: false,
            drag_and_drop: TransferMode::Disabled,
            network_adapters: Vec::new(),
            serial_ports: Vec::new(),
            parallel_ports: Vec::new(),
            shared_folders: Vec::new(),
            guest_properties: Vec::new(),
        }
    }
}

pub fn default_boot_order() -> Vec<BootDevice> {
    vec![BootDevice::Floppy, BootDevice::Dvd, BootDevice::HardDisk, BootDevice::None]
}

impl Hardware {
    pub fn controller(&self, name: &str) -> Option<&StorageController> {
        self.storage_controllers.iter().find(|c| c.name == name)
    }

    pub fn controller_mut(&mut self, name: &str) -> Option<&mut StorageController> {
        self.storage_controllers.iter_mut().find(|c| c.name == name)
    }

    pub fn adapter(&self, slot: u32) -> Option<&NetworkAdapter> {
        self.network_adapters.iter().find(|a| a.slot == slot)
    }

    pub fn adapter_mut(&mut self, slot: u32) -> Option<&mut NetworkAdapter> {
        self.network_adapters.iter_mut().find(|a| a.slot == slot)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Platform {
    pub architecture: PlatformArchitecture,
    pub chipset: ChipsetType,
    pub iommu: IommuType,
    pub rtc_use_utc: bool,
    pub hpet: bool,
}

impl Default for Platform {
    fn default() -> Self {
        Platform {
            architecture: PlatformArchitecture::X86,
            chipset: ChipsetType::Piix3,
            iommu: IommuType::None,
            rtc_use_utc: false,
            hpet: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cpu {
    pub count: u32,
    /// Percent, 1..=100.
    pub execution_cap: u32,
    pub hotplug: bool,
    /// CPU ids attached when hot-plug is enabled.
    pub attached: Vec<u32>,
    /// Empty or "host" means the host CPU.
    pub profile: String,
    pub cpuid_portability_level: u32,
    pub x86: CpuX86,
    pub arm: CpuArm,
}

impl Default for Cpu {
    fn default() -> Self {
        Cpu {
            count: 1,
            execution_cap: 100,
            hotplug: false,
            attached: Vec::new(),
            profile: "host".into(),
            cpuid_portability_level: 0,
            x86: CpuX86::default(),
            arm: CpuArm::default(),
        }
    }
}

/// `None` long mode means "legacy": decided from the guest OS type at power on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CpuX86 {
    pub pae: bool,
    #[serde(with = "long_mode_serde")]
    pub long_mode: Option<bool>,
    pub apic: bool,
    pub x2apic: bool,
    pub triple_fault_reset: bool,
    pub hw_virt_ex: bool,
    pub nested_paging: bool,
    pub vpid: bool,
    pub unrestricted_execution: bool,
    pub large_pages: bool,
    pub hw_virt_force: bool,
    pub use_native_api: bool,
    pub virt_vmsave_vmload: bool,
    pub nested_hw_virt: bool,
    pub ibpb_on_vm_exit: bool,
    pub ibpb_on_vm_entry: bool,
    pub spec_ctrl: bool,
    pub spec_ctrl_by_host: bool,
    pub l1d_flush_on_sched: bool,
    pub l1d_flush_on_vm_entry: bool,
    pub mds_clear_on_sched: bool,
    pub mds_clear_on_vm_entry: bool,
    pub cpuid_leaves: Vec<CpuIdLeaf>,
}

impl Default for CpuX86 {
    fn default() -> Self {
        CpuX86 {
            pae: true,
            long_mode: Some(true),
            apic: true,
            x2apic: false,
            triple_fault_reset: false,
            hw_virt_ex: true,
            nested_paging: true,
            vpid: true,
            unrestricted_execution: true,
            large_pages: false,
            hw_virt_force: false,
            use_native_api: false,
            virt_vmsave_vmload: true,
            nested_hw_virt: false,
            ibpb_on_vm_exit: false,
            ibpb_on_vm_entry: false,
            spec_ctrl: false,
            spec_ctrl_by_host: false,
            l1d_flush_on_sched: true,
            l1d_flush_on_vm_entry: false,
            mds_clear_on_sched: true,
            mds_clear_on_vm_entry: false,
            cpuid_leaves: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CpuArm {
    pub nested_hw_virt: bool,
    pub gic_its: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CpuIdLeaf {
    pub leaf: u32,
    pub subleaf: u32,
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Memory {
    pub size_mb: u32,
    pub page_fusion: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Memory { size_mb: 128, page_fusion: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Firmware {
    pub kind: FirmwareType,
    pub acpi: bool,
    pub ioapic: bool,
    pub apic_mode: ApicMode,
    pub logo_fade_in: bool,
    pub logo_fade_out: bool,
    pub logo_display_time_ms: u32,
    pub logo_image_path: String,
    pub boot_menu: BootMenuMode,
    /// Milliseconds added to the guest RTC.
    pub time_offset_ms: i64,
    pub pxe_debug: bool,
    pub nvram_path: String,
    pub smbios_uuid_little_endian: bool,
    pub auto_serial_number: bool,
    /// Password id and key store of an encrypted NVRAM file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nvram_key_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nvram_key_store: String,
    /// UEFI Secure Boot enforced. VirtualBox keeps this in the NVRAM store; a `.vbox`
    /// carries it as `oxybox/SecureBoot` extra data.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub secure_boot: bool,
}

impl Default for Firmware {
    fn default() -> Self {
        Firmware {
            kind: FirmwareType::Bios,
            acpi: true,
            ioapic: false,
            apic_mode: ApicMode::Apic,
            logo_fade_in: true,
            logo_fade_out: true,
            logo_display_time_ms: 0,
            logo_image_path: String::new(),
            boot_menu: BootMenuMode::MessageAndMenu,
            time_offset_ms: 0,
            pxe_debug: false,
            nvram_path: String::new(),
            smbios_uuid_little_endian: true,
            auto_serial_number: true,
            nvram_key_id: String::new(),
            nvram_key_store: String::new(),
            secure_boot: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paravirt {
    pub provider: ParavirtProvider,
    pub debug: String,
}

impl Default for Paravirt {
    fn default() -> Self {
        Paravirt { provider: ParavirtProvider::Default, debug: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hid {
    pub pointing: PointingHidType,
    pub keyboard: KeyboardHidType,
}

impl Default for Hid {
    fn default() -> Self {
        Hid { pointing: PointingHidType::Ps2Mouse, keyboard: KeyboardHidType::Ps2Keyboard }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Display {
    pub controller: GraphicsControllerType,
    pub vram_mb: u32,
    pub monitors: u32,
    pub accelerate_3d: bool,
    pub accelerate_2d_video: bool,
}

impl Default for Display {
    fn default() -> Self {
        Display {
            controller: GraphicsControllerType::VBoxVga,
            vram_mb: 8,
            monitors: 1,
            accelerate_3d: false,
            accelerate_2d_video: false,
        }
    }
}

/// Remote display (VRDE). `properties` holds `TCP/Ports`, `TCP/Address`,
/// `VideoChannel/*` and any extension pack specific keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vrde {
    pub enabled: bool,
    pub auth_type: AuthType,
    pub auth_timeout_ms: u32,
    pub auth_library: String,
    pub allow_multi_connection: bool,
    pub reuse_single_connection: bool,
    pub ext_pack: String,
    pub properties: BTreeMap<String, String>,
}

impl Default for Vrde {
    fn default() -> Self {
        Vrde {
            enabled: false,
            auth_type: AuthType::Null,
            auth_timeout_ms: 5000,
            auth_library: String::new(),
            allow_multi_connection: false,
            reuse_single_connection: false,
            ext_pack: String::new(),
            properties: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audio {
    pub enabled: bool,
    pub enabled_in: bool,
    pub enabled_out: bool,
    pub controller: AudioControllerType,
    pub codec: AudioCodecType,
    pub driver: AudioDriverType,
    pub properties: BTreeMap<String, String>,
    /// VMware identity of this device, see [`VmwareDevice`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmware_device: Option<VmwareDevice>,
}

impl Default for Audio {
    fn default() -> Self {
        Audio {
            enabled: false,
            enabled_in: false,
            enabled_out: false,
            controller: AudioControllerType::Ac97,
            codec: AudioCodecType::Stac9700,
            driver: AudioDriverType::Default,
            properties: BTreeMap::new(),
            vmware_device: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Usb {
    pub controllers: Vec<UsbController>,
    pub device_filters: Vec<UsbDeviceFilter>,
    /// VMware identity of USB controllers by controller name, see [`VmwareDevice`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub vmware_devices: BTreeMap<String, VmwareDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbController {
    pub name: String,
    pub kind: UsbControllerType,
}

impl UsbController {
    pub fn new(name: impl Into<String>, kind: UsbControllerType) -> Self {
        UsbController { name: name.into(), kind }
    }
}

/// USB device filter. Host filters (global config) use `action`; machine
/// filters use `remote` and `masked_interfaces`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UsbDeviceFilter {
    pub name: String,
    pub active: bool,
    pub vendor_id: String,
    pub product_id: String,
    pub revision: String,
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
    pub port: String,
    pub remote: String,
    pub masked_interfaces: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<UsbFilterAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Io {
    pub cache_enabled: bool,
    pub cache_size_mb: u32,
    pub bandwidth_groups: Vec<BandwidthGroup>,
}

impl Default for Io {
    fn default() -> Self {
        Io { cache_enabled: true, cache_size_mb: 5, bandwidth_groups: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BandwidthGroup {
    pub name: String,
    pub kind: BandwidthGroupType,
    pub max_bytes_per_sec: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SerialPort {
    pub slot: u32,
    pub enabled: bool,
    pub io_address: u32,
    pub irq: u32,
    pub mode: PortMode,
    pub path: String,
    pub server: bool,
    pub uart: UartType,
}

impl Default for SerialPort {
    fn default() -> Self {
        SerialPort {
            slot: 0,
            enabled: false,
            io_address: 0x3f8,
            irq: 4,
            mode: PortMode::Disconnected,
            path: String::new(),
            server: false,
            uart: UartType::U16550A,
        }
    }
}

impl SerialPort {
    /// Standard COMn resources for a slot, as VirtualBox assigns them.
    pub fn standard(slot: u32) -> Self {
        let (io_address, irq) = match slot {
            0 => (0x3f8, 4),
            1 => (0x2f8, 3),
            2 => (0x3e8, 4),
            _ => (0x2e8, 3),
        };
        SerialPort { slot, io_address, irq, ..SerialPort::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParallelPort {
    pub slot: u32,
    pub enabled: bool,
    pub io_base: u32,
    pub irq: u32,
    pub path: String,
}

impl Default for ParallelPort {
    fn default() -> Self {
        ParallelPort { slot: 0, enabled: false, io_base: 0x378, irq: 7, path: String::new() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SharedFolder {
    pub name: String,
    pub host_path: String,
    pub writable: bool,
    pub auto_mount: bool,
    pub auto_mount_point: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symlink_policy: Option<SymlinkPolicy>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuestProperty {
    pub name: String,
    pub value: String,
    /// Nanoseconds since the epoch, as VirtualBox records it.
    pub timestamp: u64,
    pub flags: String,
}

/// TOML has no null, so the tri-state is spelled out.
mod long_mode_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<bool>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match v {
            None => "legacy",
            Some(true) => "enabled",
            Some(false) => "disabled",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
        match String::deserialize(d)?.as_str() {
            "legacy" => Ok(None),
            "enabled" => Ok(Some(true)),
            "disabled" => Ok(Some(false)),
            other => Err(serde::de::Error::custom(format!("long_mode must be legacy, enabled or disabled, not '{other}'"))),
        }
    }
}
