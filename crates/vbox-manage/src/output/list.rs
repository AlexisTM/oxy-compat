// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Formatters for every `VBoxManage list` kind (VBoxManageList.cpp, plus
//! listNATNetworks from VBoxManageNATNetwork.cpp). The caller fills the plain
//! structs; each function appends exactly what VBoxManage prints to stdout.

use std::fmt::Write;

use super::showvminfo::{
    self, AudioDriver, Chipset, DeviceType, InaccessibleVm, VmInfo, VmInfoDetails, hex_special, time_spec_to_string,
};
use crate::cmd::info::PlatformArch;
use crate::error::Rendered;

/// The `[word]` header of `list --multiple`, with the blank separator line
/// before every list but the first.
pub fn multiple_header(out: &mut String, first: bool, word: &str) {
    if !first {
        out.push('\n');
    }
    let _ = writeln!(out, "[{word}]");
}

// ---------------------------------------------------------------------------
// vms / runningvms

/// One registered machine.
#[derive(Clone, Debug, PartialEq)]
pub enum VmEntry {
    /// Only `name`, `uuid` and `state` matter for the short listing.
    Accessible(Box<VmInfo>),
    Inaccessible(InaccessibleVm),
}

impl VmEntry {
    fn name(&self) -> &str {
        match self {
            VmEntry::Accessible(v) => &v.name,
            VmEntry::Inaccessible(_) => "",
        }
    }

    fn show(&self, out: &mut Rendered, details: VmInfoDetails) {
        match self {
            VmEntry::Accessible(v) => showvminfo::show_vm_info_with(&mut out.stdout, v, details, None),
            VmEntry::Inaccessible(v) => showvminfo::show_inaccessible_vm(out, v, details),
        }
    }
}

fn vm_details(long: bool) -> VmInfoDetails {
    if long { VmInfoDetails::Standard } else { VmInfoDetails::Compact }
}

/// `list vms`: `"name" {uuid}` lines, or the full report per VM with `--long`.
/// `--sorted` orders by name (inaccessible machines have an empty name).
pub fn list_vms(out: &mut Rendered, vms: &[VmEntry], long: bool, sorted: bool) {
    let mut order: Vec<&VmEntry> = vms.iter().collect();
    if sorted {
        order.sort_by(|a, b| a.name().cmp(b.name()));
    }
    for vm in order {
        vm.show(out, vm_details(long));
    }
}

/// `list runningvms`: the accessible machines in a running-like state.
pub fn list_running_vms(out: &mut Rendered, vms: &[VmEntry], long: bool) {
    for vm in vms {
        if let VmEntry::Accessible(v) = vm
            && v.state.is_listed_as_running()
        {
            vm.show(out, vm_details(long));
        }
    }
}

// ---------------------------------------------------------------------------
// ostypes / ossubtypes

/// An IGuestOSType.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsType {
    pub id: String,
    pub description: String,
    pub family_id: String,
    pub family_description: String,
    pub subtype: String,
    /// `None` for PlatformArchitecture_None.
    pub arch: Option<PlatformArch>,
    pub is_64bit: bool,
}

/// platformArchitectureToStr.
pub fn arch_name(a: Option<PlatformArch>) -> &'static str {
    match a {
        Some(PlatformArch::X86) => "x86",
        Some(PlatformArch::Arm) => "ARMv8",
        None => "<Unknown>",
    }
}

fn show_os_type(out: &mut String, t: &OsType, long: bool) {
    if long {
        let _ = writeln!(out, "ID:               {}", t.id);
        let _ = writeln!(out, "Description:      {}", t.description);
        let _ = writeln!(out, "Family ID:        {}", t.family_id);
        let _ = writeln!(out, "Family Desc:      {}", t.family_description);
        if !t.subtype.is_empty() {
            let _ = writeln!(out, "OS Subtype:       {}", t.subtype);
        }
        let _ = writeln!(out, "Architecture:     {}", arch_name(t.arch));
        let _ = writeln!(out, "64 bit:           {}", t.is_64bit);
    } else {
        let _ = writeln!(out, "ID / Description: {} -- {}", t.id, t.description);
        if !t.subtype.is_empty() {
            let _ = writeln!(out, "Family:           {} / {} ({})", t.family_id, t.subtype, t.family_description);
        } else {
            let _ = writeln!(out, "Family:           {} ({})", t.family_id, t.family_description);
        }
        let _ = writeln!(out, "Architecture:     {}{}", arch_name(t.arch), if t.is_64bit { " (64-bit)" } else { "" });
    }
    out.push('\n');
}

/// `list ostypes`, optionally filtered by `--platform-arch`.
pub fn list_os_types(out: &mut String, types: &[OsType], long: bool, sorted: bool, filter: Option<PlatformArch>) {
    let _ = writeln!(out, "Supported guest OS types{}:\n", if filter.is_some() { " (filtered)" } else { "" });
    let mut v: Vec<&OsType> = types.iter().filter(|t| filter.is_none() || t.arch == filter).collect();
    if sorted {
        v.sort_by(|a, b| a.id.cmp(&b.id));
    }
    for t in v {
        show_os_type(out, t, long);
    }
}

/// A guest OS family with its subtypes and their descriptions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OsFamily {
    pub id: String,
    pub subtypes: Vec<(String, Vec<String>)>,
}

