// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::disk::*;
use vbox_manage::error::{ExitCode, format_error, logo_text};
use vbox_manage::help::{self, HelpCmd, SCOPE_GLOBAL};
use vbox_manage::output::medium::*;
use vbox_manage::values::Uuid;
use vbox_manage::{Command, RenderCtx, Rendered, parse};

const UUID: &str = "0b7e3ee5-6a1c-4b5e-9b1c-3f2a2b8e6d01";

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn ok(v: &[&str]) -> Command {
    match parse(&argv(v)) {
        Ok(i) => i.command,
        Err(e) => panic!("{v:?}: {}", e.render_plain()),
    }
}

fn err(v: &[&str]) -> (ExitCode, Rendered) {
    let e = parse(&argv(v)).expect_err("expected an error");
    (e.code, e.render(&mut RenderCtx::default()))
}

/// errorSyntax output: logo, error, blank line, usage, error again for long usages.
fn syntax_text(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, lines) = help::usage(cmd, scope, 80);
    let mut s = format!("{}{}\n{u}", logo_text(), format_error(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&format_error(msg));
    }
    s
}

/// errorGetOpt output: no blank line between the error and the usage.
fn getopt_text(cmd: HelpCmd, scope: u64, msg: &str) -> String {
    let (u, lines) = help::usage(cmd, scope, 80);
    let mut s = format!("{}{}{u}", logo_text(), format_error(msg));
    if lines >= 16 {
        s.push('\n');
        s.push_str(&format_error(msg));
    }
    s
}

fn assert_syntax(v: &[&str], cmd: HelpCmd, msg: &str) {
    let (code, r) = err(v);
    assert_eq!(code, ExitCode::Syntax, "{v:?}");
    assert_eq!(r.stdout, "", "{v:?}");
    assert_eq!(r.stderr, syntax_text(cmd, SCOPE_GLOBAL, msg), "{v:?}");
}

fn assert_argument(v: &[&str], msg: &str) {
    let (code, r) = err(v);
    assert_eq!(code, ExitCode::Syntax, "{v:?}");
    assert_eq!(r.stderr, format!("VBoxManage: error: {msg}\n"), "{v:?}");
}

fn create(v: &[&str]) -> CreateMedium {
    match ok(v) {
        Command::CreateMedium(c) => c,
        o => panic!("{o:?}"),
    }
}

fn modify(v: &[&str]) -> ModifyMedium {
    match ok(v) {
        Command::ModifyMedium(c) => c,
        o => panic!("{o:?}"),
    }
}

fn clone(v: &[&str]) -> CloneMedium {
    match ok(v) {
        Command::CloneMedium(c) => c,
        o => panic!("{o:?}"),
    }
}

fn mio(v: &[&str]) -> MediumIo {
    match ok(v) {
        Command::MediumIo(c) => c,
        o => panic!("{o:?}"),
    }
}

#[test]
fn createmedium_real_world() {
    let c = create(&[
        "createhd",
        "--filename",
        "/x/disk.vdi",
        "--size",
        "40000",
        "--format",
        "VDI",
        "--variant",
        "Standard",
    ]);
    assert_eq!(
        c,
        CreateMedium {
            kind: DeviceKind::Disk,
            filename: "/x/disk.vdi".into(),
            format: "VDI".into(),
            size: 40000 * 1024 * 1024,
            variant: MediumVariant(0),
            diff_parent: None,
            properties: vec![],
        }
    );
    let c = create(&["createmedium", "disk", "--filename", "/x/d.vmdk", "--size", "20480", "--format", "VMDK"]);
    assert_eq!(
        (c.kind, c.filename.as_str(), c.format.as_str(), c.size),
        (DeviceKind::Disk, "/x/d.vmdk", "VMDK", 20480 << 20)
    );
    let c = create(&["createmedium", "--filename", "d.vdi", "--sizebyte", "1073741824"]);
    assert_eq!((c.size, c.format.as_str()), (1 << 30, "VDI"));
    let c = create(&["createhd", "--filename", "d.vdi", "--diffparent", UUID]);
    assert_eq!(c.diff_parent.as_deref(), Some(UUID));
    assert_eq!((c.size, c.variant, c.format.as_str()), (0, MediumVariant(MediumVariant::DIFF), "vdi"));
    let c = create(&["createvdi", "-filename", "x", "-size", "1", "-static"]);
    assert_eq!((c.filename.as_str(), c.variant), ("x.vdi", MediumVariant(MediumVariant::FIXED)));
}

