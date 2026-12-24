// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, step, unhandled};
use crate::error::{CliError, Ctx, ExitCode};
use crate::getopt::{GetOpt, Opt, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_MODIFYNVRAM_CHANGEVAR, HELP_SCOPE_MODIFYNVRAM_DELETEVAR, HELP_SCOPE_MODIFYNVRAM_ENROLLMOK,
    HELP_SCOPE_MODIFYNVRAM_ENROLLMSSIGNATURES, HELP_SCOPE_MODIFYNVRAM_ENROLLORCLPK, HELP_SCOPE_MODIFYNVRAM_ENROLLPK,
    HELP_SCOPE_MODIFYNVRAM_INITUEFIVARSTORE, HELP_SCOPE_MODIFYNVRAM_LISTVARS, HELP_SCOPE_MODIFYNVRAM_QUERYVAR,
    HELP_SCOPE_MODIFYNVRAM_SECUREBOOT, HelpCmd,
};

/// `VBoxManage modifynvram <vm> ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifyNvram {
    pub vm: String,
    pub sub: ModifyNvramSub,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModifyNvramSub {
    InitUefiVarStore,
    EnrollMsSignatures,
    /// The key file is read by the executor (at most 32 KiB).
    EnrollPk { platform_key: String, owner_uuid: String },
    EnrollMok { mok: String, owner_uuid: String },
    EnrollOrclPk,
    SecureBoot { enable: bool },
    ListVars,
    /// Without a filename the data is hex dumped to stdout.
    QueryVar { name: String, filename: Option<String> },
    DeleteVar { name: String, owner_uuid: String },
    ChangeVar { name: String, filename: String },
}

fn exact(ctx: &Ctx, args: &[String]) -> Result<(), CliError> {
    if args.len() != 2 {
        return Err(ctx.too_many_parameters(&args[1..]));
    }
    Ok(())
}

/// Runs RTGetOpt over `args[2..]` with a two option table, returning the two
/// string values (the first and second table entry ids).
fn two(ctx: &Ctx, args: &[String], opts: &[OptDef]) -> Result<(Option<String>, Option<String>), CliError> {
    let (mut a, mut b) = (None, None);
    let mut g = GetOpt::new(&args[2..], opts, 0, 0);
    while let Some(it) = step(&mut g, ctx)? {
        let o: Opt = match it {
            Item::Opt(o) => o,
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        };
        if o.id == opts[0].id {
            a = Some(o.value.as_str().to_string());
        } else if o.id == opts[1].id {
            b = Some(o.value.as_str().to_string());
        } else {
            return Err(unhandled(ctx, o));
        }
    }
    Ok((a, b))
}

const PK_OPTS: &[OptDef] = &[opt("--platform-key", ch('p'), Req::String), opt("--owner-uuid", ch('f'), Req::String)];
const MOK_OPTS: &[OptDef] = &[opt("--mok", ch('p'), Req::String), opt("--owner-uuid", ch('f'), Req::String)];
const SB_OPTS: &[OptDef] = &[opt("--enable", ch('e'), Req::Nothing), opt("--disable", ch('d'), Req::Nothing)];
const VAR_FILE_OPTS: &[OptDef] = &[opt("--name", ch('n'), Req::String), opt("--filename", ch('f'), Req::String)];
const VAR_OWNER_OPTS: &[OptDef] = &[opt("--name", ch('n'), Req::String), opt("--owner-uuid", ch('f'), Req::String)];

fn secure_boot(ctx: &Ctx, args: &[String]) -> Result<ModifyNvramSub, CliError> {
    let mut enable: Option<bool> = None;
    let mut g = GetOpt::new(&args[2..], SB_OPTS, 0, 0);
    while let Some(it) = step(&mut g, ctx)? {
        match it {
            Item::Opt(o) if o.id == ch('e') || o.id == ch('d') => {
                if enable.is_some() {
                    return Err(ctx.syntax("You can specify either --enable or --disable once."));
                }
                enable = Some(o.id == ch('e'));
            }
            Item::Opt(o) => return Err(unhandled(ctx, o)),
            Item::Arg(s) => return Err(super::invalid_param(ctx, s)),
        }
    }
    let Some(enable) = enable else {
        return Err(ctx.syntax("You have to specify either --enable or --disable."));
    };
    Ok(ModifyNvramSub::SecureBoot { enable })
}

