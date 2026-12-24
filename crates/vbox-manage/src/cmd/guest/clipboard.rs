// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VBoxManage clipboard` (VBoxManageClipboard.cpp), argument handling only.

use super::INDEFINITE_WAIT;
use crate::error::{CliError, Ctx, Unhandled, argument, failure};
use crate::getopt::{GetOpt, INIT_OPTS_FIRST, Next, OptDef, Req, ch, opt};
use crate::help::*;
use crate::values::str_to_u32_ex;

/// Shared clipboard mode (`set-mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardMode {
    Disabled,
    HostToGuest,
    GuestToHost,
    Bidirectional,
}

/// `transfer list --direction`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransferDirection {
    #[default]
    Any,
    ToGuest,
    ToHost,
}

/// `listen --format`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListenFormat {
    #[default]
    Human,
    MachineReadable,
    Json,
}

/// `listen --events` entries, in the order the listener registers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardEvent {
    SourceChanged,
    FormatChanged,
    DataChanged,
    DataRequested,
    Transfer,
    Error,
    ModeChanged,
    FileTransferModeChanged,
}

impl ClipboardEvent {
    /// The list used when `--events` is absent or empty.
    pub const ALL: [ClipboardEvent; 8] = [
        ClipboardEvent::SourceChanged,
        ClipboardEvent::FormatChanged,
        ClipboardEvent::DataChanged,
        ClipboardEvent::DataRequested,
        ClipboardEvent::Transfer,
        ClipboardEvent::Error,
        ClipboardEvent::ModeChanged,
        ClipboardEvent::FileTransferModeChanged,
    ];
}

/// Default MIME type of `copy`.
pub const CLIPBOARD_DEFAULT_FORMAT: &str = "text/plain;charset=utf-8";

/// The clipboard subcommands. Timeouts use [`INDEFINITE_WAIT`] for "forever";
/// `verbosity` counts `--verbose`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardSub {
    SetMode(ClipboardMode),
    SetFileTransfers(bool),
    /// `offer` or `send`. Sources are as typed; the executor resolves them
    /// (RTPathAbs, must be an existing file or directory).
    TransferOffer {
        sources: Vec<String>,
        recursive: bool,
        timeout_ms: u32,
        verbosity: u32,
    },
    /// `receive` or `recv`.
    TransferReceive {
        destination: String,
        timeout_ms: u32,
        verbosity: u32,
    },
    TransferList {
        direction: TransferDirection,
        verbosity: u32,
    },
    /// `transfer_id` 0 selects the only transfer.
    TransferCancel {
        transfer_id: u32,
    },
    TransferStatus {
        transfer_id: u32,
        wait: bool,
    },
    Copy {
        format: String,
        format_specified: bool,
        raw: bool,
        timeout_ms: u32,
        verbosity: u32,
    },
    /// `format: None` takes any format.
    Paste {
        format: Option<String>,
        timeout_ms: u32,
        verbosity: u32,
    },
    Formats {
        machine_readable: bool,
    },
    Reset,
    Serve {
        timeout_ms: u32,
        verbosity: u32,
    },
    Listen {
        events: Vec<ClipboardEvent>,
        format: ListenFormat,
        timeout_ms: u32,
        /// `u32::MAX` means unlimited (`--count 0` too).
        count: u32,
        verbosity: u32,
    },
}

/// A parsed `clipboard <vm> <subcommand>` command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clipboard {
    pub vm: String,
    /// The help scope of the subcommand.
    pub scope: u64,
    pub sub: ClipboardSub,
}

impl Clipboard {
    /// The help context of the subcommand, for errors the executor reports.
    pub fn ctx(&self) -> Ctx {
        let mut c = Ctx::new(HelpCmd::Clipboard);
        c.set_subcommand(self.scope);
        c
    }
}

const OPT_FORMAT: i32 = 1000;
const OPT_RAW: i32 = 1001;
const OPT_TIMEOUT: i32 = 1002;
const OPT_WAIT: i32 = 1003;
const OPT_COUNT: i32 = 1004;
const OPT_EVENTS: i32 = 1005;
const OPT_OUTPUT_FORMAT: i32 = 1006;
const OPT_MACHINE_READABLE: i32 = 1007;
const OPT_DIRECTION: i32 = 1008;

