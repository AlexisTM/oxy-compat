// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! oxy-client against the engine in an isolated home.

use std::path::Path;

use oxy_client::{Code, Oxy};

fn client(bin: &Path, d: &Path) -> Oxy {
    Oxy::new(bin)
        .with_env("OXY_TEST", "1")
        .with_env("OXY_HOME", d.join("home").to_str().unwrap())
        .with_env("HOME", d.to_str().unwrap())
        .with_env("XDG_RUNTIME_DIR", d.join("run").to_str().unwrap())
}

#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn command_line_results_and_errors_are_typed() {
    let bin = fake_oxy::engine();
    let d = tempfile::tempdir().unwrap();
    let o = client(&bin, d.path());
    let r = o.apply_toml("name = \"m1\"\nos = \"dos\"\nmemory = \"64M\"\n", false).unwrap();
    assert_eq!(r["action"], "created");
    let show = o.show("m1").unwrap();
    assert_eq!(show["name"], "m1");
    assert_eq!(show["spec"]["memory"], 67108864);
    o.set("m1", &["cpu.count=2".into()]).unwrap();
    assert_eq!(o.show("m1").unwrap()["cpus"], 2);
    let e = o.show("nope").unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    assert_eq!(e.exit, 3);
    let e = o.set("m1", &["cpu.cout=2".into()]).unwrap_err();
    assert_eq!(e.code, Code::InvalidSpec);
    assert_eq!(e.details[0].code, "unknown_key");
    assert_eq!(o.list().unwrap().len(), 1);
}
