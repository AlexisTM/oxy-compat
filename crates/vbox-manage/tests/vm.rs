// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::vm::*;
use vbox_manage::error::{format_error, logo_text};
use vbox_manage::help::{self, HelpCmd, SCOPE_GLOBAL};
use vbox_manage::output::extradata::{self, ExtraDataItem};
use vbox_manage::values::Uuid;
use vbox_manage::{CliError, Command, RenderCtx, parse};

const UUID: &str = "0f6e7a2c-3b1d-4e8f-9a6b-1c2d3e4f5a6b";

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn ok(a: &[&str]) -> Command {
    match parse(&argv(a)) {
        Ok(i) => i.command,
        Err(e) => panic!("{a:?} failed:\n{}", e.render_plain()),
    }
}

fn err(a: &[&str]) -> (i32, String, String) {
    let e: CliError = match parse(&argv(a)) {
        Ok(i) => panic!("{a:?} parsed: {:?}", i.command),
        Err(e) => e,
    };
    let r = e.render(&mut RenderCtx::default());
    (e.code.code(), r.stdout, r.stderr)
}

fn repeat(msg: &str, lines: u32) -> String {
    if lines >= 16 { format!("\n{}", format_error(msg)) } else { String::new() }
}

/// errorSyntax output.
fn syntax(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, n) = help::usage(cmd, scope, 80);
    format!("{}{}\n{u}{}", logo_text(), format_error(msg), repeat(msg, n))
}

/// errorGetOpt failure output.
fn getopt(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, n) = help::usage(cmd, scope, 80);
    format!("{}{}{u}{}", logo_text(), format_error(msg), repeat(msg, n))
}

fn assert_syntax(a: &[&str], cmd: HelpCmd, scope: u64, msg: &str) {
    let (code, out, e) = err(a);
    assert_eq!(code, 2, "{a:?}");
    assert_eq!(out, "", "{a:?}");
    assert_eq!(e, syntax(cmd, scope, msg), "{a:?}");
}

fn assert_getopt(a: &[&str], cmd: HelpCmd, scope: u64, msg: &str) {
    let (code, out, e) = err(a);
    assert_eq!(code, 2, "{a:?}");
    assert_eq!(out, "", "{a:?}");
    assert_eq!(e, getopt(cmd, scope, msg), "{a:?}");
}

fn assert_argument(a: &[&str], msg: &str) {
    assert_eq!(err(a), (2, String::new(), format_error(msg)), "{a:?}");
}

fn assert_help(a: &[&str], cmd: HelpCmd, scope: u64) {
    let (code, out, e) = err(a);
    assert_eq!(code, 0, "{a:?}");
    assert_eq!(e, "", "{a:?}");
    assert_eq!(out, help::full_help(cmd, scope, 80), "{a:?}");
    assert!(!out.is_empty());
}

fn uuid() -> Uuid {
    Uuid::parse(UUID).unwrap()
}

// ---------------------------------------------------------------- registervm

#[test]
fn registervm() {
    assert_eq!(
        ok(&["registervm", "/path/vm.vbox"]),
        Command::RegisterVm(RegisterVm { file: Some("/path/vm.vbox".into()), password: None })
    );
    assert_eq!(
        ok(&["registervm", "vm.vbox", "--password", "-"]),
        Command::RegisterVm(RegisterVm { file: Some("vm.vbox".into()), password: Some(PasswordSource::Console) })
    );
    assert_eq!(
        ok(&["registervm", "-p", "pw.txt", "vm.vbox"]),
        Command::RegisterVm(RegisterVm {
            file: Some("vm.vbox".into()),
            password: Some(PasswordSource::File("pw.txt".into()))
        })
    );
    assert_syntax(&["registervm", "a", "b"], HelpCmd::Registervm, SCOPE_GLOBAL, "Invalid parameter 'b'");
    assert_syntax(&["registervm", "a", "--bogus"], HelpCmd::Registervm, SCOPE_GLOBAL, "unknown option: --bogus");
    assert_syntax(&["registervm", "--help"], HelpCmd::Registervm, SCOPE_GLOBAL, "unknown option: --help");
    assert_syntax(
        &["registervm", "a", "--password"],
        HelpCmd::Registervm,
        SCOPE_GLOBAL,
        "--password: RTGetOpt: Command line option needs argument.",
    );
}

// -------------------------------------------------------------- unregistervm

