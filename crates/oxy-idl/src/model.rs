// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The parsed form of `VirtualBox.xidl`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WsMap {
    Managed,
    Struct,
    Global,
    Suppress,
    Explicit,
}

impl WsMap {
    pub fn parse(s: &str) -> Option<WsMap> {
        Some(match s {
            "managed" => WsMap::Managed,
            "struct" => WsMap::Struct,
            "global" => WsMap::Global,
            "suppress" => WsMap::Suppress,
            "explicit" => WsMap::Explicit,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            WsMap::Managed => "managed",
            WsMap::Struct => "struct",
            WsMap::Global => "global",
            WsMap::Suppress => "suppress",
            WsMap::Explicit => "explicit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
    Return,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumConst {
    pub name: String,
    /// The `value` attribute exactly as written (decimal or `0x` hex).
    pub value_text: String,
    pub value: i64,
    pub suppressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enum {
    pub name: String,
    pub uuid: String,
    pub consts: Vec<EnumConst>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultCode {
    pub name: String,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub ty: String,
    pub readonly: bool,
    pub safearray: bool,
    pub suppressed: bool,
    /// `mod` attribute ("ptr", "string").
    pub modifier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub dir: Dir,
    pub safearray: bool,
    pub modifier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    pub params: Vec<Param>,
    pub suppressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    /// Base interface, or `$unknown` / `$errorinfo` / `$dispatched`.
    pub extends: String,
    pub uuid: String,
    pub wsmap: WsMap,
    /// `wscpp="hardcoded"`: implemented by the web service itself.
    pub hardcoded: bool,
    pub attributes: Vec<Attribute>,
    pub methods: Vec<Method>,
}

impl Interface {
    /// Whether the interface has SOAP operations (not struct, not suppressed).
    pub fn is_web_mapped(&self) -> bool {
        !matches!(self.wsmap, WsMap::Suppress | WsMap::Struct)
    }
}

/// Everything the generators need, in document order.
#[derive(Debug, Clone, Default)]
pub struct Idl {
    pub library_name: String,
    pub library_uuid: String,
    pub library_version: String,
    pub results: Vec<ResultCode>,
    pub enums: Vec<Enum>,
    pub interfaces: Vec<Interface>,
    /// `<interface name=".."/>` references inside `<class>` elements.
    pub class_interface_refs: Vec<String>,
}

impl Idl {
    pub fn interface(&self, name: &str) -> Option<&Interface> {
        self.interfaces.iter().find(|i| i.name == name)
    }

    pub fn enumeration(&self, name: &str) -> Option<&Enum> {
        self.enums.iter().find(|e| e.name == name)
    }

    pub fn is_suppressed_interface(&self, name: &str) -> bool {
        self.interface(name).is_some_and(|i| i.wsmap == WsMap::Suppress)
    }

    /// Base chain of `name`, most derived first, excluding pseudo bases.
    pub fn ancestry(&self, name: &str) -> Vec<&Interface> {
        let mut out = Vec::new();
        let mut cur = self.interface(name);
        while let Some(i) = cur {
            if out.iter().any(|x: &&Interface| x.name == i.name) {
                break;
            }
            out.push(i);
            cur = self.interface(&i.extends);
        }
        out
    }

    /// The `skipping attribute ... suppressed type` rule of websrv-wsdl.xsl.
    pub fn attribute_skipped(&self, a: &Attribute) -> bool {
        a.suppressed || self.is_suppressed_interface(&a.ty)
    }

    /// The `skipping method ...` rule of websrv-wsdl.xsl.
    pub fn method_skipped(&self, m: &Method) -> bool {
        m.suppressed || self.method_has_suppressed_params(m)
    }

    pub fn method_has_suppressed_params(&self, m: &Method) -> bool {
        m.params.iter().any(|p| self.is_suppressed_interface(&p.ty) || p.modifier.as_deref() == Some("ptr"))
    }

    /// Every SOAP operation in WSDL order: `(interface, operation name)`.
    pub fn operations(&self) -> Vec<Operation<'_>> {
        let mut ops = Vec::new();
        for i in self.interfaces.iter().filter(|i| i.is_web_mapped()) {
            for a in &i.attributes {
                if self.attribute_skipped(a) {
                    continue;
                }
                ops.push(Operation { interface: i, kind: OpKind::Getter(a) });
                if !a.readonly {
                    ops.push(Operation { interface: i, kind: OpKind::Setter(a) });
                }
            }
            for m in &i.methods {
                if !self.method_skipped(m) {
                    ops.push(Operation { interface: i, kind: OpKind::Method(m) });
                }
            }
        }
        ops
    }
}

#[derive(Debug, Clone, Copy)]
pub enum OpKind<'a> {
    Getter(&'a Attribute),
    Setter(&'a Attribute),
    Method(&'a Method),
}

#[derive(Debug, Clone, Copy)]
pub struct Operation<'a> {
    pub interface: &'a Interface,
    pub kind: OpKind<'a>,
}

impl Operation<'_> {
    /// Method part of the SOAP name: `getName`, `setName`, `createMachine`.
    pub fn method_name(&self) -> String {
        match self.kind {
            OpKind::Getter(a) => format!("get{}", capitalize(&a.name)),
            OpKind::Setter(a) => format!("set{}", capitalize(&a.name)),
            OpKind::Method(m) => m.name.clone(),
        }
    }

    /// `IMachine_getName`.
    pub fn soap_name(&self) -> String {
        format!("{}_{}", self.interface.name, self.method_name())
    }
}

/// XSLT `capitalize`: upper-case the first ASCII letter only.
pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}
