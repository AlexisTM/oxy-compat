// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::modifyvm::*;
use vbox_manage::error::logo_text;
use vbox_manage::{Command, ExitCode, RenderCtx, parse};

const UUID: &str = "0b7e5d2c-1f4a-4c3e-9a1b-2d3e4f5a6b7c";

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn ops(args: &[&str]) -> Vec<ModifyVmOp> {
    let mut a = vec!["modifyvm", UUID];
    a.extend_from_slice(args);
    match parse(&argv(&a)) {
        Ok(inv) => match inv.command {
            Command::ModifyVm(m) => {
                assert_eq!(m.vm, UUID);
                m.ops
            }
            other => panic!("unexpected command {other:?}"),
        },
        Err(e) => panic!("{args:?} failed: {}", e.render_plain()),
    }
}

fn err(args: &[&str]) -> (ExitCode, String, String) {
    let e = parse(&argv(args)).expect_err("expected an error");
    let r = e.render(&mut RenderCtx::default());
    (e.code, r.stdout, r.stderr)
}

fn vm_err(args: &[&str]) -> (ExitCode, String, String) {
    let mut a = vec!["modifyvm", "vm1"];
    a.extend_from_slice(args);
    err(&a)
}

use ModifyVmOp as Op;

#[test]
fn vagrant_and_packer_invocations() {
    let cases: Vec<(Vec<&str>, Vec<ModifyVmOp>)> = vec![
        (vec!["--natpf1", "delete", "ssh"], vec![Op::NatPfDelete { nic: 1, name: "ssh".into() }]),
        (
            vec!["--natpf1", "ssh,tcp,127.0.0.1,2222,,22"],
            vec![Op::NatPfAdd {
                nic: 1,
                rule: NatPfRule {
                    name: "ssh".into(),
                    proto: NatProtocol::Tcp,
                    host_ip: "127.0.0.1".into(),
                    host_port: 2222,
                    guest_ip: "".into(),
                    guest_port: 22,
                },
            }],
        ),
        (
            vec!["--nic1", "nat", "--nictype1", "virtio", "--cableconnected1", "on"],
            vec![
                Op::Nic { nic: 1, attachment: NicAttachment::Nat },
                Op::NicType { nic: 1, nic_type: NicType::Virtio },
                Op::CableConnected { nic: 1, connected: true },
            ],
        ),
        (
            vec!["--nic2", "hostonly", "--hostonlyadapter2", "vboxnet0", "--macaddress2", "080027AABBCC"],
            vec![
                Op::Nic { nic: 2, attachment: NicAttachment::HostOnly },
                Op::HostOnlyAdapter { nic: 2, adapter: Some("vboxnet0".into()) },
                Op::MacAddress { nic: 2, mac: Some("080027AABBCC".into()) },
            ],
        ),
        (
            vec!["--nic2", "hostonlynet", "--host-only-net2", "HostNet"],
            vec![
                Op::Nic { nic: 2, attachment: NicAttachment::HostOnlyNetwork },
                Op::HostOnlyNetwork { nic: 2, network: Some("HostNet".into()) },
            ],
        ),
        (
            vec!["--nic3", "bridged", "--bridgeadapter3", "eth0"],
            vec![
                Op::Nic { nic: 3, attachment: NicAttachment::Bridged },
                Op::BridgeAdapter { nic: 3, adapter: Some("eth0".into()) },
            ],
        ),
        (
            vec!["--nic4", "intnet", "--intnet4", "internal"],
            vec![Op::Nic { nic: 4, attachment: NicAttachment::Internal }, Op::IntNet { nic: 4, network: Some("internal".into()) }],
        ),
        (vec!["--macaddress1", "auto"], vec![Op::MacAddress { nic: 1, mac: None }]),
        (vec!["--name", "newname"], vec![Op::Name("newname".into())]),
        (vec!["--memory", "2048", "--cpus", "2"], vec![Op::Memory(2048), Op::Cpus(2)]),
        (
            vec!["--vram", "16", "--graphicscontroller", "vmsvga"],
            vec![Op::Vram(16), Op::GraphicsController(GraphicsController::VmSvga)],
        ),
        (
            vec!["--boot1", "disk", "--boot2", "dvd", "--boot3", "none", "--boot4", "none"],
            vec![
                Op::Boot { position: 1, device: BootDevice::Disk },
                Op::Boot { position: 2, device: BootDevice::Dvd },
                Op::Boot { position: 3, device: BootDevice::None },
                Op::Boot { position: 4, device: BootDevice::None },
            ],
        ),
        (
            vec!["--audio", "none"],
            vec![
                Op::Warning("Warning: --audio is deprecated and will be removed soon. Use --audio-driver instead!\n".into()),
                Op::AudioDriver(AudioDriver::Null),
                Op::AudioEnabled(false),
            ],
        ),
        (
            vec!["--audio-driver", "none", "--audio-enabled", "off"],
            vec![Op::AudioDriver(AudioDriver::Null), Op::AudioEnabled(false)],
        ),
        (
            vec!["--usb", "off", "--usbehci", "off", "--usbxhci", "off"],
            vec![Op::UsbOhci(false), Op::UsbEhci(false), Op::UsbXhci(false)],
        ),
        (vec!["--rtcuseutc", "on"], vec![Op::RtcUseUtc(true)]),
        (vec!["--firmware", "efi"], vec![Op::Firmware(FirmwareType::Efi)]),
        (vec!["--nat-localhostreachable1", "on"], vec![Op::NatLocalhostReachable { nic: 1, enabled: true }]),
        (vec!["--natlocalhostreachable1", "off"], vec![Op::NatLocalhostReachable { nic: 1, enabled: false }]),
        (
            vec!["--ioapic", "on", "--pae", "on", "--nested-hw-virt", "on"],
            vec![Op::IoApic(true), Op::X86Pae(true), Op::NestedHwVirt(true)],
        ),
        (vec!["--groups", "/vagrant"], vec![Op::Groups(vec!["/vagrant".into()])]),
        (vec!["--groups", "/a,/b"], vec![Op::Groups(vec!["/a".into(), "/b".into()])]),
        (vec!["--description", "text"], vec![Op::Description("text".into())]),
        (
            vec!["--uart1", "0x3F8", "4", "--uartmode1", "file", "/tmp/s.log"],
            vec![
                Op::Uart { port: 1, config: PortConfig::On { io_base: 0x3f8, irq: 4 } },
                Op::UartMode { port: 1, mode: UartMode::File("/tmp/s.log".into()) },
            ],
        ),
        (vec!["--uartmode1", "disconnected"], vec![Op::UartMode { port: 1, mode: UartMode::Disconnected }]),
        (vec!["--uart2", "off"], vec![Op::Uart { port: 2, config: PortConfig::Off }]),
        (vec!["--vrde", "on", "--vrdeport", "5000"], vec![Op::Vrde(true), Op::VrdePort("5000".into())]),
        (
            vec!["--clipboard-mode", "bidirectional"],
            vec![
                Op::Warning("Warning: '--clipboard-mode' is deprecated and will be removed in a future version. Use 'clipboard <vm> set-mode' instead.\n".into()),
                Op::ClipboardMode(ClipboardMode::Bidirectional),
            ],
        ),
        (vec!["--draganddrop", "hosttoguest"], vec![Op::DragAndDrop(DndMode::HostToGuest)]),
        (vec!["--paravirtprovider", "kvm"], vec![Op::ParavirtProvider(ParavirtProvider::Kvm)]),
        (vec!["--chipset", "ich9"], vec![Op::Chipset(Chipset::Ich9)]),
        (vec!["--cpu-profile", "host"], vec![Op::CpuProfile("host".into())]),
        (
            vec!["--recording", "on", "--recording-file", "/x.webm"],
            vec![Op::Recording(true), Op::RecordingFile("/x.webm".into())],
        ),
        (vec!["--natdnshostresolver1", "on"], vec![Op::NatDnsHostResolver { nic: 1, enabled: true }]),
        (vec!["--nicpromisc2", "allow-all"], vec![Op::NicPromisc { nic: 2, policy: PromiscPolicy::AllowAll }]),
    ];
    for (args, want) in cases {
        assert_eq!(ops(&args), want, "{args:?}");
    }
}

