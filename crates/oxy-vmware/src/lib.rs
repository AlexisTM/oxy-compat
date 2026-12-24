// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! VMware machine files for the oxy engine: a lossless `.vmx` and `.vmsd`
//! codec, the guest OS id table, VMDK descriptors, the translation of a
//! `.vmx` into an engine machine file, and VMware-flavoured OVF.

pub mod codec;
pub mod error;
pub mod guestos;
pub mod ovf;
pub mod translate;
pub mod uuid;
pub mod vmdk;
pub mod vmsd;

pub use codec::{Entry, VmxFile};
pub use error::{Error, Result};
pub use translate::{Note, Translation, to_engine};
pub use vmdk::VmdkDescriptor;
pub use vmsd::{Vmsd, VmsdDisk, VmsdSnapshot};

/// Writes through a temporary file and a rename, so readers never see half a file.
pub fn atomic_write(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp{}", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}
