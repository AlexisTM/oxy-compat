// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Minimal HTTP/1.1 server for SOAP: a fixed pool of worker threads,
//! keep-alive with a per-connection request limit, chunked request
//! bodies, optional TLS through OpenSSL.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use openssl::ssl::{SslAcceptor, SslStream};

const MAX_HEADER: usize = 64 * 1024;
const MAX_BODY: usize = 64 * 1024 * 1024;

pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

pub type Handler = dyn Fn(&Request) -> Response + Send + Sync;

pub struct Config {
    pub threads: usize,
    /// Requests per connection before it is closed; 0 disables keep-alive.
    pub keepalive: u32,
    pub io_timeout: Duration,
    pub tls: Option<SslAcceptor>,
}

enum Conn {
    Plain(TcpStream),
    Tls(Box<SslStream<TcpStream>>),
}

impl Read for Conn {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(b),
            Conn::Tls(s) => s.read(b),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(b),
            Conn::Tls(s) => s.write(b),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

fn read_line(r: &mut impl BufRead, budget: &mut usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let n = r.take(*budget as u64 + 1).read_until(b'\n', &mut line)?;
    if n == 0 {
        return Ok(None);
    }
    if n > *budget {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "header too large"));
    }
    *budget -= n;
    while line.last().is_some_and(|c| *c == b'\n' || *c == b'\r') {
        line.pop();
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

enum ReadErr {
    Closed,
    Bad(u16, String),
    Io,
}

fn read_request(r: &mut impl BufRead) -> Result<Request, ReadErr> {
    let mut budget = MAX_HEADER;
    let start = loop {
        match read_line(r, &mut budget) {
            Ok(Some(l)) if l.is_empty() => continue,
            Ok(Some(l)) => break l,
            Ok(None) => return Err(ReadErr::Closed),
            Err(_) => return Err(ReadErr::Io),
        }
    };
    let mut it = start.split_whitespace();
    let (Some(method), Some(path)) = (it.next(), it.next()) else {
        return Err(ReadErr::Bad(400, "malformed request line".into()));
    };
    let version = it.next().unwrap_or("HTTP/1.0").to_string();
    let mut headers = vec![(":version".to_string(), version)];
    loop {
        match read_line(r, &mut budget) {
            Ok(Some(l)) if l.is_empty() => break,
            Ok(Some(l)) => {
                if let Some((k, v)) = l.split_once(':') {
                    headers.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
            Ok(None) => return Err(ReadErr::Closed),
            Err(_) => return Err(ReadErr::Bad(400, "header too large".into())),
        }
    }
    let mut req = Request { method: method.to_string(), path: path.to_string(), headers, body: Vec::new() };
    let chunked = req.header("Transfer-Encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked"));
    if chunked {
        loop {
            let mut b = MAX_HEADER;
            let Ok(Some(size_line)) = read_line(r, &mut b) else { return Err(ReadErr::Io) };
            let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| ReadErr::Bad(400, "bad chunk size".into()))?;
            if size == 0 {
                loop {
                    match read_line(r, &mut b) {
                        Ok(Some(l)) if l.is_empty() => break,
                        Ok(Some(_)) => continue,
                        _ => return Err(ReadErr::Io),
                    }
                }
                break;
            }
            if req.body.len() + size > MAX_BODY {
                return Err(ReadErr::Bad(413, "request too large".into()));
            }
            let off = req.body.len();
            req.body.resize(off + size, 0);
            r.read_exact(&mut req.body[off..]).map_err(|_| ReadErr::Io)?;
            let mut crlf = [0u8; 2];
            r.read_exact(&mut crlf).map_err(|_| ReadErr::Io)?;
        }
    } else if let Some(cl) = req.header("Content-Length") {
        let n: usize = cl.parse().map_err(|_| ReadErr::Bad(400, "bad Content-Length".into()))?;
        if n > MAX_BODY {
            return Err(ReadErr::Bad(413, "request too large".into()));
        }
        req.body.resize(n, 0);
        r.read_exact(&mut req.body).map_err(|_| ReadErr::Io)?;
    } else if req.method == "POST" {
        return Err(ReadErr::Bad(411, "Content-Length required".into()));
    }
    Ok(req)
}

fn write_response(w: &mut impl Write, resp: &Response, keep: bool) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {} {}\r\nServer: oxy-vboxwebsrv\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\n\r\n",
        resp.status,
        reason(resp.status),
        resp.content_type,
        resp.body.len(),
        if keep { "keep-alive" } else { "close" }
    );
    w.write_all(head.as_bytes())?;
    w.write_all(&resp.body)?;
    w.flush()
}

