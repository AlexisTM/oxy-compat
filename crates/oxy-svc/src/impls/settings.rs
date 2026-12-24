// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Machine settings objects: `IGraphicsAdapter`, `IPlatform`,
//! `IPlatformX86`, `IFirmwareSettings`, `IVRDEServer`, `IUSBController`,
//! `IUSBDeviceFilters`, `IUSBDeviceFilter`, `IAudioSettings`,
//! `IAudioAdapter`, `ISerialPort`, `IParallelPort`, `ISharedFolder`,
//! `IBandwidthControl`, `IBandwidthGroup`.

use std::sync::Mutex;

use crate::core::StateDep;
use vbox_model::{Machine, Uuid};

use crate::api::{self, *};
use crate::impls::machine::MachineObj;
use crate::impls::sysprops::PlatformPropertiesObj;
use crate::impls::{a2m, m2a, obj};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

macro_rules! sub_object {
    ($t:ident => $iface:ident, $tag:literal) => {
        pub struct $t {
            pub m: MachineObj,
        }
        impl Identity for $t {
            fn identity(&self) -> String {
                format!("{}/{}", self.m.identity(), $tag)
            }
        }
        api::vbox_object!($t => $iface);
    };
}

/// Getter/setter pair over the machine model.
macro_rules! mrw {
    ($get:ident, $set:ident, $t:ty, $dep:expr, |$m:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $m = self.m.view(ctx)?;
            Ok($read)
        }
        fn $set(&self, ctx: &Ctx, $v: $t) -> ApiResult<()> {
            self.m.edit(ctx, $dep, |$w: &mut Machine| {
                $write;
                Ok(())
            })
        }
    };
}

/// Same for enums bridged to the model.
macro_rules! erw {
    ($get:ident, $set:ident, $t:ty, $dep:expr, |$m:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $m = self.m.view(ctx)?;
            Ok(m2a($read))
        }
        fn $set(&self, ctx: &Ctx, value: $t) -> ApiResult<()> {
            let $v = a2m(value)?;
            self.m.edit(ctx, $dep, |$w: &mut Machine| {
                $write;
                Ok(())
            })
        }
    };
}

const MUT: StateDep = StateDep::Mutable;
const RUN: StateDep = StateDep::MutableOrSavedOrRunning;

sub_object!(GraphicsAdapterObj => IGraphicsAdapter, "graphics");

impl IGraphicsAdapter for GraphicsAdapterObj {
    erw!(get_graphics_controller_type, set_graphics_controller_type, GraphicsControllerType, MUT, |m| m.hardware.display.controller, |w, v| w.hardware.display.controller = v);
    mrw!(get_vram_size, set_vram_size, u32, MUT, |m| m.hardware.display.vram_mb, |w, v| w.hardware.display.vram_mb = v);
    mrw!(get_monitor_count, set_monitor_count, u32, MUT, |m| m.hardware.display.monitors, |w, v| w.hardware.display.monitors = v);

    fn set_feature(&self, ctx: &Ctx, feature: GraphicsFeature, enabled: bool) -> ApiResult<()> {
        match feature {
            GraphicsFeature::Acceleration3D => self.m.edit(ctx, MUT, |w| {
                w.hardware.display.accelerate_3d = enabled;
                Ok(())
            }),
            GraphicsFeature::None => Err(ApiError::invalid_arg("Invalid graphics feature")),
        }
    }

    fn is_feature_enabled(&self, ctx: &Ctx, feature: GraphicsFeature) -> ApiResult<bool> {
        let m = self.m.view(ctx)?;
        Ok(match feature {
            GraphicsFeature::Acceleration3D => m.hardware.display.accelerate_3d,
            GraphicsFeature::None => false,
        })
    }
}

sub_object!(PlatformObj => IPlatform, "platform");

impl IPlatform for PlatformObj {
    erw!(get_architecture, set_architecture, PlatformArchitecture, MUT, |m| m.hardware.platform.architecture, |w, v| w.hardware.platform.architecture = v);

    fn get_properties(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let arch = self.m.view(ctx)?.hardware.platform.architecture;
        Ok(obj(PlatformPropertiesObj { arch }))
    }

    fn get_x86(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(PlatformX86Obj { m: self.m.clone() }))
    }

    erw!(get_chipset_type, set_chipset_type, ChipsetType, MUT, |m| m.hardware.platform.chipset, |w, v| w.hardware.platform.chipset = v);
    erw!(get_iommu_type, set_iommu_type, IommuType, MUT, |m| m.hardware.platform.iommu, |w, v| w.hardware.platform.iommu = v);
    mrw!(get_rtc_use_utc, set_rtc_use_utc, bool, MUT, |m| m.hardware.platform.rtc_use_utc, |w, v| w.hardware.platform.rtc_use_utc = v);
}

