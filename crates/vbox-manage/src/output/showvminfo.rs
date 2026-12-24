// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! showVMInfo: the `showvminfo` report in its human (`VMINFO_STANDARD`,
//! `VMINFO_FULL`, `VMINFO_NONE`), compact (`list vms`) and machine readable
//! forms, plus the enum spellings and time formats it shares with `list`.
//!
//! The caller fills [`VmInfo`] from the machine's settings and, for a running
//! VM, [`ConsoleInfo`]. `Option` and empty values mark lines VBoxManage skips.

use std::fmt::Write;

use super::mr;
use super::snapshot::{self, Snapshot};
use crate::error::Rendered;

/// VMINFO_DETAILS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VmInfoDetails {
    /// `snapshot showvminfo`: human output without the description.
    None,
    /// `list vms`: `"name" {uuid}`.
    Compact,
    #[default]
    Standard,
    /// `--details`; prints the same as [`VmInfoDetails::Standard`].
    Full,
    MachineReadable,
}

// ---------------------------------------------------------------------------
// Number and time formatting helpers shared with `list`.

/// IPRT `%#0<width>x`: the `0x` prefix counts toward the width and is always
/// printed, even for zero.
pub fn hex_special(v: u64, width: usize) -> String {
    format!("0x{:0w$x}", v, w = width.saturating_sub(2))
}

/// IPRT `%'lld`: digits grouped by three with a space.
pub fn thousands(v: i64) -> String {
    let digits = v.unsigned_abs().to_string();
    let mut s = String::new();
    if v < 0 {
        s.push('-');
    }
    let n = digits.len();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i).is_multiple_of(3) {
            s.push(' ');
        }
        s.push(c);
    }
    s
}

/// An exploded UTC time (RTTIME).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exploded {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub nanosecond: u32,
}

/// RTTimeExplode of a millisecond Unix timestamp.
pub fn explode_ms(ms: i64) -> Exploded {
    let secs = ms.div_euclid(1000);
    let msr = ms.rem_euclid(1000) as u32;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    Exploded {
        year,
        month,
        day,
        hour: sod / 3600,
        minute: sod / 60 % 60,
        second: sod % 60,
        nanosecond: msr * 1_000_000,
    }
}

/// RTTimeSpecToString of a millisecond timestamp:
/// `2024-01-02T03:04:05.123000000Z`.
pub fn time_spec_to_string(ms: i64) -> String {
    let t = explode_ms(ms);
    format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}Z", t.year, t.month, t.day, t.hour, t.minute, t.second, t.nanosecond)
}

/// makeTimeStr: `2024/01/02 03:04:05 UTC`.
pub fn make_time_str(ms: i64) -> String {
    let t = explode_ms(ms);
    format!("{:04}/{:02}/{:02} {:02}:{:02}:{:02} UTC", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// Strips carriage returns from a `showvminfo --log` chunk before printing.
pub fn log_chunk_for_output(chunk: &[u8]) -> Vec<u8> {
    chunk.iter().copied().filter(|&b| b != b'\r').collect()
}

// ---------------------------------------------------------------------------
// Enumerations.

/// MachineState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MachineState {
    Null,
    #[default]
    PoweredOff,
    Saved,
    Teleported,
    Aborted,
    AbortedSaved,
    Running,
    Paused,
    Stuck,
    Teleporting,
    LiveSnapshotting,
    Starting,
    Stopping,
    Saving,
    Restoring,
    TeleportingPausedVm,
    TeleportingIn,
    DeletingSnapshotOnline,
    DeletingSnapshotPaused,
    OnlineSnapshotting,
    RestoringSnapshot,
    DeletingSnapshot,
    SettingUp,
    Snapshotting,
}

impl MachineState {
    /// machineStateToName: short (machine readable) or long form.
    pub fn name(self, short: bool) -> &'static str {
        use MachineState::*;
        let (s, l) = match self {
            PoweredOff => ("poweroff", "powered off"),
            Saved => ("saved", "saved"),
            Teleported => ("teleported", "teleported"),
            Aborted => ("aborted", "aborted"),
            AbortedSaved => ("aborted-saved", "aborted-saved"),
            Running => ("running", "running"),
            Paused => ("paused", "paused"),
            Stuck => ("gurumeditation", "guru meditation"),
            Teleporting => ("teleporting", "teleporting"),
            LiveSnapshotting => ("livesnapshotting", "live snapshotting"),
            Starting => ("starting", "starting"),
            Stopping => ("stopping", "stopping"),
            Saving => ("saving", "saving"),
            Restoring => ("restoring", "restoring"),
            TeleportingPausedVm => ("teleportingpausedvm", "teleporting paused vm"),
            TeleportingIn => ("teleportingin", "teleporting (incoming)"),
            DeletingSnapshotOnline => ("deletingsnapshotlive", "deleting snapshot live"),
            DeletingSnapshotPaused => ("deletingsnapshotlivepaused", "deleting snapshot live paused"),
            OnlineSnapshotting => ("onlinesnapshotting", "online snapshotting"),
            RestoringSnapshot => ("restoringsnapshot", "restoring snapshot"),
            DeletingSnapshot => ("deletingsnapshot", "deleting snapshot"),
            SettingUp => ("settingup", "setting up"),
            Snapshotting => ("snapshotting", "offline snapshotting"),
            Null => ("unknown", "unknown"),
        };
        if short { s } else { l }
    }

    /// The states `list runningvms` shows.
    pub fn is_listed_as_running(self) -> bool {
        matches!(
            self,
            MachineState::Running
                | MachineState::Teleporting
                | MachineState::LiveSnapshotting
                | MachineState::Paused
                | MachineState::TeleportingPausedVm
        )
    }
}

/// ChipsetType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chipset {
    Null,
    #[default]
    Piix3,
    Ich9,
    ArmV8Virtual,
}

impl Chipset {
    fn info_name(self) -> &'static str {
        match self {
            Chipset::Null => "invalid",
            Chipset::Piix3 => "piix3",
            Chipset::Ich9 => "ich9",
            Chipset::ArmV8Virtual => "armv8virtual",
        }
    }
}

/// FirmwareType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Firmware {
    #[default]
    Bios,
    Efi,
    Efi32,
    Efi64,
    EfiDual,
}

impl Firmware {
    fn name(self) -> &'static str {
        match self {
            Firmware::Bios => "BIOS",
            Firmware::Efi => "EFI",
            Firmware::Efi32 => "EFI32",
            Firmware::Efi64 => "EFI64",
            Firmware::EfiDual => "EFIDUAL",
        }
    }
    fn is_efi(self) -> bool {
        self != Firmware::Bios
    }
}

/// FirmwareBootMenuMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BootMenu {
    Disabled,
    MenuOnly,
    #[default]
    MessageAndMenu,
}

/// DeviceType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceType {
    #[default]
    Null,
    Floppy,
    Dvd,
    HardDisk,
    Network,
    Usb,
    SharedFolder,
    Graphics3D,
    End,
}

/// APICMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApicMode {
    Disabled,
    #[default]
    Apic,
    X2Apic,
}

/// IommuType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Iommu {
    #[default]
    None,
    Automatic,
    Amd,
    Intel,
}

/// ParavirtProvider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paravirt {
    None,
    #[default]
    Default,
    Legacy,
    Minimal,
    HyperV,
    Kvm,
}

impl Paravirt {
    fn name(self, mr: bool) -> &'static str {
        let (m, h) = match self {
            Paravirt::None => ("none", "None"),
            Paravirt::Default => ("default", "Default"),
            Paravirt::Legacy => ("legacy", "Legacy"),
            Paravirt::Minimal => ("minimal", "Minimal"),
            Paravirt::HyperV => ("hyperv", "HyperV"),
            Paravirt::Kvm => ("kvm", "KVM"),
        };
        if mr { m } else { h }
    }
}

/// GraphicsControllerType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsController {
    Null,
    VBoxVga,
    #[default]
    VmSvga,
    VBoxSvga,
    QemuRamFb,
}

/// VMProcPriority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VmProcPriority {
    #[default]
    Default,
    Flat,
    Low,
    Normal,
    High,
}

/// StorageControllerType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StorageControllerType {
    Null,
    LsiLogic,
    LsiLogicSas,
    BusLogic,
    #[default]
    IntelAhci,
    Piix3,
    Piix4,
    Ich6,
    I82078,
    Usb,
    NVMe,
    VirtioScsi,
}

impl StorageControllerType {
    fn name(self) -> &'static str {
        use StorageControllerType::*;
        match self {
            LsiLogic => "LsiLogic",
            LsiLogicSas => "LsiLogicSas",
            BusLogic => "BusLogic",
            IntelAhci => "IntelAhci",
            Piix3 => "PIIX3",
            Piix4 => "PIIX4",
            Ich6 => "ICH6",
            I82078 => "I82078",
            Usb => "USB",
            NVMe => "NVMe",
            VirtioScsi => "VirtioSCSI",
            Null => "unknown",
        }
    }
}

/// NetworkAdapterType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NicType {
    Null,
    Am79C970A,
    Am79C973,
    Am79C960,
    #[default]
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

impl NicType {
    fn name(self) -> &'static str {
        use NicType::*;
        match self {
            Am79C970A => "Am79C970A",
            Am79C973 => "Am79C973",
            Am79C960 => "Am79C960",
            I82540EM => "82540EM",
            I82543GC => "82543GC",
            I82545EM => "82545EM",
            I82583V => "82583V",
            I82574 => "82574",
            Virtio => "virtio",
            Ne1000 => "NE1000",
            Ne2000 => "NE2000",
            Wd8003 => "WD8003",
            Wd8013 => "WD8013",
            Elnk2 => "3C503",
            Elnk1 => "3C501",
            UsbNet => "usbnet",
            Null => "unknown",
        }
    }
}

/// NetworkAdapterPromiscModePolicy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PromiscPolicy {
    #[default]
    Deny,
    AllowNetwork,
    AllowAll,
}

