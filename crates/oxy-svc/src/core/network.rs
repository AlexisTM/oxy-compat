// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Host networking with VirtualBox's rules, persisted in the global config:
//! DHCP servers (global, group and per-host configs), NAT networks,
//! host-only interfaces (`vboxnetN`) and host-only networks, plus the
//! network services, which run in the engine: a started NAT network or
//! host-only network is an engine network, and this process records which
//! services it started.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use vbox_model::network::{DhcpGroupCondition, DhcpGroupConditionType, DhcpGroupConfig};
use vbox_model::{
    GlobalConfig,
    DhcpConfig, DhcpHostConfig, DhcpOption, DhcpOptionEncoding, DhcpServer, HostOnlyInterface, HostOnlyNetwork, LoopbackMapping, NatNetwork,
    NatProtocol, NetworkAttachmentType, PortForward, Uuid,
};

use std::sync::Mutex;

use super::Core;
use oxy_client::Oxy;
use super::error::{api, file_error, invalid_arg, not_found, Error, ResultCode, Result};
use super::events::{Event, NetChange, NetKind};

/// Prefix of the internal network a host-only or bridged interface uses.
pub const HOST_IF_NETWORK_PREFIX: &str = "HostInterfaceNetworking-";
const SUBNET_MASK: u32 = 1;
const ROUTERS: u32 = 3;
const NAT_GATEWAY_OFFSET: u32 = 1;
const NAT_LOOPBACK_OFFSET: u32 = 2;

// ---------------------------------------------------------------------------
// Host interfaces

/// A network interface of the host, as `/sys/class/net` and getifaddrs see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostInterface {
    pub name: String,
    /// "aa:bb:cc:dd:ee:ff".
    pub mac: String,
    pub up: bool,
    pub ethernet: bool,
    pub wireless: bool,
    pub loopback: bool,
    pub ipv4: String,
    pub ipv4_mask: String,
    pub ipv6: String,
    pub ipv6_prefix: u32,
}

/// Privileged host network operations. `SystemHostNet` does them on the
/// real host; tests install a fake.
pub trait HostNet: Send + Sync {
    fn interfaces(&self) -> Vec<HostInterface>;
    /// Create host-only interface `name` with `addr/prefix`; returns its name.
    fn create_host_only(&self, name: &str, addr: Ipv4Addr, prefix: u8) -> std::result::Result<String, NetError>;
    fn remove_host_only(&self, name: &str) -> std::result::Result<(), NetError>;
    fn set_address(&self, name: &str, addr: IpAddr, prefix: u8) -> std::result::Result<(), NetError>;
}

/// Failure of a privileged host network change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    Permission(String),
    NoSuchInterface(String),
    Other(String),
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Permission(m) | NetError::Other(m) => f.write_str(m),
            NetError::NoSuchInterface(n) => write!(f, "no such interface: {n}"),
        }
    }
}

/// The real host: sysfs for listing, the engine's host networks for changes.
pub struct SystemHostNet {
    pub oxy: Oxy,
}

fn engine_net_err(e: oxy_client::Error) -> NetError {
    if e.is(oxy_client::Code::PermissionDenied) { NetError::Permission(e.message) } else { NetError::Other(e.message) }
}

fn prefix_net(addr: Ipv4Addr, prefix: u8) -> String {
    let m = if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix)) };
    format!("{}/{prefix}", Ipv4Addr::from(u32::from(addr) & m))
}

impl HostNet for SystemHostNet {
    fn interfaces(&self) -> Vec<HostInterface> {
        host_interfaces()
    }

    fn create_host_only(&self, name: &str, addr: Ipv4Addr, prefix: u8) -> std::result::Result<String, NetError> {
        self.oxy.run(&["net", "create", &host_net_name(name), "--kind", "host", "--subnet", &prefix_net(addr, prefix)]).map_err(engine_net_err)?;
        Ok(name.to_string())
    }

    fn remove_host_only(&self, name: &str) -> std::result::Result<(), NetError> {
        match self.oxy.run(&["net", "rm", &host_net_name(name)]) {
            Ok(_) => Ok(()),
            Err(e) if e.is(oxy_client::Code::NotFound) => Err(NetError::NoSuchInterface(name.to_string())),
            Err(e) => Err(engine_net_err(e)),
        }
    }

    fn set_address(&self, name: &str, addr: IpAddr, prefix: u8) -> std::result::Result<(), NetError> {
        let IpAddr::V4(a) = addr else { return Err(NetError::Other(format!("{name}: the engine's host networks have IPv4 only"))) };
        match self.remove_host_only(name) {
            Ok(()) | Err(NetError::NoSuchInterface(_)) => {}
            Err(e) => return Err(e),
        }
        self.create_host_only(name, a, prefix).map(|_| ())
    }
}

/// The engine network of a host-only interface, as `VBoxManage` names it.
fn host_net_name(name: &str) -> String {
    vbox_cli::translate::net_name("hostonly", name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostInterfaceKind {
    Bridged,
    HostOnly,
}

/// `IHostNetworkInterface`: a host interface, or a registered host-only
/// interface whose kernel device does not exist (yet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostNetworkInterface {
    pub name: String,
    /// VirtualBox's id on Linux: the name bytes as a UUID.
    pub id: Uuid,
    pub kind: HostInterfaceKind,
    /// The kernel device exists.
    pub present: bool,
    pub mac: String,
    pub up: bool,
    pub ethernet: bool,
    pub wireless: bool,
    pub ipv4: String,
    pub ipv4_mask: String,
    pub ipv6: String,
    pub ipv6_prefix: u32,
}

impl HostNetworkInterface {
    pub fn network_name(&self) -> String {
        format!("{HOST_IF_NETWORK_PREFIX}{}", self.name)
    }
}

/// `NetIfList` on Linux: the UUID is the interface name, zero padded.
pub fn interface_id(name: &str) -> Uuid {
    let mut b = [0u8; 16];
    let n = name.len().min(16);
    b[..n].copy_from_slice(&name.as_bytes()[..n]);
    Uuid::from_bytes_le(b)
}

fn is_host_only_name(name: &str) -> bool {
    name.strip_prefix("vboxnet").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// How `ipconfig` changes an interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpConfig {
    /// Empty `ip` removes the static address.
    V4 { ip: String, mask: String },
    V6 { ip: String, prefix: u32 },
    Dhcp,
}

// ---------------------------------------------------------------------------
// DHCP scopes and leases

/// `DHCPConfigScope` with its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DhcpScope {
    Global,
    Group(String),
    /// A machine (name or UUID) and NIC slot.
    MachineNic { machine: String, slot: u32 },
    Mac(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DhcpLease {
    pub address: String,
    /// "offered", "acked", "released" or "expired".
    pub state: String,
    /// Seconds since the epoch.
    pub issued: i64,
    pub expire: i64,
}

/// Addresses VirtualBox derives from a NAT network's CIDR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NatNetworkAddresses {
    pub gateway: String,
    pub netmask: String,
    pub dhcp_server: String,
    pub dhcp_lower: String,
    pub dhcp_upper: String,
}

// ---------------------------------------------------------------------------
// Running services

struct RunningDhcp {
    trunk_name: String,
    trunk_type: String,
    /// Started for a VM, not through the API.
    auto: bool,
}

struct RunningNat {
    explicit: bool,
}

/// Process-local service state; survives registry reloads.
#[derive(Default)]
pub(crate) struct NetRuntime {
    pub dir: Option<PathBuf>,
    dhcp: HashMap<String, RunningDhcp>,
    nat: HashMap<String, RunningNat>,
    /// NAT networks and DHCP servers each running VM holds.
    vm_nats: HashMap<Uuid, Vec<String>>,
    vm_dhcps: HashMap<Uuid, Vec<String>>,
}

// ---------------------------------------------------------------------------
// Validation helpers

fn ipv4(s: &str) -> Option<u32> {
    s.trim().parse::<Ipv4Addr>().ok().map(u32::from)
}

fn fmt4(v: u32) -> String {
    Ipv4Addr::from(v).to_string()
}

fn mask_prefix(m: u32) -> Option<u32> {
    (m.leading_ones() + m.trailing_zeros() == 32).then(|| m.leading_ones())
}

fn is_permission(e: &NetError) -> bool {
    matches!(e, NetError::Permission(_))
}

fn errno_of(e: &NetError) -> i32 {
    match e {
        NetError::Permission(_) => libc::EPERM,
        NetError::NoSuchInterface(_) => libc::ENODEV,
        NetError::Other(_) => 0,
    }
}

/// `DHCPConfig::i_setForcedOptions` / `i_setSuppressedOptions` validation.
pub fn format_option_list(opts: &[u32], allow_duplicates: bool) -> Result<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for &o in opts {
        if o == 0 || o >= 255 {
            return Err(invalid_arg(format!("Invalid option value: {o}")));
        }
        if !seen.insert(o) {
            if allow_duplicates {
                continue;
            }
            return Err(invalid_arg(format!("Duplicate option value: {o}")));
        }
        out.push(o.to_string());
    }
    Ok(out.join(" "))
}

/// `DhcpOption::parse` as `DHCPConfig::i_setOption` uses it.
fn check_option(code: u32, encoding: DhcpOptionEncoding, value: &str) -> Result<()> {
    let Ok(c) = u8::try_from(code) else {
        return Err(invalid_arg(format!("Unsupported option {code} (encoding {}, value {value})", encoding as u32)));
    };
    if c == 0 || c == 255 {
        return Err(invalid_arg(format!("Unsupported option {code} (encoding {}, value {value})", encoding as u32)));
    }
    let r = match encoding {
        DhcpOptionEncoding::Normal => dhcp_text_ok(c, value),
        DhcpOptionEncoding::Hex => dhcp_hex_ok(value),
    };
    r.map_err(|e| invalid_arg(format!("Malformed option {code} value '{value}' (encoding {}): {e}", encoding as u32)))
}

fn mac_canon(s: &str) -> Option<String> {
    let t = s.trim();
    let hex: String = t.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let seps = t.chars().filter(|c| !c.is_ascii_hexdigit()).all(|c| c == ':' || c == '-');
    (hex.len() == 12 && seps).then(|| hex.to_ascii_uppercase())
}

