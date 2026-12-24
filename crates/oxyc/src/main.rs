// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! `oxyc`: the tools of other products on the oxy engine, behind one command. `oxyc TOOL ARGS`
//! runs this package's `TOOL`, which turns the call into `oxy` commands, or a program that calls
//! such a tool (Vagrant, Packer) with ours first on its PATH. `oxyc run FILE` opens a machine by
//! its file. The engine knows nothing of this program.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use oxy_client::Oxy;

type Res<T> = Result<T, String>;

enum Kind {
    Vmx(PathBuf),
    Vbox(PathBuf),
    Vagrant(PathBuf),
    Packer(PathBuf),
}

struct Made {
    machines: Vec<String>,
    notes: Vec<String>,
}

fn head(p: &Path) -> String {
    let mut b = Vec::new();
    let _ = std::fs::File::open(p).and_then(|f| f.take(8192).read_to_end(&mut b));
    String::from_utf8_lossy(&b).into_owned()
}

fn kind(p: &Path) -> Option<Kind> {
    let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if p.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(p).ok()?.flatten().map(|e| e.path()).filter(|f| f.is_file()).collect();
        files.sort();
        // A folder is a machine's own folder, a project, or none of ours.
        let mut found: Vec<Kind> = files.iter().filter_map(|f| kind(f)).collect();
        let at = found.iter().position(|k| matches!(k, Kind::Vagrant(_))).or((found.len() == 1).then_some(0))?;
        return Some(found.swap_remove(at));
    }
    let full = std::fs::canonicalize(p).ok()?;
    let text = head(&full);
    if name == "vagrantfile" {
        Some(Kind::Vagrant(full))
    } else if name.ends_with(".vmx") && text.to_ascii_lowercase().contains("virtualhw.version") {
        Some(Kind::Vmx(full))
    } else if name.ends_with(".vbox") && text.contains("<VirtualBox") {
        Some(Kind::Vbox(full))
    } else if name.ends_with(".pkr.hcl") || name.ends_with(".pkr.json") {
        Some(Kind::Packer(full))
    } else {
        None
    }
}

impl Kind {
    fn what(&self) -> &'static str {
        match self {
            Kind::Vmx(_) => "a VMware machine",
            Kind::Vbox(_) => "a VirtualBox machine",
            Kind::Vagrant(_) => "a Vagrant project",
            Kind::Packer(_) => "a Packer template",
        }
    }

    fn import(&self) -> Res<Made> {
        match self {
            Kind::Vmx(f) => vmx(f),
            Kind::Vbox(f) => vbox(f),
            Kind::Vagrant(f) => vagrant(f),
            Kind::Packer(f) => packer(f),
        }
    }
}

fn vmx(f: &Path) -> Res<Made> {
    let name = vmware_cli::Ctx::new().ensure(f).map_err(|e| e.0)?;
    let notes = vec![format!("its settings stay in {}: change them there, with the machine stopped, and open it again", f.display())];
    Ok(Made { machines: vec![name], notes })
}

fn vbox(f: &Path) -> Res<Made> {
    let store = vbox_cli::store::Store::open().map_err(|e| format!("the settings store cannot be opened: {e}"))?;
    let uuid = store.load_machine(f).map_err(|e| format!("{}: {e}", f.display()))?.uuid.to_string();
    let known = store.find(&uuid).is_ok();
    let mut cx = vbox_cli::Cx::new(store, Oxy::default(), Default::default(), "VBoxManage".into());
    let run = |cx: &mut vbox_cli::Cx, args: &[&str]| {
        let c = vbox_cli::run_captured(cx, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        c.stderr.lines().filter(|l| l.contains(": warning: ")).for_each(|l| eprintln!("{l}"));
        if c.exit == 0 { Ok(()) } else { Err(said(&c.stderr)) }
    };
    if !known {
        run(&mut cx, &["registervm", &f.to_string_lossy()])?;
    }
    let vm = cx.vm(&uuid, vbox_cli::Site::machine("", "", 0)).map_err(|_| format!("{} was registered, but the engine has no machine for it", f.display()))?;
    let name = vm.engine.as_ref().and_then(|e| e["name"].as_str()).ok_or_else(|| format!("{}: the engine has no machine for it", f.display()))?.to_string();
    Ok(Made { machines: vec![name], notes: vec!["VBoxManage changes its settings, or the .vbox file with the machine unregistered".into()] })
}

/// The reason in an error text of several lines.
fn said(err: &str) -> String {
    let first = err.lines().map(str::trim).find(|l| !l.is_empty() && !l.contains(": warning: ")).unwrap_or("it gave no reason");
    first.trim_start_matches("VBoxManage: error: ").to_string()
}

fn names(oxy: &Oxy) -> Res<BTreeSet<String>> {
    Ok(oxy.list().map_err(|e| e.message)?.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

/// `program` in `dir`, its output shown as it comes, with the tools of this package first on its
/// PATH: it finds the products it knows there.
fn tool(program: &str, args: &[&str], dir: &Path, more: &[(&str, &str)], line: &mut dyn FnMut(&str)) -> Res<()> {
    let own = own_folder()?;
    let path = std::env::join_paths(std::iter::once(own).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).map_err(|e| e.to_string())?;
    let mut c = Command::new(program);
    c.args(args).current_dir(dir).env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped());
    for (k, v) in more {
        if std::env::var_os(k).is_none() {
            c.env(k, v);
        }
    }
    let mut child = c.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{program} is not installed: this file is its own language, so it has to run it"),
        _ => format!("{program}: {e}"),
    })?;
    for l in BufReader::new(child.stdout.take().expect("piped")).lines().map_while(Result::ok) {
        line(&l);
    }
    let st = child.wait().map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("`{program} {}` ended with {st}; what it said is above", args.join(" "))) }
}