impl PromiscPolicy {
    fn name(self) -> &'static str {
        match self {
            PromiscPolicy::Deny => "deny",
            PromiscPolicy::AllowNetwork => "allow-vms",
            PromiscPolicy::AllowAll => "allow-all",
        }
    }
}

/// NATProtocol as found in a redirect rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NatProtocol {
    Udp,
    #[default]
    Tcp,
    /// Any other number.
    Unknown,
}

/// One INATEngine redirect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NatRule {
    pub name: String,
    pub protocol: NatProtocol,
    pub host_ip: String,
    pub host_port: String,
    pub guest_ip: String,
    pub guest_port: String,
}

impl NatRule {
    /// Splits an INATEngine redirect (`name,proto,hostip,hostport,guestip,guestport`
    /// with a numeric protocol) the way showVMInfo does; `None` for the rules it skips.
    pub fn from_redirect(s: &str) -> Option<NatRule> {
        let mut parts = s.splitn(6, ',');
        let name = parts.next()?.to_string();
        let proto = parts.next()?;
        let host_ip = parts.next()?.to_string();
        let host_port = parts.next()?.to_string();
        let guest_ip = parts.next()?.to_string();
        let guest_port = parts.next()?.to_string();
        let protocol = match crate::values::rt_str_to_u32(proto) {
            0 => NatProtocol::Udp,
            1 => NatProtocol::Tcp,
            _ => NatProtocol::Unknown,
        };
        Some(NatRule { name, protocol, host_ip, host_port, guest_ip, guest_port })
    }
}

/// The NAT engine of a NAT attached adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NatEngine {
    pub network: String,
    pub rules: Vec<NatRule>,
    pub mtu: u32,
    pub sock_snd: u32,
    pub sock_rcv: u32,
    pub tcp_wnd_snd: u32,
    pub tcp_wnd_rcv: u32,
    pub localhost_reachable: bool,
    pub forward_broadcast: bool,
    pub enable_tftp: bool,
}

/// NetworkAttachmentType with its target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NicAttachment {
    #[default]
    Null,
    Nat(NatEngine),
    Bridged(String),
    Internal(String),
    HostOnly(String),
    Generic {
        driver: String,
        properties: Vec<(String, String)>,
    },
    NatNetwork(String),
    HostOnlyNetwork(String),
    Cloud(String),
    Unknown,
}

/// One network adapter slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nic {
    pub enabled: bool,
    pub mac: String,
    pub attachment: NicAttachment,
    pub cable_connected: bool,
    pub promisc: PromiscPolicy,
    pub trace_enabled: bool,
    pub trace_file: String,
    pub adapter_type: NicType,
    /// Kbps.
    pub line_speed: u32,
    pub boot_priority: u32,
    pub bandwidth_group: String,
}

/// PointingHIDType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointingHid {
    None,
    #[default]
    Ps2Mouse,
    UsbMouse,
    UsbTablet,
    ComboMouse,
    UsbMultiTouch,
    Unknown,
}

/// KeyboardHIDType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardHid {
    None,
    #[default]
    Ps2Keyboard,
    UsbKeyboard,
    ComboKeyboard,
    Unknown,
}

/// PortMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PortMode {
    #[default]
    Disconnected,
    RawFile,
    Tcp,
    HostPipe,
    HostDevice,
}

/// UartType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UartType {
    #[default]
    U16450,
    U16550A,
    U16750,
}

/// One serial port slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uart {
    pub enabled: bool,
    pub io_address: u32,
    pub irq: u32,
    pub path: String,
    pub server: bool,
    pub mode: PortMode,
    pub uart_type: UartType,
}

/// One parallel port slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lpt {
    pub enabled: bool,
    pub io_base: u32,
    pub irq: u32,
    pub path: String,
}

/// AudioDriverType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioDriver {
    #[default]
    Default,
    Null,
    Oss,
    Alsa,
    Pulse,
    WinMm,
    DirectSound,
    Was,
    CoreAudio,
    SolAudio,
    Mmpm,
}

impl AudioDriver {
    fn info_name(self, mr: bool) -> &'static str {
        use AudioDriver::*;
        let (m, h) = match self {
            Default => ("default", "Default"),
            Null => ("null", "Null"),
            Oss => ("oss", "OSS"),
            Alsa => ("alsa", "ALSA"),
            Pulse => ("pulse", "PulseAudio"),
            WinMm => ("winmm", "WINMM"),
            DirectSound => ("dsound", "DirectSound"),
            Was => ("was", "Windows Audio Session (WAS)"),
            CoreAudio => ("coreaudio", "CoreAudio"),
            SolAudio => ("solaudio", "SolAudio"),
            Mmpm => ("unknown", "Unknown"),
        };
        if mr { m } else { h }
    }
}

/// AudioControllerType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioController {
    #[default]
    Ac97,
    Sb16,
    Hda,
    Unknown,
}

/// AudioCodecType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioCodec {
    Null,
    Sb16,
    #[default]
    Stac9700,
    Ad1980,
    Stac9221,
}

/// The audio adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Audio {
    pub enabled: bool,
    pub driver: AudioDriver,
    pub controller: AudioController,
    pub codec: AudioCodec,
    pub enabled_out: bool,
    pub enabled_in: bool,
}

/// ClipboardMode and DnDMode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransferMode {
    #[default]
    Disabled,
    HostToGuest,
    GuestToHost,
    Bidirectional,
}

impl TransferMode {
    fn name(self, mr: bool) -> &'static str {
        match self {
            TransferMode::Disabled => "disabled",
            TransferMode::HostToGuest => {
                if mr {
                    "hosttoguest"
                } else {
                    "HostToGuest"
                }
            }
            TransferMode::GuestToHost => {
                if mr {
                    "guesttohost"
                } else {
                    "GuestToHost"
                }
            }
            TransferMode::Bidirectional => {
                if mr {
                    "bidirectional"
                } else {
                    "Bidirectional"
                }
            }
        }
    }
}

/// AuthType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthType {
    #[default]
    Null,
    External,
    Guest,
}

/// The VRDE server settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vrde {
    pub enabled: bool,
    /// The `TCP/Ports` property.
    pub ports: String,
    /// The `TCP/Address` property.
    pub address: String,
    pub allow_multi_connection: bool,
    pub reuse_single_connection: bool,
    /// The raw `VideoChannel/Enabled` property.
    pub video_channel: String,
    /// The `VideoChannel/Quality` property.
    pub video_channel_quality: String,
    pub auth_type: AuthType,
    /// Every VRDE property name with its value, empty when not set.
    pub properties: Vec<(String, String)>,
}

/// GuestMonitorStatus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestMonitorStatus {
    Disabled = 0,
    #[default]
    Enabled = 1,
    Blank = 2,
}

/// Screen 0 of a running VM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoMode {
    pub width: u32,
    pub height: u32,
    pub bpp: u32,
    pub x_origin: i32,
    pub y_origin: i32,
    pub status: GuestMonitorStatus,
}

/// A USB device filter of the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbFilter {
    pub active: bool,
    pub name: String,
    pub vendor_id: String,
    pub product_id: String,
    pub revision: String,
    pub manufacturer: String,
    pub product: String,
    pub remote: String,
    pub serial_number: String,
    pub masked_interfaces: u32,
}

/// An IUSBDevice or IHostUSBDevice as showUsbDevices prints it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// BCD.
    pub revision: u16,
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
    pub address: String,
}

/// A host PCI device passed through to the guest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PciAssignment {
    pub name: String,
    /// PCIBusAddress::asLong form.
    pub host_address: u32,
    pub guest_address: u32,
}

/// BandwidthGroupType.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BandwidthGroupType {
    Null,
    #[default]
    Disk,
    Network,
}

impl BandwidthGroupType {
    fn name(self) -> &'static str {
        match self {
            BandwidthGroupType::Null => "Null",
            BandwidthGroupType::Disk => "Disk",
            BandwidthGroupType::Network => "Network",
        }
    }
}

/// A bandwidth group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BandwidthGroup {
    pub name: String,
    pub kind: BandwidthGroupType,
    pub max_bytes_per_sec: i64,
}

/// SymlinkPolicy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymlinkPolicy {
    #[default]
    None,
    AllowedToAnyTarget,
    AllowedInShareSubtree,
    AllowedToRelativeTargets,
    Forbidden,
}

/// A shared folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharedFolder {
    pub name: String,
    pub host_path: String,
    pub writable: bool,
    pub auto_mount: bool,
    pub auto_mount_point: String,
    pub symlink_policy: SymlinkPolicy,
}

/// The medium (or empty drive) in one controller slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediumAttachment {
    pub port: u32,
    pub device: u32,
    pub device_type: DeviceType,
    /// Location and UUID of the medium; `None` for an empty drive.
    pub medium: Option<(String, String)>,
    pub passthrough: bool,
    pub temp_eject: bool,
    pub is_ejected: bool,
    pub hot_pluggable: bool,
    pub non_rotational: bool,
    pub discard: bool,
}

/// A storage controller and its attachments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageController {
    pub name: String,
    pub controller_type: StorageControllerType,
    pub instance: u32,
    pub max_port_count: u32,
    pub port_count: u32,
    pub max_devices_per_port: u32,
    pub bootable: bool,
    pub attachments: Vec<MediumAttachment>,
}

/// One CPUID override.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuIdLeaf {
    pub leaf: u32,
    pub sub_leaf: u32,
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

/// x86 platform settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct X86Settings {
    pub hpet: bool,
    pub pae: bool,
    pub long_mode: bool,
    pub triple_fault_reset: bool,
    pub apic: bool,
    pub x2apic: bool,
    pub nested_hw_virt: bool,
    pub cpuid_overrides: Vec<CpuIdLeaf>,
    pub hw_virt_ex: bool,
    pub nested_paging: bool,
    pub large_pages: bool,
    pub vtx_vpid: bool,
    pub vtx_ux: bool,
    pub virt_vmsave_vmload: bool,
}

/// Architecture specific settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformSettings {
    X86(X86Settings),
    Arm { gic_its: bool },
}