#[test]
fn createmedium_defaults_and_extensions() {
    assert_eq!(create(&["createmedium", "--filename", "a", "--size", "1", "--format", "vmdk"]).filename, "a.vmdk");
    assert_eq!(create(&["createmedium", "--filename", "a", "--size", "1", "--format", "VHD"]).filename, "a.vhd");
    assert_eq!(create(&["createmedium", "--filename", "a.", "--size", "1"]).filename, "a..vdi");
    assert_eq!(create(&["createmedium", "--filename", "/d.x/a", "--size", "1"]).filename, "/d.x/a.vdi");
    let c = create(&["createmedium", "dvd", "--filename", "a", "--size", "1"]);
    assert_eq!(
        (c.kind, c.filename.as_str(), c.format.as_str(), c.variant),
        (DeviceKind::Dvd, "a.iso", "RAW", MediumVariant(MediumVariant::FIXED))
    );
    let c = create(&["createmedium", "floppy", "--filename", "f", "--size", "1"]);
    assert_eq!((c.filename.as_str(), c.format.as_str()), ("f.img", "RAW"));
    let c = create(&[
        "createmedium",
        "--filename",
        "r.vmdk",
        "--variant",
        "RawDisk",
        "--format",
        "VMDK",
        "--property",
        "RawDrive=/dev/sda",
        "--property-file",
        "Mbr=/tmp/mbr",
    ]);
    assert_eq!(c.size, 0);
    assert_eq!(
        c.properties,
        vec![
            CreateProperty { key: "RawDrive".into(), value: PropertyValue::Inline("/dev/sda".into()) },
            CreateProperty { key: "Mbr".into(), value: PropertyValue::File("/tmp/mbr".into()) },
        ]
    );
    let c = create(&["createhd", "--filename", "child.vmdk", "--diffparent", "base.vmdk"]);
    assert_eq!(c.format, "vmdk");
}

#[test]
fn createmedium_errors() {
    let cm = HelpCmd::Createmedium;
    assert_syntax(&["createmedium", "--size", "1"], cm, "Parameter --filename is required");
    assert_syntax(&["createmedium", "--filename", "a"], cm, "Parameter --size is required");
    assert_syntax(
        &["createmedium", "--filename", "a", "--variant", "raw"],
        cm,
        "Variant 'Rawdisk' requires '--format=VMDK'",
    );
    assert_syntax(
        &["createmedium", "dvd", "--filename", "a", "--diffparent", "p"],
        cm,
        "Creating a differencing medium is only supported for hard disks",
    );
    assert_syntax(&["createmedium", "disk", "dvd"], cm, "Only one command can be specified: 'dvd'");
    assert_syntax(&["createmedium", "--bogus"], cm, "unknown option: --bogus\n");
    // No standard options: --help is an unknown option, as in VirtualBox.
    assert_syntax(&["createmedium", "--help"], cm, "unknown option: --help\n");
    assert_syntax(&["createmedium", "stray"], cm, "Invalid parameter 'stray'");
    assert_syntax(
        &["createmedium", "--size", "abc"],
        cm,
        "--size: RTGetOpt: Command line option has argument with bad format.",
    );
    assert_syntax(&["createmedium", "--filename"], cm, "--filename: RTGetOpt: Command line option needs argument.");
    assert_argument(&["createmedium", "--variant", "Bogus"], "Invalid medium variant 'Bogus'");
    let (code, r) = err(&["createmedium", "--property", "novalue"]);
    assert_eq!(code, ExitCode::Failure);
    assert_eq!(r.stderr, "VBoxManage: error: Invalid key value pair: No '='.\n");
}