#[test]
fn dual_spellings_and_legacy_aliases() {
    let pairs: &[(&[&str], &[&str])] = &[
        (&["--biossystemtimeoffset", "-5"], &["--bios-system-time-offset", "-5"]),
        (&["--biossystemtimeoffset", "-5"], &["--firmware-system-time-offset", "-5"]),
        (&["--ostype", "Ubuntu_64"], &["--os-type", "Ubuntu_64"]),
        (&["--nictype1", "82540EM"], &["--nic-type1", "82540em"]),
        (&["--cableconnected2", "off"], &["--cable-connected2", "OFF"]),
        (&["--hostonlyadapter2", "none"], &["--host-only-adapter2", "NONE"]),
        (&["--natpf1", "a,udp,,1,,2"], &["--nat-pf1", "a,UDP,,1,,2"]),
        (&["--macaddress1", "auto"], &["--mac-address1", "AUTO"]),
        (&["--usb", "on"], &["--usb-ohci", "on"]),
        (&["--usbohci", "on"], &["--usb-ohci", "on"]),
        (&["--teleporter", "on"], &["--teleporterenabled", "on"]),
        (&["--hpet", "on"], &["--x86-hpet", "on"]),
        (&["--largepages", "on"], &["--x86-large-pages", "on"]),
        (&["--nestedpaging", "off"], &["--nested-paging", "off"]),
        (&["--vtxvpid", "on"], &["--x86-vtx-vpid", "on"]),
        (&["--x2apic", "on"], &["--x86-x2apic", "on"]),
        (&["--nested-hw-virt", "on"], &["--x86-nested-hw-virt", "on"]),
        (&["--bioslogofadein", "off"], &["--firmware-logo-fade-in", "off"]),
        (&["--firmware-fade-out", "off"], &["--bios-logo-fade-out", "off"]),
        (&["--recordingvideores", "1024x768"], &["--recording-video-resolution", "1024x768"]),
        (&["--recordingopts", "vc_enabled=true"], &["--recording-options", "vc_enabled=true"]),
        (&["--cpuidremoveall"], &["--x86-cpuid-remove-all"]),
        (&["--natnet1", "default"], &["--nat-net1", "DEFAULT"]),
        (&["--graphicscontroller", "vboxvga"], &["--graphicscontroller", "vesa"]),
        (&["--nic1", "bridged"], &["--nic1", "hostif"]),
        (&["--nicpromisc1", "allow-vms"], &["--nic-promisc1", "allow-network"]),
        (&["--vm-execution-engine", "hm"], &["--vm-execution-engine", "hwvirt"]),
        (&["--chipset", "armv8"], &["--chipset", "armv8virtual"]),
    ];
    for (a, b) in pairs {
        assert_eq!(ops(a), ops(b), "{a:?} vs {b:?}");
    }
}

