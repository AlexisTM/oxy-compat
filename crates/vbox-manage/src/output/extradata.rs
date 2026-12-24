// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `getextradata` output. VBoxManage has no sorting option: keys are printed
//! in the order GetExtraDataKeys returns them.

/// One extra data entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtraDataItem {
    pub key: String,
    pub value: String,
}

/// `getextradata <vm|global> <key>`. An empty value counts as not set.
pub fn value(value: Option<&str>) -> String {
    match value {
        Some(v) if !v.is_empty() => format!("Value: {v}\n"),
        _ => "No value set!\n".to_string(),
    }
}

/// `getextradata <vm|global> [enumerate]`.
pub fn enumerate(items: &[ExtraDataItem]) -> String {
    let mut out = String::new();
    for i in items {
        out.push_str("Key: ");
        out.push_str(&i.key);
        out.push_str(", Value: ");
        out.push_str(&i.value);
        out.push('\n');
    }
    out
}
