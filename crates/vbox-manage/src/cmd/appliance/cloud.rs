// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `cloud` (VBoxManageCloud.cpp, VBoxManageCloudMachine.cpp) and
//! `cloudprofile` (handleCloudProfile in VBoxManageMisc.cpp).

use crate::error::{CliError, Ctx, ExitCode, Piece, Stream, Unhandled, argument, error_exit, failure};
use crate::getopt::{GetOpt, GetOptError, INIT_NO_STD_OPTS, Next, Opt, OptDef, Req, ch, opt};
use crate::help::*;
use crate::values::{self, Uuid};

/// A cloud profile property as `cloudprofile add|update` sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileProperty {
    User,
    Fingerprint,
    KeyFile,
    PassPhrase,
    Tenancy,
    Compartment,
    Region,
}

impl ProfileProperty {
    /// The ICloudProfile property name.
    pub fn key(self) -> &'static str {
        match self {
            ProfileProperty::User => "user",
            ProfileProperty::Fingerprint => "fingerprint",
            ProfileProperty::KeyFile => "key_file",
            ProfileProperty::PassPhrase => "pass_phrase",
            ProfileProperty::Tenancy => "tenancy",
            ProfileProperty::Compartment => "compartment",
            ProfileProperty::Region => "region",
        }
    }
}

/// What `cloudprofile` does.
#[derive(Clone, Debug, PartialEq)]
pub enum CloudProfileAction {
    /// Properties in command line order.
    Add(Vec<(ProfileProperty, String)>),
    Update(Vec<(ProfileProperty, String)>),
    Show,
    Delete,
}

/// `VBoxManage cloudprofile`.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudProfile {
    pub provider: String,
    pub profile: String,
    pub action: CloudProfileAction,
}

const PROFILE_PROPS: &[OptDef] = &[
    opt("--clouduser", ch('u'), Req::String),
    opt("--fingerprint", ch('p'), Req::String),
    opt("--keyfile", ch('k'), Req::String),
    opt("--passphrase", ch('P'), Req::String),
    opt("--tenancy", ch('t'), Req::String),
    opt("--compartment", ch('c'), Req::String),
    opt("--region", ch('r'), Req::String),
];

fn parse_profile_props(ctx: &Ctx, args: &[String], first: usize) -> Result<Vec<(ProfileProperty, String)>, CliError> {
    let mut g = GetOpt::new(args, PROFILE_PROPS, first, 0);
    let mut out = Vec::new();
    loop {
        let o = match g.next() {
            Ok(Next::End) => return Ok(out),
            Ok(Next::NonOption(s)) => return Err(ctx.get_opt(Unhandled::NonOption(s))),
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(ctx.get_opt(e)),
        };
        let p = match char::from_u32(o.id as u32).unwrap_or('\0') {
            'u' => ProfileProperty::User,
            'p' => ProfileProperty::Fingerprint,
            'k' => ProfileProperty::KeyFile,
            'P' => ProfileProperty::PassPhrase,
            't' => ProfileProperty::Tenancy,
            'c' => ProfileProperty::Compartment,
            'r' => ProfileProperty::Region,
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        };
        out.push((p, o.value.as_str().to_string()));
    }
}

/// The provider/profile check of the cloud handlers. `code` is the exit
/// code: `cloudprofile` returns errorSyntax's, `cloud` prints the same text
/// but exits with RTEXITCODE_FAILURE.
fn require_common(
    ctx: &Ctx,
    provider: &Option<String>,
    profile: &Option<String>,
    code: ExitCode,
) -> Result<(String, String), CliError> {
    let pv = provider.clone().unwrap_or_default();
    let pf = profile.clone().unwrap_or_default();
    let msg = if pv.is_empty() {
        "Parameter --provider is required"
    } else if pf.is_empty() {
        "Parameter --profile is required"
    } else {
        return Ok((pv, pf));
    };
    let mut e = ctx.syntax(msg);
    e.code = code;
    Err(e)
}

/// VBoxManage `cloudprofile`.
pub fn parse_cloudprofile(_name: &str, args: &[String]) -> Result<CloudProfile, CliError> {
    let mut ctx = Ctx::new(HelpCmd::Cloudprofile);
    if args.is_empty() {
        return Err(ctx.no_subcommand());
    }
    const OPTS: &[OptDef] = &[
        opt("--provider", ch('v'), Req::String),
        opt("--profile", ch('f'), Req::String),
        opt("add", 1000, Req::Nothing),
        opt("show", 1001, Req::Nothing),
        opt("update", 1002, Req::Nothing),
        opt("delete", 1003, Req::Nothing),
    ];
    let mut g = GetOpt::new(args, OPTS, 0, 0);
    let mut provider = None;
    let mut profile = None;
    loop {
        let o = match g.next() {
            Ok(Next::End) => return Err(ctx.no_subcommand()),
            Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(ctx.get_opt(e)),
        };
        let first = g.next_index();
        let action = match o.id {
            x if x == ch('v') => {
                provider = Some(o.value.as_str().to_string());
                continue;
            }
            x if x == ch('f') => {
                profile = Some(o.value.as_str().to_string());
                continue;
            }
            1000 => {
                ctx.set_subcommand(HELP_SCOPE_CLOUDPROFILE_ADD);
                require_common(&ctx, &provider, &profile, ExitCode::Syntax)?;
                CloudProfileAction::Add(parse_profile_props(&ctx, args, first)?)
            }
            1001 => {
                ctx.set_subcommand(HELP_SCOPE_CLOUDPROFILE_SHOW);
                CloudProfileAction::Show
            }
            1002 => {
                ctx.set_subcommand(HELP_SCOPE_CLOUDPROFILE_UPDATE);
                CloudProfileAction::Update(parse_profile_props(&ctx, args, first)?)
            }
            1003 => {
                ctx.set_subcommand(HELP_SCOPE_CLOUDPROFILE_DELETE);
                CloudProfileAction::Delete
            }
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        };
        let (provider, profile) = require_common(&ctx, &provider, &profile, ExitCode::Syntax)?;
        return Ok(CloudProfile { provider, profile, action });
    }
}

