// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `vboxwebsrv`: options as VirtualBox parses them, the HTTP front end,
//! the websession watchdog, logging with rotation, daemon mode.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::net::{TcpListener, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openssl::ssl::{SslAcceptor, SslFiletype, SslMethod, SslVerifyMode};

use crate::http::{self, Request, Response};
use crate::server::Server;

pub const DEFAULT_PORT: u16 = 18083;
pub const DEFAULT_TIMEOUT: u32 = 300;

#[derive(Debug, Clone)]
pub struct Options {
    pub background: bool,
    pub host: Option<String>,
    pub port: u16,
    pub ssl: bool,
    pub keyfile: Option<PathBuf>,
    pub passwordfile: Option<String>,
    pub cacert: Option<PathBuf>,
    pub capath: Option<PathBuf>,
    pub dhfile: Option<String>,
    pub randfile: Option<PathBuf>,
    pub timeout: u32,
    pub check_interval: u32,
    pub threads: u32,
    pub keepalive: u32,
    pub authentication: Option<String>,
    pub verbose: bool,
    pub pidfile: Option<PathBuf>,
    pub logfile: Option<PathBuf>,
    pub logrotate: u32,
    pub logsize: u64,
    pub loginterval: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            background: false,
            host: None,
            port: DEFAULT_PORT,
            ssl: false,
            keyfile: None,
            passwordfile: None,
            cacert: None,
            capath: None,
            dhfile: None,
            randfile: None,
            timeout: DEFAULT_TIMEOUT,
            check_interval: 5,
            threads: 100,
            keepalive: 100,
            authentication: None,
            verbose: false,
            pidfile: None,
            logfile: None,
            logrotate: 10,
            logsize: 100 * 1024 * 1024,
            loginterval: 24 * 60 * 60,
        }
    }
}

/// What the command line asks for.
#[derive(Debug)]
pub enum Command {
    Run(Box<Options>),
    Help,
    Version,
}

/// (long, short, takes value, description) in vboxwebsrv's order.
const OPTIONS: &[(&str, char, bool, &str)] = &[
    ("--help", 'h', false, "Print this help message and exit."),
    ("--background", 'b', false, "Run in background (daemon mode)."),
    ("--host", 'H', true, "The host to bind to (localhost)."),
    ("--port", 'p', true, "The port to bind to (18083)."),
    ("--ssl", 's', false, "Enable SSL/TLS encryption."),
    ("--keyfile", 'K', true, "Server key and certificate file, PEM format (\"\")."),
    ("--passwordfile", 'a', true, "File name for password to server key (\"\")."),
    ("--cacert", 'c', true, "CA certificate file, PEM format (\"\")."),
    ("--capath", 'C', true, "CA certificate path (\"\")."),
    ("--dhfile", 'D', true, "DH file name or DH key length in bits (\"\")."),
    ("--randfile", 'r', true, "File containing seed for random number generator (\"\")."),
    ("--timeout", 't', true, "Session timeout in seconds; 0 = disable timeouts (300)."),
    ("--check-interval", 'i', true, "Frequency of timeout checks in seconds (5)."),
    ("--threads", 'T', true, "Maximum number of worker threads to run in parallel (100)."),
    ("--keepalive", 'k', true, "Maximum number of requests before a connection will be closed (100)."),
    ("--authentication", 'A', true, "Authentication method for the webservice (\"\")."),
    ("--verbose", 'v', false, "Be verbose."),
    ("--pidfile", 'P', true, "Name of the PID file which is created when the daemon was started."),
    ("--logfile", 'F', true, "Name of file to write log to (no file)."),
    ("--logrotate", 'R', true, "Number of log files (0 disables log rotation)."),
    ("--logsize", 'S', true, "Maximum size of a log file to trigger rotation (bytes)."),
    ("--loginterval", 'I', true, "Maximum time interval to trigger log rotation (seconds)."),
];