/// `list ossubtypes`.
pub fn list_os_subtypes(out: &mut String, families: &[OsFamily]) {
    for f in families {
        let _ = writeln!(out, "{}", f.id);
        for (st, descs) in &f.subtypes {
            let _ = writeln!(out, "\t{st}");
            for d in descs {
                let _ = writeln!(out, "\t\t{d}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// hostdvds / hostfloppies / intnets / groups

/// A host drive medium: UUID and location.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostDriveMedium {
    pub uuid: String,
    pub location: String,
}

/// `list hostdvds` and `list hostfloppies`.
pub fn list_host_drive_media(out: &mut String, drives: &[HostDriveMedium]) {
    for d in drives {
        let _ = writeln!(out, "UUID:         {}", d.uuid);
        let _ = writeln!(out, "Name:         {}\n", d.location);
    }
}

/// `list intnets`.
pub fn list_internal_networks(out: &mut String, names: &[String]) {
    for n in names {
        let _ = writeln!(out, "Name:        {n}");
    }
}

/// `list groups`.
pub fn list_groups(out: &mut String, groups: &[String]) {
    for g in groups {
        let _ = writeln!(out, "\"{g}\"");
    }
}

// ---------------------------------------------------------------------------
// bridgedifs / hostonlyifs / hostonlynets / cloudnets / natnets

/// HostNetworkInterfaceMediumType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostIfMediumType {
    #[default]
    Ethernet,
    Ppp,
    Slip,
    Unknown,
}

/// HostNetworkInterfaceStatus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostIfStatus {
    Up,
    #[default]
    Down,
    Unknown,
}

/// An IHostNetworkInterface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostNetworkInterface {
    pub name: String,
    pub guid: String,
    pub dhcp_enabled: bool,
    pub ip_address: String,
    pub network_mask: String,
    pub ipv6_address: String,
    pub ipv6_prefix_length: u32,
    pub hardware_address: String,
    pub medium_type: HostIfMediumType,
    pub wireless: bool,
    pub status: HostIfStatus,
    pub network_name: String,
}

/// `list bridgedifs` / `list hostifs` / `list hostonlyifs`.
pub fn list_network_interfaces(out: &mut String, ifs: &[HostNetworkInterface]) {
    for i in ifs {
        let _ = writeln!(out, "Name:            {}", i.name);
        let _ = writeln!(out, "GUID:            {}", i.guid);
        let _ = writeln!(out, "DHCP:            {}", if i.dhcp_enabled { "Enabled" } else { "Disabled" });
        let _ = writeln!(out, "IPAddress:       {}", i.ip_address);
        let _ = writeln!(out, "NetworkMask:     {}", i.network_mask);
        let _ = writeln!(out, "IPV6Address:     {}", i.ipv6_address);
        let _ = writeln!(out, "IPV6NetworkMaskPrefixLength: {}", i.ipv6_prefix_length as i32);
        let _ = writeln!(out, "HardwareAddress: {}", i.hardware_address);
        let medium = match i.medium_type {
            HostIfMediumType::Ethernet => "Ethernet",
            HostIfMediumType::Ppp => "PPP",
            HostIfMediumType::Slip => "SLIP",
            HostIfMediumType::Unknown => "Unknown",
        };
        let _ = writeln!(out, "MediumType:      {medium}");
        let _ = writeln!(out, "Wireless:        {}", if i.wireless { "Yes" } else { "No" });
        let status = match i.status {
            HostIfStatus::Up => "Up",
            HostIfStatus::Down => "Down",
            HostIfStatus::Unknown => "Unknown",
        };
        let _ = writeln!(out, "Status:          {status}");
        let _ = writeln!(out, "VBoxNetworkName: {}\n", i.network_name);
    }
}

/// An IHostOnlyNetwork.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostOnlyNetwork {
    pub name: String,
    pub id: String,
    pub enabled: bool,
    pub network_mask: String,
    pub lower_ip: String,
    pub upper_ip: String,
}

/// `list hostonlynets`.
pub fn list_host_only_networks(out: &mut String, nets: &[HostOnlyNetwork]) {
    for n in nets {
        let _ = writeln!(out, "Name:            {}", n.name);
        let _ = writeln!(out, "GUID:            {}\n", n.id);
        let _ = writeln!(out, "State:           {}", if n.enabled { "Enabled" } else { "Disabled" });
        let _ = writeln!(out, "NetworkMask:     {}", n.network_mask);
        let _ = writeln!(out, "LowerIP:         {}", n.lower_ip);
        let _ = writeln!(out, "UpperIP:         {}", n.upper_ip);
        let _ = writeln!(out, "VBoxNetworkName: hostonly-{}\n", n.name);
    }
}

/// An ICloudNetwork.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudNetwork {
    pub name: String,
    pub enabled: bool,
    pub provider: String,
    pub profile: String,
    pub network_id: String,
}

/// `list cloudnets`.
pub fn list_cloud_networks(out: &mut String, nets: &[CloudNetwork]) {
    for n in nets {
        let _ = writeln!(out, "Name:            {}", n.name);
        let _ = writeln!(out, "State:           {}", if n.enabled { "Enabled" } else { "Disabled" });
        let _ = writeln!(out, "CloudProvider:   {}", n.provider);
        let _ = writeln!(out, "CloudProfile:    {}", n.profile);
        let _ = writeln!(out, "CloudNetworkId:  {}", n.network_id);
        let _ = writeln!(out, "VBoxNetworkName: cloud-{}\n", n.name);
    }
}

/// An INATNetwork.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NatNetwork {
    pub name: String,
    pub enabled: bool,
    pub network: String,
    pub gateway: String,
    pub need_dhcp_server: bool,
    pub ipv6_enabled: bool,
    pub ipv6_prefix: String,
    pub advertise_default_ipv6_route: bool,
    pub port_forward_rules4: Vec<String>,
    pub port_forward_rules6: Vec<String>,
    pub local_mappings: Vec<String>,
}

fn yes_no(v: bool) -> &'static str {
    if v { "Yes" } else { "No" }
}

/// printNATNetwork, also used by `natnetwork list`.
pub fn print_nat_network(out: &mut String, n: &NatNetwork, long: bool) {
    let _ = writeln!(out, "Name:         {}", n.name);
    if long {
        let _ = writeln!(out, "Enabled:      {}", yes_no(n.enabled));
    }
    let _ = writeln!(out, "Network:      {}", n.network);
    let _ = writeln!(out, "Gateway:      {}", n.gateway);
    let _ = writeln!(out, "DHCP Server:  {}", yes_no(n.need_dhcp_server));
    let _ = writeln!(out, "IPv6:         {}", yes_no(n.ipv6_enabled));
    let _ = writeln!(out, "IPv6 Prefix:  {}", n.ipv6_prefix);
    let _ = writeln!(out, "IPv6 Default: {}", yes_no(n.advertise_default_ipv6_route));
    if long {
        for (title, v) in [
            ("Port-forwarding (ipv4)\n", &n.port_forward_rules4),
            ("Port-forwarding (ipv6)\n", &n.port_forward_rules6),
            ("Loopback mappings (ipv4)\n", &n.local_mappings),
        ] {
            if !v.is_empty() {
                out.push_str(title);
                for s in v {
                    let _ = writeln!(out, "        {s}");
                }
            }
        }
    }
    out.push('\n');
}

/// `list natnets` / `list natnetworks`.
pub fn list_nat_networks(out: &mut String, nets: &[NatNetwork], long: bool, sorted: bool) {
    let mut v: Vec<&NatNetwork> = nets.iter().collect();
    if sorted {
        v.sort_by(|a, b| a.name.cmp(&b.name));
    }
    for n in v {
        print_nat_network(out, n, long);
    }
}

// ---------------------------------------------------------------------------
// hostinfo / hostcpuids

/// IHost data of `list hostinfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostInfo {
    pub utc_time_ms: i64,
    pub processor_online_count: u32,
    pub processor_count: u32,
    pub processor_online_core_count: u32,
    pub processor_core_count: u32,
    pub hw_virt_ex: bool,
    pub pae: bool,
    pub long_mode: bool,
    pub nested_paging: bool,
    pub unrestricted_guest: bool,
    pub nested_hw_virt: bool,
    pub virt_vmsave_vmload: bool,
    /// Speed in MHz (0 when unknown) and description of each processor.
    pub processors: Vec<(u32, String)>,
    pub memory_size_mb: u32,
    pub memory_available_mb: u32,
    pub operating_system: String,
    pub os_version: String,
}

