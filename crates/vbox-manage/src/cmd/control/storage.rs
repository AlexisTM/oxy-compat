// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use super::{PasswordSource, getopt_fail, icase, next_opt, on_off};
use crate::error::{CliError, Ctx, Unhandled, argument, failure};
use crate::getopt::{GetOpt, INIT_NO_STD_OPTS, OptDef, Req, ch, opt};
use crate::help::HelpCmd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachDeviceType {
    HardDisk,
    Floppy,
    Dvd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediumType {
    Normal,
    Immutable,
    Writethrough,
    Shareable,
    Readonly,
    MultiAttach,
}

/// parseMediumType.
pub fn parse_medium_type(s: &str) -> Option<MediumType> {
    Some(match () {
        _ if icase(s, "normal") => MediumType::Normal,
        _ if icase(s, "immutable") => MediumType::Immutable,
        _ if icase(s, "writethrough") => MediumType::Writethrough,
        _ if icase(s, "shareable") => MediumType::Shareable,
        _ if icase(s, "readonly") => MediumType::Readonly,
        _ if icase(s, "multiattach") => MediumType::MultiAttach,
        _ => return None,
    })
}

/// The `--medium` argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediumSpec {
    /// `none`: detach the device.
    None,
    /// `emptydrive`.
    EmptyDrive,
    /// `additions`: the default Guest Additions ISO.
    Additions,
    /// `iSCSI`: built from the iSCSI options.
    Iscsi,
    /// `host:<drive>`.
    HostDrive(String),
    /// A UUID or a file name.
    File(String),
}

