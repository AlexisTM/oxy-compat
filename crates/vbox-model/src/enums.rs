// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Strongly typed enums. `as_str` returns the exact string VirtualBox writes
//! into settings files; parsing also accepts the listed aliases (older
//! spellings and the `VirtualBox.xidl` constant names).

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind} value '{value}'")]
pub struct ParseEnumError {
    pub kind: &'static str,
    pub value: String,
}

macro_rules! vbox_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $s:literal $(| $alias:literal)* ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $( $(#[$vmeta])* $variant ),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self { $($name::$variant => $s),+ }
            }

            /// Case-insensitive parse, for attributes VirtualBox reads that way.
            pub fn parse_ci(s: &str) -> Result<Self, ParseEnumError> {
                $(
                    if s.eq_ignore_ascii_case($s) $(|| s.eq_ignore_ascii_case($alias))* {
                        return Ok($name::$variant);
                    }
                )+
                Err(ParseEnumError { kind: stringify!($name), value: s.to_string() })
            }
        }

        impl FromStr for $name {
            type Err = ParseEnumError;
            fn from_str(s: &str) -> Result<Self, ParseEnumError> {
                match s {
                    $( $s $(| $alias)* => Ok($name::$variant), )+
                    _ => Err(ParseEnumError { kind: stringify!($name), value: s.to_string() }),
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

pub(crate) use vbox_enum;

vbox_enum! {
    /// Direction of the shared clipboard or of drag and drop.
    TransferMode {
        Disabled = "Disabled",
        HostToGuest = "HostToGuest",
        GuestToHost = "GuestToHost",
        Bidirectional = "Bidirectional",
    }
}

// The enum comes from a macro, so the default cannot be derived.
#[allow(clippy::derivable_impls)]
impl Default for TransferMode {
    fn default() -> Self {
        TransferMode::Disabled
    }
}

vbox_enum! {
    /// Whose hardware view a machine follows. Not a VirtualBox concept; stored
    /// in `.vbox` files as the `oxybox/HardwareProfile` extra data item.
    HardwareProfile {
        /// PIIX3/ICH9, AHCI/IDE, E1000, VBoxVGA/VMSVGA, as VirtualBox builds it.
        Compat = "compat",
        /// The device set a VMware guest expects (440BX, pvscsi, vmxnet3, VMware PCI ids).
        Vmware = "vmware",
    }
}

vbox_enum! {
    /// VMware identity of a device. The device's own `kind` is the closest VirtualBox
    /// device, which a `.vbox` file and the compat profile use; this field says what the
    /// guest was installed on. Stored in `.vbox` as `oxybox/vmware/device/<name>` extra data.
    VmwareDevice {
        /// PVSCSI paravirtual SCSI, 15ad:07c0.
        PvScsi = "pvscsi",
        Vmxnet = "vmxnet",
        Vmxnet2 = "vmxnet2",
        /// VMXNET3, 15ad:07b0.
        Vmxnet3 = "vmxnet3",
        /// AHCI with VMware ids, 15ad:07e0.
        SataAhci = "vmware.sata.ahci",
        /// NVMe with VMware ids, 15ad:07f0.
        Nvme = "vmware.nvme.controller",
        /// Ensoniq AudioPCI ES1371, 1274:1371.
        Es1371 = "es1371",
        /// HD audio with VMware ids, 15ad:1977.
        HdAudio = "hdaudio",
        Uhci = "uhci",
        UsbEhci = "vmware.usb.ehci",
        UsbXhci = "vmware.usb.xhci",
        /// No `virtualDev` in the `.vmx`: VMware picked its default for the guest OS.
        Default = "default",
    }
}

impl VmwareDevice {
    /// Product name for messages.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::PvScsi => "VMware PVSCSI",
            Self::Vmxnet => "VMware vmxnet",
            Self::Vmxnet2 => "VMware vmxnet2 (enhanced)",
            Self::Vmxnet3 => "VMware vmxnet3",
            Self::SataAhci => "VMware SATA AHCI",
            Self::Nvme => "VMware NVMe",
            Self::Es1371 => "Ensoniq ES1371",
            Self::HdAudio => "VMware HD Audio",
            Self::Uhci => "VMware UHCI USB",
            Self::UsbEhci => "VMware EHCI USB",
            Self::UsbXhci => "VMware xHCI USB",
            Self::Default => "VMware default device",
        }
    }
}

vbox_enum! {
    MachineState {
        PoweredOff = "PoweredOff",
        Saved = "Saved",
        Teleported = "Teleported",
        Aborted = "Aborted",
        AbortedSaved = "AbortedSaved",
        Running = "Running",
        Paused = "Paused",
        Stuck = "Stuck",
    }
}

vbox_enum! {
    PlatformArchitecture {
        X86 = "x86",
        Arm = "ARM",
    }
}

vbox_enum! {
    ChipsetType {
        Piix3 = "PIIX3",
        Ich9 = "ICH9",
        Armv8Virtual = "ARMv8Virtual",
    }
}

vbox_enum! {
    IommuType {
        None = "None",
        Automatic = "Automatic",
        Amd = "AMD",
        Intel = "Intel",
    }
}

vbox_enum! {
    FirmwareType {
        Bios = "BIOS" | "1",
        Efi = "EFI" | "2",
        Efi32 = "EFI32",
        Efi64 = "EFI64",
        EfiDual = "EFIDUAL",
    }
}

impl FirmwareType {
    pub fn is_efi(self) -> bool {
        !matches!(self, FirmwareType::Bios)
    }
}

vbox_enum! {
    ApicMode {
        Disabled = "Disabled",
        Apic = "APIC",
        X2Apic = "X2APIC",
    }
}

vbox_enum! {
    BootMenuMode {
        Disabled = "Disabled",
        MenuOnly = "MenuOnly",
        MessageAndMenu = "MessageAndMenu",
    }
}

vbox_enum! {
    BootDevice {
        None = "None" | "Null",
        Floppy = "Floppy",
        Dvd = "DVD",
        HardDisk = "HardDisk",
        Network = "Network",
    }
}

vbox_enum! {
    ParavirtProvider {
        None = "None",
        Default = "Default",
        Legacy = "Legacy",
        Minimal = "Minimal",
        HyperV = "HyperV",
        Kvm = "KVM",
    }
}

vbox_enum! {
    PointingHidType {
        None = "None",
        Ps2Mouse = "PS2Mouse",
        UsbMouse = "USBMouse",
        UsbTablet = "USBTablet",
        ComboMouse = "ComboMouse",
        UsbMultiTouch = "USBMultiTouch",
        UsbMultiTouchScreenPlusPad = "USBMTScreenPlusPad" | "USBMultiTouchScreenPlusPad",
    }
}

vbox_enum! {
    KeyboardHidType {
        None = "None",
        Ps2Keyboard = "PS2Keyboard",
        UsbKeyboard = "USBKeyboard",
        ComboKeyboard = "ComboKeyboard",
    }
}

vbox_enum! {
    GraphicsControllerType {
        None = "None" | "Null",
        VBoxVga = "VBoxVGA",
        VmSvga = "VMSVGA",
        VBoxSvga = "VBoxSVGA",
        QemuRamFb = "QemuRamFB",
    }
}

vbox_enum! {
    AuthType {
        Null = "Null",
        External = "External",
        Guest = "Guest",
    }
}

vbox_enum! {
    StorageBus {
        Ide = "IDE",
        Sata = "SATA",
        Scsi = "SCSI",
        Floppy = "Floppy",
        Sas = "SAS",
        Usb = "USB",
        PciE = "PCIe",
        VirtioScsi = "VirtioSCSI",
    }
}

vbox_enum! {
    StorageControllerType {
        Piix3 = "PIIX3",
        Piix4 = "PIIX4",
        Ich6 = "ICH6",
        IntelAhci = "AHCI" | "IntelAhci",
        LsiLogic = "LsiLogic",
        BusLogic = "BusLogic",
        I82078 = "I82078",
        LsiLogicSas = "LsiLogicSas",
        Usb = "USB",
        NVMe = "NVMe",
        VirtioScsi = "VirtioSCSI",
    }
}

impl StorageControllerType {
    pub fn bus(self) -> StorageBus {
        match self {
            Self::Piix3 | Self::Piix4 | Self::Ich6 => StorageBus::Ide,
            Self::IntelAhci => StorageBus::Sata,
            Self::LsiLogic | Self::BusLogic => StorageBus::Scsi,
            Self::I82078 => StorageBus::Floppy,
            Self::LsiLogicSas => StorageBus::Sas,
            Self::Usb => StorageBus::Usb,
            Self::NVMe => StorageBus::PciE,
            Self::VirtioScsi => StorageBus::VirtioScsi,
        }
    }
}

vbox_enum! {
    DeviceType {
        HardDisk = "HardDisk",
        Dvd = "DVD",
        Floppy = "Floppy",
    }
}

vbox_enum! {
    MediumType {
        Normal = "Normal",
        Immutable = "Immutable",
        Writethrough = "Writethrough",
        Shareable = "Shareable",
        Readonly = "Readonly",
        MultiAttach = "MultiAttach",
    }
}

vbox_enum! {
    NetworkAdapterType {
        Am79C970A = "Am79C970A",
        Am79C973 = "Am79C973",
        Am79C960 = "Am79C960",
        I82540EM = "82540EM" | "I82540EM",
        I82543GC = "82543GC" | "I82543GC",
        I82545EM = "82545EM" | "I82545EM",
        I82583V = "82583V" | "I82583V",
        I82574 = "82574" | "I82574",
        Virtio = "virtio" | "Virtio",
        Ne1000 = "NE1000",
        Ne2000 = "NE2000",
        Wd8003 = "WD8003",
        Wd8013 = "WD8013",
        Elnk2 = "3C503" | "ELNK2",
        Elnk1 = "3C501" | "ELNK1",
        UsbNet = "usbnet" | "UsbNet",
    }
}

vbox_enum! {
    NetworkAttachmentType {
        Null = "Null" | "None",
        Nat = "NAT",
        Bridged = "Bridged",
        Internal = "Internal",
        HostOnly = "HostOnly",
        Generic = "Generic",
        NatNetwork = "NATNetwork",
        Cloud = "Cloud",
        HostOnlyNetwork = "HostOnlyNetwork",
    }
}

vbox_enum! {
    PromiscModePolicy {
        Deny = "Deny",
        AllowNetwork = "AllowNetwork",
        AllowAll = "AllowAll",
    }
}

vbox_enum! {
    /// Written numerically in settings files: UDP is 0, TCP is 1.
    NatProtocol {
        Udp = "UDP" | "udp",
        Tcp = "TCP" | "tcp",
    }
}

impl NatProtocol {
    pub fn as_number(self) -> u32 {
        match self {
            NatProtocol::Udp => 0,
            NatProtocol::Tcp => 1,
        }
    }

    pub fn from_number(n: u32) -> Option<Self> {
        match n {
            0 => Some(NatProtocol::Udp),
            1 => Some(NatProtocol::Tcp),
            _ => None,
        }
    }
}

vbox_enum! {
    PortMode {
        Disconnected = "Disconnected",
        HostPipe = "HostPipe",
        HostDevice = "HostDevice",
        RawFile = "RawFile",
        Tcp = "TCP",
    }
}

vbox_enum! {
    UartType {
        U16450 = "16450" | "U16450",
        U16550A = "16550A" | "U16550A",
        U16750 = "16750" | "U16750",
    }
}

vbox_enum! {
    AudioControllerType {
        Ac97 = "AC97",
        Sb16 = "SB16",
        Hda = "HDA",
        VirtioSound = "Virtio-Sound" | "VirtioSound",
    }
}

vbox_enum! {
    AudioCodecType {
        Null = "Null",
        Sb16 = "SB16",
        Stac9700 = "STAC9700",
        Ad1980 = "AD1980",
        Stac9221 = "STAC9221",
    }
}

vbox_enum! {
    AudioDriverType {
        Default = "Default",
        Null = "Null",
        Oss = "OSS",
        Alsa = "ALSA",
        Pulse = "Pulse",
        Was = "WAS" | "WinMM" | "WINMM",
        DirectSound = "DirectSound" | "DSOUND",
        CoreAudio = "CoreAudio",
        Mmpm = "MMPM",
        SolAudio = "SolAudio",
    }
}

vbox_enum! {
    UsbControllerType {
        Ohci = "OHCI",
        Ehci = "EHCI",
        Xhci = "XHCI",
    }
}

vbox_enum! {
    UsbFilterAction {
        Ignore = "Ignore",
        Hold = "Hold",
    }
}

vbox_enum! {
    SymlinkPolicy {
        Forbidden = "forbidden",
        AllowedInShareSubtree = "subtree",
        AllowedToRelativeTargets = "relative",
        AllowedToAnyTarget = "any",
    }
}

vbox_enum! {
    BandwidthGroupType {
        Disk = "Disk",
        Network = "Network",
    }
}

vbox_enum! {
    /// `Encoding` of a DHCP option value (written numerically).
    DhcpOptionEncoding {
        Normal = "Normal" | "0",
        Hex = "Hex" | "1",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_strings_round_trip() {
        for t in NetworkAdapterType::ALL {
            assert_eq!(t.as_str().parse::<NetworkAdapterType>().unwrap(), *t);
        }
        assert_eq!(NetworkAdapterType::I82540EM.as_str(), "82540EM");
        assert_eq!("I82540EM".parse::<NetworkAdapterType>().unwrap(), NetworkAdapterType::I82540EM);
        assert_eq!(StorageControllerType::IntelAhci.as_str(), "AHCI");
        assert_eq!(AudioDriverType::parse_ci("pulse").unwrap(), AudioDriverType::Pulse);
        assert!("bogus".parse::<ChipsetType>().is_err());
    }
}
