// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Exit codes, the early-exit report type and the VBoxManage error/usage
//! message forms (errorSyntax, errorGetOpt, errorArgument, RTMsgError...).

use crate::getopt::{GetOptError, ID_HELP, ID_VERSION, Opt};
use crate::help::{self, HelpCmd};

/// Program name used in message prefixes.
pub const PROG: &str = "VBoxManage";
/// Version reported by `--version` and the logo.
pub const VERSION: &str = "7.2.97";
/// Build revision reported by `--version`.
pub const REVISION: u32 = 112403;
/// Build type reported by `--dump-build-type`.
pub const BUILD_TYPE: &str = "release";
/// Copyright year in the logo.
pub const COPYRIGHT_YEAR: &str = "2026";

/// RTEXITCODE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExitCode {
    Success = 0,
    Failure = 1,
    Syntax = 2,
}

impl ExitCode {
    pub fn code(self) -> i32 {
        self as i32
    }
}

/// Output stream of a piece of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// One element of an early-exit report. Rendering is deferred because the
/// help layout depends on the terminal width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// The product banner, printed at most once per process.
    Logo,
    /// Verbatim text.
    Text(String),
    /// RTMsgError: every line prefixed with `VBoxManage: error: `.
    Error(String),
    /// RTMsgWarning: every line prefixed with `VBoxManage: warning: `.
    Warning(String),
    /// RTMsgInfo: every line prefixed with `VBoxManage: info: `.
    Info(String),
    /// printUsage for a command and subcommand scope.
    Usage { cmd: HelpCmd, scope: u64 },
    /// printHelp for a command and subcommand scope.
    Help { cmd: HelpCmd, scope: u64 },
    /// errorSyntax: logo, error, blank line, usage, and the error again when
    /// the usage is 16 lines or longer.
    SyntaxError { msg: String, cmd: HelpCmd, scope: u64 },
    /// errorGetOpt failure path: logo, error, usage (no blank line), and the
    /// error again after a blank line when the usage is long.
    GetOptError { msg: String, cmd: HelpCmd, scope: u64 },
}

/// A complete early-exit report: what to print and with which exit code.
/// Help and version requests are reports too, with a zero exit code.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.render_plain())]
pub struct CliError {
    pub code: ExitCode,
    pub pieces: Vec<(Stream, Piece)>,
}

/// Rendered report text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub stdout: String,
    pub stderr: String,
}

/// Per-process rendering state: terminal widths and whether the logo was shown.
#[derive(Clone, Debug)]
pub struct RenderCtx {
    pub stdout_width: usize,
    pub stderr_width: usize,
    pub logo_shown: bool,
}

impl Default for RenderCtx {
    fn default() -> Self {
        RenderCtx { stdout_width: help::DEFAULT_WIDTH, stderr_width: help::DEFAULT_WIDTH, logo_shown: false }
    }
}

/// The banner `showLogo` prints.
pub fn logo_text() -> String {
    format!(
        "Oracle VirtualBox Command Line Management Interface Version {VERSION}\nCopyright (C) 2005-{COPYRIGHT_YEAR} Oracle and/or its affiliates\n\n"
    )
}

/// The `-V`/`--version` line.
pub fn version_line() -> String {
    format!("{VERSION}r{REVISION}\n")
}

fn msg_lines(out: &mut String, prefix: &str, msg: &str) {
    if msg.is_empty() || msg == "\n" {
        out.push('\n');
        return;
    }
    let mut rest = msg;
    loop {
        match rest.find('\n') {
            None => {
                out.push_str(&format!("{PROG}: {prefix}{rest}\n"));
                break;
            }
            Some(0) => out.push('\n'),
            Some(p) => out.push_str(&format!("{PROG}: {prefix}{}\n", &rest[..p])),
        }
        rest = &rest[rest.find('\n').unwrap() + 1..];
        if rest.is_empty() {
            break;
        }
    }
}

/// RTMsgError formatting.
pub fn format_error(msg: &str) -> String {
    let mut s = String::new();
    msg_lines(&mut s, "error: ", msg);
    s
}

/// RTMsgWarning formatting.
pub fn format_warning(msg: &str) -> String {
    let mut s = String::new();
    msg_lines(&mut s, "warning: ", msg);
    s
}

/// RTMsgInfo formatting.
pub fn format_info(msg: &str) -> String {
    let mut s = String::new();
    msg_lines(&mut s, "info: ", msg);
    s
}

const ERROR_REPEAT_AFTER_USAGE_LENGTH: u32 = 16;

impl CliError {
    pub fn new(code: ExitCode) -> CliError {
        CliError { code, pieces: Vec::new() }
    }