/// CloudMachineState_T filters of `cloud list instances --state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudMachineState {
    CreatingImage,
    Provisioning,
    Running,
    Starting,
    /// Also what `paused` maps to.
    Stopped,
    Stopping,
    Terminated,
    Terminating,
}

/// CloudImageState_T filters of `cloud list images --state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudImageState {
    Available,
    Deleted,
    Disabled,
    Exporting,
    Importing,
    Provisioning,
}

/// One VirtualSystemDescription entry of `cloud instance create`, in
/// command line order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceDescription {
    ImageId(String),
    BootVolumeId(String),
    DisplayName(String),
    LaunchMode(String),
    Shape(String),
    /// Formatted with `%RI32` by VirtualBox.
    ShapeCpus(u32),
    /// Formatted with `%RI32` by VirtualBox.
    ShapeMemory(u32),
    Domain(String),
    BootDiskSize(String),
    PublicIp(String),
    PrivateIp(String),
    Subnet(String),
    /// Only added for `true`/`false` (any case); other values are dropped.
    LaunchInstance(String),
    PublicSshKey(String),
    CloudInitScriptPath(String),
}

/// `cloud instance create`. Strings are empty when not given.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceCreate {
    pub descriptions: Vec<InstanceDescription>,
    pub image_id: String,
    pub boot_volume_id: String,
    pub display_name: String,
    /// Empty prints "Warning!!! Public SSH key doesn't present in the passed arguments...".
    pub public_ssh_key: String,
}

/// How `cloud machine` names its machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineSpec {
    /// `--id`, already checked to be a UUID.
    Id(String),
    /// `--name`.
    Name(String),
    /// A plain word: id or name.
    Guess(String),
}

/// The `cloud machine` subcommands and their aliases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineAction {
    ConsoleHistory,
    /// `--details` is accepted and currently a no-op.
    Info { details: bool },
    /// `machine list`, `list machines`, `list vms`.
    List { long: bool, sort_by_name: bool },
    Powerdown,
    Reboot,
    Reset,
    Shutdown,
    Start,
    Terminate,
}

/// A `cloud machine` (or `cloud showvminfo`) command. `spec` is always
/// `Some` except for `List`.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudMachine {
    pub spec: Option<MachineSpec>,
    pub action: MachineAction,
}

/// What `cloud` does. Strings are empty when the option was not given,
/// mirroring the handlers' `isEmpty()` checks.
#[derive(Clone, Debug, PartialEq)]
pub enum CloudCommand {
    ListInstances { compartment_id: String, states: Vec<CloudMachineState> },
    ListImages { compartment_id: String, states: Vec<CloudImageState> },
    /// `filter_list` is the "a,b," text printed as "Filters: '...'"; `parameters`
    /// the ListVnicAttachments arguments in order.
    ListVnicAttachments { compartment_id: String, filter_list: String, parameters: Vec<String> },
    InstanceCreate(InstanceCreate),
    InstanceInfo { id: String },
    InstanceStart { id: String },
    InstancePause { id: String },
    InstanceTerminate { id: String },
    InstanceReset { id: String },
    InstanceClone { id: String, clone_name: String },
    InstanceMetricList { id: String },
    /// `metric_points` defaults to 1 (RTStrToUInt32 of the given text otherwise).
    InstanceMetricData { id: String, metric_name: String, metric_points: u32 },
    /// A no-op that succeeds.
    InstanceUpdate,
    /// `parameters` are the CreateImage arguments in order. `bucket_name` is
    /// also overwritten by `--launch-mode`, as in VirtualBox.
    ImageCreate {
        parameters: Vec<String>,
        compartment_id: String,
        instance_id: String,
        display_name: String,
        object_name: String,
        bucket_name: String,
    },
    ImageExport { id: String, bucket_name: String, object_name: String, display_name: String, launch_mode: String },
    ImageImport { id: String, bucket_name: String, object_name: String, parameters: Vec<String> },
    ImageInfo { id: String },
    ImageDelete { id: String },
    /// A no-op that succeeds.
    ImageUpdate,
    NetworkCreate { name: String, network_id: String, enable: bool, disable: bool },
    NetworkUpdate { name: String, network_id: String, enable: bool, disable: bool },
    NetworkInfo { name: String },
    NetworkDelete { name: String },
    NetworkSetup {
        gateway_os_name: String,
        gateway_os_version: String,
        gateway_shape: String,
        tunnel_network_name: String,
        tunnel_network_range: String,
        compartment_id: String,
    },
    Machine(CloudMachine),
}

/// `VBoxManage cloud`. `provider`/`profile` are verified non-empty for the
/// commands that require them; `machine` commands and `network info|update|delete`
/// accept them missing.
#[derive(Clone, Debug, PartialEq)]
pub struct Cloud {
    pub provider: Option<String>,
    pub profile: Option<String>,
    pub command: CloudCommand,
}

struct Common {
    provider: Option<String>,
    profile: Option<String>,
}

impl Common {
    fn check(&self, ctx: &Ctx) -> Result<(), CliError> {
        require_common(ctx, &self.provider, &self.profile, ExitCode::Failure).map(|_| ())
    }
}

const ID_HELP_CH: i32 = 'h' as i32;

fn empty_help(ctx: &Ctx) -> CliError {
    CliError::new(ExitCode::Success)
        .push(Stream::Stdout, Piece::Text("Empty command parameter list, show help.\n".into()))
        .push(Stream::Stdout, Piece::Help { cmd: ctx.cmd, scope: ctx.scope })
}

/// The option loop shared by the leaf `cloud` handlers: non-options are
/// unknown subcommands, `help` prints help, anything unhandled goes to
/// errorGetOpt.
fn leaf_loop(
    ctx: &Ctx,
    args: &[String],
    first: usize,
    opts: &[OptDef],
    mut f: impl FnMut(Opt) -> Result<Option<Opt>, CliError>,
) -> Result<(), CliError> {
    let mut g = GetOpt::new(args, opts, first, 0);
    loop {
        let o = match g.next() {
            Ok(Next::End) => return Ok(()),
            Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(ctx.get_opt(e)),
        };
        if o.id == ID_HELP_CH {
            return Err(ctx.full_help());
        }
        if let Some(o) = f(o)? {
            return Err(ctx.get_opt(Unhandled::Opt(o)));
        }
    }
}

