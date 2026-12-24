// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IEventSource` with passive listeners, fed from oxy-main's event bus.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::core::Event;
use vbox_model::Uuid;

use crate::api::{self, IEvent, IEventListener, IEventSource, VBoxEventType as T};
use crate::impls::machine::{attachment_struct, MachineObj};
use crate::impls::medium::MediumObj;
use crate::impls::obj;
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};
use crate::server::Server;

static NEXT: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Passive listeners that stop polling are dropped after this many queued events.
const MAX_QUEUE: usize = 1000;

/// VirtualBox's `implies()`: whether a registration for `who` wants `what`.
pub fn implies(who: T, what: T) -> bool {
    match who {
        T::Any => true,
        T::Vetoable => matches!(what, T::OnExtraDataCanChange | T::OnCanShowWindow),
        T::MachineEvent => matches!(
            what,
            T::OnMachineStateChanged | T::OnMachineDataChanged | T::OnMachineRegistered | T::OnSessionStateChanged | T::OnGuestPropertyChanged
        ),
        T::SnapshotEvent => matches!(what, T::OnSnapshotTaken | T::OnSnapshotDeleted | T::OnSnapshotChanged),
        T::InputEvent => matches!(what, T::OnKeyboardLedsChanged | T::OnMousePointerShapeChanged | T::OnMouseCapabilityChanged),
        T::Invalid => false,
        _ => who == what,
    }
}

struct ListenerState {
    interesting: Vec<T>,
    queue: VecDeque<ObjArc>,
    source: Option<u64>,
}

pub struct ListenerInner {
    id: u64,
    st: Mutex<ListenerState>,
    cv: Condvar,
}

pub struct EventSourceInner {
    pub id: u64,
    listeners: Mutex<Vec<Arc<ListenerInner>>>,
}

impl EventSourceInner {
    pub fn new() -> Arc<EventSourceInner> {
        Arc::new(EventSourceInner { id: next_id(), listeners: Mutex::new(Vec::new()) })
    }

    pub fn has_listeners(&self) -> bool {
        !self.listeners.lock().unwrap().is_empty()
    }

    /// Queue `ev` for every listener interested in `ty`.
    pub fn fire(&self, ty: T, ev: &ObjArc) {
        let mut ls = self.listeners.lock().unwrap();
        ls.retain(|l| {
            let mut st = l.st.lock().unwrap();
            if !st.interesting.iter().any(|w| implies(*w, ty)) {
                return true;
            }
            if st.queue.len() >= MAX_QUEUE {
                st.source = None;
                return false;
            }
            st.queue.push_back(ev.clone());
            l.cv.notify_all();
            true
        });
    }
}

/// Event sources of the server: the global one and one per console.
pub struct EventHub {
    pub global: Arc<EventSourceInner>,
    consoles: Mutex<HashMap<Uuid, Weak<EventSourceInner>>>,
}

impl EventHub {
    pub fn new() -> EventHub {
        EventHub { global: EventSourceInner::new(), consoles: Mutex::new(HashMap::new()) }
    }

    pub fn console(&self, machine: Uuid) -> Arc<EventSourceInner> {
        let mut m = self.consoles.lock().unwrap();
        m.retain(|_, w| w.strong_count() > 0);
        if let Some(s) = m.get(&machine).and_then(Weak::upgrade) {
            return s;
        }
        let s = EventSourceInner::new();
        m.insert(machine, Arc::downgrade(&s));
        s
    }

    fn console_existing(&self, machine: &Uuid) -> Option<Arc<EventSourceInner>> {
        self.consoles.lock().unwrap().get(machine).and_then(Weak::upgrade)
    }
}

impl Default for EventHub {
    fn default() -> Self {
        EventHub::new()
    }
}

pub struct EventSourceObj {
    pub inner: Arc<EventSourceInner>,
}

impl EventSourceObj {
    pub fn new(inner: Arc<EventSourceInner>) -> EventSourceObj {
        EventSourceObj { inner }
    }
}

impl Identity for EventSourceObj {
    fn identity(&self) -> String {
        format!("eventsource/{}", self.inner.id)
    }
}

