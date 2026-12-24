// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Test harness: a vboxwebsrv on an ephemeral port over a temporary store,
//! driving the fake `oxy` of this workspace, or the engine, in an isolated home,
//! and a small SOAP client on ureq.

#![allow(dead_code)]

use std::sync::Arc;

use oxy_client::Oxy;
use oxy_svc::core::Core;
use oxy_svc::server::Server;
use oxy_svc::websrv::{Log, Options, WebService};

pub struct Env {
    pub dir: tempfile::TempDir,
    pub core: Arc<Core>,
    pub ws: WebService,
    pub url: String,
    pub oxy: Oxy,
}

pub fn start_with(f: impl FnOnce(&mut Options)) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let oxy = Oxy::new(fake_oxy::oxy())
        .with_env("OXY_TEST", "1")
        .with_env("OXY_HOME", &d.join("oxy").to_string_lossy())
        .with_env("HOME", &d.to_string_lossy())
        .with_env("XDG_RUNTIME_DIR", &d.join("run").to_string_lossy())
        .with_env("XDG_CONFIG_HOME", &d.join("config").to_string_lossy())
        .with_env("XDG_DATA_HOME", &d.join("data").to_string_lossy());
    let core = Core::open_at(d.join("vbox"), oxy.clone()).unwrap();
    core.set_default_machine_folder(&d.join("vms")).unwrap();
    let srv = Server::new(core.clone());
    let mut o = Options { host: Some("127.0.0.1".into()), port: 0, authentication: Some("null".into()), threads: 8, ..Options::default() };
    f(&mut o);
    let log = Arc::new(Log::new(&o).unwrap());
    let ws = WebService::start(srv, &o, log).unwrap();
    let url = format!("http://127.0.0.1:{}/", ws.port());
    Env { dir, core, ws, url, oxy }
}

pub fn start() -> Env {
    start_with(|_| {})
}

impl Env {
    /// The engine's view of the machine running a VirtualBox machine.
    /// The engine machine runs under the VirtualBox machine's UUID.
    pub fn engine_state(&self, id: &str) -> String {
        let v = self.oxy.run(&["ls", "-a"]).unwrap_or_default();
        v.as_array().into_iter().flatten().find(|m| m["uuid"].as_str() == Some(id)).and_then(|m| m["state"].as_str()).unwrap_or("").to_string()
    }
}

/// A parsed SOAP fault.
#[derive(Debug, Clone)]
pub struct Fault {
    pub status: u16,
    pub code: String,
    pub string: String,
    /// `InvalidObjectFault` or `RuntimeFault`, if any.
    pub kind: String,
    pub bad_object: String,
    pub result_code: i64,
    pub error_info: String,
}

/// Response children as (name, text) in order.
pub type Out = Vec<(String, String)>;

pub fn first(o: &Out, name: &str) -> String {
    o.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_else(|| panic!("no <{name}> in {o:?}"))
}

pub fn all(o: &Out, name: &str) -> Vec<String> {
    o.iter().filter(|(k, _)| k == name).map(|(_, v)| v.clone()).collect()
}

pub fn ret(o: &Out) -> String {
    first(o, "returnval")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn envelope(op: &str, args: &[(&str, &str)]) -> String {
    let mut b = String::new();
    for (k, v) in args {
        b.push_str(&format!("<{k}>{}</{k}>", escape(v)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><soapenv:Envelope xmlns:soapenv=\"http://schemas.xmlsoap.org/soap/envelope/\" xmlns:vbox=\"http://www.virtualbox.org/\"><soapenv:Body><vbox:{op}>{b}</vbox:{op}></soapenv:Body></soapenv:Envelope>"
    )
}

impl Env {
    pub fn raw(&self, body: &str) -> (u16, String) {
        match ureq::post(&self.url).set("Content-Type", "text/xml; charset=utf-8").set("SOAPAction", "\"\"").send_string(body) {
            Ok(r) => (r.status(), r.into_string().unwrap()),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap()),
            Err(e) => panic!("transport error: {e}"),
        }
    }

    #[allow(clippy::result_large_err)]
    pub fn try_call(&self, op: &str, args: &[(&str, &str)]) -> Result<Out, Fault> {
        let (status, text) = self.raw(&envelope(op, args));
        let doc = roxmltree::Document::parse(&text).unwrap_or_else(|e| panic!("bad response XML ({e}): {text}"));
        let body = doc.descendants().find(|n| n.has_tag_name(("http://schemas.xmlsoap.org/soap/envelope/", "Body"))).expect("Body");
        let el = body.children().find(|n| n.is_element()).expect("Body child");
        if el.tag_name().name() == "Fault" {
            let t = |name: &str| el.descendants().find(|n| n.tag_name().name() == name).and_then(|n| n.text()).unwrap_or("").to_string();
            let kind = el
                .descendants()
                .find(|n| n.tag_name().name() == "detail")
                .and_then(|d| d.children().find(|c| c.is_element()))
                .map(|d| {
                    assert_eq!(d.tag_name().namespace(), Some("http://www.virtualbox.org/"), "fault detail namespace");
                    d.tag_name().name().to_string()
                })
                .unwrap_or_default();
            return Err(Fault {
                status,
                code: t("faultcode"),
                string: t("faultstring"),
                kind,
                bad_object: t("badObjectID"),
                result_code: t("resultCode").parse().unwrap_or(0),
                error_info: t("returnval"),
            });
        }
        assert_eq!(status, 200, "{text}");
        assert_eq!(el.tag_name().name(), format!("{op}Response"));
        assert_eq!(el.tag_name().namespace(), Some("http://www.virtualbox.org/"));
        let mut out = Vec::new();
        for n in el.children().filter(|n| n.is_element()) {
            let name = n.tag_name().name();
            let kids: Vec<_> = n.children().filter(|c| c.is_element()).collect();
            if kids.is_empty() {
                out.push((name.to_string(), n.text().unwrap_or("").to_string()));
            } else {
                out.push((name.to_string(), String::new()));
                for c in kids {
                    out.push((format!("{name}/{}", c.tag_name().name()), c.text().unwrap_or("").to_string()));
                }
            }
        }
        Ok(out)
    }

    pub fn call(&self, op: &str, args: &[(&str, &str)]) -> Out {
        self.try_call(op, args).unwrap_or_else(|f| panic!("{op} failed: {f:?}"))
    }

    /// Getter shortcut: `IFoo_getBar(_this)` -> returnval.
    pub fn get(&self, this: &str, op: &str) -> String {
        ret(&self.call(op, &[("_this", this)]))
    }

    pub fn logon(&self) -> String {
        ret(&self.call("IWebsessionManager_logon", &[("username", "u"), ("password", "p")]))
    }

    pub fn wait(&self, progress: &str) {
        self.call("IProgress_waitForCompletion", &[("_this", progress), ("timeout", "30000")]);
        assert_eq!(self.get(progress, "IProgress_getCompleted"), "true");
        let rc = self.get(progress, "IProgress_getResultCode");
        if rc != "0" {
            let info = self.get(progress, "IProgress_getErrorInfo");
            panic!("progress failed: {rc} {}", self.get(&info, "IVirtualBoxErrorInfo_getText"));
        }
    }
}