#[test]
fn variant_parser() {
    let p = |s: &str| parse_medium_variant(s, MediumVariant::default()).map(|v| v.0);
    assert_eq!(p("Standard"), Some(0));
    assert_eq!(p("Fixed"), Some(MediumVariant::FIXED));
    assert_eq!(p("static"), Some(MediumVariant::FIXED));
    assert_eq!(p("Split2G"), Some(MediumVariant::VMDK_SPLIT_2G));
    assert_eq!(p("Stream"), Some(MediumVariant::VMDK_STREAM_OPTIMIZED));
    assert_eq!(p("StreamOptimized"), Some(MediumVariant::VMDK_STREAM_OPTIMIZED));
    assert_eq!(p("ESX"), Some(MediumVariant::VMDK_ESX));
    assert_eq!(p("Formatted"), Some(MediumVariant::FORMATTED));
    assert_eq!(p("RawDisk"), Some(MediumVariant::VMDK_RAW_DISK));
    assert_eq!(p("diff"), Some(MediumVariant::DIFF));
    assert_eq!(p("fixed,split2g"), Some(MediumVariant::FIXED | MediumVariant::VMDK_SPLIT_2G));
    assert_eq!(p("fixed,standard"), Some(0));
    assert_eq!(p("f,,e"), Some(MediumVariant::FIXED | MediumVariant::VMDK_ESX));
    assert_eq!(p("s"), Some(0));
    assert_eq!(p(""), Some(0));
    assert_eq!(p("fixedx"), None);
    assert_eq!(p("fixed,nope"), None);
    let c = create(&["createmedium", "--filename", "a", "--size", "1", "--static", "--variant", "esx"]);
    assert_eq!(c.variant.0, MediumVariant::FIXED | MediumVariant::VMDK_ESX);
}

#[test]
fn medium_type_parser() {
    for (s, t) in [
        ("normal", MediumType::Normal),
        ("WriteThrough", MediumType::Writethrough),
        ("immutable", MediumType::Immutable),
        ("shareable", MediumType::Shareable),
        ("readonly", MediumType::Readonly),
        ("MultiAttach", MediumType::MultiAttach),
    ] {
        assert_eq!(parse_medium_type(s), Some(t));
    }
    assert_eq!(parse_medium_type("multi"), None);
}

#[test]
fn modifymedium_real_world() {
    let m = modify(&["modifymedium", "disk", "/x/d.vdi", "--resize", "20000"]);
    assert_eq!(
        m,
        ModifyMedium {
            kind: DeviceKind::Disk,
            medium: "/x/d.vdi".into(),
            medium_type: None,
            auto_reset: None,
            properties: vec![],
            compact: false,
            resize: Some(Resize { bytes: 20000 << 20, sanity_check: true }),
            move_to: None,
            set_location: None,
            description: None,
        }
    );
    let m = modify(&["modifyhd", "d.vdi", "--resize", "20000"]);
    assert_eq!(m.resize, Some(Resize { bytes: 20000 << 20, sanity_check: true }));
    assert_eq!(modify(&["modifymedium", "d.vdi", "--type", "multiattach"]).medium_type, Some(MediumType::MultiAttach));
    assert!(modify(&["modifymedium", "d.vdi", "--compact"]).compact);
    assert!(modify(&["modifyvdi", "d.vdi", "compact"]).compact);
    assert!(modify(&["modifyhd", "d.vdi", "-compact"]).compact);
    assert_eq!(modify(&["modifyhd", "d.vdi", "settype", "immutable"]).medium_type, Some(MediumType::Immutable));
    assert_eq!(modify(&["modifyhd", "d.vdi", "autoreset", "on"]).auto_reset, Some(true));
    assert_eq!(modify(&["modifyhd", "d.vdi", "--autoreset", "disable"]).auto_reset, Some(false));
    let m = modify(&["modifymedium", "dvd", "a.iso", "--property", "k=v=w", "--resizebyte", "4096"]);
    assert_eq!((m.kind, m.properties.clone()), (DeviceKind::Dvd, vec![("k".to_string(), "v=w".to_string())]));
    assert_eq!(m.resize, Some(Resize { bytes: 4096, sanity_check: false }));
    let m = modify(&["modifymedium", "d.vdi", "--resize", "1", "--resizebyte", "4096"]);
    assert_eq!(m.resize, Some(Resize { bytes: 4096, sanity_check: true }));
    let m = modify(&["modifymedium", "d.vdi", "--move", "/new"]);
    assert_eq!(m.move_to, Some(LocationArg::Path("/new".into())));
    let m = modify(&["modifymedium", "d.vdi", "--setlocation", "/new", "--description", "hello"]);
    assert_eq!(m.set_location, Some(LocationArg::Text("hello".into())));
    assert_eq!(m.description, Some(LocationArg::Text("hello".into())));
}

