// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `internalcommands` (VBoxInternalManage.cpp). It predates the generated
//! help and prints its own usage text and syntax errors.

use crate::error::{CliError, ExitCode, Piece, Stream, argument, version_line};
use crate::getopt::{GetOpt, GetOptError, ID_HELP, ID_VERSION, Next, Opt, OptDef, Req, ch, opt};
use crate::values::{self, NumStatus, Uuid};

/// USAGECATEGORY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Usage {
    LoadSyms,
    LoadMap,
    SetHdUuid,
    ListPartitions,
    CreateRawVmdk,
    RenameVmdk,
    ConvertToRaw,
    ConvertHd,
    DumpHdInfo,
    DebugLog,
    SetHdParentUuid,
    PasswordHash,
    GuestStats,
    RepairHd,
    All,
}

const SECTIONS: &[(Usage, &str)] = &[
    (
        Usage::LoadMap,
        "  loadmap <vmname|uuid> <symfile> <address> [module] [subtrahend] [segment]\n\
         \x20     This will instruct DBGF to load the given map file\n\
         \x20     during initialization.  (See also loadmap in the debugger.)\n\
         \n",
    ),
    (
        Usage::LoadSyms,
        "  loadsyms <vmname|uuid> <symfile> [delta] [module] [module address]\n\
         \x20     This will instruct DBGF to load the given symbol file\n\
         \x20     during initialization.\n\
         \n",
    ),
    (
        Usage::SetHdUuid,
        "  sethduuid <filepath> [<uuid>]\n\
         \x20      Assigns a new UUID to the given image file. This way, multiple copies\n\
         \x20      of a container can be registered.\n\
         \n",
    ),
    (
        Usage::SetHdParentUuid,
        "  sethdparentuuid <filepath> <uuid>\n\
         \x20      Assigns a new parent UUID to the given image file.\n\
         \n",
    ),
    (
        Usage::DumpHdInfo,
        "  dumphdinfo <filepath>\n\
         \x20      Prints information about the image at the given location.\n\
         \n",
    ),
    (
        Usage::ListPartitions,
        "  listpartitions -rawdisk <diskname>\n\
         \x20      Lists all partitions on <diskname>.\n\
         \n",
    ),
    (
        Usage::CreateRawVmdk,
        "  createrawvmdk --filename <filename> --rawdisk <diskname>\n\
         \x20               [--partitions <list of partition numbers> [--mbr <filename>] ]\n\
         \x20               [--relative]\n\
         \x20      Creates a new VMDK image which gives direct access to a physical hard\n\
         \x20      disk on the host. The entire disk can be presented to the guest or\n\
         \x20      just specific partitions specified using the --partitions parameter.\n\
         \x20      If access to individual partitions is granted, then the --mbr parameter\n\
         \x20      can be used to specify an alternative Master Boot Record (MBR) (note\n\
         \x20      that the partitioning information in the MBR file is ignored). The\n\
         \x20      format of the diskname argument for the --rawdisk parameter varies by\n\
         \x20      platform but can be determined using the command:\n\
         \x20        VBoxManage list hostdrives\n\
         \x20      The output lists the available drives and their partitions along with\n\
         \x20      their partition types and sizes.\n\
         \x20      On Linux, FreeBSD, and Windows hosts the --relative parameter creates a\n\
         \x20      VMDK image file which references the specified individual partitions\n\
         \x20      directly instead of referencing the partitions by their offset from\n\
         \x20      the start of the physical disk.\n\
         \n\
         \x20      Nota Bene: The 'createrawvdk' subcommand is deprecated. The equivalent\n\
         \x20      functionality is available using the 'VBoxManage createmedium' command\n\
         \x20      and should be used instead. See 'VBoxManage help createmedium' for\n\
         \x20      details.\n\
         \n",
    ),
    (
        Usage::RenameVmdk,
        "  renamevmdk -from <filename> -to <filename>\n\
         \x20      Renames an existing VMDK image, including the base file and all its extents.\n\
         \n",
    ),
    (
        Usage::ConvertToRaw,
        "  converttoraw [-format <fileformat>] <filename> <outputfile>\n\
         \x20      Convert image to raw, writing to file.\n\
         \n",
    ),
    (
        Usage::ConvertHd,
        "  converthd [-srcformat VDI|VMDK|VHD|RAW]\n\
         \x20           [-dstformat VDI|VMDK|VHD|RAW]\n\
         \x20           <inputfile> <outputfile>\n\
         \x20      converts hard disk images between formats\n\
         \n",
    ),
    (
        Usage::RepairHd,
        "  repairhd [-dry-run]\n\
         \x20          [-format VDI|VMDK|VHD|...]\n\
         \x20          <filename>\n\
         \x20      Tries to repair corrupted disk images\n\
         \n",
    ),
    (
        Usage::DebugLog,
        "  debuglog <vmname|uuid> [--enable|--disable] [--flags todo]\n\
         \x20          [--groups todo] [--destinations todo]\n\
         \x20      Controls debug logging.\n\
         \n",
    ),
    (
        Usage::PasswordHash,
        "  passwordhash <password>\n\
         \x20      Generates a password hash.\n\
         \n",
    ),
    (
        Usage::GuestStats,
        "  gueststats <vmname|uuid> [--interval <seconds>]\n\
         \x20      Obtains and prints internal guest statistics.\n\
         \x20      Sets the update interval if specified.\n\
         \n",
    ),
];

