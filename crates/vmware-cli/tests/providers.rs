// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! The command sequences Packer's and Vagrant's VMware providers issue, in an isolated home: on
//! the fake `oxy` of this workspace, or on the engine for the tests that say so. The guest is this
//! computer in both, so guest paths here stay inside the test folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct H {
    dir: tempfile::TempDir,
    oxy: PathBuf,
    env: Vec<(&'static str, &'static str)>,
}

impl H {
    fn new() -> H {
        H { dir: tempfile::tempdir().unwrap(), oxy: fake_oxy::oxy(), env: Vec::new() }
    }

    /// On the engine itself.
    fn engine() -> H {
        H { dir: tempfile::tempdir().unwrap(), oxy: fake_oxy::engine(), env: Vec::new() }
    }

    fn path(&self, p: &str) -> String {
        self.dir.path().join(p).display().to_string()
    }

    fn cmd(&self, exe: &str, args: &[&str]) -> Output {
        let d = self.dir.path();
        Command::new(exe)
            .args(args)
            .envs(self.env.iter().copied())
            .current_dir(d)
            .env("OXY_BIN", &self.oxy)
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .env("XDG_CONFIG_HOME", d.join("config"))
            .env("XDG_DATA_HOME", d.join("data"))
            .env("OXY_VMWARE_QUIET", "1")
            .output()
            .unwrap()
    }

    fn ok_with(&self, exe: &str, args: &[&str]) -> String {
        let o = self.cmd(exe, args);
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        assert!(o.status.success(), "{exe} {args:?} failed ({:?}):\n{out}\n{}", o.status.code(), String::from_utf8_lossy(&o.stderr));
        out
    }

    fn vmrun(&self, args: &[&str]) -> String {
        let mut a = vec!["-T", "ws"];
        a.extend_from_slice(args);
        self.ok_with(env!("CARGO_BIN_EXE_vmrun"), &a)
    }

    fn vmrun_fails(&self, args: &[&str]) -> String {
        let o = self.cmd(env!("CARGO_BIN_EXE_vmrun"), args);
        assert_eq!(o.status.code(), Some(255), "{args:?} should fail");
        String::from_utf8_lossy(&o.stdout).to_string()
    }

    fn ovftool(&self, args: &[&str]) -> String {
        self.ok_with(env!("CARGO_BIN_EXE_ovftool"), args)
    }

    fn vdisk(&self, args: &[&str]) -> String {
        self.ok_with(env!("CARGO_BIN_EXE_vmware-vdiskmanager"), args)
    }

    fn oxy(&self, args: &[&str]) -> serde_json::Value {
        let d = self.dir.path();
        let o = Command::new(&self.oxy)
            .args(args)
            .arg("--json")
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .env("XDG_CONFIG_HOME", d.join("config"))
            .env("XDG_DATA_HOME", d.join("data"))
            .output()
            .unwrap();
        serde_json::from_slice(&o.stdout).unwrap_or(serde_json::Value::Null)
    }

    /// The single engine machine the tools made.
    fn machine(&self) -> serde_json::Value {
        let ls = self.oxy(&["ls", "-a"]);
        let name = ls.as_array().and_then(|a| a.first()).and_then(|m| m["name"].as_str()).unwrap_or_default().to_string();
        self.oxy(&["show", &name, "--full"])
    }

    fn write_vmx(&self, rel: &str, body: &str) -> String {
        let p = self.dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
        p.display().to_string()
    }
}

fn base_vmx(name: &str, disk: &str) -> String {
    format!(
        ".encoding = \"UTF-8\"\nconfig.version = \"8\"\nvirtualHW.version = \"19\"\ndisplayName = \"{name}\"\nguestOS = \"debian12-64\"\nmemsize = \"512\"\nnumvcpus = \"2\"\n\
         uuid.bios = \"56 4d aa bb cc dd ee ff-00 11 22 33 44 55 66 77\"\n\
         scsi0.present = \"TRUE\"\nscsi0.virtualDev = \"lsilogic\"\nscsi0:0.present = \"TRUE\"\nscsi0:0.fileName = \"{disk}\"\n\
         ethernet0.present = \"TRUE\"\nethernet0.connectionType = \"nat\"\nethernet0.virtualDev = \"e1000\"\nethernet0.addressType = \"generated\"\n"
    )
}

