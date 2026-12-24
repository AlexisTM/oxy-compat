// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{Item, step, unhandled};
use crate::error::{CliError, Ctx, argument};
use crate::getopt::{GetOpt, OptDef, Req, ch, opt};
use crate::help::{
    HELP_SCOPE_USBDEVSOURCE_ADD, HELP_SCOPE_USBFILTER_ADD,
    HELP_SCOPE_USBFILTER_MODIFY, HELP_SCOPE_USBFILTER_REMOVE, HelpCmd,
};
use crate::values::{NumStatus, str_to_u32_ex};

/// `VBoxManage usbfilter ...`.
#[derive(Clone, Debug, PartialEq)]
pub enum UsbFilter {
    Add { index: u32, target: UsbFilterTarget, filter: UsbFilterSpec },
    Modify { index: u32, target: UsbFilterTarget, filter: UsbFilterSpec },
    Remove { index: u32, target: UsbFilterTarget },
}

/// `--target global` wins over any VM given in another `--target`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbFilterTarget {
    Global,
    /// The last VM name or UUID given.
    Vm(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbFilterAction {
    Ignore,
    Hold,
}

/// Filter fields. Empty strings count as not given. `add` defaults
/// `active` to true.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbFilterSpec {
    pub name: Option<String>,
    pub active: Option<bool>,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub revision: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub port: Option<String>,
    pub remote: Option<String>,
    pub masked_interfaces: Option<u32>,
    pub action: Option<UsbFilterAction>,
}

const FILTER_OPTS: &[OptDef] = &[
    opt("--target", ch('t'), Req::String),
    opt("--name", ch('n'), Req::String),
    opt("--active", ch('a'), Req::String),
    opt("--vendorid", ch('v'), Req::String),
    opt("--productid", ch('p'), Req::String),
    opt("--revision", ch('r'), Req::String),
    opt("--manufacturer", ch('m'), Req::String),
    opt("--product", ch('P'), Req::String),
    opt("--serialnumber", ch('s'), Req::String),
    opt("--port", ch('o'), Req::String),
    opt("--remote", ch('R'), Req::String),
    opt("--maskedinterfaces", ch('M'), Req::U32),
    opt("--action", ch('A'), Req::String),
];

fn set(field: &mut Option<String>, v: &str) {
    *field = (!v.is_empty()).then(|| v.to_string());
}

/// handleUSBFilter.
pub fn parse_usbfilter(_name: &str, args: &[String]) -> Result<UsbFilter, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Usbfilter);
    let (scope, kind) = match args[0].as_str() {
        "add" => (HELP_SCOPE_USBFILTER_ADD, 0),
        "modify" => (HELP_SCOPE_USBFILTER_MODIFY, 1),
        "remove" => (HELP_SCOPE_USBFILTER_REMOVE, 2),
        other => return Err(ctx.unknown_subcommand(other)),
    };
    ctx.set_subcommand(scope);
    let idx_arg = args.get(1).map(String::as_str);
    let index = match idx_arg.map(|s| str_to_u32_ex(s, 10)) {
        Some(p) if p.status == NumStatus::Ok => p.value,
        _ => return Err(ctx.syntax(format!("Invalid index '{}'", idx_arg.unwrap_or("<NULL>")))),
    };
    let opts = if kind == 2 { &FILTER_OPTS[..1] } else { FILTER_OPTS };
    let mut global = false;
    let mut vm: Option<String> = None;
    let mut f = UsbFilterSpec { active: (kind == 0).then_some(true), ..Default::default() };
    let mut g = GetOpt::new(args, opts, 2, 0);
    while let Some(it) = step(&mut g, &ctx)? {
        let o = match it {
            Item::Arg(s) => return Err(super::invalid_param(&ctx, s)),
            Item::Opt(o) => o,
        };
        let v = o.value.as_str();
        match o.id {
            x if x == ch('t') => {
                if v == "global" {
                    global = true;
                } else {
                    vm = Some(v.to_string());
                }
            }
            x if x == ch('n') => set(&mut f.name, v),
            x if x == ch('a') => {
                f.active = Some(match v {
                    "yes" => true,
                    "no" => false,
                    _ => return Err(argument(format!("Invalid --active argument '{v}'"))),
                })
            }
            x if x == ch('v') => set(&mut f.vendor_id, v),
            x if x == ch('p') => set(&mut f.product_id, v),
            x if x == ch('r') => set(&mut f.revision, v),
            x if x == ch('m') => set(&mut f.manufacturer, v),
            x if x == ch('P') => set(&mut f.product, v),
            x if x == ch('s') => set(&mut f.serial_number, v),
            x if x == ch('o') => set(&mut f.port, v),
            x if x == ch('R') => set(&mut f.remote, v),
            x if x == ch('M') => f.masked_interfaces = Some(o.value.u32()),
            x if x == ch('A') => {
                f.action = Some(match v {
                    "ignore" => UsbFilterAction::Ignore,
                    "hold" => UsbFilterAction::Hold,
                    _ => return Err(argument(format!("Invalid USB filter action '{v}'"))),
                })
            }
            _ => return Err(unhandled(&ctx, o)),
        }
    }
    let target = match (global, vm) {
        (true, _) => UsbFilterTarget::Global,
        (false, Some(vm)) => UsbFilterTarget::Vm(vm),
        (false, None) => return Err(ctx.syntax("Missing required option: --target")),
    };
    if kind == 0 {
        if f.name.is_none() {
            return Err(ctx.syntax("Missing required option: --name"));
        }
        if target == UsbFilterTarget::Global && f.action.is_none() {
            return Err(ctx.syntax("Missing required option: --action"));
        }
        if target == UsbFilterTarget::Global && f.remote.is_some() {
            return Err(ctx.syntax("Option --remote applies to VM filters only (--target=<uuid|vmname>)"));
        }
    }
    Ok(match kind {
        0 => UsbFilter::Add { index, target, filter: f },
        1 => UsbFilter::Modify { index, target, filter: f },
        _ => UsbFilter::Remove { index, target },
    })
}

/// `VBoxManage usbdevsource ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbDevSource {
    Add { id: String, backend: Option<String>, address: Option<String> },
    Remove { id: String },
    /// An unknown subcommand: VirtualBox does nothing and succeeds.
    Ignored,
}

/// handleUSBDevSource.
pub fn parse_usbdevsource(_name: &str, args: &[String]) -> Result<UsbDevSource, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Usbdevsource);
    if args.len() < 2 {
        return Err(ctx.syntax("Not enough parameters"));
    }
    match args[0].as_str() {
        "add" => {
            ctx.set_subcommand(HELP_SCOPE_USBDEVSOURCE_ADD);
            if args.len() != 6 {
                return Err(ctx.syntax("Invalid number of parameters"));
            }
            let (mut backend, mut address) = (None, None);
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--backend" => {
                        i += 1;
                        backend = args.get(i).cloned();
                    }
                    "--address" => {
                        i += 1;
                        address = args.get(i).cloned();
                    }
                    other => return Err(ctx.syntax(format!("Parameter \"{other}\" is invalid"))),
                }
                i += 1;
            }
            Ok(UsbDevSource::Add { id: args[1].clone(), backend, address })
        }
        "remove" => Ok(UsbDevSource::Remove { id: args[1].clone() }),
        _ => Ok(UsbDevSource::Ignored),
    }
}
