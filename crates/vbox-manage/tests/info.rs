// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::info::{List, ListKind, ListRequest, PlatformArch, ShowVmInfo};
use vbox_manage::error::{ExitCode, RenderCtx};
use vbox_manage::help::{self, HelpCmd, SCOPE_GLOBAL};
use vbox_manage::output::list::*;
use vbox_manage::output::showvminfo::*;
use vbox_manage::output::snapshot::{self, Snapshot};
use vbox_manage::{CliError, Command, Rendered, parse};

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn cmd(a: &[&str]) -> Command {
    match parse(&argv(a)) {
        Ok(i) => i.command,
        Err(e) => panic!("{a:?} failed: {}", e.render_plain()),
    }
}

fn early(a: &[&str]) -> CliError {
    match parse(&argv(a)) {
        Err(e) => e,
        Ok(i) => panic!("expected early exit for {a:?}, got {i:?}"),
    }
}

fn render(e: &CliError) -> (String, String) {
    let r = e.render(&mut RenderCtx::default());
    (r.stdout, r.stderr)
}

const LOGO: &str = "Oracle VirtualBox Command Line Management Interface Version 7.2.97\nCopyright (C) 2005-2026 Oracle and/or its affiliates\n\n";

fn err_lines(msg: &str) -> String {
    msg.lines().map(|l| format!("VBoxManage: error: {l}\n")).collect()
}

/// errorSyntax rendering for a command's global scope.
fn syntax_text(c: HelpCmd, msg: &str) -> String {
    let (u, n) = help::usage(c, SCOPE_GLOBAL, 80);
    let mut s = format!("{LOGO}{}\n{u}", err_lines(msg));
    if n >= 16 {
        s.push('\n');
        s.push_str(&err_lines(msg));
    }
    s
}

/// errorGetOpt rendering for a command's global scope.
fn getopt_text(c: HelpCmd, msg: &str) -> String {
    let (u, n) = help::usage(c, SCOPE_GLOBAL, 80);
    let mut s = format!("{LOGO}{}{u}", err_lines(msg));
    if n >= 16 {
        s.push('\n');
        s.push_str(&err_lines(msg));
    }
    s
}

fn list(a: &[&str]) -> List {
    let mut v = vec!["list"];
    v.extend_from_slice(a);
    match cmd(&v) {
        Command::List(l) => l,
        other => panic!("{other:?}"),
    }
}

fn single(a: &[&str]) -> ListRequest {
    let l = list(a);
    assert!(!l.multiple);
    assert_eq!(l.requests.len(), 1);
    l.requests[0].clone()
}

#[test]
fn list_kinds_as_vagrant_and_packer_use_them() {
    let cases: &[(&[&str], ListKind, &str)] = &[
        (&["vms"], ListKind::Vms, "vms"),
        (&["runningvms"], ListKind::RunningVms, "runningvms"),
        (&["hostonlyifs"], ListKind::HostOnlyIfs, "hostonlyifs"),
        (&["hostonlynets"], ListKind::HostOnlyNets, "hostonlynets"),
        (&["bridgedifs"], ListKind::BridgedIfs, "bridgedifs"),
        (&["hostifs"], ListKind::BridgedIfs, "hostifs"),
        (&["dhcpservers"], ListKind::DhcpServers, "dhcpservers"),
        (&["natnets"], ListKind::NatNetworks, "natnets"),
        (&["natnetworks"], ListKind::NatNetworks, "natnetworks"),
        (&["systemproperties"], ListKind::SystemProperties, "systemproperties"),
        (&["hdds"], ListKind::Hdds, "hdds"),
        (&["dvds"], ListKind::Dvds, "dvds"),
        (&["floppies"], ListKind::Floppies, "floppies"),
        (&["extpacks"], ListKind::ExtPacks, "extpacks"),
        (&["ostypes"], ListKind::OsTypes, "ostypes"),
        (&["ossubtypes"], ListKind::OsSubtypes, "ossubtypes"),
        (&["hostdvds"], ListKind::HostDvds, "hostdvds"),
        (&["hostfloppies"], ListKind::HostFloppies, "hostfloppies"),
        (&["intnets"], ListKind::IntNets, "intnets"),
        (&["cloudnets"], ListKind::CloudNets, "cloudnets"),
        (&["hostinfo"], ListKind::HostInfo, "hostinfo"),
        (&["hostcpuids"], ListKind::HostCpuIds, "hostcpuids"),
        (&["hddbackends"], ListKind::HddBackends, "hddbackends"),
        (&["usbhost"], ListKind::UsbHost, "usbhost"),
        (&["usbfilters"], ListKind::UsbFilters, "usbfilters"),
        (&["updates"], ListKind::Updates, "updates"),
        (&["groups"], ListKind::Groups, "groups"),
        (&["webcams"], ListKind::Webcams, "webcams"),
        (&["screenshotformats"], ListKind::ScreenshotFormats, "screenshotformats"),
        (&["cloudproviders"], ListKind::CloudProviders, "cloudproviders"),
        (&["cloudprofiles"], ListKind::CloudProfiles, "cloudprofiles"),
        (&["cpu-profiles"], ListKind::CpuProfiles, "cpu-profiles"),
        (&["hostdrives"], ListKind::HostDrives, "hostdrives"),
        (&["execution-engines"], ListKind::ExecutionEngines, "execution-engines"),
        (&["hostpcidevices"], ListKind::HostPciDevices, "hostpcidevices"),
    ];
    for (a, kind, word) in cases {
        let r = single(a);
        assert_eq!(
            (r.kind, r.word.as_str(), r.long, r.sorted, r.platform_arch),
            (*kind, *word, false, false, None),
            "{a:?}"
        );
    }
}

#[test]
fn list_flags() {
    let r = single(&["--long", "vms"]);
    assert!(r.long && !r.sorted);
    let r = single(&["vms", "-l"]);
    assert!(r.long);
    let r = single(&["-s", "ostypes"]);
    assert!(r.sorted && r.kind == ListKind::OsTypes);
    let r = single(&["-ls", "vms"]);
    assert!(r.long && r.sorted);
    let r = single(&["--sorted", "--long", "cpu-profiles"]);
    assert!(r.long && r.sorted);
    assert_eq!(single(&["--platform-arch", "ARM", "ostypes"]).platform_arch, Some(PlatformArch::Arm));
    assert_eq!(single(&["--platform=x86_64", "ostypes"]).platform_arch, Some(PlatformArch::X86));
    assert_eq!(single(&["-p", "amd64", "ostypes"]).platform_arch, Some(PlatformArch::X86));
    assert_eq!(single(&["--platform-arch", "armv8", "ostypes"]).platform_arch, Some(PlatformArch::Arm));
    // Without --multiple the last kind wins, with the final flags.
    let r = single(&["vms", "hdds", "--long"]);
    assert_eq!((r.kind, r.long), (ListKind::Hdds, true));
}

#[test]
fn list_multiple() {
    let l = list(&["--multiple", "vms", "--long", "hostifs"]);
    assert!(l.multiple);
    let got: Vec<(ListKind, &str, bool)> = l.requests.iter().map(|r| (r.kind, r.word.as_str(), r.long)).collect();
    assert_eq!(got, vec![(ListKind::Vms, "vms", false), (ListKind::BridgedIfs, "hostifs", true)]);
    let mut out = String::new();
    multiple_header(&mut out, true, "vms");
    multiple_header(&mut out, false, "hostifs");
    assert_eq!(out, "[vms]\n\n[hostifs]\n");
}

