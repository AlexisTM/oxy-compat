// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Lossless codec for VMware dictionary files (`.vmx`, `.vmsd`, `.vmtx`,
//! `.vmxf` is XML and not handled here).
//!
//! Format, as widely observed in files written by Workstation, Fusion,
//! Player and ESXi:
//! - one `key = "value"` per line, `#` starts a comment line;
//! - keys are case-insensitive (`memsize` and `memSize` are the same key);
//! - `.encoding = "<charset>"` names the charset of the whole file, usually
//!   on the first line; files without it are UTF-8 when valid, else the
//!   host's legacy charset, taken here as windows-1252;
//! - inside quotes, characters are escaped as `|` plus two hex digits:
//!   `|22` is `"`, `|7C` is `|`, `|0A` a newline. Escapes of bytes 0x80 and
//!   above are decoded through the file charset.
//!
//! Best effort, not confirmed against VMware sources: duplicate keys resolve
//! to the last occurrence; unquoted values are accepted and a ` #` after an
//! unquoted value starts a trailing comment; `#` is not escaped on write.
//!
//! Every line keeps its original bytes. Unedited lines are written back
//! verbatim, so parse then write is byte-for-byte identical, including
//! comments, blank lines, malformed lines, line endings and a UTF-8 BOM.

use std::path::Path;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Eol {
    None,
    Lf,
    CrLf,
}

impl Eol {
    fn bytes(self) -> &'static [u8] {
        match self {
            Eol::None => b"",
            Eol::Lf => b"\n",
            Eol::CrLf => b"\r\n",
        }
    }
}

/// One `key = value` pair, key spelled as in the file, value unescaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone)]
struct Line {
    /// Original bytes without the line ending, `None` once edited.
    raw: Option<Vec<u8>>,
    /// Decoded text without the line ending.
    text: String,
    entry: Option<Entry>,
    eol: Eol,
}

#[derive(Debug, Clone)]
pub struct VmxFile {
    bom: bool,
    lines: Vec<Line>,
    encoding: &'static Encoding,
    default_eol: Eol,
    warnings: Vec<String>,
}

impl Default for VmxFile {
    fn default() -> Self {
        VmxFile::new()
    }
}

impl PartialEq for VmxFile {
    fn eq(&self, other: &Self) -> bool {
        self.to_bytes() == other.to_bytes()
    }
}

impl VmxFile {
    /// An empty UTF-8 file. Call `set(".encoding", ...)` to declare a charset.
    pub fn new() -> Self {
        VmxFile { bom: false, lines: Vec::new(), encoding: UTF_8, default_eol: Eol::Lf, warnings: Vec::new() }
    }