/// The "Duplicate parameter"/"Empty parameter" checks.
fn set_once(slot: &mut String, v: &str, name: &str) -> Result<(), CliError> {
    if !slot.is_empty() {
        return Err(argument(format!("Duplicate parameter: {name}")));
    }
    *slot = v.to_string();
    if slot.is_empty() {
        return Err(argument(format!("Empty parameter: {name}")));
    }
    Ok(())
}

fn val(o: &Opt) -> String {
    o.value.as_str().to_string()
}

const HELP_OPTS: [OptDef; 2] = [opt("help", ch('h'), Req::Nothing), opt("--help", ch('h'), Req::Nothing)];

macro_rules! with_help {
    ($($o:expr),* $(,)?) => {
        &[$($o,)* HELP_OPTS[0], HELP_OPTS[1]]
    };
}

/// VBoxManage `cloud`.
pub fn parse_cloud(_name: &str, args: &[String]) -> Result<Cloud, CliError> {
    let ctx = Ctx::new(HelpCmd::Cloud);
    if args.is_empty() {
        return Err(ctx.no_subcommand());
    }
    const OPTS: &[OptDef] = &[
        opt("--provider", ch('v'), Req::String),
        opt("--profile", ch('f'), Req::String),
        opt("image", 1001, Req::Nothing),
        opt("instance", 1002, Req::Nothing),
        opt("list", 1003, Req::Nothing),
        opt("machine", 1004, Req::Nothing),
        opt("network", 1005, Req::Nothing),
        opt("object", 1006, Req::Nothing),
        opt("showvminfo", 1007, Req::Nothing),
        opt("volume", 1008, Req::Nothing),
    ];
    let mut g = GetOpt::new(args, OPTS, 0, 0);
    let mut common = Common { provider: None, profile: None };
    loop {
        let o = match g.next() {
            Ok(Next::End) => return Err(ctx.no_subcommand()),
            Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
            Ok(Next::Opt(o)) => o,
            Err(e) => return Err(ctx.get_opt(e)),
        };
        let first = g.next_index();
        let command = match o.id {
            x if x == ch('v') => {
                common.provider = Some(val(&o));
                continue;
            }
            x if x == ch('f') => {
                common.profile = Some(val(&o));
                continue;
            }
            1003 => cloud_list(ctx, args, first, &common)?,
            1001 => cloud_image(ctx, args, first, &common)?,
            1002 => cloud_instance(ctx, args, first, &common)?,
            1005 => cloud_network(ctx, args, first, &common)?,
            1004 => CloudCommand::Machine(machine_impl(&ctx, args, first)?),
            1007 => {
                let mut spec = None;
                CloudCommand::Machine(machine_info(&ctx, args, first, &mut spec)?)
            }
            _ => return Err(ctx.get_opt(Unhandled::Opt(o))),
        };
        return Ok(Cloud { provider: common.provider, profile: common.profile, command });
    }
}

const DISPATCH_HELP: [OptDef; 4] = [
    opt("help", ch('h'), Req::Nothing),
    opt("-?", ch('h'), Req::Nothing),
    opt("-help", ch('h'), Req::Nothing),
    opt("--help", ch('h'), Req::Nothing),
];

/// The `cloud list|image|instance` dispatchers: returns the matched id and
/// the index after it, or the early exit.
fn dispatch(ctx: &Ctx, args: &[String], first: usize, opts: &[OptDef]) -> Result<(i32, usize), CliError> {
    if args.len() == first {
        return Err(empty_help(ctx));
    }
    let mut g = GetOpt::new(args, opts, first, 0);
    match g.next() {
        Ok(Next::End) => Err(ctx.no_subcommand()),
        Ok(Next::NonOption(s)) => Err(ctx.unknown_subcommand(&s)),
        Ok(Next::Opt(o)) if o.id == ID_HELP_CH => Err(ctx.full_help()),
        Ok(Next::Opt(o)) if o.id >= 1000 => Ok((o.id, g.next_index())),
        Ok(Next::Opt(o)) => Err(ctx.get_opt(Unhandled::Opt(o))),
        Err(e) => Err(ctx.get_opt(e)),
    }
}

