// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Just enough of the VMDK descriptor to follow snapshot chains and list the
//! files a disk uses. Image I/O lives in `oxy-storage`.
//!
//! Certain (public VMDK specification): text descriptor with `CID`,
//! `parentCID` (`ffffffff` = no parent), `parentFileNameHint`, `createType`,
//! extent lines `RW <sectors> <type> "<file>" [offset]`, `ddb.*` entries;
//! hosted sparse files start with the `KDMV` header whose
//! `descriptorOffset` / `descriptorSize` (sectors, little endian u64 at
//! bytes 28 and 36) locate an embedded descriptor.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result, io};
use crate::uuid::parse_vmware_uuid;

pub const NO_PARENT: u32 = 0xffff_ffff;
const MAX_DESCRIPTOR: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmdkExtent {
    pub access: String,
    pub sectors: u64,
    pub kind: String,
    pub file: Option<String>,
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VmdkDescriptor {
    pub version: Option<u32>,
    pub cid: Option<u32>,
    pub parent_cid: Option<u32>,
    pub create_type: String,
    pub parent_hint: Option<String>,
    pub extents: Vec<VmdkExtent>,
    /// `ddb.*` and other `key = value` lines, in order.
    pub fields: Vec<(String, String)>,
    /// True when read from inside a sparse extent.
    pub embedded: bool,
}

impl VmdkDescriptor {
    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let mut d = VmdkDescriptor::default();
        for line in text.lines() {
            let t = line.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some(ext) = parse_extent(t) {
                d.extents.push(ext);
                continue;
            }
            let Some((k, v)) = t.split_once('=') else { continue };
            let k = k.trim();
            let v = v.trim();
            let v = v.strip_prefix('"').map_or(v, |s| s.strip_suffix('"').unwrap_or(s));
            match k.to_ascii_lowercase().as_str() {
                "version" => d.version = v.parse().ok(),
                "cid" => d.cid = u32::from_str_radix(v, 16).ok(),
                "parentcid" => d.parent_cid = u32::from_str_radix(v, 16).ok(),
                "createtype" => d.create_type = v.to_string(),
                "parentfilenamehint" => d.parent_hint = Some(v.to_string()),
                _ => d.fields.push((k.to_string(), v.to_string())),
            }
        }
        if d.create_type.is_empty() && d.extents.is_empty() {
            return Err("no createType and no extents".into());
        }
        Ok(d)
    }

    /// Read a descriptor file, or the descriptor embedded in a sparse extent.
    pub fn read(path: &Path) -> Result<Self> {
        let mut f = std::fs::File::open(path).map_err(io(path))?;
        let mut head = [0u8; 512];
        let n = read_up_to(&mut f, &mut head).map_err(io(path))?;
        let not = |reason: &str| Error::NotDescriptor { path: path.to_path_buf(), reason: reason.to_string() };
        if n >= 4 && &head[..4] == b"KDMV" {
            if n < 44 {
                return Err(not("truncated sparse header"));
            }
            let off = u64::from_le_bytes(head[28..36].try_into().expect("8 bytes"));
            let size = u64::from_le_bytes(head[36..44].try_into().expect("8 bytes"));
            if off == 0 || size == 0 {
                return Err(not("sparse extent without an embedded descriptor"));
            }
            let len = size.saturating_mul(512).min(MAX_DESCRIPTOR);
            f.seek(SeekFrom::Start(off.saturating_mul(512))).map_err(io(path))?;
            let mut buf = vec![0u8; len as usize];
            let n = read_up_to(&mut f, &mut buf).map_err(io(path))?;
            buf.truncate(n);
            let text = String::from_utf8_lossy(&buf);
            let mut d = VmdkDescriptor::parse(&text).map_err(|r| not(&r))?;
            d.embedded = true;
            return Ok(d);
        }
        if n >= 4 && &head[..4] == b"COWD" {
            return Err(not("vmfsSparse extent; open its descriptor instead"));
        }
        let mut buf = head[..n].to_vec();
        f.by_ref().take(MAX_DESCRIPTOR).read_to_end(&mut buf).map_err(io(path))?;
        if buf.len() as u64 >= MAX_DESCRIPTOR {
            return Err(not("too large for a text descriptor"));
        }
        let text = String::from_utf8_lossy(&buf);
        VmdkDescriptor::parse(&text).map_err(|r| not(&r))
    }

    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    /// `ddb.uuid`.
    pub fn uuid(&self) -> Option<[u8; 16]> {
        self.field("ddb.uuid").and_then(parse_vmware_uuid).filter(|u| u.iter().any(|b| *b != 0))
    }

    pub fn has_parent(&self) -> bool {
        self.parent_cid.is_some_and(|p| p != NO_PARENT) || self.parent_hint.as_deref().is_some_and(|h| !h.is_empty())
    }

    /// Extent files resolved against the descriptor's directory.
    pub fn extent_paths(&self, descriptor: &Path) -> Vec<PathBuf> {
        let dir = descriptor.parent().unwrap_or(Path::new(""));
        self.extents.iter().filter_map(|e| e.file.as_deref()).map(|f| resolve_near(dir, f)).collect()
    }
}

fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn parse_extent(t: &str) -> Option<VmdkExtent> {
    let mut it = t.splitn(4, char::is_whitespace);
    let access = it.next()?;
    if !["RW", "RDONLY", "NOACCESS"].iter().any(|a| a.eq_ignore_ascii_case(access)) {
        return None;
    }
    let sectors: u64 = it.next()?.trim().parse().ok()?;
    let rest = it.collect::<Vec<_>>().join(" ");
    let rest = rest.trim();
    let (kind, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let rest = rest.trim();
    let (file, offset) = if let Some(q) = rest.strip_prefix('"') {
        let end = q.find('"')?;
        (Some(q[..end].to_string()), q[end + 1..].trim().parse().ok())
    } else {
        (None, None)
    };
    Some(VmdkExtent { access: access.to_string(), sectors, kind: kind.to_string(), file, offset })
}

/// A file name from a descriptor (or a parent hint), relative to `dir`.
/// Absolute Windows paths fall back to the bare file name next to the child.
pub fn resolve_near(dir: &Path, name: &str) -> PathBuf {
    let b = name.as_bytes();
    let windows_abs =
        (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || name.starts_with("\\\\");
    if windows_abs {
        let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
        return dir.join(base);
    }
    let p = Path::new(name);
    if p.is_absolute() {
        if p.exists() {
            return p.to_path_buf();
        }
        if let Some(base) = p.file_name() {
            let near = dir.join(base);
            if near.exists() {
                return near;
            }
        }
        return p.to_path_buf();
    }
    dir.join(name.replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor() {
        let d = VmdkDescriptor::parse(
            "# Disk DescriptorFile\nversion=1\nCID=1a2b3c4d\nparentCID=ffffffff\ncreateType=\"twoGbMaxExtentSparse\"\n\n# Extent description\nRW 8323072 SPARSE \"disk-s001.vmdk\"\nRW 4 FLAT \"x-flat.vmdk\" 0\n\nddb.uuid = \"60 00 C2 9b 6d 14 9e 1a-73 a4 aa 5d d3 19 b5 02\"\nddb.adapterType = \"lsilogic\"\n",
        )
        .unwrap();
        assert_eq!(d.cid, Some(0x1a2b3c4d));
        assert!(!d.has_parent());
        assert_eq!(d.extents.len(), 2);
        assert_eq!(d.extents[1].offset, Some(0));
        assert_eq!(d.field("ddb.adapterType"), Some("lsilogic"));
        assert!(d.uuid().is_some());
    }
}
