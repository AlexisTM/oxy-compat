// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Typed attribute access with VirtualBox's parsing rules.

use std::str::FromStr;

use vbox_model::Uuid;

use crate::error::{invalid, Result};
use crate::xml::Element;

pub(crate) fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Unsigned integer in decimal or 0x-prefixed hex, as RTStrToUInt32Ex with base 0.
pub(crate) fn parse_u64(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if s.len() > 1 && s.starts_with('0') && s.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        u64::from_str_radix(&s[1..], 8).ok()
    } else {
        s.parse().ok()
    }
}

pub(crate) fn parse_uuid(s: &str) -> Option<Uuid> {
    let t = s.trim();
    let t = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(t);
    Uuid::parse_str(t).ok()
}

pub(crate) fn fmt_uuid(u: &Uuid) -> String {
    format!("{{{}}}", u.hyphenated())
}

pub(crate) trait Attrs {
    fn el(&self) -> &Element;

    fn str_or(&self, name: &str, default: &str) -> String {
        self.el().attr(name).unwrap_or(default).to_string()
    }

    fn req_str(&self, name: &str) -> Result<String> {
        self.el()
            .attr(name)
            .map(str::to_string)
            .ok_or_else(|| invalid(&self.el().name, format!("required attribute '{name}' is missing")))
    }

    fn opt_bool(&self, name: &str) -> Result<Option<bool>> {
        match self.el().attr(name) {
            None => Ok(None),
            Some(v) => parse_bool(v)
                .map(Some)
                .ok_or_else(|| invalid(&self.el().name, format!("'{v}' in '{name}' is not a boolean"))),
        }
    }

    fn bool_or(&self, name: &str, default: bool) -> Result<bool> {
        Ok(self.opt_bool(name)?.unwrap_or(default))
    }

    fn opt_u64(&self, name: &str) -> Result<Option<u64>> {
        match self.el().attr(name) {
            None => Ok(None),
            Some(v) => parse_u64(v)
                .map(Some)
                .ok_or_else(|| invalid(&self.el().name, format!("'{v}' in '{name}' is not a number"))),
        }
    }

    fn opt_u32(&self, name: &str) -> Result<Option<u32>> {
        match self.opt_u64(name)? {
            None => Ok(None),
            Some(v) => u32::try_from(v)
                .map(Some)
                .map_err(|_| invalid(&self.el().name, format!("{v} in '{name}' does not fit 32 bits"))),
        }
    }

    fn u32_or(&self, name: &str, default: u32) -> Result<u32> {
        Ok(self.opt_u32(name)?.unwrap_or(default))
    }

    fn req_u32(&self, name: &str) -> Result<u32> {
        self.opt_u32(name)?
            .ok_or_else(|| invalid(&self.el().name, format!("required attribute '{name}' is missing")))
    }

    fn opt_i64(&self, name: &str) -> Result<Option<i64>> {
        match self.el().attr(name) {
            None => Ok(None),
            Some(v) => v
                .trim()
                .parse::<i64>()
                .map(Some)
                .map_err(|_| invalid(&self.el().name, format!("'{v}' in '{name}' is not a number"))),
        }
    }

    fn opt_uuid(&self, name: &str) -> Result<Option<Uuid>> {
        match self.el().attr(name) {
            None => Ok(None),
            Some(v) => parse_uuid(v)
                .map(Some)
                .ok_or_else(|| invalid(&self.el().name, format!("'{v}' in '{name}' is not a UUID"))),
        }
    }

    fn req_uuid(&self, name: &str) -> Result<Uuid> {
        self.opt_uuid(name)?
            .ok_or_else(|| invalid(&self.el().name, format!("required attribute '{name}' is missing")))
    }

    fn opt_enum<T: FromStr>(&self, name: &str) -> Result<Option<T>> {
        match self.el().attr(name) {
            None => Ok(None),
            Some(v) => v
                .parse::<T>()
                .map(Some)
                .map_err(|_| invalid(&self.el().name, format!("invalid value '{v}' in '{name}'"))),
        }
    }
}

impl Attrs for Element {
    fn el(&self) -> &Element {
        self
    }
}

/// Builder side: VirtualBox writes booleans as "true"/"false".
pub(crate) fn b(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}