#[test]
fn unregistervm() {
    assert_eq!(
        ok(&["unregistervm", UUID, "--delete"]),
        Command::UnregisterVm(UnregisterVm { vm: UUID.into(), delete: true, delete_all: false })
    );
    assert_eq!(
        ok(&["unregistervm", "vm", "--delete-all"]),
        Command::UnregisterVm(UnregisterVm { vm: "vm".into(), delete: false, delete_all: true })
    );
    assert_eq!(
        ok(&["unregistervm", "-delete", "vm"]),
        Command::UnregisterVm(UnregisterVm { vm: "vm".into(), delete: true, delete_all: false })
    );
    assert_eq!(
        ok(&["unregistervm", "vm"]),
        Command::UnregisterVm(UnregisterVm { vm: "vm".into(), delete: false, delete_all: false })
    );
    assert_syntax(&["unregistervm", "--delete"], HelpCmd::Unregistervm, SCOPE_GLOBAL, "VM name required");
    assert_syntax(&["unregistervm", "a", "b"], HelpCmd::Unregistervm, SCOPE_GLOBAL, "Invalid parameter 'b'");
}

// ------------------------------------------------------------------ createvm

fn base_create(name: &str) -> CreateVm {
    CreateVm {
        name: name.into(),
        groups: vec![],
        basefolder: None,
        ostype: None,
        uuid: None,
        register: false,
        default: false,
        cipher: None,
        password_id: None,
        password: None,
        platform_arch: None,
    }
}

#[test]
fn createvm() {
    assert_eq!(
        ok(&["createvm", "--name", "packer-vm", "--ostype", "Ubuntu_64", "--register", "--basefolder", "/tmp/x"]),
        Command::CreateVm(CreateVm {
            ostype: Some("Ubuntu_64".into()),
            register: true,
            basefolder: Some("/tmp/x".into()),
            ..base_create("packer-vm")
        })
    );
    assert_eq!(
        ok(&["createvm", "--name", "n", "--register", "--default", "--platform-architecture", "x86"]),
        Command::CreateVm(CreateVm {
            register: true,
            default: true,
            platform_arch: Some(PlatformArch::X86),
            ..base_create("n")
        })
    );
    assert_eq!(
        ok(&[
            "createvm", "-name", "n", "--platform-arch=ARM", "--groups", "/a,/b", "--groups", "/c", "--uuid", UUID,
            "--cipher", "AES-256", "--password-id", "id1", "--password", "-",
        ]),
        Command::CreateVm(CreateVm {
            platform_arch: Some(PlatformArch::Arm),
            groups: vec!["/a".into(), "/b".into(), "/c".into()],
            uuid: Some(uuid()),
            cipher: Some("AES-256".into()),
            password_id: Some("id1".into()),
            password: Some(PasswordSource::Console),
            ..base_create("n")
        })
    );
    assert_syntax(&["createvm", "--register"], HelpCmd::Createvm, SCOPE_GLOBAL, "Parameter --name is required");
    assert_syntax(&["createvm", "--name", ""], HelpCmd::Createvm, SCOPE_GLOBAL, "Parameter --name is required");
    assert_argument(
        &["createvm", "--name", "n", "--platform-architecture", "ppc"],
        "Invalid --platform-architecture argument 'ppc'",
    );
    assert_getopt(&["createvm", "--name", "n", "stray"], HelpCmd::Createvm, SCOPE_GLOBAL, "Invalid parameter 'stray'");
    assert_getopt(&["createvm", "--help"], HelpCmd::Createvm, SCOPE_GLOBAL, "Unknown option: --help");
    assert_getopt(
        &["createvm", "--name"],
        HelpCmd::Createvm,
        SCOPE_GLOBAL,
        "--name: RTGetOpt: Command line option needs argument.",
    );
    assert_getopt(
        &["createvm", "--name", "n", "--uuid", "nope"],
        HelpCmd::Createvm,
        SCOPE_GLOBAL,
        "Invalid argument format: nope",
    );
}

// -------------------------------------------------------------------- movevm

#[test]
fn movevm() {
    assert_eq!(
        ok(&["movevm", "vm", "--type", "basic", "--folder", "/x"]),
        Command::MoveVm(MoveVm { vm: "vm".into(), move_type: "basic".into(), folder: Some("/x".into()) })
    );
    assert_eq!(ok(&["movevm", "vm"]), Command::MoveVm(MoveVm { vm: "vm".into(), move_type: "basic".into(), folder: None }));
    assert_syntax(&["movevm", "--folder", "/x"], HelpCmd::Movevm, SCOPE_GLOBAL, "VM name required");
    assert_syntax(&["movevm", "a", "b"], HelpCmd::Movevm, SCOPE_GLOBAL, "Invalid parameter 'b'");
    assert_getopt(&["movevm", "a", "--mode", "x"], HelpCmd::Movevm, SCOPE_GLOBAL, "Unknown option: --mode");
}

