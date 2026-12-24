// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VirtualBox.xml`: the global settings file (MainConfigFile).

use std::collections::BTreeMap;
use std::path::Path;

use vbox_model::enums::DhcpOptionEncoding;
use vbox_model::global::*;
use vbox_model::network::{DhcpGroupCondition, DhcpGroupConditionType, DhcpGroupConfig, PortForward};

use crate::attr::{b, fmt_uuid, Attrs};
use crate::error::{invalid, io_err, Result};
use crate::machine::read::{read_extra_data, read_forwards, read_shared_folders, read_usb_filters};
use crate::machine::write::{build_forwards, build_usb_filters};
use crate::machine::{header_comment, VBOX_NAMESPACE};
use crate::version::SettingsVersion as V;
use crate::xml::{self, Document, Element};
use crate::{media, preserve};

/// DHCP option number of the subnet mask, kept in `networkMask`.
const DHCP_OPT_SUBNET_MASK: u32 = 1;

#[derive(Debug, Clone)]
pub struct GlobalFile {
    pub config: GlobalConfig,
    pub version: V,
    original: Option<Element>,
}

impl GlobalFile {
    pub fn new(config: GlobalConfig) -> Self {
        GlobalFile { config, version: V::LATEST, original: None }
    }

    pub fn with_version(config: GlobalConfig, version: V) -> Self {
        GlobalFile { config, version, original: None }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let doc = xml::parse(text)?;
        let root = &doc.root;
        if root.name != "VirtualBox" {
            return Err(invalid(&root.name, "root element is not VirtualBox"));
        }
        let version = V::parse(root.attr("version").ok_or_else(|| invalid("VirtualBox", "missing version attribute"))?)?;
        let mut config = GlobalConfig::default();
        if let Some(g) = root.child("Global") {
            read_global(g, version, &mut config)?;
        }
        if config.dhcp_servers.is_empty() && version < V::V1_7 {
            config.dhcp_servers.push(default_dhcp_server());
        }
        Ok(GlobalFile { config, version, original: Some(doc.root) })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(io_err(path))?;
        Self::parse(&text)
    }

    pub fn write_version(&self) -> V {
        required_version(&self.config, self.version).writable()
    }

    pub fn to_document(&self) -> Document {
        let sv = self.write_version();
        let mut root = Element::new("VirtualBox");
        root.set_attr("xmlns", VBOX_NAMESPACE);
        root.set_attr("version", sv.full_string());
        root.push(build_global(&self.config, sv));
        if let Some(orig) = &self.original {
            preserve::merge_document(&mut root, orig);
        }
        Document { prolog: vec![header_comment()], root }
    }

    pub fn to_xml(&self) -> String {
        xml::write_document(&self.to_document())
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        let doc = self.to_document();
        let sv = self.write_version();
        if self.original.is_some() && self.version < sv && path.exists() {
            let old = self.original.as_ref().and_then(|o| o.attr("version")).unwrap_or("").to_string();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let stem = name.strip_suffix(".xml").unwrap_or(&name);
            let backup = path.with_file_name(format!("{stem}-{old}.xml"));
            if !backup.exists() {
                std::fs::copy(path, &backup).map_err(io_err(&backup))?;
            }
        }
        let text = xml::write_document(&doc);
        crate::fsutil::atomic_write(path, text.as_bytes()).map_err(io_err(path))?;
        self.version = sv;
        self.original = Some(doc.root);
        Ok(())
    }
}

/// MainConfigFile::bumpSettingsVersionIfNeeded for the modelled settings.
pub fn required_version(g: &GlobalConfig, sv: V) -> V {
    let mut need = sv;
    for (cond, v) in [
        (!g.shared_folders.is_empty(), V::V1_21),
        (!g.system_properties.exclusive_hw_virt, V::V1_20),
        (!g.host_only_networks.is_empty(), V::V1_19),
        (!g.nat_networks.is_empty(), V::V1_14),
    ] {
        if cond && v > need {
            need = v;
        }
    }
    need
}

fn default_dhcp_server() -> DhcpServer {
    DhcpServer {
        network_name: "HostInterfaceNetworking-vboxnet0".into(),
        ip_address: "192.168.56.100".into(),
        network_mask: "255.255.255.0".into(),
        lower_ip: "192.168.56.101".into(),
        upper_ip: "192.168.56.254".into(),
        enabled: true,
        ..DhcpServer::default()
    }
}

