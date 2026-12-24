// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! VMware guest OS identifiers.
//!
//! Two spellings exist: the `.vmx` `guestOS` value ("ubuntu-64") and the
//! vSphere API `GuestOsIdentifier` used by `vmw:osType` in OVF
//! ("ubuntu64Guest"). The rows below are ids seen in files written by
//! Workstation, Fusion and ESXi and in the public vSphere API reference;
//! the mapping to OS type ids (the labels VirtualBox-style tools use) and to engine `os` tokens is ours. Unknown ids fall back to the
//! generic type of their family and bitness (`-64` suffix), never to a
//! guessed specific version. `arm-` prefixed ids (Fusion on Apple silicon)
//! map to the `_arm64` variant of the same type.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmwareGuestOs {
    /// `.vmx` spelling, compared case-insensitively.
    pub vmx_id: &'static str,
    /// oxy-model OS type id.
    pub model_id: &'static str,
    /// vSphere API id, empty when not known.
    pub vsphere_id: &'static str,
    /// The id written on export for `model_id`.
    pub preferred: bool,
}

const fn g(vmx_id: &'static str, model_id: &'static str, vsphere_id: &'static str, preferred: bool) -> VmwareGuestOs {
    VmwareGuestOs { vmx_id, model_id, vsphere_id, preferred }
}

const P: bool = true;
const N: bool = false;

