// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! natnetwork, hostonlyif, dhcpserver: VirtualBox's records in the store,
//! backed by engine networks (`oxy net`) for what the engine can serve. What it cannot is said.

use vbox_manage::cmd::net as n;
use vbox_manage::output::list as lo;
use vbox_model::{DhcpServer, HostOnlyInterface, NatNetwork, NatProtocol, PortForward};

use crate::api::*;
use crate::translate::net_name;
use crate::*;

pub fn if_guid(name: &str) -> String {
    let mut b = [0u8; 16];
    for (i, c) in format!("oxy-hostonly-{name}").bytes().enumerate() {
        b[i % 16] = b[i % 16].wrapping_mul(31).wrapping_add(c);
    }
    vbox_model::Uuid::from_bytes(b).to_string()
}

pub fn if_mac(name: &str) -> String {
    let h = if_guid(name).replace('-', "");
    format!("0a:00:27:{}:{}:{}", &h[0..2], &h[2..4], &h[4..6])
}

/// Host interfaces a bridged adapter can use (`/sys/class/net`, physical ones).
pub fn host_interfaces() -> Vec<lo::HostNetworkInterface> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/net") else { return out };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for name in names {
        let base = std::path::Path::new("/sys/class/net").join(&name);
        if name == "lo" || !base.join("device").exists() && !base.join("bridge").exists() {
            continue;
        }
        let rd = |f: &str| std::fs::read_to_string(base.join(f)).unwrap_or_default().trim().to_string();
        out.push(lo::HostNetworkInterface {
            name: name.clone(),
            guid: if_guid(&name),
            hardware_address: rd("address"),
            wireless: base.join("wireless").exists(),
            status: if rd("operstate") == "up" { lo::HostIfStatus::Up } else { lo::HostIfStatus::Down },
            network_name: format!("HostInterfaceNetworking-{name}"),
            ..Default::default()
        });
    }
    out
}

pub fn nat_view(x: &NatNetwork) -> lo::NatNetwork {
    let rule = |r: &PortForward| format!("{}:{}:[{}]:{}:[{}]:{}", r.name, if r.protocol == NatProtocol::Udp { "udp" } else { "tcp" }, r.host_ip, r.host_port, r.guest_ip, r.guest_port);
    let gw = x.network.split('/').next().map(|ip| {
        let mut o: Vec<&str> = ip.split('.').collect();
        if o.len() == 4 {
            o[3] = "1";
        }
        o.join(".")
    });
    lo::NatNetwork {
        name: x.name.clone(),
        enabled: x.enabled,
        network: x.network.clone(),
        gateway: gw.unwrap_or_default(),
        need_dhcp_server: x.need_dhcp,
        ipv6_enabled: x.ipv6,
        ipv6_prefix: x.ipv6_prefix.clone(),
        advertise_default_ipv6_route: x.advertise_default_ipv6_route,
        port_forward_rules4: x.port_forwards4.iter().map(rule).collect(),
        port_forward_rules6: x.port_forwards6.iter().map(rule).collect(),
        local_mappings: x.loopback_mappings.iter().map(|m| format!("{}={}", m.address, m.offset)).collect(),
    }
}

pub fn dhcp_view(x: &DhcpServer) -> lo::DhcpServer {
    lo::DhcpServer {
        network_name: x.network_name.clone(),
        ip_address: x.ip_address.clone(),
        lower_ip: x.lower_ip.clone(),
        upper_ip: x.upper_ip.clone(),
        network_mask: x.network_mask.clone(),
        enabled: x.enabled,
        ..Default::default()
    }
}

fn save(cx: &mut Cx, site: &str) -> Res {
    let r = cx.store.save_global();
    cx.check(r, Site::vbox(site.to_string(), "VBoxManageNATNetwork.cpp", 300))
}

/// IPv4 rules of a NAT network are the engine network's own forwards. A rule
/// on all host addresses binds publicly, any other on the loopback.
fn engine_forwards(cx: &Cx, net: &str, gone: &[PortForward], added: &[PortForward]) -> VResult<()> {
    for r in gone {
        let port = r.host_port.to_string();
        let mut a = vec!["net", "forward", "rm", net, port.as_str()];
        if r.protocol == NatProtocol::Udp {
            a.push("--udp");
        }
        match cx.oxy.run(&a) {
            Err(e) if !e.is(oxy_client::Code::NotFound) => return Err(e.into()),
            _ => {}
        }
    }
    for r in added {
        let port = r.host_port.to_string();
        let to = format!("{}:{}", r.guest_ip, r.guest_port);
        let mut a = vec!["net", "forward", net, port.as_str(), to.as_str()];
        if r.protocol == NatProtocol::Udp {
            a.push("--udp");
        }
        if r.host_ip.is_empty() || r.host_ip == "0.0.0.0" {
            a.push("--public");
        }
        cx.oxy.run(&a)?;
    }
    Ok(())
}

