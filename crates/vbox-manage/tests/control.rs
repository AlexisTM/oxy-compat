// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::Command;
use vbox_manage::cmd::control::*;
use vbox_manage::error::{RenderCtx, logo_text};
use vbox_manage::help::{self, HelpCmd, *};
use vbox_manage::values::Uuid;

const UUID: &str = "2b5e7a3c-1d4f-4e8a-9b6c-0123456789ab";

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn parse(a: &[&str]) -> Command {
    match vbox_manage::parse(&argv(a)) {
        Ok(inv) => inv.command,
        Err(e) => panic!("{a:?} failed:\n{}", e.render_plain()),
    }
}

/// (exit code, stdout, stderr)
fn fail(a: &[&str]) -> (i32, String, String) {
    match vbox_manage::parse(&argv(a)) {
        Ok(inv) => panic!("{a:?} parsed: {:?}", inv.command),
        Err(e) => {
            let r = e.render(&mut RenderCtx::default());
            (e.code.code(), r.stdout, r.stderr)
        }
    }
}

fn err_line(msg: &str) -> String {
    format!("VBoxManage: error: {msg}\n")
}

/// errorSyntax output for a command scope.
fn syntax_text(msg: &str, cmd: HelpCmd, scope: u64) -> String {
    let (usage, lines) = help::usage(cmd, scope, 80);
    let mut s = format!("{}{}\n{usage}", logo_text(), err_line(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&err_line(msg));
    }
    s
}

/// errorGetOpt output for a command scope.
fn getopt_text(msg: &str, cmd: HelpCmd, scope: u64) -> String {
    let (usage, lines) = help::usage(cmd, scope, 80);
    let mut s = format!("{}{}{usage}", logo_text(), err_line(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&err_line(msg));
    }
    s
}

fn cvm(a: &[&str]) -> ControlVm {
    let mut v = vec!["controlvm"];
    v.extend_from_slice(a);
    match parse(&v) {
        Command::ControlVm(c) => c,
        other => panic!("{other:?}"),
    }
}

fn act(a: &[&str]) -> ControlVmAction {
    cvm(a).action
}

#[test]
fn controlvm_vagrant_packer() {
    use ControlVmAction as A;
    let c = cvm(&[UUID, "poweroff"]);
    assert_eq!(c.vm, UUID);
    assert_eq!(c.action, A::PowerOff);
    assert_eq!(c.warning, None);
    let cases: Vec<(Vec<&str>, ControlVmAction)> = vec![
        (vec![UUID, "savestate"], A::SaveState),
        (vec![UUID, "acpipowerbutton"], A::AcpiPowerButton),
        (vec!["vm", "pause"], A::Pause),
        (vec!["vm", "resume"], A::Resume),
        (vec!["vm", "reset"], A::Reset),
        (vec!["vm", "acpisleepbutton"], A::AcpiSleepButton),
        (
            vec![UUID, "natpf1", "ssh,tcp,127.0.0.1,2222,,22"],
            A::NatPfAdd {
                nic: 1,
                rule: NatRule {
                    name: "ssh".into(),
                    proto: NatProtocol::Tcp,
                    host_ip: "127.0.0.1".into(),
                    host_port: 2222,
                    guest_ip: "".into(),
                    guest_port: 22,
                },
            },
        ),
        (vec![UUID, "natpf1", "delete", "ssh"], A::NatPfDelete { nic: 1, name: "ssh".into() }),
        (vec!["vm", "keyboardputscancode", "1c", "9c"], A::KeyboardPutScancode(vec![0x1c, 0x9c])),
        (vec!["vm", "keyboardputstring", "hello world"], A::KeyboardPutString(vec!["hello world".into()])),
        (vec!["vm", "setlinkstate1", "on"], A::SetLinkState { nic: 1, connected: true }),
        (vec!["vm", "nic2", "hostonly", "vboxnet0"], A::Nic { nic: 2, attachment: NicAttachment::HostOnly("vboxnet0".into()) }),
        (vec!["vm", "screenshotpng", "/tmp/s.png"], A::ScreenshotPng { file: "/tmp/s.png".into(), display: 0 }),
    ];
    for (a, want) in cases {
        assert_eq!(act(&a), want, "{a:?}");
    }
}

