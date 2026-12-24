// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `encryptvm`: sealed `.vbox` settings, the NVRAM key store, and the
//! machine's hard disks encrypted by the engine with the same password.

use std::path::Path;

use vbox_manage::cmd::vm::{EncryptVm, EncryptVmAction as A};
use vbox_manage::cmd::vm::PasswordSource;
use vbox_settings::crypt;

use crate::api::*;
use crate::{Cx, Res, Site};

const FILE: &str = "src/VBox/Frontends/VBoxManage/VBoxManageEncryption.cpp";

pub fn read_password(p: &PasswordSource) -> VResult<String> {
    match p {
        PasswordSource::Console => {
            let mut s = String::new();
            std::io::stdin().read_line(&mut s).map_err(|e| invalid_arg(e.to_string()))?;
            Ok(s.trim_end_matches(['\n', '\r']).to_string())
        }
        PasswordSource::File(f) => {
            let t = std::fs::read_to_string(crate::store::abs(f)).map_err(|e| file_error(format!("Failed to read the password file '{f}': {e}")))?;
            Ok(t.trim_end_matches(['\n', '\r']).to_string())
        }
    }
}

fn wrong_password() -> VError {
    VError::new(ResultCode::PasswordIncorrect, "The password is incorrect")
}

/// Settings path of a machine by name or UUID, read without opening it.
fn settings_path(cx: &Cx, vm: &str) -> VResult<std::path::PathBuf> {
    if let Some(u) = crate::store::parse_uuid(vm)
        && let Some(p) = cx.store.settings_of(&u)
    {
        return Ok(p);
    }
    for e in &cx.store.cfg().machines {
        let p = std::path::PathBuf::from(&e.settings_file);
        if let Ok(m) = cx.store.load_machine(&p)
            && m.name == vm
        {
            return Ok(p);
        }
        if let Ok(t) = std::fs::read_to_string(&p)
            && let Ok(Some(_)) = vbox_settings::encryption_header(&t)
            && p.file_stem().is_some_and(|s| s.to_string_lossy() == vm)
        {
            return Ok(p);
        }
    }
    Err(not_found(format!("Could not find a registered machine named '{vm}'")))
}

/// Opens an encrypted file's key store with `password` and keeps the
/// password (in memory) under the file's key id so the machine loads.
fn unlock_with(cx: &mut Cx, path: &Path, password: &str) -> VResult<()> {
    let t = std::fs::read_to_string(path).map_err(|e| file_error(format!("{}: {e}", path.display())))?;
    if let Some(h) = vbox_settings::encryption_header(&t)? {
        crypt::unlock_key_store(&h.key_store, password).map_err(|_| wrong_password())?;
        cx.store.passwords.insert(h.key_id, password.to_string());
    }
    Ok(())
}

