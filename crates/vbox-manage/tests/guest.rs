// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_manage::cmd::guest::*;
use vbox_manage::error::{Ctx, ExitCode, Piece, RenderCtx, Stream, logo_text};
use vbox_manage::help::{self, HelpCmd};
use vbox_manage::output::guestprop::{self, EnumFormat, GuestPropEntry};
use vbox_manage::{CliError, Command, parse};

fn argv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn cmd(a: &[&str]) -> Command {
    match parse(&argv(a)) {
        Ok(i) => i.command,
        Err(e) => panic!("{a:?} failed: {}", e.render_plain()),
    }
}

fn err(a: &[&str]) -> CliError {
    match parse(&argv(a)) {
        Err(e) => e,
        Ok(i) => panic!("expected an error for {a:?}, got {i:?}"),
    }
}

fn render(e: &CliError) -> (String, String) {
    let r = e.render(&mut RenderCtx::default());
    (r.stdout, r.stderr)
}

fn gp(a: &[&str]) -> GuestProperty {
    match cmd(a) {
        Command::GuestProperty(g) => g,
        other => panic!("{other:?}"),
    }
}

fn gc(a: &[&str]) -> GuestControl {
    match cmd(a) {
        Command::GuestControl(g) => g,
        other => panic!("{other:?}"),
    }
}

fn cb(a: &[&str]) -> Clipboard {
    match cmd(a) {
        Command::Clipboard(c) => c,
        other => panic!("{other:?}"),
    }
}

/// errorSyntax rendered independently from the usage table.
fn syntax_text(c: HelpCmd, scope: u64, msg: &str) -> String {
    let (usage, lines) = help::usage(c, scope, 80);
    let mut s = format!(
        "{}VBoxManage: error: {}\n\n{}",
        logo_text(),
        msg.trim_end_matches('\n'),
        usage
    );
    if lines >= 16 {
        s.push_str(&format!(
            "\nVBoxManage: error: {}\n",
            msg.trim_end_matches('\n')
        ));
    }
    s
}

fn assert_syntax(a: &[&str], c: HelpCmd, scope: u64, msg: &str) {
    let e = err(a);
    assert_eq!(e.code, ExitCode::Syntax, "{a:?}");
    let (out, errs) = render(&e);
    assert_eq!(out, "", "{a:?}");
    assert_eq!(errs, syntax_text(c, scope, msg), "{a:?}");
}

fn getopt_text(c: HelpCmd, scope: u64, msg: &str) -> String {
    let (usage, lines) = help::usage(c, scope, 80);
    let mut s = format!("{}VBoxManage: error: {}\n{}", logo_text(), msg, usage);
    if lines >= 16 {
        s.push_str(&format!("\nVBoxManage: error: {msg}\n"));
    }
    s
}

fn assert_getopt(a: &[&str], c: HelpCmd, scope: u64, msg: &str) {
    let e = err(a);
    assert_eq!(e.code, ExitCode::Syntax, "{a:?}");
    assert_eq!(
        render(&e),
        (String::new(), getopt_text(c, scope, msg)),
        "{a:?}"
    );
}

fn assert_failure(a: &[&str], msg: &str) {
    let e = err(a);
    assert_eq!(e.code, ExitCode::Failure, "{a:?}");
    assert_eq!(
        render(&e),
        (String::new(), format!("VBoxManage: error: {msg}\n")),
        "{a:?}"
    );
}

fn assert_help(a: &[&str], c: HelpCmd, scope: u64) {
    let e = err(a);
    assert_eq!(e.code, ExitCode::Success, "{a:?}");
    let (out, errs) = render(&e);
    assert_eq!(errs, "");
    assert_eq!(out, help::full_help(c, scope, 80), "{a:?}");
    assert!(!out.is_empty());
}

const UUID: &str = "5b0a6e4c-1d2f-4a43-9d7e-0f2c3b4a5d6e";
const GP: HelpCmd = HelpCmd::Guestproperty;
const GC: HelpCmd = HelpCmd::Guestcontrol;
const CB: HelpCmd = HelpCmd::Clipboard;

// ---------------------------------------------------------------- guestproperty

#[test]
fn guestproperty_get() {
    assert_eq!(
        gp(&[
            "guestproperty",
            "get",
            UUID,
            "/VirtualBox/GuestInfo/Net/1/V4/IP"
        ]),
        GuestProperty::Get {
            vm: UUID.into(),
            name: "/VirtualBox/GuestInfo/Net/1/V4/IP".into(),
            verbose: false
        }
    );
    assert_eq!(
        gp(&["guestproperty", "get", "vm", "/VirtualBox/GuestAdd/Version"]),
        GuestProperty::Get {
            vm: "vm".into(),
            name: "/VirtualBox/GuestAdd/Version".into(),
            verbose: false
        }
    );
    for v in ["--verbose", "-verbose"] {
        assert_eq!(
            gp(&["guestproperty", "get", "vm", "/a", v]),
            GuestProperty::Get {
                vm: "vm".into(),
                name: "/a".into(),
                verbose: true
            }
        );
    }
}

#[test]
fn guestproperty_get_errors_exact_text() {
    let e = err(&["guestproperty", "get", "vm"]);
    assert_eq!(e.code, ExitCode::Syntax);
    let expected = format!(
        "{}VBoxManage: error: Incorrect parameters\n\nUsage:\n\n  VBoxManage guestproperty get <uuid | vmname> <property-name> [--verbose]\n",
        logo_text()
    );
    assert_eq!(render(&e), (String::new(), expected));
    assert_syntax(
        &["guestproperty", "get", "vm", "/a", "--bogus"],
        GP,
        help::HELP_SCOPE_GUESTPROPERTY_GET,
        "Incorrect parameters",
    );
    assert_syntax(
        &["guestproperty", "get", "vm", "/a", "--verbose", "x"],
        GP,
        help::HELP_SCOPE_GUESTPROPERTY_GET,
        "Incorrect parameters",
    );
}

