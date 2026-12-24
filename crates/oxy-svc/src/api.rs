// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The VirtualBox API generated from `VirtualBox.xidl` by oxy-idl.
#![allow(clippy::all, non_snake_case, non_camel_case_types, dead_code, unused_variables)]

include!(concat!(env!("OUT_DIR"), "/vbox_api.rs"));

/// `vboxweb.wsdl`, byte-identical to what VirtualBox's XSLT pipeline makes.
pub const VBOXWEB_WSDL: &str = include_str!(concat!(env!("OUT_DIR"), "/vboxweb.wsdl"));

pub const VERSION_MAJOR: u32 = parse_u32(env!("OXY_VBOX_VERSION_MAJOR"));
pub const VERSION_MINOR: u32 = parse_u32(env!("OXY_VBOX_VERSION_MINOR"));
pub const VERSION_BUILD: u32 = parse_u32(env!("OXY_VBOX_VERSION_BUILD"));

const fn parse_u32(s: &str) -> u32 {
    let b = s.as_bytes();
    let mut v = 0u32;
    let mut i = 0;
    while i < b.len() {
        v = v * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    v
}
