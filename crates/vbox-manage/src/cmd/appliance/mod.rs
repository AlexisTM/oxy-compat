// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `import`, `export` and `signova` (VBoxManageAppliance.cpp), plus the cloud
//! commands and `internalcommands` in submodules.

mod cloud;
mod internal;

pub use cloud::*;
pub use internal::*;

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{CliError, Ctx, ExitCode, Unhandled, argument, error_exit, failure};
use crate::getopt::{GetOpt, GetOptError, INIT_NO_STD_OPTS, Next, OptDef, Req, ch, opt};
use crate::help::HelpCmd;
use crate::values::{self, NumStatus};

/// ImportOptions_T values accepted by `import --options`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportOption {
    KeepAllMacs,
    KeepNatMacs,
    ImportToVdi,
    KeepExtraData,
}

/// `--eula` argument of `import`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eula {
    Show,
    Accept,
}

/// Per description-entry overrides of one virtual system (`--unit N ...`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportUnit {
    /// `--scsitype`: a number, as the option is declared UINT32.
    pub scsitype: Option<u32>,
    pub controller: Option<String>,
    pub port: Option<String>,
    pub disk: Option<String>,
}

/// Overrides given for one `--vsys N` (or the `--cloud` system, index 0).
/// The last value given wins, as in VirtualBox's per-vsys argument map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportVsys {
    pub ostype: Option<String>,
    pub vmname: Option<String>,
    pub settingsfile: Option<String>,
    pub basefolder: Option<String>,
    pub group: Option<String>,
    pub description: Option<String>,
    pub eula: Option<Eula>,
    /// Megabytes.
    pub memory: Option<u32>,
    pub cpus: Option<u32>,
    pub cloudprofile: Option<String>,
    pub cloudinstanceid: Option<String>,
    pub cloudbucket: Option<String>,
    pub units: BTreeMap<u32, ImportUnit>,
}

/// `VBoxManage import`.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// The file name or URL as given.
    pub ovf: String,
    /// What IAppliance::Read gets before path absolutization: for cloud
    /// imports the profile and instance id are appended.
    pub source: String,
    pub dry_run: bool,
    pub detailed_progress: bool,
    pub cloud: bool,
    pub options: Vec<ImportOption>,
    /// Only systems that got at least one override; the executor reports
    /// indices beyond the appliance's system count.
    pub vsys: BTreeMap<u32, ImportVsys>,
    /// `--vsys N --unit M --ignore`: vsys index to ignored unit indices.
    pub ignored: BTreeMap<u32, BTreeSet<u32>>,
}

impl Import {
    /// Whether IAppliance::Read gets the source verbatim (remote URL) rather
    /// than an absolute path.
    pub fn source_is_url(&self) -> bool {
        is_url(&self.source)
    }
}

fn is_url(s: &str) -> bool {
    ["S3://", "SunCloud://", "webdav://", "OCI://"]
        .iter()
        .any(|p| s.len() >= p.len() && s.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes()))
}

/// The comma list parser of parseImportOptions/parseExportOptions: each token
/// is a case-insensitive prefix of a keyword, first match wins.
fn parse_keyword_list<T: Copy>(s: &str, table: &[(&str, T)]) -> Option<Vec<T>> {
    let mut out = Vec::new();
    for tok in s.split(',') {
        if tok.is_empty() {
            continue;
        }
        let t = tok.as_bytes();
        let hit = table
            .iter()
            .find(|(kw, _)| t.len() <= kw.len() && kw.as_bytes()[..t.len()].eq_ignore_ascii_case(t))?;
        out.push(hit.1);
    }
    Some(out)
}

const IMPORT_KEYWORDS: &[(&str, ImportOption)] = &[
    ("KeepAllMACs", ImportOption::KeepAllMacs),
    ("KeepNATMACs", ImportOption::KeepNatMacs),
    ("ImportToVDI", ImportOption::ImportToVdi),
    ("KeepExtraData", ImportOption::KeepExtraData),
];

