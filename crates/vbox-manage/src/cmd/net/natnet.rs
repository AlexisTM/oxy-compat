// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, PreOutput, rest_from_last, step, unhandled, with_pre};
use crate::error::{CliError, Ctx, Piece, Stream, argument};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_NATNETWORK_ADD, HELP_SCOPE_NATNETWORK_LIST, HELP_SCOPE_NATNETWORK_LOG, HELP_SCOPE_NATNETWORK_MODIFY,
    HELP_SCOPE_NATNETWORK_REMOVE, HELP_SCOPE_NATNETWORK_START, HELP_SCOPE_NATNETWORK_STOP, HelpCmd,
};
use crate::values::rt_str_to_u32;

/// `VBoxManage natnetwork ...`.
#[derive(Clone, Debug, PartialEq)]
pub struct NatNetwork {
    pub sub: NatNetworkSub,
    /// Printed before executing (the `--netname` deprecation warning and the
    /// non-fatal "loopback couldn't be deleted" syntax error).
    pub pre_output: PreOutput,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NatNetworkSub {
    Add(NatNetworkConfig),
    Modify(NatNetworkConfig),
    Remove { name: String },
    Start { name: String },
    Stop { name: String },
    Log { name: String, follow: bool },
    /// `list [filter]`, the filter being an RTStrSimplePatternMatch pattern.
    List { filter: Option<String> },
}

/// Settings of `natnetwork add|modify`, applied by the executor in the order
/// VirtualBox does: network, dhcp, ipv6 off, ipv6 prefix, ipv6 on, ipv6
/// default route, rule deletions, rule additions, loopback6, loopback4
/// mappings, enabled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NatNetworkConfig {
    pub name: String,
    /// `--network` / `--ipv4-prefix`.
    pub network: Option<String>,
    pub enable: Option<bool>,
    pub dhcp: Option<bool>,
    /// `--ipv6` / `--ipv6-enable`.
    pub ipv6: Option<bool>,
    pub ipv6_prefix: Option<String>,
    pub ipv6_default: Option<bool>,
    pub port_forward_delete: Vec<PortForwardDelete>,
    pub port_forward_add: Vec<PortForwardRule>,
    pub loopback6: Loopback6,
    pub loopback4_add: Vec<LoopbackMapping>,
    pub loopback4_delete: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortForwardProto {
    Tcp,
    Udp,
}

/// A parsed `name:proto:[host-ip]:host-port:[guest-ip]:guest-port` rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortForwardRule {
    pub ipv6: bool,
    pub name: String,
    pub proto: PortForwardProto,
    pub host_ip: String,
    pub host_port: u16,
    pub guest_ip: String,
    pub guest_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortForwardDelete {
    pub ipv6: bool,
    pub name: String,
}

/// `--loopback-6`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Loopback6 {
    #[default]
    Unchanged,
    /// `--loopback-6 delete`: offset 0.
    Delete,
    /// The raw value; VirtualBox reinterprets the string pointer as the offset.
    Set(String),
}

/// `--loopback-4 address=offset`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopbackMapping {
    pub address: String,
    pub offset: i32,
}

const PF_NAMELEN: usize = 64;
const INET6_ADDRSTRLEN: usize = 46;

fn pf_port(raw: &str) -> Option<(u16, usize)> {
    let p = crate::values::str_to_u16_ex(&raw[1..], 0);
    use crate::values::NumStatus;
    match p.status {
        NumStatus::Ok => {}
        NumStatus::TrailingChars if raw.as_bytes().get(1 + p.consumed) == Some(&b':') => {}
        _ => return None,
    }
    if p.value == 0 {
        return None;
    }
    Some((p.value, 1 + p.consumed))
}

/// netPfStrAddressPortPairParse: `raw` starts at the separator before `[`.
fn pf_addr_port(raw: &str, empty_ok: bool) -> Option<(String, u16, usize)> {
    let b = raw.as_bytes();
    if b.len() < 2 {
        return None;
    }
    let p = &raw[1..];
    if p.as_bytes()[0] != b'[' {
        return None;
    }
    let q = &p[1..];
    if q.is_empty() {
        return None;
    }
    let field = q.find(']')?;
    if field == 0 && !empty_ok {
        return None;
    }
    let keep = field.min(INET6_ADDRSTRLEN - 1);
    let addr = String::from_utf8_lossy(&q.as_bytes()[..keep]).into_owned();
    let used_addr = field + 2;
    let p2 = &p[used_addr..];
    if p2.is_empty() || p2.as_bytes()[0] != b':' {
        return None;
    }
    let (port, used_port) = pf_port(p2)?;
    Some((addr, port, used_addr + used_port + 1))
}