/// Packer `vmware-iso`: disk by vdiskmanager, a `.vmx` with the ISO and VNC,
/// start, address, stop, cleaned `.vmx`, compaction, OVA export.
#[test]
fn packer_vmware_iso_sequence() {
    let h = H::new();
    std::fs::create_dir_all(h.path("output")).unwrap();
    std::fs::write(h.path("install.iso"), vec![0u8; 1 << 20]).unwrap();
    let out = h.vdisk(&["-c", "-s", "64M", "-a", "lsilogic", "-t", "1", &h.path("output/disk.vmdk")]);
    assert!(out.contains("Virtual disk creation successful."), "{out}");
    assert!(String::from_utf8_lossy(&std::fs::read(h.path("output/disk.vmdk")).unwrap()).contains("ddb.adapterType = \"lsilogic\""));
    let vmx = h.write_vmx(
        "output/packer.vmx",
        &(base_vmx("packer-debian", "disk.vmdk")
            + &format!(
                "ide1:0.present = \"TRUE\"\nide1:0.fileName = \"{}\"\nide1:0.deviceType = \"cdrom-image\"\n\
                 RemoteDisplay.vnc.enabled = \"TRUE\"\nRemoteDisplay.vnc.port = \"5937\"\nRemoteDisplay.vnc.ip = \"127.0.0.1\"\n",
                h.path("install.iso")
            )),
    );
    h.vmrun(&["start", &vmx, "nogui"]);
    let m = h.machine();
    let spec = &m["spec"];
    assert_eq!(spec["screen"]["listen"], "127.0.0.1:5937", "{m}");
    assert_eq!(spec["disk"]["1"]["kind"], "cdrom");
    assert_eq!(spec["identity"]["dmi"]["system"]["manufacturer"], "VMware, Inc.");
    assert_eq!(spec["net"]["0"]["mac"], "00:0c:29:55:66:77");
    let list = h.vmrun(&["list"]);
    assert!(list.starts_with("Total running VMs: 1\n") && list.contains("packer.vmx"), "{list}");
    let ip = h.vmrun(&["getGuestIPAddress", &vmx, "-wait"]);
    assert!(ip.trim().split('.').count() == 4, "{ip}");
    h.vmrun(&["typeKeystrokesInGuest", &vmx, "root\n"]);
    h.vmrun(&["stop", &vmx, "soft"]);
    assert!(h.vmrun(&["list"]).starts_with("Total running VMs: 0"));
    // Packer removes the ISO and VNC from the .vmx before export.
    let text = std::fs::read_to_string(&vmx).unwrap();
    let cleaned: String = text.lines().filter(|l| !l.starts_with("ide1:0") && !l.starts_with("RemoteDisplay")).map(|l| format!("{l}\n")).collect();
    std::fs::write(&vmx, cleaned).unwrap();
    assert!(h.vdisk(&["-d", &h.path("output/disk.vmdk")]).contains("Defragmentation completed successfully."));
    assert!(h.vdisk(&["-k", &h.path("output/disk.vmdk")]).contains("Shrink completed successfully."));
    let r = h.ovftool(&["--noSSLVerify=true", "--skipManifestCheck", "-tt=ova", &vmx, &h.path("packer-debian.ova")]);
    assert!(r.contains("Completed successfully"), "{r}");
    let probe = h.ovftool(&[&h.path("packer-debian.ova")]);
    assert!(probe.contains("Name:          packer-debian") && probe.contains("Families:         vmx-19") && probe.contains("Capacity:       64.00 MB"), "{probe}");
    assert!(probe.contains("The manifest validates"), "{probe}");
    // And back to a .vmx that starts.
    let r = h.ovftool(&["--diskMode=thin", &h.path("packer-debian.ova"), &h.path("back")]);
    assert!(r.contains("Writing VMX file:"), "{r}");
    let back = h.path("back/packer-debian/packer-debian.vmx");
    let v = std::fs::read_to_string(&back).unwrap();
    assert!(v.contains("guestOS = \"debian12-64\"") && v.contains("scsi0:0.fileName = \"packer-debian-disk1.vmdk\""), "{v}");
    let desc = std::fs::read(h.path("back/packer-debian/packer-debian-disk1.vmdk")).unwrap();
    assert!(String::from_utf8_lossy(&desc).contains("ddb.adapterType = \"lsilogic\""));
    let info = h.oxy(&["disk", "show", &h.path("back/packer-debian/packer-debian-disk1.vmdk")]);
    assert_eq!(info["size"], 64 << 20, "{info}");
    h.vmrun(&["start", &back, "nogui"]);
    h.vmrun(&["stop", &back, "hard"]);
}