pub fn help_text() -> String {
    let mut s = String::from("\nUsage: vboxwebsrv [options]\n\nSupported options (default values in brackets):\n");
    for (long, short, _, desc) in OPTIONS {
        let left = format!("{long}, -{short}:");
        s.push_str(&format!("{left:<23}{desc}\n"));
    }
    s
}

fn num<T: std::str::FromStr>(opt: &str, v: &str) -> Result<T, String> {
    let t = v.trim();
    let parsed = if let Some(h) = t.strip_prefix("0x") { u64::from_str_radix(h, 16).ok().and_then(|x| x.to_string().parse().ok()) } else { t.parse().ok() };
    parsed.ok_or_else(|| format!("{opt}: invalid number '{v}'"))
}

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut o = Options::default();
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        if a == "-V" || a == "--version" {
            return Ok(Command::Version);
        }
        let (spec, inline): (&(&str, char, bool, &str), Option<String>) = if let Some(rest) = a.strip_prefix("--") {
            let (name, val) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (rest, None),
            };
            let long = format!("--{name}");
            let s = OPTIONS.iter().find(|x| x.0 == long).ok_or_else(|| format!("unknown option: {a}"))?;
            (s, val)
        } else if let Some(rest) = a.strip_prefix('-') {
            let mut cs = rest.chars();
            let c = cs.next().ok_or_else(|| format!("unknown option: {a}"))?;
            let s = OPTIONS.iter().find(|x| x.1 == c).ok_or_else(|| format!("unknown option: {a}"))?;
            let tail: String = cs.collect();
            let tail = tail.strip_prefix('=').map(str::to_string).unwrap_or(tail);
            (s, (!tail.is_empty()).then_some(tail))
        } else {
            return Err(format!("unexpected argument: {a}"));
        };
        let value = if spec.2 {
            match inline {
                Some(v) => v,
                None => it.next().ok_or_else(|| format!("{}: value missing", spec.0))?,
            }
        } else {
            String::new()
        };
        match spec.1 {
            'h' => return Ok(Command::Help),
            'b' => o.background = true,
            'H' => o.host = if value.is_empty() || value == "localhost" { None } else { Some(value) },
            'p' => o.port = num(spec.0, &value)?,
            's' => o.ssl = true,
            'K' => o.keyfile = Some(PathBuf::from(value)),
            'a' => o.passwordfile = Some(value),
            'c' => o.cacert = Some(PathBuf::from(value)),
            'C' => o.capath = Some(PathBuf::from(value)),
            'D' => o.dhfile = Some(value),
            'r' => o.randfile = Some(PathBuf::from(value)),
            't' => o.timeout = num(spec.0, &value)?,
            'i' => o.check_interval = num(spec.0, &value)?,
            'T' => o.threads = num(spec.0, &value)?,
            'k' => o.keepalive = num(spec.0, &value)?,
            'A' => o.authentication = Some(value),
            'v' => o.verbose = true,
            'P' => o.pidfile = Some(PathBuf::from(value)),
            'F' => o.logfile = Some(PathBuf::from(value)),
            'R' => o.logrotate = num(spec.0, &value)?,
            'S' => o.logsize = num(spec.0, &value)?,
            'I' => o.loginterval = num(spec.0, &value)?,
            _ => unreachable!("every option has a case"),
        }
    }
    Ok(Command::Run(Box::new(o)))
}

/// Release log, optionally rotated by size and age like VirtualBox's.
pub struct Log {
    inner: Mutex<LogInner>,
    pub verbose: bool,
}

struct LogInner {
    path: Option<PathBuf>,
    file: Option<File>,
    opened: Instant,
    written: u64,
    rotate: u32,
    max_size: u64,
    max_age: Duration,
}

impl Log {
    pub fn new(o: &Options) -> std::io::Result<Log> {
        let file = match &o.logfile {
            Some(p) => Some(OpenOptions::new().create(true).append(true).open(p)?),
            None => None,
        };
        let written = file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        Ok(Log {
            inner: Mutex::new(LogInner {
                path: o.logfile.clone(),
                file,
                opened: Instant::now(),
                written,
                rotate: o.logrotate,
                max_size: o.logsize,
                max_age: Duration::from_secs(u64::from(o.loginterval)),
            }),
            verbose: o.verbose,
        })
    }

