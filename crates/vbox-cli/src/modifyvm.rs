// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `modifyvm`: every operation applied, in command line order, to the
//! machine's settings, which are then pushed to the engine.
//!
//! Settings the VirtualBox model has no field for are kept in machine extra
//! data under [`HIDDEN_PREFIX`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use vbox_manage::cmd::modifyvm::{self as mv, ModifyVmOp as Op};
use vbox_manage::error::CliError;
use vbox_model::profile::generate_mac;
use vbox_model::validate::max_network_adapters;
use vbox_model::*;

use crate::api::*;
use crate::{Cx, Exit, Res, Site};

const FILE: &str = "VBoxManageModifyVM.cpp";

fn no_info_error(cx: &mut Cx, name: &str, code: u32, text: &str, site: &Site) {
    cx.error(format!(
        "Code {name} (0x{code:08x}) - {text} (extended info not available)\nContext: \"{}\" at line {} of file {}",
        site.context, site.line, site.file
    ));
}


/// Extra data prefix of the settings `oxy-model` has no field for.
pub const HIDDEN_PREFIX: &str = "oxybox/vm/";

/// A setting kept under [`HIDDEN_PREFIX`] (`Clipboard`, `DnD`,
/// `Teleporter/Port`, `Recording/Enabled`, `TPM/Type`, ...).
pub fn hidden<'a>(m: &'a Machine, key: &str) -> Option<&'a str> {
    m.extra_data.get(&format!("{HIDDEN_PREFIX}{key}")).map(String::as_str)
}

fn set_hidden(m: &mut Machine, key: &str, value: Option<String>) {
    let k = format!("{HIDDEN_PREFIX}{key}");
    match value {
        Some(v) => {
            m.extra_data.insert(k, v);
        }
        None => {
            m.extra_data.remove(&k);
        }
    }
}



const E_INVALIDARG: (&str, u32) = ("E_INVALIDARG", 0x8007_0057);
const E_FAIL: (&str, u32) = ("E_FAIL", 0x8000_4005);
const INVALID_VM_STATE: (&str, u32) = ("VBOX_E_INVALID_VM_STATE", 0x80BB_0002);
const OBJECT_IN_USE: (&str, u32) = ("VBOX_E_OBJECT_IN_USE", 0x80BB_000C);
const OBJECT_NOT_FOUND: (&str, u32) = ("VBOX_E_OBJECT_NOT_FOUND", 0x80BB_0001);
const NOT_SUPPORTED: (&str, u32) = ("VBOX_E_NOT_SUPPORTED", 0x80BB_0009);

/// The COM object a call goes to: the `Details:` component and interface.
#[derive(Clone, Copy)]
enum Obj {
    Machine,
    Firmware,
    Platform,
    Graphics,
    Nic,
    Nat,
    Uart,
    Lpt,
    Audio,
    Clipboard,
    Vrde,
    Usb,
    Tpm,
    Recording,
    RecScreen,
    GuestDebug,
    BwCtrl,
    X86,
    Arm,
}

impl Obj {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Obj::Machine => ("SessionMachine", "IMachine"),
            Obj::Firmware => ("FirmwareSettingsWrap", "IFirmwareSettings"),
            Obj::Platform => ("PlatformWrap", "IPlatform"),
            Obj::Graphics => ("GraphicsAdapterWrap", "IGraphicsAdapter"),
            Obj::Nic => ("NetworkAdapterWrap", "INetworkAdapter"),
            Obj::Nat => ("NATEngineWrap", "INATEngine"),
            Obj::Uart => ("SerialPortWrap", "ISerialPort"),
            Obj::Lpt => ("ParallelPortWrap", "IParallelPort"),
            Obj::Audio => ("AudioAdapterWrap", "IAudioAdapter"),
            Obj::Clipboard => ("ClipboardSettingsWrap", "IClipboardSettings"),
            Obj::Vrde => ("VRDEServerWrap", "IVRDEServer"),
            Obj::Usb => ("USBControllerWrap", "IUSBController"),
            Obj::Tpm => ("TrustedPlatformModuleWrap", "ITrustedPlatformModule"),
            Obj::Recording => ("RecordingSettingsWrap", "IRecordingSettings"),
            Obj::RecScreen => ("RecordingScreenSettingsWrap", "IRecordingScreenSettings"),
            Obj::GuestDebug => ("GuestDebugControlWrap", "IGuestDebugControl"),
            Obj::BwCtrl => ("BandwidthControlWrap", "IBandwidthControl"),
            Obj::X86 => ("PlatformX86Wrap", "IPlatformX86"),
            Obj::Arm => ("PlatformARMWrap", "IPlatformARM"),
        }
    }
}