/// Packer `vmware-vmx` with a linked clone, and Vagrant's `vmware_desktop`
/// life cycle: clone from the box, edit, start, address, shared folders,
/// snapshots, suspend and resume, halt, destroy.
#[test]
fn vagrant_and_packer_vmx_sequences() {
    let h = H::new();
    std::fs::create_dir_all(h.path("box")).unwrap();
    h.vdisk(&["-c", "-s", "32M", "-a", "lsilogic", "-t", "0", &h.path("box/disk.vmdk")]);
    let master = h.write_vmx("box/box.vmx", &base_vmx("box", "disk.vmdk"));
    h.vmrun(&["snapshot", &master, "vagrant-linked"]);
    let snaps = h.vmrun(&["listSnapshots", &master]);
    assert_eq!(snaps, "Total snapshots: 1\nvagrant-linked\n");
    let vmx = h.path(".vagrant/machines/default/vmware_desktop/abc/box.vmx");
    h.vmrun(&["clone", &master, &vmx, "linked", "-snapshot=vagrant-linked", "-cloneName=default"]);
    let v = std::fs::read_to_string(&vmx).unwrap();
    assert!(v.contains("displayName = \"default\"") && !v.contains("56 4d aa bb"), "{v}");
    // Vagrant edits the .vmx before every start.
    let mut text = std::fs::read_to_string(&vmx).unwrap();
    text = text.replace("memsize = \"512\"", "memsize = \"1024\"");
    text.push_str("ethernet1.present = \"TRUE\"\nethernet1.connectionType = \"custom\"\nethernet1.vnet = \"vmnet2\"\nethernet1.virtualDev = \"vmxnet3\"\n");
    std::fs::write(&vmx, text).unwrap();
    h.vmrun(&["start", &vmx, "nogui"]);
    assert!(h.vmrun(&["list"]).contains("abc/box.vmx"));
    let ls = h.oxy(&["ls", "-a"]);
    let clone = ls.as_array().unwrap().iter().find(|m| m["name"].as_str().unwrap().starts_with("default-")).unwrap()["name"].as_str().unwrap().to_string();
    let show = h.oxy(&["show", &clone, "--full"]);
    assert_eq!(show["spec"]["memory"], 1 << 30, "{show}");
    assert_eq!(show["spec"]["net"]["1"]["network"], "vmnet2");
    let ip = h.vmrun(&["getGuestIPAddress", &vmx]);
    assert!(!ip.trim().is_empty());
    assert_eq!(h.vmrun(&["checkToolsState", &vmx]), "The VMware Tools are running\n");
    let share = h.path("project");
    std::fs::create_dir_all(&share).unwrap();
    h.vmrun(&["enableSharedFolders", &vmx]);
    h.vmrun(&["addSharedFolder", &vmx, "vagrant", &share]);
    h.vmrun(&["setSharedFolderState", &vmx, "vagrant", &share, "readonly"]);
    let show = h.oxy(&["show", &clone, "--full"]);
    assert_eq!(show["spec"]["share"]["0"]["tag"], "vagrant", "{show}");
    assert_eq!(show["spec"]["share"]["0"]["guest"], "/mnt/hgfs/vagrant");
    assert_eq!(show["spec"]["share"]["0"]["readonly"], true);
    h.vmrun(&["removeSharedFolder", &vmx, "vagrant"]);
    assert!(h.oxy(&["show", &clone, "--full"])["spec"]["share"]["0"].is_null());
    h.vmrun(&["snapshot", &vmx, "before"]);
    h.vmrun(&["snapshot", &vmx, "after"]);
    assert_eq!(h.vmrun(&["listSnapshots", &vmx, "showTree"]), "Total snapshots: 2\nbefore\n\tafter\n");
    h.vmrun(&["revertToSnapshot", &vmx, "before"]);
    h.vmrun(&["deleteSnapshot", &vmx, "before", "andDeleteChildren"]);
    assert_eq!(h.vmrun(&["listSnapshots", &vmx]), "Total snapshots: 0\n");
    if h.vmrun(&["list"]).starts_with("Total running VMs: 0") {
        h.vmrun(&["start", &vmx, "nogui"]);
    }
    h.vmrun(&["suspend", &vmx, "hard"]);
    assert_eq!(h.oxy(&["show", &clone])["state"], "saved");
    h.vmrun(&["start", &vmx, "nogui"]);
    assert_eq!(h.oxy(&["show", &clone])["state"], "running");
    h.vmrun(&["stop", &vmx, "soft"]);
    h.vmrun(&["deleteVM", &vmx]);
    assert!(!Path::new(&vmx).exists());
    assert!(h.oxy(&["show", &clone])["name"].is_null());
    // Packer vmware-vmx: a full clone of the source, built and exported.
    let out = h.path("packer-out/out.vmx");
    h.vmrun(&["clone", &master, &out, "full", "-cloneName=built"]);
    h.vmrun(&["start", &out, "nogui"]);
    h.vmrun(&["stop", &out, "hard"]);
    let r = h.ovftool(&["-tt=ovf", &out, &h.path("ovf/built.ovf")]);
    assert!(r.contains("Completed successfully"), "{r}");
    let mf = std::fs::read_to_string(h.path("ovf/built.mf")).unwrap();
    assert!(mf.starts_with("SHA256(built.ovf)= ") && mf.contains("SHA256(built-disk1.vmdk)= "), "{mf}");
}