    pub fn push(mut self, stream: Stream, piece: Piece) -> CliError {
        self.pieces.push((stream, piece));
        self
    }

    /// True for help and version requests.
    pub fn is_success(&self) -> bool {
        self.code == ExitCode::Success
    }

    /// Renders with the given per-process state.
    pub fn render(&self, ctx: &mut RenderCtx) -> Rendered {
        let mut r = Rendered::default();
        for (stream, piece) in &self.pieces {
            let width = match stream {
                Stream::Stdout => ctx.stdout_width,
                Stream::Stderr => ctx.stderr_width,
            };
            let mut s = String::new();
            match piece {
                Piece::Logo => {
                    if !ctx.logo_shown {
                        s.push_str(&logo_text());
                        ctx.logo_shown = true;
                    }
                }
                Piece::Text(t) => s.push_str(t),
                Piece::Error(m) => msg_lines(&mut s, "error: ", m),
                Piece::Warning(m) => msg_lines(&mut s, "warning: ", m),
                Piece::Info(m) => msg_lines(&mut s, "info: ", m),
                Piece::Usage { cmd, scope } => s.push_str(&help::usage(*cmd, *scope, width).0),
                Piece::Help { cmd, scope } => s.push_str(&help::full_help(*cmd, *scope, width)),
                Piece::SyntaxError { msg, cmd, scope } => {
                    if !ctx.logo_shown {
                        s.push_str(&logo_text());
                        ctx.logo_shown = true;
                    }
                    msg_lines(&mut s, "error: ", msg);
                    s.push('\n');
                    let (u, lines) = help::usage(*cmd, *scope, width);
                    s.push_str(&u);
                    if lines >= ERROR_REPEAT_AFTER_USAGE_LENGTH {
                        s.push('\n');
                        msg_lines(&mut s, "error: ", msg);
                    }
                }
                Piece::GetOptError { msg, cmd, scope } => {
                    if !ctx.logo_shown {
                        s.push_str(&logo_text());
                        ctx.logo_shown = true;
                    }
                    msg_lines(&mut s, "error: ", msg);
                    let (u, lines) = help::usage(*cmd, *scope, width);
                    s.push_str(&u);
                    if lines >= ERROR_REPEAT_AFTER_USAGE_LENGTH {
                        s.push('\n');
                        msg_lines(&mut s, "error: ", msg);
                    }
                }
            }
            match stream {
                Stream::Stdout => r.stdout.push_str(&s),
                Stream::Stderr => r.stderr.push_str(&s),
            }
        }
        r
    }

    /// Renders with default widths and a fresh logo state, stdout then stderr.
    pub fn render_plain(&self) -> String {
        let r = self.render(&mut RenderCtx::default());
        format!("{}{}", r.stdout, r.stderr)
    }
}

/// errorGetOptWorker message text.
pub fn getopt_error_message(e: &GetOptError) -> String {
    match e {
        GetOptError::UnknownOption { arg, .. } => format!("Unknown option: {arg}"),
        // IPRT prints the RTGETOPTDEF pointer reinterpreted as a string here;
        // we print the offending value instead.
        GetOptError::InvalidArgumentFormat { value, .. } => format!("Invalid argument format: {value}"),
        other => match other.def() {
            Some(d) => format!("{}: {}", d.long, other.status_text()),
            None => other.status_text().to_string(),
        },
    }
}

/// What a handler failed to handle, as passed to errorGetOpt.
#[derive(Clone, Debug, PartialEq)]
pub enum Unhandled {
    /// VINF_GETOPT_NOT_OPTION.
    NonOption(String),
    /// A recognised option the handler has no case for.
    Opt(Opt),
    /// An RTGetOpt error.
    Err(GetOptError),
}

impl From<GetOptError> for Unhandled {
    fn from(e: GetOptError) -> Self {
        Unhandled::Err(e)
    }
}

fn unhandled_message(u: &Unhandled) -> String {
    match u {
        Unhandled::NonOption(s) => format!("Invalid parameter '{s}'"),
        Unhandled::Opt(o) => {
            let c = o.id;
            if (0x20..0x7f).contains(&c) {
                format!("Invalid option -{}", c as u8 as char)
            } else {
                format!("Invalid option case {c}")
            }
        }
        Unhandled::Err(e) => getopt_error_message(e),
    }
}

/// The help/error context of the command being parsed: mirrors VBoxManage's
/// current command and current subcommand scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ctx {
    pub cmd: HelpCmd,
    pub scope: u64,
}

impl Ctx {
    /// setCurrentCommand.
    pub fn new(cmd: HelpCmd) -> Ctx {
        Ctx { cmd, scope: help::SCOPE_GLOBAL }
    }

