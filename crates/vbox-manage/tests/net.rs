// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::net::*;
use vbox_manage::error::{ExitCode, Piece, RenderCtx, Stream};
use vbox_manage::values::Mac;
use vbox_manage::{CliError, Command, parse};

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn ok(a: &[&str]) -> Command {
    match parse(&argv(a)) {
        Ok(i) => i.command,
        Err(e) => panic!("{a:?} failed: {}", e.render_plain()),
    }
}

fn early(a: &[&str]) -> CliError {
    match parse(&argv(a)) {
        Err(e) => e,
        Ok(i) => panic!("expected early exit for {a:?}, got {i:?}"),
    }
}

fn render(e: &CliError) -> (String, String) {
    let r = e.render(&mut RenderCtx::default());
    (r.stdout, r.stderr)
}

/// Exit code and stderr of a failing invocation; stdout must be empty.
fn fail(a: &[&str]) -> (ExitCode, String) {
    let e = early(a);
    let (out, err) = render(&e);
    assert_eq!(out, "", "{a:?}");
    (e.code, err)
}

/// The first error line of a failing invocation.
fn first_error(a: &[&str]) -> (ExitCode, String) {
    let (code, err) = fail(a);
    let line = err.lines().find(|l| l.starts_with("VBoxManage: error: ")).unwrap_or("").to_string();
    (code, line["VBoxManage: error: ".len().min(line.len())..].to_string())
}

fn help(a: &[&str]) -> String {
    let e = early(a);
    assert_eq!(e.code, ExitCode::Success, "{a:?}");
    let (out, err) = render(&e);
    assert_eq!(err, "");
    out
}

const LOGO: &str = "Oracle VirtualBox Command Line Management Interface Version 7.2.97\nCopyright (C) 2005-2026 Oracle and/or its affiliates\n\n";

const NATNET_ADD_USAGE: &str = "Usage:

  VBoxManage natnetwork add <name> [--disable | --enable] <--network=network>
      [--dhcp=on|off] [--ipv6=on|off] [--loopback-4=rule] [--loopback-6=rule]
      [--port-forward-4=rule] [--port-forward-6=rule]
";

fn natnet(a: &[&str]) -> NatNetwork {
    match ok(a) {
        Command::NatNetwork(n) => n,
        c => panic!("{c:?}"),
    }
}

fn rule(name: &str, proto: PortForwardProto, hip: &str, hport: u16, gip: &str, gport: u16) -> PortForwardRule {
    PortForwardRule {
        ipv6: false,
        name: name.into(),
        proto,
        host_ip: hip.into(),
        host_port: hport,
        guest_ip: gip.into(),
        guest_port: gport,
    }
}

#[test]
fn natnetwork_real_world() {
    let n = natnet(&["natnetwork", "add", "--netname", "natnet1", "--network", "10.0.2.0/24", "--enable", "--dhcp", "on"]);
    let NatNetworkSub::Add(c) = &n.sub else { panic!("{n:?}") };
    assert_eq!(c.name, "natnet1");
    assert_eq!(c.network.as_deref(), Some("10.0.2.0/24"));
    assert_eq!((c.enable, c.dhcp), (Some(true), Some(true)));
    assert_eq!(
        n.pre_output,
        vec![(
            Stream::Stderr,
            Piece::Warning(
                "The --netname option is deprecated and will be removed in a future version. Specify the NAT network name immediately after the command instead.".into()
            )
        )]
    );

    let n = natnet(&["natnetwork", "modify", "--netname", "natnet1", "--port-forward-4", "ssh:tcp:[]:1022:[10.0.2.15]:22"]);
    let NatNetworkSub::Modify(c) = &n.sub else { panic!() };
    assert_eq!(c.port_forward_add, vec![rule("ssh", PortForwardProto::Tcp, "", 1022, "10.0.2.15", 22)]);

    let n = natnet(&["natnetwork", "modify", "--netname", "natnet1", "--port-forward-4", "delete", "ssh"]);
    let NatNetworkSub::Modify(c) = &n.sub else { panic!() };
    assert_eq!(c.port_forward_delete, vec![PortForwardDelete { ipv6: false, name: "ssh".into() }]);

    assert_eq!(natnet(&["natnetwork", "list"]).sub, NatNetworkSub::List { filter: None });
    assert_eq!(natnet(&["natnetwork", "list", "nat*"]).sub, NatNetworkSub::List { filter: Some("nat*".into()) });
    assert_eq!(natnet(&["natnetwork", "start", "--netname", "natnet1"]).sub, NatNetworkSub::Start { name: "natnet1".into() });
    let n = natnet(&["natnetwork", "stop", "natnet1"]);
    assert_eq!(n.sub, NatNetworkSub::Stop { name: "natnet1".into() });
    assert!(n.pre_output.is_empty());
    assert_eq!(natnet(&["natnetwork", "remove", "natnet1"]).sub, NatNetworkSub::Remove { name: "natnet1".into() });
    assert_eq!(
        natnet(&["natnetwork", "log", "-f", "natnet1"]).sub,
        NatNetworkSub::Log { name: "natnet1".into(), follow: true }
    );
}

#[test]
fn natnetwork_options_and_aliases() {
    let n = natnet(&[
        "natnetwork", "modify", "nn", "--ipv4-prefix=192.168.15.0/24", "--ipv6-enable", "yes", "--ipv6-prefix",
        "fd17::/64", "--ipv6-default=off", "--disable", "--port-forward-6", "web:UDP:[::1]:8080:[fd17::2]:80",
        "--loopback-4", "127.0.0.1=10", "--loopback-6", "delete", "--loopback-4", "delete", "127.0.0.2",
    ]);
    assert!(n.pre_output.is_empty());
    let NatNetworkSub::Modify(c) = n.sub else { panic!() };
    assert_eq!(c.name, "nn");
    assert_eq!(c.network.as_deref(), Some("192.168.15.0/24"));
    assert_eq!((c.ipv6, c.ipv6_default, c.enable), (Some(true), Some(false), Some(false)));
    assert_eq!(c.ipv6_prefix.as_deref(), Some("fd17::/64"));
    let mut r = rule("web", PortForwardProto::Udp, "::1", 8080, "fd17::2", 80);
    r.ipv6 = true;
    assert_eq!(c.port_forward_add, vec![r]);
    assert_eq!(c.loopback4_add, vec![LoopbackMapping { address: "127.0.0.1".into(), offset: 10 }]);
    assert_eq!(c.loopback4_delete, vec!["127.0.0.2".to_string()]);
    assert_eq!(c.loopback6, Loopback6::Delete);
    let NatNetworkSub::Modify(c) = natnet(&["natnetwork", "modify", "nn", "--ipv6", "1", "--loopback-6", "5"]).sub else {
        panic!()
    };
    assert_eq!((c.ipv6, c.loopback6), (Some(true), Loopback6::Set("5".into())));

    // Deleting a loopback on add reports a syntax error but carries on.
    let n = natnet(&["natnetwork", "add", "nn", "--network", "10.0.0.0/8", "--loopback-6", "delete"]);
    assert!(matches!(&n.pre_output[..], [(Stream::Stderr, Piece::SyntaxError { msg, .. })] if msg == "loopback couldn't be deleted on modified\n"));
}