#[test]
fn typed_values() {
    assert_eq!(ops(&["--biossystemtimeoffset", "-5"]), vec![Op::FirmwareSystemTimeOffset(-5)]);
    assert_eq!(
        ops(&["--cpuid-set", "0x80000001", "1", "2", "0xff", "a"]),
        vec![Op::X86CpuIdSet { leaf: 0x8000_0001, subleaf: u32::MAX, regs: [1, 2, 0xff, 0xa] }]
    );
    assert_eq!(
        ops(&["--cpuidset", "1/2", "0", "0", "0", "0"]),
        vec![Op::X86CpuIdSet { leaf: 1, subleaf: 2, regs: [0; 4] }]
    );
    assert_eq!(ops(&["--cpuid-remove", "7/0"]), vec![Op::X86CpuIdRemove { leaf: 7, subleaf: 0, legacy: false }]);
    assert_eq!(ops(&["--cpuidremove", "10"]), vec![Op::X86CpuIdRemove { leaf: 0x10, subleaf: u32::MAX, legacy: true }]);
    assert_eq!(
        ops(&["--natsettings1", " 1500, 64 ,64,128,128"]),
        vec![Op::NatSettings {
            nic: 1,
            settings: NatSettings { mtu: 1500, sock_snd: 64, sock_rcv: 64, tcp_snd: 128, tcp_rcv: 128 }
        }]
    );
    assert_eq!(ops(&["--nataliasmode1", "log,sameports"]), vec![Op::NatAliasMode { nic: 1, mode: 5 }]);
    assert_eq!(ops(&["--nataliasmode1", "default"]), vec![Op::NatAliasMode { nic: 1, mode: 0 }]);
    assert_eq!(
        ops(&["--recording-video-res", "1024x768"]),
        vec![Op::RecordingVideoResolution { width: 1024, height: 768 }]
    );
    assert_eq!(
        ops(&["--recording-screens", "0,2 ,3"]),
        vec![Op::RecordingScreens(RecordingScreens::List(vec![0, 2, 3]))]
    );
    assert_eq!(ops(&["--recording-screens", "ALL"]), vec![Op::RecordingScreens(RecordingScreens::All)]);
    assert_eq!(
        ops(&["--pciattach", "0000:02:00.0@0:01:05.0"]),
        vec![Op::PciAttach { host: (2 << 8), guest: (1 << 8) | (5 << 3) }]
    );
    assert_eq!(ops(&["--pci-detach", "0:2:0.1"]), vec![Op::PciDetach { host: (2 << 8) | 1 }]);
    assert_eq!(
        ops(&["--nicproperty1", "network=a=b"]),
        vec![Op::NicProperty { nic: 1, name: "network".into(), value: "a=b".into() }]
    );
    assert_eq!(ops(&["--vrdeport", "default"]), vec![Op::VrdePort("0".into())]);
    assert_eq!(ops(&["--snapshotfolder", "Default"]), vec![Op::SnapshotFolder(None)]);
    assert_eq!(ops(&["--defaultfrontend", "default"]), vec![Op::DefaultFrontend(String::new())]);
    assert_eq!(ops(&["--defaultfrontend", "Default"]), vec![Op::DefaultFrontend("Default".into())]);
    assert_eq!(ops(&["--testing-cfg-dword3", "7"]), vec![Op::TestingCfgDword { index: 3, value: 7 }]);
    assert_eq!(ops(&["--uart1", "0x2f8"]), vec![Op::Uart { port: 1, config: PortConfig::On { io_base: 0x2f8, irq: 0 } }]);
    assert_eq!(ops(&["--lpt1", "0x378", "7"]), vec![Op::Lpt { port: 1, config: PortConfig::On { io_base: 0x378, irq: 7 } }]);
    assert_eq!(ops(&["--usbrename", "OHCI", "USB1"]), vec![Op::UsbRename { from: "OHCI".into(), to: "USB1".into() }]);
    assert_eq!(ops(&["--dvd", "HOST:/dev/sr0"]), vec![Op::Dvd(DvdMedium::Host("/dev/sr0".into()))]);
    assert_eq!(ops(&["--floppy", "empty"]), vec![Op::Floppy(FloppyMedium::Empty)]);
    assert_eq!(
        ops(&["--sataport2", "none", "--hda", "a.vdi"]),
        vec![
            Op::LegacyDisk { slot: LegacyDiskSlot::SataPort(2), medium: None },
            Op::LegacyDisk { slot: LegacyDiskSlot::Hda, medium: Some("a.vdi".into()) },
        ]
    );
    assert_eq!(ops(&["--scsi", "maybe"]), vec![]);
    assert_eq!(ops(&["--mouse", "usbtablet", "--keyboard", "ps2"]), vec![
        Op::Mouse(PointingHid::UsbTablet),
        Op::Keyboard(KeyboardHid::Ps2)
    ]);
    assert_eq!(
        ops(&["--vrdpport", "3389"]),
        vec![Op::Warning("Warning: '--vrdpport' is deprecated. Use '--vrdeport'.\n".into()), Op::VrdePort("3389".into())]
    );
    assert_eq!(
        ops(&["--accelerate2dvideo", "on"]),
        vec![Op::Warning("Warning: '--accelerate-2d-video' is deprecated and will be removed in a future version\n".into())]
    );
    assert_eq!(ops(&["--arm-gic-its", "on"]), vec![Op::ArmGicIts(true)]);
}

