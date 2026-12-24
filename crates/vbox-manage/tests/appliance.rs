// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Parser tests for import, export, signova, cloud, cloudprofile and
//! internalcommands.

use std::collections::BTreeSet;

use vbox_manage::cmd::appliance::*;
use vbox_manage::error::{format_error, logo_text};
use vbox_manage::help::{self, HelpCmd, SCOPE_GLOBAL};
use vbox_manage::{CliError, Command, RenderCtx};

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn ok(a: &[&str]) -> Command {
    match vbox_manage::parse(&argv(a)) {
        Ok(i) => i.command,
        Err(e) => panic!("{a:?} failed: {}", e.render_plain()),
    }
}

fn fail(a: &[&str]) -> (i32, String, String) {
    match vbox_manage::parse(&argv(a)) {
        Ok(i) => panic!("{a:?} parsed: {:?}", i.command),
        Err(e) => render(&e),
    }
}

fn render(e: &CliError) -> (i32, String, String) {
    let r = e.render(&mut RenderCtx::default());
    (e.code.code(), r.stdout, r.stderr)
}

/// errorSyntax output.
fn syntax(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, lines) = help::usage(cmd, scope, help::DEFAULT_WIDTH);
    let mut s = format!("{}{}\n{u}", logo_text(), format_error(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&format_error(msg));
    }
    s
}

/// errorGetOpt failure output.
fn getopt(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, lines) = help::usage(cmd, scope, help::DEFAULT_WIDTH);
    let mut s = format!("{}{}{u}", logo_text(), format_error(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&format_error(msg));
    }
    s
}

fn import(a: &[&str]) -> Import {
    let mut v = vec!["import"];
    v.extend_from_slice(a);
    match ok(&v) {
        Command::Import(i) => i,
        c => panic!("{c:?}"),
    }
}

fn export(a: &[&str]) -> Export {
    let mut v = vec!["export"];
    v.extend_from_slice(a);
    match ok(&v) {
        Command::Export(e) => e,
        c => panic!("{c:?}"),
    }
}

fn cloud(a: &[&str]) -> Cloud {
    let mut v = vec!["cloud"];
    v.extend_from_slice(a);
    match ok(&v) {
        Command::Cloud(c) => c,
        c => panic!("{c:?}"),
    }
}

fn cloudcmd(a: &[&str]) -> CloudCommand {
    let mut v = vec!["--provider", "OCI", "--profile", "p"];
    v.extend_from_slice(a);
    cloud(&v).command
}

fn internal(a: &[&str]) -> InternalCommands {
    let mut v = vec!["internalcommands"];
    v.extend_from_slice(a);
    match ok(&v) {
        Command::InternalCommands(i) => i,
        c => panic!("{c:?}"),
    }
}

fn s(x: &str) -> Option<String> {
    Some(x.to_string())
}

const INTERNAL_USAGE: &str = r#"Usage: VBoxManage internalcommands <command> [command arguments]

Commands:

  loadmap <vmname|uuid> <symfile> <address> [module] [subtrahend] [segment]
      This will instruct DBGF to load the given map file
      during initialization.  (See also loadmap in the debugger.)

  loadsyms <vmname|uuid> <symfile> [delta] [module] [module address]
      This will instruct DBGF to load the given symbol file
      during initialization.

  sethduuid <filepath> [<uuid>]
       Assigns a new UUID to the given image file. This way, multiple copies
       of a container can be registered.

  sethdparentuuid <filepath> <uuid>
       Assigns a new parent UUID to the given image file.

  dumphdinfo <filepath>
       Prints information about the image at the given location.

  listpartitions -rawdisk <diskname>
       Lists all partitions on <diskname>.

  createrawvmdk --filename <filename> --rawdisk <diskname>
                [--partitions <list of partition numbers> [--mbr <filename>] ]
                [--relative]
       Creates a new VMDK image which gives direct access to a physical hard
       disk on the host. The entire disk can be presented to the guest or
       just specific partitions specified using the --partitions parameter.
       If access to individual partitions is granted, then the --mbr parameter
       can be used to specify an alternative Master Boot Record (MBR) (note
       that the partitioning information in the MBR file is ignored). The
       format of the diskname argument for the --rawdisk parameter varies by
       platform but can be determined using the command:
         VBoxManage list hostdrives
       The output lists the available drives and their partitions along with
       their partition types and sizes.
       On Linux, FreeBSD, and Windows hosts the --relative parameter creates a
       VMDK image file which references the specified individual partitions
       directly instead of referencing the partitions by their offset from
       the start of the physical disk.

       Nota Bene: The 'createrawvdk' subcommand is deprecated. The equivalent
       functionality is available using the 'VBoxManage createmedium' command
       and should be used instead. See 'VBoxManage help createmedium' for
       details.

  renamevmdk -from <filename> -to <filename>
       Renames an existing VMDK image, including the base file and all its extents.

  converttoraw [-format <fileformat>] <filename> <outputfile>
       Convert image to raw, writing to file.

  converthd [-srcformat VDI|VMDK|VHD|RAW]
            [-dstformat VDI|VMDK|VHD|RAW]
            <inputfile> <outputfile>
       converts hard disk images between formats

  repairhd [-dry-run]
           [-format VDI|VMDK|VHD|...]
           <filename>
       Tries to repair corrupted disk images

  debuglog <vmname|uuid> [--enable|--disable] [--flags todo]
           [--groups todo] [--destinations todo]
       Controls debug logging.

  passwordhash <password>
       Generates a password hash.

  gueststats <vmname|uuid> [--interval <seconds>]
       Obtains and prints internal guest statistics.
       Sets the update interval if specified.

WARNING: This is a development tool and should only be used to analyse
         problems. It is completely unsupported and will change in
         incompatible ways without warning.
"#;

// ---- import ----

#[test]
fn import_vagrant_vsys_unit_disk() {
    let i = import(&["/x/box.ovf", "--vsys", "0", "--vmname", "vm_1", "--vsys", "0", "--unit", "10", "--disk", "/x/disk.vmdk"]);
    assert_eq!(i.ovf, "/x/box.ovf");
    assert_eq!(i.source, "/x/box.ovf");
    assert!(!i.cloud && !i.dry_run && !i.source_is_url());
    let v = &i.vsys[&0];
    assert_eq!(v.vmname, s("vm_1"));
    assert_eq!(v.units[&10].disk, s("/x/disk.vmdk"));
    assert_eq!(i.vsys.len(), 1);
}