impl Default for PlatformSettings {
    fn default() -> Self {
        PlatformSettings::X86(X86Settings::default())
    }
}

/// VM encryption settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encryption {
    pub cipher: String,
    pub password_id: String,
}

/// RecordingDestination.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecordingDestination {
    None,
    #[default]
    File,
}

/// One recording screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingScreen {
    pub enabled: bool,
    pub id: u32,
    pub video: bool,
    pub audio: bool,
    pub destination: RecordingDestination,
    pub filename: String,
    pub options: String,
    pub width: u32,
    pub height: u32,
    pub rate_kbps: u32,
    pub fps: u32,
}

/// Recording settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub started: bool,
    pub enabled: bool,
    pub screens: Vec<RecordingScreen>,
}

/// The raw VMMDev testing extra data values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VmmDevTesting {
    pub enabled: String,
    pub mmio: String,
    /// `TestingCfgDword0` to `TestingCfgDword9`; missing entries count as empty.
    pub cfg_dwords: Vec<String>,
}

/// The snapshot tree with the current snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshots {
    pub root: Snapshot,
    pub current_uuid: Option<String>,
}

/// Live VRDE connection data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VrdeServerInfo {
    pub active: bool,
    pub number_of_clients: u32,
    pub begin_time_ms: i64,
    pub end_time_ms: i64,
    pub bytes_sent: i64,
    pub bytes_sent_total: i64,
    pub bytes_received: i64,
    pub bytes_received_total: i64,
    pub user: String,
    pub domain: String,
    pub client_name: String,
    pub client_ip: String,
    pub client_version: u32,
    pub encryption_style: u32,
}

/// AdditionsFacilityStatus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FacilityStatus {
    #[default]
    Inactive = 0,
    Paused = 1,
    PreInit = 20,
    Init = 30,
    Active = 50,
    Terminating = 100,
    Terminated = 101,
    Failed = 800,
    Unknown = 999,
}

impl FacilityStatus {
    /// facilityStateToName.
    pub fn name(self, short: bool) -> &'static str {
        use FacilityStatus::*;
        let (s, l) = match self {
            Inactive => ("inactive", "not active"),
            Paused => ("paused", "paused"),
            PreInit => ("preinit", "pre-initializing"),
            Init => ("init", "initializing"),
            Active => ("active", "active/running"),
            Terminating => ("terminating", "terminating"),
            Terminated => ("terminated", "terminated"),
            Failed => ("failed", "failed"),
            Unknown => ("unknown", "unknown"),
        };
        if short { s } else { l }
    }
}

/// A Guest Additions facility.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facility {
    pub name: String,
    pub status: FacilityStatus,
    pub last_updated_ms: i64,
}

/// IGuest data of a running VM.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestInfo {
    pub os_type_id: String,
    pub additions_run_level: Option<u32>,
    /// Version string and revision; skipped when the version is empty.
    pub additions_version: Option<(String, u32)>,
    pub facilities: Vec<Facility>,
}

/// What a session on a running VM adds (showVMInfo's pConsole).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsoleInfo {
    /// Screen 0, `None` while the VM is not powered up.
    pub video_mode: Option<VideoMode>,
    /// The live VRDE port, -1 when not powered up.
    pub vrde_port: i32,
    pub remote_usb_devices: Vec<UsbDevice>,
    pub attached_usb_devices: Vec<UsbDevice>,
    pub transient_shared_folders: Vec<SharedFolder>,
    pub vrde_server_info: VrdeServerInfo,
    pub guest: Option<GuestInfo>,
}

/// Everything showVMInfo prints about an accessible machine, in output order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VmInfo {
    pub name: String,
    pub encryption: Option<Encryption>,
    pub groups: Vec<String>,
    /// The guest OS type description, or the id when the type is unknown.
    pub os_type: String,
    pub uuid: String,
    pub config_file: String,
    pub snapshot_folder: String,
    pub log_folder: String,
    pub hardware_uuid: String,
    pub memory_mb: u32,
    pub page_fusion: bool,
    pub vram_mb: u32,
    pub cpu_execution_cap: u32,
    pub cpu_profile: String,
    pub chipset: Chipset,
    pub firmware: Firmware,
    pub cpus: u32,
    pub platform: PlatformSettings,
    pub cpuid_portability_level: u32,
    pub boot_menu: BootMenu,
    /// One entry per boot position (MaxBootPosition).
    pub boot_order: Vec<DeviceType>,
    pub acpi: bool,
    pub ioapic: bool,
    pub bios_apic: ApicMode,
    pub time_offset_ms: i64,
    pub nvram_file: String,
    /// Shown for EFI firmware when the UEFI variable store exists.
    pub secure_boot: Option<bool>,
    pub rtc_use_utc: bool,
    pub iommu: Iommu,
    pub paravirt_provider: Paravirt,
    pub effective_paravirt_provider: Paravirt,
    pub paravirt_debug: String,
    pub state: MachineState,
    pub state_change_ms: i64,
    pub state_file: String,
    pub graphics_controller: GraphicsController,
    pub monitor_count: u32,
    pub accelerate_3d: bool,
    pub teleporter_enabled: bool,
    pub teleporter_port: u32,
    pub teleporter_address: String,
    pub teleporter_password: String,
    pub tracing_enabled: bool,
    pub tracing_allow_vm_access: bool,
    pub tracing_config: String,
    pub autostart_enabled: bool,
    pub autostart_delay: u32,
    pub default_frontend: String,
    pub vm_process_priority: VmProcPriority,
    pub storage_controllers: Vec<StorageController>,
    /// One entry per adapter slot (getMaxNics).
    pub nics: Vec<Nic>,
    pub pointing_hid: PointingHid,
    pub keyboard_hid: KeyboardHid,
    /// One entry per serial port slot.
    pub uarts: Vec<Uart>,
    /// One entry per parallel port slot.
    pub lpts: Vec<Lpt>,
    pub audio: Audio,
    pub clipboard_mode: TransferMode,
    pub clipboard_file_transfers: bool,
    pub dnd_mode: TransferMode,
    /// Set when the session state is not unlocked.
    pub session_name: Option<String>,
    pub vrde: Vrde,
    pub usb_ohci: bool,
    pub usb_ehci: bool,
    pub usb_xhci: bool,
    pub usb_filters: Vec<UsbFilter>,
    pub pci_assignments: Vec<PciAssignment>,
    pub bandwidth_groups: Vec<BandwidthGroup>,
    pub global_shared_folders: Vec<SharedFolder>,
    pub shared_folders: Vec<SharedFolder>,
    pub recording: Recording,
    pub description: String,
    pub vmmdev_testing: VmmDevTesting,
    pub snapshots: Option<Snapshots>,
    pub memory_balloon_mb: u32,
    pub console: Option<ConsoleInfo>,
}

/// An inaccessible machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InaccessibleVm {
    pub uuid: String,
    pub config_file: String,
    pub encryption: Option<Encryption>,
    /// GluePrintErrorInfo text of the access error, written to stderr.
    pub access_error: Option<String>,
}

// ---------------------------------------------------------------------------
// Output.

struct W<'a> {
    out: &'a mut String,
    mr: bool,
}

impl W<'_> {
    fn s(&mut self, mkey: &str, hkey: &str, v: &str) {
        if self.mr {
            mr::kv(self.out, mkey, v);
        } else {
            let _ = writeln!(self.out, "{hkey:<28} {v}");
        }
    }
    fn b_ex(&mut self, mkey: &str, hkey: &str, v: bool, t: &str, f: &str) {
        if self.mr {
            mr::kv(self.out, mkey, if v { "on" } else { "off" });
        } else {
            let _ = writeln!(self.out, "{hkey:<28} {}", if v { t } else { f });
        }
    }
    fn b(&mut self, mkey: &str, hkey: &str, v: bool) {
        self.b_ex(mkey, hkey, v, "enabled", "disabled");
    }
    fn u(&mut self, mkey: &str, hkey: &str, v: u32, unit: &str) {
        if self.mr {
            let _ = writeln!(self.out, "{mkey}={v}");
        } else {
            let _ = writeln!(self.out, "{hkey:<28} {v}{unit}");
        }
    }
    fn l64_value(&mut self, mkey: &str, hkey: &str, v: i64, unit: &str) {
        if self.mr {
            let _ = writeln!(self.out, "{mkey}={v}");
        } else {
            let _ = writeln!(self.out, "{hkey:<28} {v}{unit}");
        }
    }
    fn l64_prop(&mut self, mkey: &str, hkey: &str, v: i64, unit: &str) {
        if self.mr {
            let _ = writeln!(self.out, "{mkey}={v}");
        } else {
            let _ = writeln!(self.out, "{hkey:<28} {}{unit}", thousands(v));
        }
    }
    fn raw(&mut self, s: &str) {
        self.out.push_str(s);
    }
}

