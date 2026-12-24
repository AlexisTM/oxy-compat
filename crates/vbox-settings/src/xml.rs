// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Minimal XML DOM: parse, query, and pretty print in the layout VirtualBox
//! writes (two space indent, one element per line, text inline).
//! Qualified names are kept verbatim ("vbox:Machine", "ovf:id").

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
    Comment(String),
    ProcessingInstruction(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// Comments and processing instructions before the root element.
    pub prolog: Vec<Node>,
    pub root: Element,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("XML error at line {line}, column {column}: {message}")]
pub struct XmlError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Self {
        Element { name: name.into(), attrs: Vec::new(), children: Vec::new() }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }

    /// Set or replace an attribute, keeping its position when replacing.
    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) -> &mut Self {
        let value = value.into();
        match self.attrs.iter_mut().find(|(k, _)| k == name) {
            Some(slot) => slot.1 = value,
            None => self.attrs.push((name.to_string(), value)),
        }
        self
    }

    pub fn with_attr(mut self, name: &str, value: impl Into<String>) -> Self {
        self.set_attr(name, value);
        self
    }

    pub fn remove_attr(&mut self, name: &str) -> Option<String> {
        let i = self.attrs.iter().position(|(k, _)| k == name)?;
        Some(self.attrs.remove(i).1)
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.elements().filter(move |e| e.name == name)
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.name == name)
    }

    /// Match on the local part of the name, ignoring any namespace prefix.
    pub fn local_name(&self) -> &str {
        local(&self.name)
    }

    pub fn child_local(&self, local_name: &str) -> Option<&Element> {
        self.elements().find(|e| e.local_name() == local_name)
    }

    pub fn children_local<'a>(&'a self, local_name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.elements().filter(move |e| e.local_name() == local_name)
    }

    /// Attribute by local name, ignoring the prefix ("ovf:id" matches "id").
    pub fn attr_local(&self, local_name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| local(k) == local_name).map(|(_, v)| v.as_str())
    }

    pub fn push(&mut self, e: Element) -> &mut Element {
        self.children.push(Node::Element(e));
        match self.children.last_mut() {
            Some(Node::Element(e)) => e,
            _ => unreachable!(),
        }
    }

    pub fn push_text(&mut self, t: impl Into<String>) {
        self.children.push(Node::Text(t.into()));
    }

    /// Concatenated text content of direct text children.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            if let Node::Text(t) = n {
                s.push_str(t);
            }
        }
        s
    }

    pub fn has_element_children(&self) -> bool {
        self.children.iter().any(|n| matches!(n, Node::Element(_)))
    }
}

pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