const OFFER_OPTS: &[OptDef] = &[
    opt("--recursive", ch('R'), Req::Nothing),
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--verbose", ch('v'), Req::Nothing),
];
const RECEIVE_OPTS: &[OptDef] = &[
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--verbose", ch('v'), Req::Nothing),
];
const LIST_OPTS: &[OptDef] = &[
    opt("--direction", OPT_DIRECTION, Req::String),
    opt("--verbose", ch('v'), Req::Nothing),
];
const STATUS_OPTS: &[OptDef] = &[opt("--wait", OPT_WAIT, Req::Nothing)];
const COPY_OPTS: &[OptDef] = &[
    opt("--format", OPT_FORMAT, Req::String),
    opt("--raw", OPT_RAW, Req::Nothing),
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--verbose", ch('v'), Req::Nothing),
];
const PASTE_OPTS: &[OptDef] = &[
    opt("--format", OPT_FORMAT, Req::String),
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--wait", OPT_WAIT, Req::U32),
    opt("--verbose", ch('v'), Req::Nothing),
];
const FORMATS_OPTS: &[OptDef] = &[opt("--machinereadable", OPT_MACHINE_READABLE, Req::Nothing)];
const SERVE_OPTS: &[OptDef] = &[
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--verbose", ch('v'), Req::Nothing),
];
const LISTEN_OPTS: &[OptDef] = &[
    opt("--events", OPT_EVENTS, Req::String),
    opt("--format", OPT_OUTPUT_FORMAT, Req::String),
    opt("--timeout", OPT_TIMEOUT, Req::U32),
    opt("--count", OPT_COUNT, Req::U32),
    opt("--machinereadable", OPT_MACHINE_READABLE, Req::Nothing),
    opt("--verbose", ch('v'), Req::Nothing),
];

pub fn parse_clipboard(_name: &str, args: &[String]) -> Result<Clipboard, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Clipboard);
    if args.len() < 2 {
        return Err(ctx.no_subcommand());
    }
    let vm = args[0].clone();
    let sub_name = args[1].as_str();
    let (scope, sub) = match sub_name {
        "set-mode" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_SET_MODE);
            let v = set_value(&ctx, args)?;
            let mode = match v.to_ascii_lowercase().as_str() {
                "disabled" => ClipboardMode::Disabled,
                "hosttoguest" => ClipboardMode::HostToGuest,
                "guesttohost" => ClipboardMode::GuestToHost,
                "bidirectional" => ClipboardMode::Bidirectional,
                _ => return Err(invalid_set_value(&ctx, args)),
            };
            (ctx.scope, ClipboardSub::SetMode(mode))
        }
        "set-filetransfers" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_SET_FILETRANSFERS);
            let v = set_value(&ctx, args)?;
            let on = match parse_bool(v) {
                Some(b) => b,
                None => return Err(invalid_set_value(&ctx, args)),
            };
            (ctx.scope, ClipboardSub::SetFileTransfers(on))
        }
        "transfer" => {
            ctx.set_subcommand(
                HELP_SCOPE_CLIPBOARD_TRANSFER_OFFER
                    | HELP_SCOPE_CLIPBOARD_TRANSFER_RECEIVE
                    | HELP_SCOPE_CLIPBOARD_TRANSFER_LIST
                    | HELP_SCOPE_CLIPBOARD_TRANSFER_CANCEL
                    | HELP_SCOPE_CLIPBOARD_TRANSFER_STATUS,
            );
            let sub = transfer(&mut ctx, args)?;
            (ctx.scope, sub)
        }
        "copy" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_COPY);
            (ctx.scope, copy(&ctx, args)?)
        }
        "paste" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_PASTE);
            (ctx.scope, paste(&ctx, args)?)
        }
        "formats" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_FORMATS);
            let mut g = GetOpt::new(args, FORMATS_OPTS, 2, INIT_OPTS_FIRST);
            let mut machine_readable = false;
            loop {
                match next(&ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == OPT_MACHINE_READABLE => machine_readable = true,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(s) => return Err(ctx.get_opt(Unhandled::NonOption(s))),
                }
            }
            (ctx.scope, ClipboardSub::Formats { machine_readable })
        }
        "reset" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_RESET);
            (ctx.scope, ClipboardSub::Reset)
        }
        "serve" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_SERVE);
            let mut g = GetOpt::new(args, SERVE_OPTS, 2, INIT_OPTS_FIRST);
            let (mut timeout_ms, mut verbosity) = (INDEFINITE_WAIT, 0u32);
            loop {
                match next(&ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == OPT_TIMEOUT => timeout_ms = o.value.u32(),
                    Next::Opt(o) if o.id == ch('v') => verbosity += 1,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(s) => return Err(ctx.get_opt(Unhandled::NonOption(s))),
                }
            }
            (
                ctx.scope,
                ClipboardSub::Serve {
                    timeout_ms,
                    verbosity,
                },
            )
        }
        "listen" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_LISTEN);
            (ctx.scope, listen(&ctx, args)?)
        }
        other => return Err(ctx.unknown_subcommand(other)),
    };
    Ok(Clipboard { vm, scope, sub })
}

