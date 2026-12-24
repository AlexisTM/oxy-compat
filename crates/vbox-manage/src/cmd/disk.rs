// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Medium commands (VBoxManageDisk.cpp): createmedium, modifymedium,
//! clonemedium, mediumproperty, encryptmedium, checkmediumpwd,
//! convertfromraw, mediumio, closemedium and showmediuminfo.

use crate::error::{CliError, Ctx, Unhandled, argument, failure};
use crate::getopt::{GetOpt, GetOptError, INIT_NO_STD_OPTS, Next, Opt, OptDef, Req, ch, opt};
use crate::help::{HELP_SCOPE_MEDIUMIO_CAT, HELP_SCOPE_MEDIUMIO_FORMATFAT, HELP_SCOPE_MEDIUMIO_STREAM, HelpCmd};
use crate::values::{Uuid, rt_str_to_u64};

const MIB: u64 = 1024 * 1024;

/// The medium category word (`disk`, `dvd`, `floppy`); `Disk` when omitted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceKind {
    #[default]
    Disk,
    Dvd,
    Floppy,
}

/// MediumVariant flag set as built by parseMediumVariant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MediumVariant(pub u32);

impl MediumVariant {
    pub const STANDARD: u32 = 0;
    pub const VMDK_SPLIT_2G: u32 = 0x01;
    pub const VMDK_RAW_DISK: u32 = 0x02;
    pub const VMDK_STREAM_OPTIMIZED: u32 = 0x04;
    pub const VMDK_ESX: u32 = 0x08;
    pub const VDI_ZERO_EXPAND: u32 = 0x100;
    pub const FIXED: u32 = 0x10000;
    pub const DIFF: u32 = 0x20000;
    pub const FORMATTED: u32 = 0x2000_0000;
    pub const NO_CREATE_DIR: u32 = 0x4000_0000;

    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    /// The per-bit array passed to the COM API (`l_variants`).
    pub fn as_array(self) -> [u32; 32] {
        let mut a = [0u32; 32];
        for (i, v) in a.iter_mut().enumerate() {
            *v = self.0 & (1 << i);
        }
        a
    }
}

fn icase_prefix(token: &str, keyword: &str) -> bool {
    token.len() <= keyword.len() && keyword.as_bytes()[..token.len()].eq_ignore_ascii_case(token.as_bytes())
}

/// parseMediumVariant: comma separated words, each a case-insensitive prefix
/// of a keyword. `standard` resets, the others accumulate onto `base`.
pub fn parse_medium_variant(s: &str, base: MediumVariant) -> Option<MediumVariant> {
    let mut v = base.0;
    for tok in s.split(',').filter(|t| !t.is_empty()) {
        let any = |kws: &[&str]| kws.iter().any(|k| icase_prefix(tok, k));
        if any(&["standard"]) {
            v = MediumVariant::STANDARD;
        } else if any(&["fixed", "static"]) {
            v |= MediumVariant::FIXED;
        } else if any(&["Diff"]) {
            v |= MediumVariant::DIFF;
        } else if any(&["split2g"]) {
            v |= MediumVariant::VMDK_SPLIT_2G;
        } else if any(&["stream", "streamoptimized"]) {
            v |= MediumVariant::VMDK_STREAM_OPTIMIZED;
        } else if any(&["esx"]) {
            v |= MediumVariant::VMDK_ESX;
        } else if any(&["formatted"]) {
            v |= MediumVariant::FORMATTED;
        } else if any(&["raw", "rawdisk"]) {
            v |= MediumVariant::VMDK_RAW_DISK;
        } else {
            return None;
        }
    }
    Some(MediumVariant(v))
}

/// MediumType_T.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediumType {
    Normal,
    Immutable,
    Writethrough,
    Shareable,
    Readonly,
    MultiAttach,
}

/// parseMediumType (case-insensitive).
pub fn parse_medium_type(s: &str) -> Option<MediumType> {
    const NAMES: [(&str, MediumType); 6] = [
        ("normal", MediumType::Normal),
        ("immutable", MediumType::Immutable),
        ("writethrough", MediumType::Writethrough),
        ("shareable", MediumType::Shareable),
        ("readonly", MediumType::Readonly),
        ("multiattach", MediumType::MultiAttach),
    ];
    NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)).map(|(_, t)| *t)
}