sub_object!(PlatformX86Obj => IPlatformX86, "platform/x86");

fn cpu_prop(x: &mut vbox_model::CpuX86, p: CPUPropertyTypeX86) -> ApiResult<&mut bool> {
    use CPUPropertyTypeX86 as P;
    Ok(match p {
        P::PAE => &mut x.pae,
        P::TripleFaultReset => &mut x.triple_fault_reset,
        P::APIC => &mut x.apic,
        P::X2APIC => &mut x.x2apic,
        P::IBPBOnVMExit => &mut x.ibpb_on_vm_exit,
        P::IBPBOnVMEntry => &mut x.ibpb_on_vm_entry,
        P::HWVirt => &mut x.nested_hw_virt,
        P::SpecCtrl => &mut x.spec_ctrl,
        P::SpecCtrlByHost => &mut x.spec_ctrl_by_host,
        P::L1DFlushOnEMTScheduling => &mut x.l1d_flush_on_sched,
        P::L1DFlushOnVMEntry => &mut x.l1d_flush_on_vm_entry,
        P::MDSClearOnEMTScheduling => &mut x.mds_clear_on_sched,
        P::MDSClearOnVMEntry => &mut x.mds_clear_on_vm_entry,
        P::LongMode | P::Null => return Err(ApiError::invalid_arg("Invalid CPU property")),
    })
}

fn hwvirt_prop(x: &mut vbox_model::CpuX86, p: HWVirtExPropertyType) -> ApiResult<&mut bool> {
    use HWVirtExPropertyType as P;
    Ok(match p {
        P::Enabled => &mut x.hw_virt_ex,
        P::VPID => &mut x.vpid,
        P::NestedPaging => &mut x.nested_paging,
        P::UnrestrictedExecution => &mut x.unrestricted_execution,
        P::LargePages => &mut x.large_pages,
        P::Force => &mut x.hw_virt_force,
        P::UseNativeApi => &mut x.use_native_api,
        P::VirtVmsaveVmload => &mut x.virt_vmsave_vmload,
        P::Null => return Err(ApiError::invalid_arg("Invalid HWVirtEx property")),
    })
}

impl IPlatformX86 for PlatformX86Obj {
    mrw!(get_hpet_enabled, set_hpet_enabled, bool, MUT, |m| m.hardware.platform.hpet, |w, v| w.hardware.platform.hpet = v);

    fn get_cpu_property(&self, ctx: &Ctx, property: CPUPropertyTypeX86) -> ApiResult<bool> {
        let mut x = self.m.view(ctx)?.hardware.cpu.x86;
        if property == CPUPropertyTypeX86::LongMode {
            return Ok(x.long_mode.unwrap_or(true));
        }
        Ok(*cpu_prop(&mut x, property)?)
    }

    fn set_cpu_property(&self, ctx: &Ctx, property: CPUPropertyTypeX86, value: bool) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            if property == CPUPropertyTypeX86::LongMode {
                w.hardware.cpu.x86.long_mode = Some(value);
                return Ok(());
            }
            *cpu_prop(&mut w.hardware.cpu.x86, property)? = value;
            Ok(())
        })
    }

    fn get_cpuid_leaf_by_ordinal(&self, ctx: &Ctx, ordinal: u32) -> ApiResult<(u32, u32, u32, u32, u32, u32)> {
        let m = self.m.view(ctx)?;
        let l = m.hardware.cpu.x86.cpuid_leaves.get(ordinal as usize).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("CpuId override leaf #{ordinal} is out of range")))?;
        Ok((l.leaf, l.subleaf, l.eax, l.ebx, l.ecx, l.edx))
    }

    fn get_cpuid_leaf(&self, ctx: &Ctx, idx: u32, idx_sub: u32) -> ApiResult<(u32, u32, u32, u32)> {
        let m = self.m.view(ctx)?;
        let l = m
            .hardware
            .cpu
            .x86
            .cpuid_leaves
            .iter()
            .find(|l| l.leaf == idx && l.subleaf == idx_sub)
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("CpuId override leaf {idx:#x}/{idx_sub:#x} does not exist")))?;
        Ok((l.eax, l.ebx, l.ecx, l.edx))
    }

    fn set_cpuid_leaf(&self, ctx: &Ctx, idx: u32, idx_sub: u32, val_eax: u32, val_ebx: u32, val_ecx: u32, val_edx: u32) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            let leaves = &mut w.hardware.cpu.x86.cpuid_leaves;
            leaves.retain(|l| !(l.leaf == idx && l.subleaf == idx_sub));
            leaves.push(vbox_model::CpuIdLeaf { leaf: idx, subleaf: idx_sub, eax: val_eax, ebx: val_ebx, ecx: val_ecx, edx: val_edx });
            leaves.sort_by_key(|l| (l.leaf, l.subleaf));
            Ok(())
        })
    }

    fn remove_cpuid_leaf(&self, ctx: &Ctx, idx: u32, idx_sub: u32) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            let leaves = &mut w.hardware.cpu.x86.cpuid_leaves;
            let n = leaves.len();
            leaves.retain(|l| !(l.leaf == idx && l.subleaf == idx_sub));
            if n == leaves.len() {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("CpuId override leaf {idx:#x}/{idx_sub:#x} does not exist")));
            }
            Ok(())
        })
    }

    fn remove_all_cpuid_leaves(&self, ctx: &Ctx) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            w.hardware.cpu.x86.cpuid_leaves.clear();
            Ok(())
        })
    }

    fn get_hw_virt_ex_property(&self, ctx: &Ctx, property: HWVirtExPropertyType) -> ApiResult<bool> {
        let mut x = self.m.view(ctx)?.hardware.cpu.x86;
        Ok(*hwvirt_prop(&mut x, property)?)
    }

    fn set_hw_virt_ex_property(&self, ctx: &Ctx, property: HWVirtExPropertyType, value: bool) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            *hwvirt_prop(&mut w.hardware.cpu.x86, property)? = value;
            Ok(())
        })
    }
}

