// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `ISystemProperties`, `IPlatformProperties` and `IGuestOSType` values.

use vbox_model::ostype::{hint, GuestOsType};
use vbox_model::validate as v;
use vbox_model::GlobalConfig;

use crate::api::{self, *};
use crate::impls::medium::{MediumFormatObj, FORMATS};
use crate::impls::{a2m, m2a, obj, supported};
use crate::rt::{ApiEnum, ApiError, ApiResult, Ctx, Identity, ObjArc};

/// Every wire-visible value of an xidl enum.
fn all_of<A: ApiEnum>() -> Vec<A> {
    A::all().to_vec()
}

pub fn guest_os_type(t: &GuestOsType) -> api::IGuestOSType {
    api::IGuestOSType {
        family_id: t.family_id.into(),
        family_description: t.family_description.into(),
        id: t.id.into(),
        subtype: t.subtype.into(),
        description: t.description.into(),
        is64_bit: t.is_64bit(),
        platform_architecture: m2a(t.architecture),
        recommended_ioapic: t.has(hint::X86_IOAPIC),
        recommended_virt_ex: t.has(hint::X86_HW_VIRT_EX),
        recommended_ram: t.ram_mb,
        recommended_graphics_controller: m2a(t.graphics),
        recommended_vram: t.vram_mb,
        recommended3d_acceleration: t.has(hint::ACCEL_3D),
        recommended_hdd: t.hdd_bytes as i64,
        adapter_type: m2a(t.nic),
        recommended_pae: t.has(hint::X86_PAE),
        recommended_dvd_storage_controller: m2a(t.dvd_controller),
        recommended_dvd_storage_bus: m2a(t.dvd_bus),
        recommended_hd_storage_controller: m2a(t.hd_controller),
        recommended_hd_storage_bus: m2a(t.hd_bus),
        recommended_firmware: m2a(t.recommended_firmware()),
        recommended_usbhid: t.has(hint::USB_HID),
        recommended_hpet: t.has(hint::X86_HPET),
        recommended_usb_tablet: t.has(hint::USB_TABLET),
        recommended_rtc_use_utc: t.has(hint::RTC_UTC),
        recommended_chipset: m2a(t.chipset),
        recommended_iommu_type: m2a(t.iommu),
        recommended_audio_controller: m2a(t.audio_controller),
        recommended_audio_codec: m2a(t.audio_codec),
        recommended_floppy: t.has(hint::FLOPPY),
        recommended_usb: !t.has(hint::NO_USB),
        recommended_usb3: t.has(hint::USB3),
        recommended_tf_reset: t.has(hint::TRIPLE_FAULT_RESET),
        recommended_x2apic: t.has(hint::X86_X2APIC),
        recommended_cpu_count: t.cpu_count,
        recommended_tpm_type: if t.has(hint::TPM2) {
            TpmType::v2_0
        } else if t.has(hint::TPM) {
            TpmType::v1_2
        } else {
            TpmType::None
        },
        recommended_secure_boot: t.has(hint::EFI_SECURE_BOOT),
        recommended_wddm_graphics: t.has(hint::WDDM_GRAPHICS),
        guest_additions_install_package_name: t.additions_package.into(),
    }
}

pub fn host_architecture() -> vbox_model::PlatformArchitecture {
    if cfg!(target_arch = "aarch64") { vbox_model::PlatformArchitecture::Arm } else { vbox_model::PlatformArchitecture::X86 }
}

pub struct SystemPropertiesObj;

impl Identity for SystemPropertiesObj {
    fn identity(&self) -> String {
        "systemproperties".into()
    }
}

api::vbox_object!(SystemPropertiesObj => ISystemProperties);

fn sp(ctx: &Ctx) -> ApiResult<vbox_model::SystemProperties> {
    Ok(ctx.core().global_config()?.system_properties)
}

fn set_sp(ctx: &Ctx, f: impl FnOnce(&mut vbox_model::SystemProperties)) -> ApiResult<()> {
    Ok(ctx.core().modify_global(|g: &mut GlobalConfig| {
        f(&mut g.system_properties);
        Ok(())
    })?)
}

macro_rules! sprw {
    ($get:ident, $set:ident, $t:ty, $f:ident) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            Ok(sp(ctx)?.$f)
        }
        fn $set(&self, ctx: &Ctx, v: $t) -> ApiResult<()> {
            set_sp(ctx, |s| s.$f = v)
        }
    };
}