/// Guest operations, variables, devices, registration and the errors scripts match.
#[test]
fn guest_operations_and_errors() {
    let h = H::new();
    std::fs::create_dir_all(h.path("vm")).unwrap();
    h.vdisk(&["-c", "-s", "16M", "-t", "0", &h.path("vm/d.vmdk")]);
    let vmx = h.write_vmx("vm/g.vmx", &(base_vmx("guest ops", "d.vmdk") + "guestinfo.role = \"web\"\n"));
    let o = h.vmrun_fails(&["getGuestIPAddress", &vmx]);
    assert!(o.starts_with("Error: The virtual machine is not powered on: "), "{o}");
    let o = h.vmrun_fails(&["start", &h.path("vm/missing.vmx")]);
    assert!(o.starts_with("Error: Cannot open VM: "), "{o}");
    h.vmrun(&["register", &vmx]);
    assert!(h.vmrun(&["listRegisteredVM"]).contains("vm/g.vmx"));
    h.vmrun(&["start", &vmx, "nogui"]);
    let name = h.machine()["name"].as_str().unwrap().to_string();
    let mock = h.path(&format!("oxy/machines/{name}/run/agent-mock"));
    std::fs::create_dir_all(&mock).unwrap();
    std::fs::write(format!("{mock}/passwd"), format!("root:x:{0}\ntester:pw:{0}\n", h.path(""))).unwrap();
    let g = |p: &str| h.path(&format!("guest/{p}"));
    h.vmrun(&["-gu", "root", "-gp", "x", "createDirectoryInGuest", &vmx, &g("d")]);
    assert_eq!(h.vmrun(&["directoryExistsInGuest", &vmx, &g("d")]), "The directory exists.\n");
    std::fs::write(h.path("hello.txt"), "hello").unwrap();
    h.vmrun(&["CopyFileFromHostToGuest", &vmx, &h.path("hello.txt"), &g("d/a.txt")]);
    assert_eq!(h.vmrun(&["fileExistsInGuest", &vmx, &g("d/a.txt")]), "The file exists.\n");
    h.vmrun(&["renameFileInGuest", &vmx, &g("d/a.txt"), &g("d/b.txt")]);
    assert_eq!(h.vmrun(&["listDirectoryInGuest", &vmx, &g("d")]), "Directory list: 1\nb.txt\n");
    h.vmrun(&["CopyFileFromGuestToHost", &vmx, &g("d/b.txt"), &h.path("back.txt")]);
    std::fs::create_dir_all(g("tree")).unwrap();
    std::fs::write(g("tree/f"), "x").unwrap();
    std::os::unix::fs::symlink("/etc/hostname", g("tree/out")).unwrap();
    let o = h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "CopyFileFromGuestToHost", &vmx, &g("tree"), &h.path("tree2")]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stderr).contains("1 symbolic link(s) that lead out"), "{o:?}");
    assert!(Path::new(&h.path("tree2/f")).exists());
    assert_eq!(std::fs::read_to_string(h.path("back.txt")).unwrap(), "hello");
    h.vmrun(&["runProgramInGuest", &vmx, "/bin/sh", "-c", &format!("echo ran > {}", g("d/ran"))]);
    assert_eq!(std::fs::read_to_string(g("d/ran")).unwrap(), "ran\n");
    h.vmrun(&["-gu", "tester", "-gp", "pw", "runProgramInGuest", &vmx, "/bin/sh", "-c", &format!("echo user > {}", g("d/user"))]);
    assert_eq!(std::fs::read_to_string(g("d/user")).unwrap(), "user\n");
    let o = h.vmrun_fails(&["-gu", "tester", "-gp", "bad", "runProgramInGuest", &vmx, "/bin/true"]);
    assert_eq!(o, "Error: Invalid user name or password for the guest OS\n");
    h.vmrun(&["-gu", "tester", "-gp", "pw", "CopyFileFromHostToGuest", &vmx, &h.path("hello.txt"), &g("d/as-user.txt")]);
    assert_eq!(std::fs::read_to_string(g("d/as-user.txt")).unwrap(), "hello");
    let o = h.vmrun_fails(&["-gu", "tester", "-gp", "bad", "CopyFileFromHostToGuest", &vmx, &h.path("hello.txt"), &g("d/no.txt")]);
    assert_eq!(o, "Error: Invalid user name or password for the guest OS\n");
    let o = h.vmrun_fails(&["-gu", "tester", "-gp", "bad", "fileExistsInGuest", &vmx, &g("d/b.txt")]);
    assert_eq!(o, "Error: Invalid user name or password for the guest OS\n");
    assert_eq!(h.vmrun(&["-gu", "tester", "-gp", "pw", "fileExistsInGuest", &vmx, &g("d/b.txt")]), "The file exists.\n");
    let o = h.vmrun_fails(&["runProgramInGuest", &vmx, "/bin/sh", "-c", "exit 3"]);
    assert_eq!(o, "Error: Guest program exited with non-zero exit code: 3\n");
    h.vmrun(&["runScriptInGuest", &vmx, "/bin/sh", &format!("echo script > {}", g("d/script"))]);
    assert_eq!(std::fs::read_to_string(g("d/script")).unwrap(), "script\n");
    h.vmrun(&["deleteFileInGuest", &vmx, &g("d/b.txt")]);
    let o = h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["fileExistsInGuest", &vmx, &g("d/b.txt")]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "The file does not exist.\n");
    h.vmrun(&["deleteDirectoryInGuest", &vmx, &g("d")]);
    assert!(!Path::new(&g("d")).exists());
    assert!(h.vmrun(&["CreateTempfileInGuest", &vmx]).starts_with('/'));
    assert!(h.vmrun(&["listProcessesInGuest", &vmx]).starts_with("Process list: "));
    h.vmrun(&["writeVariable", &vmx, "guestVar", "Build.Id", "42"]);
    assert_eq!(h.vmrun(&["readVariable", &vmx, "guestVar", "Build.Id"]), "42\n");
    assert_eq!(h.vmrun(&["readVariable", &vmx, "guestVar", "role"]), "web\n");
    assert_eq!(h.vmrun(&["readVariable", &vmx, "runtimeConfig", "memsize"]), "512\n");
    h.vmrun(&["writeVariable", &vmx, "runtimeConfig", "annotation", "built by test"]);
    assert!(std::fs::read_to_string(&vmx).unwrap().contains("annotation = \"built by test\""));
    h.vmrun(&["captureScreen", &vmx, &h.path("screen.png")]);
    assert!(std::fs::read(h.path("screen.png")).unwrap().starts_with(b"\x89PNG"));
    h.vmrun(&["disconnectNamedDevice", &vmx, "ethernet0"]);
    let m = h.machine();
    assert_eq!(m["spec"]["net"]["0"]["link"], false, "{m}");
    h.vmrun(&["connectNamedDevice", &vmx, "ethernet0"]);
    h.vmrun(&["pause", &vmx]);
    assert_eq!(h.machine()["state"], "paused");
    h.vmrun(&["unpause", &vmx]);
    h.vmrun(&["reset", &vmx, "hard"]);
    let o = h.vmrun_fails(&["unregister", &vmx]);
    assert!(o.contains("powered on"), "{o}");
    h.vmrun(&["stop", &vmx, "hard"]);
    h.vmrun(&["unregister", &vmx]);
    assert_eq!(h.vmrun(&["listRegisteredVM"]), "Total registered VMs: 0\n");
    let o = h.vmrun_fails(&["frobnicate"]);
    assert_eq!(o, "Error: Unrecognized command: frobnicate\n");
}