    pub fn write(&self, msg: &str) {
        let ts = vbox_model::timestamp_now();
        let line = format!("{ts} {msg}\n");
        let mut l = self.inner.lock().unwrap();
        if l.file.is_none() {
            eprint!("{line}");
            return;
        }
        if l.rotate > 0 && (l.written + line.len() as u64 > l.max_size || l.opened.elapsed() > l.max_age) {
            l.rotate_files();
        }
        if let Some(f) = l.file.as_mut()
            && f.write_all(line.as_bytes()).is_ok()
        {
            l.written += line.len() as u64;
        }
    }

    pub fn debug(&self, msg: &str) {
        if self.verbose {
            self.write(msg);
        }
    }
}

impl LogInner {
    fn rotate_files(&mut self) {
        let Some(p) = self.path.clone() else { return };
        self.file = None;
        let name = |i: u32| {
            let mut s = p.clone().into_os_string();
            s.push(format!(".{i}"));
            PathBuf::from(s)
        };
        let _ = std::fs::remove_file(name(self.rotate));
        for i in (1..self.rotate).rev() {
            let _ = std::fs::rename(name(i), name(i + 1));
        }
        let _ = std::fs::rename(&p, name(1));
        self.file = OpenOptions::new().create(true).write(true).truncate(true).open(&p).ok();
        self.opened = Instant::now();
        self.written = 0;
    }
}

fn read_password(spec: &str) -> std::io::Result<String> {
    let text = if spec == "-" {
        let mut s = String::new();
        std::io::stdin().read_line(&mut s)?;
        s
    } else {
        std::fs::read_to_string(spec)?
    };
    Ok(text.lines().next().unwrap_or("").to_string())
}

/// OpenSSL server context from the TLS options.
pub fn tls_acceptor(o: &Options) -> anyhow::Result<SslAcceptor> {
    let key = o.keyfile.as_ref().ok_or_else(|| anyhow::anyhow!("--ssl needs --keyfile"))?;
    let mut b = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())?;
    let pem = std::fs::read(key)?;
    let pkey = match &o.passwordfile {
        Some(pf) => {
            let pw = read_password(pf)?;
            openssl::pkey::PKey::private_key_from_pem_passphrase(&pem, pw.as_bytes())?
        }
        None => openssl::pkey::PKey::private_key_from_pem(&pem)?,
    };
    b.set_private_key(&pkey)?;
    let mut certs = openssl::x509::X509::stack_from_pem(&pem)?.into_iter();
    let leaf = certs.next().ok_or_else(|| anyhow::anyhow!("{}: no certificate found", key.display()))?;
    b.set_certificate(&leaf)?;
    for c in certs {
        b.add_extra_chain_cert(c)?;
    }
    b.check_private_key()?;
    if o.cacert.is_some() || o.capath.is_some() {
        if let Some(ca) = &o.cacert {
            b.set_ca_file(ca)?;
        }
        if let Some(cp) = &o.capath {
            b.cert_store_mut().add_lookup(openssl::x509::store::X509Lookup::hash_dir())?.add_dir(&cp.display().to_string(), SslFiletype::PEM)?;
        }
        b.set_verify(SslVerifyMode::PEER);
    }
    if let Some(dh) = &o.dhfile {
        let params = match dh.parse::<u32>() {
            Ok(bits) if bits <= 2048 => openssl::dh::Dh::get_2048_256()?,
            Ok(_) => openssl::dh::Dh::get_2048_256()?,
            Err(_) => openssl::dh::Dh::params_from_pem(&std::fs::read(dh)?)?,
        };
        b.set_tmp_dh(&params)?;
    }
    if let Some(rf) = &o.randfile {
        let seed = std::fs::read(rf)?;
        let n = i32::try_from(seed.len()).unwrap_or(i32::MAX);
        // SAFETY: RAND_add reads n bytes from a live buffer.
        unsafe { openssl_sys::RAND_add(seed.as_ptr().cast(), n, f64::from(n)) };
    }
    Ok(b.build())
}

