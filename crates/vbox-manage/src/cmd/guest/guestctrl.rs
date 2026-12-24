// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VBoxManage guestcontrol` (VBoxManageGuestCtrl.cpp).

use super::INDEFINITE_WAIT;
use crate::error::{CliError, Ctx, Piece, Stream, Unhandled};
use crate::getopt::{GetOpt, INIT_OPTS_FIRST, Next, Opt, OptDef, Req, ch, opt};
use crate::help::*;
use crate::values::{NumStatus, str_to_u32_ex};

/// A message VBoxManage printed while parsing.
pub type Notice = (Stream, Piece);

/// Where a `--password`/`--passwordfile` value comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordSource {
    Literal(String),
    /// Read with readPasswordFile when applied.
    File(String),
}

/// The common options (`--username`, `--password`, ...) as given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Credentials {
    /// `None` means the host user name (RTProcQueryUsername).
    pub username: Option<String>,
    /// Applied in order; the last one wins.
    pub password: Vec<PasswordSource>,
    pub domain: Option<String>,
}

impl Credentials {
    /// Applies the password sources in order like gctlCtxSetOption, returning
    /// the final password (`None` when never set) and the "given more than
    /// once" warnings to print. `read_file` is readPasswordFile.
    pub fn resolve_password(
        &self,
        read_file: &mut dyn FnMut(&str) -> Result<String, CliError>,
    ) -> Result<(Option<String>, Vec<Notice>), CliError> {
        let mut pw: Option<String> = None;
        let mut warnings = Vec::new();
        for src in &self.password {
            match src {
                PasswordSource::Literal(s) => {
                    if pw.as_deref().is_some_and(|p| !p.is_empty()) {
                        warnings.push((
                            Stream::Stderr,
                            Piece::Warning("Password is given more than once.".into()),
                        ));
                    }
                    pw = Some(s.clone());
                }
                PasswordSource::File(f) => pw = Some(read_file(f)?),
            }
        }
        Ok((pw, warnings))
    }
}

/// Output conversion of `run --dos2unix` / `--unix2dos`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StreamTransform {
    #[default]
    None,
    Dos2Unix,
    Unix2Dos,
}

/// `run` and `start`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunArgs {
    /// `--exe`, or the first operand.
    pub image: String,
    pub arg0: Option<String>,
    pub cwd: Option<String>,
    /// `--putenv` entries in order (`NAME=value` or `NAME` to unset).
    pub env: Vec<String>,
    /// Operands after the image.
    pub args: Vec<String>,
    /// 0 means no timeout.
    pub timeout_ms: u32,
    pub unquoted_args: bool,
    pub ignore_orphaned_processes: bool,
    pub profile: bool,
    pub transform: StreamTransform,
    /// Defaults to true for `run`, always false for `start`.
    pub wait_stdout: bool,
    pub wait_stderr: bool,
}

impl RunArgs {
    /// The argument vector handed to the guest: arg0 (or the image) first.
    pub fn argv(&self) -> Vec<String> {
        let mut v = Vec::with_capacity(self.args.len() + 1);
        v.push(self.arg0.clone().unwrap_or_else(|| self.image.clone()));
        v.extend(self.args.iter().cloned());
        v
    }
}

/// `copyfrom` and `copyto`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopyArgs {
    pub sources: Vec<String>,
    /// For `copyfrom` the executor makes this absolute (RTPathAbs) before use.
    pub destination: String,
    pub dereference: bool,
    pub no_replace: bool,
    pub recursive: bool,
    pub update: bool,
}

/// `waitrunlevel` targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunLevel {
    System,
    Userland,
    Desktop,
}

/// The guestcontrol subcommands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestControlSub {
    Run(RunArgs),
    Start(RunArgs),
    CopyFrom(CopyArgs),
    CopyTo(CopyArgs),
    Mkdir {
        mode: u32,
        parents: bool,
        dirs: Vec<String>,
    },
    Rmdir {
        recursive: bool,
        dirs: Vec<String>,
    },
    /// An empty list is valid and does nothing (VBoxManage's force default).
    Rm {
        files: Vec<String>,
    },
    Mv {
        sources: Vec<String>,
        destination: String,
    },
    Mktemp {
        template: String,
        mode: u32,
        directory: bool,
        secure: bool,
        tmpdir: Option<String>,
    },
    Mount,
    FsInfo {
        human_readable: bool,
        total: bool,
        paths: Vec<String>,
    },
    Stat {
        paths: Vec<String>,
    },
    List {
        all: bool,
        sessions: bool,
        processes: bool,
        files: bool,
    },
    /// Exactly one of `session_id` / `session_name` is set.
    CloseProcess {
        session_id: Option<u32>,
        session_name: Option<String>,
        pids: Vec<u32>,
    },
    /// Exactly one of `session_id` / `session_name` is set; `--all` is name `*`.
    CloseSession {
        session_id: Option<u32>,
        session_name: Option<String>,
    },
    /// `source` is made absolute by the executor; `None` means the default
    /// Guest Additions ISO.
    UpdateGa {
        source: Option<String>,
        args: Vec<String>,
        reboot: bool,
        verify: bool,
        wait_ready: bool,
        wait_start: bool,
    },
    /// `run_level: None` is reported by the executor after opening the VM
    /// session, as VBoxManage does: `ctx().syntax("Missing run level to wait for")`.
    WaitRunLevel {
        run_level: Option<RunLevel>,
        timeout_ms: u32,
    },
    Watch {
        timeout_ms: u32,
    },
}