fn sub(ctx: &Ctx, args: &[String]) -> Result<ModifyNvramSub, CliError> {
    use ModifyNvramSub::*;
    Ok(match args[1].as_str() {
        "inituefivarstore" => exact(ctx, args).map(|_| InitUefiVarStore)?,
        "enrollmssignatures" => exact(ctx, args).map(|_| EnrollMsSignatures)?,
        "enrollorclpk" => exact(ctx, args).map(|_| EnrollOrclPk)?,
        "listvars" => exact(ctx, args).map(|_| ListVars)?,
        "secureboot" => secure_boot(ctx, args)?,
        "enrollpk" => {
            let (key, owner) = two(ctx, args, PK_OPTS)?;
            let Some(platform_key) = key else {
                return Err(ctx.syntax("No platform key file path was given to \"enrollpk\""));
            };
            let Some(owner_uuid) = owner else {
                return Err(ctx.syntax("No owner UUID was given to \"enrollpk\""));
            };
            EnrollPk { platform_key, owner_uuid }
        }
        "enrollmok" => {
            let (key, owner) = two(ctx, args, MOK_OPTS)?;
            let Some(mok) = key else {
                return Err(ctx.syntax("No machine owner key file path was given to \"enrollpk\""));
            };
            let Some(owner_uuid) = owner else {
                return Err(ctx.syntax("No owner UUID was given to \"enrollpk\""));
            };
            EnrollMok { mok, owner_uuid }
        }
        "queryvar" => {
            let (name, filename) = two(ctx, args, VAR_FILE_OPTS)?;
            let Some(name) = name else {
                return Err(ctx.syntax("No variable name was given to \"queryvar\""));
            };
            QueryVar { name, filename }
        }
        "deletevar" => {
            let (name, owner) = two(ctx, args, VAR_OWNER_OPTS)?;
            let Some(name) = name else {
                return Err(ctx.syntax("No variable name was given to \"deletevar\""));
            };
            let Some(owner_uuid) = owner else {
                return Err(ctx.syntax("No owner UUID was given to \"deletevar\""));
            };
            DeleteVar { name, owner_uuid }
        }
        _ => {
            let (name, filename) = two(ctx, args, VAR_FILE_OPTS)?;
            let Some(name) = name else {
                return Err(ctx.syntax("No variable name was given to \"changevar\""));
            };
            let Some(filename) = filename else {
                return Err(ctx.syntax("No variable data filename was given to \"changevar\""));
            };
            ChangeVar { name, filename }
        }
    })
}

/// handleModifyNvram.
pub fn parse_modifynvram(_name: &str, args: &[String]) -> Result<ModifyNvram, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Modifynvram);
    if args.len() < 2 {
        return Err(ctx.no_subcommand());
    }
    let scope = match args[1].as_str() {
        "inituefivarstore" => HELP_SCOPE_MODIFYNVRAM_INITUEFIVARSTORE,
        "enrollmssignatures" => HELP_SCOPE_MODIFYNVRAM_ENROLLMSSIGNATURES,
        "enrollpk" => HELP_SCOPE_MODIFYNVRAM_ENROLLPK,
        "enrollmok" => HELP_SCOPE_MODIFYNVRAM_ENROLLMOK,
        "enrollorclpk" => HELP_SCOPE_MODIFYNVRAM_ENROLLORCLPK,
        "secureboot" => HELP_SCOPE_MODIFYNVRAM_SECUREBOOT,
        "listvars" => HELP_SCOPE_MODIFYNVRAM_LISTVARS,
        "queryvar" => HELP_SCOPE_MODIFYNVRAM_QUERYVAR,
        "deletevar" => HELP_SCOPE_MODIFYNVRAM_DELETEVAR,
        "changevar" => HELP_SCOPE_MODIFYNVRAM_CHANGEVAR,
        other => return Err(ctx.unknown_subcommand(other)),
    };
    ctx.set_subcommand(scope);
    // The handler folds every subcommand status into an HRESULT, so syntax
    // errors exit with 1.
    let sub = sub(&ctx, args).map_err(|mut e| {
        if !e.is_success() {
            e.code = ExitCode::Failure;
        }
        e
    })?;
    Ok(ModifyNvram { vm: args[0].clone(), sub })
}
