// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `IMedium`, `IMediumFormat` and `IToken`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::core::{CloneTarget, DetachedMedium, MediumInfo, MediumState};
use vbox_model::{DeviceType, MediumType, Uuid};
use crate::core::Variant;

use crate::api::{self, IMedium, IMediumFormat, IToken, MediumVariant as MV};
use crate::impls::progress::ProgressObj;
use crate::impls::{a2m, m2a, obj};
use crate::rt::{ApiError, ApiResult, Ctx, Identity, ObjArc};

/// A medium created by `createMedium`, not stored yet.
pub struct NewMedium {
    pub location: PathBuf,
    pub format: String,
    pub device: DeviceType,
    pub uuid: Option<Uuid>,
}

pub enum Kind {
    Registered(Uuid),
    New(Mutex<NewMedium>),
    Host { path: PathBuf, device: DeviceType },
    Detached(DetachedMedium),
}

#[derive(Clone)]
pub struct MediumObj {
    pub k: Arc<Kind>,
}

impl Identity for MediumObj {
    fn identity(&self) -> String {
        match &*self.k {
            Kind::Registered(u) => format!("medium/{u}"),
            Kind::New(n) => match n.lock().unwrap().uuid {
                Some(u) => format!("medium/{u}"),
                None => format!("medium/new/{:p}", Arc::as_ptr(&self.k)),
            },
            Kind::Host { path, .. } => format!("medium/host/{}", path.display()),
            Kind::Detached(d) => format!("medium/{}", d.uuid),
        }
    }
}

api::vbox_object!(MediumObj => IMedium);

fn not_created() -> ApiError {
    ApiError::code(crate::core::ResultCode::InvalidObjectState, "Storage for the medium is not created")
}

fn variant_flags(v: Option<Variant>, diff: bool, device: DeviceType) -> Vec<MV> {
    let mut out = Vec::new();
    if device != DeviceType::HardDisk {
        out.push(MV::Standard);
        return out;
    }
    match v {
        Some(Variant::Fixed) => out.push(MV::Fixed),
        Some(Variant::Split2gDynamic) => out.push(MV::VmdkSplit2G),
        Some(Variant::Split2gFixed) => {
            out.push(MV::VmdkSplit2G);
            out.push(MV::Fixed);
        }
        Some(Variant::StreamOptimized) => out.push(MV::VmdkStreamOptimized),
        _ => {}
    }
    if diff {
        out.push(MV::Diff);
    }
    if out.is_empty() {
        out.push(MV::Standard);
    }
    out
}

pub fn variant_of(flags: &[MV]) -> Variant {
    let has = |f: MV| flags.contains(&f);
    match (has(MV::VmdkSplit2G), has(MV::Fixed), has(MV::VmdkStreamOptimized)) {
        (_, _, true) => Variant::StreamOptimized,
        (true, true, _) => Variant::Split2gFixed,
        (true, false, _) => Variant::Split2gDynamic,
        (false, true, _) => Variant::Fixed,
        _ => Variant::Dynamic,
    }
}

impl MediumObj {
    pub fn by_id(u: Uuid) -> MediumObj {
        MediumObj { k: Arc::new(Kind::Registered(u)) }
    }

    pub fn registered(_ctx: &Ctx, u: Uuid) -> MediumObj {
        MediumObj::by_id(u)
    }

    pub fn host_drive(path: &str, device: DeviceType) -> MediumObj {
        MediumObj { k: Arc::new(Kind::Host { path: PathBuf::from(path), device }) }
    }

    pub fn detached(d: DetachedMedium) -> MediumObj {
        MediumObj { k: Arc::new(Kind::Detached(d)) }
    }

    pub fn new_medium(location: PathBuf, format: String, device: DeviceType) -> MediumObj {
        MediumObj { k: Arc::new(Kind::New(Mutex::new(NewMedium { location, format, device, uuid: None }))) }
    }

    pub fn of(o: &Option<ObjArc>) -> ApiResult<&MediumObj> {
        o.as_ref().and_then(|o| o.as_any().downcast_ref::<MediumObj>()).ok_or_else(|| ApiError::invalid_arg("Not a medium"))
    }

