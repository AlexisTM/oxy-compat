// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! SOAP 1.1/1.2 envelopes: request parsing, dispatch, responses, faults
//! shaped like gSOAP's (`vbox:InvalidObjectFault`, `vbox:RuntimeFault`).

use std::sync::Arc;

use crate::api;
use crate::impls::errorinfo::ErrorInfoObj;
use crate::rt::{escape_text, Ctx, Fault, ObjArc, Reader, Writer};
use crate::server::Server;

pub const SOAP11_ENV: &str = "http://schemas.xmlsoap.org/soap/envelope/";
pub const SOAP12_ENV: &str = "http://www.w3.org/2003/05/soap-envelope";

const NS_DECLS: &str = "xmlns:SOAP-ENC=\"http://schemas.xmlsoap.org/soap/encoding/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:vbox=\"http://www.virtualbox.org/\"";

pub struct Response {
    pub status: u16,
    pub body: String,
    pub soap12: bool,
}

fn envelope(soap12: bool, body: &str) -> String {
    let ns = if soap12 { SOAP12_ENV } else { SOAP11_ENV };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<SOAP-ENV:Envelope xmlns:SOAP-ENV=\"{ns}\" {NS_DECLS}><SOAP-ENV:Body>{body}</SOAP-ENV:Body></SOAP-ENV:Envelope>\n"
    )
}

/// Handle one SOAP request body.
pub fn handle(srv: &Arc<Server>, body: &[u8]) -> Response {
    let text = match std::str::from_utf8(body) {
        Ok(t) => t,
        Err(_) => return fault_response(srv, false, Fault::client("request is not UTF-8")),
    };
    let doc = match roxmltree::Document::parse(text) {
        Ok(d) => d,
        Err(e) => return fault_response(srv, false, Fault::client(format!("malformed XML: {e}"))),
    };
    let env = doc.root_element();
    let soap12 = env.tag_name().namespace() == Some(SOAP12_ENV);
    if env.tag_name().name() != "Envelope" {
        return fault_response(srv, soap12, Fault::client("no SOAP Envelope"));
    }
    let Some(bodyel) = env.children().find(|c| c.is_element() && c.tag_name().name() == "Body") else {
        return fault_response(srv, soap12, Fault::client("no SOAP Body"));
    };
    let Some(req) = bodyel.children().find(|c| c.is_element()) else {
        return fault_response(srv, soap12, Fault::client("empty SOAP Body"));
    };
    let name = req.tag_name().name();
    let Some(op) = api::find_op(name) else {
        return fault_response(
            srv,
            soap12,
            Fault::client(format!("Method '{name}' not implemented: method name or namespace not recognized")),
        );
    };
    let ctx = Ctx::new(srv.clone());
    let reader = Reader::new(req);
    let mut w = Writer::default();
    let res = (op.func)(&ctx, &reader, &mut w);
    match res {
        Ok(()) => {
            let inner = format!("<vbox:{name}Response>{}</vbox:{name}Response>", w.buf);
            Response { status: 200, body: envelope(soap12, &inner), soap12 }
        }
        Err(f) => fault_response(srv, soap12, f),
    }
}

/// gSOAP formats the API result code with `%#lx`.
pub fn runtime_fault_string(e: &crate::rt::ApiError) -> String {
    let mut s = format!("VirtualBox error: apirc={:#x}", e.code);
    let mut cur = Some(e);
    while let Some(x) = cur {
        s.push_str(&format!(" {} ({:#x})", x.text, x.code));
        cur = x.next.as_deref();
    }
    s
}

pub fn fault_response(srv: &Arc<Server>, soap12: bool, f: Fault) -> Response {
    let (code, string, detail) = match f {
        Fault::InvalidObject(id) => {
            let mut d = String::from("<vbox:InvalidObjectFault><badObjectID>");
            escape_text(&mut d, &id);
            d.push_str("</badObjectID></vbox:InvalidObjectFault>");
            ("Client", format!("VirtualBox error: Invalid managed object reference \"{id}\""), Some(d))
        }
        Fault::Runtime { this, error } => {
            let s = runtime_fault_string(&error);
            let info: ObjArc = Arc::new(ErrorInfoObj::new(error.clone()));
            let ctx = Ctx::new(srv.clone());
            let ws = crate::refs::split_ref(&this).map(|(w, _)| w).filter(|w| srv.refs.has_websession(*w));
            ctx.set_websession(ws);
            let rid = ctx.reference(&info);
            let d = format!(
                "<vbox:RuntimeFault><resultCode>{}</resultCode><returnval>{rid}</returnval></vbox:RuntimeFault>",
                error.code as i32
            );
            ("Client", s, Some(d))
        }
        Fault::Client(msg) => ("Client", msg, None),
    };
    let mut fs = String::new();
    escape_text(&mut fs, &string);
    let body = if soap12 {
        let sub = if code == "Client" { "Sender" } else { "Receiver" };
        format!(
            "<SOAP-ENV:Fault><SOAP-ENV:Code><SOAP-ENV:Value>SOAP-ENV:{sub}</SOAP-ENV:Value></SOAP-ENV:Code><SOAP-ENV:Reason><SOAP-ENV:Text xml:lang=\"en\">{fs}</SOAP-ENV:Text></SOAP-ENV:Reason>{}</SOAP-ENV:Fault>",
            detail.map(|d| format!("<SOAP-ENV:Detail>{d}</SOAP-ENV:Detail>")).unwrap_or_default()
        )
    } else {
        format!(
            "<SOAP-ENV:Fault><faultcode>SOAP-ENV:{code}</faultcode><faultstring>{fs}</faultstring>{}</SOAP-ENV:Fault>",
            detail.map(|d| format!("<detail>{d}</detail>")).unwrap_or_default()
        )
    };
    Response { status: 500, body: envelope(soap12, &body), soap12 }
}