#[test]
fn list_multiple_defers_errors_after_printed_lists() {
    assert_eq!(list(&["--multiple", "vms"]).deferred_error, None);

    // The kinds before the error are printed by VBoxManage, then the error.
    let l = list(&["--multiple", "vms", "runningvms", "bogus", "hdds"]);
    let kinds: Vec<ListKind> = l.requests.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, vec![ListKind::Vms, ListKind::RunningVms]);
    let e = l.deferred_error.expect("deferred error");
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e), (String::new(), syntax_text(HelpCmd::List, "Unknown subcommand \"bogus\".")));

    let l = list(&["-m", "ostypes", "--frob"]);
    assert_eq!(l.requests.len(), 1);
    let e = l.deferred_error.expect("deferred error");
    assert_eq!(render(&e).1, getopt_text(HelpCmd::List, "Unknown option: --frob"));

    let l = list(&["--multiple", "vms", "--platform-arch", "mips"]);
    assert_eq!(render(&l.deferred_error.unwrap()).1, syntax_text(HelpCmd::List, "Invalid platform architecture specified"));

    // Nothing printed yet: still a plain early exit.
    let e = early(&["list", "--multiple", "bogus", "vms"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::List, "Unknown subcommand \"bogus\"."));
}

#[test]
fn list_errors() {
    let e = early(&["list", "foo"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e), (String::new(), syntax_text(HelpCmd::List, "Unknown subcommand \"foo\".")));

    let e = early(&["list", "--long"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::List, "Missing subcommand for \"list\" command."));

    let e = early(&["list", "--foo", "vms"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e).1, getopt_text(HelpCmd::List, "Unknown option: --foo"));

    // list has no implicit --help: VBoxManage reports it as unknown.
    let e = early(&["list", "--help"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e).1, getopt_text(HelpCmd::List, "Unknown option: --help"));

    let e = early(&["list", "--platform-arch", "mips", "ostypes"]);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::List, "Invalid platform architecture specified"));

    let e = early(&["list", "ostypes", "--platform-arch"]);
    assert_eq!(
        render(&e).1,
        getopt_text(HelpCmd::List, "--platform-arch: RTGetOpt: Command line option needs argument.")
    );

    // --multiple after a kind falls into the --platform-arch case in VBoxManage.
    let e = early(&["list", "vms", "--multiple"]);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::List, "Invalid platform architecture specified"));

    // No arguments at all is main()'s usage path.
    let e = early(&["list"]);
    assert_eq!(e.code, ExitCode::Failure);
}

