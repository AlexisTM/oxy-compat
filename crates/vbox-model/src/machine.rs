// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::enums::*;
use crate::hardware::Hardware;
use crate::media::MediaRegistry;
use crate::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Machine {
    pub uuid: Uuid,
    pub name: String,
    /// Group paths such as "/" or "/work/linux". Never empty.
    pub groups: Vec<String>,
    /// Guest OS type id, e.g. "Ubuntu_64" (see `ostype`).
    pub os_type: String,
    pub description: String,
    pub profile: HardwareProfile,
    pub state: MachineState,
    /// Saved state file, relative to the machine folder or absolute.
    pub state_file: String,
    pub snapshot_folder: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_snapshot: Option<Uuid>,
    pub current_state_modified: bool,
    /// UTC timestamp "YYYY-MM-DDTHH:MM:SSZ".
    pub last_state_change: String,
    pub name_sync: bool,
    pub directory_includes_uuid: bool,
    pub hardware: Hardware,
    /// Snapshot tree. VirtualBox has at most one root snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Box<Snapshot>>,
    pub media: MediaRegistry,
    pub extra_data: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Autostart::is_default")]
    pub autostart: Autostart,
    /// Full VM encryption (VirtualBox 7): key ids and key stores.
    #[serde(skip_serializing_if = "MachineEncryption::is_default")]
    pub encryption: MachineEncryption,
}

/// Key ids and key stores of an encrypted VM. The settings file itself is
/// sealed with `key_store`; saved states and logs have their own stores.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MachineEncryption {
    pub key_id: String,
    pub key_store: String,
    pub state_key_id: String,
    pub state_key_store: String,
    pub log_key_id: String,
    pub log_key_store: String,
}

impl MachineEncryption {
    pub fn is_default(&self) -> bool {
        *self == MachineEncryption::default()
    }

    /// The settings file is encrypted.
    pub fn is_encrypted(&self) -> bool {
        !self.key_store.is_empty()
    }
}

crate::enums::vbox_enum! {
    /// What happens to a running VM when the host shuts down.
    #[derive(Default)]
    AutostopType {
        #[default]
        Disabled = "Disabled",
        SaveState = "SaveState",
        PowerOff = "PowerOff",
        AcpiShutdown = "AcpiShutdown",
    }
}

/// The `<Autostart>` element of a machine or snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Autostart {
    pub enabled: bool,
    /// Seconds to wait before starting.
    pub delay: u32,
    pub autostop: AutostopType,
}

impl Autostart {
    pub fn is_default(&self) -> bool {
        *self == Autostart::default()
    }
}

impl Default for Machine {
    fn default() -> Self {
        Machine {
            uuid: Uuid::nil(),
            name: String::new(),
            groups: vec!["/".to_string()],
            os_type: "Other".to_string(),
            description: String::new(),
            profile: HardwareProfile::Compat,
            state: MachineState::PoweredOff,
            state_file: String::new(),
            snapshot_folder: String::new(),
            current_snapshot: None,
            current_state_modified: true,
            last_state_change: String::new(),
            name_sync: true,
            directory_includes_uuid: false,
            hardware: Hardware::default(),
            snapshot: None,
            media: MediaRegistry::default(),
            extra_data: BTreeMap::new(),
            autostart: Autostart::default(),
            encryption: MachineEncryption::default(),
        }
    }
}

/// Current UTC time as "YYYY-MM-DDTHH:MM:SSZ", the settings file form.
pub fn timestamp_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    timestamp_from_unix(secs)
}

pub fn timestamp_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days, Howard Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

impl Machine {
    pub fn find_snapshot(&self, uuid: &Uuid) -> Option<&Snapshot> {
        self.snapshot.as_deref().and_then(|s| s.find(uuid))
    }

    pub fn snapshot_count(&self) -> usize {
        self.snapshot.as_deref().map_or(0, Snapshot::count)
    }

    /// Visit every snapshot depth first, parents before children.
    pub fn for_each_snapshot<'a>(&'a self, f: &mut impl FnMut(&'a Snapshot)) {
        if let Some(s) = self.snapshot.as_deref() {
            s.for_each(f);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    pub uuid: Uuid,
    pub name: String,
    pub description: String,
    /// UTC timestamp "YYYY-MM-DDTHH:MM:SSZ".
    pub timestamp: String,
    /// Set for online snapshots, which carry a saved state.
    pub state_file: String,
    pub hardware: Hardware,
    pub children: Vec<Snapshot>,
    #[serde(skip_serializing_if = "Autostart::is_default")]
    pub autostart: Autostart,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            uuid: Uuid::nil(),
            name: String::new(),
            description: String::new(),
            timestamp: String::new(),
            state_file: String::new(),
            hardware: Hardware::default(),
            children: Vec::new(),
            autostart: Autostart::default(),
        }
    }
}

impl Snapshot {
    pub fn find(&self, uuid: &Uuid) -> Option<&Snapshot> {
        if &self.uuid == uuid {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(uuid))
    }

    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Snapshot::count).sum::<usize>()
    }

    pub fn depth(&self) -> usize {
        1 + self.children.iter().map(Snapshot::depth).max().unwrap_or(0)
    }

    pub fn for_each<'a>(&'a self, f: &mut impl FnMut(&'a Snapshot)) {
        f(self);
        for c in &self.children {
            c.for_each(f);
        }
    }
}