// ------------------------------------------------------------------- clonevm

fn base_clone(vm: &str) -> CloneVm {
    CloneVm {
        vm: vm.into(),
        snapshot: None,
        name: None,
        groups: vec![],
        mode: CloneMode::MachineState,
        options: vec![],
        basefolder: None,
        uuid: None,
        register: false,
    }
}

#[test]
fn clonevm() {
    assert_eq!(
        ok(&["clonevm", UUID, "--snapshot", "base", "--options", "link", "--register", "--name", "clone1"]),
        Command::CloneVm(CloneVm {
            snapshot: Some("base".into()),
            options: vec![CloneOption::Link],
            register: true,
            name: Some("clone1".into()),
            ..base_clone(UUID)
        })
    );
    assert_eq!(
        ok(&["clonevm", "vm", "--mode", "all", "--basefolder", "/x"]),
        Command::CloneVm(CloneVm { mode: CloneMode::AllStates, basefolder: Some("/x".into()), ..base_clone("vm") })
    );
    assert_eq!(
        ok(&[
            "clonevm", "vm", "--mode", "MachineAndChildren", "--options", "keepallmacs,,KeepNATMACs,Linked",
            "--options", "keepdisk,KeepHwUUID", "--groups", "/g", "--uuid", UUID,
        ]),
        Command::CloneVm(CloneVm {
            mode: CloneMode::MachineAndChildStates,
            options: vec![
                CloneOption::KeepAllMacs,
                CloneOption::KeepNatMacs,
                CloneOption::Link,
                CloneOption::KeepDiskNames,
                CloneOption::KeepHwUuids,
            ],
            groups: vec!["/g".into()],
            uuid: Some(uuid()),
            ..base_clone("vm")
        })
    );
    assert_argument(&["clonevm", "vm", "--mode", "some"], "Invalid clone mode 'some'");
    assert_argument(&["clonevm", "vm", "--options", "link,bogus"], "Invalid clone options 'link,bogus'");
    assert_syntax(&["clonevm", "--register"], HelpCmd::Clonevm, SCOPE_GLOBAL, "VM name required");
    assert_getopt(&["clonevm", "vm", "-h"], HelpCmd::Clonevm, SCOPE_GLOBAL, "Unknown option: -h");
}

// ------------------------------------------------------------------- startvm

fn start(vms: &[&str], t: Option<SessionType>) -> Command {
    Command::StartVm(StartVm {
        vms: vms.iter().map(|s| s.to_string()).collect(),
        session_type: t,
        env: vec![],
        password: None,
        password_id: None,
    })
}

#[test]
fn startvm() {
    assert_eq!(ok(&["startvm", UUID, "--type", "headless"]), start(&[UUID], Some(SessionType::Headless)));
    assert_eq!(ok(&["startvm", "vm", "--type", "gui"]), start(&["vm"], Some(SessionType::Gui)));
    assert_eq!(
        ok(&["startvm", "vm", "--type=separate"]),
        start(&["vm"], Some(SessionType::Other("separate".into())))
    );
    assert_eq!(ok(&["startvm", "-type", "HeadLess", "a", "b"]), start(&["a", "b"], Some(SessionType::Headless)));
    assert_eq!(ok(&["startvm", "vm", "--type", "SDL"]), start(&["vm"], Some(SessionType::Other("SDL".into()))));
    assert_eq!(SessionType::Capture.as_str(), "capture");
    assert_eq!(ok(&["startvm", "vm"]), start(&["vm"], None));
    assert_eq!(
        ok(&["startvm", "vm", "--putenv", "A=1", "--putenv", "B=2", "--password", "pw", "--password-id", "id"]),
        Command::StartVm(StartVm {
            vms: vec!["vm".into()],
            session_type: None,
            env: vec!["A=1".into(), "B=2".into()],
            password: Some(PasswordSource::File("pw".into())),
            password_id: Some("id".into()),
        })
    );
    assert_syntax(
        &["startvm", "--type", "gui"],
        HelpCmd::Startvm,
        SCOPE_GLOBAL,
        "at least one VM name or uuid required",
    );
    assert_syntax(
        &["startvm", "vm", "--putenv", "A=1\nB"],
        HelpCmd::Startvm,
        SCOPE_GLOBAL,
        "Parameter to option --putenv must not contain any newline character",
    );
    assert_syntax(&["startvm", "vm", "--bogus"], HelpCmd::Startvm, SCOPE_GLOBAL, "unknown option: --bogus");
    assert_syntax(
        &["startvm", "vm", "--type"],
        HelpCmd::Startvm,
        SCOPE_GLOBAL,
        "--type: RTGetOpt: Command line option needs argument.",
    );
}

