// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IHost`, `IHostNetworkInterface` and `IHostUSBDevice` with real host facts.

use vbox_model::{DeviceType, Uuid};

use crate::api::{self, IHost, IHostNetworkInterface, IHostUSBDevice, IUSBDevice};
use vbox_manage::output::list::{HostUsbDevice, UsbDeviceState};
use crate::host;
use crate::impls::medium::MediumObj;
use crate::impls::sysprops::host_architecture;
use crate::impls::progress::ProgressObj;
use crate::impls::{m2a, now_ms, obj};
use crate::core::{HostInterfaceKind, HostNetworkInterface, IpConfig};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

pub struct HostObj;

impl Identity for HostObj {
    fn identity(&self) -> String {
        "host".into()
    }
}

api::vbox_object!(HostObj => IHost);

/// Stable interface id: VirtualBox's on Linux, the name bytes as a UUID.
pub fn interface_uuid(name: &str) -> Uuid {
    crate::core::network::interface_id(name)
}

fn nif_objects(ctx: &Ctx, filter: impl Fn(&HostNetworkInterface) -> bool) -> ApiResult<Vec<Option<ObjArc>>> {
    Ok(ctx.core().host_network_interfaces()?.into_iter().filter(|i| filter(i)).map(|i| obj(HostNetworkInterfaceObj { name: i.name })).collect())
}

impl IHost for HostObj {
    fn get_architecture(&self, _ctx: &Ctx) -> ApiResult<api::PlatformArchitecture> {
        Ok(m2a(host_architecture()))
    }

    fn get_dvd_drives(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(host::drives("sr").iter().map(|d| obj(MediumObj::host_drive(d, DeviceType::Dvd))).collect())
    }

    fn get_floppy_drives(&self, _ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(host::drives("fd").iter().map(|d| obj(MediumObj::host_drive(d, DeviceType::Floppy))).collect())
    }

    fn get_network_interfaces(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        nif_objects(ctx, |_| true)
    }

