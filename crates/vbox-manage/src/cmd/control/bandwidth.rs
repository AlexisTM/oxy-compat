// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{getopt_fail, icase, next_opt, syntax_fail, with_code};
use crate::error::{CliError, Ctx, ExitCode, Piece, Stream, failure};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_BANDWIDTHCTL_ADD, HELP_SCOPE_BANDWIDTHCTL_LIST, HELP_SCOPE_BANDWIDTHCTL_REMOVE,
    HELP_SCOPE_BANDWIDTHCTL_SET, HelpCmd,
};
use crate::values::{NumStatus, str_to_i64_ex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandwidthGroupType {
    Disk,
    Network,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BandwidthCtlAction {
    /// `max_bytes_per_sec` is `i64::MAX` when `--limit` was not given.
    Add { name: String, kind: BandwidthGroupType, max_bytes_per_sec: i64 },
    /// `None` leaves the limit untouched.
    Set { name: String, max_bytes_per_sec: Option<i64> },
    /// The name is empty when it was not given; the API rejects it.
    Remove { name: String },
    List { machine_readable: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct BandwidthCtl {
    pub vm: String,
    pub action: BandwidthCtlAction,
    /// Option error VirtualBox prints yet still applies `action` and exits 0; print it, keep exit 0.
    pub deferred_error: Option<CliError>,
}

/// parseLimit: `n[k|m|g|K|M|G]` to bytes per second; lower case units are bits.
pub fn parse_limit(s: &str) -> Result<i64, &'static str> {
    let p = str_to_i64_ex(s, 10);
    let mult: i64 = match p.status {
        NumStatus::Ok => 1 << 20,
        NumStatus::TooBig => return Err("Limit is too big\n"),
        NumStatus::TrailingChars => match s.as_bytes()[p.consumed] {
            b'G' => 1 << 30,
            b'M' => 1 << 20,
            b'K' => 1 << 10,
            b'g' => 125_000_000,
            b'm' => 125_000,
            b'k' => 125,
            _ => return Err("Invalid unit suffix. Valid suffixes are: k, m, g, K, M, G\n"),
        },
        NumStatus::TrailingSpaces => return Err("Trailing spaces in limit!\n"),
        NumStatus::NoDigits => return Err("No digits in limit specifier\n"),
        NumStatus::NegativeUnsigned => return Err("Invalid limit specifier\n"),
    };
    if p.value < 0 {
        return Err("Limit cannot be negative\n");
    }
    if p.value > i64::MAX / mult {
        return Err("Limit is too big\n");
    }
    Ok(p.value * mult)
}

const ADD_OPTS: &[OptDef] = &[opt("--type", ch('t'), Req::String), opt("--limit", ch('l'), Req::String)];
const SET_OPTS: &[OptDef] = &[opt("--limit", ch('l'), Req::String)];
const LIST_OPTS: &[OptDef] = &[opt("--machinereadable", ch('M'), Req::Nothing)];

pub fn parse_bandwidthctl(_name: &str, args: &[String]) -> Result<BandwidthCtl, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Bandwidthctl);
    if args.len() < 2 {
        return Err(ctx.syntax("Too few parameters"));
    }
    if args.len() > 7 {
        return Err(ctx.syntax("Too many parameters"));
    }
    let vm = args[0].clone();
    let name = args.get(2).cloned().unwrap_or_default();
    let mut deferred = None;
    let action = match args[1].as_str() {
        "add" => {
            ctx.set_subcommand(HELP_SCOPE_BANDWIDTHCTL_ADD);
            if name.is_empty() {
                return Err(failure("Bandwidth group name must not be empty!\n"));
            }
            let mut kind: Option<String> = None;
            let mut limit = i64::MAX;
            let mut g = GetOpt::new(args, ADD_OPTS, 3, INIT_NO_STD_OPTS);
            let mut err: Option<CliError> = None;
            loop {
                match next_opt(&mut g) {
                    Ok(None) => break,
                    Ok(Some(o)) if o.id == ch('t') => kind = Some(o.value.as_str().to_string()),
                    Ok(Some(o)) if o.id == ch('l') => limit = parse_limit(o.value.as_str()).map_err(failure)?,
                    Ok(Some(o)) => {
                        err = Some(getopt_fail(&ctx, crate::error::Unhandled::Opt(o)));
                        break;
                    }
                    Err(u) => {
                        err = Some(getopt_fail(&ctx, u));
                        break;
                    }
                }
            }
            let kind = match kind.as_deref() {
                Some(t) if icase(t, "disk") => Some(BandwidthGroupType::Disk),
                Some(t) if icase(t, "network") => Some(BandwidthGroupType::Network),
                _ => None,
            };
            match (err, kind) {
                (Some(e), None) => {
                    return Err(with_code(
                        e.push(Stream::Stderr, Piece::Error("Invalid bandwidth group type\n".into())),
                        ExitCode::Failure,
                    ));
                }
                (None, None) => return Err(failure("Invalid bandwidth group type\n")),
                (e, Some(kind)) => {
                    deferred = e.map(|e| with_code(e, ExitCode::Success));
                    BandwidthCtlAction::Add { name, kind, max_bytes_per_sec: limit }
                }
            }
        }
        "remove" => {
            ctx.set_subcommand(HELP_SCOPE_BANDWIDTHCTL_REMOVE);
            BandwidthCtlAction::Remove { name }
        }
        "set" => {
            ctx.set_subcommand(HELP_SCOPE_BANDWIDTHCTL_SET);
            let mut limit = None;
            let mut g = GetOpt::new(args, SET_OPTS, 3, INIT_NO_STD_OPTS);
            loop {
                match next_opt(&mut g) {
                    Ok(None) => break,
                    Ok(Some(o)) if o.id == ch('l') => limit = Some(parse_limit(o.value.as_str()).map_err(failure)?),
                    Ok(Some(o)) => {
                        deferred = Some(with_code(ctx.get_opt(crate::error::Unhandled::Opt(o)), ExitCode::Success));
                        break;
                    }
                    Err(u) => {
                        deferred = Some(with_code(ctx.get_opt(u), ExitCode::Success));
                        break;
                    }
                }
            }
            BandwidthCtlAction::Set { name, max_bytes_per_sec: limit }
        }
        "list" => {
            ctx.set_subcommand(HELP_SCOPE_BANDWIDTHCTL_LIST);
            let mut machine_readable = false;
            let mut g = GetOpt::new(args, LIST_OPTS, 2, 0);
            loop {
                match next_opt(&mut g) {
                    Ok(None) => break,
                    Ok(Some(o)) if o.id == ch('M') => machine_readable = true,
                    Ok(Some(o)) => return Err(getopt_fail(&ctx, crate::error::Unhandled::Opt(o))),
                    Err(u) => return Err(getopt_fail(&ctx, u)),
                }
            }
            BandwidthCtlAction::List { machine_readable }
        }
        other => return Err(syntax_fail(&ctx, format!("Invalid parameter '{other}'"))),
    };
    Ok(BandwidthCtl { vm, action, deferred_error: deferred })
}