/// A parsed `guestcontrol` command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestControl {
    pub vm: String,
    /// The subcommand as typed (`mkdir`, `md`, `createdir`, ...).
    pub subcommand: String,
    /// The help scope of the subcommand.
    pub scope: u64,
    /// True for the commands that use no guest session (GCTLCMDCTX_F_SESSION_ANONYMOUS).
    pub anonymous: bool,
    pub credentials: Credentials,
    pub verbose: u32,
    /// Warnings and notes VBoxManage printed while parsing, in order.
    pub notices: Vec<Notice>,
    pub sub: GuestControlSub,
}

impl GuestControl {
    /// The help context of the subcommand, for errors the executor reports
    /// (`No user name specified!` when the resolved user name is empty).
    pub fn ctx(&self) -> Ctx {
        let mut c = Ctx::new(HelpCmd::Guestcontrol);
        c.set_subcommand(self.scope);
        c
    }
}

const OPT_USER: i32 = 999;
const OPT_PASSWORD: i32 = 998;
const OPT_PASSWORD_FILE: i32 = 997;
const OPT_DOMAIN: i32 = 996;

macro_rules! common_opts {
    ($($extra:expr),* $(,)?) => {
        &[
            opt("--user", OPT_USER, Req::String),
            opt("--username", OPT_USER, Req::String),
            opt("--passwordfile", OPT_PASSWORD_FILE, Req::String),
            opt("--password", OPT_PASSWORD, Req::String),
            opt("--domain", OPT_DOMAIN, Req::String),
            opt("--quiet", ch('q'), Req::Nothing),
            opt("--verbose", ch('v'), Req::Nothing),
            $($extra),*
        ]
    };
}

const COMMON: &[OptDef] = common_opts!();

const RUN_IGNORE_ORPHANED: i32 = 1000;
const RUN_NO_PROFILE: i32 = 1001;
const RUN_PROFILE: i32 = 1002;
const RUN_DOS2UNIX: i32 = 1003;
const RUN_UNIX2DOS: i32 = 1004;
const RUN_WAIT_STDOUT: i32 = 1005;
const RUN_NO_WAIT_STDOUT: i32 = 1006;
const RUN_WAIT_STDERR: i32 = 1007;
const RUN_NO_WAIT_STDERR: i32 = 1008;

const RUN_OPTS: &[OptDef] = common_opts!(
    opt("--arg0", ch('0'), Req::String),
    opt("--cwd", ch('C'), Req::String),
    opt("--putenv", ch('E'), Req::String),
    opt("--exe", ch('e'), Req::String),
    opt("--timeout", ch('t'), Req::U32),
    opt("--unquoted-args", ch('u'), Req::Nothing),
    opt(
        "--ignore-orphaned-processes",
        RUN_IGNORE_ORPHANED,
        Req::Nothing
    ),
    opt("--no-profile", RUN_NO_PROFILE, Req::Nothing),
    opt("--profile", RUN_PROFILE, Req::Nothing),
    opt("--dos2unix", RUN_DOS2UNIX, Req::Nothing),
    opt("--unix2dos", RUN_UNIX2DOS, Req::Nothing),
    opt("--no-wait-stdout", RUN_NO_WAIT_STDOUT, Req::Nothing),
    opt("--wait-stdout", RUN_WAIT_STDOUT, Req::Nothing),
    opt("--no-wait-stderr", RUN_NO_WAIT_STDERR, Req::Nothing),
    opt("--wait-stderr", RUN_WAIT_STDERR, Req::Nothing),
);
const RUN_ONLY_COUNT: usize = 6;