fn cloud_list(mut ctx: Ctx, args: &[String], first: usize, common: &Common) -> Result<CloudCommand, CliError> {
    const OPTS: &[OptDef] = &[
        opt("images", 1001, Req::Nothing),
        opt("instances", 1002, Req::Nothing),
        opt("machines", 1003, Req::Nothing),
        opt("networks", 1004, Req::Nothing),
        opt("objects", 1005, Req::Nothing),
        opt("subnets", 1006, Req::Nothing),
        opt("vcns", 1007, Req::Nothing),
        opt("vms", 1003, Req::Nothing),
        opt("vnicattachments", 1008, Req::Nothing),
        DISPATCH_HELP[0],
        DISPATCH_HELP[1],
        DISPATCH_HELP[2],
        DISPATCH_HELP[3],
    ];
    let (id, next) = dispatch(&ctx, args, first, OPTS)?;
    match id {
        1001 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_LIST_IMAGES);
            let mut compartment_id = String::new();
            let mut states = Vec::new();
            const O: &[OptDef] = with_help![
                opt("--compartment-id", ch('c'), Req::String),
                opt("--state", ch('s'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'c' => compartment_id = val(&o),
                    's' => {
                        let s = val(&o);
                        let st = match s.to_ascii_lowercase().as_str() {
                            "available" => CloudImageState::Available,
                            "deleted" => CloudImageState::Deleted,
                            "disabled" => CloudImageState::Disabled,
                            "exporting" => CloudImageState::Exporting,
                            "importing" => CloudImageState::Importing,
                            "provisioning" => CloudImageState::Provisioning,
                            _ => return Err(argument(format!("Unknown cloud image state \"{s}\""))),
                        };
                        states.push(st);
                    }
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            Ok(CloudCommand::ListImages { compartment_id, states })
        }
        1002 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_LIST_INSTANCES);
            let mut compartment_id = String::new();
            let mut states = Vec::new();
            const O: &[OptDef] = with_help![
                opt("--compartment-id", ch('c'), Req::String),
                opt("--state", ch('s'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'c' => compartment_id = val(&o),
                    's' => {
                        let s = val(&o);
                        let st = match s.to_ascii_lowercase().as_str() {
                            "creatingimage" => CloudMachineState::CreatingImage,
                            "paused" => CloudMachineState::Stopped,
                            "provisioning" => CloudMachineState::Provisioning,
                            "running" => CloudMachineState::Running,
                            "starting" => CloudMachineState::Starting,
                            "stopped" => CloudMachineState::Stopped,
                            "stopping" => CloudMachineState::Stopping,
                            "terminated" => CloudMachineState::Terminated,
                            "terminating" => CloudMachineState::Terminating,
                            _ => return Err(argument(format!("Unknown cloud instance state \"{s}\""))),
                        };
                        states.push(st);
                    }
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            Ok(CloudCommand::ListInstances { compartment_id, states })
        }
        1003 => Ok(CloudCommand::Machine(machine_list(&ctx, args, next, &None)?)),
        1008 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_LIST_VNICATTACHMENTS);
            let mut compartment_id = String::new();
            let mut filter_list = String::new();
            let mut parameters = Vec::new();
            const O: &[OptDef] = with_help![
                opt("--compartment-id", ch('c'), Req::String),
                opt("--filter", ch('f'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'c' => {
                        compartment_id = val(&o);
                        parameters.push(format!("compartmentId={}", val(&o)));
                    }
                    'f' => {
                        filter_list.push_str(o.value.as_str());
                        filter_list.push(',');
                        parameters.push(val(&o));
                    }
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx).map_err(|e| {
                prepend(e, Stream::Stdout, Piece::Text(format!("Filters: '{filter_list}' \n")))
            })?;
            Ok(CloudCommand::ListVnicAttachments { compartment_id, filter_list, parameters })
        }
        _ => {
            let o = synthetic_opt(id, OPTS);
            Err(ctx.get_opt(Unhandled::Opt(o)))
        }
    }
}

fn prepend(mut e: CliError, stream: Stream, piece: Piece) -> CliError {
    e.pieces.insert(0, (stream, piece));
    e
}

fn synthetic_opt(id: i32, opts: &[OptDef]) -> Opt {
    let def = *opts.iter().find(|d| d.id == id).expect("dispatch ids come from the table");
    Opt { id, value: crate::getopt::Value::None, raw: None, index: None, def }
}

/// The `--id`-only leaf handlers of `cloud instance` and `cloud image delete`.
fn id_only(ctx: &Ctx, args: &[String], first: usize, common: &Common) -> Result<String, CliError> {
    if args.len() == first {
        return Err(empty_help(ctx));
    }
    let mut id = String::new();
    const O: &[OptDef] = with_help![opt("--id", ch('i'), Req::String)];
    leaf_loop(ctx, args, first, O, |o| {
        if o.id == ch('i') {
            set_once(&mut id, o.value.as_str(), "--id")?;
            return Ok(None);
        }
        Ok(Some(o))
    })?;
    common.check(ctx)?;
    if id.is_empty() {
        return Err(argument("Missing parameter: --id"));
    }
    Ok(id)
}

fn cloud_instance(mut ctx: Ctx, args: &[String], first: usize, common: &Common) -> Result<CloudCommand, CliError> {
    const OPTS: &[OptDef] = &[
        opt("create", 1001, Req::Nothing),
        opt("info", 1002, Req::Nothing),
        opt("pause", 1003, Req::Nothing),
        opt("start", 1004, Req::Nothing),
        opt("terminate", 1005, Req::Nothing),
        opt("update", 1006, Req::Nothing),
        opt("reset", 1007, Req::Nothing),
        opt("clone", 1008, Req::Nothing),
        opt("metriclist", 1009, Req::Nothing),
        opt("metricdata", 1010, Req::Nothing),
        DISPATCH_HELP[0],
        DISPATCH_HELP[1],
        DISPATCH_HELP[2],
        DISPATCH_HELP[3],
    ];
    let (id, next) = dispatch(&ctx, args, first, OPTS)?;
    let simple = [
        (1002, HELP_SCOPE_CLOUD_INSTANCE_INFO),
        (1003, HELP_SCOPE_CLOUD_INSTANCE_PAUSE),
        (1004, HELP_SCOPE_CLOUD_INSTANCE_START),
        (1005, HELP_SCOPE_CLOUD_INSTANCE_TERMINATE),
        (1007, HELP_SCOPE_CLOUD_INSTANCE_RESET),
        (1009, HELP_SCOPE_CLOUD_INSTANCE_METRICLIST),
    ];
    if let Some(&(_, scope)) = simple.iter().find(|(i, _)| *i == id) {
        ctx.set_subcommand(scope);
        let iid = id_only(&ctx, args, next, common)?;
        return Ok(match id {
            1002 => CloudCommand::InstanceInfo { id: iid },
            1003 => CloudCommand::InstancePause { id: iid },
            1004 => CloudCommand::InstanceStart { id: iid },
            1005 => CloudCommand::InstanceTerminate { id: iid },
            1007 => CloudCommand::InstanceReset { id: iid },
            _ => CloudCommand::InstanceMetricList { id: iid },
        });
    }
    match id {
        1001 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_INSTANCE_CREATE);
            instance_create(&ctx, args, next, common).map(CloudCommand::InstanceCreate)
        }
        1006 => Ok(CloudCommand::InstanceUpdate),
        1008 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_INSTANCE_CLONE);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let mut iid = String::new();
            let mut clone_name = String::new();
            const O: &[OptDef] =
                with_help![opt("--id", ch('i'), Req::String), opt("--clone-name", ch('n'), Req::String)];
            leaf_loop(&ctx, args, next, O, |o| {
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'i' => iid = val(&o),
                    'n' => clone_name = val(&o),
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            if iid.is_empty() {
                return Err(argument("Missing parameter --id."));
            }
            Ok(CloudCommand::InstanceClone { id: iid, clone_name })
        }
        1010 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_INSTANCE_METRICDATA);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let (mut iid, mut name, mut points) = (String::new(), String::new(), String::new());
            const O: &[OptDef] = with_help![
                opt("--id", ch('i'), Req::String),
                opt("--metric-name", ch('n'), Req::String),
                opt("--metric-points", ch('p'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'i' => set_once(&mut iid, o.value.as_str(), "--id")?,
                    'n' => set_once(&mut name, o.value.as_str(), "--metric-name")?,
                    'p' => set_once(&mut points, o.value.as_str(), "--metric-points")?,
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            if iid.is_empty() {
                return Err(argument("Missing parameter: --id"));
            }
            if name.is_empty() {
                return Err(argument("Missing parameter: --metric-name"));
            }
            let metric_points = if points.is_empty() { 1 } else { values::rt_str_to_u32(&points) };
            Ok(CloudCommand::InstanceMetricData { id: iid, metric_name: name, metric_points })
        }
        _ => Err(ctx.get_opt(Unhandled::Opt(synthetic_opt(id, OPTS)))),
    }
}

fn instance_create(ctx: &Ctx, args: &[String], first: usize, common: &Common) -> Result<InstanceCreate, CliError> {
    const O: &[OptDef] = with_help![
        opt("--image-id", ch('i'), Req::String),
        opt("--boot-volume-id", ch('v'), Req::String),
        opt("--display-name", ch('n'), Req::String),
        opt("--launch-mode", ch('m'), Req::String),
        opt("--shape", ch('s'), Req::String),
        opt("--shape-cpus", 1001, Req::U32),
        opt("--shape-memory", 1002, Req::U32),
        opt("--domain-name", ch('d'), Req::String),
        opt("--boot-disk-size", ch('b'), Req::String),
        opt("--publicip", ch('p'), Req::String),
        opt("--subnet", ch('t'), Req::String),
        opt("--privateip", ch('P'), Req::String),
        opt("--launch", ch('l'), Req::String),
        opt("--public-ssh-key", ch('k'), Req::String),
        opt("--cloud-init-script-path", ch('c'), Req::String),
    ];
    if args.len() == first {
        return Err(empty_help(ctx));
    }
    let mut c = InstanceCreate {
        descriptions: Vec::new(),
        image_id: String::new(),
        boot_volume_id: String::new(),
        display_name: String::new(),
        public_ssh_key: String::new(),
    };
    leaf_loop(ctx, args, first, O, |o| {
        use InstanceDescription as D;
        let v = val(&o);
        let d = match o.id {
            1001 => D::ShapeCpus(o.value.u32()),
            1002 => D::ShapeMemory(o.value.u32()),
            _ => match char::from_u32(o.id as u32).unwrap_or('\0') {
                'i' => {
                    c.image_id = v.clone();
                    D::ImageId(v)
                }
                'v' => {
                    c.boot_volume_id = v.clone();
                    D::BootVolumeId(v)
                }
                'n' => {
                    c.display_name = v.clone();
                    D::DisplayName(v)
                }
                'm' => D::LaunchMode(v),
                's' => D::Shape(v),
                'd' => D::Domain(v),
                'b' => D::BootDiskSize(v),
                'p' => D::PublicIp(v),
                'P' => D::PrivateIp(v),
                't' => D::Subnet(v),
                'l' => {
                    if !(v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false")) {
                        return Ok(None);
                    }
                    D::LaunchInstance(v)
                }
                'k' => {
                    c.public_ssh_key = v.clone();
                    D::PublicSshKey(v)
                }
                'c' => D::CloudInitScriptPath(v),
                _ => return Ok(Some(o)),
            },
        };
        c.descriptions.push(d);
        Ok(None)
    })?;
    common.check(ctx)?;
    let warn = |e: CliError| {
        if c.public_ssh_key.is_empty() {
            prepend(
                e,
                Stream::Stdout,
                Piece::Text("Warning!!! Public SSH key doesn't present in the passed arguments...\n".into()),
            )
        } else {
            e
        }
    };
    if !c.image_id.is_empty() && !c.boot_volume_id.is_empty() {
        return Err(warn(argument(
            "Parameters --image-id and --boot-volume-id are mutually exclusive. Only one of them must be presented.",
        )));
    }
    if c.image_id.is_empty() && c.boot_volume_id.is_empty() {
        return Err(warn(argument(
            "Missing parameter --image-id or --boot-volume-id. One of them must be presented.",
        )));
    }
    Ok(c)
}

fn cloud_image(mut ctx: Ctx, args: &[String], first: usize, common: &Common) -> Result<CloudCommand, CliError> {
    const OPTS: &[OptDef] = &[
        opt("create", 1001, Req::Nothing),
        opt("delete", 1002, Req::Nothing),
        opt("export", 1003, Req::Nothing),
        opt("import", 1004, Req::Nothing),
        opt("info", 1005, Req::Nothing),
        opt("update", 1006, Req::Nothing),
        DISPATCH_HELP[0],
        DISPATCH_HELP[1],
        DISPATCH_HELP[2],
        DISPATCH_HELP[3],
    ];
    let (id, next) = dispatch(&ctx, args, first, OPTS)?;
    match id {
        1001 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_IMAGE_CREATE);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let mut parameters = Vec::new();
            let (mut compartment_id, mut instance_id, mut display_name, mut object_name, mut bucket_name) =
                (String::new(), String::new(), String::new(), String::new(), String::new());
            const O: &[OptDef] = with_help![
                opt("--object-name", ch('o'), Req::String),
                opt("--bucket-name", ch('b'), Req::String),
                opt("--compartment-id", ch('c'), Req::String),
                opt("--instance-id", ch('i'), Req::String),
                opt("--display-name", ch('d'), Req::String),
                opt("--launch-mode", ch('m'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                let v = val(&o);
                let (slot, key) = match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'c' => (&mut compartment_id, "compartment-id"),
                    'i' => (&mut instance_id, "instance-id"),
                    'd' => (&mut display_name, "display-name"),
                    'o' => (&mut object_name, "object-name"),
                    'b' => (&mut bucket_name, "bucket-name"),
                    'm' => (&mut bucket_name, "launch-mode"),
                    _ => return Ok(Some(o)),
                };
                parameters.push(format!("{key}={v}"));
                *slot = v;
                Ok(None)
            })?;
            common.check(&ctx)?;
            if !instance_id.is_empty() && !object_name.is_empty() {
                return Err(argument(
                    "Conflicting parameters: --instance-id and --object-name can't be used together. Choose one.",
                ));
            }
            Ok(CloudCommand::ImageCreate { parameters, compartment_id, instance_id, display_name, object_name, bucket_name })
        }
        1003 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_IMAGE_EXPORT);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let (mut iid, mut bucket_name, mut object_name, mut display_name, mut launch_mode) =
                (String::new(), String::new(), String::new(), String::new(), String::new());
            const O: &[OptDef] = with_help![
                opt("--id", ch('i'), Req::String),
                opt("--bucket-name", ch('b'), Req::String),
                opt("--object-name", ch('o'), Req::String),
                opt("--display-name", ch('d'), Req::String),
                opt("--launch-mode", ch('m'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                let v = o.value.as_str();
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'b' => set_once(&mut bucket_name, v, "--bucket-name")?,
                    'o' => set_once(&mut object_name, v, "--object-name")?,
                    'i' => set_once(&mut iid, v, "--id")?,
                    'd' => set_once(&mut display_name, v, "--display-name")?,
                    'm' => set_once(&mut launch_mode, v, "--launch-mode")?,
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            if iid.is_empty() {
                return Err(argument("Missing parameter: --id"));
            }
            if bucket_name.is_empty() {
                return Err(argument("Missing parameter: --bucket-name"));
            }
            Ok(CloudCommand::ImageExport { id: iid, bucket_name, object_name, display_name, launch_mode })
        }
        1004 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_IMAGE_IMPORT);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let (mut iid, mut bucket_name, mut object_name) = (String::new(), String::new(), String::new());
            let mut parameters = Vec::new();
            const O: &[OptDef] = with_help![
                opt("--id", ch('i'), Req::String),
                opt("--bucket-name", ch('b'), Req::String),
                opt("--object-name", ch('o'), Req::String),
            ];
            leaf_loop(&ctx, args, next, O, |o| {
                let v = val(&o);
                match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'i' => iid = v,
                    'b' => {
                        parameters.push(format!("bucket-name={v}"));
                        bucket_name = v;
                    }
                    'o' => {
                        parameters.push(format!("object-name={v}"));
                        object_name = v;
                    }
                    _ => return Ok(Some(o)),
                }
                Ok(None)
            })?;
            common.check(&ctx)?;
            Ok(CloudCommand::ImageImport { id: iid, bucket_name, object_name, parameters })
        }
        1005 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_IMAGE_INFO);
            if args.len() == next {
                return Err(empty_help(&ctx));
            }
            let mut iid = String::new();
            const O: &[OptDef] = with_help![opt("--id", ch('i'), Req::String)];
            leaf_loop(&ctx, args, next, O, |o| {
                if o.id == ch('i') {
                    iid = val(&o);
                    return Ok(None);
                }
                Ok(Some(o))
            })?;
            common.check(&ctx)?;
            Ok(CloudCommand::ImageInfo { id: iid })
        }
        1006 => Ok(CloudCommand::ImageUpdate),
        1002 => {
            ctx.set_subcommand(HELP_SCOPE_CLOUD_IMAGE_DELETE);
            Ok(CloudCommand::ImageDelete { id: id_only(&ctx, args, next, common)? })
        }
        _ => Err(ctx.get_opt(Unhandled::Opt(synthetic_opt(id, OPTS)))),
    }
}

