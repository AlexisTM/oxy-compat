// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! One real guest booted through `vmrun start` from a `.vmx`: a copy of the
//! Debian 13 image converted by `vmware-vdiskmanager`. Runs only with
//! `OXY_REAL_GUESTS=1` and the paths in `OXY_BIN`, `OXY_AGENT_BIN` and
//! `OXY_IMAGE_DEBIAN`. The engine's agent reaches the guest on a
//! second disk and is installed over the serial console.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Whether the engine finds a TPM emulator.
fn swtpm() -> bool {
    std::env::var_os("OXY_SWTPM_BIN").is_some() || std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("swtpm").exists()))
}

struct H {
    dir: tempfile::TempDir,
    oxy: PathBuf,
}

impl H {
    fn p(&self, rel: &str) -> String {
        self.dir.path().join(rel).display().to_string()
    }

    fn cmd(&self, exe: &str, args: &[&str]) -> Output {
        let d = self.dir.path();
        Command::new(exe)
            .args(args)
            .env("OXY_BIN", &self.oxy)
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .env("XDG_CONFIG_HOME", d.join("config"))
            .env("XDG_DATA_HOME", d.join("data"))
            .output()
            .unwrap()
    }

    fn ok(&self, exe: &str, args: &[&str]) -> String {
        let o = self.cmd(exe, args);
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        assert!(o.status.success(), "{exe} {args:?} failed ({:?}):\n{out}\n{}", o.status.code(), String::from_utf8_lossy(&o.stderr));
        out
    }

    fn vmrun(&self, args: &[&str]) -> String {
        let mut a = vec!["-T", "ws"];
        a.extend_from_slice(args);
        self.ok(env!("CARGO_BIN_EXE_vmrun"), &a)
    }

    fn oxy(&self, args: &[&str]) -> String {
        self.ok(&self.oxy.to_string_lossy(), args)
    }
}

impl Drop for H {
    fn drop(&mut self) {
        let _ = self.cmd(&self.oxy.to_string_lossy(), &["stop", "--all", "--force"]);
    }
}