    pub fn host_drive_path(&self) -> Option<PathBuf> {
        match &*self.k {
            Kind::Host { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    /// UUID of a medium that exists.
    pub fn uuid(&self, _ctx: &Ctx) -> ApiResult<Uuid> {
        match &*self.k {
            Kind::Registered(u) => Ok(*u),
            Kind::New(n) => n.lock().unwrap().uuid.ok_or_else(not_created),
            Kind::Host { .. } => Err(ApiError::code(crate::core::ResultCode::NotSupported, "Host drives have no UUID here")),
            Kind::Detached(d) => Ok(d.uuid),
        }
    }

    fn registered_uuid(&self) -> Option<Uuid> {
        match &*self.k {
            Kind::Registered(u) => Some(*u),
            Kind::New(n) => n.lock().unwrap().uuid,
            _ => None,
        }
    }

    fn info(&self, ctx: &Ctx) -> ApiResult<MediumInfo> {
        let u = self.registered_uuid().ok_or_else(not_created)?;
        Ok(ctx.core().medium_info(&u)?)
    }

    fn location(&self, ctx: &Ctx) -> ApiResult<PathBuf> {
        match &*self.k {
            Kind::New(n) if n.lock().unwrap().uuid.is_none() => Ok(n.lock().unwrap().location.clone()),
            Kind::Host { path, .. } => Ok(path.clone()),
            Kind::Detached(d) => Ok(d.location.clone()),
            _ => Ok(self.info(ctx)?.location),
        }
    }

    fn device(&self, ctx: &Ctx) -> ApiResult<DeviceType> {
        match &*self.k {
            Kind::New(n) => Ok(n.lock().unwrap().device),
            Kind::Host { device, .. } => Ok(*device),
            Kind::Detached(d) => Ok(d.device),
            Kind::Registered(_) => Ok(self.info(ctx)?.device),
        }
    }

    fn is_new_uncreated(&self) -> bool {
        matches!(&*self.k, Kind::New(n) if n.lock().unwrap().uuid.is_none())
    }

    fn progress(&self, ctx: &Ctx, desc: &str, f: impl FnOnce(&crate::core::Progress) -> ApiResult<()> + Send + 'static) -> Option<ObjArc> {
        let me: ObjArc = Arc::new(self.clone());
        Some(ProgressObj::spawn(&ctx.srv, desc, 1, Some(me), f) as ObjArc)
    }

    /// Target location and format of a `cloneTo`/`createDiffStorage` target.
    fn target(&self, ctx: &Ctx) -> ApiResult<(Option<Arc<Kind>>, PathBuf, String)> {
        match &*self.k {
            Kind::New(n) => {
                let n = n.lock().unwrap();
                if n.uuid.is_some() {
                    return Ok((None, n.location.clone(), n.format.clone()));
                }
                Ok((Some(self.k.clone()), n.location.clone(), n.format.clone()))
            }
            _ => {
                let i = self.info(ctx)?;
                Ok((None, i.location, i.format))
            }
        }
    }
}

fn set_created(k: &Option<Arc<Kind>>, u: Uuid) {
    if let Some(k) = k
        && let Kind::New(n) = &**k
    {
        n.lock().unwrap().uuid = Some(u);
    }
}

impl IMedium for MediumObj {
    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(match &*self.k {
            Kind::Registered(u) => u.to_string(),
            Kind::New(n) => n.lock().unwrap().uuid.unwrap_or_else(Uuid::nil).to_string(),
            Kind::Host { .. } => Uuid::nil().to_string(),
            Kind::Detached(d) => d.uuid.to_string(),
        })
    }

    fn get_description(&self, ctx: &Ctx) -> ApiResult<String> {
        if self.is_new_uncreated() || self.host_drive_path().is_some() {
            return Ok(String::new());
        }
        Ok(self.info(ctx)?.description)
    }

    fn set_description(&self, ctx: &Ctx, description: String) -> ApiResult<()> {
        let u = self.uuid(ctx)?;
        Ok(ctx.core().set_medium_description(&u, &description)?)
    }

    fn get_state(&self, ctx: &Ctx) -> ApiResult<api::MediumState> {
        if self.is_new_uncreated() {
            return Ok(api::MediumState::NotCreated);
        }
        if let Kind::Host { path, .. } = &*self.k {
            return Ok(if path.exists() { api::MediumState::Created } else { api::MediumState::Inaccessible });
        }
        if let Kind::Detached(d) = &*self.k {
            return Ok(if d.location.exists() { api::MediumState::Created } else { api::MediumState::NotCreated });
        }
        Ok(match self.info(ctx)?.state {
            MediumState::NotCreated => api::MediumState::NotCreated,
            MediumState::Created => api::MediumState::Created,
            MediumState::LockedRead => api::MediumState::LockedRead,
            MediumState::LockedWrite => api::MediumState::LockedWrite,
            MediumState::Inaccessible => api::MediumState::Inaccessible,
            MediumState::Creating => api::MediumState::Creating,
            MediumState::Deleting => api::MediumState::Deleting,
        })
    }

    fn get_variant(&self, ctx: &Ctx) -> ApiResult<Vec<MV>> {
        if self.is_new_uncreated() || self.host_drive_path().is_some() {
            return Ok(vec![MV::Standard]);
        }
        let i = self.info(ctx)?;
        Ok(variant_flags(i.variant, i.parent.is_some(), i.device))
    }

    fn get_location(&self, ctx: &Ctx) -> ApiResult<String> {
        Ok(self.location(ctx)?.display().to_string())
    }

    fn set_location(&self, ctx: &Ctx, location: String) -> ApiResult<()> {
        if let Kind::New(n) = &*self.k {
            let mut n = n.lock().unwrap();
            if n.uuid.is_none() {
                n.location = crate::core::util::absolute(Path::new(&location), &std::env::current_dir().unwrap_or_default());
                return Ok(());
            }
        }
        let u = self.uuid(ctx)?;
        Ok(ctx.core().set_medium_location(&u, Path::new(&location))?)
    }

    fn get_name(&self, ctx: &Ctx) -> ApiResult<String> {
        let l = self.location(ctx)?;
        Ok(l.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| l.display().to_string()))
    }

    fn get_device_type(&self, ctx: &Ctx) -> ApiResult<api::DeviceType> {
        Ok(m2a(self.device(ctx)?))
    }

    fn get_host_drive(&self, _ctx: &Ctx) -> ApiResult<bool> {
        Ok(self.host_drive_path().is_some())
    }

    fn get_size(&self, ctx: &Ctx) -> ApiResult<i64> {
        if self.is_new_uncreated() || self.host_drive_path().is_some() || matches!(&*self.k, Kind::Detached(_)) {
            return Ok(0);
        }
        Ok(self.info(ctx)?.actual_size as i64)
    }

    fn get_format(&self, ctx: &Ctx) -> ApiResult<String> {
        match &*self.k {
            Kind::New(n) if n.lock().unwrap().uuid.is_none() => Ok(n.lock().unwrap().format.clone()),
            Kind::Host { .. } => Ok(String::new()),
            Kind::Detached(_) => Ok(String::new()),
            _ => Ok(self.info(ctx)?.format),
        }
    }

    fn get_medium_format(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let f = self.get_format(ctx)?;
        Ok(if f.is_empty() { None } else { obj(MediumFormatObj { id: f.to_ascii_uppercase() }) })
    }

    fn get_type(&self, ctx: &Ctx) -> ApiResult<api::MediumType> {
        if self.is_new_uncreated() || self.host_drive_path().is_some() {
            return Ok(api::MediumType::Normal);
        }
        Ok(m2a(self.info(ctx)?.kind))
    }

    fn set_type(&self, ctx: &Ctx, type_: api::MediumType) -> ApiResult<()> {
        let u = self.uuid(ctx)?;
        let t: MediumType = a2m(type_)?;
        Ok(ctx.core().set_medium_type(&u, t)?)
    }

    fn get_allowed_types(&self, ctx: &Ctx) -> ApiResult<Vec<api::MediumType>> {
        use api::MediumType as T;
        Ok(match self.device(ctx)? {
            DeviceType::HardDisk => vec![T::Normal, T::Immutable, T::Writethrough, T::Shareable, T::MultiAttach],
            DeviceType::Dvd => vec![T::Readonly],
            DeviceType::Floppy => vec![T::Normal, T::Readonly],
        })
    }

    fn get_parent(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        if self.registered_uuid().is_none() {
            return Ok(None);
        }
        Ok(self.info(ctx)?.parent.and_then(|p| obj(MediumObj::by_id(p))))
    }

    fn get_children(&self, ctx: &Ctx) -> ApiResult<Vec<Option<ObjArc>>> {
        if self.registered_uuid().is_none() {
            return Ok(Vec::new());
        }
        Ok(self.info(ctx)?.children.into_iter().map(|c| obj(MediumObj::by_id(c))).collect())
    }

    fn get_base(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        if self.registered_uuid().is_none() {
            return Ok(Some(Arc::new(self.clone())));
        }
        Ok(obj(MediumObj::by_id(self.info(ctx)?.base)))
    }

    fn get_read_only(&self, ctx: &Ctx) -> ApiResult<bool> {
        if self.registered_uuid().is_none() {
            return Ok(self.device(ctx)? == DeviceType::Dvd);
        }
        let i = self.info(ctx)?;
        Ok(i.device == DeviceType::Dvd || i.kind == MediumType::Readonly || !i.children.is_empty())
    }

    fn get_logical_size(&self, ctx: &Ctx) -> ApiResult<i64> {
        if self.registered_uuid().is_none() {
            return Ok(0);
        }
        Ok(self.info(ctx)?.logical_size as i64)
    }

    fn get_auto_reset(&self, ctx: &Ctx) -> ApiResult<bool> {
        if self.registered_uuid().is_none() {
            return Ok(false);
        }
        Ok(self.info(ctx)?.auto_reset)
    }

    fn set_auto_reset(&self, ctx: &Ctx, auto_reset: bool) -> ApiResult<()> {
        let u = self.uuid(ctx)?;
        Ok(ctx.core().set_medium_auto_reset(&u, auto_reset)?)
    }

    fn get_last_access_error(&self, ctx: &Ctx) -> ApiResult<String> {
        if self.registered_uuid().is_none() {
            return Ok(String::new());
        }
        Ok(self.info(ctx)?.last_access_error.unwrap_or_default())
    }

    fn get_machine_ids(&self, ctx: &Ctx) -> ApiResult<Vec<String>> {
        if self.registered_uuid().is_none() {
            return Ok(Vec::new());
        }
        Ok(self.info(ctx)?.back_refs.iter().map(|b| b.machine.to_string()).collect())
    }

    fn set_ids(&self, ctx: &Ctx, set_image_id: bool, image_id: String, set_parent_id: bool, parent_id: String) -> ApiResult<()> {
        let loc = self.location(ctx)?;
        if set_image_id {
            let u = if image_id.is_empty() || image_id == Uuid::nil().to_string() { None } else { Some(crate::impls::parse_uuid(&image_id)?) };
            ctx.core().set_image_uuid(&loc, u)?;
        }
        if set_parent_id {
            let p = crate::impls::parse_uuid(&parent_id)?;
            ctx.core().set_image_parent_uuid(&loc, &p)?;
        }
        Ok(())
    }

    fn refresh_state(&self, ctx: &Ctx) -> ApiResult<api::MediumState> {
        self.get_state(ctx)
    }

    fn get_snapshot_ids(&self, ctx: &Ctx, machine_id: String) -> ApiResult<Vec<String>> {
        let m = crate::impls::parse_uuid(&machine_id)?;
        let i = self.info(ctx)?;
        let mut out = Vec::new();
        for b in i.back_refs.iter().filter(|b| b.machine == m) {
            if b.in_current_state {
                out.push(m.to_string());
            }
            out.extend(b.snapshots.iter().map(Uuid::to_string));
        }
        Ok(out)
    }

    fn lock_read(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        ctx.core().lock_medium(&u, false)?;
        Ok(obj(TokenObj::new(ctx, u, false)))
    }

    fn lock_write(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        ctx.core().lock_medium(&u, true)?;
        Ok(obj(TokenObj::new(ctx, u, true)))
    }

    fn close(&self, ctx: &Ctx) -> ApiResult<()> {
        match &*self.k {
            Kind::Host { .. } => Ok(()),
            _ if self.is_new_uncreated() => Ok(()),
            _ => {
                let u = self.uuid(ctx)?;
                Ok(ctx.core().close_medium(&u)?)
            }
        }
    }

    fn get_property(&self, ctx: &Ctx, name: String) -> ApiResult<String> {
        Ok(self.info(ctx)?.properties.get(&name).cloned().unwrap_or_default())
    }

    fn set_property(&self, ctx: &Ctx, name: String, value: String) -> ApiResult<()> {
        let u = self.uuid(ctx)?;
        Ok(ctx.core().set_medium_property(&u, &name, &value)?)
    }

    fn get_properties(&self, ctx: &Ctx, names: String) -> ApiResult<(Vec<String>, Vec<String>)> {
        let props = self.info(ctx)?.properties;
        let want: Vec<&str> = names.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mut n = Vec::new();
        let mut v = Vec::new();
        for (k, val) in props {
            if want.is_empty() || want.contains(&k.as_str()) {
                n.push(k);
                v.push(val);
            }
        }
        Ok((n, v))
    }

    fn set_properties(&self, ctx: &Ctx, names: Vec<String>, values: Vec<String>) -> ApiResult<()> {
        if names.len() != values.len() {
            return Err(ApiError::invalid_arg("The names and values arrays differ in size"));
        }
        let u = self.uuid(ctx)?;
        for (k, v) in names.iter().zip(values.iter()) {
            ctx.core().set_medium_property(&u, k, v)?;
        }
        Ok(())
    }

    fn create_base_storage(&self, ctx: &Ctx, logical_size: i64, variant: Vec<MV>) -> ApiResult<Option<ObjArc>> {
        let Kind::New(n) = &*self.k else {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Storage for the medium already exists"));
        };
        let (loc, fmt, dev) = {
            let n = n.lock().unwrap();
            if n.uuid.is_some() {
                return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "Storage for the medium already exists"));
            }
            (n.location.clone(), n.format.clone(), n.device)
        };
        if logical_size < 0 {
            return Err(ApiError::invalid_arg("The medium size argument is negative"));
        }
        let v = variant_of(&variant);
        let core = ctx.core().clone();
        let me = self.k.clone();
        Ok(self.progress(ctx, &format!("Creating medium storage unit '{}'", loc.display()), move |_| {
            let fmt = (!fmt.is_empty()).then_some(fmt);
            let u = core.create_medium_ex(&loc, fmt.as_deref(), logical_size as u64, v, dev)?;
            set_created(&Some(me), u);
            Ok(())
        }))
    }

    fn delete_storage(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let core = ctx.core().clone();
        let loc = self.location(ctx)?;
        Ok(self.progress(ctx, &format!("Deleting medium storage unit '{}'", loc.display()), move |p| core.delete_medium(&u, p).map_err(ApiError::from)))
    }

    fn create_diff_storage(&self, ctx: &Ctx, target: Option<ObjArc>, _variant: Vec<MV>) -> ApiResult<Option<ObjArc>> {
        let parent = self.uuid(ctx)?;
        let t = MediumObj::of(&target)?;
        let (k, loc, fmt) = t.target(ctx)?;
        if k.is_none() {
            return Err(ApiError::code(crate::core::ResultCode::InvalidObjectState, "The target medium storage already exists"));
        }
        let core = ctx.core().clone();
        Ok(self.progress(ctx, &format!("Creating differencing medium storage unit '{}'", loc.display()), move |_| {
            let fmt = (!fmt.is_empty()).then_some(fmt);
            let u = core.create_diff_medium(&parent, &loc, fmt.as_deref())?;
            set_created(&k, u);
            Ok(())
        }))
    }

    fn clone_to(&self, ctx: &Ctx, target: Option<ObjArc>, variant: Vec<MV>, parent: Option<ObjArc>) -> ApiResult<Option<ObjArc>> {
        if parent.is_some() {
            return Err(ApiError::new(crate::rt::E_NOTIMPL, "Cloning onto a new parent medium is not implemented"));
        }
        self.clone_to_base(ctx, target, variant)
    }

    fn clone_to_base(&self, ctx: &Ctx, target: Option<ObjArc>, variant: Vec<MV>) -> ApiResult<Option<ObjArc>> {
        let src = self.uuid(ctx)?;
        let t = MediumObj::of(&target)?;
        let (k, loc, fmt) = t.target(ctx)?;
        let tgt = match &k {
            Some(_) => CloneTarget::New { location: loc.clone(), format: (!fmt.is_empty()).then_some(fmt), variant: variant_of(&variant) },
            None => CloneTarget::Existing(t.uuid(ctx)?),
        };
        let core = ctx.core().clone();
        Ok(self.progress(ctx, &format!("Creating clone medium '{}'", loc.display()), move |p| {
            let u = core.clone_medium(&src, tgt, p)?;
            set_created(&k, u);
            Ok(())
        }))
    }

    fn move_to(&self, ctx: &Ctx, location: String) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let core = ctx.core().clone();
        Ok(self.progress(ctx, "Moving medium", move |_| core.move_medium(&u, Path::new(&location)).map_err(ApiError::from)))
    }

    fn change_encryption(
        &self,
        ctx: &Ctx,
        current_password: String,
        cipher: String,
        new_password: String,
        new_password_id: String,
    ) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let info = self.info(ctx)?;
        let loc = info.location.display().to_string();
        let machines: std::collections::BTreeSet<Uuid> = info.back_refs.iter().map(|b| b.machine).collect();
        let bad = |m: String| ApiError::code(crate::core::ResultCode::InvalidObjectState, m);
        if info.device != DeviceType::HardDisk {
            return Err(bad(format!("Cannot encrypt DVD or Floppy medium '{loc}'")));
        }
        if machines.len() > 1 {
            return Err(bad(format!("Cannot encrypt medium '{loc}' because it is attached to {} virtual machines", machines.len())));
        }
        if !info.children.is_empty() {
            return Err(bad(format!("Cannot encrypt medium '{loc}' because it has {} children", info.children.len())));
        }
        let action = if !current_password.is_empty() && cipher.is_empty() { "Decrypting medium" } else { "Encrypting medium" };
        let core = ctx.core().clone();
        Ok(self.progress(ctx, &format!("{action} '{loc}'"), move |p| {
            core.change_medium_encryption(
                &u,
                &current_password.as_str().into(),
                &cipher,
                &new_password.as_str().into(),
                &new_password_id,
                p,
            )
            .map_err(ApiError::from)
        }))
    }

    fn get_encryption_settings(&self, ctx: &Ctx) -> ApiResult<(String, String)> {
        let u = self.uuid(ctx)?;
        Ok(ctx.core().medium_encryption_settings(&u)?)
    }

    fn check_encryption_password(&self, ctx: &Ctx, password: String) -> ApiResult<()> {
        let u = self.uuid(ctx)?;
        Ok(ctx.core().check_medium_password(&u, &password.as_str().into())?)
    }

    fn compact(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let core = ctx.core().clone();
        Ok(self.progress(ctx, "Compacting medium", move |p| core.compact_medium(&u, p).map_err(ApiError::from)))
    }

    fn resize(&self, ctx: &Ctx, logical_size: i64) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        if logical_size < 0 {
            return Err(ApiError::invalid_arg("The medium size argument is negative"));
        }
        let core = ctx.core().clone();
        Ok(self.progress(ctx, "Resizing medium", move |p| core.resize_medium(&u, logical_size as u64, p).map_err(ApiError::from)))
    }

    fn merge_to(&self, ctx: &Ctx, target: Option<ObjArc>) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let t = target
            .as_ref()
            .and_then(|o| o.as_any().downcast_ref::<MediumObj>())
            .ok_or_else(|| ApiError::invalid_arg("Target is not a medium"))?
            .uuid(ctx)?;
        ctx.core().check_merge_medium(&u, &t)?;
        let core = ctx.core().clone();
        Ok(self.progress(ctx, "Merging medium", move |p| core.merge_medium(&u, &t, p).map_err(ApiError::from)))
    }

    fn reset(&self, ctx: &Ctx) -> ApiResult<Option<ObjArc>> {
        let u = self.uuid(ctx)?;
        let i = self.info(ctx)?;
        let loc = i.location.display().to_string();
        if i.parent.is_none() {
            return Err(ApiError::code(crate::core::ResultCode::NotSupported, format!("Medium type of '{loc}' is not differencing")));
        }
        if !i.children.is_empty() {
            return Err(ApiError::code(crate::core::ResultCode::ObjectInUse, format!("Cannot close medium '{loc}' because it has {} child media", i.children.len())));
        }
        let core = ctx.core().clone();
        let p = self.progress(ctx, &format!("Resetting differencing medium '{loc}'"), move |p| core.reset_medium(&u, p).map_err(ApiError::from));
        if let Some(po) = p.as_ref().and_then(|o| o.as_any().downcast_ref::<crate::impls::progress::ProgressObj>()) {
            po.set_cancelable(false);
        }
        Ok(p)
    }
}

