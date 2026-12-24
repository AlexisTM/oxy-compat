// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `INvramStore` and `IUefiVariableStore`: the UEFI variables and secure boot
//! keys of a stopped machine, through the same code as `modifynvram`.
//!
//! Changes reach the engine at once, not with `saveSettings`.

use vbox_cli::api::VResult;
use vbox_cli::nvram::{self, Database, SignatureKind};
use vbox_cli::{Cx, Site, Vm};
use vbox_model::Machine;

use crate::api::{self, INvramStore, IUefiVariableStore, SignatureType, UefiVariableAttributes};
use crate::core::{Error, ResultCode, StateDep};
use crate::impls::machine::{MachineObj, Mode};
use crate::impls::obj;
use crate::rt::{ApiEnum, ApiError, ApiResult, Ctx, Identity, ObjArc};

pub struct NvramStoreObj {
    pub m: MachineObj,
}

impl Identity for NvramStoreObj {
    fn identity(&self) -> String {
        format!("{}/nvram", self.m.identity())
    }
}

api::vbox_object!(NvramStoreObj => INvramStore);

pub struct UefiVariableStoreObj {
    pub m: MachineObj,
}

impl Identity for UefiVariableStoreObj {
    fn identity(&self) -> String {
        format!("{}/nvram/uefi", self.m.identity())
    }
}

api::vbox_object!(UefiVariableStoreObj => IUefiVariableStore);

/// Runs `f` on the registered machine as `VBoxManage` sees it.
fn on<R>(m: &MachineObj, ctx: &Ctx, f: impl FnOnce(&mut Cx, &mut Vm) -> VResult<R>) -> ApiResult<R> {
    if !m.is_registered() {
        return Err(ApiError::code(ResultCode::InvalidObjectState, "The machine is not registered: its UEFI variable store exists in the engine from the registration on"));
    }
    ctx.core()
        .with_store_cx(|cx| {
            let saved = cx.capture.replace(Default::default());
            let r = cx.vm(&m.id.to_string(), Site::machine("NonVolatileStore", "MachineImpl.cpp", 1)).map(|mut vm| f(cx, &mut vm));
            cx.capture = saved;
            r
        })
        .map_err(|_| ApiError::code(ResultCode::ObjectNotFound, "The machine could not be opened"))?
        .map_err(|e| Error::from(e).into())
}

/// As [`on`], from the machine of a session that may change it.
fn change(m: &MachineObj, ctx: &Ctx, f: impl FnOnce(&mut Cx, &mut Vm) -> VResult<()>) -> ApiResult<()> {
    if m.is_registered() {
        m.check_mutable(ctx, StateDep::Mutable)?;
    }
    let efi = |m: &Machine| m.hardware.firmware.kind.is_efi();
    // EFI firmware chosen in this session and not saved yet: the store needs it in the engine.
    if m.is_registered() && efi(&m.view(ctx)?) && !efi(&ctx.core().machine_info(&m.id)?.machine) {
        m.save(ctx)?;
    }
    let on_now = on(m, ctx, |cx, vm| {
        f(cx, vm)?;
        Ok(vm.m.hardware.firmware.secure_boot)
    })?;
    if let Mode::Session(s) = &m.mode
        && let Some(p) = &mut s.state().pending
    {
        p.hardware.firmware.secure_boot = on_now;
    }
    Ok(())
}

/// Attribute bits of the UEFI specification and the interface's names for them.
const ATTRIBUTES: [(u32, UefiVariableAttributes); 7] = [
    (0x01, UefiVariableAttributes::NonVolatile),
    (0x02, UefiVariableAttributes::BootServiceAccess),
    (0x04, UefiVariableAttributes::RuntimeAccess),
    (0x08, UefiVariableAttributes::HwErrorRecord),
    (0x10, UefiVariableAttributes::AuthWriteAccess),
    (0x20, UefiVariableAttributes::AuthTimeBasedWriteAccess),
    (0x40, UefiVariableAttributes::AuthAppendWrite),
];

fn kind(t: SignatureType) -> SignatureKind {
    match t {
        SignatureType::X509 => SignatureKind::X509,
        SignatureType::Sha256 => SignatureKind::Sha256,
    }
}

impl INvramStore for NvramStoreObj {
    fn get_non_volatile_storage_file(&self, ctx: &Ctx) -> ApiResult<String> {
        let p = self.m.view(ctx)?.hardware.firmware.nvram_path;
        let settings = self.m.settings_path(ctx)?;
        let p = if p.is_empty() { settings.with_extension("nvram") } else { self.m.folder(ctx)?.join(p) };
        Ok(p.display().to_string())
    }