fn next(ctx: &Ctx, g: &mut GetOpt) -> Result<Next, CliError> {
    g.next().map_err(|e| ctx.get_opt(e))
}

fn set_value<'a>(ctx: &Ctx, args: &'a [String]) -> Result<&'a str, CliError> {
    if args.len() <= 2 {
        return Err(ctx.syntax(format!("Missing argument to '{}'.", args[1])));
    }
    if args.len() > 3 {
        return Err(ctx.syntax(format!("Too many arguments to '{}'.", args[1])));
    }
    Ok(&args[2])
}

fn invalid_set_value(ctx: &Ctx, args: &[String]) -> CliError {
    ctx.syntax(format!("Invalid '{}' argument '{}'.", args[1], args[2]))
}

/// parseBool (VBoxManageDisk.cpp).
fn parse_bool(s: &str) -> Option<bool> {
    let l = s.to_ascii_lowercase();
    match l.as_str() {
        "on" | "yes" | "true" | "enable" | "enabled" => Some(true),
        "off" | "no" | "false" | "disable" | "disabled" => Some(false),
        _ if s == "1" => Some(true),
        _ if s == "0" => Some(false),
        _ => None,
    }
}

/// shclParseTransferId: a complete, non-zero RTStrToUInt32Ex conversion.
fn transfer_id(s: &str) -> Result<u32, CliError> {
    let p = str_to_u32_ex(s, 0);
    if !p.status.is_success() || p.consumed != s.len() || p.value == 0 {
        return Err(failure(format!("Invalid clipboard transfer ID '{s}'.")));
    }
    Ok(p.value)
}