/// parseBool of VBoxManageDisk.cpp.
pub fn parse_bool(s: &str) -> Option<bool> {
    let any = |ws: &[&str]| ws.iter().any(|w| w.eq_ignore_ascii_case(s));
    if s == "1" || any(&["on", "yes", "true", "enable", "enabled"]) {
        Some(true)
    } else if s == "0" || any(&["off", "no", "false", "disable", "disabled"]) {
        Some(false)
    } else {
        None
    }
}

/// RTPathSuffix: the last `.` of the final path component, unless it starts
/// the whole path or ends it.
pub fn path_suffix(p: &str) -> Option<&str> {
    let mut ext = None;
    for (i, c) in p.char_indices() {
        match c {
            '/' => ext = None,
            '.' => ext = Some(i),
            _ => {}
        }
    }
    ext.filter(|&i| i != 0 && i + 1 < p.len()).map(|i| &p[i..])
}

/// The default handling of RTGetOpt failures shared by the medium handlers.
fn disk_getopt_err(ctx: &Ctx, e: GetOptError, unknown_nl: bool) -> CliError {
    match &e {
        GetOptError::UnknownOption { arg, .. } => {
            ctx.syntax(format!("unknown option: {arg}{}", if unknown_nl { "\n" } else { "" }))
        }
        other => match other.def() {
            Some(d) => ctx.syntax(format!("{}: {}", d.long, other.status_text())),
            None => ctx.syntax(format!("error: {}", other.status_text())),
        },
    }
}

fn set_kind(ctx: &Ctx, slot: &mut Option<DeviceKind>, k: DeviceKind, o: &Opt) -> Result<(), CliError> {
    if slot.is_some() {
        // VirtualBox formats the option definition pointer here; the word is what was meant.
        return Err(ctx.syntax(format!("Only one command can be specified: '{}'", o.def.long)));
    }
    *slot = Some(k);
    Ok(())
}

fn val(o: &Opt) -> String {
    o.value.as_str().to_string()
}

