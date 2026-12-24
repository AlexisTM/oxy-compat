// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::enums::MediumType;
use crate::Uuid;

/// A registered medium. Hard disks form trees: differencing images are
/// children of their parent. DVD and floppy images have no children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Medium {
    pub uuid: Uuid,
    pub location: String,
    /// Backend format: VDI, VMDK, VHD, RAW, iSCSI, Parallels, ...
    pub format: String,
    pub description: String,
    /// Only meaningful on base media; children inherit it.
    pub kind: MediumType,
    pub auto_reset: bool,
    pub properties: BTreeMap<String, String>,
    pub children: Vec<Medium>,
}

impl Default for Medium {
    fn default() -> Self {
        Medium {
            uuid: Uuid::nil(),
            location: String::new(),
            format: String::new(),
            description: String::new(),
            kind: MediumType::Normal,
            auto_reset: false,
            properties: BTreeMap::new(),
            children: Vec::new(),
        }
    }
}

impl Medium {
    pub fn new(uuid: Uuid, location: impl Into<String>, format: impl Into<String>) -> Self {
        Medium { uuid, location: location.into(), format: format.into(), ..Default::default() }
    }

    /// Depth-first search through this medium and its descendants.
    pub fn find(&self, uuid: &Uuid) -> Option<&Medium> {
        if &self.uuid == uuid {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(uuid))
    }

    /// Number of levels in this tree, 1 for a medium without children.
    pub fn depth(&self) -> usize {
        1 + self.children.iter().map(Medium::depth).max().unwrap_or(0)
    }

    pub fn for_each<'a>(&'a self, f: &mut impl FnMut(&'a Medium)) {
        f(self);
        for c in &self.children {
            c.for_each(f);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MediaRegistry {
    pub hard_disks: Vec<Medium>,
    pub dvd_images: Vec<Medium>,
    pub floppy_images: Vec<Medium>,
}

impl MediaRegistry {
    pub fn is_empty(&self) -> bool {
        self.hard_disks.is_empty() && self.dvd_images.is_empty() && self.floppy_images.is_empty()
    }

    pub fn find(&self, uuid: &Uuid) -> Option<&Medium> {
        self.hard_disks
            .iter()
            .chain(&self.dvd_images)
            .chain(&self.floppy_images)
            .find_map(|m| m.find(uuid))
    }

    /// Parent UUID of a differencing hard disk, `None` for base disks or unknown UUIDs.
    pub fn parent_of(&self, uuid: &Uuid) -> Option<Uuid> {
        fn walk(m: &Medium, uuid: &Uuid) -> Option<Uuid> {
            for c in &m.children {
                if &c.uuid == uuid {
                    return Some(m.uuid);
                }
                if let Some(p) = walk(c, uuid) {
                    return Some(p);
                }
            }
            None
        }
        self.hard_disks.iter().find_map(|m| walk(m, uuid))
    }
}
