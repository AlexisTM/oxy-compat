// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IDHCPServer` and its config interfaces, `INATNetwork`, `IHostOnlyNetwork`.

use std::sync::{Arc, Mutex};

use crate::core::network::{format_option_list, format_port_forward, host_only_network_host_ip};
use crate::core::DhcpScope;
use vbox_model::network::DhcpGroupConditionType;
use vbox_model::{DhcpConfig, DhcpOptionEncoding, NatProtocol, PortForward, Uuid};

use crate::api::{self, IDHCPConfig, IDHCPGroupCondition, IDHCPGroupConfig, IDHCPIndividualConfig, IDHCPServer, IHostOnlyNetwork, INATNetwork};
use crate::impls::events::EventSourceObj;
use crate::impls::obj;
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

fn enc_a2m(e: api::DHCPOptionEncoding) -> DhcpOptionEncoding {
    if e == api::DHCPOptionEncoding::Hex { DhcpOptionEncoding::Hex } else { DhcpOptionEncoding::Normal }
}

fn enc_m2a(e: DhcpOptionEncoding) -> api::DHCPOptionEncoding {
    if e == DhcpOptionEncoding::Hex { api::DHCPOptionEncoding::Hex } else { api::DHCPOptionEncoding::Normal }
}

fn cond_a2m(t: api::DHCPGroupConditionType) -> DhcpGroupConditionType {
    DhcpGroupConditionType::from_int(t.value()).unwrap_or_default()
}

fn cond_m2a(t: DhcpGroupConditionType) -> api::DHCPGroupConditionType {
    api::DHCPGroupConditionType::from_value(i64::from(t.to_int())).unwrap_or(api::DHCPGroupConditionType::MAC)
}

fn opt_list(s: &str) -> Vec<api::DHCPOption> {
    s.split([' ', ',']).filter_map(|t| t.trim().parse::<i64>().ok()).filter_map(api::DHCPOption::from_value).collect()
}

fn opt_nums(v: &[api::DHCPOption]) -> Vec<u32> {
    v.iter().map(|o| o.value() as u32).collect()
}

// ---------------------------------------------------------------------------
// IDHCPServer

pub struct DhcpServerObj {
    pub network: String,
}

impl Identity for DhcpServerObj {
    fn identity(&self) -> String {
        format!("dhcp/{}", self.network)
    }
}

api::vbox_object!(DhcpServerObj => IDHCPServer);

fn scope_obj(network: &str, scope: DhcpScope) -> Option<ObjArc> {
    match scope {
        DhcpScope::Global => obj(DhcpGlobalConfigObj { c: DhcpConfigRef { network: network.into(), scope: DhcpScope::Global } }),
        s @ DhcpScope::Group(_) => obj(DhcpGroupConfigObj { c: DhcpConfigRef { network: network.into(), scope: s } }),
        s => obj(DhcpIndividualConfigObj { c: DhcpConfigRef { network: network.into(), scope: s } }),
    }
}

