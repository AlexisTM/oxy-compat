// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `modifynvram` and what `IUefiVariableStore` does, on the engine's UEFI
//! variable store of a stopped machine.
//!
//! Single variables go to `oxy uefi ls|get|set|rm`. Secure boot keys the user
//! enrolls are kept beside the settings file (`<name>.uefi-keys.json`) and
//! made into a store template (`<name>.uefi-vars.fd`, the machine's
//! `boot.uefi_vars`), from which the engine makes the machine's store; a machine
//! that has a store gets them written into it (`oxy uefi enroll`).

use std::path::{Path, PathBuf};

use serde_json::Value;
use vbox_manage::cmd::net::{ModifyNvram, ModifyNvramSub};
use vbox_model::Uuid;

use crate::api::*;
use crate::store::parse_uuid;
use crate::*;

const FILE: &str = "VBoxManageNvram.cpp";
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const IMAGE_SECURITY: &str = "d719b2cb-3d3a-4596-a3bc-dad00e67656f";
const SECURE_BOOT_ENABLE: &str = "f0a30bc7-af08-4556-99c4-001009c93a44";
/// The shim's own variables.
const SHIM: &str = "605dab50-e046-4300-abb6-3dd810dd8b23";
const CERT_X509: &str = "a5c059a1-94e4-4aa7-87b5-ab155c2bf072";
const CERT_SHA256: &str = "c1c41626-504c-4092-aca9-41f936934328";
/// The largest file `modifynvram` reads.
const MAX_FILE: u64 = 32 << 10;

pub const NON_VOLATILE: u32 = 1;
pub const BOOT_SERVICE: u32 = 2;
pub const RUNTIME: u32 = 4;
const AUTHENTICATED: u32 = 0x10 | 0x20;

#[derive(Debug, Clone, PartialEq)]
pub struct UefiVar {
    pub name: String,
    pub owner: String,
    /// The UEFI specification's attribute bits.
    pub attributes: u32,
}