fn on_off(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

/// showVMInfo for an accessible machine. `out.stderr` stays empty.
pub fn show_vm_info(out: &mut Rendered, vm: &VmInfo, details: VmInfoDetails) {
    show_vm_info_to(&mut out.stdout, vm, details);
}

/// showVMInfo for an accessible machine, stdout only.
pub fn show_vm_info_to(out: &mut String, vm: &VmInfo, details: VmInfoDetails) {
    show_vm_info_with(out, vm, details, vm.console.as_ref());
}

/// showVMInfo with an explicit session console; `list vms --long` passes
/// no session, so it shows no console data even for a running VM.
pub fn show_vm_info_with(out: &mut String, vm: &VmInfo, details: VmInfoDetails, console: Option<&ConsoleInfo>) {
    if details == VmInfoDetails::Compact {
        let _ = writeln!(out, "\"{}\" {{{}}}", vm.name, vm.uuid);
        return;
    }
    let mrd = details == VmInfoDetails::MachineReadable;
    let mut w = W { out, mr: mrd };

    w.s("name", "Name:", &vm.name);
    w.s("encryption", "Encryption:", if vm.encryption.is_some() { "enabled" } else { "disabled" });
    if let Some(e) = &vm.encryption {
        w.s("enc_cipher", "Cipher:", &e.cipher);
        w.s("enc_password_id", "Password ID:", &e.password_id);
    }
    w.s("groups", "Groups:", &vm.groups.join(","));
    let is_x86 = matches!(vm.platform, PlatformSettings::X86(_));
    w.s("platformArchitecture", "Platform Architecture:", if is_x86 { "x86" } else { "ARM" });
    w.s("ostype", "Guest OS:", &vm.os_type);
    w.s("UUID", "UUID:", &vm.uuid);
    w.s("CfgFile", "Config file:", &vm.config_file);
    w.s("SnapFldr", "Snapshot folder:", &vm.snapshot_folder);
    w.s("LogFldr", "Log folder:", &vm.log_folder);
    w.s("hardwareuuid", "Hardware UUID:", &vm.hardware_uuid);
    w.u("memory", "Memory size:", vm.memory_mb, "MB");
    w.b("pagefusion", "Page Fusion:", vm.page_fusion);
    w.u("vram", "VRAM size:", vm.vram_mb, "MB");
    w.u("cpuexecutioncap", "CPU exec cap:", vm.cpu_execution_cap, "%");
    w.s("cpu-profile", "CPUProfile:", &vm.cpu_profile);
    w.s("chipset", "Chipset:", vm.chipset.info_name());
    w.s("firmware", "Firmware:", vm.firmware.name());
    w.u("cpus", "Number of CPUs:", vm.cpus, "");

    match &vm.platform {
        PlatformSettings::X86(x) => {
            w.b("hpet", "HPET:", x.hpet);
            w.b("pae", "PAE:", x.pae);
            w.b("longmode", "Long Mode:", x.long_mode);
            w.b("triplefaultreset", "Triple Fault Reset:", x.triple_fault_reset);
            w.b("apic", "APIC:", x.apic);
            w.b("x2apic", "X2APIC:", x.x2apic);
            w.b("nested-hw-virt", "Nested VT-x/AMD-V:", x.nested_hw_virt);
            if !mrd {
                let _ = write!(w.out, "{:<28} ", "CPUID overrides:");
            }
            for (i, l) in x.cpuid_overrides.iter().enumerate() {
                if mrd {
                    // VBoxManage prints no newline after these.
                    let _ = write!(
                        w.out,
                        "cpuid={:08x},{:08x},{:08x},{:08x},{:08x},{:08x}",
                        l.leaf, l.sub_leaf, l.eax, l.ebx, l.ecx, l.edx
                    );
                } else {
                    if i == 0 {
                        w.raw("Leaf no.      EAX      EBX      ECX      EDX\n");
                    }
                    let _ = writeln!(
                        w.out,
                        "{:<28} {:08x}/{:03x}  {:08x} {:08x} {:08x} {:08x}",
                        "", l.leaf, l.sub_leaf, l.eax, l.ebx, l.ecx, l.edx
                    );
                }
            }
            if x.cpuid_overrides.is_empty() && !mrd {
                w.raw("None\n");
            }
            w.b("hwvirtex", "Hardware Virtualization:", x.hw_virt_ex);
            w.b("nestedpaging", "Nested Paging:", x.nested_paging);
            w.b("largepages", "Large Pages:", x.large_pages);
            w.b("vtxvpid", "VT-x VPID:", x.vtx_vpid);
            w.b("vtxux", "VT-x Unrestricted Exec.:", x.vtx_ux);
            w.b("virtvmsavevmload", "AMD-V Virt. Vmsave/Vmload:", x.virt_vmsave_vmload);
        }
        PlatformSettings::Arm { gic_its } => w.b("gic-its", "GIC ITS:", *gic_its),
    }

    w.u("cpuid-portability-level", "CPUID Portability Level:", vm.cpuid_portability_level, "");
    let boot_menu = match (vm.boot_menu, mrd) {
        (BootMenu::Disabled, _) => "disabled",
        (BootMenu::MenuOnly, true) => "menuonly",
        (BootMenu::MenuOnly, false) => "menu only",
        (BootMenu::MessageAndMenu, true) => "messageandmenu",
        (BootMenu::MessageAndMenu, false) => "message and menu",
    };
    w.s("bootmenu", "Boot menu mode:", boot_menu);
    for (i, d) in vm.boot_order.iter().enumerate() {
        let (m, h) = match d {
            DeviceType::Floppy => ("floppy", "Floppy"),
            DeviceType::Dvd => ("dvd", "DVD"),
            DeviceType::HardDisk => ("disk", "HardDisk"),
            DeviceType::Network => ("net", "Network"),
            DeviceType::Usb => ("usb", "USB"),
            DeviceType::SharedFolder => ("sharedfolder", "Shared Folder"),
            _ => ("none", "Not Assigned"),
        };
        w.s(&format!("boot{}", i + 1), &format!("Boot Device {}:", i + 1), if mrd { m } else { h });
    }
    w.b("acpi", "ACPI:", vm.acpi);
    w.b("ioapic", "IOAPIC:", vm.ioapic);
    let apic = match (vm.bios_apic, mrd) {
        (ApicMode::Disabled, _) => "disabled",
        (ApicMode::Apic, true) => "apic",
        (ApicMode::Apic, false) => "APIC",
        (ApicMode::X2Apic, true) => "x2apic",
        (ApicMode::X2Apic, false) => "x2APIC",
    };
    w.s("biosapic", "BIOS APIC mode:", apic);
    w.l64_prop("biossystemtimeoffset", "Time offset:", vm.time_offset_ms, "ms");
    if !vm.nvram_file.is_empty() {
        w.s("NvramFile", "BIOS NVRAM File:", &vm.nvram_file);
    }
    if vm.firmware.is_efi()
        && let Some(sb) = vm.secure_boot
    {
        w.b("SecureBoot", "UEFI Secure Boot:", sb);
    }
    w.b_ex("rtcuseutc", "RTC:", vm.rtc_use_utc, "UTC", "local time");
    let iommu = match (vm.iommu, mrd) {
        (Iommu::None, true) => "none",
        (Iommu::None, false) => "None",
        (Iommu::Automatic, true) => "automatic",
        (Iommu::Automatic, false) => "Automatic",
        (Iommu::Amd, true) => "amd",
        (Iommu::Amd, false) => "AMD",
        (Iommu::Intel, true) => "intel",
        (Iommu::Intel, false) => "Intel",
    };
    w.s("iommu", "IOMMU:", iommu);
    w.s("paravirtprovider", "Paravirt. Provider:", vm.paravirt_provider.name(mrd));
    w.s("effparavirtprovider", "Effective Paravirt. Prov.:", vm.effective_paravirt_provider.name(mrd));
    if !vm.paravirt_debug.is_empty() {
        w.s("paravirtdebug", "Paravirt. Debug:", &vm.paravirt_debug);
    }

    let state = vm.state.name(mrd);
    let since = time_spec_to_string(vm.state_change_ms);
    if mrd {
        let _ = writeln!(w.out, "VMState=\"{state}\"");
        let _ = writeln!(w.out, "VMStateChangeTime=\"{since}\"");
        if !vm.state_file.is_empty() {
            let _ = writeln!(w.out, "VMStateFile=\"{}\"", vm.state_file);
        }
    } else {
        let _ = writeln!(w.out, "{:<28} {state} (since {since})", "State:");
    }

    let gc = match (vm.graphics_controller, mrd) {
        (GraphicsController::Null, true) => "null",
        (GraphicsController::Null, false) => "Null",
        (GraphicsController::VBoxVga, true) => "vboxvga",
        (GraphicsController::VBoxVga, false) => "VBoxVGA",
        (GraphicsController::VmSvga, true) => "vmsvga",
        (GraphicsController::VmSvga, false) => "VMSVGA",
        (GraphicsController::VBoxSvga, true) => "vboxsvga",
        (GraphicsController::VBoxSvga, false) => "VBoxSVGA",
        (GraphicsController::QemuRamFb, true) => "qemuramfb",
        (GraphicsController::QemuRamFb, false) => "QemuRamFB",
    };
    if mrd {
        let _ = writeln!(w.out, "graphicscontroller=\"{gc}\"");
    } else {
        let _ = writeln!(w.out, "{:<28} {gc}", "Graphics Controller:");
    }
    w.u("monitorcount", "Monitor count:", vm.monitor_count, "");
    w.b("accelerate3d", "3D Acceleration:", vm.accelerate_3d);
    w.b("teleporterenabled", "Teleporter Enabled:", vm.teleporter_enabled);
    w.u("teleporterport", "Teleporter Port:", vm.teleporter_port, "");
    w.s("teleporteraddress", "Teleporter Address:", &vm.teleporter_address);
    w.s("teleporterpassword", "Teleporter Password:", &vm.teleporter_password);
    w.b("tracing-enabled", "Tracing Enabled:", vm.tracing_enabled);
    w.b("tracing-allow-vm-access", "Allow Tracing to Access VM:", vm.tracing_allow_vm_access);
    w.s("tracing-config", "Tracing Configuration:", &vm.tracing_config);
    w.b("autostart-enabled", "Autostart Enabled:", vm.autostart_enabled);
    w.u("autostart-delay", "Autostart Delay:", vm.autostart_delay, "");
    w.s("defaultfrontend", "Default Frontend:", &vm.default_frontend);
    let prio = match vm.vm_process_priority {
        VmProcPriority::Default => "default",
        VmProcPriority::Flat => "flat",
        VmProcPriority::Low => "low",
        VmProcPriority::Normal => "normal",
        VmProcPriority::High => "high",
    };
    w.s("vmprocpriority", "VM process priority:", prio);

    storage(&mut w, &vm.storage_controllers);
    for (i, nic) in vm.nics.iter().enumerate() {
        show_nic(&mut w, i as u32 + 1, nic);
    }

    let hid = match vm.pointing_hid {
        PointingHid::None => ("none", "None"),
        PointingHid::Ps2Mouse => ("ps2mouse", "PS/2 Mouse"),
        PointingHid::UsbMouse => ("usbmouse", "USB Mouse"),
        PointingHid::UsbTablet => ("usbtablet", "USB Tablet"),
        PointingHid::ComboMouse => ("combomouse", "USB Tablet and PS/2 Mouse"),
        PointingHid::UsbMultiTouch => ("usbmultitouch", "USB Multi-Touch"),
        PointingHid::Unknown => ("unknown", "Unknown"),
    };
    w.s("hidpointing", "Pointing Device:", if mrd { hid.0 } else { hid.1 });
    let kbd = match vm.keyboard_hid {
        KeyboardHid::None => ("none", "None"),
        KeyboardHid::Ps2Keyboard => ("ps2kbd", "PS/2 Keyboard"),
        KeyboardHid::UsbKeyboard => ("usbkbd", "USB Keyboard"),
        KeyboardHid::ComboKeyboard => ("combokbd", "USB and PS/2 Keyboard"),
        KeyboardHid::Unknown => ("unknown", "Unknown"),
    };
    w.s("hidkeyboard", "Keyboard Device:", if mrd { kbd.0 } else { kbd.1 });

    for (i, u) in vm.uarts.iter().enumerate() {
        show_uart(&mut w, i + 1, u);
    }
    for (i, l) in vm.lpts.iter().enumerate() {
        let n = i + 1;
        let nm = if mrd { format!("lpt{n}") } else { format!("LPT {n}:") };
        if !l.enabled {
            if mrd {
                let _ = writeln!(w.out, "{nm}=\"off\"");
            } else {
                let _ = writeln!(w.out, "{nm:<28} disabled");
            }
        } else if mrd {
            let _ = writeln!(w.out, "{nm}=\"{},{}\"", hex_special(l.io_base.into(), 6), l.irq as i32);
            let _ = writeln!(w.out, "lptmode{n}=\"{}\"", l.path);
        } else {
            let _ = writeln!(
                w.out,
                "{nm:<28} I/O base: {}, IRQ: {}, attached to device '{}'",
                hex_special(l.io_base.into(), 6),
                l.irq as i32,
                l.path
            );
        }
    }

    show_audio(&mut w, &vm.audio);
    w.s("clipboard", "Clipboard Mode:", vm.clipboard_mode.name(mrd));
    w.b("clipboard_file_transfers", "Clipboard file transfers:", vm.clipboard_file_transfers);
    w.s("draganddrop", "Drag and drop Mode:", vm.dnd_mode.name(mrd));
    if let Some(s) = &vm.session_name
        && !s.is_empty()
    {
        w.s("SessionName", "Session name:", s);
    }

    if let Some(c) = console
        && let Some(v) = &c.video_mode
    {
        if mrd {
            let _ = writeln!(
                w.out,
                "VideoMode=\"{},{},{}\"@{},{} {}",
                v.width as i32, v.height as i32, v.bpp as i32, v.x_origin, v.y_origin, v.status as i32
            );
        } else {
            let st = match v.status {
                GuestMonitorStatus::Blank => "blank",
                GuestMonitorStatus::Enabled => "enabled",
                GuestMonitorStatus::Disabled => "disabled",
            };
            let _ = writeln!(
                w.out,
                "{:<28} {}x{}x{} at {},{} {st}",
                "Video mode:", v.width as i32, v.height as i32, v.bpp as i32, v.x_origin, v.y_origin
            );
        }
    }

    show_vrde(&mut w, &vm.vrde, console);

    w.b("usb", "OHCI USB:", vm.usb_ohci);
    w.b("ehci", "EHCI USB:", vm.usb_ehci);
    w.b("xhci", "xHCI USB:", vm.usb_xhci);
    if !vm.usb_filters.is_empty() {
        if !mrd {
            w.raw("USB Device Filters:\n");
        }
        for (i, f) in vm.usb_filters.iter().enumerate() {
            let n = i + 1;
            if !mrd {
                w.s("index", "Index:", &i.to_string());
            }
            w.b_ex(&format!("USBFilterActive{n}"), "  Active:", f.active, "yes", "no");
            w.s(&format!("USBFilterName{n}"), "  Name:", &f.name);
            w.s(&format!("USBFilterVendorId{n}"), "  VendorId:", &f.vendor_id);
            w.s(&format!("USBFilterProductId{n}"), "  ProductId:", &f.product_id);
            w.s(&format!("USBFilterRevision{n}"), "  Revision:", &f.revision);
            w.s(&format!("USBFilterManufacturer{n}"), "  Manufacturer:", &f.manufacturer);
            w.s(&format!("USBFilterProduct{n}"), "  Product:", &f.product);
            w.s(&format!("USBFilterRemote{n}"), "  Remote:", &f.remote);
            w.s(&format!("USBFilterSerialNumber{n}"), "  Serial Number:", &f.serial_number);
            if !mrd && f.masked_interfaces != 0 {
                let _ = writeln!(w.out, "{:<28} {}", "Masked Interfaces:", hex_special(f.masked_interfaces.into(), 10));
            }
        }
    } else if !mrd {
        let _ = writeln!(w.out, "{:<28} <none>", "USB Device Filters:");
    }
    if let Some(c) = console {
        show_usb_devices(&mut w, &c.remote_usb_devices, "USBRemote", "Available remote USB devices:");
        show_usb_devices(&mut w, &c.attached_usb_devices, "USBAttach", "Currently attached USB devices:");
    }

    if !vm.pci_assignments.is_empty() && !mrd {
        w.raw("\nAttached physical PCI devices:\n\n");
    }
    for a in &vm.pci_assignments {
        let h = pci_address(a.host_address);
        let g = pci_address(a.guest_address);
        if mrd {
            let _ = writeln!(w.out, "AttachedHostPCI={h},{g}");
        } else {
            let _ = writeln!(w.out, "   Host device {} at {h} attached as {g}", a.name);
        }
    }
    if !vm.pci_assignments.is_empty() && !mrd {
        w.raw("\n");
    }

    if !mrd {
        let _ = write!(w.out, "{:<28} ", "Bandwidth groups:");
    }
    show_bandwidth_groups(w.out, &vm.bandwidth_groups, mrd);

    if !mrd {
        let _ = write!(w.out, "{:<28} ", "Shared folders:");
    }
    let mut count = 0usize;
    for (i, f) in vm.global_shared_folders.iter().enumerate() {
        show_shared_folder(&mut w, f, "global mapping", "GlobalMapping", i + 1, count == 0);
        count += 1;
    }
    for (i, f) in vm.shared_folders.iter().enumerate() {
        show_shared_folder(&mut w, f, "machine mapping", "MachineMapping", i + 1, count == 0);
        count += 1;
    }
    if let Some(c) = console {
        for (i, f) in c.transient_shared_folders.iter().enumerate() {
            show_shared_folder(&mut w, f, "transient mapping", "TransientMapping", i + 1, count == 0);
            count += 1;
        }
    }
    if !mrd {
        w.raw(if count == 0 { "<none>\n" } else { "\n" });
    }

    if let Some(c) = console {
        show_vrde_info(&mut w, &c.vrde_server_info);
    }

    show_recording(&mut w, &vm.recording);

    if matches!(details, VmInfoDetails::Standard | VmInfoDetails::Full | VmInfoDetails::MachineReadable)
        && !vm.description.is_empty()
    {
        if mrd {
            mr::kv(w.out, "description", &vm.description);
        } else {
            let _ = writeln!(w.out, "Description:\n{}", vm.description);
        }
    }

    if !mrd {
        show_vmmdev_testing(w.out, &vm.vmmdev_testing);
    }

    if let Some(s) = &vm.snapshots {
        if !mrd {
            w.raw("* Snapshots:\n");
        }
        snapshot::show_snapshots(w.out, &s.root, s.current_uuid.as_deref(), mrd);
    }

    if !mrd {
        w.raw("* Guest:\n");
    }
    w.u("GuestMemoryBalloon", "Configured memory balloon:", vm.memory_balloon_mb, "MB");
    if let Some(c) = console
        && let Some(g) = &c.guest
    {
        show_guest(&mut w, g);
    }

    if !mrd {
        w.raw("\n");
    }
}

/// showVMInfo for an inaccessible machine.
pub fn show_inaccessible_vm(out: &mut Rendered, vm: &InaccessibleVm, details: VmInfoDetails) {
    let o = &mut out.stdout;
    if details == VmInfoDetails::Compact {
        let _ = writeln!(o, "\"<inaccessible>\" {{{}}}", vm.uuid);
        return;
    }
    if details == VmInfoDetails::MachineReadable {
        o.push_str("name=\"<inaccessible>\"\n");
        let _ = writeln!(o, "UUID=\"{}\"", vm.uuid);
        return;
    }
    o.push_str("Name:            <inaccessible!>\n");
    let _ = writeln!(o, "UUID:            {}", vm.uuid);
    let _ = writeln!(o, "Config file:     {}", vm.config_file);
    match &vm.encryption {
        Some(e) => {
            o.push_str("Encryption:     enabled\n");
            let _ = writeln!(o, "Cipher:         {}", e.cipher);
            let _ = writeln!(o, "Password ID:    {}", e.password_id);
        }
        None => o.push_str("Encryption:     disabled\n"),
    }
    if let Some(err) = &vm.access_error {
        o.push_str("Access error details:\n");
        out.stderr.push_str(err);
        out.stdout.push('\n');
    }
}

fn pci_address(v: u32) -> String {
    format!("{:04x}:{:02x}:{:02x}.{:01x}", v >> 16, (v >> 8) & 0xff, (v & 0xff) >> 3, v & 7)
}

fn storage(w: &mut W<'_>, ctls: &[StorageController]) {
    let mrd = w.mr;
    if !ctls.is_empty() {
        if !mrd {
            w.raw("Storage Controllers:\n");
        }
        for (i, c) in ctls.iter().enumerate() {
            if mrd {
                mr::kv(w.out, &format!("storagecontrollername{i}"), &c.name);
                mr::kv(w.out, &format!("storagecontrollertype{i}"), c.controller_type.name());
                let _ = writeln!(w.out, "storagecontrollerinstance{i}=\"{}\"", c.instance);
                let _ = writeln!(w.out, "storagecontrollermaxportcount{i}=\"{}\"", c.max_port_count);
                let _ = writeln!(w.out, "storagecontrollerportcount{i}=\"{}\"", c.port_count);
                let _ = writeln!(w.out, "storagecontrollerbootable{i}=\"{}\"", on_off(c.bootable));
            } else {
                let _ = writeln!(
                    w.out,
                    "#{i}: '{}', Type: {}, Instance: {}, Ports: {} (max {}), {}",
                    c.name,
                    c.controller_type.name(),
                    c.instance,
                    c.port_count,
                    c.max_port_count,
                    if c.bootable { "Bootable" } else { "Not bootable" }
                );
                attachments(w, c);
            }
        }
    } else if !mrd {
        let _ = writeln!(w.out, "{:<28} <none>", "Storage Controllers:");
    }
    if mrd {
        for c in ctls {
            attachments(w, c);
        }
    }
}

fn attachments(w: &mut W<'_>, c: &StorageController) {
    let mrd = w.mr;
    let n = &c.name;
    let hot_plug_key = n.eq_ignore_ascii_case("SATA") || n.eq_ignore_ascii_case("USB");
    for port in 0..c.port_count {
        for dev in 0..c.max_devices_per_port {
            let key = |tag: &str| {
                if tag.is_empty() { format!("{n}-{port}-{dev}") } else { format!("{n}-{tag}-{port}-{dev}") }
            };
            let Some(a) = c.attachments.iter().find(|a| a.port == port && a.device == dev) else {
                if mrd {
                    mr::string(w.out, &key(""), "none", true, true);
                }
                continue;
            };
            let is_dvd = a.device_type == DeviceType::Dvd;
            match &a.medium {
                Some((location, uuid)) => {
                    if mrd {
                        mr::string(w.out, &key(""), location, true, true);
                        mr::string(w.out, &key("ImageUUID"), uuid, true, true);
                        if a.passthrough {
                            mr::string(w.out, &key("dvdpassthrough"), "on", true, true);
                        }
                        if is_dvd {
                            mr::string(w.out, &key("tempeject"), on_off(a.temp_eject), true, true);
                            mr::string(w.out, &key("IsEjected"), on_off(a.is_ejected), true, true);
                        }
                        if hot_plug_key {
                            mr::string(w.out, &key("hot-pluggable"), on_off(a.hot_pluggable), true, true);
                        }
                        mr::string(w.out, &key("nonrotational"), on_off(a.non_rotational), true, true);
                        mr::string(w.out, &key("discard"), on_off(a.discard), true, true);
                    } else {
                        let _ = writeln!(
                            w.out,
                            "  Port {port}, Unit {dev}: UUID: {uuid}{}{}{}{}{}{}\n    Location: \"{location}\"",
                            if a.passthrough { ", passthrough enabled" } else { "" },
                            if a.temp_eject { ", temp eject" } else { "" },
                            if a.is_ejected { ", ejected" } else { "" },
                            if a.hot_pluggable { ", hot-pluggable" } else { "" },
                            if a.non_rotational { ", non-rotational (SSD)" } else { "" },
                            if a.discard { ", discards unused blocks" } else { "" },
                        );
                    }
                }
                None => {
                    if mrd {
                        mr::string(w.out, &key(""), "emptydrive", true, true);
                        if is_dvd {
                            mr::string(w.out, &key("IsEjected"), on_off(a.is_ejected), true, true);
                        }
                    } else {
                        let _ = writeln!(
                            w.out,
                            "  Port {port}, Unit {dev}: Empty{}{}",
                            if a.temp_eject { ", temp eject" } else { "" },
                            if a.is_ejected { ", ejected" } else { "" },
                        );
                    }
                }
            }
        }
    }
}

fn show_nic(w: &mut W<'_>, n: u32, nic: &Nic) {
    let mrd = w.mr;
    let nm = if mrd { format!("nic{n}") } else { format!("NIC {n}:") };
    if !nic.enabled {
        if mrd {
            let _ = writeln!(w.out, "{nm}=\"none\"");
        } else {
            let _ = writeln!(w.out, "{nm:<28} disabled");
        }
        return;
    }
    let mut nat_settings = String::new();
    let mut nat_rules = String::new();
    let attachment: String = match &nic.attachment {
        NicAttachment::Null => (if mrd { "null" } else { "none" }).into(),
        NicAttachment::Nat(e) => {
            for (i, r) in e.rules.iter().enumerate() {
                let proto = match r.protocol {
                    NatProtocol::Tcp => "tcp",
                    NatProtocol::Udp => "udp",
                    NatProtocol::Unknown => "unk",
                };
                if mrd {
                    let _ = writeln!(
                        nat_rules,
                        "Forwarding({i})=\"{},{proto},{},{},{},{}\"",
                        r.name, r.host_ip, r.host_port, r.guest_ip, r.guest_port
                    );
                } else {
                    let _ = writeln!(
                        nat_rules,
                        "NIC {n} Rule({i}):   name = {}, protocol = {proto}, host ip = {}, host port = {}, guest ip = {}, guest port = {}",
                        r.name, r.host_ip, r.host_port, r.guest_ip, r.guest_port
                    );
                }
            }
            let d = |v: u32| if v != 0 { v } else { 64 };
            let (snd, rcv, tsnd, trcv) = (d(e.sock_snd), d(e.sock_rcv), d(e.tcp_wnd_snd), d(e.tcp_wnd_rcv));
            let (lr, fb, tftp) = (e.localhost_reachable as i32, e.forward_broadcast as i32, e.enable_tftp as i32);
            if mrd {
                let net = if e.network.is_empty() { "nat" } else { &e.network };
                let _ = writeln!(w.out, "natnet{n}=\"{net}\"");
                let _ = write!(
                    nat_settings,
                    "mtu=\"{}\"\nsockSnd=\"{snd}\"\nsockRcv=\"{rcv}\"\ntcpWndSnd=\"{tsnd}\"\ntcpWndRcv=\"{trcv}\"\nlocalhostReachable=\"{lr}\"\nforwardBroadcast=\"{fb}\"\nenableTFTP=\"{tftp}\"\n",
                    e.mtu as i32
                );
                "nat".into()
            } else {
                let _ = write!(
                    nat_settings,
                    "NIC {n} Settings:\n\tMTU: {}, Socket (send: {snd}, receive: {rcv}), TCP Window (send:{tsnd}, receive: {trcv}),\n\tLocalhostReachable: {lr}, ForwardBroadcast: {fb}, EnableTFTP: {tftp}\n",
                    e.mtu as i32
                );
                "NAT".into()
            }
        }
        NicAttachment::Bridged(s) => {
            if mrd {
                let _ = writeln!(w.out, "bridgeadapter{n}=\"{s}\"");
                "bridged".into()
            } else {
                format!("Bridged Interface '{s}'")
            }
        }
        NicAttachment::Internal(s) => {
            if mrd {
                let _ = writeln!(w.out, "intnet{n}=\"{s}\"");
                "intnet".into()
            } else {
                format!("Internal Network '{s}'")
            }
        }
        NicAttachment::HostOnly(s) => {
            if mrd {
                let _ = writeln!(w.out, "hostonlyadapter{n}=\"{s}\"");
                "hostonly".into()
            } else {
                format!("Host-only Interface '{s}'")
            }
        }
        NicAttachment::Generic { driver, properties } => {
            if mrd {
                let _ = writeln!(w.out, "generic{n}=\"{driver}\"");
                "Generic".into()
            } else {
                let mut s = format!("Generic '{driver}' {{ ");
                for (i, (k, v)) in properties.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    let _ = write!(s, "{k}='{v}'");
                }
                s.push_str(" }");
                s
            }
        }
        NicAttachment::NatNetwork(s) => {
            if mrd {
                let _ = writeln!(w.out, "nat-network{n}=\"{s}\"");
                "natnetwork".into()
            } else {
                format!("NAT Network '{s}'")
            }
        }
        NicAttachment::HostOnlyNetwork(s) => {
            if mrd {
                let _ = writeln!(w.out, "hostonly-network{n}=\"{s}\"");
                "hostonlynetwork".into()
            } else {
                format!("Host Only Network '{s}'")
            }
        }
        NicAttachment::Cloud(s) => {
            if mrd {
                let _ = writeln!(w.out, "cloud-network{n}=\"{s}\"");
                "cloudnetwork".into()
            } else {
                format!("Cloud Network '{s}'")
            }
        }
        NicAttachment::Unknown => "unknown".into(),
    };
    if mrd {
        let _ = writeln!(w.out, "macaddress{n}=\"{}\"", nic.mac);
        let _ = writeln!(w.out, "cableconnected{n}=\"{}\"", on_off(nic.cable_connected));
        let _ = writeln!(w.out, "nic{n}=\"{attachment}\"");
        let _ = writeln!(w.out, "nictype{n}=\"{}\"", nic.adapter_type.name());
        let _ = writeln!(w.out, "nicspeed{n}=\"{}\"", nic.line_speed as i32);
    } else {
        let _ = writeln!(
            w.out,
            "{nm:<28} MAC: {}, Attachment: {attachment}, Cable connected: {}, Trace: {} (file: {}), Type: {}, Reported speed: {} Mbps, Boot priority: {}, Promisc Policy: {}, Bandwidth group: {}",
            nic.mac,
            on_off(nic.cable_connected),
            on_off(nic.trace_enabled),
            if nic.trace_file.is_empty() { "none" } else { &nic.trace_file },
            nic.adapter_type.name(),
            (nic.line_speed / 1000) as i32,
            nic.boot_priority as i32,
            nic.promisc.name(),
            if nic.bandwidth_group.is_empty() { "none" } else { &nic.bandwidth_group },
        );
    }
    w.raw(&nat_settings);
    w.raw(&nat_rules);
}

