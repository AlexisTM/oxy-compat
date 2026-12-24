// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `ISnapshot`.

use vbox_model::{Snapshot, Uuid};

use crate::api::{self, ISnapshot};
use crate::impls::machine::{MachineObj, Mode};
use crate::impls::{obj, timestamp_ms};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

pub struct SnapshotObj {
    pub machine: Uuid,
    pub id: Uuid,
}

impl Identity for SnapshotObj {
    fn identity(&self) -> String {
        format!("snapshot/{}/{}", self.machine, self.id)
    }
}

api::vbox_object!(SnapshotObj => ISnapshot);

fn parent_of(s: &Snapshot, id: &Uuid) -> Option<Uuid> {
    if s.children.iter().any(|c| c.uuid == *id) {
        return Some(s.uuid);
    }
    s.children.iter().find_map(|c| parent_of(c, id))
}

impl SnapshotObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<Snapshot> {
        Ok(ctx.core().snapshot(&self.machine, &self.id)?)
    }
}

impl ISnapshot for SnapshotObj {
    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.id.to_string())
    }

    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.name)
    }

    fn set_name(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        Ok(ctx.core().edit_snapshot(&self.machine, &self.id, Some(&name), None)?)
    }

    fn get_description(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.description)
    }

    fn set_description(&self, ctx: &Ctx, description: String) -> ApiResult<()> {
        Ok(ctx.core().edit_snapshot(&self.machine, &self.id, None, Some(&description))?)
    }

    fn get_time_stamp(&self, ctx: &Ctx) -> ApiResult<i64> {
        Ok(timestamp_ms(&self.get(ctx)?.timestamp))
    }

    fn get_online(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(!self.get(ctx)?.state_file.is_empty())
    }

    fn get_machine(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        self.get(ctx)?;
        Ok(obj(MachineObj { id: self.machine, mode: Mode::Snapshot(self.id) }))
    }

    fn get_parent(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let m = ctx.core().machine_info(&self.machine)?.machine;
        let root = m.snapshot.as_deref().ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "Snapshot not found"))?;
        Ok(parent_of(root, &self.id).and_then(|p| obj(SnapshotObj { machine: self.machine, id: p })))
    }

    fn get_children(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        Ok(self.get(ctx)?.children.iter().map(|c| obj(SnapshotObj { machine: self.machine, id: c.uuid })).collect())
    }

    fn get_children_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.get(ctx)?.children.len() as u32)
    }
}
