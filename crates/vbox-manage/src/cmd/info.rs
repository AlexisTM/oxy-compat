// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `list` (VBoxManageList.cpp handleList) and `showvminfo`
//! (VBoxManageInfo.cpp handleShowVMInfo).

use crate::error::{CliError, Ctx, Unhandled};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, Next, OptDef, Req, ch, opt};
use crate::help::HelpCmd;

/// What `list` lists (ListType_T).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Vms,
    RunningVms,
    OsTypes,
    OsSubtypes,
    HostDvds,
    HostFloppies,
    IntNets,
    BridgedIfs,
    HostOnlyIfs,
    HostOnlyNets,
    CloudNets,
    HostInfo,
    HostCpuIds,
    HddBackends,
    Hdds,
    Dvds,
    Floppies,
    UsbHost,
    UsbFilters,
    SystemProperties,
    Updates,
    DhcpServers,
    ExtPacks,
    Groups,
    NatNetworks,
    Webcams,
    ScreenshotFormats,
    CloudProviders,
    CloudProfiles,
    CpuProfiles,
    HostDrives,
    ExecutionEngines,
    HostPciDevices,
}

/// The list kind words in s_aListOptions order, legacy spellings included.
pub const LIST_KINDS: &[(&str, ListKind)] = &[
    ("vms", ListKind::Vms),
    ("runningvms", ListKind::RunningVms),
    ("ostypes", ListKind::OsTypes),
    ("ossubtypes", ListKind::OsSubtypes),
    ("hostdvds", ListKind::HostDvds),
    ("hostfloppies", ListKind::HostFloppies),
    ("intnets", ListKind::IntNets),
    ("hostifs", ListKind::BridgedIfs),
    ("bridgedifs", ListKind::BridgedIfs),
    ("hostonlyifs", ListKind::HostOnlyIfs),
    ("hostonlynets", ListKind::HostOnlyNets),
    ("cloudnets", ListKind::CloudNets),
    ("natnetworks", ListKind::NatNetworks),
    ("natnets", ListKind::NatNetworks),
    ("hostinfo", ListKind::HostInfo),
    ("hostcpuids", ListKind::HostCpuIds),
    ("hddbackends", ListKind::HddBackends),
    ("hdds", ListKind::Hdds),
    ("dvds", ListKind::Dvds),
    ("floppies", ListKind::Floppies),
    ("usbhost", ListKind::UsbHost),
    ("usbfilters", ListKind::UsbFilters),
    ("systemproperties", ListKind::SystemProperties),
    ("updates", ListKind::Updates),
    ("dhcpservers", ListKind::DhcpServers),
    ("extpacks", ListKind::ExtPacks),
    ("groups", ListKind::Groups),
    ("webcams", ListKind::Webcams),
    ("screenshotformats", ListKind::ScreenshotFormats),
    ("cloudproviders", ListKind::CloudProviders),
    ("cloudprofiles", ListKind::CloudProfiles),
    ("cpu-profiles", ListKind::CpuProfiles),
    ("hostdrives", ListKind::HostDrives),
    ("execution-engines", ListKind::ExecutionEngines),
    ("hostpcidevices", ListKind::HostPciDevices),
];

/// PlatformArchitecture accepted by `--platform-arch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformArch {
    X86,
    Arm,
}

impl PlatformArch {
    /// platformArchitectureToStr(const char *): case-insensitive.
    pub fn parse(s: &str) -> Option<PlatformArch> {
        let l = s.to_ascii_lowercase();
        match l.as_str() {
            "x86" | "x86_64" | "ia32" | "amd64" | "intel" => Some(PlatformArch::X86),
            "arm" | "armv8" => Some(PlatformArch::Arm),
            _ => None,
        }
    }
}

/// One list to produce, with the flags in effect when it was requested.
#[derive(Clone, Debug, PartialEq)]
pub struct ListRequest {
    pub kind: ListKind,
    /// The word as typed in the table (`hostifs`, `natnets`, ...), printed
    /// as the `[word]` header in `--multiple` mode.
    pub word: String,
    pub long: bool,
    pub sorted: bool,
    pub platform_arch: Option<PlatformArch>,
}

/// `VBoxManage list`.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// `--multiple`: every kind is listed, each under a `[word]` header
    /// separated by blank lines. Otherwise `requests` holds the last kind
    /// given, with the final flags.
    pub multiple: bool,
    pub requests: Vec<ListRequest>,
    /// With `--multiple`, VBoxManage prints each list as soon as its kind is
    /// parsed, so an error after the first kind comes after those lists. The
    /// executor prints `requests`, then renders this and exits with its code.
    pub deferred_error: Option<CliError>,
}

const ID_KIND_BASE: i32 = 1001;

static LIST_OPTS: std::sync::LazyLock<Vec<OptDef>> = std::sync::LazyLock::new(|| {
    let mut v = vec![
        opt("--long", ch('l'), Req::Nothing),
        opt("--multiple", ch('m'), Req::Nothing),
        opt("--platform-arch", ch('p'), Req::String),
        opt("--platform", ch('p'), Req::String),
        opt("--sorted", ch('s'), Req::Nothing),
    ];
    for (i, (w, _)) in LIST_KINDS.iter().enumerate() {
        v.push(opt(w, ID_KIND_BASE + i as i32, Req::Nothing));
    }
    v
});

