// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! The pure half of a drop-in `VBoxManage`: argv in, typed command out, and
//! VirtualBox-identical help, error and report text out. Nothing here touches
//! VMs; executing a [`Command`] is the caller's job.

pub mod cmd;
pub mod error;
pub mod getopt;
pub mod help;
pub mod output;
pub mod values;

pub use cmd::{Command, GlobalOptions, Invocation, parse, parse_with};
pub use error::{CliError, ExitCode, RenderCtx, Rendered};
