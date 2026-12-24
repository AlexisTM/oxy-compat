// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! guestproperty (on the engine's guest data), guestcontrol (on the
//! engine's agent), metrics and debugvm statistics (on `oxy top`).

use serde_json::Value;
use vbox_manage::cmd::guest::{GuestControl, GuestControlSub as G};
use vbox_manage::cmd::guest::GuestProperty as P;
use vbox_manage::cmd::net::{DebugVm, DebugVmSub, Metrics, MetricsObject};
use vbox_manage::output::guestprop as go;
use vbox_model::GuestProperty;

use crate::api::*;
use crate::*;

const FILE: &str = "VBoxManageGuestProp.cpp";
const CFILE: &str = "VBoxManageGuestCtrl.cpp";

fn now_ns() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

/// Every property: the engine's guest data while running, plus those kept in the settings.
fn all_props(cx: &Cx, vm: &Vm) -> Vec<go::GuestPropEntry> {
    let mut out: Vec<go::GuestPropEntry> = vm
        .m
        .hardware
        .guest_properties
        .iter()
        .map(|p| go::GuestPropEntry { name: p.name.clone(), value: p.value.clone(), timestamp: p.timestamp as i64, flags: p.flags.clone() })
        .collect();
    if vm.is_running()
        && let Some(e) = vm.engine_ref()
        && let Ok(v) = cx.oxy.run(&["prop", "ls", e])
    {
        for x in v.as_array().into_iter().flatten() {
            let f = |k: &str| x.get(k).and_then(Value::as_str).unwrap_or_default();
            if let Some(n) = gp::from_key(f("key")) {
                out.retain(|x| x.name != n);
                out.push(go::GuestPropEntry { name: n, value: gp::value_from_engine(f("key"), f("value")), timestamp: now_ns(), flags: String::new() });
            }
        }
    }
    out
}

