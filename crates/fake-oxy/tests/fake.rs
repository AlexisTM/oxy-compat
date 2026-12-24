// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! The fake keeps to the rules of the command line it stands for.

use std::process::{Command, Output};

fn oxy(d: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fake-oxy")).args(args).env("OXY_HOME", d).env("OXY_OUTPUT", "json").output().unwrap()
}

#[test]
fn options_and_text_are_told_apart_as_the_engine_does() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("m.toml"), "name = \"m\"\nos = \"linux\"\nmemory = \"1G\"\n").unwrap();
    assert!(oxy(t.path(), &["apply", "-f", t.path().join("m.toml").to_str().unwrap()]).status.success());
    assert!(oxy(t.path(), &["start", "m", "--no-wait"]).status.success());
    assert_eq!(oxy(t.path(), &["type", "m", "-x"]).status.code(), Some(2));
    assert!(oxy(t.path(), &["type", "m", "--", "-x"]).status.success());
    assert_eq!(oxy(t.path(), &["show", "gone"]).status.code(), Some(3));
    let v: serde_json::Value = serde_json::from_slice(&oxy(t.path(), &["show", "m"]).stdout).unwrap();
    assert_eq!((&v["state"], &v["spec"]["memory"]), (&"running".into(), &(1u64 << 30).into()));
    assert_eq!(fake_oxy::calls(t.path()).len(), 6);
}