/// Value source of a `--property`/`--property-file` pair.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    Inline(String),
    /// Read from this file (at most 16 MiB) by the executor.
    File(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateProperty {
    pub key: String,
    pub value: PropertyValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateMedium {
    pub kind: DeviceKind,
    /// The target file, with the default extension appended when it had none.
    pub filename: String,
    /// The effective format (defaulted as VirtualBox does).
    pub format: String,
    /// Logical size in bytes; 0 for differencing media.
    pub size: u64,
    pub variant: MediumVariant,
    /// `--diffparent`: create a differencing image of this medium.
    pub diff_parent: Option<String>,
    pub properties: Vec<CreateProperty>,
}

const CREATE_OPTS: &[OptDef] = &[
    opt("disk", ch('H'), Req::Nothing),
    opt("dvd", ch('D'), Req::Nothing),
    opt("floppy", ch('L'), Req::Nothing),
    opt("--filename", ch('f'), Req::String),
    opt("-filename", ch('f'), Req::String),
    opt("--diffparent", ch('d'), Req::String),
    opt("--size", ch('s'), Req::U64),
    opt("-size", ch('s'), Req::U64),
    opt("--sizebyte", ch('S'), Req::U64),
    opt("--format", ch('o'), Req::String),
    opt("-format", ch('o'), Req::String),
    opt("--static", ch('F'), Req::Nothing),
    opt("-static", ch('F'), Req::Nothing),
    opt("--variant", ch('m'), Req::String),
    opt("-variant", ch('m'), Req::String),
    opt("--property", ch('p'), Req::String),
    opt("--property-file", ch('P'), Req::String),
];

pub fn parse_createmedium(_name: &str, args: &[String]) -> Result<CreateMedium, CliError> {
    let ctx = Ctx::new(HelpCmd::Createmedium);
    let mut kind = None;
    let mut filename: Option<String> = None;
    let mut diff_parent: Option<String> = None;
    let mut size = 0u64;
    let mut format: Option<String> = None;
    let mut variant = MediumVariant::default();
    let mut properties = Vec::new();

    let mut g = GetOpt::new(args, CREATE_OPTS, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => return Err(ctx.syntax(format!("Invalid parameter '{s}'"))),
            Err(e) => return Err(disk_getopt_err(&ctx, e, true)),
        };
        match o.id as u8 {
            b'H' => set_kind(&ctx, &mut kind, DeviceKind::Disk, &o)?,
            b'D' => set_kind(&ctx, &mut kind, DeviceKind::Dvd, &o)?,
            b'L' => set_kind(&ctx, &mut kind, DeviceKind::Floppy, &o)?,
            b'f' => filename = Some(val(&o)),
            b'd' => diff_parent = Some(val(&o)),
            b's' => size = o.value.u64().wrapping_mul(MIB),
            b'S' => size = o.value.u64(),
            b'o' => format = Some(val(&o)),
            b'p' | b'P' => {
                let s = val(&o);
                let Some((k, v)) = s.split_once('=') else {
                    return Err(failure("Invalid key value pair: No '='."));
                };
                let value =
                    if o.id == ch('p') { PropertyValue::Inline(v.into()) } else { PropertyValue::File(v.into()) };
                properties.push(CreateProperty { key: k.into(), value });
            }
            b'F' => variant.0 |= MediumVariant::FIXED,
            b'm' => {
                let s = val(&o);
                variant = parse_medium_variant(&s, variant)
                    .ok_or_else(|| argument(format!("Invalid medium variant '{s}'")))?;
            }
            _ => return Err(ctx.syntax(format!("Invalid option -{}", o.id as u8 as char))),
        }
    }

    let kind = kind.unwrap_or_default();
    let filename = filename.filter(|f| !f.is_empty()).ok_or_else(|| ctx.syntax("Parameter --filename is required"))?;
    let format = format.filter(|f| !f.is_empty());
    let format = if diff_parent.is_none() {
        if !variant.has(MediumVariant::VMDK_RAW_DISK) && size == 0 {
            return Err(ctx.syntax("Parameter --size is required"));
        }
        let format = match format {
            Some(f) => f,
            None if kind == DeviceKind::Disk => "VDI".to_string(),
            None => {
                variant.0 |= MediumVariant::FIXED;
                "RAW".to_string()
            }
        };
        if variant.has(MediumVariant::VMDK_RAW_DISK) && format != "VMDK" {
            return Err(ctx.syntax("Variant 'Rawdisk' requires '--format=VMDK'"));
        }
        format
    } else {
        size = 0;
        if kind != DeviceKind::Disk {
            return Err(ctx.syntax("Creating a differencing medium is only supported for hard disks"));
        }
        variant = MediumVariant(MediumVariant::DIFF);
        format.unwrap_or_else(|| path_suffix(&filename).map_or("VDI".to_string(), |e| e[1..].to_string()))
    };

    let mut filename = filename;
    if path_suffix(&filename).is_none() {
        filename.push_str(match kind {
            DeviceKind::Disk if format.eq_ignore_ascii_case("vmdk") => ".vmdk",
            DeviceKind::Disk if format.eq_ignore_ascii_case("vhd") => ".vhd",
            DeviceKind::Disk => ".vdi",
            DeviceKind::Dvd => ".iso",
            DeviceKind::Floppy => ".img",
        });
    }

    Ok(CreateMedium { kind, filename, format, size, variant, diff_parent, properties })
}

/// Shared value of `--move`, `--setlocation` and `--description`: VirtualBox
/// keeps one buffer for all three, so the last one given feeds them all.
#[derive(Clone, Debug, PartialEq)]
pub enum LocationArg {
    /// From `--move`/`--setlocation`: made absolute against the current directory.
    Path(String),
    /// From `--description`: used verbatim.
    Text(String),
}

/// `--resize`/`--resizebyte`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resize {
    pub bytes: u64,
    /// `--resize` (MB) was used at least once: refuse growing past 1000x the current size.
    pub sanity_check: bool,
}

/// The operations, applied by VirtualBox in field order regardless of the
/// order on the command line.
#[derive(Clone, Debug, PartialEq)]
pub struct ModifyMedium {
    pub kind: DeviceKind,
    pub medium: String,
    pub medium_type: Option<MediumType>,
    pub auto_reset: Option<bool>,
    pub properties: Vec<(String, String)>,
    pub compact: bool,
    pub resize: Option<Resize>,
    pub move_to: Option<LocationArg>,
    pub set_location: Option<LocationArg>,
    pub description: Option<LocationArg>,
}