const COPY_OPTS: &[OptDef] = common_opts!(
    opt("--follow", ch('L'), Req::Nothing),
    opt("--dereference", ch('L'), Req::Nothing),
    opt("--no-replace", ch('n'), Req::Nothing),
    opt("--recursive", ch('R'), Req::Nothing),
    opt("--target-directory", ch('t'), Req::String),
    opt("--update", ch('u'), Req::Nothing),
);

const MKDIR_OPTS: &[OptDef] = common_opts!(
    opt("--mode", ch('m'), Req::U32),
    opt("--parents", ch('P'), Req::Nothing)
);

const RMDIR_OPTS: &[OptDef] = common_opts!(opt("--recursive", ch('R'), Req::Nothing));

const RM_OPTS: &[OptDef] = common_opts!(opt("--force", ch('f'), Req::Nothing));

const MKTEMP_OPTS: &[OptDef] = common_opts!(
    opt("--mode", ch('m'), Req::U32),
    opt("--directory", ch('D'), Req::Nothing),
    opt("--secure", ch('s'), Req::Nothing),
    opt("--tmpdir", ch('t'), Req::String),
);

const FSINFO_TOTAL: i32 = 1000;
const FSINFO_OPTS: &[OptDef] = common_opts!(
    opt("--human-readable", ch('h'), Req::Nothing),
    opt("--total", FSINFO_TOTAL, Req::Nothing),
);

const STAT_OPTS: &[OptDef] = common_opts!(
    opt("--dereference", ch('L'), Req::Nothing),
    opt("--file-system", ch('f'), Req::Nothing),
    opt("--format", ch('c'), Req::String),
    opt("--terse", ch('t'), Req::Nothing),
);

const UGA_REBOOT: i32 = 1000;
const UGA_SOURCE: i32 = 1001;
const UGA_TIMEOUT: i32 = 1002;
const UGA_VERIFY: i32 = 1003;
const UGA_WAIT_READY: i32 = 1004;
const UGA_WAIT_START: i32 = 1005;
const UGA_OPTS: &[OptDef] = common_opts!(
    opt("--reboot", UGA_REBOOT, Req::Nothing),
    opt("--source", UGA_SOURCE, Req::String),
    opt("--timeout", UGA_TIMEOUT, Req::U32),
    opt("--verify", UGA_VERIFY, Req::Nothing),
    opt("--wait-ready", UGA_WAIT_READY, Req::Nothing),
    opt("--wait-start", UGA_WAIT_START, Req::Nothing),
);

const WRL_TIMEOUT: i32 = 1000;
const WRL_OPTS: &[OptDef] = common_opts!(opt("--timeout", WRL_TIMEOUT, Req::U32));

const CLOSEPROCESS_OPTS: &[OptDef] = common_opts!(
    opt("--session-id", ch('i'), Req::U32),
    opt("--session-name", ch('n'), Req::String),
);

const CLOSESESSION_ALL: i32 = 2000;
const CLOSESESSION_OPTS: &[OptDef] = common_opts!(
    opt("--all", CLOSESESSION_ALL, Req::Nothing),
    opt("--session-id", ch('i'), Req::U32),
    opt("--session-name", ch('n'), Req::String),
);

const WATCH_OPTS: &[OptDef] = common_opts!(opt("--timeout", ch('t'), Req::U32));

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handler {
    Run,
    Start,
    CopyFrom,
    CopyTo,
    Mkdir,
    Rmdir,
    Rm,
    Mv,
    Mktemp,
    Mount,
    FsInfo,
    Stat,
    CloseProcess,
    CloseSession,
    List,
    Watch,
    UpdateGa,
    WaitRunLevel,
}