/// `list hostinfo`.
pub fn list_host_info(out: &mut String, h: &HostInfo) {
    out.push_str("Host Information:\n\n");
    let _ = writeln!(out, "Host time: {}", time_spec_to_string(h.utc_time_ms));
    let _ = writeln!(out, "Processor online count: {}", h.processor_online_count);
    let _ = writeln!(out, "Processor count: {}", h.processor_count);
    let _ = writeln!(out, "Processor online core count: {}", h.processor_online_core_count);
    let _ = writeln!(out, "Processor core count: {}", h.processor_core_count);
    for (name, v) in [
        ("HW virtualization", h.hw_virt_ex),
        ("PAE", h.pae),
        ("long mode", h.long_mode),
        ("nested paging", h.nested_paging),
        ("unrestricted guest", h.unrestricted_guest),
        ("nested HW virtualization", h.nested_hw_virt),
        ("virt. vmsave/vmload", h.virt_vmsave_vmload),
    ] {
        let _ = writeln!(out, "Processor supports {name}: {}", if v { "yes" } else { "no" });
    }
    for (i, (speed, desc)) in h.processors.iter().enumerate() {
        if *speed != 0 {
            let _ = writeln!(out, "Processor#{i} speed: {speed} MHz");
        } else {
            let _ = writeln!(out, "Processor#{i} speed: unknown");
        }
        let _ = writeln!(out, "Processor#{i} description: {desc}");
    }
    let _ = writeln!(out, "Memory size: {} MByte", h.memory_size_mb);
    let _ = writeln!(out, "Memory available: {} MByte", h.memory_available_mb);
    let _ = writeln!(out, "Operating system: {}", h.operating_system);
    let _ = writeln!(out, "Operating system version: {}", h.os_version);
}

/// A host CPUID leaf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostCpuIdLeaf {
    pub leaf: u32,
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

/// `list hostcpuids`. `None` on an ARM host, which prints nothing.
pub fn list_host_cpuids(out: &mut String, x86_leaves: Option<&[HostCpuIdLeaf]>) {
    let Some(leaves) = x86_leaves else { return };
    out.push_str("Host CPUIDs:\n\nLeaf no.  EAX      EBX      ECX      EDX\n");
    for l in leaves {
        let _ = writeln!(out, "{:08x}  {:08x} {:08x} {:08x} {:08x}", l.leaf, l.eax, l.ebx, l.ecx, l.edx);
    }
}

// ---------------------------------------------------------------------------
// hddbackends / hdds / dvds / floppies

/// getDeviceTypeText.
pub fn device_type_text(t: DeviceType) -> &'static str {
    match t {
        DeviceType::HardDisk => "HardDisk",
        DeviceType::Dvd => "DVD",
        DeviceType::Floppy => "Floppy",
        DeviceType::Null => "Null",
        DeviceType::Network => "Network",
        DeviceType::Usb => "USB",
        DeviceType::SharedFolder => "SharedFolder",
        DeviceType::Graphics3D => "Graphics3D",
        DeviceType::End => "Unknown",
    }
}

/// DataType of a medium format property.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DataType {
    Int32,
    Int8,
    #[default]
    String,
}

/// One configuration property of a medium format.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackendProperty {
    pub name: String,
    pub description: String,
    pub data_type: DataType,
    pub flags: u32,
    pub default: String,
}

/// An IMediumFormat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HddBackend {
    pub id: String,
    pub name: String,
    /// The OR of all MediumFormatCapabilities.
    pub capabilities: u32,
    pub extensions: Vec<(String, DeviceType)>,
    pub properties: Vec<BackendProperty>,
}

/// `list hddbackends`.
pub fn list_hdd_backends(out: &mut String, backends: &[HddBackend]) {
    out.push_str("Supported hard disk backends:\n\n");
    for (i, b) in backends.iter().enumerate() {
        let _ = write!(
            out,
            "Backend {i}: id='{}' description='{}' capabilities={} extensions='",
            b.id,
            b.name,
            hex_special(b.capabilities.into(), 6)
        );
        let ext: Vec<String> = b.extensions.iter().map(|(e, t)| format!("{e} ({})", device_type_text(*t))).collect();
        out.push_str(&ext.join(","));
        out.push('\'');
        out.push_str(" properties=(");
        for (j, p) in b.properties.iter().enumerate() {
            let _ = write!(out, "\n  name='{}' desc='{}' type=", p.name, p.description);
            out.push_str(match p.data_type {
                DataType::Int32 => "int",
                DataType::Int8 => "byte",
                DataType::String => "string",
            });
            let _ = write!(out, " flags={}", hex_special(p.flags.into(), 4));
            let _ = write!(out, " default='{}'", p.default);
            if j + 1 != b.properties.len() {
                out.push_str(", ");
            }
        }
        out.push_str(")\n");
    }
}

/// A medium with its children, as listMedia walks them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediumNode<M> {
    pub uuid: String,
    pub medium: M,
    pub children: Vec<MediumNode<M>>,
}

/// The parent label of top-level media in `list hdds`.
pub const HDD_BASE_PARENT: &str = "base";

/// listMedia: each medium through `show` (showMediumInfo with the parent
/// UUID, or `top_parent` at the top level), a blank line, then its children
/// depth first. `top_parent` is `Some("base")` for hdds and `None` for dvds
/// and floppies.
pub fn list_media<M>(
    out: &mut String,
    media: &[MediumNode<M>],
    top_parent: Option<&str>,
    show: &mut dyn FnMut(&mut String, &M, Option<&str>),
) {
    for m in media {
        show(out, &m.medium, top_parent);
        out.push('\n');
        if !m.children.is_empty() {
            list_media(out, &m.children, Some(&m.uuid), show);
        }
    }
}

// ---------------------------------------------------------------------------
// usbhost / usbfilters

/// USBConnectionSpeed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsbSpeed {
    Null,
    Low,
    #[default]
    Full,
    High,
    Super,
    SuperPlus,
}

/// USBDeviceState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsbDeviceState {
    NotSupported,
    Unavailable,
    Busy,
    #[default]
    Available,
    Held,
    Captured,
}

/// An IHostUSBDevice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostUsbDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// BCD.
    pub revision: u16,
    pub port: u16,
    pub version: u16,
    pub speed: UsbSpeed,
    /// DeviceInfo: manufacturer, then product.
    pub device_info: Vec<String>,
    pub serial_number: String,
    pub address: String,
    pub port_path: String,
    pub state: UsbDeviceState,
}