static TABLE: &[VmwareGuestOs] = &[
    g("dos", "DOS", "dosGuest", P),
    g("win31", "Windows31", "win31Guest", P),
    g("win95", "Windows95", "win95Guest", P),
    g("win98", "Windows98", "win98Guest", P),
    g("winMe", "WindowsMe", "winMeGuest", P),
    g("winNT", "WindowsNT4", "winNTGuest", P),
    g("win2000Pro", "Windows2000", "win2000ProGuest", P),
    g("win2000Serv", "Windows2000", "win2000ServGuest", N),
    g("win2000AdvServ", "Windows2000", "win2000AdvServGuest", N),
    g("winXPHome", "WindowsXP", "winXPHomeGuest", N),
    g("winXPPro", "WindowsXP", "winXPProGuest", P),
    g("winXPPro-64", "WindowsXP_64", "winXPPro64Guest", P),
    g("winNetWeb", "Windows2003", "winNetWebGuest", N),
    g("winNetStandard", "Windows2003", "winNetStandardGuest", N),
    g("winNetEnterprise", "Windows2003", "winNetEnterpriseGuest", P),
    g("winNetDatacenter", "Windows2003", "winNetDatacenterGuest", N),
    g("winNetBusiness", "Windows2003", "winNetBusinessGuest", N),
    g("winNetStandard-64", "Windows2003_64", "winNetStandard64Guest", N),
    g("winNetEnterprise-64", "Windows2003_64", "winNetEnterprise64Guest", P),
    g("winNetDatacenter-64", "Windows2003_64", "winNetDatacenter64Guest", N),
    g("winVista", "WindowsVista", "winVistaGuest", P),
    g("winVista-64", "WindowsVista_64", "winVista64Guest", P),
    g("longhorn", "Windows2008", "winLonghornGuest", P),
    g("longhorn-64", "Windows2008_64", "winLonghorn64Guest", P),
    g("windows7", "Windows7", "windows7Guest", P),
    g("windows7-64", "Windows7_64", "windows7_64Guest", P),
    g("windows7srv-64", "Windows2008_64", "windows7Server64Guest", N),
    g("windows8", "Windows8", "windows8Guest", P),
    g("windows8-64", "Windows8_64", "windows8_64Guest", P),
    g("windows8srv-64", "Windows2012_64", "windows8Server64Guest", P),
    g("windows9", "Windows10", "windows9Guest", P),
    g("windows9-64", "Windows10_64", "windows9_64Guest", P),
    g("windows9srv-64", "Windows2016_64", "windows9Server64Guest", P),
    g("windows2019srv-64", "Windows2019_64", "windows2019srv_64Guest", P),
    g("windows2019srvNext-64", "Windows2022_64", "windows2019srvNext_64Guest", P),
    g("windows2022srvNext-64", "Windows2025_64", "windows2022srvNext_64Guest", P),
    g("windows11-64", "Windows11_64", "windows11_64Guest", P),
    g("otherLinux", "Linux", "otherLinuxGuest", P),
    g("otherLinux-64", "Linux_64", "otherLinux64Guest", P),
    g("other22xLinux", "Linux22", "", P),
    g("other24xLinux", "Linux24", "other24xLinuxGuest", P),
    g("other24xLinux-64", "Linux24_64", "other24xLinux64Guest", P),
    g("other26xLinux", "Linux26", "other26xLinuxGuest", P),
    g("other26xLinux-64", "Linux26_64", "other26xLinux64Guest", P),
    g("other3xLinux", "Linux26", "other3xLinuxGuest", N),
    g("other3xLinux-64", "Linux26_64", "other3xLinux64Guest", N),
    g("other4xLinux", "Linux26", "other4xLinuxGuest", N),
    g("other4xLinux-64", "Linux26_64", "other4xLinux64Guest", N),
    g("other5xLinux", "Linux26", "other5xLinuxGuest", N),
    g("other5xLinux-64", "Linux26_64", "other5xLinux64Guest", N),
    g("other6xLinux", "Linux26", "other6xLinuxGuest", N),
    g("other6xLinux-64", "Linux26_64", "other6xLinux64Guest", N),
    g("ubuntu", "Ubuntu", "ubuntuGuest", P),
    g("ubuntu-64", "Ubuntu_64", "ubuntu64Guest", P),
    g("debian4", "Debian4", "debian4Guest", P),
    g("debian4-64", "Debian4_64", "debian4_64Guest", P),
    g("debian5", "Debian5", "debian5Guest", P),
    g("debian5-64", "Debian5_64", "debian5_64Guest", P),
    g("debian6", "Debian6", "debian6Guest", P),
    g("debian6-64", "Debian6_64", "debian6_64Guest", P),
    g("debian7", "Debian7", "debian7Guest", P),
    g("debian7-64", "Debian7_64", "debian7_64Guest", P),
    g("debian8", "Debian8", "debian8Guest", P),
    g("debian8-64", "Debian8_64", "debian8_64Guest", P),
    g("debian9", "Debian9", "debian9Guest", P),
    g("debian9-64", "Debian9_64", "debian9_64Guest", P),
    g("debian10", "Debian10", "debian10Guest", P),
    g("debian10-64", "Debian10_64", "debian10_64Guest", P),
    g("debian11", "Debian11", "debian11Guest", P),
    g("debian11-64", "Debian11_64", "debian11_64Guest", P),
    g("debian12", "Debian12", "debian12Guest", P),
    g("debian12-64", "Debian12_64", "debian12_64Guest", P),
    g("debian13", "Debian13", "debian13Guest", P),
    g("debian13-64", "Debian13_64", "debian13_64Guest", P),
    g("redhat", "RedHat", "redhatGuest", N),
    g("rhel2", "RedHat", "rhel2Guest", P),
    g("rhel3", "RedHat3", "rhel3Guest", P),
    g("rhel3-64", "RedHat3_64", "rhel3_64Guest", P),
    g("rhel4", "RedHat4", "rhel4Guest", P),
    g("rhel4-64", "RedHat4_64", "rhel4_64Guest", P),
    g("rhel5", "RedHat5", "rhel5Guest", P),
    g("rhel5-64", "RedHat5_64", "rhel5_64Guest", P),
    g("rhel6", "RedHat6", "rhel6Guest", P),
    g("rhel6-64", "RedHat6_64", "rhel6_64Guest", P),
    g("rhel7", "RedHat", "rhel7Guest", N),
    g("rhel7-64", "RedHat7_64", "rhel7_64Guest", P),
    g("rhel8-64", "RedHat8_64", "rhel8_64Guest", P),
    g("rhel9-64", "RedHat9_64", "rhel9_64Guest", P),
    g("rhel10-64", "RedHat10_64", "rhel10_64Guest", P),
    g("centos", "RedHat", "centosGuest", N),
    g("centos-64", "RedHat_64", "centos64Guest", P),
    g("centos6", "RedHat6", "centos6Guest", N),
    g("centos6-64", "RedHat6_64", "centos6_64Guest", N),
    g("centos7", "RedHat", "centos7Guest", N),
    g("centos7-64", "RedHat7_64", "centos7_64Guest", N),
    g("centos8-64", "RedHat8_64", "centos8_64Guest", N),
    g("centos9-64", "RedHat9_64", "centos9_64Guest", N),
    g("rockylinux-64", "RedHat_64", "rockylinux_64Guest", N),
    g("almalinux-64", "RedHat_64", "almalinux_64Guest", N),
    g("oraclelinux", "Oracle", "oracleLinuxGuest", P),
    g("oraclelinux-64", "Oracle_64", "oracleLinux64Guest", P),
    g("oraclelinux6", "Oracle6", "oracleLinux6Guest", P),
    g("oraclelinux6-64", "Oracle6_64", "oracleLinux6_64Guest", P),
    g("oraclelinux7-64", "Oracle7_64", "oracleLinux7_64Guest", P),
    g("oraclelinux8-64", "Oracle8_64", "oracleLinux8_64Guest", P),
    g("oraclelinux9-64", "Oracle9_64", "oracleLinux9_64Guest", P),
    g("fedora", "Fedora", "fedoraGuest", P),
    g("fedora-64", "Fedora_64", "fedora64Guest", P),
    g("opensuse", "OpenSUSE", "opensuseGuest", P),
    g("opensuse-64", "OpenSUSE_64", "opensuse64Guest", P),
    g("sles", "SUSE_LE", "slesGuest", P),
    g("sles-64", "SUSE_LE_64", "sles64Guest", P),
    g("sles10", "SUSE_LE", "sles10Guest", N),
    g("sles10-64", "SUSE_LE_64", "sles10_64Guest", N),
    g("sles11", "SUSE_LE", "sles11Guest", N),
    g("sles11-64", "SUSE_LE_64", "sles11_64Guest", N),
    g("sles12-64", "SUSE_LE_64", "sles12_64Guest", N),
    g("sles15-64", "SUSE_LE_64", "sles15_64Guest", N),
    g("sles16-64", "SUSE_LE_64", "sles16_64Guest", N),
    g("mandrake", "Mandriva", "mandrakeGuest", N),
    g("mandriva", "Mandriva", "mandrivaGuest", P),
    g("mandriva-64", "Mandriva_64", "mandriva64Guest", P),
    g("turbolinux", "Turbolinux", "turboLinuxGuest", P),
    g("turbolinux-64", "Turbolinux_64", "turboLinux64Guest", P),
    g("asianux3", "Linux", "asianux3Guest", N),
    g("asianux3-64", "Linux_64", "asianux3_64Guest", N),
    g("asianux4", "Linux", "asianux4Guest", N),
    g("asianux4-64", "Linux_64", "asianux4_64Guest", N),
    g("asianux5-64", "Linux_64", "asianux5_64Guest", N),
    g("asianux7-64", "Linux_64", "asianux7_64Guest", N),
    g("asianux8-64", "Linux_64", "asianux8_64Guest", N),
    g("vmware-photon-64", "Linux_64", "vmwarePhoton64Guest", N),
    g("coreos-64", "Linux_64", "coreos64Guest", N),
    g("amazonlinux2-64", "Linux_64", "amazonlinux2_64Guest", N),
    g("amazonlinux3-64", "Linux_64", "amazonlinux3_64Guest", N),
    g("freebsd", "FreeBSD", "freebsdGuest", P),
    g("freebsd-64", "FreeBSD_64", "freebsd64Guest", P),
    g("freebsd11", "FreeBSD", "freebsd11Guest", N),
    g("freebsd11-64", "FreeBSD_64", "freebsd11_64Guest", N),
    g("freebsd12", "FreeBSD", "freebsd12Guest", N),
    g("freebsd12-64", "FreeBSD_64", "freebsd12_64Guest", N),
    g("freebsd13", "FreeBSD", "freebsd13Guest", N),
    g("freebsd13-64", "FreeBSD_64", "freebsd13_64Guest", N),
    g("freebsd14", "FreeBSD", "freebsd14Guest", N),
    g("freebsd14-64", "FreeBSD_64", "freebsd14_64Guest", N),
    g("solaris6", "Solaris", "solaris6Guest", N),
    g("solaris7", "Solaris", "solaris7Guest", N),
    g("solaris8", "Solaris", "solaris8Guest", N),
    g("solaris9", "Solaris", "solaris9Guest", N),
    g("solaris10", "Solaris", "solaris10Guest", P),
    g("solaris10-64", "Solaris_64", "solaris10_64Guest", P),
    g("solaris11-64", "Solaris11_64", "solaris11_64Guest", P),
    g("netware4", "Netware", "netware4Guest", N),
    g("netware5", "Netware", "netware5Guest", N),
    g("netware6", "Netware", "netware6Guest", P),
    g("os2", "OS2", "os2Guest", P),
    g("eComStation", "OS2eCS", "eComStationGuest", P),
    g("eComStation2", "OS2eCS", "eComStation2Guest", N),
    g("darwin", "MacOS", "darwinGuest", P),
    g("darwin-64", "MacOS_64", "darwin64Guest", P),
    g("darwin10", "MacOS106", "darwin10Guest", P),
    g("darwin10-64", "MacOS106_64", "darwin10_64Guest", P),
    g("darwin11", "MacOS", "darwin11Guest", N),
    g("darwin11-64", "MacOS107_64", "darwin11_64Guest", P),
    g("darwin12-64", "MacOS108_64", "darwin12_64Guest", P),
    g("darwin13-64", "MacOS109_64", "darwin13_64Guest", P),
    g("darwin14-64", "MacOS1010_64", "darwin14_64Guest", P),
    g("darwin15-64", "MacOS1011_64", "darwin15_64Guest", P),
    g("darwin16-64", "MacOS1012_64", "darwin16_64Guest", P),
    g("darwin17-64", "MacOS1013_64", "darwin17_64Guest", P),
    g("darwin18-64", "MacOS_64", "darwin18_64Guest", N),
    g("darwin19-64", "MacOS_64", "darwin19_64Guest", N),
    g("darwin20-64", "MacOS_64", "darwin20_64Guest", N),
    g("darwin21-64", "MacOS_64", "darwin21_64Guest", N),
    g("darwin22-64", "MacOS_64", "darwin22_64Guest", N),
    g("darwin23-64", "MacOS_64", "darwin23_64Guest", N),
    g("other", "Other", "otherGuest", P),
    g("other-64", "Other_64", "otherGuest64", P),
    g("openserver5", "Other", "openServer5Guest", N),
    g("openserver6", "Other", "openServer6Guest", N),
    g("unixware7", "Other", "unixWare7Guest", N),
    g("vmkernel", "Other_64", "vmkernelGuest", N),
    g("vmkernel5", "Other_64", "vmkernel5Guest", N),
    g("vmkernel6", "Other_64", "vmkernel6Guest", N),
    g("vmkernel65", "Other_64", "vmkernel65Guest", N),
    g("vmkernel7", "Other_64", "vmkernel7Guest", N),
    g("vmkernel8", "Other_64", "vmkernel8Guest", N),
];