/// `ovftool` on a package of another hardware family: refused, then taken with `--lax`.
#[test]
fn ovftool_lax_and_manifest_checks() {
    let h = H::new();
    std::fs::create_dir_all(h.path("pkg")).unwrap();
    h.vdisk(&["-c", "-s", "8M", "-t", "5", &h.path("pkg/d1.vmdk")]);
    let ovf = r#"<?xml version="1.0"?>
<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData">
  <References><File ovf:href="d1.vmdk" ovf:id="file1"/></References>
  <DiskSection><Info>d</Info><Disk ovf:capacity="8388608" ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/></DiskSection>
  <VirtualSystem ovf:id="vb"><Info>x</Info><Name>vb</Name>
    <OperatingSystemSection ovf:id="96"><Info>x</Info></OperatingSystemSection>
    <VirtualHardwareSection><Info>x</Info>
      <System><vssd:VirtualSystemType>virtualbox-2.2</vssd:VirtualSystemType></System>
      <Item><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>1</rasd:VirtualQuantity></Item>
      <Item><rasd:AllocationUnits>MegaBytes</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>256</rasd:VirtualQuantity></Item>
      <Item><rasd:Address>0</rasd:Address><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>AHCI</rasd:ResourceSubType><rasd:ResourceType>20</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>/disk/vmdisk1</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      <Item><rasd:InstanceID>5</rasd:InstanceID><rasd:ResourceSubType>E1000</rasd:ResourceSubType><rasd:ResourceType>10</rasd:ResourceType><rasd:Connection>NAT</rasd:Connection></Item>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>
"#;
    std::fs::write(h.path("pkg/vb.ovf"), ovf).unwrap();
    std::fs::write(h.path("pkg/vb.mf"), "SHA256(d1.vmdk)= 00\n").unwrap();
    let o = h.cmd(env!("CARGO_BIN_EXE_ovftool"), &[&h.path("pkg/vb.ovf"), &h.path("out")]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stdout).contains("digest of d1.vmdk does not match"), "{}", String::from_utf8_lossy(&o.stdout));
    let o = h.cmd(env!("CARGO_BIN_EXE_ovftool"), &["--skipManifestCheck", &h.path("pkg/vb.ovf"), &h.path("out")]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("Unsupported virtual hardware family 'virtualbox-2.2'"));
    let r = h.ovftool(&["--skipManifestCheck", "--lax", "-dm=thick", &h.path("pkg/vb.ovf"), &h.path("out")]);
    assert!(r.contains("Completed successfully"), "{r}");
    let v = std::fs::read_to_string(h.path("out/vb/vb.vmx")).unwrap();
    assert!(v.contains("sata0:0.fileName = \"vb-disk1.vmdk\"") && v.contains("guestOS = \"debian10-64\"") && v.contains("memsize = \"256\""), "{v}");
    assert_eq!(h.oxy(&["disk", "show", &h.path("out/vb/vb-disk1.vmdk")])["size"], 8 << 20);
    let r = h.ovftool(&["--skipManifestCheck", "--lax", &h.path("pkg/vb.ovf"), &h.path("vb.ova")]);
    assert!(r.contains("Writing OVA package"), "{r}");
    assert!(h.ovftool(&["--version"]).starts_with("VMware ovftool 4."));

    // Two machines into one folder keep their own disks; an existing disk is not written over.
    std::fs::remove_file(h.path("pkg/vb.mf")).unwrap();
    for n in ["zwei ä", "drei"] {
        h.ovftool(&["--lax", &h.path("pkg/vb.ovf"), &h.path(&format!("one/{n}.vmx"))]);
        assert!(Path::new(&h.path(&format!("one/{n}-disk1.vmdk"))).exists());
    }
    std::fs::remove_file(h.path("one/drei.vmx")).unwrap();
    let o = h.cmd(env!("CARGO_BIN_EXE_ovftool"), &["--lax", &h.path("pkg/vb.ovf"), &h.path("one/drei.vmx")]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stdout).contains("Duplicate name"), "{o:?}");

    // A package that reaches for other files of this computer is refused; extents beside the descriptor are its own.
    std::fs::write(h.path("secret.img"), vec![5u8; 8 << 20]).unwrap();
    let flat = |extent: &str| format!("# Disk DescriptorFile\nversion=1\nCID=12345678\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\n\nRW 16384 FLAT \"{extent}\" 0\n\nddb.adapterType = \"ide\"\n");
    let import = |name: &str| h.cmd(env!("CARGO_BIN_EXE_ovftool"), &["--lax", &h.path("pkg/vb.ovf"), &h.path(&format!("one/{name}.vmx"))]);
    std::os::unix::fs::symlink(h.path("secret.img"), h.path("pkg/inside.img")).unwrap();
    for bad in ["../secret.img", &h.path("secret.img"), "inside.img"] {
        std::fs::write(h.path("pkg/d1.vmdk"), flat(bad)).unwrap();
        let o = import("bad");
        assert!(!o.status.success() && String::from_utf8_lossy(&o.stdout).contains("in its own folder"), "{bad}: {o:?}");
    }
    std::fs::write(h.path("pkg/own ü.img"), vec![5u8; 8 << 20]).unwrap();
    std::fs::write(h.path("pkg/d1.vmdk"), flat("own ü.img")).unwrap();
    assert!(import("good").status.success());
    std::fs::write(h.path("pkg/vb.ovf"), ovf.replace("ovf:href=\"d1.vmdk\"", "ovf:href=\"../secret.img\"")).unwrap();
    let o = import("bad");
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stdout).contains("not a file of its own"), "{o:?}");
}

