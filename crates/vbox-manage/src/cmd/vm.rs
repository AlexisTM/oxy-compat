// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! VM lifecycle and miscellaneous commands (VBoxManageMisc.cpp): registervm,
//! unregistervm, createvm, clonevm, movevm, encryptvm, startvm, discardstate,
//! adoptstate, getextradata, setextradata, setproperty, sharedfolder, extpack
//! and unattended.
//!
//! Paths are kept as typed; the executor makes them absolute (RTPathAbs) where
//! VBoxManage does. Only the pure RTPathAbs failure (an empty path) is
//! reported here.

use crate::error::{CliError, Ctx, Unhandled, argument, failure};
use crate::getopt::{
    GetOpt, GetOptError, INIT_NO_STD_OPTS, INIT_OPTS_FIRST, Next, Opt, OptDef, Req, ch, opt,
};
use crate::help::{
    HELP_SCOPE_EXTPACK_CLEANUP, HELP_SCOPE_EXTPACK_INSTALL, HELP_SCOPE_EXTPACK_UNINSTALL,
    HELP_SCOPE_SHAREDFOLDER_ADD, HELP_SCOPE_SHAREDFOLDER_MODIFY, HELP_SCOPE_SHAREDFOLDER_REMOVE,
    HELP_SCOPE_UNATTENDED_DETECT, HELP_SCOPE_UNATTENDED_INSTALL, HelpCmd,
};
use crate::values::{NumStatus, Uuid, str_to_u32_ex};

const VINF_GETOPT_NOT_OPTION: i32 = 828;
const PATH_ZERO_LENGTH: &str = "VERR_PATH_ZERO_LENGTH";

/// Where a password comes from: `-` reads it from the console, anything else
/// names a file holding it.
#[derive(Clone, Debug, PartialEq)]
pub enum PasswordSource {
    Console,
    File(String),
}

impl PasswordSource {
    fn from_arg(s: &str) -> PasswordSource {
        if s == "-" { PasswordSource::Console } else { PasswordSource::File(s.to_string()) }
    }
}

/// The `global` keyword or a VM name/UUID.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Global,
    Vm(String),
}

impl Target {
    fn from_arg(s: &str) -> Target {
        if s == "global" { Target::Global } else { Target::Vm(s.to_string()) }
    }
}

/// The error forms of the handlers that report RTGetOpt failures themselves
/// instead of through errorGetOpt.
fn legacy_getopt(ctx: &Ctx, e: GetOptError) -> CliError {
    match e {
        GetOptError::UnknownOption { arg, .. } => ctx.syntax(format!("unknown option: {arg}\n")),
        other => match other.def() {
            Some(d) => ctx.syntax(format!("{}: {}", d.long, other.status_text())),
            None => ctx.syntax(format!("error: {}", other.status_text())),
        },
    }
}

fn legacy_case(ctx: &Ctx, c: i32) -> CliError {
    if (0x20..0x7f).contains(&c) {
        ctx.syntax(format!("Invalid option -{}", c as u8 as char))
    } else {
        ctx.syntax(format!("Invalid option case {c}"))
    }
}

fn s(o: &Opt) -> String {
    o.value.as_str().to_string()
}

// ---------------------------------------------------------------- registervm

#[derive(Clone, Debug, PartialEq)]
pub struct RegisterVm {
    /// The settings file; `None` when only options were given (OpenMachine then fails).
    pub file: Option<String>,
    pub password: Option<PasswordSource>,
}

const REGISTERVM_OPTS: &[OptDef] = &[opt("--password", ch('p'), Req::String)];

pub fn parse_registervm(_name: &str, args: &[String]) -> Result<RegisterVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Registervm);
    let mut g = GetOpt::new(args, REGISTERVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut r = RegisterVm { file: None, password: None };
    loop {
        match g.next().map_err(|e| legacy_getopt(&ctx, e))? {
            Next::End => break,
            Next::Opt(o) if o.id == ch('p') => r.password = Some(PasswordSource::from_arg(o.value.as_str())),
            Next::Opt(o) => return Err(legacy_case(&ctx, o.id)),
            Next::NonOption(v) => {
                if r.file.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{v}'")));
                }
                r.file = Some(v);
            }
        }
    }
    Ok(r)
}

// -------------------------------------------------------------- unregistervm

#[derive(Clone, Debug, PartialEq)]
pub struct UnregisterVm {
    pub vm: String,
    /// `--delete`: delete the settings and the hard disks only.
    pub delete: bool,
    /// `--delete-all`: also delete removable media (CleanupMode_DetachAllReturnHardDisksAndVMRemovable).
    pub delete_all: bool,
}

const UNREGISTERVM_OPTS: &[OptDef] = &[
    opt("--delete", ch('d'), Req::Nothing),
    opt("-delete", ch('d'), Req::Nothing),
    opt("--delete-all", ch('a'), Req::Nothing),
    opt("-delete-all", ch('a'), Req::Nothing),
];

pub fn parse_unregistervm(_name: &str, args: &[String]) -> Result<UnregisterVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Unregistervm);
    let mut g = GetOpt::new(args, UNREGISTERVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut vm: Option<String> = None;
    let (mut delete, mut delete_all) = (false, false);
    loop {
        match g.next().map_err(|e| legacy_getopt(&ctx, e))? {
            Next::End => break,
            Next::Opt(o) => match o.id {
                c if c == ch('d') => delete = true,
                c if c == ch('a') => delete_all = true,
                c => return Err(legacy_case(&ctx, c)),
            },
            Next::NonOption(v) => {
                if vm.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{v}'")));
                }
                vm = Some(v);
            }
        }
    }
    let Some(vm) = vm else { return Err(ctx.syntax("VM name required")) };
    Ok(UnregisterVm { vm, delete, delete_all })
}