/// Model types with no VMware id of their own, and the id written for them.
static EXPORT_ONLY: &[(&str, &str)] = &[
    ("Windows81", "windows8"),
    ("Windows81_64", "windows8-64"),
    ("WindowsNT3x", "winNT"),
    ("WindowsNT", "winNT"),
    ("WindowsNT_64", "windows9-64"),
];

pub fn table() -> &'static [VmwareGuestOs] {
    TABLE
}

/// Result of mapping a VMware id to a model type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestOsMatch {
    pub model_id: &'static str,
    /// False when the id was unknown and a generic family type was chosen.
    pub exact: bool,
}

/// `.vmx` `guestOS` value to an oxy-model OS type id.
pub fn model_os_type(vmx_id: &str) -> GuestOsMatch {
    let id = vmx_id.trim();
    if let Some(base) = strip_ci(id, "arm-") {
        let m = model_os_type(base);
        return GuestOsMatch { model_id: arm_variant(m.model_id), exact: m.exact };
    }
    if let Some(row) = TABLE.iter().find(|r| r.vmx_id.eq_ignore_ascii_case(id)) {
        return GuestOsMatch { model_id: row.model_id, exact: true };
    }
    GuestOsMatch { model_id: family_fallback(id), exact: false }
}

/// oxy-model OS type id to the `.vmx` `guestOS` value written on export.
pub fn vmx_guest_os(model_id: &str) -> &'static str {
    if let Some(row) = TABLE.iter().find(|r| r.preferred && r.model_id.eq_ignore_ascii_case(model_id)) {
        return row.vmx_id;
    }
    if let Some((_, v)) = EXPORT_ONLY.iter().find(|(m, _)| m.eq_ignore_ascii_case(model_id)) {
        return v;
    }
    if let Some(row) = TABLE.iter().find(|r| r.model_id.eq_ignore_ascii_case(model_id)) {
        return row.vmx_id;
    }
    reverse_fallback(model_id)
}