impl IDHCPServer for DhcpServerObj {
    fn get_event_source(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(EventSourceObj::new(crate::impls::events::EventSourceInner::new())))
    }

    fn get_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(ctx.core().find_dhcp_server(&self.network)?.enabled)
    }

    fn set_enabled(&self, ctx: &Ctx, enabled: bool) -> ApiResult<()> {
        Ok(ctx.core().set_dhcp_enabled(&self.network, enabled)?)
    }

    fn get_ip_address(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().find_dhcp_server(&self.network)?.ip_address)
    }

    fn get_network_mask(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().find_dhcp_server(&self.network)?.network_mask)
    }

    fn get_network_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.network.clone())
    }

    fn get_lower_ip(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().find_dhcp_server(&self.network)?.lower_ip)
    }

    fn get_upper_ip(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().find_dhcp_server(&self.network)?.upper_ip)
    }

    fn get_global_config(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(scope_obj(&self.network, DhcpScope::Global))
    }

    fn get_group_configs(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(ctx.core().dhcp_groups(&self.network)?.into_iter().map(|g| scope_obj(&self.network, DhcpScope::Group(g.name))).collect())
    }

    fn get_individual_configs(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let s = ctx.core().find_dhcp_server(&self.network)?;
        Ok(s.hosts
            .into_iter()
            .map(|h| {
                let scope = if h.mac_address.is_empty() { DhcpScope::MachineNic { machine: h.vm_name, slot: h.slot } } else { DhcpScope::Mac(h.mac_address) };
                scope_obj(&self.network, scope)
            })
            .collect())
    }

    fn set_configuration(&self, ctx: &Ctx, ip_address: String, network_mask: String, from_ip_address: String, to_ip_address: String) -> ApiResult<()> {
        Ok(ctx.core().set_dhcp_configuration(&self.network, &ip_address, &network_mask, &from_ip_address, &to_ip_address)?)
    }

    fn start(&self, ctx: &Ctx, trunk_name: String, trunk_type: String) -> ApiResult<()> {
        Ok(ctx.core().start_dhcp_server(&self.network, &trunk_name, &trunk_type)?)
    }

    fn stop(&self, ctx: &Ctx) -> ApiResult<()> {
        Ok(ctx.core().stop_dhcp_server(&self.network)?)
    }

    fn restart(&self, ctx: &Ctx) -> ApiResult<()> {
        Ok(ctx.core().restart_dhcp_server(&self.network)?)
    }

    fn find_lease_by_mac(&self, ctx: &Ctx, mac: String, type_: i32) -> ApiResult<(String, String, i64, i64)> {
        if type_ != 0 {
            return Err(ApiError::invalid_arg(format!("flags must be zero (not {type_:#x})")));
        }
        let l = ctx.core().find_dhcp_lease(&self.network, &mac)?;
        Ok((l.address, l.state, l.issued, l.expire))
    }

    fn get_config(&self, ctx: &Ctx, scope: api::DHCPConfigScope, name: String, slot: u32, may_add: bool) -> ApiResult<Option<ObjArc>> {
        if slot != 0 && scope != api::DHCPConfigScope::MachineNIC {
            return Err(ApiError::invalid_arg("The 'slot' argument must be zero for all but the MachineNIC scope!"));
        }
        let s = match scope {
            api::DHCPConfigScope::Global => {
                if !name.is_empty() {
                    return Err(ApiError::invalid_arg("The name must be empty or NULL for the Global scope!"));
                }
                DhcpScope::Global
            }
            api::DHCPConfigScope::Group => DhcpScope::Group(name),
            api::DHCPConfigScope::MachineNIC => DhcpScope::MachineNic { machine: name, slot },
            api::DHCPConfigScope::MAC => DhcpScope::Mac(name),
        };
        ctx.core().dhcp_config(&self.network, &s, may_add)?;
        let s = match s {
            DhcpScope::MachineNic { slot, .. } => DhcpScope::MachineNic { machine: ctx.core().dhcp_scope_key(&s)?, slot },
            DhcpScope::Mac(_) => DhcpScope::Mac(ctx.core().dhcp_scope_key(&s)?),
            s => s,
        };
        Ok(scope_obj(&self.network, s))
    }
}

// ---------------------------------------------------------------------------
// IDHCPConfig and the three scopes

pub struct DhcpConfigRef {
    pub network: String,
    pub scope: DhcpScope,
}

impl DhcpConfigRef {
    fn get(&self, ctx: &Ctx) -> ApiResult<DhcpConfig> {
        Ok(ctx.core().dhcp_config(&self.network, &self.scope, false)?)
    }

    fn edit(&self, ctx: &Ctx, f: impl FnOnce(&mut DhcpConfig) -> crate::core::Result<()>) -> ApiResult<()> {
        Ok(ctx.core().modify_dhcp_config(&self.network, &self.scope, false, f)?)
    }

    fn identity(&self) -> String {
        match &self.scope {
            DhcpScope::Global => format!("dhcp/{}/global", self.network),
            DhcpScope::Group(g) => format!("dhcp/{}/group/{g}", self.network),
            DhcpScope::MachineNic { machine, slot } => format!("dhcp/{}/vm/{machine}/{slot}", self.network),
            DhcpScope::Mac(m) => format!("dhcp/{}/mac/{m}", self.network),
        }
    }
}