api::vbox_object!(EventSourceObj => IEventSource);

pub struct ListenerObj {
    pub inner: Arc<ListenerInner>,
}

impl Identity for ListenerObj {
    fn identity(&self) -> String {
        format!("listener/{}", self.inner.id)
    }
}

api::vbox_object!(ListenerObj => IEventListener);

impl IEventListener for ListenerObj {
    fn handle_event(&self, _ctx: &Ctx, _event: Option<ObjArc>) -> ApiResult<()> {
        Ok(())
    }
}

fn listener_of(l: &Option<ObjArc>) -> ApiResult<Arc<ListenerInner>> {
    l.as_ref()
        .and_then(|o| o.as_any().downcast_ref::<ListenerObj>())
        .map(|l| l.inner.clone())
        .ok_or_else(|| ApiError::invalid_arg("Not a passive listener created by IEventSource::createListener"))
}

impl IEventSource for EventSourceObj {
    fn create_listener(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let inner = Arc::new(ListenerInner {
            id: next_id(),
            st: Mutex::new(ListenerState { interesting: Vec::new(), queue: VecDeque::new(), source: None }),
            cv: Condvar::new(),
        });
        Ok(obj(ListenerObj { inner }))
    }

    fn register_listener(&self, _ctx: &Ctx, listener: Option<ObjArc>, interesting: Vec<T>, active: bool) -> ApiResult<()> {
        let l = listener_of(&listener)?;
        if active {
            return Err(ApiError::invalid_arg("Active listeners cannot be used through the web service; register a passive listener"));
        }
        let mut ls = self.inner.listeners.lock().unwrap();
        if ls.iter().any(|x| x.id == l.id) {
            return Err(ApiError::invalid_arg("This listener is already registered"));
        }
        {
            let mut st = l.st.lock().unwrap();
            st.interesting = interesting;
            st.queue.clear();
            st.source = Some(self.inner.id);
        }
        ls.push(l);
        Ok(())
    }

    fn unregister_listener(&self, _ctx: &Ctx, listener: Option<ObjArc>) -> ApiResult<()> {
        let l = listener_of(&listener)?;
        let mut ls = self.inner.listeners.lock().unwrap();
        let before = ls.len();
        ls.retain(|x| x.id != l.id);
        if ls.len() == before {
            return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, "Listener was never registered"));
        }
        let mut st = l.st.lock().unwrap();
        st.source = None;
        st.queue.clear();
        l.cv.notify_all();
        Ok(())
    }

    fn fire_event(&self, _ctx: &Ctx, event: Option<ObjArc>, _timeout: i32) -> ApiResult<bool> {
        let ev = event.ok_or_else(|| ApiError::invalid_arg("No event"))?;
        let ty = ev.as_ievent().ok_or_else(|| ApiError::invalid_arg("Not an event"))?.get_type(_ctx)?;
        self.inner.fire(ty, &ev);
        Ok(true)
    }

    fn get_event(&self, _ctx: &Ctx, listener: Option<ObjArc>, timeout: i32) -> ApiResult<Option<ObjArc>> {
        let l = listener_of(&listener)?;
        let deadline = (timeout >= 0).then(|| Instant::now() + Duration::from_millis(timeout as u64));
        let mut st = l.st.lock().unwrap();
        loop {
            if st.source != Some(self.inner.id) {
                return Err(ApiError::code(crate::core::ResultCode::ObjectNotFound, "Listener was never registered"));
            }
            if let Some(e) = st.queue.pop_front() {
                return Ok(Some(e));
            }
            match deadline {
                None => st = l.cv.wait(st).unwrap(),
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return Ok(None);
                    }
                    st = l.cv.wait_timeout(st, d - now).unwrap().0;
                }
            }
        }
    }

    fn event_processed(&self, _ctx: &Ctx, listener: Option<ObjArc>, _event: Option<ObjArc>) -> ApiResult<()> {
        listener_of(&listener).map(|_| ())
    }
}

/// Data common to every event.
pub struct EventBase {
    id: u64,
    ty: T,
    source: Arc<EventSourceInner>,
}