#[test]
fn import_dry_run_spellings() {
    for f in ["-n", "--dry-run", "-dry-run", "--dryrun", "-dryrun"] {
        let i = import(&[f, "/x/box.ovf"]);
        assert!(i.dry_run, "{f}");
        assert_eq!(i.ovf, "/x/box.ovf");
    }
}

#[test]
fn import_options_list() {
    assert_eq!(import(&["box.ovf", "--options", "keepallmacs"]).options, vec![ImportOption::KeepAllMacs]);
    assert_eq!(
        import(&["box.ovf", "--options", "keepallmacs,keepnatmacs,importtovdi,KeepExtraData"]).options,
        vec![ImportOption::KeepAllMacs, ImportOption::KeepNatMacs, ImportOption::ImportToVdi, ImportOption::KeepExtraData]
    );
    assert_eq!(import(&["box.ovf", "--options", "keep,,import"]).options, vec![ImportOption::KeepAllMacs, ImportOption::ImportToVdi]);
    assert!(import(&["box.ovf", "--options", ""]).options.is_empty());
}

#[test]
fn import_vmname_cpus_memory_eula() {
    let i = import(&["box.ova", "--vsys", "0", "--vmname", "n", "--cpus", "2", "--memory", "1024", "--eula", "accept"]);
    let v = &i.vsys[&0];
    assert_eq!((v.vmname.clone(), v.cpus, v.memory, v.eula), (s("n"), Some(2), Some(1024), Some(Eula::Accept)));
    assert_eq!(import(&["b", "--vsys", "0", "--eula", "show", "--memory", "0x10"]).vsys[&0].eula, Some(Eula::Show));
    assert_eq!(import(&["b", "--vsys", "0", "--memory", "0x10"]).vsys[&0].memory, Some(16));
}

#[test]
fn import_unit_ignore() {
    let i = import(&["box.ovf", "--vsys", "0", "--unit", "5", "--ignore"]);
    assert_eq!(i.ignored[&0], BTreeSet::from([5]));
    assert!(i.vsys.is_empty());
}

#[test]
fn import_all_vsys_options_and_legacy() {
    let i = import(&[
        "-vsys", "1", "-ostype", "Linux_64", "-vmname", "a", "--settingsfile", "/s.vbox", "--basefolder", "/b",
        "--group", "/g", "--description", "d", "-unit", "3", "--scsitype", "1", "--controller", "2", "--port", "1",
        "-unit", "4", "-type", "0", "-detailed-progress", "x.ovf",
    ]);
    let v = &i.vsys[&1];
    assert_eq!(v.ostype, s("Linux_64"));
    assert_eq!(v.settingsfile, s("/s.vbox"));
    assert_eq!(v.basefolder, s("/b"));
    assert_eq!(v.group, s("/g"));
    assert_eq!(v.description, s("d"));
    assert_eq!(v.units[&3].scsitype, Some(1));
    assert_eq!(v.units[&3].controller, s("2"));
    assert_eq!(v.units[&3].port, s("1"));
    assert_eq!(v.units[&4].scsitype, Some(0));
    assert!(i.detailed_progress);
    assert_eq!(i.ovf, "x.ovf");
}

#[test]
fn import_cloud() {
    let i = import(&["OCI://", "--cloud", "--vmname", "v", "--cloudprofile", "p", "--cloudinstanceid", "id1", "--cloudbucket", "b"]);
    assert!(i.cloud);
    assert_eq!(i.source, "OCI://p/id1");
    assert!(i.source_is_url());
    assert_eq!(i.vsys[&0].cloudbucket, s("b"));
    assert_eq!(i.vsys[&0].vmname, s("v"));
}

