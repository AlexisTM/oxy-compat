// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::path::PathBuf;

fn main() {
    // The copy in this repository, or another version's file inside its source tree.
    let xidl = std::env::var_os("VBOX_XIDL").map_or_else(|| PathBuf::from(oxy_idl::XIDL), PathBuf::from);
    println!("cargo:rerun-if-env-changed=VBOX_XIDL");
    println!("cargo:rerun-if-changed={}", xidl.display());
    let text = std::fs::read_to_string(&xidl).unwrap_or_else(|e| panic!("{}: {e}", xidl.display()));
    let idl = oxy_idl::parse_wsdl(&text).unwrap_or_else(|e| panic!("{}: {e}", xidl.display()));
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let opts = oxy_idl::rust::RustOptions { rt: "crate::rt".into(), api_module: "api".into() };
    std::fs::write(out.join("vbox_api.rs"), oxy_idl::rust::generate(&idl, &opts)).unwrap();
    std::fs::write(out.join("vboxweb.wsdl"), oxy_idl::wsdl::vboxweb_wsdl(&idl)).unwrap();

    // A source tree has it at src/VBox/Main/idl, and its version in Version.kmk at the top.
    let (mut major, mut minor, mut build) = (7u32, 2u32, 97u32);
    if let Some(root) = xidl.ancestors().nth(5) {
        let vk = root.join("Version.kmk");
        println!("cargo:rerun-if-changed={}", vk.display());
        if let Ok(t) = std::fs::read_to_string(&vk) {
            for line in t.lines() {
                let mut it = line.splitn(2, '=');
                let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
                let Ok(v) = v.trim().parse::<u32>() else { continue };
                match k.trim() {
                    "VBOX_VERSION_MAJOR" => major = v,
                    "VBOX_VERSION_MINOR" => minor = v,
                    "VBOX_VERSION_BUILD" => build = v,
                    _ => {}
                }
            }
        }
    }
    println!("cargo:rustc-env=OXY_VBOX_VERSION_MAJOR={major}");
    println!("cargo:rustc-env=OXY_VBOX_VERSION_MINOR={minor}");
    println!("cargo:rustc-env=OXY_VBOX_VERSION_BUILD={build}");
}
