// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! What `VBoxManage` asks of `oxy`, call by call, and what it says about it.

use std::path::Path;
use std::process::{Command, Output, Stdio};

struct H {
    dir: tempfile::TempDir,
}

impl H {
    fn new() -> H {
        H { dir: tempfile::tempdir().unwrap() }
    }

    fn path(&self, p: &str) -> String {
        self.dir.path().join(p).display().to_string()
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let d = self.dir.path();
        let mut c = Command::new(env!("CARGO_BIN_EXE_VBoxManage"));
        c.args(args).current_dir(d).stdin(Stdio::null()).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
        for (k, v) in [("OXY_HOME", "oxy"), ("VBOX_USER_HOME", "vbox"), ("HOME", ""), ("XDG_RUNTIME_DIR", "run"), ("XDG_CONFIG_HOME", "config")] {
            c.env(k, d.join(v));
        }
        c.env("OXY_BIN", fake_oxy::oxy());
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

    fn fails(&self, args: &[&str]) -> String {
        let o = self.cmd(args).output().unwrap();
        assert!(!o.status.success(), "{args:?} should fail: {o:?}");
        said(&o).1
    }

    /// The calls since the last look.
    fn calls(&self) -> Vec<String> {
        let home = self.dir.path().join("oxy");
        let v = fake_oxy::calls(&home).iter().map(|c| c.join(" ")).collect();
        let _ = std::fs::write(home.join("calls"), "");
        v
    }

    fn spec(&self, vm: &str, key: &str) -> String {
        let o = Command::new(fake_oxy::oxy()).args(["get", vm, key]).env("OXY_HOME", self.dir.path().join("oxy")).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn machine(&self, name: &str, ostype: &str) {
        self.ok(&["createvm", "--name", name, "--ostype", ostype, "--register"]);
    }

    fn running(&self, name: &str, ostype: &str) {
        self.machine(name, ostype);
        self.ok(&["startvm", name, "--type", "headless"]);
        self.calls();
    }
}

fn said(o: &Output) -> (String, String) {
    (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn a_forced_reboot_leaves_the_machine_running() {
    let h = H::new();
    h.running("m", "Debian_64");
    h.ok(&["controlvm", "m", "reboot", "--force"]);
    assert!(h.ok(&["showvminfo", "m", "--machinereadable"]).0.contains("VMState=\"running\""));
    let calls = h.calls();
    assert!(calls.iter().any(|c| c.starts_with("reset ")) && !calls.iter().any(|c| c.starts_with("stop ")), "{calls:?}");
}

#[test]
fn a_setting_without_effect_is_said_once_on_the_command_that_makes_it() {
    let h = H::new();
    h.machine("m", "Windows10_64");
    let (out, err) = h.ok(&["modifyvm", "m", "--accelerate3d", "on"]);
    assert!(out.is_empty() && err.contains("VBoxManage: warning: ") && err.contains("--accelerate3d"), "{out}{err}");
    // What Vagrant and Packer take for a failure of a command that ended well.
    assert!(!err.contains("error:"), "{err}");
    for again in [&["startvm", "m", "--type", "headless"][..], &["controlvm", "m", "poweroff"], &["modifyvm", "m", "--memory", "512"]] {
        let (_, err) = h.ok(again);
        assert!(!err.contains("accelerate3d"), "{again:?}: {err}");
    }
    h.ok(&["modifyvm", "m", "--accelerate3d", "off"]);
    assert!(h.ok(&["modifyvm", "m", "--accelerate3d", "on"]).1.contains("--accelerate3d"), "set again, said again");
}

#[test]
fn a_window_opens_where_there_is_a_session_and_the_type_asks_for_one() {
    let h = H::new();
    h.machine("m", "Debian_64");
    let screen = |h: &H| h.calls().iter().filter(|c| c.starts_with("screen ")).count();
    let start = |args: &[&str], session: bool| {
        let mut c = h.cmd(&[&["startvm", "m"], args].concat());
        if session {
            c.env("WAYLAND_DISPLAY", "wayland-9");
        }
        let (out, err) = h.ran(c);
        assert!(out.contains("has been successfully started."), "{out}");
        h.ok(&["controlvm", "m", "poweroff"]);
        (screen(&h), err)
    };
    assert_eq!(start(&["--type", "headless"], true).0, 0);
    assert_eq!(start(&["--type", "gui"], true).0, 1);
    assert_eq!(start(&[], true).0, 1);
    let (n, err) = start(&["--type", "gui"], false);
    assert!(n == 0 && err.contains("warning:") && err.contains("no graphical session"), "{err}");
    h.ok(&["modifyvm", "m", "--default-frontend", "headless"]);
    assert_eq!(start(&[], true).0, 0, "the machine's own default");
    let mut c = h.cmd(&["startvm", "m", "--type", "gui"]);
    c.env("DISPLAY", ":9").env("OXY_SIM_NO_VIEWER", "1");
    let (_, err) = h.ran(c);
    assert!(err.contains("warning:") && err.contains("VNC viewer"), "{err}");
}

#[test]
fn a_linux_guest_that_asks_for_3d_or_monitors_gets_the_card_that_has_them() {
    let h = H::new();
    h.machine("m", "Ubuntu_64");
    h.ok(&["modifyvm", "m", "--graphicscontroller", "vmsvga"]);
    assert_eq!(h.spec("m", "display.model"), "vga");
    let (_, err) = h.ok(&["modifyvm", "m", "--monitorcount", "2", "--accelerate3d", "on"]);
    assert!(!err.contains("no effect") && err.contains("cannot be saved"), "{err}");
    let of = |k: &str| h.spec("m", &format!("display.{k}"));
    assert_eq!((of("model"), of("monitors"), of("acceleration")), ("virtio-gpu".into(), "2".into(), "true".into()));
    h.ok(&["startvm", "m", "--type", "headless"]);
    h.ok(&["controlvm", "m", "setvideomodehint", "1280", "800", "32"]);
    assert_eq!(of("mode"), "1280x800");
    assert!(h.fails(&["controlvm", "m", "setvideomodehint", "1280", "800", "32", "1"]).contains("first monitor"));

    h.machine("w", "Windows10_64");
    assert!(h.ok(&["modifyvm", "w", "--monitorcount", "2"]).1.contains("--monitorcount"));
    h.ok(&["startvm", "w", "--type", "headless"]);
    assert!(h.fails(&["controlvm", "w", "setvideomodehint", "1280", "800", "32"]).contains("VBOX_E_NOT_SUPPORTED"));
}

#[test]
fn text_that_begins_with_a_dash_reaches_the_guest() {
    let h = H::new();
    h.running("m", "Debian_64");
    std::fs::write(h.path("t"), "--json").unwrap();
    h.ok(&["controlvm", "m", "keyboardputstring", "-la"]);
    h.ok(&["controlvm", "m", "keyboardputfile", &h.path("t")]);
    h.ok(&["guestproperty", "set", "m", "/a", "-1x"]);
    assert_eq!(h.ok(&["guestproperty", "get", "m", "/a"]).0, "Value: -1x\n");
    h.ok(&["snapshot", "m", "take", "s", "--description", "-d"]);
    let calls = h.calls();
    let has = |w: &str| calls.iter().any(|c| c.contains(w));
    assert!(has(" -- -la") && has(" -- --json"), "{calls:?}");
}

#[test]
fn network_settings_the_engine_has_no_place_for_are_said_or_refused() {
    let h = H::new();
    let (_, err) = h.ok(&["natnetwork", "add", "--netname", "n", "--network", "10.0.9.0/24", "--ipv6", "on", "--ipv6-prefix", "fd17::/64"]);
    assert!(err.contains("warning:") && err.contains("IPv6"), "{err}");
    let (_, err) = h.ok(&["natnetwork", "modify", "--netname", "n", "--port-forward-6", "a:tcp:[]:1022:[fd17::5]:22"]);
    assert!(err.contains("warning:") && err.contains("--port-forward-6"), "{err}");
    h.calls();
    h.ok(&["natnetwork", "modify", "--netname", "n", "--network", "10.0.8.0/24", "--dhcp", "off"]);
    let calls = h.calls();
    assert!(calls.iter().any(|c| c == "net create natnet-n --kind private --subnet 10.0.8.0/24 --no-dhcp"), "{calls:?}");

    h.ok(&["hostonlyif", "create"]);
    assert!(h.fails(&["hostonlyif", "ipconfig", "vboxnet0", "--ipv6", "fd17::1"]).contains("IPv6"));
    assert!(h.fails(&["hostonlyif", "ipconfig", "vboxnet0", "--dhcp"]).contains("DHCP"));
    h.calls();
    let (_, err) = h.ok(&["hostonlyif", "ipconfig", "vboxnet0", "--ip", "172.28.0.1", "--netmask", "255.255.0.0"]);
    let calls = h.calls();
    assert!(err.is_empty() && calls.iter().any(|c| c == "net create hostonly-vboxnet0 --kind host --subnet 172.28.0.0/16"), "{err}{calls:?}");
    assert!(h.ok(&["hostonlyif", "ipconfig", "vboxnet0", "--ip", "172.28.0.9"]).1.contains("172.28.0.1"), "the engine's address is the first");
    let dhcp = ["dhcpserver", "add", "--ifname", "vboxnet0", "--server-ip", "172.28.0.2", "--netmask", "255.255.0.0", "--lower-ip", "172.28.0.3", "--upper-ip", "172.28.0.99", "--enable"];
    let (_, err) = h.ok(&dhcp);
    assert!(err.contains("warning:") && err.contains("--lower-ip") && err.contains("--upper-ip"), "{err}");
    assert!(h.ok(&["dhcpserver", "modify", "--ifname", "vboxnet0", "--disable"]).1.contains("--disable"));
}

#[test]
fn a_camera_is_the_guests_until_it_is_taken_back_or_powered_off() {
    let h = H::new();
    h.machine("m", "Ubuntu_64");
    h.ok(&["modifyvm", "m", "--usb-ohci", "off", "--usb-ehci", "off", "--usb-xhci", "off", "--mouse", "ps2"]);
    h.ok(&["startvm", "m", "--type", "headless"]);
    assert!(h.fails(&["controlvm", "m", "webcam", "attach", "/dev/video0"]).contains("USB"), "no USB controller");
    h.ok(&["controlvm", "m", "poweroff"]);
    h.ok(&["modifyvm", "m", "--usb-xhci", "on"]);
    h.ok(&["startvm", "m", "--type", "headless"]);
    h.ok(&["controlvm", "m", "webcam", "attach", "/dev/video2"]);
    assert_eq!((h.spec("m", "camera.enabled"), h.spec("m", "camera.device")), ("true".into(), "/dev/video2".into()));
    h.ok(&["controlvm", "m", "clipboard", "mode", "bidirectional"]);
    assert_eq!(h.spec("m", "camera.enabled"), "true", "a settings change keeps it");
    assert_eq!(h.ok(&["controlvm", "m", "webcam", "list"]).0, "/dev/video2\n");
    h.ok(&["controlvm", "m", "webcam", "detach", "/dev/video2"]);
    assert_eq!(h.spec("m", "camera.enabled"), "false");
}

#[test]
fn the_clipboard_command_reads_and_writes_the_guests_text() {
    let h = H::new();
    h.running("m", "Ubuntu_64");
    let copy = |text: &str| {
        let mut c = h.cmd(&["clipboard", "m", "copy"]);
        std::fs::write(h.path("in"), text).unwrap();
        c.stdin(std::fs::File::open(h.path("in")).unwrap());
        c.output().unwrap()
    };
    assert!(said(&copy("x")).1.contains("set-mode"), "sharing is off");
    h.ok(&["clipboard", "m", "set-mode", "bidirectional"]);
    assert_eq!(h.spec("m", "agent.clipboard"), "both");
    assert!(copy("-one\ntwo").status.success());
    assert_eq!(h.ok(&["clipboard", "m", "paste"]).0, "-one\ntwo");
    assert!(h.ok(&["clipboard", "m", "formats"]).0.contains("text/plain"));
    h.ok(&["clipboard", "m", "reset"]);
    assert_eq!(h.ok(&["clipboard", "m", "paste"]).0, "");
    assert!(h.fails(&["clipboard", "m", "transfer", "list"]).contains("text only"));
}

#[test]
fn a_usb_filter_takes_the_unit_it_names_and_no_other() {
    let h = H::new();
    h.machine("m", "Ubuntu_64");
    h.ok(&["modifyvm", "m", "--usb-xhci", "on"]);
    let add = |n: &str, args: &[&str]| h.ok(&[&["usbfilter", "add", n, "--target", "m", "--name", "f"], args].concat()).1;
    assert_eq!(add("0", &["--vendorid", "0781", "--productid", "5567", "--serialnumber", "4C53A1"]), "");
    assert_eq!(h.spec("m", "usb.0.host"), "0781:5567/4C53A1");
    assert_eq!(add("1", &["--port", "1-2.3"]), "");
    assert_eq!(h.spec("m", "usb.1.host"), "1-2.3");
    assert!(add("2", &["--vendorid", "0781", "--productid", "5568", "--serialnumber", "4C*"]).contains("USB filter"));
    assert_eq!(h.spec("m", "usb.2.host"), "");
}

#[test]
fn a_child_disk_finds_a_parent_elsewhere_through_the_engine() {
    let h = H::new();
    let (base, child) = (h.path("bases/b.vdi"), h.path("x/y/z/c.vdi"));
    h.ok(&["createmedium", "disk", "--filename", &base, "--size", "8"]);
    h.ok(&["createmedium", "disk", "--filename", &child, "--diffparent", &base]);
    h.machine("m", "Debian_64");
    h.ok(&["storagectl", "m", "--name", "S", "--add", "sata"]);
    h.ok(&["storageattach", "m", "--storagectl", "S", "--port", "0", "--type", "hdd", "--medium", &child]);
    h.calls();
    std::fs::create_dir(h.path("moved")).unwrap();
    h.ok(&["modifymedium", "disk", &base, "--move", &h.path("moved")]);
    let calls = h.calls();
    assert!(calls.iter().any(|c| *c == format!("disk link {child} {}", h.path("moved/b.vdi"))), "{calls:?}");
    h.ok(&["startvm", "m", "--type", "headless"]);
    assert!(!h.calls().iter().any(|c| c.starts_with("disk link")), "told once");
    let files: Vec<_> = std::fs::read_dir(h.path("x/y/z")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(files, ["c.vdi"], "nothing is put beside it");
}

#[test]
fn what_the_engine_says_at_a_start_is_passed_on() {
    let h = H::new();
    h.machine("m", "Debian_64");
    let mut c = h.cmd(&["startvm", "m", "--type", "headless"]);
    c.env("OXY_SIM_FAIL_START", "could not open /dev/kvm: Permission denied");
    let err = said(&c.output().unwrap()).1;
    assert!(err.contains("could not open /dev/kvm") && err.contains("run: sudo oxy setup kvm"), "{err}");
    let mut c = h.cmd(&["startvm", "m", "--type", "headless"]);
    c.env("OXY_SIM_START_WARNING", "the firmware cannot boot from this controller");
    assert!(h.ran(c).1.contains("warning: the firmware cannot boot from this controller"));
}

#[test]
fn a_missing_engine_is_named_with_what_to_do() {
    let h = H::new();
    let mut c = h.cmd(&["createvm", "--name", "m", "--register"]);
    c.env("OXY_BIN", "/nowhere/oxy");
    let err = said(&c.output().unwrap()).1;
    assert!(err.contains("/nowhere/oxy") && err.contains("OXY_BIN"), "{err}");
    let bin = h.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_VBoxManage"), bin.join("VBoxManage")).unwrap();
    let mut c = Command::new(bin.join("VBoxManage"));
    c.args(["createvm", "--name", "m", "--register"]).env_clear().env("HOME", h.dir.path()).env("PATH", &bin);
    let err = said(&c.output().unwrap()).1;
    assert!(err.contains("oxy was not found") && err.contains("OXY_BIN"), "{err}");
    assert!(!Path::new(&h.path("VirtualBox VMs/m")).exists(), "a machine that was not made leaves nothing");
}