pub fn parse(input: &str) -> Result<Document, XmlError> {
    let mut p = Parser { s: input.as_bytes(), src: input, pos: 0 };
    p.parse_document()
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, message: impl Into<String>) -> XmlError {
        let before = &self.src[..self.pos.min(self.src.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        XmlError { line, column, message: message.into() }
    }

    fn starts(&self, pat: &str) -> bool {
        self.s[self.pos..].starts_with(pat.as_bytes())
    }

    fn skip_ws(&mut self) {
        while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn take_until(&mut self, end: &str) -> Result<&'a str, XmlError> {
        let rest = &self.src[self.pos..];
        let i = rest.find(end).ok_or_else(|| self.err(format!("missing '{end}'")))?;
        let out = &rest[..i];
        self.pos += i + end.len();
        Ok(out)
    }

    fn parse_document(&mut self) -> Result<Document, XmlError> {
        if self.starts("\u{feff}") {
            self.pos += 3;
        }
        let mut prolog = Vec::new();
        loop {
            self.skip_ws();
            if self.pos >= self.s.len() {
                return Err(self.err("no root element"));
            }
            if self.starts("<?") {
                self.pos += 2;
                let body = self.take_until("?>")?;
                if !body.starts_with("xml ") && body != "xml" {
                    prolog.push(Node::ProcessingInstruction(body.to_string()));
                }
            } else if self.starts("<!--") {
                self.pos += 4;
                prolog.push(Node::Comment(self.take_until("-->")?.to_string()));
            } else if self.starts("<!DOCTYPE") {
                self.skip_doctype()?;
            } else if self.starts("<") {
                break;
            } else {
                return Err(self.err("text before the root element"));
            }
        }
        let root = self.parse_element()?;
        loop {
            self.skip_ws();
            if self.pos >= self.s.len() {
                break;
            }
            if self.starts("<!--") {
                self.pos += 4;
                self.take_until("-->")?;
            } else if self.starts("<?") {
                self.pos += 2;
                self.take_until("?>")?;
            } else {
                return Err(self.err("content after the root element"));
            }
        }
        Ok(Document { prolog, root })
    }

    fn skip_doctype(&mut self) -> Result<(), XmlError> {
        let mut depth = 0i32;
        while self.pos < self.s.len() {
            match self.s[self.pos] {
                b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' if depth <= 0 => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => {}
            }
            self.pos += 1;
        }
        Err(self.err("unterminated DOCTYPE"))
    }

    fn parse_name(&mut self) -> Result<&'a str, XmlError> {
        let start = self.pos;
        while self.pos < self.s.len() {
            let c = self.s[self.pos];
            if c.is_ascii_whitespace() || matches!(c, b'=' | b'>' | b'/' | b'<' | b'"' | b'\'') {
                break;
            }
            self.pos += 1;
        }
        if start == self.pos {
            return Err(self.err("expected a name"));
        }
        Ok(&self.src[start..self.pos])
    }

    fn parse_element(&mut self) -> Result<Element, XmlError> {
        // Iterative to bound stack use on deep snapshot and medium trees.
        let mut stack: Vec<Element> = Vec::new();
        loop {
            if !self.starts("<") {
                return Err(self.err("expected '<'"));
            }
            self.pos += 1;
            let name = self.parse_name()?.to_string();
            let mut el = Element::new(name);
            let self_closing = loop {
                self.skip_ws();
                if self.starts("/>") {
                    self.pos += 2;
                    break true;
                }
                if self.starts(">") {
                    self.pos += 1;
                    break false;
                }
                let key = self.parse_name()?.to_string();
                self.skip_ws();
                if !self.starts("=") {
                    return Err(self.err(format!("attribute '{key}' without value")));
                }
                self.pos += 1;
                self.skip_ws();
                let q = *self.s.get(self.pos).ok_or_else(|| self.err("unexpected end"))?;
                if q != b'"' && q != b'\'' {
                    return Err(self.err("attribute value must be quoted"));
                }
                self.pos += 1;
                let raw = self.take_until(if q == b'"' { "\"" } else { "'" })?;
                let value = self.unescape(raw, true)?;
                if el.has_attr(&key) {
                    return Err(self.err(format!("duplicate attribute '{key}'")));
                }
                el.attrs.push((key, value));
            };
            if self_closing {
                if let Some(done) = self.close(&mut stack, el) {
                    return Ok(done);
                }
            } else {
                stack.push(el);
            }
            // Content until the next child start or our end tag.
            loop {
                if self.pos >= self.s.len() {
                    return Err(self.err("unexpected end of input"));
                }
                if self.starts("</") {
                    self.pos += 2;
                    let name = self.parse_name()?;
                    self.skip_ws();
                    if !self.starts(">") {
                        return Err(self.err("expected '>'"));
                    }
                    self.pos += 1;
                    let el = stack.pop().expect("open element");
                    if el.name != name {
                        return Err(self.err(format!("mismatched end tag '{name}' for '{}'", el.name)));
                    }
                    if let Some(done) = self.close(&mut stack, el) {
                        return Ok(done);
                    }
                } else if self.starts("<!--") {
                    self.pos += 4;
                    let c = self.take_until("-->")?.to_string();
                    stack.last_mut().expect("open element").children.push(Node::Comment(c));
                } else if self.starts("<![CDATA[") {
                    self.pos += 9;
                    let t = self.take_until("]]>")?.to_string();
                    push_text(stack.last_mut().expect("open element"), &t);
                } else if self.starts("<?") {
                    self.pos += 2;
                    let pi = self.take_until("?>")?.to_string();
                    stack.last_mut().expect("open element").children.push(Node::ProcessingInstruction(pi));
                } else if self.starts("<") {
                    break;
                } else {
                    let rest = &self.src[self.pos..];
                    let end = rest.find('<').unwrap_or(rest.len());
                    let raw = &rest[..end];
                    self.pos += end;
                    let t = self.unescape(raw, false)?;
                    push_text(stack.last_mut().expect("open element"), &t);
                }
            }
        }
    }

    /// Finish `el`: attach it to its parent, or return it when it is the root.
    fn close(&mut self, stack: &mut [Element], mut el: Element) -> Option<Element> {
        drop_layout_whitespace(&mut el);
        match stack.last_mut() {
            Some(parent) => {
                parent.children.push(Node::Element(el));
                None
            }
            None => Some(el),
        }
    }

    fn unescape(&self, raw: &str, attr: bool) -> Result<String, XmlError> {
        if !raw.contains('&') && !(attr && raw.contains(['\n', '\r', '\t'])) {
            return Ok(raw.to_string());
        }
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(i) = rest.find(['&', '\n', '\r', '\t']) {
            out.push_str(&rest[..i]);
            let c = rest.as_bytes()[i];
            if c != b'&' {
                // Attribute value normalisation: literal whitespace becomes a space.
                out.push(if attr { ' ' } else { c as char });
                rest = &rest[i + 1..];
                continue;
            }
            let semi = rest[i..].find(';').ok_or_else(|| self.err("unterminated entity"))?;
            let ent = &rest[i + 1..i + semi];
            match ent {
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "amp" => out.push('&'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    let v = u32::from_str_radix(&ent[2..], 16).map_err(|_| self.err("bad character reference"))?;
                    out.push(char::from_u32(v).ok_or_else(|| self.err("bad character reference"))?);
                }
                _ if ent.starts_with('#') => {
                    let v: u32 = ent[1..].parse().map_err(|_| self.err("bad character reference"))?;
                    out.push(char::from_u32(v).ok_or_else(|| self.err("bad character reference"))?);
                }
                _ => return Err(self.err(format!("unknown entity '&{ent};'"))),
            }
            rest = &rest[i + semi + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }
}

fn push_text(el: &mut Element, t: &str) {
    if let Some(Node::Text(prev)) = el.children.last_mut() {
        prev.push_str(t);
    } else {
        el.children.push(Node::Text(t.to_string()));
    }
}

/// Whitespace-only text between child elements is layout, not content.
fn drop_layout_whitespace(el: &mut Element) {
    if el.children.iter().any(|n| !matches!(n, Node::Text(_))) {
        el.children.retain(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
    }
}

pub fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(c),
        }
    }
}