const MODIFY_OPTS: &[OptDef] = &[
    opt("disk", ch('H'), Req::Nothing),
    opt("dvd", ch('D'), Req::Nothing),
    opt("floppy", ch('L'), Req::Nothing),
    opt("--type", ch('t'), Req::String),
    opt("-type", ch('t'), Req::String),
    opt("settype", ch('t'), Req::String),
    opt("--autoreset", ch('z'), Req::String),
    opt("-autoreset", ch('z'), Req::String),
    opt("autoreset", ch('z'), Req::String),
    opt("--property", ch('p'), Req::String),
    opt("--compact", ch('c'), Req::Nothing),
    opt("-compact", ch('c'), Req::Nothing),
    opt("compact", ch('c'), Req::Nothing),
    opt("--resize", ch('r'), Req::U64),
    opt("--resizebyte", ch('R'), Req::U64),
    opt("--move", ch('m'), Req::String),
    opt("--setlocation", ch('l'), Req::String),
    opt("--description", ch('d'), Req::String),
];

pub fn parse_modifymedium(_name: &str, args: &[String]) -> Result<ModifyMedium, CliError> {
    let ctx = Ctx::new(HelpCmd::Modifymedium);
    let mut kind = None;
    let mut medium: Option<String> = None;
    let mut medium_type = None;
    let mut auto_reset = None;
    let mut properties = Vec::new();
    let mut compact = false;
    let mut resize: Option<Resize> = None;
    let mut shared: Option<LocationArg> = None;
    let (mut do_move, mut do_setloc, mut do_desc) = (false, false, false);

    let mut g = GetOpt::new(args, MODIFY_OPTS, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => {
                if medium.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                medium = Some(s);
                continue;
            }
            Err(e) => return Err(disk_getopt_err(&ctx, e, true)),
        };
        match o.id as u8 {
            b'H' => set_kind(&ctx, &mut kind, DeviceKind::Disk, &o)?,
            b'D' => set_kind(&ctx, &mut kind, DeviceKind::Dvd, &o)?,
            b'L' => set_kind(&ctx, &mut kind, DeviceKind::Floppy, &o)?,
            b't' => {
                let s = val(&o);
                medium_type =
                    Some(parse_medium_type(&s).ok_or_else(|| argument(format!("Invalid medium type '{s}'")))?);
            }
            b'z' => {
                let s = val(&o);
                auto_reset =
                    Some(parse_bool(&s).ok_or_else(|| argument(format!("Invalid autoreset parameter '{s}'")))?);
            }
            b'p' => {
                let s = val(&o);
                let (k, v) = s.split_once('=').ok_or_else(|| argument(format!("Invalid --property argument '{s}'")))?;
                properties.push((k.to_string(), v.to_string()));
            }
            b'c' => compact = true,
            b'r' => resize = Some(Resize { bytes: o.value.u64().wrapping_mul(MIB), sanity_check: true }),
            b'R' => {
                let sanity_check = resize.is_some_and(|r| r.sanity_check);
                resize = Some(Resize { bytes: o.value.u64(), sanity_check });
            }
            b'm' => {
                shared = Some(LocationArg::Path(val(&o)));
                do_move = true;
            }
            b'l' => {
                shared = Some(LocationArg::Path(val(&o)));
                do_setloc = true;
            }
            b'd' => {
                shared = Some(LocationArg::Text(val(&o)));
                do_desc = true;
            }
            _ => return Err(ctx.syntax(format!("Invalid option -{}", o.id as u8 as char))),
        }
    }

    let kind = kind.unwrap_or_default();
    let medium = medium.ok_or_else(|| ctx.syntax("Medium name or UUID required"))?;
    if medium_type.is_none()
        && auto_reset.is_none()
        && properties.is_empty()
        && !compact
        && resize.is_none()
        && !do_move
        && !do_setloc
        && !do_desc
    {
        return Err(ctx.syntax("No operation specified"));
    }
    let pick = |f: bool| if f { shared.clone() } else { None };
    Ok(ModifyMedium {
        kind,
        medium,
        medium_type,
        auto_reset,
        properties,
        compact,
        resize,
        move_to: pick(do_move),
        set_location: pick(do_setloc),
        description: pick(do_desc),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloneMedium {
    pub kind: DeviceKind,
    pub source: String,
    pub target: String,
    /// `--format`; `None` (or empty) means the source format when it can be created.
    pub format: Option<String>,
    pub variant: MediumVariant,
    /// `--existing`: clone into an already existing medium.
    pub existing: bool,
    /// `--resize` in bytes.
    pub resize: Option<u64>,
}

const CLONE_OPTS: &[OptDef] = &[
    opt("disk", ch('d'), Req::Nothing),
    opt("dvd", ch('D'), Req::Nothing),
    opt("floppy", ch('f'), Req::Nothing),
    opt("--format", ch('o'), Req::String),
    opt("-format", ch('o'), Req::String),
    opt("--static", ch('F'), Req::Nothing),
    opt("-static", ch('F'), Req::Nothing),
    opt("--existing", ch('E'), Req::Nothing),
    opt("--variant", ch('m'), Req::String),
    opt("-variant", ch('m'), Req::String),
    opt("--resize", ch('r'), Req::U64),
];

pub fn parse_clonemedium(_name: &str, args: &[String]) -> Result<CloneMedium, CliError> {
    let ctx = Ctx::new(HelpCmd::Clonemedium);
    let mut kind = None;
    let mut source: Option<String> = None;
    let mut target: Option<String> = None;
    let mut format: Option<String> = None;
    let mut variant = MediumVariant::default();
    let mut existing = false;
    let mut resize = None;

    let mut g = GetOpt::new(args, CLONE_OPTS, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => {
                if source.is_none() {
                    source = Some(s);
                } else if target.is_none() {
                    target = Some(s);
                } else {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                continue;
            }
            Err(e) => return Err(disk_getopt_err(&ctx, e, false)),
        };
        match o.id as u8 {
            b'd' => set_kind(&ctx, &mut kind, DeviceKind::Disk, &o)?,
            b'D' => set_kind(&ctx, &mut kind, DeviceKind::Dvd, &o)?,
            b'f' => set_kind(&ctx, &mut kind, DeviceKind::Floppy, &o)?,
            b'o' => format = Some(val(&o)),
            b'F' => variant.0 |= MediumVariant::FIXED,
            b'E' => existing = true,
            b'm' => {
                let s = val(&o);
                variant = parse_medium_variant(&s, variant)
                    .ok_or_else(|| argument(format!("Invalid medium variant '{s}'")))?;
            }
            b'r' => resize = Some(o.value.u64().wrapping_mul(MIB)),
            _ => return Err(ctx.syntax(format!("unhandled option: -{}", o.id as u8 as char))),
        }
    }

    let kind = kind.unwrap_or_default();
    let source = source.ok_or_else(|| ctx.syntax("Mandatory UUID or input file parameter missing"))?;
    let target = target.ok_or_else(|| ctx.syntax("Mandatory output file parameter missing"))?;
    let format = format.filter(|f| !f.is_empty());
    if existing && (format.is_some() || variant.0 != MediumVariant::STANDARD) {
        return Err(ctx.syntax("Specified options which cannot be used with --existing"));
    }
    Ok(CloneMedium { kind, source, target, format, variant, existing, resize })
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediumPropertyAction {
    Set { name: String, value: String },
    Get { name: String },
    Delete { name: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediumProperty {
    pub kind: DeviceKind,
    pub medium: String,
    pub action: MediumPropertyAction,
}

pub fn parse_mediumproperty(_name: &str, args: &[String]) -> Result<MediumProperty, CliError> {
    let ctx = Ctx::new(HelpCmd::Mediumproperty);
    let first = args.first().map(String::as_str).unwrap_or("");
    let (kind, rest) = if first.eq_ignore_ascii_case("disk") {
        (DeviceKind::Disk, &args[1..])
    } else if first.eq_ignore_ascii_case("dvd") {
        (DeviceKind::Dvd, &args[1..])
    } else if first.eq_ignore_ascii_case("floppy") {
        (DeviceKind::Floppy, &args[1..])
    } else {
        (DeviceKind::Disk, args)
    };
    let Some(action) = rest.first() else {
        return Err(ctx.syntax("Missing action"));
    };
    let is = |w: &str| action.eq_ignore_ascii_case(w);
    if !is("set") && !is("get") && !is("delete") {
        return Err(ctx.syntax(format!("Invalid action given: {action}")));
    }
    if rest.len() != if is("set") { 4 } else { 3 } {
        return Err(ctx.syntax(format!("Invalid number of arguments given for action: {action}")));
    }
    let name = rest[2].clone();
    let action = if is("set") {
        MediumPropertyAction::Set { name, value: rest[3].clone() }
    } else if is("get") {
        MediumPropertyAction::Get { name }
    } else {
        MediumPropertyAction::Delete { name }
    };
    Ok(MediumProperty { kind, medium: rest[1].clone(), action })
}

/// Where a password comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum PasswordSource {
    /// `-`: prompt on the console.
    Console,
    /// Read from this file.
    File(String),
}

impl PasswordSource {
    fn from_arg(s: &str) -> PasswordSource {
        if s == "-" { PasswordSource::Console } else { PasswordSource::File(s.to_string()) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EncryptMedium {
    pub medium: String,
    pub new_password: Option<PasswordSource>,
    pub old_password: Option<PasswordSource>,
    pub cipher: Option<String>,
    pub new_password_id: Option<String>,
}

const ENCRYPT_OPTS: &[OptDef] = &[
    opt("--newpassword", ch('n'), Req::String),
    opt("--oldpassword", ch('o'), Req::String),
    opt("--cipher", ch('c'), Req::String),
    opt("--newpasswordid", ch('i'), Req::String),
];

pub fn parse_encryptmedium(_name: &str, args: &[String]) -> Result<EncryptMedium, CliError> {
    let ctx = Ctx::new(HelpCmd::Encryptmedium);
    let mut medium: Option<String> = None;
    let (mut new_pw, mut old_pw, mut cipher, mut new_id): (Option<String>, Option<String>, _, _) =
        (None, None, None, None);
    let mut g = GetOpt::new(args, ENCRYPT_OPTS, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => {
                if medium.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                medium = Some(s);
                continue;
            }
            Err(e) => return Err(disk_getopt_err(&ctx, e, true)),
        };
        match o.id as u8 {
            b'n' => new_pw = Some(val(&o)),
            b'o' => old_pw = Some(val(&o)),
            b'c' => cipher = Some(val(&o)),
            b'i' => new_id = Some(val(&o)),
            _ => return Err(ctx.syntax(format!("Invalid option -{}", o.id as u8 as char))),
        }
    }
    let medium = medium.ok_or_else(|| ctx.syntax("Disk name or UUID required"))?;
    if new_pw.is_none() && old_pw.is_none() {
        return Err(ctx.syntax("No password specified"));
    }
    if new_pw.is_some() != new_id.is_some() {
        return Err(ctx.syntax("A new password must always have a valid identifier set at the same time"));
    }
    Ok(EncryptMedium {
        medium,
        new_password: new_pw.as_deref().map(PasswordSource::from_arg),
        old_password: old_pw.as_deref().map(PasswordSource::from_arg),
        cipher,
        new_password_id: new_id,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckMediumPwd {
    pub medium: String,
    pub password: PasswordSource,
}

pub fn parse_checkmediumpwd(_name: &str, args: &[String]) -> Result<CheckMediumPwd, CliError> {
    let ctx = Ctx::new(HelpCmd::Checkmediumpwd);
    if args.len() != 2 {
        return Err(ctx.syntax(format!("Invalid number of arguments: {}", args.len())));
    }
    Ok(CheckMediumPwd { medium: args[0].clone(), password: PasswordSource::from_arg(&args[1]) })
}

#[derive(Clone, Debug, PartialEq)]
pub enum RawSource {
    File(String),
    /// `stdin <output> <bytes>`: the size as RTStrToUInt64 reads it.
    Stdin {
        size: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConvertFromRaw {
    pub source: RawSource,
    /// The name as given, `stdin` for standard input (used in messages and the image comment).
    pub source_name: String,
    pub target: String,
    pub format: String,
    /// VD image flags; equal to the MediumVariant bits of the last `--variant`.
    pub variant: MediumVariant,
    pub uuid: Option<Uuid>,
}

const CONVERT_OPTS: &[OptDef] = &[
    opt("--format", ch('o'), Req::String),
    opt("-format", ch('o'), Req::String),
    opt("--static", ch('F'), Req::Nothing),
    opt("-static", ch('F'), Req::Nothing),
    opt("--variant", ch('m'), Req::String),
    opt("-variant", ch('m'), Req::String),
    opt("--uuid", ch('u'), Req::String),
];

pub fn parse_convertfromraw(_name: &str, args: &[String]) -> Result<ConvertFromRaw, CliError> {
    let ctx = Ctx::new(HelpCmd::Convertfromraw);
    let mut format = "VDI".to_string();
    let mut src: Option<String> = None;
    let mut dst: Option<String> = None;
    let mut filesize: Option<String> = None;
    let mut stdin = false;
    let mut variant = MediumVariant::default();
    let mut uuid = None;

    let mut g = GetOpt::new(args, CONVERT_OPTS, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => {
                if src.is_none() {
                    stdin = s == "stdin";
                    src = Some(s);
                } else if dst.is_none() {
                    dst = Some(s);
                } else if stdin && filesize.is_none() {
                    filesize = Some(s);
                } else {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                continue;
            }
            Err(e) => return Err(ctx.get_opt(e)),
        };
        match o.id as u8 {
            b'u' => {
                let s = val(&o);
                uuid = Some(Uuid::parse(&s).ok_or_else(|| ctx.syntax(format!("Invalid UUID '{s}'")))?);
            }
            b'o' => format = val(&o),
            b'm' => {
                let s = val(&o);
                variant = parse_medium_variant(&s, MediumVariant::default())
                    .ok_or_else(|| argument(format!("Invalid medium variant '{s}'")))?;
            }
            // `--static` is in the option table but has no case in VirtualBox's switch.
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }

    let (Some(src), Some(dst)) = (src, dst) else {
        return Err(ctx.syntax("Incorrect number of parameters"));
    };
    let source = if stdin {
        let Some(sz) = filesize else {
            return Err(ctx.syntax("Incorrect number of parameters"));
        };
        RawSource::Stdin { size: rt_str_to_u64(&sz) }
    } else {
        RawSource::File(src.clone())
    };
    Ok(ConvertFromRaw { source, source_name: src, target: dst, format, variant, uuid })
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediumIoOp {
    FormatFat {
        quick: bool,
    },
    Cat {
        hex: bool,
        offset: u64,
        /// `None` or `-` means stdout.
        output: Option<String>,
        /// Bytes to read, `u64::MAX` for all.
        size: u64,
    },
    Stream {
        output: Option<String>,
        /// Empty when not given.
        format: String,
        variant: MediumVariant,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediumIo {
    pub kind: DeviceKind,
    pub medium: String,
    /// `--password-file`; `-` reads from the console.
    pub password_file: Option<String>,
    pub op: MediumIoOp,
}

macro_rules! io_opts {
    ($($extra:expr),* $(,)?) => {
        &[
            opt("--disk", ch('d'), Req::String),
            opt("--harddisk", ch('d'), Req::String),
            opt("disk", ch('d'), Req::String),
            opt("harddisk", ch('d'), Req::String),
            opt("--dvd", ch('D'), Req::String),
            opt("--iso", ch('D'), Req::String),
            opt("dvd", ch('D'), Req::String),
            opt("iso", ch('D'), Req::String),
            opt("--floppy", ch('f'), Req::String),
            opt("floppy", ch('f'), Req::String),
            opt("--password-file", ch('P'), Req::String),
            $($extra),*
        ]
    };
}

const IO_MAIN_OPTS: &[OptDef] =
    io_opts![opt("formatfat", 1000, Req::Nothing), opt("cat", 1001, Req::Nothing), opt("stream", 1002, Req::Nothing),];
const IO_FAT_OPTS: &[OptDef] = io_opts![opt("--quick", ch('q'), Req::Nothing)];
const IO_CAT_OPTS: &[OptDef] = io_opts![
    opt("--hex", ch('H'), Req::Nothing),
    opt("--offset", ch('o'), Req::U64),
    opt("--output", ch('O'), Req::String),
    opt("--size", ch('s'), Req::U64),
];
const IO_STREAM_OPTS: &[OptDef] = io_opts![
    opt("--output", ch('O'), Req::String),
    opt("--format", ch('F'), Req::String),
    opt("--variant", ch('v'), Req::String),
];

#[derive(Default)]
struct IoCommon {
    medium: Option<(DeviceKind, String)>,
    password_file: Option<String>,
}

impl IoCommon {
    fn take(&mut self, o: &Opt) -> bool {
        match o.id as u8 {
            b'd' => self.medium = Some((DeviceKind::Disk, val(o))),
            b'D' => self.medium = Some((DeviceKind::Dvd, val(o))),
            b'f' => self.medium = Some((DeviceKind::Floppy, val(o))),
            b'P' => self.password_file = Some(val(o)),
            _ => return false,
        }
        true
    }
}

pub fn parse_mediumio(_name: &str, args: &[String]) -> Result<MediumIo, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Mediumio);
    let mut common = IoCommon::default();
    let mut g = GetOpt::new(args, IO_MAIN_OPTS, 0, 0);
    let (scope, sub_opts, sub) = loop {
        let o = match g.next() {
            Ok(Next::End) => return Err(ctx.no_subcommand()),
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
            Err(e) => return Err(ctx.get_opt(e)),
        };
        if common.take(&o) {
            continue;
        }
        match o.id {
            1000 => break (HELP_SCOPE_MEDIUMIO_FORMATFAT, IO_FAT_OPTS, 0),
            1001 => break (HELP_SCOPE_MEDIUMIO_CAT, IO_CAT_OPTS, 1),
            1002 => break (HELP_SCOPE_MEDIUMIO_STREAM, IO_STREAM_OPTS, 2),
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    };
    ctx.set_subcommand(scope);

    let (mut quick, mut hex, mut offset, mut output, mut size) = (false, false, 0u64, None, u64::MAX);
    let (mut format, mut variant) = (String::new(), MediumVariant::default());
    let mut g = GetOpt::new(g.argv(), sub_opts, g.next_index(), 0);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => return Err(ctx.get_opt(Unhandled::NonOption(s))),
            Err(e) => return Err(ctx.get_opt(e)),
        };
        if common.take(&o) {
            continue;
        }
        match (sub, o.id as u8) {
            (0, b'q') => quick = true,
            (1, b'H') => hex = true,
            (1, b'o') => offset = o.value.u64(),
            (1, b'O') | (2, b'O') => output = Some(val(&o)),
            (1, b's') => size = o.value.u64(),
            (2, b'F') => format = val(&o),
            (2, b'v') => {
                let s = val(&o);
                variant = parse_medium_variant(&s, variant)
                    .ok_or_else(|| argument(format!("Invalid medium variant '{s}'")))?;
            }
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }

    let Some((kind, medium)) = common.medium else {
        return Err(ctx.syntax("No medium specified!"));
    };
    let op = match sub {
        0 => MediumIoOp::FormatFat { quick },
        1 => MediumIoOp::Cat { hex, offset, output, size },
        _ => MediumIoOp::Stream { output, format, variant },
    };
    Ok(MediumIo { kind, medium, password_file: common.password_file, op })
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloseMedium {
    pub kind: DeviceKind,
    pub medium: String,
    /// `--delete`: delete the storage before closing.
    pub delete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShowMediumInfo {
    pub kind: DeviceKind,
    pub medium: String,
}

const CLOSE_OPTS: &[OptDef] = &[
    opt("disk", ch('d'), Req::Nothing),
    opt("dvd", ch('D'), Req::Nothing),
    opt("floppy", ch('f'), Req::Nothing),
    opt("--delete", ch('r'), Req::Nothing),
];

/// The shared `[disk|dvd|floppy] <medium> [--delete]` scanner.
fn parse_kind_and_medium(ctx: &Ctx, args: &[String], opts: &[OptDef]) -> Result<(DeviceKind, String, bool), CliError> {
    let mut kind = None;
    let mut medium: Option<String> = None;
    let mut delete = false;
    let mut g = GetOpt::new(args, opts, 0, INIT_NO_STD_OPTS);
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::Opt(o)) => o,
            Ok(Next::NonOption(s)) => {
                if medium.is_some() {
                    return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
                }
                medium = Some(s);
                continue;
            }
            Err(e) => return Err(disk_getopt_err(ctx, e, true)),
        };
        match o.id as u8 {
            b'd' => set_kind(ctx, &mut kind, DeviceKind::Disk, &o)?,
            b'D' => set_kind(ctx, &mut kind, DeviceKind::Dvd, &o)?,
            b'f' => set_kind(ctx, &mut kind, DeviceKind::Floppy, &o)?,
            b'r' => delete = true,
            _ => return Err(ctx.syntax(format!("Invalid option -{}", o.id as u8 as char))),
        }
    }
    let medium = medium.ok_or_else(|| ctx.syntax("Medium name or UUID required"))?;
    Ok((kind.unwrap_or_default(), medium, delete))
}

pub fn parse_closemedium(_name: &str, args: &[String]) -> Result<CloseMedium, CliError> {
    let ctx = Ctx::new(HelpCmd::Closemedium);
    let (kind, medium, delete) = parse_kind_and_medium(&ctx, args, CLOSE_OPTS)?;
    Ok(CloseMedium { kind, medium, delete })
}

pub fn parse_showmediuminfo(_name: &str, args: &[String]) -> Result<ShowMediumInfo, CliError> {
    let ctx = Ctx::new(HelpCmd::Showmediuminfo);
    let (kind, medium, _) = parse_kind_and_medium(&ctx, args, &CLOSE_OPTS[..3])?;
    Ok(ShowMediumInfo { kind, medium })
}
