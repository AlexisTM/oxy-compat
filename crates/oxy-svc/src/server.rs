// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Shared web service state: the oxy-main core, websessions, the global
//! event source, progress registry, and the hardcoded web-only interfaces
//! (`IManagedObjectRef`, `IWebsessionManager`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use crate::core::Core;
use vbox_model::Uuid;

use crate::impls::events::{EventHub, EventSourceInner};
use crate::impls::progress::ProgressObj;
use crate::impls::session::SessionObj;
use crate::impls::vbox::VirtualBoxObj;
use crate::refs::Refs;
use crate::rt::{node_text, ApiError, Ctx, Fault, ObjArc, Reader, Writer, E_FAIL};

pub struct Server {
    pub core: Arc<Core>,
    pub refs: Refs,
    /// `-A`: authentication library forced into the system properties.
    pub auth_library: Mutex<Option<String>>,
    pub events: EventHub,
    pub progresses: Mutex<HashMap<Uuid, Weak<ProgressObj>>>,
    /// Machines unregistered through the API, kept for `deleteConfig`.
    pub unregistered: Mutex<HashMap<Uuid, crate::core::Unregistered>>,
    stop: AtomicBool,
    vbox: OnceLock<ObjArc>,
    me: Weak<Server>,
}

impl Server {
    /// A server on `core`, with its event pump and VM poller threads.
    pub fn new(core: Arc<Core>) -> Arc<Server> {
        let srv = Arc::new_cyclic(|me| Server {
            core,
            refs: Refs::new(),
            auth_library: Mutex::new(None),
            events: EventHub::new(),
            progresses: Mutex::new(HashMap::new()),
            unregistered: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            vbox: OnceLock::new(),
            me: me.clone(),
        });
        crate::impls::events::start_pump(&srv);
        let weak = Arc::downgrade(&srv);
        std::thread::Builder::new()
            .name("vm-poll".into())
            .spawn(move || {
                while let Some(s) = weak.upgrade() {
                    if s.stopped() {
                        break;
                    }
                    let _ = s.core.poll_vms();
                    drop(s);
                    std::thread::sleep(Duration::from_millis(250));
                }
            })
            .expect("spawn vm poller");
        srv
    }

    pub fn arc(&self) -> Arc<Server> {
        self.me.upgrade().expect("server alive")
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        self.refs.clear();
    }

    /// The `IVirtualBox` singleton.
    pub fn vbox(&self) -> ObjArc {
        self.vbox.get_or_init(|| Arc::new(VirtualBoxObj::new(&self.arc()))).clone()
    }

    pub fn global_events(&self) -> Arc<EventSourceInner> {
        self.events.global.clone()
    }

    pub fn track_progress(&self, p: &Arc<ProgressObj>) {
        let mut m = self.progresses.lock().unwrap();
        m.retain(|_, w| w.strong_count() > 0);
        m.insert(p.uuid, Arc::downgrade(p));
    }

    /// Apply `-A` the way vboxwebsrv's watchdog does: write it into the
    /// system properties when it differs.
    pub fn sync_auth_library(&self) {
        let Some(lib) = self.auth_library.lock().unwrap().clone() else { return };
        if lib.is_empty() {
            return;
        }
        let cur = self.core.global_config().map(|g| g.system_properties.web_service_auth_library).unwrap_or_default();
        if cur != lib {
            let _ = self.core.modify_global(|g| {
                g.system_properties.web_service_auth_library = lib.clone();
                Ok(())
            });
        }
    }
}

/// `IManagedObjectRef` and `IWebsessionManager`.
pub fn hardcoded(ctx: &Ctx, op: &str, r: &Reader<'_, '_>, w: &mut Writer) -> Result<(), Fault> {
    let srv = ctx.srv.clone();
    match op {
        "IManagedObjectRef_getInterfaceName" => {
            let o = r.this(ctx)?;
            w.leaf("returnval", o.interface_name());
            Ok(())
        }
        "IManagedObjectRef_release" => {
            let id = node_text(r.child("_this")).trim().to_string();
            if srv.refs.release(&id) { Ok(()) } else { Err(Fault::InvalidObject(id)) }
        }
        "IWebsessionManager_logon" => {
            let user = node_text(r.child("username")).to_string();
            let pass = node_text(r.child("password")).to_string();
            if !crate::auth::authenticate(&srv, &user, &pass) {
                return Err(Fault::Runtime { this: String::new(), error: ApiError::new(E_FAIL, "Authentication failed").within("IWebsessionManager") });
            }
            let ws = srv.refs.create_websession();
            ctx.set_websession(Some(ws));
            let id = ctx.reference(&srv.vbox());
            w.leaf("returnval", &id);
            Ok(())
        }
        "IWebsessionManager_getSessionObject" => {
            let id = node_text(r.child("refIVirtualBox")).trim().to_string();
            if ctx.resolve(&id)?.is_none() {
                return Err(Fault::InvalidObject(id));
            }
            let s: ObjArc = Arc::new(SessionObj::new(&srv));
            let rid = ctx.reference(&s);
            w.leaf("returnval", &rid);
            Ok(())
        }
        "IWebsessionManager_logoff" => {
            let id = node_text(r.child("refIVirtualBox")).trim().to_string();
            if let Some((ws, _)) = crate::refs::split_ref(&id) {
                srv.refs.destroy_websession(ws);
            }
            Ok(())
        }
        _ => Err(Fault::client(format!("Method '{op}' not implemented: method name or namespace not recognized"))),
    }
}
