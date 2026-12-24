// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! WSDL generation mirroring websrv-wsdl.xsl and websrv-wsdl-service.xsl
//! as run by xsltproc (libxml2 indentation, comments included), so the
//! output is byte-identical to VirtualBox's `vboxweb.wsdl`.

use std::fmt::Write as _;

use crate::model::*;

pub const TARGET_NAMESPACE: &str = "http://www.virtualbox.org/";
pub const DEFAULT_LOCATION: &str = "http://localhost:18083/";

const REQ_MARKER: &str = "<<<<Request";
const RESP_MARKER: &str = "<<<<Response";

struct Out {
    buf: String,
}

impl Out {
    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.buf.push_str("  ");
        }
    }

    fn tag(&mut self, depth: usize, name: &str, attrs: &[(&str, &str)], empty: bool) {
        self.indent(depth);
        self.buf.push('<');
        self.buf.push_str(name);
        for (k, v) in attrs {
            let _ = write!(self.buf, " {k}=\"");
            escape_attr(&mut self.buf, v);
            self.buf.push('"');
        }
        self.buf.push_str(if empty { "/>\n" } else { ">\n" });
    }

    fn open(&mut self, depth: usize, name: &str, attrs: &[(&str, &str)]) {
        self.tag(depth, name, attrs, false);
    }

    fn empty(&mut self, depth: usize, name: &str, attrs: &[(&str, &str)]) {
        self.tag(depth, name, attrs, true);
    }

    fn close(&mut self, depth: usize, name: &str) {
        self.indent(depth);
        let _ = writeln!(self.buf, "</{name}>");
    }

    fn comment(&mut self, depth: usize, text: &str) {
        self.indent(depth);
        let _ = writeln!(self.buf, "<!--{text}-->");
    }
}

fn escape_attr(out: &mut String, v: &str) {
    for c in v.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// XML Schema type of an xidl type (`emitConvertedType`).
pub fn xsd_type(idl: &Idl, ifname: &str, methodname: &str, ty: &str) -> String {
    if ty == REQ_MARKER {
        return format!("vbox:{ifname}_{methodname}");
    }
    if ty == RESP_MARKER {
        return format!("vbox:{ifname}_{methodname}Response");
    }
    if let Some(x) = primitive_xsd(ty) {
        return format!("xsd:{x}");
    }
    match ty {
        "$unknown" | "global" | "managed" | "explicit" => return "xsd:string".into(),
        _ => {}
    }
    if idl.enumeration(ty).is_some() {
        return format!("vbox:{ty}");
    }
    match idl.interface(ty).map(|i| i.wsmap) {
        Some(WsMap::Struct) => format!("vbox:{ty}"),
        Some(WsMap::Global | WsMap::Managed | WsMap::Explicit) => "xsd:string".into(),
        Some(WsMap::Suppress) => panic!("type {ty} in {ifname}::{methodname} is suppressed"),
        None => panic!("unknown type {ty} in {ifname}::{methodname}"),
    }
}

/// `G_aSharedTypes` xmlname column.
pub fn primitive_xsd(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "octet" => "unsignedByte",
        "boolean" => "boolean",
        "short" => "short",
        "unsigned short" => "unsignedShort",
        "long" => "int",
        "unsigned long" => "unsignedInt",
        "long long" => "long",
        "unsigned long long" => "unsignedLong",
        "double" => "double",
        "float" => "float",
        "wstring" | "uuid" => "string",
        "result" => "unsignedInt",
        _ => return None,
    })
}

struct Gen<'a> {
    idl: &'a Idl,
    o: Out,
}