impl UefiVar {
    fn is(&self, name: &str, owner: &str) -> bool {
        self.name == name && self.owner == owner
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Database {
    Kek,
    Db,
    Dbx,
    Mok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureKind {
    X509,
    Sha256,
}

/// Secure boot keys enrolled through this tool; signature lists as UEFI lays them out.
#[derive(Debug, Clone, Default, PartialEq)]
struct Keys {
    /// The platform key: owner and DER certificate.
    pk: Option<(String, Vec<u8>)>,
    /// Asked for the vendor's platform key, for which the engine build's own stands in.
    default_pk: bool,
    microsoft: bool,
    kek: Vec<u8>,
    db: Vec<u8>,
    dbx: Vec<u8>,
}

fn keys_path(settings: &Path) -> PathBuf {
    settings.with_extension("uefi-keys.json")
}

pub fn template_path(settings: &Path) -> PathBuf {
    settings.with_extension("uefi-vars.fd")
}

/// The files a machine's enrolled keys live in, next to its settings file.
pub fn key_files(settings: &Path) -> [PathBuf; 2] {
    [keys_path(settings), template_path(settings)]
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    s.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

fn write_file(p: &Path, b: &[u8]) -> VResult<()> {
    std::fs::write(p, b).map_err(|e| file_error(format!("{}: {e}", p.display())))
}

impl Keys {
    fn load(settings: &Path) -> VResult<Keys> {
        let p = keys_path(settings);
        let t = match std::fs::read(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Keys::default()),
            Err(e) => return Err(file_error(format!("{}: {e}", p.display()))),
        };
        let bad = || file_error(format!("{}: not a file of secure boot keys", p.display()));
        let v: Value = serde_json::from_slice(&t).map_err(|_| bad())?;
        let bytes = |k: &str| v.get(k).and_then(Value::as_str).map_or(Some(Vec::new()), unhex).ok_or_else(bad);
        let flag = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let cert = bytes("pk")?;
        let owner = v.get("pk_owner").and_then(Value::as_str).unwrap_or_default().to_string();
        Ok(Keys {
            pk: (!cert.is_empty()).then_some((owner, cert)),
            default_pk: flag("default_pk"),
            microsoft: flag("microsoft"),
            kek: bytes("kek")?,
            db: bytes("db")?,
            dbx: bytes("dbx")?,
        })
    }

    fn save(&self, settings: &Path) -> VResult<()> {
        let v = serde_json::json!({
            "pk": self.pk.as_ref().map(|p| hex(&p.1)).unwrap_or_default(),
            "pk_owner": self.pk.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
            "default_pk": self.default_pk,
            "microsoft": self.microsoft,
            "kek": hex(&self.kek),
            "db": hex(&self.db),
            "dbx": hex(&self.dbx),
        });
        write_file(&keys_path(settings), v.to_string().as_bytes())
    }

    /// Whether anything differs from the engine's own secure boot store.
    fn own(&self) -> bool {
        self.pk.is_some() || !(self.kek.is_empty() && self.db.is_empty() && self.dbx.is_empty())
    }

    fn has_pk(&self) -> bool {
        self.pk.is_some() || self.default_pk
    }

    fn list(&mut self, d: Database) -> Option<&mut Vec<u8>> {
        match d {
            Database::Kek => Some(&mut self.kek),
            Database::Db => Some(&mut self.db),
            Database::Dbx => Some(&mut self.dbx),
            Database::Mok => None,
        }
    }
}

/// A GUID as UEFI stores it: the first three fields little endian.
fn guid(s: &str) -> VResult<[u8; 16]> {
    let u = owner_uuid(s)?;
    let mut b = [0u8; 16];
    for (i, c) in u.replace('-', "").as_bytes().chunks(2).enumerate() {
        b[i] = u8::from_str_radix(std::str::from_utf8(c).unwrap_or_default(), 16).map_err(|e| invalid_arg(e.to_string()))?;
    }
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    Ok(b)
}

fn owner_uuid(s: &str) -> VResult<String> {
    parse_uuid(s).map(|u| u.to_string().to_ascii_lowercase()).ok_or_else(|| invalid_arg(format!("Invalid UUID '{s}'")))
}

/// One entry as an `EFI_SIGNATURE_LIST`.
fn signature_list(kind: SignatureKind, owner: &str, item: &[u8]) -> VResult<Vec<u8>> {
    let kind = match kind {
        SignatureKind::X509 if !is_der(item) => return Err(invalid_arg("The certificate is not in DER format")),
        SignatureKind::Sha256 if item.len() != 32 => return Err(invalid_arg(format!("A SHA-256 signature has 32 bytes, not {}", item.len()))),
        SignatureKind::X509 => CERT_X509,
        SignatureKind::Sha256 => CERT_SHA256,
    };
    let size = 16 + item.len() as u32;
    let mut v = guid(kind)?.to_vec();
    for n in [28 + size, 0, size] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(&guid(owner)?);
    v.extend_from_slice(item);
    Ok(v)
}

fn is_der(b: &[u8]) -> bool {
    match b {
        [0x30, 0x82, h, l, ..] => 4 + usize::from(*h) * 256 + usize::from(*l) == b.len(),
        [0x30, 0x81, l, ..] => 3 + usize::from(*l) == b.len(),
        _ => false,
    }
}

fn contains(list: &[u8], entry: &[u8]) -> bool {
    list.windows(entry.len()).any(|w| w == entry)
}

/// Files handed to and taken from `oxy`, removed when done.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> VResult<Scratch> {
        use std::os::unix::fs::DirBuilderExt;
        let d = std::env::temp_dir().join(format!("vbox-nvram-{}", Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&d).map_err(|e| file_error(format!("{}: {e}", d.display())))?;
        Ok(Scratch(d))
    }

    fn file(&self, name: &str, b: &[u8]) -> VResult<String> {
        let p = self.0.join(name);
        write_file(&p, b)?;
        Ok(p.display().to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check(vm: &Vm) -> VResult<()> {
    if !vm.m.hardware.firmware.kind.is_efi() {
        return Err(VError::new(ResultCode::ObjectNotFound, "The UEFI variable store is not available: the machine does not use EFI firmware"));
    }
    if vm.is_running() || vm.state() == "saved" {
        return Err(vm_state(format!("The machine is not mutable (state is {})", vm.vbox_state().as_str())));
    }
    Ok(())
}

/// `oxy uefi VERB MACHINE ARGS`, with the machine's password when its state is sealed.
fn uefi(cx: &Cx, vm: &Vm, verb: &str, args: &[&str]) -> VResult<Value> {
    let eng = vm.engine_ref().ok_or_else(|| VError::new(ResultCode::InvalidObjectState, "The machine is not registered"))?;
    let mut a = vec!["uefi", verb, eng];
    a.extend(args);
    let sealed = vm.engine.as_ref().and_then(|e| e.get("sealed")).and_then(Value::as_bool).unwrap_or(false);
    match cx.store.passwords.get(&vm.m.encryption.key_id).filter(|_| sealed) {
        Some(pw) => crate::encrypt::with_password_file(pw, |f| {
            let with: Vec<&str> = a.iter().copied().chain(["--password-file", f]).collect();
            Ok(cx.oxy.run(&with)?)
        }),
        None => Ok(cx.oxy.run(&a)?),
    }
}

pub fn list_vars(cx: &Cx, vm: &Vm) -> VResult<Vec<UefiVar>> {
    check(vm)?;
    let v = uefi(cx, vm, "ls", &[])?;
    let s = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|x| UefiVar { name: s(x, "name"), owner: s(x, "vendor"), attributes: x.get("attribute_bits").and_then(Value::as_u64).unwrap_or(0) as u32 })
        .collect())
}

/// The first variable with this name, as VirtualBox looks one up.
fn by_name(cx: &Cx, vm: &Vm, name: &str) -> VResult<UefiVar> {
    list_vars(cx, vm)?.into_iter().find(|v| v.name == name).ok_or_else(|| not_found(format!("The UEFI variable '{name}' could not be found")))
}

fn data_of(cx: &Cx, vm: &Vm, v: &UefiVar) -> VResult<Vec<u8>> {
    let o = uefi(cx, vm, "get", &[&v.name, "--vendor", &v.owner])?;
    o.get("hex").and_then(Value::as_str).and_then(unhex).ok_or_else(|| VError::new(ResultCode::Fail, "oxy returned no variable data"))
}

pub fn query_var(cx: &Cx, vm: &Vm, name: &str) -> VResult<(UefiVar, Vec<u8>)> {
    let v = by_name(cx, vm, name)?;
    let d = data_of(cx, vm, &v)?;
    Ok((v, d))
}

fn put(cx: &Cx, vm: &Vm, v: &UefiVar, data: &[u8]) -> VResult<()> {
    let s = Scratch::new()?;
    let f = s.file("data", data)?;
    let mut a = vec![v.name.as_str(), "--vendor", &v.owner, "--file", &f];
    if v.attributes & RUNTIME == 0 {
        a.push("--boot-only");
    }
    uefi(cx, vm, "set", &a).map(drop)
}

pub fn change_var(cx: &Cx, vm: &Vm, name: &str, data: &[u8]) -> VResult<()> {
    let v = by_name(cx, vm, name)?;
    put(cx, vm, &v, data)
}

pub fn add_var(cx: &Cx, vm: &Vm, name: &str, owner: &str, attributes: u32, data: &[u8]) -> VResult<()> {
    check(vm)?;
    if attributes & !(NON_VOLATILE | BOOT_SERVICE | RUNTIME) != 0 {
        return Err(not_supported("The oxy engine writes variables with the attributes NonVolatile, BootServiceAccess and RuntimeAccess only"));
    }
    if attributes & NON_VOLATILE == 0 || attributes & BOOT_SERVICE == 0 {
        return Err(invalid_arg("A variable in the store needs the attributes NonVolatile and BootServiceAccess"));
    }
    put(cx, vm, &UefiVar { name: name.into(), owner: owner_uuid(owner)?, attributes }, data)
}

pub fn delete_var(cx: &Cx, vm: &Vm, name: &str, owner: &str) -> VResult<()> {
    check(vm)?;
    uefi(cx, vm, "rm", &[name, "--vendor", &owner_uuid(owner)?]).map(drop)
}

/// Turns `boot.secure` off in the engine for a change of keys; the caller pushes the machine after it.
fn unlock_keys(cx: &Cx, vm: &Vm) -> VResult<()> {
    if vm.m.hardware.firmware.secure_boot && let Some(e) = vm.engine_ref() {
        cx.oxy.set(e, &["boot.secure=false".into()])?;
    }
    Ok(())
}

/// `inituefivarstore`: no variables, no keys, secure boot off.
pub fn init_store(cx: &mut Cx, vm: &mut Vm) -> VResult<()> {
    check(vm)?;
    for f in key_files(&vm.path) {
        let _ = std::fs::remove_file(f);
    }
    vm.m.hardware.firmware.secure_boot = false;
    cx.sync(vm)?;
    for v in list_vars(cx, vm)? {
        uefi(cx, vm, "rm", &[&v.name, "--vendor", &v.owner])?;
    }
    Ok(())
}

/// Whether the machine has a variable store of its own, which no template changes any more.
fn has_store(cx: &Cx, vm: &Vm) -> VResult<bool> {
    let Some(e) = vm.engine_ref() else { return Ok(false) };
    Ok(cx.oxy.show(e)?.get("uefi_store").and_then(Value::as_bool).unwrap_or(false))
}

/// The options of `oxy uefi template` and `enroll` for the user's keys, and the files behind them.
fn key_options(k: &Keys) -> VResult<(Scratch, Vec<String>)> {
    let s = Scratch::new()?;
    let mut a = Vec::new();
    if let Some((owner, cert)) = &k.pk {
        a.extend(["--pk".into(), s.file("pk", cert)?, "--owner".into(), owner.clone()]);
    }
    for (n, own) in [("kek", &k.kek), ("db", &k.db), ("dbx", &k.dbx)] {
        if !own.is_empty() {
            a.extend([format!("--{n}"), s.file(n, own)?]);
        }
    }
    if k.microsoft && !(k.kek.is_empty() && k.db.is_empty()) {
        a.push("--keep-engine-keys".into());
    }
    Ok((s, a))
}

/// Makes the store template from `k`, or removes it when the engine's own store has the same keys.
/// Returns which of the engine's keys stay although nobody asked for them.
fn make_template(cx: &Cx, settings: &Path, k: &Keys) -> VResult<Vec<String>> {
    let out = template_path(settings);
    if !k.own() || !k.has_pk() {
        let _ = std::fs::remove_file(&out);
        return Ok(Vec::new());
    }
    let (_s, keys) = key_options(k)?;
    let tmp = settings.with_extension(format!("uefi-vars.{}", Uuid::new_v4().simple())).display().to_string();
    let a: Vec<&str> = ["uefi", "template", &tmp].into_iter().chain(keys.iter().map(String::as_str)).collect();
    let v = cx.oxy.run(&a)?;
    std::fs::rename(&tmp, &out).map_err(|e| file_error(format!("{}: {e}", out.display())))?;
    let kept = v.get("engine_keys").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|n| *n != "PK").map(str::to_string);
    Ok(if k.microsoft { Vec::new() } else { kept.collect() })
}

/// Enrolls what `change` makes of the machine's keys.
fn enroll(cx: &mut Cx, vm: &mut Vm, change: impl FnOnce(&mut Keys) -> VResult<()>) -> VResult<()> {
    check(vm)?;
    let old = Keys::load(&vm.path)?;
    let mut k = old.clone();
    change(&mut k)?;
    let kept = make_template(cx, &vm.path, &k)?;
    k.save(&vm.path)?;
    if !kept.is_empty() {
        cx.warning(format!("No {} of your own is enrolled: the engine's, with Microsoft's certificates, stays", kept.join(" and ")));
    }
    let r = write_into_store(cx, vm, &old, &k);
    cx.push(vm)?;
    r
}

/// The keys that changed, into the store the machine has. One without a platform key waits
/// for it, as the engine would put its own there.
fn write_into_store(cx: &Cx, vm: &Vm, old: &Keys, k: &Keys) -> VResult<()> {
    if !has_store(cx, vm)? {
        return Ok(());
    }
    if !list_vars(cx, vm)?.iter().any(|v| v.is("PK", GLOBAL)) {
        return if k.own() && k.has_pk() { enroll_into_store(cx, vm, k) } else { Ok(()) };
    }
    if old.pk.is_some() && k.pk.is_none() {
        engine_platform_key(cx, vm)?;
    }
    let ms = k.microsoft != old.microsoft;
    let list = |new: &Vec<u8>, before: &Vec<u8>, again: bool| if again || new != before { new.clone() } else { Vec::new() };
    let new = Keys {
        pk: k.pk.clone().filter(|_| k.pk != old.pk),
        kek: list(&k.kek, &old.kek, ms),
        db: list(&k.db, &old.db, ms),
        dbx: list(&k.dbx, &old.dbx, false),
        ..k.clone()
    };
    if new.own() { enroll_into_store(cx, vm, &new) } else { Ok(()) }
}

fn enroll_into_store(cx: &Cx, vm: &Vm, k: &Keys) -> VResult<()> {
    let (_s, a) = key_options(k)?;
    uefi(cx, vm, "enroll", &a.iter().map(String::as_str).collect::<Vec<_>>()).map(drop)
}

/// The engine's platform key back in place of the user's; the lists stay as the store has them.
fn engine_platform_key(cx: &Cx, vm: &Vm) -> VResult<()> {
    let vars = list_vars(cx, vm)?;
    let of = |n: &str, owner: &str| vars.iter().find(|v| v.is(n, owner)).map_or(Ok(Vec::new()), |v| data_of(cx, vm, v));
    let lists = Keys { kek: of("KEK", GLOBAL)?, db: of("db", IMAGE_SECURITY)?, dbx: of("dbx", IMAGE_SECURITY)?, ..Keys::default() };
    uefi(cx, vm, "enroll", &[])?;
    if lists.own() { enroll_into_store(cx, vm, &lists) } else { Ok(()) }
}

pub fn enroll_microsoft(cx: &mut Cx, vm: &mut Vm) -> VResult<()> {
    enroll(cx, vm, |k| {
        k.microsoft = true;
        Ok(())
    })
}

/// The vendor's platform key is not the engine's to hand out: the engine build's own takes its place.
pub fn enroll_default_pk(cx: &mut Cx, vm: &mut Vm) -> VResult<()> {
    enroll(cx, vm, |k| {
        k.pk = None;
        k.default_pk = true;
        Ok(())
    })
}

pub fn enroll_pk(cx: &mut Cx, vm: &mut Vm, cert: &[u8], owner: &str) -> VResult<()> {
    let owner = owner_uuid(owner)?;
    if !is_der(cert) {
        return Err(invalid_arg("The platform key is not a certificate in DER format"));
    }
    enroll(cx, vm, |k| {
        k.pk = Some((owner, cert.to_vec()));
        Ok(())
    })
}

pub fn add_signature(cx: &mut Cx, vm: &mut Vm, to: Database, item: &[u8], owner: &str, kind: SignatureKind) -> VResult<()> {
    check(vm)?;
    let entry = signature_list(kind, owner, item)?;
    if to != Database::Mok {
        return enroll(cx, vm, |k| {
            if let Some(l) = k.list(to)
                && !contains(l, &entry)
            {
                l.extend_from_slice(&entry);
            }
            Ok(())
        });
    }
    let vars = list_vars(cx, vm)?;
    if vm.m.hardware.firmware.secure_boot && !vars.iter().any(|v| v.is("PK", GLOBAL)) {
        // The engine would make the store again at the next start, without this key.
        enroll_into_store(cx, vm, &Keys::load(&vm.path)?)?;
    }
    let list = UefiVar { name: "MokList".into(), owner: SHIM.into(), attributes: NON_VOLATILE | BOOT_SERVICE };
    let mut data = match vars.iter().find(|v| v.is(&list.name, SHIM)) {
        Some(v) => data_of(cx, vm, v)?,
        None => Vec::new(),
    };
    if !contains(&data, &entry) {
        data.extend_from_slice(&entry);
        put(cx, vm, &list, &data)?;
    }
    Ok(())
}

pub fn set_secure_boot(cx: &mut Cx, vm: &mut Vm, on: bool) -> VResult<()> {
    check(vm)?;
    if on {
        let k = Keys::load(&vm.path)?;
        if k.own() && !k.has_pk() {
            return Err(VError::new(ResultCode::InvalidObjectState, "Secure boot is not available, because no platform key (PK) is enrolled"));
        }
        let vars = list_vars(cx, vm)?;
        if vars.iter().any(|v| v.is("PK", GLOBAL)) {
            if let Some(v) = vars.iter().find(|v| v.is("SecureBootEnable", SECURE_BOOT_ENABLE))
                && data_of(cx, vm, v)? != [1]
            {
                unlock_keys(cx, vm)?;
                put(cx, vm, v, &[1])?;
            }
        } else if has_store(cx, vm)? {
            enroll_into_store(cx, vm, &k)?;
        }
    }
    vm.m.hardware.firmware.secure_boot = on;
    cx.sync(vm)
}

/// The secure boot keys of `from`, into the store of `vm` when it has others.
fn copy_keys(cx: &Cx, from: &Vm, vars: &[UefiVar], vm: &Vm, theirs: &[UefiVar]) -> VResult<()> {
    let of = |vm: &Vm, vars: &[UefiVar], n: &str, owner: &str| vars.iter().find(|v| v.is(n, owner)).map_or(Ok(Vec::new()), |v| data_of(cx, vm, v));
    let all = |vm: &Vm, vars: &[UefiVar]| [("PK", GLOBAL), ("KEK", GLOBAL), ("db", IMAGE_SECURITY), ("dbx", IMAGE_SECURITY)].iter().map(|(n, o)| of(vm, vars, n, o)).collect::<VResult<Vec<_>>>();
    let keys = all(from, vars)?;
    if keys == all(vm, theirs)? {
        return Ok(());
    }
    let [pk, kek, db, dbx] = <[Vec<u8>; 4]>::try_from(keys).unwrap_or_default();
    // The certificate stands behind the list's header and its owner.
    let pk = pk.get(28..44).and_then(|o| o.try_into().ok()).map(|o: [u8; 16]| (Uuid::from_bytes_le(o).to_string(), pk[44..].to_vec()));
    enroll_into_store(cx, vm, &Keys { pk, kek, db, dbx, ..Keys::default() })
}

/// A clone starts with the variables and keys of its source. `vm` is the new machine.
pub fn copy_store(cx: &mut Cx, from: &Vm, vm: &mut Vm) -> VResult<()> {
    if !from.m.hardware.firmware.kind.is_efi() || check(from).is_err() {
        return Ok(());
    }
    let vars = list_vars(cx, from)?;
    let theirs = list_vars(cx, vm)?;
    if vars.iter().any(|v| v.is("PK", GLOBAL)) {
        copy_keys(cx, from, &vars, vm, &theirs)?;
    }
    for v in vars.iter().filter(|v| v.attributes & NON_VOLATILE != 0) {
        let there = theirs.iter().any(|t| t.is(&v.name, &v.owner));
        // Without its attributes a key would not be one the firmware updates.
        if v.attributes & AUTHENTICATED != 0 && !there {
            continue;
        }
        let d = data_of(cx, from, v)?;
        if there && data_of(cx, vm, v)? == d {
            continue;
        }
        if v.owner == IMAGE_SECURITY || v.is("PK", GLOBAL) || v.is("KEK", GLOBAL) || v.owner == SECURE_BOOT_ENABLE {
            unlock_keys(cx, vm)?;
        }
        put(cx, vm, v, &d)?;
    }
    cx.push(vm)
}

fn read_key(name: &str) -> VResult<Vec<u8>> {
    let p = crate::store::abs(name);
    let len = std::fs::metadata(&p).map_err(|e| file_error(format!("Cannot open file \"{name}\": {e}")))?.len();
    if len > MAX_FILE {
        return Err(file_error(format!("File \"{name}\" is bigger than 32KByte")));
    }
    std::fs::read(&p).map_err(|e| file_error(format!("Cannot read contents of file \"{name}\": {e}")))
}

/// The dump `queryvar` prints: 16 bytes a line behind an address and offset, then the printable characters.
fn hexdump(data: &[u8]) -> String {
    let mut o = String::new();
    for (n, l) in data.chunks(16).enumerate() {
        o.push_str(&format!("{:016x}/{:04x}:", 0, n * 16));
        for i in 0..16 {
            match l.get(i) {
                Some(b) => o.push_str(&format!("{}{b:02x}", if i == 8 { '-' } else { ' ' })),
                None => o.push_str("   "),
            }
        }
        o.push(' ');
        o.extend(l.iter().map(|b| if (32..127).contains(b) { *b as char } else { '.' }));
        o.push('\n');
    }
    o
}

pub fn modifynvram(cx: &mut Cx, a: &ModifyNvram) -> Res {
    let mut vm = cx.vm(&a.vm, Site::find_machine(FILE, 140))?;
    let site = Site::new("UefiVariableStore", "IUefiVariableStore", "modifynvram", FILE, 160);
    use ModifyNvramSub::*;
    let r = match &a.sub {
        InitUefiVarStore => init_store(cx, &mut vm),
        EnrollMsSignatures => enroll_microsoft(cx, &mut vm),
        EnrollOrclPk => enroll_default_pk(cx, &mut vm),
        SecureBoot { enable } => set_secure_boot(cx, &mut vm, *enable),
        EnrollPk { platform_key, owner_uuid } => read_key(platform_key).and_then(|k| enroll_pk(cx, &mut vm, &k, owner_uuid)),
        EnrollMok { mok, owner_uuid } => read_key(mok).and_then(|k| add_signature(cx, &mut vm, Database::Mok, &k, owner_uuid, SignatureKind::X509)),
        ListVars => list_vars(cx, &vm).map(|l| {
            let t: String = l.iter().map(|v| format!("{:<32} {{{}}}\n", v.name, v.owner)).collect();
            cx.out(t);
        }),
        QueryVar { name, filename } => query_var(cx, &vm, name).and_then(|(_, d)| match filename {
            Some(f) => write_file(&crate::store::abs(f), &d),
            None => {
                cx.out(hexdump(&d));
                Ok(())
            }
        }),
        DeleteVar { name, owner_uuid } => delete_var(cx, &vm, name, owner_uuid),
        ChangeVar { name, filename } => read_key(filename).and_then(|d| change_var(cx, &vm, name, &d)),
    };
    cx.check(r, site)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_lists_have_the_uefi_layout() {
        let mut cert = vec![0x30, 0x82, 1, 0];
        cert.resize(260, 7);
        let l = signature_list(SignatureKind::X509, "{6b1c5e2a-0102-4304-8506-000000000001}", &cert).unwrap();
        assert_eq!(l.len(), 28 + 16 + 260);
        assert_eq!(l[..4], [0xa1, 0x59, 0xc0, 0xa5]);
        assert_eq!((l[16..20].to_vec(), l[24..28].to_vec()), (304u32.to_le_bytes().to_vec(), 276u32.to_le_bytes().to_vec()));
        assert_eq!(l[28..36], [0x2a, 0x5e, 0x1c, 0x6b, 0x02, 0x01, 0x04, 0x43]);
        assert!(signature_list(SignatureKind::X509, GLOBAL, &cert[1..]).is_err());
        assert!(signature_list(SignatureKind::Sha256, GLOBAL, &[0; 31]).is_err());
        assert!(signature_list(SignatureKind::Sha256, "nope", &[0; 32]).is_err());
    }

    #[test]
    fn keys_survive_the_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.b.vbox");
        assert_eq!(Keys::load(&p).unwrap(), Keys::default());
        let k = Keys { pk: Some((GLOBAL.into(), vec![1, 2])), default_pk: false, microsoft: true, kek: vec![3], db: vec![], dbx: vec![0xff] };
        k.save(&p).unwrap();
        assert!(d.path().join("a.b.uefi-keys.json").exists());
        assert_eq!(Keys::load(&p).unwrap(), k);
        std::fs::write(keys_path(&p), "x").unwrap();
        assert!(Keys::load(&p).is_err());
    }

    #[test]
    fn the_dump_of_a_variable() {
        let l = hexdump(b"\x05\x00ABCDEFGHIJKLMNO");
        assert_eq!(l.lines().next().unwrap(), "0000000000000000/0000: 05 00 41 42 43 44 45 46-47 48 49 4a 4b 4c 4d 4e ..ABCDEFGHIJKLMN");
        assert_eq!(l.lines().nth(1).unwrap(), format!("0000000000000000/0010: 4f{} O", " ".repeat(45)));
    }
}
