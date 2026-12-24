// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Media and storage: createmedium, modifymedium, clonemedium, closemedium,
//! showmediuminfo, convertfromraw, encryptmedium, checkmediumpwd,
//! storagectl, storageattach. Image files are made and read by `oxy disk`.

use std::path::{Path, PathBuf};

use oxy_client::Oxy;
use serde_json::Value;
use vbox_manage::cmd::control as ct;
use vbox_manage::cmd::disk as d;
use vbox_manage::output::medium as mo;
use vbox_model::*;

use crate::api::*;
use crate::store::{abs, canonical, parse_uuid};
use crate::*;

const FILE: &str = "VBoxManageDisk.cpp";
const SFILE: &str = "VBoxManageStorageController.cpp";

fn disk_show(cx: &Cx, path: &str) -> Option<Value> {
    cx.oxy.run(&["disk", "show", path]).ok()
}

/// The UUID an image file carries (VDI, VHD, VMDK), if any: the engine gives the nil one for the others.
pub fn file_uuid(cx: &Cx, path: &Path) -> Option<Uuid> {
    let v = disk_show(cx, &path.display().to_string())?;
    let l = v.get("layers")?.as_array()?.last()?;
    parse_uuid(l.get("uuid")?.as_str()?).filter(|u| !u.is_nil())
}

/// The UUID a VDI records of its parent. The format has no place for the parent's path.
fn vdi_parent(path: &Path) -> Option<Uuid> {
    use std::io::Read;
    let mut b = [0u8; 440];
    std::fs::File::open(path).ok()?.read_exact(&mut b).ok()?;
    let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    if word(0x40) != 0xbeda_107f || word(0x44) >> 16 != 1 {
        return None;
    }
    Some(Uuid::from_bytes_le(b[0x1a8..0x1b8].try_into().ok()?)).filter(|u| !u.is_nil())
}

/// Names a VDI's parents to the engine, which looks in the child's folder and the one above by
/// itself and remembers what it is told. `store` knows where they are.
pub fn link_parents(oxy: &Oxy, store: &crate::store::Store, m: Option<&Machine>, disk: &Path) {
    let mut far = Vec::new();
    let mut at = disk.to_path_buf();
    for _ in 0..64 {
        let Some(u) = vdi_parent(&at) else { break };
        let Some(up) = store.medium(&u).or_else(|| m.and_then(|m| m.media.find(&u).cloned())) else { break };
        let up = canonical(Path::new(&up.location));
        let dir = canonical(&at).parent().map(Path::to_path_buf).unwrap_or_default();
        if up.parent() != Some(&dir) && up.parent() != dir.parent() {
            far.push((at.clone(), up.clone()));
        }
        at = up;
    }
    if far.is_empty() || oxy.run(&["disk", "show", &disk.to_string_lossy()]).is_ok() {
        return;
    }
    // From the base up: a link is taken when the parent itself opens. Where it is refused, the
    // command that needs the disk says why.
    for (child, up) in far.iter().rev() {
        let _ = oxy.run(&["disk", "link", &child.to_string_lossy(), &up.to_string_lossy()]);
    }
}

fn engine_format(f: &str) -> &'static str {
    match f.to_ascii_lowercase().as_str() {
        "vmdk" => "vmdk",
        "vhd" => "vhd",
        "vhdx" => "vhdx",
        "qcow2" | "qcow" => "qcow2",
        "raw" | "img" | "iso" => "raw",
        _ => "vdi",
    }
}

fn vbox_format(engine: &str) -> String {
    match engine {
        "vdi" => "VDI",
        "vmdk" => "VMDK",
        "vhd" => "VHD",
        "vhdx" => "VHDX",
        "qcow2" => "QCOW2",
        "raw" => "RAW",
        other => return other.to_ascii_uppercase(),
    }
    .to_string()
}

fn kind_of(k: d::DeviceKind) -> DeviceType {
    match k {
        d::DeviceKind::Disk => DeviceType::HardDisk,
        d::DeviceKind::Dvd => DeviceType::Dvd,
        d::DeviceKind::Floppy => DeviceType::Floppy,
    }
}