#[test]
fn relative_recording_file_is_made_absolute() {
    let cwd = std::env::current_dir().unwrap();
    let want = format!("{}/out.webm", cwd.to_str().unwrap());
    assert_eq!(ops(&["--recordingfile", "./sub/../out.webm"]), vec![Op::RecordingFile(want)]);
}

#[test]
fn platform_helpers() {
    assert_eq!(Op::X86Pae(true).platform(), Some(Platform::X86));
    assert_eq!(Op::ArmGicIts(true).platform(), Some(Platform::Arm));
    assert_eq!(Op::Memory(1).platform(), None);
    let e = Op::X86Pae(true).platform_mismatch_error().unwrap();
    assert_eq!(e.code, ExitCode::Failure);
    assert!(e.render_plain().contains("VBoxManage: error: Invalid option case 1182\n"));
    assert_eq!(invalid_nic_message(9, 8).as_deref(), Some("Invalid NIC number 9"));
    assert_eq!(invalid_nic_message(8, 8), None);
}

fn assert_plain_error(args: &[&str], code: ExitCode, msg: &str) {
    let (c, out, errtext) = vm_err(args);
    assert_eq!(c, code, "{args:?}");
    assert_eq!(out, "");
    assert_eq!(errtext, format!("VBoxManage: error: {msg}\n"), "{args:?}");
}

