// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, step, unhandled};
use crate::error::{CliError, Ctx, argument};
use crate::getopt::{GetOpt, OptDef, Req, ch, opt};
use crate::help::{HELP_SCOPE_UPDATECHECK_LIST, HELP_SCOPE_UPDATECHECK_MODIFY, HELP_SCOPE_UPDATECHECK_PERFORM, HelpCmd};

/// `VBoxManage updatecheck ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheck {
    Perform { machine_readable: bool },
    List { machine_readable: bool },
    /// At least one field is set. Applied channel, enabled, frequency.
    Modify { enable: Option<bool>, channel: Option<UpdateChannel>, frequency_days: Option<u32> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannel {
    Stable,
    WithBetas,
    All,
}

const MR_OPTS: &[OptDef] = &[opt("--machine-readable", ch('m'), Req::Nothing)];

const MODIFY_OPTS: &[OptDef] = &[
    opt("--enable", ch('e'), Req::Nothing),
    opt("--disable", ch('d'), Req::Nothing),
    opt("--channel", ch('c'), Req::String),
    opt("--frequency", ch('f'), Req::U32),
];

fn machine_readable(ctx: &Ctx, args: &[String]) -> Result<bool, CliError> {
    let mut mr = false;
    let mut g = GetOpt::new(args, MR_OPTS, 0, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('m') => mr = true,
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    Ok(mr)
}

fn modify(ctx: &Ctx, args: &[String]) -> Result<UpdateCheck, CliError> {
    let mut enable = None;
    let mut channel = None;
    let mut frequency_days = None;
    let mut g = GetOpt::new(args, MODIFY_OPTS, 0, 0);
    while let Some(it) = step(&mut g, ctx)? {
        let o = match it {
            Item::Opt(o) => o,
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        };
        match o.id {
            x if x == ch('e') => enable = Some(true),
            x if x == ch('d') => enable = Some(false),
            x if x == ch('c') => {
                let v = o.value.as_str();
                channel = Some(if v.eq_ignore_ascii_case("stable") {
                    UpdateChannel::Stable
                } else if v.eq_ignore_ascii_case("withbetas") {
                    UpdateChannel::WithBetas
                } else if v.eq_ignore_ascii_case("all") {
                    UpdateChannel::All
                } else {
                    return Err(argument(format!("Invalid channel specified: '{v}'")));
                });
            }
            x if x == ch('f') => {
                let d = o.value.u32();
                if d == 0 {
                    return Err(argument("The update frequency cannot be zero"));
                }
                frequency_days = Some(d);
            }
            _ => return Err(unhandled(ctx, o)),
        }
    }
    if enable.is_none() && channel.is_none() && frequency_days.is_none() {
        return Err(ctx.syntax("No change requested"));
    }
    Ok(UpdateCheck::Modify { enable, channel, frequency_days })
}

/// handleUpdateCheck.
pub fn parse_updatecheck(_name: &str, args: &[String]) -> Result<UpdateCheck, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Updatecheck);
    let sub = args[0].as_str();
    let rest = &args[1..];
    if sub.eq_ignore_ascii_case("perform") {
        ctx.set_subcommand(HELP_SCOPE_UPDATECHECK_PERFORM);
        return Ok(UpdateCheck::Perform { machine_readable: machine_readable(&ctx, rest)? });
    }
    if sub.eq_ignore_ascii_case("list") {
        ctx.set_subcommand(HELP_SCOPE_UPDATECHECK_LIST);
        return Ok(UpdateCheck::List { machine_readable: machine_readable(&ctx, rest)? });
    }
    if sub.eq_ignore_ascii_case("modify") {
        ctx.set_subcommand(HELP_SCOPE_UPDATECHECK_MODIFY);
        return modify(&ctx, rest);
    }
    Err(ctx.unknown_subcommand(sub))
}