/// The HTTP handler: SOAP POSTs and the WSDL on `GET ...?wsdl`.
pub fn handler(srv: Arc<Server>, log: Arc<Log>) -> Arc<http::Handler> {
    Arc::new(move |req: &Request| -> Response {
        match req.method.as_str() {
            "POST" => {
                let r = crate::soap::handle(&srv, &req.body);
                log.debug(&format!("SOAP request {} bytes -> {}", req.body.len(), r.status));
                Response {
                    status: r.status,
                    content_type: if r.soap12 { "application/soap+xml; charset=utf-8" } else { "text/xml; charset=utf-8" },
                    body: r.body.into_bytes(),
                }
            }
            "GET" => {
                let q = req.path.split_once('?').map(|(_, q)| q);
                let p = req.path.split('?').next().unwrap_or("/");
                if q == Some("wsdl") || p.ends_with("/vboxweb.wsdl") {
                    Response { status: 200, content_type: "text/xml; charset=utf-8", body: crate::api::VBOXWEB_WSDL.as_bytes().to_vec() }
                } else if p.ends_with("/vboxwebService.wsdl") {
                    let host = req.header("Host").unwrap_or("localhost:18083");
                    let body = oxy_idl_service_wsdl(&format!("http://{host}/"));
                    Response { status: 200, content_type: "text/xml; charset=utf-8", body: body.into_bytes() }
                } else {
                    Response { status: 405, content_type: "text/plain", body: b"GET method not implemented".to_vec() }
                }
            }
            _ => Response { status: 405, content_type: "text/plain", body: b"method not allowed".to_vec() },
        }
    })
}

/// `vboxwebService.wsdl` pointing at `location`.
pub fn oxy_idl_service_wsdl(location: &str) -> String {
    oxy_idl::wsdl::vboxweb_service_wsdl(location)
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Release);
}

fn install_signals() {
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
    }
    // SAFETY: ignoring SIGPIPE so a closed client socket returns EPIPE.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
}

fn daemonize() -> anyhow::Result<()> {
    // SAFETY: fork/setsid at startup before any thread exists.
    unsafe {
        match libc::fork() {
            -1 => anyhow::bail!("fork failed: {}", std::io::Error::last_os_error()),
            0 => {}
            _ => libc::_exit(0),
        }
        if libc::setsid() < 0 {
            anyhow::bail!("setsid failed: {}", std::io::Error::last_os_error());
        }
        let null = std::ffi::CString::new("/dev/null").expect("static");
        let fd = libc::open(null.as_ptr(), libc::O_RDWR);
        if fd >= 0 {
            libc::dup2(fd, 0);
            libc::dup2(fd, 1);
            libc::dup2(fd, 2);
            if fd > 2 {
                libc::close(fd);
            }
        }
    }
    Ok(())
}

/// A running web service: HTTP front end plus watchdog.
pub struct WebService {
    pub srv: Arc<Server>,
    pub http: http::Server,
    stop: Arc<AtomicBool>,
    watchdog: Option<std::thread::JoinHandle<()>>,
}

