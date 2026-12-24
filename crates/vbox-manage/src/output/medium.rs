// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Medium reports of VBoxManageDisk.cpp: `showmediuminfo` (also the per-medium
//! block of `list hdds|dvds|floppies`), the success lines of the medium
//! commands and the `mediumio cat --hex` dump.

use std::fmt::Write;

use crate::cmd::disk::{MediumType, MediumVariant};
use crate::values::Uuid;

/// MediumState_T.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediumState {
    NotCreated,
    Created,
    LockedRead,
    LockedWrite,
    Inaccessible,
    Creating,
    Deleting,
}

impl MediumState {
    pub fn text(self) -> &'static str {
        match self {
            MediumState::NotCreated => "not created",
            MediumState::Created => "created",
            MediumState::LockedRead => "locked read",
            MediumState::LockedWrite => "locked write",
            MediumState::Inaccessible => "inaccessible",
            MediumState::Creating => "creating",
            MediumState::Deleting => "deleting",
        }
    }
}

/// One VM using the medium, with the snapshots that reference it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediumVmUse {
    pub name: String,
    pub id: String,
    /// (snapshot name, snapshot UUID).
    pub snapshots: Vec<(String, String)>,
}

/// What showMediumInfo reads from an IMedium.
#[derive(Clone, Debug, PartialEq)]
pub struct MediumInfo {
    pub uuid: String,
    /// `None` when RefreshState failed: the report stops after the UUID lines
    /// and the caller prints the COM error.
    pub state: Option<MediumState>,
    pub last_access_error: String,
    pub description: String,
    pub medium_type: MediumType,
    pub auto_reset: bool,
    pub location: String,
    pub format: String,
    pub variant: MediumVariant,
    pub logical_size: i64,
    pub size: i64,
    /// (cipher, password id) when encrypted.
    pub encryption: Option<(String, String)>,
    pub properties: Vec<(String, String)>,
    /// Only the VMs FindMachine resolved.
    pub vms: Vec<MediumVmUse>,
    pub children: Vec<String>,
}

fn variant_text(v: MediumVariant) -> (&'static str, &'static str) {
    let kind = match v.0 & !(MediumVariant::FIXED | MediumVariant::DIFF) {
        MediumVariant::VMDK_SPLIT_2G => "split2G",
        MediumVariant::VMDK_STREAM_OPTIMIZED => "streamOptimized",
        MediumVariant::VMDK_ESX => "ESX",
        MediumVariant::STANDARD => "default",
        _ => "unknown",
    };
    let ty = if v.has(MediumVariant::FIXED) {
        "fixed"
    } else if v.has(MediumVariant::DIFF) {
        "differencing"
    } else {
        "dynamic"
    };
    (ty, kind)
}

/// showMediumInfo. `parent_uuid` is the parent's UUID, `"base"` for a base
/// hard disk, or `None` (DVD and floppy lists). `long` is true for
/// `showmediuminfo` and `list --long`.
pub fn show_medium_info(m: &MediumInfo, parent_uuid: Option<&str>, long: bool) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "UUID:           {}", m.uuid);
    if let Some(p) = parent_uuid {
        let _ = writeln!(o, "Parent UUID:    {p}");
    }
    let Some(state) = m.state else {
        return o;
    };
    let _ = writeln!(o, "State:          {}", state.text());
    if long && state == MediumState::Inaccessible {
        let _ = writeln!(o, "Access Error:   {}", m.last_access_error);
    }
    if long && !m.description.is_empty() {
        let _ = writeln!(o, "Description:    {}", m.description);
    }
    let is_diff = parent_uuid.is_some_and(|p| Uuid::parse(p).is_some());
    let ty = match m.medium_type {
        MediumType::Normal if is_diff => "normal (differencing)",
        MediumType::Normal => "normal (base)",
        MediumType::Immutable => "immutable",
        MediumType::Writethrough => "writethrough",
        MediumType::Shareable => "shareable",
        MediumType::Readonly => "readonly",
        MediumType::MultiAttach => "multiattach",
    };
    let _ = writeln!(o, "Type:           {ty}");
    if long && is_diff {
        let _ = writeln!(o, "Auto-Reset:     {}", if m.auto_reset { "on" } else { "off" });
    }
    let _ = writeln!(o, "Location:       {}", m.location);
    let _ = writeln!(o, "Storage format: {}", m.format);
    if long {
        let (ty, kind) = variant_text(m.variant);
        let _ = writeln!(o, "Format variant: {ty} {kind}");
    }
    let _ = writeln!(o, "Capacity:       {} MBytes", m.logical_size >> 20);
    if long {
        let _ = writeln!(o, "Size on disk:   {} MBytes", m.size >> 20);
    }
    match &m.encryption {
        Some((cipher, id)) => {
            o.push_str("Encryption:     enabled\n");
            if long {
                let _ = writeln!(o, "Cipher:         {cipher}");
                let _ = writeln!(o, "Password ID:    {id}");
            }
        }
        None => o.push_str("Encryption:     disabled\n"),
    }
    if long {
        for (i, (k, v)) in m.properties.iter().enumerate() {
            let lead = if i == 0 { "Property:       " } else { "                " };
            let _ = writeln!(o, "{lead}{k}={v}");
        }
        for (i, vm) in m.vms.iter().enumerate() {
            let lead = if i == 0 { "In use by VMs:  " } else { "                " };
            let _ = write!(o, "{lead}{} (UUID: {})", vm.name, vm.id);
            for (sn, sid) in &vm.snapshots {
                let _ = write!(o, " [{sn} (UUID: {sid})]");
            }
            o.push('\n');
        }
        for (i, c) in m.children.iter().enumerate() {
            let lead = if i == 0 { "Child UUIDs:    " } else { "                " };
            let _ = writeln!(o, "{lead}{c}");
        }
    }
    o
}

