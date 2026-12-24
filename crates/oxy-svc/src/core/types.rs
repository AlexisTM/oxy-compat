// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Plain data the service core hands out, shaped like the API objects.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vbox_model::{DeviceType, Machine, MediumType, StorageControllerType, Uuid};

use super::state::{MachineState, SessionState};
use super::SettingsFormat;

/// Who holds a machine's session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub pid: u32,
    pub lock_type: super::state::LockType,
    /// Machine state published by the holder (VM sessions).
    pub state: Option<MachineState>,
    /// Held by this process.
    pub local: bool,
}

impl SessionInfo {
    pub fn is_vm(&self) -> bool {
        self.lock_type == super::state::LockType::Vm
    }
}

/// Read-only view of a machine.
#[derive(Debug, Clone)]
pub struct MachineInfo {
    pub uuid: Uuid,
    pub name: String,
    pub settings_file: PathBuf,
    pub format: SettingsFormat,
    pub accessible: bool,
    pub access_error: Option<String>,
    pub state: MachineState,
    pub session_state: SessionState,
    pub session: Option<SessionInfo>,
    /// Model with every medium path absolute and `media` filled with the
    /// trees of media it uses.
    pub machine: Machine,
}

/// `createvm` parameters.
#[derive(Debug, Clone)]
pub struct CreateVm {
    pub name: String,
    /// Group paths; the first decides the folder. Empty means "/".
    pub groups: Vec<String>,
    pub os_type: Option<String>,
    /// Base folder; the default machine folder when `None`.
    pub base_folder: Option<PathBuf>,
    /// Explicit settings file path, bypassing the folder layout.
    pub settings_file: Option<PathBuf>,
    pub uuid: Option<Uuid>,
    /// `--default`: VirtualBox's recommended hardware for the OS type.
    pub default_hardware: bool,
    pub format: SettingsFormat,
    pub register: bool,
}

/// `CleanupMode` of `IMachine::unregister`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupMode {
    UnregisterOnly,
    DetachAllReturnNone,
    DetachAllReturnHardDisksOnly,
    Full,
    DetachAllReturnHardDisksAndVmRemovable,
}

/// What is left of an unregistered machine, for `delete_config`.
#[derive(Debug, Clone)]
pub struct Unregistered {
    pub uuid: Uuid,
    pub name: String,
    pub settings_file: PathBuf,
    pub media: Vec<DetachedMedium>,
    /// Saved states, NVRAM and the like.
    pub files: Vec<PathBuf>,
    pub snapshot_folder: PathBuf,
}

/// A medium handed back by `unregister_machine`, to delete or keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedMedium {
    pub uuid: Uuid,
    pub location: PathBuf,
    pub device: DeviceType,
}

#[derive(Debug, Clone)]
pub struct MediumInfo {
    pub uuid: Uuid,
    pub location: PathBuf,
    pub format: String,
    pub device: DeviceType,
    /// Own type; differencing media are `Normal`.
    pub kind: MediumType,
    /// Type of the base of the tree, which decides attach behaviour.
    pub base_kind: MediumType,
    pub auto_reset: bool,
    pub description: String,
    pub properties: BTreeMap<String, String>,
    pub parent: Option<Uuid>,
    pub children: Vec<Uuid>,
    pub base: Uuid,
    pub registries: Vec<RegistryId>,
    pub state: MediumState,
    pub last_access_error: Option<String>,
    pub logical_size: u64,
    pub actual_size: u64,
    pub variant: Option<super::Variant>,
    pub back_refs: Vec<BackRef>,
}

/// `MediumState` from VirtualBox.xidl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediumState {
    NotCreated,
    Created,
    LockedRead,
    LockedWrite,
    Inaccessible,
    Creating,
    Deleting,
}

/// Target of `clone_medium`.
#[derive(Debug, Clone)]
pub enum CloneTarget {
    New { location: PathBuf, format: Option<String>, variant: super::Variant },
    /// Overwrite the content of a registered medium (`--existing`).
    Existing(Uuid),
}

/// A machine using a medium, in its current state and/or in snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackRef {
    pub machine: Uuid,
    pub in_current_state: bool,
    pub snapshots: Vec<Uuid>,
}

/// Which settings file a medium is written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegistryId {
    Global,
    Machine(Uuid),
}

/// A node of the snapshot tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub uuid: Uuid,
    pub name: String,
    pub description: String,
    pub timestamp: String,
    /// Taken while running: has a saved state.
    pub online: bool,
    pub current: bool,
    pub children: Vec<SnapshotInfo>,
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub version: vbox_settings::ovf::OvfVersion,
    pub manifest: Option<vbox_settings::ovf::ManifestAlgorithm>,
    pub macs: vbox_settings::ovf::MacExportPolicy,
    /// Indexed like the machines passed to `export_appliance`.
    pub systems: Vec<ExportSystemInfo>,
}