const NET_OPTS: &[OptDef] = &[
    opt("--disable", ch('d'), Req::Nothing),
    opt("--enable", ch('e'), Req::Nothing),
    opt("--network-id", ch('i'), Req::String),
    opt("--name", ch('n'), Req::String),
];

/// Option loop of `cloud network` leaves: no `help` word, errorGetOpt for
/// everything else (so `--help` still prints help).
fn net_loop(
    ctx: &Ctx,
    args: &[String],
    first: usize,
    opts: &[OptDef],
    mut f: impl FnMut(&Opt) -> bool,
) -> Result<(), CliError> {
    let mut g = GetOpt::new(args, opts, first, 0);
    loop {
        match g.next() {
            Ok(Next::End) => return Ok(()),
            Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
            Ok(Next::Opt(o)) => {
                if !f(&o) {
                    return Err(ctx.get_opt(Unhandled::Opt(o)));
                }
            }
            Err(e) => return Err(ctx.get_opt(e)),
        }
    }
}

fn net_create_update(ctx: &Ctx, args: &[String], first: usize) -> Result<(String, String, bool, bool), CliError> {
    let (mut name, mut network_id, mut enable, mut disable) = (String::new(), String::new(), false, false);
    net_loop(ctx, args, first, NET_OPTS, |o| {
        match char::from_u32(o.id as u32).unwrap_or('\0') {
            'd' => disable = true,
            'e' => enable = true,
            'i' => network_id = val(o),
            'n' => name = val(o),
            _ => return false,
        }
        true
    })?;
    if name.is_empty() {
        return Err(argument("Missing --name parameter"));
    }
    Ok((name, network_id, enable, disable))
}

