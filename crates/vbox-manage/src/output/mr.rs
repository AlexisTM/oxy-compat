// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Machine readable `key="value"` output helpers (outputMachineReadableXxx).

use std::fmt::Write;

fn needs_escaping(s: &str) -> bool {
    s.is_empty() || s.contains('"') || s.contains('\\')
}

fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
}

/// outputMachineReadableString. The name is quoted when `quote_name` is set or
/// it contains `=`; quotes and backslashes in name and value are escaped.
pub fn string(out: &mut String, name: &str, value: &str, quote_name: bool, newline: bool) {
    let quote_name = quote_name || name.contains('=');
    if quote_name {
        out.push('"');
    }
    if needs_escaping(name) {
        escape_into(out, name);
    } else {
        out.push_str(name);
    }
    if quote_name {
        out.push('"');
    }
    out.push_str("=\"");
    escape_into(out, value);
    out.push('"');
    if newline {
        out.push('\n');
    }
}

/// `name="value"\n` with escaping, the common case.
pub fn kv(out: &mut String, name: &str, value: &str) {
    string(out, name, value, false, true);
}

/// outputMachineReadableBool: `on` / `off`.
pub fn bool(out: &mut String, name: &str, value: bool) {
    let _ = writeln!(out, "{name}=\"{}\"", if value { "on" } else { "off" });
}

/// outputMachineReadableULong.
pub fn ulong(out: &mut String, name: &str, value: u32) {
    let _ = writeln!(out, "{name}=\"{value}\"");
}

/// outputMachineReadableLong64 (printed with %llu).
pub fn long64(out: &mut String, name: &str, value: i64) {
    let _ = writeln!(out, "{name}=\"{}\"", value as u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping() {
        let mut s = String::new();
        kv(&mut s, "name", "my \"vm\"\\x");
        string(&mut s, "a=b", "v", false, true);
        string(&mut s, "k", "", true, false);
        bool(&mut s, "acpi", true);
        assert_eq!(s, "name=\"my \\\"vm\\\"\\\\x\"\n\"a=b\"=\"v\"\n\"k\"=\"\"acpi=\"on\"\n");
    }
}
