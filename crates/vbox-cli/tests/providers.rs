// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The command sequences Vagrant's and Packer's VirtualBox providers issue, in an isolated home:
//! on the fake `oxy` of this workspace, or on the engine for the tests that say so.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fake_oxy::certificate as cert;

struct H {
    dir: tempfile::TempDir,
    oxy: PathBuf,
}

impl H {
    fn new() -> H {
        H { dir: tempfile::tempdir().unwrap(), oxy: fake_oxy::oxy() }
    }

    /// On the engine itself.
    fn engine() -> H {
        H { dir: tempfile::tempdir().unwrap(), oxy: fake_oxy::engine() }
    }

    fn path(&self, p: &str) -> String {
        self.dir.path().join(p).display().to_string()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_env(args, &[])
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let d = self.dir.path();
        Command::new(env!("CARGO_BIN_EXE_VBoxManage"))
            .args(args)
            .envs(env.iter().copied())
            .current_dir(d)
            .env("OXY_BIN", &self.oxy)
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("VBOX_USER_HOME", d.join("vbox"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .env("XDG_CONFIG_HOME", d.join("config"))
            .env("XDG_DATA_HOME", d.join("data"))
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        assert!(o.status.success(), "{args:?} failed ({:?}):\n{out}\n{}", o.status.code(), String::from_utf8_lossy(&o.stderr));
        out
    }

    fn fails(&self, args: &[&str]) -> (i32, String) {
        let o = self.run(args);
        assert!(!o.status.success(), "{args:?} should fail");
        (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr).to_string())
    }

    fn mr(&self, vm: &str) -> String {
        self.ok(&["showvminfo", vm, "--machinereadable"])
    }

    fn oxy(&self, args: &[&str]) -> String {
        let d = self.dir.path();
        let o = Command::new(&self.oxy)
            .args(args)
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).to_string()
    }
}

fn uuid_of(list: &str, name: &str) -> String {
    let l = list.lines().find(|l| l.starts_with(&format!("\"{name}\" {{"))).unwrap_or_else(|| panic!("{name} not in {list}"));
    l.rsplit('{').next().unwrap().trim_end_matches('}').to_string()
}

/// Packer `virtualbox-iso`: create, disks, controllers, ISO, port forward,
/// boot command, stop, detach, export, unregister.
#[test]
fn packer_virtualbox_iso_sequence() {
    let h = H::new();
    std::fs::write(h.path("install.iso"), vec![0u8; 1 << 20]).unwrap();
    h.ok(&["--version"]);
    h.ok(&["createvm", "--name", "packer-ubuntu", "--ostype", "Ubuntu_64", "--register"]);
    h.ok(&["modifyvm", "packer-ubuntu", "--boot1", "disk", "--boot2", "dvd", "--boot3", "none", "--boot4", "none"]);
    h.ok(&["modifyvm", "packer-ubuntu", "--memory", "1024", "--cpus", "2", "--vram", "16", "--graphicscontroller", "vmsvga", "--audio-driver", "none", "--nic1", "nat", "--rtcuseutc", "on"]);
    let created = h.ok(&["createmedium", "disk", "--filename", &h.path("packer-ubuntu.vdi"), "--size", "4096", "--variant", "Standard", "--format", "VDI"]);
    assert!(created.starts_with("Medium created. UUID: "), "{created}");
    h.ok(&["storagectl", "packer-ubuntu", "--name", "IDE Controller", "--add", "ide"]);
    h.ok(&["storagectl", "packer-ubuntu", "--name", "SATA Controller", "--add", "sata", "--portcount", "1", "--hostiocache", "off"]);
    h.ok(&["storageattach", "packer-ubuntu", "--storagectl", "SATA Controller", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("packer-ubuntu.vdi"), "--nonrotational", "on", "--discard", "on"]);
    h.ok(&["storageattach", "packer-ubuntu", "--storagectl", "IDE Controller", "--port", "0", "--device", "1", "--type", "dvddrive", "--medium", &h.path("install.iso")]);
    h.ok(&["modifyvm", "packer-ubuntu", "--natpf1", "packercomm,tcp,127.0.0.1,3333,,22"]);
    let mr = h.mr("packer-ubuntu");
    for want in ["memory=1024", "cpus=2", "\"SATA Controller-0-0\"=", "\"IDE Controller-0-1\"=", "Forwarding(0)=\"packercomm,tcp,127.0.0.1,3333,,22\"", "VMState=\"poweroff\""] {
        assert!(mr.contains(want), "{want} missing:\n{mr}");
    }
    let spec = h.oxy(&["get", "packer-ubuntu"]);
    assert!(spec.contains("forward.0.host=3333") && spec.contains("disk.0.kind=cdrom") && spec.contains("disk.1.bus=sata"), "{spec}");
    let started = h.ok(&["startvm", "packer-ubuntu", "--type", "headless"]);
    assert!(started.contains("has been successfully started."), "{started}");
    assert!(h.mr("packer-ubuntu").contains("VMState=\"running\""));
    assert!(h.ok(&["list", "runningvms"]).contains("\"packer-ubuntu\" {"));
    h.ok(&["controlvm", "packer-ubuntu", "keyboardputscancode", "1c", "9c"]);
    h.ok(&["controlvm", "packer-ubuntu", "keyboardputstring", "linux auto=true"]);
    h.ok(&["controlvm", "packer-ubuntu", "screenshotpng", &h.path("shot.png")]);
    assert!(Path::new(&h.path("shot.png")).exists());
    h.ok(&["controlvm", "packer-ubuntu", "poweroff"]);
    assert!(h.mr("packer-ubuntu").contains("VMState=\"poweroff\""));
    h.ok(&["storageattach", "packer-ubuntu", "--storagectl", "IDE Controller", "--port", "0", "--device", "1", "--type", "dvddrive", "--medium", "none"]);
    h.ok(&["modifyvm", "packer-ubuntu", "--natpf1", "delete", "packercomm"]);
    assert!(!h.mr("packer-ubuntu").contains("packercomm"));
    let exp = h.ok(&["export", "packer-ubuntu", "--output", &h.path("out/packer-ubuntu.ovf")]);
    assert!(exp.contains("Successfully exported 1 machine(s)."), "{exp}");
    assert!(Path::new(&h.path("out/packer-ubuntu.ovf")).exists());
    h.ok(&["unregistervm", "packer-ubuntu", "--delete"]);
    assert!(!h.ok(&["list", "vms"]).contains("packer-ubuntu"));
    assert!(!Path::new(&h.path("packer-ubuntu.vdi")).exists());
}