macro_rules! dhcp_config_impl {
    ($t:ident, $scope:expr) => {
        impl IDHCPConfig for $t {
            fn get_scope(&self, _ctx: &Ctx) -> ApiResult<api::DHCPConfigScope> {
                let f: fn(&DhcpScope) -> api::DHCPConfigScope = $scope;
                Ok(f(&self.c.scope))
            }
            fn get_min_lease_time(&self, ctx: &Ctx) -> ApiResult<u32> {
                Ok(self.c.get(ctx)?.min_lease_secs)
            }
            fn set_min_lease_time(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
                self.c.edit(ctx, |c| {
                    c.min_lease_secs = v;
                    Ok(())
                })
            }
            fn get_default_lease_time(&self, ctx: &Ctx) -> ApiResult<u32> {
                Ok(self.c.get(ctx)?.default_lease_secs)
            }
            fn set_default_lease_time(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
                self.c.edit(ctx, |c| {
                    c.default_lease_secs = v;
                    Ok(())
                })
            }
            fn get_max_lease_time(&self, ctx: &Ctx) -> ApiResult<u32> {
                Ok(self.c.get(ctx)?.max_lease_secs)
            }
            fn set_max_lease_time(&self, ctx: &Ctx, v: u32) -> ApiResult<()> {
                self.c.edit(ctx, |c| {
                    c.max_lease_secs = v;
                    Ok(())
                })
            }
            fn get_forced_options(&self, ctx: &Ctx) -> ApiResult<Vec<api::DHCPOption>> {
                Ok(opt_list(&self.c.get(ctx)?.forced_options))
            }
            fn set_forced_options(&self, ctx: &Ctx, v: Vec<api::DHCPOption>) -> ApiResult<()> {
                let s = format_option_list(&opt_nums(&v), false)?;
                self.c.edit(ctx, |c| {
                    c.forced_options = s;
                    Ok(())
                })
            }
            fn get_suppressed_options(&self, ctx: &Ctx) -> ApiResult<Vec<api::DHCPOption>> {
                Ok(opt_list(&self.c.get(ctx)?.suppressed_options))
            }
            fn set_suppressed_options(&self, ctx: &Ctx, v: Vec<api::DHCPOption>) -> ApiResult<()> {
                let s = format_option_list(&opt_nums(&v), true)?;
                self.c.edit(ctx, |c| {
                    c.suppressed_options = s;
                    Ok(())
                })
            }
            fn set_option(&self, ctx: &Ctx, option: api::DHCPOption, encoding: api::DHCPOptionEncoding, value: String) -> ApiResult<()> {
                Ok(ctx.core().set_dhcp_option(&self.c.network, &self.c.scope, option.value() as u32, enc_a2m(encoding), &value)?)
            }
            fn remove_option(&self, ctx: &Ctx, option: api::DHCPOption) -> ApiResult<()> {
                Ok(ctx.core().remove_dhcp_option(&self.c.network, &self.c.scope, option.value() as u32)?)
            }
            fn remove_all_options(&self, ctx: &Ctx) -> ApiResult<()> {
                self.c.edit(ctx, |c| {
                    c.options.retain(|k, _| *k == 1);
                    Ok(())
                })
            }
            fn get_option(&self, ctx: &Ctx, option: api::DHCPOption) -> ApiResult<(api::DHCPOptionEncoding, String)> {
                let c = self.c.get(ctx)?;
                let o = c
                    .options
                    .get(&(option.value() as u32))
                    .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("DHCP option {} was not found", option.value())))?;
                Ok((enc_m2a(o.encoding), o.value.clone()))
            }
            fn get_all_options(&self, ctx: &Ctx) -> ApiResult<(Vec<api::DHCPOption>, Vec<api::DHCPOptionEncoding>, Vec<String>)> {
                let c = self.c.get(ctx)?;
                let (mut a, mut b, mut v) = (Vec::new(), Vec::new(), Vec::new());
                for (k, o) in &c.options {
                    if let Some(opt) = api::DHCPOption::from_value(i64::from(*k)) {
                        a.push(opt);
                        b.push(enc_m2a(o.encoding));
                        v.push(o.value.clone());
                    }
                }
                Ok((a, b, v))
            }
            fn remove(&self, ctx: &Ctx) -> ApiResult<()> {
                Ok(ctx.core().remove_dhcp_config(&self.c.network, &self.c.scope)?)
            }
        }
    };
}

