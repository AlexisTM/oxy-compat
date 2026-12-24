// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Guest OS type identifiers as VBoxManage and `.vbox` files spell them,
//! resolved against the catalogue in [`crate::guestos`].
//!
//! Each identifier maps to a catalogue guest, a version label and an era.
//! The recommended hardware derived here is the compat profile's answer:
//! a machine built only from devices that guest already has drivers for on
//! its install media, so it installs and boots without extra driver disks.

use std::sync::OnceLock;

use crate::enums::*;
use crate::guestos::{self, Arch, Disk, Era, Family, Profile, Uefi};

/// Recommendation flags, one per `recommended*` boolean of the guest OS
/// type API object.
pub mod hint {
    pub const BIT64: u32 = 1 << 0;
    pub const EFI: u32 = 1 << 1;
    pub const USB_HID: u32 = 1 << 2;
    pub const USB_TABLET: u32 = 1 << 3;
    pub const RTC_UTC: u32 = 1 << 4;
    pub const ACCEL_2D: u32 = 1 << 5;
    pub const ACCEL_3D: u32 = 1 << 6;
    pub const FLOPPY: u32 = 1 << 7;
    pub const NO_USB: u32 = 1 << 8;
    pub const TRIPLE_FAULT_RESET: u32 = 1 << 9;
    pub const USB3: u32 = 1 << 10;
    pub const EFI_SECURE_BOOT: u32 = 1 << 11;
    pub const TPM: u32 = 1 << 12;
    pub const TPM2: u32 = 1 << 13;
    pub const WDDM_GRAPHICS: u32 = 1 << 14;
    pub const X86_HW_VIRT_EX: u32 = 1 << 15;
    pub const X86_IOAPIC: u32 = 1 << 16;
    pub const X86_HPET: u32 = 1 << 17;
    pub const X86_PAE: u32 = 1 << 18;
    pub const X86_X2APIC: u32 = 1 << 19;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestOsType {
    pub family_id: &'static str,
    pub family_description: &'static str,
    pub subtype: &'static str,
    pub id: &'static str,
    pub description: &'static str,
    pub additions_package: &'static str,
    pub architecture: PlatformArchitecture,
    pub hints: u32,
    pub cpu_count: u32,
    pub ram_mb: u32,
    pub vram_mb: u32,
    pub hdd_bytes: u64,
    pub graphics: GraphicsControllerType,
    pub nic: NetworkAdapterType,
    pub serial_ports: u32,
    pub dvd_controller: StorageControllerType,
    pub dvd_bus: StorageBus,
    pub hd_controller: StorageControllerType,
    pub hd_bus: StorageBus,
    pub chipset: ChipsetType,
    pub iommu: IommuType,
    pub audio_controller: AudioControllerType,
    pub audio_codec: AudioCodecType,
    /// The catalogue entry this identifier resolves to.
    pub profile: Profile,
}

impl GuestOsType {
    pub fn has(&self, h: u32) -> bool {
        self.hints & h != 0
    }

    pub fn is_64bit(&self) -> bool {
        self.has(hint::BIT64)
    }

    pub fn recommended_firmware(&self) -> FirmwareType {
        if self.has(hint::EFI) { FirmwareType::Efi } else { FirmwareType::Bios }
    }

    pub fn is_windows(&self) -> bool {
        self.profile.guest.family == Family::Windows
    }