fn net_name_only(ctx: &Ctx, args: &[String], first: usize) -> Result<String, CliError> {
    let mut name = String::new();
    net_loop(ctx, args, first, &[opt("--name", ch('n'), Req::String)], |o| {
        if o.id == ch('n') {
            name = val(o);
            return true;
        }
        false
    })?;
    if name.is_empty() {
        return Err(argument("Missing --name parameter"));
    }
    Ok(name)
}

fn cloud_network(ctx: Ctx, args: &[String], first: usize, common: &Common) -> Result<CloudCommand, CliError> {
    const OPTS: &[OptDef] = &[
        opt("create", 1001, Req::Nothing),
        opt("delete", 1002, Req::Nothing),
        opt("info", 1003, Req::Nothing),
        opt("setup", 1004, Req::Nothing),
        opt("update", 1005, Req::Nothing),
    ];
    let mut g = GetOpt::new(args, OPTS, first, 0);
    let o = match g.next() {
        Ok(Next::End) => return Err(ctx.no_subcommand()),
        Ok(Next::NonOption(s)) => return Err(ctx.unknown_subcommand(&s)),
        Ok(Next::Opt(o)) => o,
        Err(e) => return Err(ctx.get_opt(e)),
    };
    let next = g.next_index();
    match o.id {
        1001 => {
            common.check(&ctx)?;
            let (name, network_id, enable, disable) = net_create_update(&ctx, args, next)?;
            if network_id.is_empty() {
                return Err(argument("Missing --network-id parameter"));
            }
            Ok(CloudCommand::NetworkCreate { name, network_id, enable, disable })
        }
        1005 => {
            let (name, network_id, enable, disable) = net_create_update(&ctx, args, next)?;
            Ok(CloudCommand::NetworkUpdate { name, network_id, enable, disable })
        }
        1003 => Ok(CloudCommand::NetworkInfo { name: net_name_only(&ctx, args, next)? }),
        1002 => Ok(CloudCommand::NetworkDelete { name: net_name_only(&ctx, args, next)? }),
        1004 => {
            let mut s: [String; 6] = Default::default();
            const O: &[OptDef] = &[
                opt("--gateway-os-name", ch('n'), Req::String),
                opt("--gateway-os-version", ch('v'), Req::String),
                opt("--gateway-shape", ch('s'), Req::String),
                opt("--tunnel-network-name", ch('t'), Req::String),
                opt("--tunnel-network-range", ch('r'), Req::String),
                opt("--compartment-id", ch('c'), Req::String),
            ];
            net_loop(&ctx, args, next, O, |o| {
                let i = match char::from_u32(o.id as u32).unwrap_or('\0') {
                    'n' => 0,
                    'v' => 1,
                    's' => 2,
                    't' => 3,
                    'r' => 4,
                    'c' => 5,
                    _ => return false,
                };
                s[i] = val(o);
                true
            })?;
            common.check(&ctx)?;
            let [gateway_os_name, gateway_os_version, gateway_shape, tunnel_network_name, tunnel_network_range, compartment_id] =
                s;
            Ok(CloudCommand::NetworkSetup {
                gateway_os_name,
                gateway_os_version,
                gateway_shape,
                tunnel_network_name,
                tunnel_network_range,
                compartment_id,
            })
        }
        _ => Err(ctx.get_opt(Unhandled::Opt(o))),
    }
}

