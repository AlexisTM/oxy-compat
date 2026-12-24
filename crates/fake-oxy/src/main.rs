// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Stands in for `oxy` in the tests: parses the command lines these tools send, writes each to
//! `$OXY_HOME/calls`, and answers from `$OXY_HOME/state.json`. Its guest is this computer: guest
//! programs and files are the test's own. A guest password holding `bad` or `wrong` is refused.
//! `OXY_SIM_NO_AGENT`, `OXY_SIM_START_WARNING` and `OXY_SIM_FAIL_START` do what they do in the
//! engine's simulated runtime; `$OXY_HOME/usb.json` lists the USB devices of the host.

mod disk;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub struct Fail {
    code: &'static str,
    exit: i32,
    message: String,
    fix: Option<&'static str>,
}

pub type Res<T> = Result<T, Fail>;

pub fn fail<T>(code: &'static str, message: impl Into<String>) -> Res<T> {
    let exit = match code {
        "usage" | "invalid_spec" => 2,
        "not_found" => 3,
        "conflict" | "exists" | "in_use" | "needs_stop" => 4,
        "host_not_ready" => 6,
        "guest_unreachable" => 7,
        "wrong_password" => 8,
        _ => 1,
    };
    Err(Fail { code, exit, message: message.into(), fix: None })
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        Fail { code: "io", exit: 1, message: e.to_string(), fix: None }
    }
}

const VALUES: &[&str] = &[
    "--adapter", "--backing", "--cipher", "--cwd", "--description", "--env", "--file", "--format", "--from-snapshot", "--key-id", "--kind", "--name",
    "--new-password-file", "--password-file", "--png", "--stream", "--subnet", "--text", "--timeout", "--user", "--variant", "-e", "-f", "-n", "-w",
];
const SWITCHES: &[&str] = &[
    "--directory", "--fixed", "--force", "--full", "--get", "--image-only", "--interactive", "--json", "--linked", "--memory", "--no-dhcp", "--no-wait", "--own-folder",
    "--parents", "--paused", "--print", "--public", "--recursive", "--scancode", "--transient", "--udp", "--wait", "--when-stopped", "-a", "-d", "-i", "-p", "-r", "-y",
];

#[derive(Default)]
struct Args {
    words: Vec<String>,
    flags: BTreeMap<String, Vec<String>>,
    /// What follows `--`, for `exec`.
    rest: Vec<String>,
}

impl Args {
    fn parse(all: &[String]) -> Res<Args> {
        let mut a = Args::default();
        let mut i = 0;
        while i < all.len() {
            let w = all[i].as_str();
            if w == "--" {
                a.rest = all[i + 1..].to_vec();
                break;
            }
            if VALUES.contains(&w) && !(w == "-f" && a.words.first().is_some_and(|c| c == "rm")) {
                i += 1;
                let Some(v) = all.get(i) else { return fail("usage", format!("`{w}` needs a value")) };
                a.flags.entry(w.into()).or_default().push(v.clone());
            } else if SWITCHES.contains(&w) || w == "-f" {
                a.flags.entry(w.into()).or_default();
            } else if w.len() > 1 && w.starts_with('-') && w.parse::<i64>().is_err() {
                return fail("usage", format!("unknown option `{w}` for `oxy {}`", a.words.join(" ")));
            } else {
                a.words.push(w.to_string());
            }
            i += 1;
        }
        if a.words.first().is_some_and(|c| c != "exec") {
            a.words.append(&mut a.rest);
        }
        Ok(a)
    }
    fn has(&self, f: &str) -> bool {
        self.flags.contains_key(f)
    }
    fn get(&self, f: &str) -> Option<&str> {
        self.flags.get(f).and_then(|v| v.last()).map(String::as_str)
    }
    fn word(&self, i: usize, what: &str) -> Res<&str> {
        self.words.get(i).map_or_else(|| fail("usage", format!("missing {what}")), |w| Ok(w.as_str()))
    }
}

pub fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub fn bytes(s: &str) -> Option<u64> {
    let at = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n: u64 = s[..at].parse().ok()?;
    let shift = match &s[at..] {
        "" | "B" => 0,
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        _ => return None,
    };
    Some(n << shift)
}

fn is_size(key: &str) -> bool {
    matches!(key, "memory" | "display.memory" | "balloon.target") || key.ends_with(".bps")
}