fn transfer(ctx: &mut Ctx, args: &[String]) -> Result<ClipboardSub, CliError> {
    if args.len() <= 2 {
        return Err(ctx.syntax("Missing clipboard transfer subcommand."));
    }
    let sub = args[2].as_str();
    match sub {
        "offer" | "send" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_TRANSFER_OFFER);
            let mut g = GetOpt::new(args, OFFER_OPTS, 3, INIT_OPTS_FIRST);
            let (mut sources, mut recursive, mut timeout_ms, mut verbosity) =
                (Vec::new(), false, INDEFINITE_WAIT, 0u32);
            loop {
                match next(ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == ch('R') => recursive = true,
                    Next::Opt(o) if o.id == OPT_TIMEOUT => timeout_ms = o.value.u32(),
                    Next::Opt(o) if o.id == ch('v') => verbosity += 1,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(s) => {
                        if s.is_empty() {
                            return Err(
                                ctx.syntax("Empty source path for clipboard transfer offer.")
                            );
                        }
                        sources.push(s);
                    }
                }
            }
            if sources.is_empty() {
                return Err(ctx.syntax("Missing source path for clipboard transfer offer."));
            }
            return Ok(ClipboardSub::TransferOffer {
                sources,
                recursive,
                timeout_ms,
                verbosity,
            });
        }
        "receive" | "recv" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_TRANSFER_RECEIVE);
            let mut g = GetOpt::new(args, RECEIVE_OPTS, 3, INIT_OPTS_FIRST);
            let (mut destination, mut timeout_ms, mut verbosity): (Option<String>, u32, u32) =
                (None, INDEFINITE_WAIT, 0);
            loop {
                match next(ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == OPT_TIMEOUT => timeout_ms = o.value.u32(),
                    Next::Opt(o) if o.id == ch('v') => verbosity += 1,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(s) => {
                        if destination.is_some() {
                            return Err(ctx.syntax("Too many destination paths specified."));
                        }
                        destination = Some(s);
                    }
                }
            }
            let Some(destination) = destination.filter(|d| !d.is_empty()) else {
                return Err(ctx.syntax("Missing destination path for clipboard transfer receive."));
            };
            return Ok(ClipboardSub::TransferReceive {
                destination,
                timeout_ms,
                verbosity,
            });
        }
        "list" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_TRANSFER_LIST);
            let mut g = GetOpt::new(args, LIST_OPTS, 3, INIT_OPTS_FIRST);
            let (mut direction, mut verbosity) = (TransferDirection::Any, 0u32);
            loop {
                match next(ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == OPT_DIRECTION => {
                        let d = o.value.as_str();
                        if d.is_empty() {
                            return Err(failure("Clipboard transfer direction must not be empty."));
                        }
                        direction = match d.to_ascii_lowercase().as_str() {
                            "any" => TransferDirection::Any,
                            "to-guest" => TransferDirection::ToGuest,
                            "to-host" => TransferDirection::ToHost,
                            _ => {
                                return Err(failure(format!(
                                    "Invalid clipboard transfer direction '{d}'. Use any, to-guest, or to-host."
                                )));
                            }
                        };
                    }
                    Next::Opt(o) if o.id == ch('v') => verbosity += 1,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(_) => {
                        return Err(ctx.syntax(
                            "The clipboard transfer list command takes no positional operands.",
                        ));
                    }
                }
            }
            return Ok(ClipboardSub::TransferList {
                direction,
                verbosity,
            });
        }
        _ => {}
    }

    let is_action = |s: &str| s == "cancel" || s == "status";
    let (action, transfer_id, first) = if is_action(sub) {
        (sub, 0, 3)
    } else {
        let id = transfer_id(sub)?;
        if args.len() <= 3 {
            return Err(ctx.syntax("Missing clipboard transfer action."));
        }
        (args[3].as_str(), id, 4)
    };
    match action {
        "cancel" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_TRANSFER_CANCEL);
            let mut g = GetOpt::new(args, &[], first, INIT_OPTS_FIRST);
            match next(ctx, &mut g)? {
                Next::End => Ok(ClipboardSub::TransferCancel { transfer_id }),
                Next::NonOption(_) => Err(ctx
                    .syntax("The clipboard transfer cancel command takes no positional operands.")),
                Next::Opt(o) => Err(ctx.get_opt(Unhandled::Opt(o))),
            }
        }
        "status" => {
            ctx.set_subcommand(HELP_SCOPE_CLIPBOARD_TRANSFER_STATUS);
            let mut g = GetOpt::new(args, STATUS_OPTS, first, INIT_OPTS_FIRST);
            let mut wait = false;
            loop {
                match next(ctx, &mut g)? {
                    Next::End => break,
                    Next::Opt(o) if o.id == OPT_WAIT => wait = true,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(_) => {
                        return Err(ctx.syntax(
                            "The clipboard transfer status command takes no positional operands.",
                        ));
                    }
                }
            }
            Ok(ClipboardSub::TransferStatus { transfer_id, wait })
        }
        other => Err(ctx.syntax(format!("Unknown clipboard transfer action '{other}'."))),
    }
}

fn copy(ctx: &Ctx, args: &[String]) -> Result<ClipboardSub, CliError> {
    let mut g = GetOpt::new(args, COPY_OPTS, 2, INIT_OPTS_FIRST);
    let mut format = CLIPBOARD_DEFAULT_FORMAT.to_string();
    let (mut format_specified, mut raw, mut timeout_ms, mut verbosity) =
        (false, false, INDEFINITE_WAIT, 0u32);
    loop {
        match next(ctx, &mut g)? {
            Next::End => break,
            Next::Opt(o) if o.id == OPT_FORMAT => {
                format = o.value.as_str().to_string();
                format_specified = true;
            }
            Next::Opt(o) if o.id == OPT_RAW => raw = true,
            Next::Opt(o) if o.id == OPT_TIMEOUT => timeout_ms = o.value.u32(),
            Next::Opt(o) if o.id == ch('v') => verbosity += 1,
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
            Next::NonOption(_) => {
                return Err(ctx.syntax(
                    "The clipboard copy command reads data from standard input; use 'clipboard <vm> transfer offer' for file transfers.",
                ));
            }
        }
    }
    if format.is_empty() {
        return Err(failure("Clipboard MIME type must not be empty."));
    }
    if raw && !format_specified {
        return Err(failure(
            "--raw requires --format; generic binary clipboard data is not supported.",
        ));
    }
    Ok(ClipboardSub::Copy {
        format,
        format_specified,
        raw,
        timeout_ms,
        verbosity,
    })
}