/// `list usbhost`.
pub fn list_usb_host(out: &mut String, devs: &[HostUsbDevice]) {
    out.push_str("Host USB Devices:\n\n");
    if devs.is_empty() {
        out.push_str("<none>\n\n");
        return;
    }
    for d in devs {
        let (hi, lo) = (d.revision >> 8, d.revision & 0xff);
        let _ = writeln!(out, "UUID:               {}", d.id);
        let _ = writeln!(out, "VendorId:           {} ({:04X})", hex_special(d.vendor_id.into(), 6), d.vendor_id);
        let _ = writeln!(out, "ProductId:          {} ({:04X})", hex_special(d.product_id.into(), 6), d.product_id);
        let _ = writeln!(out, "Revision:           {hi}.{lo} ({hi:02}{lo:02})");
        let _ = writeln!(out, "Port:               {}", d.port);
        let speed = match d.speed {
            UsbSpeed::Low => "Low",
            UsbSpeed::Full => "Full",
            UsbSpeed::High => "High",
            UsbSpeed::Super => "Super",
            UsbSpeed::SuperPlus => "SuperPlus",
            UsbSpeed::Null => "?",
        };
        let _ = writeln!(out, "USB version/speed:  {}/{speed}", d.version);
        // The product line reuses the manufacturer when DeviceInfo has one entry.
        let mut s = String::new();
        if let Some(m) = d.device_info.first() {
            s = m.clone();
        }
        if !s.is_empty() {
            let _ = writeln!(out, "Manufacturer:       {s}");
        }
        if let Some(p) = d.device_info.get(1) {
            s = p.clone();
        }
        if !s.is_empty() {
            let _ = writeln!(out, "Product:            {s}");
        }
        for (label, v) in [
            ("SerialNumber:       ", &d.serial_number),
            ("Address:            ", &d.address),
            ("Port path:          ", &d.port_path),
        ] {
            if !v.is_empty() {
                let _ = writeln!(out, "{label}{v}");
            }
        }
        let state = match d.state {
            UsbDeviceState::NotSupported => "Not supported",
            UsbDeviceState::Unavailable => "Unavailable",
            UsbDeviceState::Busy => "Busy",
            UsbDeviceState::Available => "Available",
            UsbDeviceState::Held => "Held",
            UsbDeviceState::Captured => "Captured",
        };
        let _ = writeln!(out, "Current State:      {state}\n");
    }
}

/// USBDeviceFilterAction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsbFilterAction {
    Null,
    #[default]
    Ignore,
    Hold,
}

/// An IHostUSBDeviceFilter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostUsbFilter {
    pub active: bool,
    pub action: UsbFilterAction,
    pub name: String,
    pub vendor_id: String,
    pub product_id: String,
    pub revision: String,
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
    pub port: String,
}

/// `list usbfilters`.
pub fn list_usb_filters(out: &mut String, filters: &[HostUsbFilter]) {
    out.push_str("Global USB Device Filters:\n\n");
    if filters.is_empty() {
        out.push_str("<none>\n\n");
        return;
    }
    for (i, f) in filters.iter().enumerate() {
        let _ = writeln!(out, "Index:            {i}");
        let _ = writeln!(out, "Active:           {}", if f.active { "yes" } else { "no" });
        let action = match f.action {
            UsbFilterAction::Ignore => "Ignore",
            UsbFilterAction::Hold => "Hold",
            UsbFilterAction::Null => "<invalid>",
        };
        let _ = writeln!(out, "Action:           {action}");
        let _ = writeln!(out, "Name:             {}", f.name);
        let _ = writeln!(out, "VendorId:         {}", f.vendor_id);
        let _ = writeln!(out, "ProductId:        {}", f.product_id);
        let _ = writeln!(out, "Revision:         {}", f.revision);
        let _ = writeln!(out, "Manufacturer:     {}", f.manufacturer);
        let _ = writeln!(out, "Product:          {}", f.product);
        let _ = writeln!(out, "Serial Number:    {}", f.serial_number);
        let _ = writeln!(out, "Port:             {}\n", f.port);
    }
}

// ---------------------------------------------------------------------------
// systemproperties

/// Per-chipset limits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChipsetProperties {
    pub chipset: Chipset,
    pub max_network_adapters: u32,
    pub max_ide: u32,
    pub max_sata: u32,
    pub max_scsi: u32,
    pub max_sas: u32,
    pub max_nvme: u32,
    pub max_virtio_scsi: u32,
    pub max_floppy: u32,
}

/// IPlatformProperties.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlatformProperties {
    pub serial_port_count: u32,
    pub parallel_port_count: u32,
    pub max_boot_position: u32,
    pub floppy_ports: u32,
    pub floppy_devices_per_port: u32,
    pub virtio_scsi_ports: u32,
    pub virtio_scsi_devices_per_port: u32,
    pub ide_ports: u32,
    pub ide_devices_per_port: u32,
    pub sata_ports: u32,
    pub sata_devices_per_port: u32,
    pub scsi_ports: u32,
    pub scsi_devices_per_port: u32,
    pub sas_ports: u32,
    pub sas_devices_per_port: u32,
    pub nvme_ports: u32,
    pub nvme_devices_per_port: u32,
    /// SupportedChipsetTypes with their limits.
    pub chipsets: Vec<ChipsetProperties>,
}

/// ProxyMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyMode {
    #[default]
    System,
    NoProxy,
    Manual,
    Unknown,
}

/// ISystemProperties data of `list systemproperties`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemProperties {
    pub api_version: String,
    pub min_guest_ram: u32,
    pub max_guest_ram: u32,
    pub min_guest_vram: u32,
    pub max_guest_vram: u32,
    pub max_guest_monitors: u32,
    pub min_guest_cpus: u32,
    pub max_guest_cpus: u32,
    pub info_vd_size: i64,
    pub default_machine_folder: String,
    pub raw_mode_supported: bool,
    pub exclusive_hw_virt: bool,
    pub default_hard_disk_format: String,
    pub vrde_auth_library: String,
    pub web_service_auth_library: String,
    pub default_vrde_ext_pack: String,
    pub default_crypto_ext_pack: String,
    pub log_history_count: u32,
    pub default_frontend: String,
    pub default_audio_driver: AudioDriver,
    pub autostart_database_path: String,
    pub default_additions_iso: String,
    pub logging_level: String,
    pub proxy_mode: ProxyMode,
    pub proxy_url: String,
    /// Printed by builds with VBOX_WITH_MAIN_NLS.
    pub language_id: Option<String>,
    pub host_platform: PlatformProperties,
    /// SupportedPlatformArchitectures with their properties.
    pub platforms: Vec<(PlatformArch, PlatformProperties)>,
}

fn chipset_text(c: Chipset) -> &'static str {
    match c {
        Chipset::Piix3 => "PIIX3",
        Chipset::Ich9 => "ICH9",
        Chipset::ArmV8Virtual => "ARMv8Virtual",
        Chipset::Null => "<Unknown>",
    }
}