pub struct DhcpGlobalConfigObj {
    pub c: DhcpConfigRef,
}

impl Identity for DhcpGlobalConfigObj {
    fn identity(&self) -> String {
        self.c.identity()
    }
}

api::vbox_object!(DhcpGlobalConfigObj => IDHCPGlobalConfig);
dhcp_config_impl!(DhcpGlobalConfigObj, |_| api::DHCPConfigScope::Global);
impl api::IDHCPGlobalConfig for DhcpGlobalConfigObj {}

pub struct DhcpGroupConfigObj {
    pub c: DhcpConfigRef,
}

impl Identity for DhcpGroupConfigObj {
    fn identity(&self) -> String {
        self.c.identity()
    }
}

api::vbox_object!(DhcpGroupConfigObj => IDHCPGroupConfig);
dhcp_config_impl!(DhcpGroupConfigObj, |_| api::DHCPConfigScope::Group);

impl DhcpGroupConfigObj {
    fn name(&self) -> &str {
        match &self.c.scope {
            DhcpScope::Group(g) => g,
            _ => "",
        }
    }
}

impl IDHCPGroupConfig for DhcpGroupConfigObj {
    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.name().to_string())
    }

    fn set_name(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        Ok(ctx.core().modify_dhcp_group(&self.c.network, self.name(), |g| {
            g.name = name;
            Ok(())
        })?)
    }

    fn get_conditions(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        let groups = ctx.core().dhcp_groups(&self.c.network)?;
        let g = groups.iter().find(|g| g.name == self.name()).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "The group is gone"))?;
        Ok((0..g.conditions.len()).map(|i| obj(DhcpGroupConditionObj { network: self.c.network.clone(), group: self.name().into(), index: i })).collect())
    }

    fn add_condition(&self, ctx: &Ctx, inclusive: bool, type_: api::DHCPGroupConditionType, value: String) -> ApiResult<Option<ObjArc>> {
        ctx.core().add_dhcp_group_condition(&self.c.network, self.name(), inclusive, cond_a2m(type_), &value)?;
        let n = ctx.core().dhcp_groups(&self.c.network)?.into_iter().find(|g| g.name == self.name()).map_or(1, |g| g.conditions.len());
        Ok(obj(DhcpGroupConditionObj { network: self.c.network.clone(), group: self.name().into(), index: n - 1 }))
    }

    fn remove_all_conditions(&self, ctx: &Ctx) -> ApiResult<()> {
        Ok(ctx.core().modify_dhcp_group(&self.c.network, self.name(), |g| {
            g.conditions.clear();
            Ok(())
        })?)
    }
}

pub struct DhcpIndividualConfigObj {
    pub c: DhcpConfigRef,
}

impl Identity for DhcpIndividualConfigObj {
    fn identity(&self) -> String {
        self.c.identity()
    }
}

api::vbox_object!(DhcpIndividualConfigObj => IDHCPIndividualConfig);
dhcp_config_impl!(DhcpIndividualConfigObj, |s| if matches!(s, DhcpScope::Mac(_)) { api::DHCPConfigScope::MAC } else { api::DHCPConfigScope::MachineNIC });

impl IDHCPIndividualConfig for DhcpIndividualConfigObj {
    fn get_mac_address(&self, ctx: &Ctx) -> ApiResult<String> {
        match &self.c.scope {
            DhcpScope::Mac(m) => Ok(colon(m)),
            DhcpScope::MachineNic { machine, slot } => {
                let id = crate::impls::parse_uuid(machine)?;
                let mac = ctx.core().machine_info(&id).ok().and_then(|i| i.machine.hardware.adapter(*slot).map(|a| a.mac_address.clone()));
                Ok(mac.map(|m| colon(&m)).unwrap_or_default())
            }
            _ => Ok(String::new()),
        }
    }