#[test]
fn port_forward_rules() {
    let p = |s: &str| parse_port_forward(s, false);
    assert_eq!(p("ssh:tcp:[]:1022:[10.0.2.15]:22"), Some(rule("ssh", PortForwardProto::Tcp, "", 1022, "10.0.2.15", 22)));
    assert_eq!(p(":tcp:[1.2.3.4]:80:[10.0.2.15]:8080"), Some(rule("", PortForwardProto::Tcp, "1.2.3.4", 80, "10.0.2.15", 8080)));
    assert_eq!(p("x:udp:[]:0x10:[10.0.2.15]:22"), Some(rule("x", PortForwardProto::Udp, "", 16, "10.0.2.15", 22)));
    for bad in [
        "ssh:tcp:[]:22",
        "ssh:icmp:[]:1022:[10.0.2.15]:22",
        "ssh:tcp:[]:0:[10.0.2.15]:22",
        "ssh:tcp:[]:1022:[]:22",
        "ssh:tcp:1.2.3.4:1022:[10.0.2.15]:22",
        "ssh:tcp:[]:70000:[10.0.2.15]:22",
        "ssh:tcp:[]:22x:[10.0.2.15]:22",
        "short",
    ] {
        assert_eq!(p(bad), None, "{bad}");
    }
    assert_eq!(p(&format!("{}:tcp:[]:1:[a]:2", "n".repeat(64))), None);
    assert!(p(&format!("{}:tcp:[]:1:[a]:2", "n".repeat(63))).is_some());
}

#[test]
fn natnetwork_errors() {
    let (code, err) = fail(&["natnetwork", "add", "--network", "10.0.2.0/24"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(err, format!("{LOGO}VBoxManage: error: Missing NAT network name\n\n{NATNET_ADD_USAGE}"));

    let (code, err) = fail(&["natnetwork", "add", "natnet1"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(err, format!("{LOGO}VBoxManage: error: Argument --network missing\n\n{NATNET_ADD_USAGE}"));

    // The deprecation warning still comes first.
    let (_, err) = fail(&["natnetwork", "add", "--netname", "n1"]);
    assert!(err.starts_with("VBoxManage: warning: The --netname option is deprecated"), "{err}");
    assert!(err.contains("VBoxManage: error: Argument --network missing\n"));

    assert_eq!(first_error(&["natnetwork", "add"]), (ExitCode::Syntax, "Missing NAT network name".into()));
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--port-forward-4", "bad:tcp"]),
        (ExitCode::Syntax, "Invalid port-forward rule bad:tcp".into())
    );
    assert_eq!(
        first_error(&["natnetwork", "add", "n", "--port-forward-4", "delete", "ssh"]),
        (ExitCode::Syntax, "Port-forward could be deleted on modify".into())
    );
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--port-forward-4", "delete"]),
        (ExitCode::Syntax, "Not enough par\u{430}meters".into())
    );
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--dhcp", "on", "--dhcp", "off"]),
        (ExitCode::Syntax, "You can specify --dhcp only once.".into())
    );
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--enable", "--disable"]),
        (ExitCode::Syntax, "You can specify either --enable or --disable once.".into())
    );
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--netname", "m"]),
        (ExitCode::Syntax, "You can specify the NAT network name only once.".into())
    );
    assert_eq!(first_error(&["natnetwork", "modify", "n", "--dhcp", "maybe"]), (ExitCode::Syntax, "Unknown option: maybe".into()));
    assert_eq!(
        first_error(&["natnetwork", "modify", "n", "--loopback-4", "127.0.0.1"]),
        (ExitCode::Syntax, "Invalid loopback string".into())
    );
    // remove/start/stop only know --netname.
    assert_eq!(first_error(&["natnetwork", "start", "n", "--enable"]), (ExitCode::Syntax, "Unknown option: --enable".into()));
    let (code, err) = fail(&["natnetwork", "remove", "n", "extra"]);
    assert_eq!(code, ExitCode::Syntax);
    assert!(err.contains("VBoxManage: error: Too many parameters\n"));
    assert_eq!(first_error(&["natnetwork", "bogus"]), (ExitCode::Syntax, "Invalid parameter 'bogus'".into()));
    assert_eq!(first_error(&["natnetwork", "--help"]), (ExitCode::Syntax, "Invalid parameter '--help'".into()));
    assert_eq!(first_error(&["natnetwork", "log"]), (ExitCode::Syntax, "Missing NAT network name".into()));
    assert_eq!(first_error(&["natnetwork", "log", "a", "b"]), (ExitCode::Syntax, "Too many parameters".into()));
    assert_eq!(first_error(&["natnetwork", "log", "-f", "-f", "a"]), (ExitCode::Syntax, "You can specify -f only once.".into()));
}

fn hoif(a: &[&str]) -> HostOnlyIf {
    match ok(a) {
        Command::HostOnlyIf(h) => h,
        c => panic!("{c:?}"),
    }
}