/// Like `vmx_guest_os`, but ARM types get the `arm-` prefixed id.
pub fn vmx_guest_os_string(model_id: &str) -> String {
    if let Some(stem) = model_id.strip_suffix("_arm64") {
        return format!("arm-{}", vmx_guest_os(&format!("{stem}_64")));
    }
    vmx_guest_os(model_id).to_string()
}

/// vSphere `GuestOsIdentifier` ("ubuntu64Guest") to the `.vmx` spelling.
pub fn vsphere_to_vmx(vsphere: &str) -> String {
    let v = vsphere.trim();
    if let Some(row) = TABLE.iter().find(|r| !r.vsphere_id.is_empty() && r.vsphere_id.eq_ignore_ascii_case(v)) {
        return row.vmx_id.to_string();
    }
    let stem = strip_suffix_ci(v, "Guest").unwrap_or(v);
    if let Some(s) = strip_suffix_ci(stem, "Server64") {
        return format!("{s}srv-64");
    }
    if let Some(s) = stem.strip_suffix("_64") {
        return format!("{s}-64");
    }
    if let Some(s) = stem.strip_suffix("64") {
        return format!("{s}-64");
    }
    stem.to_string()
}

/// `.vmx` spelling to the vSphere id; rule based for ids missing from the table.
pub fn vmx_to_vsphere(vmx_id: &str) -> String {
    let id = vmx_id.trim();
    if let Some(row) = TABLE.iter().find(|r| r.vmx_id.eq_ignore_ascii_case(id) && !r.vsphere_id.is_empty()) {
        return row.vsphere_id.to_string();
    }
    match id.strip_suffix("-64") {
        Some(s) => format!("{s}_64Guest"),
        None => format!("{id}Guest"),
    }
}