#[test]
fn value_errors() {
    use ExitCode::{Failure, Syntax};
    assert_plain_error(&["--nic1", "foo"], Failure, "Invalid type 'foo' specfied for NIC 1");
    assert_plain_error(&["--nictype1", "rtl8139"], Failure, "Invalid NIC type 'rtl8139' specified for NIC 1");
    assert_plain_error(&["--firmware", "uefi"], Failure, "Invalid --firmware argument 'uefi'");
    assert_plain_error(&["--boot1", "cdrom"], Syntax, "Invalid boot device 'cdrom'");
    assert_plain_error(&["--nicpromisc1", "all"], Failure, "Unknown promiscuous mode policy 'all'");
    assert_plain_error(&["--nicbootprio1", "5"], Failure, "Invalid boot priority '5' specfied for NIC 1");
    assert_plain_error(&["--natpf1", "ssh,icmp,,1,,2"], Failure, "Invalid proto 'ssh,icmp,,1,,2' specfied for NIC 1");
    assert_plain_error(&["--uart1", "zz", "4"], Syntax, "Error parsing UART I/O base 'zz'");
    assert_plain_error(&["--lpt1", "0", "4"], Syntax, "Error parsing LPT I/O base '0'");
    assert_plain_error(&["--sata", "maybe"], Syntax, "Invalid --usb argument 'maybe'");
    assert_plain_error(&["--audio-driver", "coreaudio"], Failure, "Invalid --audio-driver argument 'coreaudio'");
    assert_plain_error(
        &["--chipset", "q35"],
        Failure,
        "Invalid --chipset argument 'q35' (valid: piix3,ich9,armv8virtual)",
    );
    assert_plain_error(&["--testing-cfg-dword10", "1"], Failure, "--testing-cfg-dword index 10 is out of range: 0 thru 9");
    assert_plain_error(
        &["--recordingvideores", "1024"],
        Failure,
        "Error parsing video resolution '1024' (expected <width>x<height>)",
    );
    assert_plain_error(&["--pcidetach", "zz"], Failure, "Invalid --pcidetach argument 'zz' (valid: 'HDom:HB:HD.HF')");
    assert_plain_error(&["--nicproperty1", "novalue"], Failure, "Invalid --nicproperty1 argument 'novalue'");
}

/// GluePrintErrorInfo + GluePrintErrorContext (Main/glue/errorprint.cpp) for
/// a SessionMachine setError(E_INVALIDARG) in MachineImpl.cpp.
fn com_error(text: &str, call: &str, line: u32) -> String {
    let details = format!(
        "Details: code {} (0x{:X}), component {}, interface {}, callee {}",
        "NS_ERROR_INVALID_ARG", 0x8007_0057u32, "SessionMachine", "IMachine", "nsISupports"
    );
    let context = format!("Context: \"{call}\" at line {line} of file {}", "VBoxManageModifyVM.cpp");
    format!("VBoxManage: error: {text}\nVBoxManage: error: {details}\nVBoxManage: error: {context}\n")
}

#[test]
fn com_errors_from_slot_and_boot_position_checks() {
    let cases: &[(&[&str], String)] = &[
        (
            &["--boot5", "disk"],
            com_error(
                &format!("Invalid boot position: {} (must be in range [1, {}])", 5, 4),
                "SetBootOrder(GetOptState.uIndex, DeviceType_HardDisk)",
                1286,
            ),
        ),
        (
            &["--boot0", "none"],
            com_error(
                &format!("Invalid boot position: {} (must be in range [1, {}])", 0, 4),
                "SetBootOrder(GetOptState.uIndex, DeviceType_Null)",
                1274,
            ),
        ),
        (
            &["--uart5", "0x3f8", "4"],
            com_error(
                &format!("Serial port slot {} is out of bounds (max {})", 4, 4),
                "GetSerialPort(GetOptState.uIndex - 1, uart.asOutParam())",
                2670,
            ),
        ),
        (
            &["--uartmode5", "disconnected"],
            com_error(
                &format!("Serial port slot {} is out of bounds (max {})", 4, 4),
                "GetSerialPort(GetOptState.uIndex - 1, uart.asOutParam())",
                2594,
            ),
        ),
        (
            &["--lpt3", "0x378", "7"],
            com_error(
                &format!("Parallel port slot {} is out of bounds (max {})", 2, 2),
                "GetParallelPort(GetOptState.uIndex - 1, lpt.asOutParam())",
                2713,
            ),
        ),
        (
            &["--lptmode3", "/dev/lp0"],
            com_error(
                &format!("Parallel port slot {} is out of bounds (max {})", 2, 2),
                "GetParallelPort(GetOptState.uIndex - 1, lpt.asOutParam())",
                2702,
            ),
        ),
    ];
    for (args, want) in cases {
        let (c, out, e) = vm_err(args);
        assert_eq!(c, ExitCode::Failure, "{args:?}");
        assert_eq!(out, "", "{args:?}");
        assert_eq!(&e, want, "{args:?}");
    }
}