/// Makes an engine network anew with other addresses. A network in use stays as it is.
fn remake(cx: &Cx, name: &str, old: &[&str], new: &[&str]) -> VResult<()> {
    match cx.oxy.run(&["net", "rm", name]) {
        Err(e) if !e.is(oxy_client::Code::NotFound) => return Err(e.into()),
        _ => {}
    }
    cx.oxy.run(&[&["net", "create", name][..], new].concat()).map(|_| ()).map_err(|e| {
        let _ = cx.oxy.run(&[&["net", "create", name][..], old].concat());
        e.into()
    })
}

fn nat_options(n: &NatNetwork) -> Vec<&str> {
    let mut a = vec!["--kind", "private"];
    if !n.network.is_empty() {
        a.extend(["--subnet", &n.network]);
    }
    if !n.need_dhcp {
        a.push("--no-dhcp");
    }
    a
}

/// `A.B.C.D/N` of the network an address is on.
pub fn subnet(ip: &str, mask: &str) -> Option<(std::net::Ipv4Addr, String)> {
    let (ip, mask) = (ip.parse::<std::net::Ipv4Addr>().ok()?, u32::from(mask.parse::<std::net::Ipv4Addr>().ok()?));
    if mask.leading_ones() + mask.trailing_zeros() != 32 || mask == 0 {
        return None;
    }
    let net = u32::from(ip) & mask;
    Some((std::net::Ipv4Addr::from(net + 1), format!("{}/{}", std::net::Ipv4Addr::from(net), mask.leading_ones())))
}

