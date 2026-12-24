// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{PasswordSource, getopt_fail, icase, next_opt, parse_bool, syntax_fail, with_code};
use crate::error::{CliError, Ctx, ExitCode, Piece, Stream, Unhandled, failure};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, OptDef, Req, ch, opt};
use crate::help::*;
use crate::values::{Uuid, full, rt_str_to_i32, rt_str_to_u16, rt_str_to_u32, str_to_u32_ex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardMode {
    Disabled,
    HostToGuest,
    GuestToHost,
    Bidirectional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DndMode {
    Disabled,
    HostToGuest,
    GuestToHost,
    Bidirectional,
}

fn direction_mode(s: &str) -> Option<ClipboardMode> {
    Some(match s {
        "disabled" => ClipboardMode::Disabled,
        "hosttoguest" => ClipboardMode::HostToGuest,
        "guesttohost" => ClipboardMode::GuestToHost,
        "bidirectional" => ClipboardMode::Bidirectional,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NatProtocol {
    Udp,
    Tcp,
}

/// A `natpf<N>` rule: `name,proto,hostip,hostport,guestip,guestport`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NatRule {
    pub name: String,
    pub proto: NatProtocol,
    pub host_ip: String,
    pub host_port: u16,
    pub guest_ip: String,
    pub guest_port: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromiscPolicy {
    Deny,
    /// `allow-vms` or `allow-network`.
    AllowNetwork,
    AllowAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NicAttachment {
    Null,
    /// The network name is set only when given (`nic1 nat <network>`).
    Nat(Option<String>),
    /// `bridged` or the legacy `hostif`.
    Bridged(String),
    Intnet(String),
    HostOnly(String),
    Generic(String),
    NatNetwork(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbDevice {
    Uuid(Uuid),
    /// Anything that is not a UUID is looked up as a device address.
    Address(String),
}

/// One `setscreenlayout` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenLayout {
    pub display: u32,
    pub enabled: bool,
    pub primary: bool,
    /// `(x, y, width, height, bpp)` for enabled screens.
    pub geometry: Option<(i32, i32, u32, u32, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenSelection {
    All,
    None,
    /// Screen ids; the executor checks them against the monitor count.
    List(Vec<u32>),
}

/// parseScreens without the monitor count check.
pub fn parse_screens(s: &str) -> Option<ScreenSelection> {
    if icase(s, "all") {
        return Some(ScreenSelection::All);
    }
    if icase(s, "none") {
        return Some(ScreenSelection::None);
    }
    let mut ids = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let p = str_to_u32_ex(rest, 0);
        if !p.status.is_success() {
            return None;
        }
        ids.push(p.value);
        let next = rest[p.consumed..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        if next.is_empty() {
            break;
        }
        rest = next.strip_prefix(',')?;
    }
    Some(ScreenSelection::List(ids))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordingOp {
    Enable(bool),
    Start { wait: bool },
    Stop,
    Attach,
    Screens(ScreenSelection),
    Filename(String),
    VideoResolution { width: u32, height: u32 },
    VideoRate(u32),
    VideoFps(u32),
    MaxTime(u32),
    MaxFileSize(u32),
    Options(String),
    /// An unknown word: VBoxManage silently does nothing.
    Ignored(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UartMode {
    Disconnected,
    Server(String),
    Client(String),
    TcpServer(String),
    TcpClient(String),
    File(String),
    /// Any other word is a host device path.
    HostDevice(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmProcPriority {
    Default,
    Flat,
    Low,
    Normal,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlVmAction {
    Pause,
    Resume,
    Reset,
    PowerOff,
    SaveState,
    AcpiPowerButton,
    AcpiSleepButton,
    Reboot { force: bool },
    Shutdown { force: bool },
    UnplugCpu(u32),
    PlugCpu(u32),
    CpuExecutionCap(u32),
    AudioIn(bool),
    AudioOut(bool),
    ClipboardMode(ClipboardMode),
    ClipboardFileTransfers(bool),
    DragAndDrop(DndMode),
    KeyboardPutScancode(Vec<u8>),
    KeyboardPutString(Vec<String>),
    KeyboardPutFile(String),
    /// NIC numbers are 1-based; the executor checks the chipset maximum.
    SetLinkState { nic: u32, connected: bool },
    NicTraceFile { nic: u32, file: String },
    NicTrace { nic: u32, enabled: bool },
    NatPfAdd { nic: u32, rule: NatRule },
    /// The name is empty when it was not given.
    NatPfDelete { nic: u32, name: String },
    NicProperty { nic: u32, name: String, value: String },
    NicPromisc { nic: u32, policy: PromiscPolicy },
    Nic { nic: u32, attachment: NicAttachment },
    Vrde(bool),
    /// `default` is already mapped to `0`.
    VrdePort(String),
    VrdeVideoChannelQuality(String),
    VrdeProperty { name: String, value: String },
    UsbAttach { device: UsbDevice, capture_file: Option<String> },
    UsbDetach { device: UsbDevice, capture_file: Option<String> },
    SetVideoModeHint { width: u32, height: u32, bpp: u32, display: u32, enabled: bool, origin: Option<(i32, i32)> },
    SetScreenLayout(Vec<ScreenLayout>),
    SetCredentials { username: String, password: PasswordSource, domain: String, allow_local_logon: bool },
    GuestMemoryBalloon(u32),
    Teleport {
        host: String,
        /// `u32::MAX` when not given.
        port: u32,
        max_downtime_ms: u32,
        password: Option<PasswordSource>,
        timeout_ms: u32,
        detailed_progress: bool,
    },
    ScreenshotPng { file: String, display: u32 },
    Recording(RecordingOp),
    /// Empty strings when not given.
    WebcamAttach { path: String, settings: String },
    WebcamDetach { path: String },
    WebcamList,
    AddEncPassword { id: String, password: PasswordSource, remove_on_suspend: bool },
    RemoveEncPassword(String),
    RemoveAllEncPasswords,
    ChangeUartMode { uart: u32, mode: UartMode },
    VmProcessPriority(VmProcPriority),
    /// VirtualBox validates the value but always enables autostart.
    AutostartEnabled(bool),
    AutostartDelay(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlVm {
    pub vm: String,
    /// The subcommand word as typed (`natpf1`, `vrdp`, ...).
    pub subcommand: String,
    pub action: ControlVmAction,
    /// A deprecation warning to print (RTMsgWarning) before executing.
    pub warning: Option<String>,
}

/// parseNum's error, also for the executor's NIC maximum check.
pub fn invalid_number(what: &str, raw: &str) -> CliError {
    failure(format!("Invalid {what} number '{raw}'."))
}

fn parse_num(s: &str, max: u32, what: &str) -> Result<u32, CliError> {
    let p = str_to_u32_ex(s, 10);
    if p.status.is_success() && p.consumed == s.len() && p.value >= 1 && p.value <= max {
        Ok(p.value)
    } else {
        Err(invalid_number(what, s))
    }
}

/// RTStrToUInt32Ex(.., 0, ..) accepting warnings, as `RT_FAILURE` checks do.
fn lenient_u32(s: &str) -> Option<u32> {
    let p = str_to_u32_ex(s, 0);
    p.status.is_success().then_some(p.value)
}

/// The scancode and shift state of an ASCII character on an en-us keyboard.
fn ascii_scancode(c: u8) -> Option<(u8, bool)> {
    const LETTERS: [u8; 26] = [
        0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13,
        0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c,
    ];
    Some(match c {
        b'\t' => (0x0f, false),
        b'\n' => (0x1c, false),
        b' ' => (0x39, false),
        b'1'..=b'9' => (c - b'1' + 0x02, false),
        b'0' => (0x0b, false),
        b'a'..=b'z' => (LETTERS[(c - b'a') as usize], false),
        b'A'..=b'Z' => (LETTERS[(c - b'A') as usize], true),
        b'!' => (0x02, true),
        b'"' => (0x28, true),
        b'#' => (0x04, true),
        b'$' => (0x05, true),
        b'%' => (0x06, true),
        b'&' => (0x08, true),
        b'\'' => (0x28, false),
        b'(' => (0x0a, true),
        b')' => (0x0b, true),
        b'*' => (0x09, true),
        b'+' => (0x0d, true),
        b',' => (0x33, false),
        b'-' => (0x0c, false),
        b'.' => (0x34, false),
        b'/' => (0x35, false),
        b':' => (0x27, true),
        b';' => (0x27, false),
        b'<' => (0x33, true),
        b'=' => (0x0d, false),
        b'>' => (0x34, true),
        b'?' => (0x35, true),
        b'@' => (0x03, true),
        b'[' => (0x1a, false),
        b'\\' => (0x2b, false),
        b']' => (0x1b, false),
        b'^' => (0x07, true),
        b'_' => (0x0c, true),
        // VirtualBox maps the backtick like the apostrophe.
        b'`' => (0x28, false),
        b'{' => (0x1a, true),
        b'|' => (0x2b, true),
        b'}' => (0x1b, true),
        b'~' => (0x29, true),
        _ => return None,
    })
}

fn chars_to_scancodes(bytes: &[u8], out: &mut Vec<u8>, shift: &mut bool) {
    for &c in bytes {
        if let Some((code, need_shift)) = ascii_scancode(c) {
            if *shift != need_shift {
                *shift = need_shift;
                out.push(if need_shift { 0x2a } else { 0xaa });
            }
            out.push(code);
            out.push(code | 0x80);
        }
    }
}

/// The scancodes `keyboardputstring` sends: strings joined by a space, shift released at the end.
pub fn keyboard_string_scancodes(strings: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut shift = false;
    for s in strings {
        if !out.is_empty() {
            out.push(0x39);
            out.push(0xb9);
        }
        chars_to_scancodes(s.as_bytes(), &mut out, &mut shift);
    }
    if shift {
        out.push(0xaa);
    }
    out
}

/// The scancodes `keyboardputfile` sends for the file contents (at most 64 KiB).
pub fn keyboard_file_scancodes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut shift = false;
    chars_to_scancodes(bytes, &mut out, &mut shift);
    if shift {
        out.push(0xaa);
    }
    out
}

fn split_property(s: &str) -> Option<(String, String)> {
    s.split_once('=').map(|(n, v)| (n.to_string(), v.to_string()))
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

/// The `natpf<N>` rule string. The last field takes the rest, commas included.
/// VirtualBox strips leading blanks of every field but trailing ones only at the end.
fn parse_nat_rule(ctx: &Ctx, sub: &str, raw: &str) -> Result<NatRule, CliError> {
    let raw = raw.trim_end_matches(is_space);
    let parts: Vec<&str> = raw.splitn(6, ',').map(|p| p.trim_start_matches(is_space)).collect();
    if parts.len() < 6 {
        return Err(ctx.syntax(format!("Missing or invalid argument to '{sub}'.")));
    }
    let proto = parts[1];
    let proto = if icase(proto, "udp") {
        NatProtocol::Udp
    } else if icase(proto, "tcp") {
        NatProtocol::Tcp
    } else {
        return Err(ctx.syntax(format!(
            "Wrong rule proto '{proto}' specified -- only 'udp' and 'tcp' are allowed."
        )));
    };
    Ok(NatRule {
        name: parts[0].to_string(),
        proto,
        host_ip: parts[2].to_string(),
        host_port: rt_str_to_u16(parts[3]),
        guest_ip: parts[4].to_string(),
        guest_port: rt_str_to_u16(parts[5]),
    })
}

const TELEPORT_OPTS: &[OptDef] = &[
    opt("--host", ch('h'), Req::String),
    opt("--maxdowntime", ch('d'), Req::U32),
    opt("--port", ch('P'), Req::U32),
    opt("--passwordfile", ch('p'), Req::String),
    opt("--password", ch('W'), Req::String),
    opt("--timeout", ch('t'), Req::U32),
    opt("--detailed-progress", ch('D'), Req::Nothing),
];

pub fn parse_controlvm(_name: &str, args: &[String]) -> Result<ControlVm, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Controlvm);
    if args.len() < 2 {
        return Err(ctx.syntax("Not enough parameters."));
    }
    let mut warning = None;
    match parse_action(&mut ctx, args, &mut warning) {
        Ok(action) => Ok(ControlVm { vm: args[0].clone(), subcommand: args[1].clone(), action, warning }),
        Err(mut e) => {
            if let Some(w) = warning {
                e.pieces.insert(0, (Stream::Stderr, Piece::Warning(w)));
            }
            Err(e)
        }
    }
}

fn parse_action(
    ctx: &mut Ctx,
    args: &[String],
    warning: &mut Option<String>,
) -> Result<ControlVmAction, CliError> {
    use ControlVmAction as A;
    let argc = args.len();
    let sub = args[1].as_str();
    // argv[] is NULL terminated in C and IPRT formats NULL as "<NULL>".
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("<NULL>");
    let missing = |ctx: &Ctx, what: &str| syntax_fail(ctx, format!("Missing argument to '{what}'."));
    let incorrect = |ctx: &Ctx| syntax_fail(ctx, "Incorrect number of parameters.");
    let incorrect_args = |ctx: &Ctx| syntax_fail(ctx, format!("Incorrect arguments to '{sub}'."));
    let nic_max = u32::MAX;

    let simple = [
        ("pause", HELP_SCOPE_CONTROLVM_PAUSE, A::Pause),
        ("resume", HELP_SCOPE_CONTROLVM_RESUME, A::Resume),
        ("reset", HELP_SCOPE_CONTROLVM_RESET, A::Reset),
        ("poweroff", HELP_SCOPE_CONTROLVM_POWEROFF, A::PowerOff),
        ("savestate", HELP_SCOPE_CONTROLVM_SAVESTATE, A::SaveState),
        ("acpipowerbutton", HELP_SCOPE_CONTROLVM_ACPIPOWERBUTTON, A::AcpiPowerButton),
        ("acpisleepbutton", HELP_SCOPE_CONTROLVM_ACPISLEEPBUTTON, A::AcpiSleepButton),
        ("removeallencpasswords", HELP_SCOPE_CONTROLVM_REMOVEALLENCPASSWORDS, A::RemoveAllEncPasswords),
    ];
    if let Some((_, scope, action)) = simple.into_iter().find(|(n, _, _)| *n == sub) {
        ctx.set_subcommand(scope);
        return Ok(action);
    }

    match sub {
        "unplugcpu" | "plugcpu" | "cpuexecutioncap" => {
            let (scope, max, what) = match sub {
                "unplugcpu" => (HELP_SCOPE_CONTROLVM_UNPLUGCPU, 32, "CPU"),
                "plugcpu" => (HELP_SCOPE_CONTROLVM_PLUGCPU, 32, "CPU"),
                _ => (HELP_SCOPE_CONTROLVM_CPUEXECUTIONCAP, 100, "ExecutionCap"),
            };
            ctx.set_subcommand(scope);
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            let n = parse_num(&args[2], max, what)?;
            return Ok(match sub {
                "unplugcpu" => A::UnplugCpu(n),
                "plugcpu" => A::PlugCpu(n),
                _ => A::CpuExecutionCap(n),
            });
        }
        "audioin" | "audioout" => {
            ctx.set_subcommand(if sub == "audioin" {
                HELP_SCOPE_CONTROLVM_AUDIOIN
            } else {
                HELP_SCOPE_CONTROLVM_AUDIOOUT
            });
            let on = parse_bool(arg(2)).ok_or_else(|| syntax_fail(ctx, format!("Invalid value '{}'.", arg(2))))?;
            return Ok(if sub == "audioin" { A::AudioIn(on) } else { A::AudioOut(on) });
        }
        "clipboard" => {
            if argc <= 2 {
                return Err(failure(format!("Missing argument to '{sub}'.")));
            }
            let what = args[2].as_str();
            let invalid = |ctx: &Ctx| syntax_fail(ctx, format!("Invalid '{sub} {what}' argument '{}'.", arg(3)));
            return match what {
                "mode" => {
                    ctx.set_subcommand(HELP_SCOPE_CONTROLVM_CLIPBOARD_MODE);
                    if argc <= 3 {
                        return Err(syntax_fail(ctx, format!("Missing argument to '{sub} {what}'.")));
                    }
                    direction_mode(&args[3]).map(A::ClipboardMode).ok_or_else(|| invalid(ctx))
                }
                "filetransfers" => {
                    ctx.set_subcommand(HELP_SCOPE_CONTROLVM_CLIPBOARD_FILETRANSFERS);
                    if argc <= 3 {
                        return Err(syntax_fail(ctx, format!("Missing argument to '{sub} {what}'.")));
                    }
                    parse_bool(&args[3]).map(A::ClipboardFileTransfers).ok_or_else(|| invalid(ctx))
                }
                _ => Err(failure(format!("Invalid '{sub}' argument '{what}'."))),
            };
        }
        "draganddrop" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_DRAGANDDROP);
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            let mode = direction_mode(&args[2])
                .ok_or_else(|| syntax_fail(ctx, format!("Invalid '{sub}' argument '{}'.", args[2])))?;
            return Ok(A::DragAndDrop(match mode {
                ClipboardMode::Disabled => DndMode::Disabled,
                ClipboardMode::HostToGuest => DndMode::HostToGuest,
                ClipboardMode::GuestToHost => DndMode::GuestToHost,
                ClipboardMode::Bidirectional => DndMode::Bidirectional,
            }));
        }
        "reboot" | "shutdown" => {
            let force = argc >= 3 && args[2] == "--force";
            return Ok(if sub == "reboot" {
                ctx.set_subcommand(HELP_SCOPE_CONTROLVM_REBOOT);
                A::Reboot { force }
            } else {
                ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SHUTDOWN);
                A::Shutdown { force }
            });
        }
        "keyboardputscancode" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_KEYBOARDPUTSCANCODE);
            if argc <= 2 {
                return Err(syntax_fail(
                    ctx,
                    format!("Missing argument to '{sub}'. Expected IBM PC AT set 2 keyboard scancode(s)."),
                ));
            }
            let mut codes = Vec::with_capacity(argc - 2);
            for a in &args[2..] {
                let b = a.as_bytes();
                if b.len() != 2 || !b[0].is_ascii_hexdigit() || !b[1].is_ascii_hexdigit() {
                    return Err(failure(format!("'{a}' is not a hex byte!")));
                }
                codes.push(u8::from_str_radix(a, 16).unwrap_or(0));
            }
            return Ok(A::KeyboardPutScancode(codes));
        }
        "keyboardputstring" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_KEYBOARDPUTSTRING);
            if argc <= 2 {
                return Err(syntax_fail(ctx, format!("Missing argument to '{sub}'. Expected ASCII string(s).")));
            }
            return Ok(A::KeyboardPutString(args[2..].to_vec()));
        }
        "keyboardputfile" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_KEYBOARDPUTFILE);
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            return Ok(A::KeyboardPutFile(args[2].clone()));
        }
        _ => {}
    }

    if let Some(num) = sub.strip_prefix("setlinkstate") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SETLINKSTATE);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        let connected =
            parse_bool(&args[2]).ok_or_else(|| syntax_fail(ctx, format!("Invalid link state '{}'.", args[2])))?;
        return Ok(A::SetLinkState { nic, connected });
    }
    if let Some(num) = sub.strip_prefix("nictracefile") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NICTRACEFILE);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        return Ok(A::NicTraceFile { nic, file: args[2].clone() });
    }
    if let Some(num) = sub.strip_prefix("nictrace") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NICTRACE);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        let enabled = parse_bool(&args[2])
            .ok_or_else(|| syntax_fail(ctx, format!("Invalid nictrace{nic} argument '{}'.", args[2])))?;
        return Ok(A::NicTrace { nic, enabled });
    }
    if argc > 2
        && let Some(num) = sub.strip_prefix("natpf")
    {
        let nic = parse_num(num, nic_max, "NIC")?;
        if args[2] == "delete" {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NATPF_DELETE);
            return Ok(A::NatPfDelete { nic, name: args.get(3).cloned().unwrap_or_default() });
        }
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NATPF);
        return Ok(A::NatPfAdd { nic, rule: parse_nat_rule(ctx, sub, &args[2])? });
    }
    if let Some(num) = sub.strip_prefix("nicproperty") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NICPROPERTY);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        let (name, value) = split_property(&args[2])
            .ok_or_else(|| syntax_fail(ctx, format!("Invalid nicproperty{nic} argument '{}'.", args[2])))?;
        return Ok(A::NicProperty { nic, name, value });
    }
    if let Some(num) = sub.strip_prefix("nicpromisc") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NICPROMISC);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        let policy = match args[2].as_str() {
            "deny" => PromiscPolicy::Deny,
            "allow-vms" | "allow-network" => PromiscPolicy::AllowNetwork,
            "allow-all" => PromiscPolicy::AllowAll,
            other => return Err(syntax_fail(ctx, format!("Unknown promiscuous mode policy '{other}'."))),
        };
        return Ok(A::NicPromisc { nic, policy });
    }
    if let Some(num) = sub.strip_prefix("nic") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_NIC);
        let nic = parse_num(num, nic_max, "NIC")?;
        if argc <= 2 {
            return Err(missing(ctx, sub));
        }
        let kind = args[2].as_str();
        let needs = |ctx: &Ctx| -> Result<String, CliError> {
            if argc <= 3 { Err(missing(ctx, kind)) } else { Ok(args[3].clone()) }
        };
        let attachment = match kind {
            "null" => NicAttachment::Null,
            "nat" => NicAttachment::Nat((argc == 4).then(|| args[3].clone())),
            "bridged" | "hostif" => NicAttachment::Bridged(needs(ctx)?),
            "intnet" => NicAttachment::Intnet(needs(ctx)?),
            "hostonly" => NicAttachment::HostOnly(needs(ctx)?),
            "generic" => NicAttachment::Generic(needs(ctx)?),
            "natnetwork" => NicAttachment::NatNetwork(needs(ctx)?),
            _ => return Err(syntax_fail(ctx, format!("Invalid type '{kind}' specfied for NIC {nic}."))),
        };
        return Ok(A::Nic { nic, attachment });
    }

    match sub {
        "vrde" | "vrdp" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_VRDE);
            if sub == "vrdp" {
                *warning = Some("'vrdp' is deprecated. Use 'vrde'.".into());
            }
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            return parse_bool(&args[2])
                .map(A::Vrde)
                .ok_or_else(|| syntax_fail(ctx, format!("Invalid remote desktop server state '{}'.", args[2])));
        }
        "vrdeport" | "vrdpport" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_VRDEPORT);
            if sub == "vrdpport" {
                *warning = Some("'vrdpport' is deprecated. Use 'vrdeport'.".into());
            }
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            let ports = if args[2] == "default" { "0".to_string() } else { args[2].clone() };
            return Ok(A::VrdePort(ports));
        }
        "vrdevideochannelquality" | "vrdpvideochannelquality" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_VRDEVIDEOCHANNELQUALITY);
            if sub == "vrdpvideochannelquality" {
                *warning = Some("'vrdpvideochannelquality' is deprecated. Use 'vrdevideochannelquality'.".into());
            }
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            return Ok(A::VrdeVideoChannelQuality(args[2].clone()));
        }
        "vrdeproperty" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_VRDEPROPERTY);
            if argc <= 2 {
                return Err(missing(ctx, sub));
            }
            let (name, value) = split_property(&args[2])
                .ok_or_else(|| syntax_fail(ctx, format!("Invalid vrdeproperty argument '{}'.", args[2])))?;
            return Ok(A::VrdeProperty { name, value });
        }
        "usbattach" | "usbdetach" => {
            let attach = sub == "usbattach";
            ctx.set_subcommand(if attach { HELP_SCOPE_CONTROLVM_USBATTACH } else { HELP_SCOPE_CONTROLVM_USBDETACH });
            if argc < 3 {
                return Err(syntax_fail(ctx, "Not enough parameters."));
            }
            if argc == 4 || argc > 5 {
                return Err(syntax_fail(ctx, "Wrong number of arguments."));
            }
            let mut capture_file = None;
            if argc == 5 {
                if args[3] != "--capturefile" {
                    return Err(syntax_fail(ctx, format!("Invalid parameter '{}'.", args[3])));
                }
                capture_file = Some(args[4].clone());
            }
            let device = match Uuid::parse(&args[2]) {
                Some(u) if u.is_nil() => {
                    return Err(syntax_fail(ctx, format!("Zero UUID argument '{}'.", args[2])));
                }
                Some(u) => UsbDevice::Uuid(u),
                None => UsbDevice::Address(args[2].clone()),
            };
            return Ok(if attach { A::UsbAttach { device, capture_file } } else { A::UsbDetach { device, capture_file } });
        }
        "setvideomodehint" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SETVIDEOMODEHINT);
            if !matches!(argc, 5 | 6 | 7 | 9) {
                return Err(incorrect(ctx));
            }
            let mut enabled = true;
            if argc >= 7 {
                enabled = parse_bool(&args[6])
                    .ok_or_else(|| syntax_fail(ctx, "Either \"yes\" or \"no\" is expected."))?;
            }
            return Ok(A::SetVideoModeHint {
                width: rt_str_to_u32(&args[2]),
                height: rt_str_to_u32(&args[3]),
                bpp: rt_str_to_u32(&args[4]),
                display: if argc >= 6 { rt_str_to_u32(&args[5]) } else { 0 },
                enabled,
                origin: (argc == 9).then(|| (rt_str_to_i32(&args[7]), rt_str_to_i32(&args[8]))),
            });
        }
        "setscreenlayout" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SETSCREENLAYOUT);
            if argc < 4 {
                return Err(incorrect(ctx));
            }
            let mut layouts = Vec::new();
            let mut rest = &args[2..];
            while rest.len() >= 2 {
                let display = rt_str_to_u32(&rest[0]);
                let (enabled, primary) = if icase(&rest[1], "primary") {
                    (true, true)
                } else if icase(&rest[1], "on") {
                    (true, false)
                } else if icase(&rest[1], "off") {
                    (false, false)
                } else {
                    return Err(syntax_fail(ctx, "Display status must be <on> or <off>."));
                };
                let mut geometry = None;
                if enabled {
                    if rest.len() < 7 {
                        return Err(incorrect(ctx));
                    }
                    geometry = Some((
                        rt_str_to_u32(&rest[2]) as i32,
                        rt_str_to_u32(&rest[3]) as i32,
                        rt_str_to_u32(&rest[4]),
                        rt_str_to_u32(&rest[5]),
                        rt_str_to_u32(&rest[6]),
                    ));
                    rest = &rest[7..];
                } else {
                    rest = &rest[2..];
                }
                layouts.push(ScreenLayout { display, enabled, primary, geometry });
            }
            return Ok(A::SetScreenLayout(layouts));
        }
        "setcredentials" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SETCREDENTIALS);
            let is_pwfile = |i: usize| args.get(i).is_some_and(|a| a == "-p" || a == "--passwordfile");
            let mut allow_local_logon = true;
            if argc == 7 || (argc == 8 && is_pwfile(3)) {
                let flag = args[5 + (argc - 7)].as_str();
                if flag != "--allowlocallogon" && flag != "-allowlocallogon" {
                    return Err(syntax_fail(ctx, format!("Invalid parameter '{}'.", args[5])));
                }
                if args[6 + (argc - 7)] == "no" {
                    allow_local_logon = false;
                }
            } else if argc != 5 && (argc != 6 || !is_pwfile(3)) {
                return Err(incorrect(ctx));
            }
            let (password, domain) = if argc == 5 || argc == 7 {
                (PasswordSource::Literal(args[3].clone()), args[4].clone())
            } else {
                (PasswordSource::File(args[4].clone()), args[5].clone())
            };
            return Ok(A::SetCredentials { username: args[2].clone(), password, domain, allow_local_logon });
        }
        "guestmemoryballoon" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_GUESTMEMORYBALLOON);
            if argc != 3 {
                return Err(incorrect(ctx));
            }
            return full(str_to_u32_ex(&args[2], 0)).map(A::GuestMemoryBalloon).ok_or_else(|| {
                syntax_fail(ctx, format!("Error parsing guest memory balloon size '{}'.", args[2]))
            });
        }
        "teleport" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_TELEPORT);
            let mut host = String::new();
            let mut port = u32::MAX;
            let mut max_downtime_ms = 250;
            let mut password = None;
            let mut timeout_ms = 0;
            let mut detailed_progress = false;
            let mut g = GetOpt::new(args, TELEPORT_OPTS, 2, INIT_NO_STD_OPTS);
            while let Some(o) = next_opt(&mut g).map_err(|u| getopt_fail(ctx, u))? {
                match o.id as u8 {
                    b'h' => host = o.value.as_str().to_string(),
                    b'd' => max_downtime_ms = o.value.u32(),
                    b'D' => detailed_progress = true,
                    b'P' => port = o.value.u32(),
                    b'p' => password = Some(PasswordSource::File(o.value.as_str().to_string())),
                    b'W' => password = Some(PasswordSource::Literal(o.value.as_str().to_string())),
                    b't' => timeout_ms = o.value.u32(),
                    _ => return Err(getopt_fail(ctx, Unhandled::Opt(o))),
                }
            }
            return Ok(A::Teleport { host, port, max_downtime_ms, password, timeout_ms, detailed_progress });
        }
        "screenshotpng" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_SCREENSHOTPNG);
            if argc <= 2 || argc > 4 {
                return Err(incorrect(ctx));
            }
            let mut display = 0;
            if argc == 4 {
                display = full(str_to_u32_ex(&args[3], 0))
                    .ok_or_else(|| syntax_fail(ctx, format!("Error parsing display number '{}'.", args[3])))?;
            }
            return Ok(A::ScreenshotPng { file: args[2].clone(), display });
        }
        "recording" | "videocap" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_RECORDING);
            if sub == "videocap" {
                *warning = Some("Sub command 'videocap' is deprecated -- please use 'recording' instead .".into());
            }
            if argc < 3 {
                return Err(incorrect(ctx));
            }
            let op = args[2].as_str();
            if let Some(on) = parse_bool(op) {
                return Ok(A::Recording(RecordingOp::Enable(on)));
            }
            let want = |n: usize| if argc != n { Err(incorrect(ctx)) } else { Ok(()) };
            let num = |i: usize, what: &str| {
                lenient_u32(&args[i]).ok_or_else(|| syntax_fail(ctx, format!("Error parsing {what} '{}'.", args[i])))
            };
            let r = match op {
                "start" => RecordingOp::Start { wait: argc >= 4 && args[3] == "--wait" },
                "stop" => RecordingOp::Stop,
                "attach" => RecordingOp::Attach,
                "screens" => {
                    want(4)?;
                    RecordingOp::Screens(parse_screens(&args[3]).ok_or_else(|| {
                        syntax_fail(ctx, format!("Error parsing list of screen IDs '{}'.", args[3]))
                    })?)
                }
                "filename" => {
                    want(4)?;
                    RecordingOp::Filename(args[3].clone())
                }
                "videores" | "videoresolution" => {
                    want(5)?;
                    RecordingOp::VideoResolution { width: num(3, "video width")?, height: num(4, "video height")? }
                }
                "videorate" => {
                    want(4)?;
                    RecordingOp::VideoRate(num(3, "video rate")?)
                }
                "videofps" => {
                    want(4)?;
                    RecordingOp::VideoFps(num(3, "video FPS")?)
                }
                "maxtime" => {
                    want(4)?;
                    RecordingOp::MaxTime(num(3, "maximum time")?)
                }
                "maxfilesize" => {
                    want(4)?;
                    RecordingOp::MaxFileSize(num(3, "maximum file size")?)
                }
                "opts" => {
                    want(4)?;
                    RecordingOp::Options(args[3].clone())
                }
                other => RecordingOp::Ignored(other.to_string()),
            };
            return Ok(A::Recording(r));
        }
        "webcam" => {
            if argc < 3 {
                return Err(failure(format!("Missing argument to '{sub}'.")));
            }
            let opt_arg = |i: usize| args.get(i).cloned().unwrap_or_default();
            return match args[2].as_str() {
                "attach" => {
                    ctx.set_subcommand(HELP_SCOPE_CONTROLVM_WEBCAM_ATTACH);
                    Ok(A::WebcamAttach { path: opt_arg(3), settings: opt_arg(4) })
                }
                "detach" => {
                    ctx.set_subcommand(HELP_SCOPE_CONTROLVM_WEBCAM_DETACH);
                    Ok(A::WebcamDetach { path: opt_arg(3) })
                }
                "list" => {
                    ctx.set_subcommand(HELP_SCOPE_CONTROLVM_WEBCAM_LIST);
                    Ok(A::WebcamList)
                }
                _ => Err(failure(format!("Invalid argument to '{sub}'."))),
            };
        }
        "addencpassword" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_ADDENCPASSWORD);
            // These syntax errors leave the exit code at success in VirtualBox.
            if argc != 4 && argc != 6 {
                return Err(with_code(ctx.syntax("Incorrect number of parameters."), ExitCode::Success));
            }
            let mut remove_on_suspend = false;
            if argc == 6 {
                if args[4] != "--removeonsuspend" || (args[5] != "yes" && args[5] != "no") {
                    return Err(with_code(ctx.syntax("Invalid parameters."), ExitCode::Success));
                }
                remove_on_suspend = args[5] == "yes";
            }
            let password =
                if args[3] == "-" { PasswordSource::Console } else { PasswordSource::File(args[3].clone()) };
            return Ok(A::AddEncPassword { id: args[2].clone(), password, remove_on_suspend });
        }
        "removeencpassword" => {
            ctx.set_subcommand(HELP_SCOPE_CONTROLVM_REMOVEENCPASSWORD);
            if argc != 3 {
                return Err(with_code(ctx.syntax("Incorrect number of parameters."), ExitCode::Success));
            }
            return Ok(A::RemoveEncPassword(args[2].clone()));
        }
        _ => {}
    }

    if let Some(num) = sub.strip_prefix("changeuartmode") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_CHANGEUARTMODE);
        let uart = parse_num(num, 4, "UART")?;
        if argc < 3 {
            return Err(missing(ctx, sub));
        }
        let m = args[2].as_str();
        let mode = if icase(m, "disconnected") {
            if argc != 3 {
                return Err(incorrect_args(ctx));
            }
            UartMode::Disconnected
        } else if ["server", "client", "tcpserver", "tcpclient", "file"].iter().any(|w| icase(m, w)) {
            if argc != 4 {
                return Err(incorrect_args(ctx));
            }
            let path = args[3].clone();
            match m.to_ascii_lowercase().as_str() {
                "server" => UartMode::Server(path),
                "client" => UartMode::Client(path),
                "tcpserver" => UartMode::TcpServer(path),
                "tcpclient" => UartMode::TcpClient(path),
                _ => UartMode::File(path),
            }
        } else {
            if argc != 3 {
                return Err(incorrect_args(ctx));
            }
            UartMode::HostDevice(m.to_string())
        };
        return Ok(A::ChangeUartMode { uart, mode });
    }
    if sub.starts_with("vm-process-pri") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_VM_PROCESS_PRIORITY);
        if argc != 3 {
            return Err(incorrect_args(ctx));
        }
        let p = args[2].as_str();
        let prio = match () {
            _ if icase(p, "default") => VmProcPriority::Default,
            _ if icase(p, "flat") => VmProcPriority::Flat,
            _ if icase(p, "low") => VmProcPriority::Low,
            _ if icase(p, "normal") => VmProcPriority::Normal,
            _ if icase(p, "high") => VmProcPriority::High,
            _ => return Err(syntax_fail(ctx, format!("Invalid vm-process-priority '{p}'."))),
        };
        return Ok(A::VmProcessPriority(prio));
    }
    if sub.starts_with("autostart-enabled") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_AUTOSTART_ENABLED);
        if argc != 3 {
            return Err(incorrect_args(ctx));
        }
        return parse_bool(&args[2])
            .map(A::AutostartEnabled)
            .ok_or_else(|| syntax_fail(ctx, format!("Invalid value '{}'.", args[2])));
    }
    if sub.starts_with("autostart-delay") {
        ctx.set_subcommand(HELP_SCOPE_CONTROLVM_AUTOSTART_DELAY);
        if argc != 3 {
            return Err(incorrect_args(ctx));
        }
        let p = str_to_u32_ex(&args[2], 10);
        if !p.status.is_success() || p.consumed != args[2].len() {
            return Err(syntax_fail(ctx, format!("Invalid autostart delay number '{}'.", args[2])));
        }
        return Ok(A::AutostartDelay(p.value));
    }
    Err(syntax_fail(ctx, format!("Invalid parameter '{sub}'.")))
}