/// netPfStrToPf.
pub fn parse_port_forward(s: &str, ipv6: bool) -> Option<PortForwardRule> {
    let b = s.as_bytes();
    if b.len() <= 14 {
        return None;
    }
    let mut pos = 0;
    let mut name = String::new();
    if b[0] != b':' {
        let end = 1 + s[1..].find(':')?;
        if end >= PF_NAMELEN {
            return None;
        }
        name = s[..end].to_string();
        pos = end;
    }
    pos += 1;
    let rest = &b[pos..];
    if rest.len() < 4 || rest[3] != b':' {
        return None;
    }
    let proto = if rest[..3].eq_ignore_ascii_case(b"tcp") {
        PortForwardProto::Tcp
    } else if rest[..3].eq_ignore_ascii_case(b"udp") {
        PortForwardProto::Udp
    } else {
        return None;
    };
    pos += 3;
    let (host_ip, host_port, used) = pf_addr_port(&s[pos..], true)?;
    pos += used;
    if pos > s.len() || !s.is_char_boundary(pos) {
        return None;
    }
    let (guest_ip, guest_port, _) = pf_addr_port(&s[pos..], false)?;
    if guest_ip.is_empty() {
        return None;
    }
    Some(PortForwardRule { ipv6, name, proto, host_ip, host_port, guest_ip, guest_port })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Remove,
    Modify,
    Start,
    Stop,
}

const ID_IPV6_DEFAULT: i32 = 1001;
const ID_IPV6_PREFIX: i32 = 1002;

const OPTS: &[OptDef] = &[
    opt("--netname", ch('t'), Req::String),
    opt("--network", ch('n'), Req::String),
    opt("--ipv4-prefix", ch('n'), Req::String),
    opt("--dhcp", ch('h'), Req::Bool),
    opt("--ipv6", ch('6'), Req::Bool),
    opt("--ipv6-default", ID_IPV6_DEFAULT, Req::Bool),
    opt("--ipv6-enable", ch('6'), Req::Bool),
    opt("--ipv6-prefix", ID_IPV6_PREFIX, Req::String),
    opt("--enable", ch('e'), Req::Nothing),
    opt("--disable", ch('d'), Req::Nothing),
    opt("--port-forward-4", ch('p'), Req::String),
    opt("--port-forward-6", ch('P'), Req::String),
    opt("--loopback-4", ch('l'), Req::String),
    opt("--loopback-6", ch('L'), Req::String),
];

fn handle_op(ctx: &Ctx, args: &[String], op: Op) -> Result<NatNetwork, CliError> {
    if args.len() < 2 {
        return Err(ctx.syntax("Missing NAT network name"));
    }
    let named = !args[1].starts_with('-');
    let mut name: Option<String> = named.then(|| args[1].clone());
    let mut deprecated = false;
    let mut cfg = NatNetworkConfig::default();
    let mut pre: PreOutput = Vec::new();
    let opts = if matches!(op, Op::Add | Op::Modify) { OPTS } else { &OPTS[..1] };
    let mut g = GetOpt::new(args, opts, if named { 2 } else { 1 }, INIT_NO_STD_OPTS);
    while let Some(it) = step(&mut g, ctx)? {
        let o = match it {
            Item::Arg(_) => return Err(ctx.too_many_parameters(&rest_from_last(&g))),
            Item::Opt(o) => o,
        };
        let v = o.value.as_str().to_string();
        match o.id {
            x if x == ch('t') => {
                if name.is_some() {
                    return Err(ctx.syntax("You can specify the NAT network name only once."));
                }
                name = Some(v);
                deprecated = true;
            }
            x if x == ch('n') => {
                if cfg.network.is_some() {
                    return Err(ctx.syntax("You can specify --network only once."));
                }
                cfg.network = Some(v);
            }
            x if x == ch('e') || x == ch('d') => {
                if cfg.enable.is_some() {
                    return Err(ctx.syntax("You can specify either --enable or --disable once."));
                }
                cfg.enable = Some(x == ch('e'));
            }
            x if x == ch('h') => {
                if cfg.dhcp.is_some() {
                    return Err(ctx.syntax("You can specify --dhcp only once."));
                }
                cfg.dhcp = Some(o.value.bool());
            }
            x if x == ch('6') => {
                if cfg.ipv6.is_some() {
                    return Err(ctx.syntax("You can specify --ipv6 only once."));
                }
                cfg.ipv6 = Some(o.value.bool());
            }
            ID_IPV6_PREFIX => {
                if cfg.ipv6_prefix.is_some() {
                    return Err(ctx.syntax("You can specify --ipv6-prefix only once."));
                }
                cfg.ipv6_prefix = Some(v);
            }
            ID_IPV6_DEFAULT => {
                if cfg.ipv6_default.is_some() {
                    return Err(ctx.syntax("You can specify --ipv6-default only once."));
                }
                cfg.ipv6_default = Some(o.value.bool());
            }
            x if x == ch('l') || x == ch('L') => {
                if v == "delete" {
                    if op != Op::Modify {
                        pre.push((
                            Stream::Stderr,
                            Piece::SyntaxError {
                                msg: "loopback couldn't be deleted on modified\n".into(),
                                cmd: ctx.cmd,
                                scope: ctx.scope,
                            },
                        ));
                    }
                    if x == ch('L') {
                        cfg.loopback6 = Loopback6::Delete;
                    } else {
                        match g.fetch_value(Req::String, 0) {
                            Ok((_, s)) => cfg.loopback4_delete.push(s),
                            Err(_) => return Err(with_pre(&pre, ctx.syntax("Not enough par\u{0430}meters\n"))),
                        }
                    }
                } else if x == ch('L') {
                    cfg.loopback6 = Loopback6::Set(v);
                } else {
                    let Some(eq) = v.find('=') else {
                        return Err(with_pre(&pre, argument("Invalid loopback string")));
                    };
                    let offset = rt_str_to_u32(&v[eq + 1..]) as i32;
                    if offset <= 0 {
                        return Err(with_pre(&pre, argument("Invalid loopback string")));
                    }
                    cfg.loopback4_add.push(LoopbackMapping { address: v[..eq].to_string(), offset });
                }
            }
            x if x == ch('p') || x == ch('P') => {
                let ipv6 = x == ch('P');
                if v != "delete" {
                    match parse_port_forward(&v, ipv6) {
                        Some(r) => cfg.port_forward_add.push(r),
                        None => {
                            return Err(with_pre(&pre, ctx.syntax(format!("Invalid port-forward rule {v}\n"))));
                        }
                    }
                } else {
                    if op != Op::Modify {
                        return Err(with_pre(&pre, ctx.syntax("Port-forward could be deleted on modify\n")));
                    }
                    let n = match g.fetch_value(Req::String, 0) {
                        Ok((_, s)) => s,
                        Err(_) => return Err(with_pre(&pre, ctx.syntax("Not enough par\u{0430}meters\n"))),
                    };
                    if n.len() > PF_NAMELEN {
                        return Err(with_pre(&pre, ctx.syntax("Port-forward rule name is too long\n")));
                    }
                    let mut cut = n.len().min(PF_NAMELEN - 1);
                    while !n.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    cfg.port_forward_delete.push(PortForwardDelete { ipv6, name: n[..cut].to_string() });
                }
            }
            _ => return Err(with_pre(&pre, unhandled(ctx, o))),
        }
    }
    let Some(name) = name else {
        return Err(with_pre(&pre, ctx.syntax("Missing NAT network name")));
    };
    if deprecated {
        pre.push((
            Stream::Stderr,
            Piece::Warning(
                "The --netname option is deprecated and will be removed in a future version. \
                 Specify the NAT network name immediately after the command instead."
                    .into(),
            ),
        ));
    }
    if op == Op::Add && cfg.network.is_none() {
        return Err(with_pre(&pre, ctx.syntax("Argument --network missing")));
    }
    cfg.name = name.clone();
    let sub = match op {
        Op::Add => NatNetworkSub::Add(cfg),
        Op::Modify => NatNetworkSub::Modify(cfg),
        Op::Remove => NatNetworkSub::Remove { name },
        Op::Start => NatNetworkSub::Start { name },
        Op::Stop => NatNetworkSub::Stop { name },
    };
    Ok(NatNetwork { sub, pre_output: pre })
}

