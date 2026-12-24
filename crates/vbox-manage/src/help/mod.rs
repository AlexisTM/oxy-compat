// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Built-in help: the refentry string tables generated from the VirtualBox
//! manual and a port of IPRT's RTMsgRefEntry printer (scope filtering,
//! blank line folding, non-breaking spaces and word wrapping).

mod generated;

pub use generated::*;

/// One paragraph of a refentry string table.
#[derive(Debug)]
pub struct HelpStr {
    pub scope: u64,
    pub text: &'static str,
}

/// One refentry: a command's synopsis and full help.
#[derive(Debug)]
pub struct RefEntry {
    pub cmd: HelpCmd,
    pub brief: &'static str,
    pub synopsis: &'static [HelpStr],
    pub help: &'static [HelpStr],
}

/// RTMSGREFENTRYSTR_SCOPE_GLOBAL: every subcommand.
pub const SCOPE_GLOBAL: u64 = 0x0fff_ffff_ffff_ffff;
const SCOPE_MASK: u64 = SCOPE_GLOBAL;
const FLAGS_MASK: u64 = 0xf000_0000_0000_0000;
const FLAGS_SYNOPSIS: u64 = 1 << 63;
const NBSP: char = '\u{8}';
const INDENT_MAX: usize = 48;

/// Default terminal width IPRT assumes when it cannot query one.
pub const DEFAULT_WIDTH: usize = 80;

fn print_string(out: &mut String, s: &str, max_width: usize, flags: u64) -> u32 {
    if s.len() <= max_width {
        out.extend(s.chars().map(|c| if c == NBSP { ' ' } else { c }));
        out.push('\n');
        return 1;
    }
    let indent = s.bytes().take_while(|&b| b == b' ').count();
    let mut psz = &s[indent..];
    let mut max_width = max_width;
    if indent + 8 >= max_width {
        max_width += indent + 8;
    }
    let mut hanging = 0usize;
    let mut lines = 0;
    loop {
        let pad = (indent + hanging).min(INDENT_MAX);
        out.extend(std::iter::repeat_n(' ', pad));
        let mut off_line = indent + hanging;
        let mut pending_space = false;
        loop {
            let space = psz.find(' ');
            let mut word_len = space.unwrap_or(psz.len());
            if off_line + word_len + pending_space as usize > max_width && off_line != indent && pending_space {
                break;
            }
            while let Some(nb) = psz[..word_len].find(NBSP) {
                if pending_space {
                    out.push(' ');
                }
                out.push_str(&psz[..nb]);
                off_line += nb + pending_space as usize;
                psz = &psz[nb + 1..];
                word_len -= nb + 1;
                pending_space = true;
            }
            if pending_space {
                out.push(' ');
            }
            out.push_str(&psz[..word_len]);
            off_line += word_len + pending_space as usize;
            psz = match space {
                Some(_) => &psz[word_len + 1..],
                None => &psz[word_len..],
            };
            pending_space = true;
            if !(off_line < max_width && !psz.is_empty()) {
                break;
            }
        }
        out.push('\n');
        lines += 1;
        if flags & FLAGS_SYNOPSIS != 0 {
            hanging = 4;
        }
        if psz.is_empty() {
            break;
        }
    }
    lines
}

/// RTMsgRefEntryPrintStringTable.
fn print_table(out: &mut String, tab: &[HelpStr], scope: u64, pending: &mut u32, lines: &mut u32, width: usize) {
    let max_width = width.saturating_sub(1);
    let mut prev = scope;
    for e in tab {
        let mut cur = e.scope;
        if cur & SCOPE_MASK == 0 {
            cur = (cur & !SCOPE_MASK) | (prev & SCOPE_MASK);
        }
        if cur & SCOPE_MASK & scope != 0 {
            if !e.text.trim_start_matches(' ').is_empty() {
                while *pending > 0 {
                    *pending -= 1;
                    out.push('\n');
                    *lines += 1;
                }
                *lines += print_string(out, e.text, max_width, cur & FLAGS_MASK);
            } else {
                *pending += 1;
            }
        }
        prev = cur;
    }
}

fn entries_for(cmd: HelpCmd) -> impl Iterator<Item = &'static RefEntry> {
    ENTRIES.iter().copied().filter(move |e| e.cmd == cmd || cmd == HelpCmd::Common)
}

/// The refentry of a command.
pub fn entry(cmd: HelpCmd) -> Option<&'static RefEntry> {
    ENTRIES.iter().copied().find(|e| e.cmd == cmd)
}

fn capitalize(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(c) => c.to_uppercase().chain(it).collect(),
        None => String::new(),
    }
}

/// printBriefCommandOrSubcommandHelp: the "Usage" block shown after syntax
/// errors and when a command is given without arguments. Returns the text and
/// the number of synopsis lines written (used for the error repeat rule).
pub fn usage(cmd: HelpCmd, scope: u64, width: usize) -> (String, u32) {
    let mut out = String::new();
    let mut lines = 0;
    let mut pending = 0;
    for (i, e) in entries_for(cmd).enumerate() {
        if i == 0 {
            if scope == SCOPE_GLOBAL {
                out.push_str(&format!("Usage - {}:\n", capitalize(e.brief)));
            } else {
                out.push_str("Usage:\n");
            }
        }
        print_table(&mut out, e.synopsis, scope, &mut pending, &mut lines, width);
        if pending == 0 {
            pending = 1;
        }
    }
    (out, lines)
}

/// printFullCommandOrSubcommandHelp: the text of `VBoxManage help <cmd>` and
/// `<cmd> --help`.
pub fn full_help(cmd: HelpCmd, scope: u64, width: usize) -> String {
    let mut out = String::new();
    let mut lines = 0;
    let mut pending = 0;
    for e in entries_for(cmd) {
        print_table(&mut out, e.help, scope, &mut pending, &mut lines, width);
        if pending < 2 {
            pending = 2;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_one_entry() {
        assert_eq!(ENTRIES.len(), 53);
        for e in ENTRIES {
            assert_eq!(ENTRIES.iter().filter(|x| x.cmd == e.cmd).count(), 1);
        }
    }

    #[test]
    fn wraps_with_hanging_indent() {
        let mut out = String::new();
        let n = print_string(&mut out, "  VBoxManage\u{8}startvm [--aaaa] [--bbbb] [--cccc]", 30, FLAGS_SYNOPSIS);
        assert_eq!(out, "  VBoxManage startvm [--aaaa]\n      [--bbbb] [--cccc]\n");
        assert_eq!(n, 2);
    }
}