#[test]
fn import_errors() {
    let ctx = (HelpCmd::Import, SCOPE_GLOBAL);
    let cases: &[(&[&str], &str)] = &[
        (&["import", "box.ovf", "--vmname", "x"], "Option \"--vmname\" requires preceding --vsys or --cloud option."),
        (&["import", "box.ovf", "-vmname", "x"], "Option \"-vmname\" requires preceding --vsys or --cloud option."),
        (&["import", "box.ovf", "--cloud", "--settingsfile", "x"], "Option \"--settingsfile\" requires preceding --vsys option."),
        (&["import", "box.ovf", "--vsys", "0", "--ignore"], "Option \"--ignore\" requires preceding --unit option."),
        (&["import", "box.ovf", "--disk", "x"], "Option \"--disk\" requires preceding --vsys option."),
        (&["import", "box.ovf", "--vsys", "0", "--cloudprofile", "p"], "Option \"--cloudprofile\" requires preceding --cloud option."),
        (&["import", "box.ovf", "--vsys", "0", "--cloud"], "Option \"--cloud\" can't be used together with \"--vsys\" option."),
        (&["import", "box.ovf", "--cloud", "--vsys", "0"], "Option \"--vsys\" can't be used together with \"--cloud\" option."),
        (&["import", "box.ovf", "--vsys", "4294967295"], "Value of option \"--vsys\" is out of range."),
        (&["import", "--vsys", "0"], "Not enough arguments for \"import\" command."),
        (&["import", "a.ovf", "b.ovf"], "Invalid parameter 'b.ovf'"),
        (&["import", "a.ovf", "--bogus"], "unknown option: --bogus\n"),
        (&["import", "a.ovf", "--help"], "unknown option: --help\n"),
        (&["import", "a.ovf", "--vsys"], "--vsys: RTGetOpt: Command line option needs argument."),
        (&["import", "a.ovf", "--vsys", "abc"], "--vsys: RTGetOpt: Command line option has argument with bad format."),
        (&["import", "a.ovf", "--vsys", "0", "--eula", "maybe"], "Argument to --eula must be either \"show\" or \"accept\"."),
        (&["import", "a.ovf", "--vsys", "0", "--cpus", "0"], "Argument to --cpus option must be a number greater than 0 and less than 65."),
        (&["import", "a.ovf", "--vsys", "0", "--cpus", "65"], "Argument to --cpus option must be a number greater than 0 and less than 65."),
        (&["import", "a.ovf", "--vsys", "0", "--memory", "-1"], "Argument to --memory option must be a non-negative number."),
        (&["import", "OCI://", "--cloud", "--cloudprofile", "p"], "Not enough arguments for import from the Cloud."),
    ];
    for (a, msg) in cases {
        let (code, out, err) = fail(a);
        assert_eq!((code, out.as_str()), (2, ""), "{a:?}");
        assert_eq!(err, syntax(ctx.0, ctx.1, msg), "{a:?}");
    }
    let (code, _, err) = fail(&["import", "a.ovf", "--options", "keepall,bogus"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Invalid import options 'keepall,bogus'\n"));
}

// ---- export ----

#[test]
fn export_basic() {
    let e = export(&["vm", "--output", "/x/out.ovf"]);
    assert_eq!(e.machines, vec!["vm"]);
    assert_eq!(e.output, "/x/out.ovf");
    assert_eq!(e.format, OvfFormat::Ovf10);
    assert_eq!(e.format.as_str(), "ovf-1.0");
    assert!(!e.manifest && !e.cloud && e.options.is_empty() && e.vsys.is_empty());
}

#[test]
fn export_vsys_metadata() {
    let e = export(&["vm", "--output", "out.ova", "--manifest", "--vsys", "0", "--product", "P", "--description", "D", "--version", "1"]);
    assert!(e.manifest);
    let v = &e.vsys[&0];
    assert_eq!((v.product.clone(), v.description.clone(), v.version.clone()), (s("P"), s("D"), s("1")));
    let e = export(&[
        "a", "b", "-o", "x.ovf", "--vsys", "1", "--vmname", "n", "--producturl", "u", "--vendor", "V", "--vendorurl", "vu",
        "--eula", "e", "--eulafile", "f",
    ]);
    assert_eq!(e.machines, vec!["a", "b"]);
    let v = &e.vsys[&1];
    assert_eq!(
        (v.vmname.clone(), v.producturl.clone(), v.vendor.clone(), v.vendorurl.clone(), v.eula.clone(), v.eulafile.clone()),
        (s("n"), s("u"), s("V"), s("vu"), s("e"), s("f"))
    );
}

#[test]
fn export_formats_and_options() {
    let e = export(&["vm", "-o", "out.ovf", "--ovf20", "--options", "nomacs"]);
    assert_eq!((e.format, e.options.clone()), (OvfFormat::Ovf20, vec![ExportOption::StripAllMacs]));
    assert_eq!(export(&["vm", "-o", "o", "--legacy09"]).format, OvfFormat::Ovf09);
    assert_eq!(export(&["vm", "-o", "o", "--ovf09"]).format.as_str(), "ovf-0.9");
    assert_eq!(export(&["vm", "-o", "o", "--ovf20", "--ovf10"]).format, OvfFormat::Ovf10);
    assert_eq!(export(&["vm", "-o", "o", "--opc10"]).format.as_str(), "opc-1.0");
    assert_eq!(
        export(&["vm", "-o", "o", "--options", "manifest,iso,nomacs,nomacsbutnat,CreateManifest,StripAllNonNATMACs"]).options,
        vec![
            ExportOption::CreateManifest,
            ExportOption::ExportDvdImages,
            ExportOption::StripAllMacs,
            ExportOption::StripAllNonNatMacs,
            ExportOption::CreateManifest,
            ExportOption::StripAllNonNatMacs,
        ]
    );
}

#[test]
fn export_cloud() {
    let e = export(&["vm", "--output", "OCI://", "--cloud", "0", "--vmname", "n", "--cloudprofile", "p", "--cloudshape", "VM.Standard", "--cloudbucket", "b", "--cloudlaunchinstance", "true", "--cloudinitscriptpath", "/i.sh", "--cloudprivateip", "10.0.0.2"]);
    assert!(e.cloud && e.output_is_url());
    let v = &e.vsys[&0];
    assert_eq!(v.cloudprofile, s("p"));
    assert_eq!(v.cloudshape, s("VM.Standard"));
    assert_eq!(v.cloudbucket, s("b"));
    assert_eq!(v.cloudlaunchinstance, s("true"));
    assert_eq!(v.cloudinitscriptpath, s("/i.sh"));
    assert_eq!(v.cloudprivateip, s("10.0.0.2"));
    assert_eq!(v.vmname, s("n"));
}

#[test]
fn export_errors() {
    let cases: &[(&[&str], &str)] = &[
        (&["export", "vm"], "Missing --output argument with export command."),
        (&["export", "--output", "x.ovf"], "At least one machine must be specified with the export command."),
        (&["export", "vm", "-o", "a", "-o", "b"], "You can only specify --output once."),
        (&["export", "vm", "-o", "x", "--product", "P"], "Option \"--product\" requires preceding --vsys option."),
        (&["export", "vm", "-o", "x", "--vmname", "P"], "Option \"--vmname\" requires preceding --vsys or --cloud option."),
        (&["export", "vm", "-o", "x", "--cloudshape", "s"], "Option \"--cloudshape\" requires preceding --cloud option."),
        (&["export", "vm", "-o", "x", "--vsys", "0", "--cloud", "0"], "Option \"--cloud\" can't be used together with \"--vsys\" option."),
        (&["export", "vm", "-o", "x", "--vsys", "1", "--product", "P"], "Invalid index 1 with -vsys option; you specified only 1 virtual system(s)."),
        (&["export", "vm", "-o", "x", "--iso"], "unknown option: --iso"),
        (&["export", "vm", "-o"], "--output: RTGetOpt: Command line option needs argument."),
    ];
    for (a, msg) in cases {
        let (code, out, err) = fail(a);
        assert_eq!((code, out.as_str()), (2, ""), "{a:?}");
        assert_eq!(err, syntax(HelpCmd::Export, SCOPE_GLOBAL, msg), "{a:?}");
    }
    let (code, _, err) = fail(&["export", "vm", "-o", "x", "--options", "nomac,zip"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Invalid export options 'nomac,zip'\n"));
}

// ---- signova ----

#[test]
fn signova_basic() {
    let Command::SignOva(s1) = ok(&["signova", "out.ova", "--certificate", "c.pem", "--private-key", "k.pem"]) else { panic!() };
    assert_eq!(
        s1,
        SignOva {
            ova: "out.ova".into(),
            certificate: "c.pem".into(),
            private_key: "k.pem".into(),
            passwords: vec![],
            digest: None,
            pkcs7: true,
            intermediate_certs: vec![],
            force: false,
            verbosity: 1,
            dry_run: false,
        }
    );
}

#[test]
fn signova_all_options() {
    let Command::SignOva(x) = ok(&[
        "signova", "--certificate=c", "--private-key", "k", "out.ova", "--digest-type", "SHA-256", "--no-pkcs7",
        "--private-key-password", "pw", "--private-key-password-file", "pf", "--force", "--verbose", "-v", "--dry-run",
    ]) else {
        panic!()
    };
    assert_eq!(x.digest, Some(DigestType::Sha256));
    assert!(!x.pkcs7 && x.force && x.dry_run);
    assert_eq!(x.verbosity, 3);
    assert_eq!(x.passwords, vec![PasswordSource::Password("pw".into()), PasswordSource::File("pf".into())]);
    let Command::SignOva(x) = ok(&["signova", "o", "-c", "c", "-k", "k", "--no-cms", "--intermediate-cert-file", "i.pem", "--quiet", "-d", "sha1"]) else {
        panic!()
    };
    assert!(x.pkcs7);
    assert_eq!((x.verbosity, x.digest, x.intermediate_certs.clone()), (0, Some(DigestType::Sha1), vec!["i.pem".to_string()]));
}

#[test]
fn signova_errors() {
    let (code, out, err) = fail(&["signova", "out.ova", "--private-key", "k"]);
    assert_eq!((code, out.as_str(), err.as_str()), (2, "", "VBoxManage: error: No signing certificate (--certificate=<file>) was specified!\n"));
    let (code, _, err) = fail(&["signova", "--certificate", "c"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: No OVA file was specified!\n"));
    let (code, _, err) = fail(&["signova", "o", "--certificate", "c"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: No signing private key (--private-key=<file>) was specified!\n"));
    let (code, _, err) = fail(&["signova", "o", "-c", "c", "-k", "k", "--digest-type", "md5"]);
    assert_eq!((code, err.as_str()), (1, "VBoxManage: error: Unknown digest type: md5\n"));
    let (code, _, err) = fail(&["signova", "o", "p"]);
    assert_eq!((code, err), (2, getopt(HelpCmd::Signova, SCOPE_GLOBAL, "Invalid parameter 'p'")));
    let (code, _, err) = fail(&["signova", "o", "--bogus"]);
    assert_eq!((code, err), (2, getopt(HelpCmd::Signova, SCOPE_GLOBAL, "Unknown option: --bogus")));
    let (code, out, err) = fail(&["signova", "--help"]);
    assert_eq!((code, out, err.as_str()), (0, help::full_help(HelpCmd::Signova, SCOPE_GLOBAL, 80), ""));
}

// ---- cloudprofile ----

#[test]
fn cloudprofile_subcommands() {
    let Command::CloudProfile(p) = ok(&["cloudprofile", "--provider", "OCI", "--profile", "p", "show"]) else { panic!() };
    assert_eq!(p, CloudProfile { provider: "OCI".into(), profile: "p".into(), action: CloudProfileAction::Show });
    let Command::CloudProfile(p) = ok(&["cloudprofile", "--provider", "OCI", "--profile", "p", "delete", "ignored"]) else { panic!() };
    assert_eq!(p.action, CloudProfileAction::Delete);
    let Command::CloudProfile(p) = ok(&[
        "cloudprofile", "--provider", "OCI", "--profile", "p", "add", "--clouduser", "u", "--fingerprint", "f", "--keyfile", "k",
        "--passphrase", "pp", "--tenancy", "t", "--compartment", "c", "--region", "r",
    ]) else {
        panic!()
    };
    let CloudProfileAction::Add(props) = p.action else { panic!() };
    let keys: Vec<_> = props.iter().map(|(k, v)| (k.key(), v.as_str())).collect();
    assert_eq!(
        keys,
        vec![("user", "u"), ("fingerprint", "f"), ("key_file", "k"), ("pass_phrase", "pp"), ("tenancy", "t"), ("compartment", "c"), ("region", "r")]
    );
    let Command::CloudProfile(p) = ok(&["cloudprofile", "--provider=OCI", "--profile=p", "update", "--region", "r2"]) else { panic!() };
    assert_eq!(p.action, CloudProfileAction::Update(vec![(ProfileProperty::Region, "r2".into())]));
}

#[test]
fn cloudprofile_errors() {
    use vbox_manage::help::*;
    let (code, _, err) = fail(&["cloudprofile", "show"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloudprofile, HELP_SCOPE_CLOUDPROFILE_SHOW, "Parameter --provider is required")));
    let (code, _, err) = fail(&["cloudprofile", "--provider", "OCI", "add", "--region", "r"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloudprofile, HELP_SCOPE_CLOUDPROFILE_ADD, "Parameter --profile is required")));
    let (code, _, err) = fail(&["cloudprofile", "--provider", "OCI", "--profile", "p", "update", "--bogus"]);
    assert_eq!((code, err), (2, getopt(HelpCmd::Cloudprofile, HELP_SCOPE_CLOUDPROFILE_UPDATE, "Unknown option: --bogus")));
    let (code, _, err) = fail(&["cloudprofile", "--provider", "OCI", "bogus"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloudprofile, SCOPE_GLOBAL, "Unknown subcommand: bogus")));
    let (code, _, err) = fail(&["cloudprofile", "--provider", "OCI", "--profile", "p"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloudprofile, SCOPE_GLOBAL, "No subcommand specified")));
    let (code, out, _) = fail(&["cloudprofile", "--help"]);
    assert_eq!((code, out), (0, help::full_help(HelpCmd::Cloudprofile, SCOPE_GLOBAL, 80)));
}

// ---- cloud ----

#[test]
fn cloud_list() {
    assert_eq!(cloudcmd(&["list", "instances"]), CloudCommand::ListInstances { compartment_id: String::new(), states: vec![] });
    let c = cloud(&["--provider", "OCI", "--profile", "p", "list", "instances", "--state", "running", "--state", "PAUSED", "--compartment-id", "c"]);
    assert_eq!((c.provider, c.profile), (s("OCI"), s("p")));
    assert_eq!(
        c.command,
        CloudCommand::ListInstances { compartment_id: "c".into(), states: vec![CloudMachineState::Running, CloudMachineState::Stopped] }
    );
    assert_eq!(
        cloudcmd(&["list", "images", "--state", "available"]),
        CloudCommand::ListImages { compartment_id: String::new(), states: vec![CloudImageState::Available] }
    );
    assert_eq!(
        cloudcmd(&["list", "vnicattachments", "--compartment-id", "c", "--filter", "instanceId=i"]),
        CloudCommand::ListVnicAttachments {
            compartment_id: "c".into(),
            filter_list: "instanceId=i,".into(),
            parameters: vec!["compartmentId=c".into(), "instanceId=i".into()],
        }
    );
    for w in ["machines", "vms"] {
        assert_eq!(
            cloud(&["list", w, "--long"]).command,
            CloudCommand::Machine(CloudMachine { spec: None, action: MachineAction::List { long: true, sort_by_name: false } })
        );
    }
}

#[test]
fn cloud_list_errors() {
    use vbox_manage::help::*;
    let (code, out, err) = fail(&["cloud", "list", "instances"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(err, syntax(HelpCmd::Cloud, HELP_SCOPE_CLOUD_LIST_INSTANCES, "Parameter --provider is required"));
    let (code, out, _) = fail(&["cloud", "--provider", "OCI", "list", "vnicattachments", "--filter", "a=b"]);
    assert_eq!((code, out.as_str()), (1, "Filters: 'a=b,' \n"));
    let (code, out, _) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "list"]);
    assert_eq!(code, 0);
    assert_eq!(out, format!("Empty command parameter list, show help.\n{}", help::full_help(HelpCmd::Cloud, SCOPE_GLOBAL, 80)));
    let (code, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "list", "instances", "--state", "bogus"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Unknown cloud instance state \"bogus\"\n"));
    let (code, _, err) = fail(&["cloud", "list", "images", "--state", "bogus"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Unknown cloud image state \"bogus\"\n"));
    let (code, _, err) = fail(&["cloud", "list", "subnets"]);
    assert_eq!((code, err), (2, getopt(HelpCmd::Cloud, SCOPE_GLOBAL, "Invalid option case 1006")));
    let (code, out, _) = fail(&["cloud", "list", "instances", "help"]);
    assert_eq!((code, out), (0, help::full_help(HelpCmd::Cloud, HELP_SCOPE_CLOUD_LIST_INSTANCES, 80)));
    let (code, _, err) = fail(&["cloud", "list", "instances", "extra"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloud, HELP_SCOPE_CLOUD_LIST_INSTANCES, "Unknown subcommand: extra")));
}

#[test]
fn cloud_top_level_errors() {
    let (code, _, err) = fail(&["cloud", "bogus"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloud, SCOPE_GLOBAL, "Unknown subcommand: bogus")));
    let (code, _, err) = fail(&["cloud", "--provider", "OCI"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloud, SCOPE_GLOBAL, "No subcommand specified")));
    let (code, _, err) = fail(&["cloud", "object"]);
    assert_eq!((code, err), (2, getopt(HelpCmd::Cloud, SCOPE_GLOBAL, "Invalid option case 1006")));
    let (code, out, _) = fail(&["cloud", "--help"]);
    assert_eq!((code, out), (0, help::full_help(HelpCmd::Cloud, SCOPE_GLOBAL, 80)));
}