#[test]
fn hostonlyif_real_world() {
    assert_eq!(hoif(&["hostonlyif", "create"]).sub, HostOnlyIfSub::Create { machine_readable: false });
    assert_eq!(hoif(&["hostonlyif", "create", "--machinereadable"]).sub, HostOnlyIfSub::Create { machine_readable: true });
    let ip = |name: &str, config: IpConfig| HostOnlyIfSub::IpConfig { name: Some(name.into()), config };
    assert_eq!(
        hoif(&["hostonlyif", "ipconfig", "vboxnet0", "--ip", "192.168.56.1", "--netmask", "255.255.255.0"]).sub,
        ip("vboxnet0", IpConfig::V4 { ip: "192.168.56.1".into(), netmask: Some("255.255.255.0".into()) })
    );
    assert_eq!(
        hoif(&["hostonlyif", "ipconfig", "vboxnet0", "--ipv6", "fde4:8dba:82e1::1", "--netmasklengthv6", "64"]).sub,
        ip("vboxnet0", IpConfig::V6 { ip: "fde4:8dba:82e1::1".into(), prefix_len: Some(64) })
    );
    assert_eq!(hoif(&["hostonlyif", "ipconfig", "vboxnet1", "--dhcp"]).sub, ip("vboxnet1", IpConfig::Dhcp));
    assert_eq!(
        hoif(&["hostonlyif", "ipconfig", "-ip", "10.0.0.1", "vboxnet2"]).sub,
        ip("vboxnet2", IpConfig::V4 { ip: "10.0.0.1".into(), netmask: None })
    );
    assert_eq!(hoif(&["hostonlyif", "ipconfig", "vboxnet1", "-dhcp"]).sub, ip("vboxnet1", IpConfig::Dhcp));
    assert_eq!(hoif(&["hostonlyif", "remove", "vboxnet0"]).sub, HostOnlyIfSub::Remove { name: "vboxnet0".into() });

    let h = hoif(&["hostonlyif", "ipconfig", "vboxnet0", "--ip", "1.1.1.1", "--ip", "1.1.1.2"]);
    assert_eq!(h.sub, ip("vboxnet0", IpConfig::V4 { ip: "1.1.1.2".into(), netmask: None }));
    assert_eq!(h.pre_output, vec![(Stream::Stderr, Piece::Warning("The --ip option is specified more than once".into()))]);
}

