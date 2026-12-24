// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `clipboard`: the guest's clipboard text through `oxy clip`. The engine shares text, not files.

use std::io::Read;

use serde_json::Value;
use vbox_manage::cmd::guest::{Clipboard, ClipboardMode, ClipboardSub as S};
use vbox_model::TransferMode;

use crate::*;

const FILE: &str = "VBoxManageClipboard.cpp";
const TEXT: &str = "text/plain;charset=utf-8";

fn is_text(format: &str) -> bool {
    let f = format.to_ascii_lowercase();
    f == "text/plain" || f.starts_with("text/plain;")
}

pub fn clipboard(cx: &mut Cx, a: &Clipboard) -> Res {
    let mut vm = cx.vm(&a.vm, Site::find_machine(FILE, 540))?;
    if let S::SetMode(m) = &a.sub {
        vm.m.hardware.clipboard_mode = match m {
            ClipboardMode::Disabled => TransferMode::Disabled,
            ClipboardMode::HostToGuest => TransferMode::HostToGuest,
            ClipboardMode::GuestToHost => TransferMode::GuestToHost,
            ClipboardMode::Bidirectional => TransferMode::Bidirectional,
        };
        let r = cx.sync(&mut vm);
        return cx.check(r, Site::machine("COMSETTER(ClipboardMode)(mode)", FILE, 600));
    }
    if a.sub == S::SetFileTransfers(false) {
        return Ok(());
    }
    if !matches!(a.sub, S::Copy { .. } | S::Paste { .. } | S::Formats { .. } | S::Reset) {
        return Err(cx.fail("This clipboard command is not available with the oxy engine: it shares text only, no files, and reports no events"));
    }
    let Some(eng) = vm.engine_ref().filter(|_| vm.is_running()).map(str::to_string) else {
        return Err(cx.fail(format!("Machine '{}' is not currently running.", a.vm)));
    };
    let mode = vm.m.hardware.clipboard_mode;
    let to_guest = matches!(a.sub, S::Copy { .. } | S::Reset);
    if mode != TransferMode::Bidirectional && mode != if to_guest { TransferMode::HostToGuest } else { TransferMode::GuestToHost } {
        return Err(cx.fail(format!("The shared clipboard is not on in this direction: use `VBoxManage clipboard {} set-mode {}`", a.vm, if to_guest { "hosttoguest" } else { "guesttohost" })));
    }
    let other = match &a.sub {
        S::Copy { format, .. } | S::Paste { format: Some(format), .. } => !is_text(format),
        _ => false,
    };
    if other {
        return Err(cx.fail(format!("The engine shares {TEXT} only")));
    }
    let r = match &a.sub {
        S::Copy { .. } => {
            let mut text = Vec::new();
            if let Err(e) = std::io::stdin().read_to_end(&mut text) {
                return Err(cx.fail(format!("Failed to read the clipboard data: {e}")));
            }
            cx.oxy.run_input(&["clip", &eng], Some(&text))
        }
        S::Reset => cx.oxy.run(&["clip", &eng, "--text", ""]),
        _ => cx.oxy.run(&["clip", &eng, "--get"]),
    };
    let v = match r {
        Ok(v) => v,
        Err(e) => return Err(cx.fail(api::VError::from(e).message)),
    };
    let text = v.get("text").and_then(Value::as_str).unwrap_or_default();
    match &a.sub {
        S::Paste { .. } => cx.out(text),
        S::Formats { machine_readable } if !text.is_empty() => cx.out(if *machine_readable { format!("format=\"{TEXT}\"\n") } else { format!("{TEXT}\n") }),
        _ => {}
    }
    Ok(())
}