const IMPORT_OPTS: &[OptDef] = &[
    opt("--dry-run", ch('n'), Req::Nothing),
    opt("-dry-run", ch('n'), Req::Nothing),
    opt("--dryrun", ch('n'), Req::Nothing),
    opt("-dryrun", ch('n'), Req::Nothing),
    opt("--detailed-progress", ch('P'), Req::Nothing),
    opt("-detailed-progress", ch('P'), Req::Nothing),
    opt("--vsys", ch('s'), Req::U32),
    opt("-vsys", ch('s'), Req::U32),
    opt("--ostype", ch('o'), Req::String),
    opt("-ostype", ch('o'), Req::String),
    opt("--vmname", ch('V'), Req::String),
    opt("-vmname", ch('V'), Req::String),
    opt("--settingsfile", ch('S'), Req::String),
    opt("--basefolder", ch('p'), Req::String),
    opt("--group", ch('g'), Req::String),
    opt("--memory", ch('m'), Req::String),
    opt("-memory", ch('m'), Req::String),
    opt("--cpus", ch('c'), Req::String),
    opt("--description", ch('d'), Req::String),
    opt("--eula", ch('L'), Req::String),
    opt("-eula", ch('L'), Req::String),
    opt("--unit", ch('u'), Req::U32),
    opt("-unit", ch('u'), Req::U32),
    opt("--ignore", ch('x'), Req::Nothing),
    opt("-ignore", ch('x'), Req::Nothing),
    opt("--scsitype", ch('T'), Req::U32),
    opt("-scsitype", ch('T'), Req::U32),
    opt("--type", ch('T'), Req::U32),
    opt("-type", ch('T'), Req::U32),
    opt("--controller", ch('C'), Req::String),
    opt("--port", ch('E'), Req::String),
    opt("--disk", ch('D'), Req::String),
    opt("--options", ch('O'), Req::String),
    opt("--cloud", ch('j'), Req::Nothing),
    opt("--cloudprofile", ch('k'), Req::String),
    opt("--cloudinstanceid", ch('l'), Req::String),
    opt("--cloudbucket", ch('B'), Req::String),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ApplType {
    NotSet,
    Local,
    Cloud,
}

/// The default branch of the appliance handlers' option switch.
fn appliance_getopt_error(ctx: &Ctx, e: &GetOptError, import: bool) -> CliError {
    match e {
        GetOptError::UnknownOption { arg, .. } => {
            ctx.syntax(if import { format!("unknown option: {arg}\n") } else { format!("unknown option: {arg}") })
        }
        other => match other.def() {
            Some(d) => ctx.syntax(format!("{}: {}", d.long, other.status_text())),
            None if import => ctx.syntax(format!("error: {}", other.status_text())),
            None => ctx.syntax(other.status_text()),
        },
    }
}

fn requires(ctx: &Ctx, long: &str, what: &str) -> CliError {
    ctx.syntax(format!("Option \"{long}\" requires preceding {what} option."))
}

fn out_of_range(ctx: &Ctx, long: &str) -> CliError {
    ctx.syntax(format!("Value of option \"{long}\" is out of range."))
}

/// `import` and `export` share this: `--vsys` switches the per-system scope.
fn not_together(ctx: &Ctx, long: &str, other: &str) -> CliError {
    ctx.syntax(format!("Option \"{long}\" can't be used together with \"{other}\" option."))
}

/// VBoxManage `import`.
pub fn parse_import(_name: &str, args: &[String]) -> Result<Import, CliError> {
    let ctx = Ctx::new(HelpCmd::Import);
    let mut g = GetOpt::new(args, IMPORT_OPTS, 0, INIT_NO_STD_OPTS);
    let mut ty = ApplType::NotSet;
    let mut cur_vsys = u32::MAX;
    let mut cur_unit = u32::MAX;
    let mut ovf = String::new();
    let mut dry_run = false;
    let mut detailed_progress = false;
    let mut options = Vec::new();
    let mut vsys: BTreeMap<u32, ImportVsys> = BTreeMap::new();
    let mut ignored: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut eulas: BTreeMap<u32, String> = BTreeMap::new();
    let mut memories: BTreeMap<u32, String> = BTreeMap::new();
    let mut cpus: BTreeMap<u32, String> = BTreeMap::new();

    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::NonOption(s)) => {
                if ovf.is_empty() {
                    ovf = s;
                    continue;
                }
                return Err(ctx.syntax(format!("Invalid parameter '{s}'")));
            }
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(appliance_getopt_error(&ctx, &e, true)),
        };
        let long = o.def.long;
        let val = o.value.as_str().to_string();
        let c = char::from_u32(o.id as u32).unwrap_or('\0');
        let need_any = || if ty == ApplType::NotSet { Err(requires(&ctx, long, "--vsys or --cloud")) } else { Ok(()) };
        let need_local = || if ty != ApplType::Local { Err(requires(&ctx, long, "--vsys")) } else { Ok(()) };
        let need_unit = || {
            if ty != ApplType::Local {
                Err(requires(&ctx, long, "--vsys"))
            } else if cur_unit == u32::MAX {
                Err(requires(&ctx, long, "--unit"))
            } else {
                Ok(())
            }
        };
        let need_cloud = || if ty != ApplType::Cloud { Err(requires(&ctx, long, "--cloud")) } else { Ok(()) };
        match c {
            'n' => dry_run = true,
            'P' => detailed_progress = true,
            's' => {
                if ty == ApplType::NotSet {
                    ty = ApplType::Local;
                }
                if ty != ApplType::Local {
                    return Err(not_together(&ctx, long, "--cloud"));
                }
                if o.value.u32() == u32::MAX {
                    return Err(out_of_range(&ctx, long));
                }
                cur_vsys = o.value.u32();
                cur_unit = u32::MAX;
            }
            'o' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default().ostype = Some(val);
            }
            'V' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default().vmname = Some(val);
            }
            'S' => {
                need_local()?;
                vsys.entry(cur_vsys).or_default().settingsfile = Some(val);
            }
            'p' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default().basefolder = Some(val);
            }
            'g' => {
                need_local()?;
                vsys.entry(cur_vsys).or_default().group = Some(val);
            }
            'd' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default().description = Some(val);
            }
            'L' => {
                need_local()?;
                vsys.entry(cur_vsys).or_default();
                eulas.insert(cur_vsys, val);
            }
            'm' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default();
                memories.insert(cur_vsys, val);
            }
            'c' => {
                need_any()?;
                vsys.entry(cur_vsys).or_default();
                cpus.insert(cur_vsys, val);
            }
            'u' => {
                need_local()?;
                if o.value.u32() == u32::MAX {
                    return Err(out_of_range(&ctx, long));
                }
                cur_unit = o.value.u32();
            }
            'x' => {
                need_unit()?;
                ignored.entry(cur_vsys).or_default().insert(cur_unit);
            }
            'T' => {
                need_unit()?;
                vsys.entry(cur_vsys).or_default().units.entry(cur_unit).or_default().scsitype = Some(o.value.u32());
            }
            'C' => {
                need_unit()?;
                vsys.entry(cur_vsys).or_default().units.entry(cur_unit).or_default().controller = Some(val);
            }
            'E' => {
                need_unit()?;
                vsys.entry(cur_vsys).or_default().units.entry(cur_unit).or_default().port = Some(val);
            }
            'D' => {
                need_unit()?;
                vsys.entry(cur_vsys).or_default().units.entry(cur_unit).or_default().disk = Some(val);
            }
            'O' => match parse_keyword_list(&val, IMPORT_KEYWORDS) {
                Some(mut v) => options.append(&mut v),
                None => return Err(argument(format!("Invalid import options '{val}'\n"))),
            },
            'j' => {
                if ty == ApplType::NotSet {
                    ty = ApplType::Cloud;
                }
                if ty != ApplType::Cloud {
                    return Err(not_together(&ctx, long, "--vsys"));
                }
                cur_vsys = 0;
            }
            'k' => {
                need_cloud()?;
                vsys.entry(cur_vsys).or_default().cloudprofile = Some(val);
            }
            'l' => {
                need_cloud()?;
                vsys.entry(cur_vsys).or_default().cloudinstanceid = Some(val);
            }
            'B' => {
                need_cloud()?;
                vsys.entry(cur_vsys).or_default().cloudbucket = Some(val);
            }
            _ => {
                let id = o.id;
                return Err(if (0x20..0x7f).contains(&id) {
                    ctx.syntax(format!("Invalid option -{c}"))
                } else {
                    ctx.syntax(format!("Invalid option case {id}"))
                });
            }
        }
    }

    if ovf.is_empty() {
        return Err(ctx.syntax("Not enough arguments for \"import\" command."));
    }
    let cloud = ty == ApplType::Cloud;

    let mut source = ovf.clone();
    if cloud {
        let v = vsys.entry(cur_vsys).or_default();
        let (Some(profile), Some(id)) = (v.cloudprofile.clone(), v.cloudinstanceid.clone()) else {
            return Err(ctx.syntax("Not enough arguments for import from the Cloud."));
        };
        source.push_str(&profile);
        source.push('/');
        source.push_str(&id);
    }

    for (i, s) in &eulas {
        let e = match s.as_str() {
            "show" => Eula::Show,
            "accept" => Eula::Accept,
            _ => return Err(ctx.syntax("Argument to --eula must be either \"show\" or \"accept\".")),
        };
        vsys.entry(*i).or_default().eula = Some(e);
    }
    for (i, s) in &cpus {
        match import_u32(s) {
            Some(n) if (1..=64).contains(&n) => vsys.entry(*i).or_default().cpus = Some(n),
            _ => {
                return Err(ctx.syntax("Argument to --cpus option must be a number greater than 0 and less than 65."));
            }
        }
    }
    for (i, s) in &memories {
        match import_u32(s) {
            Some(n) => vsys.entry(*i).or_default().memory = Some(n),
            None => return Err(ctx.syntax("Argument to --memory option must be a non-negative number.")),
        }
    }

    Ok(Import { ovf, source, dry_run, detailed_progress, cloud, options, vsys, ignored })
}

