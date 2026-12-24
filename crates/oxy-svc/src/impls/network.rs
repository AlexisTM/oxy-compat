// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `INetworkAdapter` and `INATEngine`.

use std::sync::Arc;

use crate::core::StateDep;
use vbox_model::{NetworkAdapter, PortForward};

use crate::api::{self, INATEngine, INetworkAdapter};
use crate::impls::machine::MachineObj;
use crate::impls::settings::BandwidthGroupObj;
use crate::impls::{a2m, m2a, obj};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

pub struct NetworkAdapterObj {
    pub m: MachineObj,
    pub slot: u32,
}

impl Identity for NetworkAdapterObj {
    fn identity(&self) -> String {
        format!("{}/nic/{}", self.m.identity(), self.slot)
    }
}

api::vbox_object!(NetworkAdapterObj => INetworkAdapter);

fn nic_of(m: &MachineObj, ctx: &Ctx, slot: u32) -> ApiResult<NetworkAdapter> {
    Ok(m.view(ctx)?.hardware.adapter(slot).cloned().unwrap_or_else(|| NetworkAdapter::new(slot)))
}

fn edit_nic(m: &MachineObj, ctx: &Ctx, slot: u32, dep: StateDep, f: impl FnOnce(&mut NetworkAdapter) -> ApiResult<()>) -> ApiResult<()> {
    m.edit(ctx, dep, |mm| {
        if mm.hardware.adapter(slot).is_none() {
            mm.hardware.network_adapters.push(NetworkAdapter::new(slot));
            mm.hardware.network_adapters.sort_by_key(|a| a.slot);
        }
        f(mm.hardware.adapter_mut(slot).expect("inserted above"))
    })
}

macro_rules! nic_rw {
    ($get:ident, $set:ident, $t:ty, $dep:expr, |$n:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $n = nic_of(&self.m, ctx, self.slot)?;
            Ok($read)
        }
        fn $set(&self, ctx: &Ctx, $v: $t) -> ApiResult<()> {
            edit_nic(&self.m, ctx, self.slot, $dep, |$w| {
                $write;
                Ok(())
            })
        }
    };
}

const RT: StateDep = StateDep::MutableOrSavedOrRunning;

impl INetworkAdapter for NetworkAdapterObj {
    fn get_adapter_type(&self, ctx: &Ctx) -> ApiResult<api::NetworkAdapterType> {
        Ok(m2a(nic_of(&self.m, ctx, self.slot)?.kind))
    }

    fn set_adapter_type(&self, ctx: &Ctx, v: api::NetworkAdapterType) -> ApiResult<()> {
        let k = a2m(v)?;
        edit_nic(&self.m, ctx, self.slot, StateDep::Mutable, |n| {
            n.kind = k;
            Ok(())
        })
    }

