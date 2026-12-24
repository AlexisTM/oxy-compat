// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `vboxwebsrv`, the VirtualBox SOAP web service, on the oxy engine through
//! `vbox-cli`'s store and translation and the engine's command line.

pub mod api;
pub mod auth;
pub mod core;
pub mod host;
pub mod http;
pub mod impls;
pub mod refs;
pub mod rt;
pub mod server;
pub mod soap;
pub mod websrv;