// ------------------------------------------------------------------ createvm

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformArch {
    X86,
    Arm,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateVm {
    pub name: String,
    /// Every `--groups` list, split on commas and appended; the first is the primary group.
    pub groups: Vec<String>,
    pub basefolder: Option<String>,
    pub ostype: Option<String>,
    pub uuid: Option<Uuid>,
    pub register: bool,
    /// `--default`: ApplyDefaults after creation.
    pub default: bool,
    pub cipher: Option<String>,
    pub password_id: Option<String>,
    pub password: Option<PasswordSource>,
    /// `None`: from the OS type if given, else the host architecture.
    pub platform_arch: Option<PlatformArch>,
}

const CREATEVM_OPTS: &[OptDef] = &[
    opt("--name", ch('n'), Req::String),
    opt("-name", ch('n'), Req::String),
    opt("--groups", ch('g'), Req::String),
    opt("--basefolder", ch('p'), Req::String),
    opt("-basefolder", ch('p'), Req::String),
    opt("--ostype", ch('o'), Req::String),
    opt("-ostype", ch('o'), Req::String),
    opt("--uuid", ch('u'), Req::Uuid),
    opt("-uuid", ch('u'), Req::Uuid),
    opt("--register", ch('r'), Req::Nothing),
    opt("-register", ch('r'), Req::Nothing),
    opt("--default", ch('d'), Req::Nothing),
    opt("-default", ch('d'), Req::Nothing),
    opt("--cipher", ch('c'), Req::String),
    opt("-cipher", ch('c'), Req::String),
    opt("--password-id", ch('i'), Req::String),
    opt("-password-id", ch('i'), Req::String),
    opt("--password", ch('w'), Req::String),
    opt("-password", ch('w'), Req::String),
    opt("--platform-architecture", ch('a'), Req::String),
    opt("--platform-arch", ch('a'), Req::String),
];

/// parseGroups: comma separated, empty entries kept.
fn parse_groups(s: &str, out: &mut Vec<String>) {
    out.extend(s.split(',').map(str::to_string));
}

pub fn parse_createvm(_name: &str, args: &[String]) -> Result<CreateVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Createvm);
    let mut g = GetOpt::new(args, CREATEVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut r = CreateVm {
        name: String::new(),
        groups: Vec::new(),
        basefolder: None,
        ostype: None,
        uuid: None,
        register: false,
        default: false,
        cipher: None,
        password_id: None,
        password: None,
        platform_arch: None,
    };
    loop {
        let o = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => return Err(ctx.get_opt(Unhandled::NonOption(v))),
            Next::Opt(o) => o,
        };
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(ctx.get_opt(Unhandled::Opt(o))),
            'n' => r.name = s(&o),
            'g' => parse_groups(o.value.as_str(), &mut r.groups),
            'p' => r.basefolder = Some(s(&o)),
            'o' => r.ostype = Some(s(&o)),
            'u' => r.uuid = Some(o.value.uuid()),
            'r' => r.register = true,
            'd' => r.default = true,
            'c' => r.cipher = Some(s(&o)),
            'i' => r.password_id = Some(s(&o)),
            'w' => r.password = Some(PasswordSource::from_arg(o.value.as_str())),
            'a' => {
                let v = o.value.as_str();
                r.platform_arch = Some(if v.eq_ignore_ascii_case("x86") {
                    PlatformArch::X86
                } else if v.eq_ignore_ascii_case("arm") {
                    PlatformArch::Arm
                } else {
                    return Err(argument(format!("Invalid --platform-architecture argument '{v}'")));
                });
            }
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    if r.name.is_empty() {
        return Err(ctx.syntax("Parameter --name is required"));
    }
    Ok(r)
}

// -------------------------------------------------------------------- movevm

#[derive(Clone, Debug, PartialEq)]
pub struct MoveVm {
    pub vm: String,
    /// `--type`, `basic` when not given.
    pub move_type: String,
    /// `--folder`; `None` or empty moves into the same location.
    pub folder: Option<String>,
}

const MOVEVM_OPTS: &[OptDef] = &[opt("--type", ch('t'), Req::String), opt("--folder", ch('f'), Req::String)];

pub fn parse_movevm(_name: &str, args: &[String]) -> Result<MoveVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Movevm);
    let mut g = GetOpt::new(args, MOVEVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut vm: Option<String> = None;
    let mut move_type: Option<String> = None;
    let mut folder: Option<String> = None;
    loop {
        match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::Opt(o) if o.id == ch('t') => move_type = Some(s(&o)),
            Next::Opt(o) if o.id == ch('f') => folder = Some(s(&o)),
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
            Next::NonOption(v) => {
                if vm.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{v}'")));
                }
                vm = Some(v);
            }
        }
    }
    let Some(vm) = vm else { return Err(ctx.syntax("VM name required")) };
    Ok(MoveVm { vm, move_type: move_type.unwrap_or_else(|| "basic".to_string()), folder })
}