/// openMedium: a UUID, or a path that is registered on first use.
pub fn open_medium(cx: &mut Cx, s: &str, kind: DeviceType) -> VResult<Uuid> {
    if let Some(u) = parse_uuid(s) {
        return cx.store.medium(&u).map(|m| m.uuid).ok_or_else(|| not_found(format!("Could not find an open medium with UUID {{{u}}}")));
    }
    let p = abs(s);
    if let Some((_, m)) = cx.store.medium_by_location(&p) {
        return Ok(m.uuid);
    }
    if !p.exists() {
        return Err(file_error(format!("Could not find file for the medium '{}' (VERR_FILE_NOT_FOUND)", p.display())));
    }
    let (uuid, fmt) = if kind == DeviceType::HardDisk {
        link_parents(&cx.oxy, &cx.store, None, &p);
        let fmt = disk_show(cx, &p.display().to_string()).as_ref().and_then(|v| v.get("format")).and_then(Value::as_str).map(vbox_format).unwrap_or_else(|| "RAW".into());
        let u = file_uuid(cx, &p).unwrap_or_else(Uuid::new_v4);
        if let Some(m) = cx.store.medium(&u) {
            return Err(invalid_arg(format!("Cannot register the hard disk '{}' {{{u}}} because a hard disk '{}' with UUID {{{u}}} already exists", p.display(), m.location)));
        }
        (u, fmt)
    } else {
        (Uuid::new_v4(), "RAW".to_string())
    };
    cx.store.add_medium(kind, Medium::new(uuid, p.display().to_string(), fmt), None);
    cx.store.save_global()?;
    Ok(uuid)
}

fn find_medium(cx: &mut Cx, s: &str, kind: DeviceType) -> VResult<Medium> {
    let u = if let Some(u) = parse_uuid(s) {
        u
    } else {
        match cx.store.medium_by_location(&abs(s)) {
            Some((_, m)) => m.uuid,
            None => open_medium(cx, s, kind)?,
        }
    };
    cx.store.medium(&u).ok_or_else(|| not_found(format!("Could not find an open medium with UUID {{{u}}}")))
}

pub fn medium_info(cx: &Cx, m: &Medium, kind: DeviceType, _long: bool) -> mo::MediumInfo {
    let v = if kind == DeviceType::HardDisk { disk_show(cx, &m.location) } else { None };
    let enc = if kind == DeviceType::HardDisk {
        engine_disk(cx, m).and_then(|(e, i)| cx.oxy.run(&["disk", "show", &e, &i.to_string()]).ok()).or_else(|| v.clone())
    } else {
        None
    };
    let exists = Path::new(&m.location).exists();
    let num = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(Value::as_i64).unwrap_or(0);
    let (logical, size) = if kind == DeviceType::HardDisk {
        (num("size"), num("allocated"))
    } else {
        let s = std::fs::metadata(&m.location).map(|x| x.len() as i64).unwrap_or(0);
        (s, s)
    };
    let variant = v
        .as_ref()
        .and_then(|v| v.get("layers"))
        .and_then(Value::as_array)
        .and_then(|l| l.last())
        .and_then(|l| l.get("variant"))
        .and_then(Value::as_str)
        .map(|s| if s == "fixed" { d::MediumVariant::FIXED } else { d::MediumVariant::STANDARD })
        .unwrap_or(0);
    let mut vms = Vec::new();
    for (name, id) in cx.store.users_of(&m.uuid) {
        vms.push(mo::MediumVmUse { name, id: id.to_string(), snapshots: Vec::new() });
    }
    mo::MediumInfo {
        uuid: m.uuid.to_string(),
        state: Some(if exists { mo::MediumState::Created } else { mo::MediumState::Inaccessible }),
        last_access_error: if exists { String::new() } else { format!("Could not open the medium '{}'.", m.location) },
        description: m.description.clone(),
        medium_type: match m.kind {
            MediumType::Normal => d::MediumType::Normal,
            MediumType::Immutable => d::MediumType::Immutable,
            MediumType::Writethrough => d::MediumType::Writethrough,
            MediumType::Shareable => d::MediumType::Shareable,
            MediumType::Readonly => d::MediumType::Readonly,
            MediumType::MultiAttach => d::MediumType::MultiAttach,
        },
        auto_reset: m.auto_reset,
        location: m.location.clone(),
        format: if m.format.is_empty() { "RAW".into() } else { m.format.clone() },
        variant: d::MediumVariant(variant),
        logical_size: logical,
        size,
        encryption: enc.as_ref().filter(|v| v.get("encrypted").and_then(Value::as_bool) == Some(true)).map(|v| {
            (
                v.get("cipher").and_then(Value::as_str).unwrap_or("AES-XTS256-PLAIN64").to_string(),
                m.properties.get("CRYPT/KeyId").cloned().unwrap_or_default(),
            )
        }),
        properties: m.properties.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        vms,
        children: m.children.iter().map(|c| c.uuid.to_string()).collect(),
    }
}