/// Vagrant's VirtualBox provider: import a box, read it back, set MAC,
/// forwards and shares, boot, read guest properties, snapshots, halt, destroy.
#[test]
fn vagrant_provider_sequence() {
    let h = H::new();
    // A box: what `vagrant package` would hand over, made with this tool.
    h.ok(&["createvm", "--name", "base", "--ostype", "Debian_64", "--register"]);
    h.ok(&["createmedium", "disk", "--filename", &h.path("base.vdi"), "--size", "64"]);
    h.ok(&["storagectl", "base", "--name", "SATA Controller", "--add", "sata"]);
    h.ok(&["storageattach", "base", "--storagectl", "SATA Controller", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("base.vdi")]);
    h.ok(&["export", "base", "--output", &h.path("box/box.ovf")]);
    h.ok(&["unregistervm", "base", "--delete"]);

    for l in ["vms", "hostonlyifs", "dhcpservers", "systemproperties", "bridgedifs", "natnets"] {
        h.ok(&["list", l]);
    }
    assert!(h.ok(&["list", "systemproperties"]).contains("Default machine folder:"));
    let dry = h.ok(&["import", &h.path("box/box.ovf"), "-n"]);
    let suggested = dry.lines().find_map(|l| l.split("Suggested VM name \"").nth(1)).map(|s| s.trim_end_matches('"').to_string()).unwrap_or_else(|| panic!("{dry}"));
    assert!(dry.contains(": Hard disk image: source image="), "{dry}");
    let name = format!("{suggested}_1734567890_123");
    h.ok(&["import", &h.path("box/box.ovf"), "--vsys", "0", "--vmname", &name]);
    let id = uuid_of(&h.ok(&["list", "vms"]), &name);

    let mr = h.mr(&id);
    assert!(mr.contains(&format!("name=\"{name}\"")) && mr.contains("VMState=\"poweroff\""), "{mr}");
    h.ok(&["modifyvm", &id, "--macaddress1", "080027ABCDEF"]);
    assert!(h.mr(&id).contains("macaddress1=\"080027ABCDEF\""));
    assert!(h.oxy(&["get", &translate_name(&name)]).contains("net.0.mac=08:00:27:ab:cd:ef"));
    h.ok(&["modifyvm", &id, "--natpf1", "ssh,tcp,127.0.0.1,2222,,22"]);
    h.ok(&["setextradata", &id, "VBoxInternal/CPUM/SSE4.1", "1"]);
    assert_eq!(h.ok(&["getextradata", &id, "VBoxInternal/CPUM/SSE4.1"]), "Value: 1\n");
    h.ok(&["sharedfolder", "add", &id, "--name", "vagrant", "--hostpath", h.dir.path().to_str().unwrap(), "--automount"]);
    assert!(h.mr(&id).contains("SharedFolderNameMachineMapping1=\"vagrant\""));
    h.ok(&["startvm", &id, "--type", "headless"]);
    h.ok(&["guestproperty", "set", &id, "/VirtualBox/GuestAdd/Custom", "hello"]);
    assert_eq!(h.ok(&["guestproperty", "get", &id, "/VirtualBox/GuestAdd/Custom"]), "Value: hello\n");
    let ip = h.ok(&["guestproperty", "get", &id, "/VirtualBox/GuestInfo/Net/0/V4/IP"]);
    assert!(ip.starts_with("Value: 10.120."), "{ip}");
    let en = h.ok(&["guestproperty", "enumerate", &id, "--patterns", "/VirtualBox/GuestInfo/Net/*"]);
    assert!(en.contains("/VirtualBox/GuestInfo/Net/0/V4/IP"), "{en}");
    let snap = h.ok(&["snapshot", &id, "take", "before", "--live"]);
    assert!(snap.starts_with("Snapshot taken. UUID: "), "{snap}");
    let list = h.ok(&["snapshot", &id, "list", "--machinereadable"]);
    assert!(list.contains("SnapshotName=\"before\""), "{list}");
    h.ok(&["snapshot", &id, "take", "newest", "--live"]);
    h.ok(&["snapshot", &id, "delete", "newest"]);
    assert!(h.mr(&id).contains("VMState=\"running\""));
    assert!(!h.ok(&["snapshot", &id, "list", "--machinereadable"]).contains("newest"));
    h.ok(&["controlvm", &id, "poweroff"]);
    h.ok(&["snapshot", &id, "restore", "before"]);
    h.ok(&["snapshot", &id, "delete", "before"]);
    let (code, _) = h.fails(&["snapshot", &id, "list"]);
    assert_eq!(code, 1);
    h.ok(&["unregistervm", &id, "--delete"]);
    assert!(h.ok(&["list", "vms"]).is_empty());
}

fn translate_name(vbox: &str) -> String {
    vbox_cli::translate::engine_name(vbox, &|_| false)
}

/// Errors carry VirtualBox's lines and exit codes; unsupported commands give a fixed answer.
#[test]
fn errors_and_unsupported_commands() {
    let h = H::new();
    let (code, err) = h.fails(&["showvminfo", "nope"]);
    assert_eq!(code, 1);
    assert!(err.contains("VBoxManage: error: Could not find a registered machine named 'nope'"), "{err}");
    assert!(err.contains("Details: code VBOX_E_OBJECT_NOT_FOUND (0x80bb0001), component VirtualBoxWrap, interface IVirtualBox"), "{err}");
    let (code, _) = h.fails(&["bogus"]);
    assert_eq!(code, 2);
    for args in [vec!["extpack", "cleanup"], vec!["unattended", "detect", "--iso", "x.iso"]] {
        let (code, err) = h.fails(&args);
        assert_eq!(code, 1, "{args:?}");
        assert!(err.starts_with("VBoxManage: error: "), "{err}");
    }
    h.ok(&["createvm", "--name", "x", "--register"]);
    let (code, err) = h.fails(&["controlvm", "x", "pause"]);
    assert_eq!(code, 1);
    assert!(err.contains("VBOX_E_INVALID_VM_STATE"), "{err}");
}