    pub fn is_linux(&self) -> bool {
        self.profile.guest.family == Family::Linux
    }
}

use Era::*;

/// Accepted identifiers: (identifier, catalogue guest, version label, era).
/// The architecture comes from the `_64` or `_arm64` suffix.
const ALIASES: &[(&str, &str, &str, Era)] = &[
    ("Other", "other", "", Isa),
    ("Other_64", "other", "", Linux26),
    ("Other_arm64", "other", "", Arm),
    ("Windows31", "windows", "3.1", Isa),
    ("Windows95", "windows", "95", Win9x),
    ("Windows98", "windows", "98", Win9x),
    ("WindowsMe", "windows", "Me", Win9x),
    ("WindowsNT3x", "windows", "NT 3.x", Nt4),
    ("WindowsNT4", "windows", "NT 4.0", Nt4),
    ("Windows2000", "windows", "2000", Nt5),
    ("WindowsXP", "windows", "XP", Nt5),
    ("WindowsXP_64", "windows", "XP", Nt5),
    ("Windows2003", "windows-server", "2003", Nt5),
    ("Windows2003_64", "windows-server", "2003", Nt5),
    ("WindowsVista", "windows", "Vista", Nt6),
    ("WindowsVista_64", "windows", "Vista", Nt6),
    ("Windows2008", "windows-server", "2008", Nt6),
    ("Windows2008_64", "windows-server", "2008", Nt6),
    ("Windows7", "windows", "7", Nt6),
    ("Windows7_64", "windows", "7", Nt6),
    ("Windows8", "windows", "8", Nt62),
    ("Windows8_64", "windows", "8", Nt62),
    ("Windows81", "windows", "8.1", Nt62),
    ("Windows81_64", "windows", "8.1", Nt62),
    ("Windows2012_64", "windows-server", "2012", Nt62),
    ("Windows10", "windows", "10", Nt10),
    ("Windows10_64", "windows", "10", Nt10),
    ("Windows2016_64", "windows-server", "2016", Nt10),
    ("Windows2019_64", "windows-server", "2019", Nt10),
    ("Windows11_64", "windows", "11", Nt11),
    ("Windows11_arm64", "windows", "11", Nt11),
    ("Windows2022_64", "windows-server-new", "2022", Nt10),
    ("Windows2025_64", "windows-server-new", "2025", Nt10),
    ("WindowsNT", "windows", "", Nt10),
    ("WindowsNT_64", "windows", "", Nt10),
    ("Linux22", "linux", "2.2", Linux22),
    ("Linux24", "linux", "2.4", Linux24),
    ("Linux24_64", "linux", "2.4", Linux24),
    ("Linux26", "linux", "2.6", Linux26),
    ("Linux26_64", "linux", "2.6", Linux26),
    ("ArchLinux", "arch", "", Linux),
    ("ArchLinux_64", "arch", "", Linux),
    ("ArchLinux_arm64", "arch", "", Linux),
    ("Debian", "debian", "", Linux),
    ("Debian_64", "debian", "", Linux),
    ("Debian_arm64", "debian", "", Linux),
    ("Debian31", "debian", "3.1", Linux24),
    ("Debian4", "debian", "4.0", Linux26),
    ("Debian4_64", "debian", "4.0", Linux26),
    ("Debian5", "debian", "5.0", LinuxVirtio),
    ("Debian5_64", "debian", "5.0", LinuxVirtio),
    ("Debian6", "debian", "6.0", LinuxVirtio),
    ("Debian6_64", "debian", "6.0", LinuxVirtio),
    ("Debian7", "debian", "7", LinuxVirtio),
    ("Debian7_64", "debian", "7", LinuxVirtio),
    ("Debian8", "debian", "8", Linux),
    ("Debian8_64", "debian", "8", Linux),
    ("Debian9", "debian", "9", Linux),
    ("Debian9_64", "debian", "9", Linux),
    ("Debian9_arm64", "debian", "9", Linux),
    ("Debian10", "debian", "10", Linux),
    ("Debian10_64", "debian", "10", Linux),
    ("Debian10_arm64", "debian", "10", Linux),
    ("Debian11", "debian", "11", Linux),
    ("Debian11_64", "debian", "11", Linux),
    ("Debian11_arm64", "debian", "11", Linux),
    ("Debian12", "debian", "12", Linux),
    ("Debian12_64", "debian", "12", Linux),
    ("Debian12_arm64", "debian", "12", Linux),
    ("Debian13_64", "debian", "13", Linux),
    ("Debian13_arm64", "debian", "13", Linux),
    ("Fedora", "fedora", "", Linux),
    ("Fedora_64", "fedora", "", Linux),
    ("Fedora_arm64", "fedora", "", Linux),
    ("Gentoo", "gentoo", "", Linux),
    ("Gentoo_64", "gentoo", "", Linux),
    ("Mandriva", "mandriva", "", Linux26),
    ("Mandriva_64", "mandriva", "", Linux26),
    ("OpenMandriva_Lx", "openmandriva", "", Linux),
    ("OpenMandriva_Lx_64", "openmandriva", "", Linux),
    ("PCLinuxOS", "pclinuxos", "", Linux),
    ("PCLinuxOS_64", "pclinuxos", "", Linux),
    ("Mageia", "mageia", "", Linux),
    ("Mageia_64", "mageia", "", Linux),
    ("Oracle", "oracle", "", Linux),
    ("Oracle_64", "oracle", "", Linux),
    ("Oracle_arm64", "oracle", "", Linux),
    ("Oracle4", "oracle", "4", Linux26),
    ("Oracle4_64", "oracle", "4", Linux26),
    ("Oracle5", "oracle", "5", Linux26),
    ("Oracle5_64", "oracle", "5", Linux26),
    ("Oracle6", "oracle", "6", LinuxVirtio),
    ("Oracle6_64", "oracle", "6", LinuxVirtio),
    ("Oracle7_64", "oracle", "7", Linux),
    ("Oracle7_arm64", "oracle", "7", Linux),
    ("Oracle8_64", "oracle", "8", Linux),
    ("Oracle8_arm64", "oracle", "8", Linux),
    ("Oracle9_64", "oracle", "9", Linux),
    ("Oracle9_arm64", "oracle", "9", Linux),
    ("Oracle10_64", "oracle", "10", Linux),
    ("Oracle10_arm64", "oracle", "10", Linux),
    ("RedHat", "rhel", "", Linux),
    ("RedHat_64", "rhel", "", Linux),
    ("RedHat3", "rhel", "3", Linux24),
    ("RedHat3_64", "rhel", "3", Linux24),
    ("RedHat4", "rhel", "4", Linux26),
    ("RedHat4_64", "rhel", "4", Linux26),
    ("RedHat5", "rhel", "5", Linux26),
    ("RedHat5_64", "rhel", "5", Linux26),
    ("RedHat6", "rhel", "6", LinuxVirtio),
    ("RedHat6_64", "rhel", "6", LinuxVirtio),
    ("RedHat7_64", "rhel", "7", Linux),
    ("RedHat7_arm64", "rhel", "7", Linux),
    ("RedHat8_64", "rhel", "8", Linux),
    ("RedHat8_arm64", "rhel", "8", Linux),
    ("RedHat9_64", "rhel", "9", Linux),
    ("RedHat9_arm64", "rhel", "9", Linux),
    ("RedHat10_64", "rhel", "10", Linux),
    ("RedHat10_arm64", "rhel", "10", Linux),
    ("OpenSUSE", "opensuse", "", Linux),
    ("OpenSUSE_64", "opensuse", "", Linux),
    ("OpenSUSE_Leap_64", "opensuse", "Leap", Linux),
    ("OpenSUSE_Leap_arm64", "opensuse", "Leap", Linux),
    ("OpenSUSE_Tumbleweed", "opensuse", "Tumbleweed", Linux),
    ("OpenSUSE_Tumbleweed_64", "opensuse", "Tumbleweed", Linux),
    ("OpenSUSE_Tumbleweed_arm64", "opensuse", "Tumbleweed", Linux),
    ("SUSE_LE", "sles", "", Linux),
    ("SUSE_LE_64", "sles", "", Linux),
    ("Turbolinux", "turbolinux", "", Linux26),
    ("Turbolinux_64", "turbolinux", "", Linux26),
    ("Ubuntu", "ubuntu", "", Linux),
    ("Ubuntu_64", "ubuntu", "", Linux),
    ("Ubuntu_arm64", "ubuntu", "", Linux),
    ("Ubuntu10_LTS", "ubuntu", "10.04 LTS", LinuxVirtio),
    ("Ubuntu10_LTS_64", "ubuntu", "10.04 LTS", LinuxVirtio),
    ("Ubuntu10", "ubuntu", "10.10", LinuxVirtio),
    ("Ubuntu10_64", "ubuntu", "10.10", LinuxVirtio),
    ("Ubuntu11", "ubuntu", "11.x", LinuxVirtio),
    ("Ubuntu11_64", "ubuntu", "11.x", LinuxVirtio),
    ("Ubuntu12_LTS", "ubuntu", "12.04 LTS", LinuxVirtio),
    ("Ubuntu12_LTS_64", "ubuntu", "12.04 LTS", LinuxVirtio),
    ("Ubuntu12", "ubuntu", "12.10", LinuxVirtio),
    ("Ubuntu12_64", "ubuntu", "12.10", LinuxVirtio),
    ("Ubuntu13", "ubuntu", "13.x", LinuxVirtio),
    ("Ubuntu13_64", "ubuntu", "13.x", LinuxVirtio),
    ("Ubuntu14_LTS", "ubuntu", "14.04 LTS", Linux),
    ("Ubuntu14_LTS_64", "ubuntu", "14.04 LTS", Linux),
    ("Ubuntu14", "ubuntu", "14.10", Linux),
    ("Ubuntu14_64", "ubuntu", "14.10", Linux),
    ("Ubuntu15", "ubuntu", "15.x", Linux),
    ("Ubuntu15_64", "ubuntu", "15.x", Linux),
    ("Ubuntu16_LTS", "ubuntu", "16.04 LTS", Linux),
    ("Ubuntu16_LTS_64", "ubuntu", "16.04 LTS", Linux),
    ("Ubuntu16", "ubuntu", "16.10", Linux),
    ("Ubuntu16_64", "ubuntu", "16.10", Linux),
    ("Ubuntu17", "ubuntu", "17.x", Linux),
    ("Ubuntu17_64", "ubuntu", "17.x", Linux),
    ("Ubuntu18_LTS", "ubuntu", "18.04 LTS", Linux),
    ("Ubuntu18_LTS_64", "ubuntu", "18.04 LTS", Linux),
    ("Ubuntu18", "ubuntu", "18.10", Linux),
    ("Ubuntu18_64", "ubuntu", "18.10", Linux),
    ("Ubuntu19", "ubuntu", "19.x", Linux),
    ("Ubuntu19_64", "ubuntu", "19.x", Linux),
    ("Ubuntu20_LTS_64", "ubuntu", "20.04 LTS", Linux),
    ("Ubuntu20_64", "ubuntu", "20.10", Linux),
    ("Ubuntu21_64", "ubuntu", "21.x", Linux),
    ("Ubuntu22_LTS_64", "ubuntu", "22.04 LTS", Linux),
    ("Ubuntu22_64", "ubuntu", "22.10", Linux),
    ("Ubuntu22_arm64", "ubuntu", "22.x", Linux),
    ("Ubuntu23_64", "ubuntu", "23.04", Linux),
    ("Ubuntu23_arm64", "ubuntu", "23.04", Linux),
    ("Ubuntu231_64", "ubuntu", "23.10", Linux),
    ("Ubuntu231_arm64", "ubuntu", "23.10", Linux),
    ("Ubuntu24_LTS_64", "ubuntu", "24.04 LTS", Linux),
    ("Ubuntu24_LTS_arm64", "ubuntu", "24.04 LTS", Linux),
    ("Ubuntu24_64", "ubuntu", "24.10", Linux),
    ("Ubuntu24_arm64", "ubuntu", "24.10", Linux),
    ("Ubuntu25_64", "ubuntu", "25.x", Linux),
    ("Ubuntu25_arm64", "ubuntu", "25.x", Linux),
    ("Lubuntu", "lubuntu", "", Linux),
    ("Lubuntu_64", "lubuntu", "", Linux),
    ("Xubuntu", "xubuntu", "", Linux),
    ("Xubuntu_64", "xubuntu", "", Linux),
    ("Xandros", "xandros", "", Linux26),
    ("Xandros_64", "xandros", "", Linux26),
    ("Linux", "linux", "", Linux),
    ("Linux_64", "linux", "", Linux),
    ("Linux_arm64", "linux", "", Linux),
    ("Solaris", "solaris", "10", Solaris10),
    ("Solaris_64", "solaris", "10", Solaris10),
    ("Solaris10U8_or_later", "solaris", "10 10/09+", Solaris10),
    ("Solaris10U8_or_later_64", "solaris", "10 10/09+", Solaris10),
    ("Solaris11_64", "solaris", "11", Solaris11),
    ("OpenSolaris", "opensolaris", "", Solaris10),
    ("OpenSolaris_64", "opensolaris", "", Solaris10),
    ("FreeBSD", "freebsd", "", Bsd),
    ("FreeBSD_64", "freebsd", "", Bsd),
    ("FreeBSD_arm64", "freebsd", "", Bsd),
    ("OpenBSD", "openbsd", "", Bsd),
    ("OpenBSD_64", "openbsd", "", Bsd),
    ("OpenBSD_arm64", "openbsd", "", Bsd),
    ("NetBSD", "netbsd", "", Bsd),
    ("NetBSD_64", "netbsd", "", Bsd),
    ("NetBSD_arm64", "netbsd", "", Bsd),
    ("OS21x", "os2", "1.x", Isa),
    ("OS2Warp3", "os2", "Warp 3", Os2),
    ("OS2Warp4", "os2", "Warp 4", Os2),
    ("OS2Warp45", "os2", "Warp 4.5", Os2),
    ("OS2eCS", "ecs", "", Os2),
    ("OS2ArcaOS", "arcaos", "", Os2),
    ("OS2", "os2", "", Os2),
    ("MacOS", "macos", "10.5", MacOs),
    ("MacOS_64", "macos", "10.5", MacOs),
    ("MacOS106", "macos", "10.6", MacOs),
    ("MacOS106_64", "macos", "10.6", MacOs),
    ("MacOS107_64", "macos", "10.7", MacOs),
    ("MacOS108_64", "macos", "10.8", MacOs),
    ("MacOS109_64", "macos", "10.9", MacOs),
    ("MacOS1010_64", "macos", "10.10", MacOs),
    ("MacOS1011_64", "macos", "10.11", MacOs),
    ("MacOS1012_64", "macos", "10.12", MacOs),
    ("MacOS1013_64", "macos", "10.13", MacOs),
    ("DOS", "dos", "", Isa),
    ("Netware", "netware", "", Nt4),
    ("L4", "l4", "", Nt4),
    ("QNX", "qnx", "", Nt5),
    ("JRockitVE", "jrockit", "", Linux26),
    ("VBoxBS_64", "bootsector", "", Isa),
];

fn arch_of(id: &str) -> Arch {
    if id.ends_with("_arm64") {
        Arch::Arm64
    } else if id.ends_with("_64") {
        Arch::X64
    } else {
        Arch::X86
    }
}

fn additions_package(family: Family, arch: Arch) -> &'static str {
    match (family, arch) {
        (Family::Windows, Arch::Arm64) => "VBoxWindowsAdditions-arm64.exe",
        (Family::Windows, _) => "VBoxWindowsAdditions.exe",
        (Family::Linux, Arch::Arm64) => "VBoxLinuxAdditions-arm64.run",
        (Family::Linux, _) => "VBoxLinuxAdditions.run",
        (Family::Solaris, _) => "VBoxSolarisAdditions.pkg",
        (Family::MacOs, _) => "VBoxDarwinAdditions.pkg",
        _ => "",
    }
}