/// Utf8Str::toInt(uint32_t&) == VINF_SUCCESS.
fn import_u32(s: &str) -> Option<u32> {
    let p = values::str_to_u32_ex(s, 0);
    (p.status == NumStatus::Ok).then_some(p.value)
}

/// `export --ovfXX` format string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OvfFormat {
    Ovf09,
    Ovf10,
    Ovf20,
    Opc10,
}

impl OvfFormat {
    /// The IAppliance::Write format argument.
    pub fn as_str(self) -> &'static str {
        match self {
            OvfFormat::Ovf09 => "ovf-0.9",
            OvfFormat::Ovf10 => "ovf-1.0",
            OvfFormat::Ovf20 => "ovf-2.0",
            OvfFormat::Opc10 => "opc-1.0",
        }
    }
}

/// ExportOptions_T values accepted by `export --options`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportOption {
    CreateManifest,
    ExportDvdImages,
    StripAllMacs,
    StripAllNonNatMacs,
}

const EXPORT_KEYWORDS: &[(&str, ExportOption)] = &[
    ("CreateManifest", ExportOption::CreateManifest),
    ("manifest", ExportOption::CreateManifest),
    ("ExportDVDImages", ExportOption::ExportDvdImages),
    ("iso", ExportOption::ExportDvdImages),
    ("StripAllMACs", ExportOption::StripAllMacs),
    ("nomacs", ExportOption::StripAllMacs),
    ("StripAllNonNATMACs", ExportOption::StripAllNonNatMacs),
    ("nomacsbutnat", ExportOption::StripAllNonNatMacs),
];