#[test]
fn startvm_unknown_option_exact_text() {
    let (code, out, e) = err(&["startvm", "vm", "--bogus"]);
    assert_eq!(code, 2);
    assert_eq!(out, "");
    assert_eq!(
        e,
        "Oracle VirtualBox Command Line Management Interface Version 7.2.97\n\
         Copyright (C) 2005-2026 Oracle and/or its affiliates\n\n\
         VBoxManage: error: unknown option: --bogus\n\n\
         Usage - Start a virtual machine:\n\n  VBoxManage startvm [--putenv=name[=value]]\n      \
         [--type=<gui|headless|sdl|separate>] [--password=file]\n      \
         [--password-id=password-identifier] <uuid | vmname...>\n"
    );
}

// ----------------------------------------------------------------- encryptvm

#[test]
fn encryptvm() {
    assert_eq!(
        ok(&[
            "encryptvm", "vm", "setencryption", "--new-password", "new.txt", "--new-password-id", "id",
            "--cipher", "AES-256", "--old-password", "-", "--force",
        ]),
        Command::EncryptVm(EncryptVm {
            vm: "vm".into(),
            action: EncryptVmAction::SetEncryption {
                new_password: Some(PasswordSource::File("new.txt".into())),
                old_password: Some(PasswordSource::Console),
                cipher: Some("AES-256".into()),
                new_password_id: Some("id".into()),
                force: true,
            }
        })
    );
    assert_eq!(
        ok(&["encryptvm", "vm", "checkpassword", "-"]),
        Command::EncryptVm(EncryptVm {
            vm: "vm".into(),
            action: EncryptVmAction::CheckPassword { password: PasswordSource::Console }
        })
    );
    assert_eq!(
        ok(&["encryptvm", "vm", "addpassword", "--password", "f", "--password-id", "i"]),
        Command::EncryptVm(EncryptVm {
            vm: "vm".into(),
            action: EncryptVmAction::AddPassword { password: PasswordSource::File("f".into()), password_id: "i".into() }
        })
    );
    assert_eq!(
        ok(&["encryptvm", "vm", "removepassword", "i"]),
        Command::EncryptVm(EncryptVm {
            vm: "vm".into(),
            action: EncryptVmAction::RemovePassword { password_id: "i".into() }
        })
    );
    let e = HelpCmd::Encryptvm;
    assert_syntax(&["encryptvm", "vm"], e, SCOPE_GLOBAL, "subcommand required");
    assert_syntax(&["encryptvm", "vm", "bogus"], e, SCOPE_GLOBAL, "unknown subcommand");
    assert_syntax(&["encryptvm", "vm", "setencryption"], e, SCOPE_GLOBAL, "No password specified");
    assert_syntax(
        &["encryptvm", "vm", "setencryption", "--new-password", "x"],
        e,
        SCOPE_GLOBAL,
        "A new password must always have a valid identifier set at the same time",
    );
    assert_syntax(
        &["encryptvm", "vm", "setencryption", "--old-password", "x", "stray"],
        e,
        SCOPE_GLOBAL,
        "Invalid option case 828",
    );
    assert_syntax(&["encryptvm", "vm", "checkpassword"], e, SCOPE_GLOBAL, "Invalid number of arguments: 0");
    assert_syntax(&["encryptvm", "vm", "removepassword", "a", "b"], e, SCOPE_GLOBAL, "Invalid number of arguments: 2");
    assert_syntax(&["encryptvm", "vm", "addpassword", "--password-id", "i"], e, SCOPE_GLOBAL, "No password specified");
    assert_syntax(
        &["encryptvm", "vm", "addpassword", "--password", "p"],
        e,
        SCOPE_GLOBAL,
        "No password identifier specified",
    );
}

// ------------------------------------------------------ discardstate, adoptstate

#[test]
fn discard_and_adopt_state() {
    assert_eq!(ok(&["discardstate", UUID]), Command::DiscardState(DiscardState { vm: UUID.into() }));
    assert_syntax(&["discardstate", "a", "b"], HelpCmd::Discardstate, SCOPE_GLOBAL, "Incorrect number of parameters");
    assert_eq!(
        ok(&["adoptstate", "vm", "s.sav"]),
        Command::AdoptState(AdoptState { vm: "vm".into(), state_file: "s.sav".into() })
    );
    assert_syntax(&["adoptstate", "vm"], HelpCmd::Adoptstate, SCOPE_GLOBAL, "Incorrect number of parameters");
    assert_eq!(
        err(&["adoptstate", "vm", ""]),
        (
            1,
            String::new(),
            "VBoxManage: error: Cannot convert filename \"vm\" to absolute path: VERR_PATH_ZERO_LENGTH\n".into()
        )
    );
}

