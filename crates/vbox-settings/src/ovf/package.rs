// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `.ovf` directories and `.ova` archives: reading, manifest checks, extraction.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use super::manifest::{self, Digests, MultiHasher};
use super::{
    Appliance, CertificateStatus, Descriptor, ImportOptions, Manifest, ManifestAlgorithm, ManifestStatus,
    PackageSource, reader,
};
use crate::error::{Error, Result, io_err};

const MAX_DESCRIPTOR: u64 = 64 << 20;

/// A file written by `extract_files`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedFile {
    pub href: String,
    pub path: PathBuf,
    pub size: u64,
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn descriptor_text(bytes: Vec<u8>, name: &str) -> Result<String> {
    let mut s = String::from_utf8(bytes).map_err(|_| Error::Ovf(format!("{name}: descriptor is not UTF-8")))?;
    if s.starts_with('\u{feff}') {
        s.remove(0);
    }
    Ok(s)
}

/// Fill file sizes the descriptor left out from what the package holds.
fn fill_sizes(desc: &mut Descriptor, sizes: &BTreeMap<String, u64>) {
    for f in &mut desc.files {
        if f.size.is_none() {
            f.size = sizes.get(&f.href).copied();
        }
    }
    for d in &mut desc.disks {
        if d.file_size.is_none() {
            d.file_size = d.href.as_ref().and_then(|h| sizes.get(h)).copied();
        }
    }
    for s in &mut desc.systems {
        for r in &mut s.disks {
            if r.file_size.is_none() {
                r.file_size = r.href.as_ref().and_then(|h| sizes.get(h)).copied();
            }
        }
    }
}

fn check_present(desc: &Descriptor, present: &BTreeMap<String, u64>) -> Result<()> {
    for f in &desc.files {
        if !present.contains_key(&f.href) {
            return Err(Error::Ovf(format!(
                "file '{}' referenced by the descriptor is missing from the package",
                f.href
            )));
        }
    }
    Ok(())
}

fn hash_file(path: &Path, algs: &[ManifestAlgorithm]) -> Result<(u64, Digests)> {
    let f = File::open(path).map_err(io_err(path))?;
    let mut r = BufReader::with_capacity(manifest::COPY_BUF, f);
    let mut h = MultiHasher::new(algs);
    let n = manifest::pump(&mut r, &mut h, |_| Ok(())).map_err(io_err(path))?;
    Ok((n, h.finish()))
}

pub(super) fn import_ovf(path: &Path, opts: &ImportOptions) -> Result<Appliance> {
    let bytes = fs::read(path).map_err(io_err(path))?;
    let name = file_name(path);
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut ovf_digests = MultiHasher::all();
    ovf_digests.update(&bytes);
    let ovf_digests = ovf_digests.finish();
    let text = descriptor_text(bytes, &name)?;
    let mut desc = reader::parse(&text, opts)?;

    let mut sizes = BTreeMap::new();
    for f in &desc.files {
        let p = dir.join(&f.href);
        if let Ok(md) = fs::metadata(&p)
            && md.is_file()
        {
            sizes.insert(f.href.clone(), md.len());
        }
    }
    check_present(&desc, &sizes)?;
    fill_sizes(&mut desc, &sizes);

    let mf_name = format!("{}.mf", stem(&name));
    let mf_path = dir.join(&mf_name);
    let manifest = if mf_path.is_file() {
        let text = fs::read_to_string(&mf_path).map_err(io_err(&mf_path))?;
        let m = manifest::parse_manifest(&mf_name, &text)?;
        if opts.verify_manifest {
            let algs = manifest::algorithms(&m);
            let mut computed = BTreeMap::new();
            computed.insert(name.clone(), ovf_digests);
            for e in &m.entries {
                if computed.contains_key(&e.file) {
                    continue;
                }
                reader::check_href(&e.file)?;
                let p = dir.join(&e.file);
                if !p.is_file() {
                    return Err(Error::Ovf(format!("{mf_name}: listed file '{}' is not in the package", e.file)));
                }
                computed.insert(e.file.clone(), hash_file(&p, &algs)?.1);
            }
            let required: Vec<String> = desc.files.iter().map(|f| f.href.clone()).collect();
            manifest::verify(&m, &computed, &name, &required)?;
            ManifestStatus::Verified(m)
        } else {
            ManifestStatus::Unverified(m)
        }
    } else {
        ManifestStatus::Absent
    };
    let cert_name = format!("{}.cert", stem(&name));
    let certificate = if dir.join(&cert_name).is_file() {
        CertificateStatus::NotVerified { name: cert_name }
    } else {
        CertificateStatus::Absent
    };
    Ok(Appliance {
        descriptor: desc,
        descriptor_text: text,
        descriptor_name: name,
        source: PackageSource::Directory(dir),
        manifest,
        certificate,
    })
}