/// Overrides for one exported system. VirtualBox applies them in key name
/// order (it iterates a `std::map<Utf8Str, Utf8Str>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportVsys {
    pub vmname: Option<String>,
    pub product: Option<String>,
    pub producturl: Option<String>,
    pub vendor: Option<String>,
    pub vendorurl: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub eula: Option<String>,
    pub eulafile: Option<String>,
    pub cloudshape: Option<String>,
    pub clouddomain: Option<String>,
    pub clouddisksize: Option<String>,
    pub cloudbucket: Option<String>,
    pub cloudocivcn: Option<String>,
    pub cloudpublicip: Option<String>,
    pub cloudprivateip: Option<String>,
    pub cloudprofile: Option<String>,
    pub cloudocisubnet: Option<String>,
    pub cloudkeepobject: Option<String>,
    pub cloudlaunchinstance: Option<String>,
    pub cloudlaunchmode: Option<String>,
    pub cloudinitscriptpath: Option<String>,
}

/// `VBoxManage export`.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    /// Machine names or UUIDs, in order; index N is `--vsys N`.
    pub machines: Vec<String>,
    pub output: String,
    pub format: OvfFormat,
    /// `--manifest`.
    pub manifest: bool,
    pub cloud: bool,
    pub options: Vec<ExportOption>,
    pub vsys: BTreeMap<u32, ExportVsys>,
}