pub fn natnetwork(cx: &mut Cx, a: &n::NatNetwork) -> Res {
    if !a.pre_output.is_empty() {
        let e = vbox_manage::error::CliError { code: vbox_manage::ExitCode::Success, pieces: a.pre_output.clone() };
        cx.print_pieces(&e);
    }
    match &a.sub {
        n::NatNetworkSub::Add(c) | n::NatNetworkSub::Modify(c) => {
            let add = matches!(a.sub, n::NatNetworkSub::Add(_));
            let exists = cx.store.cfg().nat_networks.iter().any(|x| x.name == c.name);
            if add && exists {
                let e = VError::new(ResultCode::ObjectInUse, format!("A NAT network named '{}' already exists", c.name));
                cx.com_error(&e, &Site::vbox("CreateNATNetwork(NetName.raw(), net.asOutParam())", "VBoxManageNATNetwork.cpp", 270));
                return Err(Exit::FAILURE);
            }
            if !add && !exists {
                let e = not_found(format!("Could not find a NAT network named '{}'", c.name));
                cx.com_error(&e, &Site::vbox("FindNATNetworkByName(NetName.raw(), net.asOutParam())", "VBoxManageNATNetwork.cpp", 280));
                return Err(Exit::FAILURE);
            }
            if add {
                cx.store.cfg_mut().nat_networks.push(NatNetwork { name: c.name.clone(), enabled: true, need_dhcp: true, ..Default::default() });
            }
            let net = cx.store.cfg_mut().nat_networks.iter_mut().find(|x| x.name == c.name).expect("just added");
            let old = net.clone();
            if let Some(v) = &c.network {
                net.network = v.clone();
            }
            if let Some(v) = c.enable {
                net.enabled = v;
            }
            if let Some(v) = c.dhcp {
                net.need_dhcp = v;
            }
            if let Some(v) = c.ipv6 {
                net.ipv6 = v;
            }
            if let Some(v) = &c.ipv6_prefix {
                net.ipv6_prefix = v.clone();
            }
            if let Some(v) = c.ipv6_default {
                net.advertise_default_ipv6_route = v;
            }
            for m in &c.loopback4_add {
                net.loopback_mappings.retain(|x| x.address != m.address);
                net.loopback_mappings.push(vbox_model::global::LoopbackMapping { address: m.address.clone(), offset: m.offset.max(0) as u32 });
            }
            net.loopback_mappings.retain(|x| !c.loopback4_delete.contains(&x.address));
            let mut gone: Vec<PortForward> = Vec::new();
            for d in &c.port_forward_delete {
                gone.extend(net.port_forwards4.iter().filter(|r| r.name == d.name).cloned());
                net.port_forwards4.retain(|r| r.name != d.name);
                net.port_forwards6.retain(|r| r.name != d.name);
            }
            for r in &c.port_forward_add {
                let pf = PortForward {
                    name: r.name.clone(),
                    protocol: if format!("{:?}", r.proto).to_lowercase().contains("udp") { NatProtocol::Udp } else { NatProtocol::Tcp },
                    host_ip: r.host_ip.clone(),
                    host_port: r.host_port,
                    guest_ip: r.guest_ip.clone(),
                    guest_port: r.guest_port,
                };
                if r.ipv6 {
                    net.port_forwards6.push(pf);
                } else {
                    net.port_forwards4.push(pf);
                }
            }
            let added: Vec<PortForward> = net.port_forwards4.iter().filter(|r| c.port_forward_add.iter().any(|a| !a.ipv6 && a.name == r.name)).cloned().collect();
            let new = net.clone();
            let name = net_name("natnet", &c.name);
            let moved = (&old.network, old.need_dhcp) != (&new.network, new.need_dhcp);
            let made = if add {
                cx.oxy.run(&[&["net", "create", name.as_str()][..], &nat_options(&new)].concat()).map(|_| ()).map_err(VError::from)
            } else if moved {
                let kept: Vec<PortForward> = new.port_forwards4.iter().filter(|r| !added.contains(r)).cloned().collect();
                let to = |a: &NatNetwork, b: &NatNetwork, rules: &[PortForward]| remake(cx, &name, &nat_options(a), &nat_options(b)).map(|()| engine_forwards(cx, &name, &[], rules));
                match to(&old, &new, &kept) {
                    // A rule for an address the new range has not: back to how it was.
                    Ok(Err(e)) => {
                        let _ = to(&new, &old, &old.port_forwards4);
                        Err(e)
                    }
                    r => r.map(|_| ()),
                }
            } else {
                Ok(())
            };
            if let Err(e) = made {
                let nets = &mut cx.store.cfg_mut().nat_networks;
                if add {
                    nets.retain(|x| x.name != c.name);
                } else if let Some(n) = nets.iter_mut().find(|x| x.name == c.name) {
                    *n = old;
                }
                cx.com_error(&e, &Site::vbox("CreateNATNetwork(NetName.raw(), net.asOutParam())", "VBoxManageNATNetwork.cpp", 270));
                return Err(Exit::FAILURE);
            }
            if let Err(e) = engine_forwards(cx, &name, &gone, &added) {
                cx.com_error(&e, &Site::new("NATNetworkWrap", "INATNetwork", "AddPortForwardRule", "VBoxManageNATNetwork.cpp", 400));
                return Err(Exit::FAILURE);
            }
            save(cx, "CreateNATNetwork")?;
            let six = c.ipv6 == Some(true) || c.ipv6_prefix.is_some() || c.ipv6_default == Some(true);
            if six {
                cx.warning(format!("NAT network \"{}\": the engine's network has IPv4 only, so the IPv6 settings are kept and have no effect", c.name));
            }
            let unused = [
                ("--port-forward-6", c.port_forward_add.iter().any(|r| r.ipv6)),
                ("--loopback-4", !c.loopback4_add.is_empty()),
                ("--loopback-6", matches!(c.loopback6, n::Loopback6::Set(_))),
            ];
            for (o, _) in unused.iter().filter(|x| x.1) {
                cx.warning(format!("NAT network \"{}\": {o} has no effect: the engine's network has no such mapping", c.name));
            }
            Ok(())
        }
        n::NatNetworkSub::Remove { name } => {
            if !cx.store.cfg().nat_networks.iter().any(|x| &x.name == name) {
                let e = not_found(format!("Could not find a NAT network named '{name}'"));
                cx.com_error(&e, &Site::vbox("FindNATNetworkByName(NetName.raw(), net.asOutParam())", "VBoxManageNATNetwork.cpp", 520));
                return Err(Exit::FAILURE);
            }
            let _ = cx.oxy.run(&["net", "rm", &net_name("natnet", name)]);
            cx.store.cfg_mut().nat_networks.retain(|x| &x.name != name);
            save(cx, "RemoveNATNetwork")
        }
        n::NatNetworkSub::Start { name } | n::NatNetworkSub::Stop { name } => {
            let on = matches!(a.sub, n::NatNetworkSub::Start { .. });
            match cx.store.cfg_mut().nat_networks.iter_mut().find(|x| &x.name == name) {
                Some(x) => x.enabled = on,
                None => return Err(cx.fail(format!("Could not find a NAT network named '{name}'"))),
            }
            save(cx, "Start")
        }
        n::NatNetworkSub::List { filter } => {
            let nets: Vec<lo::NatNetwork> = cx
                .store
                .cfg()
                .nat_networks
                .iter()
                .filter(|x| filter.as_deref().is_none_or(|f| gp::pattern_match(f, &x.name)))
                .map(nat_view)
                .collect();
            let mut out = String::from("NAT Networks:\n\n");
            for x in &nets {
                lo::print_nat_network(&mut out, x, false);
                out.push('\n');
            }
            out.push_str(&format!("{} network{} found\n", nets.len(), if nets.len() == 1 { "" } else { "s" }));
            cx.out(out);
            Ok(())
        }
        n::NatNetworkSub::Log { .. } => Err(cx.fail("NAT network logs are kept by the engine: see `oxy logs`")),
    }
}

