// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! SOAP end to end: DHCP servers and their configs, NAT networks with
//! events, host-only interfaces and networks, IMedium mergeTo and reset,
//! autostart in the model.

mod common;

use std::sync::Arc;

use common::*;
use oxy_svc::core::network::FakeHostNet;

const E_INVALIDARG: i64 = 0x8007_0057u32 as i32 as i64;
const E_ACCESSDENIED: i64 = 0x8007_0005u32 as i32 as i64;
const VBOX_E_OBJECT_NOT_FOUND: i64 = 0x80BB_0001u32 as i32 as i64;
const VBOX_E_INVALID_OBJECT_STATE: i64 = 0x80BB_0007u32 as i32 as i64;
const VBOX_E_NOT_SUPPORTED: i64 = 0x80BB_0009u32 as i32 as i64;

fn net_env() -> (Env, Arc<FakeHostNet>) {
    let env = start();
    let h = Arc::new(FakeHostNet::new());
    env.core.set_host_net(h.clone());
    (env, h)
}

#[test]
fn dhcp_servers_and_configs() {
    let (env, _) = net_env();
    let vbox = env.logon();
    let srv = ret(&env.call("IVirtualBox_createDHCPServer", &[("_this", &vbox), ("name", "lab")]));
    let f = env.try_call("IVirtualBox_createDHCPServer", &[("_this", &vbox), ("name", "lab")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    assert_eq!(env.get(&srv, "IDHCPServer_getNetworkName"), "lab");
    assert_eq!(env.get(&srv, "IDHCPServer_getEnabled"), "false");
    let f = env
        .try_call("IDHCPServer_setConfiguration", &[("_this", &srv), ("IPAddress", "10.4.0.1"), ("networkMask", "255.255.255.0"), ("FromIPAddress", "10.4.0.200"), ("ToIPAddress", "10.4.0.100")])
        .unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    assert!(f.string.contains("Lower bound must be less"), "{f:?}");
    env.call("IDHCPServer_setConfiguration", &[("_this", &srv), ("IPAddress", "10.4.0.1"), ("networkMask", "255.255.255.0"), ("FromIPAddress", "10.4.0.100"), ("ToIPAddress", "10.4.0.200")]);
    env.call("IDHCPServer_setEnabled", &[("_this", &srv), ("enabled", "true")]);
    assert_eq!(env.get(&srv, "IDHCPServer_getLowerIP"), "10.4.0.100");
    assert_eq!(env.get(&srv, "IDHCPServer_getNetworkMask"), "255.255.255.0");

    // Global config.
    let g = env.get(&srv, "IDHCPServer_getGlobalConfig");
    assert_eq!(env.get(&g, "IManagedObjectRef_getInterfaceName"), "IDHCPGlobalConfig");
    assert_eq!(env.get(&g, "IDHCPConfig_getScope"), "Global");
    env.call("IDHCPConfig_setOption", &[("_this", &g), ("option", "DomainNameServers"), ("encoding", "Normal"), ("value", "1.1.1.1")]);
    let o = env.call("IDHCPConfig_getOption", &[("_this", &g), ("option", "DomainNameServers")]);
    assert_eq!((first(&o, "encoding").as_str(), ret(&o).as_str()), ("Normal", "1.1.1.1"));
    let o = env.call("IDHCPConfig_getOption", &[("_this", &g), ("option", "SubnetMask")]);
    assert_eq!(ret(&o), "255.255.255.0", "the mask shows as option 1");
    let all_opts = env.call("IDHCPConfig_getAllOptions", &[("_this", &g)]);
    assert_eq!(all(&all_opts, "options"), ["SubnetMask", "DomainNameServers"]);
    let f = env.try_call("IDHCPConfig_setOption", &[("_this", &g), ("option", "Routers"), ("encoding", "Normal"), ("value", "nope")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    env.call("IDHCPConfig_setMinLeaseTime", &[("_this", &g), ("minLeaseTime", "60")]);
    assert_eq!(env.get(&g, "IDHCPConfig_getMinLeaseTime"), "60");
    env.call("IDHCPConfig_setForcedOptions", &[("_this", &g), ("forcedOptions", "Routers"), ("forcedOptions", "DomainName")]);
    assert_eq!(all(&env.call("IDHCPConfig_getForcedOptions", &[("_this", &g)]), "returnval"), ["Routers", "DomainName"]);
    let f = env.try_call("IDHCPConfig_remove", &[("_this", &g)]).unwrap_err();
    assert_eq!(f.result_code, E_ACCESSDENIED);

    // Group config and conditions.
    let f = env.try_call("IDHCPServer_getConfig", &[("_this", &srv), ("scope", "Group"), ("name", "vms"), ("slot", "0"), ("mayAdd", "false")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);
    let grp = ret(&env.call("IDHCPServer_getConfig", &[("_this", &srv), ("scope", "Group"), ("name", "vms"), ("slot", "0"), ("mayAdd", "true")]));
    assert_eq!(env.get(&grp, "IDHCPGroupConfig_getName"), "vms");
    let cond = ret(&env.call("IDHCPGroupConfig_addCondition", &[("_this", &grp), ("inclusive", "true"), ("type", "MACWildcard"), ("value", "08:00:27:*")]));
    assert_eq!(env.get(&cond, "IDHCPGroupCondition_getValue"), "08:00:27:*");
    assert_eq!(env.get(&cond, "IDHCPGroupCondition_getType"), "MACWildcard");
    env.call("IDHCPGroupCondition_setInclusive", &[("_this", &cond), ("inclusive", "false")]);
    assert_eq!(env.get(&cond, "IDHCPGroupCondition_getInclusive"), "false");
    assert_eq!(all(&env.call("IDHCPGroupConfig_getConditions", &[("_this", &grp)]), "returnval").len(), 1);
    let f = env.try_call("IDHCPGroupConfig_addCondition", &[("_this", &grp), ("inclusive", "true"), ("type", "MAC"), ("value", "bogus")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    env.call("IDHCPGroupConfig_removeAllConditions", &[("_this", &grp)]);
    assert!(all(&env.call("IDHCPServer_getGroupConfigs", &[("_this", &srv)]), "returnval").len() == 1);

    // Individual config by MAC.
    let ind = ret(&env.call("IDHCPServer_getConfig", &[("_this", &srv), ("scope", "MAC"), ("name", "08:00:27:aa:bb:cc"), ("slot", "0"), ("mayAdd", "true")]));
    assert_eq!(env.get(&ind, "IDHCPConfig_getScope"), "MAC");
    env.call("IDHCPIndividualConfig_setFixedAddress", &[("_this", &ind), ("fixedAddress", "10.4.0.50")]);
    assert_eq!(env.get(&ind, "IDHCPIndividualConfig_getFixedAddress"), "10.4.0.50");
    assert_eq!(env.get(&ind, "IDHCPIndividualConfig_getMACAddress"), "08:00:27:aa:bb:cc");
    assert_eq!(all(&env.call("IDHCPServer_getIndividualConfigs", &[("_this", &srv)]), "returnval").len(), 1);
    let f = env.try_call("IDHCPServer_getConfig", &[("_this", &srv), ("scope", "Global"), ("name", ""), ("slot", "1"), ("mayAdd", "false")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);

    // Service and lookup.
    env.call("IDHCPServer_start", &[("_this", &srv), ("trunkName", ""), ("trunkType", "whatever")]);
    assert!(env.core.dhcp_server_running("lab"));
    env.call("IDHCPServer_restart", &[("_this", &srv)]);
    env.call("IDHCPServer_stop", &[("_this", &srv)]);
    assert!(!env.core.dhcp_server_running("lab"));
    let f = env.try_call("IDHCPServer_findLeaseByMAC", &[("_this", &srv), ("mac", "08:00:27:aa:bb:cc"), ("type", "0")]).unwrap_err();
    assert_ne!(f.result_code, 0);
    let found = ret(&env.call("IVirtualBox_findDHCPServerByNetworkName", &[("_this", &vbox), ("name", "lab")]));
    assert_eq!(env.get(&found, "IDHCPServer_getIPAddress"), "10.4.0.1");
    assert_eq!(all(&env.call("IVirtualBox_getDHCPServers", &[("_this", &vbox)]), "returnval").len(), 1);
    assert_eq!(env.core.find_dhcp_server("lab").unwrap().hosts[0].fixed_address, "10.4.0.50", "saved in the global config");
    env.call("IVirtualBox_removeDHCPServer", &[("_this", &vbox), ("server", &found)]);
    assert!(all(&env.call("IVirtualBox_getDHCPServers", &[("_this", &vbox)]), "returnval").is_empty());
    let f = env.try_call("IVirtualBox_findDHCPServerByNetworkName", &[("_this", &vbox), ("name", "lab")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
}

#[test]
fn nat_networks_with_events() {
    let (env, _) = net_env();
    let vbox = env.logon();
    let es = env.get(&vbox, "IVirtualBox_getEventSource");
    let l = env.get(&es, "IEventSource_createListener");
    env.call(
        "IEventSource_registerListener",
        &[
            ("_this", &es),
            ("listener", &l),
            ("interesting", "OnNATNetworkCreationDeletion"),
            ("interesting", "OnNATNetworkPortForward"),
            ("interesting", "OnNATNetworkStartStop"),
            ("interesting", "OnNATNetworkSetting"),
            ("active", "false"),
        ],
    );
    let next = |ty: &str| -> String {
        for _ in 0..20 {
            let e = ret(&env.call("IEventSource_getEvent", &[("_this", &es), ("listener", &l), ("timeout", "2000")]));
            assert!(!e.is_empty(), "no {ty} event");
            if env.get(&e, "IEvent_getType") == ty {
                return e;
            }
        }
        panic!("no {ty} event");
    };

    let n = ret(&env.call("IVirtualBox_createNATNetwork", &[("_this", &vbox), ("networkName", "nn")]));
    let e = next("OnNATNetworkCreationDeletion");
    assert_eq!(env.get(&e, "INATNetworkChangedEvent_getNetworkName"), "nn");
    assert_eq!(env.get(&e, "INATNetworkCreationDeletionEvent_getCreationEvent"), "true");
    assert_eq!(env.get(&n, "INATNetwork_getNetwork"), "10.0.2.0/24");
    assert_eq!(env.get(&n, "INATNetwork_getGateway"), "10.0.2.1");
    assert_eq!(env.get(&n, "INATNetwork_getNeedDhcpServer"), "true");
    assert_eq!(all(&env.call("INATNetwork_getLocalMappings", &[("_this", &n)]), "returnval"), ["127.0.0.1=2"]);
    let f = env.try_call("INATNetwork_setNetwork", &[("_this", &n), ("network", "10.0.9.1/24")]).unwrap_err();
    assert!(f.string.contains("longer than the specified prefix"), "{f:?}");
    env.call("INATNetwork_setNetwork", &[("_this", &n), ("network", "10.0.9.0/24")]);
    let e = next("OnNATNetworkSetting");
    assert_eq!(env.get(&e, "INATNetworkSettingEvent_getNetwork"), "10.0.9.0/24");
    assert_eq!(env.get(&e, "INATNetworkSettingEvent_getGateway"), "10.0.9.1");

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    env.call(
        "INATNetwork_addPortForwardRule",
        &[("_this", &n), ("isIpv6", "false"), ("ruleName", "ssh"), ("proto", "TCP"), ("hostIP", "127.0.0.1"), ("hostPort", &port), ("guestIP", "10.0.9.15"), ("guestPort", "22")],
    );
    let e = next("OnNATNetworkPortForward");
    assert_eq!(env.get(&e, "INATNetworkPortForwardEvent_getCreate"), "true");
    assert_eq!(env.get(&e, "INATNetworkPortForwardEvent_getHostPort"), port);
    assert_eq!(all(&env.call("INATNetwork_getPortForwardRules4", &[("_this", &n)]), "returnval"), [format!("ssh:tcp:[127.0.0.1]:{port}:[10.0.9.15]:22")]);
    let f = env
        .try_call(
            "INATNetwork_addPortForwardRule",
            &[("_this", &n), ("isIpv6", "false"), ("ruleName", "ssh"), ("proto", "UDP"), ("hostIP", ""), ("hostPort", "1"), ("guestIP", ""), ("guestPort", "1")],
        )
        .unwrap_err();
    assert!(f.string.contains("A NAT rule of this name already exists"), "{f:?}");
    env.call("INATNetwork_addLocalMapping", &[("_this", &n), ("hostid", "127.0.0.5"), ("offset", "9")]);
    assert_eq!(all(&env.call("INATNetwork_getLocalMappings", &[("_this", &n)]), "returnval").len(), 2);
    env.call("INATNetwork_setIPv6Prefix", &[("_this", &n), ("IPv6Prefix", "fd00:9::/64")]);
    env.call("INATNetwork_setIPv6Enabled", &[("_this", &n), ("IPv6Enabled", "true")]);
    assert_eq!(env.get(&n, "INATNetwork_getIPv6Prefix"), "fd00:9::/64");

    env.call("INATNetwork_start", &[("_this", &n)]);
    let e = next("OnNATNetworkStartStop");
    assert_eq!(env.get(&e, "INATNetworkStartStopEvent_getStartEvent"), "true");
    assert!(env.core.nat_network_running("nn") && env.core.dhcp_server_running("nn"));
    let f = env.try_call("INATNetwork_setNetwork", &[("_this", &n), ("network", "10.0.8.0/24")]).unwrap_err();
    assert!(f.string.contains("while NATNetwork instance is running"), "{f:?}");
    let nets = env.oxy.run(&["net", "ls"]).unwrap().to_string();
    assert!(nets.contains(&oxy_svc::core::network::engine_net_name("nn")), "the engine network exists: {nets}");
    env.call("INATNetwork_removePortForwardRule", &[("_this", &n), ("isIpv6", "false"), ("ruleName", "ssh")]);
    assert_eq!(env.get(&next("OnNATNetworkPortForward"), "INATNetworkPortForwardEvent_getCreate"), "false");
    env.call("INATNetwork_stop", &[("_this", &n)]);
    assert_eq!(env.get(&next("OnNATNetworkStartStop"), "INATNetworkStartStopEvent_getStartEvent"), "false");

    env.call("INATNetwork_setNetworkName", &[("_this", &n), ("networkName", "renamed")]);
    assert_eq!(env.get(&n, "INATNetwork_getNetworkName"), "renamed");
    let found = ret(&env.call("IVirtualBox_findNATNetworkByName", &[("_this", &vbox), ("networkName", "renamed")]));
    assert_eq!(all(&env.call("IVirtualBox_getNATNetworks", &[("_this", &vbox)]), "returnval").len(), 1);
    env.call("IVirtualBox_removeNATNetwork", &[("_this", &vbox), ("network", &found)]);
    let e = next("OnNATNetworkCreationDeletion");
    assert_eq!(env.get(&e, "INATNetworkCreationDeletionEvent_getCreationEvent"), "false");
    let f = env.try_call("IVirtualBox_findNATNetworkByName", &[("_this", &vbox), ("networkName", "renamed")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
}

#[test]
fn host_only_interfaces_and_networks() {
    let (env, host) = net_env();
    let vbox = env.logon();
    let h = env.get(&vbox, "IVirtualBox_getHost");
    let r = env.call("IHost_createHostOnlyNetworkInterface", &[("_this", &h)]);
    env.wait(&ret(&r));
    let iface = first(&r, "hostInterface");
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getName"), "vboxnet0");
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getInterfaceType"), "HostOnly");
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getIPAddress"), "192.168.56.1");
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getNetworkName"), "HostInterfaceNetworking-vboxnet0");
    env.call("IHostNetworkInterface_enableStaticIPConfig", &[("_this", &iface), ("IPAddress", "192.168.60.1"), ("networkMask", "255.255.255.0")]);
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getIPAddress"), "192.168.60.1");
    env.call("IHostNetworkInterface_enableStaticIPConfigV6", &[("_this", &iface), ("IPV6Address", "fd00::1"), ("IPV6NetworkMaskPrefixLength", "64")]);
    assert_eq!(env.get(&iface, "IHostNetworkInterface_getIPV6Address"), "fd00::1");
    let bridged = all(&env.call("IHost_findHostNetworkInterfacesOfType", &[("_this", &h), ("type", "Bridged")]), "returnval");
    assert_eq!(bridged.iter().map(|b| env.get(b, "IHostNetworkInterface_getName")).collect::<Vec<_>>(), ["eth0"]);

    // The privileged step denied: E_ACCESSDENIED, and a failed progress for create.
    host.deny_privileged(true);
    let f = env.try_call("IHostNetworkInterface_enableStaticIPConfig", &[("_this", &iface), ("IPAddress", "192.168.61.1"), ("networkMask", "")]).unwrap_err();
    assert_eq!(f.result_code, E_ACCESSDENIED);
    let r = env.call("IHost_createHostOnlyNetworkInterface", &[("_this", &h)]);
    let p = ret(&r);
    env.call("IProgress_waitForCompletion", &[("_this", &p), ("timeout", "5000")]);
    assert_ne!(env.get(&p, "IProgress_getResultCode"), "0");
    let info = env.get(&p, "IProgress_getErrorInfo");
    assert!(env.get(&info, "IVirtualBoxErrorInfo_getText").contains("Check permissions!"));
    assert_eq!(first(&r, "hostInterface"), "");
    host.deny_privileged(false);

    let id = env.get(&iface, "IHostNetworkInterface_getId");
    env.wait(&ret(&env.call("IHost_removeHostOnlyNetworkInterface", &[("_this", &h), ("id", &id)])));
    assert!(host.interface("vboxnet0").is_none());
    let f = env.try_call("IHost_removeHostOnlyNetworkInterface", &[("_this", &h), ("id", &id)]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);

    // VirtualBox 7 host-only networks.
    let n = ret(&env.call("IVirtualBox_createHostOnlyNetwork", &[("_this", &vbox), ("networkName", "hon")]));
    assert_eq!(env.get(&n, "IHostOnlyNetwork_getLowerIP"), "192.168.56.1");
    assert_eq!(env.get(&n, "IHostOnlyNetwork_getHostIP"), "192.168.56.1");
    env.call("IHostOnlyNetwork_setUpperIP", &[("_this", &n), ("upperIP", "192.168.56.100")]);
    let f = env.try_call("IHostOnlyNetwork_setUpperIP", &[("_this", &n), ("upperIP", "10.0.0.1")]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    let id = env.get(&n, "IHostOnlyNetwork_getId");
    let by_id = ret(&env.call("IVirtualBox_findHostOnlyNetworkById", &[("_this", &vbox), ("id", &id)]));
    assert_eq!(env.get(&by_id, "IHostOnlyNetwork_getUpperIP"), "192.168.56.100");
    let by_name = ret(&env.call("IVirtualBox_findHostOnlyNetworkByName", &[("_this", &vbox), ("networkName", "hon")]));
    assert_eq!(all(&env.call("IVirtualBox_getHostOnlyNetworks", &[("_this", &vbox)]), "returnval").len(), 1);
    env.call("IVirtualBox_removeHostOnlyNetwork", &[("_this", &vbox), ("network", &by_name)]);
    let f = env.try_call("IVirtualBox_findHostOnlyNetworkByName", &[("_this", &vbox), ("networkName", "hon")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);
}

/// Differencing media outside snapshots are the engine's layers: made over
/// a parent, reset and merged into the parent. A parent merged into its
/// child is refused, as the engine merges layers downwards only.
#[test]
fn medium_merge_to_and_reset() {
    let env = start();
    let vbox = env.logon();
    let c = &env.core;
    c.create_medium(&env.dir.path().join("b.vdi"), Some("VDI"), 4 << 20, oxy_svc::core::Variant::Dynamic).unwrap();
    c.create_medium(&env.dir.path().join("o.vdi"), Some("VDI"), 1 << 20, oxy_svc::core::Variant::Dynamic).unwrap();
    let open = |p: &str| ret(&env.call("IVirtualBox_openMedium", &[("_this", &vbox), ("location", env.dir.path().join(p).to_str().unwrap()), ("deviceType", "HardDisk"), ("accessMode", "ReadWrite"), ("forceNewUuid", "false")]));
    let (rb, ro) = (open("b.vdi"), open("o.vdi"));
    let f = env.try_call("IMedium_mergeTo", &[("_this", &rb), ("target", &ro)]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_INVALID_OBJECT_STATE);
    assert!(f.string.contains("are unrelated"), "{f:?}");
    let f = env.try_call("IMedium_reset", &[("_this", &rb)]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_NOT_SUPPORTED);
    assert!(f.string.contains("is not differencing"), "{f:?}");
    let base = c.find_medium(env.dir.path().join("b.vdi").to_str().unwrap(), None).unwrap();
    let d = c.create_diff_medium(&base, &env.dir.path().join("d.vdi"), None).unwrap();
    let rd = open("d.vdi");
    assert_eq!(env.get(&env.get(&rd, "IMedium_getParent"), "IMedium_getId"), base.to_string());
    env.wait(&ret(&env.call("IMedium_reset", &[("_this", &rd)])));
    let f = env.try_call("IMedium_mergeTo", &[("_this", &rb), ("target", &rd)]);
    match f {
        Ok(p) => {
            let p = ret(&p);
            env.call("IProgress_waitForCompletion", &[("_this", &p), ("timeout", "-1")]);
            assert_eq!(env.get(&p, "IProgress_getResultCode"), (VBOX_E_NOT_SUPPORTED as i32).to_string());
        }
        Err(f) => assert_eq!(f.result_code, VBOX_E_NOT_SUPPORTED),
    }
    env.wait(&ret(&env.call("IMedium_mergeTo", &[("_this", &rd), ("target", &rb)])));
    assert!(!env.dir.path().join("d.vdi").exists());
    assert!(c.medium_info(&d).is_err());
    assert!(c.medium_info(&base).unwrap().children.is_empty());
}

#[test]
fn autostart_lives_in_the_model() {
    let env = start();
    let vbox = env.logon();
    let m = ret(&env.call(
        "IVirtualBox_createMachine",
        &[("_this", &vbox), ("settingsFile", ""), ("name", "auto"), ("platform", "x86"), ("osTypeId", "Ubuntu_64"), ("flags", ""), ("cipher", ""), ("passwordId", ""), ("password", "")],
    ));
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &m)]);
    let id: vbox_model::Uuid = env.get(&m, "IMachine_getId").parse().unwrap();

    // Legacy extra data is read, then migrated by the next save.
    env.core.modify_machine(&id, |mm| {
        mm.extra_data.insert(oxy_svc::impls::machine::AUTOSTART_DELAY_KEY.into(), "7".into());
        Ok(())
    })
    .unwrap();
    let mm = env.core.machine_info(&id).unwrap().machine;
    assert!(mm.extra_data.is_empty(), "migrated on save");
    assert_eq!(mm.autostart.delay, 7);
    assert_eq!(env.get(&m, "IMachine_getAutostartDelay"), "7");

    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    let sm = env.get(&s, "ISession_getMachine");
    env.call("IMachine_setAutostartEnabled", &[("_this", &sm), ("autostartEnabled", "true")]);
    env.call("IMachine_setAutostartDelay", &[("_this", &sm), ("autostartDelay", "15")]);
    env.call("IMachine_setAutostopType", &[("_this", &sm), ("autostopType", "AcpiShutdown")]);
    env.call("IMachine_saveSettings", &[("_this", &sm)]);
    env.call("ISession_unlockMachine", &[("_this", &s)]);
    let a = env.core.machine_info(&id).unwrap().machine.autostart;
    assert_eq!((a.enabled, a.delay, a.autostop), (true, 15, vbox_model::machine::AutostopType::AcpiShutdown));
    let file = std::fs::read_to_string(env.get(&m, "IMachine_getSettingsFilePath")).unwrap();
    assert!(file.contains(r#"<Autostart enabled="true" delay="15" autostop="AcpiShutdown"/>"#), "{file}");
    assert_eq!(env.get(&m, "IMachine_getAutostopType"), "AcpiShutdown");
}
