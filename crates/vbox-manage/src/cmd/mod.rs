// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The command table, global option handling and dispatch to the per-command
//! parsers.

use crate::error::{CliError, Ctx, ExitCode, Piece, Stream, failure};
use crate::help::{HelpCmd, SCOPE_GLOBAL};

pub mod appliance;
pub mod control;
pub mod disk;
pub mod guest;
pub mod info;
pub mod modifyvm;
pub mod net;
pub mod vm;

/// A fully parsed VBoxManage command.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    InternalCommands(appliance::InternalCommands),
    List(info::List),
    ShowVmInfo(info::ShowVmInfo),
    RegisterVm(vm::RegisterVm),
    UnregisterVm(vm::UnregisterVm),
    CloneVm(vm::CloneVm),
    MoveVm(vm::MoveVm),
    EncryptVm(vm::EncryptVm),
    MediumProperty(disk::MediumProperty),
    CreateMedium(disk::CreateMedium),
    ModifyMedium(disk::ModifyMedium),
    CloneMedium(disk::CloneMedium),
    EncryptMedium(disk::EncryptMedium),
    CheckMediumPwd(disk::CheckMediumPwd),
    CreateVm(vm::CreateVm),
    ModifyVm(modifyvm::ModifyVm),
    StartVm(vm::StartVm),
    ControlVm(control::ControlVm),
    Clipboard(guest::Clipboard),
    Unattended(vm::Unattended),
    DiscardState(vm::DiscardState),
    AdoptState(vm::AdoptState),
    Snapshot(control::Snapshot),
    CloseMedium(disk::CloseMedium),
    StorageAttach(control::StorageAttach),
    StorageCtl(control::StorageCtl),
    ShowMediumInfo(disk::ShowMediumInfo),
    MediumIo(disk::MediumIo),
    GetExtraData(vm::GetExtraData),
    SetExtraData(vm::SetExtraData),
    SetProperty(vm::SetProperty),
    UsbFilter(net::UsbFilter),
    SharedFolder(vm::SharedFolder),
    GuestProperty(guest::GuestProperty),
    GuestControl(guest::GuestControl),
    Metrics(net::Metrics),
    Import(appliance::Import),
    Export(appliance::Export),
    SignOva(appliance::SignOva),
    HostOnlyIf(net::HostOnlyIf),
    HostOnlyNet(net::HostOnlyNet),
    DhcpServer(net::DhcpServer),
    NatNetwork(net::NatNetwork),
    ExtPack(vm::ExtPack),
    BandwidthCtl(control::BandwidthCtl),
    DebugVm(net::DebugVm),
    ConvertFromRaw(disk::ConvertFromRaw),
    UsbDevSource(net::UsbDevSource),
    CloudProfile(appliance::CloudProfile),
    Cloud(appliance::Cloud),
    UpdateCheck(net::UpdateCheck),
    ModifyNvram(net::ModifyNvram),
    ObjTracker(net::ObjTracker),
}

type Parser = fn(&str, &[String]) -> Result<Command, CliError>;

/// One entry of the command table (VBMGCMD).
pub struct CommandDef {
    pub name: &'static str,
    /// `None` for `internalcommands`, which has its own usage text.
    pub help: Option<HelpCmd>,
    parse: Parser,
}

macro_rules! def {
    ($name:literal, $help:expr, $variant:ident, $f:path) => {
        CommandDef {
            name: $name,
            help: $help,
            parse: |n, a| $f(n, a).map(Command::$variant),
        }
    };
}