impl Gen<'_> {
    /// `convertTypeAndEmitPartOrElement`.
    #[allow(clippy::too_many_arguments)]
    fn part(&mut self, depth: usize, ifname: &str, method: &str, name: &str, ty: &str, safearray: bool, el: &str, attr: &str) {
        let t = if safearray && ty == "octet" { "xsd:string".to_string() } else { xsd_type(self.idl, ifname, method, ty) };
        if safearray && ty != "octet" {
            self.o.empty(depth, el, &[("name", name), ("minOccurs", "0"), ("maxOccurs", "unbounded"), (attr, &t)]);
        } else if safearray {
            self.o.empty(depth, el, &[("name", name), ("type", &t)]);
        } else {
            self.o.empty(depth, el, &[("name", name), (attr, &t)]);
        }
    }

    fn sequence(&mut self, depth: usize, elname: &str, body: impl FnOnce(&mut Self, usize) -> usize) {
        self.o.open(depth, "xsd:element", &[("name", elname)]);
        self.o.open(depth + 1, "xsd:complexType", &[]);
        let start = self.o.buf.len();
        self.o.open(depth + 2, "xsd:sequence", &[]);
        let after_open = self.o.buf.len();
        let n = body(self, depth + 3);
        if n == 0 {
            debug_assert_eq!(self.o.buf.len(), after_open);
            self.o.buf.truncate(start);
            self.o.empty(depth + 2, "xsd:sequence", &[]);
        } else {
            self.o.close(depth + 2, "xsd:sequence");
        }
        self.o.close(depth + 1, "xsd:complexType");
        self.o.close(depth, "xsd:element");
    }

    /// `emitRequestElements`.
    fn request_element(&mut self, depth: usize, i: &Interface, method: &str, params: &[Param], value: Option<&Attribute>) {
        let name = format!("{}_{}", i.name, method);
        self.sequence(depth, &name, |g, d| {
            let mut n = 0;
            if matches!(i.wsmap, WsMap::Managed | WsMap::Explicit) {
                g.part(d, &i.name, method, "_this", i.wsmap.as_str(), false, "xsd:element", "type");
                n += 1;
            }
            for p in params.iter().filter(|p| p.dir == Dir::In) {
                g.part(d, &i.name, method, &p.name, &p.ty, p.safearray, "xsd:element", "type");
                n += 1;
            }
            if let Some(a) = value {
                g.part(d, &i.name, method, &a.name, &a.ty, a.safearray, "xsd:element", "type");
                n += 1;
            }
            n
        });
    }

    /// `emitResultElements`.
    fn result_element(&mut self, depth: usize, i: &Interface, method: &str, params: &[Param], result: Option<&Attribute>) {
        let name = format!("{}_{}Response", i.name, method);
        self.sequence(depth, &name, |g, d| {
            let mut n = 0;
            if let Some(a) = result {
                g.part(d, &i.name, method, "returnval", &a.ty, a.safearray, "xsd:element", "type");
                return 1;
            }
            for p in params {
                match p.dir {
                    Dir::Out => g.part(d, &i.name, method, &p.name, &p.ty, p.safearray, "xsd:element", "type"),
                    Dir::Return => g.part(d, &i.name, method, "returnval", &p.ty, p.safearray, "xsd:element", "type"),
                    Dir::In => continue,
                }
                n += 1;
            }
            n
        });
    }

    fn attr_comment(&mut self, depth: usize, i: &Interface, a: &Attribute) {
        let kind = if a.readonly { "readonly" } else { "read/write" };
        self.o.comment(depth, &format!(" {kind} attribute {}::{}", i.name, a.name));
    }

    fn types(&mut self) {
        let idl = self.idl;
        self.o.comment(1, "\n  ******************************************************\n  *\n  * WSDL type definitions in XML Schema\n  *\n  ******************************************************\n");
        self.o.open(1, "wsdl:types", &[]);
        self.o.open(2, "xsd:schema", &[("targetNamespace", TARGET_NAMESPACE)]);
        self.o.comment(3, "\n      ******************************************************\n      * enumerations\n      ******************************************************\n");
        for e in &idl.enums {
            let mut c = format!(" enum: {} -\n            ", e.name);
            for k in &e.consts {
                let _ = write!(c, "{}: {} -\n            ", k.name, k.value_text);
            }
            self.o.comment(3, &c);
            self.o.open(3, "xsd:simpleType", &[("name", &e.name)]);
            self.o.open(4, "xsd:restriction", &[("base", "xsd:string")]);
            for k in &e.consts {
                self.o.empty(5, "xsd:enumeration", &[("value", &k.name)]);
            }
            self.o.close(4, "xsd:restriction");
            self.o.close(3, "xsd:simpleType");
        }
        self.o.comment(3, "\n      ******************************************************\n      * structs\n      ******************************************************\n");
        for i in idl.interfaces.iter().filter(|i| i.wsmap == WsMap::Struct) {
            self.o.comment(3, &format!(" interface {} as struct: ", i.name));
            self.o.open(3, "xsd:complexType", &[("name", &i.name)]);
            if i.attributes.is_empty() {
                self.o.empty(4, "xsd:sequence", &[]);
            } else {
                self.o.open(4, "xsd:sequence", &[]);
                for a in &i.attributes {
                    let t = xsd_type(idl, "", "", &a.ty);
                    self.o.empty(5, "xsd:element", &[("name", &a.name), ("type", &t)]);
                }
                self.o.close(4, "xsd:sequence");
            }
            self.o.close(3, "xsd:complexType");
        }
        self.o.comment(3, "\n      ******************************************************\n      * elements for message arguments (parts); generated for WSDL 'document' style\n      ******************************************************\n");
        for i in idl.interfaces.iter().filter(|i| i.is_web_mapped()) {
            self.o.comment(3, &format!("Interface {}", i.name));
            for a in &i.attributes {
                if idl.is_suppressed_interface(&a.ty) {
                    self.o.comment(3, &format!("skipping attribute {} for it is of a suppressed type", a.ty));
                    continue;
                }
                if a.suppressed {
                    self.o.comment(3, &format!("skipping attribute {} for it is suppressed", a.name));
                    continue;
                }
                self.attr_comment(3, i, a);
                let getter = format!("get{}", capitalize(&a.name));
                self.request_element(3, i, &getter, &[], None);
                self.result_element(3, i, &getter, &[], Some(a));
                if !a.readonly {
                    let setter = format!("set{}", capitalize(&a.name));
                    self.request_element(3, i, &setter, &[], Some(a));
                    self.result_element(3, i, &setter, &[], None);
                }
            }
            for m in &i.methods {
                self.o.comment(3, &format!(" method {}::{}", i.name, m.name));
                if !self.skip_method_comment(3, m) {
                    self.request_element(3, i, &m.name, &m.params, None);
                    self.result_element(3, i, &m.name, &m.params, None);
                }
            }
        }
        self.o.comment(3, "\n      ******************************************************\n      * faults\n      ******************************************************\n");
        self.o.open(3, "xsd:element", &[("name", "InvalidObjectFault")]);
        self.o.open(4, "xsd:complexType", &[]);
        self.o.open(5, "xsd:sequence", &[]);
        self.o.empty(6, "xsd:element", &[("name", "badObjectID"), ("type", "xsd:string")]);
        self.o.close(5, "xsd:sequence");
        self.o.close(4, "xsd:complexType");
        self.o.close(3, "xsd:element");
        self.o.open(3, "xsd:element", &[("name", "RuntimeFault")]);
        self.o.open(4, "xsd:complexType", &[]);
        self.o.open(5, "xsd:sequence", &[]);
        self.o.empty(6, "xsd:element", &[("name", "resultCode"), ("type", "xsd:int")]);
        self.o.empty(6, "xsd:element", &[("name", "returnval"), ("type", "xsd:string")]);
        self.o.close(5, "xsd:sequence");
        self.o.close(4, "xsd:complexType");
        self.o.close(3, "xsd:element");
        self.o.close(2, "xsd:schema");
        self.o.close(1, "wsdl:types");
    }

    /// Emits the skip comment and returns true when the method is skipped.
    fn skip_method_comment(&mut self, depth: usize, m: &Method) -> bool {
        if self.idl.method_has_suppressed_params(m) {
            self.o.comment(depth, &format!("skipping method {} for it has parameters with suppressed types", m.name));
            return true;
        }
        if m.suppressed {
            self.o.comment(depth, &format!("skipping method {} for it is suppressed", m.name));
            return true;
        }
        false
    }

    /// Emits the skip comment (with the attribute name) and returns true when skipped.
    fn skip_attr_comment(&mut self, depth: usize, a: &Attribute) -> bool {
        if self.idl.is_suppressed_interface(&a.ty) {
            self.o.comment(depth, &format!("skipping attribute {} for it is of a suppressed type", a.name));
            return true;
        }
        if a.suppressed {
            self.o.comment(depth, &format!("skipping attribute {} for it is suppressed", a.name));
            return true;
        }
        false
    }

    fn message_pair(&mut self, i: &Interface, method: &str) {
        let req = format!("{}_{}RequestMsg", i.name, method);
        let el = xsd_type(self.idl, &i.name, method, REQ_MARKER);
        self.o.open(1, "wsdl:message", &[("name", &req)]);
        self.o.empty(2, "wsdl:part", &[("name", "parameters"), ("element", &el)]);
        self.o.close(1, "wsdl:message");
        let res = format!("{}_{}ResultMsg", i.name, method);
        let el = xsd_type(self.idl, &i.name, method, RESP_MARKER);
        self.o.open(1, "wsdl:message", &[("name", &res)]);
        self.o.empty(2, "wsdl:part", &[("name", "parameters"), ("element", &el)]);
        self.o.close(1, "wsdl:message");
    }

    fn messages(&mut self) {
        let idl = self.idl;
        self.o.open(1, "wsdl:message", &[("name", "InvalidObjectFaultMsg")]);
        self.o.empty(2, "wsdl:part", &[("name", "fault"), ("element", "vbox:InvalidObjectFault")]);
        self.o.close(1, "wsdl:message");
        self.o.open(1, "wsdl:message", &[("name", "RuntimeFaultMsg")]);
        self.o.empty(2, "wsdl:part", &[("name", "fault"), ("element", "vbox:RuntimeFault")]);
        self.o.close(1, "wsdl:message");
        self.o.comment(1, "\n  ******************************************************\n  *\n  * messages for all interfaces\n  *\n  ******************************************************\n");
        for i in &idl.interfaces {
            self.o.comment(
                1,
                &format!(
                    "\n        *************************************\n        messages for interface {}\n        *************************************\n      ",
                    i.name
                ),
            );
            if !i.is_web_mapped() {
                continue;
            }
            for a in &i.attributes {
                if self.skip_attr_comment(1, a) {
                    continue;
                }
                self.attr_comment(1, i, a);
                self.message_pair(i, &format!("get{}", capitalize(&a.name)));
                if !a.readonly {
                    self.message_pair(i, &format!("set{}", capitalize(&a.name)));
                }
            }
            for m in &i.methods {
                self.o.comment(1, &format!(" method {}::{}", i.name, m.name));
                if !self.skip_method_comment(1, m) {
                    self.message_pair(i, &m.name);
                }
            }
        }
    }

    fn operation(&mut self, i: &Interface, method: &str, soap: bool) {
        let name = format!("{}_{}", i.name, method);
        self.o.open(2, "wsdl:operation", &[("name", &name)]);
        if soap {
            self.o.empty(3, "soap:operation", &[("soapAction", ""), ("style", "document")]);
            for dir in ["wsdl:input", "wsdl:output"] {
                self.o.open(3, dir, &[]);
                self.o.empty(4, "soap:body", &[("use", "literal")]);
                self.o.close(3, dir);
            }
            for f in ["InvalidObjectFault", "RuntimeFault"] {
                self.o.open(3, "wsdl:fault", &[("name", f)]);
                self.o.empty(4, "soap:fault", &[("name", f), ("use", "literal")]);
                self.o.close(3, "wsdl:fault");
            }
        } else {
            self.o.empty(3, "wsdl:input", &[("message", &format!("vbox:{name}RequestMsg"))]);
            self.o.empty(3, "wsdl:output", &[("message", &format!("vbox:{name}ResultMsg"))]);
            self.o.empty(3, "wsdl:fault", &[("name", "InvalidObjectFault"), ("message", "vbox:InvalidObjectFaultMsg")]);
            self.o.empty(3, "wsdl:fault", &[("name", "RuntimeFault"), ("message", "vbox:RuntimeFaultMsg")]);
        }
        self.o.close(2, "wsdl:operation");
    }

    fn operations(&mut self, soap: bool) {
        let idl = self.idl;
        for i in &idl.interfaces {
            self.o.comment(
                2,
                &format!(
                    "\n          *************************************\n          operations in portType for interface {}\n          *************************************\n        ",
                    i.name
                ),
            );
            if !i.is_web_mapped() {
                continue;
            }
            for a in &i.attributes {
                if self.skip_attr_comment(2, a) {
                    continue;
                }
                self.operation(i, &format!("get{}", capitalize(&a.name)), soap);
                if !a.readonly {
                    self.operation(i, &format!("set{}", capitalize(&a.name)), soap);
                }
            }
            for m in &i.methods {
                if !self.skip_method_comment(2, m) {
                    self.operation(i, &m.name, soap);
                }
            }
        }
    }
}