// ------------------------------------------------------ getextradata, setextradata

#[test]
fn extradata() {
    assert_eq!(
        ok(&["setextradata", UUID, "VBoxInternal2/SharedFoldersEnableSymlinksCreate/vagrant", "1"]),
        Command::SetExtraData(SetExtraData {
            target: Target::Vm(UUID.into()),
            key: "VBoxInternal2/SharedFoldersEnableSymlinksCreate/vagrant".into(),
            value: Some("1".into()),
        })
    );
    assert_eq!(
        ok(&["setextradata", "global", "GUI/SuppressMessages", "all"]),
        Command::SetExtraData(SetExtraData {
            target: Target::Global,
            key: "GUI/SuppressMessages".into(),
            value: Some("all".into()),
        })
    );
    assert_eq!(
        ok(&["setextradata", "vm", "k"]),
        Command::SetExtraData(SetExtraData { target: Target::Vm("vm".into()), key: "k".into(), value: None })
    );
    assert_syntax(&["setextradata", "vm"], HelpCmd::Setextradata, SCOPE_GLOBAL, "Not enough parameters");
    assert_syntax(&["setextradata", "vm", "k", "v", "x"], HelpCmd::Setextradata, SCOPE_GLOBAL, "Too many parameters");

    assert_eq!(
        ok(&["getextradata", "vm", "enumerate"]),
        Command::GetExtraData(GetExtraData { target: Target::Vm("vm".into()), query: ExtraDataQuery::Enumerate })
    );
    assert_eq!(
        ok(&["getextradata", "global"]),
        Command::GetExtraData(GetExtraData { target: Target::Global, query: ExtraDataQuery::Enumerate })
    );
    assert_eq!(
        ok(&["getextradata", "global", "GUI/Key"]),
        Command::GetExtraData(GetExtraData { target: Target::Global, query: ExtraDataQuery::Key("GUI/Key".into()) })
    );
    assert_syntax(&["getextradata", "a", "b", "c"], HelpCmd::Getextradata, SCOPE_GLOBAL, "Incorrect number of parameters");
}

#[test]
fn extradata_output() {
    assert_eq!(extradata::value(Some("1")), "Value: 1\n");
    assert_eq!(extradata::value(Some("")), "No value set!\n");
    assert_eq!(extradata::value(None), "No value set!\n");
    let items = vec![
        ExtraDataItem { key: "GUI/LastCloseAction".into(), value: "PowerOff".into() },
        ExtraDataItem { key: "VBoxInternal2/SharedFoldersEnableSymlinksCreate/vagrant".into(), value: "1".into() },
    ];
    assert_eq!(
        extradata::enumerate(&items),
        "Key: GUI/LastCloseAction, Value: PowerOff\n\
         Key: VBoxInternal2/SharedFoldersEnableSymlinksCreate/vagrant, Value: 1\n"
    );
    assert_eq!(extradata::enumerate(&[]), "");
}

// --------------------------------------------------------------- setproperty