impl EventBase {
    fn new(ty: T, source: &Arc<EventSourceInner>) -> EventBase {
        EventBase { id: next_id(), ty, source: source.clone() }
    }
}

macro_rules! event {
    ($name:ident => $iface:ident { $($f:ident: $t:ty),* $(,)? }) => {
        pub struct $name {
            base: EventBase,
            $(pub $f: $t,)*
        }
        impl Identity for $name {
            fn identity(&self) -> String {
                format!("event/{}", self.base.id)
            }
        }
        api::vbox_object!($name => $iface);
        impl IEvent for $name {
            fn get_type(&self, _ctx: &Ctx) -> ApiResult<T> {
                Ok(self.base.ty)
            }
            fn get_source(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
                Ok(obj(EventSourceObj::new(self.base.source.clone())))
            }
            fn get_waitable(&self, _ctx: &Ctx) -> ApiResult<bool> {
                Ok(false)
            }
            fn set_processed(&self, _ctx: &Ctx) -> ApiResult<()> {
                Ok(())
            }
            fn wait_processed(&self, _ctx: &Ctx, _timeout: i32) -> ApiResult<bool> {
                Ok(true)
            }
        }
    };
}

macro_rules! machine_event {
    ($name:ident) => {
        impl api::IMachineEvent for $name {
            fn get_machine_id(&self, _ctx: &Ctx) -> ApiResult<String> {
                Ok(self.machine.to_string())
            }
        }
    };
}

macro_rules! snapshot_event {
    ($name:ident => $iface:ident) => {
        event!($name => $iface { machine: Uuid, snapshot: Uuid });
        machine_event!($name);
        impl api::ISnapshotEvent for $name {
            fn get_snapshot_id(&self, _ctx: &Ctx) -> ApiResult<String> {
                Ok(self.snapshot.to_string())
            }
        }
        impl api::$iface for $name {
            fn get_midl_does_not_like_empty_interfaces(&self, _ctx: &Ctx) -> ApiResult<bool> {
                Ok(false)
            }
        }
    };
}

event!(MachineStateChangedEvent => IMachineStateChangedEvent { machine: Uuid, state: api::MachineState });
machine_event!(MachineStateChangedEvent);
impl api::IMachineStateChangedEvent for MachineStateChangedEvent {
    fn get_state(&self, _ctx: &Ctx) -> ApiResult<api::MachineState> {
        Ok(self.state)
    }
}

event!(MachineDataChangedEvent => IMachineDataChangedEvent { machine: Uuid });
machine_event!(MachineDataChangedEvent);
impl api::IMachineDataChangedEvent for MachineDataChangedEvent {
    fn get_temporary(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }
}

event!(MachineRegisteredEvent => IMachineRegisteredEvent { machine: Uuid, registered: bool });
machine_event!(MachineRegisteredEvent);
impl api::IMachineRegisteredEvent for MachineRegisteredEvent {
    fn get_registered(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.registered)
    }
}

event!(SessionStateChangedEvent => ISessionStateChangedEvent { machine: Uuid, state: api::SessionState });
machine_event!(SessionStateChangedEvent);
impl api::ISessionStateChangedEvent for SessionStateChangedEvent {
    fn get_state(&self, _ctx: &Ctx) -> ApiResult<api::SessionState> {
        Ok(self.state)
    }
}

snapshot_event!(SnapshotTakenEvent => ISnapshotTakenEvent);
snapshot_event!(SnapshotDeletedEvent => ISnapshotDeletedEvent);
snapshot_event!(SnapshotRestoredEvent => ISnapshotRestoredEvent);
snapshot_event!(SnapshotChangedEvent => ISnapshotChangedEvent);

event!(MediumRegisteredEvent => IMediumRegisteredEvent { medium: Uuid, device: api::DeviceType, registered: bool });
impl api::IMediumRegisteredEvent for MediumRegisteredEvent {
    fn get_medium_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.medium.to_string())
    }
    fn get_medium_type(&self, _ctx: &Ctx) -> ApiResult<api::DeviceType> {
        Ok(self.device)
    }
    fn get_registered(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.registered)
    }
}

