// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! `.vmsd` snapshot metadata.
//!
//! Same dictionary syntax as `.vmx`. Keys, as widely observed:
//! `snapshot.lastUID`, `snapshot.current` (uid), `snapshot.numSnapshots`,
//! and per slot N: `snapshotN.uid`, `.parent` (uid, absent on roots),
//! `.displayName`, `.description`, `.filename` (the `.vmsn`),
//! `.createTimeHigh` / `.createTimeLow`, `.numDisks`, `.diskM.fileName`
//! (the disk that was current when the snapshot was taken, i.e. the one
//! frozen by it) and `.diskM.node` (`scsi0:0`).
//!
//! Best effort: the creation time is taken as microseconds since the Unix
//! epoch split into a high and a low 32-bit half, the low half written as a
//! signed number. Unmapped keys (`snapshot.mru*`, `snapshotN.type`, ...)
//! are kept and written back.

use std::collections::BTreeMap;
use std::path::Path;

use crate::codec::VmxFile;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmsdDisk {
    pub file_name: String,
    pub node: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VmsdSnapshot {
    /// Slot N of the `snapshotN.*` keys it was read from.
    pub slot: u32,
    pub uid: u32,
    pub parent: Option<u32>,
    pub display_name: String,
    pub description: String,
    pub create_time_high: Option<i64>,
    pub create_time_low: Option<i64>,
    /// `.vmsn` file.
    pub filename: String,
    pub disks: Vec<VmsdDisk>,
    /// Other `snapshotN.<field>` keys, field spelled as in the file.
    pub extra: BTreeMap<String, String>,
}

impl VmsdSnapshot {
    /// Creation time in microseconds since the Unix epoch.
    pub fn create_time_us(&self) -> Option<i64> {
        let high = self.create_time_high?;
        let low = self.create_time_low.unwrap_or(0);
        Some((high << 32) | (low & 0xffff_ffff))
    }

    pub fn set_create_time_us(&mut self, us: i64) {
        self.create_time_high = Some(us >> 32);
        self.create_time_low = Some(i64::from((us & 0xffff_ffff) as u32 as i32));
    }

}

#[derive(Debug, Clone)]
pub struct Vmsd {
    file: VmxFile,
    pub last_uid: Option<u32>,
    pub current: Option<u32>,
    pub snapshots: Vec<VmsdSnapshot>,
    pub warnings: Vec<String>,
}

impl Default for Vmsd {
    fn default() -> Self {
        let mut file = VmxFile::new();
        file.set(".encoding", "UTF-8");
        Vmsd { file, last_uid: None, current: None, snapshots: Vec::new(), warnings: Vec::new() }
    }
}

fn slot_of(key: &str) -> Option<(u32, &str)> {
    let (head, field) = key.split_once('.')?;
    let n = head.get(..8).filter(|p| p.eq_ignore_ascii_case("snapshot")).map(|_| &head[8..])?;
    if n.is_empty() || n.len() > 6 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((n.parse().ok()?, field))
}

fn disk_field(field: &str) -> Option<(u32, &str)> {
    let (head, rest) = field.split_once('.')?;
    let n = head.get(..4).filter(|p| p.eq_ignore_ascii_case("disk")).map(|_| &head[4..])?;
    if n.is_empty() || n.len() > 4 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((n.parse().ok()?, rest))
}

impl Vmsd {
    pub fn parse(bytes: &[u8]) -> Self {
        Vmsd::from_file(VmxFile::parse(bytes))
    }

    pub fn load(path: &Path) -> std::io::Result<Self> {
        Ok(Vmsd::parse(&std::fs::read(path)?))
    }

    pub fn file(&self) -> &VmxFile {
        &self.file
    }

    pub fn from_file(file: VmxFile) -> Self {
        let mut warnings: Vec<String> = file.warnings().to_vec();
        let num = |k: &str| file.get(k).and_then(|v| v.trim().parse::<u32>().ok());
        let last_uid = num("snapshot.lastUID");
        let current = num("snapshot.current");
        let mut slots: Vec<u32> = file.entries().filter_map(|e| slot_of(&e.key).map(|(n, _)| n)).collect();
        slots.sort_unstable();
        slots.dedup();
        let mut snapshots = Vec::new();
        for n in slots {
            let p = format!("snapshot{n}");
            let get = |f: &str| file.get(&format!("{p}.{f}"));
            let Some(uid) = get("uid").and_then(|v| v.trim().parse::<u32>().ok()) else {
                warnings.push(format!("{p}: no valid uid, slot ignored"));
                continue;
            };
            if snapshots.iter().any(|s: &VmsdSnapshot| s.uid == uid) {
                warnings.push(format!("{p}: uid {uid} already used by another snapshot, slot ignored"));
                continue;
            }
            let int = |f: &str| get(f).and_then(|v| v.trim().parse::<i64>().ok());
            let mut s = VmsdSnapshot {
                slot: n,
                uid,
                parent: get("parent").and_then(|v| v.trim().parse().ok()),
                display_name: get("displayName").unwrap_or("").to_string(),
                description: get("description").unwrap_or("").to_string(),
                create_time_high: int("createTimeHigh"),
                create_time_low: int("createTimeLow"),
                filename: get("filename").unwrap_or("").to_string(),
                ..VmsdSnapshot::default()
            };
            let mut disks: BTreeMap<u32, (Option<String>, Option<String>)> = BTreeMap::new();
            let declared = get("numDisks").and_then(|v| v.trim().parse::<u32>().ok());
            let mut seen = std::collections::HashSet::new();
            for e in file.entries().collect::<Vec<_>>().into_iter().rev() {
                let Some((sn, field)) = slot_of(&e.key) else { continue };
                if sn != n || !seen.insert(field.to_ascii_lowercase()) {
                    continue;
                }
                if let Some((m, df)) = disk_field(field) {
                    let d = disks.entry(m).or_default();
                    if df.eq_ignore_ascii_case("fileName") {
                        d.0 = Some(e.value.clone());
                        continue;
                    }
                    if df.eq_ignore_ascii_case("node") {
                        d.1 = Some(e.value.clone());
                        continue;
                    }
                }
                let lf = field.to_ascii_lowercase();
                if !matches!(
                    lf.as_str(),
                    "uid" | "parent" | "displayname" | "description" | "createtimehigh" | "createtimelow" | "filename" | "numdisks"
                ) {
                    s.extra.insert(field.to_string(), e.value.clone());
                }
            }
            for (m, (f, node)) in disks {
                match (f, node) {
                    (Some(file_name), Some(node)) => s.disks.push(VmsdDisk { file_name, node }),
                    (f, node) => {
                        warnings.push(format!("{p}.disk{m}: incomplete disk entry, kept as is"));
                        if let Some(f) = f {
                            s.extra.insert(format!("disk{m}.fileName"), f);
                        }
                        if let Some(node) = node {
                            s.extra.insert(format!("disk{m}.node"), node);
                        }
                    }
                }
            }
            if declared.is_some_and(|d| d as usize != s.disks.len()) {
                warnings.push(format!("{p}: numDisks says {} but {} disks are listed", declared.unwrap_or(0), s.disks.len()));
            }
            snapshots.push(s);
        }
        if let Some(n) = num("snapshot.numSnapshots")
            && n as usize != snapshots.len()
        {
            warnings.push(format!("snapshot.numSnapshots says {n} but {} snapshots are listed", snapshots.len()));
        }
        Vmsd { file, last_uid, current, snapshots, warnings }
    }

    pub fn find(&self, uid: u32) -> Option<&VmsdSnapshot> {
        self.snapshots.iter().find(|s| s.uid == uid)
    }

    /// Snapshots without a known parent, oldest first.
    pub fn roots(&self) -> Vec<&VmsdSnapshot> {
        let mut r: Vec<&VmsdSnapshot> = self.snapshots.iter().filter(|s| s.parent.is_none_or(|p| self.find(p).is_none())).collect();
        r.sort_by_key(|s| (s.create_time_us(), s.uid));
        r
    }

    pub fn children(&self, uid: u32) -> Vec<&VmsdSnapshot> {
        let mut c: Vec<&VmsdSnapshot> = self.snapshots.iter().filter(|s| s.parent == Some(uid) && s.uid != uid).collect();
        c.sort_by_key(|s| (s.create_time_us(), s.uid));
        c
    }

    /// Write back. Untouched keys keep their bytes; slots are renumbered
    /// only when they are no longer `0..n` in order.
    pub fn to_file(&self) -> VmxFile {
        let mut f = self.file.clone();
        let contiguous = self.snapshots.iter().enumerate().all(|(i, s)| s.slot == i as u32);
        let keep: std::collections::HashSet<u32> =
            if contiguous { self.snapshots.iter().map(|s| s.slot).collect() } else { Default::default() };
        let stale: Vec<String> =
            f.entries().filter(|e| slot_of(&e.key).is_some_and(|(n, _)| !keep.contains(&n))).map(|e| e.key.clone()).collect();
        for k in stale {
            f.remove(&k);
        }
        let max_uid = self.snapshots.iter().map(|s| s.uid).max();
        let last = match (self.last_uid, max_uid) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        if let Some(l) = last {
            f.set("snapshot.lastUID", &l.to_string());
        }
        match self.current {
            Some(c) => f.set("snapshot.current", &c.to_string()),
            None => {
                f.remove("snapshot.current");
            }
        }
        for (i, s) in self.snapshots.iter().enumerate() {
            let p = format!("snapshot{i}");
            f.set(&format!("{p}.uid"), &s.uid.to_string());
            f.set(&format!("{p}.filename"), &s.filename);
            match s.parent {
                Some(par) => f.set(&format!("{p}.parent"), &par.to_string()),
                None => {
                    f.remove(&format!("{p}.parent"));
                }
            }
            f.set(&format!("{p}.displayName"), &s.display_name);
            let dk = format!("{p}.description");
            if !s.description.is_empty() || f.contains(&dk) {
                f.set(&dk, &s.description);
            }
            if let Some(h) = s.create_time_high {
                f.set(&format!("{p}.createTimeHigh"), &h.to_string());
            }
            if let Some(l) = s.create_time_low {
                f.set(&format!("{p}.createTimeLow"), &l.to_string());
            }
            f.set(&format!("{p}.numDisks"), &s.disks.len().to_string());
            for (m, d) in s.disks.iter().enumerate() {
                f.set(&format!("{p}.disk{m}.fileName"), &d.file_name);
                f.set(&format!("{p}.disk{m}.node"), &d.node);
            }
            let extra_disk_slots: std::collections::HashSet<u32> = s.extra.keys().filter_map(|k| disk_field(k).map(|(m, _)| m)).collect();
            let stale: Vec<String> = f
                .entries()
                .filter(|e| {
                    slot_of(&e.key).is_some_and(|(n, field)| {
                        n == i as u32
                            && disk_field(field).is_some_and(|(m, _)| m as usize >= s.disks.len() && !extra_disk_slots.contains(&m))
                    })
                })
                .map(|e| e.key.clone())
                .collect();
            for k in stale {
                f.remove(&k);
            }
            for (k, v) in &s.extra {
                f.set(&format!("{p}.{k}"), v);
            }
        }
        f.set("snapshot.numSnapshots", &self.snapshots.len().to_string());
        f
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_file().to_bytes()
    }

    /// Top level keys other than the three mapped ones.
    pub fn unmapped_top_level(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for e in self.file.entries() {
            if slot_of(&e.key).is_some() {
                continue;
            }
            let lk = e.key.to_ascii_lowercase();
            if matches!(lk.as_str(), "snapshot.lastuid" | "snapshot.current" | "snapshot.numsnapshots") {
                continue;
            }
            match out.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&e.key)) {
                Some(slot) => slot.1 = e.value.clone(),
                None => out.push((e.key.clone(), e.value.clone())),
            }
        }
        out
    }
}

