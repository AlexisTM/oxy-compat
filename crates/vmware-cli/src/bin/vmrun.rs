// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! `vmrun`: VMware's machine control command, on the oxy engine. Machines
//! are named by their `.vmx` path; each one runs as an engine machine kept in
//! step with its `.vmx` at every start.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oxy_vmware::codec::fmt_bool;
use oxy_vmware::uuid::{format_vmware_uuid, new_uuid};
use oxy_vmware::{VmxFile, translate};
use serde_json::Value;
use vmware_cli::{Ctx, Entry, Failure, Res, canonical, fail, state_of};

const USAGE: &str = "\
vmrun version 1.0.0 (oxy engine)

Usage: vmrun [AUTHENTICATION-FLAGS] COMMAND [PARAMETERS]

AUTHENTICATION-FLAGS
  -T <hostType> (ws|fusion|player|server|esx|vc): accepted, the local engine is used
  -h <hostName>, -P <hostPort>, -u <userName>, -p <password>: accepted, not used
  -vp <password for encrypted virtual machine>
  -gu <userName in guest OS>, -gp <password in guest OS>: guest programs run as that account

POWER COMMANDS             PARAMETERS
  start                    Path to vmx file [gui|nogui]
  stop                     Path to vmx file [hard|soft]
  reset                    Path to vmx file [hard|soft]
  suspend                  Path to vmx file [hard|soft]
  pause                    Path to vmx file
  unpause                  Path to vmx file

SNAPSHOT COMMANDS
  listSnapshots            Path to vmx file [showTree]
  snapshot                 Path to vmx file, snapshot name
  deleteSnapshot           Path to vmx file, snapshot name [andDeleteChildren]
  revertToSnapshot         Path to vmx file, snapshot name

GUEST OS COMMANDS
  runProgramInGuest        Path to vmx file [-noWait] [-activeWindow] [-interactive] program [arguments]
  fileExistsInGuest        Path to vmx file, path to file in guest
  directoryExistsInGuest   Path to vmx file, path to directory in guest
  setSharedFolderState     Path to vmx file, share name, host path, writable|readonly
  addSharedFolder          Path to vmx file, share name, host path
  removeSharedFolder       Path to vmx file, share name
  enableSharedFolders      Path to vmx file [runtime]
  disableSharedFolders     Path to vmx file [runtime]
  listProcessesInGuest     Path to vmx file
  killProcessInGuest       Path to vmx file, process id
  runScriptInGuest         Path to vmx file [-noWait] [-activeWindow] [-interactive] interpreter path, script text
  deleteFileInGuest        Path to vmx file, path in guest
  createDirectoryInGuest   Path to vmx file, directory path in guest
  deleteDirectoryInGuest   Path to vmx file, directory path in guest
  CreateTempfileInGuest    Path to vmx file
  listDirectoryInGuest     Path to vmx file, directory path in guest
  CopyFileFromHostToGuest  Path to vmx file, path on host, path in guest
  CopyFileFromGuestToHost  Path to vmx file, path in guest, path on host
  renameFileInGuest        Path to vmx file, original name, new name
  typeKeystrokesInGuest    Path to vmx file, keystroke string
  connectNamedDevice       Path to vmx file, device name
  disconnectNamedDevice    Path to vmx file, device name
  captureScreen            Path to vmx file, path on host
  writeVariable            Path to vmx file [runtimeConfig|guestEnv|guestVar], variable name, variable value
  readVariable             Path to vmx file [runtimeConfig|guestEnv|guestVar], variable name
  getGuestIPAddress        Path to vmx file [-wait]

GENERAL COMMANDS
  list
  upgradevm                Path to vmx file
  installTools             Path to vmx file
  checkToolsState          Path to vmx file
  deleteVM                 Path to vmx file
  clone                    Path to vmx file, path to destination vmx file, full|linked [-snapshot=name] [-cloneName=name]
  register                 Path to vmx file
  unregister               Path to vmx file
  listRegisteredVM
";

struct Run {
    cx: Ctx,
    login: Option<Login>,
}

const BAD_LOGIN: &str = "Invalid user name or password for the guest OS";

/// The guest account of `-gu`/`-gp`; the password sits in a private file
/// while vmrun runs, for the engine to check.
struct Login {
    user: String,
    file: PathBuf,
}

impl Login {
    fn new(user: &str, password: &str) -> Res<Login> {
        use std::os::unix::fs::OpenOptionsExt;
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!(".vmrun-login-{}", std::process::id()));
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?;
        f.write_all(password.as_bytes())?;
        Ok(Login { user: user.to_string(), file })
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn arg<'a>(a: &'a [String], i: usize, what: &str) -> Res<&'a str> {
    a.get(i).map(String::as_str).ok_or_else(|| Failure(format!("Invalid argument: {what} is missing")))
}

