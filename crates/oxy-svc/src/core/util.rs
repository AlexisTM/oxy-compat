// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::path::{Component, Path, PathBuf};

use vbox_model::Uuid;

use super::error::{invalid_arg, io_err, Result};



/// Accepts plain, hyphenated and `{curly}` forms, like `Guid`.
pub fn parse_uuid(s: &str) -> Option<Uuid> {
    let t = s.trim();
    let t = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(t);
    if t.len() != 36 && t.len() != 32 {
        return None;
    }
    Uuid::parse_str(t).ok()
}

/// `sanitiseMachineFilename`: keep a safe whitelist, replace the rest with '_'.
pub fn sanitise_machine_filename(name: &str) -> String {
    let ok = |c: char| {
        matches!(c, ' ' | '(' | ')' | '-' | '.' | '0'..='9' | 'A'..='Z' | 'a'..='z' | '_')
            || ('\u{a0}'..='\u{d7af}').contains(&c)
    };
    let mut v: Vec<char> = name.chars().map(|c| if ok(c) { c } else { '_' }).collect();
    if v.is_empty() {
        return String::new();
    }
    if v[0] == '.' || v[0] == '-' {
        v[0] = '_';
    }
    let last = v.len() - 1;
    if v[last] == '.' {
        v[last] = '_';
    }
    for c in v.iter_mut() {
        if *c != ' ' {
            break;
        }
        *c = '_';
    }
    for i in (1..v.len()).rev() {
        if v[i] != ' ' {
            break;
        }
        v[i] = '_';
    }
    v.into_iter().collect()
}

/// Lexically normalised absolute path (`base` joined when relative).
pub fn absolute(path: &Path, base: &Path) -> PathBuf {
    let joined = if path.is_absolute() { path.to_path_buf() } else { base.join(path) };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `path` relative to `base` when it lies below it, else unchanged.
pub fn relative_if_under(path: &Path, base: &Path) -> PathBuf {
    match path.strip_prefix(base) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// `RTStrSimplePatternMultiMatch`: '|' separated patterns with '*' and '?'.
/// An empty pattern matches everything.
pub fn pattern_match(patterns: &str, s: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.split('|').any(|p| simple_match(p.as_bytes(), s.as_bytes()))
}

fn simple_match(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

pub(crate) fn check_name(name: &str, what: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(invalid_arg(format!("{what} name is invalid, must not be empty")));
    }
    Ok(())
}

/// Remove a file, ignoring "not found".
pub(crate) fn remove_file_quiet(p: &Path) -> Result<()> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_err(p)(e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitise() {
        assert_eq!(sanitise_machine_filename("my/vm:1"), "my_vm_1");
        assert_eq!(sanitise_machine_filename(".hidden."), "_hidden_");
        assert_eq!(sanitise_machine_filename("  a b  "), "__a b__");
        assert_eq!(sanitise_machine_filename("é"), "é");
    }

    #[test]
    fn patterns() {
        assert!(pattern_match("", "x"));
        assert!(pattern_match("/VirtualBox/*", "/VirtualBox/GuestInfo"));
        assert!(pattern_match("a|b*", "bcd"));
        assert!(!pattern_match("a?c", "abbc"));
        assert!(pattern_match("a?c", "abc"));
    }

    #[test]
    fn uuids() {
        let u = Uuid::new_v4();
        assert_eq!(parse_uuid(&format!("{{{}}}", u)), Some(u));
        assert_eq!(parse_uuid("not-a-uuid"), None);
    }
}