/// s_aCmdDefs: name, handler, help scope, anonymous session.
const CMD_DEFS: &[(&str, Handler, u64, bool)] = &[
    ("run", Handler::Run, HELP_SCOPE_GUESTCONTROL_RUN, false),
    (
        "start",
        Handler::Start,
        HELP_SCOPE_GUESTCONTROL_START,
        false,
    ),
    (
        "copyfrom",
        Handler::CopyFrom,
        HELP_SCOPE_GUESTCONTROL_COPYFROM,
        false,
    ),
    (
        "copyto",
        Handler::CopyTo,
        HELP_SCOPE_GUESTCONTROL_COPYTO,
        false,
    ),
    (
        "mkdir",
        Handler::Mkdir,
        HELP_SCOPE_GUESTCONTROL_MKDIR,
        false,
    ),
    ("md", Handler::Mkdir, HELP_SCOPE_GUESTCONTROL_MKDIR, false),
    (
        "createdirectory",
        Handler::Mkdir,
        HELP_SCOPE_GUESTCONTROL_MKDIR,
        false,
    ),
    (
        "createdir",
        Handler::Mkdir,
        HELP_SCOPE_GUESTCONTROL_MKDIR,
        false,
    ),
    (
        "rmdir",
        Handler::Rmdir,
        HELP_SCOPE_GUESTCONTROL_RMDIR,
        false,
    ),
    (
        "removedir",
        Handler::Rmdir,
        HELP_SCOPE_GUESTCONTROL_RMDIR,
        false,
    ),
    (
        "removedirectory",
        Handler::Rmdir,
        HELP_SCOPE_GUESTCONTROL_RMDIR,
        false,
    ),
    ("rm", Handler::Rm, HELP_SCOPE_GUESTCONTROL_RM, false),
    ("removefile", Handler::Rm, HELP_SCOPE_GUESTCONTROL_RM, false),
    ("erase", Handler::Rm, HELP_SCOPE_GUESTCONTROL_RM, false),
    ("del", Handler::Rm, HELP_SCOPE_GUESTCONTROL_RM, false),
    ("delete", Handler::Rm, HELP_SCOPE_GUESTCONTROL_RM, false),
    ("mv", Handler::Mv, HELP_SCOPE_GUESTCONTROL_MV, false),
    ("move", Handler::Mv, HELP_SCOPE_GUESTCONTROL_MV, false),
    ("ren", Handler::Mv, HELP_SCOPE_GUESTCONTROL_MV, false),
    ("rename", Handler::Mv, HELP_SCOPE_GUESTCONTROL_MV, false),
    (
        "mktemp",
        Handler::Mktemp,
        HELP_SCOPE_GUESTCONTROL_MKTEMP,
        false,
    ),
    (
        "createtemp",
        Handler::Mktemp,
        HELP_SCOPE_GUESTCONTROL_MKTEMP,
        false,
    ),
    (
        "createtemporary",
        Handler::Mktemp,
        HELP_SCOPE_GUESTCONTROL_MKTEMP,
        false,
    ),
    (
        "mount",
        Handler::Mount,
        HELP_SCOPE_GUESTCONTROL_MOUNT,
        false,
    ),
    ("df", Handler::FsInfo, HELP_SCOPE_GUESTCONTROL_FSINFO, false),
    (
        "fsinfo",
        Handler::FsInfo,
        HELP_SCOPE_GUESTCONTROL_FSINFO,
        false,
    ),
    ("stat", Handler::Stat, HELP_SCOPE_GUESTCONTROL_STAT, false),
    (
        "closeprocess",
        Handler::CloseProcess,
        HELP_SCOPE_GUESTCONTROL_CLOSEPROCESS,
        true,
    ),
    (
        "closesession",
        Handler::CloseSession,
        HELP_SCOPE_GUESTCONTROL_CLOSESESSION,
        true,
    ),
    ("list", Handler::List, HELP_SCOPE_GUESTCONTROL_LIST, true),
    ("watch", Handler::Watch, HELP_SCOPE_GUESTCONTROL_WATCH, true),
    (
        "updateguestadditions",
        Handler::UpdateGa,
        HELP_SCOPE_GUESTCONTROL_UPDATEGA,
        true,
    ),
    (
        "updateadditions",
        Handler::UpdateGa,
        HELP_SCOPE_GUESTCONTROL_UPDATEGA,
        true,
    ),
    (
        "updatega",
        Handler::UpdateGa,
        HELP_SCOPE_GUESTCONTROL_UPDATEGA,
        true,
    ),
    (
        "waitrunlevel",
        Handler::WaitRunLevel,
        HELP_SCOPE_GUESTCONTROL_WAITRUNLEVEL,
        true,
    ),
    (
        "waitforrunlevel",
        Handler::WaitRunLevel,
        HELP_SCOPE_GUESTCONTROL_WAITRUNLEVEL,
        true,
    ),
];

struct St {
    ctx: Ctx,
    /// The subcommand name once dispatched, when it runs without a guest session.
    anon_cmd: Option<String>,
    creds: Credentials,
    verbose: u32,
    notices: Vec<Notice>,
}

impl St {
    fn warn(&mut self, msg: String) {
        self.notices.push((Stream::Stderr, Piece::Warning(msg)));
    }

