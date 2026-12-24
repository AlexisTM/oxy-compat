// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! What `vmrun` and `ovftool` ask of `oxy`, call by call, and what they say about it.

use std::process::{Command, Output, Stdio};

struct H {
    dir: tempfile::TempDir,
}

impl H {
    fn new() -> H {
        H { dir: tempfile::tempdir().unwrap() }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let d = self.dir.path();
        let mut c = Command::new(env!("CARGO_BIN_EXE_vmrun"));
        c.args(args).current_dir(d).stdin(Stdio::null()).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env_remove("OXY_VMWARE_QUIET");
        for (k, v) in [("OXY_HOME", "oxy"), ("OXY_VMWARE_HOME", "vmw"), ("HOME", ""), ("XDG_RUNTIME_DIR", "run"), ("XDG_CONFIG_HOME", "config")] {
            c.env(k, d.join(v));
        }
        c.env("OXY_BIN", fake_oxy::oxy()).env("OXY_VMWARE_BRIDGE", "br7");
        c
    }

    fn ran(&self, mut c: Command) -> (String, String) {
        let o = c.output().unwrap();
        let (out, err) = said(&o);
        assert!(o.status.success(), "{c:?}\n{out}\n{err}");
        (out, err)
    }

    fn ok(&self, args: &[&str]) -> (String, String) {
        self.ran(self.cmd(args))
    }

    fn calls(&self) -> Vec<String> {
        let home = self.dir.path().join("oxy");
        let v = fake_oxy::calls(&home).iter().map(|c| c.join(" ")).collect();
        let _ = std::fs::write(home.join("calls"), "");
        v
    }

    fn spec(&self, key: &str) -> serde_json::Value {
        let o = Command::new(fake_oxy::oxy()).args(["ls", "--json"]).env("OXY_HOME", self.dir.path().join("oxy")).output().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        v[0].pointer(&format!("/spec/{key}")).cloned().unwrap_or_default()
    }

    fn vmx(&self, guest: &str, more: &str) -> String {
        let p = self.dir.path().join("a.vmx");
        std::fs::write(&p, format!("config.version = \"8\"\nvirtualHW.version = \"19\"\ndisplayName = \"a\"\nguestOS = \"{guest}\"\nmemsize = \"512\"\n{more}")).unwrap();
        p.display().to_string()
    }
}

fn said(o: &Output) -> (String, String) {
    (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn notes_come_again_only_for_what_changed_in_the_vmx() {
    let h = H::new();
    let vmx = h.vmx("debian12-64", "");
    let mut c = h.cmd(&["start", &vmx, "nogui"]);
    c.env("OXY_SIM_FAIL_START", "no memory left");
    let (out, err) = said(&c.output().unwrap());
    assert!(out == "Error: no memory left\n" && err.contains("note: svga.present"), "{out}{err}");
    assert!(err.ends_with("Error: no memory left\n"), "Packer shows standard error alone: {err}");
    h.ok(&["deleteVM", &vmx]);
    let vmx = h.vmx("debian12-64", "");
    let (out, err) = h.ok(&["start", &vmx, "nogui"]);
    assert!(out.is_empty() && err.contains("note: svga.present"), "{out}{err}");
    h.ok(&["stop", &vmx, "hard"]);
    assert_eq!(h.ok(&["start", &vmx, "nogui"]).1, "");
    h.ok(&["stop", &vmx, "hard"]);
    h.vmx("debian12-64", "vwdt.present = \"TRUE\"\n");
    let err = h.ok(&["start", &vmx, "nogui"]).1;
    assert!(err.starts_with("note: vwdt.present") && err.lines().count() == 1, "{err}");
}

#[test]
fn a_window_opens_unless_nogui() {
    let h = H::new();
    let vmx = h.vmx("debian12-64", "");
    for (args, session, windows) in [(&["nogui"][..], true, 0), (&["gui"], true, 1), (&[], true, 1), (&["gui"], false, 0)] {
        let mut c = h.cmd(&[&["start", vmx.as_str()], args].concat());
        if session {
            c.env("DISPLAY", ":9");
        }
        let err = h.ran(c).1;
        assert_eq!(h.calls().iter().filter(|c| c.starts_with("screen ")).count(), windows, "{args:?}");
        assert_eq!(err.contains("no graphical session"), !session, "{err}");
        h.ok(&["stop", &vmx, "hard"]);
    }
}

#[test]
fn text_that_begins_with_a_dash_reaches_the_guest() {
    let h = H::new();
    let vmx = h.vmx("debian12-64", "");
    h.ok(&["start", &vmx, "nogui"]);
    h.ok(&["typeKeystrokesInGuest", &vmx, "-rf"]);
    h.ok(&["writeVariable", &vmx, "guestVar", "v", "-x y"]);
    assert_eq!(h.ok(&["readVariable", &vmx, "guestVar", "v"]).0, "-x y\n");
    h.ok(&["snapshot", &vmx, "-s"]);
    h.ok(&["deleteSnapshot", &vmx, "-s"]);
}

#[test]
fn clipboard_usb_serials_and_bridged_adapters_reach_the_engine() {
    let h = H::new();
    let vmx = h.vmx(
        "debian12-64",
        "usb_xhci.present = \"TRUE\"\nusb.autoConnect.device0 = \"vid:0x0781 pid:0x5567 serialnum:4C53A1\"\nethernet0.present = \"TRUE\"\nethernet0.connectionType = \"bridged\"\nisolation.tools.copy.disable = \"TRUE\"\n",
    );
    h.ok(&["start", &vmx, "nogui"]);
    assert_eq!(h.spec("usb/0/host"), "0781:5567/4C53A1");
    assert_eq!(h.spec("net/0/network"), "bridge:br7");
    assert_eq!(h.spec("agent/clipboard"), "to-guest");
}

#[test]
fn tools_come_as_a_disc_on_windows_and_as_an_update_on_linux() {
    let h = H::new();
    let vmx = h.vmx("windows10-64", "sata0.present = \"TRUE\"\nsata0:1.present = \"TRUE\"\nsata0:1.deviceType = \"cdrom-image\"\n");
    h.ok(&["start", &vmx, "nogui"]);
    h.calls();
    assert!(h.ok(&["installTools", &vmx]).1.contains("setup"));
    assert!(h.calls().iter().any(|c| c.starts_with("tools install ")));
    h.ok(&["stop", &vmx, "hard"]);
    h.vmx("debian12-64", "");
    h.ok(&["start", &vmx, "nogui"]);
    h.ok(&["installTools", &vmx]);
    assert!(h.calls().iter().any(|c| c.starts_with("agent update ")));
}

#[test]
fn a_full_clone_is_one_call() {
    let h = H::new();
    std::fs::write(h.dir.path().join("d.vmdk"), "# Disk DescriptorFile\nversion=1\ncreateType=\"monolithicFlat\"\nRW 2048 FLAT \"d-flat.vmdk\" 0\n").unwrap();
    let vmx = h.vmx("debian12-64", "scsi0.present = \"TRUE\"\nscsi0:0.present = \"TRUE\"\nscsi0:0.fileName = \"d.vmdk\"\n");
    h.ok(&["clone", &vmx, h.dir.path().join("k/k.vmx").to_str().unwrap(), "full"]);
    let calls = h.calls();
    assert!(calls.iter().any(|c| c.starts_with("clone ")) && !calls.iter().any(|c| c.starts_with("disk convert")), "{calls:?}");
}