/// printUsageInternal.
fn usage_text(cat: Usage) -> String {
    let mut s = String::from("Usage: VBoxManage internalcommands <command> [command arguments]\n\nCommands:\n\n");
    for (c, text) in SECTIONS {
        if cat == Usage::All || cat == *c {
            s.push_str(text);
        }
    }
    s.push_str(
        "WARNING: This is a development tool and should only be used to analyse\n\
         \x20        problems. It is completely unsupported and will change in\n\
         \x20        incompatible ways without warning.\n",
    );
    s
}

/// printUsageInternalCmds: the complete `internalcommands` usage text.
pub fn internal_commands_usage() -> String {
    usage_text(Usage::All)
}

/// errorSyntaxInternal.
fn syntax(cat: Usage, msg: impl AsRef<str>) -> CliError {
    CliError::new(ExitCode::Syntax)
        .push(Stream::Stderr, Piece::Logo)
        .push(Stream::Stderr, Piece::Text(usage_text(cat)))
        .push(Stream::Stderr, Piece::Text(format!("\nSyntax error: {}\n", msg.as_ref())))
}

/// What errorGetOptInternal got.
enum Bad {
    Opt(Opt),
    NonOption(String),
    Err(GetOptError),
}

/// errorGetOptInternal.
fn getopt_error(cat: Usage, bad: Bad) -> CliError {
    if let Bad::Opt(o) = &bad {
        if o.id == ID_VERSION {
            return CliError::new(ExitCode::Success).push(Stream::Stdout, Piece::Text(version_line()));
        }
        if o.id == ID_HELP {
            return CliError::new(ExitCode::Success)
                .push(Stream::Stderr, Piece::Logo)
                .push(Stream::Stdout, Piece::Text(usage_text(cat)));
        }
    }
    let msg = match bad {
        Bad::NonOption(s) => format!("Invalid parameter '{s}'"),
        Bad::Opt(o) if (0x20..0x7f).contains(&o.id) => format!("Invalid option -{}", o.id as u8 as char),
        Bad::Opt(o) => format!("Invalid option case {}", o.id),
        Bad::Err(GetOptError::UnknownOption { arg, .. }) => format!("Unknown option: {arg}"),
        Bad::Err(GetOptError::InvalidArgumentFormat { value, .. }) => format!("Invalid argument format: {value}"),
        Bad::Err(e) => match e.def() {
            Some(d) => format!("{}: {}", d.long, e.status_text()),
            None => e.status_text().to_string(),
        },
    };
    CliError::new(ExitCode::Syntax)
        .push(Stream::Stderr, Piece::Logo)
        .push(Stream::Stderr, Piece::Text(usage_text(cat)))
        .push(Stream::Stderr, Piece::Error(msg))
}