#[test]
fn cloud_instance() {
    let c = cloudcmd(&[
        "instance", "create", "--image-id", "img", "--display-name", "n", "--shape", "VM", "--shape-cpus", "2", "--shape-memory", "16",
        "--launch", "TRUE", "--launch", "maybe", "--public-ssh-key", "ssh-rsa A", "--subnet", "sn", "--publicip", "true",
    ]);
    let CloudCommand::InstanceCreate(ic) = c else { panic!("{c:?}") };
    use InstanceDescription as D;
    assert_eq!(
        ic.descriptions,
        vec![
            D::ImageId("img".into()),
            D::DisplayName("n".into()),
            D::Shape("VM".into()),
            D::ShapeCpus(2),
            D::ShapeMemory(16),
            D::LaunchInstance("TRUE".into()),
            D::PublicSshKey("ssh-rsa A".into()),
            D::Subnet("sn".into()),
            D::PublicIp("true".into()),
        ]
    );
    assert_eq!((ic.image_id.as_str(), ic.display_name.as_str(), ic.boot_volume_id.as_str()), ("img", "n", ""));
    assert_eq!(cloudcmd(&["instance", "info", "--id", "i1"]), CloudCommand::InstanceInfo { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "start", "--id", "i1"]), CloudCommand::InstanceStart { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "pause", "--id", "i1"]), CloudCommand::InstancePause { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "terminate", "--id=i1"]), CloudCommand::InstanceTerminate { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "reset", "--id", "i1"]), CloudCommand::InstanceReset { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "metriclist", "--id", "i1"]), CloudCommand::InstanceMetricList { id: "i1".into() });
    assert_eq!(cloudcmd(&["instance", "update"]), CloudCommand::InstanceUpdate);
    assert_eq!(
        cloudcmd(&["instance", "clone", "--id", "i1", "--clone-name", "c"]),
        CloudCommand::InstanceClone { id: "i1".into(), clone_name: "c".into() }
    );
    assert_eq!(
        cloudcmd(&["instance", "metricdata", "--id", "i1", "--metric-name", "CpuUtilization", "--metric-points", "5"]),
        CloudCommand::InstanceMetricData { id: "i1".into(), metric_name: "CpuUtilization".into(), metric_points: 5 }
    );
    assert_eq!(
        cloudcmd(&["instance", "metricdata", "--id", "i1", "--metric-name", "m"]),
        CloudCommand::InstanceMetricData { id: "i1".into(), metric_name: "m".into(), metric_points: 1 }
    );
}

