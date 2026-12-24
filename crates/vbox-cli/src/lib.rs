// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VBoxManage` on the oxy engine. Parsing, help and report text come from
//! `vbox-manage`; VirtualBox-only state lives in this tool's store
//! (`store`); machines run in the engine, reached only through `oxy`
//! (`oxy-client`).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use oxy_client::Oxy;
use serde_json::Value;
use vbox_manage::cmd::Command;
use vbox_manage::error::{CliError, RenderCtx};
use vbox_manage::{GlobalOptions, Invocation};
use vbox_model::{Machine, Uuid};

pub mod api;
pub mod appliance;
pub mod clipboard;
pub mod control;
pub mod encrypt;
pub mod gp;
pub mod guest;
pub mod info;
pub mod media;
pub mod modifyvm;
pub mod net;
pub mod nvram;
pub mod store;
pub mod translate;
pub mod usb;
pub mod vm;

use api::*;
use store::{Link, Store};

/// Reported as the VirtualBox version in DMI OEM strings and `--version`.
pub const VBOX_VERSION: &str = "7.1.0";
pub const VBOX_REVISION: &str = "164728";

/// A command finished with this exit code; everything was already printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit(pub i32);

impl Exit {
    pub const FAILURE: Exit = Exit(1);
    pub const SYNTAX: Exit = Exit(2);
}

pub type Res = Result<(), Exit>;

/// Where a call was made: the `Details:` and `Context:` lines of an error.
#[derive(Debug, Clone)]
pub struct Site {
    pub component: &'static str,
    pub interface: &'static str,
    pub context: String,
    pub file: &'static str,
    pub line: u32,
}

impl Site {
    pub fn new(component: &'static str, interface: &'static str, context: impl Into<String>, file: &'static str, line: u32) -> Site {
        Site { component, interface, context: context.into(), file, line }
    }
    pub fn machine(context: impl Into<String>, file: &'static str, line: u32) -> Site {
        Site::new("MachineWrap", "IMachine", context, file, line)
    }
    pub fn console(context: impl Into<String>, file: &'static str, line: u32) -> Site {
        Site::new("ConsoleWrap", "IConsole", context, file, line)
    }
    pub fn vbox(context: impl Into<String>, file: &'static str, line: u32) -> Site {
        Site::new("VirtualBoxWrap", "IVirtualBox", context, file, line)
    }
    pub fn find_machine(file: &'static str, line: u32) -> Site {
        Site::vbox("FindMachine(Bstr(a->argv[0]).raw(), machine.asOutParam())", file, line)
    }
}

/// A machine with its settings file and, once created there, its engine machine.
pub struct Vm {
    pub m: Machine,
    pub path: PathBuf,
    pub link: Option<Link>,
    /// `oxy show --full` of the engine machine, when there is one.
    pub engine: Option<Value>,
}

impl Vm {
    pub fn engine_ref(&self) -> Option<&str> {
        self.link.as_ref().map(|l| l.engine_uuid.as_str())
    }

    /// The engine's lifecycle state token (`stopped` without an engine machine).
    pub fn state(&self) -> &str {
        self.engine.as_ref().and_then(|e| e.get("state")).and_then(Value::as_str).unwrap_or("stopped")
    }

    pub fn vbox_state(&self) -> vbox_model::MachineState {
        translate::vbox_state(self.state())
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state(), "running" | "paused" | "starting" | "stopping" | "saving")
    }

    pub fn nics(&self) -> Vec<u32> {
        self.m.hardware.network_adapters.iter().filter(|a| a.enabled).map(|a| a.slot).collect()
    }
}

pub struct Cx {
    pub store: Store,
    pub oxy: Oxy,
    pub render: RenderCtx,
    pub globals: GlobalOptions,
    pub command_name: String,
    /// When set, output is collected here instead of going to stdout and stderr.
    pub capture: Option<(Vec<u8>, Vec<u8>)>,
    /// Whether settings without effect are said, and remembered as said.
    pub notes: bool,
}