fn list_platform_properties(out: &mut String, p: &PlatformProperties) {
    for (label, v) in [
        ("Maximum Serial Port count:              ", p.serial_port_count),
        ("Maximum Parallel Port count:            ", p.parallel_port_count),
        ("Maximum Boot Position:                  ", p.max_boot_position),
        ("Maximum Floppy Port count:              ", p.floppy_ports),
        ("Maximum Floppy Devices per Port:        ", p.floppy_devices_per_port),
        ("Maximum virtio-scsi Port count:         ", p.virtio_scsi_ports),
        ("Maximum virtio-scsi Devices per Port:   ", p.virtio_scsi_devices_per_port),
        ("Maximum IDE Port count:                 ", p.ide_ports),
        ("Maximum IDE Devices per port:           ", p.ide_devices_per_port),
        ("Maximum SATA Port count:                ", p.sata_ports),
        ("Maximum SATA Device per port:          ", p.sata_devices_per_port),
        ("Maximum SCSI Port count:                ", p.scsi_ports),
        ("Maximum SCSI Devices per port:          ", p.scsi_devices_per_port),
        ("Maximum SAS Port count:                 ", p.sas_ports),
        ("Maximum SAS Devices per Port:           ", p.sas_devices_per_port),
        ("Maximum NVMe Port count:                ", p.nvme_ports),
        ("Maximum NVMe Devices per Port:          ", p.nvme_devices_per_port),
    ] {
        let _ = writeln!(out, "{label}{v}");
    }
    out.push_str("Supported chipsets:                     ");
    let names: Vec<&str> = p.chipsets.iter().map(|c| chipset_text(c.chipset)).collect();
    out.push_str(&names.join(", "));
    out.push('\n');
    for (i, c) in p.chipsets.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let n = chipset_text(c.chipset);
        let _ = writeln!(out, "{n} chipset properties:");
        let _ = writeln!(out, "Maximum {n} Network Adapter count:   {}", c.max_network_adapters);
        let _ = writeln!(out, "Maximum {n} IDE Controllers:   {}", c.max_ide);
        let _ = writeln!(out, "Maximum {n} SATA Controllers:  {}", c.max_sata);
        let _ = writeln!(out, "Maximum {n} SCSI Controllers:  {}", c.max_scsi);
        let _ = writeln!(out, "Maximum {n} SAS Controllers:   {}", c.max_sas);
        let _ = writeln!(out, "Maximum {n} NVMe Controllers:  {}", c.max_nvme);
        let _ = writeln!(out, "Maximum {n} virtio-scsi Controllers:  {}", c.max_virtio_scsi);
        let _ = writeln!(out, "Maximum {n} Floppy Controllers:{}", c.max_floppy);
    }
}

/// `list systemproperties`.
pub fn list_system_properties(out: &mut String, s: &SystemProperties) {
    let _ = writeln!(out, "API version:                     {}", s.api_version);
    let _ = writeln!(out, "Minimum guest RAM size:          {} Megabytes", s.min_guest_ram);
    let _ = writeln!(out, "Maximum guest RAM size:          {} Megabytes", s.max_guest_ram);
    let _ = writeln!(out, "Minimum video RAM size:          {} Megabytes", s.min_guest_vram);
    let _ = writeln!(out, "Maximum video RAM size:          {} Megabytes", s.max_guest_vram);
    let _ = writeln!(out, "Maximum guest monitor count:     {}", s.max_guest_monitors);
    let _ = writeln!(out, "Minimum guest CPU count:         {}", s.min_guest_cpus);
    let _ = writeln!(out, "Maximum guest CPU count:         {}", s.max_guest_cpus);
    let _ = writeln!(out, "Virtual disk limit (info):       {} Bytes", s.info_vd_size);
    let _ = writeln!(out, "Default machine folder:          {}", s.default_machine_folder);
    let _ = writeln!(out, "Raw-mode Supported:              {}", if s.raw_mode_supported { "yes" } else { "no" });
    let _ = writeln!(out, "Exclusive HW virtualization use: {}", if s.exclusive_hw_virt { "on" } else { "off" });
    let _ = writeln!(out, "Default hard disk format:        {}", s.default_hard_disk_format);
    let _ = writeln!(out, "VRDE auth library:               {}", s.vrde_auth_library);
    let _ = writeln!(out, "Webservice auth. library:        {}", s.web_service_auth_library);
    let _ = writeln!(out, "Remote desktop ExtPack:          {}", s.default_vrde_ext_pack);
    let _ = writeln!(out, "VM encryption ExtPack:           {}", s.default_crypto_ext_pack);
    let _ = writeln!(out, "Log history count:               {}", s.log_history_count);
    let _ = writeln!(out, "Default frontend:                {}", s.default_frontend);
    let audio = match s.default_audio_driver {
        AudioDriver::Default => "Default",
        AudioDriver::Null => "Null",
        AudioDriver::Oss => "OSS",
        AudioDriver::Alsa => "ALSA",
        AudioDriver::Pulse => "PulseAudio",
        AudioDriver::WinMm => "WinMM",
        AudioDriver::DirectSound => "DirectSound",
        AudioDriver::Was => "Windows Audio Session",
        AudioDriver::CoreAudio => "CoreAudio",
        AudioDriver::SolAudio => "SolAudio",
        AudioDriver::Mmpm => "MMPM",
    };
    let _ = writeln!(out, "Default audio driver:            {audio}");
    let _ = writeln!(out, "Autostart database path:         {}", s.autostart_database_path);
    let _ = writeln!(out, "Default Guest Additions ISO:     {}", s.default_additions_iso);
    let _ = writeln!(out, "Logging Level:                   {}", s.logging_level);
    let proxy = match s.proxy_mode {
        ProxyMode::System => "System",
        ProxyMode::NoProxy => "NoProxy",
        ProxyMode::Manual => "Manual",
        ProxyMode::Unknown => "Unknown",
    };
    let _ = writeln!(out, "Proxy Mode:                      {proxy}");
    let _ = writeln!(out, "Proxy URL:                       {}", s.proxy_url);
    if let Some(l) = &s.language_id {
        let _ = writeln!(out, "User language:                   {l}");
    }
    out.push_str("Host platform properties:\n");
    list_platform_properties(out, &s.host_platform);
    out.push('\n');
    out.push_str("Supported platform architectures: ");
    let names: Vec<&str> = s.platforms.iter().map(|(a, _)| arch_name(Some(*a))).collect();
    out.push_str(&names.join(","));
    out.push_str("\n\n");
    for (i, (a, p)) in s.platforms.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let _ = writeln!(out, "{} platform properties:", arch_name(Some(*a)));
        list_platform_properties(out, p);
    }
}

// ---------------------------------------------------------------------------
// updates

/// UpdateChannel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateChannel {
    Invalid,
    #[default]
    Stable,
    All,
    WithBetas,
    WithTesting,
}

/// IUpdateAgent of the host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateAgent {
    pub enabled: bool,
    pub check_count: u32,
    pub check_frequency: u32,
    pub channel: UpdateChannel,
    pub repository_url: String,
    pub last_check_date: String,
}

/// `list updates`.
pub fn list_updates(out: &mut String, u: &UpdateAgent) {
    let _ = writeln!(out, "Enabled:                      {}", if u.enabled { "yes" } else { "no" });
    let _ = writeln!(out, "Check count:                  {}", u.check_count);
    match u.check_frequency {
        0 => out.push_str("Check frequency:              never\n"),
        1 => out.push_str("Check frequency:              every day\n"),
        n => {
            let _ = writeln!(out, "Check frequency:              every {n} days");
        }
    }
    let ch = match u.channel {
        UpdateChannel::Stable => "Stable: Maintenance and minor releases within the same major release",
        UpdateChannel::All => "All releases: All stable releases, including major versions",
        UpdateChannel::WithBetas => "With Betas: All stable and major releases, including beta versions",
        UpdateChannel::WithTesting => "With Testing: All stable, major and beta releases, including testing versions",
        UpdateChannel::Invalid => "Unset",
    };
    let _ = writeln!(out, "Channel:                         {ch}");
    let _ = writeln!(out, "Repository:                      {}", u.repository_url);
    let _ = writeln!(out, "Last check date:                 {}", u.last_check_date);
}