#[test]
fn controlvm_every_subcommand() {
    use ControlVmAction as A;
    let cases: Vec<(Vec<&str>, ControlVmAction)> = vec![
        (vec!["vm", "reboot"], A::Reboot { force: false }),
        (vec!["vm", "shutdown", "--force"], A::Shutdown { force: true }),
        (vec!["vm", "unplugcpu", "3"], A::UnplugCpu(3)),
        (vec!["vm", "plugcpu", "32"], A::PlugCpu(32)),
        (vec!["vm", "cpuexecutioncap", "50"], A::CpuExecutionCap(50)),
        (vec!["vm", "audioin", "on"], A::AudioIn(true)),
        (vec!["vm", "audioout", "Disabled"], A::AudioOut(false)),
        (vec!["vm", "clipboard", "mode", "bidirectional"], A::ClipboardMode(ClipboardMode::Bidirectional)),
        (vec!["vm", "clipboard", "filetransfers", "1"], A::ClipboardFileTransfers(true)),
        (vec!["vm", "draganddrop", "hosttoguest"], A::DragAndDrop(DndMode::HostToGuest)),
        (vec!["vm", "keyboardputfile", "/k.txt"], A::KeyboardPutFile("/k.txt".into())),
        (vec!["vm", "nictracefile1", "/t.pcap"], A::NicTraceFile { nic: 1, file: "/t.pcap".into() }),
        (vec!["vm", "nictrace2", "off"], A::NicTrace { nic: 2, enabled: false }),
        (vec!["vm", "nicproperty1", "a=b=c"], A::NicProperty { nic: 1, name: "a".into(), value: "b=c".into() }),
        (vec!["vm", "nicpromisc3", "allow-vms"], A::NicPromisc { nic: 3, policy: PromiscPolicy::AllowNetwork }),
        (vec!["vm", "nic1", "null"], A::Nic { nic: 1, attachment: NicAttachment::Null }),
        (vec!["vm", "nic1", "nat"], A::Nic { nic: 1, attachment: NicAttachment::Nat(None) }),
        (vec!["vm", "nic1", "hostif", "eth0"], A::Nic { nic: 1, attachment: NicAttachment::Bridged("eth0".into()) }),
        (vec!["vm", "nic1", "natnetwork", "n"], A::Nic { nic: 1, attachment: NicAttachment::NatNetwork("n".into()) }),
        (vec!["vm", "vrde", "yes"], A::Vrde(true)),
        (vec!["vm", "vrdeport", "default"], A::VrdePort("0".into())),
        (vec!["vm", "vrdevideochannelquality", "70"], A::VrdeVideoChannelQuality("70".into())),
        (vec!["vm", "vrdeproperty", "TCP/Ports=3389"], A::VrdeProperty { name: "TCP/Ports".into(), value: "3389".into() }),
        (vec!["vm", "usbattach", "1-2"], A::UsbAttach { device: UsbDevice::Address("1-2".into()), capture_file: None }),
        (
            vec!["vm", "usbdetach", UUID, "--capturefile", "/c"],
            A::UsbDetach { device: UsbDevice::Uuid(Uuid::parse(UUID).unwrap()), capture_file: Some("/c".into()) },
        ),
        (
            vec!["vm", "setvideomodehint", "1024", "768", "32", "1", "no", "-5", "10"],
            A::SetVideoModeHint { width: 1024, height: 768, bpp: 32, display: 1, enabled: false, origin: Some((-5, 10)) },
        ),
        (
            vec!["vm", "setscreenlayout", "0", "primary", "0", "0", "800", "600", "32", "1", "off"],
            A::SetScreenLayout(vec![
                ScreenLayout { display: 0, enabled: true, primary: true, geometry: Some((0, 0, 800, 600, 32)) },
                ScreenLayout { display: 1, enabled: false, primary: false, geometry: None },
            ]),
        ),
        (
            vec!["vm", "setcredentials", "u", "p", "d"],
            A::SetCredentials { username: "u".into(), password: PasswordSource::Literal("p".into()), domain: "d".into(), allow_local_logon: true },
        ),
        (
            vec!["vm", "setcredentials", "u", "--passwordfile", "/pw", "d", "--allowlocallogon", "no"],
            A::SetCredentials { username: "u".into(), password: PasswordSource::File("/pw".into()), domain: "d".into(), allow_local_logon: false },
        ),
        (vec!["vm", "guestmemoryballoon", "0x100"], A::GuestMemoryBalloon(256)),
        (
            vec!["vm", "teleport", "--host", "h", "--port", "6000", "--password", "x", "--timeout", "5", "--detailed-progress"],
            A::Teleport { host: "h".into(), port: 6000, max_downtime_ms: 250, password: Some(PasswordSource::Literal("x".into())), timeout_ms: 5, detailed_progress: true },
        ),
        (vec!["vm", "screenshotpng", "/s.png", "1"], A::ScreenshotPng { file: "/s.png".into(), display: 1 }),
        (vec!["vm", "recording", "on"], A::Recording(RecordingOp::Enable(true))),
        (vec!["vm", "recording", "start", "--wait"], A::Recording(RecordingOp::Start { wait: true })),
        (vec!["vm", "recording", "stop"], A::Recording(RecordingOp::Stop)),
        (vec!["vm", "recording", "attach"], A::Recording(RecordingOp::Attach)),
        (vec!["vm", "recording", "screens", "0 ,2"], A::Recording(RecordingOp::Screens(ScreenSelection::List(vec![0, 2])))),
        (vec!["vm", "recording", "screens", "ALL"], A::Recording(RecordingOp::Screens(ScreenSelection::All))),
        (vec!["vm", "recording", "filename", "/r.webm"], A::Recording(RecordingOp::Filename("/r.webm".into()))),
        (vec!["vm", "recording", "videores", "640", "480"], A::Recording(RecordingOp::VideoResolution { width: 640, height: 480 })),
        (vec!["vm", "recording", "videorate", "512"], A::Recording(RecordingOp::VideoRate(512))),
        (vec!["vm", "recording", "videofps", "25"], A::Recording(RecordingOp::VideoFps(25))),
        (vec!["vm", "recording", "maxtime", "60"], A::Recording(RecordingOp::MaxTime(60))),
        (vec!["vm", "recording", "maxfilesize", "10"], A::Recording(RecordingOp::MaxFileSize(10))),
        (vec!["vm", "recording", "opts", "ac_enabled=true"], A::Recording(RecordingOp::Options("ac_enabled=true".into()))),
        (vec!["vm", "recording", "bogus"], A::Recording(RecordingOp::Ignored("bogus".into()))),
        (vec!["vm", "webcam", "attach", "/dev/video0", "MaxFramerate=30"], A::WebcamAttach { path: "/dev/video0".into(), settings: "MaxFramerate=30".into() }),
        (vec!["vm", "webcam", "detach"], A::WebcamDetach { path: "".into() }),
        (vec!["vm", "webcam", "list"], A::WebcamList),
        (vec!["vm", "addencpassword", "id1", "-", "--removeonsuspend", "yes"], A::AddEncPassword { id: "id1".into(), password: PasswordSource::Console, remove_on_suspend: true }),
        (vec!["vm", "addencpassword", "id1", "/pw"], A::AddEncPassword { id: "id1".into(), password: PasswordSource::File("/pw".into()), remove_on_suspend: false }),
        (vec!["vm", "removeencpassword", "id1"], A::RemoveEncPassword("id1".into())),
        (vec!["vm", "removeallencpasswords"], A::RemoveAllEncPasswords),
        (vec!["vm", "changeuartmode1", "disconnected"], A::ChangeUartMode { uart: 1, mode: UartMode::Disconnected }),
        (vec!["vm", "changeuartmode2", "TCPServer", "2000"], A::ChangeUartMode { uart: 2, mode: UartMode::TcpServer("2000".into()) }),
        (vec!["vm", "changeuartmode4", "/dev/ttyS0"], A::ChangeUartMode { uart: 4, mode: UartMode::HostDevice("/dev/ttyS0".into()) }),
        (vec!["vm", "vm-process-priority", "HIGH"], A::VmProcessPriority(VmProcPriority::High)),
        (vec!["vm", "autostart-enabled", "on"], A::AutostartEnabled(true)),
        (vec!["vm", "autostart-delay", "30"], A::AutostartDelay(30)),
    ];
    for (a, want) in cases {
        assert_eq!(act(&a), want, "{a:?}");
    }
}

