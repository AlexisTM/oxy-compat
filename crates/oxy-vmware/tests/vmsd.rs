// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

mod common;

use oxy_vmware::{Vmsd, VmsdDisk};

#[test]
fn tree_with_three_levels_and_a_branch() {
    let bytes = common::corpus("player-snapshots.vmsd");
    let v = Vmsd::parse(&bytes);
    assert!(v.warnings.is_empty(), "{:?}", v.warnings);
    assert_eq!(v.current, Some(4));
    assert_eq!(v.last_uid, Some(4));
    assert_eq!(v.snapshots.len(), 4);
    let roots = v.roots();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].display_name, "Fresh install");
    assert_eq!(roots[0].description, "Debian 11 netinst\r\nnothing else");
    let kids: Vec<&str> = v.children(1).iter().map(|s| s.display_name.as_str()).collect();
    assert_eq!(kids, vec!["Toolchain", "Branch: minimal"]);
    let grand: Vec<u32> = v.children(2).iter().map(|s| s.uid).collect();
    assert_eq!(grand, vec![3]);
    assert!(v.children(3).is_empty());
    let s2 = v.find(2).unwrap();
    assert_eq!(s2.disks, vec![VmsdDisk { file_name: "dev-box-000001.vmdk".into(), node: "scsi0:0".into() }]);
    assert_eq!(s2.extra.get("type").map(String::as_str), Some("1"));
    let t = v.find(1).unwrap().create_time_us().unwrap();
    assert_eq!(t, (395617i64 << 32) | (-1539260176i64 & 0xffff_ffff));
    assert_eq!(v.to_bytes(), bytes, "unchanged write is byte for byte");
}

#[test]
fn deleting_a_snapshot_renumbers_slots_and_keeps_unknown_keys() {
    let mut v = Vmsd::parse(&common::corpus("player-snapshots.vmsd"));
    v.snapshots.retain(|s| s.uid != 2);
    for s in &mut v.snapshots {
        if s.parent == Some(2) {
            s.parent = Some(1);
        }
    }
    let out = Vmsd::parse(&v.to_bytes());
    assert_eq!(out.snapshots.len(), 3);
    assert_eq!(out.file().get("snapshot.numSnapshots"), Some("3"));
    let slots: Vec<(u32, u32)> = out.snapshots.iter().map(|s| (s.slot, s.uid)).collect();
    assert_eq!(slots, vec![(0, 1), (1, 3), (2, 4)]);
    assert!(out.file().get("snapshot3.uid").is_none());
    assert_eq!(out.file().get("snapshot.mru1.uid"), Some("3"));
    assert_eq!(out.find(3).unwrap().parent, Some(1));
    assert!(out.find(3).unwrap().extra.is_empty(), "snapshot2's type key left with it");
    assert_eq!(out.find(4).unwrap().display_name, "Branch: minimal");
}
