// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use serde::{Deserialize, Serialize};

use crate::enums::*;
use crate::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageController {
    pub name: String,
    pub kind: StorageControllerType,
    pub port_count: u32,
    pub instance: u32,
    pub use_host_io_cache: bool,
    pub bootable: bool,
    pub attachments: Vec<Attachment>,
    /// VMware identity of this device, see [`VmwareDevice`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmware_device: Option<VmwareDevice>,
}

impl Default for StorageController {
    fn default() -> Self {
        StorageController {
            name: String::new(),
            kind: StorageControllerType::Piix3,
            port_count: 2,
            instance: 0,
            use_host_io_cache: true,
            bootable: true,
            attachments: Vec::new(),
            vmware_device: None,
        }
    }
}

impl StorageController {
    pub fn new(name: impl Into<String>, kind: StorageControllerType) -> Self {
        let port_count = crate::validate::min_port_count(kind.bus());
        StorageController { name: name.into(), kind, port_count, ..Default::default() }
    }

    pub fn bus(&self) -> StorageBus {
        self.kind.bus()
    }

    pub fn attachment(&self, port: u32, device: u32) -> Option<&Attachment> {
        self.attachments.iter().find(|a| a.port == port && a.device == device)
    }
}

/// A device attached at `port`/`device` of a controller. An empty DVD or
/// floppy drive has neither `medium` nor `host_drive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Attachment {
    pub kind: DeviceType,
    pub port: u32,
    pub device: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub medium: Option<Uuid>,
    /// Host drive path for DVD or floppy passthrough of a host device.
    pub host_drive: String,
    pub passthrough: bool,
    pub temp_eject: bool,
    pub non_rotational: bool,
    pub discard: bool,
    pub hot_pluggable: bool,
    pub bandwidth_group: String,
}

impl Default for Attachment {
    fn default() -> Self {
        Attachment {
            kind: DeviceType::HardDisk,
            port: 0,
            device: 0,
            medium: None,
            host_drive: String::new(),
            passthrough: false,
            temp_eject: false,
            non_rotational: false,
            discard: false,
            hot_pluggable: false,
            bandwidth_group: String::new(),
        }
    }
}

impl Attachment {
    pub fn disk(port: u32, device: u32, medium: Uuid) -> Self {
        Attachment { kind: DeviceType::HardDisk, port, device, medium: Some(medium), ..Default::default() }
    }

    pub fn dvd(port: u32, device: u32, medium: Option<Uuid>) -> Self {
        Attachment { kind: DeviceType::Dvd, port, device, medium, ..Default::default() }
    }
}
