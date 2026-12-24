// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Web service logon authentication through the library named by the
//! `webServiceAuthLibrary` system property, as vboxwebsrv does:
//! `null` lets everyone in, `VBoxAuthSimple` checks SHA-256 hashes in the
//! global extra data, `VBoxAuth` (the default) asks PAM, and anything else
//! is loaded as an external library exporting `AuthEntry3`/`2`/`AuthEntry`.

use std::ffi::{c_char, c_int, c_uint, c_void, CString};

use sha2::{Digest, Sha256};

use crate::server::Server;

const MAX_CRED: usize = 1024;

pub fn authenticate(srv: &Server, user: &str, password: &str) -> bool {
    srv.sync_auth_library();
    if user.len() >= MAX_CRED || password.len() >= MAX_CRED {
        return false;
    }
    let lib = srv.core.global_config().map(|g| g.system_properties.web_service_auth_library).unwrap_or_default();
    match lib.as_str() {
        "null" => true,
        "VBoxAuthSimple" => simple(srv, user, password),
        "" | "VBoxAuth" => pam(user, password),
        other => external(other, user, password),
    }
}

fn simple(srv: &Server, user: &str, password: &str) -> bool {
    let user = user.rsplit('\\').next().unwrap_or(user);
    let Ok(Some(stored)) = srv.core.global_extra_data(&format!("VBoxAuthSimple/users/{user}")) else { return false };
    let digest = Sha256::digest(password.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    !stored.is_empty() && stored == hex
}

/// dlopen handle closed on drop.
struct Lib(*mut c_void);

impl Lib {
    fn open(name: &str) -> Option<Lib> {
        let c = CString::new(name).ok()?;
        // SAFETY: dlopen with a valid NUL-terminated name; null is handled.
        let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if h.is_null() { None } else { Some(Lib(h)) }
    }

    fn sym(&self, name: &str) -> Option<*mut c_void> {
        let c = CString::new(name).ok()?;
        // SAFETY: self.0 is a live dlopen handle and c is NUL-terminated.
        let p = unsafe { libc::dlsym(self.0, c.as_ptr()) };
        if p.is_null() { None } else { Some(p) }
    }
}

impl Drop for Lib {
    fn drop(&mut self) {
        // SAFETY: self.0 came from dlopen and is closed once.
        unsafe { libc::dlclose(self.0) };
    }
}

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    appdata: *mut c_void,
}

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;

struct PamCreds {
    user: CString,
    password: CString,
}

extern "C" fn pam_conv(n: c_int, msgs: *mut *const PamMessage, resp: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if n <= 0 || msgs.is_null() || resp.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: PAM passes back the appdata pointer we gave pam_start, which
    // points to a PamCreds alive for the whole pam transaction.
    let creds = unsafe { &*(data as *const PamCreds) };
    // SAFETY: calloc result is checked; PAM frees the array and strings.
    let out = unsafe { libc::calloc(n as usize, std::mem::size_of::<PamResponse>()) } as *mut PamResponse;
    if out.is_null() {
        return PAM_BUF_ERR;
    }
    for i in 0..n as usize {
        // SAFETY: Linux PAM passes an array of n message pointers.
        let m = unsafe { &**msgs.add(i) };
        let text = match m.msg_style {
            PAM_PROMPT_ECHO_OFF => Some(&creds.password),
            PAM_PROMPT_ECHO_ON => Some(&creds.user),
            _ => None,
        };
        if let Some(t) = text {
            // SAFETY: strdup of a valid C string; out has n entries.
            unsafe { (*out.add(i)).resp = libc::strdup(t.as_ptr()) };
        }
    }
    // SAFETY: resp is a valid out pointer from PAM.
    unsafe { *resp = out };
    PAM_SUCCESS
}

type PamStart = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *mut *mut c_void) -> c_int;
type PamFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

fn pam(user: &str, password: &str) -> bool {
    let service = std::env::var("VBOX_AUTH_PAM_SERVICE")
        .or_else(|_| std::env::var("VRDP_AUTH_PAM_SERVICE"))
        .unwrap_or_else(|_| "login".into());
    let Some(lib) = Lib::open("libpam.so.0").or_else(|| Lib::open("libpam.so")) else { return false };
    let (Some(start), Some(authn), Some(acct), Some(end)) =
        (lib.sym("pam_start"), lib.sym("pam_authenticate"), lib.sym("pam_acct_mgmt"), lib.sym("pam_end"))
    else {
        return false;
    };
    let (Ok(svc), Ok(u), Ok(p)) = (CString::new(service), CString::new(user), CString::new(password)) else { return false };
    let creds = PamCreds { user: u, password: p };
    let conv = PamConv { conv: pam_conv, appdata: &creds as *const PamCreds as *mut c_void };
    // SAFETY: the symbols have the libpam prototypes declared above; every
    // pointer passed stays valid until pam_end returns.
    unsafe {
        let start: PamStart = std::mem::transmute(start);
        let authn: PamFn = std::mem::transmute(authn);
        let acct: PamFn = std::mem::transmute(acct);
        let end: PamFn = std::mem::transmute(end);
        let mut h: *mut c_void = std::ptr::null_mut();
        if start(svc.as_ptr(), creds.user.as_ptr(), &conv, &mut h) != PAM_SUCCESS {
            return false;
        }
        let mut rc = authn(h, 0);
        if rc == PAM_SUCCESS {
            rc = acct(h, 0);
        }
        end(h, rc);
        rc == PAM_SUCCESS
    }
}

type AuthEntry3 = unsafe extern "C" fn(*const c_char, *const c_void, c_int, *const c_char, *const c_char, *const c_char, c_int, c_uint) -> c_int;
type AuthEntry2 = unsafe extern "C" fn(*const c_void, c_int, *const c_char, *const c_char, *const c_char, c_int, c_uint) -> c_int;
type AuthEntry1 = unsafe extern "C" fn(*const c_void, c_int, *const c_char, *const c_char, *const c_char) -> c_int;

const AUTH_GRANTED: c_int = 1;

fn external(name: &str, user: &str, password: &str) -> bool {
    let candidates = if name.contains('/') {
        vec![name.to_string()]
    } else {
        vec![name.to_string(), format!("{name}.so"), format!("/usr/lib/virtualbox/{name}.so")]
    };
    let Some(lib) = candidates.iter().find_map(|c| Lib::open(c)) else { return false };
    let (Ok(u), Ok(p)) = (CString::new(user), CString::new(password)) else { return false };
    let caller = c"webservice";
    // SAFETY: the entry points follow VBoxAuth.h; strings outlive the call.
    unsafe {
        if let Some(f) = lib.sym("AuthEntry3") {
            let f: AuthEntry3 = std::mem::transmute(f);
            return f(caller.as_ptr(), std::ptr::null(), 0, u.as_ptr(), p.as_ptr(), std::ptr::null(), 1, 0) == AUTH_GRANTED;
        }
        if let Some(f) = lib.sym("AuthEntry2") {
            let f: AuthEntry2 = std::mem::transmute(f);
            return f(std::ptr::null(), 0, u.as_ptr(), p.as_ptr(), std::ptr::null(), 1, 0) == AUTH_GRANTED;
        }
        if let Some(f) = lib.sym("AuthEntry") {
            let f: AuthEntry1 = std::mem::transmute(f);
            return f(std::ptr::null(), 0, u.as_ptr(), p.as_ptr(), std::ptr::null()) == AUTH_GRANTED;
        }
    }
    false
}