fn svi(a: &[&str]) -> ShowVmInfo {
    let mut v = vec!["showvminfo"];
    v.extend_from_slice(a);
    match cmd(&v) {
        Command::ShowVmInfo(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn showvminfo_invocations() {
    let s = svi(&["0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10", "--machinereadable"]);
    assert_eq!(s.vm, "0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10");
    assert!(s.machine_readable && !s.details && s.log.is_none());
    assert_eq!(s.report_details(), VmInfoDetails::MachineReadable);

    let s = svi(&["vm", "--details"]);
    assert_eq!(s.report_details(), VmInfoDetails::Full);
    let s = svi(&["-details", "vm"]);
    assert!(s.details);
    let s = svi(&["vm", "-machinereadable"]);
    assert!(s.machine_readable);
    let s = svi(&["vm", "-M"]);
    assert!(s.machine_readable);
    let s = svi(&["vm"]);
    assert_eq!(s.report_details(), VmInfoDetails::Standard);

    let s = svi(&["vm", "--log", "0"]);
    assert_eq!(s.log, Some(0));
    let s = svi(&["vm", "--log=2"]);
    assert_eq!(s.log, Some(2));
    let s = svi(&["vm", "-l", "1"]);
    assert_eq!(s.log, Some(1));

    let s = svi(&["vm", "--password-id", "id1", "--password", "/tmp/pw"]);
    assert_eq!(s.password_to_add(), Some(("id1", "/tmp/pw")));
    let s = svi(&["vm", "-password", "-"]);
    assert_eq!((s.password.as_deref(), s.password_to_add()), (Some("-"), None));
}

#[test]
fn showvminfo_errors() {
    let e = early(&["showvminfo", "a", "b"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e), (String::new(), syntax_text(HelpCmd::Showvminfo, "Invalid parameter 'b'")));

    let e = early(&["showvminfo", "--details"]);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::Showvminfo, "VM name or UUID required"));

    let e = early(&["showvminfo", "vm", "--log", "0", "--machinereadable"]);
    assert_eq!(render(&e).1, syntax_text(HelpCmd::Showvminfo, "Option --log is exclusive"));

    let e = early(&["showvminfo", "vm", "--log"]);
    assert_eq!(render(&e).1, getopt_text(HelpCmd::Showvminfo, "--log: RTGetOpt: Command line option needs argument."));

    let e = early(&["showvminfo", "vm", "--bogus"]);
    assert_eq!(render(&e).1, getopt_text(HelpCmd::Showvminfo, "Unknown option: --bogus"));

    let e = early(&["showvminfo", "vm", "--help"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(render(&e).1, getopt_text(HelpCmd::Showvminfo, "Unknown option: --help"));
}

// ---------------------------------------------------------------------------
// Formatter goldens, generated from the C format strings with printf.

const GOLDEN_MR: &str = r##"name="vagrant_default_1700000000000_42"
encryption="disabled"
groups="/"
platformArchitecture="x86"
ostype="Ubuntu (64-bit)"
UUID="0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10"
CfgFile="/home/u/VirtualBox VMs/vagrant_default_1700000000000_42/vagrant_default_1700000000000_42.vbox"
SnapFldr="/home/u/VirtualBox VMs/vagrant_default_1700000000000_42/Snapshots"
LogFldr="/home/u/VirtualBox VMs/vagrant_default_1700000000000_42/Logs"
hardwareuuid="0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10"
memory=1024
pagefusion="off"
vram=16
cpuexecutioncap=100
cpu-profile="host"
chipset="piix3"
firmware="BIOS"
cpus=2
hpet="off"
pae="on"
longmode="on"
triplefaultreset="off"
apic="on"
x2apic="on"
nested-hw-virt="off"
hwvirtex="on"
nestedpaging="on"
largepages="on"
vtxvpid="on"
vtxux="on"
virtvmsavevmload="on"
cpuid-portability-level=0
bootmenu="messageandmenu"
boot1="floppy"
boot2="dvd"
boot3="disk"
boot4="none"
acpi="on"
ioapic="on"
biosapic="apic"
biossystemtimeoffset=0
rtcuseutc="on"
iommu="none"
paravirtprovider="default"
effparavirtprovider="kvm"
VMState="running"
VMStateChangeTime="2023-11-14T22:13:20.123000000Z"
graphicscontroller="vmsvga"
monitorcount=1
accelerate3d="off"
teleporterenabled="off"
teleporterport=0
teleporteraddress=""
teleporterpassword=""
tracing-enabled="off"
tracing-allow-vm-access="off"
tracing-config=""
autostart-enabled="off"
autostart-delay=0
defaultfrontend=""
vmprocpriority="default"
storagecontrollername0="IDE Controller"
storagecontrollertype0="PIIX4"
storagecontrollerinstance0="0"
storagecontrollermaxportcount0="2"
storagecontrollerportcount0="2"
storagecontrollerbootable0="on"
storagecontrollername1="SATA Controller"
storagecontrollertype1="IntelAhci"
storagecontrollerinstance1="0"
storagecontrollermaxportcount1="30"
storagecontrollerportcount1="1"
storagecontrollerbootable1="on"
"IDE Controller-0-0"="none"
"IDE Controller-0-1"="none"
"IDE Controller-1-0"="/usr/share/virtualbox/VBoxGuestAdditions.iso"
"IDE Controller-ImageUUID-1-0"="12345678-1234-1234-1234-123456789abc"
"IDE Controller-tempeject-1-0"="off"
"IDE Controller-IsEjected-1-0"="off"
"IDE Controller-nonrotational-1-0"="off"
"IDE Controller-discard-1-0"="off"
"IDE Controller-1-1"="none"
"SATA Controller-0-0"="/home/u/VirtualBox VMs/vagrant_default_1700000000000_42/box-disk001.vmdk"
"SATA Controller-ImageUUID-0-0"="aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"
"SATA Controller-nonrotational-0-0"="off"
"SATA Controller-discard-0-0"="off"
natnet1="nat"
macaddress1="080027A1B2C3"
cableconnected1="on"
nic1="nat"
nictype1="82540EM"
nicspeed1="0"
mtu="0"
sockSnd="64"
sockRcv="64"
tcpWndSnd="64"
tcpWndRcv="64"
localhostReachable="1"
forwardBroadcast="0"
enableTFTP="0"
Forwarding(0)="ssh,tcp,127.0.0.1,2222,,22"
hostonlyadapter2="vboxnet0"
macaddress2="080027D4E5F6"
cableconnected2="on"
nic2="hostonly"
nictype2="82540EM"
nicspeed2="0"
nic3="none"
nic4="none"
nic5="none"
nic6="none"
nic7="none"
nic8="none"
hidpointing="ps2mouse"
hidkeyboard="ps2kbd"
uart1="0x03f8,4"
uartmode1="tcpserver,2023"
uarttype1="16550A"
uart2="off"
uart3="off"
uart4="off"
lpt1="off"
lpt2="off"
audio="none"
audio_out="off"
audio_in="off"
clipboard="disabled"
clipboard_file_transfers="off"
draganddrop="disabled"
SessionName="headless"
VideoMode="720,400,0"@0,0 1
vrde="off"
usb="off"
ehci="off"
xhci="off"
SharedFolderNameMachineMapping1="vagrant"
SharedFolderPathMachineMapping1="/home/u/project"
VRDEActiveConnection="off"
VRDEClients==0
recording_started="off"
recording_enabled="off"
recording_screens=1
 rec_screen0
rec_screen_enabled="off"
rec_screen_id=0
rec_screen_video_enabled="on"
rec_screen_audio_enabled="off"
rec_screen_dest="File"
rec_screen_dest_filename="/vm/screen0.webm"
rec_screen_opts="vc_enabled=true,ac_enabled=false"
rec_screen_video_res_xy="1024x768"
rec_screen_video_rate_kbps=512
rec_screen_video_fps=25
description="Box \"base\" C:\\box"
SnapshotName="base"
SnapshotUUID="11111111-2222-3333-4444-555555555555"
SnapshotName-1="provisioned"
SnapshotUUID-1="66666666-7777-8888-9999-000000000000"
SnapshotDescription-1="after ansible"
CurrentSnapshotName="provisioned"
CurrentSnapshotUUID="66666666-7777-8888-9999-000000000000"
CurrentSnapshotNode="SnapshotName-1"
GuestMemoryBalloon=0
GuestOSType="Ubuntu_64"
GuestAdditionsRunLevel=2
GuestAdditionsVersion="7.0.14 r161095"
GuestAdditionsFacility_VirtualBox Base Driver=50,1700000001000
GuestAdditionsFacility_Seamless Mode=0,1700000001000
"##;

const GOLDEN_HUMAN: &str = r##"Name:                        vagrant_default_1700000000000_42
Encryption:                  disabled
Groups:                      /
Platform Architecture:       x86
Guest OS:                    Ubuntu (64-bit)
UUID:                        0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10
Config file:                 /home/u/VirtualBox VMs/vagrant_default_1700000000000_42/vagrant_default_1700000000000_42.vbox
Snapshot folder:             /home/u/VirtualBox VMs/vagrant_default_1700000000000_42/Snapshots
Log folder:                  /home/u/VirtualBox VMs/vagrant_default_1700000000000_42/Logs
Hardware UUID:               0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10
Memory size:                 1024MB
Page Fusion:                 disabled
VRAM size:                   16MB
CPU exec cap:                100%
CPUProfile:                  host
Chipset:                     piix3
Firmware:                    BIOS
Number of CPUs:              2
HPET:                        disabled
PAE:                         enabled
Long Mode:                   enabled
Triple Fault Reset:          disabled
APIC:                        enabled
X2APIC:                      enabled
Nested VT-x/AMD-V:           disabled
CPUID overrides:             Leaf no.      EAX      EBX      ECX      EDX
                             80000001/000  000306a9 02100800 7fbae3bf bfebfbff
Hardware Virtualization:     enabled
Nested Paging:               enabled
Large Pages:                 disabled
VT-x VPID:                   enabled
VT-x Unrestricted Exec.:     enabled
AMD-V Virt. Vmsave/Vmload:   enabled
CPUID Portability Level:     0
Boot menu mode:              message and menu
Boot Device 1:               Floppy
Boot Device 2:               DVD
Boot Device 3:               HardDisk
Boot Device 4:               Not Assigned
ACPI:                        enabled
IOAPIC:                      enabled
BIOS APIC mode:              APIC
Time offset:                 -1 500ms
RTC:                         UTC
IOMMU:                       None
Paravirt. Provider:          Default
Effective Paravirt. Prov.:   KVM
State:                       powered off (since 2023-11-14T22:13:20.123000000Z)
Graphics Controller:         VMSVGA
Monitor count:               1
3D Acceleration:             disabled
Teleporter Enabled:          disabled
Teleporter Port:             0
Teleporter Address:          
Teleporter Password:         
Tracing Enabled:             disabled
Allow Tracing to Access VM:  disabled
Tracing Configuration:       
Autostart Enabled:           disabled
Autostart Delay:             0
Default Frontend:            
VM process priority:         default
Storage Controllers:
#0: 'IDE Controller', Type: PIIX4, Instance: 0, Ports: 2 (max 2), Bootable
  Port 1, Unit 0: UUID: 12345678-1234-1234-1234-123456789abc
    Location: "/usr/share/virtualbox/VBoxGuestAdditions.iso"
#1: 'SATA Controller', Type: IntelAhci, Instance: 0, Ports: 1 (max 30), Bootable
  Port 0, Unit 0: UUID: aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee, hot-pluggable, non-rotational (SSD)
    Location: "/home/u/VirtualBox VMs/vagrant_default_1700000000000_42/box-disk001.vmdk"
NIC 1:                       MAC: 080027A1B2C3, Attachment: NAT, Cable connected: on, Trace: off (file: none), Type: 82540EM, Reported speed: 0 Mbps, Boot priority: 0, Promisc Policy: deny, Bandwidth group: none
NIC 1 Settings:
	MTU: 0, Socket (send: 64, receive: 64), TCP Window (send:64, receive: 64),
	LocalhostReachable: 1, ForwardBroadcast: 0, EnableTFTP: 0
NIC 1 Rule(0):   name = ssh, protocol = tcp, host ip = 127.0.0.1, host port = 2222, guest ip = , guest port = 22
NIC 2:                       MAC: 080027D4E5F6, Attachment: Host-only Interface 'vboxnet0', Cable connected: on, Trace: off (file: none), Type: virtio, Reported speed: 1000 Mbps, Boot priority: 0, Promisc Policy: allow-all, Bandwidth group: net1
NIC 3:                       disabled
NIC 4:                       disabled
NIC 5:                       disabled
NIC 6:                       disabled
NIC 7:                       disabled
NIC 8:                       disabled
Pointing Device:             USB Tablet
Keyboard Device:             PS/2 Keyboard
UART 1:                      I/O address: 0x03f8, IRQ: 4, attached to raw file '/tmp/serial.log'
, 16550A
UART 2:                      disabled
UART 3:                      disabled
UART 4:                      disabled
LPT 1:                       I/O base: 0x0378, IRQ: 7, attached to device '/dev/lp0'
LPT 2:                       disabled
Audio:                       enabled (Driver: PulseAudio, Controller: AC97, Codec: STAC9700)
Audio playback:              enabled
Audio capture:               disabled
Clipboard Mode:              Bidirectional
Clipboard file transfers:    disabled
Drag and drop Mode:          disabled
VRDE:                        enabled (Address 0.0.0.0, Ports 5900, MultiConn: off, ReuseSingleConn: off, Authentication type: null)
Video redirection:           disabled
VRDE property               : TCP/Ports  = "5900"
VRDE property               : TCP/Address = <not set>
OHCI USB:                    enabled
EHCI USB:                    disabled
xHCI USB:                    enabled
USB Device Filters:
Index:                       0
  Active:                    yes
  Name:                      stick
  VendorId:                  0781
  ProductId:                 
  Revision:                  
  Manufacturer:              
  Product:                   
  Remote:                    0
  Serial Number:             
Masked Interfaces:           0x00000003
Bandwidth groups:            
#0: Name: 'net1', Type: Network, Limit: 100 Mbps (12500000 bytes/s)
Shared folders:              

Name: 'vagrant', Host path: '/home/u/project' (machine mapping), writable, auto-mount, mount-point: '/vagrant'
Name: 'data', Host path: '/srv/data' (machine mapping), readonly, symlink-policy: subtree

Recording status:            stopped
Recording enabled:           no
Recording screens:           0
Description:
Vagrant box
second line
* Snapshots:
   Name: base (UUID: 11111111-2222-3333-4444-555555555555)
      Name: provisioned (UUID: 66666666-7777-8888-9999-000000000000) *
      Description:
after
ansible
* Guest:
Configured memory balloon:   0MB

"##;

const U: &str = "0d1b1d5e-8a43-4c5e-9d4e-3c1f2b6a7e10";
const SNAP1: &str = "11111111-2222-3333-4444-555555555555";
const SNAP2: &str = "66666666-7777-8888-9999-000000000000";
const NAME: &str = "vagrant_default_1700000000000_42";

fn s(v: &str) -> String {
    v.to_string()
}

fn base_vm() -> VmInfo {
    let dir = format!("/home/u/VirtualBox VMs/{NAME}");
    VmInfo {
        name: s(NAME),
        groups: vec![s("/")],
        os_type: s("Ubuntu (64-bit)"),
        uuid: s(U),
        config_file: format!("{dir}/{NAME}.vbox"),
        snapshot_folder: format!("{dir}/Snapshots"),
        log_folder: format!("{dir}/Logs"),
        hardware_uuid: s(U),
        memory_mb: 1024,
        vram_mb: 16,
        cpu_execution_cap: 100,
        cpu_profile: s("host"),
        chipset: Chipset::Piix3,
        firmware: Firmware::Bios,
        cpus: 2,
        platform: PlatformSettings::X86(X86Settings {
            pae: true,
            long_mode: true,
            apic: true,
            x2apic: true,
            hw_virt_ex: true,
            nested_paging: true,
            large_pages: true,
            vtx_vpid: true,
            vtx_ux: true,
            virt_vmsave_vmload: true,
            ..Default::default()
        }),
        boot_menu: BootMenu::MessageAndMenu,
        boot_order: vec![DeviceType::Floppy, DeviceType::Dvd, DeviceType::HardDisk, DeviceType::Null],
        acpi: true,
        ioapic: true,
        rtc_use_utc: true,
        effective_paravirt_provider: Paravirt::Kvm,
        state: MachineState::Running,
        state_change_ms: 1_700_000_000_123,
        monitor_count: 1,
        storage_controllers: vec![
            StorageController {
                name: s("IDE Controller"),
                controller_type: StorageControllerType::Piix4,
                instance: 0,
                max_port_count: 2,
                port_count: 2,
                max_devices_per_port: 2,
                bootable: true,
                attachments: vec![MediumAttachment {
                    port: 1,
                    device: 0,
                    device_type: DeviceType::Dvd,
                    medium: Some((
                        s("/usr/share/virtualbox/VBoxGuestAdditions.iso"),
                        s("12345678-1234-1234-1234-123456789abc"),
                    )),
                    ..Default::default()
                }],
            },
            StorageController {
                name: s("SATA Controller"),
                controller_type: StorageControllerType::IntelAhci,
                instance: 0,
                max_port_count: 30,
                port_count: 1,
                max_devices_per_port: 1,
                bootable: true,
                attachments: vec![MediumAttachment {
                    port: 0,
                    device: 0,
                    device_type: DeviceType::HardDisk,
                    medium: Some((format!("{dir}/box-disk001.vmdk"), s("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"))),
                    ..Default::default()
                }],
            },
        ],
        nics: {
            let mut v = vec![
                Nic {
                    enabled: true,
                    mac: s("080027A1B2C3"),
                    attachment: NicAttachment::Nat(NatEngine {
                        rules: vec![NatRule::from_redirect("ssh,1,127.0.0.1,2222,,22").unwrap()],
                        localhost_reachable: true,
                        ..Default::default()
                    }),
                    cable_connected: true,
                    ..Default::default()
                },
                Nic {
                    enabled: true,
                    mac: s("080027D4E5F6"),
                    attachment: NicAttachment::HostOnly(s("vboxnet0")),
                    cable_connected: true,
                    ..Default::default()
                },
            ];
            v.resize(8, Nic::default());
            v
        },
        uarts: {
            let mut v = vec![Uart {
                enabled: true,
                io_address: 0x3f8,
                irq: 4,
                path: s("2023"),
                server: true,
                mode: PortMode::Tcp,
                uart_type: UartType::U16550A,
            }];
            v.resize(4, Uart::default());
            v
        },
        lpts: vec![Lpt::default(), Lpt::default()],
        session_name: Some(s("headless")),
        shared_folders: vec![SharedFolder {
            name: s("vagrant"),
            host_path: s("/home/u/project"),
            writable: true,
            auto_mount: true,
            ..Default::default()
        }],
        recording: Recording {
            screens: vec![RecordingScreen {
                video: true,
                filename: s("/vm/screen0.webm"),
                options: s("vc_enabled=true,ac_enabled=false"),
                width: 1024,
                height: 768,
                rate_kbps: 512,
                fps: 25,
                ..Default::default()
            }],
            ..Default::default()
        },
        description: s("Box \"base\" C:\\box"),
        snapshots: Some(Snapshots {
            root: Snapshot {
                name: s("base"),
                uuid: s(SNAP1),
                description: String::new(),
                children: vec![Snapshot {
                    name: s("provisioned"),
                    uuid: s(SNAP2),
                    description: s("after ansible"),
                    children: vec![],
                }],
            },
            current_uuid: Some(s(SNAP2)),
        }),
        console: Some(ConsoleInfo {
            video_mode: Some(VideoMode {
                width: 720,
                height: 400,
                bpp: 0,
                x_origin: 0,
                y_origin: 0,
                status: GuestMonitorStatus::Enabled,
            }),
            vrde_port: -1,
            guest: Some(GuestInfo {
                os_type_id: s("Ubuntu_64"),
                additions_run_level: Some(2),
                additions_version: Some((s("7.0.14"), 161_095)),
                facilities: vec![
                    Facility {
                        name: s("VirtualBox Base Driver"),
                        status: FacilityStatus::Active,
                        last_updated_ms: 1_700_000_001_000,
                    },
                    Facility {
                        name: s("Seamless Mode"),
                        status: FacilityStatus::Inactive,
                        last_updated_ms: 1_700_000_001_000,
                    },
                ],
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn human_vm() -> VmInfo {
    let mut vm = base_vm();
    if let PlatformSettings::X86(x) = &mut vm.platform {
        x.large_pages = false;
        x.cpuid_overrides = vec![CpuIdLeaf {
            leaf: 0x8000_0001,
            sub_leaf: 0,
            eax: 0x306a9,
            ebx: 0x210_0800,
            ecx: 0x7fba_e3bf,
            edx: 0xbfeb_fbff,
        }];
    }
    vm.time_offset_ms = -1500;
    vm.state = MachineState::PoweredOff;
    vm.console = None;
    vm.session_name = None;
    let sata = &mut vm.storage_controllers[1].attachments[0];
    sata.hot_pluggable = true;
    sata.non_rotational = true;
    vm.nics[1].adapter_type = NicType::Virtio;
    vm.nics[1].line_speed = 1_000_000;
    vm.nics[1].promisc = PromiscPolicy::AllowAll;
    vm.nics[1].bandwidth_group = s("net1");
    vm.pointing_hid = PointingHid::UsbTablet;
    vm.uarts[0] = Uart {
        enabled: true,
        io_address: 0x3f8,
        irq: 4,
        path: s("/tmp/serial.log"),
        server: false,
        mode: PortMode::RawFile,
        uart_type: UartType::U16550A,
    };
    vm.lpts[0] = Lpt { enabled: true, io_base: 0x378, irq: 7, path: s("/dev/lp0") };
    vm.audio = Audio {
        enabled: true,
        driver: AudioDriver::Pulse,
        controller: AudioController::Ac97,
        codec: AudioCodec::Stac9700,
        enabled_out: true,
        enabled_in: false,
    };
    vm.clipboard_mode = TransferMode::Bidirectional;
    vm.vrde = Vrde {
        enabled: true,
        ports: s("5900"),
        properties: vec![(s("TCP/Ports"), s("5900")), (s("TCP/Address"), String::new())],
        ..Default::default()
    };
    vm.usb_ohci = true;
    vm.usb_xhci = true;
    vm.usb_filters = vec![UsbFilter {
        active: true,
        name: s("stick"),
        vendor_id: s("0781"),
        remote: s("0"),
        masked_interfaces: 3,
        ..Default::default()
    }];
    vm.bandwidth_groups =
        vec![BandwidthGroup { name: s("net1"), kind: BandwidthGroupType::Network, max_bytes_per_sec: 12_500_000 }];
    vm.shared_folders[0].auto_mount_point = s("/vagrant");
    vm.shared_folders.push(SharedFolder {
        name: s("data"),
        host_path: s("/srv/data"),
        symlink_policy: SymlinkPolicy::AllowedInShareSubtree,
        ..Default::default()
    });
    vm.recording.screens.clear();
    vm.description = s("Vagrant box\nsecond line");
    vm.snapshots.as_mut().unwrap().root.children[0].description = s("after\nansible");
    vm
}

#[test]
fn showvminfo_machinereadable_golden() {
    let mut out = Rendered::default();
    show_vm_info(&mut out, &base_vm(), VmInfoDetails::MachineReadable);
    for (i, (a, b)) in out.stdout.lines().zip(GOLDEN_MR.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(out.stdout, GOLDEN_MR);
    assert!(out.stderr.is_empty());
}

#[test]
fn showvminfo_human_golden() {
    let mut out = Rendered::default();
    show_vm_info(&mut out, &human_vm(), VmInfoDetails::Full);
    for (i, (a, b)) in out.stdout.lines().zip(GOLDEN_HUMAN.lines()).enumerate() {
        assert_eq!(a, b, "line {}", i + 1);
    }
    assert_eq!(out.stdout, GOLDEN_HUMAN);
    // VMINFO_NONE (snapshot showvminfo) leaves the description out.
    let mut none = Rendered::default();
    show_vm_info(&mut none, &human_vm(), VmInfoDetails::None);
    assert_eq!(none.stdout, GOLDEN_HUMAN.replace("Description:\nVagrant box\nsecond line\n", ""));
}

#[test]
fn showvminfo_inaccessible() {
    let vm = InaccessibleVm {
        uuid: s(U),
        config_file: s("/x/y.vbox"),
        encryption: None,
        access_error: Some(s("VBoxManage: error: Could not find file\n")),
    };
    let mut out = Rendered::default();
    show_inaccessible_vm(&mut out, &vm, VmInfoDetails::Standard);
    assert_eq!(
        out.stdout,
        format!(
            "Name:            <inaccessible!>\nUUID:            {U}\nConfig file:     /x/y.vbox\nEncryption:     disabled\nAccess error details:\n\n"
        )
    );
    assert_eq!(out.stderr, "VBoxManage: error: Could not find file\n");
    let mut mr = Rendered::default();
    show_inaccessible_vm(&mut mr, &vm, VmInfoDetails::MachineReadable);
    assert_eq!(mr.stdout, format!("name=\"<inaccessible>\"\nUUID=\"{U}\"\n"));
}

#[test]
fn showvminfo_nic_variants_machinereadable() {
    let mut vm = base_vm();
    vm.nics = vec![
        Nic { enabled: true, mac: s("A"), attachment: NicAttachment::Bridged(s("eth0")), ..Default::default() },
        Nic { enabled: true, mac: s("B"), attachment: NicAttachment::Internal(s("intnet")), ..Default::default() },
        Nic {
            enabled: true,
            mac: s("C"),
            attachment: NicAttachment::NatNetwork(s("NatNetwork")),
            ..Default::default()
        },
        Nic {
            enabled: true,
            mac: s("D"),
            attachment: NicAttachment::Generic { driver: s("UDPTunnel"), properties: vec![] },
            ..Default::default()
        },
    ];
    let mut out = Rendered::default();
    show_vm_info(&mut out, &vm, VmInfoDetails::MachineReadable);
    let o = out.stdout;
    assert!(o.contains("bridgeadapter1=\"eth0\"\nmacaddress1=\"A\"\ncableconnected1=\"off\"\nnic1=\"bridged\"\nnictype1=\"82540EM\"\nnicspeed1=\"0\"\n"));
    assert!(o.contains("intnet2=\"intnet\"\n"));
    assert!(o.contains("nic2=\"intnet\"\n"));
    assert!(o.contains("nat-network3=\"NatNetwork\"\n"));
    assert!(o.contains("nic3=\"natnetwork\"\n"));
    assert!(o.contains("generic4=\"UDPTunnel\"\n"));
    assert!(o.contains("nic4=\"Generic\"\n"));
}

#[test]
fn state_names() {
    assert_eq!(MachineState::PoweredOff.name(true), "poweroff");
    assert_eq!(MachineState::PoweredOff.name(false), "powered off");
    assert_eq!(MachineState::Stuck.name(true), "gurumeditation");
    assert_eq!(MachineState::AbortedSaved.name(true), "aborted-saved");
    assert_eq!(MachineState::Snapshotting.name(false), "offline snapshotting");
    assert_eq!(MachineState::Null.name(true), "unknown");
}

#[test]
fn snapshot_list_shares_the_tree() {
    let root = base_vm().snapshots.unwrap().root;
    let mut out = String::new();
    snapshot::show_snapshots(&mut out, &root, Some(SNAP2), false);
    assert_eq!(
        out,
        format!(
            "   Name: base (UUID: {SNAP1})\n      Name: provisioned (UUID: {SNAP2}) *\n      Description: after ansible\n"
        )
    );
}

// ---------------------------------------------------------------------------
// list formatters

#[test]
fn list_vms_compact_long_sorted_running() {
    let mut b = base_vm();
    b.name = s("b");
    b.uuid = s("u-b");
    let mut a = base_vm();
    a.name = s("a");
    a.uuid = s("u-a");
    a.state = MachineState::PoweredOff;
    let vms = vec![
        VmEntry::Accessible(Box::new(b)),
        VmEntry::Inaccessible(InaccessibleVm { uuid: s("u-x"), ..Default::default() }),
        VmEntry::Accessible(Box::new(a)),
    ];
    let mut out = Rendered::default();
    list_vms(&mut out, &vms, false, false);
    assert_eq!(out.stdout, "\"b\" {u-b}\n\"<inaccessible>\" {u-x}\n\"a\" {u-a}\n");
    let mut out = Rendered::default();
    list_vms(&mut out, &vms, false, true);
    assert_eq!(out.stdout, "\"<inaccessible>\" {u-x}\n\"a\" {u-a}\n\"b\" {u-b}\n");
    let mut out = Rendered::default();
    list_running_vms(&mut out, &vms, false);
    assert_eq!(out.stdout, "\"b\" {u-b}\n");
    let mut out = Rendered::default();
    list_running_vms(&mut out, &vms, true);
    assert!(out.stdout.starts_with("Name:                        b\nEncryption:                  disabled\n"));
    assert!(out.stdout.ends_with("Description:\nBox \"base\" C:\\box\n* Snapshots:\n   Name: base (UUID: 11111111-2222-3333-4444-555555555555)\n      Name: provisioned (UUID: 66666666-7777-8888-9999-000000000000) *\n      Description: after ansible\n* Guest:\nConfigured memory balloon:   0MB\n\n"));
}

#[test]
fn list_hostonlyifs_and_bridgedifs() {
    let mut out = String::new();
    list_network_interfaces(
        &mut out,
        &[
            HostNetworkInterface {
                name: s("vboxnet0"),
                guid: s("786f6276-656e-4074-8000-0a0027000000"),
                ip_address: s("192.168.56.1"),
                network_mask: s("255.255.255.0"),
                ipv6_address: s("fe80::800:27ff:fe00:0"),
                ipv6_prefix_length: 64,
                hardware_address: s("0a:00:27:00:00:00"),
                status: HostIfStatus::Up,
                network_name: s("HostInterfaceNetworking-vboxnet0"),
                ..Default::default()
            },
            HostNetworkInterface {
                name: s("wlp2s0"),
                guid: s("00000000-0000-0000-0000-000000000001"),
                dhcp_enabled: true,
                wireless: true,
                medium_type: HostIfMediumType::Unknown,
                status: HostIfStatus::Down,
                network_name: s("HostInterfaceNetworking-wlp2s0"),
                ..Default::default()
            },
        ],
    );
    assert_eq!(
        out,
        "Name:            vboxnet0
GUID:            786f6276-656e-4074-8000-0a0027000000
DHCP:            Disabled
IPAddress:       192.168.56.1
NetworkMask:     255.255.255.0
IPV6Address:     fe80::800:27ff:fe00:0
IPV6NetworkMaskPrefixLength: 64
HardwareAddress: 0a:00:27:00:00:00
MediumType:      Ethernet
Wireless:        No
Status:          Up
VBoxNetworkName: HostInterfaceNetworking-vboxnet0

Name:            wlp2s0
GUID:            00000000-0000-0000-0000-000000000001
DHCP:            Enabled
IPAddress:       
NetworkMask:     
IPV6Address:     
IPV6NetworkMaskPrefixLength: 0
HardwareAddress: 
MediumType:      Unknown
Wireless:        Yes
Status:          Down
VBoxNetworkName: HostInterfaceNetworking-wlp2s0

"
    );
}

#[test]
fn list_hostonlynets_natnets_intnets_groups() {
    let mut out = String::new();
    list_host_only_networks(
        &mut out,
        &[HostOnlyNetwork {
            name: s("HostNet"),
            id: s("u1"),
            enabled: true,
            network_mask: s("255.255.255.0"),
            lower_ip: s("192.168.60.2"),
            upper_ip: s("192.168.60.254"),
        }],
    );
    assert_eq!(
        out,
        "Name:            HostNet\nGUID:            u1\n\nState:           Enabled\nNetworkMask:     255.255.255.0\nLowerIP:         192.168.60.2\nUpperIP:         192.168.60.254\nVBoxNetworkName: hostonly-HostNet\n\n"
    );

    let nets = [
        NatNetwork {
            name: s("z"),
            network: s("10.0.2.0/24"),
            gateway: s("10.0.2.1"),
            need_dhcp_server: true,
            ..Default::default()
        },
        NatNetwork {
            name: s("a"),
            enabled: true,
            network: s("10.0.3.0/24"),
            gateway: s("10.0.3.1"),
            ipv6_prefix: s("fd17:625c:f037:3::/64"),
            port_forward_rules4: vec![s("ssh:tcp:[]:2222:[10.0.3.4]:22")],
            ..Default::default()
        },
    ];
    let mut out = String::new();
    list_nat_networks(&mut out, &nets, false, true);
    assert_eq!(
        out,
        "Name:         a\nNetwork:      10.0.3.0/24\nGateway:      10.0.3.1\nDHCP Server:  No\nIPv6:         No\nIPv6 Prefix:  fd17:625c:f037:3::/64\nIPv6 Default: No\n\nName:         z\nNetwork:      10.0.2.0/24\nGateway:      10.0.2.1\nDHCP Server:  Yes\nIPv6:         No\nIPv6 Prefix:  \nIPv6 Default: No\n\n"
    );
    let mut out = String::new();
    list_nat_networks(&mut out, &nets[1..], true, false);
    assert_eq!(
        out,
        "Name:         a\nEnabled:      Yes\nNetwork:      10.0.3.0/24\nGateway:      10.0.3.1\nDHCP Server:  No\nIPv6:         No\nIPv6 Prefix:  fd17:625c:f037:3::/64\nIPv6 Default: No\nPort-forwarding (ipv4)\n        ssh:tcp:[]:2222:[10.0.3.4]:22\n\n"
    );

    let mut out = String::new();
    list_internal_networks(&mut out, &[s("intnet")]);
    list_groups(&mut out, &[s("/"), s("/web")]);
    assert_eq!(out, "Name:        intnet\n\"/\"\n\"/web\"\n");
}

#[test]
fn list_dhcpservers_output() {
    let srv = DhcpServer {
        network_name: s("HostInterfaceNetworking-vboxnet0"),
        ip_address: s("192.168.56.100"),
        lower_ip: s("192.168.56.101"),
        upper_ip: s("192.168.56.254"),
        network_mask: s("255.255.255.0"),
        enabled: true,
        global: DhcpConfig { options: vec![(1, DhcpOptionEncoding::Normal, s("255.255.255.0"))], ..Default::default() },
        groups: vec![],
        individuals: vec![DhcpIndividual {
            scope: DhcpIndividualScope::MachineNic { machine_id: s("u1"), slot: 0, mac: s("080027000001") },
            fixed_address: s("192.168.56.10"),
            config: DhcpConfig { default_lease_time: 600, forced_options: vec![3, 6], ..Default::default() },
        }],
    };
    let mut out = String::new();
    list_dhcp_servers(&mut out, &[srv.clone(), DhcpServer { network_name: s("n2"), ..Default::default() }]);
    assert_eq!(
        out,
        "NetworkName:    HostInterfaceNetworking-vboxnet0
Dhcpd IP:       192.168.56.100
LowerIPAddress: 192.168.56.101
UpperIPAddress: 192.168.56.254
NetworkMask:    255.255.255.0
Enabled:        Yes
Global Configuration:
    minLeaseTime:     default
    defaultLeaseTime: default
    maxLeaseTime:     default
    Forced options:   None
    Suppressed opts.: None
        1/legacy: 255.255.255.0
Groups:               None
Individual Config:    VM NIC: u1 slot 0, MAC 080027000001
    Fixed Address:    192.168.56.10
    minLeaseTime:     default
    defaultLeaseTime: 600 sec
    maxLeaseTime:     default
    Forced options:   3, 6
    Suppressed opts.: None
    DHCP options:     None

NetworkName:    n2
Dhcpd IP:       
LowerIPAddress: 
UpperIPAddress: 
NetworkMask:    
Enabled:        No
Global Configuration:
    minLeaseTime:     default
    defaultLeaseTime: default
    maxLeaseTime:     default
    Forced options:   None
    Suppressed opts.: None
    DHCP options:     None
Groups:               None
Individual Configs:   None
"
    );
}

#[test]
fn list_extpacks_ostypes_media() {
    let mut out = String::new();
    list_ext_packs(
        &mut out,
        &[ExtPack {
            name: s("Oracle VirtualBox Extension Pack"),
            description: s(
                "USB 2.0 and USB 3.0 Host Controller, Host Webcam, VirtualBox RDP, PXE ROM, Disk Encryption, NVMe.",
            ),
            version: s("7.0.14"),
            revision: 161_095,
            vrde_module: s("VBoxVRDP"),
            usable: true,
            ..Default::default()
        }],
    );
    assert_eq!(
        out,
        "Extension Packs: 1
Pack no. 0:   Oracle VirtualBox Extension Pack
Version:        7.0.14
Revision:       161095
Edition:        
Description:    USB 2.0 and USB 3.0 Host Controller, Host Webcam, VirtualBox RDP, PXE ROM, Disk Encryption, NVMe.
VRDE Module:    VBoxVRDP
Crypto Module:  
Usable:         true
Why unusable:   
"
    );

    let types = [
        OsType {
            id: s("Ubuntu_64"),
            description: s("Ubuntu (64-bit)"),
            family_id: s("Linux"),
            family_description: s("Linux"),
            subtype: s("Ubuntu"),
            arch: Some(PlatformArch::X86),
            is_64bit: true,
        },
        OsType {
            id: s("Debian_arm64"),
            description: s("Debian (ARM 64-bit)"),
            family_id: s("Linux"),
            family_description: s("Linux"),
            subtype: String::new(),
            arch: Some(PlatformArch::Arm),
            is_64bit: true,
        },
    ];
    let mut out = String::new();
    list_os_types(&mut out, &types, false, true, None);
    assert_eq!(
        out,
        "Supported guest OS types:\n\nID / Description: Debian_arm64 -- Debian (ARM 64-bit)\nFamily:           Linux (Linux)\nArchitecture:     ARMv8 (64-bit)\n\nID / Description: Ubuntu_64 -- Ubuntu (64-bit)\nFamily:           Linux / Ubuntu (Linux)\nArchitecture:     x86 (64-bit)\n\n"
    );
    let mut out = String::new();
    list_os_types(&mut out, &types, true, false, Some(PlatformArch::X86));
    assert_eq!(
        out,
        "Supported guest OS types (filtered):\n\nID:               Ubuntu_64\nDescription:      Ubuntu (64-bit)\nFamily ID:        Linux\nFamily Desc:      Linux\nOS Subtype:       Ubuntu\nArchitecture:     x86\n64 bit:           true\n\n"
    );

    let tree = vec![MediumNode {
        uuid: s("p"),
        medium: s("parent"),
        children: vec![MediumNode { uuid: s("c"), medium: s("child"), children: vec![] }],
    }];
    let mut out = String::new();
    list_media(&mut out, &tree, Some(HDD_BASE_PARENT), &mut |o: &mut String, m: &String, parent: Option<&str>| {
        o.push_str(&format!("{m} <- {}\n", parent.unwrap_or("-")));
    });
    assert_eq!(out, "parent <- base\n\nchild <- p\n\n");
}

#[test]
fn list_systemproperties_head_and_platforms() {
    let plat = PlatformProperties {
        serial_port_count: 4,
        parallel_port_count: 2,
        max_boot_position: 4,
        chipsets: vec![ChipsetProperties {
            chipset: Chipset::Piix3,
            max_network_adapters: 8,
            max_ide: 1,
            max_sata: 1,
            max_scsi: 1,
            max_sas: 1,
            max_nvme: 1,
            max_virtio_scsi: 1,
            max_floppy: 1,
        }],
        ..Default::default()
    };
    let sp = SystemProperties {
        api_version: s("7_2"),
        min_guest_ram: 4,
        max_guest_ram: 2_097_152,
        info_vd_size: 2_199_022_206_976,
        default_machine_folder: s("/home/u/VirtualBox VMs"),
        default_hard_disk_format: s("VDI"),
        default_audio_driver: AudioDriver::Pulse,
        language_id: Some(s("C")),
        host_platform: plat.clone(),
        platforms: vec![(PlatformArch::X86, plat)],
        ..Default::default()
    };
    let mut out = String::new();
    list_system_properties(&mut out, &sp);
    assert!(out.starts_with("API version:                     7_2\nMinimum guest RAM size:          4 Megabytes\nMaximum guest RAM size:          2097152 Megabytes\n"));
    assert!(out.contains("Virtual disk limit (info):       2199022206976 Bytes\nDefault machine folder:          /home/u/VirtualBox VMs\nRaw-mode Supported:              no\nExclusive HW virtualization use: off\nDefault hard disk format:        VDI\n"));
    assert!(out.contains("Default audio driver:            PulseAudio\n"));
    assert!(out.contains("Proxy Mode:                      System\nProxy URL:                       \nUser language:                   C\nHost platform properties:\nMaximum Serial Port count:              4\n"));
    assert!(out.contains("Maximum SATA Device per port:          0\n"));
    assert!(out.contains("Supported chipsets:                     PIIX3\nPIIX3 chipset properties:\nMaximum PIIX3 Network Adapter count:   8\n"));
    assert!(out.contains("Maximum PIIX3 Floppy Controllers:1\n\nSupported platform architectures: x86\n\nx86 platform properties:\nMaximum Serial Port count:              4\n"));
}

#[test]
fn list_misc_kinds() {
    let mut out = String::new();
    list_host_drive_media(&mut out, &[HostDriveMedium { uuid: s("u"), location: s("/dev/sr0") }]);
    assert_eq!(out, "UUID:         u\nName:         /dev/sr0\n\n");

    let mut out = String::new();
    list_usb_host(&mut out, &[]);
    list_usb_filters(&mut out, &[]);
    assert_eq!(out, "Host USB Devices:\n\n<none>\n\nGlobal USB Device Filters:\n\n<none>\n\n");

    let mut out = String::new();
    list_usb_host(
        &mut out,
        &[HostUsbDevice {
            id: s("u"),
            vendor_id: 0x046d,
            product_id: 0xc52b,
            revision: 0x1211,
            port: 2,
            version: 2,
            speed: UsbSpeed::Full,
            device_info: vec![s("Logitech")],
            address: s("sysfs:/sys/devices//1-2"),
            state: UsbDeviceState::Busy,
            ..Default::default()
        }],
    );
    assert_eq!(
        out,
        "Host USB Devices:\n\nUUID:               u\nVendorId:           0x046d (046D)\nProductId:          0xc52b (C52B)\nRevision:           18.17 (1817)\nPort:               2\nUSB version/speed:  2/Full\nManufacturer:       Logitech\nProduct:            Logitech\nAddress:            sysfs:/sys/devices//1-2\nCurrent State:      Busy\n\n"
    );

    let mut out = String::new();
    list_cpu_profiles(
        &mut out,
        &[
            CpuProfile { name: s("Intel 80486"), full_name: s("Intel 80486DX2"), architecture: CpuArchitecture::X86 },
            CpuProfile {
                name: s("AMD Ryzen 7 1800X"),
                full_name: s("AMD Ryzen 7 1800X Eight-Core"),
                architecture: CpuArchitecture::Amd64,
            },
        ],
        false,
        true,
    );
    assert_eq!(out, "#0: AMD Ryzen 7 1800X [AMD64]\n#1: Intel 80486 [x86]\n");

    let mut out = String::new();
    list_execution_engines(
        &mut out,
        &[ArchExecutionEngines {
            architecture: CpuArchitecture::Amd64,
            supported: vec![ExecutionEngine::Default, ExecutionEngine::HwVirt],
        }],
    );
    assert_eq!(out, "CPU Architecture: AMD64\n  #00: Default\n  #01: HwVirt\n");

    let mut out = String::new();
    list_cloud_profiles(
        &mut out,
        &[CloudProfile { name: s("p"), provider_id: s("g"), properties: vec![(s("a"), s("1")), (s("b"), s("2"))] }],
        true,
    );
    assert_eq!(out, "Name:          p\nProvider GUID: g\nProperty:      a=1\n               b=2\n\n");

    let mut out = String::new();
    list_hdd_backends(
        &mut out,
        &[HddBackend {
            id: s("VDI"),
            name: s("VDI"),
            capabilities: 0x1ff,
            extensions: vec![(s("vdi"), DeviceType::HardDisk)],
            properties: vec![],
        }],
    );
    assert_eq!(
        out,
        "Supported hard disk backends:\n\nBackend 0: id='VDI' description='VDI' capabilities=0x01ff extensions='vdi (HardDisk)' properties=()\n"
    );

    let mut out = String::new();
    list_host_info(
        &mut out,
        &HostInfo {
            utc_time_ms: 1_700_000_000_000,
            processor_count: 1,
            processor_online_count: 1,
            processors: vec![(3400, s("Intel(R) Core(TM) i7"))],
            memory_size_mb: 32_000,
            operating_system: s("Linux"),
            os_version: s("6.8.0"),
            hw_virt_ex: true,
            ..Default::default()
        },
    );
    assert!(out.starts_with("Host Information:\n\nHost time: 2023-11-14T22:13:20.000000000Z\nProcessor online count: 1\nProcessor count: 1\n"));
    assert!(out.contains("Processor supports HW virtualization: yes\nProcessor supports PAE: no\n"));
    assert!(out.ends_with("Processor#0 speed: 3400 MHz\nProcessor#0 description: Intel(R) Core(TM) i7\nMemory size: 32000 MByte\nMemory available: 0 MByte\nOperating system: Linux\nOperating system version: 6.8.0\n"));
}

#[test]
fn list_hostdrives_mbr() {
    let mut out = String::new();
    list_host_drives(
        &mut out,
        &[
            HostDrive {
                path: s("/dev/sda"),
                model: s("Samsung SSD"),
                details: HostDriveDetails::Readable {
                    uuid: s("00000000-0000-0000-0000-000000000000"),
                    size: 500_107_862_016,
                    sector_size: 512,
                    scheme: PartitioningType::Mbr,
                    partitions: vec![HostDrivePartition {
                        number: 1,
                        type_mbr: 0x83,
                        size: 536_870_912,
                        start: 1_048_576,
                        start_cylinder: 0,
                        start_head: 32,
                        start_sector: 33,
                        end_cylinder: 1023,
                        end_head: 254,
                        end_sector: 63,
                        active: true,
                        type_name: Some(s("Linux")),
                        ..Default::default()
                    }],
                },
            },
            HostDrive { path: s("/dev/sdb"), model: String::new(), details: HostDriveDetails::AccessDenied },
        ],
        false,
    );
    assert_eq!(
        out,
        "Drive:       /dev/sda
Model:       \"Samsung SSD\"
Size:        465.7GiB
Sector Size: 512 bytes
Scheme:      MBR
Partitions:                   First         Last
##  Type  Size      Start     Cyl/Head/Sec  Cyl/Head/Sec Active
 1   83   512.0MiB    1.0MiB     0/ 32/33   1023/254/63   yes   Linux

Drive:       /dev/sdb
Model:       unknown/inaccessible
Further disk and partitioning information is not available for drive \"/dev/sdb\". (E_ACCESSDENIED)
"
    );
}