event!(MediumConfigChangedEvent => IMediumConfigChangedEvent { medium: Uuid });
impl api::IMediumConfigChangedEvent for MediumConfigChangedEvent {
    fn get_medium(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(MediumObj::registered(ctx, self.medium)))
    }
}

event!(ExtraDataChangedEvent => IExtraDataChangedEvent { machine: Option<Uuid>, key: String, value: String });
impl api::IExtraDataChangedEvent for ExtraDataChangedEvent {
    fn get_machine_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.machine.map(|m| m.to_string()).unwrap_or_default())
    }
    fn get_key(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.key.clone())
    }
    fn get_value(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.value.clone())
    }
}

event!(GuestPropertyChangedEvent => IGuestPropertyChangedEvent { machine: Uuid, name: String, value: String, flags: String, deleted: bool });
machine_event!(GuestPropertyChangedEvent);
impl api::IGuestPropertyChangedEvent for GuestPropertyChangedEvent {
    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.name.clone())
    }
    fn get_value(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.value.clone())
    }
    fn get_flags(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.flags.clone())
    }
    fn get_f_was_deleted(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.deleted)
    }
}

event!(StorageDeviceChangedEvent => IStorageDeviceChangedEvent { machine: Uuid, controller: String, port: u32, device: u32, removed: bool });
impl api::IStorageDeviceChangedEvent for StorageDeviceChangedEvent {
    fn get_storage_device(&self, ctx: &Ctx) -> ApiResult<api::IMediumAttachment> {
        let m = MachineObj::registered(self.machine);
        let view = ctx.core().machine_info(&self.machine)?.machine;
        let a = view
            .hardware
            .controller(&self.controller)
            .and_then(|c| c.attachment(self.port, self.device))
            .cloned()
            .unwrap_or_else(|| vbox_model::Attachment { port: self.port, device: self.device, ..Default::default() });
        Ok(attachment_struct(&m, &self.controller, &a))
    }
    fn get_removed(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.removed)
    }
    fn get_silent(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(false)
    }
}

event!(StateChangedEvent => IStateChangedEvent { state: api::MachineState });
impl api::IStateChangedEvent for StateChangedEvent {
    fn get_state(&self, _ctx: &Ctx) -> ApiResult<api::MachineState> {
        Ok(self.state)
    }
}

event!(OtherEvent => IEvent {});

macro_rules! natnet_event {
    ($name:ident) => {
        impl api::INATNetworkChangedEvent for $name {
            fn get_network_name(&self, _ctx: &Ctx) -> ApiResult<String> {
                Ok(self.network.clone())
            }
        }
    };
}

event!(NatNetworkStartStopEvent => INATNetworkStartStopEvent { network: String, start: bool });
natnet_event!(NatNetworkStartStopEvent);
impl api::INATNetworkStartStopEvent for NatNetworkStartStopEvent {
    fn get_start_event(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.start)
    }
}

event!(NatNetworkCreationDeletionEvent => INATNetworkCreationDeletionEvent { network: String, creation: bool });
natnet_event!(NatNetworkCreationDeletionEvent);
impl api::INATNetworkAlterEvent for NatNetworkCreationDeletionEvent {}
impl api::INATNetworkCreationDeletionEvent for NatNetworkCreationDeletionEvent {
    fn get_creation_event(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.creation)
    }
}

event!(NatNetworkSettingEvent => INATNetworkSettingEvent { network: String });
natnet_event!(NatNetworkSettingEvent);
impl api::INATNetworkAlterEvent for NatNetworkSettingEvent {}
impl NatNetworkSettingEvent {
    fn get(&self, ctx: &Ctx) -> ApiResult<vbox_model::NatNetwork> {
        Ok(ctx.core().find_nat_network(&self.network)?)
    }
}
impl api::INATNetworkSettingEvent for NatNetworkSettingEvent {
    fn get_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.enabled)
    }
    fn get_network(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.network)
    }
    fn get_gateway(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(ctx.core().nat_network_addresses(&self.network)?.gateway)
    }
    fn get_advertise_default_i_pv6_route_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.advertise_default_ipv6_route)
    }
    fn get_need_dhcp_server(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.need_dhcp)
    }
}