pub fn parse_list(_name: &str, args: &[String]) -> Result<List, CliError> {
    let ctx = Ctx::new(HelpCmd::List);
    let mut g = GetOpt::new(args, &LIST_OPTS, 0, INIT_NO_STD_OPTS);
    let mut long = false;
    let mut sorted = false;
    let mut multiple = false;
    let mut platform_arch = None;
    let mut current: Option<(ListKind, String)> = None;
    let mut requests = Vec::new();
    let failed = loop {
        let err = match g.next() {
            Err(e) => ctx.get_opt(e),
            Ok(Next::End) => break None,
            Ok(Next::NonOption(s)) => ctx.syntax(format!("Unknown subcommand \"{s}\".")),
            Ok(Next::Opt(o)) => match o.id {
                c if c == ch('l') => {
                    long = true;
                    continue;
                }
                // VBoxManage falls through to the --platform-arch case here,
                // which rejects the missing value.
                c if c == ch('m') && current.is_some() => {
                    multiple = true;
                    ctx.syntax("Invalid platform architecture specified")
                }
                c if c == ch('m') => {
                    multiple = true;
                    continue;
                }
                c if c == ch('p') => match PlatformArch::parse(o.value.as_str()) {
                    Some(a) => {
                        platform_arch = Some(a);
                        continue;
                    }
                    None => ctx.syntax("Invalid platform architecture specified"),
                },
                c if c == ch('s') => {
                    sorted = true;
                    continue;
                }
                c if c >= ID_KIND_BASE && ((c - ID_KIND_BASE) as usize) < LIST_KINDS.len() => {
                    let (word, kind) = LIST_KINDS[(c - ID_KIND_BASE) as usize];
                    current = Some((kind, word.to_string()));
                    if multiple {
                        requests.push(ListRequest { kind, word: word.to_string(), long, sorted, platform_arch });
                    }
                    continue;
                }
                _ => ctx.get_opt(Unhandled::Opt(o)),
            },
        };
        break Some(err);
    };
    if let Some(err) = failed {
        if multiple && !requests.is_empty() {
            return Ok(List { multiple, requests, deferred_error: Some(err) });
        }
        return Err(err);
    }
    let Some((kind, word)) = current else {
        return Err(ctx.syntax("Missing subcommand for \"list\" command.\n"));
    };
    if !multiple {
        requests.push(ListRequest { kind, word, long, sorted, platform_arch });
    }
    Ok(List { multiple, requests, deferred_error: None })
}

/// `VBoxManage showvminfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowVmInfo {
    pub vm: String,
    /// `--details`.
    pub details: bool,
    /// `--machinereadable`.
    pub machine_readable: bool,
    /// `--log <n>`: print log file `n` instead of the report.
    pub log: Option<u32>,
    /// `--password-id`.
    pub password_id: Option<String>,
    /// `--password`: a file name, or `-` to prompt.
    pub password: Option<String>,
}

impl ShowVmInfo {
    /// The report form handleShowVMInfo picks when `log` is not set.
    pub fn report_details(&self) -> crate::output::showvminfo::VmInfoDetails {
        use crate::output::showvminfo::VmInfoDetails;
        if self.machine_readable {
            VmInfoDetails::MachineReadable
        } else if self.details {
            VmInfoDetails::Full
        } else {
            VmInfoDetails::Standard
        }
    }

    /// The encryption password to add, only when both id and password are given.
    pub fn password_to_add(&self) -> Option<(&str, &str)> {
        match (&self.password_id, &self.password) {
            (Some(id), Some(pw)) if !id.is_empty() => Some((id, pw)),
            _ => None,
        }
    }
}

const SHOWVMINFO_OPTS: &[OptDef] = &[
    opt("--details", ch('D'), Req::Nothing),
    opt("-details", ch('D'), Req::Nothing),
    opt("--machinereadable", ch('M'), Req::Nothing),
    opt("-machinereadable", ch('M'), Req::Nothing),
    opt("--log", ch('l'), Req::U32),
    opt("--password-id", ch('i'), Req::String),
    opt("-password-id", ch('i'), Req::String),
    opt("--password", ch('w'), Req::String),
    opt("-password", ch('w'), Req::String),
];

pub fn parse_showvminfo(_name: &str, args: &[String]) -> Result<ShowVmInfo, CliError> {
    let ctx = Ctx::new(HelpCmd::Showvminfo);
    let mut g = GetOpt::new(args, SHOWVMINFO_OPTS, 0, INIT_NO_STD_OPTS);
    let mut r = ShowVmInfo {
        vm: String::new(),
        details: false,
        machine_readable: false,
        log: None,
        password_id: None,
        password: None,
    };
    let mut vm = None;
    loop {
        match g.next() {
            Err(e) => return Err(ctx.get_opt(e)),
            Ok(Next::End) => break,
            Ok(Next::NonOption(s)) => {
                if vm.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                vm = Some(s);
            }
            Ok(Next::Opt(o)) => match o.id {
                c if c == ch('D') => r.details = true,
                c if c == ch('M') => r.machine_readable = true,
                c if c == ch('l') => r.log = Some(o.value.u32()),
                c if c == ch('i') => r.password_id = Some(o.value.as_str().to_string()),
                c if c == ch('w') => r.password = Some(o.value.as_str().to_string()),
                _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
            },
        }
    }
    let Some(vm) = vm else {
        return Err(ctx.syntax("VM name or UUID required"));
    };
    // VBoxManage checks this after looking up the VM.
    if r.log.is_some() && (r.machine_readable || r.details) {
        return Err(ctx.syntax("Option --log is exclusive"));
    }
    r.vm = vm;
    Ok(r)
}
