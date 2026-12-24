// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::enums::*;

/// One NIC slot. The names for every attachment mode are kept even while
/// another mode is active, as VirtualBox does (`DisabledModes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkAdapter {
    pub slot: u32,
    pub enabled: bool,
    pub kind: NetworkAdapterType,
    /// Twelve hex digits without separators, as in settings files.
    pub mac_address: String,
    pub cable_connected: bool,
    pub line_speed_kbps: u32,
    pub promisc_policy: PromiscModePolicy,
    pub trace_enabled: bool,
    pub trace_file: String,
    pub boot_priority: u32,
    pub bandwidth_group: String,
    pub attachment: NetworkAttachmentType,
    pub nat: Nat,
    pub bridged_interface: String,
    pub internal_network: String,
    pub host_only_interface: String,
    pub host_only_network: String,
    pub nat_network: String,
    pub cloud_network: String,
    pub generic_driver: String,
    pub generic_properties: BTreeMap<String, String>,
    /// VMware identity of this device, see [`VmwareDevice`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmware_device: Option<VmwareDevice>,
}

impl Default for NetworkAdapter {
    fn default() -> Self {
        NetworkAdapter {
            slot: 0,
            enabled: false,
            kind: NetworkAdapterType::Am79C973,
            mac_address: String::new(),
            cable_connected: true,
            line_speed_kbps: 0,
            promisc_policy: PromiscModePolicy::Deny,
            trace_enabled: false,
            trace_file: String::new(),
            boot_priority: 0,
            bandwidth_group: String::new(),
            attachment: NetworkAttachmentType::Null,
            nat: Nat::default(),
            bridged_interface: String::new(),
            internal_network: String::new(),
            host_only_interface: String::new(),
            host_only_network: String::new(),
            nat_network: String::new(),
            cloud_network: String::new(),
            generic_driver: String::new(),
            generic_properties: BTreeMap::new(),
            vmware_device: None,
        }
    }
}

impl NetworkAdapter {
    pub fn new(slot: u32) -> Self {
        NetworkAdapter { slot, ..Default::default() }
    }

    /// Name of the network for the active attachment mode, if any.
    pub fn attachment_target(&self) -> &str {
        match self.attachment {
            NetworkAttachmentType::Nat => &self.nat.network,
            NetworkAttachmentType::Bridged => &self.bridged_interface,
            NetworkAttachmentType::Internal => &self.internal_network,
            NetworkAttachmentType::HostOnly => &self.host_only_interface,
            NetworkAttachmentType::HostOnlyNetwork => &self.host_only_network,
            NetworkAttachmentType::NatNetwork => &self.nat_network,
            NetworkAttachmentType::Cloud => &self.cloud_network,
            NetworkAttachmentType::Generic => &self.generic_driver,
            NetworkAttachmentType::Null => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Nat {
    /// Guest network in CIDR form, empty for the default 10.0.N.0/24.
    pub network: String,
    pub bind_ip: String,
    pub mtu: u32,
    pub sock_rcv: u32,
    pub sock_snd: u32,
    pub tcp_rcv: u32,
    pub tcp_snd: u32,
    pub dns_pass_domain: bool,
    pub dns_proxy: bool,
    pub dns_use_host_resolver: bool,
    pub alias_log: bool,
    pub alias_proxy_only: bool,
    pub alias_use_same_ports: bool,
    pub localhost_reachable: bool,
    pub forward_broadcast: bool,
    pub enable_tftp: bool,
    pub tftp_prefix: String,
    pub tftp_boot_file: String,
    pub tftp_next_server: String,
    /// Sorted by name, as VirtualBox keeps them in a map.
    pub port_forwards: Vec<PortForward>,
}

impl Default for Nat {
    fn default() -> Self {
        Nat {
            network: String::new(),
            bind_ip: String::new(),
            mtu: 0,
            sock_rcv: 0,
            sock_snd: 0,
            tcp_rcv: 0,
            tcp_snd: 0,
            dns_pass_domain: true,
            dns_proxy: false,
            dns_use_host_resolver: false,
            alias_log: false,
            alias_proxy_only: false,
            alias_use_same_ports: false,
            localhost_reachable: false,
            forward_broadcast: false,
            enable_tftp: false,
            tftp_prefix: String::new(),
            tftp_boot_file: String::new(),
            tftp_next_server: String::new(),
            port_forwards: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PortForward {
    pub name: String,
    pub protocol: NatProtocol,
    pub host_ip: String,
    pub host_port: u16,
    pub guest_ip: String,
    pub guest_port: u16,
}

impl Default for PortForward {
    fn default() -> Self {
        PortForward {
            name: String::new(),
            protocol: NatProtocol::Tcp,
            host_ip: String::new(),
            host_port: 0,
            guest_ip: String::new(),
            guest_port: 0,
        }
    }
}

crate::enums::vbox_enum! {
    /// `DHCPGroupConditionType`; settings files store the numeric value.
    #[derive(Default)]
    DhcpGroupConditionType {
        #[default]
        Mac = "MAC" | "0",
        MacWildcard = "MACWildcard" | "1",
        VendorClassId = "vendorClassID" | "2",
        VendorClassIdWildcard = "vendorClassIDWildcard" | "3",
        UserClassId = "userClassID" | "4",
        UserClassIdWildcard = "userClassIDWildcard" | "5",
    }
}

impl DhcpGroupConditionType {
    pub fn to_int(self) -> u32 {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as u32
    }

    pub fn from_int(v: i64) -> Option<Self> {
        usize::try_from(v).ok().and_then(|i| Self::ALL.get(i)).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DhcpGroupCondition {
    pub inclusive: bool,
    pub kind: DhcpGroupConditionType,
    pub value: String,
}

impl Default for DhcpGroupCondition {
    fn default() -> Self {
        DhcpGroupCondition { inclusive: true, kind: DhcpGroupConditionType::Mac, value: String::new() }
    }
}

/// A DHCP server group: options for the clients matching its conditions.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DhcpGroupConfig {
    pub name: String,
    pub conditions: Vec<DhcpGroupCondition>,
    pub config: crate::global::DhcpConfig,
}