impl Export {
    /// Whether the output is passed verbatim (remote URL) rather than made absolute.
    pub fn output_is_url(&self) -> bool {
        is_url(&self.output)
    }
}

const EXPORT_OPTS: &[OptDef] = &[
    opt("--output", ch('o'), Req::String),
    opt("--legacy09", ch('l'), Req::Nothing),
    opt("--ovf09", ch('l'), Req::Nothing),
    opt("--ovf10", ch('1'), Req::Nothing),
    opt("--ovf20", ch('2'), Req::Nothing),
    opt("--opc10", ch('c'), Req::Nothing),
    opt("--manifest", ch('m'), Req::Nothing),
    opt("--vsys", ch('s'), Req::U32),
    opt("--vmname", ch('V'), Req::String),
    opt("--product", ch('p'), Req::String),
    opt("--producturl", ch('P'), Req::String),
    opt("--vendor", ch('n'), Req::String),
    opt("--vendorurl", ch('N'), Req::String),
    opt("--version", ch('v'), Req::String),
    opt("--description", ch('d'), Req::String),
    opt("--eula", ch('e'), Req::String),
    opt("--eulafile", ch('E'), Req::String),
    opt("--options", ch('O'), Req::String),
    opt("--cloud", ch('C'), Req::U32),
    opt("--cloudshape", ch('S'), Req::String),
    opt("--clouddomain", ch('D'), Req::String),
    opt("--clouddisksize", ch('R'), Req::String),
    opt("--cloudbucket", ch('B'), Req::String),
    opt("--cloudocivcn", ch('Q'), Req::String),
    opt("--cloudpublicip", ch('A'), Req::String),
    opt("--cloudprofile", ch('F'), Req::String),
    opt("--cloudocisubnet", ch('T'), Req::String),
    opt("--cloudkeepobject", ch('K'), Req::String),
    opt("--cloudlaunchinstance", ch('L'), Req::String),
    opt("--cloudlaunchmode", ch('M'), Req::String),
    opt("--cloudprivateip", ch('i'), Req::String),
    opt("--cloudinitscriptpath", ch('I'), Req::String),
];