pub fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

/// Serialize with an XML declaration, prolog comments and the root.
pub fn write_document(doc: &Document) -> String {
    let mut out = String::from("<?xml version=\"1.0\"?>\n");
    for n in &doc.prolog {
        write_node(n, 0, &mut out);
    }
    write_element(&doc.root, 0, &mut out);
    out
}

fn indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn write_node(n: &Node, level: usize, out: &mut String) {
    match n {
        Node::Element(e) => write_element(e, level, out),
        Node::Text(t) => {
            indent(level, out);
            escape_text(t.trim(), out);
            out.push('\n');
        }
        Node::Comment(c) => {
            indent(level, out);
            let _ = writeln!(out, "<!--{c}-->");
        }
        Node::ProcessingInstruction(p) => {
            indent(level, out);
            let _ = writeln!(out, "<?{p}?>");
        }
    }
}

pub fn write_element(e: &Element, level: usize, out: &mut String) {
    // Explicit stack: snapshot trees can be hundreds of levels deep.
    enum Step<'a> {
        Open(&'a Element, usize),
        Close(&'a Element, usize),
        Other(&'a Node, usize),
    }
    let mut stack = vec![Step::Open(e, level)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Open(e, level) => {
                indent(level, out);
                out.push('<');
                out.push_str(&e.name);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape_attr(v, out);
                    out.push('"');
                }
                if e.children.is_empty() {
                    out.push_str("/>\n");
                } else if e.children.iter().all(|n| matches!(n, Node::Text(_))) {
                    out.push('>');
                    escape_text(&e.text(), out);
                    out.push_str("</");
                    out.push_str(&e.name);
                    out.push_str(">\n");
                } else {
                    out.push_str(">\n");
                    stack.push(Step::Close(e, level));
                    for c in e.children.iter().rev() {
                        match c {
                            Node::Element(ce) => stack.push(Step::Open(ce, level + 1)),
                            other => stack.push(Step::Other(other, level + 1)),
                        }
                    }
                }
            }
            Step::Close(e, level) => {
                indent(level, out);
                out.push_str("</");
                out.push_str(&e.name);
                out.push_str(">\n");
            }
            Step::Other(n, level) => write_node(n, level, out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_write() {
        let doc = parse(
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<a x='1' y=\"&lt;&#65;&#x42;\">\n  <b/>\n  <c>t &amp; u</c><!--k--></a>",
        )
        .unwrap();
        assert_eq!(doc.prolog, vec![Node::Comment(" c ".into())]);
        assert_eq!(doc.root.attr("y"), Some("<AB"));
        assert_eq!(doc.root.child("c").unwrap().text(), "t & u");
        let out = write_document(&doc);
        assert_eq!(out, "<?xml version=\"1.0\"?>\n<!-- c -->\n<a x=\"1\" y=\"&lt;AB\">\n  <b/>\n  <c>t &amp; u</c>\n  <!--k-->\n</a>\n");
        assert_eq!(parse(&out).unwrap(), doc);
    }

    #[test]
    fn errors() {
        assert!(parse("<a><b></a>").is_err());
        assert!(parse("<a x=1/>").is_err());
        assert!(parse("<a/><b/>").is_err());
        assert!(parse("<a x='1' x='2'/>").is_err());
    }

    #[test]
    fn attr_newlines_round_trip() {
        let mut e = Element::new("a");
        e.set_attr("v", "l1\nl2\t\"q\"");
        let mut s = String::new();
        write_element(&e, 0, &mut s);
        assert_eq!(parse(&s).unwrap().root.attr("v"), Some("l1\nl2\t\"q\""));
    }
}
