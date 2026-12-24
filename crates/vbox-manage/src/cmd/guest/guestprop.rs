// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VBoxManage guestproperty` (VBoxManageGuestProp.cpp).

use super::INDEFINITE_WAIT;
use crate::error::{CliError, Ctx, Unhandled};
use crate::getopt::{GetOpt, Next, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_GUESTPROPERTY_ENUMERATE, HELP_SCOPE_GUESTPROPERTY_GET, HELP_SCOPE_GUESTPROPERTY_SET,
    HELP_SCOPE_GUESTPROPERTY_UNSET, HELP_SCOPE_GUESTPROPERTY_WAIT, HelpCmd,
};
use crate::output::guestprop::EnumFormat;
use crate::values::{full, str_to_u32_ex};

/// A parsed `guestproperty` command.
#[derive(Clone, Debug, PartialEq)]
pub enum GuestProperty {
    Get {
        vm: String,
        name: String,
        verbose: bool,
    },
    /// `value: None` deletes the property (SetGuestPropertyValue with a null value).
    Set {
        vm: String,
        name: String,
        value: Option<String>,
        flags: Option<String>,
    },
    /// `delete` or `unset`.
    Delete { vm: String, name: String },
    Enumerate {
        vm: String,
        /// Comma separated, as passed to EnumerateGuestProperties.
        patterns: String,
        format: EnumFormat,
    },
    /// The executor looks the VM up first; when that fails VBoxManage prints
    /// the lookup error followed by the "Incorrect parameters" syntax error.
    Wait {
        vm: String,
        patterns: String,
        timeout_ms: u32,
        fail_on_timeout: bool,
    },
}

impl GuestProperty {
    /// The help context of the subcommand, for errors the executor reports.
    pub fn ctx(&self) -> Ctx {
        let mut c = Ctx::new(HelpCmd::Guestproperty);
        c.set_subcommand(match self {
            GuestProperty::Get { .. } => HELP_SCOPE_GUESTPROPERTY_GET,
            GuestProperty::Set { .. } => HELP_SCOPE_GUESTPROPERTY_SET,
            GuestProperty::Delete { .. } => HELP_SCOPE_GUESTPROPERTY_UNSET,
            GuestProperty::Enumerate { .. } => HELP_SCOPE_GUESTPROPERTY_ENUMERATE,
            GuestProperty::Wait { .. } => HELP_SCOPE_GUESTPROPERTY_WAIT,
        });
        c
    }
}

const INCORRECT: &str = "Incorrect parameters";

const ENUM_OPTS: &[OptDef] = &[
    opt("--old-format", ch('o'), Req::Nothing),
    opt("--sort", ch('s'), Req::Nothing),
    opt("--unsort", ch('u'), Req::Nothing),
    opt("--timestamp", ch('t'), Req::Nothing),
    opt("--ts", ch('t'), Req::Nothing),
    opt("--no-timestamp", ch('T'), Req::Nothing),
    opt("--abs", ch('a'), Req::Nothing),
    opt("--absolute", ch('a'), Req::Nothing),
    opt("--rel", ch('r'), Req::Nothing),
    opt("--relative", ch('r'), Req::Nothing),
    opt("--no-ts", ch('T'), Req::Nothing),
    opt("--flags", ch('f'), Req::Nothing),
    opt("--no-flags", ch('F'), Req::Nothing),
    opt("--patterns", ch('p'), Req::String),
    opt("-patterns", ch('p'), Req::String),
];

