// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, PreOutput, step, unhandled, with_pre};
use crate::error::{CliError, Ctx, Piece, Stream, argument};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_HOSTONLYIF_CREATE, HELP_SCOPE_HOSTONLYIF_IPCONFIG, HELP_SCOPE_HOSTONLYIF_REMOVE,
    HELP_SCOPE_HOSTONLYNET_ADD, HELP_SCOPE_HOSTONLYNET_MODIFY, HELP_SCOPE_HOSTONLYNET_REMOVE, HelpCmd,
};

/// `VBoxManage hostonlyif ...`.
#[derive(Clone, Debug, PartialEq)]
pub struct HostOnlyIf {
    pub sub: HostOnlyIfSub,
    /// "option specified more than once" warnings of `ipconfig`.
    pub pre_output: PreOutput,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HostOnlyIfSub {
    /// `ipconfig`. The name is `None` when none was given; VirtualBox then
    /// fails the interface lookup.
    IpConfig { name: Option<String>, config: IpConfig },
    /// `create [--machinereadable]`: machine readable prints just the name.
    Create { machine_readable: bool },
    Remove { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpConfig {
    Dhcp,
    /// Netmask defaults to 255.255.255.0 when `None`.
    V4 { ip: String, netmask: Option<String> },
    /// Prefix length defaults to 64 when `None`.
    V6 { ip: String, prefix_len: Option<u8> },
}

const CREATE_OPTS: &[OptDef] = &[opt("--machinereadable", ch('M'), Req::Nothing)];

const IP_OPTS: &[OptDef] = &[
    opt("--dhcp", ch('d'), Req::Nothing),
    opt("-dhcp", ch('d'), Req::Nothing),
    opt("--ip", ch('a'), Req::String),
    opt("-ip", ch('a'), Req::String),
    opt("--netmask", ch('m'), Req::String),
    opt("-netmask", ch('m'), Req::String),
    opt("--ipv6", ch('b'), Req::String),
    opt("-ipv6", ch('b'), Req::String),
    opt("--netmasklengthv6", ch('l'), Req::U8),
    opt("-netmasklengthv6", ch('l'), Req::U8),
];

fn ipconfig(ctx: &Ctx, args: &[String]) -> Result<HostOnlyIf, CliError> {
    let mut dhcp = false;
    let mut v6len: Option<u8> = None;
    let mut ipv6: Option<String> = None;
    let mut ip: Option<String> = None;
    let mut netmask: Option<String> = None;
    let mut name: Option<String> = None;
    let mut pre: PreOutput = Vec::new();
    let warn = |pre: &mut PreOutput, opt: &str| {
        pre.push((Stream::Stderr, Piece::Warning(format!("The {opt} option is specified more than once"))));
    };
    let mut g = GetOpt::new(args, IP_OPTS, 1, INIT_NO_STD_OPTS);
    loop {
        let it = match step(&mut g, ctx) {
            Ok(Some(it)) => it,
            Ok(None) => break,
            Err(e) => return Err(with_pre(&pre, e)),
        };
        match it {
            Item::Arg(s) => {
                if name.is_some() {
                    return Err(with_pre(&pre, ctx.syntax("Only one interface name can be specified")));
                }
                name = Some(s);
            }
            Item::Opt(o) => match o.id {
                x if x == ch('d') => dhcp = true,
                x if x == ch('a') => {
                    if ip.is_some() {
                        warn(&mut pre, "--ip");
                    }
                    ip = Some(o.value.as_str().to_string());
                }
                x if x == ch('m') => {
                    if netmask.is_some() {
                        warn(&mut pre, "--netmask");
                    }
                    netmask = Some(o.value.as_str().to_string());
                }
                x if x == ch('b') => {
                    if ipv6.is_some() {
                        warn(&mut pre, "--ipv6");
                    }
                    ipv6 = Some(o.value.as_str().to_string());
                }
                x if x == ch('l') => {
                    if v6len.is_some() {
                        warn(&mut pre, "--netmasklengthv6");
                    }
                    v6len = Some(o.value.u8());
                }
                _ => return Err(with_pre(&pre, unhandled(ctx, o))),
            },
        }
    }
    if dhcp && (v6len.is_some() || ipv6.is_some() || ip.is_some() || netmask.is_some()) {
        return Err(with_pre(
            &pre,
            ctx.syntax(
                "You can not use --dhcp with static ip configuration parameters: --ip, --netmask, --ipv6 and --netmasklengthv6.",
            ),
        ));
    }
    if (ip.is_some() || netmask.is_some()) && (v6len.is_some() || ipv6.is_some()) {
        return Err(with_pre(
            &pre,
            ctx.syntax(
                "You can not use ipv4 configuration (--ip and --netmask) with ipv6 (--ipv6 and --netmasklengthv6) simultaneously.",
            ),
        ));
    }
    let config = if dhcp {
        IpConfig::Dhcp
    } else if let Some(ip) = ip {
        IpConfig::V4 { ip, netmask }
    } else if let Some(ip) = ipv6 {
        IpConfig::V6 { ip, prefix_len: v6len }
    } else {
        return Err(with_pre(&pre, ctx.syntax("Neither -dhcp nor -ip nor -ipv6 was specfified")));
    };
    Ok(HostOnlyIf { sub: HostOnlyIfSub::IpConfig { name, config }, pre_output: pre })
}

fn create(ctx: &Ctx, args: &[String]) -> Result<HostOnlyIf, CliError> {
    let mut machine_readable = false;
    let mut g = GetOpt::new(args, CREATE_OPTS, 1, INIT_NO_STD_OPTS);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('M') => machine_readable = true,
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    Ok(HostOnlyIf { sub: HostOnlyIfSub::Create { machine_readable }, pre_output: Vec::new() })
}

fn remove(ctx: &Ctx, args: &[String]) -> Result<HostOnlyIf, CliError> {
    let mut name: Option<String> = None;
    let mut g = GetOpt::new(args, &[], 1, INIT_NO_STD_OPTS);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Arg(s) => {
                if name.is_some() {
                    return Err(ctx.syntax("Only one interface name can be specified"));
                }
                name = Some(s);
            }
            Item::Opt(o) => return Err(unhandled(ctx, o)),
        }
    }
    let Some(name) = name else {
        return Err(ctx.syntax("No interface name was specified"));
    };
    Ok(HostOnlyIf { sub: HostOnlyIfSub::Remove { name }, pre_output: Vec::new() })
}

/// handleHostonlyIf.
pub fn parse_hostonlyif(_name: &str, args: &[String]) -> Result<HostOnlyIf, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Hostonlyif);
    if args.is_empty() {
        return Err(ctx.syntax("No sub-command specified"));
    }
    match args[0].as_str() {
        "ipconfig" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYIF_IPCONFIG);
            ipconfig(&ctx, args)
        }
        "create" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYIF_CREATE);
            create(&ctx, args)
        }
        "remove" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYIF_REMOVE);
            remove(&ctx, args)
        }
        other => Err(ctx.syntax(format!("Unknown sub-command '{other}'"))),
    }
}