/// `VBoxManage internalcommands <command>`.
#[derive(Clone, Debug, PartialEq)]
pub enum InternalCommands {
    /// Adds a `VBoxInternal/DBGF/loadmap/<key>` extra data set. `vm` is empty
    /// when no argument was given (the machine lookup then fails first).
    LoadMap {
        vm: String,
        filename: String,
        address: u64,
        module: Option<String>,
        /// Only stored when non-zero.
        subtrahend: u64,
        segment: Option<u32>,
    },
    /// Adds a `VBoxInternal/DBGF/loadsyms/<key>` extra data set.
    LoadSyms {
        vm: String,
        filename: String,
        delta: Option<i64>,
        module: Option<String>,
        module_address: Option<u64>,
        module_size: Option<u64>,
    },
    /// `uuid` is `None` to generate a new one.
    SetHdUuid { filename: String, uuid: Option<String> },
    SetHdParentUuid { filename: String, uuid: String },
    DumpHdInfo { filename: String },
    ListPartitions { rawdisk: String },
    /// Runs createmedium with [`InternalCommands::createmedium_args`] after
    /// printing [`CREATERAWVMDK_DEPRECATION`] to stderr.
    CreateRawVmdk { filename: String, rawdisk: String, partitions: Option<String>, mbr: Option<String>, relative: bool },
    RenameVmdk { from: String, to: String },
    ConvertToRaw { format: Option<String>, filename: String, output: String },
    ConvertHd { src_format: Option<String>, dst_format: Option<String>, input: String, output: String },
    RepairHd { dry_run: bool, format: Option<String>, filename: String },
    ModInstall,
    ModUninstall,
    /// `flags`/`groups`/`destinations` are `Some` when the option appeared
    /// (values joined with spaces, empty ones skipped); any of them makes
    /// VirtualBox warn that the feature is not implemented.
    DebugLog {
        vm: String,
        enable: Option<bool>,
        flags: Option<String>,
        groups: Option<String>,
        destinations: Option<String>,
    },
    PasswordHash { password: String },
    /// `interval` 0 means print statistics; `argc` is VirtualBox's argument
    /// count, echoed as "argc=%d interval=%u".
    GuestStats { vm: String, interval: u32, argc: usize },
}

/// Printed to stderr before `createrawvmdk` runs createmedium.
pub const CREATERAWVMDK_DEPRECATION: &str = "\nThe 'createrawvdk' subcommand is deprecated.  The equivalent functionality is\navailable using the 'VBoxManage createmedium' command and should be used\ninstead.  See 'VBoxManage help createmedium' for details.\n\n";

impl InternalCommands {
    /// The `createmedium` arguments `createrawvmdk` is rewritten to.
    pub fn createmedium_args(&self) -> Option<Vec<String>> {
        let InternalCommands::CreateRawVmdk { filename, rawdisk, partitions, mbr, relative } = self else {
            return None;
        };
        let mut v = vec![
            "disk".to_string(),
            "--variant=RawDisk".to_string(),
            "--format=VMDK".to_string(),
            format!("--filename={filename}"),
            format!("--property=RawDrive={rawdisk}"),
        ];
        if let Some(p) = partitions {
            v.push(format!("--property=Partitions={p}"));
        }
        if let Some(m) = mbr {
            v.push(format!("--property-filename={m}"));
        }
        if *relative {
            v.push("--property=Relative=1".to_string());
        }
        Some(v)
    }
}

/// RTStrToXxxEx(.., 0, ..) with only RT_FAILURE rejected.
fn num_u64(s: &str) -> Option<u64> {
    let p = values::str_to_u64_ex(s, 0);
    (p.status != NumStatus::NoDigits).then_some(p.value)
}

fn num_i64(s: &str) -> Option<i64> {
    let p = values::str_to_i64_ex(s, 0);
    (p.status != NumStatus::NoDigits).then_some(p.value)
}

fn num_u32(s: &str) -> Option<u32> {
    let p = values::str_to_u32_ex(s, 0);
    (p.status != NumStatus::NoDigits).then_some(p.value)
}

/// The hand-rolled `-opt value` loops: returns the option's value or the
/// "Missing argument" error.
fn take_value(argv: &[String], i: &mut usize) -> Result<String, CliError> {
    if argv.len() <= *i + 1 {
        return Err(argument(format!("Missing argument to '{}'", argv[*i])));
    }
    *i += 1;
    Ok(argv[*i].clone())
}