fn show_uart(w: &mut W<'_>, n: usize, u: &Uart) {
    let mrd = w.mr;
    let nm = if mrd { format!("uart{n}") } else { format!("UART {n}:") };
    if !u.enabled {
        if mrd {
            let _ = writeln!(w.out, "{nm}=\"off\"");
        } else {
            let _ = writeln!(w.out, "{nm:<28} disabled");
        }
        return;
    }
    let io = hex_special(u.io_address.into(), 6);
    let irq = u.irq as i32;
    if mrd {
        let _ = writeln!(w.out, "{nm}=\"{io},{irq}\"");
    } else {
        let _ = write!(w.out, "{nm:<28} I/O address: {io}, IRQ: {irq}");
    }
    let p = &u.path;
    match u.mode {
        PortMode::Disconnected => {
            if mrd {
                let _ = writeln!(w.out, "uartmode{n}=\"disconnected\"");
            } else {
                w.raw(", disconnected");
            }
        }
        PortMode::RawFile => {
            if mrd {
                let _ = writeln!(w.out, "uartmode{n}=\"file,{p}\"");
            } else {
                let _ = writeln!(w.out, ", attached to raw file '{p}'");
            }
        }
        PortMode::Tcp => {
            if mrd {
                let _ = writeln!(w.out, "uartmode{n}=\"{},{p}\"", if u.server { "tcpserver" } else { "tcpclient" });
            } else {
                let _ = write!(w.out, ", attached to tcp ({}) '{p}'", if u.server { "server" } else { "client" });
            }
        }
        PortMode::HostPipe => {
            let role = if u.server { "server" } else { "client" };
            if mrd {
                let _ = writeln!(w.out, "uartmode{n}=\"{role},{p}\"");
            } else {
                let _ = write!(w.out, ", attached to pipe ({role}) '{p}'");
            }
        }
        PortMode::HostDevice => {
            if mrd {
                let _ = writeln!(w.out, "uartmode{n}=\"{p}\"");
            } else {
                let _ = write!(w.out, ", attached to device '{p}'");
            }
        }
    }
    let t = match u.uart_type {
        UartType::U16450 => "16450",
        UartType::U16550A => "16550A",
        UartType::U16750 => "16750",
    };
    if mrd {
        let _ = writeln!(w.out, "uarttype{n}=\"{t}\"");
    } else {
        let _ = writeln!(w.out, ", {t}");
    }
}