/// Compat rules: turn a catalogue profile into the recommended machine.
fn build(id: &'static str, p: Profile) -> GuestOsType {
    let d = p.drivers();
    let family = p.guest.family;
    let arm = p.arch == Arch::Arm64;
    let wddm = family == Family::Windows && matches!(p.era, Nt6 | Nt62 | Nt10 | Nt11);

    let mut hints = 0;
    let mut set = |on: bool, h: u32| {
        if on {
            hints |= h;
        }
    };
    set(p.arch.is_64bit(), hint::BIT64);
    set(d.uefi == Uefi::Required || d.uefi == Uefi::SecureTpm || arm, hint::EFI);
    set(d.uefi == Uefi::SecureTpm, hint::EFI_SECURE_BOOT | hint::TPM2);
    set(family == Family::MacOs, hint::USB_HID);
    set(d.usb && !matches!(p.era, Win9x | Nt4 | Nt5), hint::USB_TABLET);
    set(!matches!(family, Family::Windows | Family::Os2) && p.era != Isa, hint::RTC_UTC);
    set(d.floppy, hint::FLOPPY);
    set(!d.usb, hint::NO_USB);
    set(p.era == Os2, hint::TRIPLE_FAULT_RESET);
    set(d.xhci, hint::USB3);
    set(wddm, hint::WDDM_GRAPHICS);
    if !arm {
        set(!matches!(p.era, Isa | Win9x), hint::X86_HW_VIRT_EX);
        set(p.arch.is_64bit() || d.disk == Disk::Ahci, hint::X86_IOAPIC);
        set(family == Family::MacOs, hint::X86_HPET);
        set(p.arch.is_64bit(), hint::X86_PAE);
        set(matches!(p.era, Nt11 | Era::Linux), hint::X86_X2APIC);
    }

    let graphics = if wddm {
        GraphicsControllerType::VBoxSvga
    } else if d.svga || arm {
        GraphicsControllerType::VmSvga
    } else {
        GraphicsControllerType::VBoxVga
    };
    let vram_mb = match (graphics, p.era) {
        (GraphicsControllerType::VBoxSvga, _) => 128,
        (_, Isa | Win9x | Nt4 | Linux22 | Os2) => 8,
        _ => 16,
    };
    let (dvd_controller, dvd_bus, hd_controller, hd_bus) = if arm && d.virtio {
        (StorageControllerType::VirtioScsi, StorageBus::VirtioScsi, StorageControllerType::VirtioScsi, StorageBus::VirtioScsi)
    } else if arm {
        (StorageControllerType::IntelAhci, StorageBus::Sata, StorageControllerType::NVMe, StorageBus::PciE)
    } else if d.disk == Disk::Ahci {
        (StorageControllerType::IntelAhci, StorageBus::Sata, StorageControllerType::IntelAhci, StorageBus::Sata)
    } else {
        (StorageControllerType::Piix4, StorageBus::Ide, StorageControllerType::Piix4, StorageBus::Ide)
    };
    let nic = if arm && family == Family::Windows { NetworkAdapterType::UsbNet } else { d.nic };
    let chipset = if arm {
        ChipsetType::Armv8Virtual
    } else if family == Family::MacOs {
        ChipsetType::Ich9
    } else {
        ChipsetType::Piix3
    };
    let (audio_controller, audio_codec) = d.sound.controller();
    let subtype = if matches!(family, Family::Linux | Family::Bsd) { p.guest.name } else { "" };

    GuestOsType {
        family_id: family.vbox_id(),
        family_description: family.description(),
        subtype,
        id,
        description: Box::leak(p.description().into_boxed_str()),
        additions_package: additions_package(family, p.arch),
        architecture: p.arch.platform(),
        hints,
        cpu_count: p.cpus(),
        ram_mb: p.ram_mb(),
        vram_mb,
        hdd_bytes: u64::from(p.disk_gb()) << 30,
        graphics,
        nic,
        serial_ports: u32::from(p.era == Isa),
        dvd_controller,
        dvd_bus,
        hd_controller,
        hd_bus,
        chipset,
        iommu: IommuType::None,
        audio_controller,
        audio_codec,
        profile: p,
    }
}