/// g_aCommands, in VirtualBox's order. Legacy aliases share the help id of
/// the command they alias, which is how `VBoxManage commands` skips them.
pub static COMMANDS: &[CommandDef] = &[
    def!("internalcommands", None, InternalCommands, appliance::parse_internalcommands),
    def!("list", Some(HelpCmd::List), List, info::parse_list),
    def!("showvminfo", Some(HelpCmd::Showvminfo), ShowVmInfo, info::parse_showvminfo),
    def!("registervm", Some(HelpCmd::Registervm), RegisterVm, vm::parse_registervm),
    def!("unregistervm", Some(HelpCmd::Unregistervm), UnregisterVm, vm::parse_unregistervm),
    def!("clonevm", Some(HelpCmd::Clonevm), CloneVm, vm::parse_clonevm),
    def!("movevm", Some(HelpCmd::Movevm), MoveVm, vm::parse_movevm),
    def!("encryptvm", Some(HelpCmd::Encryptvm), EncryptVm, vm::parse_encryptvm),
    def!("mediumproperty", Some(HelpCmd::Mediumproperty), MediumProperty, disk::parse_mediumproperty),
    def!("hdproperty", Some(HelpCmd::Mediumproperty), MediumProperty, disk::parse_mediumproperty),
    def!("createmedium", Some(HelpCmd::Createmedium), CreateMedium, disk::parse_createmedium),
    def!("createhd", Some(HelpCmd::Createmedium), CreateMedium, disk::parse_createmedium),
    def!("createvdi", Some(HelpCmd::Createmedium), CreateMedium, disk::parse_createmedium),
    def!("modifymedium", Some(HelpCmd::Modifymedium), ModifyMedium, disk::parse_modifymedium),
    def!("modifyhd", Some(HelpCmd::Modifymedium), ModifyMedium, disk::parse_modifymedium),
    def!("modifyvdi", Some(HelpCmd::Modifymedium), ModifyMedium, disk::parse_modifymedium),
    def!("clonemedium", Some(HelpCmd::Clonemedium), CloneMedium, disk::parse_clonemedium),
    def!("clonehd", Some(HelpCmd::Clonemedium), CloneMedium, disk::parse_clonemedium),
    def!("clonevdi", Some(HelpCmd::Clonemedium), CloneMedium, disk::parse_clonemedium),
    def!("encryptmedium", Some(HelpCmd::Encryptmedium), EncryptMedium, disk::parse_encryptmedium),
    def!("checkmediumpwd", Some(HelpCmd::Checkmediumpwd), CheckMediumPwd, disk::parse_checkmediumpwd),
    def!("createvm", Some(HelpCmd::Createvm), CreateVm, vm::parse_createvm),
    def!("modifyvm", Some(HelpCmd::Modifyvm), ModifyVm, modifyvm::parse_modifyvm),
    def!("startvm", Some(HelpCmd::Startvm), StartVm, vm::parse_startvm),
    def!("controlvm", Some(HelpCmd::Controlvm), ControlVm, control::parse_controlvm),
    def!("clipboard", Some(HelpCmd::Clipboard), Clipboard, guest::parse_clipboard),
    def!("unattended", Some(HelpCmd::Unattended), Unattended, vm::parse_unattended),
    def!("discardstate", Some(HelpCmd::Discardstate), DiscardState, vm::parse_discardstate),
    def!("adoptstate", Some(HelpCmd::Adoptstate), AdoptState, vm::parse_adoptstate),
    def!("snapshot", Some(HelpCmd::Snapshot), Snapshot, control::parse_snapshot),
    def!("closemedium", Some(HelpCmd::Closemedium), CloseMedium, disk::parse_closemedium),
    def!("storageattach", Some(HelpCmd::Storageattach), StorageAttach, control::parse_storageattach),
    def!("storagectl", Some(HelpCmd::Storagectl), StorageCtl, control::parse_storagectl),
    def!("showmediuminfo", Some(HelpCmd::Showmediuminfo), ShowMediumInfo, disk::parse_showmediuminfo),
    def!("showhdinfo", Some(HelpCmd::Showmediuminfo), ShowMediumInfo, disk::parse_showmediuminfo),
    def!("showvdiinfo", Some(HelpCmd::Showmediuminfo), ShowMediumInfo, disk::parse_showmediuminfo),
    def!("mediumio", Some(HelpCmd::Mediumio), MediumIo, disk::parse_mediumio),
    def!("getextradata", Some(HelpCmd::Getextradata), GetExtraData, vm::parse_getextradata),
    def!("setextradata", Some(HelpCmd::Setextradata), SetExtraData, vm::parse_setextradata),
    def!("setproperty", Some(HelpCmd::Setproperty), SetProperty, vm::parse_setproperty),
    def!("usbfilter", Some(HelpCmd::Usbfilter), UsbFilter, net::parse_usbfilter),
    def!("sharedfolder", Some(HelpCmd::Sharedfolder), SharedFolder, vm::parse_sharedfolder),
    def!("guestproperty", Some(HelpCmd::Guestproperty), GuestProperty, guest::parse_guestproperty),
    def!("guestcontrol", Some(HelpCmd::Guestcontrol), GuestControl, guest::parse_guestcontrol),
    def!("metrics", Some(HelpCmd::Metrics), Metrics, net::parse_metrics),
    def!("import", Some(HelpCmd::Import), Import, appliance::parse_import),
    def!("export", Some(HelpCmd::Export), Export, appliance::parse_export),
    def!("signova", Some(HelpCmd::Signova), SignOva, appliance::parse_signova),
    def!("hostonlyif", Some(HelpCmd::Hostonlyif), HostOnlyIf, net::parse_hostonlyif),
    def!("hostonlynet", Some(HelpCmd::Hostonlynet), HostOnlyNet, net::parse_hostonlynet),
    def!("dhcpserver", Some(HelpCmd::Dhcpserver), DhcpServer, net::parse_dhcpserver),
    def!("natnetwork", Some(HelpCmd::Natnetwork), NatNetwork, net::parse_natnetwork),
    def!("extpack", Some(HelpCmd::Extpack), ExtPack, vm::parse_extpack),
    def!("bandwidthctl", Some(HelpCmd::Bandwidthctl), BandwidthCtl, control::parse_bandwidthctl),
    def!("debugvm", Some(HelpCmd::Debugvm), DebugVm, net::parse_debugvm),
    def!("convertfromraw", Some(HelpCmd::Convertfromraw), ConvertFromRaw, disk::parse_convertfromraw),
    def!("convertdd", Some(HelpCmd::Convertfromraw), ConvertFromRaw, disk::parse_convertfromraw),
    def!("usbdevsource", Some(HelpCmd::Usbdevsource), UsbDevSource, net::parse_usbdevsource),
    def!("cloudprofile", Some(HelpCmd::Cloudprofile), CloudProfile, appliance::parse_cloudprofile),
    def!("cloud", Some(HelpCmd::Cloud), Cloud, appliance::parse_cloud),
    def!("updatecheck", Some(HelpCmd::Updatecheck), UpdateCheck, net::parse_updatecheck),
    def!("modifynvram", Some(HelpCmd::Modifynvram), ModifyNvram, net::parse_modifynvram),
    def!("objtracker", Some(HelpCmd::Objtracker), ObjTracker, net::parse_objtracker),
];