/// VBoxManage `internalcommands`.
pub fn parse_internalcommands(_name: &str, args: &[String]) -> Result<InternalCommands, CliError> {
    let Some(cmd) = args.first() else {
        return Err(syntax(Usage::All, "Command missing"));
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "loadmap" => load_map(rest),
        "loadsyms" => load_syms(rest),
        "sethduuid" => {
            if args.len() != 3 && args.len() != 2 {
                return Err(syntax(Usage::SetHdUuid, "Not enough parameters"));
            }
            let uuid = args.get(2).cloned();
            if let Some(u) = &uuid
                && Uuid::parse(u).is_none()
            {
                return Err(syntax(Usage::SetHdUuid, "Invalid UUID parameter"));
            }
            Ok(InternalCommands::SetHdUuid { filename: args[1].clone(), uuid })
        }
        "sethdparentuuid" => {
            if args.len() != 3 {
                return Err(syntax(Usage::SetHdParentUuid, "Not enough parameters"));
            }
            if Uuid::parse(&args[2]).is_none() {
                return Err(syntax(Usage::SetHdParentUuid, "Invalid UUID parameter"));
            }
            Ok(InternalCommands::SetHdParentUuid { filename: args[1].clone(), uuid: args[2].clone() })
        }
        "dumphdinfo" => {
            if rest.len() != 1 {
                return Err(syntax(Usage::DumpHdInfo, "Not enough parameters"));
            }
            Ok(InternalCommands::DumpHdInfo { filename: rest[0].clone() })
        }
        "listpartitions" => {
            let mut rawdisk = String::new();
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "-rawdisk" {
                    rawdisk = take_value(rest, &mut i)?;
                } else {
                    return Err(syntax(Usage::ListPartitions, format!("Invalid parameter '{}'", rest[i])));
                }
                i += 1;
            }
            if rawdisk.is_empty() {
                return Err(syntax(Usage::ListPartitions, "Mandatory parameter -rawdisk missing"));
            }
            Ok(InternalCommands::ListPartitions { rawdisk })
        }
        "createrawvmdk" => create_raw_vmdk(rest),
        "renamevmdk" => {
            let (mut from, mut to) = (String::new(), String::new());
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "-from" => from = take_value(rest, &mut i)?,
                    "-to" => to = take_value(rest, &mut i)?,
                    other => {
                        return Err(syntax(Usage::RenameVmdk, format!("Invalid parameter '{other}'")));
                    }
                }
                i += 1;
            }
            if from.is_empty() {
                return Err(syntax(Usage::RenameVmdk, "Mandatory parameter -from missing"));
            }
            if to.is_empty() {
                return Err(syntax(Usage::RenameVmdk, "Mandatory parameter -to missing"));
            }
            Ok(InternalCommands::RenameVmdk { from, to })
        }
        "converttoraw" => {
            let (mut format, mut src, mut dst) = (String::new(), String::new(), String::new());
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "-format" {
                    format = take_value(rest, &mut i)?;
                } else if src.is_empty() {
                    src = rest[i].clone();
                } else if dst.is_empty() {
                    dst = rest[i].clone();
                } else {
                    return Err(syntax(Usage::ConvertToRaw, format!("Invalid parameter '{}'", rest[i])));
                }
                i += 1;
            }
            if src.is_empty() {
                return Err(syntax(Usage::ConvertToRaw, "Mandatory filename parameter missing"));
            }
            if dst.is_empty() {
                return Err(syntax(Usage::ConvertToRaw, "Mandatory outputfile parameter missing"));
            }
            Ok(InternalCommands::ConvertToRaw { format: non_empty(format), filename: src, output: dst })
        }
        "converthd" => {
            let (mut sf, mut df, mut src, mut dst) = (String::new(), String::new(), String::new(), String::new());
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "-srcformat" {
                    sf = take_value(rest, &mut i)?;
                } else if rest[i] == "-dstformat" {
                    df = take_value(rest, &mut i)?;
                } else if src.is_empty() {
                    src = rest[i].clone();
                } else if dst.is_empty() {
                    dst = rest[i].clone();
                } else {
                    return Err(syntax(Usage::ConvertHd, format!("Invalid parameter '{}'", rest[i])));
                }
                i += 1;
            }
            if src.is_empty() {
                return Err(syntax(Usage::ConvertHd, "Mandatory input image parameter missing"));
            }
            if dst.is_empty() {
                return Err(syntax(Usage::ConvertHd, "Mandatory output image parameter missing"));
            }
            Ok(InternalCommands::ConvertHd { src_format: non_empty(sf), dst_format: non_empty(df), input: src, output: dst })
        }
        "modinstall" => Ok(InternalCommands::ModInstall),
        "moduninstall" => Ok(InternalCommands::ModUninstall),
        "debuglog" => debug_log(rest),
        "passwordhash" => {
            if rest.len() != 1 {
                return Err(syntax(Usage::PasswordHash, "password to hash required"));
            }
            Ok(InternalCommands::PasswordHash { password: rest[0].clone() })
        }
        "gueststats" => guest_stats(rest),
        "repairhd" => {
            let (mut dry_run, mut format, mut image) = (false, String::new(), String::new());
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "-dry-run" {
                    dry_run = true;
                } else if rest[i] == "-format" {
                    format = take_value(rest, &mut i)?;
                } else if image.is_empty() {
                    image = rest[i].clone();
                } else {
                    return Err(syntax(Usage::RepairHd, format!("Invalid parameter '{}'", rest[i])));
                }
                i += 1;
            }
            if image.is_empty() {
                return Err(syntax(Usage::RepairHd, "Mandatory input image parameter missing"));
            }
            Ok(InternalCommands::RepairHd { dry_run, format: non_empty(format), filename: image })
        }
        other => Err(syntax(Usage::All, format!("Invalid command '{other}'"))),
    }
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