/// vSphere id straight to a model type.
pub fn model_os_type_from_vsphere(vsphere: &str) -> GuestOsMatch {
    model_os_type(&vsphere_to_vmx(vsphere))
}

pub fn is_64bit_id(vmx_id: &str) -> bool {
    let id = vmx_id.trim();
    id.ends_with("-64") || id.ends_with("_64")
}

fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &s[prefix.len()..])
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(cut) && s[cut..].eq_ignore_ascii_case(suffix)).then(|| &s[..cut])
}

fn family_fallback(id: &str) -> &'static str {
    let l = id.to_ascii_lowercase();
    let b64 = is_64bit_id(&l);
    let pick = |a: &'static str, b: &'static str| if b64 { b } else { a };
    let starts = |p: &str| l.starts_with(p);
    if starts("win") || starts("longhorn") {
        pick("WindowsNT", "WindowsNT_64")
    } else if starts("ubuntu") {
        pick("Ubuntu", "Ubuntu_64")
    } else if starts("debian") {
        pick("Debian", "Debian_64")
    } else if starts("rhel") || starts("centos") || starts("rocky") || starts("alma") || starts("redhat") {
        pick("RedHat", "RedHat_64")
    } else if starts("oraclelinux") {
        pick("Oracle", "Oracle_64")
    } else if starts("fedora") {
        pick("Fedora", "Fedora_64")
    } else if starts("sles") {
        pick("SUSE_LE", "SUSE_LE_64")
    } else if starts("opensuse") {
        pick("OpenSUSE", "OpenSUSE_64")
    } else if starts("freebsd") {
        pick("FreeBSD", "FreeBSD_64")
    } else if starts("darwin") {
        pick("MacOS", "MacOS_64")
    } else if starts("solaris") {
        pick("Solaris", "Solaris_64")
    } else if starts("netware") {
        "Netware"
    } else if starts("os2") || starts("ecomstation") {
        "OS2"
    } else if l.contains("linux") {
        pick("Linux", "Linux_64")
    } else {
        pick("Other", "Other_64")
    }
}