/// One thing to print, in order, after a batch of operations ran.
enum Msg {
    /// Raw stderr text.
    Text(String),
    /// RTMsgWarning.
    Warn(String),
    /// RTMsgError (errorArgument).
    Err(String),
    /// A failed call with error info.
    Com { msg: String, code: (&'static str, u32), obj: Obj, ctx: String, line: u32 },
    /// A failed call without error info.
    NoInfo { code: (&'static str, u32), text: &'static str, ctx: String, line: u32 },
    Cli(CliError),
}

fn print(cx: &mut Cx, msgs: Vec<Msg>) {
    for m in msgs {
        match m {
            Msg::Text(t) => cx.err_text(t),
            Msg::Warn(t) => cx.warning(t),
            Msg::Err(t) => cx.error(t),
            Msg::Com { msg, code, obj, ctx, line } => {
                let (c, i) = obj.names();
                cx.com_error(&VError::new(rc_of(code), msg), &Site::new(c, i, ctx, FILE, line));
            }
            Msg::NoInfo { code, text, ctx, line } => {
                no_info_error(cx, code.0, code.1, text, &Site::new("SessionMachine", "IMachine", ctx, FILE, line));
            }
            Msg::Cli(e) => cx.print_pieces(&e),
        }
    }
}

/// What the operations need besides the machine.
struct Env {
    arch: PlatformArchitecture,
    /// Name of the state when the machine has a saved state.
    saved: Option<&'static str>,
    autostart_db: String,
    user: String,
    host_only: Vec<String>,
    /// Files read up front, by operation index: contents or the error text.
    files: HashMap<usize, Result<Vec<u8>, Vec<Msg>>>,
}

fn is_storage(op: &Op) -> bool {
    matches!(
        op,
        Op::LegacyDisk { .. }
            | Op::IdeController(_)
            | Op::SataPortCount(_)
            | Op::Sata(_)
            | Op::ScsiPort { .. }
            | Op::ScsiType(_)
            | Op::Scsi(_)
            | Op::DvdPassthrough(_)
            | Op::Dvd(_)
            | Op::Floppy(_)
    )
}

fn read_icon(path: &Path, typed: &str) -> Result<Vec<u8>, Vec<Msg>> {
    let meta = std::fs::metadata(path).and_then(|m| if m.is_dir() { Err(std::io::Error::from_raw_os_error(21)) } else { Ok(m) });
    match meta {
        Err(e) => Err(vec![Msg::Err(format!("Cannot open file \"{typed}\": {}", vrc_name(&e)))]),
        Ok(m) if m.len() > 256 * 1024 => Err(vec![Msg::Err(format!("File \"{typed}\" is bigger than 256KByte"))]),
        Ok(_) => std::fs::read(path)
            .map_err(|e| vec![Msg::Err(format!("Cannot read contents of file \"{typed}\": {}", vrc_name(&e)))]),
    }
}

fn read_password(_cx: &mut Cx, name: &str) -> Result<Vec<u8>, Vec<Msg>> {
    let mut buf = Vec::new();
    if name == "stdin" {
                let _ = std::io::Read::read_to_end(&mut std::io::Read::take(std::io::stdin(), 512), &mut buf);
    } else {
        match std::fs::read(crate::store::abs(name)) {
            Ok(b) => buf = b,
            Err(e) => return Err(vec![Msg::Err(format!("Cannot open password file '{name}' ({})", vrc_name(&e)))]),
        }
    }
    let end = buf.iter().position(|b| b.is_ascii_control()).unwrap_or(buf.len());
    if end >= 511 && buf.len() >= 512 {
        return Err(vec![Msg::Err(format!("Provided password in file '{name}' is too long"))]);
    }
    buf.truncate(end);
    Ok(buf)
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for k in 0..4 {
            if k <= ch.len() {
                s.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Where the C code calls the setter of `op`: object, context and line.
fn site(op: &Op) -> (Obj, String, u32) {
    use Obj::*;
    let s = |o: Obj, c: &str, l: u32| (o, c.to_string(), l);
    match op {
        Op::Warning(_) => s(Machine, "", 0),
        Op::Name(_) => s(Machine, "COMSETTER(Name)(Bstr(ValueUnion.psz).raw())", 933),
        Op::Groups(_) => s(Machine, "COMSETTER(Groups)(ComSafeArrayAsInParam(groups))", 940),
        Op::Description(_) => s(Machine, "COMSETTER(Description)(Bstr(ValueUnion.psz).raw())", 945),
        Op::OsType(_) => s(Machine, "COMSETTER(OSTypeId)(Bstr(ValueUnion.psz).raw())", 950),
        Op::IconFile(_) => s(Machine, "COMSETTER(Icon)(ComSafeArrayAsInParam(icon))", 987),
        Op::Memory(_) => s(Machine, "COMSETTER(MemorySize)(ValueUnion.u32)", 993),
        Op::PageFusion(_) => s(Machine, "COMSETTER(PageFusionEnabled)(ValueUnion.f)", 999),
        Op::Vram(_) => s(Graphics, "COMSETTER(VRAMSize)(ValueUnion.u32)", 1005),
        Op::Firmware(f) => {
            let (n, l) = match f {
                mv::FirmwareType::Efi => ("EFI", 1013),
                mv::FirmwareType::Efi32 => ("EFI32", 1017),
                mv::FirmwareType::Efi64 => ("EFI64", 1021),
                mv::FirmwareType::EfiDual => ("EFIDUAL", 1025),
                mv::FirmwareType::Bios => ("BIOS", 1029),
            };
            (Firmware, format!("COMSETTER(FirmwareType)(FirmwareType_{n})"), l)
        }
        Op::Acpi(_) => s(Firmware, "COMSETTER(ACPIEnabled)(ValueUnion.f)", 1041),
        Op::IoApic(_) => s(Firmware, "COMSETTER(IOAPICEnabled)(ValueUnion.f)", 1047),
        Op::CpuIdPortabilityLevel(_) => s(Machine, "COMSETTER(CPUIDPortabilityLevel)(ValueUnion.u32)", 1053),
        Op::ParavirtProvider(p) => {
            let (n, l) = match p {
                mv::ParavirtProvider::None => ("None", 1061),
                mv::ParavirtProvider::Default => ("Default", 1063),
                mv::ParavirtProvider::Legacy => ("Legacy", 1065),
                mv::ParavirtProvider::Minimal => ("Minimal", 1067),
                mv::ParavirtProvider::HyperV => ("HyperV", 1069),
                mv::ParavirtProvider::Kvm => ("KVM", 1071),
            };
            (Machine, format!("COMSETTER(ParavirtProvider)(ParavirtProvider_{n})"), l)
        }
        Op::ParavirtDebug(_) => s(Machine, "COMSETTER(ParavirtDebug)(Bstr(ValueUnion.psz).raw())", 1082),
        Op::Cpus(_) => s(Machine, "COMSETTER(CPUCount)(ValueUnion.u32)", 1088),
        Op::RtcUseUtc(_) => s(Platform, "COMSETTER(RTCUseUTC)(ValueUnion.f)", 1094),
        Op::CpuHotPlug(_) => s(Machine, "COMSETTER(CPUHotPlugEnabled)(ValueUnion.f)", 1100),
        Op::CpuProfile(_) => s(Machine, "COMSETTER(CPUProfile)(Bstr(ValueUnion.psz).raw())", 1106),
        Op::PlugCpu(_) => s(Machine, "HotPlugCPU(ValueUnion.u32)", 1112),
        Op::UnplugCpu(_) => s(Machine, "HotUnplugCPU(ValueUnion.u32)", 1118),
        Op::CpuExecutionCap(_) => s(Machine, "COMSETTER(CPUExecutionCap)(ValueUnion.u32)", 1124),
        Op::GraphicsController(g) => {
            let (n, l) = match g {
                mv::GraphicsController::Null => ("Null", 1132),
                mv::GraphicsController::VBoxVga => ("VBoxVGA", 1137),
                mv::GraphicsController::VmSvga => ("VMSVGA", 1141),
                mv::GraphicsController::VBoxSvga => ("VBoxSVGA", 1144),
                mv::GraphicsController::QemuRamFb => ("QemuRamFB", 1148),
            };
            (Graphics, format!("COMSETTER(GraphicsControllerType)(GraphicsControllerType_{n})"), l)
        }
        Op::MonitorCount(_) => s(Graphics, "COMSETTER(MonitorCount)(ValueUnion.u32)", 1159),
        Op::Accelerate3d(_) => s(Graphics, "SetFeature(GraphicsFeature_Acceleration3D, ValueUnion.f)", 1165),
        Op::FirmwareLogoFadeIn(_) => s(Firmware, "COMSETTER(LogoFadeIn)(ValueUnion.f)", 1178),
        Op::FirmwareLogoFadeOut(_) => s(Firmware, "COMSETTER(LogoFadeOut)(ValueUnion.f)", 1184),
        Op::FirmwareLogoDisplayTime(_) => s(Firmware, "COMSETTER(LogoDisplayTime)(ValueUnion.u32)", 1190),
        Op::FirmwareLogoImagePath(_) => s(Firmware, "COMSETTER(LogoImagePath)(Bstr(ValueUnion.psz).raw())", 1196),
        Op::FirmwareBootMenu(b) => {
            let (n, l) = match b {
                mv::BootMenuMode::Disabled => ("Disabled", 1204),
                mv::BootMenuMode::MenuOnly => ("MenuOnly", 1208),
                mv::BootMenuMode::MessageAndMenu => ("MessageAndMenu", 1212),
            };
            (Firmware, format!("COMSETTER(BootMenuMode)(FirmwareBootMenuMode_{n})"), l)
        }
        Op::FirmwareApic(a) => {
            let (n, l) = match a {
                mv::ApicMode::Disabled => ("Disabled", 1226),
                mv::ApicMode::Apic => ("APIC", 1232),
                mv::ApicMode::X2Apic => ("X2APIC", 1236),
            };
            (Firmware, format!("COMSETTER(APICMode)(APICMode_{n})"), l)
        }
        Op::FirmwareSystemTimeOffset(_) => s(Firmware, "COMSETTER(TimeOffset)(ValueUnion.i64)", 1248),
        Op::FirmwarePxeDebug(_) => s(Firmware, "COMSETTER(PXEDebugEnabled)(ValueUnion.f)", 1254),
        Op::SystemUuidLe(_) => s(Firmware, "COMSETTER(SMBIOSUuidLittleEndian)(ValueUnion.f)", 1260),
        Op::FirmwareAutoSerialNumGen(_) => s(Firmware, "COMSETTER(AutoSerialNumGen)(ValueUnion.f)", 1266),
        Op::Boot { device, .. } => {
            let (n, l) = match device {
                mv::BootDevice::None => ("Null", 1274),
                mv::BootDevice::Floppy => ("Floppy", 1278),
                mv::BootDevice::Dvd => ("DVD", 1282),
                mv::BootDevice::Disk => ("HardDisk", 1286),
                mv::BootDevice::Net => ("Network", 1290),
            };
            (Machine, format!("SetBootOrder(GetOptState.uIndex, DeviceType_{n})"), l)
        }
        Op::NicTraceFile { .. } => s(Nic, "COMSETTER(TraceFile)(Bstr(ValueUnion.psz).raw())", 1644),
        Op::NicTrace { .. } => s(Nic, "COMSETTER(TraceEnabled)(ValueUnion.f)", 1657),
        Op::NicProperty { .. } => s(Nic, "SetProperty(bstrName.raw(), bstrValue.raw())", 1683),
        Op::NicType { nic_type, .. } => {
            let (n, l) = match nic_type {
                mv::NicType::Am79C970A => ("Am79C970A", 1712),
                mv::NicType::Am79C973 => ("Am79C973", 1716),
                mv::NicType::Am79C960 => ("Am79C960", 1720),
                mv::NicType::I82540EM => ("I82540EM", 1725),
                mv::NicType::I82543GC => ("I82543GC", 1729),
                mv::NicType::I82545EM => ("I82545EM", 1733),
                mv::NicType::I82583V => ("I82583V", 1737),
                mv::NicType::I82574 => ("I82574", 1741),
                mv::NicType::Virtio => ("Virtio", 1747),
                mv::NicType::Ne1000 => ("NE1000", 1752),
                mv::NicType::Ne2000 => ("NE2000", 1756),
                mv::NicType::Wd8003 => ("WD8003", 1760),
                mv::NicType::Wd8013 => ("WD8013", 1764),
                mv::NicType::Elnk2 => ("ELNK2", 1768),
                mv::NicType::Elnk1 => ("ELNK1", 1772),
                mv::NicType::UsbNet => ("UsbNet", 1776),
            };
            (Nic, format!("COMSETTER(AdapterType)(NetworkAdapterType_{n})"), l)
        }
        Op::NicSpeed { .. } => s(Nic, "COMSETTER(LineSpeed)(ValueUnion.u32)", 1796),
        Op::NicBootPriority { .. } => s(Nic, "COMSETTER(BootPriority)(ValueUnion.u32)", 1820),
        Op::NicPromisc { .. } => s(Nic, "COMSETTER(PromiscModePolicy)(enmPromiscModePolicy)", 1849),
        Op::NicBandwidthGroup { group: None, .. } => s(Nic, "COMSETTER(BandwidthGroup)(NULL)", 1865),
        Op::NicBandwidthGroup { .. } => s(BwCtrl, "GetBandwidthGroup(Bstr(ValueUnion.psz).raw(), bwGroup.asOutParam())", 1876),
        Op::Nic { attachment, .. } => {
            let (n, l) = match attachment {
                mv::NicAttachment::None => return s(Nic, "COMSETTER(Enabled)(FALSE)", 1909),
                mv::NicAttachment::Null => ("Null", 1915),
                mv::NicAttachment::Nat => ("NAT", 1921),
                mv::NicAttachment::Bridged => ("Bridged", 1928),
                mv::NicAttachment::Internal => ("Internal", 1934),
                mv::NicAttachment::HostOnly => ("HostOnly", 1940),
                mv::NicAttachment::HostOnlyNetwork => ("HostOnlyNetwork", 1947),
                mv::NicAttachment::Generic => ("Generic", 1954),
                mv::NicAttachment::NatNetwork => ("NATNetwork", 1960),
                mv::NicAttachment::Cloud => ("Cloud", 1967),
            };
            (Nic, format!("COMSETTER(AttachmentType)(NetworkAttachmentType_{n})"), l)
        }
        Op::CableConnected { .. } => s(Nic, "COMSETTER(CableConnected)(ValueUnion.f)", 1987),
        Op::BridgeAdapter { adapter, .. } => named(adapter, "BridgedInterface", 2003),
        Op::CloudNetwork { network, .. } => named(network, "CloudNetwork", 2027),
        Op::HostOnlyAdapter { adapter, .. } => named(adapter, "HostOnlyInterface", 2049),
        Op::HostOnlyNetwork { network, .. } => named(network, "HostOnlyNetwork", 2073),
        Op::IntNet { network, .. } => named(network, "InternalNetwork", 2095),
        Op::NicGenericDriver { .. } => s(Nic, "COMSETTER(GenericDriver)(Bstr(ValueUnion.psz).raw())", 2113),
        Op::NatNetwork { .. } => s(Nic, "COMSETTER(NATNetwork)(Bstr(ValueUnion.psz).raw())", 2126),
        Op::NatNet { .. } => s(Nat, "COMSETTER(Network)(Bstr(psz).raw())", 2146),
        Op::NatBindIp { .. } => s(Nat, "COMSETTER(HostIP)(Bstr(ValueUnion.psz).raw())", 2162),
        Op::NatSettings { .. } => s(
            Nat,
            "SetNetworkSettings(RTStrToUInt32(pszMTU), RTStrToUInt32(pszSockSnd), RTStrToUInt32(pszSockRcv), RTStrToUInt32(pszTcpSnd), RTStrToUInt32(pszTcpRcv))",
            2210,
        ),
        Op::NatPfAdd { .. } => s(
            Nat,
            "AddRedirect(Bstr(pszName).raw(), enmProto, Bstr(pszHostIp).raw(), RTStrToUInt16(pszHostPort), Bstr(pszGuestIp).raw(), RTStrToUInt16(pszGuestPort))",
            2268,
        ),
        Op::NatPfDelete { .. } => s(Nat, "RemoveRedirect(Bstr(ValueUnion.psz).raw())", 2284),
        Op::NatAliasMode { .. } => s(Nat, "COMSETTER(AliasMode)(aliasMode)", 2319),
        Op::NatTftpPrefix { .. } => s(Nat, "COMSETTER(TFTPPrefix)(Bstr(ValueUnion.psz).raw())", 2335),
        Op::NatTftpFile { .. } => s(Nat, "COMSETTER(TFTPBootFile)(Bstr(ValueUnion.psz).raw())", 2351),
        Op::NatTftpServer { .. } => s(Nat, "COMSETTER(TFTPNextServer)(Bstr(ValueUnion.psz).raw())", 2367),
        Op::NatDnsPassDomain { .. } => s(Nat, "COMSETTER(DNSPassDomain)(ValueUnion.f)", 2382),
        Op::NatDnsProxy { .. } => s(Nat, "COMSETTER(DNSProxy)(ValueUnion.f)", 2398),
        Op::NatDnsHostResolver { .. } => s(Nat, "COMSETTER(DNSUseHostResolver)(ValueUnion.f)", 2414),
        Op::NatLocalhostReachable { .. } => s(Nat, "COMSETTER(LocalhostReachable)(ValueUnion.f)", 2430),
        Op::NatForwardBroadcast { .. } => s(Nat, "COMSETTER(ForwardBroadcast)(ValueUnion.f)", 2446),
        Op::NatEnableTftp { .. } => s(Nat, "COMSETTER(EnableTFTP)(ValueUnion.f)", 2462),
        Op::MacAddress { mac: None, .. } => s(Nic, "COMSETTER(MACAddress)(Bstr().raw())", 2478),
        Op::MacAddress { .. } => s(Nic, "COMSETTER(MACAddress)(Bstr(ValueUnion.psz).raw())", 2482),
        Op::Mouse(p) => {
            let (n, l) = match p {
                mv::PointingHid::Ps2Mouse => ("PS2Mouse", 2492),
                mv::PointingHid::UsbMouse => ("USBMouse", 2496),
                mv::PointingHid::UsbTablet => ("USBTablet", 2502),
                mv::PointingHid::UsbMultiTouch => ("USBMultiTouch", 2508),
                mv::PointingHid::UsbMultiTouchScreenPlusPad => ("USBMultiTouchScreenPlusPad", 2514),
                mv::PointingHid::None => ("None", 2520),
            };
            (Machine, format!("COMSETTER(PointingHIDType)(PointingHIDType_{n})"), l)
        }
        Op::Keyboard(k) => {
            let (n, l) = match k {
                mv::KeyboardHid::Ps2 => ("PS2Keyboard", 2552),
                mv::KeyboardHid::Usb => ("USBKeyboard", 2555),
                mv::KeyboardHid::None => ("None", 2560),
            };
            (Machine, format!("COMSETTER(KeyboardHIDType)(KeyboardHIDType_{n})"), l)
        }
        Op::UartMode { mode: mv::UartMode::Disconnected, .. } => s(Uart, "COMSETTER(HostMode)(PortMode_Disconnected)", 2598),
        Op::UartMode { mode: mv::UartMode::Device(_), .. } => s(Uart, "COMSETTER(Path)(Bstr(ValueUnion.psz).raw())", 2641),
        Op::UartMode { .. } => s(Uart, "COMSETTER(Path)(Bstr(ValueUnion.psz).raw())", 2612),
        Op::UartType { uart_type, .. } => {
            let (n, l) = match uart_type {
                mv::UartType::U16450 => ("U16450", 2655),
                mv::UartType::U16550A => ("U16550A", 2657),
                mv::UartType::U16750 => ("U16750", 2659),
            };
            (Uart, format!("COMSETTER(UartType)(UartType_{n})"), l)
        }
        Op::Uart { config: mv::PortConfig::Off, .. } => s(Uart, "COMSETTER(Enabled)(FALSE)", 2674),
        Op::Uart { .. } => s(Uart, "COMSETTER(IRQ)(ValueUnion.u32)", 2685),
        Op::LptMode { .. } => s(Lpt, "COMSETTER(Path)(Bstr(ValueUnion.psz).raw())", 2705),
        Op::Lpt { config: mv::PortConfig::Off, .. } => s(Lpt, "COMSETTER(Enabled)(FALSE)", 2717),
        Op::Lpt { .. } => s(Lpt, "COMSETTER(IRQ)(ValueUnion.u32)", 2728),
        Op::GuestMemoryBalloon(_) => s(Machine, "COMSETTER(MemoryBalloonSize)(ValueUnion.u32)", 2743),
        Op::AudioController(a) => {
            let (n, l) = match a {
                mv::AudioController::Sb16 => ("SB16", 2756),
                mv::AudioController::Ac97 => ("AC97", 2758),
                mv::AudioController::Hda => ("HDA", 2760),
            };
            (Audio, format!("COMSETTER(AudioController)(AudioControllerType_{n})"), l)
        }
        Op::AudioCodec(a) => {
            let (n, l) = match a {
                mv::AudioCodec::Sb16 => ("SB16", 2778),
                mv::AudioCodec::Stac9700 => ("STAC9700", 2780),
                mv::AudioCodec::Ad1980 => ("AD1980", 2782),
                mv::AudioCodec::Stac9221 => ("STAC9221", 2784),
            };
            (Audio, format!("COMSETTER(AudioCodec)(AudioCodecType_{n})"), l)
        }
        Op::AudioDriver(d) => {
            let (n, l) = match d {
                mv::AudioDriver::Null => ("Null", 2809),
                mv::AudioDriver::Default => ("Default", 2811),
                mv::AudioDriver::Oss => ("OSS", 2820),
                mv::AudioDriver::Alsa => ("ALSA", 2824),
                mv::AudioDriver::Pulse => ("Pulse", 2828),
            };
            (Audio, format!("COMSETTER(AudioDriver)(AudioDriverType_{n})"), l)
        }
        Op::AudioEnabled(_) => s(Audio, "COMSETTER(Enabled)(ValueUnion.f)", 2856),
        Op::AudioIn(_) => s(Audio, "COMSETTER(EnabledIn)(ValueUnion.f)", 2868),
        Op::AudioOut(_) => s(Audio, "COMSETTER(EnabledOut)(ValueUnion.f)", 2880),
        Op::ClipboardMode(_) => s(Clipboard, "COMSETTER(Mode)(mode)", 2909),
        Op::ClipboardFileTransfers(_) => s(Clipboard, "COMSETTER(FileTransfersEnabled)(fEnabled)", 2935),
        Op::DragAndDrop(_) => s(Machine, "COMSETTER(DnDMode)(mode)", 2960),
        Op::VrdeExtPack(Some(_)) => s(Vrde, "COMSETTER(VRDEExtPack)(bstr.raw())", 2976),
        Op::VrdeExtPack(None) => s(Vrde, "COMSETTER(VRDEExtPack)(Bstr().raw())", 2979),
        Op::VrdeProperty { .. } => s(Vrde, "SetVRDEProperty(bstrName.raw(), bstrValue.raw())", 3003),
        Op::VrdePort(p) if p == "0" => s(Vrde, "SetVRDEProperty(Bstr(\"TCP/Ports\").raw(), Bstr(\"0\").raw())", 3036),
        Op::VrdePort(_) => s(Vrde, "SetVRDEProperty(Bstr(\"TCP/Ports\").raw(), Bstr(ValueUnion.psz).raw())", 3038),
        Op::VrdeAddress(_) => s(Vrde, "SetVRDEProperty(Bstr(\"TCP/Address\").raw(), Bstr(ValueUnion.psz).raw())", 3052),
        Op::VrdeAuthType(a) => {
            let (n, l) = match a {
                mv::VrdeAuthType::Null => ("Null", 3067),
                mv::VrdeAuthType::External => ("External", 3071),
                mv::VrdeAuthType::Guest => ("Guest", 3075),
            };
            (Vrde, format!("COMSETTER(AuthType)(AuthType_{n})"), l)
        }
        Op::VrdeAuthLibrary(Some(_)) => s(Vrde, "COMSETTER(AuthLibrary)(bstr.raw())", 3096),
        Op::VrdeAuthLibrary(None) => s(Vrde, "COMSETTER(AuthLibrary)(Bstr().raw())", 3099),
        Op::VrdeMultiCon(_) => s(Vrde, "COMSETTER(AllowMultiConnection)(ValueUnion.f)", 3113),
        Op::VrdeReuseCon(_) => s(Vrde, "COMSETTER(ReuseSingleConnection)(ValueUnion.f)", 3126),
        Op::VrdeVideoChannel(_) => s(
            Vrde,
            "SetVRDEProperty(Bstr(\"VideoChannel/Enabled\").raw(), ValueUnion.f? Bstr(\"true\").raw(): Bstr(\"false\").raw())",
            3139,
        ),
        Op::VrdeVideoChannelQuality(_) => {
            s(Vrde, "SetVRDEProperty(Bstr(\"VideoChannel/Quality\").raw(), Bstr(ValueUnion.psz).raw())", 3153)
        }
        Op::Vrde(_) => s(Vrde, "COMSETTER(Enabled)(ValueUnion.f)", 3167),
        Op::UsbRename { .. } => s(Usb, "COMSETTER(Name)(bstrName.raw())", 3191),
        Op::UsbXhci(true) => s(Machine, "AddUSBController(Bstr(\"xHCI\").raw(), USBControllerType_XHCI, UsbCtl.asOutParam())", 3212),
        Op::UsbXhci(false) => s(Machine, "RemoveUSBController(ctrlName.raw())", 3228),
        Op::UsbEhci(true) => s(Machine, "AddUSBController(Bstr(\"EHCI\").raw(), USBControllerType_EHCI, UsbCtl.asOutParam())", 3245),
        Op::UsbEhci(false) => s(Machine, "RemoveUSBController(ctrlName.raw())", 3261),
        Op::UsbOhci(true) => s(Machine, "AddUSBController(Bstr(\"OHCI\").raw(), USBControllerType_OHCI, UsbCtl.asOutParam())", 3278),
        Op::UsbOhci(false) => s(Machine, "RemoveUSBController(ctrlName.raw())", 3294),
        Op::SnapshotFolder(None) => s(Machine, "COMSETTER(SnapshotFolder)(Bstr().raw())", 3305),
        Op::SnapshotFolder(Some(_)) => s(Machine, "COMSETTER(SnapshotFolder)(Bstr(ValueUnion.psz).raw())", 3307),
        Op::TeleporterEnabled(_) => s(Machine, "COMSETTER(TeleporterEnabled)(ValueUnion.f)", 3313),
        Op::TeleporterPort(_) => s(Machine, "COMSETTER(TeleporterPort)(ValueUnion.u32)", 3319),
        Op::TeleporterAddress(_) => s(Machine, "COMSETTER(TeleporterAddress)(Bstr(ValueUnion.psz).raw())", 3325),
        Op::TeleporterPassword(_) => s(Machine, "COMSETTER(TeleporterPassword)(Bstr(ValueUnion.psz).raw())", 3331),
        Op::TeleporterPasswordFile(_) => s(Machine, "COMSETTER(TeleporterPassword)(Bstr(password).raw())", 3342),
        Op::TracingEnabled(_) => s(Machine, "COMSETTER(TracingEnabled)(ValueUnion.f)", 3348),
        Op::TracingConfig(_) => s(Machine, "COMSETTER(TracingConfig)(Bstr(ValueUnion.psz).raw())", 3354),
        Op::TracingAllowVmAccess(_) => s(Machine, "COMSETTER(AllowTracingToAccessVM)(ValueUnion.f)", 3360),
        Op::HardwareUuid(_) => s(Machine, "COMSETTER(HardwareUUID)(Bstr(ValueUnion.psz).raw())", 3366),
        Op::IoCache(_) => s(Machine, "COMSETTER(IOCacheEnabled)(ValueUnion.f)", 3372),
        Op::IoCacheSize(_) => s(Machine, "COMSETTER(IOCacheSize)(ValueUnion.u32)", 3378),
        Op::Chipset(ch) => {
            let (n, l) = match ch {
                mv::Chipset::Piix3 => ("PIIX3", 3386),
                mv::Chipset::Ich9 => ("ICH9", 3390),
                mv::Chipset::ArmV8Virtual => ("ARMv8Virtual", 3402),
            };
            (Platform, format!("COMSETTER(ChipsetType)(ChipsetType_{n})"), l)
        }
        Op::Iommu(t) => {
            let (n, l) = match t {
                mv::IommuType::None => ("None", 3417),
                mv::IommuType::Amd => ("AMD", 3419),
                mv::IommuType::Intel => ("Intel", 3423),
                mv::IommuType::Automatic => ("Automatic", 3431),
            };
            (Platform, format!("COMSETTER(IommuType)(IommuType_{n})"), l)
        }
        Op::TpmType(t) => {
            let (n, l) = match t {
                mv::TpmType::None => ("None", 3453),
                mv::TpmType::V1_2 => ("v1_2", 3455),
                mv::TpmType::V2_0 => ("v2_0", 3457),
                mv::TpmType::Host => ("Host", 3459),
                mv::TpmType::Swtpm => ("Swtpm", 3461),
            };
            (Tpm, format!("COMSETTER(Type)(TpmType_{n})"), l)
        }
        Op::TpmLocation(_) => s(Tpm, "COMSETTER(Location)(Bstr(ValueUnion.psz).raw())", 3475),
        Op::Recording(_) => s(Recording, "COMSETTER(Enabled)(ValueUnion.f)", 3513),
        Op::RecordingScreens(_) => s(RecScreen, "COMSETTER(Enabled)(screens[i])", 3532),
        Op::RecordingFile(_) => s(RecScreen, "COMSETTER(Filename)(bstr.raw())", 3553),
        Op::RecordingVideoResolution { .. } => s(RecScreen, "COMSETTER(VideoWidth)(uWidth)", 3592),
        Op::RecordingVideoRate(_) => s(RecScreen, "COMSETTER(VideoRate)(ValueUnion.u32)", 3600),
        Op::RecordingVideoFps(_) => s(RecScreen, "COMSETTER(VideoFPS)(ValueUnion.u32)", 3606),
        Op::RecordingVideoScalingMode(_) => s(RecScreen, "COMSETTER(VideoScalingMode)(enmMode)", 3629),
        Op::RecordingMaxTime(_) => s(RecScreen, "COMSETTER(MaxTime)(ValueUnion.u32)", 3635),
        Op::RecordingMaxSize(_) => s(RecScreen, "COMSETTER(MaxFileSize)(ValueUnion.u32)", 3641),
        Op::RecordingOptions(_) => s(RecScreen, "COMSETTER(Options)(bstr.raw())", 3648),
        Op::AutostartEnabled(_) => s(Machine, "COMSETTER(AutostartEnabled)(ValueUnion.f)", 3658),
        Op::AutostartDelay(_) => s(Machine, "COMSETTER(AutostartDelay)(ValueUnion.u32)", 3664),
        Op::AutostopType(_) => s(Machine, "COMSETTER(AutostopType)(enmAutostopType)", 3688),
        Op::PciAttach { .. } => s(Machine, "AttachHostPCIDevice(uHostAddr, uGuestAddr, TRUE)", 3707),
        Op::PciDetach { .. } => s(Machine, "DetachHostPCIDevice(uHostAddr)", 3724),
        Op::UsbCardReader(_) => s(Machine, "COMSETTER(EmulatedUSBCardReaderEnabled)(ValueUnion.f)", 3733),
        Op::DefaultFrontend(_) => s(Machine, "COMSETTER(DefaultFrontend)(bstr.raw())", 3743),
        Op::VmProcessPriority(_) => s(Machine, "COMSETTER(VMProcessPriority)(enmPriority)", 3757),
        Op::VmExecutionEngine(_) => s(Machine, "COMSETTER(VMExecutionEngine)(enmExecEngine)", 3772),
        Op::TestingEnabled(_) | Op::TestingMmio(_) | Op::TestingCfgDword { .. } => s(Machine, "", 579),
        Op::GuestDebugProvider(_) => s(GuestDebug, "COMSETTER(DebugProvider)(enmDebugProvider)", 3823),
        Op::GuestDebugIoProvider(_) => s(GuestDebug, "COMSETTER(DebugIoProvider)(enmDebugIoProvider)", 3850),
        Op::GuestDebugAddress(_) => s(GuestDebug, "COMSETTER(DebugAddress)(bstr.raw())", 3860),
        Op::GuestDebugPort(_) => s(GuestDebug, "COMSETTER(DebugPort)(ValueUnion.u32)", 3868),
        Op::NestedHwVirt(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_HWVirt, pValueUnion->f)", 817),
        Op::X86Apic(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_APIC, pValueUnion->f)", 733),
        Op::X86CpuIdRemove { legacy: false, .. } => {
            s(X86, "RemoveCPUIDLeaf(pValueUnion->PairU32.uFirst, pValueUnion->PairU32.uSecond)", 737)
        }
        Op::X86CpuIdRemove { .. } => s(X86, "RemoveCPUIDLeaf(pValueUnion->u32, UINT32_MAX)", 741),
        Op::X86CpuIdRemoveAll => s(X86, "RemoveAllCPUIDLeaves()", 745),
        Op::X86Hpet(_) => s(X86, "COMSETTER(HPETEnabled)(pValueUnion->f)", 749),
        Op::X86TripleFaultReset(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_TripleFaultReset, pValueUnion->f)", 753),
        Op::X86Pae(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_PAE, pValueUnion->f)", 757),
        Op::X86LongMode(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_LongMode, pValueUnion->f)", 761),
        Op::X86X2Apic(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_X2APIC, pValueUnion->f)", 765),
        Op::X86NestedPaging(_) => s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_NestedPaging, pValueUnion->f)", 769),
        Op::X86LargePages(_) => s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_LargePages, pValueUnion->f)", 773),
        Op::X86VtxVpid(_) => s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_VPID, pValueUnion->f)", 777),
        Op::X86VtxUx(_) => s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_UnrestrictedExecution, pValueUnion->f)", 781),
        Op::X86VirtVmsaveVmload(_) => {
            s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_VirtVmsaveVmload, pValueUnion->f)", 785)
        }
        Op::X86IbpbOnVmExit(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_IBPBOnVMExit, pValueUnion->f)", 789),
        Op::X86IbpbOnVmEntry(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_IBPBOnVMEntry, pValueUnion->f)", 793),
        Op::X86SpecCtrl(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_SpecCtrl, pValueUnion->f)", 797),
        Op::X86L1dFlushOnSched(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_L1DFlushOnEMTScheduling, pValueUnion->f)", 801),
        Op::X86L1dFlushOnVmEntry(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_L1DFlushOnVMEntry, pValueUnion->f)", 805),
        Op::X86MdsClearOnSched(_) => {
            s(X86, "SetCPUProperty(CPUPropertyTypeX86_MDSClearOnEMTScheduling, pValueUnion->f)", 809)
        }
        Op::X86MdsClearOnVmEntry(_) => s(X86, "SetCPUProperty(CPUPropertyTypeX86_MDSClearOnVMEntry, pValueUnion->f)", 813),
        Op::X86HwVirtEx(_) => s(X86, "SetHWVirtExProperty(HWVirtExPropertyType_Enabled, pValueUnion->f)", 821),
        Op::X86CpuIdSet { .. } => s(X86, "SetCPUIDLeaf(idx, idxSub, aValue[0], aValue[1], aValue[2], aValue[3])", 837),
        Op::ArmGicIts(_) => s(Arm, "SetCPUProperty(CPUPropertyTypeARM_GICITS, pValueUnion->f)", 874),
        _ => s(Machine, "SaveSettings()", 3908),
    }
}

fn named(v: &Option<String>, setter: &str, none_line: u32) -> (Obj, String, u32) {
    match v {
        None => (Obj::Nic, format!("COMSETTER({setter})(Bstr().raw())"), none_line),
        Some(_) => (Obj::Nic, format!("COMSETTER({setter})(Bstr(ValueUnion.psz).raw())"), none_line + 4),
    }
}

/// Operations VirtualBox allows on a machine with a saved state.
fn allowed_when_saved(op: &Op) -> bool {
    matches!(
        op,
        Op::Warning(_)
            | Op::Name(_)
            | Op::Groups(_)
            | Op::Description(_)
            | Op::IconFile(_)
            | Op::CpuExecutionCap(_)
            | Op::GuestMemoryBalloon(_)
            | Op::Nic { .. }
            | Op::CableConnected { .. }
            | Op::BridgeAdapter { .. }
            | Op::CloudNetwork { .. }
            | Op::HostOnlyAdapter { .. }
            | Op::HostOnlyNetwork { .. }
            | Op::IntNet { .. }
            | Op::NicGenericDriver { .. }
            | Op::NatNetwork { .. }
            | Op::NicProperty { .. }
            | Op::NicPromisc { .. }
            | Op::NicTrace { .. }
            | Op::NicTraceFile { .. }
            | Op::NicBandwidthGroup { .. }
            | Op::NatPfAdd { .. }
            | Op::NatPfDelete { .. }
            | Op::ClipboardMode(_)
            | Op::ClipboardFileTransfers(_)
            | Op::DragAndDrop(_)
            | Op::VrdeProperty { .. }
            | Op::VrdePort(_)
            | Op::VrdeAddress(_)
            | Op::VrdeAuthType(_)
            | Op::VrdeAuthLibrary(_)
            | Op::VrdeMultiCon(_)
            | Op::VrdeReuseCon(_)
            | Op::VrdeVideoChannel(_)
            | Op::VrdeVideoChannelQuality(_)
            | Op::VrdeExtPack(_)
            | Op::Vrde(_)
            | Op::TeleporterEnabled(_)
            | Op::TeleporterPort(_)
            | Op::TeleporterAddress(_)
            | Op::TeleporterPassword(_)
            | Op::TeleporterPasswordFile(_)
            | Op::AutostartEnabled(_)
            | Op::AutostartDelay(_)
            | Op::AutostopType(_)
            | Op::DefaultFrontend(_)
            | Op::VmProcessPriority(_)
            | Op::Recording(_)
            | Op::RecordingScreens(_)
            | Op::RecordingFile(_)
            | Op::RecordingVideoResolution { .. }
            | Op::RecordingVideoRate(_)
            | Op::RecordingVideoFps(_)
            | Op::RecordingVideoScalingMode(_)
            | Op::RecordingMaxTime(_)
            | Op::RecordingMaxSize(_)
            | Op::RecordingOptions(_)
            | Op::TestingEnabled(_)
            | Op::TestingMmio(_)
            | Op::TestingCfgDword { .. }
    )
}

fn nic_index(op: &Op) -> Option<u32> {
    Some(match op {
        Op::NicTraceFile { nic, .. }
        | Op::NicTrace { nic, .. }
        | Op::NicProperty { nic, .. }
        | Op::NicType { nic, .. }
        | Op::NicSpeed { nic, .. }
        | Op::NicBootPriority { nic, .. }
        | Op::NicPromisc { nic, .. }
        | Op::NicBandwidthGroup { nic, .. }
        | Op::Nic { nic, .. }
        | Op::CableConnected { nic, .. }
        | Op::BridgeAdapter { nic, .. }
        | Op::CloudNetwork { nic, .. }
        | Op::HostOnlyAdapter { nic, .. }
        | Op::HostOnlyNetwork { nic, .. }
        | Op::IntNet { nic, .. }
        | Op::NicGenericDriver { nic, .. }
        | Op::NatNetwork { nic, .. }
        | Op::NatNet { nic, .. }
        | Op::NatBindIp { nic, .. }
        | Op::NatSettings { nic, .. }
        | Op::NatPfAdd { nic, .. }
        | Op::NatPfDelete { nic, .. }
        | Op::NatTftpPrefix { nic, .. }
        | Op::NatTftpFile { nic, .. }
        | Op::NatTftpServer { nic, .. }
        | Op::NatDnsPassDomain { nic, .. }
        | Op::NatDnsProxy { nic, .. }
        | Op::NatDnsHostResolver { nic, .. }
        | Op::NatLocalhostReachable { nic, .. }
        | Op::NatForwardBroadcast { nic, .. }
        | Op::NatEnableTftp { nic, .. }
        | Op::MacAddress { nic, .. } => *nic,
        _ => return None,
    })
}

fn nic_mut(m: &mut Machine, nic: u32) -> &mut NetworkAdapter {
    let slot = nic.saturating_sub(1);
    if m.hardware.adapter(slot).is_none() {
        let kind = find_ostype(&m.os_type).map_or(NetworkAdapterType::Am79C973, |t| t.nic);
        m.hardware.network_adapters.push(NetworkAdapter { kind, mac_address: generate_mac(), ..NetworkAdapter::new(slot) });
        m.hardware.network_adapters.sort_by_key(|a| a.slot);
    }
    m.hardware.adapter_mut(slot).expect("added above")
}

fn uart_mut(m: &mut Machine, port: u32) -> &mut SerialPort {
    let slot = port.saturating_sub(1);
    if !m.hardware.serial_ports.iter().any(|p| p.slot == slot) {
        m.hardware.serial_ports.push(SerialPort::standard(slot));
        m.hardware.serial_ports.sort_by_key(|p| p.slot);
    }
    m.hardware.serial_ports.iter_mut().find(|p| p.slot == slot).expect("added above")
}

fn lpt_mut(m: &mut Machine, port: u32) -> &mut ParallelPort {
    let slot = port.saturating_sub(1);
    if !m.hardware.parallel_ports.iter().any(|p| p.slot == slot) {
        let (io_base, irq) = if slot == 0 { (0x378, 7) } else { (0x278, 5) };
        m.hardware.parallel_ports.push(ParallelPort { slot, io_base, irq, ..ParallelPort::default() });
        m.hardware.parallel_ports.sort_by_key(|p| p.slot);
    }
    m.hardware.parallel_ports.iter_mut().find(|p| p.slot == slot).expect("added above")
}

fn has_usb(m: &Machine, kind: UsbControllerType) -> bool {
    m.hardware.usb.controllers.iter().any(|c| c.kind == kind)
}

fn ensure_usb_for_hid(m: &mut Machine) {
    if !has_usb(m, UsbControllerType::Ohci) && !has_usb(m, UsbControllerType::Xhci) {
        m.hardware.usb.controllers.push(UsbController::new("OHCI", UsbControllerType::Ohci));
    }
}

fn set_usb(m: &mut Machine, kind: UsbControllerType, name: &str, on: bool) {
    if on {
        if !has_usb(m, kind) {
            m.hardware.usb.controllers.push(UsbController::new(name, kind));
        }
    } else {
        m.hardware.usb.controllers.retain(|c| c.kind != kind);
    }
}

/// verifyHostNetworkInterfaceName.
fn verify_interface(name: &str, want_host_only: bool, env: &Env, out: &mut Vec<Msg>) {
    let is_host_only = env.host_only.iter().any(|h| h == name);
    let exists = is_host_only || Path::new("/sys/class/net").join(name).exists();
    if !exists {
        out.push(Msg::Warn(format!("Interface \"{name}\" doesn't seem to exist")));
    } else if is_host_only != want_host_only {
        let kind = if is_host_only { "type host-only" } else { "type bridged" };
        out.push(Msg::Warn(format!("Interface \"{name}\" is of {kind}")));
    }
}

/// AutostartDb: the per-user counter file of VMs with autostart or autostop.
fn autostart_db(env: &Env, ext: &str, add: bool) -> Result<(), String> {
    if env.autostart_db.is_empty() {
        return Err("The path to the autostart database is not set".into());
    }
    let path = PathBuf::from(&env.autostart_db).join(format!("{}.{ext}", env.user));
    let current = match std::fs::read_to_string(&path) {
        Ok(s) => s.trim().parse::<u32>().unwrap_or(0),
        Err(_) if add => 0,
        Err(e) => return Err(format!("VERR:{}", vrc_name(&e))),
    };
    let n = if add { current + 1 } else { current.saturating_sub(1) };
    let r = if n > 0 { std::fs::write(&path, n.to_string()) } else { std::fs::remove_file(&path) };
    r.map_err(|e| format!("VERR:{}", vrc_name(&e)))
}

fn mac_ok(mac: &str) -> bool {
    mac.len() == 12
        && mac.chars().all(|c| c.is_ascii_hexdigit())
        && u8::from_str_radix(&mac[1..2], 16).is_ok_and(|d| d & 1 == 0)
}

fn cpuid_leaf_ok(leaf: u32) -> bool {
    leaf < 0x20 || leaf.wrapping_sub(0x8000_0000) < 0x20 || leaf.wrapping_sub(0xc000_0000) < 0x10
}

fn port_mode_check(slot: u32, irq: u32, io: u32, serial: bool) -> Option<String> {
    let what = if serial { "serial" } else { "parallel" };
    if irq > 255 {
        return Some(format!("Invalid IRQ number of the {what} port {slot}: {irq} (must be in range [0, 255])"));
    }
    if io > 0xFFFF {
        return Some(format!("Invalid I/O port base address of the {what} port {slot}: {io} (must be in range [0, 0xFFFF])"));
    }
    None
}

fn apply(m: &mut Machine, idx: usize, op: &Op, env: &Env, out: &mut Vec<Msg>) -> Result<(), ()> {
    let (obj, ctx, line) = site(op);
    let fail = |out: &mut Vec<Msg>, code: (&'static str, u32), msg: String| {
        out.push(Msg::Com { msg, code, obj, ctx: ctx.clone(), line });
        Err(())
    };
    if let Some(p) = op.platform() {
        let ok = match p {
            mv::Platform::X86 => env.arch == PlatformArchitecture::X86,
            mv::Platform::Arm => env.arch == PlatformArchitecture::Arm,
            mv::Platform::Any => true,
        };
        if !ok {
            if let Some(e) = op.platform_mismatch_error() {
                out.push(Msg::Cli(e));
            }
            return Err(());
        }
    }
    if let Some(nic) = nic_index(op) {
        let max = max_network_adapters(m.hardware.platform.chipset);
        if let Some(msg) = mv::invalid_nic_message(nic, max) {
            out.push(Msg::Err(msg));
            return Ok(());
        }
    }
    if let Some(state) = env.saved
        && !allowed_when_saved(op)
    {
        out.push(Msg::Com {
            msg: format!("The machine is not mutable (state is {state})"),
            code: INVALID_VM_STATE,
            obj: Obj::Machine,
            ctx: ctx.clone(),
            line,
        });
        return Err(());
    }
    let max_cpus = vbox_model::validate::max_cpu_count(m.profile);
    let hw = &mut m.hardware;
    match op {
        Op::Warning(w) => out.push(Msg::Text(w.clone())),
        Op::Name(n) => {
            if crate::store::parse_uuid(n).is_some() {
                return fail(out, E_INVALIDARG, "A machine cannot have a UUID as its name".into());
            }
            m.name = n.clone();
        }
        Op::Groups(g) => {
            for grp in g {
                if !grp.is_empty() && vbox_model::validate::check_group(grp).is_err() {
                    return fail(out, E_INVALIDARG, format!("Invalid machine group '{grp}'"));
                }
            }
            let mut groups: Vec<String> = g.iter().filter(|x| !x.is_empty()).cloned().collect();
            if groups.is_empty() {
                groups.push("/".into());
            }
            m.groups = groups;
        }
        Op::Description(d) => m.description = d.clone(),
        Op::OsType(t) => m.os_type = find_ostype(t).map_or_else(|| t.clone(), |o| o.id.to_string()),
        Op::IconFile(_) => match env.files.get(&idx) {
            Some(Ok(data)) => set_hidden(m, "Icon", (!data.is_empty()).then(|| base64(data))),
            Some(Err(e)) => {
                out.extend(e.iter().map(|x| match x {
                    Msg::Err(s) => Msg::Err(s.clone()),
                    _ => Msg::Err(String::new()),
                }));
                return Err(());
            }
            None => return Err(()),
        },
        Op::Memory(v) => {
            if !(4..=2_097_152).contains(v) {
                return fail(out, E_INVALIDARG, format!("Invalid RAM size: {v} MB (must be in range [4, 2097152] MB)"));
            }
            hw.memory.size_mb = *v;
        }
        Op::PageFusion(b) => hw.memory.page_fusion = *b,
        Op::Vram(v) => {
            if *v > 256 {
                return fail(out, E_INVALIDARG, format!("Invalid VRAM size: {v} MB (must be in range [0, 256] MB)"));
            }
            hw.display.vram_mb = *v;
        }
        Op::Firmware(f) => {
            hw.firmware.kind = match f {
                mv::FirmwareType::Bios => FirmwareType::Bios,
                mv::FirmwareType::Efi => FirmwareType::Efi,
                mv::FirmwareType::Efi32 => FirmwareType::Efi32,
                mv::FirmwareType::Efi64 => FirmwareType::Efi64,
                mv::FirmwareType::EfiDual => FirmwareType::EfiDual,
            }
        }
        Op::Acpi(b) => hw.firmware.acpi = *b,
        Op::IoApic(b) => hw.firmware.ioapic = *b,
        Op::CpuIdPortabilityLevel(v) => hw.cpu.cpuid_portability_level = *v,
        Op::ParavirtProvider(p) => {
            hw.paravirt.provider = match p {
                mv::ParavirtProvider::None => ParavirtProvider::None,
                mv::ParavirtProvider::Default => ParavirtProvider::Default,
                mv::ParavirtProvider::Legacy => ParavirtProvider::Legacy,
                mv::ParavirtProvider::Minimal => ParavirtProvider::Minimal,
                mv::ParavirtProvider::HyperV => ParavirtProvider::HyperV,
                mv::ParavirtProvider::Kvm => ParavirtProvider::Kvm,
            }
        }
        Op::ParavirtDebug(s) => hw.paravirt.debug = s.clone(),
        Op::Cpus(n) => {
            if !(1..=max_cpus).contains(n) {
                return fail(out, E_INVALIDARG, format!("Invalid virtual CPU count: {n} (must be in range [1, {max_cpus}])"));
            }
            if hw.cpu.hotplug
                && let Some(&busy) = hw.cpu.attached.iter().find(|&&c| c >= *n)
            {
                return fail(
                    out,
                    E_INVALIDARG,
                    format!("There is still a CPU attached to socket {n}.Detach the CPU before removing the socket{}", {
                        let _ = busy;
                        ""
                    }),
                );
            }
            hw.cpu.count = *n;
        }
        Op::RtcUseUtc(b) => hw.platform.rtc_use_utc = *b,
        Op::CpuHotPlug(on) => {
            if *on && !hw.cpu.hotplug {
                hw.cpu.attached = (0..hw.cpu.count).collect();
            } else if !*on && hw.cpu.hotplug {
                if hw.cpu.attached.len() as u32 != hw.cpu.count {
                    return fail(
                        out,
                        E_INVALIDARG,
                        "CPU hotplugging can't be disabled because the maximum number of CPUs is not equal to the amount of CPUs attached".into(),
                    );
                }
                hw.cpu.attached.clear();
            }
            hw.cpu.hotplug = *on;
        }
        Op::CpuProfile(p) => hw.cpu.profile = p.clone(),
        Op::PlugCpu(c) => {
            if !hw.cpu.hotplug {
                return fail(out, E_INVALIDARG, "CPU hotplug is not enabled".into());
            }
            if *c >= hw.cpu.count {
                return fail(out, E_INVALIDARG, format!("CPU id exceeds number of possible CPUs [0:{}]", hw.cpu.count - 1));
            }
            if hw.cpu.attached.contains(c) {
                return fail(out, OBJECT_IN_USE, format!("CPU {c} is already attached"));
            }
            hw.cpu.attached.push(*c);
            hw.cpu.attached.sort_unstable();
        }
        Op::UnplugCpu(c) => {
            if !hw.cpu.hotplug {
                return fail(out, E_INVALIDARG, "CPU hotplug is not enabled".into());
            }
            if *c >= hw.cpu.count {
                return fail(
                    out,
                    E_INVALIDARG,
                    format!("CPU index exceeds maximum CPU count (must be in range [0:{}])", hw.cpu.count - 1),
                );
            }
            if !hw.cpu.attached.contains(c) {
                return fail(out, OBJECT_NOT_FOUND, format!("CPU {c} is not attached"));
            }
            if *c == 0 {
                return fail(out, E_INVALIDARG, "It is not possible to detach CPU 0".into());
            }
            hw.cpu.attached.retain(|x| x != c);
        }
        Op::CpuExecutionCap(v) => {
            if !(1..=100).contains(v) {
                return fail(out, E_INVALIDARG, format!("Invalid CPU execution cap value: {v} (must be in range [1, 100])"));
            }
            hw.cpu.execution_cap = *v;
        }
        Op::GraphicsController(g) => {
            hw.display.controller = match g {
                mv::GraphicsController::Null => GraphicsControllerType::None,
                mv::GraphicsController::VBoxVga => GraphicsControllerType::VBoxVga,
                mv::GraphicsController::VmSvga => GraphicsControllerType::VmSvga,
                mv::GraphicsController::VBoxSvga => GraphicsControllerType::VBoxSvga,
                mv::GraphicsController::QemuRamFb => GraphicsControllerType::QemuRamFb,
            }
        }
        Op::MonitorCount(n) => {
            if !(1..=64).contains(n) {
                return fail(out, E_INVALIDARG, format!("Invalid monitor count: {n} (must be in range [1, 64])"));
            }
            hw.display.monitors = *n;
        }
        Op::Accelerate3d(b) => hw.display.accelerate_3d = *b,
        Op::FirmwareLogoFadeIn(b) => hw.firmware.logo_fade_in = *b,
        Op::FirmwareLogoFadeOut(b) => hw.firmware.logo_fade_out = *b,
        Op::FirmwareLogoDisplayTime(v) => hw.firmware.logo_display_time_ms = *v,
        Op::FirmwareLogoImagePath(p) => hw.firmware.logo_image_path = p.clone(),
        Op::FirmwareBootMenu(b) => {
            hw.firmware.boot_menu = match b {
                mv::BootMenuMode::Disabled => BootMenuMode::Disabled,
                mv::BootMenuMode::MenuOnly => BootMenuMode::MenuOnly,
                mv::BootMenuMode::MessageAndMenu => BootMenuMode::MessageAndMenu,
            }
        }
        Op::FirmwareApic(a) => {
            hw.firmware.apic_mode = match a {
                mv::ApicMode::Disabled => ApicMode::Disabled,
                mv::ApicMode::Apic => ApicMode::Apic,
                mv::ApicMode::X2Apic => ApicMode::X2Apic,
            }
        }
        Op::FirmwareSystemTimeOffset(v) => hw.firmware.time_offset_ms = *v,
        Op::FirmwarePxeDebug(b) => hw.firmware.pxe_debug = *b,
        Op::SystemUuidLe(b) => hw.firmware.smbios_uuid_little_endian = *b,
        Op::FirmwareAutoSerialNumGen(b) => hw.firmware.auto_serial_number = *b,
        Op::Boot { position, device } => {
            if !(1..=4).contains(position) {
                return fail(out, E_INVALIDARG, format!("Invalid boot position: {position} (must be in range [1, 4])"));
            }
            hw.boot_order.resize(BOOT_POSITIONS, BootDevice::None);
            hw.boot_order[*position as usize - 1] = match device {
                mv::BootDevice::None => BootDevice::None,
                mv::BootDevice::Floppy => BootDevice::Floppy,
                mv::BootDevice::Dvd => BootDevice::Dvd,
                mv::BootDevice::Disk => BootDevice::HardDisk,
                mv::BootDevice::Net => BootDevice::Network,
            };
        }
        Op::NicTraceFile { nic, file } => nic_mut(m, *nic).trace_file = file.clone(),
        Op::NicTrace { nic, enabled } => nic_mut(m, *nic).trace_enabled = *enabled,
        Op::NicProperty { nic, name, value } => {
            let a = nic_mut(m, *nic);
            if value.is_empty() {
                a.generic_properties.remove(name);
            } else {
                a.generic_properties.insert(name.clone(), value.clone());
            }
        }
        Op::NicType { nic, nic_type } => {
            nic_mut(m, *nic).vmware_device = None;
            nic_mut(m, *nic).kind = match nic_type {
                mv::NicType::Am79C970A => NetworkAdapterType::Am79C970A,
                mv::NicType::Am79C973 => NetworkAdapterType::Am79C973,
                mv::NicType::Am79C960 => NetworkAdapterType::Am79C960,
                mv::NicType::I82540EM => NetworkAdapterType::I82540EM,
                mv::NicType::I82543GC => NetworkAdapterType::I82543GC,
                mv::NicType::I82545EM => NetworkAdapterType::I82545EM,
                mv::NicType::I82583V => NetworkAdapterType::I82583V,
                mv::NicType::I82574 => NetworkAdapterType::I82574,
                mv::NicType::Virtio => NetworkAdapterType::Virtio,
                mv::NicType::Ne1000 => NetworkAdapterType::Ne1000,
                mv::NicType::Ne2000 => NetworkAdapterType::Ne2000,
                mv::NicType::Wd8003 => NetworkAdapterType::Wd8003,
                mv::NicType::Wd8013 => NetworkAdapterType::Wd8013,
                mv::NicType::Elnk2 => NetworkAdapterType::Elnk2,
                mv::NicType::Elnk1 => NetworkAdapterType::Elnk1,
                mv::NicType::UsbNet => NetworkAdapterType::UsbNet,
            }
        }
        Op::NicSpeed { nic, kbps } => nic_mut(m, *nic).line_speed_kbps = *kbps,
        Op::NicBootPriority { nic, priority } => {
            if *priority > 4 {
                out.push(Msg::Err(format!("Invalid boot priority '{priority}' specfied for NIC {nic}")));
                return Err(());
            }
            nic_mut(m, *nic).boot_priority = *priority;
        }
        Op::NicPromisc { nic, policy } => {
            nic_mut(m, *nic).promisc_policy = match policy {
                mv::PromiscPolicy::Deny => PromiscModePolicy::Deny,
                mv::PromiscPolicy::AllowNetwork => PromiscModePolicy::AllowNetwork,
                mv::PromiscPolicy::AllowAll => PromiscModePolicy::AllowAll,
            }
        }
        Op::NicBandwidthGroup { nic, group } => match group {
            None => nic_mut(m, *nic).bandwidth_group.clear(),
            Some(g) => {
                if !hw.io.bandwidth_groups.iter().any(|b| &b.name == g) {
                    return fail(out, OBJECT_NOT_FOUND, format!("Could not find a bandwidth group named '{g}'"));
                }
                nic_mut(m, *nic).bandwidth_group = g.clone();
            }
        },
        Op::Nic { nic, attachment } => {
            let a = nic_mut(m, *nic);
            let t = match attachment {
                mv::NicAttachment::None => {
                    a.enabled = false;
                    return Ok(());
                }
                mv::NicAttachment::Null => NetworkAttachmentType::Null,
                mv::NicAttachment::Nat => NetworkAttachmentType::Nat,
                mv::NicAttachment::Bridged => NetworkAttachmentType::Bridged,
                mv::NicAttachment::Internal => NetworkAttachmentType::Internal,
                mv::NicAttachment::HostOnly => NetworkAttachmentType::HostOnly,
                mv::NicAttachment::HostOnlyNetwork => NetworkAttachmentType::HostOnlyNetwork,
                mv::NicAttachment::Generic => NetworkAttachmentType::Generic,
                mv::NicAttachment::NatNetwork => NetworkAttachmentType::NatNetwork,
                mv::NicAttachment::Cloud => NetworkAttachmentType::Cloud,
            };
            a.enabled = true;
            a.attachment = t;
            if t == NetworkAttachmentType::Internal && a.internal_network.is_empty() {
                a.internal_network = "intnet".into();
            }
            if t == NetworkAttachmentType::NatNetwork && a.nat_network.is_empty() {
                a.nat_network = "NatNetwork".into();
            }
        }
        Op::CableConnected { nic, connected } => nic_mut(m, *nic).cable_connected = *connected,
        Op::BridgeAdapter { nic, adapter } => {
            let a = nic_mut(m, *nic);
            let v = adapter.clone().unwrap_or_default();
            if v.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::Bridged {
                return fail(out, E_FAIL, "Empty or null bridged interface name is not valid".into());
            }
            a.bridged_interface = v.clone();
            if !v.is_empty() {
                verify_interface(&v, false, env, out);
            }
        }
        Op::CloudNetwork { nic, network } => {
            let a = nic_mut(m, *nic);
            let v = network.clone().unwrap_or_default();
            if v.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::Cloud {
                return fail(out, E_FAIL, "Empty or null Cloud network name is not valid".into());
            }
            a.cloud_network = v;
        }
        Op::HostOnlyAdapter { nic, adapter } => {
            let a = nic_mut(m, *nic);
            let v = adapter.clone().unwrap_or_default();
            if v.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::HostOnly {
                return fail(out, E_FAIL, "Empty or null host only interface name is not valid".into());
            }
            a.host_only_interface = v.clone();
            if !v.is_empty() {
                verify_interface(&v, true, env, out);
            }
        }
        Op::HostOnlyNetwork { nic, network } => {
            let a = nic_mut(m, *nic);
            let v = network.clone().unwrap_or_default();
            if v.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::HostOnlyNetwork {
                return fail(out, E_FAIL, "Empty or null host only Network name is not valid".into());
            }
            a.host_only_network = v;
        }
        Op::IntNet { nic, network } => {
            let a = nic_mut(m, *nic);
            let v = network.clone().unwrap_or_default();
            if v.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::Internal {
                return fail(out, E_FAIL, "Empty or null internal network name is not valid".into());
            }
            a.internal_network = v;
        }
        Op::NicGenericDriver { nic, driver } => nic_mut(m, *nic).generic_driver = driver.clone(),
        Op::NatNetwork { nic, network } => {
            let a = nic_mut(m, *nic);
            if network.is_empty() && a.enabled && a.attachment == NetworkAttachmentType::NatNetwork {
                return fail(out, E_FAIL, "Empty or null NAT network name is not valid".into());
            }
            a.nat_network = network.clone();
        }
        Op::NatNet { nic, network } => nic_mut(m, *nic).nat.network = network.clone(),
        Op::NatBindIp { nic, ip } => {
            if !ip.is_empty() {
                match ip.parse::<std::net::Ipv4Addr>() {
                    Err(_) => return fail(out, E_INVALIDARG, format!("Invalid IPv4 address \"{ip}\"")),
                    Ok(a) if a.is_multicast() => return fail(out, E_INVALIDARG, format!("Cannot bind to a multicast address {ip}")),
                    Ok(_) => {}
                }
            }
            nic_mut(m, *nic).nat.bind_ip = ip.clone();
        }
        Op::NatSettings { nic, settings } => {
            let n = &mut nic_mut(m, *nic).nat;
            n.mtu = settings.mtu;
            n.sock_snd = settings.sock_snd;
            n.sock_rcv = settings.sock_rcv;
            n.tcp_snd = settings.tcp_snd;
            n.tcp_rcv = settings.tcp_rcv;
        }
        Op::NatPfAdd { nic, rule } => {
            let proto = match rule.proto {
                mv::NatProtocol::Tcp => NatProtocol::Tcp,
                mv::NatProtocol::Udp => NatProtocol::Udp,
            };
            if let Some(ch) = rule.name.chars().find(|c| *c == ',') {
                return fail(out, E_INVALIDARG, format!("'{ch}' - invalid character in NAT rule name"));
            }
            let n = &mut nic_mut(m, *nic).nat;
            for r in &n.port_forwards {
                if r.name == rule.name {
                    return fail(out, E_INVALIDARG, "A NAT rule of this name already exists".into());
                }
                if r.host_ip == rule.host_ip && r.host_port == rule.host_port && r.protocol == proto {
                    return fail(out, E_INVALIDARG, "A NAT rule for this host port and this host IP already exists".into());
                }
            }
            n.port_forwards.push(PortForward {
                name: rule.name.clone(),
                protocol: proto,
                host_ip: rule.host_ip.clone(),
                host_port: rule.host_port,
                guest_ip: rule.guest_ip.clone(),
                guest_port: rule.guest_port,
            });
            n.port_forwards.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Op::NatPfDelete { nic, name } => {
            let n = &mut nic_mut(m, *nic).nat;
            let before = n.port_forwards.len();
            n.port_forwards.retain(|r| &r.name != name);
            if n.port_forwards.len() == before {
                out.push(Msg::NoInfo { code: ("NS_ERROR_INVALID_ARG", E_INVALIDARG.1), text: "Invalid argument value", ctx, line });
                return Err(());
            }
        }
        Op::NatAliasMode { nic, mode } => {
            let slot = nic.saturating_sub(1);
            if slot >= max_network_adapters(hw.platform.chipset) {
                out.push(Msg::NoInfo {
                    code: ("NS_ERROR_INVALID_ARG", E_INVALIDARG.1),
                    text: "Invalid argument value",
                    ctx: "GetNetworkAdapter(GetOptState.uIndex - 1, nic.asOutParam())".into(),
                    line: 2296,
                });
                return Err(());
            }
            let n = &mut nic_mut(m, *nic).nat;
            n.alias_log = mode & mv::NAT_ALIAS_LOG != 0;
            n.alias_proxy_only = mode & mv::NAT_ALIAS_PROXY_ONLY != 0;
            n.alias_use_same_ports = mode & mv::NAT_ALIAS_USE_SAME_PORTS != 0;
        }
        Op::NatTftpPrefix { nic, prefix } => nic_mut(m, *nic).nat.tftp_prefix = prefix.clone(),
        Op::NatTftpFile { nic, file } => nic_mut(m, *nic).nat.tftp_boot_file = file.clone(),
        Op::NatTftpServer { nic, server } => nic_mut(m, *nic).nat.tftp_next_server = server.clone(),
        Op::NatDnsPassDomain { nic, enabled } => nic_mut(m, *nic).nat.dns_pass_domain = *enabled,
        Op::NatDnsProxy { nic, enabled } => nic_mut(m, *nic).nat.dns_proxy = *enabled,
        Op::NatDnsHostResolver { nic, enabled } => nic_mut(m, *nic).nat.dns_use_host_resolver = *enabled,
        Op::NatLocalhostReachable { nic, enabled } => nic_mut(m, *nic).nat.localhost_reachable = *enabled,
        Op::NatForwardBroadcast { nic, enabled } => nic_mut(m, *nic).nat.forward_broadcast = *enabled,
        Op::NatEnableTftp { nic, enabled } => nic_mut(m, *nic).nat.enable_tftp = *enabled,
        Op::MacAddress { nic, mac } => {
            let v = match mac {
                None => generate_mac(),
                Some(s) => {
                    if !mac_ok(s) {
                        return fail(out, E_INVALIDARG, "Invalid MAC address format".into());
                    }
                    s.to_ascii_uppercase()
                }
            };
            nic_mut(m, *nic).mac_address = v;
        }
        Op::Mouse(p) => {
            hw.hid.pointing = match p {
                mv::PointingHid::Ps2Mouse => PointingHidType::Ps2Mouse,
                mv::PointingHid::UsbMouse => PointingHidType::UsbMouse,
                mv::PointingHid::UsbTablet => PointingHidType::UsbTablet,
                mv::PointingHid::UsbMultiTouch => PointingHidType::UsbMultiTouch,
                mv::PointingHid::UsbMultiTouchScreenPlusPad => PointingHidType::UsbMultiTouchScreenPlusPad,
                mv::PointingHid::None => PointingHidType::None,
            };
            if p.needs_usb() {
                ensure_usb_for_hid(m);
            }
        }
        Op::Keyboard(k) => {
            hw.hid.keyboard = match k {
                mv::KeyboardHid::Ps2 => KeyboardHidType::Ps2Keyboard,
                mv::KeyboardHid::Usb => KeyboardHidType::UsbKeyboard,
                mv::KeyboardHid::None => KeyboardHidType::None,
            };
            if k.needs_usb() {
                ensure_usb_for_hid(m);
            }
        }
        Op::UartMode { port, mode } => {
            let u = uart_mut(m, *port);
            let (pm, server, path) = match mode {
                mv::UartMode::Disconnected => (PortMode::Disconnected, u.server, None),
                mv::UartMode::Server(p) => (PortMode::HostPipe, true, Some(p)),
                mv::UartMode::Client(p) => (PortMode::HostPipe, false, Some(p)),
                mv::UartMode::TcpServer(p) => (PortMode::Tcp, true, Some(p)),
                mv::UartMode::TcpClient(p) => (PortMode::Tcp, false, Some(p)),
                mv::UartMode::File(p) => (PortMode::RawFile, u.server, Some(p)),
                mv::UartMode::Device(p) => (PortMode::HostDevice, u.server, Some(p)),
            };
            if let Some(p) = path {
                u.path = p.clone();
            }
            u.mode = pm;
            u.server = server;
        }
        Op::UartType { port, uart_type } => {
            uart_mut(m, *port).uart = match uart_type {
                mv::UartType::U16450 => UartType::U16450,
                mv::UartType::U16550A => UartType::U16550A,
                mv::UartType::U16750 => UartType::U16750,
            }
        }
        Op::Uart { port, config } => {
            let u = uart_mut(m, *port);
            match config {
                mv::PortConfig::Off => u.enabled = false,
                mv::PortConfig::On { io_base, irq } => {
                    if let Some(msg) = port_mode_check(u.slot, *irq, *io_base, true) {
                        return fail(out, E_INVALIDARG, msg);
                    }
                    u.irq = *irq;
                    u.io_address = *io_base;
                    u.enabled = true;
                }
            }
        }
        Op::LptMode { port, path } => lpt_mut(m, *port).path = path.clone(),
        Op::Lpt { port, config } => {
            let l = lpt_mut(m, *port);
            match config {
                mv::PortConfig::Off => l.enabled = false,
                mv::PortConfig::On { io_base, irq } => {
                    if let Some(msg) = port_mode_check(l.slot, *irq, *io_base, false) {
                        return fail(out, E_INVALIDARG, msg);
                    }
                    l.irq = *irq;
                    l.io_base = *io_base;
                    l.enabled = true;
                }
            }
        }
        Op::GuestMemoryBalloon(v) => {
            if *v > 2_097_152 {
                return fail(out, E_INVALIDARG, format!("Invalid memory balloon size: {v} MB (must be in range [0, 2097152] MB)"));
            }
            hw.memory_balloon_mb = *v;
        }
        Op::AudioController(a) => {
            let (c, codec) = match a {
                mv::AudioController::Sb16 => (AudioControllerType::Sb16, AudioCodecType::Sb16),
                mv::AudioController::Ac97 => (AudioControllerType::Ac97, AudioCodecType::Stac9700),
                mv::AudioController::Hda => (AudioControllerType::Hda, AudioCodecType::Stac9221),
            };
            if hw.audio.controller != c {
                hw.audio.controller = c;
                hw.audio.codec = codec;
            }
            hw.audio.vmware_device = None;
        }
        Op::AudioCodec(c) => {
            hw.audio.codec = match c {
                mv::AudioCodec::Sb16 => AudioCodecType::Sb16,
                mv::AudioCodec::Stac9700 => AudioCodecType::Stac9700,
                mv::AudioCodec::Ad1980 => AudioCodecType::Ad1980,
                mv::AudioCodec::Stac9221 => AudioCodecType::Stac9221,
            }
        }
        Op::AudioDriver(d) => {
            hw.audio.driver = match d {
                mv::AudioDriver::Null => AudioDriverType::Null,
                mv::AudioDriver::Default => AudioDriverType::Default,
                mv::AudioDriver::Oss => AudioDriverType::Oss,
                mv::AudioDriver::Alsa => AudioDriverType::Alsa,
                mv::AudioDriver::Pulse => AudioDriverType::Pulse,
            }
        }
        Op::AudioEnabled(b) => hw.audio.enabled = *b,
        Op::AudioIn(b) => hw.audio.enabled_in = *b,
        Op::AudioOut(b) => hw.audio.enabled_out = *b,
        Op::ClipboardMode(c) => {
            let v = match c {
                mv::ClipboardMode::Disabled => "Disabled",
                mv::ClipboardMode::HostToGuest => "HostToGuest",
                mv::ClipboardMode::GuestToHost => "GuestToHost",
                mv::ClipboardMode::Bidirectional => "Bidirectional",
            };
            hw.clipboard_mode = v.parse().expect("listed mode");
            set_hidden(m, "Clipboard", None);
        }
        Op::ClipboardFileTransfers(b) => {
            hw.clipboard_file_transfers = *b;
            set_hidden(m, "ClipboardFileTransfers", None);
        }
        Op::DragAndDrop(d) => {
            let v = match d {
                mv::DndMode::Disabled => "Disabled",
                mv::DndMode::HostToGuest => "HostToGuest",
                mv::DndMode::GuestToHost => "GuestToHost",
                mv::DndMode::Bidirectional => "Bidirectional",
            };
            hw.drag_and_drop = v.parse().expect("listed mode");
            set_hidden(m, "DnD", None);
        }
        Op::VrdeProperty { name, value } => {
            if value.is_empty() {
                hw.vrde.properties.remove(name);
            } else {
                hw.vrde.properties.insert(name.clone(), value.clone());
            }
        }
        Op::VrdePort(p) => {
            hw.vrde.properties.insert("TCP/Ports".into(), p.clone());
        }
        Op::VrdeAddress(a) => {
            if a.is_empty() {
                hw.vrde.properties.remove("TCP/Address");
            } else {
                hw.vrde.properties.insert("TCP/Address".into(), a.clone());
            }
        }
        Op::VrdeAuthType(a) => {
            hw.vrde.auth_type = match a {
                mv::VrdeAuthType::Null => AuthType::Null,
                mv::VrdeAuthType::External => AuthType::External,
                mv::VrdeAuthType::Guest => AuthType::Guest,
            }
        }
        Op::VrdeAuthLibrary(l) => hw.vrde.auth_library = l.clone().unwrap_or_default(),
        Op::VrdeMultiCon(b) => hw.vrde.allow_multi_connection = *b,
        Op::VrdeReuseCon(b) => hw.vrde.reuse_single_connection = *b,
        Op::VrdeVideoChannel(b) => {
            hw.vrde.properties.insert("VideoChannel/Enabled".into(), b.to_string());
        }
        Op::VrdeVideoChannelQuality(q) => {
            hw.vrde.properties.insert("VideoChannel/Quality".into(), q.clone());
        }
        Op::VrdeExtPack(e) => {
            let v = e.clone().unwrap_or_default();
            if !v.is_empty() && v != "Built-in-VBoxVRDP" {
                return fail(out, E_FAIL, format!("The extension pack '{v}' does not exist"));
            }
            hw.vrde.ext_pack = v;
        }
        Op::Vrde(b) => hw.vrde.enabled = *b,
        Op::UsbRename { from, to } => {
            let mut renamed = false;
            for c in &mut hw.usb.controllers {
                if &c.name == from {
                    c.name = to.clone();
                    renamed = true;
                }
            }
            if !renamed {
                out.push(Msg::Err("Invalid --usbrename parameters, nothing renamed".into()));
                return Err(());
            }
        }
        Op::UsbXhci(b) => set_usb(m, UsbControllerType::Xhci, "xHCI", *b),
        Op::UsbEhci(b) => set_usb(m, UsbControllerType::Ehci, "EHCI", *b),
        Op::UsbOhci(b) => set_usb(m, UsbControllerType::Ohci, "OHCI", *b),
        Op::SnapshotFolder(f) => {
            if m.snapshot.is_some() {
                return fail(
                    out,
                    E_FAIL,
                    "The snapshot folder of a machine with snapshots cannot be changed (please delete all snapshots first)".into(),
                );
            }
            m.snapshot_folder = f.clone().unwrap_or_default();
        }
        Op::TeleporterEnabled(b) => set_hidden(m, "Teleporter/Enabled", b.then(|| "true".into())),
        Op::TeleporterPort(p) => {
            if *p > 65535 {
                return fail(out, E_INVALIDARG, format!("Invalid port number {p}"));
            }
            set_hidden(m, "Teleporter/Port", (*p != 0).then(|| p.to_string()));
        }
        Op::TeleporterAddress(a) => set_hidden(m, "Teleporter/Address", (!a.is_empty()).then(|| a.clone())),
        Op::TeleporterPassword(p) => set_hidden(m, "Teleporter/Password", (!p.is_empty()).then(|| p.clone())),
        Op::TeleporterPasswordFile(_) => match env.files.get(&idx) {
            Some(Ok(p)) => {
                let p = String::from_utf8_lossy(p).into_owned();
                set_hidden(m, "Teleporter/Password", (!p.is_empty()).then_some(p));
            }
            Some(Err(e)) => {
                for x in e {
                    if let Msg::Err(s) = x {
                        out.push(Msg::Err(s.clone()));
                    }
                }
                return Err(());
            }
            None => return Err(()),
        },
        Op::TracingEnabled(b) => set_hidden(m, "Tracing/Enabled", b.then(|| "true".into())),
        Op::TracingConfig(c) => set_hidden(m, "Tracing/Config", (!c.is_empty()).then(|| c.clone())),
        Op::TracingAllowVmAccess(b) => set_hidden(m, "Tracing/AllowVMAccess", b.then(|| "true".into())),
        Op::HardwareUuid(s) => match crate::store::parse_uuid(s) {
            Some(u) if !u.is_nil() => hw.hardware_uuid = if u == m.uuid { None } else { Some(u) },
            _ => {
                out.push(Msg::NoInfo { code: ("NS_ERROR_INVALID_ARG", E_INVALIDARG.1), text: "Invalid argument value", ctx, line });
                return Err(());
            }
        },
        Op::IoCache(b) => hw.io.cache_enabled = *b,
        Op::IoCacheSize(v) => hw.io.cache_size_mb = *v,
        Op::Chipset(c) => {
            let new = match c {
                mv::Chipset::Piix3 => ChipsetType::Piix3,
                mv::Chipset::Ich9 => ChipsetType::Ich9,
                mv::Chipset::ArmV8Virtual => ChipsetType::Armv8Virtual,
            };
            if new == ChipsetType::Ich9 && !hw.firmware.ioapic {
                out.push(Msg::Text("*** I/O APIC must be enabled for ICH9, enabling. ***\n".into()));
                hw.firmware.ioapic = true;
            }
            hw.platform.chipset = new;
            let max = max_network_adapters(new);
            hw.network_adapters.retain(|a| a.slot < max);
        }
        Op::Iommu(t) => {
            hw.platform.iommu = match t {
                mv::IommuType::None => IommuType::None,
                mv::IommuType::Amd => IommuType::Amd,
                mv::IommuType::Intel => IommuType::Intel,
                mv::IommuType::Automatic => IommuType::Automatic,
            }
        }
        Op::TpmType(t) => {
            let v = match t {
                mv::TpmType::None => None,
                mv::TpmType::V1_2 => Some("v1_2"),
                mv::TpmType::V2_0 => Some("v2_0"),
                mv::TpmType::Host => Some("Host"),
                mv::TpmType::Swtpm => Some("Swtpm"),
            };
            set_hidden(m, "TPM/Type", v.map(str::to_string));
        }
        Op::TpmLocation(l) => set_hidden(m, "TPM/Location", (!l.is_empty()).then(|| l.clone())),
        Op::Recording(b) => set_hidden(m, "Recording/Enabled", b.then(|| "true".into())),
        Op::RecordingScreens(s) => {
            let monitors = hw.display.monitors;
            let v = match s {
                mv::RecordingScreens::All => "all".to_string(),
                mv::RecordingScreens::None => "none".to_string(),
                mv::RecordingScreens::List(l) => {
                    if l.iter().any(|x| *x >= monitors) {
                        out.push(Msg::Err("Invalid list of screens specified\n".into()));
                        return Err(());
                    }
                    l.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
                }
            };
            set_hidden(m, "Recording/Screens", Some(v));
        }
        Op::RecordingFile(f) => set_hidden(m, "Recording/File", (!f.is_empty()).then(|| f.clone())),
        Op::RecordingVideoResolution { width, height } => {
            set_hidden(m, "Recording/Width", Some(width.to_string()));
            set_hidden(m, "Recording/Height", Some(height.to_string()));
        }
        Op::RecordingVideoRate(v) => set_hidden(m, "Recording/Rate", Some(v.to_string())),
        Op::RecordingVideoFps(v) => set_hidden(m, "Recording/FPS", Some(v.to_string())),
        Op::RecordingVideoScalingMode(s) => {
            let v = match s {
                mv::RecordingScalingMode::None => "None",
                mv::RecordingScalingMode::NearestNeighbor => "NearestNeighbor",
                mv::RecordingScalingMode::Bilinear => "Bilinear",
                mv::RecordingScalingMode::Bicubic => "Bicubic",
            };
            set_hidden(m, "Recording/ScalingMode", Some(v.into()));
        }
        Op::RecordingMaxTime(v) => set_hidden(m, "Recording/MaxTime", Some(v.to_string())),
        Op::RecordingMaxSize(v) => set_hidden(m, "Recording/MaxSize", Some(v.to_string())),
        Op::RecordingOptions(o) => set_hidden(m, "Recording/Options", (!o.is_empty()).then(|| o.clone())),
        Op::AutostartEnabled(b) => {
            let cur = hidden(m, "Autostart/Enabled").is_some();
            if cur != *b {
                if let Err(e) = autostart_db(env, "start", *b) {
                    let msg = match e.strip_prefix("VERR:") {
                        Some(vrc) => format!(
                            "{} machine '{}' {} the autostart database failed with {vrc}",
                            if *b { "Adding" } else { "Removing" },
                            m.name,
                            if *b { "to" } else { "from" }
                        ),
                        None => e,
                    };
                    return fail(out, E_FAIL, msg);
                }
                set_hidden(m, "Autostart/Enabled", b.then(|| "true".into()));
            }
        }
        Op::AutostartDelay(d) => set_hidden(m, "Autostart/Delay", (*d != 0).then(|| d.to_string())),
        Op::AutostopType(t) => {
            let v = match t {
                mv::AutostopType::Disabled => None,
                mv::AutostopType::SaveState => Some("SaveState"),
                mv::AutostopType::PowerOff => Some("PowerOff"),
                mv::AutostopType::AcpiShutdown => Some("AcpiShutdown"),
            };
            let cur = hidden(m, "Autostop/Type").is_some();
            if cur != v.is_some()
                && let Err(e) = autostart_db(env, "stop", v.is_some())
            {
                let msg = match e.strip_prefix("VERR:") {
                    Some(vrc) => format!(
                        "{} machine '{}' {} the autostop database failed with {vrc}",
                        if v.is_some() { "Adding" } else { "Removing" },
                        m.name,
                        if v.is_some() { "to" } else { "from" }
                    ),
                    None => e,
                };
                return fail(out, E_FAIL, msg);
            }
            set_hidden(m, "Autostop/Type", v.map(str::to_string));
        }
        Op::PciAttach { host, guest } => {
            if hw.platform.chipset != ChipsetType::Ich9 {
                return fail(out, E_INVALIDARG, "Host PCI attachment only supported with ICH9 chipset".into());
            }
            let key = format!("PCI/{host:08x}");
            if hidden(m, &key).is_some() {
                return fail(out, E_INVALIDARG, "Device with host PCI address already attached to this VM".into());
            }
            set_hidden(m, &key, Some(format!("{guest:08x}")));
        }
        Op::PciDetach { host } => {
            let key = format!("PCI/{host:08x}");
            if hidden(m, &key).is_none() {
                return fail(out, OBJECT_NOT_FOUND, format!("No host PCI device {host:08x} attached"));
            }
            set_hidden(m, &key, None);
        }
        Op::UsbCardReader(b) => set_hidden(m, "USBCardReader", b.then(|| "true".into())),
        Op::DefaultFrontend(f) => set_hidden(m, "DefaultFrontend", (!f.is_empty()).then(|| f.clone())),
        Op::VmProcessPriority(p) => {
            let v = match p {
                mv::VmProcPriority::Default => None,
                mv::VmProcPriority::Flat => Some("Flat"),
                mv::VmProcPriority::Low => Some("Low"),
                mv::VmProcPriority::Normal => Some("Normal"),
                mv::VmProcPriority::High => Some("High"),
            };
            set_hidden(m, "VMProcessPriority", v.map(str::to_string));
        }
        Op::VmExecutionEngine(e) => {
            let v = match e {
                mv::VmExecEngine::Default => None,
                mv::VmExecEngine::HwVirt => Some("HwVirt"),
                mv::VmExecEngine::NativeApi => Some("NativeApi"),
                mv::VmExecEngine::Interpreter => Some("Interpreter"),
                mv::VmExecEngine::Recompiler => Some("Recompiler"),
            };
            if matches!(e, mv::VmExecEngine::Interpreter | mv::VmExecEngine::Recompiler) {
                return fail(out, NOT_SUPPORTED, "The selected execution engine is not supported on this host".into());
            }
            set_hidden(m, "VMExecutionEngine", v.map(str::to_string));
        }
        Op::TestingEnabled(b) => testing(m, "TestingEnabled", if *b { "1" } else { "" }),
        Op::TestingMmio(b) => testing(m, "TestingMMIO", if *b { "1" } else { "" }),
        Op::TestingCfgDword { index, value } => {
            if *index > 9 {
                out.push(Msg::Err(format!("--testing-cfg-dword index {index} is out of range: 0 thru 9")));
                return Err(());
            }
            testing(m, &format!("TestingCfgDword{index}"), &value.to_string());
        }
        Op::GuestDebugProvider(p) => {
            let v = match p {
                mv::GuestDebugProvider::None => None,
                mv::GuestDebugProvider::Native => Some("Native"),
                mv::GuestDebugProvider::Gdb => Some("GDB"),
                mv::GuestDebugProvider::Kd => Some("KD"),
            };
            set_hidden(m, "GuestDebug/Provider", v.map(str::to_string));
        }
        Op::GuestDebugIoProvider(p) => {
            let v = match p {
                mv::GuestDebugIoProvider::None => None,
                mv::GuestDebugIoProvider::Tcp => Some("TCP"),
                mv::GuestDebugIoProvider::Udp => Some("UDP"),
                mv::GuestDebugIoProvider::Ipc => Some("IPC"),
            };
            set_hidden(m, "GuestDebug/IoProvider", v.map(str::to_string));
        }
        Op::GuestDebugAddress(a) => set_hidden(m, "GuestDebug/Address", (!a.is_empty()).then(|| a.clone())),
        Op::GuestDebugPort(p) => set_hidden(m, "GuestDebug/Port", Some(p.to_string())),
        Op::NestedHwVirt(b) => match env.arch {
            PlatformArchitecture::X86 => hw.cpu.x86.nested_hw_virt = *b,
            PlatformArchitecture::Arm => hw.cpu.arm.nested_hw_virt = *b,
        },
        Op::X86Apic(b) => hw.cpu.x86.apic = *b,
        Op::X86CpuIdRemove { leaf, subleaf, .. } => {
            if *subleaf != 0 && *subleaf != u32::MAX {
                return fail(out, E_INVALIDARG, format!("Currently only aSubIdx values 0 and 0xffffffff are supported: {subleaf:#x}"));
            }
            if !cpuid_leaf_ok(*leaf) {
                return fail(out, E_INVALIDARG, format!("CpuId override leaf {leaf:#x} is out of range"));
            }
            hw.cpu.x86.cpuid_leaves.retain(|l| !(l.leaf == *leaf && (*subleaf == u32::MAX || l.subleaf == *subleaf)));
        }
        Op::X86CpuIdRemoveAll => hw.cpu.x86.cpuid_leaves.clear(),
        Op::X86Hpet(b) => hw.platform.hpet = *b,
        Op::X86HwVirtEx(b) => hw.cpu.x86.hw_virt_ex = *b,
        Op::X86IbpbOnVmEntry(b) => hw.cpu.x86.ibpb_on_vm_entry = *b,
        Op::X86IbpbOnVmExit(b) => hw.cpu.x86.ibpb_on_vm_exit = *b,
        Op::X86L1dFlushOnSched(b) => hw.cpu.x86.l1d_flush_on_sched = *b,
        Op::X86L1dFlushOnVmEntry(b) => hw.cpu.x86.l1d_flush_on_vm_entry = *b,
        Op::X86LargePages(b) => hw.cpu.x86.large_pages = *b,
        Op::X86LongMode(b) => hw.cpu.x86.long_mode = Some(*b),
        Op::X86MdsClearOnSched(b) => hw.cpu.x86.mds_clear_on_sched = *b,
        Op::X86MdsClearOnVmEntry(b) => hw.cpu.x86.mds_clear_on_vm_entry = *b,
        Op::X86NestedPaging(b) => hw.cpu.x86.nested_paging = *b,
        Op::X86Pae(b) => hw.cpu.x86.pae = *b,
        Op::X86CpuIdSet { leaf, subleaf, regs } => {
            if *subleaf != 0 && *subleaf != u32::MAX {
                return fail(out, E_INVALIDARG, format!("Currently only aSubIdx values 0 and 0xffffffff are supported: {subleaf:#x}"));
            }
            if !cpuid_leaf_ok(*leaf) {
                return fail(out, E_INVALIDARG, format!("CpuId override leaf {leaf:#x} is out of range"));
            }
            let sub = if *subleaf == u32::MAX { 0 } else { *subleaf };
            let leaves = &mut hw.cpu.x86.cpuid_leaves;
            leaves.retain(|l| !(l.leaf == *leaf && l.subleaf == sub));
            if leaves.len() >= 256 {
                return fail(out, E_FAIL, "Max of 256 CPUID override leaves reached".into());
            }
            leaves.push(CpuIdLeaf { leaf: *leaf, subleaf: sub, eax: regs[0], ebx: regs[1], ecx: regs[2], edx: regs[3] });
            leaves.sort_by_key(|l| (l.leaf, l.subleaf));
        }
        Op::X86SpecCtrl(b) => hw.cpu.x86.spec_ctrl = *b,
        Op::X86TripleFaultReset(b) => hw.cpu.x86.triple_fault_reset = *b,
        Op::X86VirtVmsaveVmload(b) => hw.cpu.x86.virt_vmsave_vmload = *b,
        Op::X86VtxUx(b) => hw.cpu.x86.unrestricted_execution = *b,
        Op::X86VtxVpid(b) => hw.cpu.x86.vpid = *b,
        Op::X86X2Apic(b) => hw.cpu.x86.x2apic = *b,
        Op::ArmGicIts(b) => hw.cpu.arm.gic_its = *b,
        Op::LegacyDisk { .. }
        | Op::IdeController(_)
        | Op::SataPortCount(_)
        | Op::Sata(_)
        | Op::ScsiPort { .. }
        | Op::ScsiType(_)
        | Op::Scsi(_)
        | Op::DvdPassthrough(_)
        | Op::Dvd(_)
        | Op::Floppy(_) => {}
    }
    Ok(())
}

fn testing(m: &mut Machine, name: &str, value: &str) {
    let k = format!("VBoxInternal/Devices/VMMDev/0/Config/{name}");
    if value.is_empty() {
        m.extra_data.remove(&k);
    } else {
        m.extra_data.insert(k, value.to_string());
    }
}

// ------------------------------------------------- deprecated storage options

fn rc_of(code: (&'static str, u32)) -> ResultCode {
    match code.0 {
        "E_INVALIDARG" => ResultCode::InvalidArg,
        "VBOX_E_INVALID_VM_STATE" => ResultCode::InvalidVmState,
        "VBOX_E_OBJECT_IN_USE" => ResultCode::ObjectInUse,
        "VBOX_E_OBJECT_NOT_FOUND" => ResultCode::ObjectNotFound,
        "VBOX_E_NOT_SUPPORTED" => ResultCode::NotSupported,
        _ => ResultCode::Fail,
    }
}

pub fn modifyvm(cx: &mut Cx, c: &mv::ModifyVm) -> Res {
    let mut vm = cx.vm(&c.vm, Site::find_machine(FILE, 898))?;
    if vm.is_running() {
        let e = vm_state(format!("The machine '{}' is already locked for a session (or being unlocked)", vm.m.name));
        cx.com_error(&e, &Site::machine("LockMachine(a->session, LockType_Write)", FILE, 906));
        return Err(Exit::FAILURE);
    }
    let global = cx.store.cfg().clone();
    let saved = (vm.state() == "saved").then_some("Saved");
    let mut env = Env {
        arch: vm.m.hardware.platform.architecture,
        saved,
        autostart_db: global.system_properties.autostart_database_path.clone(),
        user: std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_else(|_| "user".into()),
        host_only: global.host_only_interfaces.iter().map(|h| h.name.clone()).collect(),
        files: HashMap::new(),
    };
    for (i, op) in c.ops.iter().enumerate() {
        match op {
            Op::IconFile(p) => {
                let r = read_icon(&crate::store::abs(p), p);
                env.files.insert(i, r);
            }
            Op::TeleporterPasswordFile(p) => {
                let r = read_password(cx, p);
                env.files.insert(i, r);
            }
            _ => {}
        }
    }
    let mut msgs = Vec::new();
    for (i, op) in c.ops.iter().enumerate() {
        if is_storage(op) {
            print(cx, std::mem::take(&mut msgs));
            storage_op(cx, &mut vm, op)?;
            continue;
        }
        if apply(&mut vm.m, i, op, &env, &mut msgs).is_err() {
            print(cx, msgs);
            return Err(Exit::FAILURE);
        }
    }
    print(cx, msgs);
    let r = cx.sync(&mut vm);
    cx.check(r, Site::new("SessionMachine", "IMachine", "SaveSettings()", FILE, 3908))
}

/// The deprecated storage options (`--hda`, `--sataport1`, `--dvd`, ...).
fn storage_op(cx: &mut Cx, vm: &mut crate::Vm, op: &Op) -> Res {
    use crate::media::{attach, ensure_controller, open_medium};
    let site = Site::new("SessionMachine", "IMachine", "AttachDevice", FILE, 1342);
    let r: VResult<()> = (|| {
        match op {
            Op::LegacyDisk { slot, medium } => {
                let (ctl, bus, kind, port, dev) = match slot {
                    mv::LegacyDiskSlot::Hda => ("IDE Controller", StorageBus::Ide, StorageControllerType::Piix4, 0, 0),
                    mv::LegacyDiskSlot::Hdb => ("IDE Controller", StorageBus::Ide, StorageControllerType::Piix4, 0, 1),
                    mv::LegacyDiskSlot::Hdd => ("IDE Controller", StorageBus::Ide, StorageControllerType::Piix4, 1, 1),
                    mv::LegacyDiskSlot::SataPort(p) => ("SATA", StorageBus::Sata, StorageControllerType::IntelAhci, *p - 1, 0),
                };
                let _ = bus;
                ensure_controller(&mut vm.m, ctl, kind);
                let med = match medium {
                    Some(s) if s != "none" => Some(open_medium(cx, s, DeviceType::HardDisk)?),
                    _ => None,
                };
                attach(&mut vm.m, ctl, port, dev, DeviceType::HardDisk, med);
            }
            Op::ScsiPort { port, medium } => {
                ensure_controller(&mut vm.m, "LsiLogic", StorageControllerType::LsiLogic);
                let med = match medium {
                    Some(s) if s != "none" => Some(open_medium(cx, s, DeviceType::HardDisk)?),
                    _ => None,
                };
                attach(&mut vm.m, "LsiLogic", port.saturating_sub(1), 0, DeviceType::HardDisk, med);
            }
            Op::IdeController(t) => {
                let k = match t {
                    mv::IdeControllerType::Piix3 => StorageControllerType::Piix3,
                    mv::IdeControllerType::Piix4 => StorageControllerType::Piix4,
                    mv::IdeControllerType::Ich6 => StorageControllerType::Ich6,
                };
                if let Some(c) = vm.m.hardware.storage_controllers.iter_mut().find(|c| c.bus() == StorageBus::Ide) {
                    c.kind = k;
                }
            }
            Op::SataPortCount(n) => {
                ensure_controller(&mut vm.m, "SATA", StorageControllerType::IntelAhci);
                if let Some(c) = vm.m.hardware.storage_controllers.iter_mut().find(|c| c.bus() == StorageBus::Sata) {
                    c.port_count = *n;
                }
            }
            Op::Sata(on) => {
                if *on {
                    ensure_controller(&mut vm.m, "SATA", StorageControllerType::IntelAhci);
                } else {
                    vm.m.hardware.storage_controllers.retain(|c| c.name != "SATA");
                }
            }
            Op::ScsiType(t) => {
                let k = match t {
                    mv::ScsiType::LsiLogic => StorageControllerType::LsiLogic,
                    mv::ScsiType::BusLogic => StorageControllerType::BusLogic,
                };
                if let Some(c) = vm.m.hardware.storage_controllers.iter_mut().find(|c| c.bus() == StorageBus::Scsi) {
                    c.kind = k;
                    c.name = k.as_str().to_string();
                }
            }
            Op::Scsi(on) => {
                if *on {
                    ensure_controller(&mut vm.m, "LsiLogic", StorageControllerType::LsiLogic);
                } else {
                    vm.m.hardware.storage_controllers.retain(|c| c.bus() != StorageBus::Scsi);
                }
            }
            Op::DvdPassthrough(on) => {
                if let Some(a) = vm.m.hardware.storage_controllers.iter_mut().filter(|c| c.bus() == StorageBus::Ide).flat_map(|c| c.attachments.iter_mut()).find(|a| a.port == 1 && a.device == 0) {
                    a.passthrough = *on;
                }
            }
            Op::Dvd(d) => {
                ensure_controller(&mut vm.m, "IDE Controller", StorageControllerType::Piix4);
                let med = match d {
                    mv::DvdMedium::Empty => None,
                    mv::DvdMedium::Host(_) => return Err(not_supported("host drives are not available with the oxy engine")),
                    mv::DvdMedium::Medium(s) => Some(open_medium(cx, s, DeviceType::Dvd)?),
                };
                let ctl = vm.m.hardware.storage_controllers.iter().find(|c| c.bus() == StorageBus::Ide).map(|c| c.name.clone()).unwrap_or_default();
                attach(&mut vm.m, &ctl, 1, 0, DeviceType::Dvd, med);
            }
            Op::Floppy(f) => {
                match f {
                    mv::FloppyMedium::Disabled => {
                        for c in vm.m.hardware.storage_controllers.iter_mut().filter(|c| c.bus() == StorageBus::Floppy) {
                            c.attachments.clear();
                        }
                    }
                    other => {
                        ensure_controller(&mut vm.m, "Floppy Controller", StorageControllerType::I82078);
                        let med = match other {
                            mv::FloppyMedium::Medium(s) => Some(open_medium(cx, s, DeviceType::Floppy)?),
                            mv::FloppyMedium::Host(_) => return Err(not_supported("host drives are not available with the oxy engine")),
                            _ => None,
                        };
                        attach(&mut vm.m, "Floppy Controller", 0, 0, DeviceType::Floppy, med);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })();
    cx.check(r, site)
}

fn find_ostype(id: &str) -> Option<&'static vbox_model::ostype::GuestOsType> {
    let id = vbox_model::ostype::legacy_id(id).unwrap_or(id);
    vbox_model::ostype::all().iter().find(|t| t.id.eq_ignore_ascii_case(id))
}

/// IPRT status name of an I/O error.
pub fn vrc_name(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => "VERR_FILE_NOT_FOUND",
        std::io::ErrorKind::PermissionDenied => "VERR_ACCESS_DENIED",
        std::io::ErrorKind::IsADirectory => "VERR_IS_A_DIRECTORY",
        std::io::ErrorKind::AlreadyExists => "VERR_ALREADY_EXISTS",
        _ => "VERR_GENERAL_FAILURE",
    }
}