fn show_audio(w: &mut W<'_>, a: &Audio) {
    let mrd = w.mr;
    if mrd {
        let _ = writeln!(w.out, "audio=\"{}\"", if a.enabled { a.driver.info_name(true) } else { "none" });
    } else {
        let _ = write!(w.out, "{:<28} {}", "Audio:", if a.enabled { "enabled" } else { "disabled" });
        if a.enabled {
            let ctrl = match a.controller {
                AudioController::Ac97 => "AC97",
                AudioController::Sb16 => "SB16",
                AudioController::Hda => "HDA",
                AudioController::Unknown => "Unknown",
            };
            let codec = match a.codec {
                AudioCodec::Sb16 => "SB16",
                AudioCodec::Stac9700 => "STAC9700",
                AudioCodec::Ad1980 => "AD1980",
                AudioCodec::Stac9221 => "STAC9221",
                AudioCodec::Null => "Unknown",
            };
            let _ = write!(w.out, " (Driver: {}, Controller: {ctrl}, Codec: {codec})", a.driver.info_name(false));
        }
        w.raw("\n");
    }
    w.b("audio_out", "Audio playback:", a.enabled_out);
    w.b("audio_in", "Audio capture:", a.enabled_in);
}

fn show_vrde(w: &mut W<'_>, v: &Vrde, console: Option<&ConsoleInfo>) {
    let mrd = w.mr;
    if !v.enabled {
        if mrd {
            w.raw("vrde=\"off\"\n");
        } else {
            let _ = writeln!(w.out, "{:<28} disabled", "VRDE:");
        }
        return;
    }
    let port = console.map_or(-1, |c| c.vrde_port);
    let video = v.video_channel.eq_ignore_ascii_case("true") || v.video_channel == "1";
    let auth = match v.auth_type {
        AuthType::Null => "null",
        AuthType::External => "external",
        AuthType::Guest => "guest",
    };
    if mrd {
        w.raw("vrde=\"on\"\n");
        let _ = writeln!(w.out, "vrdeport={port}");
        let _ = writeln!(w.out, "vrdeports=\"{}\"", v.ports);
        let _ = writeln!(w.out, "vrdeaddress=\"{}\"", v.address);
        let _ = writeln!(w.out, "vrdeauthtype=\"{auth}\"");
        let _ = writeln!(w.out, "vrdemulticon=\"{}\"", on_off(v.allow_multi_connection));
        let _ = writeln!(w.out, "vrdereusecon=\"{}\"", on_off(v.reuse_single_connection));
        let _ = writeln!(w.out, "vrdevideochannel=\"{}\"", on_off(video));
        if video {
            let _ = writeln!(w.out, "vrdevideochannelquality=\"{}\"", v.video_channel_quality);
        }
    } else {
        let address = if v.address.is_empty() { "0.0.0.0" } else { &v.address };
        let _ = writeln!(
            w.out,
            "{:<28} enabled (Address {address}, Ports {}, MultiConn: {}, ReuseSingleConn: {}, Authentication type: {auth})",
            "VRDE:",
            v.ports,
            on_off(v.allow_multi_connection),
            on_off(v.reuse_single_connection),
        );
        if console.is_some() && port != -1 && port != 0 {
            let _ = writeln!(w.out, "{:<28} {port}", "VRDE port:");
        }
        if video {
            let _ = writeln!(w.out, "{:<28} enabled (Quality {})", "Video redirection:", v.video_channel_quality);
        } else {
            let _ = writeln!(w.out, "{:<28} disabled", "Video redirection:");
        }
    }
    for (k, val) in &v.properties {
        if mrd {
            if val.is_empty() {
                let _ = writeln!(w.out, "vrdeproperty[{k}]=<not set>");
            } else {
                let _ = writeln!(w.out, "vrdeproperty[{k}]=\"{val}\"");
            }
        } else if val.is_empty() {
            let _ = writeln!(w.out, "{:<28}: {k:<10} = <not set>", "VRDE property");
        } else {
            let _ = writeln!(w.out, "{:<28}: {k:<10} = \"{val}\"", "VRDE property");
        }
    }
}