sub_object!(FirmwareSettingsObj => IFirmwareSettings, "firmware");

impl IFirmwareSettings for FirmwareSettingsObj {
    erw!(get_firmware_type, set_firmware_type, FirmwareType, MUT, |m| m.hardware.firmware.kind, |w, v| w.hardware.firmware.kind = v);
    mrw!(get_logo_fade_in, set_logo_fade_in, bool, MUT, |m| m.hardware.firmware.logo_fade_in, |w, v| w.hardware.firmware.logo_fade_in = v);
    mrw!(get_logo_fade_out, set_logo_fade_out, bool, MUT, |m| m.hardware.firmware.logo_fade_out, |w, v| w.hardware.firmware.logo_fade_out = v);
    mrw!(get_logo_display_time, set_logo_display_time, u32, MUT, |m| m.hardware.firmware.logo_display_time_ms, |w, v| w.hardware.firmware.logo_display_time_ms = v);
    mrw!(get_logo_image_path, set_logo_image_path, String, MUT, |m| m.hardware.firmware.logo_image_path, |w, v| w.hardware.firmware.logo_image_path = v);
    erw!(get_boot_menu_mode, set_boot_menu_mode, FirmwareBootMenuMode, MUT, |m| m.hardware.firmware.boot_menu, |w, v| w.hardware.firmware.boot_menu = v);
    mrw!(get_acpi_enabled, set_acpi_enabled, bool, MUT, |m| m.hardware.firmware.acpi, |w, v| w.hardware.firmware.acpi = v);
    mrw!(get_ioapic_enabled, set_ioapic_enabled, bool, MUT, |m| m.hardware.firmware.ioapic, |w, v| w.hardware.firmware.ioapic = v);
    erw!(get_apic_mode, set_apic_mode, APICMode, MUT, |m| m.hardware.firmware.apic_mode, |w, v| w.hardware.firmware.apic_mode = v);
    mrw!(get_time_offset, set_time_offset, i64, MUT, |m| m.hardware.firmware.time_offset_ms, |w, v| w.hardware.firmware.time_offset_ms = v);
    mrw!(get_pxe_debug_enabled, set_pxe_debug_enabled, bool, MUT, |m| m.hardware.firmware.pxe_debug, |w, v| w.hardware.firmware.pxe_debug = v);
    mrw!(get_smbios_uuid_little_endian, set_smbios_uuid_little_endian, bool, MUT, |m| m.hardware.firmware.smbios_uuid_little_endian, |w, v| w.hardware.firmware.smbios_uuid_little_endian = v);
    mrw!(get_auto_serial_num_gen, set_auto_serial_num_gen, bool, MUT, |m| m.hardware.firmware.auto_serial_number, |w, v| w.hardware.firmware.auto_serial_number = v);
}

sub_object!(VrdeServerObj => IVRDEServer, "vrde");