fn engine_disk_password(cx: &mut Cx, vm: &crate::Vm, old: Option<&str>, new: Option<(&str, &str, &str)>) -> VResult<()> {
    let Some(engine) = vm.engine_ref().map(str::to_string) else { return Ok(()) };
    let v = cx.oxy.show(&engine)?;
    let disks: Vec<(u64, bool)> = v
        .get("disks")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|d| d.get("kind").and_then(serde_json::Value::as_str).is_none_or(|k| k == "disk"))
                .filter_map(|d| Some((d.get("index")?.as_u64()?, d.get("encrypted").and_then(serde_json::Value::as_bool).unwrap_or(false))))
                .collect()
        })
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("vbox-encryptvm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| file_error(e.to_string()))?;
    let write = |name: &str, pw: &str| -> VResult<String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let p = dir.join(name);
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p).map_err(|e| file_error(e.to_string()))?;
        f.write_all(pw.as_bytes()).map_err(|e| file_error(e.to_string()))?;
        Ok(p.display().to_string())
    };
    let r = (|| -> VResult<()> {
        for (idx, enc) in disks {
            let i = idx.to_string();
            match (enc, old, new) {
                (false, _, Some((n, id, cipher))) => {
                    let nf = write("new", n)?;
                    cx.oxy.run(&["disk", "encrypt", &engine, &i, "--password-file", &nf, "--key-id", id, "--cipher", cipher])?;
                }
                (true, Some(o), Some((n, id, _))) => {
                    let (of, nf) = (write("old", o)?, write("new", n)?);
                    cx.oxy.run(&["disk", "passwd", &engine, &i, "--password-file", &of, "--new-password-file", &nf, "--key-id", id])?;
                }
                (true, Some(o), None) => {
                    let of = write("old", o)?;
                    cx.oxy.run(&["disk", "decrypt", &engine, &i, "--password-file", &of])?;
                }
                _ => {}
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

pub fn encryptvm(cx: &mut Cx, a: &EncryptVm) -> Res {
    let site = Site::new("MachineWrap", "IMachine", "ChangeEncryption", FILE, 300);
    let r: VResult<()> = (|| {
        let path = settings_path(cx, &a.vm)?;
        match &a.action {
            A::SetEncryption { new_password, old_password, cipher, new_password_id, force } => {
                let old = old_password.as_ref().map(read_password).transpose()?;
                let new = new_password.as_ref().map(read_password).transpose()?.filter(|p| !p.is_empty());
                if let Some(o) = &old {
                    unlock_with(cx, &path, o)?;
                }
                let m = cx.store.load_machine(&path)?;
                let mut vm = cx.attach_engine(m, path.clone());
                if vm.is_running() {
                    return Err(vm_state(format!("The machine '{}' must be powered off to change its encryption", vm.m.name)));
                }
                if vm.m.encryption.is_encrypted() {
                    let o = old.as_deref().ok_or_else(|| invalid_arg("The machine is encrypted: give its current password with --old-password"))?;
                    crypt::unlock_key_store(&vm.m.encryption.key_store, o).map_err(|_| wrong_password())?;
                } else if old.is_some() && !force {
                    return Err(invalid_arg("The machine is not encrypted"));
                }
                match &new {
                    Some(n) => {
                        let id = new_password_id.clone().filter(|s| !s.is_empty()).ok_or_else(|| invalid_arg("A new password needs --new-password-id"))?;
                        let user_cipher = cipher.clone().unwrap_or_else(|| "AES-256".into());
                        let disk_cipher = if crypt::disk_cipher(&user_cipher).map_err(|e| invalid_arg(e.to_string()))?.contains("128") { "aes-xts-128" } else { "aes-xts-256" };
                        engine_disk_password(cx, &vm, old.as_deref(), Some((n, &id, disk_cipher)))?;
                        let (enc, nvram) = crypt::new_vm_key_stores(&user_cipher, n, &id).map_err(|e| invalid_arg(e.to_string()))?;
                        vm.m.encryption = enc;
                        vm.m.hardware.firmware.nvram_key_id = id.clone();
                        vm.m.hardware.firmware.nvram_key_store = nvram;
                        if vm.m.hardware.firmware.nvram_path.is_empty() {
                            vm.m.hardware.firmware.nvram_path = format!("{}.nvram", vm.m.name);
                        }
                        cx.store.passwords.insert(id.clone(), n.clone());
                        cx.store.save_machine(&vm.m, &path)?;
                        cx.store.add_password(&id, n)?;
                    }
                    None => {
                        engine_disk_password(cx, &vm, old.as_deref(), None)?;
                        vm.m.encryption = Default::default();
                        vm.m.hardware.firmware.nvram_key_id.clear();
                        vm.m.hardware.firmware.nvram_key_store.clear();
                        cx.store.save_machine(&vm.m, &path)?;
                    }
                }
                Ok(())
            }
            A::CheckPassword { password } => {
                let p = read_password(password)?;
                let t = std::fs::read_to_string(&path).map_err(|e| file_error(e.to_string()))?;
                let ks = match vbox_settings::encryption_header(&t)? {
                    Some(h) => h.key_store,
                    None => return Err(VError::new(ResultCode::NotSupported, "The machine is not encrypted")),
                };
                crypt::unlock_key_store(&ks, &p).map_err(|_| wrong_password())?;
                cx.out("The given password is correct\n");
                Ok(())
            }
            A::AddPassword { password, password_id } => {
                let p = read_password(password)?;
                let t = std::fs::read_to_string(&path).map_err(|e| file_error(e.to_string()))?;
                if let Some(h) = vbox_settings::encryption_header(&t)?
                    && h.key_id == *password_id
                {
                    crypt::unlock_key_store(&h.key_store, &p).map_err(|_| wrong_password())?;
                }
                if cx.store.passwords.get(password_id).is_some_and(|x| *x != p) {
                    return Err(VError::new(ResultCode::ObjectInUse, format!("A password with the ID '{password_id}' already exists")));
                }
                cx.store.add_password(password_id, &p)
            }
            A::RemovePassword { password_id } => {
                if !cx.store.remove_password(password_id)? {
                    return Err(not_found(format!("A password with the ID '{password_id}' does not exist")));
                }
                Ok(())
            }
        }
    })();
    if matches!(a.action, A::SetEncryption { .. }) {
        cx.progress_done(r.as_ref().map(|_| ()));
    }
    cx.check(r, site)
}

/// The cipher a machine is encrypted with, as `encryptvm` names it.
pub fn user_cipher(m: &vbox_model::Machine) -> String {
    let c = crypt::cipher_of_key_store(&m.hardware.firmware.nvram_key_store).unwrap_or_default();
    if c.contains("128") { "AES-128".into() } else { "AES-256".into() }
}

/// Runs `f` with the path of a private file holding `password`, removed afterwards.
pub fn with_password_file<T>(password: &str, f: impl FnOnce(&str) -> VResult<T>) -> VResult<T> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let p = std::env::temp_dir().join(format!("vbox-pw-{}-{}", std::process::id(), vbox_model::Uuid::new_v4().simple()));
    let mut fh = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p).map_err(|e| file_error(e.to_string()))?;
    fh.write_all(password.as_bytes()).map_err(|e| file_error(e.to_string()))?;
    drop(fh);
    let r = f(&p.to_string_lossy());
    let _ = std::fs::remove_file(&p);
    r
}
