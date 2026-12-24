// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VBoxManage` on the real engine with a guest that runs the engine's
//! agent: a copy of the Debian 13 image, the agent handed over on a second
//! disk and installed over the serial console. Runs only with
//! `OXY_REAL_GUESTS=1` and the paths in `OXY_BIN`, `OXY_AGENT_BIN` and `OXY_IMAGE_DEBIAN`.
//!
//! Covers what the simulated runtime cannot: snapshots of a running and a
//! stopped guest, save and resume, guest properties and guest control with
//! user switching, a clone that boots, and a NAT port forward round trip.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A variable the guest writes, as efivarfs names it.
const VAR: &str = "OxyTest-6b1c5e2a-0102-4304-8506-000000000001";
const VAR_OWNER: &str = "6b1c5e2a-0102-4304-8506-000000000001";

const ROOT_PW: &str = "vbox-test-pw";

struct H {
    dir: tempfile::TempDir,
    oxy: PathBuf,
}

impl H {
    fn p(&self, rel: &str) -> String {
        self.dir.path().join(rel).display().to_string()
    }

    fn cmd(&self, exe: &Path, args: &[&str], stdin: Option<&str>) -> (i32, String, String) {
        let d = self.dir.path();
        let mut c = Command::new(exe);
        c.args(args)
            .env("OXY_BIN", &self.oxy)
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("VBOX_USER_HOME", d.join("vbox"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .env("XDG_CONFIG_HOME", d.join("config"))
            .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut ch = c.spawn().unwrap();
        if let Some(s) = stdin {
            ch.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
        }
        let o = ch.wait_with_output().unwrap();
        (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    }

    fn vbm(&self, args: &[&str]) -> (i32, String, String) {
        self.cmd(Path::new(env!("CARGO_BIN_EXE_VBoxManage")), args, None)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (c, o, e) = self.vbm(args);
        assert_eq!(c, 0, "{args:?}:\n{o}\n{e}");
        o
    }

    fn mr(&self, vm: &str) -> String {
        self.ok(&["showvminfo", vm, "--machinereadable"])
    }

    fn state(&self, vm: &str) -> String {
        let m = self.mr(vm);
        m.lines().find_map(|l| l.strip_prefix("VMState=\"")).unwrap_or("").trim_end_matches('"').to_string()
    }

    /// Runs a shell command in the guest as root through `guestcontrol`.
    fn sh(&self, vm: &str, script: &str) -> (i32, String) {
        let (c, o, e) = self.vbm(&["guestcontrol", vm, "run", "--username", "root", "--password", ROOT_PW, "--exe", "/bin/sh", "--", "sh", "-c", script]);
        (c, format!("{o}{e}"))
    }

    fn wait_agent(&self, vm: &str, secs: u64) {
        let t = Instant::now();
        loop {
            let (c, o) = self.sh(vm, "echo agent-up");
            if c == 0 && o.contains("agent-up") {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(secs), "no agent in {vm}: {o}");
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

impl Drop for H {
    fn drop(&mut self) {
        for vm in ["deb", "deb-clone"] {
            let _ = self.vbm(&["controlvm", vm, "poweroff"]);
        }
    }
}

struct Console {
    buf: Arc<Mutex<String>>,
    w: UnixStream,
}

impl Console {
    fn attach(path: &str) -> Console {
        let t = Instant::now();
        let s = loop {
            match UnixStream::connect(path) {
                Ok(s) => break s,
                Err(e) => {
                    assert!(t.elapsed() < Duration::from_secs(30), "console {path}: {e}");
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        };
        let buf = Arc::new(Mutex::new(String::new()));
        let (b, mut r) = (buf.clone(), s.try_clone().unwrap());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = r.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                b.lock().unwrap().push_str(&String::from_utf8_lossy(&chunk[..n]));
            }
        });
        Console { buf, w: s }
    }

    fn text(&self) -> String {
        self.buf.lock().unwrap().clone()
    }

    fn send(&mut self, s: &str) {
        self.w.write_all(s.as_bytes()).unwrap();
    }

    fn expect(&self, from: usize, what: &str, secs: u64) {
        let t = Instant::now();
        loop {
            let text = self.text();
            if text.get(from..).is_some_and(|x| x.contains(what)) {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(secs), "no `{what}` on the console; tail:\n{}", &text[text.len().saturating_sub(2000)..]);
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Whether the engine finds a TPM emulator.
fn swtpm() -> bool {
    std::env::var_os("OXY_SWTPM_BIN").is_some() || std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("swtpm").exists()))
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
#[ignore = "NOT RUN: boots real guests (make test-guests, variables in docs/guest-images.md)"]
fn debian_with_the_agent_through_vboxmanage() {
    let image = fake_oxy::guest_test_path("OXY_IMAGE_DEBIAN").display().to_string();
    let (oxy, agent) = (fake_oxy::guest_test_path("OXY_BIN"), fake_oxy::guest_test_path("OXY_AGENT_BIN"));
    let h = H { dir: tempfile::Builder::new().prefix("vbox-real").tempdir().unwrap(), oxy };
    let t0 = Instant::now();
    h.ok(&["clonemedium", &image, &h.p("deb.vdi"), "--format", "VDI"]);
    let bin = std::fs::read(&agent).unwrap();
    let mut raw = bin.clone();
    raw.resize(bin.len().div_ceil(1 << 20) << 20, 0);
    std::fs::write(h.p("agent.img"), &raw).unwrap();
    h.ok(&["convertfromraw", &h.p("agent.img"), &h.p("agent.vdi"), "--format", "VDI"]);
    h.ok(&["createvm", "--name", "deb", "--ostype", "Debian_64", "--register"]);
    let console = h.p("deb-console.sock");
    h.ok(&[
        "modifyvm", "deb", "--memory", "1024", "--cpus", "2", "--firmware", "efi", "--chipset", "ich9", "--vram", "256", "--nic1", "nat", "--nictype1", "82540EM",
        "--uart1", "0x3f8", "4", "--uartmode1", "server", &console, "--audio-enabled", "on", "--audio-controller", "hda", "--audio-out", "off",
    ]);

    let tpm = swtpm();
    if tpm {
        h.ok(&["modifyvm", "deb", "--tpm-type", "2.0"]);
    } else {
        eprintln!("no swtpm (PATH or OXY_SWTPM_BIN): the TPM is not checked");
    }
    h.ok(&["storagectl", "deb", "--name", "SATA", "--add", "sata", "--controller", "IntelAhci", "--portcount", "4"]);
    h.ok(&["storageattach", "deb", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.p("deb.vdi")]);
    // The agent disk sits on a second SATA controller, its own PCI function.
    h.ok(&["storagectl", "deb", "--name", "SATA2", "--add", "sata", "--controller", "IntelAhci", "--portcount", "1"]);
    h.ok(&["storageattach", "deb", "--storagectl", "SATA2", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.p("agent.vdi")]);
    h.ok(&["startvm", "deb", "--type", "headless"]);

    // First boot: answer the image's questions, log in, install the agent.
    let mut c = Console::attach(&console);
    let mut at = 0;
    loop {
        let text = c.text();
        let fresh = text.get(at..).unwrap_or("").to_string();
        if fresh.contains("login:") {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(400), "no login prompt; tail:\n{}", &text[text.len().saturating_sub(3000)..]);
        if fresh.contains("root password") {
            at = text.len();
            c.send(&format!("{ROOT_PW}\n"));
        } else if fresh.contains("Press any key") || fresh.contains("empty to skip") {
            at = text.len();
            c.send("\n");
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    eprintln!("login prompt after {:?}", t0.elapsed());
    let at = c.text().len();
    c.send("root\n");
    c.expect(at, "Password:", 30);
    let at = c.text().len();
    c.send(&format!("{ROOT_PW}\n"));
    c.expect(at, "# ", 30);
    let at = c.text().len();
    c.send(&format!(
        "D=$(lsblk -dno NAME,SIZE | awk '$2==\"{}M\"{{print $1; exit}}'); head -c {} /dev/$D > /usr/local/bin/oxy-agent && chmod 755 /usr/local/bin/oxy-agent && printf '[Service]\\nExecStart=/usr/local/bin/oxy-agent\\nRestart=always\\n[Install]\\nWantedBy=multi-user.target\\n' >/etc/systemd/system/oxy-agent.service && systemctl daemon-reload && systemctl enable --now oxy-agent && printf '[Match]\\nName=e*\\n[Network]\\nDHCP=yes\\n' >/etc/systemd/network/80-oxy.network && systemctl enable --now systemd-networkd && systemctl restart systemd-networkd && useradd -m tester && echo tester:tpw | chpasswd && echo AGENT-$((6*7))-INSTALLED\n",
        raw.len() >> 20,
        bin.len()
    ));
    c.expect(at, "AGENT-42-INSTALLED", 120);
    drop(c);
    h.wait_agent("deb", 90);
    eprintln!("agent up after {:?}", t0.elapsed());

    // Guest properties: the agent's facts under VirtualBox's names, host-set values.
    let t = Instant::now();
    let ip = loop {
        let (_, o, _) = h.vbm(&["guestproperty", "get", "deb", "/VirtualBox/GuestInfo/Net/0/V4/IP"]);
        if let Some(v) = o.strip_prefix("Value: ") {
            break v.trim().to_string();
        }
        assert!(t.elapsed() < Duration::from_secs(60), "no guest address: {o}");
        std::thread::sleep(Duration::from_secs(1));
    };
    assert!(ip.split('.').count() == 4, "{ip}");
    let all = h.ok(&["guestproperty", "enumerate", "deb"]);
    assert!(all.contains("/VirtualBox/GuestInfo/OS/Product") && all.contains("Linux"), "{all}");
    h.ok(&["guestproperty", "set", "deb", "/Test/Key", "from host"]);
    assert_eq!(h.ok(&["guestproperty", "get", "deb", "/Test/Key"]), "Value: from host\n");

    // Guest control: credentials checked, programs run as the user.
    let (code, out) = h.sh("deb", "id -un; exit 3");
    if code != 3 {
        // Seen once in three runs on engine a6d66f5: say what the engine answers a moment later.
        std::fs::write(h.p("rootpw"), ROOT_PW).unwrap();
        let again = h.cmd(&h.oxy, &["exec", "deb", "--user", "root", "--password-file", &h.p("rootpw"), "--", "id", "-un"], None);
        eprintln!("first guest logon refused; the engine's own exec right after: {again:?}");
    }
    assert_eq!((code, out.trim()), (3, "root"));
    let (c2, o2, _) = h.vbm(&["guestcontrol", "deb", "run", "--username", "tester", "--password", "tpw", "--exe", "/usr/bin/id", "--", "id", "-un"]);
    assert_eq!((c2, o2.trim()), (0, "tester"));
    let (c3, _, e3) = h.vbm(&["guestcontrol", "deb", "run", "--username", "tester", "--password", "wrong", "--exe", "/usr/bin/id"]);
    assert!(c3 != 0 && e3.contains("not able to logon"), "{e3}");
    std::fs::write(h.p("up.txt"), "copied up\n").unwrap();
    h.ok(&["guestcontrol", "deb", "copyto", &h.p("up.txt"), "/home/tester/up.txt", "--username", "tester", "--password", "tpw"]);
    let (_, o) = h.sh("deb", "stat -c %U /home/tester/up.txt; cat /home/tester/up.txt");
    assert!(o.contains("tester") && o.contains("copied up"), "{o}");
    h.ok(&["guestcontrol", "deb", "copyfrom", "/etc/os-release", &h.p("os-release"), "--username", "root", "--password", ROOT_PW]);
    assert!(std::fs::read_to_string(h.p("os-release")).unwrap().contains("Debian"));
    let (c4, _, e4) = h.vbm(&["guestcontrol", "deb", "copyto", &h.p("up.txt"), "/root/up.txt", "--username", "tester", "--password", "tpw"]);
    assert!(c4 != 0, "tester wrote into /root: {e4}");
    h.ok(&["guestcontrol", "deb", "mkdir", "/home/tester/made", "--username", "tester", "--password", "tpw"]);
    let (_, o) = h.sh("deb", "stat -c %U /home/tester/made");
    assert_eq!(o.trim(), "tester");

    // What the guest sees: VirtualBox's PCI ids where the engine has the same chip, the TPM, the firmware.
    let (_, hw) = h.sh("deb", "for d in /sys/bus/pci/devices/*; do echo $(basename $d) $(cat $d/vendor $d/device $d/subsystem_vendor $d/subsystem_device); done; cat /sys/class/dmi/id/sys_vendor; test -d /sys/firmware/efi && echo EFI-BOOT");
    eprintln!("guest hardware:\n{hw}");
    assert!(hw.contains("0x8086 0x2829 0x0000 0x0000"), "AHCI: {hw}");
    assert!(hw.contains("0x8086 0x100e 0x8086 0x001e"), "82540EM: {hw}");
    assert!(hw.contains("0x8086 0x2668 0x8384 0x7680"), "HDA: {hw}");
    assert!(hw.contains("0000:00:00.0 0x8086 0x29c0 0x0000 0x0000"), "host bridge: {hw}");
    assert!(hw.contains("innotek GmbH") && hw.contains("EFI-BOOT"), "{hw}");
    // The firmware measures the boot into PCR 0; PCR 12 is extended once with a raw TPM2_PCR_Extend.
    const EXTEND: &str = r"printf '\200\002\000\000\000\101\000\000\001\202\000\000\000\014\000\000\000\011\100\000\000\011\000\000\000\000\000\000\000\000\001\000\013\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101' > /dev/tpm0";
    const TPM: &str = "echo tpm-driver $(basename $(readlink /sys/class/tpm/tpm0/device/driver)) version $(cat /sys/class/tpm/tpm0/tpm_version_major) pcr12 $(cat /sys/class/tpm/tpm0/pcr-sha256/12)";
    let measured = |o: &str| o.trim().rsplit(' ').next().is_some_and(|p| p.len() == 64 && p.chars().any(|c| c != '0'));
    if tpm {
        let (_, p0) = h.sh("deb", "cat /sys/class/tpm/tpm0/pcr-sha256/0");
        assert!(measured(&p0), "the firmware measured the boot into PCR 0: {p0}");
        h.sh("deb", EXTEND);
        let (_, o) = h.sh("deb", TPM);
        eprintln!("{}", o.trim());
        assert!(o.contains("tpm-driver tpm_tis version 2 pcr12 ") && measured(&o), "a TPM 2.0 behind TIS, PCR 12 extended: {o}");
    }

    // NAT port forward with a TCP round trip.
    h.sh("deb", "setsid perl -MIO::Socket::INET -e '$s=IO::Socket::INET->new(LocalPort=>8080,Listen=>5,ReuseAddr=>1) or die; while($c=$s->accept){print $c \"hello-from-guest\\n\"; close $c}' </dev/null >/dev/null 2>&1 &");
    std::thread::sleep(Duration::from_secs(1));
    let port = free_port();
    h.ok(&["controlvm", "deb", "natpf1", &format!("web,tcp,127.0.0.1,{port},,8080")]);
    let mut got = String::new();
    let t = Instant::now();
    while !got.contains("hello-from-guest") {
        assert!(t.elapsed() < Duration::from_secs(30), "no reply on {port}: {got:?}");
        if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = s.read_to_string(&mut got);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // The adapter of the running machine moves to an internal network and back: the guest sees
    // the cable go, the forward is dead meanwhile and answers again on NAT.
    let hello = |secs: u64| {
        let t = Instant::now();
        loop {
            let mut got = String::new();
            if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let _ = s.read_to_string(&mut got);
            }
            if got.contains("hello-from-guest") {
                return true;
            }
            if t.elapsed() > Duration::from_secs(secs) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let t = Instant::now();
    h.ok(&["controlvm", "deb", "nic1", "intnet", "lan"]);
    eprintln!("adapter moved to the internal network in {:?}", t.elapsed());
    assert!(h.mr("deb").contains("nic1=\"intnet\"") && h.state("deb") == "running");
    assert!(!hello(4), "the forward still answers on the internal network");
    let t = Instant::now();
    h.ok(&["controlvm", "deb", "nic1", "nat"]);
    assert!(hello(60), "no reply through the forward after the move back to NAT");
    eprintln!("adapter back on NAT and answering after {:?}", t.elapsed());
    let (_, links) = h.sh("deb", "dmesg | grep -c 'Link is Down'");
    assert!(links.trim().parse::<u32>().unwrap_or(0) >= 2, "the guest saw the cable go twice: {links}");
    h.ok(&["controlvm", "deb", "natpf1", "delete", "web"]);

    // Hardware reset keeps the process; the guest boots again, with the same PCI ids, before the
    // saved-state checks: a machine reset and then saved resumes.
    let (_, before) = h.sh("deb", "cat /proc/sys/kernel/random/boot_id");
    h.ok(&["controlvm", "deb", "reset"]);
    std::thread::sleep(Duration::from_secs(3));
    h.wait_agent("deb", 180);
    let (_, after) = h.sh("deb", "cat /proc/sys/kernel/random/boot_id; grep -l 0x0106 /sys/bus/pci/devices/*/class | wc -l; cat /sys/bus/pci/devices/*/device | grep -c 0x2829");
    assert_ne!(before.trim(), after.lines().next().unwrap_or("").trim(), "same boot after reset");
    assert!(after.lines().nth(1).and_then(|n| n.trim().parse::<u32>().ok()).unwrap_or(0) >= 2, "two AHCI functions: {after}");
    assert_eq!(after.lines().nth(2).map(str::trim), Some("2"), "VirtualBox's AHCI id after the reset: {after}");
    let ls = h.ok(&["guestcontrol", "deb", "list", "sessions", "--username", "root", "--password", ROOT_PW]);
    assert!(ls.contains("guest sessions"), "{ls}");

    // Save and resume; the TPM answers after it with the measurements it had.
    let (_, boot) = h.sh("deb", "cat /proc/sys/kernel/random/boot_id");
    // The reset cleared the PCRs.
    if tpm {
        h.sh("deb", EXTEND);
    }
    let (_, pcr) = h.sh("deb", TPM);
    h.ok(&["controlvm", "deb", "savestate"]);
    assert_eq!(h.state("deb"), "saved");
    h.ok(&["startvm", "deb", "--type", "headless"]);
    h.wait_agent("deb", 60);
    assert_eq!(h.state("deb"), "running");
    let (_, resumed) = h.sh("deb", "cat /proc/sys/kernel/random/boot_id");
    assert_eq!(resumed.trim(), boot.trim(), "the same boot after the resume");
    if tpm {
        let (_, o) = h.sh("deb", TPM);
        eprintln!("after the resume: {}", o.trim());
        assert!(measured(&o) && o == pcr, "the TPM after the resume: {o} before: {pcr}");
    }

    // Snapshot of the running guest; a file made after it is gone once restored.
    h.ok(&["snapshot", "deb", "take", "live", "--live"]);
    h.sh("deb", "echo after > /root/after; sync");
    h.ok(&["controlvm", "deb", "poweroff"]);
    h.ok(&["snapshot", "deb", "restore", "live"]);
    h.ok(&["startvm", "deb", "--type", "headless"]);
    h.wait_agent("deb", 120);
    let (_, o) = h.sh("deb", "test -e /root/after && echo present || echo absent");
    assert!(o.contains("absent"), "{o}");
    // Deleting the newest snapshot of the running guest.
    h.ok(&["snapshot", "deb", "delete", "live"]);
    h.wait_agent("deb", 60);
    assert!(!h.mr("deb").contains("SnapshotName=\"live\""));

    // Snapshot of the stopped guest, restored and deleted.
    let (_, o) = h.sh("deb", &format!("printf '\\007\\000\\000\\000written-by-the-guest' > /sys/firmware/efi/efivars/{VAR} && echo written"));
    assert!(o.contains("written"), "{o}");
    h.sh("deb", "echo keep > /root/keep; sync");
    h.ok(&["controlvm", "deb", "acpipowerbutton"]);
    let t = Instant::now();
    while h.state("deb") != "poweroff" {
        assert!(t.elapsed() < Duration::from_secs(120), "no power off after the power button");
        std::thread::sleep(Duration::from_secs(1));
    }
    // What the guest wrote to its firmware is there when it is off, and can be changed.
    let vars = h.ok(&["modifynvram", "deb", "listvars"]);
    eprintln!("variables of the guest that is off: {}", vars.lines().count());
    assert!(vars.contains("BootOrder") && vars.contains("OxyTest"), "{vars}");
    h.ok(&["modifynvram", "deb", "queryvar", "--name", "OxyTest", "--filename", &h.p("var")]);
    assert_eq!(std::fs::read(h.p("var")).unwrap(), b"written-by-the-guest");
    std::fs::write(h.p("var"), "changed-by-the-host").unwrap();
    h.ok(&["modifynvram", "deb", "changevar", "--name", "OxyTest", "--filename", &h.p("var")]);
    h.ok(&["guestproperty", "set", "deb", "/Test/WhileOff", "kept"]);
    h.ok(&["snapshot", "deb", "take", "off"]);
    h.ok(&["snapshot", "deb", "edit", "off", "--name", "off2", "--description", "renamed while off"]);
    assert!(h.ok(&["snapshot", "deb", "list", "--machinereadable"]).contains("SnapshotName=\"off2\""));
    h.ok(&["snapshot", "deb", "restore", "off2"]);
    h.ok(&["snapshot", "deb", "delete", "off2"]);

    // A full clone takes the variables along; secure boot goes on in that store, under the
    // user's own platform key, and everything else in it stays.
    h.ok(&["clonevm", "deb", "--name", "deb-clone", "--register"]);
    assert!(h.ok(&["modifynvram", "deb-clone", "queryvar", "--name", "OxyTest"]).contains("changed-"));
    h.ok(&["modifynvram", "deb-clone", "enrollmssignatures"]);
    for (f, cn) in [("pk", "own platform key"), ("mok", "own machine owner key")] {
        let (c, _, e) = h.cmd(
            Path::new("openssl"),
            &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "30", "-subj", &format!("/CN={cn}"), "-keyout", &h.p("key.pem"), "-outform", "DER", "-out", &h.p(&format!("{f}.der"))],
            None,
        );
        assert_eq!(c, 0, "{e}");
    }
    h.ok(&["modifynvram", "deb-clone", "enrollpk", "--platform-key", &h.p("pk.der"), "--owner-uuid", VAR_OWNER]);
    h.ok(&["modifynvram", "deb-clone", "secureboot", "--enable"]);
    assert!(h.mr("deb-clone").contains("SecureBoot=\"on\""));
    h.ok(&["startvm", "deb-clone", "--type", "headless"]);
    h.wait_agent("deb-clone", 180);
    let (_, o) = h.sh("deb-clone", &format!("cat /root/keep; od -An -tu1 /sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c | awk '{{print \"secureboot\", $NF}}'; {TPM}"));
    assert!(o.contains("keep"), "{o}");
    assert!(o.contains("secureboot 1"), "secure boot on in the clone: {o}");
    assert!(!tpm || o.contains("tpm-driver tpm_tis version 2"), "a TPM 2.0 behind TIS in the clone: {o}");
    let efivars = "/sys/firmware/efi/efivars";
    let (_, o) = h.sh("deb-clone", &format!("grep -c 'own platform key' {efivars}/PK-8be4df61-93ca-11d2-aa0d-00e098032b8c; grep -q changed- {efivars}/{VAR} && echo kept; chattr -i {efivars}/{VAR}; printf '\\007\\000\\000\\000under-secure-boot' > {efivars}/{VAR} && echo written; sync"));
    assert!(o.starts_with("1\nkept\n") && o.contains("written"), "the user's platform key in the guest: {o}");

    // Pulled off the power, it keeps what the guest wrote under secure boot; the machine owner key
    // added meanwhile reaches the guest's boot loader.
    h.ok(&["controlvm", "deb-clone", "poweroff"]);
    assert!(h.ok(&["modifynvram", "deb-clone", "queryvar", "--name", "OxyTest"]).contains("under-se"));
    h.ok(&["modifynvram", "deb-clone", "enrollmok", "--mok", &h.p("mok.der"), "--owner-uuid", VAR_OWNER]);
    h.ok(&["startvm", "deb-clone", "--type", "headless"]);
    h.wait_agent("deb-clone", 180);
    let (_, o) = h.sh("deb-clone", &format!("cat {efivars}/{VAR} | tail -c +5; echo; cat {efivars}/MokListRT-* | grep -c 'own machine owner key'; od -An -tu1 {efivars}/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"));
    eprintln!("clone after the second start: {}", o.replace('\n', " | "));
    assert!(o.starts_with("under-secure-boot\n1\n"), "the variable and the machine owner key after a power off: {o}");
    h.ok(&["controlvm", "deb-clone", "poweroff"]);
    h.ok(&["unregistervm", "deb-clone", "--delete"]);
    h.ok(&["unregistervm", "deb", "--delete"]);
    eprintln!("whole run {:?}", t0.elapsed());
}