/// `vboxweb.wsdl`.
pub fn vboxweb_wsdl(idl: &Idl) -> String {
    let mut g = Gen { idl, o: Out { buf: String::with_capacity(4 << 20) } };
    g.o.buf.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    g.o.comment(0, "\n  DO NOT EDIT! This is a generated file.\n  Generated from: src/VBox/Main/idl/VirtualBox.xidl (VirtualBox's interface definitions in XML)\n  Generator: src/VBox/Main/webservice/websrv-wsdl.xsl\n");
    g.o.open(
        0,
        "wsdl:definitions",
        &[
            ("xmlns:wsdl", "http://schemas.xmlsoap.org/wsdl/"),
            ("xmlns:xsd", "http://www.w3.org/2001/XMLSchema"),
            ("xmlns:soap", "http://schemas.xmlsoap.org/wsdl/soap/"),
            ("xmlns:vbox", TARGET_NAMESPACE),
            ("name", "VirtualBox"),
            ("targetNamespace", TARGET_NAMESPACE),
        ],
    );
    g.types();
    g.messages();
    g.o.comment(1, "\n      ******************************************************\n      *\n      * one portType for all interfaces\n      *\n      ******************************************************\n    ");
    g.o.open(1, "wsdl:portType", &[("name", "vboxPortType")]);
    g.operations(false);
    g.o.close(1, "wsdl:portType");
    g.o.comment(1, "\n      ******************************************************\n      *\n      * one binding for all interfaces\n      *\n      ******************************************************\n    ");
    g.o.open(1, "wsdl:binding", &[("name", "vboxBinding"), ("type", "vbox:vboxPortType")]);
    g.o.empty(2, "soap:binding", &[("style", "document"), ("transport", "http://schemas.xmlsoap.org/soap/http")]);
    g.operations(true);
    g.o.close(1, "wsdl:binding");
    g.o.close(0, "wsdl:definitions");
    g.o.buf
}