fn read_global(g: &Element, sv: V, c: &mut GlobalConfig) -> Result<()> {
    for e in g.elements() {
        match e.name.as_str() {
            "SystemProperties" => {
                let p = &mut c.system_properties;
                p.default_machine_folder = e.str_or("defaultMachineFolder", "");
                p.logging_level = e.str_or("LoggingLevel", "");
                p.default_hard_disk_format = e.str_or("defaultHardDiskFormat", "");
                p.vrde_auth_library = e.attr("VRDEAuthLibrary").or(e.attr("remoteDisplayAuthLibrary")).unwrap_or("").into();
                p.web_service_auth_library = e.str_or("webServiceAuthLibrary", "");
                p.default_vrde_ext_pack = e.str_or("defaultVRDEExtPack", "");
                p.default_crypto_ext_pack = e.str_or("defaultCryptoExtPack", "");
                p.log_history_count = e.u32_or("LogHistoryCount", p.log_history_count)?;
                p.autostart_database_path = e.str_or("autostartDatabasePath", "");
                p.default_frontend = e.str_or("defaultFrontend", "");
                if sv < V::V1_20 {
                    p.exclusive_hw_virt = e.bool_or("exclusiveHwVirt", p.exclusive_hw_virt)?;
                }
                p.proxy_mode = e.u32_or("proxyMode", p.proxy_mode)?;
                p.proxy_url = e.str_or("proxyUrl", "");
                p.language_id = e.str_or("LanguageId", "");
            }
            "PlatformProperties" if sv >= V::V1_20 => {
                c.system_properties.exclusive_hw_virt = e.bool_or("exclusiveHwVirt", c.system_properties.exclusive_hw_virt)?;
            }
            "ExtraData" => read_extra_data(e, &mut c.extra_data)?,
            "MachineRegistry" => {
                for m in e.children_named("MachineEntry") {
                    c.machines.push(MachineEntry { uuid: m.req_uuid("uuid")?, settings_file: m.req_str("src")? });
                }
            }
            "MediaRegistry" => c.media = media::read_registry(e, sv)?,
            "DiskRegistry" if sv < V::V1_4 => c.media = media::read_registry(e, sv)?,
            "NetserviceRegistry" => {
                for n in e.elements() {
                    match n.name.as_str() {
                        "DHCPServers" => c.dhcp_servers = read_dhcp_servers(n)?,
                        "NATNetworks" => c.nat_networks = read_nat_networks(n)?,
                        "HostOnlyNetworks" => c.host_only_networks = read_host_only_networks(n)?,
                        _ => {}
                    }
                }
            }
            "SharedFolders" => c.shared_folders = read_shared_folders(e)?,
            "USBDeviceFilters" => c.usb_device_filters = read_usb_filters(e)?,
            _ => {}
        }
    }
    c.host_only_interfaces = take_host_only_interfaces(&mut c.extra_data);
    Ok(())
}

const HOST_ONLY_KEYS: [&str; 4] = ["IPAddress", "IPNetMask", "IPV6Address", "IPV6NetMask"];

/// Move `HostOnly/<ifname>/<key>` extra data into typed entries.
fn take_host_only_interfaces(extra: &mut BTreeMap<String, String>) -> Vec<HostOnlyInterface> {
    let mut by_name: BTreeMap<String, HostOnlyInterface> = BTreeMap::new();
    let keys: Vec<String> = extra.keys().filter(|k| k.starts_with("HostOnly/")).cloned().collect();
    for k in keys {
        let rest = &k["HostOnly/".len()..];
        let Some((name, field)) = rest.rsplit_once('/') else { continue };
        if name.is_empty() || name.starts_with('{') || name.contains('/') || !HOST_ONLY_KEYS.contains(&field) {
            continue;
        }
        let v = extra.remove(&k).unwrap_or_default();
        let e = by_name.entry(name.to_string()).or_insert_with(|| HostOnlyInterface { name: name.to_string(), ..Default::default() });
        match field {
            "IPAddress" => e.ipv4_address = v,
            "IPNetMask" => e.ipv4_mask = v,
            "IPV6Address" => e.ipv6_address = v,
            _ => e.ipv6_netmask = v,
        }
    }
    by_name.into_values().collect()
}