    fn get_slot(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.slot)
    }

    nic_rw!(get_enabled, set_enabled, bool, StateDep::Mutable, |n| n.enabled, |w, v| w.enabled = v);

    fn get_mac_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(nic_of(&self.m, ctx, self.slot)?.mac_address)
    }

    fn set_mac_address(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        let mac = if v.is_empty() { vbox_model::profile::generate_mac() } else { v.replace([':', '-'], "").to_ascii_uppercase() };
        if !vbox_model::validate::is_valid_mac(&mac) {
            return Err(ApiError::invalid_arg(format!("Invalid MAC address format: '{v}'")));
        }
        edit_nic(&self.m, ctx, self.slot, StateDep::Mutable, |n| {
            n.mac_address = mac;
            Ok(())
        })
    }

    fn get_attachment_type(&self, ctx: &Ctx) -> ApiResult<api::NetworkAttachmentType> {
        Ok(m2a(nic_of(&self.m, ctx, self.slot)?.attachment))
    }

    fn set_attachment_type(&self, ctx: &Ctx, v: api::NetworkAttachmentType) -> ApiResult<()> {
        let k = a2m(v)?;
        edit_nic(&self.m, ctx, self.slot, RT, |n| {
            n.attachment = k;
            Ok(())
        })
    }

    nic_rw!(get_bridged_interface, set_bridged_interface, String, RT, |n| n.bridged_interface, |w, v| w.bridged_interface = v);
    nic_rw!(get_host_only_interface, set_host_only_interface, String, RT, |n| n.host_only_interface, |w, v| w.host_only_interface = v);
    nic_rw!(get_host_only_network, set_host_only_network, String, RT, |n| n.host_only_network, |w, v| w.host_only_network = v);
    nic_rw!(get_internal_network, set_internal_network, String, RT, |n| n.internal_network, |w, v| w.internal_network = v);
    nic_rw!(get_nat_network, set_nat_network, String, RT, |n| n.nat_network, |w, v| w.nat_network = v);
    nic_rw!(get_generic_driver, set_generic_driver, String, RT, |n| n.generic_driver, |w, v| w.generic_driver = v);
    nic_rw!(get_cloud_network, set_cloud_network, String, RT, |n| n.cloud_network, |w, v| w.cloud_network = v);
    nic_rw!(get_cable_connected, set_cable_connected, bool, RT, |n| n.cable_connected, |w, v| w.cable_connected = v);
    nic_rw!(get_line_speed, set_line_speed, u32, StateDep::Mutable, |n| n.line_speed_kbps, |w, v| w.line_speed_kbps = v);

    fn get_promisc_mode_policy(&self, ctx: &Ctx) -> ApiResult<api::NetworkAdapterPromiscModePolicy> {
        Ok(m2a(nic_of(&self.m, ctx, self.slot)?.promisc_policy))
    }

    fn set_promisc_mode_policy(&self, ctx: &Ctx, v: api::NetworkAdapterPromiscModePolicy) -> ApiResult<()> {
        let p = a2m(v)?;
        edit_nic(&self.m, ctx, self.slot, RT, |n| {
            n.promisc_policy = p;
            Ok(())
        })
    }

    nic_rw!(get_trace_enabled, set_trace_enabled, bool, StateDep::Mutable, |n| n.trace_enabled, |w, v| w.trace_enabled = v);
    nic_rw!(get_trace_file, set_trace_file, String, StateDep::Mutable, |n| n.trace_file, |w, v| w.trace_file = v);

    fn get_nat_engine(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(NatEngineObj { m: self.m.clone(), slot: self.slot }))
    }

    nic_rw!(get_boot_priority, set_boot_priority, u32, StateDep::Mutable, |n| n.boot_priority, |w, v| w.boot_priority = v);

    fn get_bandwidth_group(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let n = nic_of(&self.m, ctx, self.slot)?;
        Ok((!n.bandwidth_group.is_empty()).then(|| Arc::new(BandwidthGroupObj { m: self.m.clone(), name: n.bandwidth_group }) as ObjArc))
    }

    fn set_bandwidth_group(&self, ctx: &Ctx, v: Option<ObjArc>) -> ApiResult<()> {
        let name = match &v {
            None => String::new(),
            Some(o) => o.as_any().downcast_ref::<BandwidthGroupObj>().map(|g| g.name.clone()).ok_or_else(|| ApiError::invalid_arg("Not a bandwidth group"))?,
        };
        edit_nic(&self.m, ctx, self.slot, RT, |n| {
            n.bandwidth_group = name;
            Ok(())
        })
    }

    fn get_property(&self, ctx: &Ctx, key: String) -> ApiResult<String> {
        Ok(nic_of(&self.m, ctx, self.slot)?.generic_properties.get(&key).cloned().unwrap_or_default())
    }

    fn set_property(&self, ctx: &Ctx, key: String, value: String) -> ApiResult<()> {
        edit_nic(&self.m, ctx, self.slot, RT, |n| {
            if value.is_empty() {
                n.generic_properties.remove(&key);
            } else {
                n.generic_properties.insert(key, value);
            }
            Ok(())
        })
    }

    fn get_properties(&self, ctx: &Ctx, names: String) -> ApiResult<(Vec<String>, Vec<String>)> {
        let n = nic_of(&self.m, ctx, self.slot)?;
        let want: Vec<&str> = names.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mut out = (Vec::new(), Vec::new());
        for (k, v) in n.generic_properties {
            if want.is_empty() || want.contains(&k.as_str()) {
                out.0.push(k);
                out.1.push(v);
            }
        }
        Ok(out)
    }
}

