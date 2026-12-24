// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, step, unhandled};
use crate::error::{CliError, Ctx, ExitCode, Piece, Stream, argument};
use crate::getopt::{GetOpt, OptDef, Req, ch, opt};
use crate::help::{HELP_SCOPE_OBJTRACKER_IFACES, HELP_SCOPE_OBJTRACKER_OBJINFO, HELP_SCOPE_OBJTRACKER_OBJLIST, HelpCmd};

/// `VBoxManage objtracker ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjTracker {
    Ifaces,
    /// `objlist --ifacename <name>`; an unsupported or missing name lists nothing.
    ObjList { iface: Option<String> },
    /// `objinfo --ifacename <name> [--id <uuid>]`.
    ObjInfo { iface: Option<String>, id: Option<String> },
}

const ID_IFACES: i32 = 1000;
const ID_OBJLIST: i32 = 1001;
const ID_OBJINFO: i32 = 1002;

const TOP_OPTS: &[OptDef] = &[
    opt("ifaces", ID_IFACES, Req::Nothing),
    opt("objlist", ID_OBJLIST, Req::Nothing),
    opt("objinfo", ID_OBJINFO, Req::Nothing),
];

const IFACES_OPTS: &[OptDef] = &[opt("help", ch('h'), Req::Nothing), opt("--help", ch('h'), Req::Nothing)];

const OBJLIST_OPTS: &[OptDef] = &[
    opt("--ifacename", ch('f'), Req::String),
    opt("help", ch('h'), Req::Nothing),
    opt("--help", ch('h'), Req::Nothing),
];

const OBJINFO_OPTS: &[OptDef] = &[
    opt("--id", ch('i'), Req::String),
    opt("--ifacename", ch('f'), Req::String),
    opt("help", ch('h'), Req::Nothing),
    opt("--help", ch('h'), Req::Nothing),
];

fn empty_list_help(ctx: &Ctx) -> CliError {
    CliError::new(ExitCode::Success)
        .push(Stream::Stdout, Piece::Text("Empty command parameter list, show help.\n".into()))
        .push(Stream::Stdout, Piece::Help { cmd: ctx.cmd, scope: ctx.scope })
}

fn once(slot: &mut Option<String>, v: &str, name: &str) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(argument(format!("Duplicate parameter: {name}")));
    }
    if v.is_empty() {
        return Err(argument(format!("Empty parameter: {name}")));
    }
    *slot = Some(v.to_string());
    Ok(())
}

fn sub(ctx: &Ctx, args: &[String], first: usize, id: i32) -> Result<ObjTracker, CliError> {
    let opts = match id {
        ID_IFACES => IFACES_OPTS,
        ID_OBJLIST => OBJLIST_OPTS,
        _ => OBJINFO_OPTS,
    };
    if id != ID_IFACES && args.len() == first {
        return Err(empty_list_help(ctx));
    }
    let (mut iface, mut obj) = (None, None);
    let mut g = GetOpt::new(args, opts, first, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('h') => return Err(ctx.full_help()),
            Item::Opt(o) if o.id == ch('f') => once(&mut iface, o.value.as_str(), "--ifacename")?,
            Item::Opt(o) if o.id == ch('i') => once(&mut obj, o.value.as_str(), "--id")?,
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(ctx.unknown_subcommand(&s)),
        }
    }
    Ok(match id {
        ID_IFACES => ObjTracker::Ifaces,
        ID_OBJLIST => ObjTracker::ObjList { iface },
        _ => ObjTracker::ObjInfo { iface, id: obj },
    })
}

/// handleTrackedObjects.
pub fn parse_objtracker(_name: &str, args: &[String]) -> Result<ObjTracker, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Objtracker);
    let mut g = GetOpt::new(args, TOP_OPTS, 0, 0);
    if let Some(it) = step(&mut g, &ctx)? {
        let o = match it {
            Item::Arg(s) => return Err(ctx.unknown_subcommand(&s)),
            Item::Opt(o) => o,
        };
        let scope = match o.id {
            ID_IFACES => HELP_SCOPE_OBJTRACKER_IFACES,
            ID_OBJLIST => HELP_SCOPE_OBJTRACKER_OBJLIST,
            ID_OBJINFO => HELP_SCOPE_OBJTRACKER_OBJINFO,
            _ => return Err(unhandled(&ctx, o)),
        };
        ctx.set_subcommand(scope);
        return sub(&ctx, args, g.next_index(), o.id);
    }
    Err(ctx.no_subcommand())
}
