// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Websessions and managed object references.
//!
//! A reference is `<websession id>-<object id>`, both 16 hex digits, as
//! vboxwebsrv formats them. A websession that sees no lookup for the
//! timeout is destroyed with every object it references.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::rt::ObjArc;

struct Entry {
    obj: ObjArc,
    key: String,
}

struct Websession {
    next_id: u64,
    objects: HashMap<u64, Entry>,
    by_key: HashMap<String, u64>,
    last_lookup: Instant,
}

impl Websession {
    fn new() -> Self {
        // Object ids start at 1; 0 is the websession itself in logon's parent ref.
        Websession { next_id: 1, objects: HashMap::new(), by_key: HashMap::new(), last_lookup: Instant::now() }
    }
}

#[derive(Default)]
pub struct Refs {
    sessions: Mutex<HashMap<u64, Websession>>,
}

pub fn format_ref(ws: u64, obj: u64) -> String {
    format!("{ws:016x}-{obj:016x}")
}

/// Split a reference into (websession, object); `None` for malformed ones.
pub fn split_ref(id: &str) -> Option<(u64, u64)> {
    if id.len() != 33 || id.as_bytes()[16] != b'-' {
        return None;
    }
    Some((u64::from_str_radix(&id[..16], 16).ok()?, u64::from_str_radix(&id[17..], 16).ok()?))
}

fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    // SAFETY: getrandom writes at most b.len() bytes into the valid buffer.
    let n = unsafe { libc::getrandom(b.as_mut_ptr().cast(), b.len(), 0) };
    if n != b.len() as isize {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        return t.as_nanos() as u64 ^ u64::from(std::process::id()).rotate_left(32);
    }
    u64::from_ne_bytes(b)
}

impl Refs {
    pub fn new() -> Refs {
        Refs::default()
    }

    /// A new websession id.
    pub fn create_websession(&self) -> u64 {
        let mut s = self.sessions.lock().unwrap();
        loop {
            let id = random_u64();
            if id != 0 && !s.contains_key(&id) {
                s.insert(id, Websession::new());
                return id;
            }
        }
    }

    pub fn has_websession(&self, ws: u64) -> bool {
        self.sessions.lock().unwrap().contains_key(&ws)
    }

    /// Destroy a websession and every reference in it.
    pub fn destroy_websession(&self, ws: u64) -> bool {
        let gone = self.sessions.lock().unwrap().remove(&ws);
        let found = gone.is_some();
        drop(gone);
        found
    }

    /// Find or create the reference of `obj` in `ws`.
    pub fn register(&self, ws: u64, obj: &ObjArc) -> String {
        let key = obj.identity();
        let mut s = self.sessions.lock().unwrap();
        let Some(w) = s.get_mut(&ws) else { return String::new() };
        if let Some(id) = w.by_key.get(&key) {
            return format_ref(ws, *id);
        }
        let id = w.next_id;
        w.next_id += 1;
        w.objects.insert(id, Entry { obj: obj.clone(), key: key.clone() });
        w.by_key.insert(key, id);
        w.last_lookup = Instant::now();
        format_ref(ws, id)
    }

    /// Resolve a reference, touching its websession.
    pub fn lookup(&self, id: &str) -> Option<(u64, ObjArc)> {
        let (ws, oid) = split_ref(id)?;
        let mut s = self.sessions.lock().unwrap();
        let w = s.get_mut(&ws)?;
        w.last_lookup = Instant::now();
        w.objects.get(&oid).map(|e| (ws, e.obj.clone()))
    }

    /// `IManagedObjectRef::release`.
    pub fn release(&self, id: &str) -> bool {
        let Some((ws, oid)) = split_ref(id) else { return false };
        let removed = {
            let mut s = self.sessions.lock().unwrap();
            let Some(w) = s.get_mut(&ws) else { return false };
            w.last_lookup = Instant::now();
            let e = w.objects.remove(&oid);
            if let Some(e) = &e {
                w.by_key.remove(&e.key);
            }
            e
        };
        removed.is_some()
    }

    /// Destroy websessions idle for longer than `timeout`. Returns how many.
    pub fn expire(&self, timeout: Duration) -> usize {
        let gone: Vec<Websession> = {
            let mut s = self.sessions.lock().unwrap();
            let now = Instant::now();
            let dead: Vec<u64> = s.iter().filter(|(_, w)| now.duration_since(w.last_lookup) > timeout).map(|(k, _)| *k).collect();
            dead.into_iter().filter_map(|k| s.remove(&k)).collect()
        };
        gone.len()
    }

    /// (websessions, references) for statistics.
    pub fn counts(&self) -> (usize, usize) {
        let s = self.sessions.lock().unwrap();
        (s.len(), s.values().map(|w| w.objects.len()).sum())
    }

    /// Drop everything (server shutdown).
    pub fn clear(&self) {
        let all: Vec<Websession> = self.sessions.lock().unwrap().drain().map(|(_, w)| w).collect();
        drop(all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_format() {
        let r = format_ref(0x1234, 7);
        assert_eq!(r, "0000000000001234-0000000000000007");
        assert_eq!(split_ref(&r), Some((0x1234, 7)));
        assert_eq!(split_ref("bogus"), None);
        assert_eq!(split_ref("0000000000001234_0000000000000007"), None);
    }
}