/// Media, clones, moves, NAT networks and host-only interfaces.
#[test]
fn media_clone_and_networks() {
    let h = H::new();
    h.ok(&["createvm", "--name", "src", "--ostype", "Linux26_64", "--register"]);
    h.ok(&["createmedium", "disk", "--filename", &h.path("a.vdi"), "--size", "32"]);
    let info = h.ok(&["showmediuminfo", &h.path("a.vdi")]);
    assert!(info.contains("Storage format: VDI") && info.contains("Capacity:       32 MBytes"), "{info}");
    h.ok(&["modifymedium", &h.path("a.vdi"), "--resize", "64"]);
    assert!(h.ok(&["showmediuminfo", &h.path("a.vdi")]).contains("Capacity:       64 MBytes"));
    h.ok(&["clonemedium", &h.path("a.vdi"), &h.path("b.vmdk"), "--format", "VMDK"]);
    assert!(h.ok(&["list", "hdds"]).contains("b.vmdk"));
    h.ok(&["closemedium", "disk", &h.path("b.vmdk"), "--delete"]);
    assert!(!Path::new(&h.path("b.vmdk")).exists());
    std::fs::write(h.path("raw.img"), vec![0u8; 1 << 20]).unwrap();
    h.ok(&["convertfromraw", &h.path("raw.img"), &h.path("raw.vdi"), "--format", "VDI"]);
    h.ok(&["storagectl", "src", "--name", "SATA", "--add", "sata"]);
    h.ok(&["storageattach", "src", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("a.vdi")]);
    h.ok(&["modifymedium", &h.path("a.vdi"), "--resize", "96"]);
    h.ok(&["modifymedium", &h.path("a.vdi"), "--compact"]);
    assert!(h.ok(&["showmediuminfo", &h.path("a.vdi")]).contains("Capacity:       96 MBytes"), "also as a machine's disk");
    let (code, err) = h.fails(&["closemedium", "disk", &h.path("a.vdi")]);
    assert!(code == 1 && err.contains("VBOX_E_OBJECT_IN_USE"), "{err}");
    let cl = h.ok(&["clonevm", "src", "--name", "dst", "--register"]);
    assert!(cl.contains("Machine has been successfully cloned as \"dst\""), "{cl}");
    let a = h.mr("src");
    let b = h.mr("dst");
    let mac = |s: &str| s.lines().find(|l| l.starts_with("macaddress1=")).unwrap().to_string();
    assert_ne!(mac(&a), mac(&b));
    h.ok(&["movevm", "dst", "--type", "basic", "--folder", &h.path("moved")]);
    assert!(h.mr("dst").contains(&h.path("moved")));
    h.ok(&["natnetwork", "add", "--netname", "natnet1", "--network", "10.0.42.0/24", "--enable", "--dhcp", "on", "--port-forward-4", "ssh:tcp:[127.0.0.1]:2022:[10.0.42.5]:22"]);
    assert!(h.oxy(&["net", "show", "natnet-natnet1", "--json"]).contains("2022"));
    h.ok(&["natnetwork", "modify", "--netname", "natnet1", "--port-forward-4", "delete", "ssh"]);
    assert!(!h.oxy(&["net", "show", "natnet-natnet1", "--json"]).contains("2022"));
    h.ok(&["createmedium", "disk", "--filename", &h.path("child.vdi"), "--diffparent", &h.path("a.vdi")]);
    let info = h.ok(&["showmediuminfo", &h.path("child.vdi")]);
    assert!(info.contains("Parent UUID:") && !info.contains("Parent UUID:    base"), "{info}");
    assert!(h.ok(&["list", "natnets"]).contains("Name:         natnet1"));
    h.ok(&["natnetwork", "remove", "--netname", "natnet1"]);
    let ho = h.ok(&["hostonlyif", "create"]);
    assert!(ho.contains("Interface 'vboxnet0' was successfully created"), "{ho}");
    assert!(h.ok(&["list", "hostonlyifs"]).contains("Name:            vboxnet0"));
    h.ok(&["dhcpserver", "add", "--network", "natnet2", "--server-ip", "10.0.43.2", "--netmask", "255.255.255.0", "--lower-ip", "10.0.43.10", "--upper-ip", "10.0.43.20", "--enable"]);
    assert!(h.ok(&["list", "dhcpservers"]).contains("natnet2"));
    h.ok(&["setproperty", "machinefolder", &h.path("vms")]);
    assert!(h.ok(&["list", "systemproperties"]).contains(&h.path("vms")));
    assert!(h.ok(&["list", "ostypes"]).contains("ID / Description: Ubuntu_64 --"));
    assert!(h.ok(&["list", "groups"]).contains("\"/\""));
}