/// Without a connected agent the tools state follows what the engine says about the guest kind.
#[test]
fn tools_state_follows_the_guest_kind() {
    let mut h = H::new();
    h.env.push(("OXY_SIM_NO_AGENT", "1"));
    h.vdisk(&["-c", "-s", "64MB", "-a", "ide", "-t", "0", &h.path("d.vmdk")]);
    let old = h.write_vmx("old/old.vmx", "config.version = \"8\"\nvirtualHW.version = \"7\"\ndisplayName = \"old\"\nguestOS = \"win98\"\nmemsize = \"64\"\nide0:0.present = \"TRUE\"\nide0:0.fileName = \"../d.vmdk\"\n");
    h.vmrun(&["start", &old, "nogui"]);
    let show = h.machine();
    assert_eq!(show["os"], "windows-9x", "{show}");
    assert_eq!(show["agent_capable"], false);
    assert_eq!(h.vmrun(&["checkToolsState", &old]), "The VMware Tools are unknown\n");
    h.vmrun(&["stop", &old, "hard"]);
    h.vmrun(&["deleteVM", &old]);
    h.vdisk(&["-c", "-s", "64MB", "-a", "lsilogic", "-t", "0", &h.path("l.vmdk")]);
    let new = h.write_vmx("new/new.vmx", &base_vmx("new", "../l.vmdk"));
    h.vmrun(&["start", &new, "nogui"]);
    assert_eq!(h.vmrun(&["checkToolsState", &new]), "The VMware Tools are installed\n");
    h.vmrun(&["stop", &new, "hard"]);
}

