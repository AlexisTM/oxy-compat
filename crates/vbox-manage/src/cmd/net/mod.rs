// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Host networking, USB, metrics, debugger, update check, NVRAM and object
//! tracker commands: natnetwork, hostonlyif, hostonlynet, dhcpserver,
//! usbfilter, usbdevsource, metrics, debugvm, updatecheck, modifynvram and
//! objtracker.

mod debugvm;
mod dhcp;
mod hostonly;
mod metrics;
mod natnet;
mod nvram;
mod objtracker;
mod updatecheck;
mod usb;

pub use debugvm::*;
pub use dhcp::*;
pub use hostonly::*;
pub use metrics::*;
pub use natnet::*;
pub use nvram::*;
pub use objtracker::*;
pub use updatecheck::*;
pub use usb::*;

use crate::error::{CliError, Ctx, Piece, Stream, Unhandled};
use crate::getopt::{GetOpt, Next, Opt};

/// Text a handler prints while parsing but before doing any work (warnings,
/// or a syntax error VirtualBox reports without stopping). The executor
/// renders these first, in order.
pub type PreOutput = Vec<(Stream, Piece)>;

/// One RTGetOpt step with errors already turned into errorGetOpt reports.
enum Item {
    Opt(Opt),
    Arg(String),
}

fn step(g: &mut GetOpt, ctx: &Ctx) -> Result<Option<Item>, CliError> {
    match g.next() {
        Ok(Next::End) => Ok(None),
        Ok(Next::Opt(o)) => Ok(Some(Item::Opt(o))),
        Ok(Next::NonOption(s)) => Ok(Some(Item::Arg(s))),
        Err(e) => Err(ctx.get_opt(e)),
    }
}

fn unhandled(ctx: &Ctx, o: Opt) -> CliError {
    ctx.get_opt(Unhandled::Opt(o))
}

fn invalid_param(ctx: &Ctx, s: String) -> CliError {
    ctx.get_opt(Unhandled::NonOption(s))
}

/// The arguments from the one RTGetOpt just returned (`&argv[iNext - 1]`).
fn rest_from_last(g: &GetOpt) -> Vec<String> {
    let start = g.next_index().saturating_sub(1).min(g.argv().len());
    g.argv()[start..].to_vec()
}

fn with_pre(pre: &PreOutput, mut e: CliError) -> CliError {
    if pre.is_empty() {
        return e;
    }
    let mut p = pre.clone();
    p.append(&mut e.pieces);
    e.pieces = p;
    e
}