    /// Parse any bytes. Never fails: lines that are not entries are kept as
    /// opaque lines and reported in `warnings()`.
    pub fn parse(bytes: &[u8]) -> Self {
        let (bom, body) = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
            Some(rest) => (true, rest),
            None => (false, bytes),
        };
        let mut raw_lines: Vec<(&[u8], Eol)> = Vec::new();
        let mut rest = body;
        while !rest.is_empty() {
            match rest.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    let (line, eol) = match rest[..i].strip_suffix(b"\r") {
                        Some(l) => (l, Eol::CrLf),
                        None => (&rest[..i], Eol::Lf),
                    };
                    raw_lines.push((line, eol));
                    rest = &rest[i + 1..];
                }
                None => {
                    raw_lines.push((rest, Eol::None));
                    rest = &[];
                }
            }
        }

        let mut warnings = Vec::new();
        let declared = raw_lines.iter().find_map(|(l, _)| declared_encoding(l));
        let encoding = match &declared {
            Some(label) => match lookup_encoding(label) {
                Some(e) => e,
                None => {
                    let fallback = if std::str::from_utf8(body).is_ok() { UTF_8 } else { WINDOWS_1252 };
                    warnings.push(format!(
                        "unsupported .encoding \"{label}\", reading as {}; unedited lines are written back unchanged",
                        fallback.name()
                    ));
                    fallback
                }
            },
            None if std::str::from_utf8(body).is_ok() => UTF_8,
            None => WINDOWS_1252,
        };

        let default_eol = raw_lines.iter().map(|(_, e)| *e).find(|e| *e != Eol::None).unwrap_or(Eol::Lf);
        let mut lines = Vec::with_capacity(raw_lines.len());
        for (n, (raw, eol)) in raw_lines.into_iter().enumerate() {
            let (text, had_errors) = encoding.decode_without_bom_handling(raw);
            if had_errors {
                warnings.push(format!("line {}: bytes not valid in {}", n + 1, encoding.name()));
            }
            let text = text.into_owned();
            let entry = match parse_entry(&text, encoding) {
                Ok(e) => e,
                Err(why) => {
                    warnings.push(format!("line {}: {why}, kept as is", n + 1));
                    None
                }
            };
            lines.push(Line { raw: Some(raw.to_vec()), text, entry, eol });
        }
        VmxFile { bom, lines, encoding, default_eol, warnings }
    }

    pub fn load(path: &Path) -> std::io::Result<Self> {
        Ok(VmxFile::parse(&std::fs::read(path)?))
    }

    /// Atomic write (temp file, fsync, rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::atomic_write(path, &self.to_bytes())
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.lines.iter().map(|l| l.text.len() + 2).sum::<usize>() + 3);
        if self.bom {
            out.extend_from_slice(b"\xEF\xBB\xBF");
        }
        for l in &self.lines {
            match &l.raw {
                Some(raw) => out.extend_from_slice(raw),
                None => out.extend_from_slice(&encode(self.encoding, &l.text)),
            }
            out.extend_from_slice(l.eol.bytes());
        }
        out
    }

    /// Charset in use, by its WHATWG name ("UTF-8", "windows-1252", "Shift_JIS", ...).
    pub fn encoding(&self) -> &'static str {
        self.encoding.name()
    }

    /// Parse findings: malformed lines, undecodable bytes, unknown charsets.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Value of the last occurrence of `key`, compared case-insensitively.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().filter_map(|l| l.entry.as_ref()).find(|e| e.key.eq_ignore_ascii_case(key)).map(|e| e.value.as_str())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Key spelled as in the file, for the last occurrence.
    pub fn key_spelling(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().filter_map(|l| l.entry.as_ref()).find(|e| e.key.eq_ignore_ascii_case(key)).map(|e| e.key.as_str())
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(parse_bool)
    }

    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(|v| v.trim().parse().ok())
    }

    /// Every entry in file order, duplicates included.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.lines.iter().filter_map(|l| l.entry.as_ref())
    }

    /// Keys that occur more than once (lower case), in first-seen order.
    pub fn duplicate_keys(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut dups = Vec::new();
        for e in self.entries() {
            let k = e.key.to_ascii_lowercase();
            if !seen.insert(k.clone()) && !dups.contains(&k) {
                dups.push(k);
            }
        }
        dups
    }

    pub fn len(&self) -> usize {
        self.entries().count()
    }

    pub fn is_empty(&self) -> bool {
        self.entries().next().is_none()
    }

    /// Set `key`. An equal existing value is left untouched (duplicates
    /// included), so unchanged lines keep their bytes. Otherwise the last
    /// occurrence is updated in place and earlier duplicates are dropped. A new key goes after the last key of
    /// the same device (`scsi0:1.mode` after `scsi0:1.fileName`, else after
    /// `scsi0.*`), otherwise at the end. Setting `.encoding` transcodes the file.
    pub fn set(&mut self, key: &str, value: &str) {
        if key.eq_ignore_ascii_case(".encoding") {
            self.set_encoding(value);
            return;
        }
        if !can_encode(self.encoding, key) || !can_encode(self.encoding, value) {
            self.set_encoding("UTF-8");
        }
        self.set_raw(key, value);
    }

    fn set_raw(&mut self, key: &str, value: &str) {
        let idx: Vec<usize> =
            (0..self.lines.len()).filter(|&i| self.lines[i].entry.as_ref().is_some_and(|e| e.key.eq_ignore_ascii_case(key))).collect();
        if let Some((&last, earlier)) = idx.split_last() {
            let line = &mut self.lines[last];
            let entry = line.entry.as_mut().expect("filtered on entries");
            if entry.value == value {
                return;
            }
            entry.value = value.to_string();
            line.text = render(&entry.key, value);
            line.raw = None;
            for &i in earlier.iter().rev() {
                self.lines.remove(i);
            }
            return;
        }
        let at = self.insertion_point(key);
        let line = Line {
            raw: None,
            text: render(key, value),
            entry: Some(Entry { key: key.to_string(), value: value.to_string() }),
            eol: self.default_eol,
        };
        if at > 0 && self.lines[at - 1].eol == Eol::None {
            self.lines[at - 1].eol = self.default_eol;
        }
        self.lines.insert(at, line);
    }

    /// Remove every occurrence of `key`; returns how many lines went away.
    pub fn remove(&mut self, key: &str) -> usize {
        let before = self.lines.len();
        self.lines.retain(|l| !l.entry.as_ref().is_some_and(|e| e.key.eq_ignore_ascii_case(key)));
        before - self.lines.len()
    }

    /// Change the charset: `.encoding` is updated (or added first) and every
    /// line is re-encoded from its decoded text. Unknown labels are ignored
    /// with a warning.
    pub fn set_encoding(&mut self, label: &str) {
        let Some(enc) = lookup_encoding(label) else {
            self.warnings.push(format!("cannot switch to unsupported encoding \"{label}\""));
            return;
        };
        let lossless = self.lines.iter().all(|l| can_encode(enc, &l.text));
        let enc = if lossless { enc } else { UTF_8 };
        let name = if lossless { label.to_string() } else { "UTF-8".to_string() };
        if enc != self.encoding {
            for l in &mut self.lines {
                if l.raw.is_some() {
                    l.raw = Some(encode(enc, &l.text));
                }
            }
            self.encoding = enc;
        }
        if self.get(".encoding") == Some(name.as_str()) {
            return;
        }
        if self.contains(".encoding") {
            self.set_raw(".encoding", &name);
        } else {
            let eol = self.default_eol;
            self.lines.insert(
                0,
                Line { raw: None, text: render(".encoding", &name), entry: Some(Entry { key: ".encoding".into(), value: name }), eol },
            );
        }
    }

    /// Append a comment line (`# text`) at the end.
    pub fn push_comment(&mut self, text: &str) {
        let eol = self.default_eol;
        if let Some(last) = self.lines.last_mut()
            && last.eol == Eol::None
        {
            last.eol = eol;
        }
        if !can_encode(self.encoding, text) {
            self.set_encoding("UTF-8");
        }
        self.lines.push(Line { raw: None, text: format!("# {text}"), entry: None, eol });
    }

    /// Comment lines (text after `#`), in order.
    pub fn comments(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().filter(|l| l.entry.is_none()).filter_map(|l| l.text.trim_start().strip_prefix('#'))
    }

    fn insertion_point(&self, key: &str) -> usize {
        let group = key_group(key);
        let last_with =
            |pred: &dyn Fn(&str) -> bool| self.lines.iter().rposition(|l| l.entry.as_ref().is_some_and(|e| pred(key_group(&e.key))));
        if let Some(i) = last_with(&|g| g.eq_ignore_ascii_case(group)) {
            return i + 1;
        }
        let family = group.split(':').next().unwrap_or(group);
        if family.len() < group.len() {
            let fam_match = |g: &str| g.split(':').next().unwrap_or(g).eq_ignore_ascii_case(family);
            if let Some(i) = last_with(&fam_match) {
                return i + 1;
            }
        }
        let kind = family.trim_end_matches(|c: char| c.is_ascii_digit());
        if kind.len() < family.len() && !kind.is_empty() {
            let kind_match = |g: &str| {
                let gf = g.split(':').next().unwrap_or(g);
                let gk = gf.trim_end_matches(|c: char| c.is_ascii_digit());
                gk.len() < gf.len() && gk.eq_ignore_ascii_case(kind)
            };
            if let Some(i) = last_with(&kind_match) {
                return i + 1;
            }
        }
        self.lines.len()
    }
}