fn reverse_fallback(model_id: &str) -> &'static str {
    let b64 = model_id.ends_with("_64") || model_id.ends_with("_arm64");
    let pick = |a: &'static str, b: &'static str| if b64 { b } else { a };
    let id = model_id;
    let starts = |p: &str| id.starts_with(p);
    if starts("Ubuntu") || starts("Lubuntu") || starts("Xubuntu") {
        pick("ubuntu", "ubuntu-64")
    } else if starts("Debian") {
        pick("debian10", "debian10-64")
    } else if starts("Oracle") {
        pick("oraclelinux", "oraclelinux-64")
    } else if starts("Fedora") {
        pick("fedora", "fedora-64")
    } else if starts("OpenSUSE") {
        pick("opensuse", "opensuse-64")
    } else if starts("Windows") {
        pick("winNT", "windows9-64")
    } else if starts("FreeBSD") {
        pick("freebsd", "freebsd-64")
    } else if starts("Solaris") || starts("OpenSolaris") {
        pick("solaris10", "solaris10-64")
    } else if starts("MacOS") {
        pick("darwin", "darwin-64")
    } else if starts("OS2") {
        "os2"
    } else if ["Linux", "RedHat", "Arch", "Gentoo", "Mandriva", "Turbolinux", "SUSE", "Xandros"].iter().any(|p| starts(p)) {
        pick("otherLinux", "otherLinux-64")
    } else {
        pick("other", "other-64")
    }
}

/// OS type id to the engine's `os` token: the engine guest kind whose
/// defaults and device era suit that guest best. FreeBSD has one id for
/// every release: `recent` says the guest is a current one.
pub fn engine_os(model_id: &str, recent: bool) -> &'static str {
    let id = model_id.strip_suffix("_arm64").or_else(|| model_id.strip_suffix("_64")).unwrap_or(model_id);
    let starts = |p: &str| id.starts_with(p);
    let num = |p: &str| id.strip_prefix(p).and_then(|r| r.parse::<u32>().ok());
    if starts("Windows11") || starts("Windows2022") || starts("Windows2025") {
        "windows-11"
    } else if starts("Windows10") || starts("Windows2016") || starts("Windows2019") {
        "windows-10"
    } else if starts("Windows7") || starts("Windows8") || starts("WindowsVista") || starts("Windows2008") || starts("Windows2012") {
        "windows-7"
    } else if id == "DOS" || starts("Windows3") {
        "ms-dos"
    } else if starts("Windows9") || starts("WindowsMe") {
        "windows-9x"
    } else if starts("Windows") {
        "windows-xp"
    } else if starts("OS2") || starts("Netware") {
        "old-pc"
    } else if let Some(n) = num("Debian") {
        match n {
            13.. => "debian-13",
            12 => "debian-12",
            9..=11 => "linux",
            _ => "linux-2.6",
        }
    } else if let Some(n) = num("Ubuntu") {
        if n >= 24 { "ubuntu-24.04" } else if n >= 18 { "ubuntu-22.04" } else { "linux-2.6" }
    } else if starts("Ubuntu") || starts("Debian") || starts("Fedora") || starts("OpenSUSE") || starts("Oracle") {
        match id {
            "Fedora" => "fedora-41",
            "OpenSUSE" => "opensuse",
            _ => "linux",
        }
    } else if let Some(n) = num("RedHat") {
        if n >= 9 { "rocky-9" } else if n >= 7 { "linux" } else { "linux-2.6" }
    } else if starts("ArchLinux") {
        "arch"
    } else if starts("Linux22") || starts("Linux24") {
        "linux-2.4"
    } else if starts("Linux26") || starts("Linux") || starts("RedHat") || starts("SUSE") || starts("Gentoo") || starts("Mandriva") {
        "linux"
    } else if starts("FreeBSD") {
        if recent { "freebsd-14" } else { "freebsd-old" }
    } else if starts("OpenBSD") {
        "openbsd-7"
    } else {
        "other"
    }
}

fn arm_variant(model_id: &str) -> &'static str {
    let stem = model_id.strip_suffix("_64").unwrap_or(model_id);
    match stem {
        s if s.starts_with("Windows") => "Windows11_arm64",
        s if s.starts_with("Ubuntu") => "Ubuntu_arm64",
        s if s.starts_with("Debian") => "Debian_arm64",
        s if s.starts_with("Fedora") => "Fedora_arm64",
        s if s.starts_with("Linux") || s.starts_with("RedHat") || s.starts_with("Oracle") || s.starts_with("OpenSUSE") => "Linux_arm64",
        _ => "Other_arm64",
    }
}