/// Controls of a running machine, guest control, save and discard, OVA round trip.
#[test]
fn running_machine_controls() {
    let h = H::new();
    h.ok(&["createvm", "--name", "run", "--ostype", "Ubuntu_64", "--register"]);
    h.ok(&["modifyvm", "run", "--cpus", "2", "--cpuhotplug", "on", "--memory", "512"]);
    h.ok(&["createmedium", "disk", "--filename", &h.path("run.vdi"), "--size", "64"]);
    h.ok(&["storagectl", "run", "--name", "SATA", "--add", "sata"]);
    h.ok(&["storageattach", "run", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("run.vdi")]);
    h.ok(&["bandwidthctl", "run", "add", "slow", "--type", "disk", "--limit", "10M"]);
    assert!(h.ok(&["bandwidthctl", "run", "list"]).contains("slow"));
    h.ok(&["storageattach", "run", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("run.vdi"), "--bandwidthgroup", "slow"]);
    assert_eq!(h.oxy(&["get", "run", "disk.0.bps"]).trim(), "10M");
    h.ok(&["usbfilter", "add", "0", "--target", "run", "--name", "stick", "--vendorid", "1234", "--productid", "5678"]);
    assert_eq!(h.oxy(&["get", "run", "usb.0.host"]).trim(), "1234:5678");
    assert_eq!(h.oxy(&["get", "run", "usb.0.optional"]).trim(), "true");
    h.ok(&["list", "usbhost"]);
    h.ok(&["guestproperty", "set", "run", "/Custom/Before", "early"]);
    assert!(h.oxy(&["prop", "ls", "run"]).contains("early"));
    h.ok(&["startvm", "run", "--type", "headless"]);
    let mock = h.path("oxy/machines/run/run/agent-mock");
    std::fs::create_dir_all(&mock).unwrap();
    std::fs::write(format!("{mock}/passwd"), format!("u:p:{}\n", h.path(""))).unwrap();
    h.ok(&["controlvm", "run", "reset"]);
    assert!(h.mr("run").contains("VMState=\"running\""));
    let (code, err) = h.fails(&["controlvm", "run", "usbattach", "6b1c5e2a-0000-4000-8000-000000000001"]);
    assert!(code == 1 && err.contains("is not currently attached to this host"), "{err}");
    h.ok(&["controlvm", "run", "natpf1", "web,tcp,127.0.0.1,8080,,80"]);
    assert!(h.oxy(&["get", "run", "forward"]).contains("forward.0.host=8080"));
    h.ok(&["controlvm", "run", "natpf1", "delete", "web"]);
    assert!(!h.oxy(&["get", "run", "forward"]).contains("8080"));
    h.ok(&["controlvm", "run", "setlinkstate1", "off"]);
    assert!(h.oxy(&["get", "run", "net.0.link"]).trim() == "false");
    assert!(h.mr("run").contains("cableconnected1=\"off\""));
    h.ok(&["controlvm", "run", "setlinkstate1", "on"]);
    h.ok(&["controlvm", "run", "pause"]);
    assert!(h.mr("run").contains("VMState=\"paused\""));
    h.ok(&["controlvm", "run", "resume"]);
    assert!(h.mr("run").contains("VMState=\"running\""));
    let r = h.run(&["guestcontrol", "run", "run", "--exe", "/bin/sh", "--username", "u", "--password", "p", "--", "sh", "-c", "echo hi; exit 3"]);
    assert_eq!(r.status.code(), Some(3), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(String::from_utf8_lossy(&r.stdout).contains("hi"));
    let (code, err) = h.fails(&["guestcontrol", "run", "run", "--exe", "/bin/true", "--username", "u", "--password", "wrong"]);
    assert!(code == 1 && err.contains("not able to logon"), "{err}");
    let ls = h.ok(&["guestcontrol", "run", "list", "sessions", "--username", "u", "--password", "p"]);
    assert!(ls.contains("guest sessions"), "{ls}");
    std::fs::write(h.path("up.txt"), "payload").unwrap();
    let gdir = h.path("guestdir");
    h.ok(&["guestcontrol", "run", "mkdir", "--parents", &gdir, "--username", "u", "--password", "p"]);
    h.ok(&["guestcontrol", "run", "copyto", &h.path("up.txt"), &format!("{gdir}/up.txt"), "--username", "u", "--password", "p"]);
    h.ok(&["guestcontrol", "run", "copyfrom", &format!("{gdir}/up.txt"), &h.path("down.txt"), "--username", "u", "--password", "p"]);
    std::fs::create_dir_all(h.path("tree")).unwrap();
    std::fs::write(h.path("tree/f"), "x").unwrap();
    std::os::unix::fs::symlink("/etc/hostname", h.path("tree/out")).unwrap();
    let o = h.run(&["guestcontrol", "run", "copyfrom", "-R", &h.path("tree"), &h.path("tree2"), "--username", "u", "--password", "p"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stderr).contains("1 symbolic link(s) that lead out"), "{o:?}");
    assert!(Path::new(&h.path("tree2/f")).exists() && !Path::new(&h.path("tree2/out")).is_symlink());
    let log = h.ok(&["showvminfo", "run", "--log", "0"]);
    assert!(log.contains(" info manager: state stopped to starting\n") && !log.contains('{'), "{log}");
    assert_eq!(std::fs::read_to_string(h.path("down.txt")).unwrap(), "payload");
    h.ok(&["guestcontrol", "run", "stat", &format!("{gdir}/up.txt"), "--username", "u", "--password", "p"]);
    h.ok(&["guestcontrol", "run", "rm", &format!("{gdir}/up.txt"), "--username", "u", "--password", "p"]);
    h.ok(&["metrics", "query", "run"]);
    assert!(h.ok(&["debugvm", "run", "statistics"]).contains("<Statistics>"));
    h.ok(&["controlvm", "run", "savestate"]);
    assert!(h.mr("run").contains("VMState=\"saved\""));
    h.ok(&["discardstate", "run"]);
    assert!(h.mr("run").contains("VMState=\"poweroff\""));
    h.ok(&["snapshot", "run", "take", "s1", "--description", "first"]);
    h.ok(&["snapshot", "run", "edit", "s1", "--description", "changed", "--name", "renamed"]);
    let sl = h.ok(&["snapshot", "run", "list", "--machinereadable"]);
    assert!(sl.contains("SnapshotDescription=\"changed\"") && sl.contains("SnapshotName=\"renamed\""), "{sl}");
    assert!(h.oxy(&["snapshot", "ls", "run"]).contains("renamed"));
    h.ok(&["snapshot", "run", "restorecurrent"]);
    h.ok(&["export", "run", "--output", &h.path("run.ova")]);
    h.ok(&["import", &h.path("run.ova"), "--vsys", "0", "--vmname", "copy"]);
    let mr = h.mr("copy");
    assert!(mr.contains("memory=512") && mr.contains("\"SATA-0-0\"="), "{mr}");
}

/// Disk encryption through the engine, attached (machine key store) and detached (key store beside the file).
#[test]
fn medium_encryption() {
    let h = H::new();
    h.ok(&["createvm", "--name", "enc", "--ostype", "Ubuntu_64", "--register"]);
    h.ok(&["createmedium", "disk", "--filename", &h.path("enc.vdi"), "--size", "16"]);
    h.ok(&["storagectl", "enc", "--name", "SATA", "--add", "sata"]);
    h.ok(&["storageattach", "enc", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("enc.vdi")]);
    std::fs::write(h.path("pw"), "hunter22").unwrap();
    std::fs::write(h.path("bad"), "nope").unwrap();
    h.ok(&["encryptmedium", &h.path("enc.vdi"), "--newpassword", &h.path("pw"), "--newpasswordid", "k1", "--cipher", "AES-XTS256-PLAIN64"]);
    assert_eq!(h.ok(&["checkmediumpwd", &h.path("enc.vdi"), &h.path("pw")]), "The given password is correct\n");
    let (code, err) = h.fails(&["checkmediumpwd", &h.path("enc.vdi"), &h.path("bad")]);
    assert!(code == 1 && err.contains("VBOX_E_PASSWORD_INCORRECT"), "{err}");
    assert!(h.ok(&["showmediuminfo", &h.path("enc.vdi")]).contains("Encryption:     enabled"));

    std::fs::write(h.path("pw2"), "correct horse").unwrap();
    h.ok(&["createmedium", "disk", "--filename", &h.path("loose.vdi"), "--size", "16"]);
    h.ok(&["encryptmedium", &h.path("loose.vdi"), "--newpassword", &h.path("pw"), "--newpasswordid", "k2"]);
    assert_eq!(h.ok(&["checkmediumpwd", &h.path("loose.vdi"), &h.path("pw")]), "The given password is correct\n");
    h.ok(&["encryptmedium", &h.path("loose.vdi"), "--oldpassword", &h.path("pw"), "--newpassword", &h.path("pw2"), "--newpasswordid", "k2"]);
    let (code, _) = h.fails(&["checkmediumpwd", &h.path("loose.vdi"), &h.path("pw")]);
    assert_eq!(code, 1);
    h.ok(&["encryptmedium", &h.path("loose.vdi"), "--oldpassword", &h.path("pw2")]);
    assert!(!h.ok(&["showmediuminfo", &h.path("loose.vdi")]).contains("Encryption:     enabled"));
}

/// `encryptvm`: sealed settings, passwords kept between commands in the
/// runtime directory, the attached disk encrypted by the engine, decryption.
#[test]
fn machine_encryption() {
    let h = H::new();
    h.ok(&["createvm", "--name", "sealed", "--ostype", "Ubuntu_64", "--register"]);
    h.ok(&["createmedium", "disk", "--filename", &h.path("s.vdi"), "--size", "16"]);
    h.ok(&["storagectl", "sealed", "--name", "SATA", "--add", "sata"]);
    h.ok(&["storageattach", "sealed", "--storagectl", "SATA", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("s.vdi")]);
    std::fs::write(h.path("pw"), "vm-secret\n").unwrap();
    std::fs::write(h.path("pw2"), "next").unwrap();
    std::fs::write(h.path("bad"), "nope").unwrap();
    h.ok(&["encryptvm", "sealed", "setencryption", "--new-password", &h.path("pw"), "--new-password-id", "vm", "--cipher", "AES-256"]);
    let file = std::fs::read_to_string(h.path("VirtualBox VMs/sealed/sealed.vbox")).unwrap();
    assert!(file.contains("<MachineEncrypted uuid=") && !file.contains("<Hardware"), "{file}");
    assert!(h.mr("sealed").contains("name=\"sealed\""));
    assert_eq!(h.ok(&["encryptvm", "sealed", "checkpassword", &h.path("pw")]), "The given password is correct\n");
    let (code, err) = h.fails(&["encryptvm", "sealed", "checkpassword", &h.path("bad")]);
    assert!(code == 1 && err.contains("VBOX_E_PASSWORD_INCORRECT"), "{err}");
    h.ok(&["encryptvm", "sealed", "removepassword", "vm"]);
    let (_, err) = h.fails(&["showvminfo", "sealed"]);
    assert!(err.contains("password with the ID 'vm' is missing"), "{err}");
    let (_, err) = h.fails(&["encryptvm", "sealed", "addpassword", "--password", &h.path("bad"), "--password-id", "vm"]);
    assert!(err.contains("VBOX_E_PASSWORD_INCORRECT"), "{err}");
    h.ok(&["encryptvm", "sealed", "addpassword", "--password", &h.path("pw"), "--password-id", "vm"]);
    assert!(h.ok(&["showmediuminfo", &h.path("s.vdi")]).contains("Encryption:     enabled"));
    h.ok(&["startvm", "sealed", "--type", "headless"]);
    h.ok(&["controlvm", "sealed", "poweroff"]);
    h.ok(&["encryptvm", "sealed", "setencryption", "--old-password", &h.path("pw"), "--new-password", &h.path("pw2"), "--new-password-id", "vm2", "--cipher", "AES-128"]);
    h.ok(&["encryptvm", "sealed", "setencryption", "--old-password", &h.path("pw2")]);
    let file = std::fs::read_to_string(h.path("VirtualBox VMs/sealed/sealed.vbox")).unwrap();
    assert!(file.contains("<Machine ") && !file.contains("MachineEncrypted"), "{file}");
    assert!(h.ok(&["showmediuminfo", &h.path("s.vdi")]).contains("Encryption:     disabled"));
}

/// The variable store of a sealed machine is sealed too; the known password opens it.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn variables_of_a_sealed_machine() {
    let h = H::engine();
    h.ok(&["createvm", "--name", "sealed", "--ostype", "Ubuntu_64", "--register"]);
    std::fs::write(h.path("pw"), "vm-secret\n").unwrap();
    h.ok(&["encryptvm", "sealed", "setencryption", "--new-password", &h.path("pw"), "--new-password-id", "vm", "--cipher", "AES-256"]);
    h.ok(&["modifyvm", "sealed", "--firmware", "efi"]);
    std::fs::write(h.path("mok.der"), cert(1)).unwrap();
    h.ok(&["modifynvram", "sealed", "enrollmok", "--mok", &h.path("mok.der"), "--owner-uuid", OWNER]);
    h.ok(&["modifynvram", "sealed", "queryvar", "--name", "MokList", "--filename", &h.path("var")]);
    let mut var = std::fs::read(h.path("var")).unwrap();
    *var.last_mut().unwrap() = 7;
    std::fs::write(h.path("var"), &var).unwrap();
    h.ok(&["modifynvram", "sealed", "changevar", "--name", "MokList", "--filename", &h.path("var")]);
    h.ok(&["modifynvram", "sealed", "queryvar", "--name", "MokList", "--filename", &h.path("var2")]);
    assert_eq!(std::fs::read(h.path("var2")).unwrap(), var);
    let (_, err) = h.fails(&["modifynvram", "sealed", "changevar", "--name", "MokList", "--filename", &h.path("pw")]);
    assert!(err.contains("E_INVALIDARG"), "only keys go into it: {err}");
}

