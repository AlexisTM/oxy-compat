// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Typed event bus. Listeners get every event fired after they subscribed,
//! in order; a daemon forwards them to its clients.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;

use vbox_model::{DeviceType, PortForward, Uuid};

use super::state::{MachineState, SessionState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    MachineStateChanged { machine: Uuid, state: MachineState },
    MachineDataChanged { machine: Uuid },
    MachineRegistered { machine: Uuid, registered: bool },
    SessionStateChanged { machine: Uuid, state: SessionState },
    SnapshotTaken { machine: Uuid, snapshot: Uuid },
    SnapshotDeleted { machine: Uuid, snapshot: Uuid },
    SnapshotRestored { machine: Uuid, snapshot: Uuid },
    SnapshotChanged { machine: Uuid, snapshot: Uuid },
    MediumRegistered { medium: Uuid, device: DeviceType, registered: bool },
    MediumChanged { medium: Uuid },
    /// `machine` is `None` for global extra data.
    ExtraDataChanged { machine: Option<Uuid>, key: String, value: String },
    GuestPropertyChanged { machine: Uuid, name: String, value: String, flags: String, deleted: bool },
    StorageDeviceChanged { machine: Uuid, controller: String, port: u32, device: u32, removed: bool },
    /// A DHCP server, NAT network, host-only network or host-only
    /// interface was created, changed or removed.
    NetworkChanged { kind: NetKind, name: String, change: NetChange },
    /// A DHCP server or NAT network service started or stopped in this process.
    NetworkServiceStateChanged { kind: NetKind, name: String, running: bool },
    NatNetworkPortForward { network: String, ipv6: bool, rule: PortForward, added: bool },
    /// A service a starting VM needed could not be started; the VM runs anyway.
    NetworkServiceError { kind: NetKind, name: String, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetKind {
    DhcpServer,
    NatNetwork,
    HostOnlyNetwork,
    HostOnlyInterface,
}

impl NetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NetKind::DhcpServer => "DhcpServer",
            NetKind::NatNetwork => "NatNetwork",
            NetKind::HostOnlyNetwork => "HostOnlyNetwork",
            NetKind::HostOnlyInterface => "HostOnlyInterface",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetChange {
    Created,
    Changed,
    Removed,
}

impl NetChange {
    pub fn as_str(self) -> &'static str {
        match self {
            NetChange::Created => "Created",
            NetChange::Changed => "Changed",
            NetChange::Removed => "Removed",
        }
    }
}

#[derive(Default)]
pub struct EventBus {
    listeners: Mutex<Vec<Sender<Event>>>,
}

impl EventBus {
    pub fn subscribe(&self) -> Receiver<Event> {
        let (tx, rx) = mpsc::channel();
        self.listeners.lock().unwrap().push(tx);
        rx
    }

    pub fn fire(&self, e: Event) {
        self.listeners.lock().unwrap().retain(|l| l.send(e.clone()).is_ok());
    }

    pub fn fire_all(&self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        let mut ls = self.listeners.lock().unwrap();
        for e in events {
            ls.retain(|l| l.send(e.clone()).is_ok());
        }
    }
}