fn key_group(key: &str) -> &str {
    if key.starts_with('.') {
        return key;
    }
    key.split('.').next().unwrap_or(key)
}

fn declared_encoding(line: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(line).ok()?;
    let (k, v) = text.trim().split_once('=')?;
    if !k.trim().eq_ignore_ascii_case(".encoding") {
        return None;
    }
    let v = v.trim();
    let v = v.strip_prefix('"').map_or(v, |s| s.split('"').next().unwrap_or(s));
    Some(v.trim().to_string())
}

fn lookup_encoding(label: &str) -> Option<&'static Encoding> {
    let e = Encoding::for_label(label.trim().as_bytes())?;
    // encode() of the UTF-16 family emits UTF-8, which would corrupt the file.
    if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE || e == encoding_rs::REPLACEMENT {
        return None;
    }
    Some(e)
}

fn can_encode(enc: &'static Encoding, s: &str) -> bool {
    if enc == UTF_8 || s.is_ascii() {
        return true;
    }
    !enc.encode(s).2
}

fn encode(enc: &'static Encoding, s: &str) -> Vec<u8> {
    enc.encode(s).0.into_owned()
}

fn render(key: &str, value: &str) -> String {
    format!("{key} = \"{}\"", escape(value))
}

/// `|XX` escapes for `"`, `|` and control characters.
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' | '|' => out.push_str(&format!("|{:02X}", c as u32)),
            c if (c as u32) < 0x20 || c == '\x7f' => out.push_str(&format!("|{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Reverse of `escape`; `|` not followed by two hex digits stays literal.
/// Escaped bytes at or above 0x80 are decoded through `enc`.
pub fn unescape(value: &str, enc: &'static Encoding) -> String {
    if !value.contains('|') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut pending: Vec<u8> = Vec::new();
    let flush = |pending: &mut Vec<u8>, out: &mut String| {
        if !pending.is_empty() {
            out.push_str(&enc.decode_without_bom_handling(pending).0);
            pending.clear();
        }
    };
    let b = value.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'|' && i + 3 <= b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let byte = (hex_val(b[i + 1]) << 4) | hex_val(b[i + 2]);
            if byte >= 0x80 {
                pending.push(byte);
            } else {
                flush(&mut pending, &mut out);
                out.push(byte as char);
            }
            i += 3;
            continue;
        }
        flush(&mut pending, &mut out);
        let ch = value[i..].chars().next().expect("index on a char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut pending, &mut out);
    out
}

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c - b'A' + 10,
    }
}