    /// GCTLCMD_COMMON_OPTION_CASES. Returns false when `o` is not a common option.
    fn common(&mut self, o: &Opt) -> bool {
        let val = || o.value.as_str().to_string();
        match o.id {
            OPT_USER => match &self.anon_cmd {
                None => self.creds.username = Some(val()),
                Some(c) => self.warn(format!("The --username|-u option is ignored by '{c}'")),
            },
            OPT_PASSWORD => match &self.anon_cmd {
                None => self.creds.password.push(PasswordSource::Literal(val())),
                Some(c) => self.warn(format!("The --password option is ignored by '{c}'")),
            },
            OPT_PASSWORD_FILE => match &self.anon_cmd {
                None => self.creds.password.push(PasswordSource::File(val())),
                Some(c) => self.warn(format!("The --password-file|-p option is ignored by '{c}'")),
            },
            OPT_DOMAIN => match &self.anon_cmd {
                None => self.creds.domain = Some(val()),
                Some(c) => self.warn(format!("The --domain option is ignored by '{c}'")),
            },
            x if x == ch('v') => self.verbose += 1,
            x if x == ch('q') => self.verbose = self.verbose.saturating_sub(1),
            _ => return false,
        }
        true
    }

    fn unhandled(&self, o: Opt) -> CliError {
        self.ctx.get_opt(Unhandled::Opt(o))
    }
}

pub fn parse_guestcontrol(_name: &str, args: &[String]) -> Result<GuestControl, CliError> {
    let mut st = St {
        ctx: Ctx::new(HelpCmd::Guestcontrol),
        anon_cmd: None,
        creds: Credentials::default(),
        verbose: 0,
        notices: Vec::new(),
    };
    let mut g = GetOpt::new(args, COMMON, 0, 0);
    let mut vm: Option<String> = None;
    loop {
        match g.next().map_err(|e| st.ctx.get_opt(e))? {
            Next::End => break,
            Next::Opt(o) => {
                if !st.common(&o) {
                    return Err(st.unhandled(o));
                }
            }
            Next::NonOption(s) if vm.is_none() => vm = Some(s),
            Next::NonOption(cmd) => {
                let Some(&(name, handler, scope, anonymous)) = CMD_DEFS.iter().find(|d| d.0 == cmd)
                else {
                    return Err(st.ctx.syntax(format!("Unknown sub-command: '{cmd}'")));
                };
                st.ctx.set_subcommand(scope);
                if anonymous {
                    st.anon_cmd = Some(name.to_string());
                }
                let start = g.next_index() - 1;
                let sub_args = g.argv()[start..].to_vec();
                let sub = dispatch(&mut st, handler, &sub_args)?;
                return Ok(GuestControl {
                    vm: vm.unwrap_or_default(),
                    subcommand: name.to_string(),
                    scope,
                    anonymous,
                    credentials: st.creds,
                    verbose: st.verbose,
                    notices: st.notices,
                    sub,
                });
            }
        }
    }
    Err(st.ctx.syntax(if vm.is_some() {
        "Missing sub-command"
    } else {
        "Missing VM name and sub-command"
    }))
}

fn dispatch(st: &mut St, h: Handler, a: &[String]) -> Result<GuestControlSub, CliError> {
    match h {
        Handler::Run => run(st, a, true).map(GuestControlSub::Run),
        Handler::Start => run(st, a, false).map(GuestControlSub::Start),
        Handler::CopyFrom => copy(st, a).map(GuestControlSub::CopyFrom),
        Handler::CopyTo => copy(st, a).map(GuestControlSub::CopyTo),
        Handler::Mkdir => mkdir(st, a),
        Handler::Rmdir => rmdir(st, a),
        Handler::Rm => rm(st, a),
        Handler::Mv => mv(st, a),
        Handler::Mktemp => mktemp(st, a),
        Handler::Mount => mount(st, a),
        Handler::FsInfo => fsinfo(st, a),
        Handler::Stat => stat(st, a),
        Handler::CloseProcess => closeprocess(st, a),
        Handler::CloseSession => closesession(st, a),
        Handler::List => list(st, a),
        Handler::Watch => watch(st, a),
        Handler::UpdateGa => updatega(st, a),
        Handler::WaitRunLevel => waitrunlevel(st, a),
    }
}

fn next(st: &St, g: &mut GetOpt) -> Result<Next, CliError> {
    g.next().map_err(|e| st.ctx.get_opt(e))
}