fn read_dhcp_options(el: &Element, cfg: &mut DhcpConfig, skip_mask: bool) -> Result<()> {
    cfg.min_lease_secs = el.u32_or("secMinLeaseTime", 0)?;
    cfg.default_lease_secs = el.u32_or("secDefaultLeaseTime", 0)?;
    cfg.max_lease_secs = el.u32_or("secMaxLeaseTime", 0)?;
    cfg.forced_options = el.str_or("forcedOptions", "");
    cfg.suppressed_options = el.str_or("suppressedOptions", "");
    for o in el.children_named("Option") {
        let Some(num) = o.opt_u32("name")? else { continue };
        if num == DHCP_OPT_SUBNET_MASK && skip_mask {
            continue;
        }
        let encoding = match o.attr("encoding") {
            None => DhcpOptionEncoding::Normal,
            Some(e) => e.parse().map_err(|_| invalid("Option", format!("invalid encoding '{e}'")))?,
        };
        cfg.options.insert(num, DhcpOption { value: o.str_or("value", ""), encoding });
    }
    Ok(())
}

fn read_dhcp_servers(el: &Element) -> Result<Vec<DhcpServer>> {
    let mut out = Vec::new();
    for s in el.children_named("DHCPServer") {
        let req = |k: &str| s.req_str(k);
        let mut srv = DhcpServer {
            network_name: req("networkName")?,
            ip_address: req("IPAddress")?,
            network_mask: req("networkMask")?,
            lower_ip: req("lowerIP")?,
            upper_ip: req("upperIP")?,
            enabled: s.opt_bool("enabled")?.ok_or_else(|| invalid("DHCPServer", "required attribute 'enabled' is missing"))?,
            ..DhcpServer::default()
        };
        if let Some(o) = s.child("Options") {
            read_dhcp_options(o, &mut srv.global, true)?;
        }
        for (i, g) in s.children_named("Group").enumerate() {
            let mut grp = DhcpGroupConfig {
                name: g.attr("name").map_or_else(|| format!("Unamed Group #{}", i + 1), str::to_string),
                ..DhcpGroupConfig::default()
            };
            read_dhcp_options(g, &mut grp.config, false)?;
            for c in g.children_named("Condition") {
                let ty = c.opt_i64("type")?.unwrap_or(0);
                grp.conditions.push(DhcpGroupCondition {
                    inclusive: c.bool_or("inclusive", true)?,
                    kind: DhcpGroupConditionType::from_int(ty).ok_or_else(|| invalid("Condition", format!("invalid condition type {ty}")))?,
                    value: c.str_or("value", ""),
                });
            }
            srv.groups.push(grp);
        }
        for cfg in s.children_named("Config") {
            let mut h = DhcpHostConfig {
                mac_address: cfg.str_or("MACAddress", ""),
                vm_name: cfg.str_or("vm-name", ""),
                slot: cfg.u32_or("slot", 0)?,
                fixed_address: cfg.str_or("fixedAddress", ""),
                ..DhcpHostConfig::default()
            };
            read_dhcp_options(cfg, &mut h.config, false)?;
            srv.hosts.push(h);
        }
        out.push(srv);
    }
    Ok(out)
}

fn read_nat_networks(el: &Element) -> Result<Vec<NatNetwork>> {
    let mut out = Vec::new();
    for n in el.children_named("NATNetwork") {
        let req_b = |k: &str| -> Result<bool> {
            n.opt_bool(k)?.ok_or_else(|| invalid("NATNetwork", format!("required attribute '{k}' is missing")))
        };
        let mut net = NatNetwork {
            name: n.req_str("networkName")?,
            enabled: req_b("enabled")?,
            network: n.req_str("network")?,
            ipv6: req_b("ipv6")?,
            ipv6_prefix: n.req_str("ipv6prefix")?,
            advertise_default_ipv6_route: req_b("advertiseDefaultIPv6Route")?,
            need_dhcp: req_b("needDhcp")?,
            loopback6_offset: n.u32_or("loopback6", 0)?,
            ..NatNetwork::default()
        };
        if let Some(m) = n.child("Mappings") {
            for l in m.children_named("Loopback4") {
                net.loopback_mappings.push(LoopbackMapping { address: l.str_or("address", ""), offset: l.u32_or("offset", 0)? });
            }
        }
        if let Some(p) = n.child("PortForwarding4") {
            net.port_forwards4 = read_forwards(p)?;
        }
        if let Some(p) = n.child("PortForwarding6") {
            net.port_forwards6 = read_forwards(p)?;
        }
        out.push(net);
    }
    Ok(out)
}