fn show_usb_devices(w: &mut W<'_>, devs: &[UsbDevice], pfx: &str, title: &str) {
    let mrd = w.mr;
    if devs.is_empty() {
        if !mrd {
            let _ = writeln!(w.out, "{title:<28} <none>");
        }
        return;
    }
    if !mrd {
        let _ = write!(w.out, "{title:<28}\n\n");
    }
    for (i, d) in devs.iter().enumerate() {
        let n = i + 1;
        w.s(&format!("{pfx}Active{n}"), "UUID:", &d.id);
        let vid = hex_special(d.vendor_id.into(), 6);
        let pid = hex_special(d.product_id.into(), 6);
        if mrd {
            let _ = writeln!(w.out, "{pfx}VendorId{n}={vid}");
            let _ = writeln!(w.out, "{pfx}ProductId{n}={pid}");
        } else {
            let _ = writeln!(w.out, "{:<28} {vid} ({:04X})", "VendorId:", d.vendor_id);
            let _ = writeln!(w.out, "{:<28} {pid} ({:04X})", "ProductId:", d.product_id);
        }
        let (hi, lo) = (d.revision >> 8, d.revision & 0xff);
        let rev = if mrd {
            format!("{}{lo:02x}", hex_special(hi.into(), 4))
        } else {
            format!("{hi}.{lo} ({hi:02}{lo:02})\n")
        };
        w.s(&format!("{pfx}Revision{n}"), "Revision:", &rev);
        for (tag, hk, v) in [
            ("Manufacturer", "Manufacturer:", &d.manufacturer),
            ("Product", "Product:", &d.product),
            ("SerialNumber", "SerialNumber:", &d.serial_number),
            ("Address", "Address:", &d.address),
        ] {
            if !v.is_empty() {
                w.s(&format!("{pfx}{tag}{n}"), hk, v);
            }
        }
        if !mrd {
            w.raw("\n");
        }
    }
}

/// showBandwidthGroups, also used by `bandwidthctl list`.
pub fn show_bandwidth_groups(out: &mut String, groups: &[BandwidthGroup], machine_readable: bool) {
    if !machine_readable {
        out.push_str(if groups.is_empty() { "<none>\n" } else { "\n" });
    }
    for (i, g) in groups.iter().enumerate() {
        let ty = g.kind.name();
        let max = g.max_bytes_per_sec;
        if machine_readable {
            mr::string(out, &format!("BandwidthGroup{i}"), &g.name, false, false);
            let _ = writeln!(out, ",{ty},{max}");
            continue;
        }
        if max == 0 {
            let _ = writeln!(out, "#{i}: Name: '{}', Type: {ty}, Limit: none (disabled)", g.name);
            continue;
        }
        const K: i64 = 1024;
        let (units, unit) = if max % (K * K * K) == 0 {
            (max / (K * K * K), "GiB/s")
        } else if max % (K * K) == 0 {
            (max / (K * K), "MiB/s")
        } else if max % K == 0 {
            (max / K, "KiB/s")
        } else {
            (max, "bytes/s")
        };
        if g.kind == BandwidthGroupType::Network && max % 125 == 0 {
            let mut net = max / 125;
            let mut net_unit = "kbps";
            if net % 1_000_000 == 0 {
                net /= 1_000_000;
                net_unit = "Gbps";
            } else if net % 1000 == 0 {
                net /= 1000;
                net_unit = "Mbps";
            }
            let _ = writeln!(out, "#{i}: Name: '{}', Type: {ty}, Limit: {net} {net_unit} ({units} {unit})", g.name);
        } else {
            let _ = writeln!(out, "#{i}: Name: '{}', Type: {ty}, Limit: {units} {unit}", g.name);
        }
    }
}