#[test]
fn setproperty() {
    let sp = |a: &[&str]| match ok(a) {
        Command::SetProperty(p) => p,
        other => panic!("{other:?}"),
    };
    assert_eq!(sp(&["setproperty", "machinefolder", "/x"]), SetProperty::MachineFolder(Some("/x".into())));
    assert_eq!(sp(&["setproperty", "machinefolder", "default"]), SetProperty::MachineFolder(None));
    assert_eq!(sp(&["setproperty", "hwvirtexclusive", "on"]), SetProperty::HwVirtExclusive(true));
    assert_eq!(sp(&["setproperty", "hwvirtexclusive", "off"]), SetProperty::HwVirtExclusive(false));
    let v = sp(&["setproperty", "vrdpauthlibrary", "default"]);
    assert_eq!(v, SetProperty::VrdeAuthLibrary { value: None, legacy_name: true });
    assert_eq!(v.warning(), Some("Warning: 'vrdpauthlibrary' is deprecated. Use 'vrdeauthlibrary'.\n"));
    let v = sp(&["setproperty", "vrdeauthlibrary", "VBoxAuth"]);
    assert_eq!(v, SetProperty::VrdeAuthLibrary { value: Some("VBoxAuth".into()), legacy_name: false });
    assert_eq!(v.warning(), None);
    assert_eq!(sp(&["setproperty", "websrvauthlibrary", "default"]), SetProperty::WebSrvAuthLibrary(None));
    assert_eq!(sp(&["setproperty", "vrdeextpack", "null"]), SetProperty::VrdeExtPack(None));
    assert_eq!(sp(&["setproperty", "vrdeextpack", "Oracle"]), SetProperty::VrdeExtPack(Some("Oracle".into())));
    assert_eq!(sp(&["setproperty", "loghistorycount", "0x10"]), SetProperty::LogHistoryCount(16));
    assert_eq!(sp(&["setproperty", "autostartdbpath", "null"]), SetProperty::AutostartDbPath(None));
    assert_eq!(sp(&["setproperty", "defaultfrontend", "default"]), SetProperty::DefaultFrontend(None));
    assert_eq!(sp(&["setproperty", "logginglevel", "all"]), SetProperty::LoggingLevel(Some("all".into())));
    assert_eq!(sp(&["setproperty", "proxymode", "NoProxy"]), SetProperty::ProxyMode(ProxyMode::NoProxy));
    assert_eq!(sp(&["setproperty", "proxymode", "system"]), SetProperty::ProxyMode(ProxyMode::System));
    assert_eq!(sp(&["setproperty", "proxymode", "MANUAL"]), SetProperty::ProxyMode(ProxyMode::Manual));
    assert_eq!(sp(&["setproperty", "proxyurl", "http://p:3128"]), SetProperty::ProxyUrl("http://p:3128".into()));
    assert_eq!(sp(&["setproperty", "language", "de_DE"]), SetProperty::Language("de_DE".into()));

    assert_argument(&["setproperty", "hwvirtexclusive", "On"], "Invalid hwvirtexclusive argument 'On'");
    assert_argument(&["setproperty", "loghistorycount", "12x"], "Error parsing Log history count '12x'");
    assert_argument(&["setproperty", "proxymode", "auto"], "Unknown proxy mode: 'auto'");
    assert_syntax(&["setproperty", "bogus", "1"], HelpCmd::Setproperty, SCOPE_GLOBAL, "Invalid parameter 'bogus'");
    assert_syntax(&["setproperty", "machinefolder"], HelpCmd::Setproperty, SCOPE_GLOBAL, "Incorrect number of parameters");
}

// -------------------------------------------------------------- sharedfolder

#[test]
fn sharedfolder() {
    assert_eq!(
        ok(&["sharedfolder", "add", UUID, "--name", "vagrant", "--hostpath", "/home/u/proj", "--automount"]),
        Command::SharedFolder(SharedFolder::Add {
            target: Target::Vm(UUID.into()),
            name: "vagrant".into(),
            host_path: "/home/u/proj".into(),
            readonly: false,
            transient: false,
            automount: true,
            auto_mount_point: String::new(),
        })
    );
    assert_eq!(
        ok(&[
            "sharedfolder", "add", "vm", "--name", "v", "--hostpath", "/p", "--transient", "--readonly",
            "--auto-mount-point", "/mnt/v",
        ]),
        Command::SharedFolder(SharedFolder::Add {
            target: Target::Vm("vm".into()),
            name: "v".into(),
            host_path: "/p".into(),
            readonly: true,
            transient: true,
            automount: false,
            auto_mount_point: "/mnt/v".into(),
        })
    );
    assert_eq!(
        ok(&["sharedfolder", "add", "global", "-name", "g", "-hostpath", "/g", "-readonly", "-automount"]),
        Command::SharedFolder(SharedFolder::Add {
            target: Target::Global,
            name: "g".into(),
            host_path: "/g".into(),
            readonly: true,
            transient: false,
            automount: true,
            auto_mount_point: String::new(),
        })
    );
    assert_eq!(
        ok(&["sharedfolder", "remove", UUID, "--name", "vagrant", "--transient"]),
        Command::SharedFolder(SharedFolder::Remove { target: Target::Vm(UUID.into()), name: "vagrant".into(), transient: true })
    );
    assert_eq!(
        ok(&[
            "sharedfolder", "modify", "vm", "--name", "s", "--readonly", "off", "--automount=yes",
            "--symlink-policy", "Subtree", "--auto-mount-point", "/m",
        ]),
        Command::SharedFolder(SharedFolder::Modify {
            vm: "vm".into(),
            name: "s".into(),
            readonly: Some(false),
            automount: Some(true),
            auto_mount_point: Some("/m".into()),
            symlink_policy: Some(SymlinkPolicy::AllowedInShareSubtree),
        })
    );

    let (add, rm, md) = (
        help::HELP_SCOPE_SHAREDFOLDER_ADD,
        help::HELP_SCOPE_SHAREDFOLDER_REMOVE,
        help::HELP_SCOPE_SHAREDFOLDER_MODIFY,
    );
    let c = HelpCmd::Sharedfolder;
    assert_syntax(&["sharedfolder", "add", "--name", "n"], c, add, "No machine was specified");
    assert_syntax(&["sharedfolder", "add", "vm", "--hostpath", "/p"], c, add, "No shared folder name (--name) was given");
    assert_syntax(&["sharedfolder", "add", "vm", "--name", "a b"], c, add, "Invalid shared folder name 'a b': contains space");
    assert_syntax(&["sharedfolder", "add", "vm", "--name", "a\tb"], c, add, "Invalid shared folder name 'a\tb': contains tabs");
    assert_syntax(&["sharedfolder", "add", "vm", "--name", "n"], c, add, "No host path (--hostpath) was given");
    assert_syntax(
        &["sharedfolder", "add", "global", "--name", "n", "--hostpath", "/p", "--transient"],
        c,
        add,
        "Invalid option: global and transient both specified",
    );
    assert_eq!(
        err(&["sharedfolder", "add", "vm", "--name", "n", "--hostpath", ""]),
        (1, String::new(), "VBoxManage: error: RTAbsPath failed on '': VERR_PATH_ZERO_LENGTH\n".into())
    );
    assert_argument(
        &["sharedfolder", "add", "a", "b", "--name", "n"],
        "Machine name given more than once: first 'a', then 'b'",
    );
    assert_getopt(&["sharedfolder", "add", "vm", "--bogus"], c, add, "Unknown option: --bogus");
    assert_syntax(&["sharedfolder", "remove", "vm"], c, rm, "No shared folder name (--name) was given");
    assert_syntax(&["sharedfolder", "remove", "--name", "x"], c, rm, "No machine was specified");
    assert_syntax(&["sharedfolder", "modify", "vm"], c, md, "No shared folder name (--name) was supplied.");
    assert_syntax(&["sharedfolder", "modify", "vm", "--name", "s"], c, md, "No shared folder attributes specified.");
    assert_argument(
        &["sharedfolder", "modify", "vm", "--name", "s", "--symlink-policy", "none"],
        "Invalid --symlink-policy argument 'none'",
    );
    assert_syntax(&["sharedfolder", "bogus"], c, SCOPE_GLOBAL, "Unknown subcommand: bogus");
    assert_help(&["sharedfolder", "--help"], c, SCOPE_GLOBAL);
    assert_help(&["sharedfolder", "add", "--help"], c, add);
    assert_help(&["sharedfolder", "remove", "vm", "-h"], c, rm);
}