fn vmx_arg(a: &[String]) -> Res<PathBuf> {
    Ok(canonical(Path::new(arg(a, 0, "the path to the vmx file")?)))
}

fn running(state: &str) -> bool {
    matches!(state, "running" | "paused" | "starting" | "stopping" | "saving")
}

/// Engine keys accept `[a-z0-9.-]`; any other byte is written `_xx`.
fn key_text(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' => out.push(b as char),
            _ => out.push_str(&format!("_{b:02x}")),
        }
    }
    out
}

impl Run {
    /// The engine machine for a `.vmx` that must already be known.
    fn known(&self, vmx: &Path) -> Res<String> {
        if !vmx.is_file() {
            return fail(format!("Cannot open VM: {}, The virtual machine cannot be found", vmx.display()));
        }
        match self.cx.machine_of(vmx) {
            Some(m) => Ok(m),
            None => fail(format!("The virtual machine is not powered on: {}", vmx.display())),
        }
    }

    fn state(&self, machine: &str) -> Res<String> {
        Ok(self.cx.show(machine)?.as_ref().map(state_of).unwrap_or_else(|| "stopped".into()))
    }

    fn powered(&self, vmx: &Path) -> Res<String> {
        let m = self.known(vmx)?;
        if !running(&self.state(&m)?) {
            return fail(format!("The virtual machine is not powered on: {}", vmx.display()));
        }
        Ok(m)
    }

    fn guest(&self, vmx: &Path) -> Res<String> {
        let m = self.powered(vmx)?;
        let show = self.cx.show(&m)?.unwrap_or(Value::Null);
        if show.get("agent").and_then(Value::as_str).is_none() {
            return fail("The VMware Tools are not running in the virtual machine: ".to_string() + &vmx.to_string_lossy());
        }
        Ok(m)
    }

    fn oxy(&self, args: &[&str]) -> Res<Value> {
        Ok(self.cx.oxy.run(args)?)
    }

    /// As [`Run::oxy`], with words of the user, which may begin with a dash.
    fn oxy_text(&self, args: &[&str], text: &[&str]) -> Res<Value> {
        Ok(self.cx.oxy.run_text(args, text)?)
    }

    /// A guest file command on `paths` as the `-gu` account, else as the agent.
    fn as_guest(&self, args: &[&str], paths: &[&str]) -> Res<Value> {
        let mut v: Vec<String> = args.iter().map(|x| x.to_string()).collect();
        if let Some(l) = &self.login {
            v.extend(["--user".into(), l.user.clone(), "--password-file".into(), l.file.to_string_lossy().into_owned()]);
        }
        let a: Vec<&str> = v.iter().map(String::as_str).collect();
        match self.cx.oxy.run_text(&a, paths) {
            Err(e) if e.code == oxy_client::Code::WrongPassword => fail(BAD_LOGIN),
            r => Ok(r?),
        }
    }

    /// What a guest path is (`file`, `directory`, ...), `None` when the account cannot see it.
    fn guest_type(&self, m: &str, path: &str) -> Res<Option<String>> {
        match self.as_guest(&["guest", "stat"], &[m, path]) {
            Ok(v) => Ok(v.get("type").and_then(Value::as_str).map(str::to_string)),
            Err(e) if e.0 == BAD_LOGIN => Err(e),
            Err(_) => Ok(None),
        }
    }