#[test]
fn controlvm_legacy_spellings_warn() {
    let c = cvm(&["vm", "vrdp", "off"]);
    assert_eq!(c.action, ControlVmAction::Vrde(false));
    assert_eq!(c.warning.as_deref(), Some("'vrdp' is deprecated. Use 'vrde'."));
    let c = cvm(&["vm", "vrdpport", "5000"]);
    assert_eq!(c.action, ControlVmAction::VrdePort("5000".into()));
    assert_eq!(c.warning.as_deref(), Some("'vrdpport' is deprecated. Use 'vrdeport'."));
    let c = cvm(&["vm", "videocap", "off"]);
    assert_eq!(c.action, ControlVmAction::Recording(RecordingOp::Enable(false)));
    assert!(c.warning.unwrap().starts_with("Sub command 'videocap' is deprecated"));
}

#[test]
fn natpf_rule_quirks() {
    let ControlVmAction::NatPfAdd { rule, .. } = act(&["vm", "natpf2", " web , UDP, ,8080,10.0.2.15, 80 "]) else {
        panic!()
    };
    assert_eq!(rule.name, "web ");
    assert_eq!(rule.proto, NatProtocol::Udp);
    assert_eq!(rule.host_ip, "");
    assert_eq!((rule.host_port, rule.guest_ip.as_str(), rule.guest_port), (8080, "10.0.2.15", 80));
}

#[test]
fn keyboard_scancodes() {
    assert_eq!(keyboard_string_scancodes(&["aB".into(), "!".into()]), vec![
        0x1e, 0x9e, 0x2a, 0x30, 0xb0, 0x39, 0xb9, 0x02, 0x82, 0xaa
    ]);
    assert_eq!(keyboard_file_scancodes(b"1\n"), vec![0x02, 0x82, 0x1c, 0x9c]);
}

