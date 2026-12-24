// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The guest OS catalogue behind VirtualBox's OS types: what a guest can
//! drive out of the box, and how big a machine it wants, from which
//! `ostype` derives the recommended hardware `createvm --default` builds.
//!
//! A guest is a named OS line plus an era. The era carries the hardware
//! facts that change the device choice (inbox AHCI, virtio, xHCI, NVMe,
//! UEFI, audio and NIC drivers); the guest only adds a name, a family and,
//! when the vendor asks for more than the era default, its own RAM and disk
//! minimum. Sources: vendor system requirements and release notes (kernel
//! versions per distribution release, Windows hardware requirements, BSD
//! driver man pages), cross-checked against the osinfo database in tests.

use crate::enums::{AudioCodecType, AudioControllerType, NetworkAdapterType, PlatformArchitecture};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Windows,
    Linux,
    Bsd,
    Solaris,
    Os2,
    MacOs,
    Other,
}

impl Family {
    /// Token VBoxManage and the API use for the family.
    pub fn vbox_id(self) -> &'static str {
        match self {
            Family::Windows => "Windows",
            Family::Linux => "Linux",
            Family::Bsd => "BSD",
            Family::Solaris => "Solaris",
            Family::Os2 => "OS2",
            Family::MacOs => "MacOS",
            Family::Other => "Other",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Family::Windows => "Windows family",
            Family::Linux => "Linux distributions",
            Family::Bsd => "BSD descendants",
            Family::Solaris => "Solaris and illumos",
            Family::Os2 => "OS/2 and its successors",
            Family::MacOs => "Apple macOS",
            Family::Other => "Other systems",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X86,
    X64,
    Arm64,
}

impl Arch {
    pub fn platform(self) -> PlatformArchitecture {
        if self == Arch::Arm64 { PlatformArchitecture::Arm } else { PlatformArchitecture::X86 }
    }

    pub fn is_64bit(self) -> bool {
        self != Arch::X86
    }