/// An OVA whose disk is stored gzip-compressed (`ovf:compression="gzip"`).
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn ova_with_a_gzip_compressed_disk() {
    let h = H::engine();
    let raw: Vec<u8> = (0..(4u32 << 20)).map(|i| (i / 4096) as u8 ^ (i as u8)).collect();
    std::fs::write(h.path("d.raw"), &raw).unwrap();
    h.oxy(&["disk", "convert", &h.path("d.raw"), &h.path("d.vmdk")]);
    let vmdk = std::fs::read(h.path("d.vmdk")).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gz, &vmdk).unwrap();
    let gz = gz.finish().unwrap();
    let ovf = format!(
        r#"<?xml version="1.0"?>
<Envelope ovf:version="1.0" xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData">
  <References><File ovf:href="disk1.vmdk.gz" ovf:id="file1" ovf:size="{}" ovf:compression="gzip"/></References>
  <DiskSection><Info>d</Info><Disk ovf:capacity="{}" ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#sparse"/></DiskSection>
  <VirtualSystem ovf:id="gz"><Info>x</Info>
    <OperatingSystemSection ovf:id="96"><Info>x</Info></OperatingSystemSection>
    <VirtualHardwareSection><Info>x</Info>
      <System><vssd:InstanceID>0</vssd:InstanceID><vssd:VirtualSystemIdentifier>gz</vssd:VirtualSystemIdentifier><vssd:VirtualSystemType>virtualbox-2.2</vssd:VirtualSystemType></System>
      <Item><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>1</rasd:VirtualQuantity></Item>
      <Item><rasd:AllocationUnits>MegaBytes</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>256</rasd:VirtualQuantity></Item>
      <Item><rasd:Address>0</rasd:Address><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>AHCI</rasd:ResourceSubType><rasd:ResourceType>20</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>/disk/vmdisk1</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>
"#,
        gz.len(),
        raw.len()
    );
    let ova = h.path("gz.ova");
    let mut b = tar::Builder::new(std::fs::File::create(&ova).unwrap());
    for (name, data) in [("gz.ovf", ovf.as_bytes()), ("disk1.vmdk.gz", &gz[..])] {
        let mut hd = tar::Header::new_ustar();
        hd.set_size(data.len() as u64);
        hd.set_mode(0o644);
        hd.set_cksum();
        b.append_data(&mut hd, name, data).unwrap();
    }
    b.into_inner().unwrap();
    h.ok(&["import", &ova]);
    let mr = h.mr("gz");
    let disk = mr.lines().find(|l| l.starts_with("\"SATA-0-0\"=")).unwrap().split('"').nth(3).unwrap().to_string();
    h.oxy(&["disk", "convert", &disk, &h.path("back.raw"), "--format", "raw"]);
    assert!(std::fs::read(h.path("back.raw")).unwrap() == raw, "the imported disk holds the packaged bytes");
}

