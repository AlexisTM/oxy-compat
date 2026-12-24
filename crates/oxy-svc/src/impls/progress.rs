// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IProgress` over `crate::core::Progress`, with the VirtualBox result code
//! kept next to it so `resultCode` and `errorInfo` are exact.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::core::Progress;
use vbox_model::Uuid;

use crate::api::{self, IProgress};
use crate::impls::errorinfo::ErrorInfoObj;
use crate::impls::events::{EventSourceInner, EventSourceObj};
use crate::impls::obj;
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc, E_FAIL};
use crate::server::Server;

pub struct ProgressObj {
    pub uuid: Uuid,
    pub p: Progress,
    initiator: Option<ObjArc>,
    done: Mutex<Option<Option<ApiError>>>,
    cv: Condvar,
    cancelable: AtomicBool,
    timeout: AtomicU32,
    started: Instant,
    events: Arc<EventSourceInner>,
}

impl Identity for ProgressObj {
    fn identity(&self) -> String {
        format!("progress/{}", self.uuid)
    }
}

api::vbox_object!(ProgressObj => IProgress);

impl ProgressObj {
    pub fn new(srv: &Server, description: &str, operations: u32, initiator: Option<ObjArc>) -> Arc<ProgressObj> {
        let p = Arc::new(ProgressObj {
            uuid: Uuid::new_v4(),
            p: Progress::new(description, operations),
            initiator,
            done: Mutex::new(None),
            cv: Condvar::new(),
            cancelable: AtomicBool::new(true),
            timeout: AtomicU32::new(0),
            started: Instant::now(),
            events: EventSourceInner::new(),
        });
        srv.track_progress(&p);
        p
    }

    /// Mark finished with the outcome of the operation.
    pub fn finish(&self, res: ApiResult<()>) {
        if !self.p.is_completed() {
            match &res {
                Ok(()) => self.p.complete(&Ok::<(), crate::core::Error>(())),
                Err(e) => self.p.complete(&Err::<(), _>(crate::core::Error::Api { code: crate::core::ResultCode::Fail, message: e.text.clone() })),
            }
        }
        *self.done.lock().unwrap() = Some(res.err());
        self.cv.notify_all();
    }

    /// An already finished progress (synchronous operations).
    pub fn completed(srv: &Server, description: &str, initiator: Option<ObjArc>, res: ApiResult<()>) -> Arc<ProgressObj> {
        let p = ProgressObj::new(srv, description, 1, initiator);
        p.cancelable.store(false, Ordering::Relaxed);
        p.finish(res);
        p
    }

    /// Run `f` on a worker thread; the progress completes with its result.
    pub fn spawn(
        srv: &Server,
        description: &str,
        operations: u32,
        initiator: Option<ObjArc>,
        f: impl FnOnce(&Progress) -> ApiResult<()> + Send + 'static,
    ) -> Arc<ProgressObj> {
        let p = ProgressObj::new(srv, description, operations, initiator);
        let p2 = p.clone();
        let spawned = std::thread::Builder::new().name("progress".into()).spawn(move || {
            let r = f(&p2.p);
            p2.finish(r);
        });
        if let Err(e) = spawned {
            p.finish(Err(ApiError::fail(format!("cannot start a worker thread: {e}"))));
        }
        p
    }

    pub fn set_cancelable(&self, on: bool) {
        self.cancelable.store(on, Ordering::Relaxed);
        self.p.set_cancelable(on);
    }

    pub fn is_done(&self) -> bool {
        self.done.lock().unwrap().is_some()
    }

    pub fn error(&self) -> Option<ApiError> {
        self.done.lock().unwrap().clone().flatten()
    }

    /// Wait up to `timeout_ms` (negative: forever). Returns whether done.
    pub fn wait(&self, timeout_ms: i32) -> bool {
        let deadline = (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64));
        let mut g = self.done.lock().unwrap();
        while g.is_none() {
            match deadline {
                None => g = self.cv.wait(g).unwrap(),
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return false;
                    }
                    g = self.cv.wait_timeout(g, d - now).unwrap().0;
                }
            }
        }
        true
    }
}

impl IProgress for ProgressObj {
    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.uuid.to_string())
    }

    fn get_description(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.p.description())
    }

    fn get_initiator(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(self.initiator.clone())
    }

    fn get_cancelable(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.cancelable.load(Ordering::Relaxed) && !self.is_done())
    }

    fn get_percent(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(if self.is_done() { 100 } else { self.p.percent().min(99) })
    }

    fn get_time_remaining(&self, _ctx: &Ctx) -> ApiResult<i32> {
        if self.is_done() {
            return Ok(0);
        }
        let pct = self.p.percent();
        if pct == 0 {
            return Ok(-1);
        }
        let el = self.started.elapsed().as_secs_f64();
        Ok((el * f64::from(100 - pct.min(100)) / f64::from(pct)) as i32)
    }

    fn get_completed(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.is_done())
    }

    fn get_canceled(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.p.is_cancelled())
    }

    fn get_result_code(&self, _ctx: &Ctx) -> ApiResult<i32> {
        match &*self.done.lock().unwrap() {
            None => Err(ApiError::new(E_FAIL, "Result code is not available, operation is still in progress")),
            Some(None) => Ok(0),
            Some(Some(e)) => Ok(e.code as i32),
        }
    }

    fn get_error_info(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        match &*self.done.lock().unwrap() {
            None => Err(ApiError::new(E_FAIL, "Error info is not available, operation is still in progress")),
            Some(None) => Ok(None),
            Some(Some(e)) => Ok(obj(ErrorInfoObj::new(e.clone()))),
        }
    }

    fn get_operation_count(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.p.operation().1)
    }

    fn get_operation(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.p.operation().0)
    }

    fn get_operation_description(&self, _ctx: &Ctx) -> ApiResult<String> {
        let (_, _, d) = self.p.operation();
        Ok(if d.is_empty() { self.p.description() } else { d })
    }

    fn get_operation_percent(&self, _ctx: &Ctx) -> ApiResult<u32> {
        if self.is_done() {
            return Ok(100);
        }
        let (op, count, _) = self.p.operation();
        let per = 100 / count.max(1);
        Ok((self.p.percent().saturating_sub(op * per) * count.max(1)).min(99))
    }

    fn get_operation_weight(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(1)
    }

    fn get_timeout(&self, _ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.timeout.load(Ordering::Relaxed))
    }

    fn set_timeout(&self, _ctx: &Ctx, timeout: u32) -> ApiResult<()> {
        self.timeout.store(timeout, Ordering::Relaxed);
        Ok(())
    }

    fn get_event_source(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(obj(EventSourceObj::new(self.events.clone())))
    }

    fn wait_for_completion(&self, _ctx: &Ctx, timeout: i32) -> ApiResult<()> {
        self.wait(timeout);
        Ok(())
    }

    fn wait_for_operation_completion(&self, _ctx: &Ctx, operation: u32, timeout: i32) -> ApiResult<()> {
        let deadline = (timeout >= 0).then(|| Instant::now() + Duration::from_millis(timeout as u64));
        loop {
            if self.is_done() || self.p.operation().0 > operation {
                return Ok(());
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(());
            }
            self.wait(20);
        }
    }

    fn cancel(&self, _ctx: &Ctx) -> ApiResult<()> {
        if self.is_done() {
            return Ok(());
        }
        if !self.cancelable.load(Ordering::Relaxed) || !self.p.cancel() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Operation cannot be canceled"));
        }
        Ok(())
    }
}