#[test]
fn hostonlyif_errors() {
    let (code, err) = fail(&["hostonlyif", "bogus"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(
        err,
        format!(
            "{LOGO}VBoxManage: error: Unknown sub-command 'bogus'\n\nUsage - Manage host-only network interfaces:\n\n  VBoxManage hostonlyif ipconfig <ifname> [--dhcp | --ip=IPv4-address\n      --netmask=IPv4-netmask | --ipv6=IPv6-address --netmasklengthv6=length]\n\n  VBoxManage hostonlyif create\n\n  VBoxManage hostonlyif remove <ifname>\n"
        )
    );
    assert_eq!(
        first_error(&["hostonlyif", "ipconfig", "vboxnet0", "--dhcp", "--ip", "1.2.3.4"]).1,
        "You can not use --dhcp with static ip configuration parameters: --ip, --netmask, --ipv6 and --netmasklengthv6."
    );
    assert_eq!(
        first_error(&["hostonlyif", "ipconfig", "vboxnet0", "--ip", "1.2.3.4", "--ipv6", "::1"]).1,
        "You can not use ipv4 configuration (--ip and --netmask) with ipv6 (--ipv6 and --netmasklengthv6) simultaneously."
    );
    assert_eq!(
        first_error(&["hostonlyif", "ipconfig", "vboxnet0"]),
        (ExitCode::Syntax, "Neither -dhcp nor -ip nor -ipv6 was specfified".into())
    );
    // The warning for the repeated option precedes the error.
    let (_, err) = fail(&["hostonlyif", "ipconfig", "a", "--ip", "1.1.1.1", "--ip", "1.1.1.2", "b"]);
    assert!(err.starts_with("VBoxManage: warning: The --ip option is specified more than once\n"), "{err}");
    assert!(err.contains("VBoxManage: error: Only one interface name can be specified\n"));
    assert_eq!(
        first_error(&["hostonlyif", "ipconfig", "a", "--netmasklengthv6", "300"]).1,
        "Invalid argument format: 300"
    );
    assert_eq!(first_error(&["hostonlyif", "remove"]).1, "No interface name was specified");
    assert_eq!(first_error(&["hostonlyif", "remove", "a", "b"]).1, "Only one interface name can be specified");
    assert_eq!(first_error(&["hostonlyif", "create", "x"]).1, "Invalid parameter 'x'");
    assert_eq!(first_error(&["hostonlyif", "create", "--help"]).1, "Unknown option: --help");
}

fn honet(a: &[&str]) -> HostOnlyNet {
    match ok(a) {
        Command::HostOnlyNet(h) => h,
        c => panic!("{c:?}"),
    }
}

#[test]
fn hostonlynet_real_world() {
    assert_eq!(
        honet(&[
            "hostonlynet", "add", "--name", "HostNet", "--netmask", "255.255.255.0", "--lower-ip", "192.168.56.100",
            "--upper-ip", "192.168.56.200", "--enable",
        ]),
        HostOnlyNet::Add(HostOnlyNetConfig {
            id: None,
            name: Some("HostNet".into()),
            netmask: Some("255.255.255.0".into()),
            lower_ip: Some("192.168.56.100".into()),
            upper_ip: Some("192.168.56.200".into()),
            enable: true,
            disable: false,
        })
    );
    assert_eq!(
        honet(&["hostonlynet", "remove", "--name", "HostNet"]),
        HostOnlyNet::Remove { target: HostOnlyNetTarget::Name("HostNet".into()) }
    );
    assert_eq!(
        honet(&["hostonlynet", "remove", "--id", "abc"]),
        HostOnlyNet::Remove { target: HostOnlyNetTarget::Id("abc".into()) }
    );
    let HostOnlyNet::Modify(c) = honet(&["hostonlynet", "modify", "--name", "HostNet", "--disable", "--lowerip", "1.1.1.1"])
    else {
        panic!()
    };
    assert_eq!((c.name.as_deref(), c.disable, c.lower_ip.as_deref()), (Some("HostNet"), true, Some("1.1.1.1")));
}

#[test]
fn hostonlynet_errors() {
    let (code, err) = fail(&["hostonlynet", "add", "--name", "x"]);
    assert_eq!((code, err.as_str()), (ExitCode::Syntax, "VBoxManage: error: The --netmask parameter must be specified\n"));
    assert_eq!(first_error(&["hostonlynet", "add"]).1, "The --name parameter must be specified");
    assert_eq!(first_error(&["hostonlynet", "modify", "--enable"]).1, "Either --name or --id parameter must be specified");
    assert_eq!(first_error(&["hostonlynet", "remove", "--name", ""]).1, "Either --name or --id parameter must be specified");
    assert_eq!(first_error(&["hostonlynet", "remove", "--netmask", "x"]).1, "Unknown option: --netmask");
    assert_eq!(first_error(&["hostonlynet", "modify", "stray"]).1, "Unknown subcommand: stray");
    assert_eq!(first_error(&["hostonlynet", "bogus"]).1, "Unknown sub-command 'bogus'");
    let out = help(&["hostonlynet", "add", "--help"]);
    assert!(out.contains("VBoxManage hostonlynet add"), "{out}");
}

fn dhcp(a: &[&str]) -> DhcpServer {
    match ok(a) {
        Command::DhcpServer(d) => d,
        c => panic!("{c:?}"),
    }
}

#[test]
fn dhcpserver_real_world() {
    let d = dhcp(&[
        "dhcpserver", "add", "--ifname", "vboxnet0", "--ip", "192.168.56.2", "--netmask", "255.255.255.0", "--lowerip",
        "192.168.56.3", "--upperip", "192.168.56.254", "--enable",
    ]);
    assert_eq!(d.target, Some(DhcpTarget::Interface("vboxnet0".into())));
    assert_eq!(
        d.sub,
        DhcpServerSub::Add(DhcpConfig {
            server_ip: Some("192.168.56.2".into()),
            netmask: Some("255.255.255.0".into()),
            lower_ip: Some("192.168.56.3".into()),
            upper_ip: Some("192.168.56.254".into()),
            enable: Some(true),
            ops: vec![],
        })
    );
    let d = dhcp(&[
        "dhcpserver", "add", "--network=HostInterfaceNetworking-vboxnet0", "--server-ip=192.168.56.2",
        "--lower-ip=192.168.56.3", "--upper-ip=192.168.56.254", "--netmask=255.255.255.0", "--enable",
    ]);
    assert_eq!(d.target, Some(DhcpTarget::Network("HostInterfaceNetworking-vboxnet0".into())));
    let DhcpServerSub::Add(c) = d.sub else { panic!() };
    assert_eq!(c.server_ip.as_deref(), Some("192.168.56.2"));

    let d = dhcp(&["dhcpserver", "remove", "--ifname", "vboxnet0"]);
    assert_eq!((d.target, d.sub), (Some(DhcpTarget::Interface("vboxnet0".into())), DhcpServerSub::Remove));
    let d = dhcp(&["dhcpserver", "modify", "--netname", "n", "--disable"]);
    assert_eq!(d.target, Some(DhcpTarget::Network("n".into())));
    assert_eq!(d.sub, DhcpServerSub::Modify(DhcpConfig { enable: Some(false), ..Default::default() }));

    // Common options may also precede the subcommand.
    let d = dhcp(&["dhcpserver", "--network", "n", "start"]);
    assert_eq!((d.target, d.sub), (Some(DhcpTarget::Network("n".into())), DhcpServerSub::Start));
    assert_eq!(dhcp(&["dhcpserver", "restart", "--interface", "x"]).sub, DhcpServerSub::Restart);
    assert_eq!(dhcp(&["dhcpserver", "stop", "--netname", "x"]).sub, DhcpServerSub::Stop);
    assert_eq!(
        dhcp(&["dhcpserver", "findlease", "--network", "n", "--mac-address", "08:00:27:AA:BB:CC"]).sub,
        DhcpServerSub::FindLease { mac: Mac([8, 0, 0x27, 0xaa, 0xbb, 0xcc]) }
    );
    let d = dhcp(&["dhcpserver", "log", "natnet1"]);
    assert_eq!((d.target, d.sub), (None, DhcpServerSub::Log { follow: false, name: Some("natnet1".into()) }));
    assert_eq!(
        dhcp(&["dhcpserver", "log", "--follow", "--interface", "vboxnet0"]).sub,
        DhcpServerSub::Log { follow: true, name: None }
    );
}

#[test]
fn dhcpserver_config_ops() {
    let d = dhcp(&[
        "dhcpserver", "modify", "--network", "n", "--set-opt", "3", "10.0.0.1", "--set-opt-hex", "250", "de:ad:be:ef",
        "--force-opt", "6", "--group", "g", "--incl-mac", "08:00:27:00:00:01", "--excl-vendor-wild", "MSFT*",
        "--del-user", "u", "--zap-conditions", "--vm", "vm1", "--nic", "2", "--fixed-address", "10.0.0.9",
        "--mac-address", "080027AABBCC", "--suppress-opt", "15", "--remove-config", "--min-lease-time", "60",
        "--id", "12", "--value", "host", "--id", "13", "--remove", "--options", "--global", "--zap-options",
        "--unforce-opt", "6", "--unsuppress-opt", "7", "--del-opt", "8", "--default-lease-time", "61",
        "--max-lease-time", "62",
    ]);
    let DhcpServerSub::Modify(c) = d.sub else { panic!() };
    let g = DhcpScope::Group("g".into());
    let nic = DhcpScope::MachineNic { vm: "vm1".into(), slot: 1 };
    let mac = DhcpScope::Mac("08:00:27:aa:bb:cc".into());
    let at = |scope: &DhcpScope, op: DhcpOp| DhcpScopedOp { scope: scope.clone(), op };
    let gl = DhcpScope::Global;
    use DhcpConditionType::*;
    assert_eq!(
        c.ops,
        vec![
            at(&gl, DhcpOp::SetOption { id: 3, value: "10.0.0.1".into(), hex: false }),
            at(&gl, DhcpOp::SetOption { id: 250, value: "de:ad:be:ef".into(), hex: true }),
            at(&gl, DhcpOp::ForceOption(6)),
            at(&g, DhcpOp::AddCondition { inclusive: true, kind: Mac, value: "08:00:27:00:00:01".into() }),
            at(&g, DhcpOp::AddCondition { inclusive: false, kind: VendorClassIdWildcard, value: "MSFT*".into() }),
            at(&g, DhcpOp::RemoveCondition { kind: UserClassId, value: "u".into() }),
            at(&g, DhcpOp::RemoveAllConditions),
            at(&nic, DhcpOp::FixedAddress("10.0.0.9".into())),
            at(&mac, DhcpOp::SuppressOption(15)),
            at(&mac, DhcpOp::RemoveConfig),
            at(&gl, DhcpOp::MinLeaseTime(60)),
            at(&gl, DhcpOp::SetOption { id: 12, value: "host".into(), hex: false }),
            at(&gl, DhcpOp::RemoveOption(13)),
            at(&gl, DhcpOp::RemoveAllOptions),
            at(&gl, DhcpOp::UnforceOption(6)),
            at(&gl, DhcpOp::UnsuppressOption(7)),
            at(&gl, DhcpOp::RemoveOption(8)),
            at(&gl, DhcpOp::DefaultLeaseTime(61)),
            at(&gl, DhcpOp::MaxLeaseTime(62)),
        ]
    );
}

#[test]
fn dhcpserver_errors() {
    let (code, err) = fail(&["dhcpserver", "remove"]);
    assert_eq!(code, ExitCode::Failure);
    assert_eq!(
        err,
        format!(
            "{LOGO}VBoxManage: error: You need to specify either --network or --interface to identify the DHCP server\n\nUsage:\n\n  VBoxManage dhcpserver remove <--network=netname | --interface=ifname>\n"
        )
    );
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--disable"]),
        (ExitCode::Syntax, "You need to specify either --network or --interface to identify the DHCP server".into())
    );
    let (code, err) = fail(&["dhcpserver", "add", "--netname", "n", "--ip", "1.1.1.1", "--netmask", "255.0.0.0"]);
    assert_eq!(code, ExitCode::Syntax);
    assert!(err.contains("VBoxManage: error: Missing required option: --lowerip\n"));
    assert!(err.contains("VBoxManage: error: Missing required option: --upperip\n"));
    assert!(!err.contains("--ip\n"));
    assert_eq!(err.matches("Oracle VirtualBox").count(), 1);
    assert_eq!(
        first_error(&["dhcpserver", "add", "--network", "n", "--interface", "i"]).1,
        "Either --interface or --network, not both"
    );
    assert_eq!(
        first_error(&["dhcpserver", "--interface", "i", "remove", "--network", "n"]).1,
        "Either --network or --interface, not both"
    );
    assert_eq!(
        fail(&["dhcpserver", "modify", "--network", "n", "--set-opt-hex", "3", "abc"]),
        (ExitCode::Syntax, "VBoxManage: error: Malformed hex string given to --set-opt-hex 3: abc\n".into())
    );
    assert_eq!(
        fail(&["dhcpserver", "modify", "--network", "n", "--set-opt", "3"]),
        (ExitCode::Syntax, format!("{LOGO}VBoxManage: error: Missing the 1st value for option --set-opt\n"))
    );
    assert_eq!(
        first_error(&["dhcpserver", "add", "--network", "n", "--del-opt", "3"]).1,
        "--del-opt does not apply to the 'add' subcommand"
    );
    assert_eq!(
        first_error(&["dhcpserver", "add", "--network", "n", "--unsuppress-opt", "3"]).1,
        "--unsuppress-opt does not apply to the 'add' subcommand"
    );
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--nic", "1"]).1,
        "--nic option requires a --vm preceding selecting the VM it should apply to"
    );
    assert_eq!(first_error(&["dhcpserver", "modify", "--network", "n", "--vm", "v", "--nic", "0"]).1, "invalid NIC number: 0");
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--id", "3", "--global"]).1,
        "Incomplete option sequence preseeding '--global'"
    );
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--id", "3", "--id", "4"]).1,
        "Incomplete option sequence preseeding '--id=4"
    );
    assert_eq!(first_error(&["dhcpserver", "modify", "--network", "n", "--value", "x"]).1, "--value without --id=dhcp-opt-no");
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--remove-config"]).1,
        "--remove-config cannot be applied to the global config"
    );
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--fixed-address", "1.1.1.1"]).1,
        "--fixed-address can only be applied to a VM NIC or an MAC address"
    );
    assert_eq!(
        first_error(&["dhcpserver", "modify", "--network", "n", "--incl-mac", "x"]).1,
        "A group must be selected to perform condition alterations."
    );
    assert_eq!(first_error(&["dhcpserver", "modify", "--network", "n", "--group", ""]).1, "Group name cannot be empty");
    assert_eq!(first_error(&["dhcpserver", "modify", "--network", "n", "--nic", "300"]).1, "Invalid argument format: 300");
    assert_eq!(first_error(&["dhcpserver", "modify", "--network", "n", "stray"]).1, "Invalid parameter 'stray'");
    assert_eq!(
        first_error(&["dhcpserver", "findlease", "--network", "n"]).1,
        "You need to specify a MAC address too look for"
    );
    assert_eq!(fail(&["dhcpserver", "log"]), (ExitCode::Failure, "VBoxManage: error: Neither network nor interface name specified\n".into()));
    assert_eq!(first_error(&["dhcpserver", "log", "--network", "n", "x"]).1, "Too many parameters");
    assert_eq!(first_error(&["dhcpserver", "bogus"]).1, "Unknown subcommand: bogus");
    assert_eq!(first_error(&["dhcpserver", "--network", "n"]).1, "No subcommand specified");

    assert!(help(&["dhcpserver", "--help"]).contains("VBoxManage dhcpserver add"));
    let out = help(&["dhcpserver", "remove", "--help"]);
    assert!(out.contains("VBoxManage dhcpserver remove") && !out.contains("VBoxManage dhcpserver add"), "{out}");
}