/// Old guest types get the engine's kinds for old systems, the engine says
/// whether the kind runs its agent, and a running machine's adapter moves to
/// another network.
#[test]
fn old_guest_kinds_agent_capability_and_adapter_of_a_running_machine() {
    let h = H::new();
    for (name, ty, kind) in [("me", "WindowsMe", "windows-9x"), ("warp", "OS2Warp4", "old-pc"), ("deb", "Debian12_64", "debian-12")] {
        h.ok(&["createvm", "--name", name, "--ostype", ty, "--register"]);
        h.ok(&["modifyvm", name, "--memory", "256", "--nic1", "nat"]);
        assert_eq!(h.oxy(&["get", name, "os"]).trim(), kind, "{ty}");
    }
    assert!(h.oxy(&["show", "me", "--json"]).contains("\"agent_capable\": false"));
    assert!(h.oxy(&["show", "deb", "--json"]).contains("\"agent_capable\": true"));
    assert_eq!(h.oxy(&["get", "deb", "agent.enabled"]).trim(), "true");
    assert_eq!(h.oxy(&["get", "me", "agent.enabled"]).trim(), "false");

    let o = h.run_env(&["startvm", "me", "--type", "headless"], &[("OXY_SIM_NO_AGENT", "1")]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let (code, err) = h.fails(&["guestcontrol", "me", "run", "--exe", "/bin/true", "--username", "u", "--password", "p"]);
    assert!(code == 1 && err.contains("The guest execution service is not ready (yet)."), "{err}");

    h.ok(&["controlvm", "me", "nic1", "intnet", "lan"]);
    assert!(h.mr("me").contains("nic1=\"intnet\""));
    let net = h.oxy(&["get", "me", "net.0.network"]);
    assert!(net.trim() != "nat" && net.contains("lan"), "{net}");
    assert!(h.mr("me").contains("VMState=\"running\""));
    h.ok(&["controlvm", "me", "nic1", "null"]);
    assert_eq!(h.oxy(&["get", "me", "net.0.network"]).trim(), "none");
    h.ok(&["controlvm", "me", "nic1", "nat"]);
    assert_eq!(h.oxy(&["get", "me", "net.0.network"]).trim(), "nat");
    assert!(h.mr("me").contains("nic1=\"nat\"") && h.mr("me").contains("VMState=\"running\""));
    h.ok(&["controlvm", "me", "poweroff"]);
    h.ok(&["modifyvm", "me", "--nic1", "intnet", "--intnet1", "lan"]);
    assert!(h.mr("me").contains("nic1=\"intnet\""));
}

/// A machine of type Other gets the kind the engine finds on its disk, a
/// FreeBSD on current hardware gets no agent port, and what the engine
/// warns about at start is shown.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn detected_kind_agent_port_by_kind_and_start_warnings() {
    let h = H::engine();
    let mut b = vec![0u8; 8 << 20];
    b[446] = 0x80;
    b[446 + 4] = 0x83;
    b[446 + 8..446 + 12].copy_from_slice(&63u32.to_le_bytes());
    b[446 + 12..446 + 16].copy_from_slice(&8000u32.to_le_bytes());
    b[510..512].copy_from_slice(&[0x55, 0xaa]);
    let sb = 63 * 512 + 1024;
    b[sb + 56..sb + 58].copy_from_slice(&0xef53u16.to_le_bytes());
    b[sb + 96..sb + 100].copy_from_slice(&0x2c2u32.to_le_bytes());
    std::fs::write(h.path("lx.img"), b).unwrap();
    h.ok(&["convertfromraw", &h.path("lx.img"), &h.path("lx.vdi"), "--format", "VDI"]);
    h.ok(&["createvm", "--name", "o", "--ostype", "Other", "--register"]);
    h.ok(&["modifyvm", "o", "--memory", "256"]);
    assert_eq!(h.oxy(&["get", "o", "os"]).trim(), "other");
    let ostype = |mr: &str| mr.lines().find(|l| l.starts_with("ostype=")).map(str::to_string);
    let recorded = ostype(&h.mr("o"));
    assert!(recorded.is_some());
    h.ok(&["storagectl", "o", "--name", "IDE", "--add", "ide"]);
    h.ok(&["storageattach", "o", "--storagectl", "IDE", "--port", "0", "--device", "0", "--type", "hdd", "--medium", &h.path("lx.vdi")]);
    assert_eq!(h.oxy(&["get", "o", "os"]).trim(), "linux");
    assert_eq!(ostype(&h.mr("o")), recorded, "the machine's own record keeps its type");

    h.ok(&["createvm", "--name", "fb", "--ostype", "FreeBSD_64", "--register"]);
    h.ok(&["modifyvm", "fb", "--memory", "256", "--firmware", "efi"]);
    assert_eq!(h.oxy(&["get", "fb", "os"]).trim(), "freebsd-14");
    assert_eq!(h.oxy(&["get", "fb", "agent.enabled"]).trim(), "false");
    assert!(h.oxy(&["show", "fb", "--json"]).contains("\"agent_capable\": false"));

    let o = h.run_env(&["startvm", "o", "--type", "headless"], &[("OXY_SIM_START_WARNING", "the firmware cannot boot from this controller")]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("warning: the firmware cannot boot from this controller"), "{err}");
    h.ok(&["controlvm", "o", "nic1", "nat"]);
    assert_eq!(h.oxy(&["get", "o", "os"]).trim(), "linux");
    h.ok(&["controlvm", "o", "poweroff"]);
}

/// `modifynvram secureboot` sets the engine's secure boot, keys enrolment is what
/// the engine's store already holds, odd CPU counts stay one socket, and a start
/// the engine refuses shows the command that solves it.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn secure_boot_from_modifynvram_cpu_counts_and_the_engines_fix_command() {
    let h = H::engine();
    h.ok(&["createvm", "--name", "sb", "--ostype", "Debian_64", "--register"]);
    h.ok(&["modifyvm", "sb", "--memory", "512", "--cpus", "6"]);
    let (_, err) = h.fails(&["modifynvram", "sb", "secureboot", "--enable"]);
    assert!(err.contains("does not use EFI firmware"), "{err}");
    h.ok(&["modifyvm", "sb", "--firmware", "efi"]);
    h.ok(&["modifynvram", "sb", "inituefivarstore"]);
    h.ok(&["modifynvram", "sb", "enrollmssignatures"]);
    h.ok(&["modifynvram", "sb", "enrollorclpk"]);
    h.ok(&["modifynvram", "sb", "secureboot", "--enable"]);
    assert_eq!(h.oxy(&["get", "sb", "boot.secure"]).trim(), "true");
    assert!(h.mr("sb").contains("SecureBoot=\"on\""), "{}", h.mr("sb"));
    assert_eq!(h.oxy(&["get", "sb", "cpu.count"]).trim(), "6");

    let o = h.run_env(&["startvm", "sb", "--type", "headless"], &[("OXY_SIM_FAIL_START", "could not open /dev/kvm: Permission denied")]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && err.contains("VBoxManage: error: run: sudo ") && err.contains(" setup kvm"), "{err}");
    h.ok(&["startvm", "sb", "--type", "headless"]);
    let (_, err) = h.fails(&["modifynvram", "sb", "secureboot", "--disable"]);
    assert!(err.contains("not mutable"), "{err}");
    h.ok(&["controlvm", "sb", "poweroff"]);
    h.ok(&["modifynvram", "sb", "secureboot", "--disable"]);
    assert_eq!(h.oxy(&["get", "sb", "boot.secure"]).trim(), "false");
}

/// The plugged CPUs reach the engine by their numbers, and come back.
#[test]
fn plugged_cpus_with_a_gap() {
    let h = H::new();
    h.ok(&["createvm", "--name", "c", "--ostype", "Debian_64", "--register"]);
    h.ok(&["modifyvm", "c", "--memory", "512", "--cpus", "4"]);
    h.ok(&["modifyvm", "c", "--cpu-hotplug", "on"]);
    h.ok(&["modifyvm", "c", "--unplug-cpu", "1"]);
    h.ok(&["modifyvm", "c", "--unplug-cpu", "2"]);
    let online = |n: u32| h.oxy(&["get", "c", &format!("cpu.{n}.online")]).trim().to_string();
    assert_eq!([0, 1, 2, 3].map(online), ["true", "false", "false", "true"]);
    h.oxy(&["set", "c", "cpu.2.online=true"]);
    h.ok(&["modifyvm", "c", "--description", "kept"]);
    assert_eq!([1, 2, 3].map(online), ["false", "true", "true"], "a change made in the engine stays");
    h.ok(&["startvm", "c", "--type", "headless"]);
    h.ok(&["controlvm", "c", "plugcpu", "1"]);
    assert_eq!(online(1), "true");
    h.ok(&["controlvm", "c", "unplugcpu", "3"]);
    h.ok(&["controlvm", "c", "nic1", "nat"]);
    assert_eq!([1, 2, 3].map(online), ["true", "true", "false"]);
    h.ok(&["controlvm", "c", "poweroff"]);
}

const OWNER: &str = "6b1c5e2a-0102-4304-8506-000000000001";
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";