impl IVRDEServer for VrdeServerObj {
    mrw!(get_enabled, set_enabled, bool, RUN, |m| m.hardware.vrde.enabled, |w, v| w.hardware.vrde.enabled = v);
    erw!(get_auth_type, set_auth_type, AuthType, RUN, |m| m.hardware.vrde.auth_type, |w, v| w.hardware.vrde.auth_type = v);
    mrw!(get_auth_timeout, set_auth_timeout, u32, RUN, |m| m.hardware.vrde.auth_timeout_ms, |w, v| w.hardware.vrde.auth_timeout_ms = v);
    mrw!(get_allow_multi_connection, set_allow_multi_connection, bool, RUN, |m| m.hardware.vrde.allow_multi_connection, |w, v| w.hardware.vrde.allow_multi_connection = v);
    mrw!(get_reuse_single_connection, set_reuse_single_connection, bool, RUN, |m| m.hardware.vrde.reuse_single_connection, |w, v| w.hardware.vrde.reuse_single_connection = v);
    mrw!(get_vrde_ext_pack, set_vrde_ext_pack, String, RUN, |m| m.hardware.vrde.ext_pack, |w, v| w.hardware.vrde.ext_pack = v);
    mrw!(get_auth_library, set_auth_library, String, RUN, |m| m.hardware.vrde.auth_library, |w, v| w.hardware.vrde.auth_library = v);

    fn get_vrde_properties(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        let m = self.m.view(ctx)?;
        let mut keys: Vec<String> = ["TCP/Ports", "TCP/Address", "VideoChannel/Enabled", "VideoChannel/Quality", "VideoChannel/DownscaleProtection", "Client/DisableDisplay", "Client/DisableInput", "Client/DisableAudio", "Client/DisableUSB", "Client/DisableClipboard", "Client/DisableUpstreamAudio", "Client/DisableRDPDR", "H3DRedirect/Enabled", "Security/Method", "Security/ServerCertificate", "Security/ServerPrivateKey", "Security/CACertificate", "Audio/RateCorrectionMode", "Audio/LogPath"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        for k in m.hardware.vrde.properties.keys() {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
        Ok(keys)
    }

    fn set_vrde_property(&self, ctx: &Ctx, key: String, value: String) -> ApiResult<()> {
        self.m.edit(ctx, RUN, |w| {
            if value.is_empty() {
                w.hardware.vrde.properties.remove(&key);
            } else {
                w.hardware.vrde.properties.insert(key, value);
            }
            Ok(())
        })
    }

    fn get_vrde_property(&self, ctx: &Ctx, key: String) -> ApiResult<String> {
        Ok(self.m.view(ctx)?.hardware.vrde.properties.get(&key).cloned().unwrap_or_default())
    }
}

pub struct UsbControllerObj {
    pub m: MachineObj,
    pub name: String,
}

impl Identity for UsbControllerObj {
    fn identity(&self) -> String {
        format!("{}/usbctl/{}", self.m.identity(), self.name)
    }
}

api::vbox_object!(UsbControllerObj => IUSBController);

impl UsbControllerObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::UsbController> {
        self.m
            .view(ctx)?
            .hardware
            .usb
            .controllers
            .iter()
            .find(|c| c.name == self.name)
            .cloned()
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a USB controller named '{}'", self.name)))
    }
}

impl IUSBController for UsbControllerObj {
    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.name)
    }

    fn set_name(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        let old = self.name.clone();
        self.m.edit(ctx, MUT, |w| {
            if let Some(c) = w.hardware.usb.controllers.iter_mut().find(|c| c.name == old) {
                c.name = name;
            }
            Ok(())
        })
    }

    fn get_type(&self, ctx: &Ctx) -> ApiResult<USBControllerType> {
        Ok(m2a(self.get(ctx)?.kind))
    }

    fn set_type(&self, ctx: &Ctx, type_: USBControllerType) -> ApiResult<()> {
        let k = a2m(type_)?;
        let n = self.name.clone();
        self.m.edit(ctx, MUT, |w| {
            if let Some(c) = w.hardware.usb.controllers.iter_mut().find(|c| c.name == n) {
                c.kind = k;
            }
            Ok(())
        })
    }

    fn get_usb_standard(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(match self.get(ctx)?.kind {
            vbox_model::UsbControllerType::Ohci => 0x0101,
            vbox_model::UsbControllerType::Ehci => 0x0200,
            vbox_model::UsbControllerType::Xhci => 0x0300,
        })
    }
}

sub_object!(UsbDeviceFiltersObj => IUSBDeviceFilters, "usbfilters");

/// A USB device filter, detached until inserted.
pub enum FilterState {
    Detached(Box<vbox_model::UsbDeviceFilter>),
    Attached(usize),
}

pub struct UsbDeviceFilterObj {
    pub m: MachineObj,
    pub id: u64,
    pub st: Mutex<FilterState>,
}

static NEXT_FILTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Identity for UsbDeviceFilterObj {
    fn identity(&self) -> String {
        match &*self.st.lock().unwrap() {
            FilterState::Attached(i) => format!("{}/usbfilter/{i}", self.m.identity()),
            FilterState::Detached(_) => format!("usbfilter/new/{}", self.id),
        }
    }
}