impl WebService {
    pub fn start(srv: Arc<Server>, o: &Options, log: Arc<Log>) -> anyhow::Result<WebService> {
        *srv.auth_library.lock().unwrap() = o.authentication.clone();
        srv.sync_auth_library();
        let host = o.host.clone().unwrap_or_else(|| "localhost".into());
        let addr = (host.as_str(), o.port).to_socket_addrs()?.next().ok_or_else(|| anyhow::anyhow!("cannot resolve {host}"))?;
        let listener = TcpListener::bind(addr)?;
        let tls = if o.ssl { Some(tls_acceptor(o)?) } else { None };
        let cfg = http::Config { threads: o.threads.max(1) as usize, keepalive: o.keepalive, io_timeout: Duration::from_secs(60), tls };
        let http = http::Server::start(listener, cfg, handler(srv.clone(), log.clone()))?;
        log.write(&format!("Socket connection successful: host = {host}, port = {}, master socket = {}", http.local_addr.port(), http.local_addr));
        let stop = Arc::new(AtomicBool::new(false));
        let (timeout, interval) = (o.timeout, o.check_interval.max(1));
        let (srv2, stop2, log2) = (srv.clone(), stop.clone(), log.clone());
        let watchdog = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
            let mut last_stat = Instant::now() - Duration::from_secs(600);
            let mut last_zero = false;
            'outer: loop {
                for _ in 0..interval * 10 {
                    if stop2.load(Ordering::Acquire) {
                        break 'outer;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                if timeout > 0 {
                    let n = srv2.refs.expire(Duration::from_secs(u64::from(timeout)));
                    if n > 0 {
                        log2.debug(&format!("Watchdog: {n} websession(s) timed out"));
                    }
                }
                srv2.sync_auth_library();
                if last_stat.elapsed() >= Duration::from_secs(300) {
                    let (ws, refs) = srv2.refs.counts();
                    if refs > 0 || !last_zero {
                        log2.write(&format!("Statistics: {ws} websessions, {refs} references"));
                    }
                    last_zero = refs == 0;
                    last_stat = Instant::now();
                }
            }
        })?;
        Ok(WebService { srv, http, stop, watchdog: Some(watchdog) })
    }

    pub fn port(&self) -> u16 {
        self.http.local_addr.port()
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.http.shutdown();
        if let Some(w) = self.watchdog.take() {
            let _ = w.join();
        }
        self.srv.shutdown();
    }
}

impl Drop for WebService {
    fn drop(&mut self) {
        if self.watchdog.is_some() {
            self.shutdown();
        }
    }
}

/// `vboxwebsrv` main.
pub fn main_with(args: Vec<String>) -> anyhow::Result<i32> {
    let o = match parse_args(args) {
        Ok(Command::Help) => {
            eprint!("{}", help_text());
            return Ok(0);
        }
        Ok(Command::Version) => {
            println!("{}", crate::impls::vbox::version_string());
            return Ok(0);
        }
        Ok(Command::Run(o)) => *o,
        Err(e) => {
            eprintln!("vboxwebsrv: {e}");
            eprint!("{}", help_text());
            return Ok(2);
        }
    };
    if o.background {
        daemonize()?;
    }
    install_signals();
    let log = Arc::new(Log::new(&o)?);
    log.write(&format!("vboxwebsrv (oxy engine) {} starting", crate::impls::vbox::version_string()));
    if let Some(p) = &o.pidfile {
        std::fs::write(p, format!("{}\n", std::process::id()))?;
    }
    let core = crate::core::Core::open_default()?;
    let srv = Server::new(core);
    let mut ws = WebService::start(srv, &o, log.clone())?;
    while !STOP.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(200));
    }
    log.write("vboxwebsrv stopping");
    ws.shutdown();
    if let Some(p) = &o.pidfile {
        let _ = std::fs::remove_file(p);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let a = |v: &[&str]| parse_args(v.iter().map(|s| s.to_string()));
        let Command::Run(o) = a(&["-H", "0.0.0.0", "-p18084", "--timeout=10", "-i", "1", "-T", "4", "-k", "0", "-A", "null", "-v"]).unwrap() else {
            panic!()
        };
        assert_eq!((o.host.as_deref(), o.port, o.timeout, o.check_interval, o.threads, o.keepalive), (Some("0.0.0.0"), 18084, 10, 1, 4, 0));
        assert_eq!(o.authentication.as_deref(), Some("null"));
        assert!(o.verbose);
        assert!(matches!(a(&["--help"]).unwrap(), Command::Help));
        assert!(matches!(a(&["-V"]).unwrap(), Command::Version));
        assert!(a(&["--bogus"]).is_err());
        assert!(help_text().contains("--port, -p:            The port to bind to (18083).\n"));
    }
}
