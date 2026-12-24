// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `modifyvm`: the typed operation list of VBoxManageModifyVM.cpp.
//!
//! The C handler applies each option to the VM as it is parsed, so the result
//! is an ordered list of operations the executor replays in the same order.
//! Index ranges that depend on the VM (NIC count per chipset) and every other
//! check that needs VM state are left to the executor.

mod parse;

use crate::error::{CliError, ExitCode, Piece, Stream};
use crate::help::{HelpCmd, SCOPE_GLOBAL};

pub use parse::parse_modifyvm;

/// A parsed `modifyvm` command line.
#[derive(Clone, Debug, PartialEq)]
pub struct ModifyVm {
    /// VM name or UUID, unresolved.
    pub vm: String,
    /// Operations in command line order.
    pub ops: Vec<ModifyVmOp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareType {
    Bios,
    Efi,
    Efi32,
    Efi64,
    EfiDual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParavirtProvider {
    None,
    Default,
    Legacy,
    Minimal,
    HyperV,
    Kvm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsController {
    Null,
    VBoxVga,
    VmSvga,
    VBoxSvga,
    QemuRamFb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMenuMode {
    Disabled,
    MenuOnly,
    MessageAndMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApicMode {
    Disabled,
    Apic,
    X2Apic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootDevice {
    None,
    Floppy,
    Dvd,
    Disk,
    Net,
}

/// Target of the deprecated `--hda`, `--hdb`, `--hdd` and `--sataport<N>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyDiskSlot {
    /// "IDE Controller" port 0 device 0.
    Hda,
    /// "IDE Controller" port 0 device 1.
    Hdb,
    /// "IDE Controller" port 1 device 1.
    Hdd,
    /// "SATA" port N device 0.
    SataPort(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdeControllerType {
    Piix3,
    Piix4,
    Ich6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScsiType {
    LsiLogic,
    BusLogic,
}

/// Deprecated `--dvd` argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DvdMedium {
    /// `none`: unmount.
    Empty,
    /// `host:<drive>`.
    Host(String),
    /// A medium file or UUID.
    Medium(String),
}

/// Deprecated `--floppy` argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FloppyMedium {
    /// `disabled`: detach the floppy device.
    Disabled,
    /// `none` or `empty`: attach the device if needed, no medium.
    Empty,
    /// `host:<drive>`.
    Host(String),
    /// A medium file or UUID.
    Medium(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NicType {
    Am79C970A,
    Am79C973,
    Am79C960,
    I82540EM,
    I82543GC,
    I82545EM,
    I82583V,
    I82574,
    Virtio,
    Ne1000,
    Ne2000,
    Wd8003,
    Wd8013,
    Elnk2,
    Elnk1,
    UsbNet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromiscPolicy {
    Deny,
    AllowNetwork,
    AllowAll,
}

/// `--nic<N>` value. `None` disables the adapter, every other value enables
/// it (when not already enabled) and sets the attachment type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NicAttachment {
    None,
    Null,
    Nat,
    Bridged,
    Internal,
    HostOnly,
    HostOnlyNetwork,
    Generic,
    NatNetwork,
    Cloud,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NatProtocol {
    Udp,
    Tcp,
}

/// One `--natpf<N>` rule: `name,proto,hostip,hostport,guestip,guestport`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NatPfRule {
    pub name: String,
    pub proto: NatProtocol,
    pub host_ip: String,
    pub host_port: u16,
    pub guest_ip: String,
    pub guest_port: u16,
}

/// `--natsettings<N> mtu,socksnd,sockrcv,tcpsnd,tcprcv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NatSettings {
    pub mtu: u32,
    pub sock_snd: u32,
    pub sock_rcv: u32,
    pub tcp_snd: u32,
    pub tcp_rcv: u32,
}

/// NATAliasMode bits.
pub const NAT_ALIAS_LOG: u32 = 0x1;
pub const NAT_ALIAS_PROXY_ONLY: u32 = 0x2;
pub const NAT_ALIAS_USE_SAME_PORTS: u32 = 0x4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointingHid {
    Ps2Mouse,
    UsbMouse,
    UsbTablet,
    UsbMultiTouch,
    UsbMultiTouchScreenPlusPad,
    None,
}

impl PointingHid {
    /// Setting this type makes the C code add an OHCI controller when the VM
    /// has neither OHCI nor xHCI.
    pub fn needs_usb(self) -> bool {
        matches!(
            self,
            PointingHid::UsbMouse | PointingHid::UsbTablet | PointingHid::UsbMultiTouch | PointingHid::UsbMultiTouchScreenPlusPad
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardHid {
    Ps2,
    Usb,
    None,
}

impl KeyboardHid {
    /// Same USB controller rule as [`PointingHid::needs_usb`]; the C code
    /// applies it for `none` too.
    pub fn needs_usb(self) -> bool {
        matches!(self, KeyboardHid::Usb | KeyboardHid::None)
    }
}

/// `--uartmode<N>` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UartMode {
    Disconnected,
    /// Host pipe, server end.
    Server(String),
    /// Host pipe, client end.
    Client(String),
    TcpServer(String),
    TcpClient(String),
    /// Raw file.
    File(String),
    /// Anything else is a host device path.
    Device(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UartType {
    U16450,
    U16550A,
    U16750,
}

/// `--uart<N>` and `--lpt<N>` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortConfig {
    /// `off` or `disable`.
    Off,
    /// `<iobase> <irq>`. A missing or malformed IRQ is 0, as in the C code.
    On { io_base: u32, irq: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioController {
    Sb16,
    Ac97,
    Hda,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    Sb16,
    Stac9700,
    Ad1980,
    Stac9221,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDriver {
    Null,
    Default,
    Oss,
    Alsa,
    Pulse,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VrdeAuthType {
    Null,
    External,
    Guest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chipset {
    Piix3,
    Ich9,
    ArmV8Virtual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IommuType {
    None,
    Amd,
    Intel,
    Automatic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpmType {
    None,
    V1_2,
    V2_0,
    Host,
    Swtpm,
}

/// `--recording-screens` value. List entries are not range checked: the C
/// code checks them against the VM's monitor count and fails with
/// "Invalid list of screens specified\n".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordingScreens {
    All,
    None,
    List(Vec<u32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingScalingMode {
    None,
    NearestNeighbor,
    Bilinear,
    Bicubic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutostopType {
    Disabled,
    SaveState,
    PowerOff,
    AcpiShutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmProcPriority {
    Default,
    Flat,
    Low,
    Normal,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmExecEngine {
    Default,
    HwVirt,
    NativeApi,
    Interpreter,
    Recompiler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestDebugProvider {
    None,
    Native,
    Gdb,
    Kd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestDebugIoProvider {
    None,
    Tcp,
    Udp,
    Ipc,
}

/// Platform an operation is limited to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    X86,
    Arm,
    /// Handled by both platform handlers (`--nested-hw-virt`).
    Any,
}

/// One `modifyvm` operation. NIC, serial and parallel indexes are 1-based as
/// typed. `Option<String>` fields use `None` where the C code maps `none` or
/// `default` to an empty value.
#[derive(Clone, Debug, PartialEq)]
pub enum ModifyVmOp {
    /// Text VBoxManage writes to stderr verbatim at this point (deprecation
    /// warnings).
    Warning(String),
    Name(String),
    Groups(Vec<String>),
    Description(String),
    OsType(String),
    /// Icon file path; the C client reads it (at most 256 KiB) itself.
    IconFile(String),
    Memory(u32),
    PageFusion(bool),
    Vram(u32),
    Firmware(FirmwareType),
    Acpi(bool),
    IoApic(bool),
    CpuIdPortabilityLevel(u32),
    ParavirtProvider(ParavirtProvider),
    ParavirtDebug(String),
    Cpus(u32),
    CpuHotPlug(bool),
    CpuProfile(String),
    PlugCpu(u32),
    UnplugCpu(u32),
    CpuExecutionCap(u32),
    RtcUseUtc(bool),
    GraphicsController(GraphicsController),
    MonitorCount(u32),
    Accelerate3d(bool),
    FirmwareLogoFadeIn(bool),
    FirmwareLogoFadeOut(bool),
    FirmwareLogoDisplayTime(u32),
    FirmwareLogoImagePath(String),
    FirmwareBootMenu(BootMenuMode),
    FirmwareApic(ApicMode),
    FirmwareSystemTimeOffset(i64),
    FirmwarePxeDebug(bool),
    SystemUuidLe(bool),
    FirmwareAutoSerialNumGen(bool),
    /// Position 1 to 4.
    Boot { position: u32, device: BootDevice },
    /// `None` detaches.
    LegacyDisk { slot: LegacyDiskSlot, medium: Option<String> },
    IdeController(IdeControllerType),
    /// Applied only when greater than zero.
    SataPortCount(u32),
    Sata(bool),
    /// `None` detaches from "LsiLogic", falling back to "BusLogic".
    ScsiPort { port: u32, medium: Option<String> },
    ScsiType(ScsiType),
    Scsi(bool),
    DvdPassthrough(bool),
    Dvd(DvdMedium),
    Floppy(FloppyMedium),
    NicTraceFile { nic: u32, file: String },
    NicTrace { nic: u32, enabled: bool },
    NicProperty { nic: u32, name: String, value: String },
    NicType { nic: u32, nic_type: NicType },
    NicSpeed { nic: u32, kbps: u32 },
    /// 0 (lowest, default) to 4.
    NicBootPriority { nic: u32, priority: u32 },
    NicPromisc { nic: u32, policy: PromiscPolicy },
    NicBandwidthGroup { nic: u32, group: Option<String> },
    Nic { nic: u32, attachment: NicAttachment },
    CableConnected { nic: u32, connected: bool },
    BridgeAdapter { nic: u32, adapter: Option<String> },
    CloudNetwork { nic: u32, network: Option<String> },
    HostOnlyAdapter { nic: u32, adapter: Option<String> },
    HostOnlyNetwork { nic: u32, network: Option<String> },
    IntNet { nic: u32, network: Option<String> },
    NicGenericDriver { nic: u32, driver: String },
    NatNetwork { nic: u32, network: String },
    /// Empty network means `default`.
    NatNet { nic: u32, network: String },
    NatBindIp { nic: u32, ip: String },
    NatSettings { nic: u32, settings: NatSettings },
    NatPfAdd { nic: u32, rule: NatPfRule },
    NatPfDelete { nic: u32, name: String },
    /// NAT_ALIAS_* bits. The C code skips the NIC count check here.
    NatAliasMode { nic: u32, mode: u32 },
    NatTftpPrefix { nic: u32, prefix: String },
    NatTftpFile { nic: u32, file: String },
    NatTftpServer { nic: u32, server: String },
    NatDnsPassDomain { nic: u32, enabled: bool },
    NatDnsProxy { nic: u32, enabled: bool },
    NatDnsHostResolver { nic: u32, enabled: bool },
    NatLocalhostReachable { nic: u32, enabled: bool },
    NatForwardBroadcast { nic: u32, enabled: bool },
    NatEnableTftp { nic: u32, enabled: bool },
    /// `None` is `auto`: generate a new address.
    MacAddress { nic: u32, mac: Option<String> },
    Mouse(PointingHid),
    Keyboard(KeyboardHid),
    UartMode { port: u32, mode: UartMode },
    UartType { port: u32, uart_type: UartType },
    Uart { port: u32, config: PortConfig },
    LptMode { port: u32, path: String },
    Lpt { port: u32, config: PortConfig },
    GuestMemoryBalloon(u32),
    AudioController(AudioController),
    AudioCodec(AudioCodec),
    AudioDriver(AudioDriver),
    AudioEnabled(bool),
    AudioIn(bool),
    AudioOut(bool),
    ClipboardMode(ClipboardMode),
    ClipboardFileTransfers(bool),
    DragAndDrop(DndMode),
    VrdeProperty { name: String, value: String },
    /// Value of the "TCP/Ports" property (`default` is "0").
    VrdePort(String),
    VrdeAddress(String),
    VrdeAuthType(VrdeAuthType),
    VrdeAuthLibrary(Option<String>),
    VrdeMultiCon(bool),
    VrdeReuseCon(bool),
    VrdeVideoChannel(bool),
    VrdeVideoChannelQuality(String),
    VrdeExtPack(Option<String>),
    Vrde(bool),
    /// Renames every USB controller named `from`; none found is an error
    /// ("Invalid --usbrename parameters, nothing renamed", exit 1).
    UsbRename { from: String, to: String },
    UsbXhci(bool),
    UsbEhci(bool),
    UsbOhci(bool),
    SnapshotFolder(Option<String>),
    TeleporterEnabled(bool),
    TeleporterPort(u32),
    TeleporterAddress(String),
    TeleporterPassword(String),
    /// Password file path; the C client reads it (readPasswordFile).
    TeleporterPasswordFile(String),
    TracingEnabled(bool),
    TracingConfig(String),
    TracingAllowVmAccess(bool),
    HardwareUuid(String),
    IoCache(bool),
    IoCacheSize(u32),
    /// Selecting ICH9 also enables the I/O APIC when off, printing
    /// "*** I/O APIC must be enabled for ICH9, enabling. ***\n" to stderr.
    Chipset(Chipset),
    Iommu(IommuType),
    TpmType(TpmType),
    TpmLocation(String),
    Recording(bool),
    RecordingScreens(RecordingScreens),
    /// Absolute path, resolved against the client's working directory, or
    /// empty to clear.
    RecordingFile(String),
    RecordingVideoResolution { width: u32, height: u32 },
    RecordingVideoRate(u32),
    RecordingVideoFps(u32),
    RecordingVideoScalingMode(RecordingScalingMode),
    RecordingMaxTime(u32),
    RecordingMaxSize(u32),
    RecordingOptions(String),
    AutostartEnabled(bool),
    AutostartDelay(u32),
    AutostopType(AutostopType),
    /// Host and guest PCI addresses as `(domain << 16) | (bus << 8) | (dev << 3) | fn`.
    PciAttach { host: u32, guest: u32 },
    PciDetach { host: u32 },
    UsbCardReader(bool),
    /// Empty means `default`.
    DefaultFrontend(String),
    VmProcessPriority(VmProcPriority),
    VmExecutionEngine(VmExecEngine),
    /// Extra data "VBoxInternal/Devices/VMMDev/0/Config/TestingEnabled", "1" or "".
    TestingEnabled(bool),
    /// Extra data ".../TestingMMIO", "1" or "".
    TestingMmio(bool),
    /// Extra data ".../TestingCfgDword<index>" set to the decimal value.
    TestingCfgDword { index: u32, value: u32 },
    GuestDebugProvider(GuestDebugProvider),
    GuestDebugIoProvider(GuestDebugIoProvider),
    GuestDebugAddress(String),
    GuestDebugPort(u32),
    NestedHwVirt(bool),
    X86Apic(bool),
    /// `subleaf` is u32::MAX when not given. `legacy` is the old `--cpuidremove`.
    X86CpuIdRemove { leaf: u32, subleaf: u32, legacy: bool },
    X86CpuIdRemoveAll,
    X86Hpet(bool),
    X86HwVirtEx(bool),
    X86IbpbOnVmEntry(bool),
    X86IbpbOnVmExit(bool),
    X86L1dFlushOnSched(bool),
    X86L1dFlushOnVmEntry(bool),
    X86LargePages(bool),
    X86LongMode(bool),
    X86MdsClearOnSched(bool),
    X86MdsClearOnVmEntry(bool),
    X86NestedPaging(bool),
    X86Pae(bool),
    /// `subleaf` is u32::MAX when not given; regs are eax, ebx, ecx, edx.
    X86CpuIdSet { leaf: u32, subleaf: u32, regs: [u32; 4] },
    X86SpecCtrl(bool),
    X86TripleFaultReset(bool),
    X86VirtVmsaveVmload(bool),
    X86VtxUx(bool),
    X86VtxVpid(bool),
    X86X2Apic(bool),
    ArmGicIts(bool),
}

impl ModifyVmOp {
    /// The platform a platform-specific operation needs; `None` for the rest.
    pub fn platform(&self) -> Option<Platform> {
        use ModifyVmOp::*;
        match self {
            NestedHwVirt(_) => Some(Platform::Any),
            ArmGicIts(_) => Some(Platform::Arm),
            X86Apic(_) | X86CpuIdRemove { .. } | X86CpuIdRemoveAll | X86Hpet(_) | X86HwVirtEx(_)
            | X86IbpbOnVmEntry(_) | X86IbpbOnVmExit(_) | X86L1dFlushOnSched(_) | X86L1dFlushOnVmEntry(_)
            | X86LargePages(_) | X86LongMode(_) | X86MdsClearOnSched(_) | X86MdsClearOnVmEntry(_)
            | X86NestedPaging(_) | X86Pae(_) | X86CpuIdSet { .. } | X86SpecCtrl(_) | X86TripleFaultReset(_)
            | X86VirtVmsaveVmload(_) | X86VtxUx(_) | X86VtxVpid(_) | X86X2Apic(_) => Some(Platform::X86),
            _ => None,
        }
    }

    /// The MODIFYVM_XXX option id of a platform-specific operation, as the
    /// C code prints it in "Invalid option case N".
    pub fn option_case(&self) -> Option<i32> {
        use ModifyVmOp::*;
        Some(match self {
            NestedHwVirt(_) => 1166,
            X86Apic(_) => 1167,
            X86CpuIdRemove { legacy: false, .. } => 1168,
            X86CpuIdRemove { legacy: true, .. } => 1169,
            X86CpuIdRemoveAll => 1170,
            X86Hpet(_) => 1171,
            X86HwVirtEx(_) => 1172,
            X86IbpbOnVmEntry(_) => 1173,
            X86IbpbOnVmExit(_) => 1174,
            X86L1dFlushOnSched(_) => 1175,
            X86L1dFlushOnVmEntry(_) => 1176,
            X86LargePages(_) => 1177,
            X86LongMode(_) => 1178,
            X86MdsClearOnSched(_) => 1179,
            X86MdsClearOnVmEntry(_) => 1180,
            X86NestedPaging(_) => 1181,
            X86Pae(_) => 1182,
            X86CpuIdSet { .. } => 1183,
            X86SpecCtrl(_) => 1184,
            X86TripleFaultReset(_) => 1185,
            X86VirtVmsaveVmload(_) => 1186,
            X86VtxUx(_) => 1187,
            X86VtxVpid(_) => 1188,
            X86X2Apic(_) => 1189,
            ArmGicIts(_) => 1190,
            _ => return None,
        })
    }

    /// What VBoxManage prints when the VM's platform does not handle this
    /// operation: errorGetOpt with the option id, exit 1.
    pub fn platform_mismatch_error(&self) -> Option<CliError> {
        let case = self.option_case()?;
        Some(CliError::new(ExitCode::Failure).push(
            Stream::Stderr,
            Piece::GetOptError { msg: format!("Invalid option case {case}"), cmd: HelpCmd::Modifyvm, scope: SCOPE_GLOBAL },
        ))
    }
}

/// parseNum: the message VBoxManage prints for a NIC index outside
/// `1..=max_nics`. The C code then skips the option and carries on.
pub fn invalid_nic_message(nic: u32, max_nics: u32) -> Option<String> {
    if nic >= 1 && nic <= max_nics { None } else { Some(format!("Invalid NIC number {nic}")) }
}