#[test]
fn guestproperty_set_and_delete() {
    assert_eq!(
        gp(&[
            "guestproperty",
            "set",
            "vm",
            "/a/b",
            "value",
            "--flags",
            "TRANSIENT"
        ]),
        GuestProperty::Set {
            vm: "vm".into(),
            name: "/a/b".into(),
            value: Some("value".into()),
            flags: Some("TRANSIENT".into())
        }
    );
    assert_eq!(
        gp(&[
            "guestproperty",
            "set",
            "vm",
            "/a/b",
            "value",
            "-flags",
            "RDONLYGUEST"
        ]),
        GuestProperty::Set {
            vm: "vm".into(),
            name: "/a/b".into(),
            value: Some("value".into()),
            flags: Some("RDONLYGUEST".into())
        }
    );
    assert_eq!(
        gp(&["guestproperty", "set", "vm", "/a/b", "value"]),
        GuestProperty::Set {
            vm: "vm".into(),
            name: "/a/b".into(),
            value: Some("value".into()),
            flags: None
        }
    );
    assert_eq!(
        gp(&["guestproperty", "set", "vm", "/a/b"]),
        GuestProperty::Set {
            vm: "vm".into(),
            name: "/a/b".into(),
            value: None,
            flags: None
        }
    );
    let scope = help::HELP_SCOPE_GUESTPROPERTY_SET;
    assert_syntax(
        &["guestproperty", "set", "vm", "/a", "v", "--flags"],
        GP,
        scope,
        "Incorrect parameters",
    );
    assert_syntax(
        &["guestproperty", "set", "vm", "/a", "v", "--flag", "X"],
        GP,
        scope,
        "Incorrect parameters",
    );
    assert_syntax(
        &["guestproperty", "set", "vm"],
        GP,
        scope,
        "Incorrect parameters",
    );

    for sub in ["delete", "unset"] {
        assert_eq!(
            gp(&["guestproperty", sub, "vm", "/a"]),
            GuestProperty::Delete {
                vm: "vm".into(),
                name: "/a".into()
            }
        );
        assert_syntax(
            &["guestproperty", sub, "vm"],
            GP,
            help::HELP_SCOPE_GUESTPROPERTY_UNSET,
            "Incorrect parameters",
        );
    }
}

#[test]
fn guestproperty_enumerate() {
    assert_eq!(
        gp(&["guestproperty", "enumerate", UUID]),
        GuestProperty::Enumerate {
            vm: UUID.into(),
            patterns: String::new(),
            format: EnumFormat::default()
        }
    );
    assert_eq!(
        gp(&[
            "guestproperty",
            "enumerate",
            "vm",
            "/VirtualBox/GuestInfo/Net/*"
        ]),
        GuestProperty::Enumerate {
            vm: "vm".into(),
            patterns: "/VirtualBox/GuestInfo/Net/*".into(),
            format: EnumFormat::default()
        }
    );
    let g = gp(&[
        "guestproperty",
        "enum",
        "--no-timestamp",
        "vm",
        "--no-flags",
        "--relative",
        "--old-format",
        "--unsort",
        "a*",
        "--patterns",
        "b*",
        "c*",
    ]);
    assert_eq!(
        g,
        GuestProperty::Enumerate {
            vm: "vm".into(),
            patterns: "a*,b*,c*".into(),
            format: EnumFormat {
                sort: false,
                new_style: false,
                timestamp: false,
                abs_time: false,
                flags: false
            },
        }
    );
    let g = gp(&[
        "guestproperty",
        "enumerate",
        "vm",
        "--no-ts",
        "--ts",
        "--rel",
        "--abs",
        "-F",
        "-f",
        "-u",
        "-s",
        "-patterns",
        "x",
    ]);
    assert_eq!(
        g,
        GuestProperty::Enumerate {
            vm: "vm".into(),
            patterns: "x".into(),
            format: EnumFormat::default()
        }
    );

    let scope = help::HELP_SCOPE_GUESTPROPERTY_ENUMERATE;
    assert_syntax(
        &["guestproperty", "enumerate", "--old-format"],
        GP,
        scope,
        "No VM name or UUID was specified",
    );
    assert_getopt(
        &["guestproperty", "enumerate", "vm", "--bogus"],
        GP,
        scope,
        "Unknown option: --bogus",
    );
}

#[test]
fn guestproperty_wait() {
    assert_eq!(
        gp(&[
            "guestproperty",
            "wait",
            "vm",
            "/VirtualBox/GuestInfo/Net/*",
            "--timeout",
            "5000",
            "--fail-on-timeout"
        ]),
        GuestProperty::Wait {
            vm: "vm".into(),
            patterns: "/VirtualBox/GuestInfo/Net/*".into(),
            timeout_ms: 5000,
            fail_on_timeout: true
        }
    );
    assert_eq!(
        gp(&["guestproperty", "wait", "vm", "*", "-timeout", "7"]),
        GuestProperty::Wait {
            vm: "vm".into(),
            patterns: "*".into(),
            timeout_ms: 7,
            fail_on_timeout: false
        }
    );
    assert_eq!(
        gp(&["guestproperty", "wait", "vm", "*"]),
        GuestProperty::Wait {
            vm: "vm".into(),
            patterns: "*".into(),
            timeout_ms: INDEFINITE_WAIT,
            fail_on_timeout: false
        }
    );
    let scope = help::HELP_SCOPE_GUESTPROPERTY_WAIT;
    for bad in [
        &["guestproperty", "wait", "vm"][..],
        &["guestproperty", "wait", "vm", "*", "--timeout"],
        &["guestproperty", "wait", "vm", "*", "--timeout", "0x10"],
        &["guestproperty", "wait", "vm", "*", "--timeout", "5s"],
        &["guestproperty", "wait", "vm", "*", "--bogus"],
    ] {
        assert_syntax(bad, GP, scope, "Incorrect parameters");
    }
}

#[test]
fn guestproperty_subcommand_errors_and_help() {
    assert_syntax(
        &["guestproperty", "frob", "vm"],
        GP,
        help::SCOPE_GLOBAL,
        "Unknown subcommand: frob",
    );
    assert_help(&["guestproperty", "--help"], GP, help::SCOPE_GLOBAL);
    assert_help(
        &["guestproperty", "enumerate", "vm", "--help"],
        GP,
        help::HELP_SCOPE_GUESTPROPERTY_ENUMERATE,
    );
    let e = err(&["guestproperty"]);
    assert_eq!(e.code, ExitCode::Failure);
}

#[test]
fn guestproperty_ctx_scope() {
    let g = gp(&["guestproperty", "wait", "vm", "*"]);
    assert_eq!(g.ctx().scope, help::HELP_SCOPE_GUESTPROPERTY_WAIT);
}

// ------------------------------------------------------------- output golden

fn entry(name: &str, value: &str, ts: i64, flags: &str) -> GuestPropEntry {
    GuestPropEntry {
        name: name.into(),
        value: value.into(),
        timestamp: ts,
        flags: flags.into(),
    }
}

#[test]
fn get_output() {
    assert_eq!(guestprop::get_text("", 0, "", true), "No value set!\n");
    assert_eq!(
        guestprop::get_text("10.0.2.15", 5, "TRANSIENT", false),
        "Value: 10.0.2.15\n"
    );
    assert_eq!(
        guestprop::get_text(
            "10.0.2.15",
            1700000000123456789,
            "TRANSIENT, RDONLYGUEST",
            true
        ),
        "Value: 10.0.2.15\nTimestamp: 1700000000123456789\nFlags: TRANSIENT, RDONLYGUEST\n"
    );
}