api::vbox_object!(UsbDeviceFilterObj => IUSBDeviceFilter);

impl UsbDeviceFilterObj {
    fn attached(m: MachineObj, i: usize) -> UsbDeviceFilterObj {
        UsbDeviceFilterObj { m, id: NEXT_FILTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed), st: Mutex::new(FilterState::Attached(i)) }
    }

    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::UsbDeviceFilter> {
        let st = self.st.lock().unwrap();
        match &*st {
            FilterState::Detached(f) => Ok((**f).clone()),
            FilterState::Attached(i) => {
                let i = *i;
                drop(st);
                self.m.view(ctx)?.hardware.usb.device_filters.get(i).cloned().ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "The USB device filter was removed"))
            }
        }
    }

    fn set(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::UsbDeviceFilter)) -> ApiResult<()> {
        let mut st = self.st.lock().unwrap();
        match &mut *st {
            FilterState::Detached(x) => {
                f(x);
                Ok(())
            }
            FilterState::Attached(i) => {
                let i = *i;
                drop(st);
                self.m.edit(ctx, RUN, |w| {
                    let x = w.hardware.usb.device_filters.get_mut(i).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "The USB device filter was removed"))?;
                    f(x);
                    Ok(())
                })
            }
        }
    }
}

macro_rules! frw {
    ($get:ident, $set:ident, $t:ty, $f:ident) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            Ok(self.get(ctx)?.$f)
        }
        fn $set(&self, ctx: &Ctx, v: $t) -> ApiResult<()> {
            self.set(ctx, |x| x.$f = v)
        }
    };
}

impl IUSBDeviceFilter for UsbDeviceFilterObj {
    frw!(get_name, set_name, String, name);
    frw!(get_active, set_active, bool, active);
    frw!(get_vendor_id, set_vendor_id, String, vendor_id);
    frw!(get_product_id, set_product_id, String, product_id);
    frw!(get_revision, set_revision, String, revision);
    frw!(get_manufacturer, set_manufacturer, String, manufacturer);
    frw!(get_product, set_product, String, product);
    frw!(get_serial_number, set_serial_number, String, serial_number);
    frw!(get_port, set_port, String, port);
    frw!(get_remote, set_remote, String, remote);
    frw!(get_masked_interfaces, set_masked_interfaces, u32, masked_interfaces);
}

impl IUSBDeviceFilters for UsbDeviceFiltersObj {
    fn get_device_filters(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let n = self.m.view(ctx)?.hardware.usb.device_filters.len();
        Ok((0..n).map(|i| obj(UsbDeviceFilterObj::attached(self.m.clone(), i))).collect())
    }

    fn create_device_filter(&self, _ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        let f = vbox_model::UsbDeviceFilter { name, ..Default::default() };
        Ok(obj(UsbDeviceFilterObj { m: self.m.clone(), id: NEXT_FILTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed), st: Mutex::new(FilterState::Detached(Box::new(f))) }))
    }

    fn insert_device_filter(&self, ctx: &Ctx, position: u32, filter: Option<ObjArc>) -> ApiResult<()> {
        let fo = filter.as_ref().and_then(|o| o.as_any().downcast_ref::<UsbDeviceFilterObj>()).ok_or_else(|| ApiError::invalid_arg("Not a USB device filter"))?;
        let data = match &*fo.st.lock().unwrap() {
            FilterState::Detached(f) => (**f).clone(),
            FilterState::Attached(_) => return Err(ApiError::invalid_arg("The given USB device filter is already in the list")),
        };
        let mut at = 0usize;
        self.m.edit(ctx, RUN, |w| {
            let v = &mut w.hardware.usb.device_filters;
            at = (position as usize).min(v.len());
            v.insert(at, data);
            Ok(())
        })?;
        *fo.st.lock().unwrap() = FilterState::Attached(at);
        Ok(())
    }

    fn remove_device_filter(&self, ctx: &Ctx, position: u32) -> ApiResult<Option<ObjArc>> {
        let mut removed = None;
        self.m.edit(ctx, RUN, |w| {
            let v = &mut w.hardware.usb.device_filters;
            if position as usize >= v.len() {
                return Err(ApiError::invalid_arg(format!("Invalid position: {position} (must be in range [0, {}])", v.len().saturating_sub(1))));
            }
            removed = Some(v.remove(position as usize));
            Ok(())
        })?;
        let f = removed.expect("set above");
        Ok(obj(UsbDeviceFilterObj { m: self.m.clone(), id: NEXT_FILTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed), st: Mutex::new(FilterState::Detached(Box::new(f))) }))
    }
}