// -------------------------------------------------------------------- extpack

#[test]
fn extpack() {
    assert_eq!(
        ok(&["extpack", "install", "--replace", "file.vbox-extpack", "--accept-license=SHA256abc"]),
        Command::ExtPack(ExtPack::Install {
            tarball: "file.vbox-extpack".into(),
            replace: true,
            accept_license: vec!["sha256abc".into()],
        })
    );
    assert_eq!(
        ok(&["extpack", "uninstall", "--force", "Oracle VM VirtualBox Extension Pack"]),
        Command::ExtPack(ExtPack::Uninstall { name: "Oracle VM VirtualBox Extension Pack".into(), force: true })
    );
    assert_eq!(ok(&["extpack", "cleanup"]), Command::ExtPack(ExtPack::Cleanup));

    let c = HelpCmd::Extpack;
    let (i, u, cl) =
        (help::HELP_SCOPE_EXTPACK_INSTALL, help::HELP_SCOPE_EXTPACK_UNINSTALL, help::HELP_SCOPE_EXTPACK_CLEANUP);
    assert_syntax(&["extpack", "install", "--replace"], c, i, "No extension pack name was given to \"extpack install\"");
    assert_syntax(&["extpack", "install", "a", "b"], c, i, "Too many extension pack names given to \"extpack uninstall\"");
    assert_syntax(&["extpack", "uninstall"], c, u, "No extension pack name was given to \"extpack uninstall\"");
    assert_syntax(&["extpack", "uninstall", "a", "b"], c, u, "Too many extension pack names given to \"extpack uninstall\"");
    assert_syntax(&["extpack", "cleanup", "x"], c, cl, "Too many parameters");
    assert_syntax(&["extpack", "frob"], c, SCOPE_GLOBAL, "Unknown subcommand: frob");
    assert_getopt(&["extpack", "install", "--accept-license"], c, i, "--accept-license: RTGetOpt: Command line option needs argument.");
    assert_eq!(
        err(&["extpack", "install", ""]),
        (1, String::new(), "VBoxManage: error: RTPathAbs(,,) failed with vrc=VERR_PATH_ZERO_LENGTH\n".into())
    );
    assert_help(&["extpack", "install", "--help"], c, i);
    assert_help(&["extpack", "cleanup", "--help"], c, cl);
    assert_help(&["extpack", "-h"], c, SCOPE_GLOBAL);
}