pub fn parse_guestproperty(_name: &str, args: &[String]) -> Result<GuestProperty, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Guestproperty);
    let Some(sub) = args.first() else {
        return Err(ctx.no_subcommand());
    };
    let a = &args[1..];
    match sub.as_str() {
        "get" => {
            ctx.set_subcommand(HELP_SCOPE_GUESTPROPERTY_GET);
            let verbose = a.len() == 3 && (a[2] == "--verbose" || a[2] == "-verbose");
            if !verbose && a.len() != 2 {
                return Err(ctx.syntax(INCORRECT));
            }
            Ok(GuestProperty::Get {
                vm: a[0].clone(),
                name: a[1].clone(),
                verbose,
            })
        }
        "set" => {
            ctx.set_subcommand(HELP_SCOPE_GUESTPROPERTY_SET);
            let (value, flags) = match a.len() {
                2 => (None, None),
                3 => (Some(a[2].clone()), None),
                5 if a[3] == "--flags" || a[3] == "-flags" => {
                    (Some(a[2].clone()), Some(a[4].clone()))
                }
                _ => return Err(ctx.syntax(INCORRECT)),
            };
            Ok(GuestProperty::Set {
                vm: a[0].clone(),
                name: a[1].clone(),
                value,
                flags,
            })
        }
        "delete" | "unset" => {
            ctx.set_subcommand(HELP_SCOPE_GUESTPROPERTY_UNSET);
            if a.len() != 2 {
                return Err(ctx.syntax(INCORRECT));
            }
            Ok(GuestProperty::Delete {
                vm: a[0].clone(),
                name: a[1].clone(),
            })
        }
        "enumerate" | "enum" => {
            ctx.set_subcommand(HELP_SCOPE_GUESTPROPERTY_ENUMERATE);
            parse_enumerate(&ctx, a)
        }
        "wait" => {
            ctx.set_subcommand(HELP_SCOPE_GUESTPROPERTY_WAIT);
            parse_wait(&ctx, a)
        }
        other => Err(ctx.unknown_subcommand(other)),
    }
}

fn parse_enumerate(ctx: &Ctx, a: &[String]) -> Result<GuestProperty, CliError> {
    let mut g = GetOpt::new(a, ENUM_OPTS, 0, 0);
    let mut vm: Option<String> = None;
    let mut patterns = String::new();
    let mut format = EnumFormat::default();
    loop {
        let pattern = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(s) if vm.is_none() => {
                vm = Some(s);
                continue;
            }
            Next::NonOption(s) => s,
            Next::Opt(o) => match o.id {
                x if x == ch('p') => o.raw.clone().unwrap_or_default(),
                x if x == ch('o') => {
                    format.new_style = false;
                    continue;
                }
                x if x == ch('s') => {
                    format.sort = true;
                    continue;
                }
                x if x == ch('u') => {
                    format.sort = false;
                    continue;
                }
                x if x == ch('t') => {
                    format.timestamp = true;
                    continue;
                }
                x if x == ch('T') => {
                    format.timestamp = false;
                    continue;
                }
                x if x == ch('a') => {
                    format.abs_time = true;
                    continue;
                }
                x if x == ch('r') => {
                    format.abs_time = false;
                    continue;
                }
                x if x == ch('f') => {
                    format.flags = true;
                    continue;
                }
                x if x == ch('F') => {
                    format.flags = false;
                    continue;
                }
                _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
            },
        };
        if !patterns.is_empty() {
            patterns.push(',');
        }
        patterns.push_str(&pattern);
    }
    let Some(vm) = vm else {
        return Err(ctx.syntax("No VM name or UUID was specified"));
    };
    Ok(GuestProperty::Enumerate {
        vm,
        patterns,
        format,
    })
}

fn parse_wait(ctx: &Ctx, a: &[String]) -> Result<GuestProperty, CliError> {
    if a.len() < 2 {
        return Err(ctx.syntax(INCORRECT));
    }
    let mut timeout_ms = INDEFINITE_WAIT;
    let mut fail_on_timeout = false;
    let mut i = 2;
    while i < a.len() {
        match a[i].as_str() {
            "--timeout" | "-timeout" => {
                let v = a.get(i + 1).and_then(|v| full(str_to_u32_ex(v, 10)));
                let Some(v) = v else {
                    return Err(ctx.syntax(INCORRECT));
                };
                timeout_ms = v;
                i += 1;
            }
            "--fail-on-timeout" => fail_on_timeout = true,
            _ => return Err(ctx.syntax(INCORRECT)),
        }
        i += 1;
    }
    Ok(GuestProperty::Wait {
        vm: a[0].clone(),
        patterns: a[1].clone(),
        timeout_ms,
        fail_on_timeout,
    })
}