/// VBoxManage `export`.
pub fn parse_export(_name: &str, args: &[String]) -> Result<Export, CliError> {
    let ctx = Ctx::new(HelpCmd::Export);
    let mut g = GetOpt::new(args, EXPORT_OPTS, 0, INIT_NO_STD_OPTS);
    let mut ty = ApplType::NotSet;
    let mut cur_vsys = u32::MAX;
    let mut output = String::new();
    let mut format = OvfFormat::Ovf10;
    let mut manifest = false;
    let mut options = Vec::new();
    let mut machines = Vec::new();
    let mut vsys: BTreeMap<u32, ExportVsys> = BTreeMap::new();

    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::NonOption(s)) => {
                machines.push(s);
                continue;
            }
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(appliance_getopt_error(&ctx, &e, false)),
        };
        let long = o.def.long;
        let val = Some(o.value.as_str().to_string());
        let c = char::from_u32(o.id as u32).unwrap_or('\0');
        let local = |v: &mut BTreeMap<u32, ExportVsys>| -> Result<(), CliError> {
            if ty != ApplType::Local {
                return Err(requires(&ctx, long, "--vsys"));
            }
            v.entry(cur_vsys).or_default();
            Ok(())
        };
        let cloud = |v: &mut BTreeMap<u32, ExportVsys>| -> Result<(), CliError> {
            if ty != ApplType::Cloud {
                return Err(requires(&ctx, long, "--cloud"));
            }
            v.entry(cur_vsys).or_default();
            Ok(())
        };
        match c {
            'o' => {
                if !output.is_empty() {
                    return Err(ctx.syntax("You can only specify --output once."));
                }
                output = o.value.as_str().to_string();
            }
            'l' => format = OvfFormat::Ovf09,
            '1' => format = OvfFormat::Ovf10,
            '2' => format = OvfFormat::Ovf20,
            'c' => format = OvfFormat::Opc10,
            'm' => manifest = true,
            's' => {
                if ty == ApplType::NotSet {
                    ty = ApplType::Local;
                }
                if ty != ApplType::Local {
                    return Err(not_together(&ctx, long, "--cloud"));
                }
                if o.value.u32() == u32::MAX {
                    return Err(out_of_range(&ctx, long));
                }
                cur_vsys = o.value.u32();
            }
            'V' => {
                if ty == ApplType::NotSet {
                    return Err(requires(&ctx, long, "--vsys or --cloud"));
                }
                vsys.entry(cur_vsys).or_default().vmname = val;
            }
            'p' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().product = val;
            }
            'P' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().producturl = val;
            }
            'n' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().vendor = val;
            }
            'N' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().vendorurl = val;
            }
            'v' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().version = val;
            }
            'd' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().description = val;
            }
            'e' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().eula = val;
            }
            'E' => {
                local(&mut vsys)?;
                vsys.get_mut(&cur_vsys).unwrap().eulafile = val;
            }
            'O' => {
                let s = o.value.as_str();
                match parse_keyword_list(s, EXPORT_KEYWORDS) {
                    Some(mut v) => options.append(&mut v),
                    None => return Err(argument(format!("Invalid export options '{s}'\n"))),
                }
            }
            'C' => {
                if ty == ApplType::NotSet {
                    ty = ApplType::Cloud;
                }
                if ty != ApplType::Cloud {
                    return Err(not_together(&ctx, long, "--vsys"));
                }
                if o.value.u32() == u32::MAX {
                    return Err(out_of_range(&ctx, long));
                }
                cur_vsys = o.value.u32();
            }
            'S' | 'D' | 'R' | 'B' | 'Q' | 'A' | 'i' | 'F' | 'T' | 'K' | 'L' | 'M' | 'I' => {
                cloud(&mut vsys)?;
                let v = vsys.get_mut(&cur_vsys).unwrap();
                let slot = match c {
                    'S' => &mut v.cloudshape,
                    'D' => &mut v.clouddomain,
                    'R' => &mut v.clouddisksize,
                    'B' => &mut v.cloudbucket,
                    'Q' => &mut v.cloudocivcn,
                    'A' => &mut v.cloudpublicip,
                    'i' => &mut v.cloudprivateip,
                    'F' => &mut v.cloudprofile,
                    'T' => &mut v.cloudocisubnet,
                    'K' => &mut v.cloudkeepobject,
                    'L' => &mut v.cloudlaunchinstance,
                    'M' => &mut v.cloudlaunchmode,
                    _ => &mut v.cloudinitscriptpath,
                };
                *slot = val;
            }
            _ => {
                let id = o.id;
                return Err(if (0x21..0x7f).contains(&id) {
                    ctx.syntax(format!("unhandled option: -{c}"))
                } else {
                    ctx.syntax(format!("unhandled option: {id}"))
                });
            }
        }
    }

    if machines.is_empty() {
        return Err(ctx.syntax("At least one machine must be specified with the export command."));
    }
    if output.is_empty() {
        return Err(ctx.syntax("Missing --output argument with export command."));
    }
    if let Some((&i, _)) = vsys.iter().find(|(i, _)| **i as usize >= machines.len()) {
        return Err(ctx.syntax(format!(
            "Invalid index {} with -vsys option; you specified only {} virtual system(s).",
            i as i32,
            machines.len()
        )));
    }

    Ok(Export { machines, output, format, manifest, cloud: ty == ApplType::Cloud, options, vsys })
}

/// `signova --digest-type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestType {
    Sha1,
    Sha256,
    Sha512,
}

/// Where a private key password came from. VirtualBox warns "Password is
/// given more than once." when a later source replaces a non-empty password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordSource {
    Password(String),
    File(String),
}