fn usbf(a: &[&str]) -> UsbFilter {
    match ok(a) {
        Command::UsbFilter(u) => u,
        c => panic!("{c:?}"),
    }
}

#[test]
fn usbfilter_parse() {
    assert_eq!(
        usbf(&["usbfilter", "add", "0", "--target", "vm", "--name", "f", "--vendorid", "046d", "--productid", "c52b"]),
        UsbFilter::Add {
            index: 0,
            target: UsbFilterTarget::Vm("vm".into()),
            filter: UsbFilterSpec {
                name: Some("f".into()),
                active: Some(true),
                vendor_id: Some("046d".into()),
                product_id: Some("c52b".into()),
                ..Default::default()
            },
        }
    );
    assert_eq!(
        usbf(&["usbfilter", "remove", "0", "--target", "vm"]),
        UsbFilter::Remove { index: 0, target: UsbFilterTarget::Vm("vm".into()) }
    );
    assert_eq!(
        usbf(&[
            "usbfilter", "add", "2", "--target=global", "--name=g", "--action", "hold", "--active", "no", "--revision",
            "0100", "--manufacturer", "M", "--product", "P", "--serialnumber", "S", "--port", "1", "--maskedinterfaces",
            "0x3",
        ]),
        UsbFilter::Add {
            index: 2,
            target: UsbFilterTarget::Global,
            filter: UsbFilterSpec {
                name: Some("g".into()),
                active: Some(false),
                revision: Some("0100".into()),
                manufacturer: Some("M".into()),
                product: Some("P".into()),
                serial_number: Some("S".into()),
                port: Some("1".into()),
                masked_interfaces: Some(3),
                action: Some(UsbFilterAction::Hold),
                ..Default::default()
            },
        }
    );
    assert_eq!(
        usbf(&["usbfilter", "modify", "1", "--target", "vm", "--remote", "yes", "--action", "ignore"]),
        UsbFilter::Modify {
            index: 1,
            target: UsbFilterTarget::Vm("vm".into()),
            filter: UsbFilterSpec { remote: Some("yes".into()), action: Some(UsbFilterAction::Ignore), ..Default::default() },
        }
    );
}