const LOG_OPTS: &[OptDef] = &[opt("--follow", ch('f'), Req::Nothing)];

fn handle_log(ctx: &Ctx, args: &[String]) -> Result<NatNetwork, CliError> {
    let mut follow = false;
    let mut name: Option<String> = None;
    let mut g = GetOpt::new(args, LOG_OPTS, 1, INIT_NO_STD_OPTS);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('f') => {
                if follow {
                    return Err(ctx.syntax("You can specify -f only once."));
                }
                follow = true;
            }
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => {
                if name.is_some() {
                    return Err(ctx.too_many_parameters(&rest_from_last(&g)));
                }
                name = Some(s);
            }
        }
    }
    let Some(name) = name else {
        return Err(ctx.syntax("Missing NAT network name"));
    };
    Ok(NatNetwork { sub: NatNetworkSub::Log { name, follow }, pre_output: Vec::new() })
}

/// handleNATNetwork.
pub fn parse_natnetwork(_name: &str, args: &[String]) -> Result<NatNetwork, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Natnetwork);
    if args.is_empty() {
        return Err(ctx.syntax("Not enough parameters"));
    }
    let (scope, op) = match args[0].as_str() {
        "modify" => (HELP_SCOPE_NATNETWORK_MODIFY, Some(Op::Modify)),
        "add" => (HELP_SCOPE_NATNETWORK_ADD, Some(Op::Add)),
        "remove" => (HELP_SCOPE_NATNETWORK_REMOVE, Some(Op::Remove)),
        "start" => (HELP_SCOPE_NATNETWORK_START, Some(Op::Start)),
        "stop" => (HELP_SCOPE_NATNETWORK_STOP, Some(Op::Stop)),
        "log" => (HELP_SCOPE_NATNETWORK_LOG, None),
        "list" => (HELP_SCOPE_NATNETWORK_LIST, None),
        other => return Err(ctx.syntax(format!("Invalid parameter '{other}'"))),
    };
    ctx.set_subcommand(scope);
    match op {
        Some(op) => handle_op(&ctx, args, op),
        None if args[0] == "log" => handle_log(&ctx, args),
        None => Ok(NatNetwork {
            sub: NatNetworkSub::List { filter: args.get(1).cloned() },
            pre_output: Vec::new(),
        }),
    }
}