fn size_text(n: u64) -> String {
    let (n, u) = [(40, "T"), (30, "G"), (20, "M"), (10, "K")].iter().find(|(s, _)| n > 0 && n.is_multiple_of(1 << s)).map_or((n, "B"), |(s, u)| (n >> s, *u));
    format!("{n}{u}")
}

fn put(spec: &mut Value, key: &str, v: Value) {
    let mut at = spec;
    let mut parts = key.split('.').peekable();
    while let Some(p) = parts.next() {
        let Some(o) = at.as_object_mut() else { return };
        if parts.peek().is_none() {
            if v.is_null() {
                o.remove(p);
            } else {
                o.insert(p.into(), v);
            }
            return;
        }
        at = o.entry(p.to_string()).or_insert_with(|| json!({}));
    }
}

fn at<'a>(spec: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(spec, |v, p| v.get(p))
}

fn text(spec: &Value, key: &str) -> String {
    at(spec, key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn leaves(prefix: &str, v: &Value, out: &mut Vec<(String, Value)>) {
    match v {
        Value::Object(o) => o.iter().for_each(|(k, x)| leaves(&if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") }, x, out)),
        x => out.push((prefix.to_string(), x.clone())),
    }
}

fn runs_agent(os: &str) -> bool {
    !(os.starts_with("windows") || os.starts_with("freebsd") || os.starts_with("linux-2") || matches!(os, "dos" | "ms-dos" | "old-pc" | "other"))
}

/// The settings with the defaults the tools read.
fn full(spec: &Value) -> Value {
    let mut s = spec.clone();
    let os = text(&s, "os");
    let mut dflt = |k: &str, v: Value| {
        if at(&s, k).is_none() {
            put(&mut s, k, v);
        }
    };
    dflt("agent.enabled", runs_agent(&os).into());
    dflt("boot.secure", false.into());
    let count = at(spec, "cpu.count").and_then(Value::as_u64).unwrap_or(2);
    let max = at(spec, "cpu.max").and_then(Value::as_u64).unwrap_or(count);
    dflt("cpu.count", count.into());
    dflt("cpu.max", max.into());
    if max > count {
        (0..max).for_each(|n| dflt(&format!("cpu.{n}.online"), (n < count).into()));
    }
    s
}

struct Home {
    dir: PathBuf,
    state: Value,
}

impl Home {
    fn machine(&self, name: &str) -> Res<usize> {
        let ms = self.state["machines"].as_array().expect("machines");
        ms.iter().position(|m| m["name"] == name || m["uuid"] == name).map_or_else(|| fail("not_found", format!("no machine named `{name}`")), Ok)
    }
    fn m(&mut self, i: usize) -> &mut Value {
        &mut self.state["machines"][i]
    }
    fn net(&self, name: &str) -> Res<usize> {
        let ns = self.state["networks"].as_array().expect("networks");
        ns.iter().position(|n| n["name"] == name).map_or_else(|| fail("not_found", format!("no network named `{name}`")), Ok)
    }

    fn show(&self, i: usize) -> Value {
        let m = &self.state["machines"][i];
        let spec = full(&m["spec"]);
        let os = text(&spec, "os");
        let up = m["state"] == "running";
        let agent = up && runs_agent(&os) && std::env::var_os("OXY_SIM_NO_AGENT").is_none();
        let disks: Vec<Value> = spec["disk"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(n, d)| json!({"index": n.parse::<u64>().unwrap_or(0), "kind": d["kind"], "bus": d["bus"], "file": d["file"], "encrypted": d["file"].as_str().is_some_and(disk::sealed)}))
            .collect();
        json!({
            "name": m["name"], "uuid": m["uuid"], "state": m["state"], "os": os, "cpus": spec["cpu"]["count"], "disks": disks,
            "agent": if agent { json!("fake") } else { Value::Null }, "agent_capable": runs_agent(&os),
            "ips": if up { json!([ADDRESS]) } else { json!([]) }, "uefi_store": Value::Null, "spec": spec,
        })
    }

    fn state_to(&mut self, i: usize, to: &str) {
        let m = self.m(i);
        let line = json!({"stream": "host", "line": {"time": "2026-01-01T00:00:00Z", "level": "info", "component": "manager",
            "message": format!("state {} to {to}", m["state"].as_str().unwrap_or_default())}});
        m["log"].as_array_mut().expect("log").push(line);
        m["state"] = to.into();
    }

    fn apply(&mut self, file: &str) -> Res<Value> {
        let t: toml::Table = std::fs::read_to_string(file)?.parse().or_else(|e| fail("invalid_spec", format!("{file}: {e}")))?;
        let mut spec = serde_json::to_value(t).expect("a table is JSON");
        let mut all = Vec::new();
        leaves("", &spec, &mut all);
        for (k, v) in all.iter().filter(|(k, _)| is_size(k)) {
            let Some(n) = v.as_str().and_then(bytes) else { return fail("invalid_spec", format!("{k}: {v} is no size")) };
            put(&mut spec, k, n.into());
        }
        let (name, id) = (text(&spec, "name"), text(&spec, "uuid"));
        let known = if id.is_empty() { self.machine(&name) } else { self.machine(&id) };
        let action = match known {
            Ok(i) => {
                self.m(i)["spec"] = spec;
                "updated"
            }
            Err(_) => {
                let id = if id.is_empty() { uuid() } else { id };
                let m = json!({"name": name, "uuid": id, "state": "stopped", "spec": spec, "props": {}, "snapshots": [], "current": null, "log": [], "clip": ""});
                self.state["machines"].as_array_mut().expect("machines").push(m);
                "created"
            }
        };
        Ok(json!({"name": name, "action": action}))
    }

    fn set(&mut self, i: usize, pairs: &[String]) -> Res<Value> {
        for p in pairs {
            let Some((k, v)) = p.split_once('=') else { return fail("usage", format!("`{p}` is no key=value")) };
            if !["agent", "autostart", "balloon", "boot", "camera", "cpu", "description", "disk", "display", "net", "usb"].contains(&k.split('.').next().unwrap_or(k)) {
                return fail("invalid_spec", format!("unknown key `{k}`"));
            }
            let v = match v {
                "" => Value::Null,
                "true" | "false" => (v == "true").into(),
                v if is_size(k) => bytes(v).map_or(Value::Null, Value::from),
                v => v.parse::<i64>().map_or_else(|_| v.into(), Value::from),
            };
            let m = self.m(i);
            if k.starts_with("cpu.") && k.ends_with(".online") {
                let mut s = full(&m["spec"]);
                put(&mut s, k, v);
                let cpus = s["cpu"].as_object().into_iter().flatten().filter(|(_, c)| c["online"] == true).count();
                m["spec"]["cpu"] = s["cpu"].clone();
                m["spec"]["cpu"]["count"] = cpus.into();
            } else {
                put(&mut m["spec"], k, v);
            }
        }
        Ok(json!({"name": self.m(i)["name"], "kind": "change"}))
    }

    fn get(&self, i: usize, prefix: &str) -> String {
        let spec = full(&self.state["machines"][i]["spec"]);
        let mut all = Vec::new();
        leaves("", &spec, &mut all);
        let shown = |k: &str, v: &Value| match v {
            Value::Number(n) if is_size(k) => size_text(n.as_u64().unwrap_or(0)),
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        if let Some((k, v)) = all.iter().find(|(k, _)| k == prefix) {
            return shown(k, v);
        }
        all.iter().filter(|(k, _)| prefix.is_empty() || k.starts_with(&format!("{prefix}."))).map(|(k, v)| format!("{k}={}\n", shown(k, v))).collect()
    }

    fn start(&mut self, i: usize) -> Res<Value> {
        if self.m(i)["state"] == "running" {
            return fail("conflict", "it runs already");
        }
        if let Some(why) = std::env::var("OXY_SIM_FAIL_START").ok().filter(|w| !w.is_empty()) {
            let fix = why.contains("/dev/kvm").then_some("sudo oxy setup kvm");
            let (code, exit) = if fix.is_some() { ("host_not_ready", 6) } else { ("runtime", 1) };
            return Err(Fail { code, exit, message: why, fix });
        }
        self.state_to(i, "starting");
        self.state_to(i, "running");
        let mut v = self.show(i);
        v["warnings"] = std::env::var("OXY_SIM_START_WARNING").map_or_else(|_| json!([]), |w| json!([w]));
        Ok(v)
    }

    /// Snapshots as the tree of `oxy snapshot ls`.
    fn tree(&self, i: usize) -> Value {
        let m = &self.state["machines"][i];
        fn below(all: &[Value], parent: &Value, current: &Value) -> Vec<Value> {
            let of = |s: &&Value| &s["parent"] == parent;
            all.iter()
                .filter(of)
                .map(|s| {
                    let mut s = s.clone();
                    s["children"] = below(all, &s["id"], current).into();
                    s["current"] = (&s["id"] == current).into();
                    s.as_object_mut().expect("a snapshot").remove("spec");
                    s
                })
                .collect()
        }
        below(m["snapshots"].as_array().expect("snapshots"), &Value::Null, &m["current"]).into()
    }

    fn snapshot(&mut self, i: usize, a: &Args) -> Res<Value> {
        let find = |m: &Value, n: &str| m["snapshots"].as_array().into_iter().flatten().position(|s| s["name"] == n || s["id"] == n).map_or_else(|| fail("not_found", format!("no snapshot `{n}`")), Ok);
        let sub = a.word(1, "MACHINE")?;
        match sub {
            "ls" => return Ok(self.tree(i)),
            "edit" => {
                let m = self.m(i);
                let s = find(m, a.word(3, "SNAPSHOT")?)?;
                for (f, k) in [("--name", "name"), ("--description", "description")] {
                    if let Some(v) = a.get(f) {
                        m["snapshots"][s][k] = v.into();
                    }
                }
            }
            "rm" => {
                let m = self.m(i);
                let s = find(m, a.word(3, "SNAPSHOT")?)?;
                let gone = m["snapshots"].as_array_mut().expect("snapshots").remove(s);
                for c in m["snapshots"].as_array_mut().expect("snapshots").iter_mut().filter(|c| c["parent"] == gone["id"]) {
                    c["parent"] = gone["parent"].clone();
                }
                if m["current"] == gone["id"] {
                    m["current"] = gone["parent"].clone();
                }
            }
            _ => {
                let m = self.m(i);
                let s = json!({"id": uuid(), "name": a.word(2, "NAME")?, "description": a.get("--description").unwrap_or(""), "parent": m["current"],
                    "created": "2026-01-01T00:00:00Z", "memory": a.has("--memory"), "spec": m["spec"], "current": true});
                m["current"] = s["id"].clone();
                m["snapshots"].as_array_mut().expect("snapshots").push(s.clone());
                return Ok(s);
            }
        }
        Ok(json!({}))
    }

    fn rollback(&mut self, i: usize, name: &str) -> Res<Value> {
        let m = self.m(i);
        let Some(s) = m["snapshots"].as_array().into_iter().flatten().find(|s| s["name"] == name).cloned() else { return fail("not_found", format!("no snapshot `{name}`")) };
        m["spec"] = s["spec"].clone();
        m["current"] = s["id"].clone();
        self.state_to(i, if s["memory"] == true { "saved" } else { "stopped" });
        Ok(json!({}))
    }

    fn clone(&mut self, i: usize, name: &str) -> Res<Value> {
        if self.machine(name).is_ok() {
            return fail("exists", format!("a machine named `{name}` exists"));
        }
        let mut m = self.m(i).clone();
        m["name"] = name.into();
        m["uuid"] = uuid().into();
        m["spec"]["name"] = name.into();
        m["state"] = "stopped".into();
        m["snapshots"] = json!([]);
        m["current"] = Value::Null;
        let dir = self.dir.join("machines").join(name).join("disks");
        std::fs::create_dir_all(&dir)?;
        for (n, d) in m["spec"]["disk"].as_object_mut().into_iter().flatten().filter(|(_, d)| d["kind"] == "disk") {
            let from = PathBuf::from(d["file"].as_str().unwrap_or_default());
            let to = dir.join(format!("disk{n}.{}", from.extension().unwrap_or_default().to_string_lossy()));
            std::fs::copy(&from, &to)?;
            d["file"] = to.display().to_string().into();
        }
        self.state["machines"].as_array_mut().expect("machines").push(m);
        Ok(json!({"name": name}))
    }

    fn network(&mut self, a: &Args) -> Res<Value> {
        match a.word(1, "COMMAND")? {
            "ls" => Ok(self.state["networks"].clone()),
            "create" => {
                let name = a.word(2, "NAME")?;
                if self.net(name).is_ok() {
                    return fail("exists", format!("a network named `{name}` exists"));
                }
                let n = json!({"name": name, "type": a.get("--kind").unwrap_or("private"), "subnet": a.get("--subnet").unwrap_or("10.121.0.0/24"), "dhcp": !a.has("--no-dhcp"), "forwards": []});
                self.state["networks"].as_array_mut().expect("networks").push(n.clone());
                Ok(n)
            }
            "show" => Ok(self.state["networks"][self.net(a.word(2, "NETWORK")?)?].clone()),
            "rm" => {
                let name = a.word(2, "NETWORK")?.to_string();
                let i = self.net(&name)?;
                let user = |m: &Value| m["spec"]["net"].as_object().into_iter().flatten().any(|(_, n)| n["network"] == name.as_str());
                if let Some(m) = self.state["machines"].as_array().into_iter().flatten().find(|m| user(m)) {
                    return fail("in_use", format!("network `{name}` is used by {}", m["name"].as_str().unwrap_or_default()));
                }
                self.state["networks"].as_array_mut().expect("networks").remove(i);
                Ok(json!({}))
            }
            "forward" => {
                let rm = a.word(2, "NETWORK")? == "rm";
                let at = usize::from(rm) + 2;
                let i = self.net(a.word(at, "NETWORK")?)?;
                let port = a.word(at + 1, "HOST")?.to_string();
                let fs = self.state["networks"][i]["forwards"].as_array_mut().expect("forwards");
                if rm {
                    fs.retain(|f| f["host"] != port.as_str());
                } else {
                    fs.push(json!({"host": port, "to": a.word(at + 2, "TARGET")?, "udp": a.has("--udp"), "public": a.has("--public")}));
                }
                Ok(json!({}))
            }
            other => fail("usage", format!("unknown command `{other}` for `oxy net`")),
        }
    }
}

const ADDRESS: &str = "10.120.7.15";
const FACTS: [(&str, &str); 3] = [("guest/net/0/ipv4", ADDRESS), ("guest/net/0/mac", "08:00:27:00:00:01"), ("guest/net/count", "1")];

fn check_login(a: &Args) -> Res<()> {
    let pw = a.get("--password-file").map(std::fs::read_to_string).transpose()?.unwrap_or_default();
    if pw.contains("bad") || pw.contains("wrong") { fail("wrong_password", "the guest refused the login") } else { Ok(()) }
}

/// Copies a tree and counts the links that lead out of it, which are left behind.
fn copy(from: &Path, to: &Path, top: &Path) -> std::io::Result<u64> {
    let md = std::fs::symlink_metadata(from)?;
    if md.is_symlink() && !from.canonicalize()?.starts_with(top) {
        return Ok(1);
    }
    if !md.is_dir() {
        return std::fs::copy(from, to).map(|_| 0);
    }
    std::fs::create_dir_all(to)?;
    std::fs::read_dir(from)?.flatten().try_fold(0, |n, e| Ok(n + copy(&e.path(), &to.join(e.file_name()), top)?))
}

fn guest(a: &Args) -> Res<Value> {
    check_login(a)?;
    let path = a.words.get(3).map(PathBuf::from).unwrap_or_default();
    let kind = |p: &Path| if p.is_dir() { "directory" } else { "file" };
    if matches!(a.word(1, "COMMAND")?, "rm" | "stat" | "ls" | "mv") && !path.exists() {
        return fail("not_found", format!("{} does not exist in the guest", path.display()));
    }
    match a.words[1].as_str() {
        "mkdir" => std::fs::create_dir_all(&path)?,
        "rm" if a.has("-r") => std::fs::remove_dir_all(&path)?,
        "rm" => std::fs::remove_file(&path)?,
        "mv" => std::fs::rename(&path, a.word(4, "TO")?)?,
        "mktemp" => {
            let p = std::env::temp_dir().join(format!("fake-{}", uuid()));
            std::fs::write(&p, "")?;
            return Ok(json!({"path": p}));
        }
        "stat" => return Ok(json!({"path": path, "type": kind(&path), "size": std::fs::metadata(&path)?.len()})),
        "ls" => return Ok(std::fs::read_dir(&path)?.flatten().map(|e| json!({"path": e.path(), "type": kind(&e.path())})).collect()),
        "ps" => return Ok(json!([{"pid": 1, "uid": 0, "name": "init", "command": "/sbin/init"}])),
        "sessions" => return Ok(json!([{"id": 1, "user": "u", "session": "fake", "processes": 1}])),
        "kill" => {}
        other => return fail("usage", format!("unknown command `{other}` for `oxy guest`")),
    }
    Ok(json!({}))
}

enum Out {
    Json(Value),
    Text(String),
    Exit(i32),
}

fn run(h: &mut Home, a: &Args, json_out: bool) -> Res<Out> {
    let cmd = a.word(0, "COMMAND")?.to_string();
    // The machine is the first word, or the second of a command with a verb of its own.
    let verb = matches!(cmd.as_str(), "guest" | "prop" | "usb" | "agent" | "tools" | "uefi") || cmd == "snapshot" && matches!(a.words.get(1).map(String::as_str), Some("ls" | "rm" | "edit"));
    let by_name = matches!(cmd.as_str(), "ls" | "apply" | "net" | "disk" | "cp" | "top") || cmd == "usb" && a.words.get(1).is_some_and(|w| w == "ls");
    let i = if by_name { 0 } else { h.machine(a.word(if verb { 2 } else { 1 }, "MACHINE")?)? };
    let up = !by_name && h.m(i)["state"] == "running";
    let needs_guest = matches!(cmd.as_str(), "type" | "key" | "screen" | "clip" | "exec" | "guest" | "pause" | "save" | "reset" | "restart" | "ip");
    if needs_guest && !up {
        return fail("conflict", format!("`{}` is not running", a.words[if verb { 2 } else { 1 }]));
    }
    Ok(Out::Json(match cmd.as_str() {
        "ls" => (0..h.state["machines"].as_array().expect("machines").len()).map(|i| h.show(i)).collect(),
        "show" => h.show(i),
        "apply" => h.apply(a.get("-f").unwrap_or_default())?,
        "set" => h.set(i, &a.words[2..])?,
        "get" => return Ok(Out::Text(h.get(i, a.words.get(2).map_or("", String::as_str)))),
        "start" => h.start(i)?,
        "stop" if h.m(i)["state"] == "stopped" => return fail("conflict", "it is not running"),
        "stop" => {
            h.state_to(i, "stopped");
            h.show(i)
        }
        "reset" | "restart" | "key" | "type" => {
            if cmd == "type" {
                a.word(2, "TEXT")?;
            }
            h.show(i)
        }
        "pause" | "resume" | "save" => {
            h.state_to(i, match cmd.as_str() { "pause" => "paused", "save" => "saved", _ => "running" });
            h.show(i)
        }
        "rm" => {
            h.state["machines"].as_array_mut().expect("machines").remove(i);
            json!({})
        }
        "clone" => h.clone(i, a.word(2, "NAME")?)?,
        "snapshot" => h.snapshot(i, a)?,
        "rollback" => h.rollback(i, a.word(2, "NAME")?)?,
        "net" => h.network(a)?,
        "disk" => {
            let home = &h.state;
            let whole = |w: &[String]| w.len() == if w[0] == "resize" { 3 } else { 2 };
            if matches!(a.words.get(1).map(String::as_str), Some("resize" | "compact")) && whole(&a.words[1..]) {
                let used = |m: &&Value| m["spec"]["disk"].as_object().into_iter().flatten().any(|(_, d)| d["file"] == a.words[2].as_str());
                if let Some(m) = home["machines"].as_array().into_iter().flatten().find(used) {
                    return fail("in_use", format!("{} is read by `{}`", a.words[2], m["name"].as_str().unwrap_or_default()));
                }
            }
            disk::run(&a.words[1..], &|f| a.get(f), &|f| a.has(f), &|name, index| {
                let m = h_machine(home, name)?;
                Some(PathBuf::from(home["machines"][m]["spec"]["disk"][index]["file"].as_str()?))
            })?
        }
        "ip" => json!({"ips": [ADDRESS]}),
        "logs" => h.m(i)["log"].clone(),
        "top" => json!([{"name": "m", "stats": {"cpu_percent": 1.5, "rss": 1048576}}]),
        "screen" => {
            if let Some(p) = a.get("--png") {
                std::fs::write(p, b"\x89PNG\r\n\x1a\n")?;
            } else if !json_out && std::env::var_os("OXY_SIM_NO_VIEWER").is_some() {
                return fail("host_not_ready", "neither the oxy screen window nor a VNC viewer is installed");
            }
            json!({})
        }
        "clip" => {
            let new = match a.get("--text") {
                Some(t) => Some(t.to_string()),
                None if a.has("--get") => None,
                None => {
                    let mut t = String::new();
                    std::io::stdin().read_to_string(&mut t)?;
                    Some(t)
                }
            };
            if let Some(t) = new {
                h.m(i)["clip"] = t.into();
            }
            json!({"text": h.m(i)["clip"]})
        }
        "usb" => match a.words[1].as_str() {
            "ls" => std::fs::read(h.dir.join("usb.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!([])),
            _ => json!({}),
        },
        "tools" => {
            let spec = &h.m(i)["spec"];
            let drive = spec["disk"].as_object().into_iter().flatten().any(|(_, d)| d["kind"] == "cdrom");
            if !text(spec, "os").starts_with("windows") || !drive {
                return fail("conflict", "no Windows guest with an optical drive");
            }
            json!({"kind": "guest-tools"})
        }
        "agent" | "share" | "unshare" => json!({}),
        "prop" => {
            let up_facts = |k: &str| FACTS.iter().find(|(f, _)| up && *f == k).map(|(_, v)| json!(v));
            let m = h.m(i);
            let key = a.words.get(3).cloned().unwrap_or_default();
            match a.words[1].as_str() {
                "set" => m["props"][&key] = a.word(4, "VALUE")?.into(),
                "rm" => {
                    m["props"].as_object_mut().expect("props").remove(&key);
                }
                "get" => match m["props"].get(&key).cloned().or_else(|| up_facts(&key)) {
                    Some(v) => return Ok(Out::Json(json!({"key": key, "value": v}))),
                    None => return fail("not_found", format!("no value `{key}`")),
                },
                _ => {
                    let stored = m["props"].as_object().cloned().unwrap_or_default();
                    let facts: Map<String, Value> = FACTS.iter().filter(|_| up).map(|(k, v)| (k.to_string(), json!(v))).collect();
                    return Ok(Out::Json(stored.into_iter().chain(facts).map(|(k, v)| json!({"key": k, "value": v})).collect()));
                }
            }
            json!({})
        }
        "guest" => guest(a)?,
        "cp" => {
            check_login(a)?;
            let local = |s: &str| match s.split_once(':') {
                Some((m, p)) if !m.contains('/') => PathBuf::from(p),
                _ => PathBuf::from(s),
            };
            let (from, to) = (local(a.word(1, "FROM")?), local(a.word(2, "TO")?));
            json!({"links_left_out": copy(&from, &to, &from.canonicalize()?)?})
        }
        "exec" => {
            check_login(a)?;
            let Some((p, args)) = a.rest.split_first() else { return fail("usage", "missing COMMAND") };
            return Ok(Out::Exit(std::process::Command::new(p).args(args).status()?.code().unwrap_or(1)));
        }
        other => return fail("usage", format!("unknown command `{other}`")),
    }))
}

fn h_machine(state: &Value, name: &str) -> Option<usize> {
    state["machines"].as_array()?.iter().position(|m| m["name"] == name || m["uuid"] == name)
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(std::env::var_os("OXY_HOME").expect("the fake keeps its state in OXY_HOME"));
    std::fs::create_dir_all(&dir).expect("OXY_HOME");
    let lock = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("calls")).expect("calls");
    // SAFETY: the descriptor is open until `lock` is dropped at the end.
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) };
    let before = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let json_out = words[..before].iter().any(|w| w == "--json") || std::env::var("OXY_OUTPUT").is_ok_and(|v| v == "json");
    let call: Vec<&String> = words.iter().enumerate().filter(|(i, w)| *i > before || *w != "--json").map(|x| x.1).collect();
    writeln!(&lock, "{}", serde_json::to_string(&call).expect("words")).expect("calls");

    let file = dir.join("state.json");
    let state = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({"machines": [], "networks": []}));
    let mut h = Home { dir, state };
    let r = Args::parse(&words).and_then(|a| run(&mut h, &a, json_out));
    std::fs::write(&file, h.state.to_string()).expect("state.json");
    match r {
        Ok(Out::Json(v)) => println!("{v:#}"),
        Ok(Out::Text(t)) => println!("{}", t.trim_end()),
        Ok(Out::Exit(c)) => std::process::exit(c),
        Err(e) => {
            if json_out {
                eprintln!("{{\"error\":{},\"api\":\"oxy/v1\"}}", json!({"code": e.code, "message": e.message, "hint": null, "details": [], "fix_command": e.fix}));
            } else {
                eprintln!("oxy: error: {}", e.message);
            }
            std::process::exit(e.exit);
        }
    }
}
