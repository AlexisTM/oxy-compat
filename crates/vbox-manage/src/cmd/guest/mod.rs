// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `guestproperty`, `guestcontrol` and `clipboard`.

mod clipboard;
mod guestctrl;
mod guestprop;

pub use clipboard::*;
pub use guestctrl::*;
pub use guestprop::*;

/// RT_INDEFINITE_WAIT.
pub const INDEFINITE_WAIT: u32 = u32::MAX;
