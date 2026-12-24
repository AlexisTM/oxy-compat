// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! VirtualBox settings compatibility: `.vbox` machine files and
//! `VirtualBox.xml` for settings versions 1.3 to 1.22 (1.0 to 1.2 best
//! effort), lossless round trip of unknown content, and OVF/OVA import
//! and export, all converting to and from `oxy-model`.

mod attr;
mod fsutil;
pub mod crypt;
pub mod error;
pub mod global;
pub mod machine;
pub mod ovf;
mod media;
mod preserve;
pub mod version;
pub mod xml;

pub use error::{Error, Result};
pub use global::GlobalFile;
pub use machine::{encryption_header, required_version, EncryptedMachine, MachineFile, PROFILE_KEY};

/// Password for an encrypted settings file.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

impl From<&str> for Password {
    fn from(s: &str) -> Self {
        Password(s.to_string())
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(..)")
    }
}
pub use version::SettingsVersion;
