// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Runtime the generated API binds to: errors, faults, the per-request
//! context, the SOAP argument reader and response writer, value codecs.

pub mod base64;

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use roxmltree::Node;

use crate::api::{self, VboxObject};
use crate::server::Server;

pub type ObjArc = Arc<dyn VboxObject>;

/// Identity of a managed object: the same key in one websession maps to
/// the same reference, like VirtualBox reusing a MOR for a COM pointer.
pub trait Identity {
    fn identity(&self) -> String;
}

pub const E_NOTIMPL: u32 = 0x8000_4001;
pub const E_NOINTERFACE: u32 = 0x8000_4002;
pub const E_POINTER: u32 = 0x8000_4003;
pub const E_ABORT: u32 = 0x8000_4004;
pub const E_FAIL: u32 = 0x8000_4005;
pub const E_UNEXPECTED: u32 = 0x8000_FFFF;
pub const E_ACCESSDENIED: u32 = 0x8007_0005;
pub const E_INVALIDARG: u32 = 0x8007_0057;
pub const E_OUTOFMEMORY: u32 = 0x8007_000E;

/// A failed API call, carried to the client as `IVirtualBoxErrorInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub code: u32,
    pub text: String,
    /// Interface the error was raised on; filled by the dispatcher.
    pub interface: &'static str,
    /// Component (class) name, like VirtualBox's "Machine" or "Console".
    pub component: String,
    pub next: Option<Box<ApiError>>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: u32, text: impl Into<String>) -> ApiError {
        ApiError { code, text: text.into(), interface: "", component: String::new(), next: None }
    }

    pub fn not_impl(interface: &'static str, method: &'static str) -> ApiError {
        ApiError {
            code: E_NOTIMPL,
            text: format!("{interface}::{method} is not implemented on this host"),
            interface,
            component: component_of(interface),
            next: None,
        }
    }

    pub fn invalid_arg(text: impl Into<String>) -> ApiError {
        ApiError::new(E_INVALIDARG, text)
    }

    pub fn fail(text: impl Into<String>) -> ApiError {
        ApiError::new(E_FAIL, text)
    }

    pub fn code(code: crate::core::ResultCode, text: impl Into<String>) -> ApiError {
        ApiError::new(code.hresult(), text)
    }

    /// Attach the interface (and default component) the call was made on.
    pub fn within(mut self, interface: &'static str) -> ApiError {
        if self.interface.is_empty() {
            self.interface = interface;
        }
        if self.component.is_empty() {
            self.component = component_of(self.interface);
        }
        self
    }
}

/// `IMachine` -> `Machine`, as VirtualBox names the implementing class.
pub fn component_of(interface: &str) -> String {
    interface.strip_prefix('I').unwrap_or(interface).to_string()
}