// ---------------------------------------------------------------------------
// dhcpservers

/// DHCPOptionEncoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DhcpOptionEncoding {
    #[default]
    Normal,
    Hex,
    Other(u32),
}

/// An IDHCPConfig.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DhcpConfig {
    pub min_lease_time: u32,
    pub default_lease_time: u32,
    pub max_lease_time: u32,
    pub forced_options: Vec<u32>,
    pub suppressed_options: Vec<u32>,
    pub options: Vec<(u32, DhcpOptionEncoding, String)>,
}

/// DHCPGroupConditionType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DhcpConditionType {
    #[default]
    Mac,
    MacWildcard,
    VendorClassId,
    VendorClassIdWildcard,
    UserClassId,
    UserClassIdWildcard,
}

/// An IDHCPGroupCondition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DhcpCondition {
    pub inclusive: bool,
    pub condition_type: DhcpConditionType,
    pub value: String,
}

/// An IDHCPGroupConfig.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DhcpGroup {
    pub name: String,
    pub conditions: Vec<DhcpCondition>,
    pub config: DhcpConfig,
}

/// Who an individual config applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DhcpIndividualScope {
    Mac(String),
    MachineNic { machine_id: String, slot: u32, mac: String },
}

/// An IDHCPIndividualConfig.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DhcpIndividual {
    pub scope: DhcpIndividualScope,
    pub fixed_address: String,
    pub config: DhcpConfig,
}

/// An IDHCPServer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DhcpServer {
    pub network_name: String,
    pub ip_address: String,
    pub lower_ip: String,
    pub upper_ip: String,
    pub network_mask: String,
    pub enabled: bool,
    pub global: DhcpConfig,
    pub groups: Vec<DhcpGroup>,
    pub individuals: Vec<DhcpIndividual>,
}

fn lease(out: &mut String, label: &str, secs: u32) {
    if secs == 0 {
        let _ = writeln!(out, "    {label}default");
    } else {
        let _ = writeln!(out, "    {label}{secs} sec");
    }
}

fn option_list(out: &mut String, label: &str, v: &[u32]) {
    if v.is_empty() {
        let _ = writeln!(out, "    {label}None");
        return;
    }
    let s: Vec<String> = v.iter().map(|o| o.to_string()).collect();
    let _ = writeln!(out, "    {label}{}", s.join(", "));
}

/// showDhcpConfig.
pub fn show_dhcp_config(out: &mut String, c: &DhcpConfig) {
    lease(out, "minLeaseTime:     ", c.min_lease_time);
    lease(out, "defaultLeaseTime: ", c.default_lease_time);
    lease(out, "maxLeaseTime:     ", c.max_lease_time);
    option_list(out, "Forced options:   ", &c.forced_options);
    option_list(out, "Suppressed opts.: ", &c.suppressed_options);
    if c.options.is_empty() {
        out.push_str("    DHCP options:     None\n");
    }
    for (opt, enc, val) in &c.options {
        let o = *opt as i32;
        match enc {
            DhcpOptionEncoding::Normal => {
                let _ = writeln!(out, "      {o:3}/legacy: {val}");
            }
            DhcpOptionEncoding::Hex => {
                let _ = writeln!(out, "      {o:3}/hex:    {val}");
            }
            DhcpOptionEncoding::Other(e) => {
                let _ = writeln!(out, "      {o:3}/{e}?: {val}");
            }
        }
    }
}

/// `list dhcpservers`.
pub fn list_dhcp_servers(out: &mut String, servers: &[DhcpServer]) {
    for (i, s) in servers.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let _ = writeln!(out, "NetworkName:    {}", s.network_name);
        let _ = writeln!(out, "Dhcpd IP:       {}", s.ip_address);
        let _ = writeln!(out, "LowerIPAddress: {}", s.lower_ip);
        let _ = writeln!(out, "UpperIPAddress: {}", s.upper_ip);
        let _ = writeln!(out, "NetworkMask:    {}", s.network_mask);
        let _ = writeln!(out, "Enabled:        {}", yes_no(s.enabled));
        out.push_str("Global Configuration:\n");
        show_dhcp_config(out, &s.global);
        if s.groups.is_empty() {
            out.push_str("Groups:               None\n");
        }
        for g in &s.groups {
            let _ = writeln!(out, "Group:                {}", g.name);
            if g.conditions.is_empty() {
                out.push_str("    Conditions:       None\n");
            }
            for c in &g.conditions {
                let t = match c.condition_type {
                    DhcpConditionType::Mac => "MAC       ",
                    DhcpConditionType::MacWildcard => "MAC*      ",
                    DhcpConditionType::VendorClassId => "VendorCID ",
                    DhcpConditionType::VendorClassIdWildcard => "VendorCID*",
                    DhcpConditionType::UserClassId => "UserCID   ",
                    DhcpConditionType::UserClassIdWildcard => "UserCID*  ",
                };
                let _ = writeln!(
                    out,
                    "    Conditions:       {} {t} {}",
                    if c.inclusive { "include" } else { "exclude" },
                    c.value
                );
            }
            show_dhcp_config(out, &g.config);
        }
        if s.individuals.is_empty() {
            out.push_str("Individual Configs:   None\n");
        }
        for h in &s.individuals {
            match &h.scope {
                DhcpIndividualScope::Mac(m) => {
                    let _ = writeln!(out, "Individual Config:    MAC {m}");
                }
                DhcpIndividualScope::MachineNic { machine_id, slot, mac } => {
                    let _ = writeln!(out, "Individual Config:    VM NIC: {machine_id} slot {slot}, MAC {mac}");
                }
            }
            if h.fixed_address.is_empty() {
                out.push_str("    Fixed Address:    dynamic\n");
            } else {
                let _ = writeln!(out, "    Fixed Address:    {}", h.fixed_address);
            }
            show_dhcp_config(out, &h.config);
        }
    }
}

// ---------------------------------------------------------------------------
// extpacks / webcams / screenshotformats / cloud

/// An IExtPack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtPack {
    pub name: String,
    pub description: String,
    pub version: String,
    pub revision: u32,
    pub edition: String,
    pub vrde_module: String,
    pub crypto_module: String,
    pub usable: bool,
    pub why_unusable: String,
}

/// `list extpacks`.
pub fn list_ext_packs(out: &mut String, packs: &[ExtPack]) {
    let _ = writeln!(out, "Extension Packs: {}", packs.len());
    for (i, p) in packs.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let _ = writeln!(out, "Pack no.{i:2}:   {}", p.name);
        let _ = writeln!(out, "Version:        {}", p.version);
        let _ = writeln!(out, "Revision:       {}", p.revision);
        let _ = writeln!(out, "Edition:        {}", p.edition);
        let _ = writeln!(out, "Description:    {}", p.description);
        let _ = writeln!(out, "VRDE Module:    {}", p.vrde_module);
        let _ = writeln!(out, "Crypto Module:  {}", p.crypto_module);
        let _ = writeln!(out, "Usable:         {}", p.usable);
        let _ = writeln!(out, "Why unusable:   {}", p.why_unusable);
    }
}