#[test]
fn modifymedium_errors() {
    let cm = HelpCmd::Modifymedium;
    assert_syntax(&["modifymedium", "--compact"], cm, "Medium name or UUID required");
    assert_syntax(&["modifymedium", "d.vdi"], cm, "No operation specified");
    assert_syntax(&["modifymedium", "d.vdi", "e.vdi"], cm, "Invalid parameter 'e.vdi'");
    assert_syntax(
        &["modifymedium", "d.vdi", "--resize"],
        cm,
        "--resize: RTGetOpt: Command line option needs argument.",
    );
    assert_argument(&["modifymedium", "d.vdi", "--type", "bogus"], "Invalid medium type 'bogus'");
    assert_argument(&["modifymedium", "d.vdi", "--autoreset", "maybe"], "Invalid autoreset parameter 'maybe'");
    assert_argument(&["modifymedium", "d.vdi", "--property", "x"], "Invalid --property argument 'x'");
}

#[test]
fn clonemedium() {
    let c = clone(&["clonemedium", "in.vmdk", "out.vdi", "--format", "VDI"]);
    assert_eq!(
        c,
        CloneMedium {
            kind: DeviceKind::Disk,
            source: "in.vmdk".into(),
            target: "out.vdi".into(),
            format: Some("VDI".into()),
            variant: MediumVariant(0),
            existing: false,
            resize: None,
        }
    );
    let c = clone(&["clonehd", "in.vdi", "out.vmdk", "--format", "VMDK", "--variant", "Standard"]);
    assert_eq!((c.format.as_deref(), c.variant.0), (Some("VMDK"), 0));
    let c = clone(&["clonevdi", "dvd", "a.iso", "b.iso", "-static", "--resize", "10"]);
    assert_eq!((c.kind, c.variant.0, c.resize), (DeviceKind::Dvd, MediumVariant::FIXED, Some(10 << 20)));
    assert!(clone(&["clonemedium", "a", "b", "--existing"]).existing);
    let cm = HelpCmd::Clonemedium;
    assert_syntax(&["clonemedium", "--format", "VDI"], cm, "Mandatory UUID or input file parameter missing");
    assert_syntax(&["clonemedium", "a"], cm, "Mandatory output file parameter missing");
    assert_syntax(&["clonemedium", "a", "b", "c"], cm, "Invalid parameter 'c'");
    assert_syntax(
        &["clonemedium", "a", "b", "--existing", "--format", "VDI"],
        cm,
        "Specified options which cannot be used with --existing",
    );
    assert_syntax(
        &["clonemedium", "a", "b", "--existing", "--variant", "fixed"],
        cm,
        "Specified options which cannot be used with --existing",
    );
    assert_syntax(&["clonemedium", "a", "b", "--type", "x"], cm, "unknown option: --type");
    assert_syntax(&["clonemedium", "floppy", "disk"], cm, "Only one command can be specified: 'disk'");
    assert_argument(&["clonemedium", "a", "b", "--variant", "huge"], "Invalid medium variant 'huge'");
}

#[test]
fn mediumproperty() {
    let p = |v: &[&str]| match ok(v) {
        Command::MediumProperty(p) => p,
        o => panic!("{o:?}"),
    };
    assert_eq!(
        p(&["mediumproperty", "disk", "set", "d.vdi", "key", "value"]),
        MediumProperty {
            kind: DeviceKind::Disk,
            medium: "d.vdi".into(),
            action: MediumPropertyAction::Set { name: "key".into(), value: "value".into() },
        }
    );
    assert_eq!(
        p(&["hdproperty", "GET", "d.vdi", "key"]),
        MediumProperty {
            kind: DeviceKind::Disk,
            medium: "d.vdi".into(),
            action: MediumPropertyAction::Get { name: "key".into() }
        }
    );
    assert_eq!(p(&["mediumproperty", "DVD", "delete", "a.iso", "k"]).kind, DeviceKind::Dvd);
    let cm = HelpCmd::Mediumproperty;
    assert_syntax(&["mediumproperty", "floppy"], cm, "Missing action");
    assert_syntax(&["mediumproperty", "list", "d.vdi"], cm, "Invalid action given: list");
    assert_syntax(&["mediumproperty", "--help"], cm, "Invalid action given: --help");
    assert_syntax(&["mediumproperty", "set", "d.vdi", "k"], cm, "Invalid number of arguments given for action: set");
    assert_syntax(
        &["mediumproperty", "get", "d.vdi", "k", "v"],
        cm,
        "Invalid number of arguments given for action: get",
    );
}