pub fn guestproperty(cx: &mut Cx, a: &P) -> Res {
    match a {
        P::Get { vm, name, verbose } => {
            let v = cx.vm(vm, Site::find_machine(FILE, 120))?;
            match all_props(cx, &v).into_iter().find(|p| &p.name == name) {
                Some(p) => cx.out(go::get_text(&p.value, p.timestamp, &p.flags, *verbose)),
                None => cx.out("No value set!\n"),
            }
            Ok(())
        }
        P::Set { vm, name, value, flags } => {
            let mut v = cx.vm(vm, Site::find_machine(FILE, 180))?;
            let key = gp::to_key(name);
            // A stopped engine machine keeps host entries for its next start.
            if (v.is_running() || key.starts_with("host/"))
                && let Some(e) = v.engine_ref().map(str::to_string)
            {
                let r = match value {
                    Some(val) => cx.oxy.run_text(&["prop", "set", &e], &[&key, val]),
                    None => cx.oxy.run(&["prop", "rm", &e, &key]),
                };
                let transient = flags.as_deref().is_some_and(|f| f.contains("TRANS"));
                if let Err(err) = r {
                    let e2 = VError::from(err);
                    cx.com_error(&e2, &Site::machine("SetGuestProperty(Bstr(pszName).raw(), Bstr(pszValue).raw(), Bstr(pszFlags).raw())", FILE, 210));
                    return Err(Exit::FAILURE);
                }
                if transient {
                    return Ok(());
                }
            }
            v.m.hardware.guest_properties.retain(|p| &p.name != name);
            if let Some(val) = value {
                v.m.hardware.guest_properties.push(GuestProperty { name: name.clone(), value: val.clone(), timestamp: now_ns() as u64, flags: flags.clone().unwrap_or_default() });
            }
            let r = cx.store.save_machine(&v.m, &v.path);
            cx.check(r, Site::machine("SetGuestProperty", FILE, 210))
        }
        P::Delete { vm, name } => guestproperty(cx, &P::Set { vm: vm.clone(), name: name.clone(), value: None, flags: None }),
        P::Enumerate { vm, patterns, format } => {
            let v = cx.vm(vm, Site::find_machine(FILE, 260))?;
            let mut props: Vec<_> = all_props(cx, &v).into_iter().filter(|p| gp::pattern_match(patterns, &p.name)).collect();
            if format.sort {
                props.sort_by(|a, b| a.name.cmp(&b.name));
            }
            cx.out(go::enumerate_text(&props, format, now_ns()));
            Ok(())
        }
        P::Wait { vm, patterns, timeout_ms, fail_on_timeout } => {
            let v = cx.vm(vm, Site::find_machine(FILE, 320))?;
            let start: Vec<(String, String)> = all_props(cx, &v).into_iter().map(|p| (p.name, p.value)).collect();
            let end = std::time::Instant::now() + std::time::Duration::from_millis(if *timeout_ms == 0 { u32::MAX as u64 } else { *timeout_ms as u64 });
            loop {
                let v = cx.attach_engine(v.m.clone(), v.path.clone());
                for p in all_props(cx, &v) {
                    if gp::pattern_match(patterns, &p.name) && !start.iter().any(|(n, val)| n == &p.name && val == &p.value) {
                        cx.out(go::wait_event_text(&p.name, &p.value, &p.flags, false));
                        return Ok(());
                    }
                }
                if std::time::Instant::now() >= end {
                    let e = go::wait_timeout(*fail_on_timeout);
                    return Err(cx.cli(&e));
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    }
}

fn running_engine(cx: &mut Cx, vm: &Vm) -> Result<String, Exit> {
    match vm.engine_ref() {
        Some(e) if vm.is_running() => Ok(e.to_string()),
        _ => Err(cx.fail(format!("Machine \"{}\" is not running (currently {})!", vm.m.name, vm.vbox_state().as_str().to_lowercase()))),
    }
}

/// A guest session's account: the agent checks the password and runs the
/// session's programs as that user. The password sits in a private file for
/// the command's life.
struct Logon {
    user: String,
    file: std::path::PathBuf,
}

impl Logon {
    fn as_arg(&self) -> (&str, &std::path::Path) {
        (&self.user, &self.file)
    }
}

impl Drop for Logon {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn logon(cx: &mut Cx, eng: &str, a: &GuestControl) -> Result<Logon, String> {
    use std::os::unix::fs::OpenOptionsExt;
    use vbox_manage::error::{CliError, ExitCode, Piece, RenderCtx, Stream};
    let mut read = |f: &str| {
        std::fs::read_to_string(store::abs(f))
            .map(|t| t.trim_end_matches(['\n', '\r']).to_string())
            .map_err(|e| CliError::new(ExitCode::Failure).push(Stream::Stderr, Piece::Error(format!("Error reading the password file: {e}"))))
    };
    let pw = a
        .credentials
        .resolve_password(&mut read)
        .map_err(|e| e.render(&mut RenderCtx { stdout_width: 200, stderr_width: 200, logo_shown: true }).stderr)?
        .0
        .unwrap_or_default();
    let user = a.credentials.username.clone().filter(|u| !u.is_empty()).unwrap_or_else(|| std::env::var("USER").unwrap_or_default());
    if user.is_empty() {
        return Err("No user name specified!".into());
    }
    let dir = store::password_file().and_then(|p| p.parent().map(std::path::Path::to_path_buf)).unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("logon-{}-{}", std::process::id(), now_ns()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut f, pw.as_bytes()).map_err(|e| e.to_string())?;
    let l = Logon { user, file };
    match cx.oxy.exec_as(eng, Some(l.as_arg()), &["true".into()], &[], None, None, Some(30)) {
        Ok(_) => Ok(l),
        Err(e) if e.code == oxy_client::Code::WrongPassword => Err("The guest session could not be started: the specified user was not able to logon on guest".into()),
        Err(e) => Err(format!("The guest session could not be started: {}", e.message)),
    }
}

/// The engine says this guest kind runs no agent, and none is connected.
fn no_agent(vm: &Vm) -> bool {
    let field = |k: &str| vm.engine.as_ref().and_then(|e| e.get(k));
    field("agent_capable").and_then(Value::as_bool) == Some(false) && field("agent").and_then(Value::as_str).is_none()
}

pub fn guestcontrol(cx: &mut Cx, a: &GuestControl) -> Res {
    let vm = cx.vm(&a.vm, Site::find_machine(CFILE, 900))?;
    let e = running_engine(cx, &vm)?;
    if no_agent(&vm) {
        return Err(cx.fail("The guest execution service is not ready (yet)."));
    }
    let as_user = if a.anonymous {
        None
    } else {
        match logon(cx, &e, a) {
            Ok(u) => Some(u),
            Err(m) => return Err(cx.fail(m)),
        }
    };
    let who: Vec<String> = match &as_user {
        Some(l) => vec!["--user".into(), l.user.clone(), "--password-file".into(), l.file.display().to_string()],
        None => Vec::new(),
    };
    let with = |base: &[&str]| -> Vec<String> { base.iter().map(|x| x.to_string()).chain(who.iter().cloned()).collect() };
    let run = |cx: &mut Cx, args: Vec<String>| {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        cx.oxy.run(&a)
    };
    let r: Result<i32, String> = match &a.sub {
        G::Run(r) | G::Start(r) => {
            let argv = r.argv();
            let mut args = with(&["exec", &e]);
            for kv in &r.env {
                args.push("-e".into());
                args.push(kv.clone());
            }
            if let Some(c) = &r.cwd {
                args.push("-w".into());
                args.push(c.clone());
            }
            if r.timeout_ms > 0 {
                args.push("--timeout".into());
                args.push(format!("{}s", r.timeout_ms.div_ceil(1000)));
            }
            args.push("--".into());
            args.push(r.image.clone());
            // With --exe the words after `--` start with argv[0].
            let base = |p: &str| std::path::Path::new(p).file_name().map(|x| x.to_os_string());
            let rest: Vec<String> = argv.into_iter().skip(1).collect();
            let skip = usize::from(rest.first().is_some_and(|a0| base(a0) == base(&r.image)));
            args.extend(rest.into_iter().skip(skip));
            let a2: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut c = std::process::Command::new(cx.oxy.binary());
            c.args(&a2).env_remove("OXY_OUTPUT");
            match c.status() {
                Ok(s) => Ok(s.code().unwrap_or(1)),
                Err(err) => Err(err.to_string()),
            }
        }
        G::CopyTo(c) | G::CopyFrom(c) => {
            let to = matches!(a.sub, G::CopyTo(_));
            let mut res = Ok(0);
            for s in &c.sources {
                let (src, dst) = if to {
                    (store::abs(s).display().to_string(), format!("{e}:{}", c.destination))
                } else {
                    (format!("{e}:{s}"), store::abs(&c.destination).display().to_string())
                };
                let mut args = with(&["cp"]);
                if c.recursive {
                    args.push("-r".into());
                }
                args.extend([src, dst]);
                match run(cx, args) {
                    Ok(v) => {
                        if let Some(n) = v.get("links_left_out").and_then(Value::as_u64).filter(|n| *n > 0) {
                            cx.warning(format!("{n} symbolic link(s) that lead out of \"{s}\" were not copied"));
                        }
                    }
                    Err(err) => {
                        res = Err(err.message);
                        break;
                    }
                }
            }
            res
        }
        G::Mkdir { parents, dirs, .. } => each(cx, dirs, |cx, d| {
            let mut args = with(&["guest", "mkdir", &e, d]);
            if *parents {
                args.push("-p".into());
            }
            run(cx, args).map(|_| ())
        }),
        G::Rmdir { recursive, dirs } => each(cx, dirs, |cx, d| {
            let mut args = with(&["guest", "rm", &e, d]);
            if *recursive {
                args.push("-r".into());
            }
            run(cx, args).map(|_| ())
        }),
        G::Rm { files } => each(cx, files, |cx, f| run(cx, with(&["guest", "rm", &e, f])).map(|_| ())),
        G::Mv { sources, destination } => each(cx, sources, |cx, s| run(cx, with(&["guest", "mv", &e, s, destination])).map(|_| ())),
        G::Mktemp { template, directory, tmpdir, .. } => {
            let t = match tmpdir {
                Some(d) => format!("{}/{template}", d.trim_end_matches('/')),
                None => template.clone(),
            };
            let mut args = with(&["guest", "mktemp", &e, &t]);
            if *directory {
                args.push("-d".into());
            }
            match run(cx, args) {
                Ok(v) => {
                    let p = v.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
                    cx.out(format!("{} created: {p}\n", if *directory { "Directory name" } else { "File name" }));
                    Ok(0)
                }
                Err(err) => Err(err.message),
            }
        }
        G::Stat { paths } => {
            let mut res = Ok(0);
            for p in paths {
                match run(cx, with(&["guest", "stat", &e, p])) {
                    Ok(v) => {
                        let kind = v.get("type").or_else(|| v.get("kind")).and_then(Value::as_str).unwrap_or("file");
                        let size = v.get("size").and_then(Value::as_u64).unwrap_or(0);
                        cx.out(format!("  File: '{p}'\n  Size: {size}\n  Type: {kind}\n"));
                    }
                    Err(err) => {
                        cx.error(format!("Cannot stat for element \"{p}\": {}", err.message));
                        res = Ok(1);
                    }
                }
            }
            res
        }
        G::List { all, sessions, processes, files } => match cx.oxy.run(&["guest", "sessions", &e]) {
            Ok(v) => {
                let list = v.as_array().cloned().unwrap_or_default();
                let procs = *all || *processes;
                let mut out = String::new();
                if list.is_empty() {
                    out.push_str("No active guest sessions found\n");
                } else {
                    out.push_str("Active guest sessions:\n");
                    let mut total = 0;
                    for (i, s) in list.iter().enumerate() {
                        let f = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                        let n = s.get("processes").and_then(Value::as_u64).unwrap_or(0);
                        total += n;
                        let id = s.get("id").and_then(Value::as_u64).unwrap_or(i as u64);
                        out.push_str(&format!("\n\tSession #{i:<3} ID={id:<3} User={:<16} Status=[started] Name={}", f("user"), f("session")));
                    }
                    out.push_str(&format!("\n\nTotal guest sessions: {}\n", list.len()));
                    if procs {
                        out.push_str(&format!("Total guest processes: {total}\n"));
                    }
                    if *all || *files {
                        out.push_str("Total guest files: 0\n");
                    }
                }
                let _ = sessions;
                cx.out(out);
                Ok(0)
            }
            Err(err) => Err(err.message),
        },
        _ => Err(format!("guestcontrol {} is not available with the oxy engine", a.subcommand)),
    };
    match r {
        Ok(0) => Ok(()),
        Ok(c) => Err(Exit(c)),
        Err(m) => Err(cx.fail(m)),
    }
}

fn each(cx: &mut Cx, items: &[String], mut f: impl FnMut(&mut Cx, &str) -> oxy_client::Result<()>) -> Result<i32, String> {
    for i in items {
        if let Err(e) = f(cx, i) {
            return Err(e.message);
        }
    }
    Ok(0)
}

fn stats(cx: &Cx, eng: &str) -> Option<Value> {
    let v = cx.oxy.run(&["top", eng, "-n", "1"]).ok()?;
    let s = match &v {
        Value::Array(a) => a.first().cloned()?,
        o => o.clone(),
    };
    Some(s.get("stats").cloned().unwrap_or(s))
}

pub fn metrics(cx: &mut Cx, a: &Metrics) -> Res {
    let filter = match a {
        Metrics::List(f) | Metrics::Query(f) => f,
        Metrics::Setup { filter, .. } | Metrics::Collect { filter, .. } | Metrics::Enable { filter, .. } | Metrics::Disable { filter, .. } => filter,
    };
    let vms: Vec<Vm> = match &filter.object {
        MetricsObject::Vm(n) => vec![cx.vm(n, Site::find_machine("VBoxManageMetrics.cpp", 100))?],
        _ => cx
            .store
            .entries()
            .into_iter()
            .filter_map(|e| cx.store.load_machine(std::path::Path::new(&e.settings_file)).ok().map(|m| (m, e.settings_file)))
            .map(|(m, p)| cx.attach_engine(m, p.into()))
            .collect(),
    };
    match a {
        Metrics::Setup { .. } | Metrics::Enable { .. } | Metrics::Disable { .. } => return Ok(()),
        Metrics::List(_) => {
            let mut out = String::from("Object          Metric                                   Unit    Minimum    Maximum\n--------------- ---------------------------------------- ---- ---------- ----------\n");
            for vm in &vms {
                for (m, u) in [("CPU/Load/User", "%"), ("RAM/Usage/Used", "kB"), ("Disk/Usage/Read", "B/s"), ("Net/Rate/Rx", "B/s")] {
                    out.push_str(&format!("{:<15} {:<40} {:<4} {:>10} {:>10}\n", vm.m.name, m, u, 0, 0));
                }
            }
            cx.out(out);
        }
        Metrics::Query(_) | Metrics::Collect { .. } => {
            let mut out = String::from("Object          Metric                                   Values\n--------------- ---------------------------------------- --------------------------------------------\n");
            for vm in &vms {
                let Some(e) = vm.engine_ref().filter(|_| vm.is_running()) else { continue };
                let Some(s) = stats(cx, e) else { continue };
                let n = |k: &str| s.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                out.push_str(&format!("{:<15} {:<40} {:.2}%\n", vm.m.name, "CPU/Load/User", n("cpu_percent").max(n("cpu"))));
                out.push_str(&format!("{:<15} {:<40} {} kB\n", vm.m.name, "RAM/Usage/Used", (n("rss").max(n("memory_rss")) as u64) / 1024));
                out.push_str(&format!("{:<15} {:<40} {} B/s\n", vm.m.name, "Disk/Usage/Read", n("disk_read_rate") as u64));
                out.push_str(&format!("{:<15} {:<40} {} B/s\n", vm.m.name, "Disk/Usage/Write", n("disk_write_rate") as u64));
                out.push_str(&format!("{:<15} {:<40} {} B/s\n", vm.m.name, "Net/Rate/Rx", n("net_rx_rate") as u64));
                out.push_str(&format!("{:<15} {:<40} {} B/s\n", vm.m.name, "Net/Rate/Tx", n("net_tx_rate") as u64));
            }
            cx.out(out);
        }
    }
    Ok(())
}

pub fn debugvm(cx: &mut Cx, a: &DebugVm) -> Res {
    let vm = cx.vm(&a.vm, Site::find_machine("VBoxManageDebugVM.cpp", 1200))?;
    let e = running_engine(cx, &vm)?;
    match &a.sub {
        DebugVmSub::Statistics { pattern, .. } => {
            let s = stats(cx, &e).unwrap_or(Value::Null);
            let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n<Statistics>\n");
            if let Value::Object(o) = &s {
                for (k, v) in o {
                    let name = format!("/Oxy/{k}");
                    if pattern.as_deref().is_some_and(|p| !gp::pattern_match(p, &name)) {
                        continue;
                    }
                    if let Some(n) = v.as_f64() {
                        out.push_str(&format!("<Counter c=\"{}\" unit=\"count\" name=\"{name}\"/>\n", n as u64));
                    }
                }
            }
            out.push_str("</Statistics>\n");
            cx.out(out);
            Ok(())
        }
        _ => Err(cx.fail("Only 'debugvm statistics' is available with the oxy engine")),
    }
}