#[test]
fn usbfilter_errors() {
    assert_eq!(first_error(&["usbfilter", "add", "x"]), (ExitCode::Syntax, "Invalid index 'x'".into()));
    assert_eq!(first_error(&["usbfilter", "add"]).1, "Invalid index '<NULL>'");
    assert_eq!(first_error(&["usbfilter", "add", "-1"]).1, "Invalid index '-1'");
    assert_eq!(first_error(&["usbfilter", "add", "0", "--name", "f"]).1, "Missing required option: --target");
    assert_eq!(first_error(&["usbfilter", "add", "0", "--target", "vm"]).1, "Missing required option: --name");
    assert_eq!(first_error(&["usbfilter", "add", "0", "--target", "global", "--name", "f"]).1, "Missing required option: --action");
    assert_eq!(
        first_error(&["usbfilter", "add", "0", "--target", "global", "--name", "f", "--action", "hold", "--remote", "no"]).1,
        "Option --remote applies to VM filters only (--target=<uuid|vmname>)"
    );
    assert_eq!(
        fail(&["usbfilter", "add", "0", "--active", "maybe"]),
        (ExitCode::Syntax, "VBoxManage: error: Invalid --active argument 'maybe'\n".into())
    );
    assert_eq!(fail(&["usbfilter", "add", "0", "--action", "x"]).1, "VBoxManage: error: Invalid USB filter action 'x'\n");
    assert_eq!(first_error(&["usbfilter", "remove", "0", "--name", "x"]).1, "Unknown option: --name");
    assert_eq!(first_error(&["usbfilter", "add", "0", "stray"]).1, "Invalid parameter 'stray'");
    assert_eq!(first_error(&["usbfilter", "bogus"]).1, "Unknown subcommand: bogus");
    assert!(help(&["usbfilter", "--help"]).contains("VBoxManage usbfilter remove"));
    let out = help(&["usbfilter", "remove", "0", "--help"]);
    assert!(out.contains("VBoxManage usbfilter remove") && !out.contains("VBoxManage usbfilter modify"), "{out}");
}

#[test]
fn usbdevsource_parse() {
    assert_eq!(
        ok(&["usbdevsource", "add", "src", "--backend", "USBIP", "--address", "host:3240"]),
        Command::UsbDevSource(UsbDevSource::Add {
            id: "src".into(),
            backend: Some("USBIP".into()),
            address: Some("host:3240".into())
        })
    );
    assert_eq!(ok(&["usbdevsource", "remove", "src"]), Command::UsbDevSource(UsbDevSource::Remove { id: "src".into() }));
    assert_eq!(ok(&["usbdevsource", "bogus", "x"]), Command::UsbDevSource(UsbDevSource::Ignored));
    assert_eq!(first_error(&["usbdevsource", "add"]).1, "Not enough parameters");
    assert_eq!(first_error(&["usbdevsource", "add", "src", "--backend", "x"]).1, "Invalid number of parameters");
    assert_eq!(
        first_error(&["usbdevsource", "add", "src", "--backend", "x", "--port", "y"]).1,
        "Parameter \"--port\" is invalid"
    );
}

#[test]
fn metrics_parse() {
    let all = MetricsFilter { object: MetricsObject::All, metrics: "*".into() };
    assert_eq!(ok(&["metrics", "query"]), Command::Metrics(Metrics::Query(all.clone())));
    assert_eq!(
        ok(&["metrics", "list", "host", "CPU/Load"]),
        Command::Metrics(Metrics::List(MetricsFilter { object: MetricsObject::Host, metrics: "CPU/Load".into() }))
    );
    assert_eq!(ok(&["metrics", "enable", "*"]), Command::Metrics(Metrics::Enable { list: false, filter: all.clone() }));
    assert_eq!(
        ok(&["metrics", "disable", "--list", "vm1"]),
        Command::Metrics(Metrics::Disable {
            list: true,
            filter: MetricsFilter { object: MetricsObject::Vm("vm1".into()), metrics: "*".into() }
        })
    );
    assert_eq!(
        ok(&["metrics", "setup", "--period", "5", "-samples", "3", "--list", "host"]),
        Command::Metrics(Metrics::Setup {
            period: 5,
            samples: 3,
            list: true,
            filter: MetricsFilter { object: MetricsObject::Host, metrics: "*".into() }
        })
    );
    assert_eq!(
        ok(&["metrics", "collect", "--detach"]),
        Command::Metrics(Metrics::Collect { period: 1, samples: 1, list: false, detach: true, filter: all.clone() })
    );
    // --detach is a filter word for setup.
    assert_eq!(
        ok(&["metrics", "setup", "--detach"]),
        Command::Metrics(Metrics::Setup {
            period: 1,
            samples: 1,
            list: false,
            filter: MetricsFilter { object: MetricsObject::Vm("--detach".into()), metrics: "*".into() }
        })
    );
    assert_eq!(
        fail(&["metrics", "setup", "--period", "0"]),
        (ExitCode::Syntax, "VBoxManage: error: Invalid value for 'period' parameter: '0'\n".into())
    );
    assert_eq!(fail(&["metrics", "collect", "--samples"]).1, "VBoxManage: error: Missing argument to '--samples'\n");
    assert_eq!(first_error(&["metrics", "bogus"]), (ExitCode::Syntax, "Invalid subcommand 'bogus'".into()));
}

fn dbg(a: &[&str]) -> DebugVmSub {
    match ok(a) {
        Command::DebugVm(d) => {
            assert_eq!(d.vm, a[1]);
            d.sub
        }
        c => panic!("{c:?}"),
    }
}