impl From<crate::core::Error> for ApiError {
    fn from(e: crate::core::Error) -> ApiError {
        ApiError::new(e.code().hresult(), e.to_string())
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({:#010x})", self.text, self.code)
    }
}

/// A SOAP fault.
#[derive(Debug, Clone)]
pub enum Fault {
    /// `vbox:InvalidObjectFault` with the bad reference.
    InvalidObject(String),
    /// `vbox:RuntimeFault`; the error info object is created in the
    /// websession of `this`.
    Runtime { this: String, error: ApiError },
    /// Malformed request (`SOAP-ENV:Client`).
    Client(String),
}

impl Fault {
    pub fn client(msg: impl Into<String>) -> Fault {
        Fault::Client(msg.into())
    }
}

/// Per-request context.
pub struct Ctx {
    pub srv: Arc<Server>,
    websession: Cell<Option<u64>>,
}

impl Ctx {
    pub fn new(srv: Arc<Server>) -> Ctx {
        Ctx { srv, websession: Cell::new(None) }
    }

    pub fn core(&self) -> &Arc<crate::core::Core> {
        &self.srv.core
    }

    pub fn websession(&self) -> Option<u64> {
        self.websession.get()
    }

    pub fn set_websession(&self, id: Option<u64>) {
        self.websession.set(id);
    }

    /// Objects of `wsmap="global"` interfaces that are not hardcoded.
    pub fn global_object(&self, interface: &str) -> Result<ObjArc, Fault> {
        Err(Fault::Client(format!("no global object for {interface}")))
    }

    /// Reference for `obj` in the current websession ("" when none).
    pub fn reference(&self, obj: &ObjArc) -> String {
        match self.websession.get() {
            Some(ws) => self.srv.refs.register(ws, obj),
            None => String::new(),
        }
    }

    /// Resolve a reference; "" is a null object.
    pub fn resolve(&self, id: &str) -> Result<Option<ObjArc>, Fault> {
        if id.is_empty() {
            return Ok(None);
        }
        match self.srv.refs.lookup(id) {
            Some((ws, obj)) => {
                if self.websession.get().is_none() {
                    self.websession.set(Some(ws));
                }
                Ok(Some(obj))
            }
            None => Err(Fault::InvalidObject(id.to_string())),
        }
    }
}

impl ApiError {
    pub fn with_text(mut self, t: impl Into<String>) -> ApiError {
        self.text = t.into();
        self
    }
}

/// Text content of an element, "" when absent.
pub fn node_text<'a>(n: Option<Node<'a, '_>>) -> &'a str {
    n.and_then(|n| n.text()).unwrap_or("")
}

/// First child element named `name` (any namespace).
pub fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

pub fn read_vec<T: SoapValue>(ctx: &Ctx, n: Node<'_, '_>, name: &str) -> Result<Vec<T>, Fault> {
    n.children().filter(|c| c.is_element() && c.tag_name().name() == name).map(|c| T::read(ctx, Some(c))).collect()
}

pub fn read_bytes(n: Option<Node<'_, '_>>) -> Result<Vec<u8>, Fault> {
    base64::decode(node_text(n).trim()).ok_or_else(|| Fault::client("invalid base64 data"))
}

/// Arguments of one SOAP request element.
pub struct Reader<'a, 'i> {
    pub el: Node<'a, 'i>,
    this: RefCell<String>,
}

impl<'a, 'i> Reader<'a, 'i> {
    pub fn new(el: Node<'a, 'i>) -> Self {
        Reader { el, this: RefCell::new(String::new()) }
    }

    pub fn child(&self, name: &str) -> Option<Node<'a, 'i>> {
        child(self.el, name)
    }

    pub fn this_ref(&self) -> String {
        self.this.borrow().clone()
    }

    /// Resolve `_this`, selecting the websession of the call.
    pub fn this(&self, ctx: &Ctx) -> Result<ObjArc, Fault> {
        let id = node_text(self.child("_this")).trim().to_string();
        *self.this.borrow_mut() = id.clone();
        match self.srv_lookup(ctx, &id) {
            Some(o) => Ok(o),
            None => Err(Fault::InvalidObject(id)),
        }
    }

    fn srv_lookup(&self, ctx: &Ctx, id: &str) -> Option<ObjArc> {
        let (ws, obj) = ctx.srv.refs.lookup(id)?;
        ctx.set_websession(Some(ws));
        Some(obj)
    }

    pub fn arg<T: SoapValue>(&self, ctx: &Ctx, name: &str) -> Result<T, Fault> {
        T::read(ctx, self.child(name))
    }

    pub fn arg_vec<T: SoapValue>(&self, ctx: &Ctx, name: &str) -> Result<Vec<T>, Fault> {
        read_vec(ctx, self.el, name)
    }

    pub fn bytes(&self, name: &str) -> Result<Vec<u8>, Fault> {
        read_bytes(self.child(name))
    }

    /// `_this` does not implement the interface of the operation.
    pub fn unsupported(&self) -> Fault {
        Fault::InvalidObject(self.this_ref())
    }

    pub fn runtime(&self, _ctx: &Ctx, interface: &'static str, e: ApiError) -> Fault {
        Fault::Runtime { this: self.this_ref(), error: e.within(interface) }
    }
}

/// Response body writer; element names are unqualified like gSOAP's.
#[derive(Default)]
pub struct Writer {
    pub buf: String,
}

impl Writer {
    pub fn start(&mut self, name: &str) {
        self.buf.push('<');
        self.buf.push_str(name);
        self.buf.push('>');
    }

    pub fn end(&mut self, name: &str) {
        self.buf.push_str("</");
        self.buf.push_str(name);
        self.buf.push('>');
    }

    pub fn leaf(&mut self, name: &str, text: &str) {
        self.start(name);
        escape_text(&mut self.buf, text);
        self.end(name);
    }

    pub fn vec<T: SoapValue>(&mut self, ctx: &Ctx, name: &str, v: &[T]) {
        for x in v {
            x.write(ctx, self, name);
        }
    }

    pub fn bytes(&mut self, name: &str, v: &[u8]) {
        let s = base64::encode(v);
        self.leaf(name, &s);
    }
}

pub fn escape_text(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\r' | '\t') => {
                use std::fmt::Write;
                let _ = write!(out, "&#x{:x};", c as u32);
            }
            c => out.push(c),
        }
    }
}

