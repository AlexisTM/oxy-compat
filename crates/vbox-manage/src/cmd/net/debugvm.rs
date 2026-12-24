// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, rest_from_last, step, unhandled};
use crate::error::{CliError, Ctx, ExitCode};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, INIT_OPTS_FIRST, Next, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_DEBUGVM_DUMPVMCORE, HELP_SCOPE_DEBUGVM_GETREGISTERS, HELP_SCOPE_DEBUGVM_GUESTSAMPLE,
    HELP_SCOPE_DEBUGVM_INFO, HELP_SCOPE_DEBUGVM_INJECTNMI, HELP_SCOPE_DEBUGVM_LOG, HELP_SCOPE_DEBUGVM_LOGDEST,
    HELP_SCOPE_DEBUGVM_LOGFLAGS, HELP_SCOPE_DEBUGVM_OSDETECT, HELP_SCOPE_DEBUGVM_OSDMESG,
    HELP_SCOPE_DEBUGVM_OSINFO, HELP_SCOPE_DEBUGVM_SETREGISTERS, HELP_SCOPE_DEBUGVM_SHOW,
    HELP_SCOPE_DEBUGVM_STACK, HELP_SCOPE_DEBUGVM_STATISTICS, HelpCmd,
};

/// `VBoxManage debugvm <vm> ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugVm {
    pub vm: String,
    pub sub: DebugVmSub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugVmLogKind {
    /// `log`: ModifyLogGroups.
    Groups,
    /// `logdest`: ModifyLogDestinations.
    Destinations,
    /// `logflags`: ModifyLogFlags.
    Flags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugVmShowFormat {
    HumanReadable,
    ShExport,
    ShEval,
    CmdSet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugVmShowItem {
    /// `log-settings`: debug then release logger.
    LogSettings,
    LogDbgSettings,
    LogRelSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebugVmSub {
    /// The filename is made absolute by the executor (RTPathAbs).
    DumpVmCore { filename: String, compression: Option<String> },
    /// Register names, each printed in turn; `all` (any case) dumps all.
    GetRegisters { cpu: u32, names: Vec<String> },
    Info { item: String, args: Option<String> },
    InjectNmi,
    /// The settings string already carries the `release:` prefix when
    /// `--release` was the last of `--debug`/`--release`.
    Log { kind: DebugVmLogKind, settings: String },
    OsDetect,
    OsInfo,
    OsDmesg { lines: u32 },
    /// `register=value` pairs, applied in one call (or SetRegister for one).
    SetRegisters { cpu: u32, assignments: Vec<(String, String)> },
    /// Items in order, each with the format selected before it.
    Show { items: Vec<(DebugVmShowFormat, DebugVmShowItem)> },
    /// `None` dumps every CPU.
    Stack { cpu: Option<u32> },
    Statistics { descriptions: bool, pattern: Option<String>, reset: bool },
    GuestSample { filename: String, sample_interval_us: u32, sample_time_us: u64 },
}

const CPU_OPTS: &[OptDef] = &[opt("--cpu", ch('c'), Req::U32)];

fn get_registers(ctx: &Ctx, args: &[String], set: bool) -> Result<DebugVmSub, CliError> {
    let mut cpu = 0u32;
    let mut names = Vec::new();
    let mut assignments = Vec::new();
    let mut g = GetOpt::new(args, CPU_OPTS, 2, INIT_OPTS_FIRST);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('c') => cpu = o.value.u32(),
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) if set => {
                let Some(eq) = s.find('=') else {
                    return Err(ctx.syntax(format!(
                        "setregisters expects input on the form 'register=value' got '{s}'"
                    )));
                };
                assignments.push((s[..eq].to_string(), s[eq + 1..].to_string()));
            }
            Item::Arg(s) => names.push(s),
        }
    }
    if set {
        if assignments.is_empty() {
            return Err(ctx.syntax("The setregisters sub-command takes at least one register name"));
        }
        return Ok(DebugVmSub::SetRegisters { cpu, assignments });
    }
    if names.is_empty() {
        return Err(ctx.syntax("The getregisters sub-command takes at least one register name"));
    }
    Ok(DebugVmSub::GetRegisters { cpu, names })
}

fn info(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut item: Option<String> = None;
    let mut extra: Option<String> = None;
    let mut g = GetOpt::new(args, &[], 2, INIT_OPTS_FIRST);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Arg(s) => {
                if item.is_none() {
                    item = Some(s);
                } else if extra.is_none() {
                    extra = Some(s);
                } else {
                    return Err(ctx.too_many_parameters(&rest_from_last(&g)));
                }
            }
            Item::Opt(o) => return Err(unhandled(ctx, o)),
        }
    }
    let Some(item) = item else {
        return Err(ctx.syntax("Must specify info item to display"));
    };
    Ok(DebugVmSub::Info { item, args: extra })
}