/// `VBoxManage hostonlynet ...`.
#[derive(Clone, Debug, PartialEq)]
pub enum HostOnlyNet {
    Add(HostOnlyNetConfig),
    /// Looked up by `name`, else by `id` (at least one is set).
    Modify(HostOnlyNetConfig),
    Remove { target: HostOnlyNetTarget },
}

/// Settings of `hostonlynet add|modify`, applied in field order. Empty
/// values count as not given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostOnlyNetConfig {
    pub id: Option<String>,
    pub name: Option<String>,
    pub netmask: Option<String>,
    pub lower_ip: Option<String>,
    pub upper_ip: Option<String>,
    /// `--enable` and `--disable` are both applied, enable first.
    pub enable: bool,
    pub disable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostOnlyNetTarget {
    Name(String),
    Id(String),
}

const NET_OPTS: &[OptDef] = &[
    opt("--id", ch('i'), Req::String),
    opt("--name", ch('n'), Req::String),
    opt("--netmask", ch('m'), Req::String),
    opt("--lower-ip", ch('l'), Req::String),
    opt("--lowerip", ch('l'), Req::String),
    opt("--upper-ip", ch('u'), Req::String),
    opt("--upperip", ch('u'), Req::String),
    opt("--enable", ch('e'), Req::Nothing),
    opt("--disable", ch('d'), Req::Nothing),
];

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn net_parse(ctx: &Ctx, args: &[String], opts: &[OptDef]) -> Result<HostOnlyNetConfig, CliError> {
    let mut c = HostOnlyNetConfig::default();
    let mut g = GetOpt::new(args, opts, 1, 0);
    while let Some(it) = step(&mut g, ctx)? {
        let o = match it {
            Item::Arg(s) => return Err(ctx.unknown_subcommand(&s)),
            Item::Opt(o) => o,
        };
        let v = o.value.as_str();
        match o.id {
            x if x == ch('i') => c.id = non_empty(v),
            x if x == ch('n') => c.name = non_empty(v),
            x if x == ch('m') => c.netmask = non_empty(v),
            x if x == ch('l') => c.lower_ip = non_empty(v),
            x if x == ch('u') => c.upper_ip = non_empty(v),
            x if x == ch('e') => c.enable = true,
            x if x == ch('d') => c.disable = true,
            _ => return Err(unhandled(ctx, o)),
        }
    }
    Ok(c)
}

fn net_target(c: &HostOnlyNetConfig) -> Result<HostOnlyNetTarget, CliError> {
    if let Some(n) = &c.name {
        Ok(HostOnlyNetTarget::Name(n.clone()))
    } else if let Some(i) = &c.id {
        Ok(HostOnlyNetTarget::Id(i.clone()))
    } else {
        Err(argument("Either --name or --id parameter must be specified"))
    }
}

/// handleHostonlyNet.
pub fn parse_hostonlynet(_name: &str, args: &[String]) -> Result<HostOnlyNet, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Hostonlynet);
    if args.is_empty() {
        return Err(ctx.syntax("No sub-command specified"));
    }
    match args[0].as_str() {
        "add" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYNET_ADD);
            let c = net_parse(&ctx, args, NET_OPTS)?;
            for (v, opt) in [(&c.name, "--name"), (&c.netmask, "--netmask"), (&c.lower_ip, "--lower-ip"), (&c.upper_ip, "--upper-ip")] {
                if v.is_none() {
                    return Err(argument(format!("The {opt} parameter must be specified")));
                }
            }
            Ok(HostOnlyNet::Add(c))
        }
        "modify" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYNET_MODIFY);
            let c = net_parse(&ctx, args, NET_OPTS)?;
            net_target(&c)?;
            Ok(HostOnlyNet::Modify(c))
        }
        "remove" => {
            ctx.set_subcommand(HELP_SCOPE_HOSTONLYNET_REMOVE);
            let c = net_parse(&ctx, args, &NET_OPTS[..2])?;
            Ok(HostOnlyNet::Remove { target: net_target(&c)? })
        }
        other => Err(ctx.syntax(format!("Unknown sub-command '{other}'"))),
    }
}