fn load_map(argv: &[String]) -> Result<InternalCommands, CliError> {
    let Some(vm) = argv.first().cloned() else {
        return Ok(InternalCommands::LoadMap {
            vm: String::new(),
            filename: String::new(),
            address: u64::MAX,
            module: None,
            subtrahend: 0,
            segment: None,
        });
    };
    // VirtualBox passes the VM name as the format string of these messages.
    let bad = || argument(vm.clone());
    let Some(filename) = argv.get(1).cloned() else {
        return Err(argument("Missing the filename argument!\n"));
    };
    let Some(a) = argv.get(2) else {
        return Err(argument("Missing the module address argument!\n"));
    };
    let address = num_u64(a).ok_or_else(bad)?;
    let module = argv.get(3).cloned();
    let subtrahend = match argv.get(4) {
        Some(s) => num_u64(s).ok_or_else(bad)?,
        None => 0,
    };
    let segment = match argv.get(5) {
        Some(s) => Some(num_u32(s).ok_or_else(bad)?).filter(|&v| v != u32::MAX),
        None => None,
    };
    Ok(InternalCommands::LoadMap { vm, filename, address, module, subtrahend, segment })
}

fn load_syms(argv: &[String]) -> Result<InternalCommands, CliError> {
    let Some(vm) = argv.first().cloned() else {
        return Ok(InternalCommands::LoadSyms {
            vm: String::new(),
            filename: String::new(),
            delta: None,
            module: None,
            module_address: None,
            module_size: None,
        });
    };
    let bad = || argument(vm.clone());
    let Some(filename) = argv.get(1).cloned() else {
        return Err(argument("Missing the filename argument!\n"));
    };
    let delta = match argv.get(2) {
        Some(s) => Some(num_i64(s).ok_or_else(bad)?),
        None => None,
    };
    let module = argv.get(3).cloned();
    let module_address = match argv.get(4) {
        Some(s) => Some(num_u64(s).ok_or_else(bad)?),
        None => None,
    };
    let module_size = match argv.get(5) {
        Some(s) => Some(num_u64(s).ok_or_else(bad)?),
        None => None,
    };
    Ok(InternalCommands::LoadSyms { vm, filename, delta, module, module_address, module_size })
}

fn next_internal(g: &mut GetOpt, cat: Usage) -> Result<Option<Opt>, CliError> {
    match g.next() {
        Ok(Next::End) => Ok(None),
        Ok(Next::Opt(o)) => Ok(Some(o)),
        Ok(Next::NonOption(s)) => Err(getopt_error(cat, Bad::NonOption(s))),
        Err(e) => Err(getopt_error(cat, Bad::Err(e))),
    }
}