const MACHINE_HELP: [OptDef; 4] = [
    opt("--help", ch('h'), Req::Nothing),
    opt("-help", ch('h'), Req::Nothing),
    opt("help", ch('h'), Req::Nothing),
    opt("-?", ch('h'), Req::Nothing),
];
const MACHINE_SPEC: [OptDef; 2] = [opt("--id", ch('i'), Req::String), opt("--name", ch('n'), Req::String)];

/// RTGetOptPrintError.
fn print_error(e: &GetOptError) -> CliError {
    let msg = match e {
        GetOptError::UnknownOption { arg, .. } => format!("Unknown option: '{arg}'"),
        GetOptError::InvalidArgumentFormat { def: Some(d), .. } => {
            format!("The value given '{}' has an invalid format.", d.long)
        }
        other => match other.def() {
            Some(d) => format!("{}: {}\n", d.long, other.status_text()),
            None => format!("{}\n", other.status_text()),
        },
    };
    error_exit(ExitCode::Syntax, msg)
}

fn print_unhandled(o: &Opt) -> CliError {
    let c = o.id;
    let msg = if (0x21..0x7f).contains(&c) {
        format!("Unhandled option: -{}", c as u8 as char)
    } else {
        format!("Unhandled option: {c} ({c:#x})")
    };
    error_exit(ExitCode::Syntax, msg)
}

enum SpecOutcome {
    Taken,
    Help,
    NotMine,
}

/// checkMachineSpecArgument.
fn check_spec(spec: &mut Option<MachineSpec>, n: &Next) -> Result<SpecOutcome, CliError> {
    let new = match n {
        Next::Opt(o) if o.id == ch('i') => {
            let id = val(o);
            if spec.is_some() {
                return Err(only_one());
            }
            if Uuid::parse(&id).is_none() {
                return Err(error_exit(ExitCode::Syntax, format!("not a valid uuid: {id}")));
            }
            MachineSpec::Id(id)
        }
        Next::Opt(o) if o.id == ch('n') => MachineSpec::Name(val(o)),
        Next::NonOption(s) => MachineSpec::Guess(s.clone()),
        Next::Opt(o) if o.id == ID_HELP_CH => return Ok(SpecOutcome::Help),
        _ => return Ok(SpecOutcome::NotMine),
    };
    if spec.is_some() {
        return Err(only_one());
    }
    *spec = Some(new);
    Ok(SpecOutcome::Taken)
}

fn only_one() -> CliError {
    error_exit(ExitCode::Syntax, "only one machine can be specified")
}

/// getMachineBySpec's argument checks.
fn require_spec(spec: &Option<MachineSpec>) -> Result<MachineSpec, CliError> {
    match spec {
        None => Err(failure("machine not specified")),
        Some(MachineSpec::Id(s) | MachineSpec::Name(s) | MachineSpec::Guess(s)) if s.is_empty() => {
            Err(failure("machine name is empty"))
        }
        Some(s) => Ok(s.clone()),
    }
}