/// Option value checks from RFC 2132 by the option's value type.
fn dhcp_text_ok(code: u8, value: &str) -> std::result::Result<(), String> {
    let ips = |min: usize| -> std::result::Result<(), String> {
        let v: Vec<&str> = value.split([' ', ',']).filter(|x| !x.is_empty()).collect();
        if v.len() < min || v.iter().any(|x| x.parse::<Ipv4Addr>().is_err()) {
            return Err("not a list of IPv4 addresses".into());
        }
        Ok(())
    };
    let num = |max: u64| -> std::result::Result<(), String> {
        value.trim().parse::<u64>().ok().filter(|n| *n <= max).map(drop).ok_or_else(|| "not a number in range".to_string())
    };
    match code {
        1 | 16 | 28 | 32 | 50 | 54 => ips(1).and_then(|_| if value.split([' ', ',']).filter(|x| !x.is_empty()).count() == 1 { Ok(()) } else { Err("one address expected".into()) }),
        3..=11 | 41 | 42 | 44 | 45 | 48 | 49 | 65 | 68..=76 => ips(1),
        21 | 33 => ips(2),
        2 | 24 | 35 | 38 | 51 | 58 | 59 => num(u64::from(u32::MAX)),
        13 | 22 | 26 | 57 => num(u64::from(u16::MAX)),
        19 | 20 | 23 | 27 | 29 | 30 | 31 | 34 | 36 | 37 | 39 | 46 | 52 | 53 => num(u64::from(u8::MAX)),
        _ if value.is_empty() => Err("empty value".into()),
        _ if value.len() > 255 => Err("value too long".into()),
        _ => Ok(()),
    }
}

fn dhcp_hex_ok(value: &str) -> std::result::Result<(), String> {
    let h: String = value.chars().filter(|c| !matches!(c, ':' | ' ')).collect();
    if h.len().is_multiple_of(2) && h.chars().all(|c| c.is_ascii_hexdigit()) && h.len() <= 510 { Ok(()) } else { Err("malformed hex bytes".into()) }
}

fn mac_colon(model: &str) -> String {
    let b = model.as_bytes();
    (0..b.len() / 2).map(|i| &model[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":").to_ascii_lowercase()
}

/// `DHCPGroupCondition::i_validateTypeAndValue`.
fn check_condition(kind: DhcpGroupConditionType, value: &str) -> Result<()> {
    use DhcpGroupConditionType as T;
    match kind {
        T::Mac => mac_canon(value).map(drop).ok_or_else(|| invalid_arg(format!("Not a valid MAC address: {value}"))),
        T::MacWildcard => {
            let parts: Vec<&str> = value.split(':').collect();
            let ok = !value.is_empty()
                && parts.len() <= 6
                && parts.iter().all(|p| *p == "*" || (p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit() || b == b'?' || b == b'*')));
            if ok { Ok(()) } else { Err(invalid_arg(format!("Malformed MAC wildcard address: {value}"))) }
        }
        _ => {
            if value.is_empty() {
                Err(invalid_arg("Value cannot be empty"))
            } else if value.len() > 255 {
                Err(invalid_arg(format!("Value is too long: {} bytes", value.len())))
            } else {
                Ok(())
            }
        }
    }
}

/// `DHCPServer::setConfiguration` validation.
fn check_dhcp_configuration(ip: &str, mask: &str, lower: &str, upper: &str) -> Result<()> {
    let ipv = ipv4(ip).ok_or_else(|| invalid_arg(format!("Invalid server address: {ip}")))?;
    let m = ipv4(mask).ok_or_else(|| invalid_arg(format!("Invalid netmask: {mask}")))?;
    let lo = ipv4(lower).ok_or_else(|| invalid_arg(format!("Invalid range lower address: {lower}")))?;
    let hi = ipv4(upper).ok_or_else(|| invalid_arg(format!("Invalid range upper address: {upper}")))?;
    mask_prefix(m).ok_or_else(|| invalid_arg(format!("Invalid netmask: {mask}")))?;
    let bad_host = |a: u32| (a & 0xe000_0000) == 0xe000_0000 || (a & !m) == 0 || ((a & !m) | m) == u32::MAX;
    if bad_host(ipv) {
        return Err(invalid_arg(format!("Invalid server address: {ip} (mask {mask})")));
    }
    if bad_host(lo) || (lo & m) != (ipv & m) {
        return Err(invalid_arg(format!("Invalid range lower address: {lower} (mask {mask})")));
    }
    if bad_host(hi) || (hi & m) != (ipv & m) {
        return Err(invalid_arg(format!("Invalid range upper address: {upper} (mask {mask})")));
    }
    if lo > hi {
        return Err(invalid_arg(format!("Lower bound must be less or eqaul than the upper: {lower} vs {upper}")));
    }
    Ok(())
}

/// `NATNetwork::setNetwork`: normalized "a.b.c.d/n".
fn normalize_cidr(c: &str) -> Result<(u32, u32, String)> {
    let bad = || api(ResultCode::Fail, format!("{c} is not a valid IPv4 CIDR notation"));
    let (a, p) = c.trim().split_once('/').ok_or_else(bad)?;
    let net = ipv4(a).ok_or_else(bad)?;
    let prefix: u32 = p.parse().map_err(|_| bad())?;
    if prefix > 32 {
        return Err(bad());
    }
    if prefix > 30 {
        return Err(api(ResultCode::Fail, format!("{c} network is too small")));
    }
    if prefix == 0 {
        return Err(api(ResultCode::Fail, format!("{c} specifies zero prefix")));
    }
    let mask = u32::MAX << (32 - prefix);
    if net & !mask != 0 {
        return Err(api(ResultCode::Fail, format!("{c}: the specified address is longer than the specified prefix")));
    }
    Ok((net, mask, format!("{}/{prefix}", fmt4(net))))
}

/// `NATNetwork::i_recalculateIPv6Prefix`.
fn nat_ipv6_prefix(net: u32) -> String {
    let o = Ipv4Addr::from(net).octets();
    format!("fd17:625c:f037:{:x}::/64", u16::from_be_bytes([o[1], o[2]]))
}

/// `NATNetwork::i_findFirstAvailableOffset` for the gateway, DHCP server and range start.
fn nat_addresses(n: &NatNetwork) -> Result<NatNetworkAddresses> {
    let (net, mask, _) = normalize_cidr(&n.network)?;
    let mut used: BTreeSet<u32> = n.loopback_mappings.iter().map(|l| l.offset).collect();
    let next = |used: &mut BTreeSet<u32>, from: u32| {
        let mut off = from;
        while used.contains(&off) && off < !mask {
            off += 1;
        }
        used.insert(off);
        off
    };
    let gw = next(&mut used, NAT_GATEWAY_OFFSET);
    let (dhcp, lower) = if n.need_dhcp {
        let d = next(&mut used, 1);
        (d, next(&mut used, 1))
    } else {
        (0, 0)
    };
    let bcast = net | !mask;
    Ok(NatNetworkAddresses {
        gateway: fmt4(net + gw),
        netmask: fmt4(mask),
        dhcp_server: if n.need_dhcp { fmt4(net + dhcp) } else { String::new() },
        dhcp_lower: if n.need_dhcp { fmt4(net + lower) } else { String::new() },
        dhcp_upper: if n.need_dhcp { fmt4(bcast - 1) } else { String::new() },
    })
}

fn busy() -> Error {
    api(ResultCode::Fail, "Unable to change settings while NATNetwork instance is running")
}

fn check_host_only_network(h: &HostOnlyNetwork) -> Result<()> {
    let m = ipv4(&h.network_mask).ok_or_else(|| invalid_arg(format!("Invalid network mask '{}'", h.network_mask)))?;
    mask_prefix(m).ok_or_else(|| invalid_arg(format!("Invalid network mask '{}'", h.network_mask)))?;
    let lo = ipv4(&h.lower_ip).ok_or_else(|| invalid_arg(format!("Invalid lower IP address '{}'", h.lower_ip)))?;
    let hi = ipv4(&h.upper_ip).ok_or_else(|| invalid_arg(format!("Invalid upper IP address '{}'", h.upper_ip)))?;
    if lo & m != hi & m {
        return Err(invalid_arg(format!("Lower IP '{}' and upper IP '{}' are not in the same network", h.lower_ip, h.upper_ip)));
    }
    if lo > hi {
        return Err(invalid_arg(format!("Lower IP '{}' is above upper IP '{}'", h.lower_ip, h.upper_ip)));
    }
    Ok(())
}

/// `IHostOnlyNetwork::hostIP`: the first address of the network.
pub fn host_only_network_host_ip(h: &HostOnlyNetwork) -> String {
    match (ipv4(&h.lower_ip), ipv4(&h.network_mask)) {
        (Some(lo), Some(m)) => fmt4((lo & m) + 1),
        _ => String::new(),
    }
}

fn scope_name(scope: &DhcpScope) -> String {
    match scope {
        DhcpScope::Global => "global".into(),
        DhcpScope::Group(g) => format!("group '{g}'"),
        DhcpScope::MachineNic { machine, slot } => format!("{machine}/{slot}"),
        DhcpScope::Mac(m) => format!("MAC address {m}"),
    }
}