event!(NatNetworkPortForwardEvent => INATNetworkPortForwardEvent { network: String, ipv6: bool, rule: vbox_model::PortForward, added: bool });
natnet_event!(NatNetworkPortForwardEvent);
impl api::INATNetworkAlterEvent for NatNetworkPortForwardEvent {}
impl api::INATNetworkPortForwardEvent for NatNetworkPortForwardEvent {
    fn get_create(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.added)
    }
    fn get_ipv6(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.ipv6)
    }
    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.rule.name.clone())
    }
    fn get_proto(&self, _ctx: &Ctx) -> ApiResult<api::NATProtocol> {
        Ok(if self.rule.protocol == vbox_model::NatProtocol::Udp { api::NATProtocol::UDP } else { api::NATProtocol::TCP })
    }
    fn get_host_ip(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.rule.host_ip.clone())
    }
    fn get_host_port(&self, _ctx: &Ctx) -> ApiResult<i32> {
        Ok(i32::from(self.rule.host_port))
    }
    fn get_guest_ip(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.rule.guest_ip.clone())
    }
    fn get_guest_port(&self, _ctx: &Ctx) -> ApiResult<i32> {
        Ok(i32::from(self.rule.guest_port))
    }
}

/// `convert`, or `None` for events VirtualBox has no counterpart for
/// (DHCP server and host-only changes, service failures).
pub fn convert_event(e: &Event, src: &Arc<EventSourceInner>) -> Option<(T, ObjArc)> {
    use crate::core::{NetChange, NetKind};
    let base = |t| EventBase::new(t, src);
    Some(match e.clone() {
        Event::NetworkChanged { kind: NetKind::NatNetwork, name, change } => match change {
            NetChange::Created | NetChange::Removed => (
                T::OnNATNetworkCreationDeletion,
                Arc::new(NatNetworkCreationDeletionEvent { base: base(T::OnNATNetworkCreationDeletion), network: name, creation: change == NetChange::Created }),
            ),
            NetChange::Changed => (T::OnNATNetworkSetting, Arc::new(NatNetworkSettingEvent { base: base(T::OnNATNetworkSetting), network: name })),
        },
        Event::NetworkServiceStateChanged { kind: NetKind::NatNetwork, name, running } => {
            (T::OnNATNetworkStartStop, Arc::new(NatNetworkStartStopEvent { base: base(T::OnNATNetworkStartStop), network: name, start: running }))
        }
        Event::NatNetworkPortForward { network, ipv6, rule, added } => {
            (T::OnNATNetworkPortForward, Arc::new(NatNetworkPortForwardEvent { base: base(T::OnNATNetworkPortForward), network, ipv6, rule, added }))
        }
        Event::NetworkChanged { .. } | Event::NetworkServiceStateChanged { .. } | Event::NetworkServiceError { .. } => return None,
        other => return Some(convert(&other, src)),
    })
}

fn ms(s: crate::core::MachineState) -> api::MachineState {
    api::MachineState::from_value(s as i64).unwrap_or(api::MachineState::Null)
}

fn ss(s: crate::core::SessionState) -> api::SessionState {
    api::SessionState::from_value(s as i64).unwrap_or(api::SessionState::Null)
}