impl Cx {
    pub fn new(store: Store, oxy: Oxy, globals: GlobalOptions, command_name: String) -> Cx {
        let render = RenderCtx { stdout_width: vbox_manage::help::DEFAULT_WIDTH, stderr_width: vbox_manage::help::DEFAULT_WIDTH, logo_shown: false };
        Cx { store, oxy, render, globals, command_name, capture: None, notes: true }
    }

    pub fn out(&mut self, s: impl AsRef<str>) {
        if let Some((o, _)) = &mut self.capture {
            o.extend_from_slice(s.as_ref().as_bytes());
            return;
        }
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(s.as_ref().as_bytes());
        let _ = o.flush();
    }

    pub fn out_bytes(&mut self, b: &[u8]) {
        if let Some((o, _)) = &mut self.capture {
            o.extend_from_slice(b);
            return;
        }
        let mut o = std::io::stdout().lock();
        let _ = o.write_all(b);
        let _ = o.flush();
    }

    pub fn err_text(&mut self, s: impl AsRef<str>) {
        if let Some((_, e)) = &mut self.capture {
            e.extend_from_slice(s.as_ref().as_bytes());
            return;
        }
        let mut e = std::io::stderr().lock();
        let _ = e.write_all(s.as_ref().as_bytes());
        let _ = e.flush();
    }

    /// RTMsgError.
    pub fn error(&mut self, msg: impl AsRef<str>) {
        let t = vbox_manage::error::format_error(msg.as_ref());
        self.err_text(t);
    }

    pub fn warning(&mut self, msg: impl AsRef<str>) {
        let t = vbox_manage::error::format_warning(msg.as_ref());
        self.err_text(t);
    }

    pub fn info(&mut self, msg: impl AsRef<str>) {
        let t = vbox_manage::error::format_info(msg.as_ref());
        self.err_text(t);
    }

    pub fn fail(&mut self, msg: impl AsRef<str>) -> Exit {
        self.error(msg);
        Exit::FAILURE
    }

    pub fn cli(&mut self, e: &CliError) -> Exit {
        self.print_pieces(e);
        Exit(e.code.code())
    }

    pub fn print_pieces(&mut self, e: &CliError) {
        let r = e.render(&mut self.render);
        self.out(&r.stdout);
        self.err_text(&r.stderr);
    }

    /// GlueHandleComError: the message, the `Details:` line, the `Context:` line.
    pub fn com_error(&mut self, e: &VError, site: &Site) {
        let c = e.code;
        self.error(format!(
            "{}\nDetails: code {} (0x{:08x}), component {}, interface {}, callee nsISupports",
            e.message,
            c.name(),
            c.hresult(),
            site.component,
            site.interface
        ));
        self.error(format!("Context: \"{}\" at line {} of file {}\n", site.context, site.line, site.file));
    }

    pub fn check<T>(&mut self, r: VResult<T>, site: Site) -> Result<T, Exit> {
        r.map_err(|e| {
            self.com_error(&e, &site);
            Exit::FAILURE
        })
    }

    /// Loads a registered machine and the engine's view of it.
    pub fn vm(&mut self, name: &str, site: Site) -> Result<Vm, Exit> {
        let r = self.store.find(name);
        let (m, path) = self.check(r, site)?;
        Ok(self.attach_engine(m, path))
    }

    pub fn attach_engine(&self, m: Machine, path: PathBuf) -> Vm {
        let mut vm = Vm { m, path, link: None, engine: None };
        if let Some((l, v)) = self.engine_of(&vm.m.uuid) {
            if let Some(spec) = v.get("spec") {
                let nics = vm.nics();
                translate::absorb(spec, &mut vm.m, &nics);
            }
            vm.m.state = translate::vbox_state(v.get("state").and_then(Value::as_str).unwrap_or("stopped"));
            vm.link = Some(l);
            vm.engine = Some(v);
        }
        vm
    }