/// Network a NIC's DHCP server is looked up by (Console::i_configNetwork).
fn nic_dhcp_network(n: &vbox_model::NetworkAdapter) -> Option<String> {
    use NetworkAttachmentType as A;
    match n.attachment {
        A::Bridged if !n.bridged_interface.is_empty() => Some(format!("{HOST_IF_NETWORK_PREFIX}{}", n.bridged_interface)),
        A::HostOnly if !n.host_only_interface.is_empty() => Some(format!("{HOST_IF_NETWORK_PREFIX}{}", n.host_only_interface)),
        A::Internal => Some(if n.internal_network.is_empty() { "intnet".into() } else { n.internal_network.clone() }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Registry operations on State

/// What the network code works on: the global settings, the registered
/// machines (for NIC lookups) and the services this process started.
pub(crate) struct State {
    pub global: GlobalConfig,
    pub machines: HashMap<Uuid, MRec>,
    pub order: Vec<Uuid>,
    pub rt: StRt,
    pub events: Vec<Event>,
    pub dirty_global: bool,
    pub home_root: PathBuf,
    pub oxy: Oxy,
}

pub(crate) struct MRec {
    pub m: vbox_model::Machine,
    pub accessible: bool,
}

#[derive(Default)]
pub(crate) struct StRt {
    pub net: NetRuntime,
}

impl State {
    fn machine(&self, id: &Uuid) -> Result<&MRec> {
        self.machines.get(id).ok_or_else(|| not_found(format!("Could not find a registered machine with UUID {{{id}}}")))
    }

    fn find_machine(&self, name: &str) -> Result<Uuid> {
        self.order.iter().copied().find(|u| self.machines.get(u).is_some_and(|r| r.m.name == name)).ok_or_else(|| not_found(format!("Could not find a registered machine named '{name}'")))
    }

    fn dhcp_index(&self, network: &str) -> Result<usize> {
        self.global
            .dhcp_servers
            .iter()
            .position(|s| s.network_name == network)
            .ok_or_else(|| invalid_arg(format!("Could not find a DHCP server for the network '{network}'")))
    }

    fn nat_index(&self, name: &str) -> Result<usize> {
        self.global
            .nat_networks
            .iter()
            .position(|n| n.name == name)
            .ok_or_else(|| invalid_arg(format!("Could not find a NAT network named '{name}'")))
    }

    fn net_changed(&mut self, kind: NetKind, name: &str, change: NetChange) {
        self.dirty_global = true;
        self.events.push(Event::NetworkChanged { kind, name: name.to_string(), change });
    }

    /// Machine UUID for a DHCP per-VM config, by name or UUID (any
    /// well-formed UUID is accepted, as VirtualBox does).
    fn dhcp_machine_key(&self, machine: &str, slot: u32) -> Result<String> {
        if slot > 32 {
            return Err(invalid_arg(format!("NIC slot number ({slot}) is out of range (0..32)")));
        }
        if let Some(u) = super::util::parse_uuid(machine) {
            return Ok(u.hyphenated().to_string());
        }
        Ok(self.find_machine(machine)?.hyphenated().to_string())
    }

    fn dhcp_config_mut<'a>(srv: &'a mut DhcpServer, scope: &DhcpScope, key: &str, may_add: bool) -> Result<&'a mut DhcpConfig> {
        match scope {
            DhcpScope::Global => Ok(&mut srv.global),
            DhcpScope::Group(name) => {
                if name.is_empty() {
                    return Err(invalid_arg("A group must have a name!"));
                }
                if name.len() > 255 {
                    return Err(invalid_arg(format!("Name too long! {} bytes", name.len())));
                }
                let i = match srv.groups.iter().position(|g| g.name == *name) {
                    Some(i) => i,
                    None if may_add => {
                        srv.groups.push(DhcpGroupConfig { name: name.clone(), ..DhcpGroupConfig::default() });
                        srv.groups.len() - 1
                    }
                    None => return Err(not_found(format!("Found no configuration for group {name}"))),
                };
                Ok(&mut srv.groups[i].config)
            }
            DhcpScope::MachineNic { slot, .. } => {
                let i = match srv.hosts.iter().position(|h| h.mac_address.is_empty() && h.vm_name.eq_ignore_ascii_case(key) && h.slot == *slot) {
                    Some(i) => i,
                    None if may_add => {
                        srv.hosts.push(DhcpHostConfig { vm_name: key.to_string(), slot: *slot, ..DhcpHostConfig::default() });
                        srv.hosts.len() - 1
                    }
                    None => return Err(not_found(format!("Found no configuration for {key}/{slot}"))),
                };
                Ok(&mut srv.hosts[i].config)
            }
            DhcpScope::Mac(_) => {
                let i = match srv.hosts.iter().position(|h| h.vm_name.is_empty() && h.mac_address.eq_ignore_ascii_case(key)) {
                    Some(i) => i,
                    None if may_add => {
                        srv.hosts.push(DhcpHostConfig { mac_address: key.to_string(), ..DhcpHostConfig::default() });
                        srv.hosts.len() - 1
                    }
                    None => return Err(not_found(format!("Found no configuration for MAC address {}", mac_colon(key)))),
                };
                Ok(&mut srv.hosts[i].config)
            }
        }
    }

    fn scope_key(&self, scope: &DhcpScope) -> Result<String> {
        match scope {
            DhcpScope::Global => Ok(String::new()),
            DhcpScope::Group(g) => Ok(g.clone()),
            DhcpScope::MachineNic { machine, slot } => self.dhcp_machine_key(machine, *slot),
            DhcpScope::Mac(m) => mac_canon(m).ok_or_else(|| invalid_arg(format!("Invalid MAC address: {m}"))),
        }
    }

    fn lease_file(&self, network: &str) -> PathBuf {
        let safe: String = network.chars().map(|c| if c == '/' || c == '\\' || c == ':' { '_' } else { c }).collect();
        self.home_root.join(format!("{safe}-Dhcpd.leases"))
    }

    /// `DHCPServer::start`. Disabled servers are silently not started.
    fn start_dhcp(&mut self, network: &str, trunk_name: &str, trunk_type: &str, auto: bool) -> Result<bool> {
        let i = self.dhcp_index(network)?;
        let srv = self.global.dhcp_servers[i].clone();
        if !srv.enabled {
            return Ok(false);
        }
        if self.rt.net.dhcp.contains_key(network) {
            return Err(api(ResultCode::ObjectInUse, "Cannot start DHCP server because it is already running (in this process)"));
        }
        check_dhcp_configuration(&srv.ip_address, &srv.network_mask, &srv.lower_ip, &srv.upper_ip)
            .map_err(|e| api(ResultCode::Fail, format!("Failed to start DHCP server for '{network}': {e}")))?;
        self.rt.net.dhcp.insert(network.to_string(), RunningDhcp { trunk_name: trunk_name.to_string(), trunk_type: trunk_type.to_string(), auto });
        self.events.push(Event::NetworkServiceStateChanged { kind: NetKind::DhcpServer, name: network.to_string(), running: true });
        Ok(true)
    }

    fn stop_dhcp(&mut self, network: &str) -> bool {
        let stopped = self.rt.net.dhcp.remove(network).is_some();
        if stopped {
            self.events.push(Event::NetworkServiceStateChanged { kind: NetKind::DhcpServer, name: network.to_string(), running: false });
        }
        stopped
    }

    /// Restart a running server so a changed configuration takes effect.
    fn refresh_dhcp(&mut self, network: &str) -> Result<()> {
        if let Some(r) = self.rt.net.dhcp.remove(network) {
            let (tn, tt, auto) = (r.trunk_name.clone(), r.trunk_type.clone(), r.auto);
            drop(r);
            if !self.start_dhcp(network, &tn, &tt, auto)? {
                self.events.push(Event::NetworkServiceStateChanged { kind: NetKind::DhcpServer, name: network.to_string(), running: false });
            }
        }
        Ok(())
    }

    /// `NATNetwork::start`: DHCP server first (created when missing), then the engine.
    fn start_nat(&mut self, name: &str, explicit: bool) -> Result<bool> {
        let i = self.nat_index(name)?;
        let n = self.global.nat_networks[i].clone();
        if !n.enabled {
            return Ok(false);
        }
        if let Some(r) = self.rt.net.nat.get_mut(name) {
            r.explicit |= explicit;
            return Ok(true);
        }
        let mut dhcp_started = false;
        if n.need_dhcp {
            let a = nat_addresses(&n)?;
            if self.dhcp_index(name).is_err() {
                let srv = DhcpServer {
                    network_name: name.to_string(),
                    ip_address: a.dhcp_server.clone(),
                    network_mask: a.netmask.clone(),
                    lower_ip: a.dhcp_lower.clone(),
                    upper_ip: a.dhcp_upper.clone(),
                    enabled: true,
                    ..DhcpServer::default()
                };
                self.global.dhcp_servers.push(srv);
                self.net_changed(NetKind::DhcpServer, name, NetChange::Created);
            }
            let di = self.dhcp_index(name)?;
            let s = &mut self.global.dhcp_servers[di];
            s.enabled = true;
            s.global.options.insert(ROUTERS, DhcpOption { value: a.gateway.clone(), encoding: DhcpOptionEncoding::Normal });
            self.dirty_global = true;
            if !self.rt.net.dhcp.contains_key(name) {
                self.start_dhcp(name, "", "whatever", true)?;
                dhcp_started = true;
            }
        }
        let engine = engine_net_name(name);
        let r = match self.oxy.run(&["net", "create", &engine, "--kind", "private", "--subnet", &n.network]) {
            Err(e) if !e.is(oxy_client::Code::Exists) => Err(e),
            _ => Ok(()),
        };
        let r = r.and_then(|_| {
            for f in &n.port_forwards4 {
                engine_forward(&self.oxy, &engine, f, true)?;
            }
            Ok(())
        });
        match r {
            Ok(()) => {
                self.rt.net.nat.insert(name.to_string(), RunningNat { explicit });
                self.events.push(Event::NetworkServiceStateChanged { kind: NetKind::NatNetwork, name: name.to_string(), running: true });
                Ok(true)
            }
            Err(e) => {
                if dhcp_started {
                    self.stop_dhcp(name);
                }
                Err(api(ResultCode::Fail, format!("Failed to start NAT network '{name}': {e}")))
            }
        }
    }

    /// `NATNetwork::stop`: the engine and its DHCP server.
    fn stop_nat(&mut self, name: &str) -> bool {
        if self.rt.net.nat.remove(name).is_none() {
            return false;
        }
        self.stop_dhcp(name);
        self.events.push(Event::NetworkServiceStateChanged { kind: NetKind::NatNetwork, name: name.to_string(), running: false });
        true
    }

    fn nat_running(&self, name: &str) -> bool {
        self.rt.net.nat.contains_key(name)
    }

    fn nat_users(&self, name: &str) -> usize {
        self.rt.net.vm_nats.values().filter(|v| v.iter().any(|n| n == name)).count()
    }

    fn dhcp_users(&self, name: &str) -> usize {
        self.rt.net.vm_dhcps.values().filter(|v| v.iter().any(|n| n == name)).count()
    }

    /// A VM started: bring up the NAT networks and DHCP servers its NICs use
    /// (`i_natNetworkRefInc`, Console::i_configNetwork). Failures do not stop
    /// the VM; they are reported as events.
    pub(crate) fn acquire_vm_networks(&mut self, id: Uuid) {
        let Ok(rec) = self.machine(&id) else { return };
        let mut nats = Vec::new();
        let mut dhcps = Vec::new();
        for a in rec.m.hardware.network_adapters.iter().filter(|a| a.enabled) {
            if a.attachment == NetworkAttachmentType::NatNetwork && !a.nat_network.is_empty() {
                nats.push(a.nat_network.clone());
            } else if let Some(n) = nic_dhcp_network(a) {
                dhcps.push(n);
            }
        }
        nats.sort();
        nats.dedup();
        dhcps.sort();
        dhcps.dedup();
        for n in &nats {
            if self.nat_users(n) == 0
                && !self.nat_running(n)
                && let Err(e) = self.start_nat(n, false)
            {
                self.events.push(Event::NetworkServiceError { kind: NetKind::NatNetwork, name: n.clone(), message: e.to_string() });
            }
        }
        let mut held = Vec::new();
        for n in dhcps {
            if self.rt.net.dhcp.contains_key(&n) {
                held.push(n);
                continue;
            }
            if self.dhcp_index(&n).is_err() {
                continue;
            }
            let trunk = n.strip_prefix(HOST_IF_NETWORK_PREFIX).unwrap_or("").to_string();
            match self.start_dhcp(&n, &trunk, if trunk.is_empty() { "whatever" } else { "netflt" }, true) {
                Ok(true) => held.push(n),
                Ok(false) => {}
                Err(e) => self.events.push(Event::NetworkServiceError { kind: NetKind::DhcpServer, name: n, message: e.to_string() }),
            }
        }
        self.rt.net.vm_nats.insert(id, nats);
        self.rt.net.vm_dhcps.insert(id, held);
    }

    /// A VM stopped: services only it kept alive stop (`i_natNetworkRefDec`).
    pub(crate) fn release_vm_networks(&mut self, id: Uuid) {
        let nats = self.rt.net.vm_nats.remove(&id).unwrap_or_default();
        let dhcps = self.rt.net.vm_dhcps.remove(&id).unwrap_or_default();
        for n in nats {
            if self.nat_users(&n) == 0 && self.rt.net.nat.get(&n).is_some_and(|r| !r.explicit) {
                self.stop_nat(&n);
            }
        }
        for n in dhcps {
            if self.dhcp_users(&n) == 0 && self.rt.net.dhcp.get(&n).is_some_and(|r| r.auto) && !self.nat_running(&n) {
                self.stop_dhcp(&n);
            }
        }
    }

    fn host_only_entry(&mut self, name: &str) -> &mut HostOnlyInterface {
        if let Some(i) = self.global.host_only_interfaces.iter().position(|h| h.name == name) {
            return &mut self.global.host_only_interfaces[i];
        }
        self.global.host_only_interfaces.push(HostOnlyInterface { name: name.to_string(), ..HostOnlyInterface::default() });
        self.global.host_only_interfaces.last_mut().expect("pushed")
    }

    fn host_only_net_index(&self, name_or_id: &str) -> Result<usize> {
        let id = super::util::parse_uuid(name_or_id);
        self.global
            .host_only_networks
            .iter()
            .position(|h| h.name == name_or_id || Some(h.id) == id)
            .ok_or_else(|| not_found(format!("Could not find a host-only network named '{name_or_id}'")))
    }
}

/// Engine network of a NAT network, as `VBoxManage` names it.
/// One IPv4 rule as the engine network's own forward: a rule on every host
/// address binds publicly, any other on the loopback.
fn engine_forward(oxy: &oxy_client::Oxy, net: &str, r: &PortForward, add: bool) -> std::result::Result<(), oxy_client::Error> {
    let port = r.host_port.to_string();
    let to = format!("{}:{}", r.guest_ip, r.guest_port);
    let mut a = if add { vec!["net", "forward", net, port.as_str(), to.as_str()] } else { vec!["net", "forward", "rm", net, port.as_str()] };
    if r.protocol == NatProtocol::Udp {
        a.push("--udp");
    }
    if add && (r.host_ip.is_empty() || r.host_ip == "0.0.0.0") {
        a.push("--public");
    }
    match oxy.run(&a) {
        Err(e) if !(e.is(oxy_client::Code::Exists) || (!add && e.is(oxy_client::Code::NotFound))) => Err(e),
        _ => Ok(()),
    }
}

pub fn engine_net_name(name: &str) -> String {
    vbox_cli::translate::net_name("natnet", name)
}

pub fn format_port_forward(r: &PortForward) -> String {
    let proto = if r.protocol == NatProtocol::Udp { "udp" } else { "tcp" };
    format!("{}:{proto}:[{}]:{}:[{}]:{}", r.name, r.host_ip, r.host_port, r.guest_ip, r.guest_port)
}

// ---------------------------------------------------------------------------
// Public API

impl Core {
    /// Directory of the internal network sockets services join; `None` is
    /// oxy-net's default, which VM processes use too.
    pub fn set_network_dir(&self, dir: Option<PathBuf>) {
        self.local(|st| st.rt.net.dir = dir);
    }

    // DHCP servers

    pub fn dhcp_servers(&self) -> Result<Vec<DhcpServer>> {
        self.read(|st| Ok(st.global.dhcp_servers.clone()))
    }

    /// `IVirtualBox::findDHCPServerByNetworkName` (E_INVALIDARG when missing).
    pub fn find_dhcp_server(&self, network: &str) -> Result<DhcpServer> {
        self.read(|st| st.dhcp_index(network).map(|i| st.global.dhcp_servers[i].clone()))
    }

    /// `IVirtualBox::createDHCPServer`: disabled, unconfigured.
    pub fn create_dhcp_server(&self, network: &str) -> Result<()> {
        if network.is_empty() {
            return Err(invalid_arg("The network name cannot be empty"));
        }
        self.write(|st| {
            if st.dhcp_index(network).is_ok() {
                return Err(invalid_arg(format!("A DHCP server for the network '{network}' already exists")));
            }
            st.global.dhcp_servers.push(DhcpServer {
                network_name: network.to_string(),
                ip_address: "0.0.0.0".into(),
                network_mask: "0.0.0.0".into(),
                lower_ip: "0.0.0.0".into(),
                upper_ip: "0.0.0.0".into(),
                enabled: false,
                ..DhcpServer::default()
            });
            st.net_changed(NetKind::DhcpServer, network, NetChange::Created);
            Ok(())
        })
    }

    /// `IVirtualBox::removeDHCPServer`; a running server is stopped.
    pub fn remove_dhcp_server(&self, network: &str) -> Result<()> {
        self.write(|st| {
            let i = st.dhcp_index(network)?;
            st.stop_dhcp(network);
            st.global.dhcp_servers.remove(i);
            st.net_changed(NetKind::DhcpServer, network, NetChange::Removed);
            Ok(())
        })
    }

    /// Change a DHCP server with a closure; the result is validated and a
    /// running server picks it up.
    pub fn modify_dhcp_server(&self, network: &str, f: impl FnOnce(&mut DhcpServer) -> Result<()>) -> Result<()> {
        self.write(|st| {
            let i = st.dhcp_index(network)?;
            let mut s = st.global.dhcp_servers[i].clone();
            f(&mut s)?;
            if s.network_name != network {
                return Err(invalid_arg("The network name of a DHCP server cannot change"));
            }
            if s.ip_address != "0.0.0.0" || s.lower_ip != "0.0.0.0" {
                check_dhcp_configuration(&s.ip_address, &s.network_mask, &s.lower_ip, &s.upper_ip)?;
            }
            for c in std::iter::once(&s.global).chain(s.groups.iter().map(|g| &g.config)).chain(s.hosts.iter().map(|h| &h.config)) {
                for (k, o) in &c.options {
                    if *k != SUBNET_MASK {
                        check_option(*k, o.encoding, &o.value)?;
                    }
                }
            }
            for g in &s.groups {
                for c in &g.conditions {
                    check_condition(c.kind, &c.value)?;
                }
            }
            if st.global.dhcp_servers[i] == s {
                return Ok(());
            }
            st.global.dhcp_servers[i] = s;
            st.net_changed(NetKind::DhcpServer, network, NetChange::Changed);
            st.refresh_dhcp(network)
        })
    }

    /// `IDHCPServer::setConfiguration`.
    pub fn set_dhcp_configuration(&self, network: &str, ip: &str, mask: &str, lower: &str, upper: &str) -> Result<()> {
        check_dhcp_configuration(ip, mask, lower, upper)?;
        self.modify_dhcp_server(network, |s| {
            s.ip_address = ip.trim().to_string();
            s.network_mask = mask.trim().to_string();
            s.lower_ip = lower.trim().to_string();
            s.upper_ip = upper.trim().to_string();
            Ok(())
        })
    }

    pub fn set_dhcp_enabled(&self, network: &str, enabled: bool) -> Result<()> {
        self.modify_dhcp_server(network, |s| {
            s.enabled = enabled;
            Ok(())
        })
    }

    /// `IDHCPServer::getConfig` with `mayAdd`: the config of a scope,
    /// created empty when asked to.
    pub fn dhcp_config(&self, network: &str, scope: &DhcpScope, may_add: bool) -> Result<DhcpConfig> {
        if may_add {
            let exists = self.read(|st| {
                let key = st.scope_key(scope)?;
                let mut s = st.global.dhcp_servers[st.dhcp_index(network)?].clone();
                Ok(State::dhcp_config_mut(&mut s, scope, &key, false).is_ok())
            })?;
            if !exists {
                self.modify_dhcp_config(network, scope, true, |_| Ok(()))?;
            }
        }
        self.read(|st| {
            let key = st.scope_key(scope)?;
            let mut s = st.global.dhcp_servers[st.dhcp_index(network)?].clone();
            let mut c = State::dhcp_config_mut(&mut s, scope, &key, false)?.clone();
            if *scope == DhcpScope::Global {
                c.options.insert(SUBNET_MASK, DhcpOption { value: s.network_mask.clone(), encoding: DhcpOptionEncoding::Normal });
            }
            Ok(c)
        })
    }

    /// Change the config of a scope (created first with `may_add`). The
    /// global scope's option 1 is the server's network mask.
    pub fn modify_dhcp_config(&self, network: &str, scope: &DhcpScope, may_add: bool, f: impl FnOnce(&mut DhcpConfig) -> Result<()>) -> Result<()> {
        let key = self.read(|st| st.scope_key(scope))?;
        let global = *scope == DhcpScope::Global;
        self.modify_dhcp_server(network, |s| {
            let mask = s.network_mask.clone();
            let c = State::dhcp_config_mut(s, scope, &key, may_add)?;
            if global {
                c.options.insert(SUBNET_MASK, DhcpOption { value: mask.clone(), encoding: DhcpOptionEncoding::Normal });
            }
            f(c)?;
            let new_mask = if global { c.options.remove(&SUBNET_MASK) } else { None };
            if global {
                match new_mask {
                    None => return Err(api(ResultCode::Fail, "DHCPOption_SubnetMask cannot be removed as it reflects IDHCPServer::networkMask")),
                    Some(o) if o.encoding != DhcpOptionEncoding::Normal => {
                        return Err(api(ResultCode::Fail, "DHCPOption_SubnetMask must use DHCPOptionEncoding_Normal as it is reflected by IDHCPServer::networkMask"));
                    }
                    Some(o) if o.value != mask => {
                        let m = ipv4(&o.value).and_then(mask_prefix);
                        if m.is_none() {
                            return Err(invalid_arg(format!("Invalid IPv4 netmask '{}'", o.value)));
                        }
                        s.network_mask = o.value;
                    }
                    Some(_) => {}
                }
            }
            Ok(())
        })
    }

    /// `IDHCPConfig::setOption`.
    pub fn set_dhcp_option(&self, network: &str, scope: &DhcpScope, option: u32, encoding: DhcpOptionEncoding, value: &str) -> Result<()> {
        if !(option == SUBNET_MASK && *scope == DhcpScope::Global) {
            check_option(option, encoding, value)?;
        }
        self.modify_dhcp_config(network, scope, false, |c| {
            c.options.insert(option, DhcpOption { value: value.to_string(), encoding });
            Ok(())
        })
    }

    /// `IDHCPConfig::removeOption`.
    pub fn remove_dhcp_option(&self, network: &str, scope: &DhcpScope, option: u32) -> Result<()> {
        self.modify_dhcp_config(network, scope, false, |c| {
            c.options.remove(&option).map(drop).ok_or_else(|| not_found(format!("DHCP option {option} was not found")))
        })
    }

    /// `IDHCPConfig::remove`: drop a group or per-host config.
    pub fn remove_dhcp_config(&self, network: &str, scope: &DhcpScope) -> Result<()> {
        let key = self.read(|st| st.scope_key(scope))?;
        self.modify_dhcp_server(network, |s| match scope {
            DhcpScope::Global => Err(api(ResultCode::AccessDenied, "Cannot delete the global config")),
            DhcpScope::Group(g) => {
                let n = s.groups.len();
                s.groups.retain(|x| x.name != *g);
                if s.groups.len() == n { Err(not_found(format!("Found no configuration for group {g}"))) } else { Ok(()) }
            }
            DhcpScope::MachineNic { slot, .. } => {
                let n = s.hosts.len();
                s.hosts.retain(|h| !(h.mac_address.is_empty() && h.vm_name.eq_ignore_ascii_case(&key) && h.slot == *slot));
                if s.hosts.len() == n { Err(not_found(format!("Found no configuration for {}", scope_name(scope)))) } else { Ok(()) }
            }
            DhcpScope::Mac(_) => {
                let n = s.hosts.len();
                s.hosts.retain(|h| !(h.vm_name.is_empty() && h.mac_address.eq_ignore_ascii_case(&key)));
                if s.hosts.len() == n { Err(not_found(format!("Found no configuration for {}", scope_name(scope)))) } else { Ok(()) }
            }
        })
    }

    /// The group configs of a server.
    pub fn dhcp_groups(&self, network: &str) -> Result<Vec<DhcpGroupConfig>> {
        Ok(self.find_dhcp_server(network)?.groups)
    }

    /// `IDHCPGroupConfig` changes: rename, conditions.
    pub fn modify_dhcp_group(&self, network: &str, group: &str, f: impl FnOnce(&mut DhcpGroupConfig) -> Result<()>) -> Result<()> {
        self.modify_dhcp_server(network, |s| {
            let i = s.groups.iter().position(|g| g.name == group).ok_or_else(|| not_found(format!("Found no configuration for group {group}")))?;
            f(&mut s.groups[i])?;
            let name = s.groups[i].name.clone();
            if name.is_empty() {
                return Err(invalid_arg("A group must have a name!"));
            }
            if s.groups.iter().filter(|g| g.name == name).count() > 1 {
                return Err(invalid_arg(format!("A group named '{name}' already exists")));
            }
            Ok(())
        })
    }

    /// `IDHCPGroupConfig::addCondition`.
    pub fn add_dhcp_group_condition(&self, network: &str, group: &str, inclusive: bool, kind: DhcpGroupConditionType, value: &str) -> Result<()> {
        check_condition(kind, value)?;
        self.modify_dhcp_group(network, group, |g| {
            g.conditions.push(DhcpGroupCondition { inclusive, kind, value: value.to_string() });
            Ok(())
        })
    }

    /// `IDHCPIndividualConfig::fixedAddress` (empty clears it).
    pub fn set_dhcp_fixed_address(&self, network: &str, scope: &DhcpScope, address: &str) -> Result<()> {
        if !address.is_empty() && address.parse::<Ipv4Addr>().is_err() {
            return Err(invalid_arg(format!("Invalid IPv4 address '{address}'")));
        }
        let key = self.read(|st| st.scope_key(scope))?;
        self.modify_dhcp_server(network, |s| {
            State::dhcp_config_mut(s, scope, &key, false)?;
            let h = s
                .hosts
                .iter_mut()
                .find(|h| match scope {
                    DhcpScope::MachineNic { slot, .. } => h.mac_address.is_empty() && h.vm_name.eq_ignore_ascii_case(&key) && h.slot == *slot,
                    DhcpScope::Mac(_) => h.vm_name.is_empty() && h.mac_address.eq_ignore_ascii_case(&key),
                    _ => false,
                })
                .ok_or_else(|| invalid_arg("Only individual configs have a fixed address"))?;
            h.fixed_address = address.to_string();
            Ok(())
        })
    }

    /// The model key of a per-host scope: a MAC "AABBCCDDEEFF" or a machine UUID.
    pub fn dhcp_scope_key(&self, scope: &DhcpScope) -> Result<String> {
        self.read(|st| st.scope_key(scope))
    }

    /// `IDHCPServer::start`.
    pub fn start_dhcp_server(&self, network: &str, trunk_name: &str, trunk_type: &str) -> Result<()> {
        self.write(|st| st.start_dhcp(network, trunk_name, trunk_type, false).map(drop))
    }

    /// `IDHCPServer::stop`.
    pub fn stop_dhcp_server(&self, network: &str) -> Result<()> {
        self.write(|st| {
            st.dhcp_index(network)?;
            st.stop_dhcp(network);
            Ok(())
        })
    }

    /// `IDHCPServer::restart`: a disabled server goes down and stays down.
    pub fn restart_dhcp_server(&self, network: &str) -> Result<()> {
        self.write(|st| {
            st.dhcp_index(network)?;
            let Some(r) = st.rt.net.dhcp.remove(network) else {
                return Err(api(ResultCode::Fail, "not running"));
            };
            let (tn, tt, auto) = (r.trunk_name.clone(), r.trunk_type.clone(), r.auto);
            drop(r);
            if !st.start_dhcp(network, &tn, &tt, auto)? {
                st.events.push(Event::NetworkServiceStateChanged { kind: NetKind::DhcpServer, name: network.to_string(), running: false });
            }
            Ok(())
        })
    }

    pub fn dhcp_server_running(&self, network: &str) -> bool {
        self.local(|st| st.rt.net.dhcp.contains_key(network))
    }

    /// Lease database file of a server.
    pub fn dhcp_lease_file(&self, network: &str) -> Result<PathBuf> {
        self.read(|st| {
            st.dhcp_index(network)?;
            Ok(st.lease_file(network))
        })
    }

    /// `IDHCPServer::findLeaseByMAC`.
    pub fn find_dhcp_lease(&self, network: &str, mac: &str) -> Result<DhcpLease> {
        let want = mac_canon(mac).ok_or_else(|| invalid_arg(format!("Invalid MAC address '{mac}'")))?;
        let path = self.dhcp_lease_file(network)?;
        let text = std::fs::read_to_string(&path).map_err(|e| file_error(format!("Reading '{}' failed: {e}", path.display())))?;
        let doc = vbox_settings::xml::parse(&text).map_err(|e| file_error(format!("Reading '{}' failed: {e}", path.display())))?;
        for l in doc.root.children_named("Lease") {
            if l.attr("mac").and_then(mac_canon).as_deref() != Some(want.as_str()) {
                continue;
            }
            let address = l.child("Address").and_then(|a| a.attr("value")).unwrap_or("").to_string();
            let t = l.child("Time");
            let issued: i64 = t.and_then(|t| t.attr("issued")).and_then(|v| v.parse().ok()).unwrap_or(0);
            let secs: i64 = t.and_then(|t| t.attr("expiration")).and_then(|v| v.parse().ok()).unwrap_or(0);
            return Ok(DhcpLease { address, state: l.attr("state").unwrap_or("expired").to_string(), issued, expire: issued + secs });
        }
        Err(not_found(format!("Could not find a lease for {}", mac_colon(&want))))
    }

    // NAT networks

    pub fn nat_networks(&self) -> Result<Vec<NatNetwork>> {
        self.read(|st| Ok(st.global.nat_networks.clone()))
    }

    /// `IVirtualBox::findNATNetworkByName` (E_INVALIDARG when missing).
    pub fn find_nat_network(&self, name: &str) -> Result<NatNetwork> {
        self.read(|st| st.nat_index(name).map(|i| st.global.nat_networks[i].clone()))
    }

    /// `IVirtualBox::createNATNetwork`: 10.0.2.0/24, DHCP on, host loopback at offset 2.
    pub fn create_nat_network(&self, name: &str) -> Result<()> {
        if name.is_empty() {
            return Err(invalid_arg("Network name cannot be empty"));
        }
        self.write(|st| {
            if st.nat_index(name).is_ok() {
                return Err(invalid_arg(format!("A NAT network named '{name}' already exists")));
            }
            let mut n = NatNetwork { name: name.to_string(), ..NatNetwork::default() };
            let (net, _, _) = normalize_cidr(&n.network)?;
            n.ipv6_prefix = nat_ipv6_prefix(net);
            n.loopback_mappings.push(LoopbackMapping { address: "127.0.0.1".into(), offset: NAT_LOOPBACK_OFFSET });
            st.global.nat_networks.push(n);
            st.net_changed(NetKind::NatNetwork, name, NetChange::Created);
            Ok(())
        })
    }

    /// `IVirtualBox::removeNATNetwork`; a running network is stopped.
    pub fn remove_nat_network(&self, name: &str) -> Result<()> {
        self.write(|st| {
            let i = st.nat_index(name)?;
            st.stop_nat(name);
            st.global.nat_networks.remove(i);
            st.net_changed(NetKind::NatNetwork, name, NetChange::Removed);
            Ok(())
        })
    }

    fn edit_nat(&self, name: &str, needs_stopped: bool, f: impl FnOnce(&mut NatNetwork) -> Result<()>) -> Result<()> {
        self.write(|st| {
            let i = st.nat_index(name)?;
            if needs_stopped && st.nat_running(name) {
                return Err(busy());
            }
            let mut n = st.global.nat_networks[i].clone();
            f(&mut n)?;
            if st.global.nat_networks[i] == n {
                return Ok(());
            }
            let new_name = n.name.clone();
            st.global.nat_networks[i] = n;
            st.net_changed(NetKind::NatNetwork, &new_name, NetChange::Changed);
            Ok(())
        })
    }

    /// `INATNetwork::networkName`.
    pub fn rename_nat_network(&self, name: &str, new_name: &str) -> Result<()> {
        if new_name.is_empty() {
            return Err(invalid_arg("Network name cannot be empty"));
        }
        if name != new_name && self.find_nat_network(new_name).is_ok() {
            return Err(invalid_arg(format!("A NAT network named '{new_name}' already exists")));
        }
        self.edit_nat(name, true, |n| {
            n.name = new_name.to_string();
            Ok(())
        })
    }

    pub fn set_nat_network_enabled(&self, name: &str, enabled: bool) -> Result<()> {
        self.edit_nat(name, false, |n| {
            n.enabled = enabled;
            Ok(())
        })
    }

    /// `INATNetwork::network`; port forward guest addresses move along.
    pub fn set_nat_network_cidr(&self, name: &str, cidr: &str) -> Result<()> {
        let (new_net, new_mask, norm) = normalize_cidr(cidr)?;
        self.edit_nat(name, true, |n| {
            if let Ok((old_net, old_mask, _)) = normalize_cidr(&n.network) {
                for r in &mut n.port_forwards4 {
                    let Some(a) = ipv4(&r.guest_ip) else { continue };
                    if a & old_mask != old_net {
                        continue;
                    }
                    let host = a & !old_mask;
                    if host & new_mask == 0 {
                        r.guest_ip = fmt4(new_net | host);
                    }
                }
            }
            n.network = norm;
            Ok(())
        })
    }

    pub fn set_nat_network_ipv6(&self, name: &str, on: bool) -> Result<()> {
        self.edit_nat(name, true, |n| {
            if on && n.ipv6_prefix.is_empty() {
                n.ipv6_prefix = normalize_cidr(&n.network).map(|(net, _, _)| nat_ipv6_prefix(net))?;
            }
            n.ipv6 = on;
            Ok(())
        })
    }

    /// `INATNetwork::IPv6Prefix`: a unicast /64 with a zero interface id.
    pub fn set_nat_network_ipv6_prefix(&self, name: &str, prefix: &str) -> Result<()> {
        let p = prefix.trim();
        if !p.is_empty() {
            let (a, len) = p.split_once('/').unwrap_or((p, "64"));
            let addr: Ipv6Addr = a.parse().map_err(|_| invalid_arg(format!("{p} is not a valid IPv6 prefix")))?;
            let len: u32 = len.parse().map_err(|_| invalid_arg(format!("{p} is not a valid IPv6 prefix")))?;
            if len != 64 {
                return Err(invalid_arg(format!("Invalid IPv6 prefix length {len}, must be 64")));
            }
            if addr.is_multicast() || addr.is_unspecified() || addr.is_loopback() {
                return Err(invalid_arg(format!("IPv6 prefix {addr} is not unicast")));
            }
            if u128::from(addr) & u128::from(u64::MAX) != 0 {
                return Err(invalid_arg(format!("Non-zero bits in the interface ID part of the IPv6 prefix {addr}/64")));
            }
        }
        self.edit_nat(name, true, |n| {
            if p.is_empty() && n.ipv6 {
                return Err(api(ResultCode::Fail, "Setting an empty IPv6 prefix when IPv6 is enabled"));
            }
            n.ipv6_prefix = if p.is_empty() { String::new() } else if p.contains('/') { p.to_string() } else { format!("{p}/64") };
            Ok(())
        })
    }

    pub fn set_nat_network_advertise_default_ipv6_route(&self, name: &str, on: bool) -> Result<()> {
        self.edit_nat(name, true, |n| {
            n.advertise_default_ipv6_route = on;
            Ok(())
        })
    }

    pub fn set_nat_network_need_dhcp(&self, name: &str, on: bool) -> Result<()> {
        self.edit_nat(name, false, |n| {
            n.need_dhcp = on;
            Ok(())
        })
    }

    pub fn set_nat_network_loopback6(&self, name: &str, offset: i32) -> Result<()> {
        let off = u32::try_from(offset).map_err(|_| invalid_arg(format!("Invalid IPv6 loopback offset {offset}")))?;
        self.edit_nat(name, true, |n| {
            n.loopback6_offset = off;
            Ok(())
        })
    }

    /// `INATNetwork::addLocalMapping`: host loopback address at a network
    /// offset; offset 0 removes the mapping.
    pub fn set_nat_network_loopback_mapping(&self, name: &str, host_address: &str, offset: i32) -> Result<()> {
        let a = host_address.parse::<Ipv4Addr>().map_err(|_| invalid_arg(format!("Invalid IPv4 address '{host_address}'")))?;
        if a.octets()[0] != 127 {
            return Err(invalid_arg(format!("'{host_address}' is not a loopback address")));
        }
        self.edit_nat(name, false, |n| {
            let (net, mask, _) = normalize_cidr(&n.network)?;
            let off = offset as u32;
            if offset < 0 || (net.wrapping_add(off) & mask) != net {
                return Err(invalid_arg(format!("Offset {offset} is outside the network {}", n.network)));
            }
            let pos = n.loopback_mappings.iter().position(|l| l.address == host_address);
            if offset == 0 {
                return match pos {
                    Some(i) => {
                        n.loopback_mappings.remove(i);
                        Ok(())
                    }
                    None => Err(invalid_arg(format!("No loopback mapping for '{host_address}'"))),
                };
            }
            if n.loopback_mappings.iter().any(|l| l.offset == off && l.address != host_address) {
                return Err(invalid_arg(format!("Offset {offset} is already mapped")));
            }
            match pos {
                Some(i) => n.loopback_mappings[i].offset = off,
                None => n.loopback_mappings.push(LoopbackMapping { address: host_address.to_string(), offset: off }),
            }
            Ok(())
        })
    }

    /// `INATNetwork::addPortForwardRule`. An empty name becomes
    /// `proto_[host]%port_[guest]%port`. Applied live when running.
    pub fn add_nat_network_port_forward(&self, name: &str, ipv6: bool, rule: &PortForward) -> Result<()> {
        let mut r = rule.clone();
        if r.name.is_empty() {
            let proto = if r.protocol == NatProtocol::Udp { "udp" } else { "tcp" };
            r.name = format!("{proto}_[{}]%{}_[{}]%{}", r.host_ip, r.host_port, r.guest_ip, r.guest_port);
        }
        self.write(|st| {
            let i = st.nat_index(name)?;
            let n = &st.global.nat_networks[i];
            let rules = if ipv6 { &n.port_forwards6 } else { &n.port_forwards4 };
            for x in rules {
                if x.name == r.name {
                    return Err(invalid_arg("A NAT rule of this name already exists"));
                }
                if x.host_ip == r.host_ip && x.host_port == r.host_port && x.protocol == r.protocol {
                    return Err(invalid_arg("A NAT rule for this host port and this host IP already exists"));
                }
            }
            for ip in [&r.host_ip, &r.guest_ip] {
                if !ip.is_empty() && ip.parse::<IpAddr>().is_err() {
                    return Err(invalid_arg(format!("Invalid IP address '{ip}' in the rule '{}'", r.name)));
                }
            }
            if !ipv6 && st.rt.net.nat.contains_key(name) {
                engine_forward(&st.oxy, &engine_net_name(name), &r, true).map_err(|e| api(ResultCode::Fail, e.message))?;
            }
            let n = &mut st.global.nat_networks[i];
            let rules = if ipv6 { &mut n.port_forwards6 } else { &mut n.port_forwards4 };
            rules.push(r.clone());
            rules.sort_by(|a, b| a.name.cmp(&b.name));
            st.dirty_global = true;
            st.events.push(Event::NatNetworkPortForward { network: name.to_string(), ipv6, rule: r.clone(), added: true });
            Ok(())
        })
    }

    /// `INATNetwork::removePortForwardRule`.
    pub fn remove_nat_network_port_forward(&self, name: &str, ipv6: bool, rule_name: &str) -> Result<()> {
        self.write(|st| {
            let i = st.nat_index(name)?;
            let n = &mut st.global.nat_networks[i];
            let rules = if ipv6 { &mut n.port_forwards6 } else { &mut n.port_forwards4 };
            let pos = rules.iter().position(|r| r.name == rule_name).ok_or_else(|| invalid_arg(format!("No NAT rule named '{rule_name}'")))?;
            let r = rules.remove(pos);
            if !ipv6 && st.rt.net.nat.contains_key(name) {
                engine_forward(&st.oxy, &engine_net_name(name), &r, false).map_err(|e| api(ResultCode::Fail, e.message))?;
            }
            st.dirty_global = true;
            st.events.push(Event::NatNetworkPortForward { network: name.to_string(), ipv6, rule: r, added: false });
            Ok(())
        })
    }

    /// Gateway, mask and DHCP addresses VirtualBox derives for a NAT network.
    pub fn nat_network_addresses(&self, name: &str) -> Result<NatNetworkAddresses> {
        nat_addresses(&self.find_nat_network(name)?)
    }

    /// `INATNetwork::start`. Disabled networks are silently not started.
    pub fn start_nat_network(&self, name: &str) -> Result<()> {
        self.write(|st| st.start_nat(name, true).map(drop))
    }

    /// `INATNetwork::stop`.
    pub fn stop_nat_network(&self, name: &str) -> Result<()> {
        self.write(|st| {
            st.nat_index(name)?;
            st.stop_nat(name);
            Ok(())
        })
    }

    pub fn nat_network_running(&self, name: &str) -> bool {
        self.local(|st| st.nat_running(name))
    }

    // Host-only networks (VirtualBox 7)

    pub fn host_only_networks(&self) -> Result<Vec<HostOnlyNetwork>> {
        self.read(|st| Ok(st.global.host_only_networks.clone()))
    }

    /// By name or UUID.
    pub fn find_host_only_network(&self, name_or_id: &str) -> Result<HostOnlyNetwork> {
        self.read(|st| st.host_only_net_index(name_or_id).map(|i| st.global.host_only_networks[i].clone()))
    }

    /// `IVirtualBox::createHostOnlyNetwork` with VirtualBox's defaults.
    pub fn create_host_only_network(&self, name: &str) -> Result<Uuid> {
        self.add_host_only_network(HostOnlyNetwork { name: name.to_string(), id: Uuid::new_v4(), ..HostOnlyNetwork::default() })
    }

    /// `hostonlynet add` with all settings at once.
    pub fn add_host_only_network(&self, mut net: HostOnlyNetwork) -> Result<Uuid> {
        if net.name.is_empty() {
            return Err(invalid_arg("The host-only network name cannot be empty"));
        }
        if net.id.is_nil() {
            net.id = Uuid::new_v4();
        }
        check_host_only_network(&net)?;
        self.write(|st| {
            if st.global.host_only_networks.iter().any(|h| h.name == net.name) {
                return Err(invalid_arg(format!("A host-only network named '{}' already exists", net.name)));
            }
            if st.global.host_only_networks.iter().any(|h| h.id == net.id) {
                return Err(invalid_arg(format!("A host-only network with UUID {{{}}} already exists", net.id)));
            }
            let id = net.id;
            let name = net.name.clone();
            st.global.host_only_networks.push(net);
            st.net_changed(NetKind::HostOnlyNetwork, &name, NetChange::Created);
            Ok(id)
        })
    }

    pub fn modify_host_only_network(&self, name_or_id: &str, f: impl FnOnce(&mut HostOnlyNetwork) -> Result<()>) -> Result<()> {
        self.write(|st| {
            let i = st.host_only_net_index(name_or_id)?;
            let mut h = st.global.host_only_networks[i].clone();
            f(&mut h)?;
            if h.name.is_empty() {
                return Err(invalid_arg("The host-only network name cannot be empty"));
            }
            check_host_only_network(&h)?;
            if st.global.host_only_networks.iter().enumerate().any(|(j, x)| j != i && (x.name == h.name || x.id == h.id)) {
                return Err(invalid_arg(format!("A host-only network named '{}' or with UUID {{{}}} already exists", h.name, h.id)));
            }
            if st.global.host_only_networks[i] == h {
                return Ok(());
            }
            let name = h.name.clone();
            st.global.host_only_networks[i] = h;
            st.net_changed(NetKind::HostOnlyNetwork, &name, NetChange::Changed);
            Ok(())
        })
    }

    pub fn remove_host_only_network(&self, name_or_id: &str) -> Result<()> {
        self.write(|st| {
            let i = st.host_only_net_index(name_or_id)?;
            let h = st.global.host_only_networks.remove(i);
            st.net_changed(NetKind::HostOnlyNetwork, &h.name, NetChange::Removed);
            Ok(())
        })
    }

    // Host interfaces

    /// Every host interface (loopback excluded) plus registered host-only
    /// interfaces without a kernel device, like `IHost::networkInterfaces`.
    pub fn host_network_interfaces(&self) -> Result<Vec<HostNetworkInterface>> {
        let host = self.host_net().interfaces();
        let reg = self.read(|st| Ok(st.global.host_only_interfaces.clone()))?;
        let mut out = Vec::new();
        for i in host.into_iter().filter(|i| !i.loopback) {
            let r = reg.iter().find(|h| h.name == i.name);
            let kind = if r.is_some() || is_host_only_name(&i.name) { HostInterfaceKind::HostOnly } else { HostInterfaceKind::Bridged };
            out.push(HostNetworkInterface {
                id: interface_id(&i.name),
                kind,
                present: true,
                mac: i.mac,
                up: i.up,
                ethernet: i.ethernet,
                wireless: i.wireless,
                ipv4: if i.ipv4.is_empty() { r.map(|r| r.ipv4_address.clone()).unwrap_or_default() } else { i.ipv4 },
                ipv4_mask: if i.ipv4_mask.is_empty() { r.map(|r| r.ipv4_mask.clone()).unwrap_or_default() } else { i.ipv4_mask },
                ipv6: i.ipv6,
                ipv6_prefix: i.ipv6_prefix,
                name: i.name,
            });
        }
        for r in reg {
            if out.iter().any(|o| o.name == r.name) {
                continue;
            }
            out.push(HostNetworkInterface {
                id: interface_id(&r.name),
                kind: HostInterfaceKind::HostOnly,
                present: false,
                mac: String::new(),
                up: false,
                ethernet: true,
                wireless: false,
                ipv4: r.ipv4_address,
                ipv4_mask: r.ipv4_mask,
                ipv6: r.ipv6_address,
                ipv6_prefix: r.ipv6_netmask.parse().unwrap_or(0),
                name: r.name,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// `list bridgedifs`: the host interfaces VMs can bridge to.
    pub fn bridged_interfaces(&self) -> Result<Vec<HostNetworkInterface>> {
        Ok(self.host_network_interfaces()?.into_iter().filter(|i| i.kind == HostInterfaceKind::Bridged).collect())
    }

    /// `list hostonlyifs`.
    pub fn host_only_interfaces(&self) -> Result<Vec<HostNetworkInterface>> {
        Ok(self.host_network_interfaces()?.into_iter().filter(|i| i.kind == HostInterfaceKind::HostOnly).collect())
    }

    pub fn find_host_network_interface(&self, name_or_id: &str) -> Result<HostNetworkInterface> {
        let id = super::util::parse_uuid(name_or_id);
        self.host_network_interfaces()?
            .into_iter()
            .find(|i| i.name == name_or_id || Some(i.id) == id)
            .ok_or_else(|| not_found(format!("The host network interface '{name_or_id}' could not be found")))
    }

    /// `IHost::createHostOnlyNetworkInterface`: the first free `vboxnetN`
    /// at 192.168.(56+N).1/24. Creating the device needs CAP_NET_ADMIN;
    /// without it this fails like VBoxNetAdpCtl and nothing is registered.
    pub fn create_host_only_interface(&self) -> Result<String> {
        let host: BTreeSet<String> = self.host_net().interfaces().into_iter().map(|i| i.name).collect();
        let name = self.read(|st| {
            let reg: BTreeSet<&str> = st.global.host_only_interfaces.iter().map(|h| h.name.as_str()).collect();
            Ok((0u32..)
                .map(|n| format!("vboxnet{n}"))
                .find(|n| !host.contains(n) && !reg.contains(n.as_str()))
                .expect("unbounded"))
        })?;
        let n: u32 = name["vboxnet".len()..].parse().unwrap_or(0);
        let addr = Ipv4Addr::new(192, 168, 56u32.saturating_add(n).min(255) as u8, 1);
        let created = self.host_net().create_host_only(&name, addr, 24).map_err(|e| {
            api(ResultCode::Fail, format!("Failed to create the host-only interface '{name}' (errno {}): {e}. Check permissions!", errno_of(&e)))
        })?;
        self.write(|st| {
            let e = st.host_only_entry(&created);
            e.ipv4_address = addr.to_string();
            e.ipv4_mask = "255.255.255.0".into();
            st.net_changed(NetKind::HostOnlyInterface, &created, NetChange::Created);
            Ok(())
        })?;
        Ok(created)
    }

    /// `IHost::removeHostOnlyNetworkInterface` by name or id. The kernel
    /// device goes first (privileged); its saved addressing goes with it.
    pub fn remove_host_only_interface(&self, name_or_id: &str) -> Result<()> {
        let id = super::util::parse_uuid(name_or_id);
        let i = self
            .host_only_interfaces()?
            .into_iter()
            .find(|i| i.name == name_or_id || Some(i.id) == id)
            .ok_or_else(|| {
                not_found(match id {
                    Some(u) => format!("Host network interface with UUID {{{u}}} does not exist"),
                    None => format!("Host network interface named '{name_or_id}' does not exist"),
                })
            })?;
        if i.present {
            self.host_net()
                .remove_host_only(&i.name)
                .map_err(|e| api(ResultCode::Fail, format!("Failed to remove the host-only interface '{}' ({e})", i.name)))?;
        }
        self.write(|st| {
            st.global.host_only_interfaces.retain(|h| h.name != i.name);
            st.net_changed(NetKind::HostOnlyInterface, &i.name, NetChange::Removed);
            Ok(())
        })
    }

    /// `IHostNetworkInterface::enableStaticIPConfig[V6]` / `hostonlyif
    /// ipconfig`. The kernel device (when it exists) is changed first;
    /// without CAP_NET_ADMIN that fails with E_ACCESSDENIED and nothing is
    /// saved. A registered interface without a device only saves the
    /// addressing, which applies when the device is created.
    pub fn configure_host_only_interface(&self, name: &str, cfg: &IpConfig) -> Result<()> {
        let i = self.find_host_network_interface(name)?;
        if i.kind != HostInterfaceKind::HostOnly {
            return Err(invalid_arg(format!("'{name}' is not a host-only interface")));
        }
        let host = self.host_net();
        let apply = |addr: IpAddr, prefix: u8| -> Result<()> {
            if !i.present {
                return Ok(());
            }
            host.set_address(&i.name, addr, prefix).map_err(|e| {
                if is_permission(&e) {
                    api(ResultCode::AccessDenied, format!("Changing the address of '{}' was denied: {e}", i.name))
                } else {
                    api(ResultCode::Fail, format!("Changing the address of '{}' failed: {e}", i.name))
                }
            })
        };
        match cfg {
            IpConfig::V4 { ip, mask } => {
                if ip.is_empty() {
                    return self.write(|st| {
                        let e = st.host_only_entry(&i.name);
                        e.ipv4_address.clear();
                        e.ipv4_mask.clear();
                        st.net_changed(NetKind::HostOnlyInterface, &i.name, NetChange::Changed);
                        Ok(())
                    });
                }
                let a: Ipv4Addr = ip.parse().map_err(|_| api(ResultCode::Fail, format!("Invalid IPv4 address '{ip}'")))?;
                let mask = if mask.is_empty() { "255.255.255.0".to_string() } else { mask.clone() };
                let prefix = ipv4(&mask).and_then(mask_prefix).ok_or_else(|| api(ResultCode::Fail, format!("Invalid IPv4 netmask '{mask}'")))?;
                if i.ipv4 == a.to_string() && i.ipv4_mask == mask {
                    return Ok(());
                }
                apply(IpAddr::V4(a), prefix as u8)?;
                self.write(|st| {
                    let e = st.host_only_entry(&i.name);
                    e.ipv4_address = a.to_string();
                    e.ipv4_mask = mask.clone();
                    st.net_changed(NetKind::HostOnlyInterface, &i.name, NetChange::Changed);
                    Ok(())
                })
            }
            IpConfig::V6 { ip, prefix } => {
                if *prefix > 128 {
                    return Err(invalid_arg("Invalid IPv6 prefix length"));
                }
                let a: Ipv6Addr = ip.parse().map_err(|_| invalid_arg("Invalid IPv6 address"))?;
                let p = if *prefix == 0 { 64 } else { *prefix };
                if i.ipv6.parse::<Ipv6Addr>().ok() == Some(a) && i.ipv6_prefix == p {
                    return Ok(());
                }
                apply(IpAddr::V6(a), p as u8)?;
                self.write(|st| {
                    let e = st.host_only_entry(&i.name);
                    e.ipv6_address = a.to_string();
                    e.ipv6_netmask = p.to_string();
                    st.net_changed(NetKind::HostOnlyInterface, &i.name, NetChange::Changed);
                    Ok(())
                })
            }
            IpConfig::Dhcp => Err(api(ResultCode::NotSupported, format!("DHCP configuration of the host interface '{}' is not supported on Linux", i.name))),
        }
    }

    /// `IVirtualBox::internalNetworks`: names used by any accessible machine's NICs.
    pub fn internal_networks(&self) -> Result<Vec<String>> {
        self.read(|st| {
            let mut v: BTreeSet<String> = BTreeSet::new();
            for id in &st.order {
                let Some(r) = st.machines.get(id).filter(|r| r.accessible) else { continue };
                for a in &r.m.hardware.network_adapters {
                    if !a.internal_network.is_empty() {
                        v.insert(a.internal_network.clone());
                    }
                }
            }
            Ok(v.into_iter().collect())
        })
    }
}


// Host interfaces as sysfs shows them.

use std::ffi::CStr;



fn read(p: std::path::PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

fn sockaddr_ip(sa: *const libc::sockaddr) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: getifaddrs entries point to a sockaddr of the family they declare.
    unsafe {
        match i32::from((*sa).sa_family) {
            libc::AF_INET => {
                let s = &*(sa as *const libc::sockaddr_in);
                Some(IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr))))
            }
            libc::AF_INET6 => {
                let s = &*(sa as *const libc::sockaddr_in6);
                Some(IpAddr::V6(std::net::Ipv6Addr::from(s.sin6_addr.s6_addr)))
            }
            _ => None,
        }
    }
}

pub fn host_interfaces() -> Vec<HostInterface> {
    let mut map: BTreeMap<String, HostInterface> = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let dir = e.path();
            let kind: u32 = read(dir.join("type")).trim().parse().unwrap_or(0);
            let flags = u32::from_str_radix(read(dir.join("flags")).trim().trim_start_matches("0x"), 16).unwrap_or(0);
            let loopback = kind == 772;
            map.insert(
                name.clone(),
                HostInterface {
                    mac: read(dir.join("address")).trim().to_string(),
                    up: read(dir.join("operstate")).trim() == "up" || (loopback && flags & libc::IFF_UP as u32 != 0),
                    ethernet: kind == 1,
                    loopback,
                    wireless: dir.join("wireless").exists() || dir.join("phy80211").exists(),
                    name,
                    ..HostInterface::default()
                },
            );
        }
    }
    let mut ifa: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs allocates a list we walk and free with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut ifa) } == 0 {
        let mut cur = ifa;
        while !cur.is_null() {
            // SAFETY: cur is a node of the list getifaddrs returned.
            let e = unsafe { &*cur };
            // SAFETY: ifa_name is a NUL-terminated string owned by the list.
            let name = unsafe { CStr::from_ptr(e.ifa_name) }.to_string_lossy().into_owned();
            if let (Some(n), Some(ip)) = (map.get_mut(&name), sockaddr_ip(e.ifa_addr)) {
                let mask = sockaddr_ip(e.ifa_netmask);
                match ip {
                    IpAddr::V6(_) if n.ipv6.is_empty() => {
                        n.ipv6 = ip.to_string();
                        if let Some(IpAddr::V6(m)) = mask {
                            n.ipv6_prefix = u128::from(m).count_ones();
                        }
                    }
                    IpAddr::V4(_) if n.ipv4.is_empty() => {
                        n.ipv4 = ip.to_string();
                        n.ipv4_mask = mask.map(|m| m.to_string()).unwrap_or_default();
                    }
                    _ => {}
                }
            }
            cur = e.ifa_next;
        }
        // SAFETY: ifa came from getifaddrs and is freed once.
        unsafe { libc::freeifaddrs(ifa) };
    }
    map.into_values().collect()
}