// ------------------------------------------------------------------- clonevm

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneMode {
    /// `machine` (the default).
    MachineState,
    /// `machineandchildren`.
    MachineAndChildStates,
    /// `all`.
    AllStates,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneOption {
    Link,
    KeepAllMacs,
    KeepNatMacs,
    KeepDiskNames,
    KeepHwUuids,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloneVm {
    pub vm: String,
    pub snapshot: Option<String>,
    /// `None`: "<source> Clone".
    pub name: Option<String>,
    pub groups: Vec<String>,
    pub mode: CloneMode,
    /// Every `--options` list, in order, duplicates kept.
    pub options: Vec<CloneOption>,
    pub basefolder: Option<String>,
    pub uuid: Option<Uuid>,
    pub register: bool,
}

const CLONEVM_OPTS: &[OptDef] = &[
    opt("--snapshot", ch('s'), Req::String),
    opt("--name", ch('n'), Req::String),
    opt("--groups", ch('g'), Req::String),
    opt("--mode", ch('m'), Req::String),
    opt("--options", ch('o'), Req::String),
    opt("--register", ch('r'), Req::Nothing),
    opt("--basefolder", ch('p'), Req::String),
    opt("--uuid", ch('u'), Req::Uuid),
];

fn parse_clone_mode(s: &str) -> Option<CloneMode> {
    if s.eq_ignore_ascii_case("machine") {
        Some(CloneMode::MachineState)
    } else if s.eq_ignore_ascii_case("machineandchildren") {
        Some(CloneMode::MachineAndChildStates)
    } else if s.eq_ignore_ascii_case("all") {
        Some(CloneMode::AllStates)
    } else {
        None
    }
}

/// RTStrNICmp(seg, kw, len(seg)) == 0: the segment is a case-insensitive prefix.
fn prefix_of(seg: &str, kw: &str) -> bool {
    seg.len() <= kw.len() && kw.as_bytes()[..seg.len()].eq_ignore_ascii_case(seg.as_bytes())
}

fn parse_clone_options(s: &str, out: &mut Vec<CloneOption>) -> bool {
    for seg in s.split(',') {
        if seg.is_empty() {
            continue;
        }
        let o = if prefix_of(seg, "KeepAllMACs") {
            CloneOption::KeepAllMacs
        } else if prefix_of(seg, "KeepNATMACs") {
            CloneOption::KeepNatMacs
        } else if prefix_of(seg, "KeepDiskNames") {
            CloneOption::KeepDiskNames
        } else if prefix_of(seg, "Link") || prefix_of(seg, "Linked") {
            CloneOption::Link
        } else if prefix_of(seg, "KeepHwUUIDs") || prefix_of(seg, "KeepHwUUID") {
            CloneOption::KeepHwUuids
        } else {
            return false;
        };
        out.push(o);
    }
    true
}

pub fn parse_clonevm(_name: &str, args: &[String]) -> Result<CloneVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Clonevm);
    let mut g = GetOpt::new(args, CLONEVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut vm: Option<String> = None;
    let mut r = CloneVm {
        vm: String::new(),
        snapshot: None,
        name: None,
        groups: Vec::new(),
        mode: CloneMode::MachineState,
        options: Vec::new(),
        basefolder: None,
        uuid: None,
        register: false,
    };
    loop {
        let o = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => {
                if vm.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{v}'")));
                }
                vm = Some(v);
                continue;
            }
            Next::Opt(o) => o,
        };
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(ctx.get_opt(Unhandled::Opt(o))),
            's' => r.snapshot = Some(s(&o)),
            'n' => r.name = Some(s(&o)),
            'g' => parse_groups(o.value.as_str(), &mut r.groups),
            'p' => r.basefolder = Some(s(&o)),
            'm' => match parse_clone_mode(o.value.as_str()) {
                Some(m) => r.mode = m,
                None => return Err(argument(format!("Invalid clone mode '{}'\n", o.value.as_str()))),
            },
            'o' => {
                if !parse_clone_options(o.value.as_str(), &mut r.options) {
                    return Err(argument(format!("Invalid clone options '{}'\n", o.value.as_str())));
                }
            }
            'u' => r.uuid = Some(o.value.uuid()),
            'r' => r.register = true,
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let Some(vm) = vm else { return Err(ctx.syntax("VM name required")) };
    r.vm = vm;
    Ok(r)
}

// ------------------------------------------------------------------- startvm

/// `--type`. `gui`, `headless` and `capture` are matched case-insensitively;
/// anything else (`separate`, `sdl`, ...) goes to LaunchVMProcess as typed.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionType {
    Gui,
    Headless,
    Capture,
    Other(String),
}

impl SessionType {
    fn from_arg(s: &str) -> SessionType {
        if s.eq_ignore_ascii_case("gui") {
            SessionType::Gui
        } else if s.eq_ignore_ascii_case("capture") {
            SessionType::Capture
        } else if s.eq_ignore_ascii_case("headless") {
            SessionType::Headless
        } else {
            SessionType::Other(s.to_string())
        }
    }

    /// The session type string passed to LaunchVMProcess.
    pub fn as_str(&self) -> &str {
        match self {
            SessionType::Gui => "gui",
            SessionType::Headless => "headless",
            SessionType::Capture => "capture",
            SessionType::Other(s) => s,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartVm {
    /// VM names or UUIDs, started in order.
    pub vms: Vec<String>,
    /// `None`: the default frontend.
    pub session_type: Option<SessionType>,
    /// `--putenv` entries. On Linux the executor prepends DISPLAY and XAUTHORITY.
    pub env: Vec<String>,
    pub password: Option<PasswordSource>,
    pub password_id: Option<String>,
}

const STARTVM_OPTS: &[OptDef] = &[
    opt("--type", ch('t'), Req::String),
    opt("-type", ch('t'), Req::String),
    opt("--putenv", ch('E'), Req::String),
    opt("--password", ch('p'), Req::String),
    opt("--password-id", ch('i'), Req::String),
];

pub fn parse_startvm(_name: &str, args: &[String]) -> Result<StartVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Startvm);
    let mut g = GetOpt::new(args, STARTVM_OPTS, 0, INIT_NO_STD_OPTS);
    let mut r = StartVm { vms: Vec::new(), session_type: None, env: Vec::new(), password: None, password_id: None };
    loop {
        let o = match g.next().map_err(|e| legacy_getopt(&ctx, e))? {
            Next::End => break,
            Next::NonOption(v) => {
                r.vms.push(v);
                continue;
            }
            Next::Opt(o) => o,
        };
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(legacy_case(&ctx, o.id)),
            't' => r.session_type = Some(SessionType::from_arg(o.value.as_str())),
            'E' => {
                if o.value.as_str().contains('\n') {
                    return Err(ctx.syntax("Parameter to option --putenv must not contain any newline character"));
                }
                r.env.push(s(&o));
            }
            'p' => r.password = Some(PasswordSource::from_arg(o.value.as_str())),
            'i' => r.password_id = Some(s(&o)),
            _ => return Err(legacy_case(&ctx, o.id)),
        }
    }
    if r.vms.is_empty() {
        return Err(ctx.syntax("at least one VM name or uuid required"));
    }
    Ok(r)
}

// ----------------------------------------------------------------- encryptvm