const DEFAULT_ADDITIONS_ISO_KEY: &str = "oxybox/DefaultAdditionsISO";

impl ISystemProperties for SystemPropertiesObj {
    fn get_platform(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(PlatformPropertiesObj { arch: host_architecture() }))
    }

    fn get_min_guest_ram(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MIN_GUEST_RAM_MB)
    }

    fn get_max_guest_ram(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MAX_GUEST_RAM_MB)
    }

    fn get_min_guest_vram(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MIN_GUEST_VRAM_MB)
    }

    fn get_max_guest_vram(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MAX_GUEST_VRAM_MB)
    }

    fn get_min_guest_cpu_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MIN_CPU_COUNT)
    }

    fn get_max_guest_cpu_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MAX_CPU_COUNT)
    }

    fn get_max_guest_monitors(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MAX_GUEST_MONITORS)
    }

    fn get_info_vd_size(&self, _ctx: &Ctx) -> ApiResult<i64> {
        Ok(2 * (1i64 << 40))
    }

    fn get_default_machine_folder(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().default_machine_folder()?.display().to_string())
    }

    fn set_default_machine_folder(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        Ok(ctx.core().set_default_machine_folder(std::path::Path::new(&v))?)
    }

    sprw!(get_logging_level, set_logging_level, String, logging_level);

    fn get_medium_formats(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(FORMATS.iter().map(|f| obj(MediumFormatObj { id: f.0.into() })).collect())
    }

    fn get_default_hard_disk_format(&self, ctx: &Ctx) -> ApiResult<String> {
        let f = sp(ctx)?.default_hard_disk_format;
        Ok(if f.is_empty() { "VDI".into() } else { f })
    }

    fn set_default_hard_disk_format(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        if !v.is_empty() && !FORMATS.iter().any(|f| f.0.eq_ignore_ascii_case(&v)) {
            return Err(ApiError::invalid_arg(format!("Invalid medium format '{v}'")));
        }
        set_sp(ctx, |s| s.default_hard_disk_format = v)
    }

    sprw!(get_vrde_auth_library, set_vrde_auth_library, String, vrde_auth_library);

    fn get_web_service_auth_library(&self, ctx: &Ctx) -> ApiResult<String> {
        let l = sp(ctx)?.web_service_auth_library;
        Ok(if l.is_empty() { "VBoxAuth".into() } else { l })
    }

    fn set_web_service_auth_library(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        set_sp(ctx, |s| s.web_service_auth_library = v)
    }

    sprw!(get_default_vrde_ext_pack, set_default_vrde_ext_pack, String, default_vrde_ext_pack);
    sprw!(get_default_crypto_ext_pack, set_default_crypto_ext_pack, String, default_crypto_ext_pack);
    sprw!(get_log_history_count, set_log_history_count, u32, log_history_count);

    fn get_default_audio_driver(&self, _ctx: &Ctx) -> ApiResult<AudioDriverType> {
        Ok(AudioDriverType::Pulse)
    }

    sprw!(get_autostart_database_path, set_autostart_database_path, String, autostart_database_path);

    fn get_default_additions_iso(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().global_extra_data(DEFAULT_ADDITIONS_ISO_KEY)?.unwrap_or_default())
    }

    fn set_default_additions_iso(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        Ok(ctx.core().set_global_extra_data(DEFAULT_ADDITIONS_ISO_KEY, &v)?)
    }

    sprw!(get_default_frontend, set_default_frontend, String, default_frontend);

    fn get_screen_shot_formats(&self, _ctx: &Ctx) -> ApiResult<Vec<BitmapFormat>> {
        Ok(vec![BitmapFormat::BGR0, BitmapFormat::BGRA, BitmapFormat::RGBA, BitmapFormat::PNG])
    }

    fn get_proxy_mode(&self, ctx: &Ctx) -> ApiResult<ProxyMode> {
        Ok(ProxyMode::from_value(i64::from(sp(ctx)?.proxy_mode)).unwrap_or(ProxyMode::System))
    }

    fn set_proxy_mode(&self, ctx: &Ctx, v: ProxyMode) -> ApiResult<()> {
        set_sp(ctx, |s| s.proxy_mode = v.value() as u32)
    }

    sprw!(get_proxy_url, set_proxy_url, String, proxy_url);

    fn get_supported_platform_architectures(&self, _ctx: &Ctx) -> ApiResult<Vec<PlatformArchitecture>> {
        Ok(vec![m2a(host_architecture())])
    }

    fn get_supported_clipboard_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<ClipboardMode>> {
        Ok(all_of())
    }

    fn get_supported_dn_d_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<DnDMode>> {
        Ok(all_of())
    }

    fn get_supported_pointing_hid_types(&self, _ctx: &Ctx) -> ApiResult<Vec<PointingHIDType>> {
        Ok(supported::<PointingHIDType, vbox_model::PointingHidType>())
    }

    fn get_supported_keyboard_hid_types(&self, _ctx: &Ctx) -> ApiResult<Vec<KeyboardHIDType>> {
        Ok(supported::<KeyboardHIDType, vbox_model::KeyboardHidType>())
    }

    fn get_supported_vfs_types(&self, _ctx: &Ctx) -> ApiResult<Vec<VFSType>> {
        Ok(vec![VFSType::File])
    }

    fn get_supported_import_options(&self, _ctx: &Ctx) -> ApiResult<Vec<ImportOptions>> {
        Ok(all_of())
    }

    fn get_supported_export_options(&self, _ctx: &Ctx) -> ApiResult<Vec<ExportOptions>> {
        Ok(all_of())
    }

    fn get_supported_graphics_features(&self, _ctx: &Ctx) -> ApiResult<Vec<GraphicsFeature>> {
        Ok(vec![GraphicsFeature::Acceleration3D])
    }

    fn get_supported_recording_features(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingFeature>> {
        Ok(Vec::new())
    }

    fn get_supported_recording_audio_codecs(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingAudioCodec>> {
        Ok(Vec::new())
    }

    fn get_supported_recording_video_codecs(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingVideoCodec>> {
        Ok(Vec::new())
    }

    fn get_supported_recording_vs_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingVideoScalingMode>> {
        Ok(Vec::new())
    }

    fn get_supported_recording_arc_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingRateControlMode>> {
        Ok(Vec::new())
    }

    fn get_supported_recording_vrc_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<RecordingRateControlMode>> {
        Ok(Vec::new())
    }

    fn get_supported_vm_proc_priorities(&self, _ctx: &Ctx) -> ApiResult<Vec<VMProcPriority>> {
        Ok(vec![VMProcPriority::Default])
    }

    fn get_cpu_profiles(&self, _ctx: &Ctx, _architecture: CPUArchitecture, _name_pattern: String) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(Vec::new())
    }

    fn get_supported_clone_options(&self, _ctx: &Ctx) -> ApiResult<Vec<CloneOptions>> {
        Ok(all_of())
    }

    fn get_supported_autostop_types(&self, _ctx: &Ctx) -> ApiResult<Vec<AutostopType>> {
        Ok(all_of())
    }

    fn get_supported_network_attachment_types(&self, _ctx: &Ctx) -> ApiResult<Vec<NetworkAttachmentType>> {
        Ok(supported::<NetworkAttachmentType, vbox_model::NetworkAttachmentType>())
    }

    fn get_supported_port_modes(&self, _ctx: &Ctx) -> ApiResult<Vec<PortMode>> {
        Ok(supported::<PortMode, vbox_model::PortMode>())
    }

    fn get_supported_audio_driver_types(&self, _ctx: &Ctx) -> ApiResult<Vec<AudioDriverType>> {
        Ok(supported::<AudioDriverType, vbox_model::AudioDriverType>())
    }

    sprw!(get_language_id, set_language_id, String, language_id);

    fn get_default_io_cache_setting_for_storage_controller(&self, _ctx: &Ctx, controller_type: StorageControllerType) -> ApiResult<bool> {
        use StorageControllerType as T;
        Ok(!matches!(controller_type, T::IntelAhci | T::NVMe | T::VirtioSCSI))
    }

    fn get_execution_engines_for_vm_cpu_architecture(&self, _ctx: &Ctx, _cpu: CPUArchitecture) -> ApiResult<Vec<VMExecutionEngine>> {
        Ok(vec![VMExecutionEngine::Default, VMExecutionEngine::HwVirt])
    }
}

pub struct PlatformPropertiesObj {
    pub arch: vbox_model::PlatformArchitecture,
}

impl Identity for PlatformPropertiesObj {
    fn identity(&self) -> String {
        format!("platformproperties/{}", self.arch.as_str())
    }
}

api::vbox_object!(PlatformPropertiesObj => IPlatformProperties);

impl IPlatformProperties for PlatformPropertiesObj {
    fn get_raw_mode_supported(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }

    fn get_exclusive_hw_virt(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(sp(ctx)?.exclusive_hw_virt)
    }

    fn set_exclusive_hw_virt(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        set_sp(ctx, |s| s.exclusive_hw_virt = v)
    }

    fn get_serial_port_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::SERIAL_PORT_COUNT)
    }

    fn get_parallel_port_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::PARALLEL_PORT_COUNT)
    }

    fn get_max_boot_position(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(v::MAX_BOOT_POSITION as u32)
    }

    fn get_supported_paravirt_providers(&self, _ctx: &Ctx) -> ApiResult<Vec<ParavirtProvider>> {
        Ok(supported::<ParavirtProvider, vbox_model::ParavirtProvider>())
    }

    fn get_supported_firmware_types(&self, _ctx: &Ctx) -> ApiResult<Vec<FirmwareType>> {
        Ok(supported::<FirmwareType, vbox_model::FirmwareType>())
    }

    fn get_supported_guest_os_types(&self, _ctx: &Ctx) -> ApiResult<Vec<api::IGuestOSType>> {
        Ok(vbox_model::ostype::all().iter().filter(|t| t.architecture == self.arch).map(guest_os_type).collect())
    }

    fn get_supported_gfx_controller_types(&self, _ctx: &Ctx) -> ApiResult<Vec<GraphicsControllerType>> {
        Ok(supported::<GraphicsControllerType, vbox_model::GraphicsControllerType>())
    }

    fn get_supported_net_adp_promisc_mode_pols(&self, _ctx: &Ctx) -> ApiResult<Vec<NetworkAdapterPromiscModePolicy>> {
        Ok(supported::<NetworkAdapterPromiscModePolicy, vbox_model::PromiscModePolicy>())
    }

    fn get_supported_network_adapter_types(&self, _ctx: &Ctx) -> ApiResult<Vec<NetworkAdapterType>> {
        Ok(supported::<NetworkAdapterType, vbox_model::NetworkAdapterType>())
    }

    fn get_supported_uart_types(&self, _ctx: &Ctx) -> ApiResult<Vec<UartType>> {
        Ok(supported::<UartType, vbox_model::UartType>())
    }

    fn get_supported_usb_controller_types(&self, _ctx: &Ctx) -> ApiResult<Vec<USBControllerType>> {
        Ok(supported::<USBControllerType, vbox_model::UsbControllerType>())
    }

    fn get_supported_audio_controller_types(&self, _ctx: &Ctx) -> ApiResult<Vec<AudioControllerType>> {
        Ok(supported::<AudioControllerType, vbox_model::AudioControllerType>())
    }

    fn get_supported_boot_devices(&self, _ctx: &Ctx) -> ApiResult<Vec<DeviceType>> {
        Ok(vec![DeviceType::Floppy, DeviceType::DVD, DeviceType::HardDisk, DeviceType::Network])
    }

    fn get_supported_storage_buses(&self, _ctx: &Ctx) -> ApiResult<Vec<StorageBus>> {
        let mut v = supported::<StorageBus, vbox_model::StorageBus>();
        v.retain(|b| *b != StorageBus::Null);
        Ok(v)
    }

    fn get_supported_storage_controller_types(&self, _ctx: &Ctx) -> ApiResult<Vec<StorageControllerType>> {
        let mut v = supported::<StorageControllerType, vbox_model::StorageControllerType>();
        v.retain(|b| *b != StorageControllerType::Null);
        Ok(v)
    }

    fn get_supported_chipset_types(&self, _ctx: &Ctx) -> ApiResult<Vec<ChipsetType>> {
        Ok(match self.arch {
            vbox_model::PlatformArchitecture::X86 => vec![ChipsetType::PIIX3, ChipsetType::ICH9],
            vbox_model::PlatformArchitecture::Arm => vec![ChipsetType::ARMv8Virtual],
        })
    }

    fn get_supported_iommu_types(&self, _ctx: &Ctx) -> ApiResult<Vec<IommuType>> {
        Ok(supported::<IommuType, vbox_model::IommuType>())
    }

    fn get_supported_tpm_types(&self, _ctx: &Ctx) -> ApiResult<Vec<TpmType>> {
        Ok(vec![TpmType::None])
    }

    fn get_max_network_adapters(&self, _ctx: &Ctx, chipset: ChipsetType) -> ApiResult<u32> {
        Ok(v::max_network_adapters(a2m(chipset)?))
    }

    fn get_max_network_adapters_of_type(&self, _ctx: &Ctx, chipset: ChipsetType, _type: NetworkAttachmentType) -> ApiResult<u32> {
        Ok(v::max_network_adapters(a2m(chipset)?))
    }

    fn get_max_devices_per_port_for_storage_bus(&self, _ctx: &Ctx, bus: StorageBus) -> ApiResult<u32> {
        Ok(v::max_devices_per_port(a2m(bus)?))
    }

    fn get_min_port_count_for_storage_bus(&self, _ctx: &Ctx, bus: StorageBus) -> ApiResult<u32> {
        Ok(v::min_port_count(a2m(bus)?))
    }

    fn get_max_port_count_for_storage_bus(&self, _ctx: &Ctx, bus: StorageBus) -> ApiResult<u32> {
        Ok(v::max_port_count(a2m(bus)?))
    }

    fn get_max_instances_of_storage_bus(&self, _ctx: &Ctx, chipset: ChipsetType, bus: StorageBus) -> ApiResult<u32> {
        Ok(v::max_instances(a2m(chipset)?, a2m(bus)?))
    }

    fn get_supported_vram_range(&self, _ctx: &Ctx, graphics_controller_type: GraphicsControllerType, _accelerate3d: bool) -> ApiResult<(u32, u32, u32)> {
        let min = match graphics_controller_type {
            GraphicsControllerType::Null => 0,
            GraphicsControllerType::VMSVGA | GraphicsControllerType::VBoxSVGA => 4,
            _ => 1,
        };
        Ok((min, v::MAX_GUEST_VRAM_MB, 1))
    }

    fn get_supported_gfx_features_for_type(&self, _ctx: &Ctx, graphics_controller_type: GraphicsControllerType) -> ApiResult<Vec<GraphicsFeature>> {
        Ok(match graphics_controller_type {
            GraphicsControllerType::VMSVGA | GraphicsControllerType::VBoxSVGA => vec![GraphicsFeature::Acceleration3D],
            _ => Vec::new(),
        })
    }

    fn get_device_types_for_storage_bus(&self, _ctx: &Ctx, bus: StorageBus) -> ApiResult<Vec<DeviceType>> {
        Ok(v::device_types_for_bus(a2m(bus)?).iter().map(|d| m2a(*d)).collect())
    }

    fn get_storage_bus_for_controller_type(&self, _ctx: &Ctx, t: StorageControllerType) -> ApiResult<StorageBus> {
        let k: vbox_model::StorageControllerType = a2m(t)?;
        Ok(m2a(k.bus()))
    }

    fn get_storage_controller_types_for_bus(&self, _ctx: &Ctx, storage_bus: StorageBus) -> ApiResult<Vec<StorageControllerType>> {
        let bus: vbox_model::StorageBus = a2m(storage_bus)?;
        Ok(vbox_model::StorageControllerType::ALL.iter().filter(|t| t.bus() == bus).map(|t| m2a(*t)).collect())
    }

    fn get_storage_controller_hotplug_capable(&self, _ctx: &Ctx, controller_type: StorageControllerType) -> ApiResult<bool> {
        use StorageControllerType as T;
        Ok(matches!(controller_type, T::IntelAhci | T::USB | T::NVMe | T::VirtioSCSI))
    }

    fn get_max_instances_of_usb_controller_type(&self, _ctx: &Ctx, _chipset: ChipsetType, _type: USBControllerType) -> ApiResult<u32> {
        Ok(1)
    }

    fn get_min_guest_ram(&self, _ctx: &Ctx, firmware: FirmwareType) -> ApiResult<u32> {
        Ok(v::min_guest_ram_mb(a2m(firmware)?))
    }
}