sub_object!(AudioSettingsObj => IAudioSettings, "audio");

impl IAudioSettings for AudioSettingsObj {
    fn get_adapter(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(AudioAdapterObj { m: self.m.clone() }))
    }
}

sub_object!(AudioAdapterObj => IAudioAdapter, "audio/adapter");

impl IAudioAdapter for AudioAdapterObj {
    mrw!(get_enabled, set_enabled, bool, MUT, |m| m.hardware.audio.enabled, |w, v| w.hardware.audio.enabled = v);
    mrw!(get_enabled_in, set_enabled_in, bool, RUN, |m| m.hardware.audio.enabled_in, |w, v| w.hardware.audio.enabled_in = v);
    mrw!(get_enabled_out, set_enabled_out, bool, RUN, |m| m.hardware.audio.enabled_out, |w, v| w.hardware.audio.enabled_out = v);
    erw!(get_audio_controller, set_audio_controller, AudioControllerType, MUT, |m| m.hardware.audio.controller, |w, v| w.hardware.audio.controller = v);
    erw!(get_audio_codec, set_audio_codec, AudioCodecType, MUT, |m| m.hardware.audio.codec, |w, v| w.hardware.audio.codec = v);
    erw!(get_audio_driver, set_audio_driver, AudioDriverType, MUT, |m| m.hardware.audio.driver, |w, v| w.hardware.audio.driver = v);

    fn get_properties_list(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.m.view(ctx)?.hardware.audio.properties.keys().cloned().collect())
    }

    fn set_property(&self, ctx: &Ctx, key: String, value: String) -> ApiResult<()> {
        self.m.edit(ctx, MUT, |w| {
            if value.is_empty() {
                w.hardware.audio.properties.remove(&key);
            } else {
                w.hardware.audio.properties.insert(key, value);
            }
            Ok(())
        })
    }

    fn get_property(&self, ctx: &Ctx, key: String) -> ApiResult<String> {
        Ok(self.m.view(ctx)?.hardware.audio.properties.get(&key).cloned().unwrap_or_default())
    }
}

pub struct SerialPortObj {
    pub m: MachineObj,
    pub slot: u32,
}

impl Identity for SerialPortObj {
    fn identity(&self) -> String {
        format!("{}/serial/{}", self.m.identity(), self.slot)
    }
}

api::vbox_object!(SerialPortObj => ISerialPort);

impl SerialPortObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::SerialPort> {
        let m = self.m.view(ctx)?;
        Ok(m.hardware.serial_ports.iter().find(|p| p.slot == self.slot).cloned().unwrap_or_else(|| vbox_model::SerialPort::standard(self.slot)))
    }

    fn set(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::SerialPort) -> ApiResult<()>) -> ApiResult<()> {
        let slot = self.slot;
        self.m.edit(ctx, MUT, |w| {
            let v = &mut w.hardware.serial_ports;
            if !v.iter().any(|p| p.slot == slot) {
                v.push(vbox_model::SerialPort::standard(slot));
                v.sort_by_key(|p| p.slot);
            }
            f(v.iter_mut().find(|p| p.slot == slot).expect("inserted above"))
        })
    }
}

macro_rules! prw {
    ($get:ident, $set:ident, $t:ty, $f:ident) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            Ok(self.get(ctx)?.$f)
        }
        fn $set(&self, ctx: &Ctx, v: $t) -> ApiResult<()> {
            self.set(ctx, |x| {
                x.$f = v;
                Ok(())
            })
        }
    };
}

impl ISerialPort for SerialPortObj {
    fn get_slot(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.slot)
    }

    prw!(get_enabled, set_enabled, bool, enabled);
    prw!(get_io_address, set_io_address, u32, io_address);
    prw!(get_irq, set_irq, u32, irq);

    fn get_host_mode(&self, ctx: &Ctx) -> ApiResult<PortMode> {
        Ok(m2a(self.get(ctx)?.mode))
    }

    fn set_host_mode(&self, ctx: &Ctx, v: PortMode) -> ApiResult<()> {
        let mode = a2m(v)?;
        self.set(ctx, |x| {
            x.mode = mode;
            Ok(())
        })
    }

    prw!(get_server, set_server, bool, server);
    prw!(get_path, set_path, String, path);

    fn get_uart_type(&self, ctx: &Ctx) -> ApiResult<UartType> {
        Ok(m2a(self.get(ctx)?.uart))
    }

    fn set_uart_type(&self, ctx: &Ctx, v: UartType) -> ApiResult<()> {
        let u = a2m(v)?;
        self.set(ctx, |x| {
            x.uart = u;
            Ok(())
        })
    }
}