fn machine_impl(ctx: &Ctx, args: &[String], first: usize) -> Result<CloudMachine, CliError> {
    const OPTS: &[OptDef] = &[
        opt("console-history", 1001, Req::Nothing),
        opt("consolehistory", 1001, Req::Nothing),
        opt("info", 1002, Req::Nothing),
        opt("list", 1003, Req::Nothing),
        opt("powerdown", 1004, Req::Nothing),
        opt("reboot", 1005, Req::Nothing),
        opt("reset", 1006, Req::Nothing),
        opt("shutdown", 1007, Req::Nothing),
        opt("start", 1008, Req::Nothing),
        opt("terminate", 1009, Req::Nothing),
        MACHINE_SPEC[0],
        MACHINE_SPEC[1],
        MACHINE_HELP[0],
        MACHINE_HELP[1],
        MACHINE_HELP[2],
        MACHINE_HELP[3],
    ];
    let mut g = GetOpt::new(args, OPTS, first, INIT_NO_STD_OPTS);
    let mut spec = None;
    loop {
        let n = match g.next() {
            Ok(Next::End) => {
                return Err(error_exit(
                    ExitCode::Syntax,
                    "cloud machine: command required\nTry '--help' for more information.",
                ));
            }
            Ok(Next::NonOption(s)) => return Err(error_exit(ExitCode::Syntax, format!("Invalid sub-command: {s}"))),
            Ok(n) => n,
            Err(e) => return Err(print_error(&e)),
        };
        match check_spec(&mut spec, &n)? {
            SpecOutcome::Taken => continue,
            SpecOutcome::Help => return Err(ctx.full_help()),
            SpecOutcome::NotMine => {}
        }
        let Next::Opt(o) = n else { unreachable!("non-options handled above") };
        let next = g.next_index();
        let simple = |action| machine_simple(ctx, args, next, spec.clone(), action);
        return match o.id {
            1001 => simple(MachineAction::ConsoleHistory),
            1002 => machine_info(ctx, args, next, &mut spec),
            1003 => machine_list(ctx, args, next, &spec),
            1004 => simple(MachineAction::Powerdown),
            1005 => simple(MachineAction::Reboot),
            1006 => simple(MachineAction::Reset),
            1007 => simple(MachineAction::Shutdown),
            1008 => simple(MachineAction::Start),
            _ => simple(MachineAction::Terminate),
        };
    }
}

/// getMachineFromArgs.
fn machine_simple(
    ctx: &Ctx,
    args: &[String],
    first: usize,
    mut spec: Option<MachineSpec>,
    action: MachineAction,
) -> Result<CloudMachine, CliError> {
    const OPTS: &[OptDef] =
        &[MACHINE_SPEC[0], MACHINE_SPEC[1], MACHINE_HELP[0], MACHINE_HELP[1], MACHINE_HELP[2], MACHINE_HELP[3]];
    let mut g = GetOpt::new(args, OPTS, first, INIT_NO_STD_OPTS);
    loop {
        let n = match g.next() {
            Ok(Next::End) => break,
            Ok(n) => n,
            Err(e) => return Err(print_error(&e)),
        };
        match check_spec(&mut spec, &n)? {
            SpecOutcome::Taken => {}
            SpecOutcome::Help => return Err(ctx.full_help()),
            SpecOutcome::NotMine => match n {
                Next::Opt(o) => return Err(print_unhandled(&o)),
                _ => unreachable!("non-options are machine specs"),
            },
        }
    }
    let spec = require_spec(&spec)?;
    Ok(CloudMachine { spec: Some(spec), action })
}

fn machine_info(
    ctx: &Ctx,
    args: &[String],
    first: usize,
    spec: &mut Option<MachineSpec>,
) -> Result<CloudMachine, CliError> {
    const OPTS: &[OptDef] = &[
        opt("--details", 1001, Req::Nothing),
        MACHINE_SPEC[0],
        MACHINE_SPEC[1],
        MACHINE_HELP[0],
        MACHINE_HELP[1],
        MACHINE_HELP[2],
        MACHINE_HELP[3],
    ];
    let mut g = GetOpt::new(args, OPTS, first, INIT_NO_STD_OPTS);
    let mut details = false;
    loop {
        let n = match g.next() {
            Ok(Next::End) => break,
            Ok(n) => n,
            Err(e) => return Err(print_error(&e)),
        };
        match check_spec(spec, &n)? {
            SpecOutcome::Taken => {}
            SpecOutcome::Help => return Err(ctx.full_help()),
            SpecOutcome::NotMine => match n {
                Next::Opt(o) if o.id == 1001 => details = true,
                Next::Opt(o) => return Err(print_unhandled(&o)),
                _ => unreachable!("non-options are machine specs"),
            },
        }
    }
    let s = require_spec(spec)?;
    Ok(CloudMachine { spec: Some(s), action: MachineAction::Info { details } })
}

fn machine_list(ctx: &Ctx, args: &[String], first: usize, spec: &Option<MachineSpec>) -> Result<CloudMachine, CliError> {
    const OPTS: &[OptDef] = &[
        opt("--long", ch('l'), Req::Nothing),
        opt("--sort", ch('s'), Req::Nothing),
        MACHINE_HELP[0],
        MACHINE_HELP[1],
        MACHINE_HELP[2],
        MACHINE_HELP[3],
    ];
    if spec.is_some() {
        return Err(error_exit(ExitCode::Syntax, "cloud machine list: unexpected machine argument"));
    }
    let mut g = GetOpt::new(args, OPTS, first, INIT_NO_STD_OPTS);
    let (mut long, mut sort_by_name) = (false, false);
    loop {
        match g.next() {
            Ok(Next::End) => break,
            Ok(Next::NonOption(s)) => return Err(error_exit(ExitCode::Syntax, format!("Invalid sub-command: {s}"))),
            Ok(Next::Opt(o)) => match char::from_u32(o.id as u32).unwrap_or('\0') {
                'l' => long = true,
                's' => sort_by_name = true,
                'h' => return Err(ctx.full_help()),
                _ => return Err(print_unhandled(&o)),
            },
            Err(e) => return Err(print_error(&e)),
        }
    }
    Ok(CloudMachine { spec: None, action: MachineAction::List { long, sort_by_name } })
}
