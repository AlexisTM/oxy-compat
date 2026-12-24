// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{getopt_fail, next_opt, syntax_fail};
use crate::error::{CliError, Ctx, Unhandled, argument};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, Next, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_SNAPSHOT_DELETE, HELP_SCOPE_SNAPSHOT_EDIT, HELP_SCOPE_SNAPSHOT_LIST, HELP_SCOPE_SNAPSHOT_RESTORE,
    HELP_SCOPE_SNAPSHOT_RESTORECURRENT, HELP_SCOPE_SNAPSHOT_SHOWVMINFO, HELP_SCOPE_SNAPSHOT_TAKE, HelpCmd,
};

/// `--uniquename` flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UniqueNameFlags {
    pub number: bool,
    pub timestamp: bool,
    pub space: bool,
    pub force: bool,
}

/// One step of `snapshot edit`, applied in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotEditOp {
    /// `--current`: select the current snapshot.
    SelectCurrent,
    /// A non-option: select the snapshot with this name or UUID.
    Select(String),
    /// `--name`: rename the selected snapshot.
    Rename(String),
    /// `--description`: set the description of the selected snapshot.
    Describe(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotListDetails {
    Standard,
    Full,
    MachineReadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotAction {
    Take { name: String, description: Option<String>, live: bool, unique: UniqueNameFlags },
    Delete(String),
    Restore(String),
    RestoreCurrent,
    Edit(Vec<SnapshotEditOp>),
    ShowVmInfo(String),
    List(SnapshotListDetails),
    /// Undocumented medium/snapshot tree dump.
    Dump,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub vm: String,
    pub action: SnapshotAction,
}

/// parseSnapshotUniqueFlags: comma separated, each word may be abbreviated.
pub fn parse_unique_flags(s: &str) -> Option<UniqueNameFlags> {
    let mut f = UniqueNameFlags::default();
    for part in s.split(',') {
        if part.is_empty() {
            continue;
        }
        let abbrev = |w: &str| part.len() <= w.len() && w[..part.len()].eq_ignore_ascii_case(part);
        if abbrev("number") {
            f.number = true;
        } else if abbrev("timestamp") {
            f.timestamp = true;
        } else if abbrev("space") {
            f.space = true;
        } else if abbrev("force") {
            f.force = true;
        } else {
            return None;
        }
    }
    Some(f)
}

const TAKE_OPTS: &[OptDef] = &[
    opt("--description", ch('d'), Req::String),
    opt("-description", ch('d'), Req::String),
    opt("-desc", ch('d'), Req::String),
    opt("--pause", ch('p'), Req::Nothing),
    opt("--live", ch('l'), Req::Nothing),
    opt("--uniquename", ch('u'), Req::String),
];

const EDIT_OPTS: &[OptDef] = &[
    opt("--current", ch('c'), Req::Nothing),
    opt("-current", ch('c'), Req::Nothing),
    opt("--name", ch('n'), Req::String),
    opt("-name", ch('n'), Req::String),
    opt("-newname", ch('n'), Req::String),
    opt("--description", ch('d'), Req::String),
    opt("-description", ch('d'), Req::String),
    opt("-desc", ch('d'), Req::String),
];

const LIST_OPTS: &[OptDef] =
    &[opt("--details", ch('D'), Req::Nothing), opt("--machinereadable", ch('M'), Req::Nothing)];

pub fn parse_snapshot(_name: &str, args: &[String]) -> Result<Snapshot, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Snapshot);
    if args.len() < 2 {
        return Err(ctx.syntax("Not enough parameters"));
    }
    let vm = args[0].clone();
    let argc = args.len();
    let action = match args[1].as_str() {
        "take" => {
            ctx.set_subcommand(HELP_SCOPE_SNAPSHOT_TAKE);
            if argc < 3 {
                return Err(syntax_fail(&ctx, "Missing snapshot name"));
            }
            let name = args[2].clone();
            let mut description = None;
            let mut live = false;
            let mut unique = UniqueNameFlags::default();
            let mut g = GetOpt::new(args, TAKE_OPTS, 3, INIT_NO_STD_OPTS);
            while let Some(o) = next_opt(&mut g).map_err(|u| getopt_fail(&ctx, u))? {
                match o.id {
                    c if c == ch('p') => live = false,
                    c if c == ch('l') => live = true,
                    c if c == ch('d') => description = Some(o.value.as_str().to_string()),
                    c if c == ch('u') => {
                        let v = o.value.as_str();
                        unique = parse_unique_flags(v)
                            .ok_or_else(|| argument(format!("Invalid unique name description '{v}'")))?;
                    }
                    _ => return Err(getopt_fail(&ctx, Unhandled::Opt(o))),
                }
            }
            SnapshotAction::Take { name, description, live, unique }
        }
        sub @ ("delete" | "restore" | "restorecurrent") => {
            ctx.set_subcommand(match sub {
                "delete" => HELP_SCOPE_SNAPSHOT_DELETE,
                "restore" => HELP_SCOPE_SNAPSHOT_RESTORE,
                _ => HELP_SCOPE_SNAPSHOT_RESTORECURRENT,
            });
            if sub == "restorecurrent" {
                if argc > 2 {
                    return Err(syntax_fail(&ctx, "Too many arguments"));
                }
                SnapshotAction::RestoreCurrent
            } else if argc != 3 {
                return Err(syntax_fail(&ctx, "Expecting snapshot name only"));
            } else if sub == "delete" {
                SnapshotAction::Delete(args[2].clone())
            } else {
                SnapshotAction::Restore(args[2].clone())
            }
        }
        "edit" => {
            ctx.set_subcommand(HELP_SCOPE_SNAPSHOT_EDIT);
            if argc < 3 {
                return Err(syntax_fail(&ctx, "Missing snapshot name"));
            }
            let mut ops = Vec::new();
            let mut g = GetOpt::new(args, EDIT_OPTS, 2, INIT_NO_STD_OPTS);
            loop {
                match g.next() {
                    Ok(Next::End) => break,
                    Ok(Next::NonOption(s)) => ops.push(SnapshotEditOp::Select(s)),
                    Ok(Next::Opt(o)) => match o.id {
                        c if c == ch('c') => ops.push(SnapshotEditOp::SelectCurrent),
                        c if c == ch('n') => ops.push(SnapshotEditOp::Rename(o.value.as_str().to_string())),
                        c if c == ch('d') => ops.push(SnapshotEditOp::Describe(o.value.as_str().to_string())),
                        _ => return Err(getopt_fail(&ctx, Unhandled::Opt(o))),
                    },
                    Err(e) => return Err(getopt_fail(&ctx, e)),
                }
            }
            SnapshotAction::Edit(ops)
        }
        "showvminfo" => {
            ctx.set_subcommand(HELP_SCOPE_SNAPSHOT_SHOWVMINFO);
            if argc != 3 {
                return Err(syntax_fail(&ctx, "Expecting snapshot name only"));
            }
            SnapshotAction::ShowVmInfo(args[2].clone())
        }
        "list" => {
            ctx.set_subcommand(HELP_SCOPE_SNAPSHOT_LIST);
            let mut details = SnapshotListDetails::Standard;
            let mut g = GetOpt::new(args, LIST_OPTS, 2, 0);
            while let Some(o) = next_opt(&mut g).map_err(|u| getopt_fail(&ctx, u))? {
                match o.id {
                    c if c == ch('D') => details = SnapshotListDetails::Full,
                    c if c == ch('M') => details = SnapshotListDetails::MachineReadable,
                    _ => return Err(getopt_fail(&ctx, Unhandled::Opt(o))),
                }
            }
            SnapshotAction::List(details)
        }
        "dump" => SnapshotAction::Dump,
        other => return Err(syntax_fail(&ctx, format!("Invalid parameter '{other}'"))),
    };
    Ok(Snapshot { vm, action })
}
