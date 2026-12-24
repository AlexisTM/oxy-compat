// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Servers that stop in one process leave each other's connections alone.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use oxy_svc::http::{Config, Response, Server};

fn serve_one_and_stop() -> Result<(), String> {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = Config { threads: 4, keepalive: 100, io_timeout: Duration::from_secs(5), tls: None };
    let mut s = Server::start(l, cfg, Arc::new(|_: &_| Response { status: 200, content_type: "text/plain", body: vec![b'x'; 2000] })).unwrap();
    let mut clients: Vec<TcpStream> = (0..4).map(|_| TcpStream::connect(s.local_addr).unwrap()).collect();
    for c in &mut clients {
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        for _ in 0..3 {
            c.write_all(b"GET / HTTP/1.1\r\n\r\n").map_err(|e| format!("write: {e}"))?;
            let mut got = Vec::new();
            let mut b = [0u8; 4096];
            while got.iter().filter(|c| **c == b'x').count() < 2000 {
                match c.read(&mut b) {
                    Ok(0) => return Err(format!("connection ended after {} bytes", got.len())),
                    Ok(n) => got.extend_from_slice(&b[..n]),
                    Err(e) => return Err(format!("read: {e}")),
                }
            }
        }
    }
    drop(clients);
    s.shutdown();
    Ok(())
}

#[test]
fn a_server_that_stops_ends_no_connection_of_another() {
    let workers: Vec<_> = (0..16).map(|_| std::thread::spawn(|| (0..150).try_for_each(|_| serve_one_and_stop()))).collect();
    let bad: Vec<String> = workers.into_iter().filter_map(|w| w.join().unwrap().err()).collect();
    assert!(bad.is_empty(), "{bad:?}");
}