fn vagrant(f: &Path) -> Res<Made> {
    let dir = f.parent().unwrap_or(Path::new("/"));
    let oxy = Oxy::default();
    let before = names(&oxy)?;
    let ids = || -> BTreeSet<String> {
        // `.vagrant/machines/NAME/PROVIDER/id` holds what the provider calls the machine.
        let list = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
        list(dir.join(".vagrant/machines")).into_iter().flat_map(list).filter_map(|p| std::fs::read_to_string(p.join("id")).ok()).map(|s| s.trim().to_string()).collect()
    };
    tool("vagrant", &["up", "--no-color"], dir, &[("VAGRANT_DEFAULT_PROVIDER", "virtualbox")], &mut |l| eprintln!("{l}"))?;
    let mut machines: Vec<String> = names(&oxy)?.difference(&before).cloned().collect();
    if machines.is_empty() {
        // It was up before: the machines are the ones it made then.
        let store = vbox_cli::store::Store::open().map_err(|e| format!("the settings store cannot be opened: {e}"))?;
        let mut cx = vbox_cli::Cx::new(store, oxy, Default::default(), "VBoxManage".into());
        machines = ids().iter().filter_map(|id| cx.vm(id, vbox_cli::Site::machine("", "", 0)).ok()?.engine?["name"].as_str().map(String::from)).collect();
    }
    Ok(Made { machines, notes: vec![format!("`vagrant` in {} goes on managing it, with VBoxManage of this package first on PATH", dir.display())] })
}

/// What a build may leave, the most complete description of a machine first.
fn rank(p: &Path) -> Option<usize> {
    let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
    ["vmx", "ova", "ovf", "qcow2", "vdi", "vhdx", "vmdk", "raw"].iter().position(|e| *e == ext)
}

fn packer(f: &Path) -> Res<Made> {
    let dir = f.parent().unwrap_or(Path::new("/"));
    let file = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut new: Vec<PathBuf> = Vec::new();
    tool("packer", &["init", &file], dir, &[], &mut |l| eprintln!("{l}"))?;
    // Its lines for programs: time, target, kind, then the data, with commas and line ends escaped.
    let plain = |t: &str| t.replace("%!(PACKER_COMMA)", ",").replace("\\n", " ").replace("\\r", "");
    tool("packer", &["build", "-machine-readable", &file], dir, &[], &mut |l| {
        let f: Vec<&str> = l.split(',').collect();
        match f.as_slice() {
            [_, _, "ui", _, said @ ..] => eprintln!("{}", plain(&said.join(","))),
            [_, _, "artifact", _, "file", _, path @ ..] => new.push(dir.join(plain(&path.join(",")))),
            _ => {}
        }
    })?;
    new.retain(|p| p.is_file() && rank(p).is_some());
    new.sort_by_key(|p| (rank(p), p.clone()));
    let built = new.first().ok_or_else(|| format!("the build of {file} left no machine or disk that can be opened"))?;
    eprintln!("built {}", built.display());
    if rank(built) == Some(0) {
        return vmx(built);
    }
    let mut args = vec!["create".to_string(), built.display().to_string()];
    if rank(built) > Some(2) {
        args.push("--copy".into());
    }
    let v = Oxy::default().run(&args.iter().map(String::as_str).collect::<Vec<_>>()).map_err(|e| e.message)?;
    let name = v["name"].as_str().ok_or("the engine did not name the machine")?.to_string();
    Ok(Made { machines: vec![name], notes: vec![format!("made from {}, which the build left", built.display())] })
}