pub fn all() -> &'static [GuestOsType] {
    static TABLE: OnceLock<Vec<GuestOsType>> = OnceLock::new();
    TABLE.get_or_init(|| {
        ALIASES
            .iter()
            .map(|&(id, key, version, era)| {
                let guest = guestos::guest(key).expect("alias names a catalogue guest");
                build(id, Profile { guest, version, era, arch: arch_of(id) })
            })
            .collect()
    })
}

/// Case-insensitive lookup by identifier. Accepts the lower case ids of
/// pre-1.5 settings files ("winxp", "linux26", ...) and the "_x64" suffix
/// some 7.1 development builds wrote.
pub fn find(id: &str) -> Option<&'static GuestOsType> {
    let id = legacy_id(id).unwrap_or(id);
    let table = all();
    if let Some(t) = table.iter().find(|t| t.id.eq_ignore_ascii_case(id)) {
        return Some(t);
    }
    let base = id.strip_suffix("_x64")?;
    table.iter().find(|t| t.id.len() == base.len() + 3 && t.id.ends_with("_64") && t.id[..base.len()].eq_ignore_ascii_case(base))
}

/// Recommended type, falling back to "Other" (or its 64-bit or ARM variant).
pub fn find_or_other(id: &str) -> &'static GuestOsType {
    if let Some(t) = find(id) {
        return t;
    }
    let fallback = if id.ends_with("_arm64") {
        "Other_arm64"
    } else if id.ends_with("_64") || id.ends_with("_x64") {
        "Other_64"
    } else {
        "Other"
    };
    find(fallback).expect("Other is always in the table")
}