/// A guest id that names no system gets the kind the engine finds on the
/// disk, and what the engine warns about at start is shown.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn detected_kind_and_start_warnings() {
    let mut h = H::engine();
    h.env.push(("OXY_SIM_START_WARNING", "the firmware cannot boot from this controller"));
    let mut b = vec![0u8; 8 << 20];
    b[446] = 0x80;
    b[446 + 4] = 0x83;
    b[446 + 8..446 + 12].copy_from_slice(&63u32.to_le_bytes());
    b[446 + 12..446 + 16].copy_from_slice(&8000u32.to_le_bytes());
    b[510..512].copy_from_slice(&[0x55, 0xaa]);
    let sb = 63 * 512 + 1024;
    b[sb + 56..sb + 58].copy_from_slice(&0xef53u16.to_le_bytes());
    b[sb + 96..sb + 100].copy_from_slice(&0x2c2u32.to_le_bytes());
    std::fs::write(h.path("lx-flat.vmdk"), b).unwrap();
    let descriptor = "# Disk DescriptorFile\nversion=1\nCID=fffffffe\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\n\nRW 16384 FLAT \"lx-flat.vmdk\" 0\n\nddb.adapterType = \"ide\"\nddb.virtualHWVersion = \"7\"\n";
    std::fs::write(h.path("lx.vmdk"), descriptor).unwrap();
    let vmx = h.write_vmx("o/o.vmx", "config.version = \"8\"\nvirtualHW.version = \"7\"\ndisplayName = \"o\"\nguestOS = \"other\"\nmemsize = \"64\"\nide0:0.present = \"TRUE\"\nide0:0.fileName = \"../lx.vmdk\"\n");
    let o = h.cmd(env!("CARGO_BIN_EXE_vmrun"), &["-T", "ws", "start", &vmx, "nogui"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("Warning: the firmware cannot boot from this controller"), "{err}");
    assert_eq!(h.machine()["os"], "linux");
    h.vmrun(&["stop", &vmx, "hard"]);
    h.vmrun(&["deleteVM", &vmx]);
}