    /// The engine machine running a VirtualBox machine (same UUID) and its `oxy show --full`.
    pub fn engine_of(&self, vbox: &Uuid) -> Option<(Link, Value)> {
        let v = self.oxy.show(&vbox.to_string()).ok()?;
        let l = Link {
            engine_uuid: v.get("uuid").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| vbox.to_string()),
            engine_name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        };
        Some((l, v))
    }

    pub fn link_of(&self, vbox: &Uuid) -> Option<Link> {
        self.engine_of(vbox).map(|x| x.0)
    }

    /// Writes the `.vbox` and makes the engine machine match it, creating it
    /// on first use.
    pub fn sync(&mut self, vm: &mut Vm) -> VResult<()> {
        self.store.save_machine(&vm.m, &vm.path)?;
        self.push(vm)
    }

    pub fn push(&mut self, vm: &mut Vm) -> VResult<()> {
        let name = match &vm.link {
            Some(l) => l.engine_name.clone(),
            None => {
                let taken: Vec<String> = self
                    .oxy
                    .list()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.get("name").and_then(Value::as_str).map(str::to_string))
                    .collect();
                translate::engine_name(&vm.m.name, &|n| taken.iter().any(|t| t == n))
            }
        };
        let store = &self.store;
        let m = vm.m.clone();
        struct Loc<'a>(&'a Store, &'a Machine);
        impl translate::Media for Loc<'_> {
            fn location(&self, u: &Uuid) -> Option<String> {
                self.0.location(self.1, u)
            }
        }
        for at in m.hardware.storage_controllers.iter().flat_map(|c| &c.attachments).filter(|a| a.kind == vbox_model::DeviceType::HardDisk) {
            if let Some(l) = at.medium.and_then(|u| store.location(&m, &u)) {
                media::link_parents(&self.oxy, store, Some(&m), Path::new(&l));
            }
        }
        let mut tr = translate::to_engine(&m, &name, &Loc(store, &m));
        self.keep_engine_overlays(vm, &mut tr);
        self.detect_kind(vm, &mut tr);
        own_keys(vm, &mut tr);
        if vm.is_running() {
            keep_attached_usb(vm, &mut tr);
            keep_camera(vm, &mut tr);
        }
        for (net, kind) in &tr.networks {
            let _ = self.oxy.run(&["net", "create", net, "--kind", kind]);
        }
        self.oxy.apply_toml(&tr.toml, false).map_err(VError::from)?;
        self.say_notes(&vm.m.uuid, &tr.dropped);
        if vm.link.is_none() {
            vm.link = Some(Link { engine_uuid: vm.m.uuid.to_string(), engine_name: name });
            self.push_guest_properties(vm);
        }
        Ok(())
    }

    /// Warns about settings the engine has no counterpart for, each once: again only when it was
    /// gone in between. Vagrant and Packer take a successful command for failed only when its
    /// standard error holds `VBoxManage: error:`.
    fn say_notes(&mut self, vm: &Uuid, notes: &[String]) {
        if !self.notes {
            return;
        }
        let file = self.store.dir.join("notes.json");
        let mut known: BTreeMap<String, Vec<String>> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let id = vm.to_string();
        let before = known.get(&id).cloned().unwrap_or_default();
        if before == notes {
            return;
        }
        for n in notes.iter().filter(|n| !before.contains(n)) {
            self.warning(n);
        }
        // Collected output may never be shown: say it again to a person.
        if self.capture.is_some() {
            return;
        }
        if notes.is_empty() { known.remove(&id) } else { known.insert(id, notes.to_vec()) };
        known.retain(|k, _| self.store.cfg().machines.iter().any(|m| m.uuid.to_string() == *k) || *k == vm.to_string());
        let _ = std::fs::write(&file, serde_json::to_string(&known).unwrap_or_default());
    }

    /// Guest properties a `.vbox` brought along become the new engine machine's host data.
    fn push_guest_properties(&self, vm: &Vm) {
        let Some(eng) = vm.engine_ref() else { return };
        for p in &vm.m.hardware.guest_properties {
            let k = gp::to_key(&p.name);
            if k.starts_with("host/") {
                let _ = self.oxy.run_text(&["prop", "set", eng], &[&k, &p.value]);
            }
        }
    }

    /// A machine whose type names no system gets the kind the engine finds
    /// on its first hard disk; a running machine keeps the kind it has.
    fn detect_kind(&self, vm: &Vm, tr: &mut translate::Translation) {
        let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
        if t.get("os").and_then(|o| o.as_str()) != Some("other") {
            return;
        }
        let kind = if vm.is_running() {
            vm.engine.as_ref().and_then(|e| e.get("os")).and_then(Value::as_str).map(str::to_string)
        } else {
            let disks = t.get("disk").and_then(|d| d.as_table());
            let mut hard: Vec<(u32, &str)> = disks
                .into_iter()
                .flatten()
                .filter(|(_, d)| d.get("kind").and_then(|k| k.as_str()) == Some("disk"))
                .filter_map(|(i, d)| Some((i.parse().ok()?, d.get("file")?.as_str()?)))
                .collect();
            hard.sort();
            hard.first()
                .and_then(|(_, f)| self.oxy.run(&["disk", "show", f]).ok())
                .and_then(|info| info.get("guest_kind").and_then(Value::as_str).map(str::to_string))
        };
        if let Some(k) = kind.filter(|k| k != "other") {
            t.insert("os".into(), toml::Value::String(k));
            tr.toml = toml::to_string(&t).unwrap_or_default();
        }
    }

    /// A disk the engine moved onto a snapshot overlay keeps its overlay.
    fn keep_engine_overlays(&self, vm: &Vm, tr: &mut translate::Translation) {
        let Some(e) = vm.engine.as_ref().and_then(|e| e.get("spec")).and_then(|s| s.get("disk")) else { return };
        let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
        let Some(disks) = t.get_mut("disk").and_then(|d| d.as_table_mut()) else { return };
        let mut changed = false;
        for (idx, d) in disks.iter_mut() {
            let Some(ours) = d.get("file").and_then(|f| f.as_str()).map(str::to_string) else { continue };
            let Some(theirs) = e.get(idx).and_then(|x| x.get("file")).and_then(Value::as_str) else { continue };
            if theirs == ours {
                continue;
            }
            if let Ok(info) = self.oxy.run(&["disk", "show", theirs])
                && info.get("layers").and_then(Value::as_array).is_some_and(|ls| {
                    ls.iter().any(|l| l.get("path").and_then(Value::as_str).is_some_and(|p| store::canonical(Path::new(p)) == store::canonical(Path::new(&ours))))
                })
                && let Some(tb) = d.as_table_mut()
            {
                tb.insert("file".into(), toml::Value::String(theirs.to_string()));
                changed = true;
            }
        }
        if changed {
            tr.toml = toml::to_string(&t).unwrap_or_default();
        }
    }

    /// Prints VBoxManage's percentage ticker for an operation done in one go.
    pub fn progress_done(&mut self, ok: Result<(), &VError>) {
        use vbox_manage::output::progress as pr;
        let outcome = match ok {
            Ok(()) => pr::Outcome::Success,
            Err(e) => pr::Outcome::Failed(e.code.name().to_string()),
        };
        let pcts: &[u32] = if ok.is_ok() { &[10, 20, 30, 40, 50, 60, 70, 80, 90, 100] } else { &[] };
        let t = pr::simple(pcts, &outcome);
        self.err_text(t);
    }
}