pub fn createmedium(cx: &mut Cx, a: &d::CreateMedium) -> Res {
    let path = abs(&a.filename);
    let site = Site::vbox("CreateMedium(Bstr(format).raw(), Bstr(filename).raw(), AccessMode_ReadWrite, DeviceType_HardDisk, pMedium.asOutParam())", FILE, 450);
    if path.exists() {
        let e = file_error(format!("Could not create the medium storage unit '{}'.\nVBoxManage: error: VD: Image file '{}' already exists (VERR_ALREADY_EXISTS)", path.display(), path.display()));
        cx.com_error(&e, &site);
        return Err(Exit::FAILURE);
    }
    let parent = match &a.diff_parent {
        Some(p) => match find_medium(cx, p, DeviceType::HardDisk) {
            Ok(m) => Some(m),
            Err(e) => {
                cx.com_error(&e, &Site::vbox("OpenMedium(Bstr(diffparent).raw(), DeviceType_HardDisk, AccessMode_ReadWrite, pParentMedium.asOutParam())", FILE, 430));
                return Err(Exit::FAILURE);
            }
        },
        None => None,
    };
    let fmt_name = if a.format.is_empty() { parent.as_ref().map(|p| p.format.as_str()).unwrap_or("vdi") } else { &a.format };
    let fmt = engine_format(fmt_name);
    let size = format!("{}B", a.size.max(1 << 20));
    let ps = path.display().to_string();
    let mut args = vec!["disk", "create", ps.as_str()];
    match &parent {
        Some(p) => args.extend(["--backing", p.location.as_str(), "--format", fmt]),
        None => {
            args.extend([size.as_str(), "--format", fmt]);
            if a.variant.has(d::MediumVariant::FIXED) {
                args.push("--fixed");
            }
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let r = cx.oxy.run(&args).map_err(VError::from);
    cx.progress_done(r.as_ref().map(|_| ()));
    if let Err(e) = r {
        cx.com_error(&e, &site);
        return Err(Exit::FAILURE);
    }
    let uuid = file_uuid(cx, &path).unwrap_or_else(Uuid::new_v4);
    cx.store.add_medium(kind_of(a.kind), Medium::new(uuid, ps, vbox_format(fmt)), parent.as_ref().map(|p| &p.uuid));
    let r = cx.store.save_global();
    cx.check(r, site)?;
    cx.out(mo::created_line(&uuid.to_string()));
    Ok(())
}

pub fn modifymedium(cx: &mut Cx, a: &d::ModifyMedium) -> Res {
    let site = Site::new("MediumWrap", "IMedium", "Resize(cbNewSize, pProgress.asOutParam())", FILE, 900);
    let r = find_medium(cx, &a.medium, kind_of(a.kind));
    let mut med = cx.check(r, Site::vbox("OpenMedium", FILE, 860))?;
    if let Some(rs) = &a.resize {
        let size = format!("{}B", rs.bytes);
        let r = cx.oxy.change_disk("resize", Path::new(&med.location), Some(&size)).map_err(VError::from);
        cx.progress_done(r.as_ref().map(|_| ()));
        cx.check(r, site.clone())?;
    }
    if a.compact {
        let r = cx.oxy.change_disk("compact", Path::new(&med.location), None).map_err(VError::from);
        cx.progress_done(r.as_ref().map(|_| ()));
        cx.check(r, Site::new("MediumWrap", "IMedium", "Compact(pProgress.asOutParam())", FILE, 920))?;
    }
    if let Some(t) = a.medium_type {
        med.kind = match t {
            d::MediumType::Normal => MediumType::Normal,
            d::MediumType::Immutable => MediumType::Immutable,
            d::MediumType::Writethrough => MediumType::Writethrough,
            d::MediumType::Shareable => MediumType::Shareable,
            d::MediumType::Readonly => MediumType::Readonly,
            d::MediumType::MultiAttach => MediumType::MultiAttach,
        };
    }
    if let Some(r) = a.auto_reset {
        med.auto_reset = r;
    }
    for (k, v) in &a.properties {
        med.properties.insert(k.clone(), v.clone());
    }
    let mut msg = None;
    if let Some(desc) = &a.description {
        med.description = match desc {
            d::LocationArg::Path(p) | d::LocationArg::Text(p) => p.clone(),
        };
        msg = Some(mo::description_changed_line().to_string());
    }
    for loc in [&a.move_to, &a.set_location].into_iter().flatten() {
        let p = match loc {
            d::LocationArg::Path(p) | d::LocationArg::Text(p) => abs(p),
        };
        let p = if p.is_dir() { p.join(Path::new(&med.location).file_name().unwrap_or_default()) } else { p };
        if a.move_to.is_some() {
            let r = std::fs::rename(&med.location, &p).map_err(|e| file_error(e.to_string()));
            cx.check(r, Site::new("MediumWrap", "IMedium", "MoveTo", FILE, 950))?;
            msg = Some(mo::moved_line(&med.uuid.to_string()));
        } else {
            msg = Some(mo::set_location_line(&med.uuid.to_string()));
        }
        med.location = p.display().to_string();
    }
    let uuid = med.uuid;
    replace_medium(cx, med);
    // Children and the medium itself find their parents from where they are now.
    fn below(m: &Medium, out: &mut Vec<PathBuf>) {
        out.push(PathBuf::from(&m.location));
        m.children.iter().for_each(|c| below(c, out));
    }
    let mut moved = Vec::new();
    if let Some(m) = cx.store.medium(&uuid).filter(|_| a.move_to.is_some() || a.set_location.is_some()) {
        below(&m, &mut moved);
    }
    moved.iter().for_each(|p| link_parents(&cx.oxy, &cx.store, None, p));
    let r = cx.store.save_global();
    cx.check(r, site)?;
    if let Some(m) = msg {
        cx.out(m);
    }
    Ok(())
}

fn replace_medium(cx: &mut Cx, med: Medium) {
    fn rep(list: &mut [Medium], m: &Medium) {
        for x in list.iter_mut() {
            if x.uuid == m.uuid {
                let ch = std::mem::take(&mut x.children);
                *x = m.clone();
                x.children = ch;
            } else {
                rep(&mut x.children, m);
            }
        }
    }
    let r = &mut cx.store.cfg_mut().media;
    rep(&mut r.hard_disks, &med);
    rep(&mut r.dvd_images, &med);
    rep(&mut r.floppy_images, &med);
}

pub fn clonemedium(cx: &mut Cx, a: &d::CloneMedium) -> Res {
    let site = Site::new("MediumWrap", "IMedium", "CloneTo(pDstMedium, ComSafeArrayAsInParam(l_variants), NULL, pProgress.asOutParam())", FILE, 1100);
    let kind = kind_of(a.kind);
    let r = find_medium(cx, &a.source, kind);
    let src = cx.check(r, Site::vbox("OpenMedium", FILE, 1050))?;
    let dst = abs(&a.target);
    let fmt = engine_format(a.format.as_deref().unwrap_or_else(|| dst.extension().and_then(|e| e.to_str()).unwrap_or("vdi")));
    let ds = dst.display().to_string();
    let mut args = vec!["disk", "convert", src.location.as_str(), ds.as_str(), "--format", fmt];
    if a.variant.has(d::MediumVariant::FIXED) {
        args.push("--fixed");
    }
    let r = cx.oxy.run(&args).map_err(VError::from);
    cx.progress_done(r.as_ref().map(|_| ()));
    cx.check(r, site.clone())?;
    if let Some(sz) = a.resize {
        let s = format!("{sz}M");
        let r = cx.oxy.run(&["disk", "resize", &ds, &s]).map_err(VError::from);
        cx.check(r, site.clone())?;
    }
    let mut uuid = file_uuid(cx, &dst).unwrap_or_else(Uuid::new_v4);
    if uuid == src.uuid {
        uuid = Uuid::new_v4();
    }
    cx.store.add_medium(kind, Medium::new(uuid, ds, vbox_format(fmt)), None);
    let r = cx.store.save_global();
    cx.check(r, site)?;
    cx.out(mo::cloned_line(&vbox_format(fmt), &uuid.to_string()));
    Ok(())
}

pub fn closemedium(cx: &mut Cx, a: &d::CloseMedium) -> Res {
    let kind = kind_of(a.kind);
    let found = if let Some(u) = parse_uuid(&a.medium) { cx.store.medium(&u) } else { cx.store.medium_by_location(&abs(&a.medium)).map(|x| x.1) };
    let Some(med) = found else {
        let e = file_error(format!("Could not find file for the medium '{}' (VERR_FILE_NOT_FOUND)", abs(&a.medium).display()));
        cx.com_error(&e, &Site::vbox("OpenMedium", FILE, 1250));
        return Err(Exit::FAILURE);
    };
    let users = cx.store.users_of(&med.uuid);
    if let Some((name, id)) = users.first() {
        let e = VError::new(ResultCode::ObjectInUse, format!("Medium '{}' cannot be closed because it is still attached to 1 virtual machines ({name} {{{id}}})", med.location));
        cx.com_error(&e, &Site::new("MediumWrap", "IMedium", "Close()", FILE, 1270));
        return Err(Exit::FAILURE);
    }
    if !med.children.is_empty() {
        let e = VError::new(ResultCode::ObjectInUse, format!("Cannot close medium '{}' because it has {} child media", med.location, med.children.len()));
        cx.com_error(&e, &Site::new("MediumWrap", "IMedium", "Close()", FILE, 1270));
        return Err(Exit::FAILURE);
    }
    if a.delete {
        let r = if kind == DeviceType::HardDisk {
            cx.oxy.run(&["disk", "rm", &med.location]).map(|_| ()).map_err(VError::from)
        } else {
            std::fs::remove_file(&med.location).map_err(|e| file_error(e.to_string()))
        };
        cx.progress_done(r.as_ref().map(|_| ()));
        if let Err(e) = r {
            cx.com_error(&e, &Site::new("MediumWrap", "IMedium", "DeleteStorage(pProgress.asOutParam())", FILE, 1290));
            return Err(Exit::FAILURE);
        }
    }
    cx.store.remove_medium(&med.uuid);
    let r = cx.store.save_global();
    cx.check(r, Site::new("MediumWrap", "IMedium", "Close()", FILE, 1300))
}

pub fn showmediuminfo(cx: &mut Cx, a: &d::ShowMediumInfo) -> Res {
    let kind = kind_of(a.kind);
    let r = find_medium(cx, &a.medium, kind);
    let med = cx.check(r, Site::vbox("OpenMedium", FILE, 1400))?;
    let mi = medium_info(cx, &med, kind, true);
    let parent = if kind == DeviceType::HardDisk {
        Some(cx.store.cfg().media.parent_of(&med.uuid).map(|u| u.to_string()).unwrap_or_else(|| "base".into()))
    } else {
        None
    };
    cx.out(mo::show_medium_info(&mi, parent.as_deref(), true));
    Ok(())
}

pub fn convertfromraw(cx: &mut Cx, a: &d::ConvertFromRaw) -> Res {
    let d::RawSource::File(src) = &a.source else {
        return Err(cx.fail("Reading the raw image from standard input is not supported"));
    };
    let src = abs(src);
    let dst = abs(&a.target);
    let size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    cx.out(mo::convert_from_raw_banner(&src.display().to_string(), &dst.display().to_string(), a.variant.has(d::MediumVariant::FIXED), size));
    let fmt = engine_format(if a.format.is_empty() { "vdi" } else { &a.format });
    let (ss, ds) = (src.display().to_string(), dst.display().to_string());
    let mut args = vec!["disk", "convert", ss.as_str(), ds.as_str(), "--format", fmt];
    if a.variant.has(d::MediumVariant::FIXED) {
        args.push("--fixed");
    }
    match cx.oxy.run(&args) {
        Ok(_) => Ok(()),
        Err(e) => Err(cx.fail(format!("Cannot create the disk image \"{ds}\": {}", e.message))),
    }
}

fn password_file(p: &d::PasswordSource) -> Result<String, String> {
    match p {
        d::PasswordSource::File(f) if f == "-" => {
            let mut s = String::new();
            std::io::stdin().read_line(&mut s).map_err(|e| e.to_string())?;
            let t = std::env::temp_dir().join(format!("vbox-pw-{}", std::process::id()));
            std::fs::write(&t, s.trim_end()).map_err(|e| e.to_string())?;
            Ok(t.display().to_string())
        }
        d::PasswordSource::File(f) => Ok(abs(f).display().to_string()),
        d::PasswordSource::Console => Err("Reading the password from the console is not supported; use a file".into()),
    }
}

/// The engine machine and disk index of a medium attached to a machine.
pub fn engine_disk(cx: &Cx, med: &Medium) -> Option<(String, usize)> {
    for (_, id) in cx.store.users_of(&med.uuid) {
        let l = cx.link_of(&id)?;
        let v = cx.oxy.show(&l.engine_uuid).ok()?;
        let disks = v.get("disks")?.as_array()?;
        for dk in disks {
            if dk.get("file").and_then(Value::as_str).map(|f| store::canonical(Path::new(f))) == Some(store::canonical(Path::new(&med.location))) {
                return Some((l.engine_uuid.clone(), dk.get("index")?.as_u64()? as usize));
            }
        }
    }
    None
}

pub fn encryptmedium(cx: &mut Cx, a: &d::EncryptMedium) -> Res {
    let site = Site::new("MediumWrap", "IMedium", "ChangeEncryption", FILE, 1600);
    let r = find_medium(cx, &a.medium, DeviceType::HardDisk);
    let med = cx.check(r, Site::vbox("OpenMedium", FILE, 1580))?;
    let target: Vec<String> = match engine_disk(cx, &med) {
        Some((m, i)) => vec![m, i.to_string()],
        None => vec![med.location.clone()],
    };
    let target: Vec<&str> = target.iter().map(String::as_str).collect();
    let r: VResult<()> = (|| {
        let pw = |p: &Option<d::PasswordSource>| p.as_ref().map(password_file).transpose().map_err(invalid_arg);
        let newp = pw(&a.new_password)?;
        let oldp = pw(&a.old_password)?;
        match (oldp, newp) {
            (None, Some(n)) => {
                let cipher = match a.cipher.as_deref() {
                    Some(c) if c.contains("128") => "aes-xts-128",
                    _ => "aes-xts-256",
                };
                let mut args = vec!["disk", "encrypt"];
                args.extend(&target);
                args.extend(["--password-file", n.as_str(), "--cipher", cipher]);
                if let Some(id) = &a.new_password_id {
                    args.push("--key-id");
                    args.push(id);
                }
                cx.oxy.run(&args)?;
            }
            (Some(o), None) => {
                cx.oxy.run(&[&["disk", "decrypt"][..], &target, &["--password-file", &o]].concat())?;
            }
            (Some(o), Some(n)) => {
                cx.oxy.run(&[&["disk", "passwd"][..], &target, &["--password-file", &o, "--new-password-file", &n]].concat())?;
            }
            (None, None) => return Err(invalid_arg("No password given")),
        }
        let key = if a.new_password.is_some() { Some(a.new_password_id.clone().unwrap_or_default()) } else { None };
        cx.store.set_medium_property(&med.uuid, "CRYPT/KeyId", key.as_deref());
        cx.store.save_global()?;
        Ok(())
    })();
    cx.progress_done(r.as_ref().map(|_| ()));
    cx.check(r, site)
}

pub fn checkmediumpwd(cx: &mut Cx, a: &d::CheckMediumPwd) -> Res {
    let r = find_medium(cx, &a.medium, DeviceType::HardDisk);
    let med = cx.check(r, Site::vbox("OpenMedium", FILE, 1700))?;
    let pw = match password_file(&a.password) {
        Ok(p) => p,
        Err(e) => return Err(cx.fail(e)),
    };
    let target = match engine_disk(cx, &med) {
        Some((m, idx)) => vec![m, idx.to_string()],
        None => vec![med.location.clone()],
    };
    let args: Vec<&str> = ["disk", "check-password"].into_iter().chain(target.iter().map(String::as_str)).chain(["--password-file", pw.as_str()]).collect();
    let r = cx.oxy.run(&args).map(|_| ()).map_err(VError::from);
    cx.check(r, Site::new("MediumWrap", "IMedium", "CheckEncryptionPassword(bstrPassword.raw())", FILE, 1720))?;
    cx.out(mo::password_correct_line());
    Ok(())
}

// Storage controllers and attachments.

pub fn ensure_controller(m: &mut Machine, name: &str, kind: StorageControllerType) {
    if !m.hardware.storage_controllers.iter().any(|c| c.name == name) {
        let mut c = StorageController::new(name, kind);
        if c.bus() == StorageBus::Sata {
            c.port_count = 30;
        }
        m.hardware.storage_controllers.push(c);
    }
}

pub fn attach(m: &mut Machine, ctl: &str, port: u32, device: u32, kind: DeviceType, medium: Option<Uuid>) {
    let Some(c) = m.hardware.storage_controllers.iter_mut().find(|c| c.name == ctl) else { return };
    c.attachments.retain(|a| !(a.port == port && a.device == device));
    let mut a = match kind {
        DeviceType::Dvd => Attachment::dvd(port, device, medium),
        DeviceType::HardDisk => Attachment::disk(port, device, medium.unwrap_or_default()),
        DeviceType::Floppy => Attachment { kind: DeviceType::Floppy, port, device, medium, ..Attachment::default() },
    };
    a.medium = medium;
    c.attachments.push(a);
    c.attachments.sort_by_key(|a| (a.port, a.device));
}

fn bus_of(b: ct::StorageBus) -> (StorageBus, StorageControllerType) {
    match b {
        ct::StorageBus::Ide => (StorageBus::Ide, StorageControllerType::Piix4),
        ct::StorageBus::Sata => (StorageBus::Sata, StorageControllerType::IntelAhci),
        ct::StorageBus::Scsi => (StorageBus::Scsi, StorageControllerType::LsiLogic),
        ct::StorageBus::Floppy => (StorageBus::Floppy, StorageControllerType::I82078),
        ct::StorageBus::Sas => (StorageBus::Sas, StorageControllerType::LsiLogicSas),
        ct::StorageBus::Usb => (StorageBus::Usb, StorageControllerType::Usb),
        ct::StorageBus::PCIe => (StorageBus::PciE, StorageControllerType::NVMe),
        ct::StorageBus::VirtioScsi => (StorageBus::VirtioScsi, StorageControllerType::VirtioScsi),
    }
}

fn ctl_type(t: ct::StorageControllerType) -> StorageControllerType {
    use ct::StorageControllerType as C;
    match t {
        C::LsiLogic => StorageControllerType::LsiLogic,
        C::BusLogic => StorageControllerType::BusLogic,
        C::IntelAhci => StorageControllerType::IntelAhci,
        C::Piix3 => StorageControllerType::Piix3,
        C::Piix4 => StorageControllerType::Piix4,
        C::Ich6 => StorageControllerType::Ich6,
        C::I82078 => StorageControllerType::I82078,
        C::LsiLogicSas => StorageControllerType::LsiLogicSas,
        C::Usb => StorageControllerType::Usb,
        C::NVMe => StorageControllerType::NVMe,
        C::VirtioScsi => StorageControllerType::VirtioScsi,
    }
}

pub fn storagectl(cx: &mut Cx, a: &ct::StorageCtl) -> Res {
    let mut vm = cx.vm(&a.vm, Site::find_machine(SFILE, 700))?;
    if vm.is_running() {
        let e = vm_state("The machine is not mutable (state is Running)");
        cx.com_error(&e, &Site::machine("AddStorageController", SFILE, 760));
        return Err(Exit::FAILURE);
    }
    match &a.action {
        ct::StorageCtlAction::Remove => {
            let before = vm.m.hardware.storage_controllers.len();
            vm.m.hardware.storage_controllers.retain(|c| c.name != a.name);
            if before == vm.m.hardware.storage_controllers.len() {
                let e = not_found(format!("Could not find a storage controller named '{}'", a.name));
                cx.com_error(&e, &Site::machine("RemoveStorageController(Bstr(pszCtl).raw())", SFILE, 735));
                return Err(Exit::FAILURE);
            }
        }
        ct::StorageCtlAction::Modify(md) => {
            if let Some(b) = md.add {
                if vm.m.hardware.storage_controllers.iter().any(|c| c.name == a.name) {
                    let e = VError::new(ResultCode::ObjectInUse, format!("Storage controller named '{}' already exists", a.name));
                    cx.com_error(&e, &Site::machine("AddStorageController(Bstr(pszCtl).raw(), StorageBus_..., ctl.asOutParam())", SFILE, 760));
                    return Err(Exit::FAILURE);
                }
                let (bus, def) = bus_of(b);
                let mut c = StorageController::new(a.name.clone(), def);
                c.instance = vm.m.hardware.storage_controllers.iter().filter(|x| x.bus() == bus).count() as u32;
                c.port_count = match bus {
                    StorageBus::Ide => 2,
                    StorageBus::Sata => 30,
                    StorageBus::Floppy => 1,
                    StorageBus::Scsi => 16,
                    _ => 8,
                };
                vm.m.hardware.storage_controllers.push(c);
            }
            let Some(c) = vm.m.hardware.storage_controllers.iter_mut().find(|c| c.name == a.name) else {
                let e = not_found(format!("Could not find a storage controller named '{}'", a.name));
                cx.com_error(&e, &Site::machine("GetStorageControllerByName(Bstr(pszCtl).raw(), ctl.asOutParam())", SFILE, 800));
                return Err(Exit::FAILURE);
            };
            if let Some(t) = md.controller {
                c.kind = ctl_type(t);
            }
            if let Some(p) = md.port_count {
                c.port_count = p;
            }
            if let Some(h) = md.host_io_cache {
                c.use_host_io_cache = h;
            }
            if let Some(b) = md.bootable {
                c.bootable = b;
            }
            if let Some(n) = &md.rename {
                c.name = n.clone();
            }
        }
    }
    let r = cx.sync(&mut vm);
    cx.check(r, Site::machine("SaveSettings()", SFILE, 900))
}

pub fn storageattach(cx: &mut Cx, a: &ct::StorageAttach) -> Res {
    let mut vm = cx.vm(&a.vm, Site::find_machine("VBoxManageStorageController.cpp", 330))?;
    let site = Site::new("SessionMachine", "IMachine", "AttachDevice(Bstr(pszCtl).raw(), port, device, DeviceType_HardDisk, pMedium2Mount)", SFILE, 400);
    let Some(ci) = vm.m.hardware.storage_controllers.iter().position(|c| c.name == a.controller) else {
        let e = not_found(format!("Could not find a storage controller named '{}'", a.controller));
        cx.com_error(&e, &Site::machine("GetStorageControllerByName(Bstr(pszCtl).raw(), storageCtl.asOutParam())", SFILE, 380));
        return Err(Exit::FAILURE);
    };
    let port = a.port.unwrap_or(0);
    let device = a.device.unwrap_or(0);
    let existing = vm.m.hardware.storage_controllers[ci].attachment(port, device).cloned();
    let running = vm.is_running();
    let r: VResult<()> = (|| {
        let kind = match a.device_type {
            Some(ct::AttachDeviceType::HardDisk) => Some(DeviceType::HardDisk),
            Some(ct::AttachDeviceType::Dvd) => Some(DeviceType::Dvd),
            Some(ct::AttachDeviceType::Floppy) => Some(DeviceType::Floppy),
            None => existing.as_ref().map(|e| e.kind),
        };
        match &a.medium {
            Some(ct::MediumSpec::None) => {
                if running && existing.as_ref().is_some_and(|e| e.kind != DeviceType::Dvd) {
                    return Err(vm_state("Cannot detach a hard disk from a running machine"));
                }
                vm.m.hardware.storage_controllers[ci].attachments.retain(|x| !(x.port == port && x.device == device));
            }
            Some(ct::MediumSpec::EmptyDrive) => {
                let k = kind.unwrap_or(DeviceType::Dvd);
                if k == DeviceType::HardDisk {
                    return Err(invalid_arg("Cannot have an empty hard disk drive"));
                }
                attach(&mut vm.m, &a.controller, port, device, k, None);
            }
            Some(ct::MediumSpec::Additions) => return Err(not_supported("There is no Guest Additions image: Linux guests use the engine's agent, and `oxy tools install` puts the tools for Windows in the drive")),
            Some(ct::MediumSpec::Iscsi) => return Err(not_supported("iSCSI disks are not available with the oxy engine")),
            Some(ct::MediumSpec::HostDrive(_)) => return Err(not_supported("host drive passthrough is not available with the oxy engine")),
            Some(ct::MediumSpec::File(f)) => {
                let Some(k) = kind else { return Err(invalid_arg("Argument --type must be specified")) };
                if running && k == DeviceType::HardDisk {
                    return Err(vm_state("Cannot attach a hard disk to a running machine"));
                }
                let u = open_medium(cx, f, k)?;
                if let Some(t) = a.medium_type {
                    let mut med = cx.store.medium(&u).unwrap_or_default();
                    med.kind = match t {
                        ct::MediumType::Normal => MediumType::Normal,
                        ct::MediumType::Immutable => MediumType::Immutable,
                        ct::MediumType::Writethrough => MediumType::Writethrough,
                        ct::MediumType::Shareable => MediumType::Shareable,
                        ct::MediumType::Readonly => MediumType::Readonly,
                        ct::MediumType::MultiAttach => MediumType::MultiAttach,
                    };
                    replace_medium(cx, med);
                    cx.store.save_global()?;
                }
                let others = cx.store.users_of(&u);
                if k == DeviceType::HardDisk && others.iter().any(|(_, id)| *id != vm.m.uuid) {
                    let med = cx.store.medium(&u).unwrap_or_default();
                    if !matches!(med.kind, MediumType::Shareable | MediumType::MultiAttach | MediumType::Immutable | MediumType::Readonly) {
                        return Err(VError::new(ResultCode::ObjectInUse, format!("Medium '{}' is already attached to another machine", med.location)));
                    }
                }
                attach(&mut vm.m, &a.controller, port, device, k, Some(u));
            }
            None => {
                if existing.is_none() {
                    return Err(invalid_arg("No medium given and no device at that port"));
                }
            }
        }
        if let Some(at) = vm.m.hardware.storage_controllers[ci].attachments.iter_mut().find(|x| x.port == port && x.device == device) {
            if let Some(v) = a.non_rotational {
                at.non_rotational = v;
            }
            if let Some(v) = a.discard {
                at.discard = v;
            }
            if let Some(v) = a.passthrough {
                at.passthrough = v;
            }
            if let Some(v) = a.temp_eject {
                at.temp_eject = v;
            }
            if let Some(v) = a.hot_pluggable {
                at.hot_pluggable = v;
            }
            match &a.bandwidth_group {
                Some(ct::BandwidthGroupRef::None) => at.bandwidth_group.clear(),
                Some(ct::BandwidthGroupRef::Name(n)) => at.bandwidth_group = n.clone(),
                None => {}
            }
        }
        Ok(())
    })();
    cx.check(r, site.clone())?;
    let r = cx.sync(&mut vm);
    cx.check(r, site)
}