// A host for tests: two interfaces and a switch that denies privileged changes.

/// In-memory host network backend for tests: a bridged `eth0` and `lo`,
/// host-only devices created on demand. Privileged calls fail with a
/// permission error after `deny_privileged(true)`.
pub struct FakeHostNet {
    ifs: Mutex<Vec<HostInterface>>,
    deny: std::sync::atomic::AtomicBool,
}

impl Default for FakeHostNet {
    fn default() -> Self {
        let eth0 = HostInterface {
            name: "eth0".into(),
            mac: "52:54:00:12:34:56".into(),
            up: true,
            ethernet: true,
            ipv4: "10.1.2.3".into(),
            ipv4_mask: "255.255.255.0".into(),
            ..Default::default()
        };
        let lo = HostInterface { name: "lo".into(), up: true, loopback: true, ipv4: "127.0.0.1".into(), ..Default::default() };
        FakeHostNet { ifs: Mutex::new(vec![eth0, lo]), deny: Default::default() }
    }
}

impl FakeHostNet {
    pub fn new() -> FakeHostNet {
        FakeHostNet::default()
    }

    pub fn deny_privileged(&self, on: bool) {
        self.deny.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn interface(&self, name: &str) -> Option<HostInterface> {
        self.ifs.lock().unwrap().iter().find(|i| i.name == name).cloned()
    }

    fn check(&self, name: &str) -> std::result::Result<(), NetError> {
        if self.deny.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(NetError::Permission(name.to_string()));
        }
        Ok(())
    }
}