    fn get_machine_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(match &self.c.scope {
            DhcpScope::MachineNic { machine, .. } => machine.clone(),
            _ => Uuid::nil().to_string(),
        })
    }

    fn get_slot(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(match &self.c.scope {
            DhcpScope::MachineNic { slot, .. } => *slot,
            _ => 0,
        })
    }

    fn get_fixed_address(&self, ctx: &Ctx) -> ApiResult<String> {
        let s = ctx.core().find_dhcp_server(&self.c.network)?;
        let h = s.hosts.iter().find(|h| match &self.c.scope {
            DhcpScope::Mac(m) => h.vm_name.is_empty() && h.mac_address.eq_ignore_ascii_case(m),
            DhcpScope::MachineNic { machine, slot } => h.mac_address.is_empty() && h.vm_name.eq_ignore_ascii_case(machine) && h.slot == *slot,
            _ => false,
        });
        Ok(h.map(|h| h.fixed_address.clone()).unwrap_or_default())
    }

    fn set_fixed_address(&self, ctx: &Ctx, fixed_address: String) -> ApiResult<()> {
        Ok(ctx.core().set_dhcp_fixed_address(&self.c.network, &self.c.scope, &fixed_address)?)
    }
}

/// "AABBCCDDEEFF" to "aa:bb:cc:dd:ee:ff".
fn colon(m: &str) -> String {
    if m.len() != 12 {
        return m.to_string();
    }
    (0..6).map(|i| &m[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":").to_ascii_lowercase()
}

// ---------------------------------------------------------------------------
// IDHCPGroupCondition

pub struct DhcpGroupConditionObj {
    pub network: String,
    pub group: String,
    pub index: usize,
}

impl Identity for DhcpGroupConditionObj {
    fn identity(&self) -> String {
        format!("dhcp/{}/group/{}/cond/{}", self.network, self.group, self.index)
    }
}

api::vbox_object!(DhcpGroupConditionObj => IDHCPGroupCondition);

impl DhcpGroupConditionObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::network::DhcpGroupCondition> {
        ctx.core()
            .dhcp_groups(&self.network)?
            .into_iter()
            .find(|g| g.name == self.group)
            .and_then(|g| g.conditions.get(self.index).cloned())
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "The condition is gone"))
    }

    fn edit(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::network::DhcpGroupCondition)) -> ApiResult<()> {
        let i = self.index;
        Ok(ctx.core().modify_dhcp_group(&self.network, &self.group, |g| {
            let c = g.conditions.get_mut(i).ok_or_else(|| crate::core::Error::Api { code: crate::core::ResultCode::ObjectNotFound, message: "The condition is gone".into() })?;
            f(c);
            Ok(())
        })?)
    }
}

impl IDHCPGroupCondition for DhcpGroupConditionObj {
    fn get_inclusive(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.inclusive)
    }

    fn set_inclusive(&self, ctx: &Ctx, inclusive: bool) -> ApiResult<()> {
        self.edit(ctx, |c| c.inclusive = inclusive)
    }

    fn get_type(&self, ctx: &Ctx) -> ApiResult<api::DHCPGroupConditionType> {
        Ok(cond_m2a(self.get(ctx)?.kind))
    }

    fn set_type(&self, ctx: &Ctx, type_: api::DHCPGroupConditionType) -> ApiResult<()> {
        self.edit(ctx, |c| c.kind = cond_a2m(type_))
    }

    fn get_value(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.value)
    }

    fn set_value(&self, ctx: &Ctx, value: String) -> ApiResult<()> {
        self.edit(ctx, |c| c.value = value)
    }

    fn remove(&self, ctx: &Ctx) -> ApiResult<()> {
        let i = self.index;
        Ok(ctx.core().modify_dhcp_group(&self.network, &self.group, |g| {
            if i >= g.conditions.len() {
                return Err(crate::core::Error::Api { code: crate::core::ResultCode::ObjectNotFound, message: "The condition is gone".into() });
            }
            g.conditions.remove(i);
            Ok(())
        })?)
    }
}