#[test]
fn debugvm_parse() {
    assert_eq!(
        dbg(&["debugvm", "vm", "dumpvmcore", "--filename", "x.core"]),
        DebugVmSub::DumpVmCore { filename: "x.core".into(), compression: None }
    );
    assert_eq!(
        dbg(&["debugvm", "vm", "getregisters", "rip", "--cpu", "1", "ALL"]),
        DebugVmSub::GetRegisters { cpu: 1, names: vec!["rip".into(), "ALL".into()] }
    );
    assert_eq!(
        dbg(&["debugvm", "vm", "setregisters", "rax=1", "rbx=0x2"]),
        DebugVmSub::SetRegisters { cpu: 0, assignments: vec![("rax".into(), "1".into()), ("rbx".into(), "0x2".into())] }
    );
    assert_eq!(dbg(&["debugvm", "vm", "info", "cpuid", "verbose"]), DebugVmSub::Info { item: "cpuid".into(), args: Some("verbose".into()) });
    assert_eq!(dbg(&["debugvm", "vm", "injectnmi"]), DebugVmSub::InjectNmi);
    assert_eq!(dbg(&["debugvm", "vm", "osdetect"]), DebugVmSub::OsDetect);
    assert_eq!(dbg(&["debugvm", "vm", "osinfo"]), DebugVmSub::OsInfo);
    assert_eq!(dbg(&["debugvm", "vm", "osdmesg", "--lines", "20"]), DebugVmSub::OsDmesg { lines: 20 });
    assert_eq!(
        dbg(&["debugvm", "vm", "log", "-all", "+dev_foo", "--release"]),
        DebugVmSub::Log { kind: DebugVmLogKind::Groups, settings: "release:-all +dev_foo".into() }
    );
    assert_eq!(
        dbg(&["debugvm", "vm", "logdest", "--release", "--debug", "file=x"]),
        DebugVmSub::Log { kind: DebugVmLogKind::Destinations, settings: "file=x".into() }
    );
    assert_eq!(dbg(&["debugvm", "vm", "logflags"]), DebugVmSub::Log { kind: DebugVmLogKind::Flags, settings: String::new() });
    assert_eq!(
        dbg(&["debugvm", "vm", "show", "logdbg-settings", "--sh-export", "log-settings"]),
        DebugVmSub::Show {
            items: vec![
                (DebugVmShowFormat::HumanReadable, DebugVmShowItem::LogDbgSettings),
                (DebugVmShowFormat::ShExport, DebugVmShowItem::LogSettings)
            ]
        }
    );
    assert_eq!(dbg(&["debugvm", "vm", "stack"]), DebugVmSub::Stack { cpu: None });
    assert_eq!(dbg(&["debugvm", "vm", "stack", "--cpu", "2"]), DebugVmSub::Stack { cpu: Some(2) });
    assert_eq!(
        dbg(&["debugvm", "vm", "statistics", "--pattern", "/PDM/*", "--reset"]),
        DebugVmSub::Statistics { descriptions: false, pattern: Some("/PDM/*".into()), reset: true }
    );
    assert_eq!(
        dbg(&["debugvm", "vm", "guestsample", "--filename", "s.txt", "--sample-time-us", "5000000"]),
        DebugVmSub::GuestSample { filename: "s.txt".into(), sample_interval_us: 1000, sample_time_us: 5_000_000 }
    );
}

#[test]
fn debugvm_errors() {
    assert_eq!(first_error(&["debugvm", "vm"]), (ExitCode::Syntax, "No subcommand specified".into()));
    let (code, err) = fail(&["debugvm", "vm", "bogus"]);
    assert_eq!(code, ExitCode::Failure);
    assert!(err.contains("VBoxManage: error: Unknown subcommand: bogus\n"));
    // Help through errorUnknownSubcommand still exits 1 in this handler.
    let e = early(&["debugvm", "vm", "--help"]);
    assert_eq!(e.code, ExitCode::Failure);
    assert!(render(&e).0.contains("VBoxManage debugvm <uuid | vmname> dumpvmcore"));
    assert_eq!(first_error(&["debugvm", "vm", "dumpvmcore"]).1, "The --filename option is required");
    assert_eq!(
        first_error(&["debugvm", "vm", "dumpvmcore", "--filename", "a", "--filename", "b"]).1,
        "The --filename option has already been given"
    );
    assert_eq!(first_error(&["debugvm", "vm", "getregisters"]).1, "The getregisters sub-command takes at least one register name");
    assert_eq!(
        first_error(&["debugvm", "vm", "setregisters", "rax"]).1,
        "setregisters expects input on the form 'register=value' got 'rax'"
    );
    assert_eq!(first_error(&["debugvm", "vm", "info"]).1, "Must specify info item to display");
    assert_eq!(first_error(&["debugvm", "vm", "info", "a", "b", "c"]).1, "Too many parameters");
    assert_eq!(first_error(&["debugvm", "vm", "injectnmi", "x"]).1, "Too many parameters");
    assert_eq!(first_error(&["debugvm", "vm", "show", "bogus"]).1, "The show sub-command has no idea what 'bogus' might be");
    assert_eq!(
        first_error(&["debugvm", "vm", "statistics", "--reset", "--descriptions"]).1,
        "The --reset and --descriptions options does not mix"
    );
    assert_eq!(first_error(&["debugvm", "vm", "guestsample"]).1, "The --filename is missing");
    assert_eq!(first_error(&["debugvm", "vm", "stack", "--cpu", "x"]).1, "Invalid argument format: x");
    let out = help(&["debugvm", "vm", "osinfo", "--help"]);
    assert!(out.contains("VBoxManage debugvm <uuid | vmname> osinfo") && !out.contains("dumpvmcore"), "{out}");
    let out = help(&["debugvm", "vm", "dumpvmcore", "-h"]);
    assert!(out.contains("dumpvmcore"));
}