/// `modifynvram` lists, reads, writes and deletes variables of a powered off EFI machine.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn modifynvram_variables() {
    let h = H::engine();
    h.ok(&["createvm", "--name", "v", "--ostype", "Debian_64", "--register"]);
    h.ok(&["modifyvm", "v", "--memory", "512", "--firmware", "efi"]);
    assert_eq!(h.ok(&["modifynvram", "v", "listvars"]), "");
    h.oxy(&["uefi", "set", "v", "BootNext", "--hex", "0100"]);
    h.oxy(&["uefi", "set", "v", "Timeout", "--hex", "0500"]);
    let l = h.ok(&["modifynvram", "v", "listvars"]);
    assert!(l.lines().any(|x| x == format!("{:<32} {{{GLOBAL}}}", "BootNext")), "{l}");
    assert_eq!(h.ok(&["modifynvram", "v", "queryvar", "--name", "Timeout"]), format!("0000000000000000/0000: 05 00{} ..\n", " ".repeat(42)));
    std::fs::write(h.path("new.bin"), [9u8, 0]).unwrap();
    h.ok(&["modifynvram", "v", "changevar", "--name", "Timeout", "--filename", &h.path("new.bin")]);
    h.ok(&["modifynvram", "v", "queryvar", "--name", "Timeout", "--filename", &h.path("got.bin")]);
    assert_eq!(std::fs::read(h.path("got.bin")).unwrap(), [9, 0]);
    let (_, err) = h.fails(&["modifynvram", "v", "changevar", "--name", "Nope", "--filename", &h.path("new.bin")]);
    assert!(err.contains("'Nope' could not be found") && err.contains("VBOX_E_OBJECT_NOT_FOUND"), "{err}");
    let (_, err) = h.fails(&["modifynvram", "v", "deletevar", "--name", "Nope", "--owner-uuid", GLOBAL]);
    assert!(err.contains("VBOX_E_OBJECT_NOT_FOUND") && err.contains("hint: "), "the engine's hint is shown: {err}");
    std::fs::write(h.path("big.bin"), vec![1u8; 33 << 10]).unwrap();
    let (_, err) = h.fails(&["modifynvram", "v", "changevar", "--name", "Timeout", "--filename", &h.path("big.bin")]);
    assert!(err.contains("bigger than 32KByte"), "{err}");

    // A clone takes the variables along, a moved machine keeps them.
    h.ok(&["clonevm", "v", "--name", "w", "--register"]);
    assert_eq!(h.oxy(&["uefi", "get", "w", "Timeout"]).trim(), "0900");
    h.ok(&["modifynvram", "v", "deletevar", "--name", "BootNext", "--owner-uuid", GLOBAL]);
    assert!(!h.ok(&["modifynvram", "v", "listvars"]).contains("BootNext"));
    assert!(h.ok(&["modifynvram", "w", "listvars"]).contains("BootNext"));

    h.ok(&["startvm", "v", "--type", "headless"]);
    let (_, err) = h.fails(&["modifynvram", "v", "listvars"]);
    assert!(err.contains("not mutable"), "{err}");
    h.ok(&["controlvm", "v", "poweroff"]);
    h.ok(&["modifynvram", "v", "inituefivarstore"]);
    assert_eq!(h.ok(&["modifynvram", "v", "listvars"]), "");
}

/// The user's own platform key and machine owner key, before and after the machine has a store.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn modifynvram_own_keys() {
    let h = H::engine();
    for (f, c) in [("pk.der", 1), ("pk2.der", 2), ("mok.der", 3), ("mok2.der", 4)] {
        std::fs::write(h.path(f), cert(c)).unwrap();
    }
    std::fs::write(h.path("junk"), "junk").unwrap();
    h.ok(&["createvm", "--name", "k", "--ostype", "Debian_64", "--register"]);
    h.ok(&["modifyvm", "k", "--memory", "512", "--firmware", "efi", "--chipset", "ich9"]);
    let var = |n: &str| h.oxy(&["uefi", "get", "k", n]).trim().to_string();
    let hex = |c: u8| cert(c).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let owner = "2a5e1c6b020104438506000000000001";

    h.ok(&["modifynvram", "k", "inituefivarstore"]);
    h.ok(&["modifynvram", "k", "enrollmssignatures"]);
    let (_, err) = h.fails(&["modifynvram", "k", "enrollpk", "--platform-key", &h.path("junk"), "--owner-uuid", OWNER]);
    assert!(err.contains("DER") && err.contains("E_INVALIDARG"), "{err}");
    h.ok(&["modifynvram", "k", "enrollpk", "--platform-key", &h.path("pk.der"), "--owner-uuid", OWNER]);
    h.ok(&["modifynvram", "k", "enrollmok", "--mok", &h.path("mok.der"), "--owner-uuid", OWNER]);
    h.ok(&["modifynvram", "k", "secureboot", "--enable"]);
    assert_eq!(h.oxy(&["get", "k", "boot.secure"]).trim(), "true");
    assert_eq!(h.oxy(&["get", "k", "platform.smm"]).trim(), "true", "the guest's own changes are kept on ICH9");
    let pk = var("PK");
    assert!(pk.contains(owner) && pk.ends_with(&hex(1)), "{pk}");
    let ms = var("KEK");
    assert!(ms.len() > 2000 && var("db").len() > 2000, "Microsoft's certificates stay");
    h.ok(&["modifynvram", "k", "enrollmok", "--mok", &h.path("mok2.der"), "--owner-uuid", OWNER]);
    h.ok(&["modifynvram", "k", "enrollmok", "--mok", &h.path("mok2.der"), "--owner-uuid", OWNER]);
    let mok = var("MokList");
    assert_eq!(mok.len(), 2 * 2 * 304, "two lists, the second enrolled once");
    assert!(mok.contains(&hex(3)) && mok.ends_with(&hex(4)));

    // The store has keys now: another platform key goes into it, the rest stays.
    h.ok(&["modifynvram", "k", "enrollpk", "--platform-key", &h.path("pk2.der"), "--owner-uuid", OWNER]);
    assert!(var("PK").ends_with(&hex(2)));
    assert_eq!((var("KEK"), var("MokList")), (ms.clone(), mok.clone()));
    assert_eq!(h.oxy(&["get", "k", "boot.secure"]).trim(), "true");
    let attrs: serde_json::Value = serde_json::from_str(&h.oxy(&["uefi", "ls", "k", "--json"])).unwrap();
    assert_eq!(attrs.as_array().unwrap().iter().find(|v| v["name"] == "PK").unwrap()["attribute_bits"], 39);
    let (_, err) = h.fails(&["modifynvram", "k", "deletevar", "--name", "PK", "--owner-uuid", GLOBAL]);
    assert!(err.contains("one of its keys") && err.contains("hint: "), "{err}");

    // Clone and move take the keys along; the engine's platform key comes back on request.
    h.ok(&["clonevm", "k", "--name", "k2", "--register"]);
    assert!(h.oxy(&["uefi", "get", "k2", "PK"]).trim().ends_with(&hex(2)));
    assert_eq!(h.oxy(&["uefi", "get", "k2", "MokList"]).trim(), mok);
    h.ok(&["movevm", "k", "--type", "basic", "--folder", &h.path("moved")]);
    assert!(h.oxy(&["get", "k", "boot.uefi_vars"]).trim().starts_with(&h.path("moved")));
    h.ok(&["startvm", "k", "--type", "headless"]);
    h.ok(&["controlvm", "k", "poweroff"]);
    h.ok(&["modifynvram", "k", "enrollorclpk"]);
    let pk = var("PK");
    assert!(!pk.contains(owner) && pk.len() > 800, "{pk}");
    assert!(!h.oxy(&["ls", "-a"]).contains("uefi-keys-"), "no helper machine is left");
    h.ok(&["modifynvram", "k", "inituefivarstore"]);
    assert_eq!(h.oxy(&["get", "k", "boot.secure"]).trim(), "false");
    assert_eq!(h.ok(&["modifynvram", "k", "listvars"]), "");

    // An installed guest's store gets the keys and keeps what is in it.
    h.ok(&["modifynvram", "k", "enrollmok", "--mok", &h.path("mok.der"), "--owner-uuid", OWNER]);
    h.oxy(&["uefi", "set", "k", "Timeout", "--hex", "0500"]);
    let o = h.run(&["modifynvram", "k", "secureboot", "--enable"]);
    assert!(o.status.success() && o.stderr.is_empty(), "{o:?}");
    assert_eq!(h.oxy(&["uefi", "ls", "k", "--json"]).matches("\"uefi_store\": true").count(), h.ok(&["modifynvram", "k", "listvars"]).lines().count());
    assert!(var("PK") == pk && var("KEK") == ms, "the engine's keys");
    assert!(var("MokList").ends_with(&hex(3)) && var("Timeout") == "0500");
    h.ok(&["modifynvram", "k", "enrollmok", "--mok", &h.path("mok2.der"), "--owner-uuid", OWNER]);
    h.ok(&["startvm", "k", "--type", "headless"]);
    h.ok(&["controlvm", "k", "poweroff"]);
    assert!(var("MokList").ends_with(&hex(4)) && var("Timeout") == "0500", "the start took the store as it is");
    // Keys enrolled while secure boot is off are in the store as well, and a clone has them.
    h.ok(&["modifynvram", "k", "inituefivarstore"]);
    h.oxy(&["uefi", "set", "k", "Timeout", "--hex", "0700"]);
    h.ok(&["modifynvram", "k", "enrollpk", "--platform-key", &h.path("pk.der"), "--owner-uuid", OWNER]);
    assert!(var("PK").ends_with(&hex(1)) && var("Timeout") == "0700");
    h.ok(&["clonevm", "k", "--name", "k3", "--register"]);
    assert!(h.oxy(&["uefi", "get", "k3", "PK"]).trim() == var("PK") && h.oxy(&["uefi", "get", "k3", "Timeout"]).trim() == "0700");
    h.ok(&["unregistervm", "k2", "--delete"]);
    assert!(!Path::new(&h.path("VirtualBox VMs/k2")).exists());
}

