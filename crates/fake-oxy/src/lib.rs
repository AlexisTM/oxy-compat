// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! What the tests run in place of the engine. The binary of this crate stands in for `oxy`: it
//! runs no guest and keeps machines, networks and disks as entries in files. The tests that need
//! the engine itself are marked ignored and run only when somebody asks for them.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Turns the engine tests on; `OXY_BIN` then names an `oxy` built with its simulated runtime.
pub const ENGINE_TESTS: &str = "OXY_ENGINE_TESTS";

/// The `oxy` a test drives: the fake, or the engine when [`ENGINE_TESTS`] is set.
pub fn oxy() -> PathBuf {
    if std::env::var_os(ENGINE_TESTS).is_some() { engine() } else { fake() }
}

/// The engine, for a test the fake cannot serve. Without the variables the test fails and says
/// what it lacks: it is ignored by default and never passes unrun.
pub fn engine() -> PathBuf {
    let asked = std::env::var_os(ENGINE_TESTS).is_some();
    match std::env::var_os("OXY_BIN").map(PathBuf::from).filter(|p| asked && p.is_file()) {
        Some(p) => p,
        None => panic!("NOT RUN: this test needs the engine: set {ENGINE_TESTS}=1 and OXY_BIN to an oxy built with its simulated runtime"),
    }
}

/// A real guest test's variable: the engine, an image or a folder.
pub fn guest_test_path(name: &str) -> PathBuf {
    assert!(std::env::var_os("OXY_REAL_GUESTS").is_some(), "NOT RUN: this test boots a real guest: set OXY_REAL_GUESTS=1");
    match std::env::var_os(name).map(PathBuf::from).filter(|p| p.exists()) {
        Some(p) => p,
        None => panic!("NOT RUN: {name} has to name an existing file or folder"),
    }
}

/// The fake's binary, built when the test run has not done so.
fn fake() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let me = std::env::current_exe().expect("the test's own path");
        let release = me.parent().and_then(Path::parent).is_some_and(|d| d.ends_with("release"));
        let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        c.args(["build", "--quiet", "--message-format=json", "-p", "fake-oxy", "--bin", "fake-oxy"]).current_dir(env!("CARGO_MANIFEST_DIR"));
        if release {
            c.arg("--release");
        }
        let o = c.output().expect("cargo");
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find_map(|v| v["executable"].as_str().map(PathBuf::from))
            .unwrap_or_else(|| panic!("the fake oxy did not build:\n{}", String::from_utf8_lossy(&o.stderr)))
    })
    .clone()
}

/// The command lines the fake got in this home, oldest first, without `--json`.
pub fn calls(home: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(home.join("calls")).unwrap_or_default();
    text.lines().map(|l| serde_json::from_str(l).expect("a recorded call")).collect()
}

/// 260 bytes with the outline of a DER certificate, which is what the engine looks at in a key
/// file, and `fill` where the content would be.
pub fn certificate(fill: u8) -> Vec<u8> {
    let mut c = vec![0x30, 0x82, 1, 0, 0x30, 0x82, 0, 247, 2, 1, 1];
    c.extend([0x30, 0].repeat(5));
    c.extend([0xa3, 0x82, 0, 230]);
    c.resize(c.len() + 230, fill);
    c.extend([0x30, 0, 3, 1, 0]);
    c
}