/// Convert an oxy-main event for delivery on `src`. Events without a
/// VirtualBox counterpart come back as an `Invalid` event nobody receives.
pub fn convert(e: &Event, src: &Arc<EventSourceInner>) -> (T, ObjArc) {
    match e.clone() {
        Event::MachineStateChanged { machine, state } => (
            T::OnMachineStateChanged,
            Arc::new(MachineStateChangedEvent { base: EventBase::new(T::OnMachineStateChanged, src), machine, state: ms(state) }),
        ),
        Event::MachineDataChanged { machine } => (
            T::OnMachineDataChanged,
            Arc::new(MachineDataChangedEvent { base: EventBase::new(T::OnMachineDataChanged, src), machine }),
        ),
        Event::MachineRegistered { machine, registered } => (
            T::OnMachineRegistered,
            Arc::new(MachineRegisteredEvent { base: EventBase::new(T::OnMachineRegistered, src), machine, registered }),
        ),
        Event::SessionStateChanged { machine, state } => (
            T::OnSessionStateChanged,
            Arc::new(SessionStateChangedEvent { base: EventBase::new(T::OnSessionStateChanged, src), machine, state: ss(state) }),
        ),
        Event::SnapshotTaken { machine, snapshot } => {
            (T::OnSnapshotTaken, Arc::new(SnapshotTakenEvent { base: EventBase::new(T::OnSnapshotTaken, src), machine, snapshot }))
        }
        Event::SnapshotDeleted { machine, snapshot } => {
            (T::OnSnapshotDeleted, Arc::new(SnapshotDeletedEvent { base: EventBase::new(T::OnSnapshotDeleted, src), machine, snapshot }))
        }
        Event::SnapshotRestored { machine, snapshot } => (
            T::OnSnapshotRestored,
            Arc::new(SnapshotRestoredEvent { base: EventBase::new(T::OnSnapshotRestored, src), machine, snapshot }),
        ),
        Event::SnapshotChanged { machine, snapshot } => {
            (T::OnSnapshotChanged, Arc::new(SnapshotChangedEvent { base: EventBase::new(T::OnSnapshotChanged, src), machine, snapshot }))
        }
        Event::MediumRegistered { medium, device, registered } => (
            T::OnMediumRegistered,
            Arc::new(MediumRegisteredEvent {
                base: EventBase::new(T::OnMediumRegistered, src),
                medium,
                device: crate::impls::m2a(device),
                registered,
            }),
        ),
        Event::MediumChanged { medium } => (
            T::OnMediumConfigChanged,
            Arc::new(MediumConfigChangedEvent { base: EventBase::new(T::OnMediumConfigChanged, src), medium }),
        ),
        Event::ExtraDataChanged { machine, key, value } => (
            T::OnExtraDataChanged,
            Arc::new(ExtraDataChangedEvent { base: EventBase::new(T::OnExtraDataChanged, src), machine, key, value }),
        ),
        Event::GuestPropertyChanged { machine, name, value, flags, deleted } => (
            T::OnGuestPropertyChanged,
            Arc::new(GuestPropertyChangedEvent { base: EventBase::new(T::OnGuestPropertyChanged, src), machine, name, value, flags, deleted }),
        ),
        Event::StorageDeviceChanged { machine, controller, port, device, removed } => (
            T::OnStorageDeviceChanged,
            Arc::new(StorageDeviceChangedEvent {
                base: EventBase::new(T::OnStorageDeviceChanged, src),
                machine,
                controller,
                port,
                device,
                removed,
            }),
        ),
        ref net @ (Event::NetworkChanged { .. }
        | Event::NetworkServiceStateChanged { .. }
        | Event::NatNetworkPortForward { .. }
        | Event::NetworkServiceError { .. }) => {
            convert_event(net, src).unwrap_or_else(|| (T::Invalid, Arc::new(OtherEvent { base: EventBase::new(T::Invalid, src) }) as ObjArc))
        }
    }
}

/// Forward oxy-main events to the global source and per-machine consoles.
pub fn start_pump(srv: &Arc<Server>) {
    let rx = srv.core.events().subscribe();
    let weak = Arc::downgrade(srv);
    std::thread::Builder::new()
        .name("event-pump".into())
        .spawn(move || loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(e) => {
                    let Some(s) = weak.upgrade() else { return };
                    if s.events.global.has_listeners()
                        && let Some((ty, ev)) = convert_event(&e, &s.events.global)
                    {
                        s.events.global.fire(ty, &ev);
                    }
                    if let Event::MachineStateChanged { machine, state } = &e
                        && let Some(c) = s.events.console_existing(machine)
                    {
                        let ev: ObjArc = Arc::new(StateChangedEvent { base: EventBase::new(T::OnStateChanged, &c), state: ms(*state) });
                        c.fire(T::OnStateChanged, &ev);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if weak.upgrade().is_none_or(|s| s.stopped()) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        })
        .expect("spawn event pump");
}