    fn start(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.cx.machine_of(&vmx);
        if let Some(m) = &m {
            let st = self.state(m)?;
            if running(&st) {
                return Ok(());
            }
        }
        let m = self.cx.ensure(&vmx)?;
        let started = self.oxy(&["start", &m, "--no-wait"])?;
        for w in started.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            eprintln!("Warning: {w}");
        }
        if !a.get(1).is_some_and(|s| s.eq_ignore_ascii_case("nogui"))
            && let Err(why) = self.cx.oxy.open_screen(&m)
        {
            eprintln!("Warning: the machine runs without a window: {why}. `nogui` asks for none");
        }
        Ok(())
    }

    fn stop(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.powered(&vmx)?;
        let soft = a.get(1).is_some_and(|s| s.eq_ignore_ascii_case("soft"));
        if soft {
            self.oxy(&["stop", &m, "--timeout", "300"])?;
        } else {
            self.oxy(&["stop", &m, "--force"])?;
        }
        Ok(())
    }

    fn reset(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.powered(&vmx)?;
        if a.get(1).is_some_and(|s| s.eq_ignore_ascii_case("soft")) {
            self.oxy(&["restart", &m])?;
        } else {
            self.oxy(&["reset", &m])?;
        }
        Ok(())
    }

    /// Runs a guest program as the `-gu` account, else as the agent.
    fn exec(&self, m: &str, argv: &[String], timeout: Option<u64>) -> Res<oxy_client::ExecResult> {
        let user = self.login.as_ref().map(|l| (l.user.as_str(), l.file.as_path()));
        match self.cx.oxy.exec_as(m, user, argv, &[], None, None, timeout) {
            Err(e) if e.code == oxy_client::Code::WrongPassword => fail(BAD_LOGIN),
            r => Ok(r?),
        }
    }

    fn list(&self) -> Res<()> {
        let all = self.cx.oxy.list()?;
        let mut out = Vec::new();
        for v in all {
            let name = v.get("name").and_then(Value::as_str).unwrap_or_default();
            if running(&state_of(&v))
                && let Some(e) = self.cx.reg.by_machine(name)
            {
                out.push(e.vmx.to_string_lossy().to_string());
            }
        }
        println!("Total running VMs: {}", out.len());
        for p in out {
            println!("{p}");
        }
        Ok(())
    }

    fn ip(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.powered(&vmx)?;
        let wait = a.iter().skip(1).any(|s| s.eq_ignore_ascii_case("-wait"));
        let r = if wait { self.cx.oxy.run(&["ip", &m, "--wait", "--timeout", "600"]) } else { self.cx.oxy.run(&["ip", &m]) };
        let ip = r.ok().and_then(|v| v.get("ips").and_then(Value::as_array).and_then(|a| a.iter().filter_map(Value::as_str).find(|s| !s.contains(':')).map(str::to_string)));
        match ip {
            Some(ip) => {
                println!("{ip}");
                Ok(())
            }
            None => fail(format!("The VMware Tools are not running in the virtual machine: {}", vmx.display())),
        }
    }

    fn snapshots(&self, m: &str) -> Res<Vec<Value>> {
        Ok(self.oxy(&["snapshot", "ls", m])?.as_array().cloned().unwrap_or_default())
    }

    fn list_snapshots(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.known(&vmx)?;
        let tree = a.get(1).is_some_and(|s| s.eq_ignore_ascii_case("showTree"));
        let roots = self.snapshots(&m)?;
        let mut lines = Vec::new();
        fn walk(n: &Value, depth: usize, tree: bool, out: &mut Vec<String>) {
            let name = n.get("name").and_then(Value::as_str).unwrap_or_default();
            out.push(if tree { format!("{}{name}", "\t".repeat(depth)) } else { name.to_string() });
            for c in n.get("children").and_then(Value::as_array).into_iter().flatten() {
                walk(c, depth + 1, tree, out);
            }
        }
        for r in &roots {
            walk(r, 0, tree, &mut lines);
        }
        println!("Total snapshots: {}", lines.len());
        for l in lines {
            println!("{l}");
        }
        Ok(())
    }

    fn snapshot(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the snapshot name")?;
        let m = match self.cx.machine_of(&vmx) {
            Some(m) => m,
            None => self.cx.ensure(&vmx)?,
        };
        if running(&self.state(&m)?) {
            self.oxy_text(&["snapshot", "--memory"], &[&m, name])?;
        } else {
            self.oxy_text(&["snapshot"], &[&m, name])?;
        }
        Ok(())
    }

    fn find_snapshot(&self, m: &str, name: &str) -> Res<Value> {
        fn find(n: &Value, name: &str) -> Option<Value> {
            if n.get("name").and_then(Value::as_str) == Some(name) {
                return Some(n.clone());
            }
            n.get("children").and_then(Value::as_array).into_iter().flatten().find_map(|c| find(c, name))
        }
        // VMware names nested snapshots with a path: `parent/child`.
        let leaf = name.rsplit('/').next().unwrap_or(name);
        self.snapshots(m)?.iter().find_map(|r| find(r, leaf)).ok_or_else(|| Failure("A snapshot with the name does not exist".into()))
    }

    fn delete_snapshot(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the snapshot name")?;
        let m = self.known(&vmx)?;
        let snap = self.find_snapshot(&m, name)?;
        let leaf = snap.get("name").and_then(Value::as_str).unwrap_or(name).to_string();
        if a.get(2).is_some_and(|s| s.eq_ignore_ascii_case("andDeleteChildren")) {
            fn order(n: &Value, out: &mut Vec<String>) {
                for c in n.get("children").and_then(Value::as_array).into_iter().flatten() {
                    order(c, out);
                    out.push(c.get("name").and_then(Value::as_str).unwrap_or_default().to_string());
                }
            }
            let mut kids = Vec::new();
            order(&snap, &mut kids);
            for k in kids {
                self.oxy_text(&["snapshot", "rm", "-y"], &[&m, &k])?;
            }
        }
        self.oxy_text(&["snapshot", "rm", "-y"], &[&m, &leaf])?;
        Ok(())
    }

    fn revert(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the snapshot name")?;
        let m = self.known(&vmx)?;
        let snap = self.find_snapshot(&m, name)?;
        let leaf = snap.get("name").and_then(Value::as_str).unwrap_or(name).to_string();
        self.oxy_text(&["rollback", "-y"], &[&m, &leaf])?;
        Ok(())
    }

    fn clone(&mut self, a: &[String]) -> Res<()> {
        let src = vmx_arg(a)?;
        let dst = canonical(Path::new(arg(a, 1, "the destination vmx path")?));
        let mode = arg(a, 2, "full or linked")?.to_ascii_lowercase();
        if mode != "full" && mode != "linked" {
            return fail("Invalid argument: the clone type must be full or linked");
        }
        let mut snapshot = None;
        let mut clone_name = None;
        for x in &a[3..] {
            if let Some(s) = x.strip_prefix("-snapshot=") {
                snapshot = Some(s.to_string());
            } else if let Some(s) = x.strip_prefix("-cloneName=") {
                clone_name = Some(s.to_string());
            }
        }
        if dst.exists() {
            return fail(format!("The destination file already exists: {}", dst.display()));
        }
        let m = match self.cx.machine_of(&src) {
            Some(m) => m,
            None => self.cx.ensure(&src)?,
        };
        let v = Ctx::load_vmx(&src)?;
        let mut nv = v.clone();
        let display = clone_name.clone().unwrap_or_else(|| format!("Clone of {}", v.get("displayName").unwrap_or("vm")));
        nv.set("displayName", &display);
        let u = new_uuid();
        nv.set("uuid.bios", &format_vmware_uuid(&u));
        nv.set("uuid.location", &format_vmware_uuid(&u));
        for k in ["vc.uuid", "sched.swap.derivedName", "checkpoint.vmState"] {
            nv.remove(k);
        }
        for n in 0..10 {
            if nv.get(&format!("ethernet{n}.addressType")).is_some_and(|t| t.eq_ignore_ascii_case("generated")) {
                nv.remove(&format!("ethernet{n}.generatedAddress"));
                nv.remove(&format!("ethernet{n}.generatedAddressOffset"));
            }
        }
        let new_name = vmware_cli::machine_name(&dst, &nv);
        let mut args: Vec<String> = vec!["clone".into(), m.clone(), new_name.clone()];
        if mode == "linked" {
            args.push("--linked".into());
        }
        if let Some(s) = &snapshot {
            let snap = self.find_snapshot(&m, s)?;
            args.push("--from-snapshot".into());
            args.push(snap.get("name").and_then(Value::as_str).unwrap_or(s).to_string());
        } else if mode == "linked" {
            return fail("A linked clone needs a snapshot: give -snapshot=NAME");
        }
        self.oxy(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
        // The clone's disks are files the engine made; the new .vmx points at them.
        let show = self.cx.show(&new_name)?.unwrap_or(Value::Null);
        let tr = translate::to_engine(&v, &src, &m);
        let files: Vec<Option<String>> = (0..tr.disks.len())
            .map(|i| show.get("spec").and_then(|s| s.get("disk")).and_then(|d| d.get(i.to_string())).and_then(|d| d.get("file")).and_then(Value::as_str).map(str::to_string))
            .collect();
        for (d, f) in tr.disks.iter().zip(&files) {
            if let Some(f) = f
                && !d.cdrom
            {
                nv.set(&format!("{}.fileName", d.node), f);
            }
        }
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir)?;
        }
        nv.save(&dst)?;
        let applied = tr.disks.iter().zip(&files).map(|(d, f)| if d.cdrom { d.file.as_ref().map(|p| p.to_string_lossy().to_string()) } else { f.clone() }).collect();
        self.cx.reg.put(Entry { vmx: canonical(&dst), machine: new_name, applied, notes: Vec::new() });
        self.cx.reg.save()?;
        self.cx.ensure(&dst)?;
        Ok(())
    }

    fn delete_vm(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        if let Some(m) = self.cx.machine_of(&vmx) {
            if running(&self.state(&m)?) {
                return fail("The virtual machine should not be powered on. It is already running.");
            }
            if self.cx.show(&m)?.is_some() {
                self.oxy(&["rm", &m, "--force"])?;
            }
            self.cx.reg.remove(&vmx);
            self.cx.reg.save()?;
        } else if !vmx.is_file() {
            return fail(format!("Cannot open VM: {}, The virtual machine cannot be found", vmx.display()));
        }
        // VMware removes every file of the machine, then its folder when empty.
        if let Ok(v) = VmxFile::load(&vmx) {
            let dir = vmx.parent().unwrap_or(Path::new("."));
            let tr = translate::to_engine(&v, &vmx, "x");
            for d in tr.disks.iter().filter(|d| !d.cdrom) {
                if let Some(f) = &d.file
                    && f.parent() == Some(dir)
                {
                    if let Ok(desc) = oxy_vmware::VmdkDescriptor::read(f) {
                        for e in desc.extent_paths(f) {
                            let _ = std::fs::remove_file(e);
                        }
                    }
                    let _ = std::fs::remove_file(f);
                }
            }
            let stem = vmx.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            for ext in ["vmsd", "vmxf", "nvram", "vmss", "vmem", "vmx.lck"] {
                let _ = std::fs::remove_file(dir.join(format!("{stem}.{ext}")));
            }
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.ends_with(".log") || n.ends_with(".vmsn") || n.ends_with(".scoreboard") {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&vmx);
        if let Some(dir) = vmx.parent() {
            let _ = std::fs::remove_dir(dir);
        }
        Ok(())
    }

    fn register(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        if self.cx.machine_of(&vmx).is_some() {
            return fail("The virtual machine is already registered");
        }
        self.cx.ensure(&vmx)?;
        Ok(())
    }

    fn unregister(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let Some(m) = self.cx.machine_of(&vmx) else { return fail("The virtual machine is not registered") };
        if running(&self.state(&m)?) {
            return fail("The virtual machine should not be powered on. It is already running.");
        }
        if self.cx.show(&m)?.is_some() {
            self.oxy(&["rm", &m, "--force"])?;
        }
        self.cx.reg.remove(&vmx);
        self.cx.reg.save()?;
        Ok(())
    }

    fn list_registered(&self) -> Res<()> {
        println!("Total registered VMs: {}", self.cx.reg.entries.len());
        for e in &self.cx.reg.entries {
            println!("{}", e.vmx.display());
        }
        Ok(())
    }

    /// Edits the `.vmx`, then brings the engine machine in step (live where it can).
    fn edit_vmx(&mut self, vmx: &Path, f: impl FnOnce(&mut VmxFile)) -> Res<()> {
        let mut v = Ctx::load_vmx(vmx)?;
        f(&mut v);
        v.save(vmx)?;
        if self.cx.machine_of(vmx).is_some() {
            self.cx.ensure(vmx)?;
        }
        Ok(())
    }

    fn share_slot(v: &VmxFile, name: &str) -> Option<u32> {
        (0..64).find(|n| v.get(&format!("sharedFolder{n}.present")).is_some() && v.get(&format!("sharedFolder{n}.guestName")) == Some(name))
    }

    fn add_share(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the share name")?.to_string();
        let host = canonical(Path::new(arg(a, 2, "the host path")?));
        if !host.is_dir() {
            return fail(format!("Invalid file: {}", host.display()));
        }
        self.edit_vmx(&vmx, |v| {
            let n = Run::share_slot(v, &name).unwrap_or_else(|| (0..64).find(|n| v.get(&format!("sharedFolder{n}.present")).is_none()).unwrap_or(0));
            let h = format!("sharedFolder{n}");
            v.set(&format!("{h}.present"), "TRUE");
            v.set(&format!("{h}.enabled"), "TRUE");
            v.set(&format!("{h}.readAccess"), "TRUE");
            v.set(&format!("{h}.writeAccess"), "TRUE");
            v.set(&format!("{h}.hostPath"), &host.to_string_lossy());
            v.set(&format!("{h}.guestName"), &name);
            v.set(&format!("{h}.expiration"), "never");
            let max = v.get_u64("sharedFolder.maxNum").unwrap_or(0).max(u64::from(n) + 1);
            v.set("sharedFolder.maxNum", &max.to_string());
            v.set("isolation.tools.hgfs.disable", "FALSE");
        })
    }

    fn remove_share(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the share name")?.to_string();
        let v = Ctx::load_vmx(&vmx)?;
        let Some(n) = Run::share_slot(&v, &name) else { return fail(format!("The shared folder does not exist: {name}")) };
        self.edit_vmx(&vmx, |v| {
            for k in ["present", "enabled", "readAccess", "writeAccess", "hostPath", "guestName", "expiration"] {
                v.remove(&format!("sharedFolder{n}.{k}"));
            }
        })
    }

    fn share_state(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let name = arg(a, 1, "the share name")?.to_string();
        let host = canonical(Path::new(arg(a, 2, "the host path")?));
        let mode = arg(a, 3, "writable or readonly")?.to_ascii_lowercase();
        let v = Ctx::load_vmx(&vmx)?;
        let Some(n) = Run::share_slot(&v, &name) else { return fail(format!("The shared folder does not exist: {name}")) };
        self.edit_vmx(&vmx, |v| {
            v.set(&format!("sharedFolder{n}.hostPath"), &host.to_string_lossy());
            v.set(&format!("sharedFolder{n}.writeAccess"), fmt_bool(mode == "writable"));
        })
    }

    fn shares_enabled(&mut self, a: &[String], on: bool) -> Res<()> {
        let vmx = vmx_arg(a)?;
        self.edit_vmx(&vmx, |v| v.set("isolation.tools.hgfs.disable", fmt_bool(!on)))
    }

    fn run_program(&mut self, a: &[String], script: bool) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.guest(&vmx)?;
        let mut rest: Vec<String> = a[1..].to_vec();
        let mut no_wait = false;
        while let Some(f) = rest.first().filter(|s| s.starts_with('-')) {
            match f.to_ascii_lowercase().as_str() {
                "-nowait" => no_wait = true,
                "-activewindow" | "-interactive" => {}
                _ => break,
            }
            rest.remove(0);
        }
        if rest.is_empty() {
            return fail("Invalid argument: the program is missing");
        }
        let argv: Vec<String> = if script {
            let interp = rest[0].clone();
            let text = rest.get(1).cloned().unwrap_or_default();
            let tmp = self.as_guest(&["guest", "mktemp"], &[&m])?.get("path").and_then(Value::as_str).unwrap_or("/tmp/vmrun-script").to_string();
            let host_tmp = std::env::temp_dir().join(format!("vmrun-script-{}", std::process::id()));
            std::fs::write(&host_tmp, text)?;
            let r = self.as_guest(&["cp"], &[&host_tmp.to_string_lossy(), &format!("{m}:{tmp}")]);
            let _ = std::fs::remove_file(&host_tmp);
            r?;
            if interp.is_empty() { vec!["/bin/sh".into(), tmp] } else { vec![interp, tmp] }
        } else {
            rest
        };
        if no_wait {
            let mut cmd = vec!["sh".to_string(), "-c".to_string(), "\"$@\" >/dev/null 2>&1 &".to_string(), "vmrun".to_string()];
            cmd.extend(argv);
            self.exec(&m, &cmd, Some(30))?;
            return Ok(());
        }
        let r = self.exec(&m, &argv, None)?;
        if r.exit_code != 0 {
            return fail(format!("Guest program exited with non-zero exit code: {}", r.exit_code));
        }
        Ok(())
    }

    fn exists(&self, a: &[String], dir: bool) -> Res<ExitCode> {
        let vmx = vmx_arg(a)?;
        let m = self.guest(&vmx)?;
        let p = arg(a, 1, "the guest path")?;
        let kind = self.guest_type(&m, p)?;
        let what = if dir { "directory" } else { "file" };
        let found = kind.as_deref().is_some_and(|k| (k == "directory") == dir);
        if found {
            println!("The {what} exists.");
            Ok(ExitCode::SUCCESS)
        } else {
            println!("The {what} does not exist.");
            Ok(ExitCode::from(1))
        }
    }

    fn processes(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.guest(&vmx)?;
        let ps = self.oxy(&["guest", "ps", &m])?.as_array().cloned().unwrap_or_default();
        println!("Process list: {}", ps.len());
        for p in ps {
            let pid = p.get("pid").and_then(Value::as_i64).unwrap_or(0);
            let uid = p.get("uid").and_then(Value::as_i64).unwrap_or(0);
            let owner = if uid == 0 { "root".to_string() } else { uid.to_string() };
            let cmd = p.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()).or_else(|| p.get("name").and_then(Value::as_str)).unwrap_or("");
            println!("pid={pid}, owner={owner}, cmd={cmd}");
        }
        Ok(())
    }

    fn list_dir(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let m = self.guest(&vmx)?;
        let p = arg(a, 1, "the guest directory")?;
        let ls = self.as_guest(&["guest", "ls"], &[&m, p])?.as_array().cloned().unwrap_or_default();
        println!("Directory list: {}", ls.len());
        for e in ls {
            let path = e.get("path").and_then(Value::as_str).unwrap_or_default();
            println!("{}", path.rsplit('/').next().unwrap_or(path));
        }
        Ok(())
    }

    fn read_variable(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let kind = arg(a, 1, "the variable type")?.to_ascii_lowercase();
        let name = arg(a, 2, "the variable name")?;
        let value = match kind.as_str() {
            "runtimeconfig" => Ctx::load_vmx(&vmx)?.get(name).map(str::to_string),
            "guestenv" => {
                let m = self.guest(&vmx)?;
                let r = self.exec(&m, &["printenv".into(), name.into()], Some(30))?;
                (r.exit_code == 0).then(|| String::from_utf8_lossy(&r.stdout).trim_end().to_string())
            }
            "guestvar" => {
                let m = self.powered(&vmx)?;
                let k = key_text(name);
                let get = |key: String| self.cx.oxy.run(&["prop", "get", &m, &key]).ok().and_then(|v| v.get("value").and_then(Value::as_str).map(str::to_string));
                get(format!("guest/guestinfo/{k}"))
                    .or_else(|| get(format!("host/guestinfo/{k}")))
                    .or_else(|| Ctx::load_vmx(&vmx).ok().and_then(|v| v.get(&format!("guestinfo.{name}")).map(str::to_string)))
            }
            _ => return fail("Invalid argument: the variable type must be runtimeConfig, guestEnv or guestVar"),
        };
        println!("{}", value.unwrap_or_default());
        Ok(())
    }

    fn write_variable(&mut self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let kind = arg(a, 1, "the variable type")?.to_ascii_lowercase();
        let name = arg(a, 2, "the variable name")?.to_string();
        let value = arg(a, 3, "the variable value")?.to_string();
        match kind.as_str() {
            "runtimeconfig" => self.edit_vmx(&vmx, |v| v.set(&name, &value)),
            "guestenv" => {
                let m = self.guest(&vmx)?;
                let line = format!("{name}={value}");
                let r = self.cx.oxy.exec(&m, &["sh".into(), "-c".into(), "grep -v \"^${1%%=*}=\" /etc/environment > /etc/environment.vmrun 2>/dev/null; echo \"$1\" >> /etc/environment.vmrun && mv /etc/environment.vmrun /etc/environment".into(), "vmrun".into(), line], &[], None, None, Some(30))?;
                if r.exit_code != 0 {
                    return fail("Unable to write the guest environment");
                }
                Ok(())
            }
            "guestvar" => {
                let m = self.powered(&vmx)?;
                self.oxy_text(&["prop", "set"], &[&m, &format!("host/guestinfo/{}", key_text(&name)), &value])?;
                Ok(())
            }
            _ => fail("Invalid argument: the variable type must be runtimeConfig, guestEnv or guestVar"),
        }
    }

    fn named_device(&mut self, a: &[String], connect: bool) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let dev = arg(a, 1, "the device name")?.to_string();
        self.edit_vmx(&vmx, |v| v.set(&format!("{dev}.startConnected"), fmt_bool(connect)))
    }

    fn tools_state(&self, a: &[String]) -> Res<()> {
        let vmx = vmx_arg(a)?;
        let state = match self.cx.machine_of(&vmx) {
            Some(m) => {
                let show = self.cx.show(&m)?.unwrap_or(Value::Null);
                if show.get("agent").and_then(Value::as_str).is_some() {
                    "running"
                } else if running(&state_of(&show)) && show.get("agent_capable").and_then(Value::as_bool) != Some(false) {
                    "installed"
                } else {
                    "unknown"
                }
            }
            None => "unknown",
        };
        println!("The VMware Tools are {state}");
        Ok(())
    }

    fn dispatch(&mut self, cmd: &str, a: &[String]) -> Res<ExitCode> {
        match cmd.to_ascii_lowercase().as_str() {
            "start" => self.start(a)?,
            "stop" => self.stop(a)?,
            "reset" => self.reset(a)?,
            "suspend" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                self.oxy(&["save", &m])?;
            }
            "pause" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                self.oxy(&["pause", &m])?;
            }
            "unpause" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                self.oxy(&["resume", &m])?;
            }
            "list" => self.list()?,
            "getguestipaddress" => self.ip(a)?,
            "listsnapshots" => self.list_snapshots(a)?,
            "snapshot" => self.snapshot(a)?,
            "deletesnapshot" => self.delete_snapshot(a)?,
            "reverttosnapshot" => self.revert(a)?,
            "clone" => self.clone(a)?,
            "deletevm" => self.delete_vm(a)?,
            "register" => self.register(a)?,
            "unregister" => self.unregister(a)?,
            "listregisteredvm" => self.list_registered()?,
            "upgradevm" => {
                let vmx = vmx_arg(a)?;
                self.edit_vmx(&vmx, |v| v.set("virtualHW.version", "21"))?;
            }
            "installtools" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                let os = self.cx.show(&m)?.and_then(|v| v.get("os").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
                if os.starts_with("windows") {
                    self.oxy(&["tools", "install", &m])?;
                    eprintln!("the disc with the guest tools is in the optical drive: open it in Windows and run setup");
                } else {
                    let m = self.guest(&vmx)?;
                    self.oxy(&["agent", "update", &m])?;
                }
            }
            "checktoolsstate" => self.tools_state(a)?,
            "runprograminguest" => self.run_program(a, false)?,
            "runscriptinguest" => self.run_program(a, true)?,
            "fileexistsinguest" => return self.exists(a, false),
            "directoryexistsinguest" => return self.exists(a, true),
            "setsharedfolderstate" => self.share_state(a)?,
            "addsharedfolder" => self.add_share(a)?,
            "removesharedfolder" => self.remove_share(a)?,
            "enablesharedfolders" => self.shares_enabled(a, true)?,
            "disablesharedfolders" => self.shares_enabled(a, false)?,
            "listprocessesinguest" => self.processes(a)?,
            "killprocessinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                self.oxy(&["guest", "kill", &m, arg(a, 1, "the process id")?])?;
            }
            "deletefileinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                self.as_guest(&["guest", "rm"], &[&m, arg(a, 1, "the guest path")?])?;
            }
            "createdirectoryinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                self.as_guest(&["guest", "mkdir", "-p"], &[&m, arg(a, 1, "the guest path")?])?;
            }
            "deletedirectoryinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                self.as_guest(&["guest", "rm", "-r"], &[&m, arg(a, 1, "the guest path")?])?;
            }
            "createtempfileinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                let v = self.as_guest(&["guest", "mktemp"], &[&m])?;
                println!("{}", v.get("path").and_then(Value::as_str).unwrap_or_default());
            }
            "listdirectoryinguest" => self.list_dir(a)?,
            "copyfilefromhosttoguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                let host = canonical(Path::new(arg(a, 1, "the host path")?));
                let guest = arg(a, 2, "the guest path")?;
                let mut args = vec!["cp"];
                if host.is_dir() {
                    args.push("-r");
                }
                self.as_guest(&args, &[&host.to_string_lossy(), &format!("{m}:{guest}")])?;
            }
            "copyfilefromguesttohost" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                let guest = arg(a, 1, "the guest path")?;
                let host = arg(a, 2, "the host path")?;
                let dir = self.guest_type(&m, guest)?.is_some_and(|t| t == "directory");
                let g = format!("{m}:{guest}");
                let mut args = vec!["cp"];
                if dir {
                    args.push("-r");
                }
                let v = self.as_guest(&args, &[&g, host])?;
                if let Some(n) = v.get("links_left_out").and_then(Value::as_u64).filter(|n| *n > 0) {
                    eprintln!("Warning: {n} symbolic link(s) that lead out of {guest} were not copied");
                }
            }
            "renamefileinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.guest(&vmx)?;
                self.as_guest(&["guest", "mv"], &[&m, arg(a, 1, "the original name")?, arg(a, 2, "the new name")?])?;
            }
            "typekeystrokesinguest" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                self.oxy_text(&["type"], &[&m, arg(a, 1, "the keystroke string")?])?;
            }
            "capturescreen" => {
                let vmx = vmx_arg(a)?;
                let m = self.powered(&vmx)?;
                let out = canonical(Path::new(arg(a, 1, "the host path")?));
                self.oxy(&["screen", &m, "--png", &out.to_string_lossy()])?;
            }
            "connectnameddevice" => self.named_device(a, true)?,
            "disconnectnameddevice" => self.named_device(a, false)?,
            "readvariable" => self.read_variable(a)?,
            "writevariable" => self.write_variable(a)?,
            "vprobeversion" | "vprobeload" | "vprobeloadfile" | "vprobereset" | "vprobelistprobes" | "vprobelistglobals" => {
                return fail("The operation is not supported: the engine has no VProbes");
            }
            "help" | "-help" | "--help" => {
                print!("{USAGE}");
            }
            other => return fail(format!("Unrecognized command: {other}")),
        }
        Ok(ExitCode::SUCCESS)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let (mut gu, mut gp) = (None, None);
    while i < args.len() {
        match args[i].as_str() {
            "-gu" => {
                gu = args.get(i + 1).cloned();
                i += 2;
            }
            "-gp" => {
                gp = args.get(i + 1).cloned();
                i += 2;
            }
            "-T" | "-h" | "-P" | "-u" | "-p" | "-vp" => i += 2,
            "-cp" | "-v" => i += 1,
            _ => break,
        }
    }
    let Some(cmd) = args.get(i) else {
        print!("{USAGE}");
        return ExitCode::from(255);
    };
    let login = match gu {
        Some(u) => match Login::new(&u, gp.as_deref().unwrap_or("")) {
            Ok(l) => Some(l),
            Err(Failure(msg)) => {
                println!("Error: {msg}");
                return ExitCode::from(255);
            }
        },
        None => None,
    };
    let mut run = Run { cx: Ctx::new(), login };
    match run.dispatch(cmd, &args[i + 1..]) {
        Ok(c) => c,
        Err(Failure(msg)) => {
            let mut o = std::io::stdout();
            let _ = writeln!(o, "Error: {msg}");
            // Packer shows standard error alone when there is any.
            if run.cx.said {
                eprintln!("Error: {msg}");
            }
            ExitCode::from(255)
        }
    }
}