pub struct NatEngineObj {
    pub m: MachineObj,
    pub slot: u32,
}

impl Identity for NatEngineObj {
    fn identity(&self) -> String {
        format!("{}/nat/{}", self.m.identity(), self.slot)
    }
}

api::vbox_object!(NatEngineObj => INATEngine);

macro_rules! nat_rw {
    ($get:ident, $set:ident, $t:ty, |$n:ident| $read:expr, |$w:ident, $v:ident| $write:expr) => {
        fn $get(&self, ctx: &Ctx) -> ApiResult<$t> {
            let $n = nic_of(&self.m, ctx, self.slot)?.nat;
            Ok($read)
        }
        fn $set(&self, ctx: &Ctx, $v: $t) -> ApiResult<()> {
            edit_nic(&self.m, ctx, self.slot, RT, |nic| {
                let $w = &mut nic.nat;
                $write;
                Ok(())
            })
        }
    };
}

const ALIAS_LOG: u32 = 0x1;
const ALIAS_PROXY_ONLY: u32 = 0x2;
const ALIAS_SAME_PORTS: u32 = 0x4;

impl INATEngine for NatEngineObj {
    nat_rw!(get_network, set_network, String, |n| n.network, |w, v| w.network = v);
    nat_rw!(get_host_ip, set_host_ip, String, |n| n.bind_ip, |w, v| w.bind_ip = v);
    nat_rw!(get_tftp_prefix, set_tftp_prefix, String, |n| n.tftp_prefix, |w, v| w.tftp_prefix = v);
    nat_rw!(get_tftp_boot_file, set_tftp_boot_file, String, |n| n.tftp_boot_file, |w, v| w.tftp_boot_file = v);
    nat_rw!(get_tftp_next_server, set_tftp_next_server, String, |n| n.tftp_next_server, |w, v| w.tftp_next_server = v);
    nat_rw!(get_alias_mode, set_alias_mode, u32, |n| {
        (if n.alias_log { ALIAS_LOG } else { 0 }) | (if n.alias_proxy_only { ALIAS_PROXY_ONLY } else { 0 }) | (if n.alias_use_same_ports { ALIAS_SAME_PORTS } else { 0 })
    }, |w, v| {
        w.alias_log = v & ALIAS_LOG != 0;
        w.alias_proxy_only = v & ALIAS_PROXY_ONLY != 0;
        w.alias_use_same_ports = v & ALIAS_SAME_PORTS != 0;
    });
    nat_rw!(get_dns_pass_domain, set_dns_pass_domain, bool, |n| n.dns_pass_domain, |w, v| w.dns_pass_domain = v);
    nat_rw!(get_dns_proxy, set_dns_proxy, bool, |n| n.dns_proxy, |w, v| w.dns_proxy = v);
    nat_rw!(get_dns_use_host_resolver, set_dns_use_host_resolver, bool, |n| n.dns_use_host_resolver, |w, v| w.dns_use_host_resolver = v);

    fn get_redirects(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        let n = nic_of(&self.m, ctx, self.slot)?.nat;
        Ok(n.port_forwards
            .iter()
            .map(|r| format!("{},{},{},{},{},{}", r.name, r.protocol.as_number(), r.host_ip, r.host_port, r.guest_ip, r.guest_port))
            .collect())
    }