pub fn hostonlyif(cx: &mut Cx, a: &n::HostOnlyIf) -> Res {
    match &a.sub {
        n::HostOnlyIfSub::Create { .. } => {
            let mut i = 0;
            let name = loop {
                let c = format!("vboxnet{i}");
                if !cx.store.cfg().host_only_interfaces.iter().any(|h| h.name == c) {
                    break c;
                }
                i += 1;
            };
            let subnet = format!("192.168.{}.0/24", 56 + i);
            let net = net_name("hostonly", &name);
            let r = cx.oxy.run(&["net", "create", &net, "--kind", "host", "--subnet", &subnet]).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            cx.check(r, Site::new("HostWrap", "IHost", "CreateHostOnlyNetworkInterface(hif.asOutParam(), progress.asOutParam())", "VBoxManageHostonly.cpp", 120))?;
            cx.store.cfg_mut().host_only_interfaces.push(HostOnlyInterface {
                name: name.clone(),
                ipv4_address: format!("192.168.{}.1", 56 + i),
                ipv4_mask: "255.255.255.0".into(),
                ..Default::default()
            });
            save(cx, "CreateHostOnlyNetworkInterface")?;
            cx.out(format!("Interface '{name}' was successfully created\n"));
            Ok(())
        }
        n::HostOnlyIfSub::Remove { name } => {
            if !cx.store.cfg().host_only_interfaces.iter().any(|h| &h.name == name) {
                let e = not_found(format!("Host network interface with name '{name}' could not be found"));
                cx.com_error(&e, &Site::new("HostWrap", "IHost", "FindHostNetworkInterfaceByName(name.raw(), hif.asOutParam())", "VBoxManageHostonly.cpp", 200));
                return Err(Exit::FAILURE);
            }
            let _ = cx.oxy.run(&["net", "rm", &net_name("hostonly", name)]);
            cx.store.cfg_mut().host_only_interfaces.retain(|h| &h.name != name);
            cx.progress_done(Ok(()));
            save(cx, "RemoveHostOnlyNetworkInterface")
        }
        n::HostOnlyIfSub::IpConfig { name, config } => {
            let Some(name) = name else { return Err(cx.fail("No interface name given")) };
            let Some(old) = cx.store.cfg().host_only_interfaces.iter().find(|h| &h.name == name).cloned() else {
                return Err(cx.fail(format!("Could not find interface '{name}'")));
            };
            let site = Site::new("HostNetworkInterfaceWrap", "IHostNetworkInterface", "EnableStaticIPConfig", "VBoxManageHostonly.cpp", 330);
            let n::IpConfig::V4 { ip, netmask } = config else {
                let what = if *config == n::IpConfig::Dhcp { "takes no address from a DHCP server: give it one with --ip" } else { "has no IPv6 address: the engine's host networks have IPv4 only" };
                cx.com_error(&not_supported(format!("The interface '{name}' {what}")), &site);
                return Err(Exit::FAILURE);
            };
            let mask = netmask.clone().unwrap_or_else(|| "255.255.255.0".into());
            let r = subnet(ip, &mask).ok_or_else(|| invalid_arg(format!("{ip} with the network mask {mask} is no address of a network")));
            let (first, net) = cx.check(r, site.clone())?;
            let before = subnet(&old.ipv4_address, &old.ipv4_mask).map(|x| x.1).unwrap_or_default();
            if before != net {
                let r = remake(cx, &net_name("hostonly", name), &["--kind", "host", "--subnet", &before], &["--kind", "host", "--subnet", &net]);
                cx.check(r, site)?;
            }
            if ip != &first.to_string() {
                cx.warning(format!("this computer has the first address of the network, {first}, in place of {ip}"));
            }
            if let Some(h) = cx.store.cfg_mut().host_only_interfaces.iter_mut().find(|h| &h.name == name) {
                h.ipv4_address = first.to_string();
                h.ipv4_mask = mask;
            }
            save(cx, "EnableStaticIPConfig")
        }
    }
}