/// A value that crosses the wire as one element.
pub trait SoapValue: Sized {
    fn read(ctx: &Ctx, node: Option<Node<'_, '_>>) -> Result<Self, Fault>;
    fn write(&self, ctx: &Ctx, w: &mut Writer, name: &str);
}

macro_rules! soap_num {
    ($($t:ty),*) => {$(
        impl SoapValue for $t {
            fn read(_ctx: &Ctx, node: Option<Node<'_, '_>>) -> Result<Self, Fault> {
                let t = node_text(node).trim();
                if t.is_empty() {
                    return Ok(<$t>::default());
                }
                t.parse::<$t>().map_err(|_| Fault::client(format!("invalid {} value '{}'", stringify!($t), t)))
            }
            fn write(&self, _ctx: &Ctx, w: &mut Writer, name: &str) {
                w.leaf(name, &self.to_string());
            }
        }
    )*};
}

soap_num!(u8, i16, u16, i32, u32, i64, u64, f32, f64);

impl SoapValue for bool {
    fn read(_ctx: &Ctx, node: Option<Node<'_, '_>>) -> Result<Self, Fault> {
        match node_text(node).trim() {
            "true" | "1" => Ok(true),
            "false" | "0" | "" => Ok(false),
            t => Err(Fault::client(format!("invalid boolean value '{t}'"))),
        }
    }

    fn write(&self, _ctx: &Ctx, w: &mut Writer, name: &str) {
        w.leaf(name, if *self { "true" } else { "false" });
    }
}

impl SoapValue for String {
    fn read(_ctx: &Ctx, node: Option<Node<'_, '_>>) -> Result<Self, Fault> {
        Ok(node_text(node).to_string())
    }

    fn write(&self, _ctx: &Ctx, w: &mut Writer, name: &str) {
        w.leaf(name, self);
    }
}

impl SoapValue for Option<ObjArc> {
    fn read(ctx: &Ctx, node: Option<Node<'_, '_>>) -> Result<Self, Fault> {
        ctx.resolve(node_text(node).trim())
    }

    fn write(&self, ctx: &Ctx, w: &mut Writer, name: &str) {
        let id = match self {
            Some(o) => ctx.reference(o),
            None => String::new(),
        };
        w.leaf(name, &id);
    }
}

/// Operations of `wscpp="hardcoded"` interfaces.
pub fn hardcoded(ctx: &Ctx, op: &str, r: &Reader<'_, '_>, w: &mut Writer) -> Result<(), Fault> {
    crate::server::hardcoded(ctx, op, r, w)
}

/// Interface UUID for error info, "" for unknown names.
pub fn interface_uuid(name: &str) -> &'static str {
    api::interface_info(name).map_or("", |i| i.uuid)
}

/// Generated xidl enums.
pub trait ApiEnum: Copy + PartialEq + 'static {
    fn all() -> &'static [Self];
    fn api_name(self) -> &'static str;
}
