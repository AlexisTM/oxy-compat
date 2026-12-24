// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::enums::*;
use crate::hardware::{SharedFolder, UsbDeviceFilter};
use crate::media::MediaRegistry;
use crate::network::PortForward;
use crate::Uuid;

/// Host-wide configuration: the content of `VirtualBox.xml`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GlobalConfig {
    pub system_properties: SystemProperties,
    pub machines: Vec<MachineEntry>,
    pub media: MediaRegistry,
    pub dhcp_servers: Vec<DhcpServer>,
    pub nat_networks: Vec<NatNetwork>,
    /// VirtualBox 7 style host-only networks.
    pub host_only_networks: Vec<HostOnlyNetwork>,
    /// Pre-7 host-only interface addressing (vboxnetN), kept by VirtualBox
    /// in `HostOnly/<name>/...` extra data items.
    pub host_only_interfaces: Vec<HostOnlyInterface>,
    pub shared_folders: Vec<SharedFolder>,
    pub usb_device_filters: Vec<UsbDeviceFilter>,
    pub extra_data: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SystemProperties {
    pub default_machine_folder: String,
    pub default_hard_disk_format: String,
    pub vrde_auth_library: String,
    pub web_service_auth_library: String,
    pub default_vrde_ext_pack: String,
    pub default_crypto_ext_pack: String,
    pub log_history_count: u32,
    pub autostart_database_path: String,
    pub default_frontend: String,
    pub logging_level: String,
    pub proxy_mode: u32,
    pub proxy_url: String,
    pub language_id: String,
    pub exclusive_hw_virt: bool,
}

impl Default for SystemProperties {
    fn default() -> Self {
        SystemProperties {
            default_machine_folder: String::new(),
            default_hard_disk_format: String::new(),
            vrde_auth_library: String::new(),
            web_service_auth_library: String::new(),
            default_vrde_ext_pack: String::new(),
            default_crypto_ext_pack: String::new(),
            log_history_count: 3,
            autostart_database_path: String::new(),
            default_frontend: String::new(),
            logging_level: String::new(),
            proxy_mode: 0,
            proxy_url: String::new(),
            language_id: String::new(),
            exclusive_hw_virt: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineEntry {
    pub uuid: Uuid,
    /// Path of the machine's `.vbox` file.
    pub settings_file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DhcpServer {
    pub network_name: String,
    pub ip_address: String,
    pub network_mask: String,
    pub lower_ip: String,
    pub upper_ip: String,
    pub enabled: bool,
    pub global: DhcpConfig,
    pub hosts: Vec<DhcpHostConfig>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<crate::network::DhcpGroupConfig>,
}

/// Options and lease times; `options` is keyed by DHCP option number.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DhcpConfig {
    pub min_lease_secs: u32,
    pub default_lease_secs: u32,
    pub max_lease_secs: u32,
    pub forced_options: String,
    pub suppressed_options: String,
    pub options: BTreeMap<u32, DhcpOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DhcpOption {
    pub value: String,
    pub encoding: DhcpOptionEncoding,
}

/// Per-host DHCP config, matched by MAC address or by VM name and NIC slot.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DhcpHostConfig {
    pub mac_address: String,
    pub vm_name: String,
    pub slot: u32,
    pub fixed_address: String,
    pub config: DhcpConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NatNetwork {
    pub name: String,
    pub network: String,
    pub enabled: bool,
    pub ipv6: bool,
    pub ipv6_prefix: String,
    pub advertise_default_ipv6_route: bool,
    pub need_dhcp: bool,
    pub loopback6_offset: u32,
    pub port_forwards4: Vec<PortForward>,
    pub port_forwards6: Vec<PortForward>,
    pub loopback_mappings: Vec<LoopbackMapping>,
}

impl Default for NatNetwork {
    fn default() -> Self {
        NatNetwork {
            name: String::new(),
            network: "10.0.2.0/24".into(),
            enabled: true,
            ipv6: false,
            ipv6_prefix: String::new(),
            advertise_default_ipv6_route: false,
            need_dhcp: true,
            loopback6_offset: 0,
            port_forwards4: Vec::new(),
            port_forwards6: Vec::new(),
            loopback_mappings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopbackMapping {
    pub address: String,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostOnlyNetwork {
    pub name: String,
    pub id: Uuid,
    pub network_mask: String,
    pub lower_ip: String,
    pub upper_ip: String,
    pub enabled: bool,
}

impl Default for HostOnlyNetwork {
    fn default() -> Self {
        HostOnlyNetwork {
            name: String::new(),
            id: Uuid::nil(),
            network_mask: "255.255.255.0".into(),
            lower_ip: "192.168.56.1".into(),
            upper_ip: "192.168.56.199".into(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostOnlyInterface {
    pub name: String,
    pub ipv4_address: String,
    pub ipv4_mask: String,
    pub ipv6_address: String,
    pub ipv6_netmask: String,
}