#[test]
fn encryption() {
    let e = match ok(&[
        "encryptmedium",
        "d.vdi",
        "--newpassword",
        "-",
        "--newpasswordid",
        "id1",
        "--cipher",
        "AES-XTS256-PLAIN64",
    ]) {
        Command::EncryptMedium(e) => e,
        o => panic!("{o:?}"),
    };
    assert_eq!(
        e,
        EncryptMedium {
            medium: "d.vdi".into(),
            new_password: Some(PasswordSource::Console),
            old_password: None,
            cipher: Some("AES-XTS256-PLAIN64".into()),
            new_password_id: Some("id1".into()),
        }
    );
    match ok(&["encryptmedium", "d.vdi", "--oldpassword", "/pw"]) {
        Command::EncryptMedium(e) => assert_eq!(e.old_password, Some(PasswordSource::File("/pw".into()))),
        o => panic!("{o:?}"),
    }
    let cm = HelpCmd::Encryptmedium;
    assert_syntax(&["encryptmedium", "--cipher", "x"], cm, "Disk name or UUID required");
    assert_syntax(&["encryptmedium", "d.vdi"], cm, "No password specified");
    assert_syntax(
        &["encryptmedium", "d.vdi", "--newpassword", "f"],
        cm,
        "A new password must always have a valid identifier set at the same time",
    );

    match ok(&["checkmediumpwd", "d.vdi", "/pw"]) {
        Command::CheckMediumPwd(c) => {
            assert_eq!(c, CheckMediumPwd { medium: "d.vdi".into(), password: PasswordSource::File("/pw".into()) })
        }
        o => panic!("{o:?}"),
    }
    assert_syntax(&["checkmediumpwd", "d.vdi"], HelpCmd::Checkmediumpwd, "Invalid number of arguments: 1");
}