/// Entry name with any leading "./" removed.
fn entry_name<R: Read>(e: &tar::Entry<'_, R>) -> std::io::Result<String> {
    let p = e.path()?;
    let s = p.to_string_lossy();
    Ok(s.trim_start_matches("./").to_string())
}

fn is_regular(h: &tar::Header) -> bool {
    matches!(h.entry_type(), tar::EntryType::Regular | tar::EntryType::Continuous)
}

fn open_ova(path: &Path) -> Result<tar::Archive<BufReader<File>>> {
    let f = File::open(path).map_err(io_err(path))?;
    Ok(tar::Archive::new(BufReader::with_capacity(manifest::COPY_BUF, f)))
}

pub(super) fn import_ova(path: &Path, opts: &ImportOptions) -> Result<Appliance> {
    let mut archive = open_ova(path)?;
    let mut ovf: Option<(String, Vec<u8>)> = None;
    let mut mf: Option<Manifest> = None;
    let mut cert: Option<String> = None;
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    let mut computed: BTreeMap<String, Digests> = BTreeMap::new();
    let entries = archive.entries().map_err(io_err(path))?;
    for entry in entries {
        let mut entry = entry.map_err(io_err(path))?;
        if !is_regular(entry.header()) {
            continue;
        }
        let name = entry_name(&entry).map_err(io_err(path))?;
        reader::check_href(&name)?;
        if sizes.contains_key(&name) {
            return Err(Error::Ovf(format!("{}: duplicate entry '{name}'", path.display())));
        }
        let lower = name.to_ascii_lowercase();
        if ovf.is_none() {
            if !lower.ends_with(".ovf") {
                return Err(Error::Ovf(format!(
                    "{}: the first entry must be the .ovf descriptor, found '{name}'",
                    path.display()
                )));
            }
            if entry.size() > MAX_DESCRIPTOR {
                return Err(Error::Ovf(format!("{}: descriptor '{name}' is too large", path.display())));
            }
            let mut bytes = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut bytes).map_err(io_err(path))?;
            let mut h = MultiHasher::all();
            h.update(&bytes);
            computed.insert(name.clone(), h.finish());
            sizes.insert(name.clone(), bytes.len() as u64);
            ovf = Some((name, bytes));
            continue;
        }
        let ovf_stem = stem(&ovf.as_ref().expect("set above").0).to_string();
        if mf.is_none() && lower.ends_with(".mf") && stem(&name) == ovf_stem {
            let mut text = String::new();
            entry.read_to_string(&mut text).map_err(io_err(path))?;
            sizes.insert(name.clone(), text.len() as u64);
            mf = Some(manifest::parse_manifest(&name, &text)?);
            continue;
        }
        if cert.is_none() && lower.ends_with(".cert") && stem(&name) == ovf_stem {
            let n = std::io::copy(&mut entry, &mut std::io::sink()).map_err(io_err(path))?;
            sizes.insert(name.clone(), n);
            cert = Some(name);
            continue;
        }
        if opts.verify_manifest {
            let mut h = match &mf {
                Some(m) => MultiHasher::new(&manifest::algorithms(m)),
                None => MultiHasher::all(),
            };
            let n = manifest::pump(&mut entry, &mut h, |_| Ok(())).map_err(io_err(path))?;
            sizes.insert(name.clone(), n);
            computed.insert(name, h.finish());
        } else {
            sizes.insert(name, entry.size());
        }
    }
    let (name, bytes) =
        ovf.ok_or_else(|| Error::Ovf(format!("{}: no .ovf descriptor in the archive", path.display())))?;
    let text = descriptor_text(bytes, &name)?;
    let mut desc = reader::parse(&text, opts)?;
    check_present(&desc, &sizes)?;
    fill_sizes(&mut desc, &sizes);

    let manifest = match mf {
        None => ManifestStatus::Absent,
        Some(m) if opts.verify_manifest => {
            let required: Vec<String> = desc.files.iter().map(|f| f.href.clone()).collect();
            manifest::verify(&m, &computed, &name, &required)?;
            ManifestStatus::Verified(m)
        }
        Some(m) => ManifestStatus::Unverified(m),
    };
    let certificate = match cert {
        Some(name) => CertificateStatus::NotVerified { name },
        None => CertificateStatus::Absent,
    };
    Ok(Appliance {
        descriptor: desc,
        descriptor_text: text,
        descriptor_name: name,
        source: PackageSource::Ova(path.to_path_buf()),
        manifest,
        certificate,
    })
}

/// Expected digests for `href` from a verified manifest.
fn expected(app: &Appliance, href: &str) -> Vec<(ManifestAlgorithm, String)> {
    match &app.manifest {
        ManifestStatus::Verified(m) => {
            m.entries.iter().filter(|e| e.file == href).map(|e| (e.algorithm, e.digest.clone())).collect()
        }
        _ => Vec::new(),
    }
}