    fn get_uefi_variable_store(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        if !self.m.view(ctx)?.hardware.firmware.kind.is_efi() {
            return Err(ApiError::code(ResultCode::ObjectNotFound, "The UEFI variable store is not available: the machine does not use EFI firmware"));
        }
        Ok(obj(UefiVariableStoreObj { m: self.m.clone() }))
    }

    fn get_key_id(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.m.view(ctx)?.hardware.firmware.nvram_key_id)
    }

    fn get_key_store(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.m.view(ctx)?.hardware.firmware.nvram_key_store)
    }

    fn init_uefi_variable_store(&self, ctx: &Ctx, size: u32) -> ApiResult<()> {
        if size != 0 {
            return Err(ApiError::invalid_arg("The size of the UEFI variable store must be 0, which takes the default size"));
        }
        change(&self.m, ctx, nvram::init_store)
    }
}

impl IUefiVariableStore for UefiVariableStoreObj {
    fn get_secure_boot_enabled(&self, ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.m.view(ctx)?.hardware.firmware.secure_boot)
    }

    fn set_secure_boot_enabled(&self, ctx: &Ctx, secure_boot_enabled: bool) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::set_secure_boot(cx, vm, secure_boot_enabled))
    }

    fn add_variable(&self, ctx: &Ctx, name: String, owner: String, attributes: Vec<UefiVariableAttributes>, data: Vec<u8>) -> ApiResult<()> {
        let bits = ATTRIBUTES.iter().filter(|(_, a)| attributes.iter().any(|x| x.api_name() == a.api_name())).fold(0, |b, (bit, _)| b | bit);
        change(&self.m, ctx, |cx, vm| nvram::add_var(cx, vm, &name, &owner, bits, &data))
    }

    fn delete_variable(&self, ctx: &Ctx, name: String, owner: String) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::delete_var(cx, vm, &name, &owner))
    }

    fn change_variable(&self, ctx: &Ctx, name: String, data: Vec<u8>) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::change_var(cx, vm, &name, &data))
    }

    fn query_variable_by_name(&self, ctx: &Ctx, name: String) -> ApiResult<(String, Vec<UefiVariableAttributes>, Vec<u8>)> {
        let (v, data) = on(&self.m, ctx, |cx, vm| nvram::query_var(cx, vm, &name))?;
        let names = ATTRIBUTES.into_iter().filter(|(bit, _)| v.attributes & bit != 0).map(|(_, a)| a).collect();
        Ok((v.owner, names, data))
    }

    fn query_variables(&self, ctx: &Ctx) -> ApiResult<(Vec<String>, Vec<String>)> {
        Ok(on(&self.m, ctx, |cx, vm| nvram::list_vars(cx, vm))?.into_iter().map(|v| (v.name, v.owner)).unzip())
    }

    fn enroll_oracle_platform_key(&self, ctx: &Ctx) -> ApiResult<()> {
        change(&self.m, ctx, nvram::enroll_default_pk)
    }

    fn enroll_platform_key(&self, ctx: &Ctx, platform_key: Vec<u8>, owner: String) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::enroll_pk(cx, vm, &platform_key, &owner))
    }

    fn add_kek(&self, ctx: &Ctx, key_encryption_key: Vec<u8>, owner: String, signature_type: SignatureType) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::add_signature(cx, vm, Database::Kek, &key_encryption_key, &owner, kind(signature_type)))
    }

    fn add_signature_to_db(&self, ctx: &Ctx, signature: Vec<u8>, owner: String, signature_type: SignatureType) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::add_signature(cx, vm, Database::Db, &signature, &owner, kind(signature_type)))
    }

    fn add_signature_to_dbx(&self, ctx: &Ctx, signature: Vec<u8>, owner: String, signature_type: SignatureType) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::add_signature(cx, vm, Database::Dbx, &signature, &owner, kind(signature_type)))
    }

    fn enroll_default_ms_signatures(&self, ctx: &Ctx) -> ApiResult<()> {
        change(&self.m, ctx, nvram::enroll_microsoft)
    }

    fn add_signature_to_mok(&self, ctx: &Ctx, signature: Vec<u8>, owner: String, signature_type: SignatureType) -> ApiResult<()> {
        change(&self.m, ctx, |cx, vm| nvram::add_signature(cx, vm, Database::Mok, &signature, &owner, kind(signature_type)))
    }
}