fn read_host_only_networks(el: &Element) -> Result<Vec<HostOnlyNetwork>> {
    let mut out = Vec::new();
    for n in el.children_named("HostOnlyNetwork") {
        out.push(HostOnlyNetwork {
            name: n.req_str("name")?,
            network_mask: n.req_str("mask")?,
            lower_ip: n.req_str("ipLower")?,
            upper_ip: n.req_str("ipUpper")?,
            id: n.req_uuid("id")?,
            enabled: n.opt_bool("enabled")?.ok_or_else(|| invalid("HostOnlyNetwork", "required attribute 'enabled' is missing"))?,
        });
    }
    Ok(out)
}

fn one_zero(v: bool) -> &'static str {
    if v { "1" } else { "0" }
}

fn build_global(c: &GlobalConfig, sv: V) -> Element {
    let mut g = Element::new("Global");

    let mut extra = c.extra_data.clone();
    for h in &c.host_only_interfaces {
        for (k, v) in [("IPAddress", &h.ipv4_address), ("IPNetMask", &h.ipv4_mask), ("IPV6Address", &h.ipv6_address), ("IPV6NetMask", &h.ipv6_netmask)] {
            if !v.is_empty() {
                extra.insert(format!("HostOnly/{}/{k}", h.name), v.clone());
            }
        }
    }
    if !extra.is_empty() {
        let x = g.push(Element::new("ExtraData"));
        for (k, v) in &extra {
            x.push(Element::new("ExtraDataItem").with_attr("name", k.clone()).with_attr("value", v.clone()));
        }
    }

    let reg = g.push(Element::new("MachineRegistry"));
    for m in &c.machines {
        reg.push(Element::new("MachineEntry").with_attr("uuid", fmt_uuid(&m.uuid)).with_attr("src", m.settings_file.clone()));
    }

    if let Some(r) = media::build_registry(&c.media) {
        g.push(r);
    }

    let ns = g.push(Element::new("NetserviceRegistry"));
    let dhcp = ns.push(Element::new("DHCPServers"));
    for s in &c.dhcp_servers {
        let se = dhcp.push(Element::new("DHCPServer"));
        se.set_attr("networkName", s.network_name.clone());
        se.set_attr("IPAddress", s.ip_address.clone());
        se.set_attr("networkMask", s.network_mask.clone());
        se.set_attr("lowerIP", s.lower_ip.clone());
        se.set_attr("upperIP", s.upper_ip.clone());
        se.set_attr("enabled", one_zero(s.enabled));
        if !dhcp_config_is_empty(&s.global) {
            let o = se.push(Element::new("Options"));
            build_dhcp_options(o, &s.global);
        }
        for grp in &s.groups {
            let ge = se.push(Element::new("Group").with_attr("name", grp.name.clone()));
            build_dhcp_options(ge, &grp.config);
            for c in &grp.conditions {
                ge.push(
                    Element::new("Condition")
                        .with_attr("inclusive", b(c.inclusive))
                        .with_attr("type", c.kind.to_int().to_string())
                        .with_attr("value", c.value.clone()),
                );
            }
        }
        for h in &s.hosts {
            let ce = se.push(Element::new("Config"));
            if !h.mac_address.is_empty() {
                ce.set_attr("MACAddress", h.mac_address.clone());
            }
            if !h.vm_name.is_empty() {
                ce.set_attr("vm-name", h.vm_name.clone());
            }
            if h.slot != 0 || !h.vm_name.is_empty() {
                ce.set_attr("slot", h.slot.to_string());
            }
            if !h.fixed_address.is_empty() {
                ce.set_attr("fixedAddress", h.fixed_address.clone());
            }
            build_dhcp_options(ce, &h.config);
        }
    }
    if !c.nat_networks.is_empty() {
        let nets = ns.push(Element::new("NATNetworks"));
        for n in &c.nat_networks {
            let ne = nets.push(Element::new("NATNetwork"));
            ne.set_attr("networkName", n.name.clone());
            ne.set_attr("network", n.network.clone());
            ne.set_attr("ipv6", one_zero(n.ipv6));
            ne.set_attr("ipv6prefix", n.ipv6_prefix.clone());
            ne.set_attr("advertiseDefaultIPv6Route", one_zero(n.advertise_default_ipv6_route));
            ne.set_attr("needDhcp", one_zero(n.need_dhcp));
            ne.set_attr("enabled", one_zero(n.enabled));
            if n.loopback6_offset != 0 {
                ne.set_attr("loopback6", n.loopback6_offset.to_string());
            }
            forwards(ne, "PortForwarding4", &n.port_forwards4);
            forwards(ne, "PortForwarding6", &n.port_forwards6);
            if !n.loopback_mappings.is_empty() {
                let m = ne.push(Element::new("Mappings"));
                for l in &n.loopback_mappings {
                    m.push(Element::new("Loopback4").with_attr("address", l.address.clone()).with_attr("offset", l.offset.to_string()));
                }
            }
        }
    }
    if !c.host_only_networks.is_empty() {
        let nets = ns.push(Element::new("HostOnlyNetworks"));
        for h in &c.host_only_networks {
            nets.push(
                Element::new("HostOnlyNetwork")
                    .with_attr("name", h.name.clone())
                    .with_attr("mask", h.network_mask.clone())
                    .with_attr("ipLower", h.lower_ip.clone())
                    .with_attr("ipUpper", h.upper_ip.clone())
                    .with_attr("id", fmt_uuid(&h.id))
                    .with_attr("enabled", one_zero(h.enabled)),
            );
        }
    }

    let sfs = g.push(Element::new("SharedFolders"));
    for f in &c.shared_folders {
        let fe = sfs.push(Element::new("SharedFolder"));
        fe.set_attr("name", f.name.clone());
        fe.set_attr("hostPath", f.host_path.clone());
        fe.set_attr("writable", crate::attr::b(f.writable));
        fe.set_attr("autoMount", crate::attr::b(f.auto_mount));
        if !f.auto_mount_point.is_empty() {
            fe.set_attr("autoMountPoint", f.auto_mount_point.clone());
        }
        if let Some(p) = f.symlink_policy {
            fe.set_attr("symlinkPolicy", p.as_str());
        }
    }

    let p = &c.system_properties;
    let sp = g.push(Element::new("SystemProperties"));
    for (k, v) in [
        ("defaultMachineFolder", &p.default_machine_folder),
        ("LoggingLevel", &p.logging_level),
        ("defaultHardDiskFormat", &p.default_hard_disk_format),
        ("VRDEAuthLibrary", &p.vrde_auth_library),
        ("webServiceAuthLibrary", &p.web_service_auth_library),
        ("defaultVRDEExtPack", &p.default_vrde_ext_pack),
        ("defaultCryptoExtPack", &p.default_crypto_ext_pack),
    ] {
        if !v.is_empty() {
            sp.set_attr(k, v.clone());
        }
    }
    sp.set_attr("LogHistoryCount", p.log_history_count.to_string());
    for (k, v) in [("autostartDatabasePath", &p.autostart_database_path), ("defaultFrontend", &p.default_frontend), ("proxyUrl", &p.proxy_url)] {
        if !v.is_empty() {
            sp.set_attr(k, v.clone());
        }
    }
    sp.set_attr("proxyMode", p.proxy_mode.to_string());
    if sv < V::V1_20 {
        sp.set_attr("exclusiveHwVirt", crate::attr::b(p.exclusive_hw_virt));
    }
    if !p.language_id.is_empty() {
        sp.set_attr("LanguageId", p.language_id.clone());
    }
    if sv >= V::V1_20 {
        g.push(Element::new("PlatformProperties").with_attr("exclusiveHwVirt", crate::attr::b(p.exclusive_hw_virt)));
    }

    build_usb_filters(g.push(Element::new("USBDeviceFilters")), &c.usb_device_filters, true);
    g
}