#[test]
fn cloud_instance_errors() {
    use vbox_manage::help::*;
    let (code, out, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "create", "--display-name", "n"]);
    assert_eq!(code, 2);
    assert_eq!(out, "Warning!!! Public SSH key doesn't present in the passed arguments...\n");
    assert_eq!(err, "VBoxManage: error: Missing parameter --image-id or --boot-volume-id. One of them must be presented.\n");
    let (_, out, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "create", "--image-id", "a", "--boot-volume-id", "b", "--public-ssh-key", "k"]);
    assert_eq!(out, "");
    assert_eq!(err, "VBoxManage: error: Parameters --image-id and --boot-volume-id are mutually exclusive. Only one of them must be presented.\n");
    let (code, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "info", "--id", "a", "--id", "b"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Duplicate parameter: --id\n"));
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "start", "--id", ""]);
    assert_eq!(err, "VBoxManage: error: Empty parameter: --id\n");
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "clone", "--clone-name", "x"]);
    assert_eq!(err, "VBoxManage: error: Missing parameter --id.\n");
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "instance", "metricdata", "--id", "x"]);
    assert_eq!(err, "VBoxManage: error: Missing parameter: --metric-name\n");
    let (code, out, _) = fail(&["cloud", "instance", "info"]);
    assert_eq!(code, 0);
    assert_eq!(out, format!("Empty command parameter list, show help.\n{}", help::full_help(HelpCmd::Cloud, HELP_SCOPE_CLOUD_INSTANCE_INFO, 80)));
    let (code, _, err) = fail(&["cloud", "instance", "terminate", "--id", "x"]);
    assert_eq!((code, err), (1, syntax(HelpCmd::Cloud, HELP_SCOPE_CLOUD_INSTANCE_TERMINATE, "Parameter --provider is required")));
    let (code, _, err) = fail(&["cloud", "instance", "bogus"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloud, SCOPE_GLOBAL, "Unknown subcommand: bogus")));
}