/// An IHostVideoInputDevice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Webcam {
    pub name: String,
    pub path: String,
    pub alias: String,
}

/// `list webcams`.
pub fn list_webcams(out: &mut String, cams: &[Webcam]) {
    let _ = writeln!(out, "Video Input Devices: {}", cams.len());
    for c in cams {
        let _ = writeln!(out, "{} \"{}\"\n{}", c.alias, c.name, c.path);
    }
}

/// `list screenshotformats`. Formats are BitmapFormat FOURCC values.
pub fn list_screenshot_formats(out: &mut String, formats: &[u32]) {
    let _ = writeln!(out, "Supported {} screen shot formats:", formats.len());
    for &f in formats {
        let name: String = f.to_le_bytes().iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect();
        let _ = writeln!(out, "    BitmapFormat_{name} (0x{f:08X})");
    }
}

/// An ICloudProvider.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudProvider {
    pub name: String,
    pub short_name: String,
    pub id: String,
}

/// `list cloudproviders`.
pub fn list_cloud_providers(out: &mut String, providers: &[CloudProvider]) {
    let _ = writeln!(out, "Supported {} cloud providers:", providers.len());
    for p in providers {
        let _ = writeln!(out, "Name:            {}", p.name);
        let _ = writeln!(out, "Short Name:      {}", p.short_name);
        let _ = writeln!(out, "GUID:            {}\n", p.id);
    }
}

/// An ICloudProfile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudProfile {
    pub name: String,
    pub provider_id: String,
    pub properties: Vec<(String, String)>,
}

/// `list cloudprofiles`: every profile of every provider, in provider order.
pub fn list_cloud_profiles(out: &mut String, profiles: &[CloudProfile], long: bool) {
    for p in profiles {
        let _ = writeln!(out, "Name:          {}", p.name);
        let _ = writeln!(out, "Provider GUID: {}", p.provider_id);
        if long {
            for (i, (k, v)) in p.properties.iter().enumerate() {
                let _ = writeln!(out, "{}{k}={v}", if i == 0 { "Property:      " } else { "               " });
            }
        }
        out.push('\n');
    }
}

// ---------------------------------------------------------------------------
// cpu-profiles / execution-engines

/// CPUArchitecture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CpuArchitecture {
    Any,
    X86,
    #[default]
    Amd64,
    Armv8_32,
    Armv8_64,
}

fn cpu_arch_name(a: CpuArchitecture) -> &'static str {
    match a {
        CpuArchitecture::X86 => "x86",
        CpuArchitecture::Amd64 => "AMD64",
        CpuArchitecture::Armv8_32 => "ARMv8 (32-bit only)",
        CpuArchitecture::Armv8_64 => "ARMv8 (64-bit)",
        CpuArchitecture::Any => "???",
    }
}

/// An ICPUProfile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CpuProfile {
    pub name: String,
    pub full_name: String,
    pub architecture: CpuArchitecture,
}

/// `list cpu-profiles`.
pub fn list_cpu_profiles(out: &mut String, profiles: &[CpuProfile], long: bool, sorted: bool) {
    let n = profiles.len();
    let width = 1 + usize::from(n >= 10) + usize::from(n >= 100);
    let mut v: Vec<&CpuProfile> = profiles.iter().collect();
    if sorted {
        v.sort_by(|a, b| a.name.cmp(&b.name));
    }
    for (i, p) in v.iter().enumerate() {
        let arch = cpu_arch_name(p.architecture);
        if long {
            let _ = writeln!(out, "CPU Profile #{i:02}:");
            let _ = writeln!(out, "  Architecture: {arch}");
            let _ = writeln!(out, "  Name:         {}", p.name);
            let _ = writeln!(out, "  Full Name:    {}", p.full_name);
        } else {
            let _ = writeln!(out, "#{i:0width$}: {} [{arch}]", p.name);
        }
    }
}

/// VMExecutionEngine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionEngine {
    NotSet,
    #[default]
    Default,
    HwVirt,
    NativeApi,
    Interpreter,
    Recompiler,
}

/// The engines the host supports for one guest CPU architecture the build
/// knows about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchExecutionEngines {
    pub architecture: CpuArchitecture,
    pub supported: Vec<ExecutionEngine>,
}

/// `list execution-engines`: x86, AMD64, ARMv8-32, ARMv8-64; leave out the
/// architectures the build has no engines for.
pub fn list_execution_engines(out: &mut String, archs: &[ArchExecutionEngines]) {
    for a in archs {
        let _ = writeln!(out, "CPU Architecture: {}", cpu_arch_name(a.architecture));
        for (i, e) in a.supported.iter().enumerate() {
            let name = match e {
                ExecutionEngine::Default => "Default",
                ExecutionEngine::HwVirt => "HwVirt",
                ExecutionEngine::NativeApi => "NativeApi",
                ExecutionEngine::Interpreter => "Interpreter",
                ExecutionEngine::Recompiler => "Recompiler",
                ExecutionEngine::NotSet => "???",
            };
            let _ = writeln!(out, "  #{i:02}: {name}");
        }
    }
}

// ---------------------------------------------------------------------------
// hostdrives

/// IPRT `%Rhcb`: binary units with one truncated decimal, `B` suffix.
pub fn human_size_cb(v: u64) -> String {
    const UNITS: [(&str, u32); 6] = [("Ei", 60), ("Pi", 50), ("Ti", 40), ("Gi", 30), ("Mi", 20), ("Ki", 10)];
    for (p, shift) in UNITS {
        if v >= 1u64 << shift {
            let frac = (((v & ((1u64 << shift) - 1)) as u128 * 10) >> shift) as u64;
            return format!("{}.{frac}{p}B", v >> shift);
        }
    }
    format!("{v}B")
}

/// A host drive partition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostDrivePartition {
    pub number: u32,
    pub type_mbr: u32,
    pub start_cylinder: u32,
    pub start_head: u32,
    pub start_sector: u32,
    pub end_cylinder: u32,
    pub end_head: u32,
    pub end_sector: u32,
    pub size: u64,
    pub start: u64,
    pub active: bool,
    /// PartitionTypeToString of the type; `None` for an unknown type.
    pub type_name: Option<String>,
    pub type_uuid: String,
    pub uuid: String,
    pub name: String,
}

/// PartitioningType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PartitioningType {
    #[default]
    Mbr,
    Gpt,
}

/// What is known about a drive beyond its path and model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostDriveDetails {
    /// The drive could not be opened (E_ACCESSDENIED).
    AccessDenied,
    Readable {
        /// Printed unless all zero.
        uuid: String,
        size: u64,
        sector_size: u32,
        scheme: PartitioningType,
        partitions: Vec<HostDrivePartition>,
    },
}

/// An IHostDrive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDrive {
    pub path: String,
    pub model: String,
    pub details: HostDriveDetails,
}

