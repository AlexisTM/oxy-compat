// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `controlvm`, `snapshot`, `storageattach`, `storagectl` and `bandwidthctl`.

use crate::error::{CliError, Ctx, ExitCode, Unhandled};
use crate::getopt::{GetOpt, Next, Opt};

mod bandwidth;
mod controlvm;
mod snapshot;
mod storage;

pub use bandwidth::*;
pub use controlvm::*;
pub use snapshot::*;
pub use storage::*;

/// Where a password comes from. Reading files and the console is the executor's job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordSource {
    Literal(String),
    /// readPasswordFile; `-` means stdin.
    File(String),
    /// readPasswordFromConsole.
    Console,
}

pub(crate) fn with_code(mut e: CliError, code: ExitCode) -> CliError {
    e.code = code;
    e
}

/// errorSyntax inside a handler that later returns RTEXITCODE_FAILURE.
pub(crate) fn syntax_fail(ctx: &Ctx, msg: impl Into<String>) -> CliError {
    with_code(ctx.syntax(msg), ExitCode::Failure)
}

/// errorGetOpt inside a handler that later returns RTEXITCODE_FAILURE.
pub(crate) fn getopt_fail(ctx: &Ctx, u: impl Into<Unhandled>) -> CliError {
    let e = ctx.get_opt(u);
    if e.code == ExitCode::Syntax { with_code(e, ExitCode::Failure) } else { e }
}

/// RTGetOpt returning only options; non-options and errors become [`Unhandled`].
pub(crate) fn next_opt(g: &mut GetOpt) -> Result<Option<Opt>, Unhandled> {
    match g.next() {
        Ok(Next::End) => Ok(None),
        Ok(Next::Opt(o)) => Ok(Some(o)),
        Ok(Next::NonOption(s)) => Err(Unhandled::NonOption(s)),
        Err(e) => Err(Unhandled::Err(e)),
    }
}

pub(crate) fn icase(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// parseBool from VBoxManageDisk.cpp.
pub fn parse_bool(s: &str) -> Option<bool> {
    const ON: [&str; 5] = ["on", "yes", "true", "enable", "enabled"];
    const OFF: [&str; 5] = ["off", "no", "false", "disable", "disabled"];
    if s == "1" || ON.iter().any(|w| icase(s, w)) {
        Some(true)
    } else if s == "0" || OFF.iter().any(|w| icase(s, w)) {
        Some(false)
    } else {
        None
    }
}

/// Strict on/off (case-insensitive), as the storage commands check it.
pub(crate) fn on_off(s: &str) -> Option<bool> {
    if icase(s, "on") {
        Some(true)
    } else if icase(s, "off") {
        Some(false)
    } else {
        None
    }
}