/// lookupCommand.
pub fn lookup(name: &str) -> Option<&'static CommandDef> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// The text of `VBoxManage commands`.
pub fn commands_text() -> String {
    let mut s = String::from("commands:\n");
    for (i, c) in COMMANDS.iter().enumerate() {
        if i == 0 || c.help != COMMANDS[i - 1].help {
            s.push_str(&format!("    {}\n", c.name));
        }
    }
    s
}

/// Options that come before the command name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalOptions {
    /// `-q`, `--nologo`.
    pub nologo: bool,
    /// `-d`, `--detailed-progress`.
    pub detailed_progress: bool,
    /// `--settingspw <pw>`.
    pub settings_pw: Option<String>,
    /// `--settingspwfile <file>`.
    pub settings_pw_file: Option<String>,
    /// The response file that was expanded, if any.
    pub response_file: Option<String>,
}

/// A parsed command line.
#[derive(Clone, Debug, PartialEq)]
pub struct Invocation {
    pub globals: GlobalOptions,
    /// The command name as typed (`createhd`, `createmedium`, ...).
    pub command_name: String,
    pub command: Command,
}

fn is_help_word(s: &str) -> bool {
    matches!(s, "help" | "--help" | "-?" | "-h" | "-help")
}

/// RTGetOptArgvFromString with RTGETOPTARGV_CNV_QUOTE_BOURNE_SH and the
/// default separators, as used for `@response-file`.
pub fn split_bourne(s: &str) -> Vec<String> {
    let seps = [' ', '\t', '\n', '\r'];
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    loop {
        while it.peek().is_some_and(|c| seps.contains(c)) {
            it.next();
        }
        if it.peek().is_none() {
            break;
        }
        let mut arg = String::new();
        let mut quote: Option<char> = None;
        while let Some(c) = it.next() {
            match quote {
                None => {
                    if c == '"' || c == '\'' {
                        quote = Some(c);
                    } else if seps.contains(&c) {
                        break;
                    } else if c != '\\' {
                        arg.push(c);
                    } else {
                        match it.next() {
                            Some(e) => arg.push(e),
                            None => break,
                        }
                    }
                }
                Some(q) if q != c => {
                    if c != '\\' || q == '\'' {
                        arg.push(c);
                    } else {
                        let Some(e) = it.next() else { break };
                        if !matches!(e, '"' | '\\' | '`' | '$' | '\n') {
                            // IPRT re-emits the quote character here, not the backslash.
                            arg.push(q);
                        }
                        arg.push(e);
                    }
                }
                Some(_) => quote = None,
            }
        }
        out.push(arg);
    }
    out
}

