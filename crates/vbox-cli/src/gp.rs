// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Guest property names on the engine's guest data keys.
//!
//! The facts the engine's agent publishes appear under VirtualBox's
//! `/VirtualBox/GuestInfo/...` names. Any other property is stored under
//! `host/vbox/` with each byte outside `[a-z0-9.-]` written as `_xx`, and an
//! empty path segment (the leading `/`) as a lone `_`.

const PREFIX: &str = "host/vbox/";

fn enc_segment(s: &str) -> String {
    if s.is_empty() {
        return "_".into();
    }
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' {
            o.push(b as char);
        } else {
            o.push_str(&format!("_{b:02x}"));
        }
    }
    o
}

fn dec_segment(s: &str) -> Option<String> {
    if s == "_" {
        return Some(String::new());
    }
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'_' {
            let h = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Agent facts and their VirtualBox names. `<n>` is an interface index.
const FACTS: &[(&str, &str)] = &[
    ("/VirtualBox/GuestInfo/Net/Count", "guest/net/count"),
    ("/VirtualBox/GuestInfo/Net/<n>/V4/IP", "guest/net/<n>/ipv4"),
    ("/VirtualBox/GuestInfo/Net/<n>/V4/Broadcast", "guest/net/<n>/ipv4-broadcast"),
    ("/VirtualBox/GuestInfo/Net/<n>/MAC", "guest/net/<n>/mac"),
    ("/VirtualBox/GuestInfo/Net/<n>/Status", "guest/net/<n>/state"),
    ("/VirtualBox/GuestInfo/Net/<n>/Name", "guest/net/<n>/name"),
    ("/VirtualBox/GuestInfo/OS/Product", "guest/os/name"),
    ("/VirtualBox/GuestInfo/OS/Version", "guest/os/version"),
    ("/VirtualBox/GuestInfo/OS/Release", "guest/os/kernel"),
    ("/VirtualBox/GuestInfo/OS/LoggedInUsers", "guest/users/count"),
    ("/VirtualBox/GuestInfo/OS/LoggedInUsersList", "guest/users/list"),
    ("/VirtualBox/HostInfo/Hostname", "guest/hostname"),
];

fn matches(pattern: &str, s: &str) -> Option<String> {
    let (a, b) = pattern.split_once("<n>")?;
    let rest = s.strip_prefix(a)?.strip_suffix(b)?;
    rest.chars().all(|c| c.is_ascii_digit()).then(|| rest.to_string()).filter(|r| !r.is_empty())
}

/// The engine key of a VirtualBox property name.
pub fn to_key(name: &str) -> String {
    for (v, k) in FACTS {
        if *v == name {
            return k.to_string();
        }
        if let Some(n) = matches(v, name) {
            return k.replace("<n>", &n);
        }
    }
    let segs: Vec<String> = name.split('/').map(enc_segment).collect();
    format!("{PREFIX}{}", segs.join("/"))
}

/// The VirtualBox property name of an engine key, `None` when it has none.
pub fn from_key(key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix(PREFIX) {
        let segs: Option<Vec<String>> = rest.split('/').map(dec_segment).collect();
        return segs.map(|s| s.join("/"));
    }
    for (v, k) in FACTS {
        if *k == key {
            return Some(v.to_string());
        }
        if let Some(n) = matches(k, key) {
            return Some(v.replace("<n>", &n));
        }
    }
    None
}

/// The value as VirtualBox shows it (MACs without colons, `Up`/`Down`).
pub fn value_from_engine(key: &str, v: &str) -> String {
    if key.ends_with("/mac") {
        return v.replace(':', "").to_ascii_uppercase();
    }
    if key.ends_with("/state") {
        return if v == "up" { "Up".into() } else { "Down".into() };
    }
    v.to_string()
}

/// `*`, `?` and `|`-separated alternatives, as `guestproperty enumerate` takes them.
pub fn pattern_match(patterns: &str, name: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.split('|').any(|p| glob(p.as_bytes(), name.as_bytes()))
}

fn glob(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => glob(&p[1..], s) || (!s.is_empty() && glob(p, &s[1..])),
        (Some(b'?'), Some(_)) => glob(&p[1..], &s[1..]),
        (Some(a), Some(b)) if a == b => glob(&p[1..], &s[1..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_facts_have_vbox_names() {
        assert_eq!(to_key("/VirtualBox/GuestInfo/Net/0/V4/IP"), "guest/net/0/ipv4");
        assert_eq!(from_key("guest/net/3/mac").as_deref(), Some("/VirtualBox/GuestInfo/Net/3/MAC"));
        assert_eq!(value_from_engine("guest/net/0/mac", "08:00:27:aa:bb:cc"), "080027AABBCC");
    }

    #[test]
    fn other_names_round_trip_in_the_key_alphabet() {
        for n in ["/VirtualBox/GuestAdd/Vbgl/Video/SavedMode", "foo", "/a b/C_d/", "x/../y"] {
            let k = to_key(n);
            assert!(k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-/".contains(&b)), "{k}");
            assert_eq!(from_key(&k).as_deref(), Some(n));
        }
    }

    #[test]
    fn patterns() {
        assert!(pattern_match("/VirtualBox/GuestInfo/Net/*", "/VirtualBox/GuestInfo/Net/0/V4/IP"));
        assert!(pattern_match("a|b*", "bcd"));
        assert!(!pattern_match("a?", "abc"));
    }
}
