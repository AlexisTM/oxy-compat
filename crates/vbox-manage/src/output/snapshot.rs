// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! showSnapshots: the snapshot tree of `snapshot list` and `showvminfo`.

use std::fmt::Write;

/// Printed by `snapshot list` (and friends) when the machine has none.
pub const NO_SNAPSHOTS: &str = "This machine does not have any snapshots\n";

/// One snapshot and its children, in the order the API returns them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub name: String,
    pub uuid: String,
    pub description: String,
    pub children: Vec<Snapshot>,
}

/// showSnapshots. `current_uuid` marks the current snapshot. Machine readable
/// output numbers nodes `SnapshotName-1-2`; the rest indents three spaces per
/// level. Values are printed raw, without machine readable escaping.
pub fn show_snapshots(out: &mut String, root: &Snapshot, current_uuid: Option<&str>, machine_readable: bool) {
    walk(out, root, current_uuid, machine_readable, "");
}

fn walk(out: &mut String, s: &Snapshot, current: Option<&str>, mr: bool, prefix: &str) {
    let is_current = current == Some(s.uuid.as_str());
    if mr {
        let _ = writeln!(out, "SnapshotName{prefix}=\"{}\"", s.name);
        let _ = writeln!(out, "SnapshotUUID{prefix}=\"{}\"", s.uuid);
        if !s.description.is_empty() {
            let _ = writeln!(out, "SnapshotDescription{prefix}=\"{}\"", s.description);
        }
        if is_current {
            let _ = writeln!(out, "CurrentSnapshotName=\"{}\"", s.name);
            let _ = writeln!(out, "CurrentSnapshotUUID=\"{}\"", s.uuid);
            let _ = writeln!(out, "CurrentSnapshotNode=\"SnapshotName{prefix}\"");
        }
    } else {
        let _ = writeln!(out, "   {prefix}Name: {} (UUID: {}){}", s.name, s.uuid, if is_current { " *" } else { "" });
        if !s.description.is_empty() {
            if s.description.contains('\n') {
                let _ = writeln!(out, "   {prefix}Description:\n{}", s.description);
            } else {
                let _ = writeln!(out, "   {prefix}Description: {}", s.description);
            }
        }
    }
    for (i, child) in s.children.iter().enumerate() {
        let p = if mr { format!("{prefix}-{}", i + 1) } else { format!("{prefix}   ") };
        walk(out, child, current, mr, &p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Snapshot {
        Snapshot {
            name: "base".into(),
            uuid: "u1".into(),
            description: String::new(),
            children: vec![
                Snapshot {
                    name: "a".into(),
                    uuid: "u2".into(),
                    description: "one line".into(),
                    children: vec![Snapshot { name: "a1".into(), uuid: "u4".into(), ..Default::default() }],
                },
                Snapshot { name: "b".into(), uuid: "u3".into(), description: "two\nlines".into(), children: vec![] },
            ],
        }
    }

    #[test]
    fn human_tree() {
        let mut s = String::new();
        show_snapshots(&mut s, &tree(), Some("u4"), false);
        assert_eq!(
            s,
            "   Name: base (UUID: u1)\n      Name: a (UUID: u2)\n      Description: one line\n         Name: a1 (UUID: u4) *\n      Name: b (UUID: u3)\n      Description:\ntwo\nlines\n"
        );
    }

    #[test]
    fn machine_readable_tree() {
        let mut s = String::new();
        show_snapshots(&mut s, &tree(), Some("u4"), true);
        assert_eq!(
            s,
            "SnapshotName=\"base\"\nSnapshotUUID=\"u1\"\nSnapshotName-1=\"a\"\nSnapshotUUID-1=\"u2\"\nSnapshotDescription-1=\"one line\"\nSnapshotName-1-1=\"a1\"\nSnapshotUUID-1-1=\"u4\"\nCurrentSnapshotName=\"a1\"\nCurrentSnapshotUUID=\"u4\"\nCurrentSnapshotNode=\"SnapshotName-1-1\"\nSnapshotName-2=\"b\"\nSnapshotUUID-2=\"u3\"\nSnapshotDescription-2=\"two\nlines\"\n"
        );
    }
}
