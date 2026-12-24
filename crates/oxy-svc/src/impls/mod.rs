// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Implementations of the API interfaces on the service core.

pub mod appliance;
pub mod errorinfo;
pub mod events;
pub mod host;
pub mod machine;
pub mod medium;
pub mod netsvc;
pub mod network;
pub mod nvram;
pub mod progress;
pub mod session;
pub mod settings;
pub mod snapshot;
pub mod storage;
pub mod sysprops;
pub mod vbox;

use std::sync::Arc;

use crate::rt::{ApiEnum, ApiError, ApiResult, ObjArc};

/// An oxy-model enum, bridged to the generated xidl enums by name.
pub trait ModelEnum: Copy + PartialEq + std::fmt::Debug + 'static {
    fn all() -> &'static [Self];
    fn settings_name(self) -> &'static str;
    fn parse_any(s: &str) -> Option<Self>;
}

macro_rules! model_enum {
    ($($t:ident),* $(,)?) => {$(
        impl ModelEnum for vbox_model::$t {
            fn all() -> &'static [Self] {
                vbox_model::$t::ALL
            }
            fn settings_name(self) -> &'static str {
                self.as_str()
            }
            fn parse_any(s: &str) -> Option<Self> {
                vbox_model::$t::parse_ci(s).ok()
            }
        }
    )*};
}

model_enum!(
    ChipsetType,
    IommuType,
    FirmwareType,
    ApicMode,
    BootMenuMode,
    BootDevice,
    ParavirtProvider,
    PointingHidType,
    KeyboardHidType,
    GraphicsControllerType,
    AuthType,
    StorageBus,
    StorageControllerType,
    DeviceType,
    MediumType,
    NetworkAdapterType,
    NetworkAttachmentType,
    PromiscModePolicy,
    NatProtocol,
    PortMode,
    UartType,
    AudioControllerType,
    AudioCodecType,
    AudioDriverType,
    UsbControllerType,
    SymlinkPolicy,
    BandwidthGroupType,
    PlatformArchitecture,
);

/// Model value to the xidl constant with the same meaning.
pub fn m2a<A: ApiEnum, M: ModelEnum>(m: M) -> A {
    if let Some(a) = A::all().iter().find(|a| a.api_name() == m.settings_name()) {
        return *a;
    }
    if let Some(a) = A::all().iter().find(|a| M::parse_any(a.api_name()) == Some(m)) {
        return *a;
    }
    let dbg = format!("{m:?}");
    A::all().iter().find(|a| a.api_name().eq_ignore_ascii_case(&dbg)).copied().unwrap_or(A::all()[0])
}

/// xidl constant to the model value; E_INVALIDARG when the model has none.
pub fn a2m<M: ModelEnum, A: ApiEnum>(a: A) -> ApiResult<M> {
    if let Some(m) = M::parse_any(a.api_name()) {
        return Ok(m);
    }
    M::all()
        .iter()
        .find(|m| format!("{m:?}").eq_ignore_ascii_case(a.api_name()))
        .copied()
        .ok_or_else(|| ApiError::invalid_arg(format!("Invalid or unsupported value '{}'", a.api_name())))
}

/// Every xidl constant the model can represent, for `supported*` lists.
pub fn supported<A: ApiEnum, M: ModelEnum>() -> Vec<A> {
    let mut v: Vec<A> = M::all().iter().map(|m| m2a::<A, M>(*m)).collect();
    v.dedup();
    v
}

pub fn obj<T: crate::api::VboxObject>(t: T) -> Option<ObjArc> {
    Some(Arc::new(t))
}

/// `2024-05-01T10:20:30Z` (or with fraction) to milliseconds since the epoch.
pub fn timestamp_ms(s: &str) -> i64 {
    let b = s.as_bytes();
    if b.len() < 19 {
        return 0;
    }
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, mo, d) = (num(0..4), num(5..7), num(8..10));
    let (h, mi, se) = (num(11..13), num(14..16), num(17..19));
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut ms = ((days * 24 + h) * 60 + mi) * 60 + se;
    ms *= 1000;
    if b[19] == b'.'
        && let Some(frac) = s.get(20..).and_then(|f| f.trim_end_matches('Z').get(..3)).and_then(|f| f.parse::<i64>().ok())
    {
        ms += frac;
    }
    ms
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub fn parse_uuid(s: &str) -> ApiResult<vbox_model::Uuid> {
    crate::core::util::parse_uuid(s).ok_or_else(|| ApiError::invalid_arg(format!("Invalid UUID '{s}'")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api;

    #[test]
    fn timestamps() {
        assert_eq!(timestamp_ms("1970-01-01T00:00:00Z"), 0);
        assert_eq!(timestamp_ms("2000-03-01T00:00:01Z"), 951_868_801_000);
        assert_eq!(timestamp_ms(&vbox_model::timestamp_from_unix(1_700_000_000)), 1_700_000_000_000);
    }

    #[test]
    fn enum_bridge() {
        let a: api::StorageControllerType = m2a(vbox_model::StorageControllerType::IntelAhci);
        assert_eq!(a, api::StorageControllerType::IntelAhci);
        let m: vbox_model::NetworkAdapterType = a2m(api::NetworkAdapterType::I82540EM).unwrap();
        assert_eq!(m, vbox_model::NetworkAdapterType::I82540EM);
        let g: api::GraphicsControllerType = m2a(vbox_model::GraphicsControllerType::None);
        assert_eq!(g, api::GraphicsControllerType::Null);
        let s: api::SymlinkPolicy = m2a(vbox_model::SymlinkPolicy::AllowedInShareSubtree);
        assert_eq!(s, api::SymlinkPolicy::AllowedInShareSubtree);
        assert!(a2m::<vbox_model::SymlinkPolicy, _>(api::SymlinkPolicy::None).is_err());
        let u: api::UartType = m2a(vbox_model::UartType::U16550A);
        assert_eq!(u, api::UartType::U16550A);
    }
}
