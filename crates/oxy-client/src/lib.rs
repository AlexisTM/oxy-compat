// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Drives the oxy engine as a separate program: `oxy` child processes
//! with JSON output. Results are the engine's JSON objects; failures carry
//! the engine's error code.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// The error codes `oxy` answers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Failed,
    ChecksumMismatch,
    BadSignature,
    DownloadFailed,
    NoSpace,
    Storage,
    Runtime,
    Io,
    Usage,
    InvalidSpec,
    Ambiguous,
    NotFound,
    Exists,
    Conflict,
    NeedsStop,
    InUse,
    PortInUse,
    Template,
    Interrupted,
    Timeout,
    HostNotReady,
    GuestUnreachable,
    PermissionDenied,
    WrongPassword,
    UnsafeHome,
    /// A code this client does not know yet, or the program could not run.
    Other,
}

impl Code {
    pub fn parse(s: &str) -> Code {
        use Code::*;
        match s {
            "failed" => Failed,
            "checksum_mismatch" => ChecksumMismatch,
            "bad_signature" => BadSignature,
            "download_failed" => DownloadFailed,
            "no_space" => NoSpace,
            "storage" => Storage,
            "runtime" => Runtime,
            "io" => Io,
            "usage" => Usage,
            "invalid_spec" => InvalidSpec,
            "ambiguous" => Ambiguous,
            "not_found" => NotFound,
            "exists" => Exists,
            "conflict" => Conflict,
            "needs_stop" => NeedsStop,
            "in_use" => InUse,
            "port_in_use" => PortInUse,
            "template" => Template,
            "interrupted" => Interrupted,
            "timeout" => Timeout,
            "host_not_ready" => HostNotReady,
            "guest_unreachable" => GuestUnreachable,
            "permission_denied" => PermissionDenied,
            "wrong_password" => WrongPassword,
            "unsafe_home" => UnsafeHome,
            _ => Other,
        }
    }

    pub fn as_str(self) -> &'static str {
        use Code::*;
        match self {
            Failed => "failed",
            ChecksumMismatch => "checksum_mismatch",
            BadSignature => "bad_signature",
            DownloadFailed => "download_failed",
            NoSpace => "no_space",
            Storage => "storage",
            Runtime => "runtime",
            Io => "io",
            Usage => "usage",
            InvalidSpec => "invalid_spec",
            Ambiguous => "ambiguous",
            NotFound => "not_found",
            Exists => "exists",
            Conflict => "conflict",
            NeedsStop => "needs_stop",
            InUse => "in_use",
            PortInUse => "port_in_use",
            Template => "template",
            Interrupted => "interrupted",
            Timeout => "timeout",
            HostNotReady => "host_not_ready",
            GuestUnreachable => "guest_unreachable",
            PermissionDenied => "permission_denied",
            WrongPassword => "wrong_password",
            UnsafeHome => "unsafe_home",
            Other => "other",
        }
    }
}