fn paste(ctx: &Ctx, args: &[String]) -> Result<ClipboardSub, CliError> {
    let mut g = GetOpt::new(args, PASTE_OPTS, 2, INIT_OPTS_FIRST);
    let (mut format, mut timeout_ms, mut verbosity): (Option<String>, u32, u32) =
        (None, INDEFINITE_WAIT, 0);
    loop {
        match next(ctx, &mut g)? {
            Next::End => break,
            Next::Opt(o) if o.id == OPT_FORMAT => format = Some(o.value.as_str().to_string()),
            Next::Opt(o) if o.id == OPT_TIMEOUT || o.id == OPT_WAIT => timeout_ms = o.value.u32(),
            Next::Opt(o) if o.id == ch('v') => verbosity += 1,
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
            Next::NonOption(_) => {
                return Err(ctx.syntax(
                    "The clipboard paste command writes data to standard output; use 'clipboard <vm> transfer receive' for file transfers.",
                ));
            }
        }
    }
    if format.as_deref() == Some("") {
        return Err(failure("Clipboard MIME type must not be empty."));
    }
    Ok(ClipboardSub::Paste {
        format,
        timeout_ms,
        verbosity,
    })
}

fn listen(ctx: &Ctx, args: &[String]) -> Result<ClipboardSub, CliError> {
    let mut g = GetOpt::new(args, LISTEN_OPTS, 2, INIT_OPTS_FIRST);
    let mut events_arg: Option<String> = None;
    let mut format = ListenFormat::Human;
    let (mut timeout_ms, mut count, mut verbosity) = (INDEFINITE_WAIT, u32::MAX, 0u32);
    loop {
        match next(ctx, &mut g)? {
            Next::End => break,
            Next::Opt(o) if o.id == OPT_EVENTS => events_arg = Some(o.value.as_str().to_string()),
            Next::Opt(o) if o.id == OPT_OUTPUT_FORMAT => {
                let v = o.value.as_str();
                format = match v.to_ascii_lowercase().as_str() {
                    "human" => ListenFormat::Human,
                    "json" => ListenFormat::Json,
                    "machinereadable" => ListenFormat::MachineReadable,
                    _ => return Err(argument(format!("Invalid --format argument '{v}'."))),
                };
            }
            Next::Opt(o) if o.id == OPT_TIMEOUT => timeout_ms = o.value.u32(),
            Next::Opt(o) if o.id == OPT_COUNT => {
                count = match o.value.u32() {
                    0 => u32::MAX,
                    n => n,
                }
            }
            Next::Opt(o) if o.id == OPT_MACHINE_READABLE => format = ListenFormat::MachineReadable,
            Next::Opt(o) if o.id == ch('v') => verbosity += 1,
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
            Next::NonOption(s) => return Err(ctx.get_opt(Unhandled::NonOption(s))),
        }
    }
    let raw = events_arg.unwrap_or_default();
    let Some(events) = parse_events(&raw) else {
        return Err(argument(format!("Invalid --events argument '{raw}'.")));
    };
    Ok(ClipboardSub::Listen {
        events,
        format,
        timeout_ms,
        count,
        verbosity,
    })
}

/// shclHandleListenParseEventList: RTStrSplit drops empty items.
fn parse_events(s: &str) -> Option<Vec<ClipboardEvent>> {
    if s.is_empty() {
        return Some(ClipboardEvent::ALL.to_vec());
    }
    let mut v = Vec::new();
    for item in s.split(',').filter(|i| !i.is_empty()) {
        v.push(match item.to_ascii_lowercase().as_str() {
            "source" | "source-changed" => ClipboardEvent::SourceChanged,
            "format" | "format-changed" => ClipboardEvent::FormatChanged,
            "data" | "data-changed" => ClipboardEvent::DataChanged,
            "data-requested" | "request" => ClipboardEvent::DataRequested,
            "transfer" => ClipboardEvent::Transfer,
            "error" => ClipboardEvent::Error,
            "mode" => ClipboardEvent::ModeChanged,
            "file-transfer-mode" => ClipboardEvent::FileTransferModeChanged,
            _ => return None,
        });
    }
    (!v.is_empty()).then_some(v)
}