    fn get_usb_devices(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().host_usb_devices().into_iter().map(|d| obj(HostUsbDeviceObj { id: d.id })).collect())
    }

    fn find_usb_device_by_address(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        usb_lookup(ctx.core().host_usb_devices(), |d| d.address == name, format!("Could not find a USB device with address '{name}'"))
    }

    fn find_usb_device_by_id(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let u = crate::impls::parse_uuid(&id)?.to_string();
        usb_lookup(ctx.core().host_usb_devices(), |d| d.id.eq_ignore_ascii_case(&u), format!("Could not find a USB device with uuid {{{u}}}"))
    }

    fn get_name_servers(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(host::dns().0)
    }

    fn get_v6_name_servers(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(host::dns().1)
    }

    fn get_domain_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(host::dns().2)
    }

    fn get_search_strings(&self, _ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(host::dns().3)
    }

    fn get_processor_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::processor_count())
    }

    fn get_processor_online_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::processor_online_count())
    }

    fn get_processor_core_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::core_count(false))
    }

    fn get_processor_online_core_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::core_count(true))
    }

    fn get_memory_size(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::memory_mb().0)
    }

    fn get_memory_available(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(host::memory_mb().1)
    }

    fn get_operating_system(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(host::uname().sysname)
    }

    fn get_os_version(&self, _ctx: &Ctx) -> ApiResult<String> {
        let u = host::uname();
        Ok(format!("{} ({})", u.release, u.version))
    }

    fn get_utc_time(&self, _ctx: &Ctx) -> ApiResult<i64> {
        Ok(now_ms())
    }

    fn get_processor_speed(&self, _ctx: &Ctx, cpu_id: u32) -> ApiResult<u32> {
        Ok(host::processor_speed(cpu_id))
    }

    fn get_processor_feature(&self, _ctx: &Ctx, feature: api::ProcessorFeature) -> ApiResult<bool> {
        use api::ProcessorFeature as F;
        Ok(match feature {
            F::HWVirtEx => host::hw_virt(),
            F::PAE => host::has_flag("pae"),
            F::LongMode => host::has_flag("lm"),
            F::NestedPaging => host::nested_paging(),
            F::UnrestrictedGuest => host::unrestricted_guest(),
            F::NestedHWVirt => host::nested_hw_virt(),
            F::VirtVmsaveVmload => host::has_flag("svm") && host::has_flag("v_vmsave_vmload"),
        })
    }

    fn get_processor_description(&self, _ctx: &Ctx, cpu_id: u32) -> ApiResult<String> {
        Ok(host::processor_description(cpu_id))
    }

    fn find_host_dvd_drive(&self, _ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        host::drives("sr")
            .into_iter()
            .find(|d| *d == name || d.trim_start_matches("/dev/") == name)
            .map(|d| obj(MediumObj::host_drive(&d, DeviceType::Dvd)))
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The host DVD drive named '{name}' could not be found")))
    }

    fn find_host_floppy_drive(&self, _ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        host::drives("fd")
            .into_iter()
            .find(|d| *d == name || d.trim_start_matches("/dev/") == name)
            .map(|d| obj(MediumObj::host_drive(&d, DeviceType::Floppy)))
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The host floppy drive named '{name}' could not be found")))
    }

    fn find_host_network_interface_by_name(&self, ctx: &Ctx, name: String) -> ApiResult<Option<ObjArc>> {
        let i = ctx.core().host_network_interfaces()?.into_iter().find(|i| i.name == name).ok_or_else(|| {
            ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The host network interface named '{name}' could not be found"))
        })?;
        Ok(obj(HostNetworkInterfaceObj { name: i.name }))
    }

    fn find_host_network_interface_by_id(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let u = crate::impls::parse_uuid(&id)?;
        let i = ctx.core().host_network_interfaces()?.into_iter().find(|i| i.id == u).ok_or_else(|| {
            ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The host network interface with the given GUID {{{id}}} could not be found"))
        })?;
        Ok(obj(HostNetworkInterfaceObj { name: i.name }))
    }

    fn find_host_network_interfaces_of_type(&self, ctx: &Ctx, type_: api::HostNetworkInterfaceType) -> ApiResult<Vec<Option<ObjArc>>> {
        nif_objects(ctx, |i| match type_ {
            api::HostNetworkInterfaceType::HostOnly => i.kind == HostInterfaceKind::HostOnly,
            api::HostNetworkInterfaceType::Bridged => i.kind == HostInterfaceKind::Bridged,
            api::HostNetworkInterfaceType::Invalid => false,
        })
    }

    fn create_host_only_network_interface(&self, ctx: &Ctx) -> ApiResult<(Option<ObjArc>, Option<ObjArc>)> {
        // As VirtualBox: a failure of the privileged step completes the progress with the error.
        let me: ObjArc = std::sync::Arc::new(HostObj);
        match ctx.core().create_host_only_interface() {
            Ok(name) => {
                let p = ProgressObj::completed(&ctx.srv, "Creating host only network interface", Some(me), Ok(()));
                Ok((obj(HostNetworkInterfaceObj { name }), Some(p as ObjArc)))
            }
            Err(e) => Ok((None, Some(ProgressObj::completed(&ctx.srv, "Creating host only network interface", Some(me), Err(e.into())) as ObjArc))),
        }
    }

    fn remove_host_only_network_interface(&self, ctx: &Ctx, id: String) -> ApiResult<Option<ObjArc>> {
        let u = crate::impls::parse_uuid(&id)?;
        let i = ctx.core().host_only_interfaces()?.into_iter().find(|i| i.id == u).ok_or_else(|| {
            ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Host network interface with UUID {{{u}}} does not exist"))
        })?;
        let res = ctx.core().remove_host_only_interface(&i.name).map_err(ApiError::from);
        let me: ObjArc = std::sync::Arc::new(HostObj);
        Ok(Some(ProgressObj::completed(&ctx.srv, "Removing host network interface", Some(me), res) as ObjArc))
    }

    fn generate_mac_address(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(vbox_model::profile::generate_mac())
    }

    fn is_execution_engine_supported(&self, _ctx: &Ctx, cpu: api::CPUArchitecture, engine: api::VMExecutionEngine) -> ApiResult<bool> {
        let arch_ok = match host_architecture() {
            vbox_model::PlatformArchitecture::X86 => matches!(cpu, api::CPUArchitecture::Any | api::CPUArchitecture::x86 | api::CPUArchitecture::AMD64),
            vbox_model::PlatformArchitecture::Arm => matches!(cpu, api::CPUArchitecture::Any | api::CPUArchitecture::ARMv8_64),
        };
        Ok(arch_ok && matches!(engine, api::VMExecutionEngine::Default | api::VMExecutionEngine::HwVirt) && host::kvm_available())
    }
}

pub struct HostNetworkInterfaceObj {
    pub name: String,
}

impl Identity for HostNetworkInterfaceObj {
    fn identity(&self) -> String {
        format!("hostif/{}", self.name)
    }
}

api::vbox_object!(HostNetworkInterfaceObj => IHostNetworkInterface);

impl HostNetworkInterfaceObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<HostNetworkInterface> {
        ctx.core()
            .host_network_interfaces()?
            .into_iter()
            .find(|i| i.name == self.name)
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The host network interface '{}' is gone", self.name)))
    }
}

