// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::error::{ExitCode, RenderCtx};
use vbox_manage::{CliError, parse, parse_with};

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn early(a: &[&str]) -> CliError {
    match parse(&argv(a)) {
        Err(e) => e,
        Ok(i) => panic!("expected early exit for {a:?}, got {i:?}"),
    }
}

fn render(e: &CliError) -> (String, String) {
    let r = e.render(&mut RenderCtx::default());
    (r.stdout, r.stderr)
}

const LOGO: &str = "Oracle VirtualBox Command Line Management Interface Version 7.2.97\nCopyright (C) 2005-2026 Oracle and/or its affiliates\n\n";

const STARTVM_USAGE: &str = "Usage - Start a virtual machine:

  VBoxManage startvm [--putenv=name[=value]]
      [--type=<gui|headless|sdl|separate>] [--password=file]
      [--password-id=password-identifier] <uuid | vmname...>
";

#[test]
fn no_arguments_prints_logo_and_all_synopses() {
    let e = early(&[]);
    assert_eq!(e.code, ExitCode::Success);
    let (out, err) = render(&e);
    assert!(err.is_empty());
    assert!(out.starts_with(LOGO));
    assert!(out[LOGO.len()..].starts_with("Usage - Oracle VirtualBox command-line interface:\n\n  VBoxManage [-q | --nologo]"));
    assert!(out.contains("  VBoxManage startvm [--putenv=name[=value]]\n"));
    assert!(out.contains("  VBoxManage list [--long] [--platform-arch= x86 | arm] [--sorted]"));
    assert_eq!(render(&early(&["-q"])), (out.clone(), String::new()));
    assert_eq!(render(&early(&["--help"])).0, out);
}

#[test]
fn version_and_build_type() {
    for v in ["-V", "--version", "-v", "-version", "-Version"] {
        let e = early(&[v]);
        assert_eq!(e.code, ExitCode::Success);
        assert_eq!(render(&e), ("7.2.97r112403\n".to_string(), String::new()));
    }
    assert_eq!(render(&early(&["--dump-build-type"])).0, "release\n");
    assert_eq!(render(&early(&["-q", "--version", "list"])).0, "7.2.97r112403\n");
}

#[test]
fn command_without_arguments_prints_usage_with_failure() {
    let e = early(&["startvm"]);
    assert_eq!(e.code, ExitCode::Failure);
    assert_eq!(render(&e), (STARTVM_USAGE.to_string(), String::new()));
}

#[test]
fn help_command_prints_logo_and_full_help_with_failure() {
    for a in [&["help", "startvm"][..], &["--help", "startvm"], &["-h", "startvm"], &["-?", "startvm"]] {
        let e = early(a);
        assert_eq!(e.code, ExitCode::Failure);
        let (out, err) = render(&e);
        assert!(err.is_empty());
        let body = out.strip_prefix(LOGO).expect("logo");
        assert!(body.starts_with("VBoxManage startvm -- Start a virtual machine.\n\nUsage\n=====\n\n  VBoxManage startvm"));
        assert!(body.contains("\nDescription\n===========\n\n  The VBoxManage startvm command starts an Oracle VirtualBox virtual machine\n"));
        assert!(body.ends_with("\"VBoxManage modifyvm\".\n"));
    }
}

#[test]
fn invalid_command_is_a_syntax_error_with_common_usage() {
    let e = early(&["frobnicate", "x"]);
    assert_eq!(e.code, ExitCode::Syntax);
    let (out, err) = render(&e);
    assert!(out.is_empty());
    let body = err.strip_prefix(LOGO).expect("logo");
    assert!(body.starts_with("VBoxManage: error: Invalid command 'frobnicate'\n\nUsage - Oracle VirtualBox command-line interface:\n"));
    assert!(body.ends_with("\nVBoxManage: error: Invalid command 'frobnicate'\n"));
}

#[test]
fn commands_lists_primary_names() {
    let e = early(&["commands"]);
    assert_eq!(e.code, ExitCode::Success);
    let (out, _) = render(&e);
    assert!(out.starts_with("commands:\n    internalcommands\n    list\n    showvminfo\n"));
    assert!(out.contains("    mediumproperty\n    createmedium\n    modifymedium\n    clonemedium\n"));
    assert!(!out.contains("hdproperty") && !out.contains("showhdinfo"));
}

#[test]
fn global_option_errors() {
    let (_, err) = render(&early(&["--settingspw"]));
    assert_eq!(err, "VBoxManage: error: Password expected\n");
    assert_eq!(early(&["--settingspw"]).code, ExitCode::Failure);
    let (_, err) = render(&early(&["--settingspwfile"]));
    assert_eq!(err, "VBoxManage: error: No password file specified\n");
}

#[test]
fn response_file_is_spliced_into_argv() {
    let mut reads = Vec::new();
    let mut reader = |p: &str| {
        reads.push(p.to_string());
        Ok(b"help 'startvm'\n".to_vec())
    };
    let e = parse_with(&argv(&["@args.txt"]), &mut reader).unwrap_err();
    assert_eq!(reads, vec!["args.txt"]);
    assert_eq!(e.code, ExitCode::Failure);
    assert!(render(&e).0.contains("VBoxManage startvm -- Start a virtual machine."));

    let mut reader = |_: &str| Err(std::io::Error::from(std::io::ErrorKind::NotFound));
    let e = parse_with(&argv(&["@missing", "list", "vms"]), &mut reader).unwrap_err();
    assert_eq!(e.code, ExitCode::Failure);
    assert_eq!(render(&e).1, "VBoxManage: error: Error reading response file 'missing': VERR_FILE_NOT_FOUND\n");

    let mut reader = |_: &str| Ok(b"-q".to_vec());
    let e = parse_with(&argv(&["@a", "@b", "list"]), &mut reader).unwrap_err();
    assert_eq!(render(&e).1, "VBoxManage: error: Only one response file allowed\n");
}

#[test]
fn internalcommands_without_arguments_prints_its_own_usage() {
    let e = early(&["internalcommands"]);
    assert_eq!(e.code, ExitCode::Failure);
    let (out, _) = render(&e);
    assert_eq!(out, vbox_manage::cmd::appliance::internal_commands_usage());
}

#[test]
fn usage_respects_terminal_width() {
    let e = early(&["startvm"]);
    let mut ctx = RenderCtx { stdout_width: 200, ..RenderCtx::default() };
    let r = e.render(&mut ctx);
    assert_eq!(
        r.stdout,
        "Usage - Start a virtual machine:\n\n  VBoxManage startvm [--putenv=name[=value]] [--type=<gui|headless|sdl|separate>] [--password=file] [--password-id=password-identifier] <uuid | vmname...>\n"
    );
}