const LOG_DEBUG: i32 = 1 + 'd' as i32;
const LOG_RELEASE: i32 = 1 + 'r' as i32;
const LOG_OPTS: &[OptDef] = &[opt("--debug", LOG_DEBUG, Req::Nothing), opt("--release", LOG_RELEASE, Req::Nothing)];

fn log(args: &[String], kind: DebugVmLogKind) -> DebugVmSub {
    let mut release = false;
    let mut settings = String::new();
    let mut g = GetOpt::new(args, LOG_OPTS, 2, INIT_OPTS_FIRST | INIT_NO_STD_OPTS);
    loop {
        let piece = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) if o.id == LOG_RELEASE => {
                release = true;
                continue;
            }
            Ok(Next::Opt(o)) if o.id == LOG_DEBUG => {
                release = false;
                continue;
            }
            Ok(Next::Opt(o)) => o.raw.unwrap_or_default(),
            Ok(Next::NonOption(s)) => s,
            Err(crate::getopt::GetOptError::UnknownOption { arg, .. }) => arg,
            Err(_) => String::new(),
        };
        if !settings.is_empty() {
            settings.push(' ');
        }
        settings.push_str(&piece);
    }
    if release {
        settings.insert_str(0, "release:");
    }
    DebugVmSub::Log { kind, settings }
}

const DUMP_OPTS: &[OptDef] = &[opt("--filename", ch('f'), Req::String), opt("--compression", ch('c'), Req::String)];

fn dump_vm_core(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut filename: Option<String> = None;
    let mut compression: Option<String> = None;
    let mut g = GetOpt::new(args, DUMP_OPTS, 2, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('c') => {
                if compression.is_some() {
                    return Err(ctx.syntax("The --compression option has already been given"));
                }
                compression = Some(o.value.as_str().to_string());
            }
            Item::Opt(o) if o.id == ch('f') => {
                if filename.is_some() {
                    return Err(ctx.syntax("The --filename option has already been given"));
                }
                filename = Some(o.value.as_str().to_string());
            }
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    let Some(filename) = filename else {
        return Err(ctx.syntax("The --filename option is required"));
    };
    Ok(DebugVmSub::DumpVmCore { filename, compression })
}

const DMESG_OPTS: &[OptDef] = &[opt("--lines", ch('n'), Req::U32)];

fn os_dmesg(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut lines = 0;
    let mut g = GetOpt::new(args, DMESG_OPTS, 2, INIT_OPTS_FIRST);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('n') => lines = o.value.u32(),
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    Ok(DebugVmSub::OsDmesg { lines })
}

const SHOW_OPTS: &[OptDef] = &[
    opt("--human-readable", ch('H'), Req::Nothing),
    opt("--sh-export", ch('e'), Req::Nothing),
    opt("--sh-eval", ch('E'), Req::Nothing),
    opt("--cmd-set", ch('s'), Req::Nothing),
];

fn show(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut fmt = DebugVmShowFormat::HumanReadable;
    let mut items = Vec::new();
    let mut g = GetOpt::new(args, SHOW_OPTS, 2, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) => {
                fmt = match o.id {
                    x if x == ch('H') => DebugVmShowFormat::HumanReadable,
                    x if x == ch('e') => DebugVmShowFormat::ShExport,
                    x if x == ch('E') => DebugVmShowFormat::ShEval,
                    x if x == ch('s') => DebugVmShowFormat::CmdSet,
                    _ => return Err(unhandled(ctx, o)),
                }
            }
            Item::Arg(s) => {
                let item = match s.as_str() {
                    "log-settings" => DebugVmShowItem::LogSettings,
                    "logdbg-settings" => DebugVmShowItem::LogDbgSettings,
                    "logrel-settings" => DebugVmShowItem::LogRelSettings,
                    _ => return Err(ctx.syntax(format!("The show sub-command has no idea what '{s}' might be"))),
                };
                items.push((fmt, item));
            }
        }
    }
    Ok(DebugVmSub::Show { items })
}

fn stack(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut cpu: Option<u32> = None;
    let mut g = GetOpt::new(args, CPU_OPTS, 2, INIT_OPTS_FIRST);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('c') => cpu = Some(o.value.u32()).filter(|&c| c != u32::MAX),
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    Ok(DebugVmSub::Stack { cpu })
}

const STATS_OPTS: &[OptDef] = &[
    opt("--descriptions", ch('d'), Req::Nothing),
    opt("--pattern", ch('p'), Req::String),
    opt("--reset", ch('r'), Req::Nothing),
];

