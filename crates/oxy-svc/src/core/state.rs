// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `MachineState`, `SessionState` and `LockType` as in VirtualBox.xidl,
//! with the transitions a machine may make.

use std::fmt;

use vbox_model::MachineState as Persisted;

use super::error::{vm_state, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MachineState {
    Null = 0,
    PoweredOff = 1,
    Saved = 2,
    Teleported = 3,
    Aborted = 4,
    AbortedSaved = 5,
    Running = 6,
    Paused = 7,
    Stuck = 8,
    Teleporting = 9,
    LiveSnapshotting = 10,
    Starting = 11,
    Stopping = 12,
    Saving = 13,
    Restoring = 14,
    TeleportingPausedVm = 15,
    TeleportingIn = 16,
    DeletingSnapshotOnline = 17,
    DeletingSnapshotPaused = 18,
    OnlineSnapshotting = 19,
    RestoringSnapshot = 20,
    DeletingSnapshot = 21,
    SettingUp = 22,
    Snapshotting = 23,
}

use MachineState as S;

impl MachineState {
    pub const ALL: [MachineState; 24] = [
        S::Null,
        S::PoweredOff,
        S::Saved,
        S::Teleported,
        S::Aborted,
        S::AbortedSaved,
        S::Running,
        S::Paused,
        S::Stuck,
        S::Teleporting,
        S::LiveSnapshotting,
        S::Starting,
        S::Stopping,
        S::Saving,
        S::Restoring,
        S::TeleportingPausedVm,
        S::TeleportingIn,
        S::DeletingSnapshotOnline,
        S::DeletingSnapshotPaused,
        S::OnlineSnapshotting,
        S::RestoringSnapshot,
        S::DeletingSnapshot,
        S::SettingUp,
        S::Snapshotting,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            S::Null => "Null",
            S::PoweredOff => "PoweredOff",
            S::Saved => "Saved",
            S::Teleported => "Teleported",
            S::Aborted => "Aborted",
            S::AbortedSaved => "AbortedSaved",
            S::Running => "Running",
            S::Paused => "Paused",
            S::Stuck => "Stuck",
            S::Teleporting => "Teleporting",
            S::LiveSnapshotting => "LiveSnapshotting",
            S::Starting => "Starting",
            S::Stopping => "Stopping",
            S::Saving => "Saving",
            S::Restoring => "Restoring",
            S::TeleportingPausedVm => "TeleportingPausedVM",
            S::TeleportingIn => "TeleportingIn",
            S::DeletingSnapshotOnline => "DeletingSnapshotOnline",
            S::DeletingSnapshotPaused => "DeletingSnapshotPaused",
            S::OnlineSnapshotting => "OnlineSnapshotting",
            S::RestoringSnapshot => "RestoringSnapshot",
            S::DeletingSnapshot => "DeletingSnapshot",
            S::SettingUp => "SettingUp",
            S::Snapshotting => "Snapshotting",
        }
    }

    pub fn parse(s: &str) -> Option<MachineState> {
        Self::ALL.iter().copied().find(|x| x.as_str().eq_ignore_ascii_case(s))
    }

    /// VBoxManage's lower case wording ("powered off", "running", ...).
    pub fn describe(self) -> &'static str {
        match self {
            S::Null => "null",
            S::PoweredOff => "powered off",
            S::Saved => "saved",
            S::Teleported => "teleported",
            S::Aborted => "aborted",
            S::AbortedSaved => "aborted-saved",
            S::Running => "running",
            S::Paused => "paused",
            S::Stuck => "guru meditation",
            S::Teleporting => "teleporting",
            S::LiveSnapshotting => "live snapshotting",
            S::Starting => "starting",
            S::Stopping => "stopping",
            S::Saving => "saving",
            S::Restoring => "restoring",
            S::TeleportingPausedVm => "teleporting paused vm",
            S::TeleportingIn => "teleporting (incoming)",
            S::DeletingSnapshotOnline => "deleting snapshot live",
            S::DeletingSnapshotPaused => "deleting snapshot live paused",
            S::OnlineSnapshotting => "online snapshotting",
            S::RestoringSnapshot => "restoring snapshot",
            S::DeletingSnapshot => "deleting snapshot",
            S::SettingUp => "setting up",
            S::Snapshotting => "offline snapshotting",
        }
    }

    /// Running, Paused, Stuck and the transient states with a VM process.
    pub fn is_online(self) -> bool {
        (S::Running as u8..=S::OnlineSnapshotting as u8).contains(&(self as u8))
    }

    pub fn is_transient(self) -> bool {
        self as u8 >= S::Teleporting as u8
    }

    pub fn is_offline_stable(self) -> bool {
        matches!(self, S::PoweredOff | S::Saved | S::Teleported | S::Aborted | S::AbortedSaved)
    }

    pub fn has_saved_state(self) -> bool {
        matches!(self, S::Saved | S::AbortedSaved)
    }

    pub fn from_persisted(p: Persisted) -> MachineState {
        match p {
            Persisted::PoweredOff => S::PoweredOff,
            Persisted::Saved => S::Saved,
            Persisted::Teleported => S::Teleported,
            Persisted::Aborted => S::Aborted,
            Persisted::AbortedSaved => S::AbortedSaved,
            // A settings file claiming a live state means the VM process died.
            Persisted::Running | Persisted::Paused | Persisted::Stuck => S::Aborted,
        }
    }

    /// State written to the settings file for this state.
    pub fn to_persisted(self, has_state_file: bool) -> Persisted {
        match self {
            S::Saved => Persisted::Saved,
            S::AbortedSaved => Persisted::AbortedSaved,
            S::Teleported => Persisted::Teleported,
            S::Aborted => Persisted::Aborted,
            _ if has_state_file => Persisted::Saved,
            _ => Persisted::PoweredOff,
        }
    }

    /// Whether VirtualBox lets a machine move from `self` to `to`.
    pub fn can_transition(self, to: MachineState) -> bool {
        if self == to {
            return true;
        }
        if self.is_online() && matches!(to, S::Aborted | S::AbortedSaved) {
            return true;
        }
        let offline = |s: MachineState| s.is_offline_stable();
        match self {
            S::Null => offline(to),
            S::PoweredOff | S::Aborted | S::Teleported => matches!(
                to,
                S::Starting
                    | S::TeleportingIn
                    | S::Snapshotting
                    | S::RestoringSnapshot
                    | S::DeletingSnapshot
                    | S::SettingUp
                    | S::Saved
                    | S::PoweredOff
            ),
            S::Saved | S::AbortedSaved => matches!(
                to,
                S::Restoring | S::Snapshotting | S::RestoringSnapshot | S::DeletingSnapshot | S::SettingUp | S::PoweredOff
            ),
            S::Starting => matches!(to, S::Running | S::Paused | S::PoweredOff | S::Aborted | S::Teleported),
            S::Restoring => matches!(to, S::Running | S::Paused | S::Saved | S::AbortedSaved | S::Aborted),
            S::TeleportingIn => matches!(to, S::Running | S::Paused | S::PoweredOff | S::Aborted),
            S::Running => matches!(
                to,
                S::Paused
                    | S::Stopping
                    | S::Saving
                    | S::LiveSnapshotting
                    | S::OnlineSnapshotting
                    | S::DeletingSnapshotOnline
                    | S::Teleporting
                    | S::Stuck
                    | S::PoweredOff
            ),
            S::Paused => matches!(
                to,
                S::Running
                    | S::Stopping
                    | S::Saving
                    | S::OnlineSnapshotting
                    | S::DeletingSnapshotPaused
                    | S::TeleportingPausedVm
                    | S::Stuck
                    | S::PoweredOff
            ),
            S::Stuck => matches!(to, S::Stopping | S::PoweredOff),
            S::Stopping => matches!(to, S::PoweredOff),
            S::Saving => matches!(to, S::Saved | S::Running | S::Paused),
            S::LiveSnapshotting | S::OnlineSnapshotting => matches!(to, S::Running | S::Paused),
            S::DeletingSnapshotOnline => matches!(to, S::Running),
            S::DeletingSnapshotPaused => matches!(to, S::Paused),
            S::Teleporting => matches!(to, S::Teleported | S::Running | S::Paused),
            S::TeleportingPausedVm => matches!(to, S::Teleported | S::Paused),
            S::Snapshotting | S::RestoringSnapshot | S::DeletingSnapshot | S::SettingUp => offline(to),
        }
    }

}