/// The last `n` characters of `s`.
fn tail(s: &str, n: usize) -> String {
    let v: Vec<char> = s.chars().collect();
    v[v.len().saturating_sub(n)..].iter().collect()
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
            assert!(t.elapsed() < Duration::from_secs(secs), "no `{what}` on the console; tail:\n{}", tail(&text, 2000));
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[test]
#[ignore = "NOT RUN: boots real guests (make test-guests, variables in docs/guest-images.md)"]
fn debian_boots_through_vmrun_from_a_vmx() {
    let image = fake_oxy::guest_test_path("OXY_IMAGE_DEBIAN").display().to_string();
    let (oxy, agent) = (fake_oxy::guest_test_path("OXY_BIN"), fake_oxy::guest_test_path("OXY_AGENT_BIN"));
    let h = H { dir: tempfile::Builder::new().prefix("vmw-real").tempdir().unwrap(), oxy };
    std::fs::create_dir_all(h.p("vm")).unwrap();
    let vd = env!("CARGO_BIN_EXE_vmware-vdiskmanager");
    let out = h.ok(vd, &["-r", &image, "-t", "0", &h.p("vm/debian.vmdk")]);
    assert!(out.contains("Virtual disk conversion successful."), "{out}");
    let bin = std::fs::read(&agent).unwrap();
    let mut raw = bin.clone();
    raw.resize(bin.len().div_ceil(1 << 20) << 20, 0);
    std::fs::write(h.p("agent.raw"), &raw).unwrap();
    h.oxy(&["disk", "convert", &h.p("agent.raw"), &h.p("vm/agent.vmdk")]);
    let console = h.p("vm/console.sock");
    let vmx = h.p("vm/debian.vmx");
    let tpm = swtpm();
    if !tpm {
        eprintln!("no swtpm (PATH or OXY_SWTPM_BIN): the vTPM is not checked");
    }
    std::fs::write(
        &vmx,
        format!(
            ".encoding = \"UTF-8\"\nconfig.version = \"8\"\nvirtualHW.version = \"21\"\ndisplayName = \"Debian 13\"\nguestOS = \"debian13-64\"\n\
             memsize = \"1024\"\nnumvcpus = \"6\"\ncpuid.coresPerSocket = \"3\"\nfirmware = \"efi\"\nuefi.secureBoot.enabled = \"TRUE\"\n\
             uuid.bios = \"56 4d 01 02 03 04 05 06-07 08 09 0a 0b 0c 0d 0e\"\n\
             scsi0.present = \"TRUE\"\nscsi0.virtualDev = \"lsilogic\"\n\
             scsi0:0.present = \"TRUE\"\nscsi0:0.fileName = \"debian.vmdk\"\nscsi0:1.present = \"TRUE\"\nscsi0:1.fileName = \"agent.vmdk\"\n\
             ethernet0.present = \"TRUE\"\nethernet0.virtualDev = \"e1000\"\nethernet0.connectionType = \"nat\"\nethernet0.addressType = \"generated\"\n\
             serial0.present = \"TRUE\"\nserial0.fileType = \"pipe\"\nserial0.fileName = \"{console}\"\n\
             svga.present = \"TRUE\"\nfloppy0.present = \"FALSE\"\n{}",
            if tpm { "vtpm.present = \"TRUE\"\n" } else { "" }
        ),
    )
    .unwrap();
    h.vmrun(&["start", &vmx, "nogui"]);
    let t0 = Instant::now();
    let mut c = Console::attach(&console);
    let mut at = 0;
    loop {
        let text = c.text();
        let fresh = text.get(at..).unwrap_or("").to_string();
        if fresh.contains("login:") {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(300), "no login prompt; tail:\n{}", tail(&text, 3000));
        if fresh.contains("root password") {
            at = text.len();
            c.send("vmw-test-pw\n");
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
    c.send("vmw-test-pw\n");
    c.expect(at, "# ", 30);
    let at = c.text().len();
    c.send(&format!(
        "D=$(lsblk -dno NAME,SIZE | awk '$2==\"{}M\"{{print $1; exit}}'); head -c {} /dev/$D > /usr/local/bin/oxy-agent && chmod 755 /usr/local/bin/oxy-agent && printf '[Service]\\nExecStart=/usr/local/bin/oxy-agent\\nRestart=always\\n[Install]\\nWantedBy=multi-user.target\\n' >/etc/systemd/system/oxy-agent.service && systemctl daemon-reload && systemctl enable --now oxy-agent && printf '[Match]\\nName=e*\\n[Network]\\nDHCP=yes\\n' >/etc/systemd/network/80-oxy.network && systemctl enable --now systemd-networkd && systemctl restart systemd-networkd && useradd -m tester && echo tester:tpw | chpasswd && echo AGENT-$((6*7))-INSTALLED\n",
        raw.len() >> 20,
        bin.len()
    ));
    c.expect(at, "AGENT-42-INSTALLED", 90);
    assert_eq!(h.vmrun(&["checkToolsState", &vmx]).trim(), "The VMware Tools are running", "after {:?}", t0.elapsed());
    let ip = h.vmrun(&["getGuestIPAddress", &vmx, "-wait"]);
    assert!(ip.trim().split('.').count() == 4, "{ip}");
    // What the guest sees of its hardware.
    let gt = h.p("vm/out");
    h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", "{ cat /sys/class/dmi/id/sys_vendor /sys/class/dmi/id/product_name /sys/class/dmi/id/product_serial /sys/class/dmi/id/board_name; cat /sys/class/net/e*/address; cat /sys/block/sd*/device/vendor /sys/block/sd*/device/model; test -d /sys/firmware/efi && echo EFI-BOOT; echo cpus $(grep -c ^processor /proc/cpuinfo) sockets $(grep 'physical id' /proc/cpuinfo | sort -u | wc -l) cores $(grep -m1 'cpu cores' /proc/cpuinfo | tr -dc 0-9); echo secureboot $(od -An -tu1 /sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c | awk '{print $NF}'); test -e /sys/class/tpm/tpm0 && echo pcr0 $(cat /sys/class/tpm/tpm0/pcr-sha256/0); for d in /sys/bus/pci/devices/*; do echo $(basename $d) $(cat $d/vendor $d/device $d/subsystem_vendor $d/subsystem_device); done; } > /tmp/hw.txt 2>&1"]);
    h.vmrun(&["CopyFileFromGuestToHost", &vmx, "/tmp/hw.txt", &gt]);
    let hw = std::fs::read_to_string(&gt).unwrap();
    eprintln!("guest hardware:\n{hw}");
    assert!(hw.contains("VMware, Inc.") && hw.contains("VMware21,1") && hw.contains("VMware-56 4d 01 02"), "{hw}");
    assert!(hw.contains("440BX Desktop Reference Platform") && hw.contains("EFI-BOOT"), "{hw}");
    assert!(hw.contains("00:0c:29:0c:0d:0e"), "{hw}");
    assert!(hw.contains("VMware,") && hw.contains("VMware Virtual S"), "{hw}");
    assert!(hw.contains("0000:00:10.0 0x1000 0x0030 0x15ad 0x1976"), "{hw}");
    assert!(hw.contains("0x8086 0x100f 0x15ad 0x0750"), "{hw}");
    assert!(hw.contains("cpus 6 sockets 2 cores 3"), "two sockets of three cores: {hw}");
    assert!(hw.contains("secureboot 1"), "secure boot on: {hw}");
    let pcr0 = hw.lines().find_map(|l| l.strip_prefix("pcr0 ")).unwrap_or("");
    assert!(!tpm || (pcr0.len() == 64 && pcr0.chars().any(|c| c != '0')), "the firmware measured the boot into PCR 0: {hw}");
    // Guest programs as a guest account, the agent checking its password.
    h.vmrun(&["-gu", "tester", "-gp", "tpw", "runProgramInGuest", &vmx, "/bin/sh", "-c", "id -un > /tmp/who"]);
    h.vmrun(&["CopyFileFromGuestToHost", &vmx, "/tmp/who", &h.p("vm/who")]);
    assert_eq!(std::fs::read_to_string(h.p("vm/who")).unwrap().trim(), "tester");
    let bad = h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "-gu", "tester", "-gp", "nope", "runProgramInGuest", &vmx, "/bin/true"]);
    assert_eq!(String::from_utf8_lossy(&bad.stdout), "Error: Invalid user name or password for the guest OS\n");
    // File commands as the guest account: its ownership, its permissions.
    std::fs::write(h.p("vm/up.txt"), "up\n").unwrap();
    h.vmrun(&["-gu", "tester", "-gp", "tpw", "CopyFileFromHostToGuest", &vmx, &h.p("vm/up.txt"), "/home/tester/up.txt"]);
    h.vmrun(&["-gu", "tester", "-gp", "tpw", "createDirectoryInGuest", &vmx, "/home/tester/made"]);
    h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", "stat -c %U /home/tester/up.txt /home/tester/made > /tmp/owners"]);
    h.vmrun(&["CopyFileFromGuestToHost", &vmx, "/tmp/owners", &h.p("vm/owners")]);
    assert_eq!(std::fs::read_to_string(h.p("vm/owners")).unwrap(), "tester\ntester\n");
    let denied = h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "-gu", "tester", "-gp", "tpw", "CopyFileFromHostToGuest", &vmx, &h.p("vm/up.txt"), "/root/up.txt"]);
    assert!(!denied.status.success(), "tester wrote into /root");
    // A hard reset keeps the VM process; the guest boots again.
    h.vmrun(&["reset", &vmx, "hard"]);
    std::thread::sleep(Duration::from_secs(3));
    let t = Instant::now();
    while h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "runProgramInGuest", &vmx, "/bin/true"]).status.code() != Some(0) {
        assert!(t.elapsed() < Duration::from_secs(180), "no agent after the reset");
        std::thread::sleep(Duration::from_secs(1));
    }
    // Suspended after the reset, the machine resumes: the same boot, the same PCI ids.
    let facts = || {
        h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", "{ cat /proc/sys/kernel/random/boot_id /sys/bus/pci/devices/0000:00:10.0/subsystem_device; echo $(basename $(readlink /sys/class/tpm/tpm0/device/driver)) $(cat /sys/class/tpm/tpm0/tpm_version_major) pcr12 $(cat /sys/class/tpm/tpm0/pcr-sha256/12); } > /tmp/facts 2>&1"]);
        h.vmrun(&["CopyFileFromGuestToHost", &vmx, "/tmp/facts", &h.p("vm/facts")]);
        std::fs::read_to_string(h.p("vm/facts")).unwrap()
    };
    // A TPM 2.0 behind TIS. PCR 12 is extended once with a raw TPM2_PCR_Extend; after the
    // resume the TPM answers with the same value.
    if tpm {
        h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", r"printf '\200\002\000\000\000\101\000\000\001\202\000\000\000\014\000\000\000\011\100\000\000\011\000\000\000\000\000\000\000\000\001\000\013\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101\101' > /dev/tpm0"]);
    }
    let before = facts();
    assert!(before.contains("0x1976"), "{before}");
    eprintln!("before the suspend: {}", before.lines().last().unwrap_or(""));
    let pcr = before.lines().last().and_then(|l| l.strip_prefix("tpm_tis 2 pcr12 ")).unwrap_or("");
    assert!(!tpm || (pcr.len() == 64 && pcr.chars().any(|c| c != '0')), "{before}");
    h.vmrun(&["suspend", &vmx]);
    assert!(h.vmrun(&["list"]).starts_with("Total running VMs: 0"));
    h.vmrun(&["start", &vmx, "nogui"]);
    let t = Instant::now();
    while h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "runProgramInGuest", &vmx, "/bin/true"]).status.code() != Some(0) {
        assert!(t.elapsed() < Duration::from_secs(60), "no agent after the resume");
        std::thread::sleep(Duration::from_secs(1));
    }
    assert_eq!(facts(), before, "after the resume");
    let ps = h.vmrun(&["listProcessesInGuest", &vmx]);
    assert!(ps.contains("oxy-agent"), "{ps}");
    h.vmrun(&["captureScreen", &vmx, &h.p("screen.png")]);
    assert!(std::fs::read(h.p("screen.png")).unwrap().starts_with(b"\x89PNG"));
    h.vmrun(&["snapshot", &vmx, "booted"]);
    assert!(h.vmrun(&["listSnapshots", &vmx]).contains("booted"));
    h.vmrun(&["stop", &vmx, "soft"]);
    assert!(h.vmrun(&["list"]).starts_with("Total running VMs: 0"));
    // With secure boot off the guest's changes to the firmware variables outlive a power off
    // (this board has no system management mode, so with it on they do not), and secure boot
    // turned on again leaves them there.
    let text = std::fs::read_to_string(&vmx).unwrap();
    assert!(text.contains("uefi.secureBoot.enabled = \"TRUE\""), "{text}");
    let var = "/sys/firmware/efi/efivars/OxyTest-6b1c5e2a-0102-4304-8506-000000000001";
    let read = format!("{{ cat {var} | tail -c +5; echo; echo secureboot $(od -An -tu1 /sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c 2>/dev/null | awk '{{print $NF}}'); }} > /tmp/var 2>&1");
    for (secure, script) in [("FALSE", format!("printf '\\007\\000\\000\\000kept' > {var} && sync")), ("FALSE", read.clone()), ("TRUE", read)] {
        std::fs::write(&vmx, text.replace("uefi.secureBoot.enabled = \"TRUE\"", &format!("uefi.secureBoot.enabled = \"{secure}\""))).unwrap();
        h.vmrun(&["start", &vmx, "nogui"]);
        let t = Instant::now();
        while h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "runProgramInGuest", &vmx, "/bin/true"]).status.code() != Some(0) {
            assert!(t.elapsed() < Duration::from_secs(180), "no agent with secure boot {secure}");
            std::thread::sleep(Duration::from_secs(1));
        }
        h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", &script]);
        if script.contains("/tmp/var") {
            h.vmrun(&["CopyFileFromGuestToHost", &vmx, "/tmp/var", &h.p("vm/var")]);
            let got = std::fs::read_to_string(h.p("vm/var")).unwrap();
            eprintln!("secure boot {secure}, the guest's variable after the power off: {}", got.replace('\n', " | "));
            // The firmware build without secure boot has no SecureBoot variable at all.
            assert!(got.starts_with("kept\n") && got.contains("secureboot 1") == (secure == "TRUE"), "{got}");
            std::fs::remove_file(h.p("vm/var")).unwrap();
        }
        h.vmrun(&["stop", &vmx, "soft"]);
    }
    eprintln!("whole run {:?}", t0.elapsed());
    h.vmrun(&["deleteVM", &vmx]);
}