/// `IMediumFormat` for the formats oxy-storage handles.
pub struct MediumFormatObj {
    pub id: String,
}

pub const FORMATS: &[(&str, &str, &[&str])] = &[
    ("VDI", "Virtual Disk Image", &["vdi"]),
    ("VMDK", "Virtual Machine Disk", &["vmdk"]),
    ("VHD", "Virtual Hard Disk", &["vhd"]),
    ("RAW", "Raw Disk Image", &["img", "iso", "raw"]),
];

impl Identity for MediumFormatObj {
    fn identity(&self) -> String {
        format!("mediumformat/{}", self.id)
    }
}

api::vbox_object!(MediumFormatObj => IMediumFormat);

impl IMediumFormat for MediumFormatObj {
    fn get_id(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(self.id.clone())
    }

    fn get_name(&self, _ctx: &Ctx) -> ApiResult<String> {
        Ok(FORMATS.iter().find(|f| f.0 == self.id).map_or(self.id.clone(), |f| f.1.to_string()))
    }

    fn get_capabilities(&self, _ctx: &Ctx) -> ApiResult<Vec<api::MediumFormatCapabilities>> {
        use api::MediumFormatCapabilities as C;
        let mut v = vec![C::Uuid, C::CreateFixed, C::CreateDynamic, C::File];
        if self.id != "RAW" {
            v.push(C::Differencing);
        }
        if self.id == "VMDK" {
            v.push(C::CreateSplit2G);
        }
        Ok(v)
    }

