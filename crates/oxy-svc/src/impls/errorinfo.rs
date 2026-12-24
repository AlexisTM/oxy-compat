// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IVirtualBoxErrorInfo`, returned in every `RuntimeFault`.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::api::{self, IVirtualBoxErrorInfo};
use crate::impls::obj;
use crate::rt::{interface_uuid, ApiError, ApiResult, Ctx, Identity, ObjArc};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub struct ErrorInfoObj {
    id: u64,
    pub err: ApiError,
}

impl ErrorInfoObj {
    pub fn new(err: ApiError) -> ErrorInfoObj {
        ErrorInfoObj { id: NEXT.fetch_add(1, Ordering::Relaxed), err }
    }
}

impl Identity for ErrorInfoObj {
    fn identity(&self) -> String {
        format!("errorinfo/{}", self.id)
    }
}

api::vbox_object!(ErrorInfoObj => IVirtualBoxErrorInfo);

impl IVirtualBoxErrorInfo for ErrorInfoObj {
    fn get_result_code(&self, _ctx: &Ctx) -> ApiResult<i32> {
        Ok(self.err.code as i32)
    }

    fn get_result_detail(&self, _ctx: &Ctx) -> ApiResult<i32> {
        Ok(0)
    }

    fn get_interface_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(interface_uuid(self.err.interface).to_string())
    }

    fn get_component(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.err.component.clone())
    }

    fn get_text(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.err.text.clone())
    }

    fn get_next(&self, _ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        Ok(self.err.next.as_ref().and_then(|n| obj(ErrorInfoObj::new((**n).clone()))))
    }
}