fn serve_conn(conn: Conn, cfg: &Config, handler: &Handler, stop: &AtomicBool) {
    let mut r = BufReader::new(conn);
    let mut served = 0u32;
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        let req = match read_request(&mut r) {
            Ok(req) => req,
            Err(ReadErr::Bad(code, msg)) => {
                let resp = Response { status: code, content_type: "text/plain", body: msg.into_bytes() };
                let _ = write_response(r.get_mut(), &resp, false);
                return;
            }
            Err(ReadErr::Closed | ReadErr::Io) => return,
        };
        served += 1;
        let http10 = req.header(":version").is_some_and(|v| v == "HTTP/1.0");
        let conn_hdr = req.header("Connection").map(str::to_ascii_lowercase).unwrap_or_default();
        let client_keep = if http10 { conn_hdr.contains("keep-alive") } else { !conn_hdr.contains("close") };
        let keep = client_keep && cfg.keepalive > 0 && served < cfg.keepalive && !stop.load(Ordering::Acquire);
        let resp = handler(&req);
        if write_response(r.get_mut(), &resp, keep).is_err() || !keep {
            return;
        }
    }
}

pub struct Server {
    stop: Arc<AtomicBool>,
    /// The connection each worker serves. Own handles, not descriptor numbers: a number is
    /// another socket's as soon as the worker closed it.
    conns: Arc<Mutex<HashMap<usize, TcpStream>>>,
    listener: Option<TcpListener>,
    acceptor: Option<JoinHandle<()>>,
    workers: Vec<JoinHandle<()>>,
    pub local_addr: std::net::SocketAddr,
}

impl Server {
    /// Serve `listener` with `cfg.threads` workers until `shutdown`.
    pub fn start(listener: TcpListener, cfg: Config, handler: Arc<Handler>) -> io::Result<Server> {
        let local_addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<TcpStream>();
        let rx: Arc<Mutex<Receiver<TcpStream>>> = Arc::new(Mutex::new(rx));
        let cfg = Arc::new(cfg);
        let conns: Arc<Mutex<HashMap<usize, TcpStream>>> = Arc::default();
        let mut workers = Vec::new();
        for i in 0..cfg.threads.max(1) {
            let (rx, cfg, handler, stop, conns) = (rx.clone(), cfg.clone(), handler.clone(), stop.clone(), conns.clone());
            workers.push(std::thread::Builder::new().name(format!("SQW{i:02}")).spawn(move || loop {
                let s = match rx.lock().unwrap().recv() {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let _ = s.set_read_timeout(Some(cfg.io_timeout));
                let _ = s.set_write_timeout(Some(cfg.io_timeout));
                let _ = s.set_nodelay(true);
                let Ok(handle) = s.try_clone() else { continue };
                conns.lock().unwrap().insert(i, handle);
                let conn = match &cfg.tls {
                    Some(acc) => match acc.accept(s) {
                        Ok(t) => Conn::Tls(Box::new(t)),
                        Err(_) => {
                            conns.lock().unwrap().remove(&i);
                            continue;
                        }
                    },
                    None => Conn::Plain(s),
                };
                serve_conn(conn, &cfg, &*handler, &stop);
                conns.lock().unwrap().remove(&i);
            })?);
        }
        let own = listener.try_clone()?;
        let stop2 = stop.clone();
        let acceptor = std::thread::Builder::new().name("accept".into()).spawn(move || {
            for s in listener.incoming() {
                if stop2.load(Ordering::Acquire) {
                    break;
                }
                match s {
                    Ok(s) => {
                        if tx.send(s).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        if stop2.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        })?;
        Ok(Server { stop, conns, listener: Some(own), acceptor: Some(acceptor), workers, local_addr })
    }

    /// Stop accepting, let workers finish their current request, join.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(l) = self.listener.take() {
            // SAFETY: `l` keeps the descriptor open; std has no shutdown for listeners,
            // and this wakes the blocked accept.
            unsafe { libc::shutdown(l.as_raw_fd(), libc::SHUT_RDWR) };
        }
        if let Some(a) = self.acceptor.take() {
            let _ = a.join();
        }
        for c in self.conns.lock().unwrap().values() {
            let _ = c.shutdown(Shutdown::Both);
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.acceptor.is_some() {
            self.shutdown();
        }
    }
}