#[test]
fn cloud_image() {
    assert_eq!(
        cloudcmd(&["image", "create", "--instance-id", "i", "--display-name", "d", "--launch-mode", "NATIVE"]),
        CloudCommand::ImageCreate {
            parameters: vec!["instance-id=i".into(), "display-name=d".into(), "launch-mode=NATIVE".into()],
            compartment_id: String::new(),
            instance_id: "i".into(),
            display_name: "d".into(),
            object_name: String::new(),
            bucket_name: "NATIVE".into(),
        }
    );
    assert_eq!(cloudcmd(&["image", "info", "--id", "x"]), CloudCommand::ImageInfo { id: "x".into() });
    assert_eq!(cloudcmd(&["image", "delete", "--id", "x"]), CloudCommand::ImageDelete { id: "x".into() });
    assert_eq!(cloudcmd(&["image", "update"]), CloudCommand::ImageUpdate);
    assert_eq!(
        cloudcmd(&["image", "import", "--id", "x", "--bucket-name", "b", "--object-name", "o"]),
        CloudCommand::ImageImport { id: "x".into(), bucket_name: "b".into(), object_name: "o".into(), parameters: vec!["bucket-name=b".into(), "object-name=o".into()] }
    );
    assert_eq!(
        cloudcmd(&["image", "export", "--id", "x", "--bucket-name", "b", "--display-name", "d"]),
        CloudCommand::ImageExport { id: "x".into(), bucket_name: "b".into(), object_name: String::new(), display_name: "d".into(), launch_mode: String::new() }
    );
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "image", "export", "--id", "x"]);
    assert_eq!(err, "VBoxManage: error: Missing parameter: --bucket-name\n");
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "image", "create", "--instance-id", "i", "--object-name", "o"]);
    assert_eq!(err, "VBoxManage: error: Conflicting parameters: --instance-id and --object-name can't be used together. Choose one.\n");
}

#[test]
fn cloud_network() {
    assert_eq!(
        cloudcmd(&["network", "create", "--name", "n", "--network-id", "ocid", "--enable"]),
        CloudCommand::NetworkCreate { name: "n".into(), network_id: "ocid".into(), enable: true, disable: false }
    );
    assert_eq!(
        cloud(&["network", "update", "--name", "n", "--disable"]).command,
        CloudCommand::NetworkUpdate { name: "n".into(), network_id: String::new(), enable: false, disable: true }
    );
    assert_eq!(cloud(&["network", "info", "--name", "n"]).command, CloudCommand::NetworkInfo { name: "n".into() });
    assert_eq!(cloud(&["network", "delete", "--name", "n"]).command, CloudCommand::NetworkDelete { name: "n".into() });
    let c = cloudcmd(&["network", "setup", "--gateway-os-name", "ol", "--gateway-os-version", "8", "--gateway-shape", "s", "--tunnel-network-name", "t", "--tunnel-network-range", "10.0.0.0/16", "--compartment-id", "c"]);
    assert_eq!(
        c,
        CloudCommand::NetworkSetup {
            gateway_os_name: "ol".into(),
            gateway_os_version: "8".into(),
            gateway_shape: "s".into(),
            tunnel_network_name: "t".into(),
            tunnel_network_range: "10.0.0.0/16".into(),
            compartment_id: "c".into(),
        }
    );
    let (code, _, err) = fail(&["cloud", "network", "create", "--name", "n"]);
    assert_eq!((code, err), (1, syntax(HelpCmd::Cloud, SCOPE_GLOBAL, "Parameter --provider is required")));
    let (_, _, err) = fail(&["cloud", "--provider", "OCI", "--profile", "p", "network", "create", "--name", "n"]);
    assert_eq!(err, "VBoxManage: error: Missing --network-id parameter\n");
    let (_, _, err) = fail(&["cloud", "network", "info"]);
    assert_eq!(err, "VBoxManage: error: Missing --name parameter\n");
    let (code, _, err) = fail(&["cloud", "network"]);
    assert_eq!((code, err), (2, syntax(HelpCmd::Cloud, SCOPE_GLOBAL, "No subcommand specified")));
}

