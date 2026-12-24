// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Text formatters for command results. Callers fill the plain input structs
//! and get back exactly what VBoxManage prints.

pub mod extradata;
pub mod guestprop;
pub mod list;
pub mod medium;
pub mod mr;
pub mod progress;
pub mod showvminfo;
pub mod snapshot;
