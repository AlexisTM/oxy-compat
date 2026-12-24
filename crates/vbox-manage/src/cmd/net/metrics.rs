// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use crate::error::{CliError, Ctx, argument};
use crate::help::HelpCmd;
use crate::values::{NumStatus, str_to_u32_ex};

/// `VBoxManage metrics ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Metrics {
    List(MetricsFilter),
    Setup { period: u32, samples: u32, list: bool, filter: MetricsFilter },
    Query(MetricsFilter),
    Collect { period: u32, samples: u32, list: bool, detach: bool, filter: MetricsFilter },
    Enable { list: bool, filter: MetricsFilter },
    Disable { list: bool, filter: MetricsFilter },
}

/// The trailing `[* | host | vmname [metric-list]]` arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetricsFilter {
    pub object: MetricsObject,
    /// Comma separated metric patterns, `*` when not given.
    pub metrics: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetricsObject {
    /// `*` or nothing.
    All,
    Host,
    /// A VM name or UUID; the executor reports "Invalid machine name".
    Vm(String),
}

fn filter(rest: &[String]) -> MetricsFilter {
    let object = match rest.first().map(String::as_str) {
        None | Some("*") => MetricsObject::All,
        Some("host") => MetricsObject::Host,
        Some(vm) => MetricsObject::Vm(vm.to_string()),
    };
    MetricsFilter { object, metrics: rest.get(1).cloned().unwrap_or_else(|| "*".to_string()) }
}

struct Common {
    period: u32,
    samples: u32,
    list: bool,
    detach: bool,
    rest: usize,
}

fn options(args: &[String], timing: bool, detach_ok: bool) -> Result<Common, CliError> {
    let mut c = Common { period: 1, samples: 1, list: false, detach: false, rest: args.len() };
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        let which = match a {
            "--period" | "-period" if timing => Some("period"),
            "--samples" | "-samples" if timing => Some("samples"),
            _ => None,
        };
        if let Some(which) = which {
            let Some(v) = args.get(i + 1) else {
                return Err(argument(format!("Missing argument to '{a}'")));
            };
            i += 1;
            let p = str_to_u32_ex(v, 10);
            if p.status != NumStatus::Ok || p.value == 0 {
                return Err(argument(format!("Invalid value for '{which}' parameter: '{v}'")));
            }
            if which == "period" {
                c.period = p.value;
            } else {
                c.samples = p.value;
            }
        } else if a == "--list" || a == "-list" {
            c.list = true;
        } else if detach_ok && (a == "--detach" || a == "-detach") {
            c.detach = true;
        } else {
            break;
        }
        i += 1;
    }
    c.rest = i;
    Ok(c)
}

/// handleMetrics.
pub fn parse_metrics(_name: &str, args: &[String]) -> Result<Metrics, CliError> {
    let ctx = Ctx::new(HelpCmd::Metrics);
    Ok(match args[0].as_str() {
        "list" => Metrics::List(filter(&args[1..])),
        "query" => Metrics::Query(filter(&args[1..])),
        "setup" => {
            let c = options(args, true, false)?;
            Metrics::Setup { period: c.period, samples: c.samples, list: c.list, filter: filter(&args[c.rest..]) }
        }
        "collect" => {
            let c = options(args, true, true)?;
            Metrics::Collect {
                period: c.period,
                samples: c.samples,
                list: c.list,
                detach: c.detach,
                filter: filter(&args[c.rest..]),
            }
        }
        "enable" => {
            let c = options(args, false, false)?;
            Metrics::Enable { list: c.list, filter: filter(&args[c.rest..]) }
        }
        "disable" => {
            let c = options(args, false, false)?;
            Metrics::Disable { list: c.list, filter: filter(&args[c.rest..]) }
        }
        other => return Err(ctx.syntax(format!("Invalid subcommand '{other}'"))),
    })
}