/// `VBoxManage signova`.
#[derive(Clone, Debug, PartialEq)]
pub struct SignOva {
    pub ova: String,
    pub certificate: String,
    pub private_key: String,
    /// In command line order; the last one wins.
    pub passwords: Vec<PasswordSource>,
    /// `None` lets the signer pick.
    pub digest: Option<DigestType>,
    pub pkcs7: bool,
    pub intermediate_certs: Vec<String>,
    /// `--force`: replace an existing signature.
    pub force: bool,
    /// Starts at 1, `--verbose` adds one, `--quiet` sets 0.
    pub verbosity: u32,
    pub dry_run: bool,
}

const SIGNOVA_OPTS: &[OptDef] = &[
    opt("--certificate", ch('c'), Req::String),
    opt("--private-key", ch('k'), Req::String),
    opt("--private-key-password", ch('p'), Req::String),
    opt("--private-key-password-file", ch('P'), Req::String),
    opt("--digest-type", ch('d'), Req::String),
    opt("--pkcs7", ch('7'), Req::Nothing),
    opt("--cms", ch('7'), Req::Nothing),
    opt("--no-pkcs7", ch('n'), Req::Nothing),
    opt("--no-cms", ch('n'), Req::Nothing),
    opt("--intermediate-cert-file", ch('i'), Req::String),
    opt("--force", ch('f'), Req::Nothing),
    opt("--verbose", ch('v'), Req::Nothing),
    opt("--quiet", ch('q'), Req::Nothing),
    opt("--dry-run", ch('D'), Req::Nothing),
];

/// VBoxManage `signova`.
pub fn parse_signova(_name: &str, args: &[String]) -> Result<SignOva, CliError> {
    let ctx = Ctx::new(HelpCmd::Signova);
    let mut g = GetOpt::new(args, SIGNOVA_OPTS, 0, 0);
    let mut ova: Option<String> = None;
    let mut certificate = String::new();
    let mut private_key = String::new();
    let mut s = SignOva {
        ova: String::new(),
        certificate: String::new(),
        private_key: String::new(),
        passwords: Vec::new(),
        digest: None,
        pkcs7: true,
        intermediate_certs: Vec::new(),
        force: false,
        verbosity: 1,
        dry_run: false,
    };
    loop {
        let o = match g.next() {
            Ok(Next::End) => break,
            Ok(Next::NonOption(a)) => {
                if ova.is_none() {
                    ova = Some(a);
                    continue;
                }
                return Err(ctx.get_opt(Unhandled::NonOption(a)));
            }
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(ctx.get_opt(e)),
        };
        let v = o.value.as_str().to_string();
        match char::from_u32(o.id as u32).unwrap_or('\0') {
            'c' => certificate = v,
            'k' => private_key = v,
            'p' => s.passwords.push(PasswordSource::Password(v)),
            'P' => s.passwords.push(PasswordSource::File(v)),
            'd' => {
                s.digest = Some(match v.to_ascii_lowercase().as_str() {
                    "sha1" | "sha-1" => DigestType::Sha1,
                    "sha256" | "sha-256" => DigestType::Sha256,
                    "sha512" | "sha-512" => DigestType::Sha512,
                    _ => return Err(failure(format!("Unknown digest type: {v}"))),
                })
            }
            '7' => s.pkcs7 = true,
            'n' => s.pkcs7 = false,
            'i' => {
                if s.intermediate_certs.len() >= 32 {
                    return Err(failure("Too many intermediate certificates: max 32"));
                }
                s.intermediate_certs.push(v);
                s.pkcs7 = true;
            }
            'f' => s.force = true,
            'v' => s.verbosity += 1,
            'q' => s.verbosity = 0,
            'D' => s.dry_run = true,
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let ova = ova.unwrap_or_default();
    if ova.is_empty() {
        return Err(error_exit(ExitCode::Syntax, "No OVA file was specified!"));
    }
    if certificate.is_empty() {
        return Err(error_exit(ExitCode::Syntax, "No signing certificate (--certificate=<file>) was specified!"));
    }
    if private_key.is_empty() {
        return Err(error_exit(ExitCode::Syntax, "No signing private key (--private-key=<file>) was specified!"));
    }
    s.ova = ova;
    s.certificate = certificate;
    s.private_key = private_key;
    Ok(s)
}