/// Feeds every byte read through the hashers: manifests digest the stored
/// (possibly compressed) bytes.
struct HashingReader<'a, R> {
    inner: R,
    hasher: &'a mut MultiHasher,
}

impl<R: Read> Read for HashingReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

/// Copy `r` to `dest` through a temporary file, checking digests on the way
/// and inflating gzip-compressed package files.
fn copy_checked(r: &mut impl Read, dest: &Path, want: &[(ManifestAlgorithm, String)], href: &str, gzip: bool) -> Result<u64> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let mut tmp_name = dest.as_os_str().to_owned();
    tmp_name.push(".part");
    let tmp = PathBuf::from(tmp_name);
    let res = (|| {
        let mut out = std::io::BufWriter::with_capacity(manifest::COPY_BUF, File::create(&tmp).map_err(io_err(&tmp))?);
        let algs: Vec<ManifestAlgorithm> = want.iter().map(|(a, _)| *a).collect();
        let mut h = MultiHasher::new(&algs);
        let mut tee = HashingReader { inner: r, hasher: &mut h };
        let n = if gzip {
            let mut dec = flate2::read::GzDecoder::new(&mut tee);
            std::io::copy(&mut dec, &mut out)
        } else {
            std::io::copy(&mut tee, &mut out)
        }
        .map_err(|e| Error::Ovf(format!("'{href}': {e}")))?;
        // Hash any trailing bytes the decoder did not consume.
        std::io::copy(&mut tee, &mut std::io::sink()).map_err(io_err(&tmp))?;
        let file = out.into_inner().map_err(|e| Error::Io { path: tmp.clone(), source: e.into_error() })?;
        file.sync_all().map_err(io_err(&tmp))?;
        drop(file);
        let got = h.finish();
        for (alg, digest) in want {
            if got.0.get(alg) != Some(digest) {
                return Err(Error::Ovf(format!("{} digest mismatch for '{href}' while extracting", alg.as_str())));
            }
        }
        fs::rename(&tmp, dest).map_err(io_err(dest))?;
        Ok(n)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn is_gzip(app: &Appliance, href: &str) -> bool {
    app.descriptor.files.iter().any(|f| f.href == href && f.compression.as_deref() == Some("gzip"))
}

/// Copy the named package files into `target_dir`, keeping their relative
/// names and inflating files marked `ovf:compression="gzip"`. Content is checked against the manifest when it was verified.
pub fn extract_files(app: &Appliance, hrefs: &[String], target_dir: &Path) -> Result<Vec<ExtractedFile>> {
    for h in hrefs {
        reader::check_href(h)?;
    }
    let mut out = Vec::with_capacity(hrefs.len());
    match &app.source {
        PackageSource::Directory(dir) => {
            for h in hrefs {
                let src = dir.join(h);
                let f = File::open(&src).map_err(io_err(&src))?;
                let mut r = BufReader::with_capacity(manifest::COPY_BUF, f);
                let dest = target_dir.join(h);
                let size = copy_checked(&mut r, &dest, &expected(app, h), h, is_gzip(app, h))?;
                out.push(ExtractedFile { href: h.clone(), path: dest, size });
            }
        }
        PackageSource::Ova(path) => {
            let mut archive = open_ova(path)?;
            let entries = archive.entries().map_err(io_err(path))?;
            for entry in entries {
                let mut entry = entry.map_err(io_err(path))?;
                if !is_regular(entry.header()) {
                    continue;
                }
                let name = entry_name(&entry).map_err(io_err(path))?;
                if !hrefs.contains(&name) || out.iter().any(|x: &ExtractedFile| x.href == name) {
                    continue;
                }
                let dest = target_dir.join(&name);
                let size = copy_checked(&mut entry, &dest, &expected(app, &name), &name, is_gzip(app, &name))?;
                out.push(ExtractedFile { href: name, path: dest, size });
            }
            if let Some(missing) = hrefs.iter().find(|h| !out.iter().any(|x| &x.href == *h)) {
                return Err(Error::Ovf(format!("{}: entry '{missing}' not found", path.display())));
            }
            out.sort_by_key(|x| hrefs.iter().position(|h| *h == x.href));
        }
    }
    Ok(out)
}

/// Extract every disk image file the descriptor references into `target_dir`.
pub fn extract_disks(app: &Appliance, target_dir: &Path) -> Result<Vec<ExtractedFile>> {
    let mut hrefs: Vec<String> = Vec::new();
    for d in &app.descriptor.disks {
        if let Some(h) = &d.href
            && !hrefs.contains(h)
        {
            hrefs.push(h.clone());
        }
    }
    extract_files(app, &hrefs, target_dir)
}