#[test]
fn cloud_machine() {
    let m = |spec: Option<MachineSpec>, action| CloudCommand::Machine(CloudMachine { spec, action });
    assert_eq!(cloud(&["machine", "start", "vm1"]).command, m(Some(MachineSpec::Guess("vm1".into())), MachineAction::Start));
    assert_eq!(
        cloud(&["machine", "--name", "foo", "info", "--details"]).command,
        m(Some(MachineSpec::Name("foo".into())), MachineAction::Info { details: true })
    );
    let id = "6b4f5f9c-0f0a-4f1e-9c3a-1c2d3e4f5a6b";
    assert_eq!(cloud(&["machine", "terminate", "--id", id]).command, m(Some(MachineSpec::Id(id.into())), MachineAction::Terminate));
    for (w, a) in [
        ("console-history", MachineAction::ConsoleHistory),
        ("consolehistory", MachineAction::ConsoleHistory),
        ("powerdown", MachineAction::Powerdown),
        ("reboot", MachineAction::Reboot),
        ("reset", MachineAction::Reset),
        ("shutdown", MachineAction::Shutdown),
    ] {
        assert_eq!(cloud(&["machine", w, "--name", "x"]).command, m(Some(MachineSpec::Name("x".into())), a));
    }
    assert_eq!(cloud(&["machine", "list", "--sort"]).command, m(None, MachineAction::List { long: false, sort_by_name: true }));
    assert_eq!(cloud(&["showvminfo", "x"]).command, m(Some(MachineSpec::Guess("x".into())), MachineAction::Info { details: false }));
}

#[test]
fn cloud_machine_errors() {
    let e = |a: &[&str]| {
        let mut v = vec!["cloud"];
        v.extend_from_slice(a);
        let (c, _, err) = fail(&v);
        (c, err)
    };
    assert_eq!(e(&["machine", "--id", "nope", "start"]), (2, "VBoxManage: error: not a valid uuid: nope\n".into()));
    assert_eq!(e(&["machine", "bogus"]), (2, "VBoxManage: error: Invalid sub-command: bogus\n".into()));
    assert_eq!(
        e(&["machine"]),
        (2, "VBoxManage: error: cloud machine: command required\nVBoxManage: error: Try '--help' for more information.\n".into())
    );
    assert_eq!(e(&["machine", "start"]), (1, "VBoxManage: error: machine not specified\n".into()));
    assert_eq!(e(&["machine", "start", "--name", ""]), (1, "VBoxManage: error: machine name is empty\n".into()));
    assert_eq!(e(&["machine", "start", "a", "b"]), (2, "VBoxManage: error: only one machine can be specified\n".into()));
    assert_eq!(e(&["machine", "--name", "a", "start", "b"]), (2, "VBoxManage: error: only one machine can be specified\n".into()));
    assert_eq!(e(&["machine", "--name", "a", "list"]), (2, "VBoxManage: error: cloud machine list: unexpected machine argument\n".into()));
    assert_eq!(e(&["machine", "start", "--bogus"]), (2, "VBoxManage: error: Unknown option: '--bogus'\n".into()));
    assert_eq!(e(&["machine", "--version"]), (2, "VBoxManage: error: Unknown option: '--version'\n".into()));
    assert_eq!(e(&["machine", "list", "x"]), (2, "VBoxManage: error: Invalid sub-command: x\n".into()));
    let (code, out, _) = fail(&["cloud", "machine", "start", "--help"]);
    assert_eq!((code, out), (0, help::full_help(HelpCmd::Cloud, SCOPE_GLOBAL, 80)));
}

// ---- internalcommands ----

#[test]
fn internal_usage_text() {
    assert_eq!(internal_commands_usage(), INTERNAL_USAGE);
    let (code, out, err) = fail(&["internalcommands"]);
    assert_eq!((code, out.as_str(), err.as_str()), (1, INTERNAL_USAGE, ""));
}

#[test]
fn internal_disk_commands() {
    assert_eq!(internal(&["sethduuid", "/x/d.vdi"]), InternalCommands::SetHdUuid { filename: "/x/d.vdi".into(), uuid: None });
    let u = "6b4f5f9c-0f0a-4f1e-9c3a-1c2d3e4f5a6b";
    assert_eq!(internal(&["sethduuid", "/x/d.vdi", u]), InternalCommands::SetHdUuid { filename: "/x/d.vdi".into(), uuid: s(u) });
    assert_eq!(internal(&["sethdparentuuid", "d.vdi", u]), InternalCommands::SetHdParentUuid { filename: "d.vdi".into(), uuid: u.into() });
    assert_eq!(internal(&["dumphdinfo", "d.vdi"]), InternalCommands::DumpHdInfo { filename: "d.vdi".into() });
    assert_eq!(internal(&["listpartitions", "-rawdisk", "/dev/sda"]), InternalCommands::ListPartitions { rawdisk: "/dev/sda".into() });
    assert_eq!(internal(&["renamevmdk", "-to", "b", "-from", "a"]), InternalCommands::RenameVmdk { from: "a".into(), to: "b".into() });
    assert_eq!(
        internal(&["converttoraw", "-format", "VDI", "in", "out"]),
        InternalCommands::ConvertToRaw { format: s("VDI"), filename: "in".into(), output: "out".into() }
    );
    assert_eq!(
        internal(&["converthd", "-srcformat", "VDI", "-dstformat", "VMDK", "a", "b"]),
        InternalCommands::ConvertHd { src_format: s("VDI"), dst_format: s("VMDK"), input: "a".into(), output: "b".into() }
    );
    assert_eq!(internal(&["repairhd", "-dry-run", "x.vdi"]), InternalCommands::RepairHd { dry_run: true, format: None, filename: "x.vdi".into() });
    assert_eq!(internal(&["modinstall"]), InternalCommands::ModInstall);
    assert_eq!(internal(&["moduninstall"]), InternalCommands::ModUninstall);
    assert_eq!(internal(&["passwordhash", "pw"]), InternalCommands::PasswordHash { password: "pw".into() });
}