fn parse_entry(text: &str, enc: &'static Encoding) -> Result<Option<Entry>, &'static str> {
    let t = text.trim();
    if t.is_empty() || t.starts_with('#') {
        return Ok(None);
    }
    let Some(eq) = t.find('=') else { return Err("no '='") };
    let key = t[..eq].trim();
    if key.is_empty() {
        return Err("empty key");
    }
    if key.chars().any(|c| c.is_whitespace() || c == '"') {
        return Err("invalid key");
    }
    let rest = t[eq + 1..].trim_start();
    let value = if let Some(q) = rest.strip_prefix('"') {
        match q.find('"') {
            Some(end) => &q[..end],
            None => return Err("unterminated quote"),
        }
    } else {
        let cut = rest.char_indices().find(|&(i, c)| c == '#' && i > 0 && rest[..i].ends_with(char::is_whitespace)).map(|(i, _)| i);
        cut.map_or(rest, |i| &rest[..i]).trim_end()
    };
    Ok(Some(Entry { key: key.to_string(), value: unescape(value, enc) }))
}

/// `TRUE`/`FALSE` as VMware writes them; also accepts yes/no, on/off, 1/0.
pub fn parse_bool(v: &str) -> Option<bool> {
    let v = v.trim();
    for t in ["true", "yes", "on", "1"] {
        if v.eq_ignore_ascii_case(t) {
            return Some(true);
        }
    }
    for f in ["false", "no", "off", "0"] {
        if v.eq_ignore_ascii_case(f) {
            return Some(false);
        }
    }
    None
}

pub fn fmt_bool(b: bool) -> &'static str {
    if b { "TRUE" } else { "FALSE" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(unescape("a|22b|7Cc|0Ad", UTF_8), "a\"b|c\nd");
        assert_eq!(unescape("x|zz|", UTF_8), "x|zz|");
        assert_eq!(unescape("|C3|A9", UTF_8), "é");
        assert_eq!(unescape("|E9", WINDOWS_1252), "é");
        assert_eq!(escape("a\"b|c\r\n"), "a|22b|7Cc|0D|0A");
        assert_eq!(unescape(&escape("q\"|\t\u{7f}é"), UTF_8), "q\"|\t\u{7f}é");
    }

    #[test]
    fn entries_and_set() {
        let src = b"# c\nfoo = \"1\"\r\nscsi0.present = \"TRUE\"\nscsi0:0.fileName = \"a.vmdk\"\nbad line\nFOO = \"2\"";
        let mut f = VmxFile::parse(src);
        assert_eq!(f.to_bytes(), src);
        assert_eq!(f.get("foo"), Some("2"));
        assert_eq!(f.warnings().len(), 1);
        f.set("foo", "2");
        assert_eq!(f.to_bytes(), src, "equal value is a no-op");
        f.set("scsi0:0.mode", "persistent");
        f.set("foo", "3");
        f.set("scsi1.present", "TRUE");
        let out = String::from_utf8(f.to_bytes()).unwrap();
        assert_eq!(
            out,
            "# c\nscsi0.present = \"TRUE\"\nscsi0:0.fileName = \"a.vmdk\"\nscsi0:0.mode = \"persistent\"\nscsi1.present = \"TRUE\"\nbad line\nFOO = \"3\""
        );
    }
}