/// Runs a parsed command line; returns the exit code.
pub fn execute(inv: &Invocation) -> i32 {
    let store = match Store::open() {
        Ok(s) => s,
        Err(e) => {
            let t = vbox_manage::error::format_error(&format!("Failed to open the settings store: {e}"));
            eprint!("{t}");
            return 1;
        }
    };
    let mut cx = Cx::new(store, Oxy::default(), inv.globals.clone(), inv.command_name.clone());
    match dispatch(&mut cx, &inv.command) {
        Ok(()) => 0,
        Err(Exit(c)) => c,
    }
}

/// Output of one command run in-process.
#[derive(Debug, Clone, Default)]
pub struct Captured {
    pub exit: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Runs one `VBoxManage` command line on `cx`, collecting its output.
pub fn run_captured(cx: &mut Cx, args: &[String]) -> Captured {
    let inv = match vbox_manage::parse(args) {
        Ok(i) => i,
        Err(e) => {
            let mut ctx = vbox_manage::error::RenderCtx { stdout_width: 200, stderr_width: 200, logo_shown: false };
            let r = e.render(&mut ctx);
            return Captured { exit: e.code.code(), stdout: r.stdout, stderr: r.stderr };
        }
    };
    let saved = cx.capture.replace((Vec::new(), Vec::new()));
    cx.globals = inv.globals.clone();
    let exit = match dispatch(cx, &inv.command) {
        Ok(()) => 0,
        Err(Exit(c)) => c,
    };
    let (o, e) = std::mem::replace(&mut cx.capture, saved).unwrap_or_default();
    Captured { exit, stdout: String::from_utf8_lossy(&o).into_owned(), stderr: String::from_utf8_lossy(&e).into_owned() }
}

fn unavailable(cx: &mut Cx, what: &str) -> Res {
    Err(cx.fail(format!("{what} is not available with the oxy engine")))
}

fn dispatch(cx: &mut Cx, c: &Command) -> Res {
    match c {
        Command::List(x) => vm::list(cx, x),
        Command::ShowVmInfo(x) => info::showvminfo(cx, x),
        Command::RegisterVm(x) => vm::registervm(cx, x),
        Command::UnregisterVm(x) => vm::unregistervm(cx, x),
        Command::CloneVm(x) => vm::clonevm(cx, x),
        Command::MoveVm(x) => vm::movevm(cx, x),
        Command::CreateVm(x) => vm::createvm(cx, x),
        Command::ModifyVm(x) => modifyvm::modifyvm(cx, x),
        Command::StartVm(x) => control::startvm(cx, x),
        Command::ControlVm(x) => control::controlvm(cx, x),
        Command::DiscardState(x) => control::discardstate(cx, x),
        Command::Snapshot(x) => control::snapshot(cx, x),
        Command::GetExtraData(x) => vm::getextradata(cx, x),
        Command::SetExtraData(x) => vm::setextradata(cx, x),
        Command::SetProperty(x) => vm::setproperty(cx, x),
        Command::SharedFolder(x) => vm::sharedfolder(cx, x),
        Command::CreateMedium(x) => media::createmedium(cx, x),
        Command::ModifyMedium(x) => media::modifymedium(cx, x),
        Command::CloneMedium(x) => media::clonemedium(cx, x),
        Command::CloseMedium(x) => media::closemedium(cx, x),
        Command::ShowMediumInfo(x) => media::showmediuminfo(cx, x),
        Command::ConvertFromRaw(x) => media::convertfromraw(cx, x),
        Command::EncryptMedium(x) => media::encryptmedium(cx, x),
        Command::CheckMediumPwd(x) => media::checkmediumpwd(cx, x),
        Command::MediumProperty(_) => unavailable(cx, "mediumproperty"),
        Command::MediumIo(_) => unavailable(cx, "mediumio"),
        Command::StorageCtl(x) => media::storagectl(cx, x),
        Command::StorageAttach(x) => media::storageattach(cx, x),
        Command::GuestProperty(x) => guest::guestproperty(cx, x),
        Command::GuestControl(x) => guest::guestcontrol(cx, x),
        Command::Metrics(x) => guest::metrics(cx, x),
        Command::DebugVm(x) => guest::debugvm(cx, x),
        Command::NatNetwork(x) => net::natnetwork(cx, x),
        Command::HostOnlyIf(x) => net::hostonlyif(cx, x),
        Command::DhcpServer(x) => net::dhcpserver(cx, x),
        Command::Import(x) => appliance::import(cx, x),
        Command::Export(x) => appliance::export(cx, x),
        Command::ExtPack(_) => Err(cx.fail("Extension packs are not supported: the oxy engine has none to install")),
        Command::Cloud(_) | Command::CloudProfile(_) => Err(cx.fail("Cloud providers are not supported by this VBoxManage")),
        Command::Unattended(_) => Err(cx.fail("Unattended installation is not supported by this VBoxManage")),
        Command::UsbFilter(x) => usb::usbfilter(cx, x),
        Command::EncryptVm(x) => encrypt::encryptvm(cx, x),
        Command::AdoptState(_) => unavailable(cx, "adoptstate"),
        Command::Clipboard(x) => clipboard::clipboard(cx, x),
        Command::InternalCommands(_) => unavailable(cx, "internalcommands"),
        Command::SignOva(_) => unavailable(cx, "signova"),
        Command::HostOnlyNet(_) => unavailable(cx, "hostonlynet"),
        Command::BandwidthCtl(x) => usb::bandwidthctl(cx, x),
        Command::UsbDevSource(_) => unavailable(cx, "usbdevsource"),
        Command::UpdateCheck(_) => unavailable(cx, "updatecheck"),
        Command::ModifyNvram(x) => nvram::modifynvram(cx, x),
        Command::ObjTracker(_) => unavailable(cx, "objtracker"),
    }
}

/// The store template with the keys `modifynvram` enrolled.
fn own_keys(vm: &Vm, tr: &mut translate::Translation) {
    let f = nvram::template_path(&vm.path);
    if !vm.m.hardware.firmware.kind.is_efi() || !f.exists() {
        return;
    }
    let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
    if let Some(b) = t.entry("boot").or_insert_with(|| toml::Table::new().into()).as_table_mut() {
        b.insert("uefi_vars".into(), f.display().to_string().into());
        tr.toml = toml::to_string(&t).unwrap_or_default();
    }
}

/// Host USB devices given to the running machine by `controlvm usbattach`
/// last for its session, as in VirtualBox: settings changes keep them.
fn keep_attached_usb(vm: &Vm, tr: &mut translate::Translation) {
    let Some(theirs) = vm.engine.as_ref().and_then(|e| e.get("spec")).and_then(|s| s.get("usb")).and_then(Value::as_object) else { return };
    let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
    let Some(usb) = t.get_mut("usb").and_then(|u| u.as_table_mut()) else { return };
    let ours: Vec<String> = usb.values().filter_map(|v| v.get("host").and_then(|h| h.as_str()).map(str::to_string)).collect();
    let mut next = usb.keys().filter_map(|k| k.parse::<usize>().ok()).max().map_or(0, |n| n + 1);
    let mut changed = false;
    for item in theirs.iter().filter(|(k, _)| k.parse::<usize>().is_ok()).map(|(_, v)| v) {
        let Some(host) = item.get("host").and_then(Value::as_str) else { continue };
        if ours.iter().any(|o| o == host) {
            continue;
        }
        let mut e = toml::Table::new();
        e.insert("host".into(), toml::Value::String(host.to_string()));
        e.insert("optional".into(), toml::Value::Boolean(true));
        usb.insert(next.to_string(), toml::Value::Table(e));
        next += 1;
        changed = true;
    }
    if changed {
        tr.toml = toml::to_string(&t).unwrap_or_default();
    }
}

/// A webcam attached by `controlvm webcam` lasts for the session too.
fn keep_camera(vm: &Vm, tr: &mut translate::Translation) {
    let Some(theirs) = vm.engine.as_ref().and_then(|e| e.pointer("/spec/camera")).filter(|c| c["enabled"] == true) else { return };
    let Ok(mut t) = tr.toml.parse::<toml::Table>() else { return };
    let mut c = toml::Table::new();
    c.insert("enabled".into(), true.into());
    if let Some(d) = theirs["device"].as_str() {
        c.insert("device".into(), d.into());
    }
    t.insert("camera".into(), c.into());
    tr.toml = toml::to_string(&t).unwrap_or_default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_attached_for_the_session_survive_a_settings_push() {
        let vm = Vm {
            m: Machine::new("u", "Ubuntu_64", vbox_model::HardwareProfile::Compat),
            path: PathBuf::from("/x/u.vbox"),
            link: None,
            engine: Some(serde_json::json!({"state": "running", "spec": {"usb": {"controller": "xhci", "0": {"host": "1234:5678"}, "1": {"host": "1-4"}}}})),
        };
        let mut tr = translate::Translation { toml: "[usb]\ncontroller = \"xhci\"\n[usb.0]\nhost = \"1234:5678\"\noptional = true\n".into(), ..Default::default() };
        keep_attached_usb(&vm, &mut tr);
        let t: toml::Table = tr.toml.parse().unwrap();
        assert_eq!(t["usb"]["1"]["host"].as_str(), Some("1-4"));
        assert_eq!(t["usb"]["1"]["optional"].as_bool(), Some(true));
        assert!(t["usb"].get("2").is_none());
    }
}