#[test]
fn internal_createrawvmdk() {
    let c = internal(&["createrawvmdk", "-filename", "x.vmdk", "-rawdisk", "/dev/sda"]);
    assert_eq!(
        c,
        InternalCommands::CreateRawVmdk { filename: "x.vmdk".into(), rawdisk: "/dev/sda".into(), partitions: None, mbr: None, relative: false }
    );
    assert_eq!(
        c.createmedium_args().unwrap(),
        vec!["disk", "--variant=RawDisk", "--format=VMDK", "--filename=x.vmdk", "--property=RawDrive=/dev/sda"]
    );
    let c = internal(&["createrawvmdk", "--filename", "x.vmdk", "--rawdisk", "/dev/sda", "--partitions", "1,2", "--mbr", "m.bin", "--relative"]);
    assert_eq!(
        c.createmedium_args().unwrap()[5..],
        ["--property=Partitions=1,2", "--property-filename=m.bin", "--property=Relative=1"]
    );
}

fn usage_section(name: &str) -> String {
    let start = INTERNAL_USAGE.find(&format!("\n  {name} ")).unwrap() + 1;
    let rest = &INTERNAL_USAGE[start..];
    let end = rest
        .match_indices("\n\n")
        .map(|(i, _)| i + 2)
        .find(|&i| rest[i..].starts_with("WARNING") || (rest[i..].starts_with("  ") && !rest[i + 2..].starts_with(' ')))
        .unwrap();
    let head = &INTERNAL_USAGE[..INTERNAL_USAGE.find("  loadmap").unwrap()];
    let tail = &INTERNAL_USAGE[INTERNAL_USAGE.find("WARNING").unwrap()..];
    format!("{head}{}{tail}", &rest[..end])
}

#[test]
fn internal_errors() {
    let (code, out, err) = fail(&["internalcommands", "bogus"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert_eq!(err, format!("{}{INTERNAL_USAGE}\nSyntax error: Invalid command 'bogus'\n", logo_text()));
    let (code, _, err) = fail(&["internalcommands", "sethduuid"]);
    assert_eq!((code, err), (2, format!("{}{}\nSyntax error: Not enough parameters\n", logo_text(), usage_section("sethduuid"))));
    let (_, _, err) = fail(&["internalcommands", "sethduuid", "f", "not-a-uuid"]);
    assert!(err.ends_with("\nSyntax error: Invalid UUID parameter\n"));
    let (code, _, err) = fail(&["internalcommands", "createrawvmdk", "-filename", "x.vmdk"]);
    assert_eq!(
        (code, err),
        (2, format!("{}{}\nSyntax error: Mandatory parameter --rawdisk missing\n", logo_text(), usage_section("createrawvmdk")))
    );
    let (_, _, err) = fail(&["internalcommands", "createrawvmdk", "-filename", "x", "-rawdisk", "y", "-mbr", "m"]);
    assert!(err.ends_with("\nSyntax error: The parameter --mbr is only valid when the parameter -partitions is also present\n"));
    let (code, out, err) = fail(&["internalcommands", "createrawvmdk", "--help"]);
    assert_eq!((code, out, err), (0, usage_section("createrawvmdk"), logo_text()));
    let (code, _, err) = fail(&["internalcommands", "createrawvmdk", "--bogus"]);
    assert_eq!(
        (code, err),
        (2, format!("{}{}VBoxManage: error: Unknown option: --bogus\n", logo_text(), usage_section("createrawvmdk")))
    );
    let (code, _, err) = fail(&["internalcommands", "listpartitions", "-rawdisk"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: Missing argument to '-rawdisk'\n"));
    let (_, _, err) = fail(&["internalcommands", "listpartitions"]);
    assert!(err.ends_with("\nSyntax error: Mandatory parameter -rawdisk missing\n"));
    let (_, _, err) = fail(&["internalcommands", "converttoraw", "a", "b", "c"]);
    assert!(err.ends_with("\nSyntax error: Invalid parameter 'c'\n"));
    let (_, _, err) = fail(&["internalcommands", "passwordhash"]);
    assert!(err.ends_with("\nSyntax error: password to hash required\n"));
}

#[test]
fn internal_vm_commands() {
    assert_eq!(
        internal(&["loadmap", "vm", "f.map", "0x1000", "mod", "2", "3"]),
        InternalCommands::LoadMap { vm: "vm".into(), filename: "f.map".into(), address: 0x1000, module: s("mod"), subtrahend: 2, segment: Some(3) }
    );
    assert_eq!(
        internal(&["loadsyms", "vm", "f.sym", "-16", "m", "0x10", "0x20"]),
        InternalCommands::LoadSyms {
            vm: "vm".into(),
            filename: "f.sym".into(),
            delta: Some(-16),
            module: s("m"),
            module_address: Some(16),
            module_size: Some(32),
        }
    );
    let (code, _, err) = fail(&["internalcommands", "loadmap", "myvm", "f.map", "xyz"]);
    assert_eq!((code, err.as_str()), (2, "VBoxManage: error: myvm\n"));
    let (_, _, err) = fail(&["internalcommands", "loadmap", "myvm", "f.map"]);
    assert_eq!(err, "VBoxManage: error: Missing the module address argument!\n");
    let (_, _, err) = fail(&["internalcommands", "loadsyms", "myvm"]);
    assert_eq!(err, "VBoxManage: error: Missing the filename argument!\n");
    assert_eq!(
        internal(&["debuglog", "vm", "--enable", "--flags", "a", "--flags", "", "--flags", "b", "--disable"]),
        InternalCommands::DebugLog { vm: "vm".into(), enable: Some(false), flags: s("a b"), groups: None, destinations: None }
    );
    assert_eq!(internal(&["gueststats", "vm", "--interval", "5"]), InternalCommands::GuestStats { vm: "vm".into(), interval: 5, argc: 3 });
    let (_, _, err) = fail(&["internalcommands", "gueststats", "vm", "--interval", "0"]);
    assert!(err.ends_with("\nSyntax error: Invalid update interval specified\n"));
    let (code, _, err) = fail(&["internalcommands", "gueststats", "vm", "--interval", "abc"]);
    assert_eq!((code, err), (2, format!("{}{}VBoxManage: error: Invalid argument format: abc\n", logo_text(), usage_section("gueststats"))));
    let (_, _, err) = fail(&["internalcommands", "debuglog", "vm", "extra"]);
    assert!(err.ends_with("VBoxManage: error: Invalid parameter 'extra'\n"));
    let (code, out, _) = fail(&["internalcommands", "debuglog", "vm", "--version"]);
    assert_eq!((code, out), (0, vbox_manage::error::version_line()));
}