// ----------------------------------------------------------------- unattended

#[test]
fn unattended() {
    use UnattendedSetting as U;
    assert_eq!(
        ok(&[
            "unattended", "install", "vm", "--iso=x.iso", "--user=u", "--password=p", "--full-user-name=U",
            "--install-additions", "--time-zone=UTC",
        ]),
        Command::Unattended(Unattended::Install {
            vm: "vm".into(),
            settings: vec![
                U::IsoPath("x.iso".into()),
                U::User("u".into()),
                U::UserPassword("p".into()),
                U::FullUserName("U".into()),
                U::InstallGuestAdditions(true),
                U::TimeZone("UTC".into()),
            ],
            package_selection_adjustments: vec![],
            dry_run: false,
            session_type: "none".into(),
        })
    );
    assert_eq!(
        ok(&[
            "unattended", "install", "--user-password-file", "pw", "--admin-password", "a", "--admin-password-file",
            "af", "--password-file", "pf", "--user-password", "up", "--key", "K", "--no-install-additions",
            "--additions-iso", "ga.iso", "--install-txs", "--no-install-txs", "--validation-kit-iso", "vk.iso",
            "--locale", "en_US", "--country", "US", "--proxy", "http://p", "--hostname", "h.local",
            "--package-selection-adjustment", "minimal", "--package-selection-adjustment", "x", "--dry-run",
            "--auxiliary-base-path", "/aux/", "--image-index", "3", "--script-template", "s.cfg",
            "--post-install-template", "p.sh", "--post-install-command", "reboot",
            "--extra-install-kernel-parameters", "quiet", "--language", "en-US", "--start-vm", "headless", UUID,
        ]),
        Command::Unattended(Unattended::Install {
            vm: UUID.into(),
            settings: vec![
                U::UserPasswordFile("pw".into()),
                U::AdminPassword("a".into()),
                U::AdminPasswordFile("af".into()),
                U::UserPasswordFile("pf".into()),
                U::UserPassword("up".into()),
                U::ProductKey("K".into()),
                U::InstallGuestAdditions(false),
                U::AdditionsIsoPath("ga.iso".into()),
                U::InstallTestExecService(true),
                U::InstallTestExecService(false),
                U::ValidationKitIsoPath("vk.iso".into()),
                U::Locale("en_US".into()),
                U::Country("US".into()),
                U::Proxy("http://p".into()),
                U::Hostname("h.local".into()),
                U::AuxiliaryBasePath("/aux/".into()),
                U::ImageIndex(3),
                U::ScriptTemplatePath("s.cfg".into()),
                U::PostInstallScriptTemplatePath("p.sh".into()),
                U::PostInstallCommand("reboot".into()),
                U::ExtraInstallKernelParameters("quiet".into()),
                U::Language("en-US".into()),
            ],
            package_selection_adjustments: vec!["minimal".into(), "x".into()],
            dry_run: true,
            session_type: "headless".into(),
        })
    );
    assert_eq!(
        ok(&["unattended", "detect", "--iso", "a.iso", "--machine-readable"]),
        Command::Unattended(Unattended::Detect { iso: "a.iso".into(), machine_readable: true })
    );

    let c = HelpCmd::Unattended;
    let (d, i) = (help::HELP_SCOPE_UNATTENDED_DETECT, help::HELP_SCOPE_UNATTENDED_INSTALL);
    assert_syntax(&["unattended", "detect"], c, d, "No ISO specified");
    assert_syntax(&["unattended", "detect", "--iso", ""], c, d, "RTPathAbs failed on '': VERR_PATH_ZERO_LENGTH");
    assert_getopt(&["unattended", "detect", "--iso", "a", "extra"], c, d, "Invalid parameter 'extra'");
    assert_syntax(&["unattended", "install", "--iso", "a"], c, i, "Missing VM name/UUID");
    assert_syntax(&["unattended", "install", "a", "b"], c, i, "VM name/UUID given more than once!");
    assert_getopt(&["unattended", "install", "vm", "--bogus"], c, i, "Unknown option: --bogus");
    assert_getopt(
        &["unattended", "install", "vm", "--image-index", "x"],
        c,
        i,
        "Invalid argument format: x",
    );
    assert_syntax(&["unattended", "frob"], c, SCOPE_GLOBAL, "Unknown subcommand: frob");
    assert_help(&["unattended", "install", "--help"], c, i);
    assert_help(&["unattended", "detect", "-h"], c, d);
    let (code, out, _) = err(&["unattended", "install", "-V"]);
    assert_eq!((code, out.as_str()), (0, "7.2.97r112403\n"));
}
