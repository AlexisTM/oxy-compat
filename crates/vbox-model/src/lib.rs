// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! VirtualBox's object model: machines, hardware, snapshots, media and the
//! host-wide configuration, with VirtualBox's enums, validation limits and
//! default hardware per guest OS type.

pub mod enums;
pub mod global;
pub mod guestos;
pub mod hardware;
pub mod machine;
pub mod media;
pub mod network;
pub mod ostype;
pub mod profile;
pub mod storage;
pub mod validate;

pub use enums::*;
pub use global::*;
pub use hardware::*;
pub use machine::{timestamp_from_unix, timestamp_now, Machine, MachineEncryption, Snapshot};
pub use media::{MediaRegistry, Medium};
pub use network::{Nat, NetworkAdapter, PortForward};
pub use storage::{Attachment, StorageController};
pub use uuid::Uuid;
pub use validate::{validate_global, validate_machine, Issue, ValidationError};