// ---------------------------------------------------------------------------
// INATNetwork

pub struct NatNetworkObj {
    id: String,
    pub name: Mutex<String>,
}

impl NatNetworkObj {
    pub fn new(name: &str) -> NatNetworkObj {
        NatNetworkObj { id: name.to_string(), name: Mutex::new(name.to_string()) }
    }

    fn name(&self) -> String {
        self.name.lock().unwrap().clone()
    }

    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::NatNetwork> {
        Ok(ctx.core().find_nat_network(&self.name())?)
    }
}

impl Identity for NatNetworkObj {
    fn identity(&self) -> String {
        format!("natnet/{}", self.id)
    }
}

api::vbox_object!(NatNetworkObj => INATNetwork);

impl INATNetwork for NatNetworkObj {
    fn get_network_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.name())
    }

    fn set_network_name(&self, ctx: &Ctx, network_name: String) -> ApiResult<()> {
        ctx.core().rename_nat_network(&self.name(), &network_name)?;
        *self.name.lock().unwrap() = network_name;
        Ok(())
    }

    fn get_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.enabled)
    }

    fn set_enabled(&self, ctx: &Ctx, enabled: bool) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_enabled(&self.name(), enabled)?)
    }

    fn get_network(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.network)
    }

    fn set_network(&self, ctx: &Ctx, network: String) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_cidr(&self.name(), &network)?)
    }

    fn get_gateway(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().nat_network_addresses(&self.name())?.gateway)
    }

    fn get_i_pv6_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.ipv6)
    }

    fn set_i_pv6_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_ipv6(&self.name(), v)?)
    }

    fn get_i_pv6_prefix(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.ipv6_prefix)
    }

    fn set_i_pv6_prefix(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_ipv6_prefix(&self.name(), &v)?)
    }

    fn get_advertise_default_i_pv6_route_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.advertise_default_ipv6_route)
    }

    fn set_advertise_default_i_pv6_route_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_advertise_default_ipv6_route(&self.name(), v)?)
    }

    fn get_need_dhcp_server(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.need_dhcp)
    }

    fn set_need_dhcp_server(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_need_dhcp(&self.name(), v)?)
    }

    fn get_event_source(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(EventSourceObj::new(ctx.srv.global_events())))
    }

    fn get_port_forward_rules4(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.get(ctx)?.port_forwards4.iter().map(format_port_forward).collect())
    }

    fn get_port_forward_rules6(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.get(ctx)?.port_forwards6.iter().map(format_port_forward).collect())
    }

    fn get_local_mappings(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        Ok(self.get(ctx)?.loopback_mappings.iter().map(|l| format!("{}={}", l.address, l.offset)).collect())
    }

    fn get_loopback_ip6(&self, ctx: &Ctx) -> ApiResult<i32> {
        Ok(self.get(ctx)?.loopback6_offset as i32)
    }

    fn set_loopback_ip6(&self, ctx: &Ctx, v: i32) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_loopback6(&self.name(), v)?)
    }

    fn add_local_mapping(&self, ctx: &Ctx, hostid: String, offset: i32) -> ApiResult<()> {
        Ok(ctx.core().set_nat_network_loopback_mapping(&self.name(), &hostid, offset)?)
    }

    fn add_port_forward_rule(
        &self,
        ctx: &Ctx,
        is_ipv6: bool,
        rule_name: String,
        proto: api::NATProtocol,
        host_ip: String,
        host_port: u16,
        guest_ip: String,
        guest_port: u16,
    ) -> ApiResult<()> {
        let protocol = match proto {
            api::NATProtocol::TCP => NatProtocol::Tcp,
            api::NATProtocol::UDP => NatProtocol::Udp,
        };
        let r = PortForward { name: rule_name, protocol, host_ip, host_port, guest_ip, guest_port };
        Ok(ctx.core().add_nat_network_port_forward(&self.name(), is_ipv6, &r)?)
    }

    fn remove_port_forward_rule(&self, ctx: &Ctx, is_ipv6: bool, rule_name: String) -> ApiResult<()> {
        Ok(ctx.core().remove_nat_network_port_forward(&self.name(), is_ipv6, &rule_name)?)
    }

    fn start(&self, ctx: &Ctx) -> ApiResult<()> {
        Ok(ctx.core().start_nat_network(&self.name())?)
    }

    fn stop(&self, ctx: &Ctx) -> ApiResult<()> {
        Ok(ctx.core().stop_nat_network(&self.name())?)
    }
}