fn assert_getopt_failure(args: &[&str], msg: &str) {
    let (c, out, e) = vm_err(args);
    assert_eq!(c, ExitCode::Failure, "{args:?}");
    assert_eq!(out, "");
    let head = format!("{}VBoxManage: error: {msg}\nUsage - Change settings for a virtual machine that is stopped:\n\n  VBoxManage modifyvm", logo_text());
    assert!(e.starts_with(&head), "{args:?}: {e}");
    assert!(e.ends_with(&format!("\n\nVBoxManage: error: {msg}\n")), "{args:?}: {e}");
}

#[test]
fn getopt_errors_exit_with_failure() {
    assert_getopt_failure(&["--memory", "abc"], "Invalid argument format: abc");
    assert_getopt_failure(&["--memory"], "--memory: RTGetOpt: Command line option needs argument.");
    assert_getopt_failure(&["--frobnicate", "1"], "Unknown option: --frobnicate");
    assert_getopt_failure(&["--ioapic", "yes"], "Unknown option: yes");
    assert_getopt_failure(&["--nic", "nat"], "--nic: RTGetOpt: Command line option needs an index.");
    assert_getopt_failure(&["stray"], "Invalid parameter 'stray'");
    // No standard options in modifyvm: --help is just unknown.
    assert_getopt_failure(&["--help"], "Unknown option: --help");
}

fn assert_syntax(args: &[&str], msg: &str) {
    let (c, out, e) = err(args);
    assert_eq!(c, ExitCode::Syntax, "{args:?}");
    assert_eq!(out, "");
    let head = format!("{}VBoxManage: error: {msg}\n\nUsage - Change settings for a virtual machine that is stopped:\n\n  VBoxManage modifyvm", logo_text());
    assert!(e.starts_with(&head), "{args:?}: {e}");
    assert!(e.ends_with(&format!("\n\nVBoxManage: error: {msg}\n")), "{args:?}: {e}");
}

#[test]
fn syntax_errors() {
    assert_syntax(&["modifyvm", "vm1"], "Not enough parameters");
    assert_syntax(&["modifyvm", "--help"], "Not enough parameters");
    assert_syntax(&["modifyvm", "vm1", "--natpf1", "delete"], "Not enough parameters");
    assert_syntax(&["modifyvm", "vm1", "--natpf1", "ssh,tcp,,2222"], "Missing or invalid argument to '--natpf'");
    assert_syntax(&["modifyvm", "vm1", "--nat-pf1", "ssh"], "Missing or invalid argument to '--nat-pf'");
    assert_syntax(&["modifyvm", "vm1", "--natsettings1", "1,2"], "Missing or invalid argument to '--natsettings'");
    assert_syntax(&["modifyvm", "vm1", "--uartmode1", "file"], "Missing or invalid argument to '--uartmode'");
    assert_syntax(&["modifyvm", "vm1", "--uart-type1", "8250"], "Invalid argument to '--uart-type': 8250");
    assert_syntax(&["modifyvm", "vm1", "--usbrename", "a"], "Missing or invalid argument to '--usbrename'");
    assert_syntax(&["modifyvm", "vm1", "--cpuid-set", "1", "2", "3"], "Missing or invalid argument to '--cpuid-set'");
    assert_syntax(&["modifyvm", "vm1", "--cpuidset", "1", "2", "3", "4", "xyz"], "Missing or invalid argument to '--cpuidset'");
}

#[test]
fn earlier_warnings_precede_an_error() {
    let (c, _, e) = vm_err(&["--vrdp", "on", "--nic1", "foo"]);
    assert_eq!(c, ExitCode::Failure);
    assert_eq!(
        e,
        "Warning: '--vrdp' is deprecated. Use '--vrde'.\nVBoxManage: error: Invalid type 'foo' specfied for NIC 1\n"
    );
}

#[test]
fn bare_command_prints_usage() {
    let (c, out, e) = err(&["modifyvm"]);
    assert_eq!(c, ExitCode::Failure);
    assert!(out.contains("VBoxManage modifyvm"));
    assert_eq!(e, "");
}
