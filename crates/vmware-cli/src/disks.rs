// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Disk files through the engine's converter.

use std::path::Path;

use oxy_client::Oxy;
use serde_json::Value;

use crate::{Res, fail};

pub fn info(oxy: &Oxy, path: &Path) -> Res<Value> {
    Ok(oxy.run(&["disk", "show", &path.to_string_lossy()])?)
}

pub fn virtual_size(oxy: &Oxy, path: &Path) -> Res<u64> {
    info(oxy, path)?.get("size").and_then(Value::as_u64).map(Ok).unwrap_or_else(|| fail(format!("{}: unknown disk size", path.display())))
}

/// Writes `src` (any format the engine reads) as a streamOptimized VMDK
/// for a disk on an `adapter` (`ide`, `buslogic`, `lsilogic`, `legacyESX`).
/// Returns the size of the file written.
pub fn to_stream_vmdk(oxy: &Oxy, src: &Path, dst: &Path, adapter: &str) -> Res<u64> {
    oxy.run(&["disk", "convert", &src.to_string_lossy(), &dst.to_string_lossy(), "--format", "vmdk", "--variant", "stream", "--adapter", adapter])?;
    Ok(std::fs::metadata(dst)?.len())
}

/// How a disk is written into a `.vmx` folder (`--diskMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskMode {
    Sparse,
    Flat,
    Stream,
}

impl DiskMode {
    pub fn parse(s: &str) -> Option<DiskMode> {
        Some(match s.to_ascii_lowercase().as_str() {
            "thin" | "sparse" | "monolithicsparse" | "twogbmaxextentsparse" | "sesparse" => DiskMode::Sparse,
            "thick" | "flat" | "monolithicflat" | "twogbmaxextentflat" | "eagerzeroedthick" | "preallocated" => DiskMode::Flat,
            "streamoptimized" => DiskMode::Stream,
            _ => return None,
        })
    }
}

/// The adapter type a VMDK records (`ddb.adapterType`), when it is one.
pub fn adapter_of(path: &Path) -> Option<String> {
    oxy_vmware::VmdkDescriptor::read(path).ok()?.field("ddb.adapterType").map(str::to_string)
}

/// Converts `src` to a VMDK of the given mode at `dst`.
pub fn convert(oxy: &Oxy, src: &Path, dst: &Path, mode: DiskMode, adapter: &str) -> Res<()> {
    match mode {
        DiskMode::Stream => {
            to_stream_vmdk(oxy, src, dst, adapter)?;
        }
        DiskMode::Sparse | DiskMode::Flat => {
            let s = src.to_string_lossy();
            let d = dst.to_string_lossy();
            let mut a = vec!["disk", "convert", s.as_ref(), d.as_ref(), "--format", "vmdk", "--adapter", adapter];
            if mode == DiskMode::Flat {
                a.push("--fixed");
            }
            oxy.run(&a)?;
        }
    }
    Ok(())
}

/// Gives unused space back through the engine. Flat and stream disks are
/// left as they are, as VMware leaves them.
pub fn compact(oxy: &Oxy, path: &Path) -> Res<()> {
    let ct = oxy_vmware::VmdkDescriptor::read(path).map(|d| d.create_type.to_ascii_lowercase()).unwrap_or_default();
    if ct.contains("flat") || ct == "vmfs" || ct.contains("stream") {
        return Ok(());
    }
    oxy.change_disk("compact", path, None)?;
    Ok(())
}
