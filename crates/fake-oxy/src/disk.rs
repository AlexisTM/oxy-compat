// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! Disk images of the fake: the head of a VDI or a VMDK descriptor with a line of JSON, and no
//! data. Files of others are raw disks, or text descriptors whose extents are looked at.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{Res, bytes, fail, uuid};

const MARK: &str = "# fake ";

fn write(path: &Path, v: &Value) -> Res<()> {
    let head = match v["format"].as_str() {
        Some("vdi") => {
            let id = |k: &str| {
                let hex: String = v[k].as_str().unwrap_or_default().chars().filter(|c| *c != '-').collect();
                let mut b: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect();
                b.resize(16, 0);
                b[..4].reverse();
                b[4..6].reverse();
                b[6..8].reverse();
                b
            };
            let mut b = vec![0u8; 512];
            b[0x40..0x44].copy_from_slice(&0xbeda_107fu32.to_le_bytes());
            b[0x44..0x48].copy_from_slice(&0x0001_0001u32.to_le_bytes());
            b[0x188..0x198].copy_from_slice(&id("uuid"));
            b[0x1a8..0x1b8].copy_from_slice(&id("parent_uuid"));
            b
        }
        Some("vmdk") => {
            let kind = match v["variant"].as_str() {
                Some("stream") => "streamOptimized",
                Some("fixed") => "monolithicFlat",
                _ => "monolithicSparse",
            };
            let adapter = v["adapter"].as_str().unwrap_or("ide");
            format!("# Disk DescriptorFile\nversion=1\nCID=12345678\nparentCID=ffffffff\ncreateType=\"{kind}\"\nddb.adapterType = \"{adapter}\"\n").into_bytes()
        }
        _ => Vec::new(),
    };
    Ok(std::fs::write(path, [&head[..], format!("{MARK}{v}\n").as_bytes()].concat())?)
}

fn read(path: &Path) -> Res<Value> {
    let Ok(b) = std::fs::read(path) else { return fail("not_found", format!("{} does not exist", path.display())) };
    let mark = MARK.as_bytes();
    if let Some(at) = b.windows(mark.len()).position(|w| w == mark) {
        return Ok(serde_json::from_slice(&b[at + mark.len()..]).expect("an image of the fake"));
    }
    let (mut size, mut files) = (b.len() as u64, Vec::new());
    let vmdk = b.starts_with(b"# Disk DescriptorFile");
    if vmdk {
        size = 0;
        for l in String::from_utf8_lossy(&b).lines().filter(|l| l.starts_with("RW ")) {
            size += l.split(' ').nth(1).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 512;
            files.extend(l.split('"').nth(1).map(str::to_string));
        }
    }
    let kind = if vmdk { "vmdk" } else { "raw" };
    Ok(json!({"format": kind, "variant": "dynamic", "size": size, "uuid": "00000000-0000-0000-0000-000000000000", "files": files}))
}

/// Where the parent is: where the image was told, else its folder and the one above.
fn parent(path: &Path, v: &Value) -> Res<Option<PathBuf>> {
    let Some(id) = v["parent_uuid"].as_str() else { return Ok(None) };
    let is = |p: &Path| p.is_file() && read(p).is_ok_and(|v| v["uuid"] == id);
    let dir = path.canonicalize()?.parent().map(Path::to_path_buf).unwrap_or_default();
    let near = [Some(dir.as_path()), dir.parent()].into_iter().flatten().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()));
    let told = v["parent"].as_str().map(PathBuf::from);
    match told.into_iter().chain(near).find(|p| is(p)) {
        Some(p) => Ok(Some(p)),
        None => fail("storage", format!("the parent of {} cannot be found", path.display())),
    }
}

pub fn sealed(path: &str) -> bool {
    read(Path::new(path)).is_ok_and(|v| v["password"].is_string())
}

fn show(path: &Path) -> Res<Value> {
    let v = read(path)?;
    let mut layers = Vec::new();
    let mut at = Some((path.to_path_buf(), v.clone()));
    while let Some((p, l)) = at {
        let up = parent(&p, &l)?;
        layers.insert(0, json!({"path": p, "format": l["format"], "variant": l["variant"], "size": l["size"], "differencing": up.is_some(), "uuid": l["uuid"]}));
        at = up.map(|u| read(&u).map(|v| (u, v))).transpose()?;
    }
    let sealed = v["password"].is_string();
    Ok(json!({"path": path, "format": v["format"], "size": v["size"], "allocated": 8192, "layers": layers, "encrypted": sealed,
        "cipher": if sealed { json!("AES-XTS256-PLAIN64") } else { Value::Null }, "guest_kind": null}))
}