fn forwards(parent: &mut Element, name: &str, rules: &[PortForward]) {
    if !rules.is_empty() {
        build_forwards(parent.push(Element::new(name)), rules);
    }
}

fn dhcp_config_is_empty(c: &DhcpConfig) -> bool {
    c.options.is_empty()
        && c.min_lease_secs == 0
        && c.default_lease_secs == 0
        && c.max_lease_secs == 0
        && c.forced_options.is_empty()
        && c.suppressed_options.is_empty()
}

fn build_dhcp_options(e: &mut Element, c: &DhcpConfig) {
    for (k, v) in [("secMinLeaseTime", c.min_lease_secs), ("secDefaultLeaseTime", c.default_lease_secs), ("secMaxLeaseTime", c.max_lease_secs)] {
        if v > 0 {
            e.set_attr(k, v.to_string());
        }
    }
    if !c.forced_options.is_empty() {
        e.set_attr("forcedOptions", c.forced_options.clone());
    }
    if !c.suppressed_options.is_empty() {
        e.set_attr("suppressedOptions", c.suppressed_options.clone());
    }
    for (num, o) in &c.options {
        let oe = e.push(Element::new("Option").with_attr("name", num.to_string()).with_attr("value", o.value.clone()));
        if o.encoding != DhcpOptionEncoding::Normal {
            oe.set_attr("encoding", "1");
        }
    }
}