impl fmt::Display for MachineState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionState {
    Null = 0,
    Unlocked = 1,
    Locked = 2,
    Spawning = 3,
    Unlocking = 4,
}

impl SessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionState::Null => "Null",
            SessionState::Unlocked => "Unlocked",
            SessionState::Locked => "Locked",
            SessionState::Spawning => "Spawning",
            SessionState::Unlocking => "Unlocking",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LockType {
    Shared = 1,
    Write = 2,
    /// Write lock taken by a VM process.
    Vm = 3,
}

impl LockType {
    pub fn as_str(self) -> &'static str {
        match self {
            LockType::Shared => "Shared",
            LockType::Write => "Write",
            LockType::Vm => "VM",
        }
    }

    pub fn parse(s: &str) -> Option<LockType> {
        match s {
            "Shared" => Some(LockType::Shared),
            "Write" => Some(LockType::Write),
            "VM" => Some(LockType::Vm),
            _ => None,
        }
    }
}

/// `Machine::i_checkStateDependency` levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StateDep {
    /// Powered off, aborted or teleported.
    Mutable,
    /// Also saved.
    MutableOrSaved,
    /// Also running or paused.
    MutableOrRunning,
    /// Saved, running or paused as well.
    MutableOrSavedOrRunning,
}

impl StateDep {
    pub fn check(self, state: MachineState, name: &str) -> Result<()> {
        let mutable = matches!(state, S::PoweredOff | S::Aborted | S::Teleported);
        let saved = state.has_saved_state();
        let running = matches!(state, S::Running | S::Paused);
        let ok = match self {
            StateDep::Mutable => mutable,
            StateDep::MutableOrSaved => mutable || saved,
            StateDep::MutableOrRunning => mutable || running,
            StateDep::MutableOrSavedOrRunning => mutable || saved || running,
        };
        if ok {
            Ok(())
        } else {
            Err(vm_state(format!("The machine '{name}' is not mutable (state is {})", state.as_str())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions() {
        assert!(S::PoweredOff.can_transition(S::Starting));
        assert!(S::Starting.can_transition(S::Running));
        assert!(S::Running.can_transition(S::Saving));
        assert!(S::Saving.can_transition(S::Saved));
        assert!(S::Saved.can_transition(S::Restoring));
        assert!(!S::PoweredOff.can_transition(S::Running));
        assert!(!S::Saved.can_transition(S::Starting));
        assert!(!S::Paused.can_transition(S::LiveSnapshotting));
        assert!(S::Running.can_transition(S::Aborted));
        for s in MachineState::ALL {
            assert_eq!(MachineState::parse(s.as_str()), Some(s));
        }
    }
}