pub fn dhcpserver(cx: &mut Cx, a: &n::DhcpServer) -> Res {
    let name = match &a.target {
        Some(n::DhcpTarget::Network(x)) => x.clone(),
        Some(n::DhcpTarget::Interface(i)) => format!("HostInterfaceNetworking-{i}"),
        None => return Err(cx.fail("You need to specify either --network or --interface to identify the DHCP server")),
    };
    let exists = cx.store.cfg().dhcp_servers.iter().any(|d| d.network_name == name);
    match &a.sub {
        n::DhcpServerSub::Add(c) | n::DhcpServerSub::Modify(c) => {
            let add = matches!(a.sub, n::DhcpServerSub::Add(_));
            if add && exists {
                let e = invalid_arg(format!("DHCP server already exists for '{name}'"));
                cx.com_error(&e, &Site::vbox("CreateDHCPServer(NetName.raw(), svr.asOutParam())", "VBoxManageDHCPServer.cpp", 1100));
                return Err(Exit::FAILURE);
            }
            if !add && !exists {
                return Err(cx.fail(format!("DHCP server does not exist for '{name}'")));
            }
            if add {
                cx.store.cfg_mut().dhcp_servers.push(DhcpServer { network_name: name.clone(), ..Default::default() });
            }
            let d = cx.store.cfg_mut().dhcp_servers.iter_mut().find(|d| d.network_name == name).expect("present");
            if let Some(v) = &c.server_ip {
                d.ip_address = v.clone();
            }
            if let Some(v) = &c.netmask {
                d.network_mask = v.clone();
            }
            if let Some(v) = &c.lower_ip {
                d.lower_ip = v.clone();
            }
            if let Some(v) = &c.upper_ip {
                d.upper_ip = v.clone();
            }
            if let Some(v) = c.enable {
                d.enabled = v;
            }
            save(cx, "CreateDHCPServer")?;
            let given = [
                ("--server-ip", c.server_ip.is_some()),
                ("--lower-ip", c.lower_ip.is_some()),
                ("--upper-ip", c.upper_ip.is_some()),
                ("--disable", c.enable == Some(false)),
            ];
            let given: Vec<&str> = given.iter().filter(|x| x.1).map(|x| x.0).collect();
            if !given.is_empty() {
                cx.warning(format!("DHCP server of \"{name}\": {} kept, without effect: the engine's network gives out addresses of its whole range by itself", given.join(", ")));
            }
            if !c.ops.is_empty() {
                cx.warning(format!("DHCP server of \"{name}\": options, lease times, fixed addresses and conditions are not kept: the engine's DHCP takes none"));
            }
            Ok(())
        }
        n::DhcpServerSub::Remove => {
            if !exists {
                return Err(cx.fail(format!("DHCP server does not exist for '{name}'")));
            }
            cx.store.cfg_mut().dhcp_servers.retain(|d| d.network_name != name);
            save(cx, "RemoveDHCPServer")
        }
        n::DhcpServerSub::Start | n::DhcpServerSub::Restart | n::DhcpServerSub::Stop => {
            if !exists {
                return Err(cx.fail(format!("DHCP server does not exist for '{name}'")));
            }
            cx.warning("the engine starts and stops the DHCP service with the network: nothing was done");
            Ok(())
        }
        _ => Err(cx.fail("This dhcpserver subcommand is not available with the oxy engine")),
    }
}