#[test]
fn updatecheck_parse() {
    assert_eq!(
        ok(&["updatecheck", "perform", "--machine-readable"]),
        Command::UpdateCheck(UpdateCheck::Perform { machine_readable: true })
    );
    assert_eq!(ok(&["updatecheck", "LIST"]), Command::UpdateCheck(UpdateCheck::List { machine_readable: false }));
    assert_eq!(
        ok(&["updatecheck", "modify", "--enable", "--channel", "WithBetas", "--frequency", "7"]),
        Command::UpdateCheck(UpdateCheck::Modify {
            enable: Some(true),
            channel: Some(UpdateChannel::WithBetas),
            frequency_days: Some(7)
        })
    );
    assert_eq!(
        ok(&["updatecheck", "modify", "--disable"]),
        Command::UpdateCheck(UpdateCheck::Modify { enable: Some(false), channel: None, frequency_days: None })
    );
    let (code, err) = fail(&["updatecheck", "modify"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(
        err,
        format!(
            "{LOGO}VBoxManage: error: No change requested\n\nUsage:\n\n  VBoxManage updatecheck modify [--disable | --enable] [--channel=stable |\n      withbetas | all] [--frequency=days]\n"
        )
    );
    assert_eq!(
        fail(&["updatecheck", "modify", "--channel", "nightly"]),
        (ExitCode::Syntax, "VBoxManage: error: Invalid channel specified: 'nightly'\n".into())
    );
    assert_eq!(fail(&["updatecheck", "modify", "--frequency", "0"]).1, "VBoxManage: error: The update frequency cannot be zero\n");
    assert_eq!(first_error(&["updatecheck", "perform", "--bogus"]).1, "Unknown option: --bogus");
    assert_eq!(first_error(&["updatecheck", "list", "x"]).1, "Invalid parameter 'x'");
    assert_eq!(first_error(&["updatecheck", "bogus"]).1, "Unknown subcommand: bogus");
    let out = help(&["updatecheck", "perform", "--help"]);
    assert!(out.contains("VBoxManage updatecheck perform") && !out.contains("updatecheck modify"), "{out}");
}

fn nvram(a: &[&str]) -> ModifyNvramSub {
    match ok(a) {
        Command::ModifyNvram(n) => {
            assert_eq!(n.vm, a[1]);
            n.sub
        }
        c => panic!("{c:?}"),
    }
}

#[test]
fn modifynvram_parse() {
    use ModifyNvramSub::*;
    assert_eq!(nvram(&["modifynvram", "vm", "inituefivarstore"]), InitUefiVarStore);
    assert_eq!(nvram(&["modifynvram", "vm", "listvars"]), ListVars);
    assert_eq!(nvram(&["modifynvram", "vm", "enrollmssignatures"]), EnrollMsSignatures);
    assert_eq!(nvram(&["modifynvram", "vm", "enrollorclpk"]), EnrollOrclPk);
    assert_eq!(nvram(&["modifynvram", "vm", "secureboot", "--enable"]), SecureBoot { enable: true });
    assert_eq!(
        nvram(&["modifynvram", "vm", "enrollpk", "--platform-key=pk.der", "--owner-uuid", "u"]),
        EnrollPk { platform_key: "pk.der".into(), owner_uuid: "u".into() }
    );
    assert_eq!(
        nvram(&["modifynvram", "vm", "enrollmok", "--mok", "m.der", "--owner-uuid", "u"]),
        EnrollMok { mok: "m.der".into(), owner_uuid: "u".into() }
    );
    assert_eq!(nvram(&["modifynvram", "vm", "queryvar", "--name", "Boot0000"]), QueryVar { name: "Boot0000".into(), filename: None });
    assert_eq!(
        nvram(&["modifynvram", "vm", "deletevar", "--name", "x", "--owner-uuid", "u"]),
        DeleteVar { name: "x".into(), owner_uuid: "u".into() }
    );
    assert_eq!(
        nvram(&["modifynvram", "vm", "changevar", "--name", "x", "--filename", "f"]),
        ChangeVar { name: "x".into(), filename: "f".into() }
    );
}

#[test]
fn modifynvram_errors() {
    assert_eq!(first_error(&["modifynvram", "vm"]), (ExitCode::Syntax, "No subcommand specified".into()));
    assert_eq!(first_error(&["modifynvram", "vm", "bogus"]), (ExitCode::Syntax, "Unknown subcommand: bogus".into()));
    // Subcommand failures are folded into an HRESULT and exit 1.
    assert_eq!(
        first_error(&["modifynvram", "vm", "secureboot"]),
        (ExitCode::Failure, "You have to specify either --enable or --disable.".into())
    );
    assert_eq!(
        first_error(&["modifynvram", "vm", "secureboot", "--enable", "--disable"]),
        (ExitCode::Failure, "You can specify either --enable or --disable once.".into())
    );
    assert_eq!(first_error(&["modifynvram", "vm", "listvars", "x"]), (ExitCode::Failure, "Too many parameters".into()));
    assert_eq!(
        first_error(&["modifynvram", "vm", "enrollpk", "--owner-uuid", "u"]).1,
        "No platform key file path was given to \"enrollpk\""
    );
    assert_eq!(
        first_error(&["modifynvram", "vm", "enrollmok", "--mok", "m"]).1,
        "No owner UUID was given to \"enrollpk\""
    );
    assert_eq!(first_error(&["modifynvram", "vm", "queryvar"]).1, "No variable name was given to \"queryvar\"");
    assert_eq!(first_error(&["modifynvram", "vm", "deletevar", "--name", "x"]).1, "No owner UUID was given to \"deletevar\"");
    assert_eq!(
        first_error(&["modifynvram", "vm", "changevar", "--name", "x"]).1,
        "No variable data filename was given to \"changevar\""
    );
    assert_eq!(first_error(&["modifynvram", "vm", "queryvar", "--bogus"]), (ExitCode::Failure, "Unknown option: --bogus".into()));
    let out = help(&["modifynvram", "vm", "listvars", "--help"]);
    assert!(out.contains("VBoxManage modifynvram <uuid | vmname> listvars") && !out.contains("enrollpk"), "{out}");
    assert!(help(&["modifynvram", "vm", "queryvar", "-h"]).contains("queryvar"));
}

#[test]
fn objtracker_parse() {
    assert_eq!(ok(&["objtracker", "ifaces"]), Command::ObjTracker(ObjTracker::Ifaces));
    assert_eq!(
        ok(&["objtracker", "objlist", "--ifacename", "IProgress"]),
        Command::ObjTracker(ObjTracker::ObjList { iface: Some("IProgress".into()) })
    );
    assert_eq!(
        ok(&["objtracker", "objinfo", "--ifacename", "IProgress", "--id", "abc"]),
        Command::ObjTracker(ObjTracker::ObjInfo { iface: Some("IProgress".into()), id: Some("abc".into()) })
    );
    let out = help(&["objtracker", "objlist"]);
    assert!(out.starts_with("Empty command parameter list, show help.\nUsage\n=====\n  VBoxManage objtracker objlist"), "{out}");
    assert!(help(&["objtracker", "objinfo", "help"]).contains("VBoxManage objtracker objinfo"));
    assert!(help(&["objtracker", "--help"]).contains("VBoxManage objtracker ifaces"));
    assert_eq!(
        fail(&["objtracker", "objinfo", "--id", "a", "--id", "b"]),
        (ExitCode::Syntax, "VBoxManage: error: Duplicate parameter: --id\n".into())
    );
    assert_eq!(fail(&["objtracker", "objlist", "--ifacename", ""]).1, "VBoxManage: error: Empty parameter: --ifacename\n");
    assert_eq!(first_error(&["objtracker", "objlist", "x"]).1, "Unknown subcommand: x");
    assert_eq!(first_error(&["objtracker", "bogus"]).1, "Unknown subcommand: bogus");
    assert_eq!(first_error(&["objtracker", "ifaces", "--ifacename", "x"]).1, "Unknown option: --ifacename");
}
