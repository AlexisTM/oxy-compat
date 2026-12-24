// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IStorageController`.

use crate::core::{ControllerSettings, StateDep};
use vbox_model::StorageController;

use crate::api::{self, IStorageController};
use crate::impls::machine::MachineObj;
use crate::impls::{a2m, m2a};
use crate::rt::{ApiError, ApiResult, Ctx, Identity};

pub struct StorageControllerObj {
    pub m: MachineObj,
    pub name: String,
}

impl Identity for StorageControllerObj {
    fn identity(&self) -> String {
        format!("{}/storagectl/{}", self.m.identity(), self.name)
    }
}

api::vbox_object!(StorageControllerObj => IStorageController);

impl StorageControllerObj {
    fn get(&self, ctx: &Ctx) -> ApiResult<StorageController> {
        self.m
            .view(ctx)?
            .hardware
            .controller(&self.name)
            .cloned()
            .ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, format!("Could not find a storage controller named '{}'", self.name)))
    }

    fn modify(&self, ctx: &Ctx, s: ControllerSettings, f: impl FnOnce(&mut StorageController)) -> ApiResult<()> {
        if !self.m.is_registered() {
            return self.m.edit(ctx, StateDep::Mutable, |m| {
                let c = m.hardware.controller_mut(&self.name).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "No such controller"))?;
                f(c);
                Ok(())
            });
        }
        self.m.check_mutable(ctx, StateDep::Mutable)?;
        Ok(ctx.core().modify_storage_controller(&self.m.id, &self.name, &s)?)
    }
}

impl IStorageController for StorageControllerObj {
    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.get(ctx)?.name)
    }

    fn set_name(&self, ctx: &Ctx, name: String) -> ApiResult<()> {
        if !self.m.is_registered() {
            let old = self.name.clone();
            return self.m.edit(ctx, StateDep::Mutable, |m| {
                if let Some(c) = m.hardware.controller_mut(&old) {
                    c.name = name;
                }
                Ok(())
            });
        }
        self.m.check_mutable(ctx, StateDep::Mutable)?;
        Ok(ctx.core().rename_storage_controller(&self.m.id, &self.name, &name)?)
    }

    fn get_max_devices_per_port_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(vbox_model::validate::max_devices_per_port(self.get(ctx)?.bus()))
    }

    fn get_min_port_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(vbox_model::validate::min_port_count(self.get(ctx)?.bus()))
    }

    fn get_max_port_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(vbox_model::validate::max_port_count(self.get(ctx)?.bus()))
    }

    fn get_instance(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.get(ctx)?.instance)
    }

    fn set_instance(&self, ctx: &Ctx, instance: u32) -> ApiResult<()> {
        self.m.edit_now(ctx, StateDep::Mutable, |m| {
            let c = m.hardware.controller_mut(&self.name).ok_or_else(|| ApiError::code(crate::core::ResultCode::ObjectNotFound, "No such controller"))?;
            c.instance = instance;
            Ok(())
        })
    }

    fn get_port_count(&self, ctx: &Ctx) -> ApiResult<u32> {
        Ok(self.get(ctx)?.port_count)
    }

    fn set_port_count(&self, ctx: &Ctx, port_count: u32) -> ApiResult<()> {
        self.modify(ctx, ControllerSettings { port_count: Some(port_count), ..Default::default() }, |c| c.port_count = port_count)
    }

    fn get_bus(&self, ctx: &Ctx) -> ApiResult<api::StorageBus> {
        Ok(m2a(self.get(ctx)?.bus()))
    }

    fn get_controller_type(&self, ctx: &Ctx) -> ApiResult<api::StorageControllerType> {
        Ok(m2a(self.get(ctx)?.kind))
    }

    fn set_controller_type(&self, ctx: &Ctx, controller_type: api::StorageControllerType) -> ApiResult<()> {
        let k: vbox_model::StorageControllerType = a2m(controller_type)?;
        if k.bus() != self.get(ctx)?.bus() {
            return Err(ApiError::invalid_arg("The controller type does not match the controller bus"));
        }
        self.modify(ctx, ControllerSettings { kind: Some(k), ..Default::default() }, |c| c.kind = k)
    }

    fn get_use_host_io_cache(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.use_host_io_cache)
    }

    fn set_use_host_io_cache(&self, ctx: &Ctx, v: bool) -> ApiResult<()> {
        self.modify(ctx, ControllerSettings { host_io_cache: Some(v), ..Default::default() }, |c| c.use_host_io_cache = v)
    }

    fn get_bootable(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.get(ctx)?.bootable)
    }
}