// ---------------------------------------------------------------------------
// IHostOnlyNetwork

pub struct HostOnlyNetworkObj {
    first: Uuid,
    pub id: Mutex<Uuid>,
}

impl HostOnlyNetworkObj {
    pub fn new(id: Uuid) -> HostOnlyNetworkObj {
        HostOnlyNetworkObj { first: id, id: Mutex::new(id) }
    }

    fn key(&self) -> String {
        self.id.lock().unwrap().to_string()
    }

    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::HostOnlyNetwork> {
        Ok(ctx.core().find_host_only_network(&self.key())?)
    }

    fn edit(&self, ctx: &Ctx, f: impl FnOnce(&mut vbox_model::HostOnlyNetwork)) -> ApiResult<()> {
        Ok(ctx.core().modify_host_only_network(&self.key(), |h| {
            f(h);
            Ok(())
        })?)
    }
}

impl Identity for HostOnlyNetworkObj {
    fn identity(&self) -> String {
        format!("hostonlynet/{}", self.first)
    }
}

api::vbox_object!(HostOnlyNetworkObj => IHostOnlyNetwork);

impl IHostOnlyNetwork for HostOnlyNetworkObj {
    fn get_network_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.name)
    }

    fn set_network_name(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, |h| h.name = v)
    }

    fn get_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.enabled)
    }

    fn set_enabled(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.edit(ctx, |h| h.enabled = v)
    }

    fn get_network_mask(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.network_mask)
    }

    fn set_network_mask(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, |h| h.network_mask = v)
    }

    fn get_host_ip(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(host_only_network_host_ip(&self.get(ctx)?))
    }

    fn get_lower_ip(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.lower_ip)
    }

    fn set_lower_ip(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, |h| h.lower_ip = v)
    }

    fn get_upper_ip(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.upper_ip)
    }

    fn set_upper_ip(&self, ctx: &Ctx, v: String) -> ApiResult<()> {
        self.edit(ctx, |h| h.upper_ip = v)
    }

    fn get_id(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.id.to_string())
    }

    fn set_id(&self, ctx: &Ctx, id: String) -> ApiResult<()> {
        let u = crate::impls::parse_uuid(&id)?;
        self.edit(ctx, |h| h.id = u)?;
        *self.id.lock().unwrap() = u;
        Ok(())
    }
}

/// Arguments of an object parameter.
pub fn nat_network_of(o: &Option<ObjArc>) -> ApiResult<String> {
    o.as_ref()
        .and_then(|o| o.as_any().downcast_ref::<NatNetworkObj>())
        .map(|n| n.name())
        .ok_or_else(|| ApiError::invalid_arg("Not a NAT network"))
}

pub fn dhcp_server_of(o: &Option<ObjArc>) -> ApiResult<String> {
    o.as_ref()
        .and_then(|o| o.as_any().downcast_ref::<DhcpServerObj>())
        .map(|d| d.network.clone())
        .ok_or_else(|| ApiError::invalid_arg("Not a DHCP server"))
}

pub fn host_only_network_of(o: &Option<ObjArc>) -> ApiResult<Uuid> {
    o.as_ref()
        .and_then(|o| o.as_any().downcast_ref::<HostOnlyNetworkObj>())
        .map(|h| *h.id.lock().unwrap())
        .ok_or_else(|| ApiError::invalid_arg("Not a host-only network"))
}

pub fn nat_obj(name: &str) -> Option<ObjArc> {
    obj(NatNetworkObj::new(name))
}

pub fn dhcp_obj(network: &str) -> Option<ObjArc> {
    obj(DhcpServerObj { network: network.to_string() })
}

pub fn host_only_obj(id: Uuid) -> Option<ObjArc> {
    Some(Arc::new(HostOnlyNetworkObj::new(id)))
}