/// The tools of this package, by the names they are called.
const TOOLS: [&str; 4] = ["VBoxManage", "vmrun", "ovftool", "vmware-vdiskmanager"];
/// Programs of others that call one of them.
const CALLERS: [&str; 2] = ["vagrant", "packer"];

const USAGE: &str = "usage: oxyc [--show] TOOL ARGUMENTS...
       oxyc [--show] run|create FILE

Runs other products' tools on the oxy engine: each call becomes `oxy` commands.

  VBoxManage, vmrun, ovftool, vmware-vdiskmanager
                 as the tool of that name, with its arguments and output
  vagrant, packer
                 the installed program, which then works with oxy
  run FILE       make the machine a .vmx, a .vbox, a Vagrantfile, a Packer template or a folder
                 with one describes, and start it
  create FILE    the same without starting it (Vagrant starts its machines itself)

  --show         print each `oxy` command on standard error as it runs";

fn own_folder() -> Res<PathBuf> {
    let me = std::env::current_exe().and_then(|e| e.canonicalize()).map_err(|e| format!("oxyc cannot find its folder: {e}"))?;
    let dir = me.parent().unwrap_or(Path::new("/"));
    [dir.join("../lib/oxy-compat"), dir.to_path_buf()].into_iter().find(|d| d.join(TOOLS[0]).is_file()).ok_or_else(|| "the tools of this package are missing beside oxyc".into())
}

/// This process becomes `program`; it comes back only when that fails.
fn become_program(program: &Path, args: &[String], path_first: Option<&Path>) -> String {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(program);
    c.args(args);
    if let Some(d) = path_first {
        let old = std::env::var_os("PATH").unwrap_or_default();
        let all = std::iter::once(d.to_path_buf()).chain(std::env::split_paths(&old));
        if let Ok(p) = std::env::join_paths(all) {
            c.env("PATH", p);
        }
        if std::env::var_os("VAGRANT_DEFAULT_PROVIDER").is_none() {
            c.env("VAGRANT_DEFAULT_PROVIDER", "virtualbox");
        }
    }
    let e = c.exec();
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("{} is not installed", program.display()),
        _ => format!("{}: {e}", program.display()),
    }
}

fn open_file(f: &str, start: bool) -> Res<()> {
    let k = kind(Path::new(f)).ok_or_else(|| format!("{f} is no machine file of another product; `oxy run` opens disks, discs and appliances"))?;
    eprintln!("{f} is {}", k.what());
    let made = k.import()?;
    let oxy = Oxy::default();
    let first = made.machines.first().ok_or_else(|| format!("{f} describes no machine"))?;
    let state = |m: &str| oxy.show(m).map(|v| v["state"].as_str().unwrap_or("").to_string()).map_err(|e| e.message);
    if start && state(first)? != "running" {
        oxy.start(first).map_err(|e| e.message)?;
    }
    for m in &made.machines {
        println!("{m} is {}", state(m)?);
    }
    for n in &made.notes {
        println!("{n}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|x| x == "--show") {
        a.remove(0);
        // SAFETY: no other thread runs yet.
        unsafe { std::env::set_var("OXYC_SHOW", "1") };
    }
    let Some((what, rest)) = a.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let tool = TOOLS.iter().find(|t| t.eq_ignore_ascii_case(what));
    let r = match what.as_str() {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        _ if tool.is_some() => own_folder().and_then(|d| Err(become_program(&d.join(tool.unwrap()), rest, None))),
        w if CALLERS.contains(&w) => own_folder().and_then(|d| Err(become_program(Path::new(w), rest, Some(&d)))),
        "run" | "create" if rest.len() == 1 => open_file(&rest[0], what == "run"),
        "run" | "create" => Err(format!("`oxyc {what}` takes one file; the machine's own file has its settings")),
        _ => Err(format!("oxyc knows no tool `{what}`; `oxyc --help` lists them")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("oxyc: {e}");
            ExitCode::FAILURE
        }
    }
}