#[derive(Debug, Clone, Default)]
pub struct ExportSystemInfo {
    pub product: vbox_settings::ovf::ProductInfo,
    pub license: Option<String>,
}

/// Per-disk import override (`--vsys N --unit M ...`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportDisk {
    /// Index into the system's `disks`.
    pub index: usize,
    pub target: Option<PathBuf>,
    pub format: Option<String>,
    pub controller: Option<String>,
    pub port: Option<u32>,
    pub device: Option<u32>,
    pub ignore: bool,
}

#[derive(Debug, Clone)]
pub struct ImportOptions {
    pub macs: vbox_settings::ovf::MacImportPolicy,
    /// Target format of hard disks ("VDI", "VMDK", ...); `ImportToVDI` sets "VDI".
    pub disk_format: String,
    pub verify_manifest: bool,
    pub format: SettingsFormat,
    /// Indexed like the appliance's virtual systems.
    pub systems: Vec<ImportSystem>,
}

/// Per-system import overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSystem {
    pub ignore: bool,
    pub name: Option<String>,
    pub os_type: Option<String>,
    pub description: Option<String>,
    pub memory_mb: Option<u32>,
    pub cpus: Option<u32>,
    pub base_folder: Option<PathBuf>,
    pub group: Option<String>,
    pub settings_file: Option<PathBuf>,
    pub disks: Vec<ImportDisk>,
}


/// What goes into a device slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachMedium {
    /// Empty DVD or floppy drive.
    Empty,
    Medium(Uuid),
    /// Host DVD or floppy drive.
    HostDrive(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachRequest {
    pub controller: String,
    pub port: u32,
    pub device: u32,
    pub kind: DeviceType,
    pub medium: AttachMedium,
    pub non_rotational: bool,
    pub discard: bool,
    pub hot_pluggable: bool,
    pub passthrough: bool,
    pub temp_eject: bool,
    pub bandwidth_group: String,
}

/// Optional controller settings for `storagectl`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControllerSettings {
    pub kind: Option<StorageControllerType>,
    pub port_count: Option<u32>,
    pub host_io_cache: Option<bool>,
    pub bootable: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct CloneOptions {
    pub name: String,
    pub groups: Vec<String>,
    pub base_folder: Option<PathBuf>,
    pub uuid: Option<Uuid>,
    pub mode: CloneMode,
    /// Snapshot to clone from; the current state when `None`.
    pub snapshot: Option<Uuid>,
    pub linked: bool,
    pub keep_all_macs: bool,
    pub keep_nat_macs: bool,
    pub keep_disk_names: bool,
    pub keep_hw_uuids: bool,
    pub register: bool,
    /// Settings format of the clone; the source's when `None`.
    pub format: Option<SettingsFormat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneMode {
    MachineState,
    MachineAndChildStates,
    AllStates,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartOptions {
    pub paused: bool,
}


/// Guest property flags (`GuestPropertySvc.h`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropFlags {
    pub transient: bool,
    pub transreset: bool,
    pub rdonly_guest: bool,
    pub rdonly_host: bool,
}
impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            macs: vbox_settings::ovf::MacImportPolicy::Regenerate,
            disk_format: String::new(),
            verify_manifest: true,
            format: SettingsFormat::Vbox,
            systems: Vec::new(),
        }
    }
}

impl CreateVm {
    pub fn new(name: impl Into<String>) -> CreateVm {
        CreateVm {
            name: name.into(),
            groups: Vec::new(),
            os_type: None,
            base_folder: None,
            settings_file: None,
            uuid: None,
            default_hardware: false,
            format: SettingsFormat::Vbox,
            register: false,
        }
    }
}

impl CloneOptions {
    pub fn new(name: impl Into<String>) -> CloneOptions {
        CloneOptions {
            name: name.into(),
            groups: Vec::new(),
            base_folder: None,
            uuid: None,
            mode: CloneMode::MachineState,
            snapshot: None,
            linked: false,
            keep_all_macs: false,
            keep_nat_macs: false,
            keep_disk_names: false,
            keep_hw_uuids: false,
            register: false,
            format: None,
        }
    }
}

impl AttachRequest {
    pub fn new(controller: impl Into<String>, port: u32, device: u32, kind: DeviceType, medium: AttachMedium) -> Self {
        AttachRequest {
            controller: controller.into(),
            port,
            device,
            kind,
            medium,
            non_rotational: false,
            discard: false,
            hot_pluggable: false,
            passthrough: false,
            temp_eject: false,
            bandwidth_group: String::new(),
        }
    }
}