#[test]
fn convertfromraw() {
    let c = match ok(&["convertfromraw", "disk.img", "disk.vdi", "--format", "VDI"]) {
        Command::ConvertFromRaw(c) => c,
        o => panic!("{o:?}"),
    };
    assert_eq!(
        c,
        ConvertFromRaw {
            source: RawSource::File("disk.img".into()),
            source_name: "disk.img".into(),
            target: "disk.vdi".into(),
            format: "VDI".into(),
            variant: MediumVariant(0),
            uuid: None,
        }
    );
    let c = match ok(&[
        "convertdd",
        "stdin",
        "out.vmdk",
        "1048576",
        "-format",
        "VMDK",
        "--variant",
        "fixed",
        "--uuid",
        UUID,
    ]) {
        Command::ConvertFromRaw(c) => c,
        o => panic!("{o:?}"),
    };
    assert_eq!(c.source, RawSource::Stdin { size: 1048576 });
    assert_eq!((c.format.as_str(), c.variant.0, c.uuid), ("VMDK", MediumVariant::FIXED, Uuid::parse(UUID)));
    let cm = HelpCmd::Convertfromraw;
    assert_syntax(&["convertfromraw", "a"], cm, "Incorrect number of parameters");
    assert_syntax(&["convertfromraw", "stdin", "b"], cm, "Incorrect number of parameters");
    assert_syntax(&["convertfromraw", "a", "b", "c"], cm, "Invalid parameter 'c'");
    assert_syntax(&["convertfromraw", "a", "b", "--uuid", "nope"], cm, "Invalid UUID 'nope'");
    assert_argument(&["convertfromraw", "a", "b", "--variant", "x"], "Invalid medium variant 'x'");
    let (code, r) = err(&["convertfromraw", "a", "b", "--static"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(r.stderr, getopt_text(cm, SCOPE_GLOBAL, "Invalid option -F"));
    let (_, r) = err(&["convertfromraw", "a", "b", "--help"]);
    assert_eq!(r.stderr, getopt_text(cm, SCOPE_GLOBAL, "Unknown option: --help"));
}

#[test]
fn mediumio() {
    assert_eq!(
        mio(&["mediumio", "--disk", "d.vdi", "formatfat", "--quick"]),
        MediumIo {
            kind: DeviceKind::Disk,
            medium: "d.vdi".into(),
            password_file: None,
            op: MediumIoOp::FormatFat { quick: true }
        }
    );
    assert_eq!(
        mio(&[
            "mediumio",
            "cat",
            "--iso",
            "a.iso",
            "--hex",
            "--offset",
            "512",
            "--size",
            "0x200",
            "--output",
            "-",
            "--password-file",
            "pw"
        ]),
        MediumIo {
            kind: DeviceKind::Dvd,
            medium: "a.iso".into(),
            password_file: Some("pw".into()),
            op: MediumIoOp::Cat { hex: true, offset: 512, output: Some("-".into()), size: 0x200 },
        }
    );
    assert_eq!(
        mio(&["mediumio", "floppy", "f.img", "stream", "--format", "VMDK", "--variant", "stream", "--output", "o"]),
        MediumIo {
            kind: DeviceKind::Floppy,
            medium: "f.img".into(),
            password_file: None,
            op: MediumIoOp::Stream {
                output: Some("o".into()),
                format: "VMDK".into(),
                variant: MediumVariant(MediumVariant::VMDK_STREAM_OPTIMIZED)
            },
        }
    );
    let cm = HelpCmd::Mediumio;
    assert_syntax(&["mediumio", "--disk", "d.vdi"], cm, "No subcommand specified");
    assert_syntax(&["mediumio", "read"], cm, "Unknown subcommand: read");
    let (code, r) = err(&["mediumio", "cat"]);
    assert_eq!(code, ExitCode::Syntax);
    assert_eq!(r.stderr, syntax_text(cm, help::HELP_SCOPE_MEDIUMIO_CAT, "No medium specified!"));
    let (_, r) = err(&["mediumio", "--disk", "d", "cat", "--bogus"]);
    assert_eq!(r.stderr, getopt_text(cm, help::HELP_SCOPE_MEDIUMIO_CAT, "Unknown option: --bogus"));
    let (_, r) = err(&["mediumio", "--disk", "d", "formatfat", "extra"]);
    assert_eq!(r.stderr, getopt_text(cm, help::HELP_SCOPE_MEDIUMIO_FORMATFAT, "Invalid parameter 'extra'"));
    let (code, r) = err(&["mediumio", "--help"]);
    assert_eq!((code, r.stdout.clone()), (ExitCode::Success, help::full_help(cm, SCOPE_GLOBAL, 80)));
    let (code, r) = err(&["mediumio", "--disk", "d", "stream", "-h"]);
    assert_eq!((code, r.stdout), (ExitCode::Success, help::full_help(cm, help::HELP_SCOPE_MEDIUMIO_STREAM, 80)));
    assert!(!help::full_help(cm, SCOPE_GLOBAL, 80).is_empty());
    assert_argument(&["mediumio", "--disk", "d", "stream", "--variant", "zz"], "Invalid medium variant 'zz'");
}

#[test]
fn closemedium_and_showmediuminfo() {
    assert_eq!(
        ok(&["closemedium", "disk", UUID, "--delete"]),
        Command::CloseMedium(CloseMedium { kind: DeviceKind::Disk, medium: UUID.into(), delete: true })
    );
    assert_eq!(
        ok(&["closemedium", "/x/d.vdi"]),
        Command::CloseMedium(CloseMedium { kind: DeviceKind::Disk, medium: "/x/d.vdi".into(), delete: false })
    );
    assert_eq!(
        ok(&["closemedium", "dvd", "a.iso"]),
        Command::CloseMedium(CloseMedium { kind: DeviceKind::Dvd, medium: "a.iso".into(), delete: false })
    );
    assert_eq!(
        ok(&["showmediuminfo", "/x/d.vdi"]),
        Command::ShowMediumInfo(ShowMediumInfo { kind: DeviceKind::Disk, medium: "/x/d.vdi".into() })
    );
    assert_eq!(
        ok(&["showhdinfo", "d.vdi"]),
        Command::ShowMediumInfo(ShowMediumInfo { kind: DeviceKind::Disk, medium: "d.vdi".into() })
    );
    assert_eq!(
        ok(&["showvdiinfo", "floppy", "f.img"]),
        Command::ShowMediumInfo(ShowMediumInfo { kind: DeviceKind::Floppy, medium: "f.img".into() })
    );
    assert_eq!(
        ok(&["showmediuminfo", "disk", UUID]),
        Command::ShowMediumInfo(ShowMediumInfo { kind: DeviceKind::Disk, medium: UUID.into() })
    );
    let cm = HelpCmd::Closemedium;
    assert_syntax(&["closemedium", "--delete"], cm, "Medium name or UUID required");
    assert_syntax(&["closemedium", "a", "b"], cm, "Invalid parameter 'b'");
    assert_syntax(&["closemedium", "dvd", "floppy", "a"], cm, "Only one command can be specified: 'floppy'");
    assert_syntax(&["closemedium", "a", "--force"], cm, "unknown option: --force\n");
    let sm = HelpCmd::Showmediuminfo;
    assert_syntax(&["showmediuminfo", "disk"], sm, "Medium name or UUID required");
    assert_syntax(&["showmediuminfo", "a", "--delete"], sm, "unknown option: --delete\n");
}

fn sample() -> MediumInfo {
    MediumInfo {
        uuid: UUID.into(),
        state: Some(MediumState::Created),
        last_access_error: String::new(),
        description: String::new(),
        medium_type: MediumType::Normal,
        auto_reset: false,
        location: "/x/d.vdi".into(),
        format: "VDI".into(),
        variant: MediumVariant(0),
        logical_size: 40000 << 20,
        size: (2 << 20) + 5,
        encryption: None,
        properties: vec![],
        vms: vec![],
        children: vec![],
    }
}

#[test]
fn showmediuminfo_golden() {
    let m = sample();
    assert_eq!(
        show_medium_info(&m, Some("base"), true),
        "UUID:           0b7e3ee5-6a1c-4b5e-9b1c-3f2a2b8e6d01\n\
         Parent UUID:    base\n\
         State:          created\n\
         Type:           normal (base)\n\
         Location:       /x/d.vdi\n\
         Storage format: VDI\n\
         Format variant: dynamic default\n\
         Capacity:       40000 MBytes\n\
         Size on disk:   2 MBytes\n\
         Encryption:     disabled\n"
    );
    assert_eq!(
        show_medium_info(&m, Some("base"), false),
        "UUID:           0b7e3ee5-6a1c-4b5e-9b1c-3f2a2b8e6d01\n\
         Parent UUID:    base\n\
         State:          created\n\
         Type:           normal (base)\n\
         Location:       /x/d.vdi\n\
         Storage format: VDI\n\
         Capacity:       40000 MBytes\n\
         Encryption:     disabled\n"
    );

    let parent = "11111111-2222-3333-4444-555555555555";
    let mut d = sample();
    d.variant = MediumVariant(MediumVariant::DIFF);
    d.description = "child disk".into();
    d.auto_reset = true;
    d.encryption = Some(("AES-XTS256-PLAIN64".into(), "id1".into()));
    d.properties = vec![("CRYPT/KeyId".into(), "id1".into()), ("CRYPT/KeyStore".into(), "abc".into())];
    d.vms = vec![
        MediumVmUse {
            name: "vm1".into(),
            id: "aaaa".into(),
            snapshots: vec![("Snap 1".into(), "s1".into()), ("Snap 2".into(), "s2".into())],
        },
        MediumVmUse { name: "vm2".into(), id: "bbbb".into(), snapshots: vec![] },
    ];
    d.children = vec!["c1".into(), "c2".into()];
    assert_eq!(
        show_medium_info(&d, Some(parent), true),
        "UUID:           0b7e3ee5-6a1c-4b5e-9b1c-3f2a2b8e6d01\n\
         Parent UUID:    11111111-2222-3333-4444-555555555555\n\
         State:          created\n\
         Description:    child disk\n\
         Type:           normal (differencing)\n\
         Auto-Reset:     on\n\
         Location:       /x/d.vdi\n\
         Storage format: VDI\n\
         Format variant: differencing default\n\
         Capacity:       40000 MBytes\n\
         Size on disk:   2 MBytes\n\
         Encryption:     enabled\n\
         Cipher:         AES-XTS256-PLAIN64\n\
         Password ID:    id1\n\
         Property:       CRYPT/KeyId=id1\n\
         \x20               CRYPT/KeyStore=abc\n\
         In use by VMs:  vm1 (UUID: aaaa) [Snap 1 (UUID: s1)] [Snap 2 (UUID: s2)]\n\
         \x20               vm2 (UUID: bbbb)\n\
         Child UUIDs:    c1\n\
         \x20               c2\n"
    );

    let mut i = sample();
    i.state = Some(MediumState::Inaccessible);
    i.last_access_error = "Could not open the medium".into();
    i.medium_type = MediumType::MultiAttach;
    i.variant = MediumVariant(MediumVariant::FIXED | MediumVariant::VMDK_SPLIT_2G);
    let s = show_medium_info(&i, None, true);
    assert!(s.starts_with(&format!("UUID:           {UUID}\nState:          inaccessible\nAccess Error:   Could not open the medium\nType:           multiattach\n")));
    assert!(s.contains("Format variant: fixed split2G\n"));
    i.variant = MediumVariant(MediumVariant::VMDK_STREAM_OPTIMIZED | MediumVariant::VMDK_ESX);
    assert!(show_medium_info(&i, None, true).contains("Format variant: dynamic unknown\n"));

    let mut f = sample();
    f.state = None;
    assert_eq!(show_medium_info(&f, Some("base"), true), format!("UUID:           {UUID}\nParent UUID:    base\n"));
}

#[test]
fn success_lines() {
    assert_eq!(created_line(UUID), format!("Medium created. UUID: {UUID}\n"));
    assert_eq!(cloned_line("VDI", UUID), format!("Clone medium created in format 'VDI'. UUID: {UUID}\n"));
    assert_eq!(property_get_line("key", "value"), "key=value\n");
    assert_eq!(moved_line(UUID), format!("Move medium with UUID {UUID} finished\n"));
    assert_eq!(set_location_line(UUID), format!("Set new location of medium with UUID {UUID} finished\n"));
    assert_eq!(description_changed_line(), "Medium description has been changed.\n");
    assert_eq!(password_correct_line(), "The given password is correct\n");
    assert_eq!(resize_sanity_error(20 << 20, 20000 << 20), None);
    assert_eq!(
        resize_sanity_error(1 << 20, (1500 << 20) + (512 << 10)),
        Some(
            "Error: Attempt to resize the medium from 1.0 MB to 1500.5 MB. Use --resizebyte if this is intended!\n"
                .into()
        )
    );
    assert_eq!(
        convert_from_raw_banner("disk.img", "disk.vdi", false, 1_000_000),
        "Converting from raw image file=\"disk.img\" to file=\"disk.vdi\"...\nCreating dynamic image with size 1000000 bytes (1MB)...\n"
    );
    assert_eq!(cat_offset_warning(0x1000, 0x800), "Specified offset (0x1000) is beyond the end of the medium (0x800)");
}

#[test]
fn hexdump() {
    let mut data = vec![0u8; 64];
    data[0..5].copy_from_slice(b"Hello");
    data[63] = 0xff;
    let mut out = String::new();
    let mut h = HexDump::new(data.len() as u64);
    h.feed(0, &data, &mut out);
    assert_eq!(
        out,
        "000000000000: 48 65 6c 6c 6f 00 00 00-00 00 00 00 00 00 00 00 Hello...........\n\
         000000000010: 00 00 00 00 00 00 00 00-00 00 00 00 00 00 00 00 ................\n\
         000000000020: 00 00 00 00 00 00 00 00-00 00 00 00 00 00 00 00 ................\n\
         000000000030: 00 00 00 00 00 00 00 00-00 00 00 00 00 00 00 ff ................\n"
    );

    let data = vec![0u8; 96];
    let mut out = String::new();
    HexDump::new(96).feed(0, &data, &mut out);
    let zero = "00 00 00 00 00 00 00 00-00 00 00 00 00 00 00 00 ................\n";
    assert_eq!(out, format!("000000000000: {zero}**********  <ditto x 4>\n000000000050: {zero}"));

    let mut out = String::new();
    HexDump::new(3).feed(0, b"ab\n", &mut out);
    assert_eq!(out, format!("000000000000: 61 62 0a{} ab.\n", " ".repeat(39)));
}