/// Six vCPUs as two sockets of three cores and secure boot reach the engine as
/// they are; a start the engine refuses shows the command that solves it.
#[test]
fn sparse_topology_secure_boot_and_the_engines_fix_command() {
    let mut h = H::new();
    h.vdisk(&["-c", "-s", "64MB", "-a", "lsilogic", "-t", "0", &h.path("l.vmdk")]);
    let body = base_vmx("t", "../l.vmdk").replace("numvcpus = \"2\"\n", "numvcpus = \"6\"\ncpuid.coresPerSocket = \"3\"\nfirmware = \"efi\"\nuefi.secureBoot.enabled = \"TRUE\"\n");
    let vmx = h.write_vmx("t/t.vmx", &body);
    h.vmrun(&["start", &vmx, "nogui"]);
    let m = h.machine();
    let cpu = &m["spec"]["cpu"];
    assert_eq!((&cpu["count"], &cpu["sockets"], &cpu["cores"], &cpu["threads"]), (&6.into(), &2.into(), &3.into(), &1.into()), "{cpu}");
    assert_eq!(m["spec"]["boot"]["secure"], true, "{}", m["spec"]["boot"]);
    h.vmrun(&["stop", &vmx, "hard"]);

    h.env.push(("OXY_SIM_FAIL_START", "could not open /dev/kvm: Permission denied"));
    let out = h.vmrun_fails(&["-T", "ws", "start", &vmx, "nogui"]);
    assert!(out.contains("Error: could not open /dev/kvm") && out.contains("\nrun: sudo ") && out.contains(" setup kvm"), "{out}");
    h.env.clear();
    h.vmrun(&["deleteVM", &vmx]);
}

/// Secure boot turned on after the guest was installed: the store gets the keys and keeps the rest.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn secure_boot_for_an_installed_guest_keeps_its_variables() {
    let h = H::engine();
    h.vdisk(&["-c", "-s", "64MB", "-a", "lsilogic", "-t", "0", &h.path("l.vmdk")]);
    let body = base_vmx("t", "../l.vmdk") + "firmware = \"efi\"\n";
    let vmx = h.write_vmx("t/t.vmx", &body);
    let run = || {
        h.vmrun(&["start", &vmx, "nogui"]);
        h.vmrun(&["stop", &vmx, "hard"]);
        h.machine()
    };
    let m = run();
    let name = m["name"].as_str().unwrap().to_string();
    let oxy = |a: &[&str]| h.ok_with(h.oxy.to_str().unwrap(), a);
    oxy(&["uefi", "set", &name, "Timeout", "--hex", "0500"]);
    assert!(!oxy(&["uefi", "ls", &name, "--json"]).contains("\"PK\""));
    h.write_vmx("t/t.vmx", &(body.clone() + "uefi.secureBoot.enabled = \"TRUE\"\n"));
    assert_eq!(run()["spec"]["boot"]["secure"], true);
    assert!(oxy(&["uefi", "ls", &name, "--json"]).contains("\"PK\""));
    assert_eq!(oxy(&["uefi", "get", &name, "Timeout"]).trim(), "0500");
    h.vmrun(&["deleteVM", &vmx]);
}

/// A full clone of a machine on a split or flat disk has the data, not the descriptor alone,
/// also from a snapshot.
#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn a_full_clone_of_a_disk_of_several_files() {
    let h = H::engine();
    std::fs::create_dir_all(h.path("t ä")).unwrap();
    std::fs::write(h.path("t ä/roh.img"), vec![9u8; 1 << 20]).unwrap();
    std::fs::write(
        h.path("t ä/d.vmdk"),
        "# Disk DescriptorFile\nversion=1\nCID=12345678\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\n\nRW 2048 FLAT \"roh.img\" 0\n\nddb.adapterType = \"lsilogic\"\n",
    )
    .unwrap();
    let vmx = h.write_vmx("t ä/t.vmx", &base_vmx("t", "d.vmdk"));
    h.vmrun(&["clone", &vmx, &h.path("k1/k1.vmx"), "full"]);
    h.vmrun(&["snapshot", &vmx, "s"]);
    h.vmrun(&["clone", &vmx, &h.path("k2/k2.vmx"), "full", "-snapshot=s"]);
    for k in ["k1", "k2"] {
        let v = std::fs::read_to_string(h.path(&format!("{k}/{k}.vmx"))).unwrap();
        let disk = v.lines().find_map(|l| l.strip_prefix("scsi0:0.fileName = ")).unwrap().trim_matches('"').to_string();
        assert_eq!(h.oxy(&["disk", "show", &disk])["size"], 1 << 20, "{disk}");
        h.oxy(&["disk", "convert", &disk, &h.path(&format!("{k}.raw")), "--format", "raw"]);
        assert!(std::fs::read(h.path(&format!("{k}.raw"))).unwrap() == vec![9u8; 1 << 20], "{disk}");
    }
}