    /// setCurrentSubcommand.
    pub fn set_subcommand(&mut self, scope: u64) {
        self.scope = scope;
    }

    /// errorSyntax.
    pub fn syntax(&self, msg: impl Into<String>) -> CliError {
        CliError::new(ExitCode::Syntax).push(
            Stream::Stderr,
            Piece::SyntaxError { msg: msg.into(), cmd: self.cmd, scope: self.scope },
        )
    }

    /// errorNoSubcommand.
    pub fn no_subcommand(&self) -> CliError {
        self.syntax("No subcommand specified")
    }

    /// errorUnknownSubcommand: full help for `--help`, `-h`, `-?`.
    pub fn unknown_subcommand(&self, sub: &str) -> CliError {
        if sub == "--help" || sub == "-h" || sub == "-?" {
            return self.full_help();
        }
        self.syntax(format!("Unknown subcommand: {sub}"))
    }

    /// errorTooManyParameters for the first unwanted argument and those after it.
    pub fn too_many_parameters(&self, rest: &[String]) -> CliError {
        for a in rest {
            if a == "--help" || a == "-h" || a == "-?" {
                return self.full_help();
            }
            if a == "--" {
                break;
            }
        }
        self.syntax("Too many parameters")
    }

    /// errorGetOpt: handles the implicit `-V` and `-h` and reports anything else.
    pub fn get_opt(&self, u: impl Into<Unhandled>) -> CliError {
        let u = u.into();
        if let Unhandled::Opt(o) = &u {
            if o.id == ID_VERSION {
                return CliError::new(ExitCode::Success).push(Stream::Stdout, Piece::Text(version_line()));
            }
            if o.id == ID_HELP {
                return self.full_help();
            }
        }
        CliError::new(ExitCode::Syntax).push(
            Stream::Stderr,
            Piece::GetOptError { msg: unhandled_message(&u), cmd: self.cmd, scope: self.scope },
        )
    }

    /// errorFetchValue: `n` counts the RTGetOpt value as 0 and the first fetch as 1.
    pub fn fetch_value(&self, n: u32, option: &str, e: &GetOptError) -> CliError {
        let msg = match e {
            GetOptError::RequiredArgumentMissing { .. } => {
                let suffix = match n {
                    1 => "st",
                    2 => "nd",
                    3 => "rd",
                    _ => "th",
                };
                format!("Missing the {n}{suffix} value for option {option}")
            }
            other => getopt_error_message(other),
        };
        CliError::new(ExitCode::Syntax).push(Stream::Stderr, Piece::Logo).push(Stream::Stderr, Piece::Error(msg))
    }

    /// printHelp to stdout with a success exit code.
    pub fn full_help(&self) -> CliError {
        CliError::new(ExitCode::Success).push(Stream::Stdout, Piece::Help { cmd: self.cmd, scope: self.scope })
    }

    /// printUsage to stdout with the given exit code.
    pub fn usage(&self, code: ExitCode) -> CliError {
        CliError::new(code).push(Stream::Stdout, Piece::Usage { cmd: self.cmd, scope: self.scope })
    }
}

/// errorArgument: plain error line, syntax exit code, no usage.
pub fn argument(msg: impl Into<String>) -> CliError {
    CliError::new(ExitCode::Syntax).push(Stream::Stderr, Piece::Error(msg.into()))
}

/// RTMsgErrorExit(RTEXITCODE_FAILURE, ...) / RTMsgErrorExitFailure.
pub fn failure(msg: impl Into<String>) -> CliError {
    CliError::new(ExitCode::Failure).push(Stream::Stderr, Piece::Error(msg.into()))
}

/// RTMsgErrorExit with an explicit exit code.
pub fn error_exit(code: ExitCode, msg: impl Into<String>) -> CliError {
    CliError::new(code).push(Stream::Stderr, Piece::Error(msg.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_prefix_per_line() {
        assert_eq!(format_error("a\nb"), "VBoxManage: error: a\nVBoxManage: error: b\n");
        assert_eq!(format_error("a\n\nb"), "VBoxManage: error: a\n\nVBoxManage: error: b\n");
        assert_eq!(format_error("a\n"), "VBoxManage: error: a\n");
    }

    #[test]
    fn logo_once() {
        let mut ctx = RenderCtx::default();
        let e = CliError::new(ExitCode::Syntax).push(Stream::Stdout, Piece::Logo).push(Stream::Stderr, Piece::Logo);
        let r = e.render(&mut ctx);
        assert!(r.stdout.starts_with("Oracle VirtualBox Command Line Management Interface Version 7.2.97\n"));
        assert!(r.stderr.is_empty());
    }
}