#[derive(Clone, Debug, PartialEq)]
pub enum EncryptVmAction {
    SetEncryption {
        new_password: Option<PasswordSource>,
        old_password: Option<PasswordSource>,
        cipher: Option<String>,
        new_password_id: Option<String>,
        force: bool,
    },
    CheckPassword {
        password: PasswordSource,
    },
    AddPassword {
        password: PasswordSource,
        password_id: String,
    },
    RemovePassword {
        password_id: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct EncryptVm {
    pub vm: String,
    pub action: EncryptVmAction,
}

const SETENCRYPTION_OPTS: &[OptDef] = &[
    opt("--new-password", ch('n'), Req::String),
    opt("--old-password", ch('o'), Req::String),
    opt("--cipher", ch('c'), Req::String),
    opt("--new-password-id", ch('i'), Req::String),
    opt("--force", ch('f'), Req::Nothing),
];

const ADDPASSWORD_OPTS: &[OptDef] =
    &[opt("--password", ch('p'), Req::String), opt("--password-id", ch('i'), Req::String)];

fn next_legacy(ctx: &Ctx, g: &mut GetOpt) -> Result<Option<Opt>, CliError> {
    match g.next().map_err(|e| legacy_getopt(ctx, e))? {
        Next::End => Ok(None),
        Next::Opt(o) => Ok(Some(o)),
        Next::NonOption(_) => Err(legacy_case(ctx, VINF_GETOPT_NOT_OPTION)),
    }
}

fn parse_setencryption(ctx: &Ctx, args: &[String]) -> Result<EncryptVmAction, CliError> {
    let mut g = GetOpt::new(args, SETENCRYPTION_OPTS, 0, INIT_NO_STD_OPTS);
    let (mut new_pw, mut old_pw, mut cipher, mut new_id, mut force) = (None, None, None, None, false);
    while let Some(o) = next_legacy(ctx, &mut g)? {
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(legacy_case(ctx, o.id)),
            'n' => new_pw = Some(s(&o)),
            'o' => old_pw = Some(s(&o)),
            'c' => cipher = Some(s(&o)),
            'i' => new_id = Some(s(&o)),
            'f' => force = true,
            _ => return Err(legacy_case(ctx, o.id)),
        }
    }
    if new_pw.is_none() && old_pw.is_none() {
        return Err(ctx.syntax("No password specified"));
    }
    if new_pw.is_some() != new_id.is_some() {
        return Err(ctx.syntax("A new password must always have a valid identifier set at the same time"));
    }
    Ok(EncryptVmAction::SetEncryption {
        new_password: new_pw.as_deref().map(PasswordSource::from_arg),
        old_password: old_pw.as_deref().map(PasswordSource::from_arg),
        cipher,
        new_password_id: new_id,
        force,
    })
}

fn parse_addpassword(ctx: &Ctx, args: &[String]) -> Result<EncryptVmAction, CliError> {
    let mut g = GetOpt::new(args, ADDPASSWORD_OPTS, 0, INIT_NO_STD_OPTS);
    let (mut pw, mut id) = (None, None);
    while let Some(o) = next_legacy(ctx, &mut g)? {
        match o.id {
            c if c == ch('p') => pw = Some(s(&o)),
            c if c == ch('i') => id = Some(s(&o)),
            c => return Err(legacy_case(ctx, c)),
        }
    }
    let Some(pw) = pw else { return Err(ctx.syntax("No password specified")) };
    let Some(password_id) = id else { return Err(ctx.syntax("No password identifier specified")) };
    Ok(EncryptVmAction::AddPassword { password: PasswordSource::from_arg(&pw), password_id })
}

pub fn parse_encryptvm(_name: &str, args: &[String]) -> Result<EncryptVm, CliError> {
    let ctx = Ctx::new(HelpCmd::Encryptvm);
    if args.len() < 2 {
        return Err(ctx.syntax("subcommand required"));
    }
    let vm = args[0].clone();
    let rest = &args[2..];
    let action = match args[1].as_str() {
        "setencryption" => parse_setencryption(&ctx, rest)?,
        "checkpassword" => {
            if rest.len() != 1 {
                return Err(ctx.syntax(format!("Invalid number of arguments: {}", rest.len())));
            }
            EncryptVmAction::CheckPassword { password: PasswordSource::from_arg(&rest[0]) }
        }
        "addpassword" => parse_addpassword(&ctx, rest)?,
        "removepassword" => {
            if rest.len() != 1 {
                return Err(ctx.syntax(format!("Invalid number of arguments: {}", rest.len())));
            }
            EncryptVmAction::RemovePassword { password_id: rest[0].clone() }
        }
        _ => return Err(ctx.syntax("unknown subcommand")),
    };
    Ok(EncryptVm { vm, action })
}

// ------------------------------------------------------ discardstate, adoptstate

#[derive(Clone, Debug, PartialEq)]
pub struct DiscardState {
    pub vm: String,
}

pub fn parse_discardstate(_name: &str, args: &[String]) -> Result<DiscardState, CliError> {
    let ctx = Ctx::new(HelpCmd::Discardstate);
    if args.len() != 1 {
        return Err(ctx.syntax("Incorrect number of parameters"));
    }
    Ok(DiscardState { vm: args[0].clone() })
}

#[derive(Clone, Debug, PartialEq)]
pub struct AdoptState {
    pub vm: String,
    /// As typed; the executor makes it absolute.
    pub state_file: String,
}

pub fn parse_adoptstate(_name: &str, args: &[String]) -> Result<AdoptState, CliError> {
    let ctx = Ctx::new(HelpCmd::Adoptstate);
    if args.len() != 2 {
        return Err(ctx.syntax("Incorrect number of parameters"));
    }
    if args[1].is_empty() {
        // VirtualBox names the VM argument here, not the file.
        return Err(failure(format!(
            "Cannot convert filename \"{}\" to absolute path: {PATH_ZERO_LENGTH}",
            args[0]
        )));
    }
    Ok(AdoptState { vm: args[0].clone(), state_file: args[1].clone() })
}

// ------------------------------------------------------ getextradata, setextradata

#[derive(Clone, Debug, PartialEq)]
pub enum ExtraDataQuery {
    /// No key or the `enumerate` keyword: list every key.
    Enumerate,
    Key(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GetExtraData {
    pub target: Target,
    pub query: ExtraDataQuery,
}

pub fn parse_getextradata(_name: &str, args: &[String]) -> Result<GetExtraData, CliError> {
    let ctx = Ctx::new(HelpCmd::Getextradata);
    if args.is_empty() || args.len() > 2 {
        return Err(ctx.syntax("Incorrect number of parameters"));
    }
    let query = match args.get(1) {
        None => ExtraDataQuery::Enumerate,
        Some(k) if k == "enumerate" => ExtraDataQuery::Enumerate,
        Some(k) => ExtraDataQuery::Key(k.clone()),
    };
    Ok(GetExtraData { target: Target::from_arg(&args[0]), query })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetExtraData {
    pub target: Target,
    pub key: String,
    /// `None` deletes the key.
    pub value: Option<String>,
}

pub fn parse_setextradata(_name: &str, args: &[String]) -> Result<SetExtraData, CliError> {
    let ctx = Ctx::new(HelpCmd::Setextradata);
    if args.len() < 2 {
        return Err(ctx.syntax("Not enough parameters"));
    }
    if args.len() > 3 {
        return Err(ctx.syntax("Too many parameters"));
    }
    Ok(SetExtraData { target: Target::from_arg(&args[0]), key: args[1].clone(), value: args.get(2).cloned() })
}

// --------------------------------------------------------------- setproperty

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyMode {
    System,
    NoProxy,
    Manual,
}

/// One system property. `None` values reset to the default (`default`, or
/// `null` for vrdeextpack and autostartdbpath).
#[derive(Clone, Debug, PartialEq)]
pub enum SetProperty {
    MachineFolder(Option<String>),
    HwVirtExclusive(bool),
    /// `legacy_name` is set when spelled `vrdpauthlibrary`, see [`SetProperty::warning`].
    VrdeAuthLibrary { value: Option<String>, legacy_name: bool },
    WebSrvAuthLibrary(Option<String>),
    VrdeExtPack(Option<String>),
    LogHistoryCount(u32),
    AutostartDbPath(Option<String>),
    DefaultFrontend(Option<String>),
    LoggingLevel(Option<String>),
    ProxyMode(ProxyMode),
    ProxyUrl(String),
    Language(String),
}

impl SetProperty {
    /// Text VBoxManage prints to stderr before applying the property.
    pub fn warning(&self) -> Option<&'static str> {
        match self {
            SetProperty::VrdeAuthLibrary { legacy_name: true, .. } => {
                Some("Warning: 'vrdpauthlibrary' is deprecated. Use 'vrdeauthlibrary'.\n")
            }
            _ => None,
        }
    }
}

pub fn parse_setproperty(_name: &str, args: &[String]) -> Result<SetProperty, CliError> {
    let ctx = Ctx::new(HelpCmd::Setproperty);
    if args.len() != 2 {
        return Err(ctx.syntax("Incorrect number of parameters"));
    }
    let (prop, v) = (args[0].as_str(), args[1].as_str());
    let unless = |kw: &str| if v == kw { None } else { Some(v.to_string()) };
    Ok(match prop {
        "machinefolder" => SetProperty::MachineFolder(unless("default")),
        "hwvirtexclusive" => SetProperty::HwVirtExclusive(match v {
            "on" => true,
            "off" => false,
            _ => return Err(argument(format!("Invalid hwvirtexclusive argument '{v}'"))),
        }),
        "vrdeauthlibrary" | "vrdpauthlibrary" => {
            SetProperty::VrdeAuthLibrary { value: unless("default"), legacy_name: prop == "vrdpauthlibrary" }
        }
        "websrvauthlibrary" => SetProperty::WebSrvAuthLibrary(unless("default")),
        "vrdeextpack" => SetProperty::VrdeExtPack(unless("null")),
        "loghistorycount" => {
            let p = str_to_u32_ex(v, 0);
            if p.status != NumStatus::Ok {
                return Err(argument(format!("Error parsing Log history count '{v}'")));
            }
            SetProperty::LogHistoryCount(p.value)
        }
        "autostartdbpath" => SetProperty::AutostartDbPath(unless("null")),
        "defaultfrontend" => SetProperty::DefaultFrontend(unless("default")),
        "logginglevel" => SetProperty::LoggingLevel(unless("default")),
        "proxymode" => SetProperty::ProxyMode(if v.eq_ignore_ascii_case("system") {
            ProxyMode::System
        } else if v.eq_ignore_ascii_case("noproxy") {
            ProxyMode::NoProxy
        } else if v.eq_ignore_ascii_case("manual") {
            ProxyMode::Manual
        } else {
            return Err(argument(format!("Unknown proxy mode: '{v}'")));
        }),
        "proxyurl" => SetProperty::ProxyUrl(v.to_string()),
        "language" => SetProperty::Language(v.to_string()),
        _ => return Err(ctx.syntax(format!("Invalid parameter '{prop}'"))),
    })
}

// -------------------------------------------------------------- sharedfolder

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymlinkPolicy {
    /// `forbidden`.
    Forbidden,
    /// `subtree`.
    AllowedInShareSubtree,
    /// `relative`.
    AllowedToRelativeTargets,
    /// `any`.
    AllowedToAnyTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SharedFolder {
    Add {
        target: Target,
        name: String,
        /// As typed; the executor makes it absolute.
        host_path: String,
        readonly: bool,
        transient: bool,
        automount: bool,
        /// Empty when not given.
        auto_mount_point: String,
    },
    Remove {
        target: Target,
        name: String,
        transient: bool,
    },
    /// Permanent folders only; `global` is looked up as a VM name here.
    Modify {
        vm: String,
        name: String,
        readonly: Option<bool>,
        automount: Option<bool>,
        auto_mount_point: Option<String>,
        symlink_policy: Option<SymlinkPolicy>,
    },
}

const SF_ADD_OPTS: &[OptDef] = &[
    opt("--name", ch('n'), Req::String),
    opt("-name", ch('n'), Req::String),
    opt("--hostpath", ch('p'), Req::String),
    opt("-hostpath", ch('p'), Req::String),
    opt("--readonly", ch('r'), Req::Nothing),
    opt("-readonly", ch('r'), Req::Nothing),
    opt("--transient", ch('t'), Req::Nothing),
    opt("-transient", ch('t'), Req::Nothing),
    opt("--automount", ch('a'), Req::Nothing),
    opt("-automount", ch('a'), Req::Nothing),
    opt("--auto-mount-point", ch('m'), Req::String),
];

const SF_REMOVE_OPTS: &[OptDef] = &[
    opt("--name", ch('n'), Req::String),
    opt("-name", ch('n'), Req::String),
    opt("--transient", ch('t'), Req::Nothing),
    opt("-transient", ch('t'), Req::Nothing),
];

const SF_MODIFY_OPTS: &[OptDef] = &[
    opt("--name", ch('n'), Req::String),
    opt("-name", ch('n'), Req::String),
    opt("--automount", ch('a'), Req::Bool),
    opt("-automount", ch('a'), Req::Bool),
    opt("--readonly", ch('r'), Req::Bool),
    opt("-readonly", ch('r'), Req::Bool),
    opt("--symlink-policy", ch('s'), Req::String),
    opt("-symlink-policy", ch('s'), Req::String),
    opt("--auto-mount-point", ch('m'), Req::String),
    opt("-auto-mount-point", ch('m'), Req::String),
];

fn sf_machine(slot: &mut Option<String>, v: String) -> Result<(), CliError> {
    if let Some(first) = slot {
        return Err(argument(format!("Machine name given more than once: first '{first}', then '{v}'")));
    }
    *slot = Some(v);
    Ok(())
}

fn symlink_policy(s: &str) -> Option<SymlinkPolicy> {
    if s.eq_ignore_ascii_case("forbidden") {
        Some(SymlinkPolicy::Forbidden)
    } else if s.eq_ignore_ascii_case("subtree") {
        Some(SymlinkPolicy::AllowedInShareSubtree)
    } else if s.eq_ignore_ascii_case("relative") {
        Some(SymlinkPolicy::AllowedToRelativeTargets)
    } else if s.eq_ignore_ascii_case("any") {
        Some(SymlinkPolicy::AllowedToAnyTarget)
    } else {
        None
    }
}

fn parse_sf_add(ctx: &Ctx, args: &[String]) -> Result<SharedFolder, CliError> {
    let mut g = GetOpt::new(args, SF_ADD_OPTS, 1, 0);
    let mut machine: Option<String> = None;
    let (mut name, mut host_path): (Option<String>, Option<String>) = (None, None);
    let (mut readonly, mut transient, mut automount) = (false, false, false);
    let mut auto_mount_point = String::new();
    loop {
        let o = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => {
                sf_machine(&mut machine, v)?;
                continue;
            }
            Next::Opt(o) => o,
        };
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(ctx.get_opt(Unhandled::Opt(o))),
            'n' => name = Some(s(&o)),
            'p' => host_path = Some(s(&o)),
            'r' => readonly = true,
            't' => transient = true,
            'a' => automount = true,
            'm' => auto_mount_point = s(&o),
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let Some(machine) = machine else { return Err(ctx.syntax("No machine was specified")) };
    let Some(name) = name else { return Err(ctx.syntax("No shared folder name (--name) was given")) };
    if name.contains(' ') {
        return Err(ctx.syntax(format!("Invalid shared folder name '{name}': contains space")));
    }
    if name.contains('\t') {
        return Err(ctx.syntax(format!("Invalid shared folder name '{name}': contains tabs")));
    }
    if name.contains('\n') || name.contains('\r') {
        return Err(ctx.syntax(format!("Invalid shared folder name '{name}': contains newline")));
    }
    let Some(host_path) = host_path else { return Err(ctx.syntax("No host path (--hostpath) was given")) };
    if host_path.is_empty() {
        return Err(failure(format!("RTAbsPath failed on '': {PATH_ZERO_LENGTH}")));
    }
    let target = Target::from_arg(&machine);
    if target == Target::Global && transient {
        return Err(ctx.syntax("Invalid option: global and transient both specified"));
    }
    Ok(SharedFolder::Add { target, name, host_path, readonly, transient, automount, auto_mount_point })
}

fn parse_sf_remove(ctx: &Ctx, args: &[String]) -> Result<SharedFolder, CliError> {
    let mut g = GetOpt::new(args, SF_REMOVE_OPTS, 1, 0);
    let mut machine: Option<String> = None;
    let mut name: Option<String> = None;
    let mut transient = false;
    loop {
        match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => sf_machine(&mut machine, v)?,
            Next::Opt(o) if o.id == ch('n') => name = Some(s(&o)),
            Next::Opt(o) if o.id == ch('t') => transient = true,
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let Some(machine) = machine else { return Err(ctx.syntax("No machine was specified")) };
    let Some(name) = name else { return Err(ctx.syntax("No shared folder name (--name) was given")) };
    Ok(SharedFolder::Remove { target: Target::from_arg(&machine), name, transient })
}

fn parse_sf_modify(ctx: &Ctx, args: &[String]) -> Result<SharedFolder, CliError> {
    let mut g = GetOpt::new(args, SF_MODIFY_OPTS, 1, 0);
    let mut machine: Option<String> = None;
    let mut name: Option<String> = None;
    let (mut readonly, mut automount, mut amp, mut policy) = (None, None, None, None);
    loop {
        let o = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => {
                sf_machine(&mut machine, v)?;
                continue;
            }
            Next::Opt(o) => o,
        };
        match o.id as u8 as char {
            _ if o.id > 0x7f => return Err(ctx.get_opt(Unhandled::Opt(o))),
            'n' => name = Some(s(&o)),
            'r' => readonly = Some(o.value.bool()),
            'a' => automount = Some(o.value.bool()),
            'm' => amp = Some(s(&o)),
            's' => match symlink_policy(o.value.as_str()) {
                Some(p) => policy = Some(p),
                None => {
                    return Err(argument(format!("Invalid --symlink-policy argument '{}'", o.value.as_str())));
                }
            },
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let Some(vm) = machine else { return Err(ctx.syntax("No machine was specified")) };
    let Some(name) = name else { return Err(ctx.syntax("No shared folder name (--name) was supplied.")) };
    if policy.is_none() && readonly.is_none() && automount.is_none() && amp.is_none() {
        return Err(ctx.syntax("No shared folder attributes specified."));
    }
    Ok(SharedFolder::Modify { vm, name, readonly, automount, auto_mount_point: amp, symlink_policy: policy })
}

pub fn parse_sharedfolder(_name: &str, args: &[String]) -> Result<SharedFolder, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Sharedfolder);
    if args.is_empty() {
        return Err(ctx.syntax("Not enough parameters"));
    }
    match args[0].as_str() {
        "add" => {
            ctx.set_subcommand(HELP_SCOPE_SHAREDFOLDER_ADD);
            parse_sf_add(&ctx, args)
        }
        "remove" => {
            ctx.set_subcommand(HELP_SCOPE_SHAREDFOLDER_REMOVE);
            parse_sf_remove(&ctx, args)
        }
        "modify" => {
            ctx.set_subcommand(HELP_SCOPE_SHAREDFOLDER_MODIFY);
            parse_sf_modify(&ctx, args)
        }
        other => Err(ctx.unknown_subcommand(other)),
    }
}

// -------------------------------------------------------------------- extpack

#[derive(Clone, Debug, PartialEq)]
pub enum ExtPack {
    Install {
        /// As typed; the executor makes it absolute.
        tarball: String,
        replace: bool,
        /// `--accept-license` SHA-256 digests, lowercased.
        accept_license: Vec<String>,
    },
    Uninstall {
        name: String,
        force: bool,
    },
    Cleanup,
}

const EXTPACK_INSTALL_OPTS: &[OptDef] =
    &[opt("--replace", ch('r'), Req::Nothing), opt("--accept-license", ch('a'), Req::String)];
const EXTPACK_UNINSTALL_OPTS: &[OptDef] = &[opt("--force", ch('f'), Req::Nothing)];

pub fn parse_extpack(_name: &str, args: &[String]) -> Result<ExtPack, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Extpack);
    if args.is_empty() {
        return Err(ctx.no_subcommand());
    }
    match args[0].as_str() {
        "install" => {
            ctx.set_subcommand(HELP_SCOPE_EXTPACK_INSTALL);
            let mut g = GetOpt::new(args, EXTPACK_INSTALL_OPTS, 1, 0);
            let mut name: Option<String> = None;
            let mut replace = false;
            let mut accept_license = Vec::new();
            loop {
                match g.next().map_err(|e| ctx.get_opt(e))? {
                    Next::End => break,
                    Next::Opt(o) if o.id == ch('r') => replace = true,
                    Next::Opt(o) if o.id == ch('a') => accept_license.push(o.value.as_str().to_lowercase()),
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(v) => {
                        if name.is_some() {
                            // Sic: VirtualBox says "uninstall" here too.
                            return Err(ctx.syntax("Too many extension pack names given to \"extpack uninstall\""));
                        }
                        name = Some(v);
                    }
                }
            }
            let Some(tarball) = name else {
                return Err(ctx.syntax("No extension pack name was given to \"extpack install\""));
            };
            if tarball.is_empty() {
                return Err(failure(format!("RTPathAbs(,,) failed with vrc={PATH_ZERO_LENGTH}")));
            }
            Ok(ExtPack::Install { tarball, replace, accept_license })
        }
        "uninstall" => {
            ctx.set_subcommand(HELP_SCOPE_EXTPACK_UNINSTALL);
            let mut g = GetOpt::new(args, EXTPACK_UNINSTALL_OPTS, 1, 0);
            let mut name: Option<String> = None;
            let mut force = false;
            loop {
                match g.next().map_err(|e| ctx.get_opt(e))? {
                    Next::End => break,
                    Next::Opt(o) if o.id == ch('f') => force = true,
                    Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
                    Next::NonOption(v) => {
                        if name.is_some() {
                            return Err(ctx.syntax("Too many extension pack names given to \"extpack uninstall\""));
                        }
                        name = Some(v);
                    }
                }
            }
            let Some(name) = name else {
                return Err(ctx.syntax("No extension pack name was given to \"extpack uninstall\""));
            };
            Ok(ExtPack::Uninstall { name, force })
        }
        "cleanup" => {
            ctx.set_subcommand(HELP_SCOPE_EXTPACK_CLEANUP);
            if args.len() > 1 {
                return Err(ctx.too_many_parameters(&args[1..]));
            }
            Ok(ExtPack::Cleanup)
        }
        other => Err(ctx.unknown_subcommand(other)),
    }
}

// ----------------------------------------------------------------- unattended

/// One IUnattended attribute assignment, in command line order (a later one
/// overrides an earlier one for the same attribute). Paths are as typed; the
/// executor makes them absolute and reads the password files.
#[derive(Clone, Debug, PartialEq)]
pub enum UnattendedSetting {
    IsoPath(String),
    User(String),
    /// `--password` or `--user-password`.
    UserPassword(String),
    /// `--password-file` or `--user-password-file`.
    UserPasswordFile(String),
    AdminPassword(String),
    AdminPasswordFile(String),
    FullUserName(String),
    ProductKey(String),
    InstallGuestAdditions(bool),
    AdditionsIsoPath(String),
    InstallTestExecService(bool),
    ValidationKitIsoPath(String),
    Locale(String),
    Country(String),
    TimeZone(String),
    Proxy(String),
    Hostname(String),
    AuxiliaryBasePath(String),
    ImageIndex(u32),
    ScriptTemplatePath(String),
    PostInstallScriptTemplatePath(String),
    PostInstallCommand(String),
    ExtraInstallKernelParameters(String),
    Language(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Unattended {
    Detect {
        /// The last `--iso`, as typed.
        iso: String,
        machine_readable: bool,
    },
    Install {
        vm: String,
        settings: Vec<UnattendedSetting>,
        /// `--package-selection-adjustment` values; the executor joins them with `;`.
        package_selection_adjustments: Vec<String>,
        dry_run: bool,
        /// `--start-vm`, `none` when not given.
        session_type: String,
    },
}

const UNATTENDED_DETECT_OPTS: &[OptDef] =
    &[opt("--iso", ch('i'), Req::String), opt("--machine-readable", ch('M'), Req::Nothing)];

const OPT_ADMIN_PASSWORD: i32 = 1000;
const OPT_ADMIN_PASSWORD_FILE: i32 = 1001;

const UNATTENDED_INSTALL_OPTS: &[OptDef] = &[
    opt("--iso", ch('i'), Req::String),
    opt("--user", ch('u'), Req::String),
    opt("--password", ch('p'), Req::String),
    opt("--password-file", ch('X'), Req::String),
    opt("--user-password", ch('p'), Req::String),
    opt("--user-password-file", ch('X'), Req::String),
    opt("--admin-password", OPT_ADMIN_PASSWORD, Req::String),
    opt("--admin-password-file", OPT_ADMIN_PASSWORD_FILE, Req::String),
    opt("--full-user-name", ch('U'), Req::String),
    opt("--key", ch('k'), Req::String),
    opt("--install-additions", ch('A'), Req::Nothing),
    opt("--no-install-additions", ch('N'), Req::Nothing),
    opt("--additions-iso", ch('a'), Req::String),
    opt("--install-txs", ch('t'), Req::Nothing),
    opt("--no-install-txs", ch('T'), Req::Nothing),
    opt("--validation-kit-iso", ch('K'), Req::String),
    opt("--locale", ch('l'), Req::String),
    opt("--country", ch('Y'), Req::String),
    opt("--time-zone", ch('z'), Req::String),
    opt("--proxy", ch('y'), Req::String),
    opt("--hostname", ch('H'), Req::String),
    opt("--package-selection-adjustment", ch('s'), Req::String),
    opt("--dry-run", ch('D'), Req::Nothing),
    opt("--auxiliary-base-path", ch('x'), Req::String),
    opt("--image-index", ch('m'), Req::U32),
    opt("--script-template", ch('c'), Req::String),
    opt("--post-install-template", ch('C'), Req::String),
    opt("--post-install-command", ch('P'), Req::String),
    opt("--extra-install-kernel-parameters", ch('I'), Req::String),
    opt("--language", ch('L'), Req::String),
    opt("--start-vm", ch('S'), Req::String),
];

fn abs_path(ctx: &Ctx, v: &str) -> Result<String, CliError> {
    if v.is_empty() {
        return Err(ctx.syntax(format!("RTPathAbs failed on '': {PATH_ZERO_LENGTH}")));
    }
    Ok(v.to_string())
}

fn parse_unattended_detect(ctx: &Ctx, args: &[String]) -> Result<Unattended, CliError> {
    let mut g = GetOpt::new(args, UNATTENDED_DETECT_OPTS, 1, INIT_OPTS_FIRST);
    let mut iso: Option<String> = None;
    let mut machine_readable = false;
    loop {
        match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::Opt(o) if o.id == ch('i') => iso = Some(abs_path(ctx, o.value.as_str())?),
            Next::Opt(o) if o.id == ch('M') => machine_readable = true,
            Next::Opt(o) => return Err(ctx.get_opt(Unhandled::Opt(o))),
            Next::NonOption(v) => return Err(ctx.get_opt(Unhandled::NonOption(v))),
        }
    }
    let Some(iso) = iso else { return Err(ctx.syntax("No ISO specified")) };
    Ok(Unattended::Detect { iso, machine_readable })
}

fn parse_unattended_install(ctx: &Ctx, args: &[String]) -> Result<Unattended, CliError> {
    use UnattendedSetting as U;
    let mut g = GetOpt::new(args, UNATTENDED_INSTALL_OPTS, 1, INIT_OPTS_FIRST);
    let mut vm: Option<String> = None;
    let mut settings = Vec::new();
    let mut psa = Vec::new();
    let mut dry_run = false;
    let mut session_type = "none".to_string();
    loop {
        let o = match g.next().map_err(|e| ctx.get_opt(e))? {
            Next::End => break,
            Next::NonOption(v) => {
                if vm.is_some() {
                    return Err(ctx.syntax("VM name/UUID given more than once!"));
                }
                vm = Some(v);
                continue;
            }
            Next::Opt(o) => o,
        };
        let v = || s(&o);
        let setting = match o.id {
            OPT_ADMIN_PASSWORD => U::AdminPassword(v()),
            OPT_ADMIN_PASSWORD_FILE => U::AdminPasswordFile(v()),
            c if c > 0x7f => return Err(ctx.get_opt(Unhandled::Opt(o))),
            c => match c as u8 as char {
                'i' => U::IsoPath(abs_path(ctx, o.value.as_str())?),
                'u' => U::User(v()),
                'p' => U::UserPassword(v()),
                'X' => U::UserPasswordFile(v()),
                'U' => U::FullUserName(v()),
                'k' => U::ProductKey(v()),
                'A' => U::InstallGuestAdditions(true),
                'N' => U::InstallGuestAdditions(false),
                'a' => U::AdditionsIsoPath(abs_path(ctx, o.value.as_str())?),
                't' => U::InstallTestExecService(true),
                'T' => U::InstallTestExecService(false),
                'K' => U::ValidationKitIsoPath(abs_path(ctx, o.value.as_str())?),
                'l' => U::Locale(v()),
                'Y' => U::Country(v()),
                'z' => U::TimeZone(v()),
                'y' => U::Proxy(v()),
                'H' => U::Hostname(v()),
                's' => {
                    psa.push(v());
                    continue;
                }
                'D' => {
                    dry_run = true;
                    continue;
                }
                'x' => U::AuxiliaryBasePath(abs_path(ctx, o.value.as_str())?),
                'm' => U::ImageIndex(o.value.u32()),
                'c' => U::ScriptTemplatePath(abs_path(ctx, o.value.as_str())?),
                'C' => U::PostInstallScriptTemplatePath(abs_path(ctx, o.value.as_str())?),
                'P' => U::PostInstallCommand(v()),
                'I' => U::ExtraInstallKernelParameters(v()),
                'L' => U::Language(v()),
                'S' => {
                    session_type = v();
                    continue;
                }
                _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
            },
        };
        settings.push(setting);
    }
    let Some(vm) = vm else { return Err(ctx.syntax("Missing VM name/UUID")) };
    Ok(Unattended::Install { vm, settings, package_selection_adjustments: psa, dry_run, session_type })
}

pub fn parse_unattended(_name: &str, args: &[String]) -> Result<Unattended, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Unattended);
    if args.is_empty() {
        return Err(ctx.no_subcommand());
    }
    match args[0].as_str() {
        "detect" => {
            ctx.set_subcommand(HELP_SCOPE_UNATTENDED_DETECT);
            parse_unattended_detect(&ctx, args)
        }
        "install" => {
            ctx.set_subcommand(HELP_SCOPE_UNATTENDED_INSTALL);
            parse_unattended_install(&ctx, args)
        }
        other => Err(ctx.unknown_subcommand(other)),
    }
}