/// Guest OS ids used by settings files older than 1.5.
pub fn legacy_id(old: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("unknown", "Other"),
        ("dos", "DOS"),
        ("win31", "Windows31"),
        ("win95", "Windows95"),
        ("win98", "Windows98"),
        ("winme", "WindowsMe"),
        ("winnt4", "WindowsNT4"),
        ("win2k", "Windows2000"),
        ("winxp", "WindowsXP"),
        ("win2k3", "Windows2003"),
        ("winvista", "WindowsVista"),
        ("win2k8", "Windows2008"),
        ("os2warp3", "OS2Warp3"),
        ("os2warp4", "OS2Warp4"),
        ("os2warp45", "OS2Warp45"),
        ("ecs", "OS2eCS"),
        ("linux22", "Linux22"),
        ("linux24", "Linux24"),
        ("linux26", "Linux26"),
        ("archlinux", "ArchLinux"),
        ("debian", "Debian"),
        ("opensuse", "OpenSUSE"),
        ("fedoracore", "Fedora"),
        ("gentoo", "Gentoo"),
        ("mandriva", "Mandriva"),
        ("redhat", "RedHat"),
        ("ubuntu", "Ubuntu"),
        ("xandros", "Xandros"),
        ("freebsd", "FreeBSD"),
        ("openbsd", "OpenBSD"),
        ("netbsd", "NetBSD"),
        ("netware", "Netware"),
        ("solaris", "Solaris"),
        ("opensolaris", "OpenSolaris"),
        ("l4", "L4"),
    ];
    MAP.iter().find(|(o, _)| *o == old).map(|(_, n)| *n)
}

