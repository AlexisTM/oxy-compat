// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Machine files written by real VirtualBox releases, in the folder `OXY_IMAGES` names: each must
//! parse, and a write then read must give the same model, and a second write the same text.
//! Prints what each file describes. Files are only read.

use std::path::{Path, PathBuf};

use vbox_model::Machine;
use vbox_settings::{xml, MachineFile};

fn settings_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            settings_files(&p, out);
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("xml" | "vbox")) {
            out.push(p);
        }
    }
}

fn describe(m: &Machine) -> String {
    let h = &m.hardware;
    let mut s = format!(
        "  name={:?} ostype={:?} ram={}MB cpus={} chipset={:?} acpi={} ioapic={} vram={}MB graphics={:?} audio={}({:?}) hwvirt={}\n",
        m.name,
        m.os_type,
        h.memory.size_mb,
        h.cpu.count,
        h.platform.chipset,
        h.firmware.acpi,
        h.firmware.ioapic,
        h.display.vram_mb,
        h.display.controller,
        h.audio.enabled,
        h.audio.controller,
        h.cpu.x86.hw_virt_ex,
    );
    for c in &h.storage_controllers {
        s.push_str(&format!("  controller {:?} {:?} ports={}\n", c.name, c.kind, c.port_count));
        for a in &c.attachments {
            s.push_str(&format!("    {:?} {}:{} medium={:?}\n", a.kind, a.port, a.device, a.medium));
        }
    }
    for n in h.network_adapters.iter().filter(|n| n.enabled) {
        s.push_str(&format!("  nic slot={} {:?} attach={:?}\n", n.slot, n.kind, n.attachment));
    }
    s
}

fn diff(a: &str, b: &str) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    let mut out = String::new();
    for l in a.iter().filter(|l| !b.contains(l)) {
        out.push_str(&format!("    - {}\n", l.trim()));
    }
    for l in b.iter().filter(|l| !a.contains(l)) {
        out.push_str(&format!("    + {}\n", l.trim()));
    }
    out
}

#[test]
#[ignore = "NOT RUN: needs OXY_IMAGES, a folder of VirtualBox settings files"]
fn real_virtualbox_machine_files() {
    let mut files = Vec::new();
    let images = std::env::var_os("OXY_IMAGES").map(PathBuf::from).expect("NOT RUN: set OXY_IMAGES to a folder with .vbox or .xml settings files");
    settings_files(&images, &mut files);
    files.sort();
    assert!(!files.is_empty(), "NOT RUN: no settings files under {}", images.display());
    let mut failures = Vec::new();
    for p in &files {
        let text = std::fs::read_to_string(p).unwrap();
        let version = xml::parse(&text).ok().and_then(|d| d.root.attr("version").map(str::to_string)).unwrap_or_default();
        println!("== {} (version {version})", p.display());
        let first = match MachineFile::parse(&text) {
            Ok(f) => f,
            Err(e) => {
                println!("  PARSE FAILED: {e}");
                failures.push(format!("{}: {e}", p.display()));
                continue;
            }
        };
        print!("{}", describe(&first.machine));
        let written = first.to_xml();
        let wv = xml::parse(&written).ok().and_then(|d| d.root.attr("version").map(str::to_string)).unwrap_or_default();
        println!("  written as version {wv}");
        let second = match MachineFile::parse(&written) {
            Ok(f) => f,
            Err(e) => {
                println!("  RE-PARSE FAILED: {e}");
                failures.push(format!("{} re-read: {e}", p.display()));
                continue;
            }
        };
        if second.machine != first.machine {
            let d = diff(&format!("{:#?}", first.machine), &format!("{:#?}", second.machine));
            println!("  MODEL CHANGED by write and read:\n{d}");
            failures.push(format!("{}: model changed by a write and read", p.display()));
        }
        let again = second.to_xml();
        if again != written {
            println!("  SECOND WRITE DIFFERS:\n{}", diff(&written, &again));
            failures.push(format!("{}: second write differs", p.display()));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
