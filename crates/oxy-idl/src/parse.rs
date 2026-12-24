// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `VirtualBox.xidl` reader.

use roxmltree::{Document, Node, ParsingOptions};

use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("xidl is not well-formed XML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("{element} at byte {pos}: {msg}")]
    Invalid { element: String, pos: usize, msg: String },
}

/// Which `<if target="...">` sections to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// Keep only sections for this target (the web service uses "wsdl").
    Only(&'a str),
    /// Keep every section, for raw counting.
    All,
}

/// Parse the xidl as the web service sees it (`<if target="wsdl">` only),
/// which is what platform-xidl.xsl hands to the WSDL stylesheets.
pub fn parse_wsdl(text: &str) -> Result<Idl, ParseError> {
    parse(text, Target::Only("wsdl"))
}

pub fn parse(text: &str, target: Target<'_>) -> Result<Idl, ParseError> {
    let opts = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    let doc = Document::parse_with_options(text, opts)?;
    let mut idl = Idl::default();
    let root = doc.root_element();
    if root.tag_name().name() != "idl" {
        return Err(invalid(root, "root element is not <idl>"));
    }
    walk(root, target, &mut idl)?;
    Ok(idl)
}

fn invalid(n: Node<'_, '_>, msg: impl Into<String>) -> ParseError {
    ParseError::Invalid { element: n.tag_name().name().to_string(), pos: n.range().start, msg: msg.into() }
}

fn req<'a>(n: Node<'a, '_>, attr: &str) -> Result<&'a str, ParseError> {
    n.attribute(attr).ok_or_else(|| invalid(n, format!("missing attribute '{attr}'")))
}

fn yes(n: Node<'_, '_>, attr: &str) -> bool {
    n.attribute(attr) == Some("yes")
}

pub fn parse_int(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok()? as i64,
        None => t.parse::<u64>().ok()? as i64,
    };
    Some(if neg { -v } else { v })
}

fn walk(node: Node<'_, '_>, target: Target<'_>, idl: &mut Idl) -> Result<(), ParseError> {
    for c in node.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "if" => {
                let t = req(c, "target")?;
                if matches!(target, Target::All) || target == Target::Only(t) {
                    walk(c, target, idl)?;
                }
            }
            "library" => {
                idl.library_name = c.attribute("name").unwrap_or_default().to_string();
                idl.library_uuid = c.attribute("uuid").unwrap_or_default().to_string();
                idl.library_version = c.attribute("version").unwrap_or_default().to_string();
                walk(c, target, idl)?;
            }
            "application" => walk(c, target, idl)?,
            "module" => {
                for cls in c.children().filter(|n| n.has_tag_name("class")) {
                    for r in cls.children().filter(|n| n.has_tag_name("interface")) {
                        idl.class_interface_refs.push(req(r, "name")?.to_string());
                    }
                }
            }
            "result" => {
                let name = req(c, "name")?;
                let v = c.attribute("value").and_then(parse_int).ok_or_else(|| invalid(c, "bad result value"))?;
                idl.results.push(ResultCode { name: name.to_string(), value: v as u32 });
            }
            "enum" => idl.enums.push(parse_enum(c, target)?),
            "interface" => idl.interfaces.push(parse_interface(c, target)?),
            _ => {}
        }
    }
    Ok(())
}

/// Children of `n` with `<if>` sections resolved for `target`.
fn children<'a, 'i>(n: Node<'a, 'i>, target: Target<'_>) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    for c in n.children().filter(Node::is_element) {
        if c.has_tag_name("if") {
            let t = c.attribute("target").unwrap_or_default();
            if matches!(target, Target::All) || target == Target::Only(t) {
                out.extend(children(c, target));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_enum(n: Node<'_, '_>, target: Target<'_>) -> Result<Enum, ParseError> {
    let mut consts = Vec::new();
    for c in children(n, target).into_iter().filter(|c| c.has_tag_name("const")) {
        let value_text = req(c, "value")?.to_string();
        let value = parse_int(&value_text).ok_or_else(|| invalid(c, format!("bad const value '{value_text}'")))?;
        consts.push(EnumConst {
            name: req(c, "name")?.to_string(),
            value_text,
            value,
            suppressed: c.attribute("wsmap") == Some("suppress"),
        });
    }
    Ok(Enum { name: req(n, "name")?.to_string(), uuid: n.attribute("uuid").unwrap_or_default().to_string(), consts })
}

fn parse_interface(n: Node<'_, '_>, target: Target<'_>) -> Result<Interface, ParseError> {
    let name = req(n, "name")?.to_string();
    let wsmap_s = req(n, "wsmap")?;
    let wsmap = WsMap::parse(wsmap_s).ok_or_else(|| invalid(n, format!("interface {name} has invalid wsmap '{wsmap_s}'")))?;
    let mut attributes = Vec::new();
    let mut methods = Vec::new();
    for c in children(n, target) {
        match c.tag_name().name() {
            "attribute" => attributes.push(Attribute {
                name: req(c, "name")?.to_string(),
                ty: req(c, "type")?.to_string(),
                readonly: yes(c, "readonly"),
                safearray: yes(c, "safearray"),
                suppressed: c.attribute("wsmap") == Some("suppress"),
                modifier: c.attribute("mod").map(str::to_string),
            }),
            "method" => {
                let mut params = Vec::new();
                for p in children(c, target).into_iter().filter(|p| p.has_tag_name("param")) {
                    let dir = match req(p, "dir")? {
                        "in" => Dir::In,
                        "out" => Dir::Out,
                        "return" => Dir::Return,
                        d => return Err(invalid(p, format!("bad param dir '{d}'"))),
                    };
                    params.push(Param {
                        name: req(p, "name")?.to_string(),
                        ty: req(p, "type")?.to_string(),
                        dir,
                        safearray: yes(p, "safearray"),
                        modifier: p.attribute("mod").map(str::to_string),
                    });
                }
                methods.push(Method {
                    name: req(c, "name")?.to_string(),
                    params,
                    suppressed: c.attribute("wsmap") == Some("suppress"),
                });
            }
            _ => {}
        }
    }
    Ok(Interface {
        extends: req(n, "extends")?.to_string(),
        uuid: n.attribute("uuid").unwrap_or_default().to_string(),
        hardcoded: n.attribute("wscpp") == Some("hardcoded"),
        name,
        wsmap,
        attributes,
        methods,
    })
}