/// `vboxwebService.wsdl` with the given SOAP address.
pub fn vboxweb_service_wsdl(location: &str) -> String {
    let mut o = Out { buf: String::new() };
    o.buf.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    o.comment(0, "\n  DO NOT EDIT! This is a generated file.\n  Generated from: src/VBox/Main/idl/VirtualBox.xidl (VirtualBox's generic pseudo-IDL file)\n  Generator: src/VBox/Main/webservice/websrv-wsdl-service.xsl\n");
    o.open(
        0,
        "definitions",
        &[
            ("xmlns:interface", "urn:vbox"),
            ("xmlns:soap", "http://schemas.xmlsoap.org/wsdl/soap/"),
            ("xmlns:vbox", TARGET_NAMESPACE),
            ("xmlns", "http://schemas.xmlsoap.org/wsdl/"),
            ("name", "VirtualBox"),
            ("targetNamespace", "http://www.virtualbox.org/Service"),
        ],
    );
    o.empty(1, "import", &[("location", "vboxweb.wsdl"), ("namespace", TARGET_NAMESPACE)]);
    o.open(1, "service", &[("name", "vboxService")]);
    o.open(2, "port", &[("binding", "vbox:vboxBinding"), ("name", "vboxServicePort")]);
    o.empty(3, "soap:address", &[("location", location)]);
    o.close(2, "port");
    o.close(1, "service");
    o.close(0, "definitions");
    o.buf
}