pub struct ParallelPortObj {
    pub m: MachineObj,
    pub slot: u32,
}

impl Identity for ParallelPortObj {
    fn identity(&self) -> String {
        format!("{}/parallel/{}", self.m.identity(), self.slot)
    }
}

api::vbox_object!(ParallelPortObj => IParallelPort);

impl ParallelPortObj {
    fn standard(slot: u32) -> vbox_model::ParallelPort {
        let (io_base, irq) = if slot == 0 { (0x378, 7) } else { (0x278, 5) };
        vbox_model::ParallelPort { slot, io_base, irq, ..Default::default() }
    }

    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::ParallelPort> {
        let m = self.m.view(ctx)?;
        Ok(m.hardware.parallel_ports.iter().find(|p| p.slot == self.slot).cloned().unwrap_or_else(|| Self::standard(self.slot)))
    }

    fn set(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::ParallelPort) -> ApiResult<()>) -> ApiResult<()> {
        let slot = self.slot;
        self.m.edit(ctx, MUT, |w| {
            let v = &mut w.hardware.parallel_ports;
            if !v.iter().any(|p| p.slot == slot) {
                v.push(Self::standard(slot));
                v.sort_by_key(|p| p.slot);
            }
            f(v.iter_mut().find(|p| p.slot == slot).expect("inserted above"))
        })
    }
}

impl IParallelPort for ParallelPortObj {
    fn get_slot(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.slot)
    }

    prw!(get_enabled, set_enabled, bool, enabled);
    prw!(get_io_base, set_io_base, u32, io_base);
    prw!(get_irq, set_irq, u32, irq);
    prw!(get_path, set_path, String, path);
}

/// Where a shared folder lives.
pub enum FolderOwner {
    Machine(MachineObj),
    Global,
    Transient(Uuid, vbox_model::SharedFolder),
}

pub struct SharedFolderObj {
    pub owner: FolderOwner,
    pub name: String,
}

impl SharedFolderObj {
    pub fn machine(m: MachineObj, name: &str) -> SharedFolderObj {
        SharedFolderObj { owner: FolderOwner::Machine(m), name: name.to_string() }
    }

    pub fn global(name: &str) -> SharedFolderObj {
        SharedFolderObj { owner: FolderOwner::Global, name: name.to_string() }
    }

    pub fn transient(m: Uuid, f: vbox_model::SharedFolder) -> SharedFolderObj {
        SharedFolderObj { name: f.name.clone(), owner: FolderOwner::Transient(m, f) }
    }

    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::SharedFolder> {
        let list = match &self.owner {
            FolderOwner::Machine(m) => m.view(ctx)?.hardware.shared_folders,
            FolderOwner::Global => ctx.core().global_config()?.shared_folders,
            FolderOwner::Transient(_, f) => return Ok(f.clone()),
        };
        list.into_iter().find(|f| f.name == self.name).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a shared folder named '{}'", self.name)))
    }

    fn set(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::SharedFolder)) -> ApiResult<()> {
        let name = self.name.clone();
        let missing = || ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a shared folder named '{name}'"));
        match &self.owner {
            FolderOwner::Machine(m) => m.edit_now(ctx, StateDep::MutableOrSavedOrRunning, |w| {
                let x = w.hardware.shared_folders.iter_mut().find(|x| x.name == self.name).ok_or_else(missing)?;
                f(x);
                Ok(())
            }),
            FolderOwner::Global => {
                let mut err = None;
                ctx.core().modify_global(|g| {
                    match g.shared_folders.iter_mut().find(|x| x.name == self.name) {
                        Some(x) => f(x),
                        None => err = Some(missing()),
                    }
                    Ok(())
                })?;
                err.map_or(Ok(()), Err)
            }
            FolderOwner::Transient(..) => Err(ApiError::code(crate::core::ResultCode::NotSupported, "Transient shared folders cannot be changed; remove and create them again")),
        }
    }
}

impl Identity for SharedFolderObj {
    fn identity(&self) -> String {
        match &self.owner {
            FolderOwner::Machine(m) => format!("{}/sharedfolder/{}", m.identity(), self.name),
            FolderOwner::Global => format!("sharedfolder/{}", self.name),
            FolderOwner::Transient(m, _) => format!("console/{m}/sharedfolder/{}", self.name),
        }
    }
}

api::vbox_object!(SharedFolderObj => ISharedFolder);