    nat_rw!(get_localhost_reachable, set_localhost_reachable, bool, |n| n.localhost_reachable, |w, v| w.localhost_reachable = v);
    nat_rw!(get_forward_broadcast, set_forward_broadcast, bool, |n| n.forward_broadcast, |w, v| w.forward_broadcast = v);
    nat_rw!(get_enable_tftp, set_enable_tftp, bool, |n| n.enable_tftp, |w, v| w.enable_tftp = v);

    fn get_nat_mru(&self, ctx: &Ctx) -> ApiResult<u32> {
        nic_of(&self.m, ctx, self.slot)?;
        Ok(0)
    }

    fn set_nat_mru(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
        nic_of(&self.m, ctx, self.slot)?;
        if v == 0 { Ok(()) } else { Err(ApiError::new(crate::rt::E_NOTIMPL, "A NAT MRU is not supported")) }
    }

    fn get_i_pv6_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        nic_of(&self.m, ctx, self.slot)?;
        Ok(false)
    }

    fn set_i_pv6_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        nic_of(&self.m, ctx, self.slot)?;
        if !v { Ok(()) } else { Err(ApiError::new(crate::rt::E_NOTIMPL, "IPv6 in the NAT engine is not supported")) }
    }

    fn get_i_pv6_prefix(&self, ctx: &Ctx) -> ApiResult<String> {
        nic_of(&self.m, ctx, self.slot)?;
        Ok(String::new())
    }

    fn set_i_pv6_prefix(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        nic_of(&self.m, ctx, self.slot)?;
        if v.is_empty() { Ok(()) } else { Err(ApiError::new(crate::rt::E_NOTIMPL, "IPv6 in the NAT engine is not supported")) }
    }

    fn set_network_settings(&self, ctx: &Ctx, mtu: u32, sock_snd: u32, sock_rcv: u32, tcp_wnd_snd: u32, tcp_wnd_rcv: u32) -> ApiResult<()> {
        edit_nic(&self.m, ctx, self.slot, RT, |nic| {
            let n = &mut nic.nat;
            n.mtu = mtu;
            n.sock_snd = sock_snd;
            n.sock_rcv = sock_rcv;
            n.tcp_snd = tcp_wnd_snd;
            n.tcp_rcv = tcp_wnd_rcv;
            Ok(())
        })
    }

    fn get_network_settings(&self, ctx: &Ctx) -> ApiResult<(u32, u32, u32, u32, u32)> {
        let n = nic_of(&self.m, ctx, self.slot)?.nat;
        Ok((n.mtu, n.sock_snd, n.sock_rcv, n.tcp_snd, n.tcp_rcv))
    }

    fn add_redirect(&self, ctx: &Ctx, name: String, proto: api::NATProtocol, host_ip: String, host_port: u16, guest_ip: String, guest_port: u16) -> ApiResult<()> {
        let protocol = a2m(proto)?;
        edit_nic(&self.m, ctx, self.slot, RT, |nic| {
            let n = &mut nic.nat;
            let name = if name.is_empty() {
                format!("{}_{}_{}", if protocol == vbox_model::NatProtocol::Tcp { "TCP" } else { "UDP" }, host_port, guest_port)
            } else {
                name
            };
            if n.port_forwards.iter().any(|r| r.name == name) {
                return Err(ApiError::invalid_arg(format!("A NAT rule of this name already exists ('{name}')")));
            }
            if n.port_forwards.iter().any(|r| r.protocol == protocol && r.host_ip == host_ip && r.host_port == host_port) {
                return Err(ApiError::invalid_arg("A NAT rule for this host port and this host IP already exists"));
            }
            n.port_forwards.push(PortForward { name, protocol, host_ip, host_port, guest_ip, guest_port });
            n.port_forwards.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(())
        })
    }

    fn remove_redirect(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        edit_nic(&self.m, ctx, self.slot, RT, |nic| {
            let before = nic.nat.port_forwards.len();
            nic.nat.port_forwards.retain(|r| r.name != name);
            if before == nic.nat.port_forwards.len() {
                return Err(ApiError::invalid_arg(format!("A NAT rule of this name does not exist ('{name}')")));
            }
            Ok(())
        })
    }
}