fn show_shared_folder(w: &mut W<'_>, f: &SharedFolder, desc: &str, infix: &str, idx: usize, first: bool) {
    if first && !w.mr {
        w.raw("\n\n");
    }
    if w.mr {
        mr::kv(w.out, &format!("SharedFolderName{infix}{idx}"), &f.name);
        mr::kv(w.out, &format!("SharedFolderPath{infix}{idx}"), &f.host_path);
        return;
    }
    let _ = write!(
        w.out,
        "Name: '{}', Host path: '{}' ({desc}), {}{}",
        f.name,
        f.host_path,
        if f.writable { "writable" } else { "readonly" },
        if f.auto_mount { ", auto-mount" } else { "" }
    );
    if f.symlink_policy != SymlinkPolicy::None {
        let p = match f.symlink_policy {
            SymlinkPolicy::AllowedToAnyTarget => "any",
            SymlinkPolicy::AllowedInShareSubtree => "subtree",
            SymlinkPolicy::AllowedToRelativeTargets => "relative",
            SymlinkPolicy::Forbidden => "forbidden",
            SymlinkPolicy::None => "none",
        };
        let _ = write!(w.out, ", symlink-policy: {p}");
    }
    if !f.auto_mount_point.is_empty() {
        let _ = writeln!(w.out, ", mount-point: '{}'", f.auto_mount_point);
    } else {
        w.raw("\n");
    }
}

fn show_vrde_info(w: &mut W<'_>, i: &VrdeServerInfo) {
    w.b_ex("VRDEActiveConnection", "VRDE Connection:", i.active, "active", "not active");
    w.u("VRDEClients=", "Clients so far:", i.number_of_clients, "");
    if i.number_of_clients == 0 {
        return;
    }
    if i.active {
        w.s("VRDEStartTime", "Start time:", &make_time_str(i.begin_time_ms));
    } else {
        w.s("VRDELastStartTime", "Last started:", &make_time_str(i.begin_time_ms));
        w.s("VRDELastEndTime", "Last ended:", &make_time_str(i.end_time_ms));
    }
    let (mut send, mut recv) = (0i64, 0i64);
    if i.end_time_ms != i.begin_time_ms {
        let dt = i.end_time_ms - i.begin_time_ms;
        send = i.bytes_sent.wrapping_mul(1000) / dt;
        recv = i.bytes_received.wrapping_mul(1000) / dt;
    }
    w.l64_value("VRDEBytesSent", "Sent:", i.bytes_sent, "Bytes");
    w.l64_value("VRDEThroughputSend", "Average speed:", send, "B/s");
    w.l64_value("VRDEBytesSentTotal", "Sent total:", i.bytes_sent_total, "Bytes");
    w.l64_value("VRDEBytesReceived", "Received:", i.bytes_received, "Bytes");
    w.l64_value("VRDEThroughputReceive", "Speed:", recv, "B/s");
    w.l64_value("VRDEBytesReceivedTotal", "Received total:", i.bytes_received_total, "Bytes");
    if i.active {
        w.s("VRDEUserName", "User name:", &i.user);
        w.s("VRDEDomain", "Domain:", &i.domain);
        w.s("VRDEClientName", "Client name:", &i.client_name);
        w.s("VRDEClientIP", "Client IP:", &i.client_ip);
        w.u("VRDEClientVersion", "Client version:", i.client_version, "");
        w.s("VRDEEncryption", "Encryption:", if i.encryption_style == 0 { "RDP4" } else { "RDP5 (X.509)" });
    }
}

fn show_recording(w: &mut W<'_>, r: &Recording) {
    let mrd = w.mr;
    w.b_ex("recording_started", "Recording status:", r.started, "started", "stopped");
    w.b_ex("recording_enabled", "Recording enabled:", r.enabled, "yes", "no");
    w.u("recording_screens", "Recording screens:", r.screens.len() as u32, "");
    for (i, s) in r.screens.iter().enumerate() {
        let nm = if mrd { format!("rec_screen{i}") } else { format!("Screen {i}:") };
        let _ = writeln!(w.out, " {nm}");
        w.b_ex("rec_screen_enabled", "    Enabled:", s.enabled, "yes", "no");
        w.u("rec_screen_id", "    ID:", s.id, "");
        w.b_ex("rec_screen_video_enabled", "    Record video:", s.video, "yes", "no");
        w.b_ex("rec_screen_audio_enabled", "    Record audio:", s.audio, "yes", "no");
        let is_file = s.destination == RecordingDestination::File;
        w.s("rec_screen_dest", "    Destination:", if is_file { "File" } else { "Unknown" });
        if is_file {
            w.s("rec_screen_dest_filename", "    File:", &s.filename);
        }
        w.s("rec_screen_opts", "    Options:", &s.options);
        w.s("rec_screen_video_res_xy", "    Video dimensions:", &format!("{}x{}", s.width, s.height));
        w.u("rec_screen_video_rate_kbps", "    Video rate:", s.rate_kbps, "kbps");
        w.u("rec_screen_video_fps", "    Video FPS:", s.fps, "fps");
    }
}

/// parseCfgmBool: 1, 0, or -1 when malformed.
fn parse_cfgm_bool(s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    let mut v = s.strip_prefix("integer:").unwrap_or(s);
    let mut hex = false;
    if let Some(r) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        v = r;
        hex = true;
    }
    if v.is_empty() {
        return -1;
    }
    for c in v.chars() {
        if !c.is_ascii_digit() && (!hex || !c.is_ascii_hexdigit()) {
            return -1;
        }
        if c != '0' {
            return 1;
        }
    }
    0
}

fn show_vmmdev_testing(out: &mut String, t: &VmmDevTesting) {
    let en = parse_cfgm_bool(&t.enabled);
    let mmio = parse_cfgm_bool(&t.mmio);
    if en == 0 && mmio == 0 {
        return;
    }
    let name = |v: i32| match v {
        0 => "disabled",
        v if v > 0 => "enabled",
        _ => "misconfigured",
    };
    let _ = writeln!(out, "{:<28} {}, MMIO: {}", "VMMDev Testing", name(en), name(mmio));
    for (i, v) in t.cfg_dwords.iter().take(10).enumerate() {
        if !v.is_empty() {
            let _ = writeln!(out, "{:<28} {v}", format!("VMMDev Testing Cfg Dword{i}:"));
        }
    }
}

fn show_guest(w: &mut W<'_>, g: &GuestInfo) {
    let mrd = w.mr;
    if !g.os_type_id.is_empty() {
        w.s("GuestOSType", "OS type:", &g.os_type_id);
    }
    if let Some(rl) = g.additions_run_level {
        w.u("GuestAdditionsRunLevel", "Additions run level:", rl, "");
    }
    if let Some((ver, rev)) = &g.additions_version
        && !ver.is_empty()
    {
        w.s("GuestAdditionsVersion", "Additions version:", &format!("{ver} r{rev}"));
    }
    if g.facilities.is_empty() {
        if !mrd {
            let _ = writeln!(w.out, "{:<28} <none>", "Guest Facilities:");
        }
        return;
    }
    if !mrd {
        w.raw("Guest Facilities:\n");
    }
    for f in g.facilities.iter().filter(|f| !f.name.is_empty()) {
        if mrd {
            let _ = writeln!(w.out, "GuestAdditionsFacility_{}={},{}", f.name, f.status as u32, f.last_updated_ms);
        } else {
            let _ = writeln!(
                w.out,
                "Facility \"{}\": {} (last update: {})",
                f.name,
                f.status.name(false),
                make_time_str(f.last_updated_ms)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_formats() {
        assert_eq!(time_spec_to_string(0), "1970-01-01T00:00:00.000000000Z");
        assert_eq!(time_spec_to_string(1_704_164_645_123), "2024-01-02T03:04:05.123000000Z");
        assert_eq!(make_time_str(951_782_400_000), "2000/02/29 00:00:00 UTC");
        assert_eq!(make_time_str(-1000), "1969/12/31 23:59:59 UTC");
    }

    #[test]
    fn number_formats() {
        assert_eq!(hex_special(0x3f8, 6), "0x03f8");
        assert_eq!(hex_special(0, 6), "0x0000");
        assert_eq!(hex_special(1, 4), "0x01");
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(1234), "1 234");
        assert_eq!(thousands(-1_234_567), "-1 234 567");
        assert_eq!(thousands(123), "123");
    }

    #[test]
    fn cfgm_bool() {
        assert_eq!(parse_cfgm_bool(""), 0);
        assert_eq!(parse_cfgm_bool("integer:0x1"), 1);
        assert_eq!(parse_cfgm_bool("000"), 0);
        assert_eq!(parse_cfgm_bool("0x"), -1);
        assert_eq!(parse_cfgm_bool("yes"), -1);
    }

    #[test]
    fn bandwidth_units() {
        let mut s = String::new();
        let g = |name: &str, kind, max| BandwidthGroup { name: name.into(), kind, max_bytes_per_sec: max };
        show_bandwidth_groups(
            &mut s,
            &[
                g("d", BandwidthGroupType::Disk, 10 * 1024 * 1024),
                g("n", BandwidthGroupType::Network, 1_250_000),
                g("z", BandwidthGroupType::Disk, 0),
            ],
            false,
        );
        assert_eq!(
            s,
            "\n#0: Name: 'd', Type: Disk, Limit: 10 MiB/s\n#1: Name: 'n', Type: Network, Limit: 10 Mbps (1250000 bytes/s)\n#2: Name: 'z', Type: Disk, Limit: none (disabled)\n"
        );
        let mut m = String::new();
        show_bandwidth_groups(&mut m, &[g("a\"b", BandwidthGroupType::Network, 1000)], true);
        assert_eq!(m, "BandwidthGroup0=\"a\\\"b\",Network,1000\n");
    }

    #[test]
    fn nat_rule_parsing() {
        let r = NatRule::from_redirect("ssh,1,127.0.0.1,2222,,22").unwrap();
        assert_eq!(r.protocol, NatProtocol::Tcp);
        assert_eq!((r.host_port.as_str(), r.guest_ip.as_str(), r.guest_port.as_str()), ("2222", "", "22"));
        assert!(NatRule::from_redirect("bad,1,2").is_none());
        assert_eq!(NatRule::from_redirect("u,0,,1,,2").unwrap().protocol, NatProtocol::Udp);
    }
}