fn run(st: &mut St, a: &[String], run_cmd: bool) -> Result<RunArgs, CliError> {
    let table = if run_cmd {
        RUN_OPTS
    } else {
        &RUN_OPTS[..RUN_OPTS.len() - RUN_ONLY_COUNT]
    };
    let mut g = GetOpt::new(a, table, 1, INIT_OPTS_FIRST);
    let mut r = RunArgs {
        wait_stdout: run_cmd,
        wait_stderr: run_cmd,
        ..Default::default()
    };
    let mut image: Option<String> = None;
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                if image.is_none() {
                    image = Some(s);
                } else {
                    r.args.push(s);
                }
            }
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                let s = o.value.as_str().to_string();
                match o.id {
                    x if x == ch('E') => {
                        if s.is_empty() || s.starts_with('=') {
                            return Err(st
                                .ctx
                                .syntax(format!("Invalid argument variable[=value]: '{s}'")));
                        }
                        r.env.push(s);
                    }
                    RUN_IGNORE_ORPHANED => r.ignore_orphaned_processes = true,
                    RUN_NO_PROFILE => st.notices.push((
                        Stream::Stdout,
                        Piece::Text(
                            "Warning: Deprecated option \"--no-profile\" specified\n".into(),
                        ),
                    )),
                    RUN_PROFILE => r.profile = true,
                    x if x == ch('0') => r.arg0 = Some(s),
                    x if x == ch('C') => r.cwd = Some(s),
                    x if x == ch('e') => image = Some(s),
                    x if x == ch('u') => r.unquoted_args = true,
                    x if x == ch('t') => r.timeout_ms = o.value.u32(),
                    RUN_DOS2UNIX => r.transform = StreamTransform::Dos2Unix,
                    RUN_UNIX2DOS => r.transform = StreamTransform::Unix2Dos,
                    RUN_WAIT_STDOUT => r.wait_stdout = true,
                    RUN_NO_WAIT_STDOUT => r.wait_stdout = false,
                    RUN_WAIT_STDERR => r.wait_stderr = true,
                    RUN_NO_WAIT_STDERR => r.wait_stderr = false,
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    match image {
        Some(i) if !i.is_empty() => r.image = i,
        _ => return Err(st.ctx.syntax("No executable specified!")),
    }
    Ok(r)
}