/// One problem of a refused change.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub key: Option<String>,
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub code: Code,
    pub message: String,
    pub hint: Option<String>,
    /// The one command line the engine says solves the problem.
    pub fix_command: Option<String>,
    pub details: Vec<Detail>,
    pub exit: i32,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Error {
        Error { code, message: message.into(), hint: None, fix_command: None, details: Vec::new(), exit: 1 }
    }

    fn from_json(v: &Value, exit: i32) -> Error {
        let e = v.get("error").unwrap_or(v);
        let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
        let details = e
            .get("details")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|d| Detail {
                        key: d.get("key").and_then(Value::as_str).map(str::to_string),
                        code: d.get("code").and_then(Value::as_str).unwrap_or("").to_string(),
                        message: d.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Error {
            code: Code::parse(&s("code").unwrap_or_default()),
            message: s("message").unwrap_or_else(|| "the engine failed".into()),
            hint: s("hint").filter(|h| !h.trim().is_empty()),
            fix_command: s("fix_command").filter(|c| !c.trim().is_empty()),
            details,
            exit,
        }
    }

    /// What to show a person under the message: the command that solves it, else the hint.
    pub fn advice(&self) -> Option<String> {
        match (&self.fix_command, &self.hint) {
            (Some(c), _) => Some(format!("run: {c}")),
            (None, Some(h)) => Some(format!("hint: {h}")),
            (None, None) => None,
        }
    }

    pub fn is(&self, code: Code) -> bool {
        self.code == code
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Output of a guest program run through the agent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExecResult {
    pub exit_code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// How to reach the engine.
#[derive(Clone, Debug)]
pub struct Oxy {
    bin: PathBuf,
    env: Vec<(String, String)>,
}

/// The `oxy` binary: `OXY_BIN`, else `oxy` next to this program, else `oxy` on `PATH`.
pub fn find_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("OXY_BIN") {
        return PathBuf::from(p);
    }
    if let Ok(me) = std::env::current_exe()
        && let Some(dir) = me.parent()
    {
        let p = dir.join("oxy");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("oxy")
}

/// An argument as a shell would need it written.
fn shown(a: &str) -> String {
    let plain = !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain { a.to_string() } else { format!("'{}'", a.replace('\'', r"'\''")) }
}

impl Default for Oxy {
    fn default() -> Self {
        Oxy::new(find_binary())
    }
}

impl Oxy {
    pub fn new(bin: impl Into<PathBuf>) -> Oxy {
        Oxy { bin: bin.into(), env: Vec::new() }
    }

    /// Extra environment for every child (tests set `OXY_HOME`, `OXY_TEST`).
    pub fn with_env(mut self, k: &str, v: &str) -> Oxy {
        self.env.push((k.to_string(), v.to_string()));
        self
    }

    pub fn binary(&self) -> &Path {
        &self.bin
    }

    /// `oxy ARGS` with its output for people.
    fn plain(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.bin);
        c.args(args).env("NO_COLOR", "1").env_remove("OXY_OUTPUT");
        for (k, v) in &self.env {
            c.env(k, v);
        }
        c
    }

    /// JSON is asked for in the environment: after `--` a flag would be text.
    fn command(&self, args: &[&str]) -> Command {
        let mut c = self.plain(args);
        c.env("OXY_OUTPUT", "json");
        c
    }

    fn cannot_run(&self, e: std::io::Error) -> Error {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Error::new(Code::HostNotReady, format!("cannot run {}: {e}", self.bin.display()));
        }
        let what = if self.bin.components().count() > 1 { format!("{} does not exist", self.bin.display()) } else { "oxy was not found on PATH".into() };
        let mut e = Error::new(Code::HostNotReady, format!("{what}: this tool runs machines with the program oxy, which is installed separately"));
        e.hint = Some("put oxy on PATH or beside this program, or name it with OXY_BIN".into());
        e
    }

    /// Runs `oxy ARGS -- TEXT`: words of a user, which may begin with a dash.
    pub fn run_text(&self, args: &[&str], text: &[&str]) -> Result<Value> {
        self.run(&[args, &["--"], text].concat())
    }

    /// Runs `oxy ARGS` and returns the object it printed.
    pub fn run(&self, args: &[&str]) -> Result<Value> {
        self.run_input(args, None)
    }

    /// As [`run`](Self::run) with `stdin` fed to the child.
    pub fn run_input(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<Value> {
        let (exit, out, err) = self.raw(args, stdin)?;
        if exit == 0 {
            if out.iter().all(u8::is_ascii_whitespace) {
                return Ok(Value::Null);
            }
            return serde_json::from_slice(&out)
                .map_err(|e| Error::new(Code::Other, format!("unreadable reply from oxy: {e}")));
        }
        Err(parse_error(&err, exit))
    }

    /// Exit code, stdout and stderr of `oxy ARGS` with JSON output.
    pub fn raw(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<(i32, Vec<u8>, Vec<u8>)> {
        if std::env::var_os("OXYC_SHOW").is_some() {
            eprintln!("oxy {}", args.iter().map(|a| shown(a)).collect::<Vec<_>>().join(" "));
        }
        let mut c = self.command(args);
        c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| self.cannot_run(e))?;
        if let Some(data) = stdin
            && let Some(mut w) = child.stdin.take()
        {
            let data = data.to_vec();
            std::thread::spawn(move || {
                let _ = w.write_all(&data);
            });
        }
        let o = child.wait_with_output().map_err(|e| Error::new(Code::Io, e.to_string()))?;
        Ok((o.status.code().unwrap_or(1), o.stdout, o.stderr))
    }

    // Typed helpers over the commands the compatibility tools use.

    pub fn list(&self) -> Result<Vec<Value>> {
        Ok(self.run(&["ls", "-a"])?.as_array().cloned().unwrap_or_default())
    }

    pub fn show(&self, machine: &str) -> Result<Value> {
        self.run(&["show", machine, "--full"])
    }

    /// `oxy disk VERB`, with `size` for `resize`. The engine changes a file that a machine uses
    /// only when it is named as that machine's disk.
    pub fn change_disk(&self, verb: &str, file: &Path, size: Option<&str>) -> Result<Value> {
        let path = file.to_string_lossy();
        let on_file: Vec<&str> = [Some("disk"), Some(verb), Some(&path), size].into_iter().flatten().collect();
        let refused = match self.run(&on_file) {
            Err(e) if e.is(Code::InUse) => e,
            r => return r,
        };
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let of = |m: &Value| {
            let disks = m.get("disks")?.as_array()?;
            let d = disks.iter().find(|d| d.get("file").and_then(Value::as_str).is_some_and(|f| real(Path::new(f)) == real(file)))?;
            Some((m.get("name")?.as_str()?.to_string(), d.get("index")?.as_u64()?.to_string()))
        };
        let Some((name, index)) = self.list()?.iter().find_map(of) else { return Err(refused) };
        let image_only = size.map(|_| "--image-only");
        let on_machine: Vec<&str> = [Some("disk"), Some(verb), Some(&name), size, Some(&index), image_only].into_iter().flatten().collect();
        self.run(&on_machine)
    }

    /// `oxy disk convert` of a disk of an appliance, which may take data from nowhere but the
    /// appliance's own `folder`: anything else would put a file of this computer into the guest.
    pub fn convert_package_disk(&self, file: &Path, folder: &Path, to: &Path, options: &[&str]) -> Result<Value> {
        let real = |p: &Path| p.canonicalize().map_err(|e| Error::new(Code::Io, format!("{}: {e}", p.display())));
        // The engine holds an image against the folder of the file a link leads to.
        if !real(file)?.starts_with(real(folder)?) {
            return Err(Error::new(Code::Storage, format!("{}: it leads outside the appliance's folder, so it was not imported", file.display())));
        }
        let (from, to) = (file.to_string_lossy(), to.to_string_lossy());
        self.run(&[&["disk", "convert", &from, &to, "--own-folder"], options].concat())
    }

    /// Opens the machine's screen window as a program of its own, which outlives this one.
    pub fn open_screen(&self, machine: &str) -> std::result::Result<(), String> {
        use std::os::unix::process::CommandExt;
        if !["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
            return Err("there is no graphical session to open its window in".into());
        }
        // A file, not a pipe: the window writes to it after this program is gone.
        let log = std::env::temp_dir().join(format!("oxy-screen-{}-{}", std::process::id(), unique()));
        let mut said = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let _ = std::fs::remove_file(&log);
        let mut c = self.plain(&["screen", machine]);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(said.try_clone().map_err(|e| e.to_string())?).process_group(0);
        let mut child = c.spawn().map_err(|e| self.cannot_run(e).message)?;
        let end = std::time::Instant::now() + std::time::Duration::from_millis(700);
        while std::time::Instant::now() < end {
            if let Ok(Some(st)) = child.try_wait() {
                if st.success() {
                    return Ok(());
                }
                let mut text = String::new();
                let _ = said.seek(SeekFrom::Start(0)).and_then(|_| said.read_to_string(&mut text));
                return Err(parse_error(text.as_bytes(), st.code().unwrap_or(1)).message);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Ok(())
    }

    /// Creates or changes a machine to match a TOML machine file.
    pub fn apply_toml(&self, toml: &str, when_stopped: bool) -> Result<Value> {
        let dir = std::env::temp_dir().join(format!("oxy-client-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&dir).map_err(|e| Error::new(Code::Io, e.to_string()))?;
        let f = dir.join("machine.toml");
        std::fs::write(&f, toml).map_err(|e| Error::new(Code::Io, e.to_string()))?;
        let fs = f.to_string_lossy().to_string();
        let mut args = vec!["apply", "-f", fs.as_str()];
        if when_stopped {
            args.push("--when-stopped");
        }
        let r = self.run(&args);
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    pub fn set(&self, machine: &str, pairs: &[String]) -> Result<Value> {
        let mut a: Vec<&str> = vec!["set", machine];
        a.extend(pairs.iter().map(String::as_str));
        self.run(&a)
    }

    pub fn start(&self, machine: &str) -> Result<Value> {
        self.run(&["start", machine, "--no-wait"])
    }

    pub fn stop(&self, machine: &str, force: bool, timeout: Option<u32>) -> Result<Value> {
        let t = timeout.map(|t| t.to_string());
        let mut a = vec!["stop", machine];
        if force {
            a.push("--force");
        }
        if let Some(t) = &t {
            a.push("--timeout");
            a.push(t);
        }
        self.run(&a)
    }

    /// Runs a guest program through `oxy exec`. An engine error on stderr is
    /// `Err`, except with exit 124, 126 and 127, which are the program's.
    pub fn exec(&self, machine: &str, argv: &[String], env: &[String], cwd: Option<&str>, stdin: Option<&[u8]>, timeout_s: Option<u64>) -> Result<ExecResult> {
        self.exec_as(machine, None, argv, env, cwd, stdin, timeout_s)
    }

    /// As [`exec`](Self::exec), as a guest account: `(user, password file)`.
    /// The agent checks the password; a refused login is `wrong_password`.
    #[allow(clippy::too_many_arguments)]
    pub fn exec_as(
        &self,
        machine: &str,
        user: Option<(&str, &Path)>,
        argv: &[String],
        env: &[String],
        cwd: Option<&str>,
        stdin: Option<&[u8]>,
        timeout_s: Option<u64>,
    ) -> Result<ExecResult> {
        let mut c = self.command(&["exec", machine]);
        if let Some((u, pw)) = user {
            c.arg("--user").arg(u).arg("--password-file").arg(pw);
        }
        for e in env {
            c.arg("-e").arg(e);
        }
        if let Some(w) = cwd {
            c.arg("-w").arg(w);
        }
        if let Some(t) = timeout_s {
            c.arg("--timeout").arg(format!("{t}s"));
        }
        if stdin.is_some() {
            c.arg("-i");
        }
        c.arg("--").args(argv);
        c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| self.cannot_run(e))?;
        if let Some(data) = stdin
            && let Some(mut w) = child.stdin.take()
        {
            let data = data.to_vec();
            std::thread::spawn(move || {
                let _ = w.write_all(&data);
            });
        }
        let o = child.wait_with_output().map_err(|e| Error::new(Code::Io, e.to_string()))?;
        let code = o.status.code().unwrap_or(1);
        // With JSON output only the engine's own failure is an object; the program's streams stay as they are.
        let mut stderr = o.stderr;
        let own = stderr.trim_ascii_end().rsplit(|b| *b == b'\n').next().filter(|l| l.starts_with(b"{\"error\"")).map(|l| (stderr.trim_ascii_end().len() - l.len(), parse_error(l, code)));
        if let Some((at, e)) = own {
            if !matches!(code, 0 | 124 | 126 | 127) {
                return Err(e);
            }
            stderr.truncate(at);
            stderr.extend_from_slice(format!("oxy: error: {}\n", e.message).as_bytes());
        }
        Ok(ExecResult { exit_code: code, stdout: o.stdout, stderr })
    }
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

/// The engine's error object from stderr; plain text when it is not JSON.
pub fn parse_error(stderr: &[u8], exit: i32) -> Error {
    let text = String::from_utf8_lossy(stderr);
    for line in text.lines().rev() {
        if let Ok(v) = serde_json::from_str::<Value>(line)
            && v.get("error").is_some()
        {
            return Error::from_json(&v, exit);
        }
    }
    if let Ok(v) = serde_json::from_str::<Value>(text.trim())
        && v.get("error").is_some()
    {
        return Error::from_json(&v, exit);
    }
    let code = match exit {
        2 => Code::Usage,
        3 => Code::NotFound,
        4 => Code::Conflict,
        5 => Code::Timeout,
        6 => Code::HostNotReady,
        7 => Code::GuestUnreachable,
        8 => Code::PermissionDenied,
        _ => Code::Failed,
    };
    let mut e = Error::new(code, text.trim().trim_start_matches("oxy: error: ").to_string());
    e.exit = exit;
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_error_on_stderr_is_typed() {
        let e = parse_error(br#"{"api":"oxy/v1","error":{"code":"not_found","message":"no machine `x`","hint":null,"log":null,"details":[]}}"#, 3);
        assert_eq!(e.code, Code::NotFound);
        assert_eq!(e.message, "no machine `x`");
        assert_eq!(e.exit, 3);
        assert_eq!(e.fix_command, None);
    }

    #[test]
    fn the_engine_fix_command_is_kept() {
        let e = parse_error(
            br#"{"api":"oxy/v1","error":{"code":"host_not_ready","message":"no access to /dev/kvm","hint":null,"log":null,"details":[],"fix":"give this user access","fix_command":"sudo oxy setup kvm"}}"#,
            6,
        );
        assert_eq!(e.code, Code::HostNotReady);
        assert_eq!(e.fix_command.as_deref(), Some("sudo oxy setup kvm"));
        assert_eq!(e.advice().as_deref(), Some("run: sudo oxy setup kvm"));
    }

    #[test]
    fn the_hint_is_the_advice_without_a_fix_command() {
        let e = parse_error(br#"{"error":{"code":"conflict","message":"m","hint":"stop it first","fix_command":null}}"#, 4);
        assert_eq!(e.advice().as_deref(), Some("hint: stop it first"));
        assert_eq!(parse_error(br#"{"error":{"code":"conflict","message":"m","hint":""}}"#, 4).advice(), None);
    }

    #[test]
    fn plain_text_error_falls_back_on_the_exit_code() {
        let e = parse_error(b"oxy: error: something\n", 4);
        assert_eq!(e.code, Code::Conflict);
        assert_eq!(e.message, "something");
    }

    #[test]
    fn every_code_round_trips() {
        for c in ["failed", "usage", "not_found", "needs_stop", "guest_unreachable", "unsafe_home"] {
            assert_eq!(Code::parse(c).as_str(), c);
        }
    }
}