const UNKNOWN_GPT_TYPE: &str = "e530bf6d-2754-4e9d-b260-60a5d0b80457";

/// `list hostdrives`.
pub fn list_host_drives(out: &mut String, drives: &[HostDrive], long: bool) {
    for (i, d) in drives.iter().enumerate() {
        let _ = writeln!(out, "{}Drive:       {}", if i > 0 { "\n" } else { "" }, d.path);
        if d.model.is_empty() {
            out.push_str("Model:       unknown/inaccessible\n");
        } else {
            let _ = writeln!(out, "Model:       \"{}\"", d.model);
        }
        let (uuid, size, sector_size, scheme, parts) = match &d.details {
            HostDriveDetails::AccessDenied => {
                let _ = writeln!(
                    out,
                    "Further disk and partitioning information is not available for drive \"{}\". (E_ACCESSDENIED)",
                    d.path
                );
                continue;
            }
            HostDriveDetails::Readable { uuid, size, sector_size, scheme, partitions } => {
                (uuid, *size, *sector_size, *scheme, partitions)
            }
        };
        if uuid.chars().any(|c| c != '0' && c != '-') {
            let _ = writeln!(out, "UUID:        {uuid}");
        }
        if long {
            let _ = writeln!(out, "Size:        {size} bytes ({})", human_size_cb(size));
        } else {
            let _ = writeln!(out, "Size:        {}", human_size_cb(size));
        }
        let _ = writeln!(out, "Sector Size: {sector_size} bytes");
        let _ = writeln!(out, "Scheme:      {}", if scheme == PartitioningType::Mbr { "MBR" } else { "GPT" });
        if parts.is_empty() {
            out.push_str("Partitions:  None (or not able to grok them).\n");
        } else if scheme == PartitioningType::Mbr {
            out.push_str(if long {
                "Partitions:                              First         Last\n##  Type      Byte Size     Byte Offset  Cyl/Head/Sec  Cyl/Head/Sec Active\n"
            } else {
                "Partitions:                   First         Last\n##  Type  Size      Start     Cyl/Head/Sec  Cyl/Head/Sec Active\n"
            });
            for p in parts {
                let ty = p.type_name.as_deref().unwrap_or("");
                let active = if p.active { "yes" } else { "no" };
                if long {
                    let _ = writeln!(
                        out,
                        "{:2}   {:02x}  {:14}  {:14}  {:4}/{:3}/{:2}   {:4}/{:3}/{:2}    {active}   {ty}",
                        p.number,
                        p.type_mbr,
                        p.size,
                        p.start,
                        p.start_cylinder,
                        p.start_head,
                        p.start_sector,
                        p.end_cylinder,
                        p.end_head,
                        p.end_sector
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{:2}   {:02x}   {:>8}  {:>8}  {:4}/{:3}/{:2}   {:4}/{:3}/{:2}   {active}   {ty}",
                        p.number,
                        p.type_mbr,
                        human_size_cb(p.size),
                        human_size_cb(p.start),
                        p.start_cylinder,
                        p.start_head,
                        p.start_sector,
                        p.end_cylinder,
                        p.end_head,
                        p.end_sector
                    );
                }
            }
        } else {
            let w = parts
                .iter()
                .map(|p| p.type_name.as_deref().unwrap_or(UNKNOWN_GPT_TYPE).len())
                .max()
                .unwrap_or(0)
                .min(37);
            if long {
                let _ = writeln!(
                    out,
                    "Partitions:\n## {:<w$} Uuid                                           Byte Size         Byte Offset Active Name",
                    "Type"
                );
            } else {
                let _ = writeln!(
                    out,
                    "Partitions:\n##  {:<w$}  Uuid                                   Size      Start   Active Name",
                    "Type"
                );
            }
            for p in parts {
                let ty: &str = match &p.type_name {
                    None => &p.type_uuid,
                    Some(n) if n.len() >= 37 => &n[n.len() - 36..],
                    Some(n) => n,
                };
                let active = if p.active { "on" } else { "off" };
                if long {
                    let _ = writeln!(
                        out,
                        "{:2} {ty:<w$} {:>36} {:19} {:19}   {active:<3}  {}",
                        p.number, p.uuid, p.size, p.start, p.name
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{:2}  {ty:<w$}  {:>36}  {:>8}  {:>8}  {active:<3}   {}",
                        p.number,
                        p.uuid,
                        human_size_cb(p.size),
                        human_size_cb(p.start),
                        p.name
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// hostpcidevices

/// PCIDeviceState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PciDeviceState {
    #[default]
    NotSupported,
    Unavailable,
    Busy,
    AccessDenied,
    Available,
    Captured,
}

/// An IHostPCIDevice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPciDevice {
    pub state: PciDeviceState,
    pub domain: u16,
    pub bus: u16,
    pub device: u16,
    pub function: u16,
    pub manufacturer: String,
    pub product: String,
    pub vendor_id: u16,
    pub device_id: u16,
    pub revision_id: u16,
    pub device_class: u32,
    pub address: String,
}

/// `list hostpcidevices`: unsupported devices only with `--long`.
pub fn list_host_pci_devices(out: &mut String, devs: &[HostPciDevice], long: bool) {
    for d in devs {
        if d.state == PciDeviceState::NotSupported && !long {
            continue;
        }
        let state = match d.state {
            PciDeviceState::NotSupported => "Not Supported",
            PciDeviceState::Unavailable => "Unavailable",
            PciDeviceState::Busy => "Busy",
            PciDeviceState::AccessDenied => "Access Denied",
            PciDeviceState::Available => "Available",
            PciDeviceState::Captured => "Captured",
        };
        let _ = writeln!(
            out,
            "{:04x}:{:02x}:{:02x}.{:01x}: [{state}] {} {}",
            d.domain, d.bus, d.device, d.function, d.manufacturer, d.product
        );
        if long {
            let _ = writeln!(out, "    VendorId:          {}", hex_special(d.vendor_id.into(), 4));
            let _ = writeln!(out, "    DeviceId:          {}", hex_special(d.device_id.into(), 4));
            let _ = writeln!(out, "    Class:             {}", hex_special(d.device_class.into(), 6));
            let _ = writeln!(out, "    Revision:          {}", hex_special(d.revision_id.into(), 4));
            let _ = writeln!(out, "    Address:           {}", d.address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sizes() {
        assert_eq!(human_size_cb(0), "0B");
        assert_eq!(human_size_cb(1023), "1023B");
        assert_eq!(human_size_cb(1024), "1.0KiB");
        assert_eq!(human_size_cb(1536), "1.5KiB");
        assert_eq!(human_size_cb(500_107_862_016), "465.7GiB");
    }

    #[test]
    fn screenshot_fourcc() {
        let mut s = String::new();
        list_screenshot_formats(&mut s, &[0x2047_4e50, 0x0000_0000]);
        assert_eq!(
            s,
            "Supported 2 screen shot formats:\n    BitmapFormat_PNG  (0x20474E50)\n    BitmapFormat_ (0x00000000)\n"
        );
    }
}
