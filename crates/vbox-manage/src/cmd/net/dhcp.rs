// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, rest_from_last, step, unhandled};
use crate::error::{CliError, Ctx, ExitCode, argument, failure};
use crate::getopt::{GetOpt, OptDef, Opt, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_DHCPSERVER_ADD, HELP_SCOPE_DHCPSERVER_FINDLEASE, HELP_SCOPE_DHCPSERVER_LOG, HELP_SCOPE_DHCPSERVER_MODIFY,
    HELP_SCOPE_DHCPSERVER_REMOVE, HELP_SCOPE_DHCPSERVER_RESTART, HELP_SCOPE_DHCPSERVER_START,
    HELP_SCOPE_DHCPSERVER_STOP, HelpCmd,
};
use crate::values::Mac;

/// `VBoxManage dhcpserver ...`.
#[derive(Clone, Debug, PartialEq)]
pub struct DhcpServer {
    /// `--network`/`--netname` or `--interface`/`--ifname`, given before or
    /// after the subcommand.
    pub target: Option<DhcpTarget>,
    pub sub: DhcpServerSub,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DhcpTarget {
    Network(String),
    /// A host-only interface; the executor resolves its network name.
    Interface(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum DhcpServerSub {
    Add(DhcpConfig),
    Modify(DhcpConfig),
    Remove,
    Start,
    Restart,
    Stop,
    FindLease { mac: Mac },
    /// `log [--follow] [name]`. Without a target, `name` is looked up as a
    /// NAT network and as a host interface.
    Log { follow: bool, name: Option<String> },
}

/// `dhcpserver add|modify`. Server settings are applied first (missing
/// address fields are taken from the server), then `ops` in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DhcpConfig {
    pub server_ip: Option<String>,
    pub netmask: Option<String>,
    pub lower_ip: Option<String>,
    pub upper_ip: Option<String>,
    pub enable: Option<bool>,
    pub ops: Vec<DhcpScopedOp>,
}

/// Which IDHCPConfig an operation applies to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DhcpScope {
    #[default]
    Global,
    Group(String),
    /// A VM NIC; `slot` is the zero based NIC index.
    MachineNic { vm: String, slot: u8 },
    /// Formatted as lowercase `xx:xx:xx:xx:xx:xx`.
    Mac(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DhcpScopedOp {
    pub scope: DhcpScope,
    pub op: DhcpOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DhcpConditionType {
    Mac,
    MacWildcard,
    VendorClassId,
    VendorClassIdWildcard,
    UserClassId,
    UserClassIdWildcard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DhcpOp {
    /// `--set-opt` (hex false), `--set-opt-hex` (hex true), legacy `--id/--value`.
    SetOption { id: u8, value: String, hex: bool },
    /// `--del-opt`, legacy `--id/--remove`.
    RemoveOption(u8),
    ForceOption(u8),
    UnforceOption(u8),
    SuppressOption(u8),
    UnsuppressOption(u8),
    /// `--zap-options`.
    RemoveAllOptions,
    MinLeaseTime(u32),
    DefaultLeaseTime(u32),
    MaxLeaseTime(u32),
    /// `--remove-config`; the scope then reverts to global.
    RemoveConfig,
    FixedAddress(String),
    AddCondition { inclusive: bool, kind: DhcpConditionType, value: String },
    /// `--del-*`: removes matching conditions, failing if none matched.
    RemoveCondition { kind: DhcpConditionType, value: String },
    /// `--zap-conditions`.
    RemoveAllConditions,
}

const OPT_NETWORK: i32 = 999;
const OPT_INTERFACE: i32 = 998;

macro_rules! common_opts {
    () => {
        [
            opt("--network", OPT_NETWORK, Req::String),
            opt("--netname", OPT_NETWORK, Req::String),
            opt("--interface", OPT_INTERFACE, Req::String),
            opt("--ifname", OPT_INTERFACE, Req::String),
        ]
    };
}

const COMMON_OPTS: &[OptDef] = &common_opts!();

const FORCE_OPTION: i32 = 1001;
const UNFORCE_OPTION: i32 = 1002;
const SUPPRESS_OPTION: i32 = 1003;
const UNSUPPRESS_OPTION: i32 = 1004;
const ZAP_OPTIONS: i32 = 1005;
const INCL_MAC: i32 = 1006;
const EXCL_MAC: i32 = 1007;
const DEL_MAC: i32 = 1008;
const INCL_MAC_WILD: i32 = 1009;
const EXCL_MAC_WILD: i32 = 1010;
const DEL_MAC_WILD: i32 = 1011;
const INCL_VENDOR: i32 = 1012;
const EXCL_VENDOR: i32 = 1013;
const DEL_VENDOR: i32 = 1014;
const INCL_VENDOR_WILD: i32 = 1015;
const EXCL_VENDOR_WILD: i32 = 1016;
const DEL_VENDOR_WILD: i32 = 1017;
const INCL_USER: i32 = 1018;
const EXCL_USER: i32 = 1019;
const DEL_USER: i32 = 1020;
const INCL_USER_WILD: i32 = 1021;
const EXCL_USER_WILD: i32 = 1022;
const DEL_USER_WILD: i32 = 1023;
const ZAP_CONDITIONS: i32 = 1024;

const ADDMOD_OPTS: &[OptDef] = &{
    let c = common_opts!();
    [
        c[0],
        c[1],
        c[2],
        c[3],
        opt("--server-ip", ch('a'), Req::String),
        opt("--ip", ch('a'), Req::String),
        opt("-ip", ch('a'), Req::String),
        opt("--netmask", ch('m'), Req::String),
        opt("-netmask", ch('m'), Req::String),
        opt("--lower-ip", ch('l'), Req::String),
        opt("--lowerip", ch('l'), Req::String),
        opt("-lowerip", ch('l'), Req::String),
        opt("--upper-ip", ch('u'), Req::String),
        opt("--upperip", ch('u'), Req::String),
        opt("-upperip", ch('u'), Req::String),
        opt("--enable", ch('e'), Req::Nothing),
        opt("-enable", ch('e'), Req::Nothing),
        opt("--disable", ch('d'), Req::Nothing),
        opt("-disable", ch('d'), Req::Nothing),
        opt("--global", ch('g'), Req::Nothing),
        opt("--group", ch('G'), Req::String),
        opt("--mac-address", ch('E'), Req::MacAddr),
        opt("--vm", ch('M'), Req::String),
        opt("--nic", ch('n'), Req::U8),
        opt("--set-opt", ch('s'), Req::U8),
        opt("--set-opt-hex", ch('x'), Req::U8),
        opt("--del-opt", ch('D'), Req::U8),
        opt("--force-opt", FORCE_OPTION, Req::U8),
        opt("--unforce-opt", UNFORCE_OPTION, Req::U8),
        opt("--suppress-opt", SUPPRESS_OPTION, Req::U8),
        opt("--unsuppress-opt", UNSUPPRESS_OPTION, Req::U8),
        opt("--zap-options", ZAP_OPTIONS, Req::Nothing),
        opt("--min-lease-time", ch('q'), Req::U32),
        opt("--default-lease-time", ch('L'), Req::U32),
        opt("--max-lease-time", ch('Q'), Req::U32),
        opt("--remove-config", ch('R'), Req::Nothing),
        opt("--fixed-address", ch('f'), Req::String),
        opt("--incl-mac", INCL_MAC, Req::String),
        opt("--excl-mac", EXCL_MAC, Req::String),
        opt("--del-mac", DEL_MAC, Req::String),
        opt("--incl-mac-wild", INCL_MAC_WILD, Req::String),
        opt("--excl-mac-wild", EXCL_MAC_WILD, Req::String),
        opt("--del-mac-wild", DEL_MAC_WILD, Req::String),
        opt("--incl-vendor", INCL_VENDOR, Req::String),
        opt("--excl-vendor", EXCL_VENDOR, Req::String),
        opt("--del-vendor", DEL_VENDOR, Req::String),
        opt("--incl-vendor-wild", INCL_VENDOR_WILD, Req::String),
        opt("--excl-vendor-wild", EXCL_VENDOR_WILD, Req::String),
        opt("--del-vendor-wild", DEL_VENDOR_WILD, Req::String),
        opt("--incl-user", INCL_USER, Req::String),
        opt("--excl-user", EXCL_USER, Req::String),
        opt("--del-user", DEL_USER, Req::String),
        opt("--incl-user-wild", INCL_USER_WILD, Req::String),
        opt("--excl-user-wild", EXCL_USER_WILD, Req::String),
        opt("--del-user-wild", DEL_USER_WILD, Req::String),
        opt("--zap-conditions", ZAP_CONDITIONS, Req::Nothing),
        opt("--id", ch('i'), Req::U8),
        opt("--value", ch('p'), Req::String),
        opt("--remove", ch('r'), Req::Nothing),
        opt("--options", ch('o'), Req::Nothing),
    ]
};

const FINDLEASE_OPTS: &[OptDef] = &{
    let c = common_opts!();
    [c[0], c[1], c[2], c[3], opt("--mac-address", ch('m'), Req::MacAddr)]
};

const LOG_OPTS: &[OptDef] = &{
    let c = common_opts!();
    [c[0], c[1], c[2], c[3], opt("--follow", ch('f'), Req::Nothing)]
};

/// DHCPD_CMD_COMMON_OPTION_CASES: true when `o` was a common option.
fn common(ctx: &Ctx, target: &mut Option<DhcpTarget>, o: &Opt) -> Result<bool, CliError> {
    let v = o.value.as_str().to_string();
    match o.id {
        OPT_NETWORK => {
            if matches!(target, Some(DhcpTarget::Interface(_))) {
                return Err(ctx.syntax("Either --network or --interface, not both"));
            }
            *target = Some(DhcpTarget::Network(v));
            Ok(true)
        }
        OPT_INTERFACE => {
            if matches!(target, Some(DhcpTarget::Network(_))) {
                return Err(ctx.syntax("Either --interface or --network, not both"));
            }
            *target = Some(DhcpTarget::Interface(v));
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// RTStrConvertHexBytesEx with RTSTRCONVERTHEXBYTES_F_SEP_COLON into a 256
/// byte buffer: true unless it fails (overflow or an uneven digit pair).
fn hex_bytes_ok(s: &str) -> bool {
    const CAP: usize = 256;
    let b = s.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let hex = |c: u8| (c as char).to_digit(16);
    let mut n = 0usize;
    let mut i = 0usize;
    let mut prev_colon = true;
    loop {
        let c = at(i);
        i += 1;
        if hex(c).is_none() {
            if c == b':' {
                if !prev_colon {
                    prev_colon = true;
                } else if n < CAP {
                    n += 1;
                } else {
                    return false;
                }
                continue;
            }
            break;
        }
        let c2 = at(i);
        i += 1;
        if hex(c2).is_some() {
            if n >= CAP {
                return false;
            }
            n += 1;
            prev_colon = false;
        } else if prev_colon {
            if n >= CAP {
                return false;
            }
            n += 1;
            if c2 == b':' {
                prev_colon = true;
            } else {
                prev_colon = false;
                break;
            }
        } else {
            return false;
        }
    }
    !(prev_colon && n >= CAP)
}

fn cond_kind(id: i32) -> Option<(DhcpConditionType, i32)> {
    use DhcpConditionType::*;
    let (kind, base) = match id {
        INCL_MAC..=DEL_MAC => (Mac, INCL_MAC),
        INCL_MAC_WILD..=DEL_MAC_WILD => (MacWildcard, INCL_MAC_WILD),
        INCL_VENDOR..=DEL_VENDOR => (VendorClassId, INCL_VENDOR),
        INCL_VENDOR_WILD..=DEL_VENDOR_WILD => (VendorClassIdWildcard, INCL_VENDOR_WILD),
        INCL_USER..=DEL_USER => (UserClassId, INCL_USER),
        INCL_USER_WILD..=DEL_USER_WILD => (UserClassIdWildcard, INCL_USER_WILD),
        _ => return None,
    };
    Some((kind, id - base))
}

fn add_modify(ctx: &Ctx, args: &[String], target: &mut Option<DhcpTarget>, add: bool) -> Result<DhcpConfig, CliError> {
    let mut c = DhcpConfig::default();
    let mut scope = DhcpScope::Global;
    let mut need_value: Option<u8> = None;
    let mut g = GetOpt::new(args, ADDMOD_OPTS, 1, 0);
    while let Some(it) = step(&mut g, ctx)? {
        let o = match it {
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
            Item::Opt(o) => o,
        };
        if common(ctx, target, &o)? {
            continue;
        }
        let s = o.value.as_str().to_string();
        let u8v = o.value.u8();
        let not_for_add = |what: &str| -> Result<(), CliError> {
            if add {
                return Err(ctx.syntax(format!("{what} does not apply to the 'add' subcommand")));
            }
            Ok(())
        };
        let incomplete = |what: &str| -> Result<(), CliError> {
            if need_value.is_some() {
                return Err(ctx.syntax(format!("Incomplete option sequence preseeding '{what}")));
            }
            Ok(())
        };
        let mut push = |scope: &DhcpScope, op: DhcpOp| c.ops.push(DhcpScopedOp { scope: scope.clone(), op });
        match o.id {
            x if x == ch('a') => c.server_ip = Some(s),
            x if x == ch('m') => c.netmask = Some(s),
            x if x == ch('l') => c.lower_ip = Some(s),
            x if x == ch('u') => c.upper_ip = Some(s),
            x if x == ch('e') => c.enable = Some(true),
            x if x == ch('d') => c.enable = Some(false),
            x if x == ch('g') => {
                incomplete("--global'")?;
                scope = DhcpScope::Global;
            }
            x if x == ch('G') => {
                incomplete("--group'")?;
                if s.is_empty() {
                    return Err(ctx.syntax("Group name cannot be empty"));
                }
                scope = DhcpScope::Group(s);
            }
            x if x == ch('E') => {
                incomplete("--mac-address'")?;
                scope = DhcpScope::Mac(o.value.mac().to_string());
            }
            x if x == ch('M') => {
                incomplete("--vm'")?;
                scope = DhcpScope::MachineNic { vm: s, slot: 0 };
            }
            x if x == ch('n') => {
                let DhcpScope::MachineNic { slot, .. } = &mut scope else {
                    return Err(ctx.syntax("--nic option requires a --vm preceding selecting the VM it should apply to"));
                };
                if need_value.is_some() {
                    return Err(ctx.syntax(format!("Incomplete option sequence preseeding '--nic={u8v}")));
                }
                if u8v < 1 {
                    return Err(ctx.syntax(format!("invalid NIC number: {u8v}")));
                }
                *slot = u8v - 1;
            }
            x if x == ch('s') || x == ch('x') => {
                let hex = x == ch('x');
                let opt_name = if hex { "--set-opt-hex" } else { "--set-opt" };
                let value = match g.fetch_value(Req::String, 0) {
                    Ok((_, v)) => v,
                    Err(e) => return Err(ctx.fetch_value(1, opt_name, &e)),
                };
                if hex && !hex_bytes_ok(&value) {
                    return Err(argument(format!("Malformed hex string given to --set-opt-hex {u8v}: {value}\n")));
                }
                push(&scope, DhcpOp::SetOption { id: u8v, value, hex });
            }
            x if x == ch('D') => {
                not_for_add("--del-opt")?;
                push(&scope, DhcpOp::RemoveOption(u8v));
            }
            UNFORCE_OPTION => {
                not_for_add("--unforce-opt")?;
                push(&scope, DhcpOp::UnforceOption(u8v));
            }
            UNSUPPRESS_OPTION => {
                not_for_add("--unsuppress-opt")?;
                push(&scope, DhcpOp::UnsuppressOption(u8v));
            }
            FORCE_OPTION => push(&scope, DhcpOp::ForceOption(u8v)),
            SUPPRESS_OPTION => push(&scope, DhcpOp::SuppressOption(u8v)),
            ZAP_OPTIONS => {
                not_for_add("--zap-options")?;
                push(&scope, DhcpOp::RemoveAllOptions);
            }
            x if x == ch('q') => push(&scope, DhcpOp::MinLeaseTime(o.value.u32())),
            x if x == ch('L') => push(&scope, DhcpOp::DefaultLeaseTime(o.value.u32())),
            x if x == ch('Q') => push(&scope, DhcpOp::MaxLeaseTime(o.value.u32())),
            x if x == ch('R') => {
                not_for_add("--remove-config")?;
                if scope == DhcpScope::Global {
                    return Err(ctx.syntax("--remove-config cannot be applied to the global config"));
                }
                push(&scope, DhcpOp::RemoveConfig);
                scope = DhcpScope::Global;
            }
            x if x == ch('f') => {
                if !matches!(scope, DhcpScope::MachineNic { .. } | DhcpScope::Mac(_)) {
                    return Err(ctx.syntax("--fixed-address can only be applied to a VM NIC or an MAC address"));
                }
                push(&scope, DhcpOp::FixedAddress(s));
            }
            x if cond_kind(x).is_some() => {
                let (kind, which) = cond_kind(x).unwrap_or((DhcpConditionType::Mac, 0));
                if !matches!(scope, DhcpScope::Group(_)) {
                    return Err(ctx.syntax("A group must be selected to perform condition alterations."));
                }
                if s.is_empty() {
                    return Err(ctx.syntax("Condition value cannot be empty"));
                }
                let op = match which {
                    0 => DhcpOp::AddCondition { inclusive: true, kind, value: s },
                    1 => DhcpOp::AddCondition { inclusive: false, kind, value: s },
                    _ => DhcpOp::RemoveCondition { kind, value: s },
                };
                push(&scope, op);
            }
            ZAP_CONDITIONS => {
                if !matches!(scope, DhcpScope::Group(_)) {
                    return Err(ctx.syntax("--zap-conditions can only be with a group selected"));
                }
                push(&scope, DhcpOp::RemoveAllConditions);
            }
            x if x == ch('o') => {}
            x if x == ch('i') => {
                if need_value.is_some() {
                    return Err(ctx.syntax(format!("Incomplete option sequence preseeding '--id={u8v}")));
                }
                need_value = Some(u8v);
            }
            x if x == ch('p') => {
                let Some(id) = need_value.take() else {
                    return Err(ctx.syntax("--value without --id=dhcp-opt-no"));
                };
                push(&scope, DhcpOp::SetOption { id, value: s, hex: false });
            }
            x if x == ch('r') => {
                not_for_add("--remove")?;
                let Some(id) = need_value.take() else {
                    return Err(ctx.syntax("--remove without --id=dhcp-opt-no"));
                };
                push(&scope, DhcpOp::RemoveOption(id));
            }
            _ => return Err(unhandled(ctx, o)),
        }
    }
    if target.is_none() {
        return Err(ctx.syntax("You need to specify either --network or --interface to identify the DHCP server"));
    }
    if add {
        let mut err: Option<CliError> = None;
        for (missing, what) in [
            (c.server_ip.is_none(), "--ip"),
            (c.netmask.is_none(), "--netmask"),
            (c.lower_ip.is_none(), "--lowerip"),
            (c.upper_ip.is_none(), "--upperip"),
        ] {
            if missing {
                let e = ctx.syntax(format!("Missing required option: {what}"));
                err = Some(match err {
                    None => e,
                    Some(mut acc) => {
                        acc.pieces.extend(e.pieces);
                        acc
                    }
                });
            }
        }
        if let Some(e) = err {
            return Err(e);
        }
    }
    Ok(c)
}

fn find_server_target(ctx: &Ctx, target: &Option<DhcpTarget>) -> Result<(), CliError> {
    if target.is_none() {
        let mut e = ctx.syntax("You need to specify either --network or --interface to identify the DHCP server");
        e.code = ExitCode::Failure;
        return Err(e);
    }
    Ok(())
}

fn common_only(ctx: &Ctx, args: &[String], target: &mut Option<DhcpTarget>) -> Result<(), CliError> {
    let mut g = GetOpt::new(args, COMMON_OPTS, 1, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) => {
                if !common(ctx, target, &o)? {
                    return Err(unhandled(ctx, o));
                }
            }
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    find_server_target(ctx, target)
}

fn find_lease(ctx: &Ctx, args: &[String], target: &mut Option<DhcpTarget>) -> Result<DhcpServerSub, CliError> {
    let mut mac: Option<Mac> = None;
    let mut g = GetOpt::new(args, FINDLEASE_OPTS, 1, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) => {
                if common(ctx, target, &o)? {
                    continue;
                }
                if o.id == ch('m') {
                    mac = Some(o.value.mac());
                } else {
                    return Err(unhandled(ctx, o));
                }
            }
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    let Some(mac) = mac else {
        return Err(ctx.syntax("You need to specify a MAC address too look for"));
    };
    find_server_target(ctx, target)?;
    Ok(DhcpServerSub::FindLease { mac })
}

fn log(ctx: &Ctx, args: &[String], target: &mut Option<DhcpTarget>) -> Result<DhcpServerSub, CliError> {
    let mut follow = false;
    let mut name: Option<String> = None;
    let mut g = GetOpt::new(args, LOG_OPTS, 1, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) => {
                if common(ctx, target, &o)? {
                    continue;
                }
                if o.id == ch('f') {
                    if follow {
                        return Err(ctx.syntax("You can specify -f only once."));
                    }
                    follow = true;
                } else {
                    return Err(unhandled(ctx, o));
                }
            }
            Item::Arg(s) => {
                if name.is_some() || target.is_some() {
                    return Err(ctx.too_many_parameters(&rest_from_last(&g)));
                }
                name = Some(s);
            }
        }
    }
    if target.is_none() && name.is_none() {
        return Err(failure("Neither network nor interface name specified"));
    }
    Ok(DhcpServerSub::Log { follow, name })
}

/// handleDHCPServer.
pub fn parse_dhcpserver(_name: &str, args: &[String]) -> Result<DhcpServer, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Dhcpserver);
    let mut target: Option<DhcpTarget> = None;
    let mut g = GetOpt::new(args, COMMON_OPTS, 0, 0);
    while let Some(it) = step(&mut g, &ctx)? {
        let cmd = match it {
            Item::Opt(o) => {
                if !common(&ctx, &mut target, &o)? {
                    return Err(unhandled(&ctx, o));
                }
                continue;
            }
            Item::Arg(s) => s,
        };
        let sub_args = rest_from_last(&g);
        let scope = match cmd.as_str() {
            "add" => HELP_SCOPE_DHCPSERVER_ADD,
            "modify" => HELP_SCOPE_DHCPSERVER_MODIFY,
            "remove" => HELP_SCOPE_DHCPSERVER_REMOVE,
            "start" => HELP_SCOPE_DHCPSERVER_START,
            "restart" => HELP_SCOPE_DHCPSERVER_RESTART,
            "stop" => HELP_SCOPE_DHCPSERVER_STOP,
            "findlease" => HELP_SCOPE_DHCPSERVER_FINDLEASE,
            "log" => HELP_SCOPE_DHCPSERVER_LOG,
            _ => return Err(ctx.unknown_subcommand(&cmd)),
        };
        ctx.set_subcommand(scope);
        let t = &mut target;
        let sub = match cmd.as_str() {
            "add" => DhcpServerSub::Add(add_modify(&ctx, &sub_args, t, true)?),
            "modify" => DhcpServerSub::Modify(add_modify(&ctx, &sub_args, t, false)?),
            "remove" => common_only(&ctx, &sub_args, t).map(|_| DhcpServerSub::Remove)?,
            "start" => common_only(&ctx, &sub_args, t).map(|_| DhcpServerSub::Start)?,
            "restart" => common_only(&ctx, &sub_args, t).map(|_| DhcpServerSub::Restart)?,
            "stop" => common_only(&ctx, &sub_args, t).map(|_| DhcpServerSub::Stop)?,
            "findlease" => find_lease(&ctx, &sub_args, t)?,
            _ => log(&ctx, &sub_args, t)?,
        };
        return Ok(DhcpServer { target, sub });
    }
    Err(ctx.no_subcommand())
}

#[cfg(test)]
mod tests {
    use super::hex_bytes_ok;

    #[test]
    fn hex_strings() {
        for ok in ["", "aa", "aa:bb", "a:b", ":", "aa:b", "0102030405", "aa bb", "aazz", "a"] {
            assert!(hex_bytes_ok(ok), "{ok}");
        }
        for bad in ["aab", "aa:bbc", "abc"] {
            assert!(!hex_bytes_ok(bad), "{bad}");
        }
        assert!(hex_bytes_ok(&"ab".repeat(256)));
        assert!(!hex_bytes_ok(&"ab".repeat(257)));
    }
}