impl IHostNetworkInterface for HostNetworkInterfaceObj {
    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.name.clone())
    }

    fn get_short_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.name.clone())
    }

    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(interface_uuid(&self.name).to_string())
    }

    fn get_network_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(format!("{}{}", crate::core::network::HOST_IF_NETWORK_PREFIX, self.name))
    }

    fn get_dhcp_enabled(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }

    fn get_ip_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.ipv4)
    }

    fn get_network_mask(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.ipv4_mask)
    }

    fn get_ipv6_supported(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(std::path::Path::new("/proc/net/if_inet6").exists())
    }

    fn get_ipv6_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.ipv6)
    }

    fn get_ipv6_network_mask_prefix_length(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.get(ctx)?.ipv6_prefix)
    }

    fn get_hardware_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.mac)
    }

    fn get_medium_type(&self, ctx: &Ctx) -> ApiResult<api::HostNetworkInterfaceMediumType> {
        Ok(if self.get(ctx)?.ethernet { api::HostNetworkInterfaceMediumType::Ethernet } else { api::HostNetworkInterfaceMediumType::Unknown })
    }

    fn get_status(&self, ctx: &Ctx) -> ApiResult<api::HostNetworkInterfaceStatus> {
        Ok(if self.get(ctx)?.up { api::HostNetworkInterfaceStatus::Up } else { api::HostNetworkInterfaceStatus::Down })
    }

    fn get_interface_type(&self, ctx: &Ctx) -> ApiResult<api::HostNetworkInterfaceType> {
        Ok(match self.get(ctx)?.kind {
            HostInterfaceKind::HostOnly => api::HostNetworkInterfaceType::HostOnly,
            HostInterfaceKind::Bridged => api::HostNetworkInterfaceType::Bridged,
        })
    }

    fn get_wireless(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.wireless)
    }

    fn enable_static_ip_config(&self, ctx: &Ctx, ip_address: String, network_mask: String) -> ApiResult<()> {
        Ok(ctx.core().configure_host_only_interface(&self.name, &IpConfig::V4 { ip: ip_address, mask: network_mask })?)
    }

    fn enable_static_ip_config_v6(&self, ctx: &Ctx, ipv6_address: String, prefix: u32) -> ApiResult<()> {
        Ok(ctx.core().configure_host_only_interface(&self.name, &IpConfig::V6 { ip: ipv6_address, prefix })?)
    }
}

/// One host USB device from `devices` as an API object, or `VBOX_E_OBJECT_NOT_FOUND`.
pub fn usb_lookup(devices: Vec<HostUsbDevice>, want: impl Fn(&HostUsbDevice) -> bool, missing: String) -> ApiResult<Option<ObjArc>> {
    let d = devices.into_iter().find(|d| want(d)).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, missing))?;
    Ok(obj(HostUsbDeviceObj { id: d.id }))
}

/// A host USB device, named by the UUID `list usbhost` gives it.
pub struct HostUsbDeviceObj {
    pub id: String,
}

impl Identity for HostUsbDeviceObj {
    fn identity(&self) -> String {
        format!("hostusb/{}", self.id)
    }
}

api::vbox_object!(HostUsbDeviceObj => IHostUSBDevice);

impl HostUsbDeviceObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<HostUsbDevice> {
        ctx.core()
            .host_usb_devices()
            .into_iter()
            .find(|d| d.id == self.id)
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("The USB device {{{}}} is gone", self.id)))
    }
}

impl IUSBDevice for HostUsbDeviceObj {
    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.id.clone())
    }

    fn get_vendor_id(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(self.get(ctx)?.vendor_id)
    }

    fn get_product_id(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(self.get(ctx)?.product_id)
    }

    fn get_revision(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(self.get(ctx)?.revision)
    }

    fn get_manufacturer(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.device_info.first().cloned().unwrap_or_default())
    }

    fn get_product(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.device_info.get(1).cloned().unwrap_or_default())
    }

    fn get_serial_number(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.serial_number)
    }

    fn get_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.address)
    }

    fn get_port(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(self.get(ctx)?.port)
    }

    fn get_port_path(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.port_path)
    }

    fn get_version(&self, ctx: &Ctx) -> ApiResult<u16> {
        Ok(self.get(ctx)?.version)
    }

    fn get_remote(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }

    fn get_device_info(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.get(ctx)?.device_info)
    }

    fn get_backend(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok("Default".into())
    }
}

impl IHostUSBDevice for HostUsbDeviceObj {
    fn get_state(&self, ctx: &Ctx) -> ApiResult<api::USBDeviceState> {
        Ok(match self.get(ctx)?.state {
            UsbDeviceState::NotSupported => api::USBDeviceState::NotSupported,
            UsbDeviceState::Unavailable => api::USBDeviceState::Unavailable,
            UsbDeviceState::Busy => api::USBDeviceState::Busy,
            UsbDeviceState::Available => api::USBDeviceState::Available,
            UsbDeviceState::Held => api::USBDeviceState::Held,
            UsbDeviceState::Captured => api::USBDeviceState::Captured,
        })
    }
}