fn create_raw_vmdk(argv: &[String]) -> Result<InternalCommands, CliError> {
    const OPTS: &[OptDef] = &[
        opt("--filename", ch('f'), Req::String),
        opt("-filename", ch('f'), Req::String),
        opt("--rawdisk", ch('d'), Req::String),
        opt("-rawdisk", ch('d'), Req::String),
        opt("--partitions", ch('p'), Req::String),
        opt("-partitions", ch('p'), Req::String),
        opt("--mbr", ch('m'), Req::String),
        opt("-mbr", ch('m'), Req::String),
        opt("--relative", ch('r'), Req::Nothing),
        opt("-relative", ch('r'), Req::Nothing),
    ];
    let mut g = GetOpt::new(argv, OPTS, 0, 0);
    let (mut filename, mut rawdisk, mut partitions, mut mbr, mut relative) = (None, None, None, None, false);
    while let Some(o) = next_internal(&mut g, Usage::CreateRawVmdk)? {
        let v = Some(o.value.as_str().to_string());
        match char::from_u32(o.id as u32).unwrap_or('\0') {
            'f' => filename = v,
            'd' => rawdisk = v,
            'p' => partitions = v,
            'm' => mbr = v,
            'r' => relative = true,
            _ => return Err(getopt_error(Usage::CreateRawVmdk, Bad::Opt(o))),
        }
    }
    let filename = filename.unwrap_or_default();
    if filename.is_empty() {
        return Err(syntax(Usage::CreateRawVmdk, "Mandatory parameter --filename missing"));
    }
    let rawdisk = rawdisk.unwrap_or_default();
    if rawdisk.is_empty() {
        return Err(syntax(Usage::CreateRawVmdk, "Mandatory parameter --rawdisk missing"));
    }
    if partitions.is_none() && mbr.is_some() {
        return Err(syntax(
            Usage::CreateRawVmdk,
            "The parameter --mbr is only valid when the parameter -partitions is also present",
        ));
    }
    Ok(InternalCommands::CreateRawVmdk { filename, rawdisk, partitions, mbr, relative })
}

fn append_spaced(slot: &mut Option<String>, v: &str) {
    let s = slot.get_or_insert_with(String::new);
    if !v.is_empty() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(v);
    }
}

fn debug_log(argv: &[String]) -> Result<InternalCommands, CliError> {
    let Some(vm) = argv.first().cloned() else {
        return Err(syntax(Usage::DebugLog, "Missing VM name/UUID"));
    };
    const OPTS: &[OptDef] = &[
        opt("--disable", ch('E'), Req::Nothing),
        opt("--enable", ch('e'), Req::Nothing),
        opt("--flags", ch('f'), Req::String),
        opt("--groups", ch('g'), Req::String),
        opt("--destinations", ch('d'), Req::String),
    ];
    let mut g = GetOpt::new(argv, OPTS, 1, 0);
    let (mut enable, mut flags, mut groups, mut destinations) = (None, None, None, None);
    while let Some(o) = next_internal(&mut g, Usage::DebugLog)? {
        let v = o.value.as_str();
        match char::from_u32(o.id as u32).unwrap_or('\0') {
            'e' => enable = Some(true),
            'E' => enable = Some(false),
            'f' => append_spaced(&mut flags, v),
            'g' => append_spaced(&mut groups, v),
            'd' => append_spaced(&mut destinations, v),
            _ => return Err(getopt_error(Usage::DebugLog, Bad::Opt(o))),
        }
    }
    Ok(InternalCommands::DebugLog { vm, enable, flags, groups, destinations })
}

fn guest_stats(argv: &[String]) -> Result<InternalCommands, CliError> {
    let Some(vm) = argv.first().cloned() else {
        return Err(syntax(Usage::GuestStats, "Missing VM name/UUID"));
    };
    const OPTS: &[OptDef] = &[opt("--interval", ch('i'), Req::U32)];
    let mut g = GetOpt::new(argv, OPTS, 1, 0);
    let mut interval = 0;
    while let Some(o) = next_internal(&mut g, Usage::GuestStats)? {
        if o.id == ch('i') {
            interval = o.value.u32();
        } else {
            return Err(getopt_error(Usage::GuestStats, Bad::Opt(o)));
        }
    }
    if argv.len() > 1 && interval == 0 {
        return Err(syntax(Usage::GuestStats, "Invalid update interval specified"));
    }
    Ok(InternalCommands::GuestStats { vm, interval, argc: argv.len() })
}