type Flag<'a> = &'a dyn Fn(&str) -> Option<&'a str>;

pub fn run<'a>(w: &'a [String], get: Flag<'a>, has: &dyn Fn(&str) -> bool, of: &dyn Fn(&str, &str) -> Option<PathBuf>) -> Res<Value> {
    let word = |i: usize| w.get(i).map_or_else(|| fail("usage", "missing FILE"), |x| Ok(x.as_str()));
    let index = match w[0].as_str() {
        "show" | "compact" | "encrypt" | "decrypt" | "passwd" | "check-password" => w.get(2),
        "resize" => w.get(3),
        _ => None,
    };
    let file = match index {
        Some(n) => match of(word(1)?, n) {
            Some(f) => f,
            None => return fail("not_found", format!("no disk {n}")),
        },
        None => PathBuf::from(word(1)?),
    };
    let password = |flag: &str| get(flag).map(std::fs::read_to_string).transpose().map(|p| p.map(|p| p.trim_end().to_string()));
    let format = |p: &Path| get("--format").map_or_else(|| p.extension().unwrap_or_default().to_string_lossy().into_owned(), str::to_string);
    let variant = get("--variant").unwrap_or(if has("--fixed") { "fixed" } else { "dynamic" });
    match w[0].as_str() {
        "show" => {}
        "create" | "convert" => {
            let from = (w[0] == "convert").then(|| read(&file)).transpose()?;
            let to = if from.is_some() { PathBuf::from(word(2)?) } else { file.clone() };
            if to.exists() {
                return fail("exists", format!("{} exists", to.display()));
            }
            if let Some(v) = from.as_ref().filter(|_| has("--own-folder")) {
                let dir = file.canonicalize()?.parent().map(Path::to_path_buf).unwrap_or_default();
                let out = v["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|f| dir.join(f)).find(|f| f.canonicalize().is_ok_and(|f| !f.starts_with(&dir)));
                if v["parent_uuid"].is_string() || out.is_some() {
                    return fail("storage", format!("{} takes its content from {}; only what is in its own folder was allowed, so nothing was done", file.display(), out.unwrap_or_default().display()));
                }
            }
            let up = get("--backing").map(PathBuf::from);
            let base = up.as_deref().map(read).transpose()?;
            let size = match (&from, &base) {
                (Some(v), _) | (None, Some(v)) => v["size"].clone(),
                _ => word(2)?.to_string().as_str().pipe(bytes).map_or(Value::Null, Value::from),
            };
            let v = json!({"format": format(&to), "variant": variant, "size": size, "uuid": uuid(), "adapter": get("--adapter"),
                "parent": up, "parent_uuid": base.map(|b| b["uuid"].clone())});
            write(&to, &v)?;
            return show(&to);
        }
        "link" => {
            let mut v = read(&file)?;
            let up = PathBuf::from(word(2)?);
            if !v["parent_uuid"].is_string() || read(&up)?["uuid"] != v["parent_uuid"] {
                return fail("conflict", format!("{} is not a layer over {}", file.display(), up.display()));
            }
            v["parent"] = up.canonicalize()?.display().to_string().into();
            write(&file, &v)?;
        }
        "resize" => {
            let mut v = read(&file)?;
            v["size"] = word(2)?.pipe(bytes).map_or(Value::Null, Value::from);
            write(&file, &v)?;
        }
        "compact" | "reset" => {
            read(&file)?;
        }
        "merge" => {
            let up = parent(&file, &read(&file)?)?.unwrap_or_default();
            std::fs::remove_file(&file)?;
            return show(&up);
        }
        "rm" => {
            std::fs::remove_file(&file)?;
            return Ok(json!({}));
        }
        "encrypt" | "decrypt" | "passwd" | "check-password" => {
            let mut v = read(&file)?;
            let given = password("--password-file")?;
            if w[0] != "encrypt" && v["password"].as_str() != given.as_deref() {
                return fail("wrong_password", "the password is wrong");
            }
            match w[0].as_str() {
                "encrypt" => v["password"] = given.into(),
                "decrypt" => v["password"] = Value::Null,
                "passwd" => v["password"] = password("--new-password-file")?.into(),
                _ => {}
            }
            write(&file, &v)?;
        }
        other => return fail("usage", format!("unknown command `{other}` for `oxy disk`")),
    }
    show(&file)
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}

impl Pipe for &str {}
