// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The vboxwebsrv binary, and a zeep client when python3 with zeep is installed.

mod common;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

fn have_zeep() -> bool {
    Command::new("python3").args(["-I", "-c", "import zeep"]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[test]
#[ignore = "NOT RUN: needs python3 with zeep (cargo test -p oxy-svc --test binaries -- --ignored)"]
fn zeep_client() {
    assert!(have_zeep(), "NOT RUN: python3 has no zeep");
    let env = common::start();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/py/zeep_client.py");
    let out = Command::new("python3").arg("-I").arg(script).arg(&env.url).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "zeep client failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains("ZEEP OK"), "{stdout}");
}

fn sigterm(pid: u32) {
    // SAFETY: sending a signal to a child we spawned.
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
}

#[test]
fn vboxwebsrv_binary() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("vboxwebsrv.pid");
    let help = Command::new(env!("CARGO_BIN_EXE_vboxwebsrv")).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stderr).contains("--check-interval, -i:  Frequency of timeout checks in seconds (5)."));
    let mut child = Command::new(env!("CARGO_BIN_EXE_vboxwebsrv"))
        .args(["-H", "127.0.0.1", "-p", "0", "-A", "null", "-t", "60", "--pidfile"])
        .arg(&pidfile)
        .env("VBOX_USER_HOME", dir.path().join("vbox"))
        .env("HOME", dir.path())
        .env("OXY_BIN", fake_oxy::oxy())
        .env("OXY_TEST", "1")
        .env("OXY_HOME", dir.path().join("oxy"))
        .env("XDG_RUNTIME_DIR", dir.path().join("run"))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let port = loop {
        let l = lines.next().expect("log line").unwrap();
        if let Some(i) = l.find("port = ") {
            break l[i + 7..].split(',').next().unwrap().trim().to_string();
        }
    };
    assert!(pidfile.exists());
    let url = format!("http://127.0.0.1:{port}/");
    let body = common::envelope("IWebsessionManager_logon", &[("username", "a"), ("password", "b")]);
    let r = ureq::post(&url).send_string(&body).unwrap().into_string().unwrap();
    assert!(r.contains("IWebsessionManager_logonResponse"), "{r}");
    let wsdl = ureq::get(&format!("{url}?wsdl")).call().unwrap().into_string().unwrap();
    assert_eq!(wsdl.len(), oxy_svc::api::VBOXWEB_WSDL.len());
    sigterm(child.id());
    let st = child.wait().unwrap();
    assert!(st.success(), "{st:?}");
    assert!(!pidfile.exists());
}