/// `createmedium` success line.
pub fn created_line(uuid: &str) -> String {
    format!("Medium created. UUID: {uuid}\n")
}

/// `clonemedium` success line.
pub fn cloned_line(format: &str, uuid: &str) -> String {
    format!("Clone medium created in format '{format}'. UUID: {uuid}\n")
}

/// `mediumproperty get` output.
pub fn property_get_line(name: &str, value: &str) -> String {
    format!("{name}={value}\n")
}

/// `modifymedium --move` success line.
pub fn moved_line(uuid: &str) -> String {
    format!("Move medium with UUID {uuid} finished\n")
}

/// `modifymedium --setlocation` success line.
pub fn set_location_line(uuid: &str) -> String {
    format!("Set new location of medium with UUID {uuid} finished\n")
}

/// `modifymedium --description` success line.
pub fn description_changed_line() -> &'static str {
    "Medium description has been changed.\n"
}

/// `checkmediumpwd` success line.
pub fn password_correct_line() -> &'static str {
    "The given password is correct\n"
}

/// The RTMsgError text when `--resize` (MB) would grow the medium past 1000
/// times its current size, or `None` when the resize is acceptable.
pub fn resize_sanity_error(logical_size: u64, new_size: u64) -> Option<String> {
    const MIB: u64 = 1024 * 1024;
    if new_size <= logical_size.wrapping_mul(1000) {
        return None;
    }
    Some(format!(
        "Error: Attempt to resize the medium from {}.{} MB to {}.{} MB. Use --resizebyte if this is intended!\n",
        logical_size / MIB,
        (logical_size % MIB) / (MIB / 10),
        new_size / MIB,
        (new_size % MIB) / (MIB / 10)
    ))
}

/// The two stderr lines `convertfromraw` prints before converting.
pub fn convert_from_raw_banner(src: &str, dst: &str, fixed: bool, size: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    format!(
        "Converting from raw image file=\"{src}\" to file=\"{dst}\"...\nCreating {} image with size {size} bytes ({}MB)...\n",
        if fixed { "fixed" } else { "dynamic" },
        size.div_ceil(MIB)
    )
}

/// `mediumio cat` warning text for an offset past the end.
pub fn cat_offset_warning(offset: u64, medium_size: u64) -> String {
    format!("Specified offset ({offset:#X}) is beyond the end of the medium ({medium_size:#X})")
}

/// `mediumio cat` error text for a short read (VirtualBox passes the counts
/// in this order).
pub fn cat_short_read_error(offset: u64, returned: usize, requested: usize) -> String {
    format!(
        "Expected read() at offset {offset} ({offset:#X}) to return {returned:#x} bytes, only got {requested:#x}!\n"
    )
}

/// The `mediumio cat --hex` dumper (hexdump -C style with `<ditto>` lines),
/// fed with the successive reads.
#[derive(Clone, Debug)]
pub struct HexDump {
    last: [u8; 16],
    last_len: usize,
    end_dup_check: u64,
    duplicates: u64,
}

impl HexDump {
    /// `count` is the byte count to dump after clamping to the medium size.
    pub fn new(count: u64) -> HexDump {
        HexDump { last: [0; 16], last_len: 0, end_dup_check: count.wrapping_sub(16), duplicates: 0 }
    }

    /// Appends the lines for one read of `data` at medium offset `off`.
    pub fn feed(&mut self, off: u64, data: &[u8], out: &mut String) {
        const W: u64 = 16;
        let end = off + data.len() as u64;
        let mut pos = off;
        let mut i = 0usize;
        let line = |i: usize| data.get(i..i + 16);
        while pos < end {
            let same_as_last = line(i).is_some_and(|l| l == self.last);
            let next_same = matches!((line(i), line(i + 16)), (Some(a), Some(b)) if a == b);
            let print = pos >= self.end_dup_check
                || self.last_len == 0
                || !same_as_last
                || (self.duplicates == 0 && (pos + W >= self.end_dup_check || !next_same));
            if print {
                if self.duplicates > 0 {
                    let _ = writeln!(out, "**********  <ditto x {}>", self.duplicates);
                    self.duplicates = 0;
                }
                let n = ((end - pos) as usize).min(16);
                let bytes = &data[i..i + n];
                let _ = write!(out, "{pos:012X}:");
                for (k, b) in bytes.iter().enumerate() {
                    out.push(if k & 7 != 0 || k == 0 { ' ' } else { '-' });
                    let _ = write!(out, "{b:02x}");
                }
                for _ in n..16 {
                    out.push_str("   ");
                }
                out.push(' ');
                for &b in bytes {
                    out.push(if (32..127).contains(&b) { b as char } else { '.' });
                }
                out.push('\n');
                self.last_len = n;
                self.last[..n].copy_from_slice(bytes);
            } else {
                self.duplicates += 1;
            }
            i += 16;
            pos += W;
        }
    }
}
