// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use std::fmt;

/// Settings file format version (`SettingsVersion_T`). 1.0 to 1.2 are the
/// pre-2.0 innotek formats, read best effort; 1.3 onwards are read fully.
/// VirtualBox never writes anything older than 1.7, and neither do we.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsVersion {
    V1_0,
    V1_1,
    V1_2,
    V1_3,
    V1_4,
    V1_5,
    V1_6,
    V1_7,
    V1_8,
    V1_9,
    V1_10,
    V1_11,
    V1_12,
    V1_13,
    V1_14,
    V1_15,
    V1_16,
    V1_17,
    V1_18,
    V1_19,
    V1_20,
    V1_21,
    V1_22,
    /// Newer than anything known; written back as the latest known version.
    Future,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot handle settings version '{0}'")]
pub struct BadVersion(pub String);

impl SettingsVersion {
    pub const LATEST: SettingsVersion = SettingsVersion::V1_22;
    pub const OLDEST_WRITABLE: SettingsVersion = SettingsVersion::V1_7;

    const ALL: [SettingsVersion; 23] = [
        Self::V1_0,
        Self::V1_1,
        Self::V1_2,
        Self::V1_3,
        Self::V1_4,
        Self::V1_5,
        Self::V1_6,
        Self::V1_7,
        Self::V1_8,
        Self::V1_9,
        Self::V1_10,
        Self::V1_11,
        Self::V1_12,
        Self::V1_13,
        Self::V1_14,
        Self::V1_15,
        Self::V1_16,
        Self::V1_17,
        Self::V1_18,
        Self::V1_19,
        Self::V1_20,
        Self::V1_21,
        Self::V1_22,
    ];

    pub fn minor(self) -> u32 {
        match self {
            Self::Future => u32::MAX,
            v => Self::ALL.iter().position(|x| *x == v).expect("listed") as u32,
        }
    }

    pub fn from_minor(minor: u32) -> SettingsVersion {
        Self::ALL.get(minor as usize).copied().unwrap_or(Self::Future)
    }

    /// Parse the root `version` attribute, e.g. "1.19-linux". The leading
    /// "major.minor" is what counts; VirtualBox ignores the platform suffix.
    pub fn parse(s: &str) -> Result<SettingsVersion, BadVersion> {
        let bad = || BadVersion(s.to_string());
        let num_end = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
        let (major, minor) = s[..num_end].split_once('.').ok_or_else(bad)?;
        let major: u32 = major.parse().map_err(|_| bad())?;
        let minor: u32 = if minor.is_empty() { 0 } else { minor.parse().map_err(|_| bad())? };
        match major {
            0 => Err(bad()),
            1 => Ok(Self::from_minor(minor)),
            _ => Ok(Self::Future),
        }
    }

    /// The form written to files: oxybox only runs on Linux.
    pub fn full_string(self) -> String {
        format!("{self}-linux")
    }

    /// The version actually written: at least 1.7, and `Future` becomes the latest.
    pub fn writable(self) -> SettingsVersion {
        match self {
            Self::Future => Self::LATEST,
            v if v < Self::OLDEST_WRITABLE => Self::OLDEST_WRITABLE,
            v => v,
        }
    }
}

impl fmt::Display for SettingsVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Future => f.write_str("future"),
            v => write!(f, "1.{}", v.minor()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SettingsVersion as V;

    #[test]
    fn parse_versions() {
        assert_eq!(V::parse("1.19-linux").unwrap(), V::V1_19);
        assert_eq!(V::parse("1.3-windows").unwrap(), V::V1_3);
        assert_eq!(V::parse("1.2-windows").unwrap(), V::V1_2);
        assert_eq!(V::parse("1.99-linux").unwrap(), V::Future);
        assert_eq!(V::parse("2.0").unwrap(), V::Future);
        assert!(V::parse("abc").is_err());
        assert_eq!(V::V1_22.full_string(), "1.22-linux");
        assert_eq!(V::V1_3.writable(), V::V1_7);
        assert_eq!(V::Future.writable(), V::V1_22);
    }
}