    fn describe_file_extensions(&self, _ctx: &Ctx) -> ApiResult<(Vec<String>, Vec<api::DeviceType>)> {
        let exts = FORMATS.iter().find(|f| f.0 == self.id).map_or(&[][..], |f| f.2);
        let mut e = Vec::new();
        let mut t = Vec::new();
        for x in exts {
            e.push(x.to_string());
            t.push(match *x {
                "iso" => api::DeviceType::DVD,
                "img" if self.id == "RAW" => api::DeviceType::Floppy,
                _ => api::DeviceType::HardDisk,
            });
        }
        Ok((e, t))
    }

    fn describe_properties(&self, _ctx: &Ctx) -> ApiResult<(Vec<String>, Vec<String>, Vec<api::DataType>, Vec<u32>, Vec<String>)> {
        Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()))
    }
}

/// `IToken` of `lockRead`/`lockWrite`; the lock is released on `abandon` or drop.
pub struct TokenObj {
    id: u64,
    core: Arc<crate::core::Core>,
    medium: Uuid,
    write: bool,
    held: Mutex<bool>,
}

static NEXT_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl TokenObj {
    fn new(ctx: &Ctx, medium: Uuid, write: bool) -> TokenObj {
        TokenObj { id: NEXT_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed), core: ctx.core().clone(), medium, write, held: Mutex::new(true) }
    }

    fn release(&self) {
        let mut h = self.held.lock().unwrap();
        if *h {
            self.core.unlock_medium(&self.medium, self.write);
            *h = false;
        }
    }
}

impl Drop for TokenObj {
    fn drop(&mut self) {
        self.release();
    }
}

impl Identity for TokenObj {
    fn identity(&self) -> String {
        format!("token/{}", self.id)
    }
}

api::vbox_object!(TokenObj => IToken);

impl IToken for TokenObj {
    fn abandon(&self, _ctx: &Ctx) -> ApiResult<()> {
        self.release();
        Ok(())
    }

    fn dummy(&self, _ctx: &Ctx) -> ApiResult<()> {
        Ok(())
    }
}