/// A file with these sectors, and a VMDK descriptor over it, which has no UUID.
fn flat_vmdk(dir: &Path, name: &str, extent: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let d = dir.join(name);
    let text = format!("# Disk DescriptorFile\nversion=1\nCID=12345678\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\n\nRW 2048 FLAT \"{extent}\" 0\n\nddb.adapterType = \"ide\"\n");
    std::fs::write(&d, text).unwrap();
    d.display().to_string()
}

/// Images people already have: parents in other folders, extents beside their descriptor,
/// links, spaces and umlauts. Each machine gets the file it was given.
#[test]
fn images_people_already_have() {
    let h = H::new();
    let file = |vm: &str| h.oxy(&["get", vm, "disk.0.file"]).trim().to_string();
    let attach = |vm: &str, medium: &str| {
        h.ok(&["createvm", "--name", vm, "--register"]);
        h.ok(&["storagectl", vm, "--name", "I", "--add", "ide"]);
        h.run(&["storageattach", vm, "--storagectl", "I", "--port", "0", "--device", "0", "--type", "hdd", "--medium", medium])
    };
    // Two images without a UUID stay two.
    for n in ["eins ä", "zwei"] {
        let d = PathBuf::from(h.path(n));
        let f = flat_vmdk(&d, "d.vmdk", "roh ü.img");
        std::fs::write(d.join("roh ü.img"), vec![7u8; 1 << 20]).unwrap();
        let vm = n.split(' ').next().unwrap();
        let o = attach(vm, &f);
        assert!(o.status.success(), "{o:?}");
        assert_eq!(file(vm), f);
        h.ok(&["startvm", vm, "--type", "headless"]);
        h.ok(&["controlvm", vm, "poweroff"]);
    }

    // A VDI names its parent by UUID alone: found in an unrelated folder all the same.
    let (base, child) = (h.path("Grundbilder für alle/base ä.vdi"), h.path("a/b/c d/child.vdi"));
    h.ok(&["createmedium", "disk", "--filename", &base, "--size", "8"]);
    h.ok(&["createmedium", "disk", "--filename", &child, "--diffparent", &base]);
    assert!(attach("kind", &child).status.success());
    h.ok(&["startvm", "kind", "--type", "headless"]);
    h.ok(&["controlvm", "kind", "poweroff"]);
    h.ok(&["modifymedium", "disk", &base, "--move", &h.path("a")]);
    h.ok(&["startvm", "kind", "--type", "headless"]);
    h.ok(&["controlvm", "kind", "poweroff"]);
    std::os::unix::fs::symlink(&child, h.path("link.vdi")).unwrap();
    h.ok(&["showmediuminfo", &h.path("link.vdi")]);
    assert_eq!(h.ok(&["list", "hdds"]).matches("child.vdi").count(), 1, "a link is the medium it leads to");
    // The same UUID twice is refused, not mixed up.
    std::fs::copy(base.replace("Grundbilder für alle", "a"), h.path("copy.vdi")).unwrap();
    let o = attach("copy", &h.path("copy.vdi"));
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("already exists"), "{o:?}");
    h.ok(&["unregistervm", "kind", "--delete"]);
    assert_eq!(std::fs::read_dir(h.path("a/b/c d")).unwrap().count(), 0, "nothing stays beside it");
}

/// An appliance with two disks comes back whole; one whose disk takes its data from
/// somewhere else on this computer is refused and leaves nothing.
#[test]
fn an_appliance_brings_its_own_files_only() {
    let h = H::new();
    h.ok(&["createvm", "--name", "zwei ä", "--register"]);
    h.ok(&["storagectl", "zwei ä", "--name", "I", "--add", "ide"]);
    for (n, size) in [("0", "8"), ("1", "9")] {
        let f = h.path(&format!("d{n} ü.vdi"));
        h.ok(&["createmedium", "disk", "--filename", &f, "--size", size]);
        h.ok(&["storageattach", "zwei ä", "--storagectl", "I", "--port", "0", "--device", n, "--type", "hdd", "--medium", &f]);
    }
    std::fs::create_dir_all(h.path("aus ß")).unwrap();
    h.ok(&["export", "zwei ä", "-o", &h.path("aus ß/a.ovf")]);
    h.ok(&["import", &h.path("aus ß/a.ovf"), "--vsys", "0", "--vmname", "neu"]);
    let size = |i: u32| {
        let v: serde_json::Value = serde_json::from_str(&h.oxy(&["disk", "show", "neu", &i.to_string(), "--json"])).unwrap();
        v["size"].as_u64().unwrap() >> 20
    };
    assert_eq!((size(0), size(1)), (8, 9));

    let _ = std::fs::remove_file(h.path("aus ß/a.mf"));
    let disk = std::fs::read_dir(h.path("aus ß")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "vmdk")).unwrap();
    std::fs::write(h.path("secret.img"), vec![5u8; 1 << 20]).unwrap();
    std::fs::remove_file(&disk).unwrap();
    flat_vmdk(disk.parent().unwrap(), disk.file_name().unwrap().to_str().unwrap(), &h.path("secret.img"));
    let (_, err) = h.fails(&["import", &h.path("aus ß/a.ovf"), "--vsys", "0", "--vmname", "bad"]);
    assert!(err.contains("in its own folder"), "{err}");
    assert!(!h.ok(&["list", "vms"]).contains("\"bad\"") && !Path::new(&h.path("VirtualBox VMs/bad")).exists());
}