impl MediumSpec {
    pub fn parse(s: &str) -> MediumSpec {
        if icase(s, "none") {
            MediumSpec::None
        } else if icase(s, "emptydrive") {
            MediumSpec::EmptyDrive
        } else if icase(s, "additions") {
            MediumSpec::Additions
        } else if s.len() >= 5 && s.as_bytes()[..5].eq_ignore_ascii_case(b"host:") {
            MediumSpec::HostDrive(s[5..].to_string())
        } else if icase(s, "iSCSI") {
            MediumSpec::Iscsi
        } else {
            MediumSpec::File(s.to_string())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BandwidthGroupRef {
    /// `none`: remove the device from its group.
    None,
    Name(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IscsiOptions {
    pub server: Option<String>,
    pub target: Option<String>,
    /// `--tport`.
    pub port: Option<String>,
    /// `--lun`, or `enc` + the value of `--encodedlun`.
    pub lun: Option<String>,
    pub username: Option<String>,
    pub password: Option<PasswordSource>,
    pub initiator: Option<String>,
    /// `--intnet`.
    pub intnet: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageAttach {
    pub vm: String,
    pub controller: String,
    /// `None` defaults to 0 only for buses with a single port.
    pub port: Option<u32>,
    /// `None` defaults to 0 only for buses with one device per port.
    pub device: Option<u32>,
    pub device_type: Option<AttachDeviceType>,
    pub medium: Option<MediumSpec>,
    pub medium_type: Option<MediumType>,
    pub passthrough: Option<bool>,
    pub temp_eject: Option<bool>,
    pub non_rotational: Option<bool>,
    pub discard: Option<bool>,
    pub hot_pluggable: Option<bool>,
    pub bandwidth_group: Option<BandwidthGroupRef>,
    pub force_unmount: bool,
    pub comment: Option<String>,
    /// `--setuuid`; empty asks for a new random UUID.
    pub set_uuid: Option<String>,
    /// `--setparentuuid`.
    pub set_parent_uuid: Option<String>,
    pub iscsi: IscsiOptions,
}

const ATTACH_OPTS: &[OptDef] = &[
    opt("--storagectl", ch('s'), Req::String),
    opt("--port", ch('p'), Req::U32),
    opt("--device", ch('d'), Req::U32),
    opt("--type", ch('t'), Req::String),
    opt("--medium", ch('m'), Req::String),
    opt("--mtype", ch('M'), Req::String),
    opt("--passthrough", ch('h'), Req::String),
    opt("--tempeject", ch('e'), Req::String),
    opt("--nonrotational", ch('n'), Req::String),
    opt("--discard", ch('u'), Req::String),
    opt("--hotpluggable", ch('o'), Req::String),
    opt("--bandwidthgroup", ch('b'), Req::String),
    opt("--forceunmount", ch('f'), Req::Nothing),
    opt("--comment", ch('C'), Req::String),
    opt("--setuuid", ch('q'), Req::String),
    opt("--setparentuuid", ch('Q'), Req::String),
    opt("--server", ch('S'), Req::String),
    opt("--target", ch('T'), Req::String),
    opt("--tport", ch('P'), Req::String),
    opt("--lun", ch('L'), Req::String),
    opt("--encodedlun", ch('E'), Req::String),
    opt("--username", ch('U'), Req::String),
    opt("--password", ch('W'), Req::String),
    opt("--passwordfile", ch('w'), Req::String),
    opt("--initiator", ch('N'), Req::String),
    opt("--intnet", ch('I'), Req::Nothing),
];

fn on_off_arg(opt_name: &str, v: Option<String>) -> Result<Option<bool>, CliError> {
    match v {
        None => Ok(None),
        Some(s) => {
            on_off(&s).map(Some).ok_or_else(|| failure(format!("Invalid --{opt_name} argument '{s}'")))
        }
    }
}

pub fn parse_storageattach(_name: &str, args: &[String]) -> Result<StorageAttach, CliError> {
    let ctx = Ctx::new(HelpCmd::Storageattach);
    let mut controller = None;
    let mut port = None;
    let mut device = None;
    let mut device_type = None;
    let mut medium = None;
    let mut medium_type = None;
    let (mut pass, mut eject, mut nonrot, mut discard, mut hotplug) = (None, None, None, None, None);
    let mut bandwidth_group = None;
    let mut force_unmount = false;
    let mut comment = None;
    let mut set_uuid = None;
    let mut set_parent_uuid = None;
    let mut iscsi = IscsiOptions::default();

    let mut g = GetOpt::new(args, ATTACH_OPTS, 1, INIT_NO_STD_OPTS);
    while let Some(o) = next_opt(&mut g).map_err(|u| getopt_fail(&ctx, u))? {
        let v = o.value.as_str().to_string();
        match o.id as u8 {
            b's' => controller = Some(v),
            b'p' => port = Some(o.value.u32()),
            b'd' => device = Some(o.value.u32()),
            b'm' => medium = Some(MediumSpec::parse(&v)),
            b't' => {
                device_type = Some(match () {
                    _ if icase(&v, "hdd") => AttachDeviceType::HardDisk,
                    _ if icase(&v, "fdd") => AttachDeviceType::Floppy,
                    _ if icase(&v, "dvddrive") => AttachDeviceType::Dvd,
                    _ => return Err(argument(format!("Invalid --type argument '{v}'"))),
                })
            }
            b'h' => pass = Some(v),
            b'e' => eject = Some(v),
            b'n' => nonrot = Some(v),
            b'u' => discard = Some(v),
            b'o' => hotplug = Some(v),
            b'b' => {
                bandwidth_group =
                    Some(if icase(&v, "none") { BandwidthGroupRef::None } else { BandwidthGroupRef::Name(v) })
            }
            b'f' => force_unmount = true,
            b'C' => comment = Some(v),
            b'q' => set_uuid = Some(v),
            b'Q' => set_parent_uuid = Some(v),
            b'S' => iscsi.server = Some(v),
            b'T' => iscsi.target = Some(v),
            b'P' => iscsi.port = Some(v),
            b'L' => iscsi.lun = Some(v),
            b'E' => iscsi.lun = Some(format!("enc{v}")),
            b'U' => iscsi.username = Some(v),
            b'W' => iscsi.password = Some(PasswordSource::Literal(v)),
            b'w' => iscsi.password = Some(PasswordSource::File(v)),
            b'N' => iscsi.initiator = Some(v),
            b'M' => {
                medium_type =
                    Some(parse_medium_type(&v).ok_or_else(|| argument(format!("Invalid medium type '{v}'")))?)
            }
            b'I' => iscsi.intnet = true,
            _ => return Err(getopt_fail(&ctx, Unhandled::Opt(o))),
        }
    }

    let Some(controller) = controller else {
        return Err(ctx.syntax("Storage controller name not specified"));
    };
    if medium == Some(MediumSpec::Iscsi)
        && (iscsi.server.as_deref().unwrap_or("").is_empty() || iscsi.target.as_deref().unwrap_or("").is_empty())
    {
        return Err(failure("Parameters --server and --target are required for iSCSI media"));
    }
    Ok(StorageAttach {
        vm: args[0].clone(),
        controller,
        port,
        device,
        device_type,
        medium,
        medium_type,
        passthrough: on_off_arg("passthrough", pass)?,
        temp_eject: on_off_arg("tempeject", eject)?,
        non_rotational: on_off_arg("nonrotational", nonrot)?,
        discard: on_off_arg("discard", discard)?,
        hot_pluggable: on_off_arg("hotpluggable", hotplug)?,
        bandwidth_group,
        force_unmount,
        comment,
        set_uuid,
        set_parent_uuid,
        iscsi,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageBus {
    Ide,
    Sata,
    Scsi,
    Floppy,
    Sas,
    Usb,
    PCIe,
    VirtioScsi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageControllerType {
    LsiLogic,
    BusLogic,
    IntelAhci,
    Piix3,
    Piix4,
    Ich6,
    I82078,
    LsiLogicSas,
    Usb,
    NVMe,
    VirtioScsi,
}

pub fn parse_storage_bus(s: &str) -> Option<StorageBus> {
    Some(match () {
        _ if icase(s, "ide") => StorageBus::Ide,
        _ if icase(s, "sata") => StorageBus::Sata,
        _ if icase(s, "scsi") => StorageBus::Scsi,
        _ if icase(s, "floppy") => StorageBus::Floppy,
        _ if icase(s, "sas") => StorageBus::Sas,
        _ if icase(s, "usb") => StorageBus::Usb,
        _ if icase(s, "pcie") => StorageBus::PCIe,
        _ if icase(s, "virtio-scsi") || icase(s, "virtio") => StorageBus::VirtioScsi,
        _ => return None,
    })
}

pub fn parse_controller_type(s: &str) -> Option<StorageControllerType> {
    use StorageControllerType as T;
    Some(match () {
        _ if icase(s, "lsilogic") => T::LsiLogic,
        _ if icase(s, "buslogic") => T::BusLogic,
        _ if icase(s, "intelahci") => T::IntelAhci,
        _ if icase(s, "piix3") => T::Piix3,
        _ if icase(s, "piix4") => T::Piix4,
        _ if icase(s, "ich6") => T::Ich6,
        _ if icase(s, "i82078") => T::I82078,
        _ if icase(s, "lsilogicsas") => T::LsiLogicSas,
        _ if icase(s, "usb") => T::Usb,
        _ if icase(s, "nvme") => T::NVMe,
        _ if icase(s, "virtio-scsi") || icase(s, "virtio") => T::VirtioScsi,
        _ => return None,
    })
}

/// Changes applied in this order: add, controller type, port count, host I/O
/// cache, bootable, rename.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageCtlModify {
    pub add: Option<StorageBus>,
    pub controller: Option<StorageControllerType>,
    pub port_count: Option<u32>,
    pub host_io_cache: Option<bool>,
    pub bootable: Option<bool>,
    pub rename: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageCtlAction {
    /// `--remove` wins over every other option.
    Remove,
    Modify(StorageCtlModify),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageCtl {
    pub vm: String,
    pub name: String,
    pub action: StorageCtlAction,
}

const CTL_OPTS: &[OptDef] = &[
    opt("--name", ch('n'), Req::String),
    opt("--add", ch('a'), Req::String),
    opt("--controller", ch('c'), Req::String),
    opt("--portcount", ch('p'), Req::U32),
    opt("--remove", ch('r'), Req::Nothing),
    opt("--rename", ch('R'), Req::String),
    opt("--hostiocache", ch('i'), Req::String),
    opt("--bootable", ch('b'), Req::String),
];

pub fn parse_storagectl(_name: &str, args: &[String]) -> Result<StorageCtl, CliError> {
    let ctx = Ctx::new(HelpCmd::Storagectl);
    if args.len() < 4 {
        return Err(ctx.syntax("Too few parameters"));
    }
    let (mut name, mut bus, mut ctl, mut cache, mut boot, mut rename) = (None, None, None, None, None, None);
    let mut port_count = None;
    let mut remove = false;
    let mut g = GetOpt::new(args, CTL_OPTS, 1, INIT_NO_STD_OPTS);
    while let Some(o) = next_opt(&mut g).map_err(|u| ctx.get_opt(u))? {
        let v = o.value.as_str().to_string();
        match o.id as u8 {
            b'n' => name = Some(v),
            b'a' => bus = Some(v),
            b'c' => ctl = Some(v),
            b'p' => port_count = Some(o.value.u32()),
            b'r' => remove = true,
            b'R' => rename = Some(v),
            b'i' => cache = Some(v),
            b'b' => boot = Some(v),
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        }
    }
    let Some(name) = name else {
        return Err(ctx.syntax("Storage controller name not specified\n"));
    };
    let action = if remove {
        StorageCtlAction::Remove
    } else {
        let add = match bus {
            None => None,
            Some(b) => Some(parse_storage_bus(&b).ok_or_else(|| failure(format!("Invalid --add argument '{b}'")))?),
        };
        let controller = match ctl {
            None => None,
            Some(c) => {
                Some(parse_controller_type(&c).ok_or_else(|| failure(format!("Invalid --type argument '{c}'")))?)
            }
        };
        let host_io_cache = match cache {
            None => None,
            Some(c) => Some(on_off(&c).ok_or_else(|| failure(format!("Invalid --hostiocache argument '{c}'")))?),
        };
        let bootable = match boot {
            None => None,
            Some(b) => Some(on_off(&b).ok_or_else(|| failure(format!("Invalid --bootable argument '{b}'")))?),
        };
        StorageCtlAction::Modify(StorageCtlModify { add, controller, port_count, host_io_cache, bootable, rename })
    };
    Ok(StorageCtl { vm: args[0].clone(), name, action })
}