/// Reads a response file. Supplied by the caller so parsing stays pure.
pub type ResponseFileReader<'a> = &'a mut dyn FnMut(&str) -> std::io::Result<Vec<u8>>;

fn io_status(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => "VERR_FILE_NOT_FOUND",
        std::io::ErrorKind::PermissionDenied => "VERR_ACCESS_DENIED",
        std::io::ErrorKind::IsADirectory => "VERR_IS_A_DIRECTORY",
        _ => "VERR_READ_ERROR",
    }
}

/// The VBoxManage main(): global options, help, version, command lookup and
/// dispatch. `args` excludes the program name.
pub fn parse_with(args: &[String], read_file: ResponseFileReader<'_>) -> Result<Invocation, CliError> {
    let mut argv: Vec<String> = Vec::with_capacity(args.len() + 1);
    argv.push("VBoxManage".to_string());
    argv.extend(args.iter().cloned());

    let mut globals = GlobalOptions::default();
    let mut show_logo = false;
    let mut show_help = false;
    let mut i_cmd = 1usize;
    let mut response_done = false;
    let common = Ctx::new(HelpCmd::Common);

    let mut i = 1usize;
    while i < argv.len() || argv.len() <= i_cmd {
        let argc = argv.len();
        if argc <= i_cmd || is_help_word(&argv[i]) {
            if i + 1 >= argc {
                return Err(CliError::new(ExitCode::Success)
                    .push(Stream::Stdout, Piece::Logo)
                    .push(Stream::Stdout, Piece::Usage { cmd: HelpCmd::Common, scope: SCOPE_GLOBAL }));
            }
            show_logo = true;
            show_help = true;
            i_cmd += 1;
            i += 1;
            continue;
        }
        let a = argv[i].as_str();
        if matches!(a, "-V" | "--version" | "-v" | "-version" | "-Version") {
            return Err(CliError::new(ExitCode::Success)
                .push(Stream::Stdout, Piece::Text(crate::error::version_line())));
        }
        if a == "--dump-build-type" {
            return Err(CliError::new(ExitCode::Success)
                .push(Stream::Stdout, Piece::Text(format!("{}\n", crate::error::BUILD_TYPE))));
        }
        if a == "--dumpopts" || a == "-dumpopts" {
            return Err(common.usage(ExitCode::Success));
        }
        if matches!(a, "--nologo" | "-q" | "-nologo") {
            show_logo = false;
            globals.nologo = true;
            i_cmd += 1;
        } else if a == "--detailed-progress" || a == "-d" {
            globals.detailed_progress = true;
            i_cmd += 1;
        } else if a == "--settingspw" {
            if i + 1 >= argc {
                return Err(failure("Password expected"));
            }
            globals.settings_pw = Some(argv[i + 1].clone());
            i_cmd += 2;
        } else if a == "--settingspwfile" {
            if i + 1 >= argc {
                return Err(failure("No password file specified"));
            }
            globals.settings_pw_file = Some(argv[i + 1].clone());
            i_cmd += 2;
        } else if let Some(path) = a.strip_prefix('@') {
            if response_done {
                return Err(failure("Only one response file allowed"));
            }
            let path = path.to_string();
            let bytes = read_file(&path).map_err(|e| {
                failure(format!("Error reading response file '{path}': {}", io_status(&e)))
            })?;
            let text = String::from_utf8(bytes).map_err(|_| {
                failure(format!("Invalid response file ('{path}') encoding: VERR_INVALID_UTF8_ENCODING"))
            })?;
            let extra = split_bourne(text.trim_end_matches('\0'));
            let tail = argv.split_off(i + 1);
            argv.extend(extra);
            argv.extend(tail);
            globals.response_file = Some(path);
            response_done = true;
            i_cmd += 1;
        } else {
            break;
        }
        i += 1;
    }

    let i_cmd_arg = i_cmd + 1;
    let argc = argv.len();
    let mut prefix: Vec<(Stream, Piece)> = Vec::new();
    if show_logo {
        prefix.push((Stream::Stdout, Piece::Logo));
    }
    let with_prefix = |mut e: CliError| {
        let mut p = prefix.clone();
        p.append(&mut e.pieces);
        e.pieces = p;
        e
    };

    let name = argv[i_cmd].clone();
    let Some(def) = lookup(&name) else {
        if name == "commands" {
            return Err(with_prefix(
                CliError::new(ExitCode::Success).push(Stream::Stdout, Piece::Text(commands_text())),
            ));
        }
        return Err(with_prefix(common.syntax(format!("Invalid command '{name}'"))));
    };

    if show_help || argc == i_cmd_arg {
        let e = match def.help {
            None => CliError::new(ExitCode::Failure)
                .push(Stream::Stdout, Piece::Text(appliance::internal_commands_usage())),
            Some(h) => {
                let ctx = Ctx::new(h);
                if show_help {
                    CliError::new(ExitCode::Failure).push(Stream::Stdout, Piece::Help { cmd: h, scope: ctx.scope })
                } else {
                    ctx.usage(ExitCode::Failure)
                }
            }
        };
        return Err(with_prefix(e));
    }

    let rest = &argv[i_cmd_arg..];
    let command = (def.parse)(&name, rest).map_err(with_prefix)?;
    Ok(Invocation { globals, command_name: name, command })
}

/// [`parse_with`] reading response files from the file system.
pub fn parse(args: &[String]) -> Result<Invocation, CliError> {
    parse_with(args, &mut |p: &str| std::fs::read(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bourne_split() {
        assert_eq!(split_bourne("a 'b c' \"d\\\"e\" f\\ g"), vec!["a", "b c", "d\"e", "f g"]);
        assert_eq!(split_bourne("  \n x\t\ty  "), vec!["x", "y"]);
        assert_eq!(split_bourne("\"a\\nb\""), vec!["a\"nb"]);
    }

    #[test]
    fn commands_listing_skips_aliases() {
        let t = commands_text();
        assert!(t.contains("    createmedium\n"));
        assert!(!t.contains("createhd"));
        assert!(!t.contains("convertdd"));
        assert!(t.starts_with("commands:\n    internalcommands\n    list\n"));
    }
}