#[test]
fn timestamp_and_duration_rendering() {
    assert_eq!(guestprop::format_timestamp(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(
        guestprop::format_timestamp(1_700_000_000_123_456_789),
        "2023-11-14T22:13:20.123Z"
    );
    assert_eq!(
        guestprop::format_timestamp(951_782_400_999_000_000),
        "2000-02-29T00:00:00.999Z"
    );
    assert_eq!(guestprop::format_timestamp(-1), "1969-12-31T23:59:59.999Z");
    assert_eq!(guestprop::format_duration(0), "PT0S");
    assert_eq!(guestprop::format_duration(1_500_000_000), "PT1.500S");
    assert_eq!(guestprop::format_duration(61_000_000_000), "PT1M1.000S");
    assert_eq!(
        guestprop::format_duration(3_600_000_000_000),
        "PT1H0M0.000S"
    );
    assert_eq!(
        guestprop::format_duration(86_400_000_000_000 + 5_000_000_000),
        "P1DT0H0M5.000S"
    );
    assert_eq!(
        guestprop::format_duration(8 * 86_400_000_000_000),
        "P1W1DT0H0M0.000S"
    );
    assert_eq!(guestprop::format_duration(-2_000_000), "-PT0.002S");
}

#[test]
fn enumerate_new_format() {
    let ts = 1_700_000_000_123_456_789;
    let entries = [
        entry("/VirtualBox/HostInfo/VBoxVer", "7.2.97", ts, ""),
        entry(
            "/VirtualBox/GuestInfo/Net/0/V4/IP",
            "10.0.2.15",
            ts,
            "TRANSIENT, RDONLYGUEST",
        ),
    ];
    let out = guestprop::enumerate_text(&entries, &EnumFormat::default(), 0);
    let name_w = 33;
    let width = name_w + 9 + 6;
    let l1 = format!(
        "{:<name_w$} = '10.0.2.15'",
        "/VirtualBox/GuestInfo/Net/0/V4/IP"
    );
    let l2 = format!("{:<name_w$} = '7.2.97'", "/VirtualBox/HostInfo/VBoxVer");
    let expected = format!(
        "{l1}{}@ 2023-11-14T22:13:20.123Z TRANSIENT, RDONLYGUEST\n{l2}{}@ 2023-11-14T22:13:20.123Z\n",
        " ".repeat(width - l1.len()),
        " ".repeat(width - l2.len()),
    );
    assert_eq!(out, expected);
    assert_eq!(
        out.lines().next().unwrap(),
        "/VirtualBox/GuestInfo/Net/0/V4/IP = '10.0.2.15' @ 2023-11-14T22:13:20.123Z TRANSIENT, RDONLYGUEST"
    );

    let unsorted = guestprop::enumerate_text(
        &entries,
        &EnumFormat {
            sort: false,
            ..EnumFormat::default()
        },
        0,
    );
    assert!(unsorted.starts_with("/VirtualBox/HostInfo/VBoxVer "));

    let no_ts = guestprop::enumerate_text(
        &entries,
        &EnumFormat {
            timestamp: false,
            ..EnumFormat::default()
        },
        0,
    );
    assert_eq!(
        no_ts,
        "/VirtualBox/GuestInfo/Net/0/V4/IP = '10.0.2.15'  TRANSIENT, RDONLYGUEST\n/VirtualBox/HostInfo/VBoxVer      = '7.2.97'\n"
    );
    let bare = guestprop::enumerate_text(
        &entries,
        &EnumFormat {
            timestamp: false,
            flags: false,
            ..EnumFormat::default()
        },
        0,
    );
    assert_eq!(
        bare,
        "/VirtualBox/GuestInfo/Net/0/V4/IP = '10.0.2.15'\n/VirtualBox/HostInfo/VBoxVer      = '7.2.97'\n"
    );

    let rel = guestprop::enumerate_text(
        &[entry("/a", "b", 1_000_000_000, "")],
        &EnumFormat {
            abs_time: false,
            ..EnumFormat::default()
        },
        62_500_000_000,
    );
    assert_eq!(rel, "/a = 'b' @ PT1M1.500S\n");
}

#[test]
fn enumerate_long_values_get_one_space() {
    let long = "x".repeat(40);
    let out = guestprop::enumerate_text(&[entry("/n", &long, 0, "")], &EnumFormat::default(), 0);
    assert_eq!(out, format!("/n = '{long}' @ 1970-01-01T00:00:00.000Z\n"));
}

#[test]
fn enumerate_old_format_and_empty() {
    let entries = [entry("/b", "2", 20, "TRANSIENT"), entry("/a", "1", 10, "")];
    let fmt = EnumFormat {
        new_style: false,
        ..EnumFormat::default()
    };
    assert_eq!(
        guestprop::enumerate_text(&entries, &fmt, 0),
        "Name: /a, value: 1, timestamp: 10, flags: \nName: /b, value: 2, timestamp: 20, flags: TRANSIENT\n"
    );
    assert_eq!(
        guestprop::enumerate_text(&[], &EnumFormat::default(), 0),
        "No properties found.\n"
    );
}

#[test]
fn wait_output() {
    assert_eq!(
        guestprop::wait_event_text(
            "/VirtualBox/GuestInfo/Net/0/V4/IP",
            "10.0.2.15",
            "TRANSIENT",
            false
        ),
        "Name: /VirtualBox/GuestInfo/Net/0/V4/IP, value: 10.0.2.15, flags: TRANSIENT\n"
    );
    assert_eq!(
        guestprop::wait_event_text("/a", "", "", true),
        "Property /a was deleted\n"
    );
    let t = guestprop::wait_timeout(true);
    assert_eq!(t.code, ExitCode::Syntax);
    assert_eq!(
        render(&t).1,
        "VBoxManage: error: Time out or interruption while waiting for a notification.\n"
    );
    assert_eq!(guestprop::wait_timeout(false).code, ExitCode::Success);
}

// ---------------------------------------------------------------- guestcontrol

#[test]
fn guestcontrol_run_vagrant() {
    let g = gc(&[
        "guestcontrol",
        "vm",
        "run",
        "--exe",
        "/bin/ls",
        "--username",
        "vagrant",
        "--password",
        "vagrant",
        "--wait-stdout",
        "--",
        "ls",
        "-la",
        "/",
    ]);
    assert_eq!(g.vm, "vm");
    assert_eq!(g.subcommand, "run");
    assert_eq!(g.scope, help::HELP_SCOPE_GUESTCONTROL_RUN);
    assert!(!g.anonymous);
    assert_eq!(g.credentials.username.as_deref(), Some("vagrant"));
    assert_eq!(
        g.credentials.password,
        vec![PasswordSource::Literal("vagrant".into())]
    );
    let GuestControlSub::Run(r) = &g.sub else {
        panic!("{g:?}")
    };
    assert_eq!(r.image, "/bin/ls");
    assert_eq!(r.args, vec!["ls", "-la", "/"]);
    assert_eq!(r.argv(), vec!["/bin/ls", "ls", "-la", "/"]);
    assert!(r.wait_stdout && r.wait_stderr);
    assert_eq!(r.timeout_ms, 0);
}

#[test]
fn guestcontrol_run_options() {
    let g = gc(&[
        "guestcontrol",
        "--verbose",
        "vm",
        "-v",
        "run",
        "--putenv",
        "A=1",
        "-E",
        "B",
        "--arg0",
        "zero",
        "--cwd",
        "/tmp",
        "--timeout",
        "500",
        "--unquoted-args",
        "--ignore-orphaned-processes",
        "--profile",
        "--no-profile",
        "--dos2unix",
        "--no-wait-stdout",
        "--no-wait-stderr",
        "--domain",
        "dom",
        "-q",
        "--",
        "/bin/sh",
        "-c",
        "echo hi",
    ]);
    assert_eq!(g.verbose, 1);
    assert_eq!(g.credentials.domain.as_deref(), Some("dom"));
    assert_eq!(
        g.notices,
        vec![(
            Stream::Stdout,
            Piece::Text("Warning: Deprecated option \"--no-profile\" specified\n".into())
        )]
    );
    let GuestControlSub::Run(r) = g.sub else {
        panic!()
    };
    assert_eq!(
        r,
        RunArgs {
            image: "/bin/sh".into(),
            arg0: Some("zero".into()),
            cwd: Some("/tmp".into()),
            env: vec!["A=1".into(), "B".into()],
            args: vec!["-c".into(), "echo hi".into()],
            timeout_ms: 500,
            unquoted_args: true,
            ignore_orphaned_processes: true,
            profile: true,
            transform: StreamTransform::Dos2Unix,
            wait_stdout: false,
            wait_stderr: false,
        }
    );
    assert_eq!(r.argv(), vec!["zero", "-c", "echo hi"]);
}

#[test]
fn guestcontrol_start_has_no_run_only_options() {
    let g = gc(&[
        "guestcontrol",
        "vm",
        "start",
        "--exe",
        "/bin/sleep",
        "--",
        "sleep",
        "10",
    ]);
    let GuestControlSub::Start(r) = g.sub else {
        panic!()
    };
    assert!(!r.wait_stdout && !r.wait_stderr);
    assert_eq!(r.args, vec!["sleep", "10"]);
    assert_getopt(
        &["guestcontrol", "vm", "start", "--wait-stdout", "/bin/x"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_START,
        "Unknown option: --wait-stdout",
    );
}

#[test]
fn guestcontrol_run_errors() {
    let scope = help::HELP_SCOPE_GUESTCONTROL_RUN;
    assert_syntax(
        &["guestcontrol", "vm", "run", "--username", "u"],
        GC,
        scope,
        "No executable specified!",
    );
    assert_getopt(
        &["guestcontrol", "vm", "run", "/bin/sh", "-c", "true"],
        GC,
        scope,
        "Unknown option: -c",
    );
    assert_syntax(
        &["guestcontrol", "vm", "run", "--exe", ""],
        GC,
        scope,
        "No executable specified!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "run", "--putenv", "=x", "/bin/ls"],
        GC,
        scope,
        "Invalid argument variable[=value]: '=x'",
    );
    assert_getopt(
        &["guestcontrol", "vm", "run", "--timeout", "abc", "/bin/ls"],
        GC,
        scope,
        "Invalid argument format: abc",
    );
    let e = err(&["guestcontrol", "vm", "run", "--exe"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert!(
        render(&e)
            .1
            .contains("VBoxManage: error: --exe: RTGetOpt: Command line option needs argument.\n")
    );
    assert_help(&["guestcontrol", "vm", "run", "--help"], GC, scope);
}

#[test]
fn guestcontrol_copy() {
    let g = gc(&[
        "guestcontrol",
        "vm",
        "copyto",
        "--target-directory",
        "/tmp",
        "/host/file",
        "--username",
        "u",
        "--password",
        "p",
    ]);
    assert_eq!(g.scope, help::HELP_SCOPE_GUESTCONTROL_COPYTO);
    // OPTS_FIRST: options after operands still count.
    let GuestControlSub::CopyTo(c) = &g.sub else {
        panic!()
    };
    assert_eq!(c.destination, "/tmp");
    assert_eq!(c.sources, vec!["/host/file"]);
    assert_eq!(
        g.credentials.password,
        vec![PasswordSource::Literal("p".into())]
    );

    let g = gc(&[
        "guestcontrol",
        "vm",
        "copyto",
        "--username",
        "u",
        "--password",
        "p",
        "--target-directory",
        "/tmp",
        "/host/file",
    ]);
    let GuestControlSub::CopyTo(c) = &g.sub else {
        panic!()
    };
    assert_eq!(c.sources, vec!["/host/file"]);
    assert_eq!(g.credentials.username.as_deref(), Some("u"));

    let g = gc(&[
        "guestcontrol",
        "vm",
        "copyfrom",
        "-R",
        "--follow",
        "-n",
        "-u",
        "/g/a",
        "/g/b",
        "/host/dst",
    ]);
    let GuestControlSub::CopyFrom(c) = &g.sub else {
        panic!()
    };
    assert_eq!(
        *c,
        CopyArgs {
            sources: vec!["/g/a".into(), "/g/b".into()],
            destination: "/host/dst".into(),
            dereference: true,
            no_replace: true,
            recursive: true,
            update: true,
        }
    );
    assert_eq!(
        g.notices,
        vec![(
            Stream::Stderr,
            Piece::Warning("--follow is deprecated; use --dereference instead.".into())
        )]
    );
    let g = gc(&[
        "guestcontrol",
        "vm",
        "copyfrom",
        "--dereference",
        "/g/a",
        "/h",
    ]);
    assert!(g.notices.is_empty());

    let scope = help::HELP_SCOPE_GUESTCONTROL_COPYTO;
    assert_syntax(
        &["guestcontrol", "vm", "copyto", "/only"],
        GC,
        scope,
        "No destination specified!",
    );
    // VBoxManage picks up the subcommand word itself as the single source.
    assert_syntax(
        &["guestcontrol", "vm", "copyto"],
        GC,
        scope,
        "No destination specified!",
    );
}

#[test]
fn guestcontrol_mkdir_rmdir_rm_mv() {
    for name in ["mkdir", "md", "createdir", "createdirectory"] {
        let g = gc(&[
            "guestcontrol",
            "vm",
            name,
            "--parents",
            "/tmp/a/b",
            "--username",
            "u",
            "--passwordfile",
            "/pw",
        ]);
        assert_eq!(g.subcommand, name);
        assert_eq!(g.scope, help::HELP_SCOPE_GUESTCONTROL_MKDIR);
        assert_eq!(
            g.sub,
            GuestControlSub::Mkdir {
                mode: 0,
                parents: true,
                dirs: vec!["/tmp/a/b".into()]
            }
        );
        assert_eq!(g.credentials.username.as_deref(), Some("u"));
        assert_eq!(
            g.credentials.password,
            vec![PasswordSource::File("/pw".into())]
        );
    }
    let g = gc(&[
        "guestcontrol",
        "vm",
        "mkdir",
        "--username",
        "u",
        "--passwordfile",
        "/pw",
        "--mode",
        "755",
        "--parents",
        "/tmp/a/b",
    ]);
    assert_eq!(
        g.sub,
        GuestControlSub::Mkdir {
            mode: 755,
            parents: true,
            dirs: vec!["/tmp/a/b".into()]
        }
    );
    assert_eq!(
        g.credentials.password,
        vec![PasswordSource::File("/pw".into())]
    );
    assert_syntax(
        &["guestcontrol", "vm", "mkdir", "-P"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_MKDIR,
        "No directory to create specified!",
    );

    for name in ["rmdir", "removedir", "removedirectory"] {
        assert_eq!(
            gc(&["guestcontrol", "vm", name, "-R", "/x"]).sub,
            GuestControlSub::Rmdir {
                recursive: true,
                dirs: vec!["/x".into()]
            }
        );
    }
    assert_syntax(
        &["guestcontrol", "vm", "rmdir"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_RMDIR,
        "No directory to remove specified!",
    );

    for name in ["rm", "removefile", "erase", "del", "delete"] {
        assert_eq!(
            gc(&["guestcontrol", "vm", name, "/a", "/b"]).sub,
            GuestControlSub::Rm {
                files: vec!["/a".into(), "/b".into()]
            }
        );
    }
    assert_eq!(
        gc(&["guestcontrol", "vm", "rm"]).sub,
        GuestControlSub::Rm { files: vec![] }
    );
    assert_getopt(
        &["guestcontrol", "vm", "rm", "--force", "/a"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_RM,
        "Invalid option -f",
    );

    for name in ["mv", "move", "ren", "rename"] {
        assert_eq!(
            gc(&["guestcontrol", "vm", name, "/a", "/b", "/dir"]).sub,
            GuestControlSub::Mv {
                sources: vec!["/a".into(), "/b".into()],
                destination: "/dir".into()
            }
        );
    }
    let scope = help::HELP_SCOPE_GUESTCONTROL_MV;
    assert_syntax(
        &["guestcontrol", "vm", "mv"],
        GC,
        scope,
        "No source(s) to move specified!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "mv", "/a"],
        GC,
        scope,
        "No destination specified!",
    );
}

#[test]
fn guestcontrol_mktemp_mount_fsinfo_stat() {
    for name in ["mktemp", "createtemp", "createtemporary"] {
        assert_eq!(
            gc(&[
                "guestcontrol",
                "vm",
                name,
                "--directory",
                "--secure",
                "--mode",
                "700",
                "--tmpdir",
                "/var/tmp",
                "fooXXX"
            ])
            .sub,
            GuestControlSub::Mktemp {
                template: "fooXXX".into(),
                mode: 700,
                directory: true,
                secure: true,
                tmpdir: Some("/var/tmp".into())
            }
        );
    }
    let scope = help::HELP_SCOPE_GUESTCONTROL_MKTEMP;
    assert_syntax(
        &["guestcontrol", "vm", "mktemp", "-D"],
        GC,
        scope,
        "No template specified!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "mktemp", "aXXX"],
        GC,
        scope,
        "Creating temporary files is currently not supported!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "mktemp", "-D", "aXXX", "bXXX"],
        GC,
        scope,
        "More than one template specified!",
    );

    assert_eq!(
        gc(&["guestcontrol", "vm", "mount"]).sub,
        GuestControlSub::Mount
    );
    assert_getopt(
        &["guestcontrol", "vm", "mount", "x"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_MOUNT,
        "Invalid parameter 'x'",
    );

    for name in ["df", "fsinfo"] {
        assert_eq!(
            gc(&["guestcontrol", "vm", name, "-h", "--total", "/", "/home"]).sub,
            GuestControlSub::FsInfo {
                human_readable: true,
                total: true,
                paths: vec!["/".into(), "/home".into()]
            }
        );
    }
    assert_eq!(
        gc(&["guestcontrol", "vm", "fsinfo", "--help", "/"]).sub,
        GuestControlSub::FsInfo {
            human_readable: true,
            total: false,
            paths: vec!["/".into()]
        }
    );
    assert_syntax(
        &["guestcontrol", "vm", "fsinfo"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_FSINFO,
        "No path specified to query information for!",
    );

    let g = gc(&["guestcontrol", "vm", "stat", "/etc/passwd"]);
    assert_eq!(
        g.sub,
        GuestControlSub::Stat {
            paths: vec!["/etc/passwd".into()]
        }
    );
    assert_eq!(g.credentials.username, None);
    let scope = help::HELP_SCOPE_GUESTCONTROL_STAT;
    assert_syntax(
        &["guestcontrol", "vm", "stat"],
        GC,
        scope,
        "Nothing to stat!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "stat", "--format", "%s", "/x"],
        GC,
        scope,
        "Command \"%s\" not implemented yet!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "stat", "--terse", "/x"],
        GC,
        scope,
        "Command \"--terse\" not implemented yet!",
    );
}

#[test]
fn guestcontrol_session_commands() {
    let g = gc(&["guestcontrol", "vm", "closesession", "--all"]);
    assert!(g.anonymous);
    assert_eq!(
        g.sub,
        GuestControlSub::CloseSession {
            session_id: None,
            session_name: Some("*".into())
        }
    );
    assert_eq!(
        gc(&["guestcontrol", "vm", "closesession", "--session-id", "3"]).sub,
        GuestControlSub::CloseSession {
            session_id: Some(3),
            session_name: None
        }
    );
    let scope = help::HELP_SCOPE_GUESTCONTROL_CLOSESESSION;
    assert_syntax(
        &["guestcontrol", "vm", "closesession"],
        GC,
        scope,
        "No session ID specified!",
    );
    assert_syntax(
        &[
            "guestcontrol",
            "vm",
            "closesession",
            "--session-id",
            "4294967295",
        ],
        GC,
        scope,
        "No session ID specified!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "closesession", "--all", "-i", "2"],
        GC,
        scope,
        "Either session ID or name (pattern) must be specified",
    );
    assert_getopt(
        &["guestcontrol", "vm", "closesession", "x"],
        GC,
        scope,
        "Invalid parameter 'x'",
    );

    let g = gc(&[
        "guestcontrol",
        "vm",
        "closesession",
        "--all",
        "--username",
        "bob",
        "--password",
        "pw",
        "--domain",
        "d",
        "--passwordfile",
        "f",
    ]);
    assert_eq!(g.credentials, Credentials::default());
    assert_eq!(
        g.notices,
        vec![
            (
                Stream::Stderr,
                Piece::Warning("The --username|-u option is ignored by 'closesession'".into())
            ),
            (
                Stream::Stderr,
                Piece::Warning("The --password option is ignored by 'closesession'".into())
            ),
            (
                Stream::Stderr,
                Piece::Warning("The --domain option is ignored by 'closesession'".into())
            ),
            (
                Stream::Stderr,
                Piece::Warning("The --password-file|-p option is ignored by 'closesession'".into())
            ),
        ]
    );
    // Before the subcommand the common options are taken without warnings.
    let g = gc(&[
        "guestcontrol",
        "--username",
        "bob",
        "vm",
        "closesession",
        "--all",
    ]);
    assert_eq!(g.credentials.username.as_deref(), Some("bob"));
    assert!(g.notices.is_empty());

    assert_eq!(
        gc(&[
            "guestcontrol",
            "vm",
            "closeprocess",
            "--session-name",
            "s*",
            "12",
            "0x10",
            "7 "
        ])
        .sub,
        GuestControlSub::CloseProcess {
            session_id: None,
            session_name: Some("s*".into()),
            pids: vec![12, 16, 7]
        }
    );
    let scope = help::HELP_SCOPE_GUESTCONTROL_CLOSEPROCESS;
    assert_syntax(
        &["guestcontrol", "vm", "closeprocess", "-i", "1", "0"],
        GC,
        scope,
        "Invalid PID value: 0",
    );
    assert_syntax(
        &["guestcontrol", "vm", "closeprocess", "-i", "1", "12x"],
        GC,
        scope,
        "Error parsing PID value: VWRN_TRAILING_CHARS",
    );
    assert_syntax(
        &["guestcontrol", "vm", "closeprocess", "-i", "1", "abc"],
        GC,
        scope,
        "Error parsing PID value: VERR_NO_DIGITS",
    );
    assert_syntax(
        &[
            "guestcontrol",
            "vm",
            "closeprocess",
            "-i",
            "1",
            "99999999999",
        ],
        GC,
        scope,
        "Error parsing PID value: VWRN_NUMBER_TOO_BIG",
    );
    assert_syntax(
        &["guestcontrol", "vm", "closeprocess", "-i", "1"],
        GC,
        scope,
        "At least one PID must be specified to kill!",
    );
    assert_syntax(
        &["guestcontrol", "vm", "closeprocess", "5"],
        GC,
        scope,
        "No session ID specified!",
    );

    for (w, l) in [
        ("sessions", (false, true, false, false)),
        ("SESS", (false, true, false, false)),
        ("processes", (false, true, true, false)),
        ("procs", (false, true, true, false)),
        ("files", (false, true, false, true)),
        ("all", (true, false, false, false)),
    ] {
        assert_eq!(
            gc(&["guestcontrol", "vm", "list", w]).sub,
            GuestControlSub::List {
                all: l.0,
                sessions: l.1,
                processes: l.2,
                files: l.3
            }
        );
    }
    let scope = help::HELP_SCOPE_GUESTCONTROL_LIST;
    assert_syntax(
        &["guestcontrol", "vm", "list"],
        GC,
        scope,
        "Missing list name",
    );
    assert_syntax(
        &["guestcontrol", "vm", "list", "things"],
        GC,
        scope,
        "Unknown list: 'things'",
    );

    assert_eq!(
        gc(&["guestcontrol", "vm", "watch", "--timeout", "10"]).sub,
        GuestControlSub::Watch { timeout_ms: 10 }
    );
    assert_eq!(
        gc(&["guestcontrol", "vm", "watch"]).sub,
        GuestControlSub::Watch {
            timeout_ms: INDEFINITE_WAIT
        }
    );
    assert_getopt(
        &["guestcontrol", "vm", "watch", "x"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_WATCH,
        "Invalid parameter 'x'",
    );
}

#[test]
fn guestcontrol_updatega_and_waitrunlevel() {
    for name in ["updatega", "updateadditions", "updateguestadditions"] {
        let g = gc(&[
            "guestcontrol",
            "vm",
            name,
            "--source",
            "/x.iso",
            "--wait-start",
        ]);
        assert_eq!(g.scope, help::HELP_SCOPE_GUESTCONTROL_UPDATEGA);
        assert_eq!(
            g.sub,
            GuestControlSub::UpdateGa {
                source: Some("/x.iso".into()),
                args: vec![],
                reboot: false,
                verify: false,
                wait_ready: false,
                wait_start: true
            }
        );
    }
    assert_eq!(
        gc(&[
            "guestcontrol",
            "vm",
            "updatega",
            "--verify",
            "--wait-ready",
            "/y.iso",
            "--",
            "/l:1033"
        ])
        .sub,
        GuestControlSub::UpdateGa {
            source: Some("/y.iso".into()),
            args: vec!["/l:1033".into()],
            reboot: true,
            verify: true,
            wait_ready: true,
            wait_start: false
        }
    );
    assert_eq!(
        gc(&["guestcontrol", "vm", "updatega", "--source", "/x.iso", "a1"]).sub,
        GuestControlSub::UpdateGa {
            source: Some("/x.iso".into()),
            args: vec!["a1".into()],
            reboot: false,
            verify: false,
            wait_ready: false,
            wait_start: false
        }
    );
    assert_getopt(
        &["guestcontrol", "vm", "updatega", "--timeout", "5"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_UPDATEGA,
        "Invalid option case 1002",
    );

    for name in ["waitrunlevel", "waitforrunlevel"] {
        assert_eq!(
            gc(&["guestcontrol", "vm", name, "--timeout", "30000", "Desktop"]).sub,
            GuestControlSub::WaitRunLevel {
                run_level: Some(RunLevel::Desktop),
                timeout_ms: 30000
            }
        );
    }
    let g = gc(&["guestcontrol", "vm", "waitrunlevel"]);
    assert_eq!(
        g.sub,
        GuestControlSub::WaitRunLevel {
            run_level: None,
            timeout_ms: INDEFINITE_WAIT
        }
    );
    let deferred = g.ctx().syntax("Missing run level to wait for");
    assert_eq!(
        render(&deferred).1,
        syntax_text(
            GC,
            help::HELP_SCOPE_GUESTCONTROL_WAITRUNLEVEL,
            "Missing run level to wait for"
        )
    );
    assert_syntax(
        &["guestcontrol", "vm", "waitrunlevel", "kernel"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_WAITRUNLEVEL,
        "Invalid run level specified. Valid values are: system, userland, desktop",
    );
}

#[test]
fn guestcontrol_global_errors_and_help() {
    let g = help::SCOPE_GLOBAL;
    assert_syntax(&["guestcontrol", "vm"], GC, g, "Missing sub-command");
    assert_syntax(
        &["guestcontrol", "--username", "u"],
        GC,
        g,
        "Missing VM name and sub-command",
    );
    assert_syntax(
        &["guestcontrol", "vm", "frob"],
        GC,
        g,
        "Unknown sub-command: 'frob'",
    );
    assert_syntax(
        &["guestcontrol", "vm", "cp", "a", "b"],
        GC,
        g,
        "Unknown sub-command: 'cp'",
    );
    assert_getopt(
        &["guestcontrol", "--bogus", "vm", "run"],
        GC,
        g,
        "Unknown option: --bogus",
    );
    let e = err(&["guestcontrol", "vm", "--username"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert!(render(&e).1.contains(
        "VBoxManage: error: --username: RTGetOpt: Command line option needs argument.\n"
    ));
    assert_help(&["guestcontrol", "--help"], GC, g);
    assert_help(
        &["guestcontrol", "vm", "stat", "-h"],
        GC,
        help::HELP_SCOPE_GUESTCONTROL_STAT,
    );
}

#[test]
fn guestcontrol_password_resolution() {
    let g = gc(&[
        "guestcontrol",
        "vm",
        "--password",
        "a",
        "--passwordfile",
        "/f",
        "stat",
        "--password",
        "b",
        "--user",
        "x",
        "/p",
    ]);
    assert_eq!(g.credentials.username.as_deref(), Some("x"));
    let (pw, warnings) = g
        .credentials
        .resolve_password(&mut |f: &str| {
            assert_eq!(f, "/f");
            Ok("fromfile".to_string())
        })
        .unwrap();
    assert_eq!(pw.as_deref(), Some("b"));
    assert_eq!(
        warnings,
        vec![(
            Stream::Stderr,
            Piece::Warning("Password is given more than once.".into())
        )]
    );
    let none = Credentials::default()
        .resolve_password(&mut |_| unreachable!())
        .unwrap();
    assert_eq!(none, (None, vec![]));
}

#[test]
fn guestcontrol_ctx_for_username_check() {
    let g = gc(&["guestcontrol", "vm", "run", "--username", "", "/bin/true"]);
    assert_eq!(g.credentials.username.as_deref(), Some(""));
    let e = g.ctx().syntax("No user name specified!");
    assert_eq!(
        render(&e).1,
        syntax_text(
            GC,
            help::HELP_SCOPE_GUESTCONTROL_RUN,
            "No user name specified!"
        )
    );
}

// ------------------------------------------------------------------- clipboard

#[test]
fn clipboard_set() {
    for (v, m) in [
        ("disabled", ClipboardMode::Disabled),
        ("HostToGuest", ClipboardMode::HostToGuest),
        ("guesttohost", ClipboardMode::GuestToHost),
        ("bidirectional", ClipboardMode::Bidirectional),
    ] {
        let c = cb(&["clipboard", "vm", "set-mode", v]);
        assert_eq!(
            c,
            Clipboard {
                vm: "vm".into(),
                scope: help::HELP_SCOPE_CLIPBOARD_SET_MODE,
                sub: ClipboardSub::SetMode(m)
            }
        );
    }
    let scope = help::HELP_SCOPE_CLIPBOARD_SET_MODE;
    assert_syntax(
        &["clipboard", "vm", "set-mode"],
        CB,
        scope,
        "Missing argument to 'set-mode'.",
    );
    assert_syntax(
        &["clipboard", "vm", "set-mode", "a", "b"],
        CB,
        scope,
        "Too many arguments to 'set-mode'.",
    );
    assert_syntax(
        &["clipboard", "vm", "set-mode", "both"],
        CB,
        scope,
        "Invalid 'set-mode' argument 'both'.",
    );

    for (v, b) in [
        ("on", true),
        ("Enabled", true),
        ("1", true),
        ("off", false),
        ("no", false),
        ("0", false),
    ] {
        assert_eq!(
            cb(&["clipboard", "vm", "set-filetransfers", v]).sub,
            ClipboardSub::SetFileTransfers(b)
        );
    }
    assert_syntax(
        &["clipboard", "vm", "set-filetransfers", "maybe"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_SET_FILETRANSFERS,
        "Invalid 'set-filetransfers' argument 'maybe'.",
    );
}

#[test]
fn clipboard_copy_paste_formats_reset_serve() {
    assert_eq!(
        cb(&["clipboard", "vm", "copy"]).sub,
        ClipboardSub::Copy {
            format: CLIPBOARD_DEFAULT_FORMAT.into(),
            format_specified: false,
            raw: false,
            timeout_ms: INDEFINITE_WAIT,
            verbosity: 0
        }
    );
    assert_eq!(
        cb(&[
            "clipboard",
            "vm",
            "copy",
            "--format",
            "text/html",
            "--raw",
            "--timeout",
            "100",
            "-v",
            "--verbose"
        ])
        .sub,
        ClipboardSub::Copy {
            format: "text/html".into(),
            format_specified: true,
            raw: true,
            timeout_ms: 100,
            verbosity: 2
        }
    );
    assert_failure(
        &["clipboard", "vm", "copy", "--raw"],
        "--raw requires --format; generic binary clipboard data is not supported.",
    );
    assert_failure(
        &["clipboard", "vm", "copy", "--format", ""],
        "Clipboard MIME type must not be empty.",
    );
    assert_syntax(
        &["clipboard", "vm", "copy", "file.txt"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_COPY,
        "The clipboard copy command reads data from standard input; use 'clipboard <vm> transfer offer' for file transfers.",
    );

    assert_eq!(
        cb(&["clipboard", "vm", "paste"]).sub,
        ClipboardSub::Paste {
            format: None,
            timeout_ms: INDEFINITE_WAIT,
            verbosity: 0
        }
    );
    assert_eq!(
        cb(&[
            "clipboard",
            "vm",
            "paste",
            "--format",
            "image/bmp",
            "--wait",
            "9"
        ])
        .sub,
        ClipboardSub::Paste {
            format: Some("image/bmp".into()),
            timeout_ms: 9,
            verbosity: 0
        }
    );
    assert_failure(
        &["clipboard", "vm", "paste", "--format", ""],
        "Clipboard MIME type must not be empty.",
    );
    assert_syntax(
        &["clipboard", "vm", "paste", "out"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_PASTE,
        "The clipboard paste command writes data to standard output; use 'clipboard <vm> transfer receive' for file transfers.",
    );

    assert_eq!(
        cb(&["clipboard", "vm", "formats", "--machinereadable"]).sub,
        ClipboardSub::Formats {
            machine_readable: true
        }
    );
    assert_getopt(
        &["clipboard", "vm", "formats", "x"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_FORMATS,
        "Invalid parameter 'x'",
    );
    assert_eq!(
        cb(&["clipboard", "vm", "reset", "ignored"]).sub,
        ClipboardSub::Reset
    );
    assert_eq!(
        cb(&["clipboard", "vm", "serve", "--timeout", "5", "-v"]).sub,
        ClipboardSub::Serve {
            timeout_ms: 5,
            verbosity: 1
        }
    );
    assert_help(
        &["clipboard", "vm", "serve", "--help"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_SERVE,
    );
}

#[test]
fn clipboard_listen() {
    assert_eq!(
        cb(&["clipboard", "vm", "listen"]).sub,
        ClipboardSub::Listen {
            events: ClipboardEvent::ALL.to_vec(),
            format: ListenFormat::Human,
            timeout_ms: INDEFINITE_WAIT,
            count: u32::MAX,
            verbosity: 0
        }
    );
    assert_eq!(
        cb(&[
            "clipboard",
            "vm",
            "listen",
            "--events",
            "source,,REQUEST,data-changed",
            "--format",
            "JSON",
            "--count",
            "3",
            "--timeout",
            "1000"
        ])
        .sub,
        ClipboardSub::Listen {
            events: vec![
                ClipboardEvent::SourceChanged,
                ClipboardEvent::DataRequested,
                ClipboardEvent::DataChanged
            ],
            format: ListenFormat::Json,
            timeout_ms: 1000,
            count: 3,
            verbosity: 0
        }
    );
    let ClipboardSub::Listen { format, count, .. } = cb(&[
        "clipboard",
        "vm",
        "listen",
        "--machinereadable",
        "--count",
        "0",
    ])
    .sub
    else {
        panic!()
    };
    assert_eq!((format, count), (ListenFormat::MachineReadable, u32::MAX));

    let e = err(&["clipboard", "vm", "listen", "--format", "xml"]);
    assert_eq!(e.code, ExitCode::Syntax);
    assert_eq!(
        render(&e),
        (
            String::new(),
            "VBoxManage: error: Invalid --format argument 'xml'.\n".into()
        )
    );
    let e = err(&["clipboard", "vm", "listen", "--events", "source,bogus"]);
    assert_eq!(
        render(&e).1,
        "VBoxManage: error: Invalid --events argument 'source,bogus'.\n"
    );
    let e = err(&["clipboard", "vm", "listen", "--events", ","]);
    assert_eq!(
        render(&e).1,
        "VBoxManage: error: Invalid --events argument ','.\n"
    );
}

#[test]
fn clipboard_transfer() {
    let all = help::HELP_SCOPE_CLIPBOARD_TRANSFER_OFFER
        | help::HELP_SCOPE_CLIPBOARD_TRANSFER_RECEIVE
        | help::HELP_SCOPE_CLIPBOARD_TRANSFER_LIST
        | help::HELP_SCOPE_CLIPBOARD_TRANSFER_CANCEL
        | help::HELP_SCOPE_CLIPBOARD_TRANSFER_STATUS;
    assert_syntax(
        &["clipboard", "vm", "transfer"],
        CB,
        all,
        "Missing clipboard transfer subcommand.",
    );

    for w in ["offer", "send"] {
        let c = cb(&[
            "clipboard",
            "vm",
            "transfer",
            w,
            "-R",
            "--timeout",
            "10",
            "/a",
            "/b",
        ]);
        assert_eq!(c.scope, help::HELP_SCOPE_CLIPBOARD_TRANSFER_OFFER);
        assert_eq!(
            c.sub,
            ClipboardSub::TransferOffer {
                sources: vec!["/a".into(), "/b".into()],
                recursive: true,
                timeout_ms: 10,
                verbosity: 0
            }
        );
    }
    let scope = help::HELP_SCOPE_CLIPBOARD_TRANSFER_OFFER;
    assert_syntax(
        &["clipboard", "vm", "transfer", "offer"],
        CB,
        scope,
        "Missing source path for clipboard transfer offer.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "offer", ""],
        CB,
        scope,
        "Empty source path for clipboard transfer offer.",
    );

    for w in ["receive", "recv"] {
        assert_eq!(
            cb(&["clipboard", "vm", "transfer", w, "-v", "/dst"]).sub,
            ClipboardSub::TransferReceive {
                destination: "/dst".into(),
                timeout_ms: INDEFINITE_WAIT,
                verbosity: 1
            }
        );
    }
    let scope = help::HELP_SCOPE_CLIPBOARD_TRANSFER_RECEIVE;
    assert_syntax(
        &["clipboard", "vm", "transfer", "receive"],
        CB,
        scope,
        "Missing destination path for clipboard transfer receive.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "receive", "/a", "/b"],
        CB,
        scope,
        "Too many destination paths specified.",
    );

    assert_eq!(
        cb(&[
            "clipboard",
            "vm",
            "transfer",
            "list",
            "--direction",
            "To-Host"
        ])
        .sub,
        ClipboardSub::TransferList {
            direction: TransferDirection::ToHost,
            verbosity: 0
        }
    );
    assert_failure(
        &["clipboard", "vm", "transfer", "list", "--direction", "up"],
        "Invalid clipboard transfer direction 'up'. Use any, to-guest, or to-host.",
    );
    assert_failure(
        &["clipboard", "vm", "transfer", "list", "--direction", ""],
        "Clipboard transfer direction must not be empty.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "list", "x"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_TRANSFER_LIST,
        "The clipboard transfer list command takes no positional operands.",
    );

    let c = cb(&["clipboard", "vm", "transfer", "cancel"]);
    assert_eq!(
        (c.scope, c.sub),
        (
            help::HELP_SCOPE_CLIPBOARD_TRANSFER_CANCEL,
            ClipboardSub::TransferCancel { transfer_id: 0 }
        )
    );
    assert_eq!(
        cb(&["clipboard", "vm", "transfer", "7", "cancel"]).sub,
        ClipboardSub::TransferCancel { transfer_id: 7 }
    );
    assert_eq!(
        cb(&["clipboard", "vm", "transfer", "0x2", "status", "--wait"]).sub,
        ClipboardSub::TransferStatus {
            transfer_id: 2,
            wait: true
        }
    );
    assert_eq!(
        cb(&["clipboard", "vm", "transfer", "status"]).sub,
        ClipboardSub::TransferStatus {
            transfer_id: 0,
            wait: false
        }
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "cancel", "x"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_TRANSFER_CANCEL,
        "The clipboard transfer cancel command takes no positional operands.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "status", "x"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_TRANSFER_STATUS,
        "The clipboard transfer status command takes no positional operands.",
    );
    assert_failure(
        &["clipboard", "vm", "transfer", "abc"],
        "Invalid clipboard transfer ID 'abc'.",
    );
    assert_failure(
        &["clipboard", "vm", "transfer", "0", "cancel"],
        "Invalid clipboard transfer ID '0'.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "5"],
        CB,
        all,
        "Missing clipboard transfer action.",
    );
    assert_syntax(
        &["clipboard", "vm", "transfer", "5", "pause"],
        CB,
        all,
        "Unknown clipboard transfer action 'pause'.",
    );
    assert_help(
        &["clipboard", "vm", "transfer", "status", "--help"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_TRANSFER_STATUS,
    );
}

#[test]
fn clipboard_errors() {
    assert_syntax(
        &["clipboard", "vm"],
        CB,
        help::SCOPE_GLOBAL,
        "No subcommand specified",
    );
    assert_syntax(
        &["clipboard", "vm", "frob"],
        CB,
        help::SCOPE_GLOBAL,
        "Unknown subcommand: frob",
    );
    assert_help(&["clipboard", "vm", "--help"], CB, help::SCOPE_GLOBAL);
    assert_getopt(
        &["clipboard", "vm", "copy", "--bogus"],
        CB,
        help::HELP_SCOPE_CLIPBOARD_COPY,
        "Unknown option: --bogus",
    );
    let c = cb(&["clipboard", "vm", "reset"]);
    assert_eq!(c.ctx(), {
        let mut x = Ctx::new(CB);
        x.set_subcommand(help::HELP_SCOPE_CLIPBOARD_RESET);
        x
    });
}
