// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Build-time code generator for the VirtualBox SOAP web service.
//!
//! Parses `VirtualBox.xidl` ([`parse`]) and emits the WSDL files
//! ([`wsdl`]) and the Rust API ([`rust`]): enums, result codes, one trait
//! per interface, structs for `wsmap="struct"` interfaces, the SOAP
//! (de)serializers and the dispatch table of every web-mapped operation.

pub mod model;
pub mod parse;
pub mod rust;
pub mod wsdl;

pub use model::*;
pub use parse::{parse, parse_wsdl, ParseError, Target};

/// The copy of `VirtualBox.xidl` in this folder; `idl/README.md` says where it is from.
pub const XIDL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/idl/VirtualBox.xidl");