fn statistics(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let (mut descriptions, mut reset) = (false, false);
    let mut pattern: Option<String> = None;
    let mut g = GetOpt::new(args, STATS_OPTS, 2, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('d') => descriptions = true,
            Item::Opt(o) if o.id == ch('p') => {
                if pattern.is_some() {
                    return Err(ctx.syntax("Multiple --pattern options are not permitted"));
                }
                pattern = Some(o.value.as_str().to_string());
            }
            Item::Opt(o) if o.id == ch('r') => reset = true,
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    if reset && descriptions {
        return Err(ctx.syntax("The --reset and --descriptions options does not mix"));
    }
    Ok(DebugVmSub::Statistics { descriptions, pattern, reset })
}

const SAMPLE_OPTS: &[OptDef] = &[
    opt("--filename", ch('f'), Req::String),
    opt("--sample-interval-us", ch('i'), Req::U32),
    opt("--sample-time-us", ch('t'), Req::U64),
];

fn guest_sample(ctx: &Ctx, args: &[String]) -> Result<DebugVmSub, CliError> {
    let mut filename: Option<String> = None;
    let mut sample_interval_us = 1000u32;
    let mut sample_time_us = 1_000_000u64;
    let mut g = GetOpt::new(args, SAMPLE_OPTS, 2, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('f') => filename = Some(o.value.as_str().to_string()),
            Item::Opt(o) if o.id == ch('i') => sample_interval_us = o.value.u32(),
            Item::Opt(o) if o.id == ch('t') => sample_time_us = o.value.u64(),
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    let Some(filename) = filename else {
        return Err(ctx.syntax("The --filename is missing"));
    };
    Ok(DebugVmSub::GuestSample { filename, sample_interval_us, sample_time_us })
}

/// handleDebugVM.
pub fn parse_debugvm(_name: &str, args: &[String]) -> Result<DebugVm, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Debugvm);
    if args.len() < 2 {
        return Err(ctx.no_subcommand());
    }
    let exact = |ctx: &Ctx| -> Result<(), CliError> {
        if args.len() != 2 {
            return Err(ctx.too_many_parameters(&args[1..]));
        }
        Ok(())
    };
    let scope = match args[1].as_str() {
        "dumpvmcore" => HELP_SCOPE_DEBUGVM_DUMPVMCORE,
        "getregisters" => HELP_SCOPE_DEBUGVM_GETREGISTERS,
        "info" => HELP_SCOPE_DEBUGVM_INFO,
        "injectnmi" => HELP_SCOPE_DEBUGVM_INJECTNMI,
        "log" => HELP_SCOPE_DEBUGVM_LOG,
        "logdest" => HELP_SCOPE_DEBUGVM_LOGDEST,
        "logflags" => HELP_SCOPE_DEBUGVM_LOGFLAGS,
        "osdetect" => HELP_SCOPE_DEBUGVM_OSDETECT,
        "osinfo" => HELP_SCOPE_DEBUGVM_OSINFO,
        "osdmesg" => HELP_SCOPE_DEBUGVM_OSDMESG,
        "setregisters" => HELP_SCOPE_DEBUGVM_SETREGISTERS,
        "show" => HELP_SCOPE_DEBUGVM_SHOW,
        "stack" => HELP_SCOPE_DEBUGVM_STACK,
        "statistics" => HELP_SCOPE_DEBUGVM_STATISTICS,
        "guestsample" => HELP_SCOPE_DEBUGVM_GUESTSAMPLE,
        other => {
            // The handler ignores errorUnknownSubcommand's status and fails.
            let mut e = ctx.unknown_subcommand(other);
            e.code = ExitCode::Failure;
            return Err(e);
        }
    };
    ctx.set_subcommand(scope);
    let sub = match args[1].as_str() {
        "dumpvmcore" => dump_vm_core(&ctx, args)?,
        "getregisters" => get_registers(&ctx, args, false)?,
        "info" => info(&ctx, args)?,
        "injectnmi" => exact(&ctx).map(|_| DebugVmSub::InjectNmi)?,
        "log" => log(args, DebugVmLogKind::Groups),
        "logdest" => log(args, DebugVmLogKind::Destinations),
        "logflags" => log(args, DebugVmLogKind::Flags),
        "osdetect" => exact(&ctx).map(|_| DebugVmSub::OsDetect)?,
        "osinfo" => exact(&ctx).map(|_| DebugVmSub::OsInfo)?,
        "osdmesg" => os_dmesg(&ctx, args)?,
        "setregisters" => get_registers(&ctx, args, true)?,
        "show" => show(&ctx, args)?,
        "stack" => stack(&ctx, args)?,
        "statistics" => statistics(&ctx, args)?,
        _ => guest_sample(&ctx, args)?,
    };
    Ok(DebugVm { vm: args[0].clone(), sub })
}