impl HostNet for FakeHostNet {
    fn interfaces(&self) -> Vec<HostInterface> {
        self.ifs.lock().unwrap().clone()
    }

    fn create_host_only(&self, name: &str, addr: std::net::Ipv4Addr, prefix: u8) -> std::result::Result<String, NetError> {
        self.check(name)?;
        let mask = std::net::Ipv4Addr::from(u32::MAX << (32 - u32::from(prefix)));
        self.ifs.lock().unwrap().push(HostInterface {
            name: name.into(),
            mac: "0a:00:27:00:00:00".into(),
            up: true,
            ethernet: true,
            ipv4: addr.to_string(),
            ipv4_mask: mask.to_string(),
            ..Default::default()
        });
        Ok(name.to_string())
    }

    fn remove_host_only(&self, name: &str) -> std::result::Result<(), NetError> {
        self.check(name)?;
        let mut v = self.ifs.lock().unwrap();
        let n = v.len();
        v.retain(|i| i.name != name);
        if v.len() == n {
            return Err(NetError::NoSuchInterface(name.into()));
        }
        Ok(())
    }

    fn set_address(&self, name: &str, addr: std::net::IpAddr, prefix: u8) -> std::result::Result<(), NetError> {
        self.check(name)?;
        let mut v = self.ifs.lock().unwrap();
        let i = v.iter_mut().find(|i| i.name == name).ok_or_else(|| NetError::NoSuchInterface(name.into()))?;
        match addr {
            std::net::IpAddr::V4(a) => {
                i.ipv4 = a.to_string();
                i.ipv4_mask = std::net::Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)).to_string();
            }
            std::net::IpAddr::V6(a) => {
                i.ipv6 = a.to_string();
                i.ipv6_prefix = u32::from(prefix);
            }
        }
        Ok(())
    }
}