#[test]
fn controlvm_errors() {
    let c = HelpCmd::Controlvm;
    assert_eq!(fail(&["controlvm", "vm"]), (2, String::new(), syntax_text("Not enough parameters.", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["controlvm", "vm", "frobnicate"]), (1, String::new(), syntax_text("Invalid parameter 'frobnicate'.", c, SCOPE_GLOBAL)));
    // VBoxManage has no help for controlvm subcommands; --help is just an unknown subcommand.
    assert_eq!(fail(&["controlvm", "vm", "--help"]), (1, String::new(), syntax_text("Invalid parameter '--help'.", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["controlvm", "vm", "natpf1", "ssh,tcp,,2222"]), (2, String::new(), syntax_text("Missing or invalid argument to 'natpf1'.", c, HELP_SCOPE_CONTROLVM_NATPF)));
    assert_eq!(
        fail(&["controlvm", "vm", "natpf1", "ssh,icmp,,1,,2"]),
        (2, String::new(), syntax_text("Wrong rule proto 'icmp' specified -- only 'udp' and 'tcp' are allowed.", c, HELP_SCOPE_CONTROLVM_NATPF))
    );
    assert_eq!(fail(&["controlvm", "vm", "setlinkstate0", "on"]), (1, String::new(), err_line("Invalid NIC number '0'.")));
    assert_eq!(fail(&["controlvm", "vm", "plugcpu", "33"]), (1, String::new(), err_line("Invalid CPU number '33'.")));
    assert_eq!(fail(&["controlvm", "vm", "setlinkstate1"]), (1, String::new(), syntax_text("Missing argument to 'setlinkstate1'.", c, HELP_SCOPE_CONTROLVM_SETLINKSTATE)));
    assert_eq!(fail(&["controlvm", "vm", "setlinkstate1", "maybe"]), (1, String::new(), syntax_text("Invalid link state 'maybe'.", c, HELP_SCOPE_CONTROLVM_SETLINKSTATE)));
    assert_eq!(fail(&["controlvm", "vm", "keyboardputscancode", "1c", "zz"]), (1, String::new(), err_line("'zz' is not a hex byte!")));
    assert_eq!(fail(&["controlvm", "vm", "nic1", "bogus"]), (1, String::new(), syntax_text("Invalid type 'bogus' specfied for NIC 1.", c, HELP_SCOPE_CONTROLVM_NIC)));
    assert_eq!(fail(&["controlvm", "vm", "nic1", "intnet"]), (1, String::new(), syntax_text("Missing argument to 'intnet'.", c, HELP_SCOPE_CONTROLVM_NIC)));
    assert_eq!(fail(&["controlvm", "vm", "audioin"]), (1, String::new(), syntax_text("Invalid value '<NULL>'.", c, HELP_SCOPE_CONTROLVM_AUDIOIN)));
    assert_eq!(fail(&["controlvm", "vm", "clipboard"]), (1, String::new(), err_line("Missing argument to 'clipboard'.")));
    assert_eq!(fail(&["controlvm", "vm", "clipboard", "mode", "x"]), (1, String::new(), syntax_text("Invalid 'clipboard mode' argument 'x'.", c, HELP_SCOPE_CONTROLVM_CLIPBOARD_MODE)));
    assert_eq!(fail(&["controlvm", "vm", "webcam", "zoom"]), (1, String::new(), err_line("Invalid argument to 'webcam'.")));
    assert_eq!(fail(&["controlvm", "vm", "usbattach", UUID, "--x", "y"]), (1, String::new(), syntax_text("Invalid parameter '--x'.", c, HELP_SCOPE_CONTROLVM_USBATTACH)));
    assert_eq!(
        fail(&["controlvm", "vm", "usbattach", "00000000-0000-0000-0000-000000000000"]),
        (1, String::new(), syntax_text("Zero UUID argument '00000000-0000-0000-0000-000000000000'.", c, HELP_SCOPE_CONTROLVM_USBATTACH))
    );
    assert_eq!(fail(&["controlvm", "vm", "screenshotpng"]), (1, String::new(), syntax_text("Incorrect number of parameters.", c, HELP_SCOPE_CONTROLVM_SCREENSHOTPNG)));
    assert_eq!(fail(&["controlvm", "vm", "recording", "videofps", "x"]), (1, String::new(), syntax_text("Error parsing video FPS 'x'.", c, HELP_SCOPE_CONTROLVM_RECORDING)));
    assert_eq!(fail(&["controlvm", "vm", "teleport", "--port", "x"]).0, 1);
    assert_eq!(
        fail(&["controlvm", "vm", "teleport", "--bogus"]),
        (1, String::new(), getopt_text("Unknown option: --bogus", c, HELP_SCOPE_CONTROLVM_TELEPORT))
    );
    assert_eq!(fail(&["controlvm", "vm", "changeuartmode5", "file", "/x"]), (1, String::new(), err_line("Invalid UART number '5'.")));
    assert_eq!(fail(&["controlvm", "vm", "changeuartmode1", "file"]), (1, String::new(), syntax_text("Incorrect arguments to 'changeuartmode1'.", c, HELP_SCOPE_CONTROLVM_CHANGEUARTMODE)));
    assert_eq!(fail(&["controlvm", "vm", "vm-process-priority", "max"]), (1, String::new(), syntax_text("Invalid vm-process-priority 'max'.", c, HELP_SCOPE_CONTROLVM_VM_PROCESS_PRIORITY)));
    assert_eq!(fail(&["controlvm", "vm", "autostart-delay", "1s"]), (1, String::new(), syntax_text("Invalid autostart delay number '1s'.", c, HELP_SCOPE_CONTROLVM_AUTOSTART_DELAY)));
    // VirtualBox prints these but keeps a success exit code.
    assert_eq!(fail(&["controlvm", "vm", "addencpassword", "id"]), (0, String::new(), syntax_text("Incorrect number of parameters.", c, HELP_SCOPE_CONTROLVM_ADDENCPASSWORD)));
    let (code, _, stderr) = fail(&["controlvm", "vm", "vrdp"]);
    assert_eq!(code, 1);
    assert!(stderr.starts_with("VBoxManage: warning: 'vrdp' is deprecated. Use 'vrde'.\n"));
}

fn snap(a: &[&str]) -> Snapshot {
    let mut v = vec!["snapshot"];
    v.extend_from_slice(a);
    match parse(&v) {
        Command::Snapshot(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn snapshot_commands() {
    use SnapshotAction as S;
    let s = snap(&[UUID, "take", "snap1", "--live"]);
    assert_eq!(s.vm, UUID);
    assert_eq!(s.action, S::Take { name: "snap1".into(), description: None, live: true, unique: UniqueNameFlags::default() });
    let cases: Vec<(Vec<&str>, SnapshotAction)> = vec![
        (vec![UUID, "take", "snap1", "--description", "d"], S::Take { name: "snap1".into(), description: Some("d".into()), live: false, unique: UniqueNameFlags::default() }),
        (
            vec!["vm", "take", "s", "-desc", "x", "--live", "--pause", "--uniquename", "Num,sp"],
            S::Take { name: "s".into(), description: Some("x".into()), live: false, unique: UniqueNameFlags { number: true, space: true, ..Default::default() } },
        ),
        (vec![UUID, "delete", "snap1"], S::Delete("snap1".into())),
        (vec![UUID, "restore", "snap1"], S::Restore("snap1".into())),
        (vec![UUID, "restorecurrent"], S::RestoreCurrent),
        (vec![UUID, "list", "--machinereadable"], S::List(SnapshotListDetails::MachineReadable)),
        (vec![UUID, "list", "--details"], S::List(SnapshotListDetails::Full)),
        (vec![UUID, "list"], S::List(SnapshotListDetails::Standard)),
        (vec!["vm", "edit", "snap1", "--name", "new"], S::Edit(vec![SnapshotEditOp::Select("snap1".into()), SnapshotEditOp::Rename("new".into())])),
        (
            vec!["vm", "edit", "--current", "-newname", "a", "--description", "b"],
            S::Edit(vec![SnapshotEditOp::SelectCurrent, SnapshotEditOp::Rename("a".into()), SnapshotEditOp::Describe("b".into())]),
        ),
        (vec!["vm", "showvminfo", "snap1"], S::ShowVmInfo("snap1".into())),
        (vec!["vm", "dump"], S::Dump),
    ];
    for (a, want) in cases {
        assert_eq!(snap(&a).action, want, "{a:?}");
    }
}

#[test]
fn snapshot_errors_and_help() {
    let c = HelpCmd::Snapshot;
    assert_eq!(fail(&["snapshot", "vm"]), (2, String::new(), syntax_text("Not enough parameters", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["snapshot", "vm", "bogus"]), (1, String::new(), syntax_text("Invalid parameter 'bogus'", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["snapshot", "vm", "take"]), (1, String::new(), syntax_text("Missing snapshot name", c, HELP_SCOPE_SNAPSHOT_TAKE)));
    assert_eq!(fail(&["snapshot", "vm", "delete"]), (1, String::new(), syntax_text("Expecting snapshot name only", c, HELP_SCOPE_SNAPSHOT_DELETE)));
    assert_eq!(fail(&["snapshot", "vm", "restorecurrent", "x"]), (1, String::new(), syntax_text("Too many arguments", c, HELP_SCOPE_SNAPSHOT_RESTORECURRENT)));
    assert_eq!(fail(&["snapshot", "vm", "take", "s", "--uniquename", "bogus"]), (2, String::new(), err_line("Invalid unique name description 'bogus'")));
    assert_eq!(fail(&["snapshot", "vm", "take", "s", "--bogus"]), (1, String::new(), getopt_text("Unknown option: --bogus", c, HELP_SCOPE_SNAPSHOT_TAKE)));
    assert_eq!(fail(&["snapshot", "vm", "take", "s", "extra"]), (1, String::new(), getopt_text("Invalid parameter 'extra'", c, HELP_SCOPE_SNAPSHOT_TAKE)));
    assert_eq!(fail(&["snapshot", "vm", "take", "s", "--description"]), (1, String::new(), getopt_text("--description: RTGetOpt: Command line option needs argument.", c, HELP_SCOPE_SNAPSHOT_TAKE)));
    let (code, stdout, stderr) = fail(&["snapshot", "vm", "list", "--help"]);
    assert_eq!((code, stderr.as_str()), (0, ""));
    assert_eq!(stdout, help::full_help(c, HELP_SCOPE_SNAPSHOT_LIST, 80));
    assert!(stdout.contains("snapshot"));
}

fn sa(a: &[&str]) -> StorageAttach {
    let mut v = vec!["storageattach"];
    v.extend_from_slice(a);
    match parse(&v) {
        Command::StorageAttach(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn storageattach_commands() {
    let s = sa(&["vm", "--storagectl", "SATA Controller", "--port", "0", "--device", "0", "--type", "hdd", "--medium", "disk.vdi", "--nonrotational", "on", "--discard", "on"]);
    assert_eq!(s.vm, "vm");
    assert_eq!(s.controller, "SATA Controller");
    assert_eq!((s.port, s.device), (Some(0), Some(0)));
    assert_eq!(s.device_type, Some(AttachDeviceType::HardDisk));
    assert_eq!(s.medium, Some(MediumSpec::File("disk.vdi".into())));
    assert_eq!((s.non_rotational, s.discard, s.passthrough), (Some(true), Some(true), None));

    let s = sa(&["vm", "--storagectl", "IDE Controller", "--port", "1", "--device", "0", "--type", "dvddrive", "--medium", "/x.iso"]);
    assert_eq!((s.device_type, s.medium), (Some(AttachDeviceType::Dvd), Some(MediumSpec::File("/x.iso".into()))));
    let s = sa(&["vm", "--storagectl", "IDE Controller", "--port", "1", "--device", "0", "--medium", "none"]);
    assert_eq!((s.device_type, s.medium), (None, Some(MediumSpec::None)));
    let s = sa(&["vm", "--storagectl", "SATA Controller", "--port", "1", "--device", "0", "--type", "dvddrive", "--medium", "emptydrive"]);
    assert_eq!(s.medium, Some(MediumSpec::EmptyDrive));

    let s = sa(&[
        "vm", "--storagectl", "c", "--medium", "Additions", "--forceunmount", "--passthrough", "OFF", "--tempeject", "on",
        "--hotpluggable", "off", "--bandwidthgroup", "None", "--mtype", "MultiAttach", "--comment", "hi", "--setuuid", "",
        "--setparentuuid", UUID, "--type", "FDD",
    ]);
    assert_eq!(s.medium, Some(MediumSpec::Additions));
    assert!(s.force_unmount);
    assert_eq!((s.passthrough, s.temp_eject, s.hot_pluggable), (Some(false), Some(true), Some(false)));
    assert_eq!(s.bandwidth_group, Some(BandwidthGroupRef::None));
    assert_eq!(s.medium_type, Some(MediumType::MultiAttach));
    assert_eq!((s.comment.as_deref(), s.set_uuid.as_deref(), s.set_parent_uuid.as_deref()), (Some("hi"), Some(""), Some(UUID)));
    assert_eq!(s.device_type, Some(AttachDeviceType::Floppy));

    let s = sa(&["vm", "--storagectl", "c", "--medium", "host:/dev/sr0", "--bandwidthgroup", "Limit"]);
    assert_eq!(s.medium, Some(MediumSpec::HostDrive("/dev/sr0".into())));
    assert_eq!(s.bandwidth_group, Some(BandwidthGroupRef::Name("Limit".into())));

    let s = sa(&[
        "vm", "--storagectl", "c", "--medium", "iscsi", "--server", "10.0.0.1", "--target", "iqn.x", "--tport", "3260",
        "--encodedlun", "1", "--username", "u", "--passwordfile", "/pw", "--initiator", "i", "--intnet",
    ]);
    assert_eq!(s.medium, Some(MediumSpec::Iscsi));
    assert_eq!(s.iscsi, IscsiOptions {
        server: Some("10.0.0.1".into()),
        target: Some("iqn.x".into()),
        port: Some("3260".into()),
        lun: Some("enc1".into()),
        username: Some("u".into()),
        password: Some(PasswordSource::File("/pw".into())),
        initiator: Some("i".into()),
        intnet: true,
    });
}

#[test]
fn storageattach_errors() {
    let c = HelpCmd::Storageattach;
    assert_eq!(fail(&["storageattach", "vm", "--port", "0"]), (2, String::new(), syntax_text("Storage controller name not specified", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--type", "tape"]), (2, String::new(), err_line("Invalid --type argument 'tape'")));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--mtype", "x"]), (2, String::new(), err_line("Invalid medium type 'x'")));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--discard", "maybe"]), (1, String::new(), err_line("Invalid --discard argument 'maybe'")));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--port", "x"]), (1, String::new(), getopt_text("Invalid argument format: x", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--bogus"]), (1, String::new(), getopt_text("Unknown option: --bogus", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl"]), (1, String::new(), getopt_text("--storagectl: RTGetOpt: Command line option needs argument.", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storageattach", "vm", "--storagectl", "c", "--medium", "iscsi", "--server", "s"]), (1, String::new(), err_line("Parameters --server and --target are required for iSCSI media")));
    // No standard options here: --help is unknown, as in VirtualBox.
    assert_eq!(fail(&["storageattach", "vm", "--help"]).0, 1);
}

fn sc(a: &[&str]) -> StorageCtl {
    let mut v = vec!["storagectl"];
    v.extend_from_slice(a);
    match parse(&v) {
        Command::StorageCtl(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn storagectl_commands() {
    let s = sc(&["vm", "--name", "SATA Controller", "--add", "sata", "--controller", "IntelAhci", "--portcount", "1", "--hostiocache", "on", "--bootable", "on"]);
    assert_eq!((s.vm.as_str(), s.name.as_str()), ("vm", "SATA Controller"));
    assert_eq!(s.action, StorageCtlAction::Modify(StorageCtlModify {
        add: Some(StorageBus::Sata),
        controller: Some(StorageControllerType::IntelAhci),
        port_count: Some(1),
        host_io_cache: Some(true),
        bootable: Some(true),
        rename: None,
    }));
    let s = sc(&["vm", "--name", "IDE Controller", "--add", "ide"]);
    assert_eq!(s.action, StorageCtlAction::Modify(StorageCtlModify { add: Some(StorageBus::Ide), ..Default::default() }));
    assert_eq!(sc(&["vm", "--name", "SATA Controller", "--remove"]).action, StorageCtlAction::Remove);
    assert_eq!(sc(&["vm", "--name", "x", "--remove", "--add", "junk"]).action, StorageCtlAction::Remove);
    let s = sc(&["vm", "--name", "a", "--rename", "b", "--add", "virtio-scsi", "--controller", "virtio"]);
    assert_eq!(s.action, StorageCtlAction::Modify(StorageCtlModify {
        add: Some(StorageBus::VirtioScsi),
        controller: Some(StorageControllerType::VirtioScsi),
        rename: Some("b".into()),
        ..Default::default()
    }));
    for (w, b) in [("scsi", StorageBus::Scsi), ("floppy", StorageBus::Floppy), ("SAS", StorageBus::Sas), ("usb", StorageBus::Usb), ("pcie", StorageBus::PCIe)] {
        let s = sc(&["vm", "--name", "n", "--add", w]);
        assert_eq!(s.action, StorageCtlAction::Modify(StorageCtlModify { add: Some(b), ..Default::default() }));
    }
}

#[test]
fn storagectl_errors() {
    let c = HelpCmd::Storagectl;
    assert_eq!(fail(&["storagectl", "vm", "--name", "x"]), (2, String::new(), syntax_text("Too few parameters", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storagectl", "vm", "--add", "sata", "--bootable", "on"]), (2, String::new(), syntax_text("Storage controller name not specified", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["storagectl", "vm", "--name", "x", "--add", "nvme"]), (1, String::new(), err_line("Invalid --add argument 'nvme'")));
    assert_eq!(fail(&["storagectl", "vm", "--name", "x", "--controller", "bogus"]), (1, String::new(), err_line("Invalid --type argument 'bogus'")));
    assert_eq!(fail(&["storagectl", "vm", "--name", "x", "--hostiocache", "1"]), (1, String::new(), err_line("Invalid --hostiocache argument '1'")));
    assert_eq!(fail(&["storagectl", "vm", "--name", "x", "--frob", "y"]), (2, String::new(), getopt_text("Unknown option: --frob", c, SCOPE_GLOBAL)));
}

fn bw(a: &[&str]) -> BandwidthCtl {
    let mut v = vec!["bandwidthctl"];
    v.extend_from_slice(a);
    match parse(&v) {
        Command::BandwidthCtl(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn bandwidthctl_commands() {
    use BandwidthCtlAction as B;
    let b = bw(&["vm", "add", "Limit", "--type", "disk", "--limit", "20M"]);
    assert_eq!(b.vm, "vm");
    assert_eq!(b.action, B::Add { name: "Limit".into(), kind: BandwidthGroupType::Disk, max_bytes_per_sec: 20 << 20 });
    assert_eq!(bw(&["vm", "set", "Limit", "--limit", "100k"]).action, B::Set { name: "Limit".into(), max_bytes_per_sec: Some(12_500) });
    assert_eq!(bw(&["vm", "list", "--machinereadable"]).action, B::List { machine_readable: true });
    assert_eq!(bw(&["vm", "remove", "Limit"]).action, B::Remove { name: "Limit".into() });
    assert_eq!(bw(&["vm", "add", "n", "--type", "Network"]).action, B::Add { name: "n".into(), kind: BandwidthGroupType::Network, max_bytes_per_sec: i64::MAX });
    assert_eq!(bw(&["vm", "set", "n"]).action, B::Set { name: "n".into(), max_bytes_per_sec: None });
}

#[test]
fn bandwidth_limits() {
    assert_eq!(parse_limit("5"), Ok(5 << 20));
    assert_eq!(parse_limit("2G"), Ok(2 << 30));
    assert_eq!(parse_limit("3K"), Ok(3 << 10));
    assert_eq!(parse_limit("1g"), Ok(125_000_000));
    assert_eq!(parse_limit("1m"), Ok(125_000));
    assert_eq!(parse_limit("10x"), Err("Invalid unit suffix. Valid suffixes are: k, m, g, K, M, G\n"));
    assert_eq!(parse_limit("10 "), Err("Trailing spaces in limit!\n"));
    assert_eq!(parse_limit("M"), Err("No digits in limit specifier\n"));
    assert_eq!(parse_limit("-1"), Err("Limit cannot be negative\n"));
    assert_eq!(parse_limit("99999999999999999999"), Err("Limit is too big\n"));
    assert_eq!(parse_limit("9000000000000G"), Err("Limit is too big\n"));
}

#[test]
fn bandwidthctl_errors_and_help() {
    let c = HelpCmd::Bandwidthctl;
    assert_eq!(fail(&["bandwidthctl", "vm"]), (2, String::new(), syntax_text("Too few parameters", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["bandwidthctl", "vm", "a", "b", "c", "d", "e", "f", "g"]), (2, String::new(), syntax_text("Too many parameters", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["bandwidthctl", "vm", "bogus"]), (1, String::new(), syntax_text("Invalid parameter 'bogus'", c, SCOPE_GLOBAL)));
    assert_eq!(fail(&["bandwidthctl", "vm", "add"]), (1, String::new(), err_line("Bandwidth group name must not be empty!")));
    assert_eq!(fail(&["bandwidthctl", "vm", "add", "n", "--limit", "5"]), (1, String::new(), err_line("Invalid bandwidth group type")));
    assert_eq!(fail(&["bandwidthctl", "vm", "add", "n", "--type", "disk", "--limit", "5q"]), (1, String::new(), err_line("Invalid unit suffix. Valid suffixes are: k, m, g, K, M, G")));
    assert_eq!(fail(&["bandwidthctl", "vm", "set", "n", "--limit", "-4"]), (1, String::new(), err_line("Limit cannot be negative")));
    assert_eq!(
        fail(&["bandwidthctl", "vm", "add", "n", "--bogus"]),
        (1, String::new(), format!("{}{}", getopt_text("Unknown option: --bogus", c, HELP_SCOPE_BANDWIDTHCTL_ADD), err_line("Invalid bandwidth group type")))
    );
    let b = bw(&["vm", "set", "n", "--limit", "1K", "--bogus"]);
    assert_eq!(b.action, BandwidthCtlAction::Set { name: "n".into(), max_bytes_per_sec: Some(1024) });
    let e = b.deferred_error.unwrap();
    assert_eq!(e.code.code(), 0);
    assert_eq!(e.render(&mut RenderCtx::default()).stderr, getopt_text("Unknown option: --bogus", c, HELP_SCOPE_BANDWIDTHCTL_SET));
    let b = bw(&["vm", "add", "n", "--type", "disk", "--bogus", "x"]);
    assert_eq!(b.action, BandwidthCtlAction::Add { name: "n".into(), kind: BandwidthGroupType::Disk, max_bytes_per_sec: i64::MAX });
    let e = b.deferred_error.unwrap();
    assert_eq!(e.code.code(), 0);
    assert_eq!(e.render(&mut RenderCtx::default()).stderr, getopt_text("Unknown option: --bogus", c, HELP_SCOPE_BANDWIDTHCTL_ADD));
    assert_eq!(bw(&["vm", "list"]).deferred_error, None);
    let (code, stdout, stderr) = fail(&["bandwidthctl", "vm", "list", "--help"]);
    assert_eq!((code, stderr.as_str()), (0, ""));
    assert_eq!(stdout, help::full_help(c, HELP_SCOPE_BANDWIDTHCTL_LIST, 80));
    assert!(!stdout.is_empty());
}