/// Controller name VirtualBox's GUI and `applyDefaults` derive from the bus.
pub fn controller_name_for_bus(bus: StorageBus) -> &'static str {
    match bus {
        StorageBus::Ide => "IDE",
        StorageBus::Sata => "SATA",
        StorageBus::Scsi => "SCSI",
        StorageBus::Floppy => "Floppy",
        StorageBus::Sas => "SAS",
        StorageBus::Usb => "USB",
        StorageBus::PciE => "PCIe",
        StorageBus::VirtioScsi => "VirtioSCSI",
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_identifier_resolves() {
        assert_eq!(all().len(), 228);
        for t in all() {
            assert_eq!(find(t.id).unwrap().id, t.id);
            assert_eq!(find(&t.id.to_ascii_lowercase()).unwrap().id, t.id);
            assert!(!t.description.is_empty());
        }
        let mut ids: Vec<_> = all().iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all().len(), "ids are unique");
        for (old, _) in [("winxp", ()), ("linux26", ()), ("dos", ()), ("l4", ())] {
            assert!(find(old).is_some(), "{old}");
        }
        assert_eq!(find("Ubuntu_x64").unwrap().id, "Ubuntu_64");
        assert_eq!(find_or_other("NoSuchOS_64").id, "Other_64");
        assert_eq!(find_or_other("NoSuchOS_arm64").id, "Other_arm64");
        assert!(find("NoSuchOS").is_none());
    }

    #[test]
    fn catalogue_lookup() {
        let u = find("Ubuntu24_LTS_64").unwrap();
        assert_eq!(u.profile.guest.key, "ubuntu");
        assert_eq!(u.description, "Ubuntu 24.04 LTS, x86-64");
        assert_eq!(u.family_id, "Linux");
        assert_eq!(find("FreeBSD_64").unwrap().family_id, "BSD");
        assert_eq!(find("DOS").unwrap().family_id, "Other");
        assert!(guestos::guest("debian").is_some());
    }

    #[test]
    fn windows_rules() {
        let w11 = find("Windows11_64").unwrap();
        assert_eq!(w11.recommended_firmware(), FirmwareType::Efi);
        assert!(w11.has(hint::TPM2) && w11.has(hint::EFI_SECURE_BOOT));
        assert_eq!((w11.cpu_count, w11.ram_mb, w11.hdd_bytes >> 30), (2, 4096, 64));
        assert_eq!(w11.hd_controller, StorageControllerType::IntelAhci);
        assert_eq!(w11.graphics, GraphicsControllerType::VBoxSvga);
        assert!(!w11.has(hint::RTC_UTC));
        let w10 = find("Windows10_64").unwrap();
        assert_eq!(w10.recommended_firmware(), FirmwareType::Bios);
        assert!(w10.has(hint::USB3));
        let xp = find("WindowsXP").unwrap();
        assert_eq!(xp.hd_bus, StorageBus::Ide);
        assert_eq!(xp.nic, NetworkAdapterType::Am79C973);
        assert_eq!(xp.audio_controller, AudioControllerType::Ac97);
        assert!(!xp.profile.drivers().virtio);
    }

    #[test]
    fn unix_rules() {
        for id in ["Ubuntu_64", "Debian12_64", "Fedora_64", "RedHat9_64", "FreeBSD_64"] {
            let t = find(id).unwrap();
            assert!(t.profile.drivers().virtio, "{id}");
            assert_eq!(t.hd_controller, StorageControllerType::IntelAhci, "{id}");
            assert_eq!(t.nic, NetworkAdapterType::I82540EM, "{id}");
            assert!(t.has(hint::RTC_UTC) && t.has(hint::USB3), "{id}");
        }
        assert_eq!(find("Ubuntu_64").unwrap().ram_mb, 4096);
        assert!(!find("Debian4").unwrap().profile.drivers().virtio);
        assert!(find("Debian5").unwrap().profile.drivers().virtio);
        assert!(!find("RedHat5_64").unwrap().profile.drivers().virtio);
        let dos = find("DOS").unwrap();
        assert_eq!((dos.ram_mb, dos.hd_bus, dos.audio_controller), (32, StorageBus::Ide, AudioControllerType::Sb16));
        assert!(dos.has(hint::FLOPPY) && dos.has(hint::NO_USB));
        let arm = find("Debian12_arm64").unwrap();
        assert_eq!(arm.chipset, ChipsetType::Armv8Virtual);
        assert_eq!(arm.hd_bus, StorageBus::VirtioScsi);
    }

    /// The osinfo database, when installed, is an independent check that our
    /// RAM suggestion is never below the vendor minimum.
    #[test]
    fn ram_meets_osinfo_minimum() {
        let root = std::path::Path::new("/usr/share/osinfo/os");
        if !root.is_dir() {
            eprintln!("osinfo not installed, skipping");
            return;
        }
        let pairs = [
            ("Windows11_64", "microsoft.com/win-11.xml"),
            ("Windows10_64", "microsoft.com/win-10.xml"),
            ("Windows7_64", "microsoft.com/win-7.xml"),
            ("WindowsXP", "microsoft.com/win-xp.xml"),
            ("Ubuntu24_LTS_64", "ubuntu.com/ubuntu-24.04.xml"),
            ("Debian12_64", "debian.org/debian-12.xml"),
            ("Debian5", "debian.org/debian-5.xml"),
            ("Fedora_64", "fedoraproject.org/fedora-40.xml"),
            ("RedHat9_64", "redhat.com/rhel-9.0.xml"),
            ("RedHat5", "redhat.com/rhel-5.0.xml"),
        ];
        for (id, file) in pairs {
            let Ok(xml) = std::fs::read_to_string(root.join(file)) else { continue };
            let Some(min) = xml.split("<minimum>").nth(1).and_then(|s| s.split("</minimum>").next()) else { continue };
            let Some(ram) = min.split("<ram>").nth(1).and_then(|s| s.split('<').next()).and_then(|s| s.trim().parse::<u64>().ok()) else {
                continue;
            };
            let ours = u64::from(find(id).unwrap().ram_mb) << 20;
            assert!(ours >= ram, "{id}: {ours} < osinfo minimum {ram}");
        }
    }
}
