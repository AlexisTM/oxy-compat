// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Progress reporting and cancellation for long operations, shaped like
//! `IProgress`: a number of weighted operations, overall percent, cancel.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::error::{Error, Result};

#[derive(Debug, Default)]
struct Inner {
    description: String,
    operation: u32,
    operation_count: u32,
    operation_description: String,
    completed: bool,
    error: Option<String>,
}

#[derive(Debug)]
struct Shared {
    percent: AtomicU32,
    cancelled: AtomicBool,
    cancelable: AtomicBool,
    inner: Mutex<Inner>,
    done: Condvar,
}

/// Cheap to clone; every clone observes the same operation.
#[derive(Debug, Clone)]
pub struct Progress(Arc<Shared>);

impl Default for Progress {
    fn default() -> Self {
        Progress::new("", 1)
    }
}

impl Progress {
    pub fn new(description: impl Into<String>, operation_count: u32) -> Progress {
        Progress(Arc::new(Shared {
            percent: AtomicU32::new(0),
            cancelled: AtomicBool::new(false),
            cancelable: AtomicBool::new(true),
            inner: Mutex::new(Inner {
                description: description.into(),
                operation_count: operation_count.max(1),
                ..Inner::default()
            }),
            done: Condvar::new(),
        }))
    }

    pub fn percent(&self) -> u32 {
        self.0.percent.load(Ordering::Relaxed)
    }

    pub fn description(&self) -> String {
        self.0.inner.lock().unwrap().description.clone()
    }

    pub fn operation(&self) -> (u32, u32, String) {
        let i = self.0.inner.lock().unwrap();
        (i.operation, i.operation_count, i.operation_description.clone())
    }

    /// Request cancellation. Returns false once the operation is past the
    /// point where it can be undone.
    pub fn cancel(&self) -> bool {
        if !self.0.cancelable.load(Ordering::Acquire) {
            return false;
        }
        self.0.cancelled.store(true, Ordering::Release);
        true
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    pub fn is_completed(&self) -> bool {
        self.0.inner.lock().unwrap().completed
    }

    pub fn error(&self) -> Option<String> {
        self.0.inner.lock().unwrap().error.clone()
    }

    /// Block until `complete` was called.
    pub fn wait(&self) {
        let mut i = self.0.inner.lock().unwrap();
        while !i.completed {
            i = self.0.done.wait(i).unwrap();
        }
    }

    // Worker side.

    pub fn set_operation(&self, index: u32, description: impl Into<String>) {
        let mut i = self.0.inner.lock().unwrap();
        i.operation = index.min(i.operation_count - 1);
        i.operation_description = description.into();
        let pct = i.operation * 100 / i.operation_count;
        self.0.percent.fetch_max(pct, Ordering::Relaxed);
    }

    /// Percent of the current operation, 0..=100.
    pub fn set_operation_percent(&self, pct: u32) {
        let i = self.0.inner.lock().unwrap();
        let overall = (i.operation * 100 + pct.min(100)) / i.operation_count;
        self.0.percent.fetch_max(overall.min(99), Ordering::Relaxed);
    }

    pub fn set_cancelable(&self, on: bool) {
        self.0.cancelable.store(on, Ordering::Release);
    }

    /// Callback for `oxy_storage::*_with`: reports the current operation's percent and
    /// asks the storage operation to stop once cancellation was requested.
    pub fn storage_callback(&self) -> impl FnMut(u64, u64) -> bool + '_ {
        move |done, total| {
            self.set_operation_percent((done.saturating_mul(100) / total.max(1)) as u32);
            !self.is_cancelled()
        }
    }

    /// `Err(Cancelled)` when cancellation was requested.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
    }

    pub fn complete(&self, result: &Result<impl Sized>) {
        let mut i = self.0.inner.lock().unwrap();
        if let Err(e) = result {
            i.error = Some(e.to_string());
        } else {
            self.0.percent.store(100, Ordering::Relaxed);
        }
        i.completed = true;
        self.0.done.notify_all();
    }
}