impl ISharedFolder for SharedFolderObj {
    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.name)
    }

    fn get_host_path(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.host_path)
    }

    fn get_accessible(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(std::path::Path::new(&self.get(ctx)?.host_path).is_dir())
    }

    fn get_writable(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.writable)
    }

    fn set_writable(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.set(ctx, |f| f.writable = v)
    }

    fn get_auto_mount(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.auto_mount)
    }

    fn set_auto_mount(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.set(ctx, |f| f.auto_mount = v)
    }

    fn get_auto_mount_point(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.auto_mount_point)
    }

    fn set_auto_mount_point(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.set(ctx, |f| f.auto_mount_point = v)
    }

    fn get_last_access_error(&self, ctx: &Ctx) -> ApiResult<String> {
        let f = self.get(ctx)?;
        Ok(if std::path::Path::new(&f.host_path).is_dir() { String::new() } else { format!("The shared folder path '{}' does not exist on the host", f.host_path) })
    }

    fn get_symlink_policy(&self, ctx: &Ctx) -> ApiResult<SymlinkPolicy> {
        Ok(self.get(ctx)?.symlink_policy.map_or(SymlinkPolicy::None, m2a))
    }

    fn set_symlink_policy(&self, ctx: &Ctx, v: SymlinkPolicy) -> ApiResult<()> {
        let p = if v == SymlinkPolicy::None { None } else { Some(a2m(v)?) };
        self.set(ctx, |f| f.symlink_policy = p)
    }
}

sub_object!(BandwidthControlObj => IBandwidthControl, "bwctl");

impl IBandwidthControl for BandwidthControlObj {
    fn get_num_groups(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.m.view(ctx)?.hardware.io.bandwidth_groups.len() as u32)
    }

    fn create_bandwidth_group(&self, ctx: &Ctx, name: String, type_: BandwidthGroupType, max_bytes_per_sec: i64) -> ApiResult<()> {
        let k = a2m(type_)?;
        if max_bytes_per_sec < 0 {
            return Err(ApiError::invalid_arg("The maximum bandwidth must not be negative"));
        }
        self.m.check_mutable(ctx, StateDep::Mutable)?;
        Ok(ctx.core().create_bandwidth_group(&self.m.id, &name, k, max_bytes_per_sec as u64)?)
    }

    fn delete_bandwidth_group(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        self.m.check_mutable(ctx, StateDep::Mutable)?;
        Ok(ctx.core().delete_bandwidth_group(&self.m.id, &name)?)
    }

    fn get_bandwidth_group(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        let m = self.m.view(ctx)?;
        if !m.hardware.io.bandwidth_groups.iter().any(|g| g.name == name) {
            return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Bandwidth group '{name}' does not exist")));
        }
        Ok(obj(BandwidthGroupObj { m: self.m.clone(), name }))
    }

    fn get_all_bandwidth_groups(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let m = self.m.view(ctx)?;
        Ok(m.hardware.io.bandwidth_groups.iter().map(|g| obj(BandwidthGroupObj { m: self.m.clone(), name: g.name.clone() })).collect())
    }
}

pub struct BandwidthGroupObj {
    pub m: MachineObj,
    pub name: String,
}

impl Identity for BandwidthGroupObj {
    fn identity(&self) -> String {
        format!("{}/bwgroup/{}", self.m.identity(), self.name)
    }
}

api::vbox_object!(BandwidthGroupObj => IBandwidthGroup);

impl BandwidthGroupObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<(vbox_model::BandwidthGroup, u32)> {
        let m = self.m.view(ctx)?;
        let g = m
            .hardware
            .io
            .bandwidth_groups
            .iter()
            .find(|g| g.name == self.name)
            .cloned()
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Bandwidth group '{}' does not exist", self.name)))?;
        let refs = m.hardware.storage_controllers.iter().flat_map(|c| c.attachments.iter()).filter(|a| a.bandwidth_group == self.name).count()
            + m.hardware.network_adapters.iter().filter(|n| n.bandwidth_group == self.name).count();
        Ok((g, refs as u32))
    }
}

impl IBandwidthGroup for BandwidthGroupObj {
    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.0.name)
    }

    fn get_type(&self, ctx: &Ctx) -> ApiResult<BandwidthGroupType> {
        Ok(m2a(self.get(ctx)?.0.kind))
    }

    fn get_reference(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.get(ctx)?.1)
    }

    fn get_max_bytes_per_sec(&self, ctx: &Ctx) -> ApiResult<i64> {
        Ok(self.get(ctx)?.0.max_bytes_per_sec as i64)
    }

    fn set_max_bytes_per_sec(&self, ctx: &Ctx, v: i64) -> ApiResult<()> {
        if v < 0 {
            return Err(ApiError::invalid_arg("The maximum bandwidth must not be negative"));
        }
        self.m.check_mutable(ctx, StateDep::MutableOrRunning)?;
        Ok(ctx.core().set_bandwidth_limit(&self.m.id, &self.name, v as u64)?)
    }
}