fn copy(st: &mut St, a: &[String]) -> Result<CopyArgs, CliError> {
    let mut g = GetOpt::new(a, COPY_OPTS, 1, INIT_OPTS_FIRST);
    let mut c = CopyArgs::default();
    let mut dst: Option<String> = None;
    loop {
        match next(st, &mut g)? {
            Next::End | Next::NonOption(_) => break,
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    x if x == ch('L') => {
                        if o.def.long.eq_ignore_ascii_case("--follow") {
                            st.warn("--follow is deprecated; use --dereference instead.".into());
                        }
                        c.dereference = true;
                    }
                    x if x == ch('n') => c.no_replace = true,
                    x if x == ch('R') => c.recursive = true,
                    x if x == ch('t') => dst = Some(o.value.as_str().to_string()),
                    x if x == ch('u') => c.update = true,
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    // Like VBoxManage this also runs at the end of the arguments, where it
    // yields the last argument, so "No sources specified!" is unreachable.
    let mut sources = g.non_option_array().to_vec();
    if sources.is_empty() {
        return Err(st.ctx.syntax("No sources specified!"));
    }
    if dst.is_none() && sources.len() >= 2 {
        dst = sources.pop();
    }
    let Some(dst) = dst else {
        return Err(st.ctx.syntax("No destination specified!"));
    };
    c.sources = sources;
    c.destination = dst;
    Ok(c)
}

fn mkdir(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, MKDIR_OPTS, 1, INIT_OPTS_FIRST);
    let (mut mode, mut parents, mut dirs) = (0u32, false, Vec::new());
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => dirs.push(s),
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    x if x == ch('m') => mode = o.value.u32(),
                    x if x == ch('P') => parents = true,
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    if dirs.is_empty() {
        return Err(st.ctx.syntax("No directory to create specified!"));
    }
    Ok(GuestControlSub::Mkdir {
        mode,
        parents,
        dirs,
    })
}

fn rmdir(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, RMDIR_OPTS, 1, INIT_OPTS_FIRST);
    let (mut recursive, mut dirs) = (false, Vec::new());
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => dirs.push(s),
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                if o.id == ch('R') {
                    recursive = true;
                } else {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    if dirs.is_empty() {
        return Err(st.ctx.syntax("No directory to remove specified!"));
    }
    Ok(GuestControlSub::Rmdir { recursive, dirs })
}

fn rm(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, RM_OPTS, 1, INIT_OPTS_FIRST);
    let mut files = Vec::new();
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => files.push(s),
            // `--force` is in the table but has no case in VBoxManage.
            Next::Opt(o) => {
                if !st.common(&o) {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    Ok(GuestControlSub::Rm { files })
}

fn mv(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, COMMON, 1, INIT_OPTS_FIRST);
    let mut sources = Vec::new();
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => sources.push(s),
            Next::Opt(o) => {
                if !st.common(&o) {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    if sources.is_empty() {
        return Err(st.ctx.syntax("No source(s) to move specified!"));
    }
    if sources.len() < 2 {
        return Err(st.ctx.syntax("No destination specified!"));
    }
    let destination = sources.pop().unwrap_or_default();
    Ok(GuestControlSub::Mv {
        sources,
        destination,
    })
}

fn mktemp(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, MKTEMP_OPTS, 1, INIT_OPTS_FIRST);
    let mut template = String::new();
    let (mut mode, mut directory, mut secure, mut tmpdir) = (0u32, false, false, None);
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                if template.is_empty() {
                    template = s;
                } else {
                    return Err(st.ctx.syntax("More than one template specified!\n"));
                }
            }
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    x if x == ch('m') => mode = o.value.u32(),
                    x if x == ch('D') => directory = true,
                    x if x == ch('s') => secure = true,
                    x if x == ch('t') => tmpdir = Some(o.value.as_str().to_string()),
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    if template.is_empty() {
        return Err(st.ctx.syntax("No template specified!"));
    }
    if !directory {
        return Err(st
            .ctx
            .syntax("Creating temporary files is currently not supported!"));
    }
    Ok(GuestControlSub::Mktemp {
        template,
        mode,
        directory,
        secure,
        tmpdir,
    })
}

fn mount(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, COMMON, 1, INIT_OPTS_FIRST);
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => return Err(st.ctx.get_opt(Unhandled::NonOption(s))),
            Next::Opt(o) => {
                if !st.common(&o) {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    Ok(GuestControlSub::Mount)
}

fn fsinfo(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, FSINFO_OPTS, 1, INIT_OPTS_FIRST);
    let (mut human_readable, mut total) = (false, false);
    loop {
        match next(st, &mut g)? {
            Next::End => return Err(st.ctx.syntax("No path specified to query information for!")),
            Next::NonOption(_) => break,
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                // `--help` shares the id of `--human-readable` here.
                match o.id {
                    x if x == ch('h') => human_readable = true,
                    FSINFO_TOTAL => total = true,
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    let paths = g.non_option_array().to_vec();
    Ok(GuestControlSub::FsInfo {
        human_readable,
        total,
        paths,
    })
}

fn stat(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, STAT_OPTS, 1, INIT_OPTS_FIRST);
    loop {
        match next(st, &mut g)? {
            Next::End => return Err(st.ctx.syntax("Nothing to stat!")),
            Next::NonOption(_) => break,
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    // VBoxManage prints the option value union as a string; for
                    // flag options that is garbage, so the option name is used.
                    x if x == ch('c') => {
                        return Err(st.ctx.syntax(format!(
                            "Command \"{}\" not implemented yet!",
                            o.value.as_str()
                        )));
                    }
                    x if x == ch('L') || x == ch('f') || x == ch('t') => {
                        return Err(st
                            .ctx
                            .syntax(format!("Command \"{}\" not implemented yet!", o.def.long)));
                    }
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    let paths = g.non_option_array().to_vec();
    Ok(GuestControlSub::Stat { paths })
}

fn list(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, COMMON, 1, INIT_OPTS_FIRST);
    let (mut seen, mut all, mut sessions, mut processes, mut files) =
        (false, false, false, false, false);
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                let l = s.to_ascii_lowercase();
                match l.as_str() {
                    "sessions" | "sess" => sessions = true,
                    "processes" | "procs" => {
                        sessions = true;
                        processes = true;
                    }
                    "files" => {
                        sessions = true;
                        files = true;
                    }
                    "all" => all = true,
                    _ => return Err(st.ctx.syntax(format!("Unknown list: '{s}'"))),
                }
                seen = true;
            }
            Next::Opt(o) => {
                if !st.common(&o) {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    if !seen {
        return Err(st.ctx.syntax("Missing list name"));
    }
    Ok(GuestControlSub::List {
        all,
        sessions,
        processes,
        files,
    })
}

fn status_name(s: NumStatus) -> &'static str {
    match s {
        NumStatus::Ok => "VINF_SUCCESS",
        NumStatus::TrailingChars => "VWRN_TRAILING_CHARS",
        NumStatus::TrailingSpaces => "VWRN_TRAILING_SPACES",
        NumStatus::TooBig => "VWRN_NUMBER_TOO_BIG",
        NumStatus::NegativeUnsigned => "VWRN_NEGATIVE_UNSIGNED",
        NumStatus::NoDigits => "VERR_NO_DIGITS",
    }
}

fn session_selector(st: &St, id: Option<u32>, name: &Option<String>) -> Result<(), CliError> {
    let has_name = name.as_deref().is_some_and(|n| !n.is_empty());
    if !has_name && id.is_none() {
        return Err(st.ctx.syntax("No session ID specified!"));
    }
    if has_name && id.is_some() {
        return Err(st
            .ctx
            .syntax("Either session ID or name (pattern) must be specified"));
    }
    Ok(())
}

fn session_id(o: &Opt) -> Option<u32> {
    Some(o.value.u32()).filter(|&v| v != u32::MAX)
}

fn closeprocess(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, CLOSEPROCESS_OPTS, 1, INIT_OPTS_FIRST);
    let (mut id, mut name, mut pids) = (None, None, Vec::new());
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                let p = str_to_u32_ex(&s, 0);
                if matches!(p.status, NumStatus::Ok | NumStatus::TrailingSpaces) {
                    if p.value == 0 {
                        return Err(st.ctx.syntax("Invalid PID value: 0"));
                    }
                    pids.push(p.value);
                } else {
                    return Err(st.ctx.syntax(format!(
                        "Error parsing PID value: {}",
                        status_name(p.status)
                    )));
                }
            }
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    x if x == ch('n') => name = Some(o.value.as_str().to_string()),
                    x if x == ch('i') => id = session_id(&o),
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    if pids.is_empty() {
        return Err(st.ctx.syntax("At least one PID must be specified to kill!"));
    }
    session_selector(st, id, &name)?;
    let session_name = name.filter(|n| !n.is_empty());
    Ok(GuestControlSub::CloseProcess {
        session_id: id,
        session_name,
        pids,
    })
}

fn closesession(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, CLOSESESSION_OPTS, 1, INIT_OPTS_FIRST);
    let (mut id, mut name) = (None, None);
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => return Err(st.ctx.get_opt(Unhandled::NonOption(s))),
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    x if x == ch('n') => name = Some(o.value.as_str().to_string()),
                    x if x == ch('i') => id = session_id(&o),
                    CLOSESESSION_ALL => name = Some("*".to_string()),
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    session_selector(st, id, &name)?;
    let session_name = name.filter(|n| !n.is_empty());
    Ok(GuestControlSub::CloseSession {
        session_id: id,
        session_name,
    })
}

fn watch(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, WATCH_OPTS, 1, INIT_OPTS_FIRST);
    let mut timeout_ms = INDEFINITE_WAIT;
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => return Err(st.ctx.get_opt(Unhandled::NonOption(s))),
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                if o.id == ch('t') {
                    timeout_ms = o.value.u32();
                } else {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    Ok(GuestControlSub::Watch { timeout_ms })
}

fn updatega(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, UGA_OPTS, 1, INIT_OPTS_FIRST);
    let mut source: Option<String> = None;
    let mut args: Vec<String> = Vec::new();
    let (mut reboot, mut verify, mut wait_ready, mut wait_start) = (false, false, false, false);
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                if args.is_empty() && source.as_deref().is_none_or(str::is_empty) {
                    source = Some(s);
                } else {
                    args.push(s);
                }
            }
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                match o.id {
                    UGA_REBOOT => reboot = true,
                    UGA_SOURCE => source = Some(o.value.as_str().to_string()),
                    UGA_WAIT_START => wait_start = true,
                    UGA_WAIT_READY => wait_ready = true,
                    UGA_VERIFY => {
                        verify = true;
                        reboot = true;
                    }
                    // `--timeout` (UGA_TIMEOUT) has no case in VBoxManage either.
                    _ => return Err(st.unhandled(o)),
                }
            }
        }
    }
    let source = source.filter(|s| !s.is_empty());
    Ok(GuestControlSub::UpdateGa {
        source,
        args,
        reboot,
        verify,
        wait_ready,
        wait_start,
    })
}

fn waitrunlevel(st: &mut St, a: &[String]) -> Result<GuestControlSub, CliError> {
    let mut g = GetOpt::new(a, WRL_OPTS, 1, INIT_OPTS_FIRST);
    let mut timeout_ms = INDEFINITE_WAIT;
    let mut run_level = None;
    loop {
        match next(st, &mut g)? {
            Next::End => break,
            Next::NonOption(s) => {
                run_level = Some(match s.to_ascii_lowercase().as_str() {
                    "system" => RunLevel::System,
                    "userland" => RunLevel::Userland,
                    "desktop" => RunLevel::Desktop,
                    _ => {
                        return Err(st
                            .ctx
                            .syntax("Invalid run level specified. Valid values are: system, userland, desktop"));
                    }
                });
            }
            Next::Opt(o) => {
                if st.common(&o) {
                    continue;
                }
                if o.id == WRL_TIMEOUT {
                    timeout_ms = o.value.u32();
                } else {
                    return Err(st.unhandled(o));
                }
            }
        }
    }
    Ok(GuestControlSub::WaitRunLevel {
        run_level,
        timeout_ms,
    })
}