    fn label(self) -> &'static str {
        match self {
            Arch::X86 => "x86 32-bit",
            Arch::X64 => "x86-64",
            Arch::Arm64 => "Arm64",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disk {
    Ide,
    Ahci,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Sb16,
    Ac97,
    Hda,
}

impl Sound {
    pub fn controller(self) -> (AudioControllerType, AudioCodecType) {
        match self {
            Sound::Sb16 => (AudioControllerType::Sb16, AudioCodecType::Sb16),
            Sound::Ac97 => (AudioControllerType::Ac97, AudioCodecType::Ad1980),
            Sound::Hda => (AudioControllerType::Hda, AudioCodecType::Stac9221),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uefi {
    No,
    Optional,
    Required,
    /// UEFI with Secure Boot and a TPM 2.0, as Windows 11 demands.
    SecureTpm,
}

/// Drivers the installer media of a guest era ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drivers {
    pub disk: Disk,
    pub nic: NetworkAdapterType,
    pub sound: Sound,
    pub usb: bool,
    pub xhci: bool,
    pub nvme: bool,
    pub virtio: bool,
    pub uefi: Uefi,
    /// Has a driver for the VMware SVGA II adapter (vmwgfx or an X driver).
    pub svga: bool,
    pub floppy: bool,
}

/// Generations of guests that need the same machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Era {
    /// DOS, Windows 3.x, early OS/2: ISA-era drivers, floppy installs.
    Isa,
    /// Windows 95, 98 and Me.
    Win9x,
    /// Windows NT 3.x and 4.0: no USB, no AC'97.
    Nt4,
    /// Windows 2000, XP, Server 2003: no inbox AHCI or e1000.
    Nt5,
    /// Vista, 7, Server 2008: inbox AHCI (msahci), e1000 and HD Audio.
    Nt6,
    /// 8, 8.1, Server 2012: adds the inbox xHCI stack.
    Nt62,
    /// 10, Server 2016 to 2025: adds inbox NVMe.
    Nt10,
    /// 11: UEFI with Secure Boot, TPM 2.0, two cores, 4 GB, 64 GB.
    Nt11,
    /// Linux 2.2 kernels.
    Linux22,
    /// Linux 2.4 kernels: pcnet32, i810 AC'97, USB.
    Linux24,
    /// Linux 2.6 before virtio landed in 2.6.25: ahci (2.6.19) and e1000.
    Linux26,
    /// Linux 2.6.25 to 3.x: virtio-blk and virtio-net, snd-hda-intel.
    LinuxVirtio,
    /// Current Linux: also xhci-hcd, nvme, vmwgfx and EFI stub boot.
    Linux,
    /// FreeBSD 10+, OpenBSD 5.9+, NetBSD 7+: virtio, ahci, em, xhci, nvme.
    Bsd,
    /// Solaris 10 and OpenSolaris: ahci, e1000g, AC'97.
    Solaris10,
    /// Solaris 11: adds audiohd and xHCI.
    Solaris11,
    /// OS/2 Warp and descendants: IDE, PCnet, Sound Blaster, needs triple fault reset.
    Os2,
    /// Intel macOS: AHCI, Intel 8254x, HD Audio, firmware must be UEFI.
    MacOs,
    /// Any Arm64 guest: everything virtio, UEFI only.
    Arm,
}

const fn base(disk: Disk, nic: NetworkAdapterType, sound: Sound) -> Drivers {
    Drivers { disk, nic, sound, usb: true, xhci: false, nvme: false, virtio: false, uefi: Uefi::No, svga: false, floppy: false }
}

const PCNET: NetworkAdapterType = NetworkAdapterType::Am79C973;
const E1000: NetworkAdapterType = NetworkAdapterType::I82540EM;

impl Era {
    pub fn drivers(self) -> Drivers {
        use Disk::*;
        use Sound::*;
        match self {
            Era::Isa | Era::Os2 => Drivers { usb: false, floppy: true, ..base(Ide, PCNET, Sb16) },
            Era::Win9x => Drivers { floppy: true, ..base(Ide, PCNET, Sb16) },
            Era::Nt4 | Era::Linux22 => Drivers { usb: false, floppy: self == Era::Nt4, ..base(Ide, PCNET, Sb16) },
            Era::Nt5 | Era::Linux24 => base(Ide, PCNET, Ac97),
            Era::Nt6 => Drivers { uefi: Uefi::Optional, ..base(Ahci, E1000, Hda) },
            Era::Nt62 => Drivers { uefi: Uefi::Optional, xhci: true, ..base(Ahci, E1000, Hda) },
            Era::Nt10 => Drivers { uefi: Uefi::Optional, xhci: true, nvme: true, ..base(Ahci, E1000, Hda) },
            Era::Nt11 => Drivers { uefi: Uefi::SecureTpm, xhci: true, nvme: true, ..base(Ahci, E1000, Hda) },
            Era::Linux26 => base(Ahci, E1000, Ac97),
            Era::LinuxVirtio => Drivers { virtio: true, ..base(Ahci, E1000, Hda) },
            Era::Linux => Drivers { virtio: true, xhci: true, nvme: true, uefi: Uefi::Optional, svga: true, ..base(Ahci, E1000, Hda) },
            Era::Bsd => Drivers { virtio: true, xhci: true, nvme: true, uefi: Uefi::Optional, ..base(Ahci, E1000, Hda) },
            Era::Solaris10 => base(Ahci, E1000, Ac97),
            Era::Solaris11 => Drivers { xhci: true, ..base(Ahci, E1000, Hda) },
            Era::MacOs => Drivers { xhci: true, uefi: Uefi::Required, ..base(Ahci, NetworkAdapterType::I82545EM, Hda) },
            Era::Arm => Drivers { virtio: true, xhci: true, nvme: true, uefi: Uefi::Required, svga: true, ..base(Ahci, E1000, Hda) },
        }
    }

    /// Default (vCPUs, RAM in MiB, disk in GiB) for the era, rounded up from
    /// the vendors' minimums so a desktop install is comfortable.
    pub fn sizing(self) -> (u32, u32, u32) {
        match self {
            Era::Isa => (1, 32, 1),
            Era::Win9x | Era::Nt4 | Era::Linux22 | Era::Os2 => (1, 128, 4),
            Era::Linux24 => (1, 256, 8),
            Era::Nt5 => (1, 512, 16),
            Era::Linux26 => (1, 512, 8),
            Era::LinuxVirtio | Era::Bsd | Era::Solaris10 => (1, 1024, 16),
            Era::Nt6 | Era::Nt62 => (1, 2048, 40),
            Era::Nt10 => (2, 2048, 64),
            Era::Nt11 => (2, 4096, 64),
            Era::Linux | Era::Arm => (2, 2048, 20),
            Era::Solaris11 | Era::MacOs => (2, 2048, 32),
        }
    }
}

/// One OS line in the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guest {
    pub key: &'static str,
    pub name: &'static str,
    pub family: Family,
    /// Vendor minimums above the era default, 0 when the era default is enough.
    pub ram_mb: u32,
    pub disk_gb: u32,
}

const fn g(key: &'static str, name: &'static str, family: Family) -> Guest {
    Guest { key, name, family, ram_mb: 0, disk_gb: 0 }
}

const fn gs(key: &'static str, name: &'static str, family: Family, ram_mb: u32, disk_gb: u32) -> Guest {
    Guest { key, name, family, ram_mb, disk_gb }
}

use Family::*;

pub static GUESTS: &[Guest] = &[
    g("other", "Unlisted system", Other),
    g("dos", "DOS", Other),
    g("netware", "NetWare", Other),
    g("l4", "L4 microkernel", Other),
    g("qnx", "QNX", Other),
    g("jrockit", "JRockit Virtual Edition", Other),
    g("bootsector", "Bare boot sector", Other),
    g("windows", "Windows", Windows),
    g("windows-server", "Windows Server", Windows),
    gs("windows-server-new", "Windows Server", Windows, 4096, 64),
    g("linux", "Linux", Linux),
    g("arch", "Arch Linux", Linux),
    g("debian", "Debian", Linux),
    g("fedora", "Fedora", Linux),
    g("gentoo", "Gentoo", Linux),
    g("mandriva", "Mandriva", Linux),
    g("openmandriva", "OpenMandriva Lx", Linux),
    g("pclinuxos", "PCLinuxOS", Linux),
    g("mageia", "Mageia", Linux),
    g("oracle", "Oracle Linux", Linux),
    g("rhel", "Red Hat Enterprise Linux", Linux),
    g("opensuse", "openSUSE", Linux),
    g("sles", "SUSE Linux Enterprise", Linux),
    g("turbolinux", "Turbolinux", Linux),
    // Ubuntu Desktop asks for 4 GB of RAM and 25 GB of disk.
    gs("ubuntu", "Ubuntu", Linux, 4096, 25),
    g("lubuntu", "Lubuntu", Linux),
    g("xubuntu", "Xubuntu", Linux),
    g("xandros", "Xandros", Linux),
    g("solaris", "Oracle Solaris", Solaris),
    g("opensolaris", "OpenSolaris", Solaris),
    g("freebsd", "FreeBSD", Bsd),
    g("openbsd", "OpenBSD", Bsd),
    g("netbsd", "NetBSD", Bsd),
    g("os2", "OS/2", Os2),
    g("ecs", "eComStation", Os2),
    g("arcaos", "ArcaOS", Os2),
    g("macos", "macOS", MacOs),
];

pub fn guest(key: &str) -> Option<&'static Guest> {
    GUESTS.iter().find(|g| g.key == key)
}

/// A catalogue guest at a given era and architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub guest: &'static Guest,
    pub version: &'static str,
    pub era: Era,
    pub arch: Arch,
}

impl Profile {
    pub fn drivers(&self) -> Drivers {
        if self.arch == Arch::Arm64 {
            let mut d = Era::Arm.drivers();
            // Windows on Arm has no inbox virtio drivers.
            d.virtio = self.guest.family != Windows;
            if self.era == Era::Nt11 {
                d.uefi = Uefi::SecureTpm;
            }
            return d;
        }
        let mut d = self.era.drivers();
        if !self.arch.is_64bit() && d.uefi == Uefi::Optional {
            // 32-bit Windows and most 32-bit distributions only boot from BIOS.
            d.uefi = Uefi::No;
        }
        d
    }

    pub fn cpus(&self) -> u32 {
        self.era.sizing().0
    }

    pub fn ram_mb(&self) -> u32 {
        let era = if self.arch == Arch::Arm64 { Era::Arm.sizing().1.max(self.era.sizing().1) } else { self.era.sizing().1 };
        era.max(self.guest.ram_mb)
    }

    pub fn disk_gb(&self) -> u32 {
        self.era.sizing().2.max(self.guest.disk_gb)
    }

    pub fn description(&self) -> String {
        if self.version.is_empty() {
            format!("{}, {}", self.guest.name, self.arch.label())
        } else {
            format!("{} {}, {}", self.guest.name, self.version, self.arch.label())
        }
    }
}
