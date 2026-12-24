// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! `ovftool`: converts between `.vmx` machines and OVF or OVA packages, and
//! prints what a package holds (probe mode, a source alone).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oxy_vmware::ovf::{self, Appliance, FileRef};
use sha1::Digest;
use vmware_cli::disks::{self, DiskMode};
use vmware_cli::{Ctx, Failure, Res, canonical, fail};

/// `ovftool --version` text; Packer parses the version number from it.
const VERSION: &str = "VMware ovftool 4.6.3 (oxy engine)";

#[derive(Default)]
struct Opts {
    lax: bool,
    overwrite: bool,
    quiet: bool,
    skip_manifest_check: bool,
    skip_manifest_generation: bool,
    allow_extra_config: bool,
    power_off_source: bool,
    name: Option<String>,
    disk_mode: Option<DiskMode>,
    target_type: Option<String>,
    source_type: Option<String>,
    sha: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Vmx,
    Ovf,
    Ova,
}

fn kind_of(p: &str, forced: Option<&str>) -> Option<Kind> {
    let f = forced.map(str::to_ascii_lowercase);
    let t = f.as_deref().unwrap_or_else(|| p.rsplit('.').next().unwrap_or(""));
    match t.to_ascii_lowercase().as_str() {
        "vmx" => Some(Kind::Vmx),
        "ovf" => Some(Kind::Ovf),
        "ova" => Some(Kind::Ova),
        _ => None,
    }
}

struct Tool {
    o: Opts,
    cx: Ctx,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn digest(algo: &str, path: &Path) -> Res<String> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    macro_rules! run {
        ($h:expr) => {{
            let mut h = $h;
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex(&h.finalize())
        }};
    }
    Ok(match algo.to_ascii_uppercase().as_str() {
        "SHA1" => run!(sha1::Sha1::new()),
        "SHA512" => run!(sha2::Sha512::new()),
        _ => run!(sha2::Sha256::new()),
    })
}

fn temp_dir(near: &Path) -> Res<PathBuf> {
    let base = near.parent().filter(|p| p.is_dir()).map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!(".ovftool-{}-{}", std::process::id(), oxy_vmware::uuid::random_bytes::<4>().iter().map(|b| format!("{b:02x}")).collect::<String>()));
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// A file the package names, which has to be in the package's own folder.
fn own_file(dir: &Path, href: &str) -> Res<PathBuf> {
    let here = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let p = here.join(href);
    let plain = Path::new(href).components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
    let within = match (here.canonicalize(), p.canonicalize()) {
        (Ok(d), Ok(f)) => f.starts_with(d),
        _ => true,
    };
    if !plain || !within {
        return fail(format!("the package names '{href}', which is not a file of its own"));
    }
    Ok(p)
}

impl Tool {
    fn say(&self, s: &str) {
        if !self.o.quiet {
            println!("{s}");
        }
    }

    /// Reads a package into a folder: the descriptor, the manifest and the
    /// files it names. OVF sources are read in place.
    fn open_package(&self, src: &Path, kind: Kind, work: &Path) -> Res<(PathBuf, Appliance)> {
        let (dir, ovf_path) = if kind == Kind::Ova {
            let f = std::fs::File::open(src)?;
            let mut ar = tar::Archive::new(f);
            let mut ovf_name = None;
            for e in ar.entries()? {
                let mut e = e?;
                let name = e.path()?.to_string_lossy().to_string();
                let base = Path::new(&name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if base.is_empty() || base.starts_with('.') {
                    continue;
                }
                if base.to_ascii_lowercase().ends_with(".ovf") && ovf_name.is_none() {
                    ovf_name = Some(base.clone());
                }
                let mut out = std::fs::File::create(work.join(&base))?;
                std::io::copy(&mut e, &mut out)?;
            }
            let Some(n) = ovf_name else { return fail(format!("{}: the package has no OVF descriptor", src.display())) };
            (work.to_path_buf(), work.join(n))
        } else {
            (src.parent().unwrap_or(Path::new(".")).to_path_buf(), src.to_path_buf())
        };
        let xml = std::fs::read_to_string(&ovf_path)?;
        let a = ovf::read(&xml).map_err(Failure)?;
        let mf = ovf_path.with_extension("mf");
        if mf.is_file() && !self.o.skip_manifest_check {
            for (algo, file, want) in ovf::parse_manifest(&std::fs::read_to_string(&mf)?) {
                let p = own_file(&dir, &file)?;
                if !p.is_file() {
                    return fail(format!("Manifest validation failed: {file} is missing"));
                }
                if digest(&algo, &p)? != want {
                    return fail(format!("Invalid manifest file (line: 1) ... the digest of {file} does not match the manifest"));
                }
            }
            self.say("The manifest validates");
        }
        if a.vmx_family().is_none() {
            let fam = a.families.join(" ");
            if !self.o.lax {
                return fail(format!("Unsupported virtual hardware family '{fam}': only vmx-NN families are accepted (use --lax to convert anyway)"));
            }
            self.say(&format!("Warning:\n - Unsupported virtual hardware family '{fam}', converted as vmx-19 because of --lax"));
        }
        Ok((dir, a))
    }

    /// A package file as a disk the engine can read (gzip-compressed files are unpacked first).
    fn disk_source(&self, dir: &Path, f: &FileRef, work: &Path) -> Res<PathBuf> {
        let p = own_file(dir, &f.href)?;
        if f.compression.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("gzip")) {
            let out = work.join(format!("{}.unpacked", f.href.replace('/', "_")));
            let mut gz = flate2_reader(&p)?;
            let mut w = std::fs::File::create(&out)?;
            std::io::copy(&mut gz, &mut w)?;
            return Ok(out);
        }
        Ok(p)
    }

    fn package_to_vmx(&mut self, src: &Path, kind: Kind, dst: &Path) -> Res<()> {
        self.say(&format!("Opening {} source: {}", if kind == Kind::Ova { "OVA" } else { "OVF" }, src.display()));
        let work = temp_dir(dst)?;
        let r = (|| -> Res<()> {
            let (dir, mut a) = self.open_package(src, kind, &work)?;
            if let Some(n) = &self.o.name {
                a.name = n.clone();
            }
            if a.vmx_family().is_none() {
                a.families = vec!["vmx-19".into()];
            }
            let (vmx_path, vm_dir) = if dst.extension().is_some_and(|e| e.eq_ignore_ascii_case("vmx")) {
                (dst.to_path_buf(), dst.parent().unwrap_or(Path::new(".")).to_path_buf())
            } else {
                let folder = match a.name.replace('/', "_") {
                    n if n == ".." || n == "." => "_".to_string(),
                    n => n,
                };
                let d = dst.join(&folder);
                (d.join(format!("{folder}.vmx")), d)
            };
            if vmx_path.exists() && !self.o.overwrite {
                return fail(format!("Duplicate name: the target {} exists (use --overwrite)", vmx_path.display()));
            }
            std::fs::create_dir_all(&vm_dir)?;
            self.say(&format!("Opening VMX target: {}", dst.display()));
            self.say(&format!("Writing VMX file: {}", vmx_path.display()));
            // Disks go by the file they stand beside: two machines in one folder keep theirs.
            let stem = vmx_path.file_stem().map_or_else(|| a.name.clone(), |s| s.to_string_lossy().into_owned());
            let mut names = Vec::new();
            let disks_list = a.disks.clone();
            for (i, d) in disks_list.iter().enumerate() {
                let name = format!("{stem}-disk{}.vmdk", i + 1);
                let out = vm_dir.join(&name);
                if out.exists() && !self.o.overwrite {
                    return fail(format!("Duplicate name: {} exists (use --overwrite)", out.display()));
                }
                if let Some(fr) = d.file_ref.as_ref().and_then(|id| a.file(id)).cloned() {
                    let srcf = self.disk_source(&dir, &fr, &work)?;
                    let folder = if srcf.starts_with(&work) { &work } else { &dir };
                    let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
                    if out.exists() {
                        std::fs::remove_file(&out)?;
                    }
                    let layout: &[&str] = match self.o.disk_mode.unwrap_or(DiskMode::Sparse) {
                        DiskMode::Sparse => &[],
                        DiskMode::Flat => &["--fixed"],
                        DiskMode::Stream => &["--variant", "stream"],
                    };
                    self.cx.oxy.convert_package_disk(&srcf, folder, &out, &[&["--format", "vmdk", "--adapter", a.vmdk_adapter(i)], layout].concat())?;
                } else {
                    let size = d.capacity.max(1 << 20).to_string() + "B";
                    let mut args = vec!["disk", "create"];
                    let o = out.to_string_lossy().to_string();
                    args.push(&o);
                    args.push(&size);
                    args.push("--format");
                    args.push("vmdk");
                    args.push("--adapter");
                    args.push(a.vmdk_adapter(i));
                    self.cx.oxy.run(&args)?;
                }
                names.push(name);
            }
            let v = ovf::to_vmx(&a, &names, self.o.allow_extra_config);
            v.save(&vmx_path)?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&work);
        r?;
        self.say("Transfer Completed");
        self.say("Completed successfully");
        Ok(())
    }

    fn vmx_to_package(&mut self, src: &Path, dst: &Path, kind: Kind) -> Res<()> {
        let v = Ctx::load_vmx(src)?;
        self.say(&format!("Opening VMX source: {}", src.display()));
        if let Some(m) = self.cx.machine_of(src)
            && let Some(show) = self.cx.show(&m)?
            && vmware_cli::state_of(&show) != "stopped"
        {
            if !self.o.power_off_source {
                return fail("The source virtual machine is powered on (use --powerOffSource)");
            }
            self.cx.oxy.run(&["stop", &m, "--force"])?;
        }
        let (mut a, srcs) = ovf::from_vmx(&v, src, self.o.name.as_deref());
        if dst.exists() && !self.o.overwrite {
            return fail(format!("Duplicate name: the target {} exists (use --overwrite)", dst.display()));
        }
        let stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| a.name.clone());
        let out_dir = dst.parent().unwrap_or(Path::new(".")).to_path_buf();
        std::fs::create_dir_all(&out_dir)?;
        let work = if kind == Kind::Ova { temp_dir(dst)? } else { out_dir.clone() };
        self.say(&format!("Opening {} target: {}", if kind == Kind::Ova { "OVA" } else { "OVF" }, dst.display()));
        let r = (|| -> Res<()> {
            let mut files = Vec::new();
            for (i, d) in srcs.iter().enumerate() {
                let name = format!("{stem}-disk{}.vmdk", i + 1);
                let out = work.join(&name);
                let size = disks::to_stream_vmdk(&self.cx.oxy, &d.source, &out, a.vmdk_adapter(i))?;
                a.disks[i].capacity = disks::virtual_size(&self.cx.oxy, &d.source)?;
                a.files.push(FileRef { id: format!("file{}", i + 1), href: name.clone(), size: Some(size), compression: None });
                files.push(name);
            }
            let ovf_name = format!("{stem}.ovf");
            std::fs::write(work.join(&ovf_name), ovf::write(&a))?;
            self.say(&format!("Writing {} package: {}", if kind == Kind::Ova { "OVA" } else { "OVF" }, dst.display()));
            let mut members = vec![ovf_name.clone()];
            if !self.o.skip_manifest_generation {
                let algo = match self.o.sha.to_ascii_lowercase().as_str() {
                    "sha1" => "SHA1",
                    "sha512" => "SHA512",
                    _ => "SHA256",
                };
                let mut mf = String::new();
                for f in std::iter::once(&ovf_name).chain(files.iter()) {
                    mf.push_str(&ovf::manifest_line(algo, f, &digest(algo, &work.join(f))?));
                }
                let mf_name = format!("{stem}.mf");
                std::fs::write(work.join(&mf_name), mf)?;
                members.push(mf_name);
            }
            members.extend(files);
            if kind == Kind::Ova {
                let f = std::fs::File::create(dst)?;
                let mut b = tar::Builder::new(f);
                b.mode(tar::HeaderMode::Deterministic);
                for m in &members {
                    let mut h = tar::Header::new_ustar();
                    let p = work.join(m);
                    h.set_size(std::fs::metadata(&p)?.len());
                    h.set_mode(0o644);
                    h.set_cksum();
                    b.append_data(&mut h, m, std::fs::File::open(&p)?)?;
                }
                b.into_inner()?.flush()?;
            }
            Ok(())
        })();
        if kind == Kind::Ova {
            let _ = std::fs::remove_dir_all(&work);
        }
        r?;
        self.say("Transfer Completed");
        self.say("Completed successfully");
        Ok(())
    }

    /// OVF to OVA and back: the files move as they are, with a new manifest.
    fn repackage(&mut self, src: &Path, sk: Kind, dst: &Path, tk: Kind) -> Res<()> {
        self.say(&format!("Opening {} source: {}", if sk == Kind::Ova { "OVA" } else { "OVF" }, src.display()));
        let work = temp_dir(dst)?;
        let r = (|| -> Res<()> {
            let (dir, a) = self.open_package(src, sk, &work)?;
            let stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| a.name.clone());
            let out_dir = if tk == Kind::Ova { work.join("out") } else { dst.parent().unwrap_or(Path::new(".")).to_path_buf() };
            std::fs::create_dir_all(&out_dir)?;
            let ovf_name = format!("{stem}.ovf");
            let src_ovf = if sk == Kind::Ova {
                std::fs::read_dir(&work)?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ovf"))).unwrap_or_default()
            } else {
                src.to_path_buf()
            };
            std::fs::copy(&src_ovf, out_dir.join(&ovf_name))?;
            let mut members = vec![ovf_name.clone()];
            for f in &a.files {
                let to = out_dir.join(&f.href);
                let from = own_file(&dir, &f.href)?;
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d)?;
                }
                if from != to {
                    std::fs::copy(&from, &to)?;
                }
                members.push(f.href.clone());
            }
            if !self.o.skip_manifest_generation {
                let mut mf = String::new();
                for m in &members {
                    mf.push_str(&ovf::manifest_line("SHA256", m, &digest("SHA256", &out_dir.join(m))?));
                }
                std::fs::write(out_dir.join(format!("{stem}.mf")), mf)?;
                members.insert(1, format!("{stem}.mf"));
            }
            self.say(&format!("Writing {} package: {}", if tk == Kind::Ova { "OVA" } else { "OVF" }, dst.display()));
            if tk == Kind::Ova {
                let mut b = tar::Builder::new(std::fs::File::create(dst)?);
                for m in &members {
                    let p = out_dir.join(m);
                    let mut h = tar::Header::new_ustar();
                    h.set_size(std::fs::metadata(&p)?.len());
                    h.set_mode(0o644);
                    h.set_cksum();
                    b.append_data(&mut h, m, std::fs::File::open(&p)?)?;
                }
                b.into_inner()?.flush()?;
            }
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&work);
        r?;
        self.say("Transfer Completed");
        self.say("Completed successfully");
        Ok(())
    }

    fn probe(&mut self, src: &Path, kind: Kind) -> Res<()> {
        let a = match kind {
            Kind::Vmx => {
                let v = Ctx::load_vmx(src)?;
                let (mut a, srcs) = ovf::from_vmx(&v, src, None);
                for (i, d) in srcs.iter().enumerate() {
                    a.disks[i].capacity = disks::virtual_size(&self.cx.oxy, &d.source).unwrap_or(0);
                }
                a
            }
            _ => {
                let work = temp_dir(src)?;
                let r = self.open_package(src, kind, &work);
                let _ = std::fs::remove_dir_all(&work);
                r?.1
            }
        };
        let mb = |b: u64| format!("{:.2} MB", b as f64 / (1u64 << 20) as f64);
        println!("OVF version:   {}", if a.ovf_version.is_empty() { "1.0" } else { &a.ovf_version });
        println!("VirtualApp:    false");
        println!("Name:          {}", a.name);
        println!();
        let download: u64 = a.files.iter().filter_map(|f| f.size).sum();
        println!("Download Size:  {}", if download > 0 { mb(download) } else { "Unknown".into() });
        println!();
        println!("Deployment Sizes:");
        println!("  Flat disks:   {}", mb(a.disks.iter().map(|d| d.capacity).sum()));
        println!("  Sparse disks: Unknown");
        println!();
        println!("Networks:");
        for (n, d) in &a.networks {
            println!("  Name:        {n}");
            println!("  Description: {d}");
            println!();
        }
        println!("Virtual Machines:");
        println!("  Name:               {}", a.name);
        println!("  Operating System:   {}", a.os_type.to_ascii_lowercase());
        println!("  Virtual Hardware:");
        println!("    Families:         {}", a.families.join(" "));
        println!("    Number of CPUs:   {}", a.cpus);
        println!("    Cores per socket: {}", a.cores_per_socket.unwrap_or(1));
        println!("    Memory:           {}", mb(a.memory_mb << 20));
        println!();
        println!("    Disks:");
        for (i, d) in a.disks.iter().enumerate() {
            let ctrl = a.controllers.iter().find(|c| c.instance == d.controller);
            let ty = ctrl.map(|c| format!("{:?}-{}", c.kind, c.subtype).to_ascii_uppercase()).unwrap_or_default();
            println!("      Index:          {i}");
            println!("      Instance ID:    {}", d.disk_id);
            println!("      Capacity:       {}", mb(d.capacity));
            println!("      Disk Types:     {ty}");
            println!();
        }
        println!("    NICs:");
        for n in &a.nics {
            println!("      Adapter Type:   {}", n.subtype);
            println!("      Connection:     {}", n.connection);
            println!();
        }
        Ok(())
    }
}

fn flate2_reader(p: &Path) -> Res<Box<dyn Read>> {
    Ok(Box::new(flate2::read::MultiGzDecoder::new(std::io::BufReader::new(std::fs::File::open(p)?))))
}

const USAGE: &str = "Usage: ovftool [options] <source> [<target>]
  <source> and <target> are a .vmx, .ovf or .ova path; a target folder receives <name>/<name>.vmx.
  With a source alone, prints what the package or machine holds.
Options:
  --lax                     accept packages of another hardware family and unknown items
  -o, --overwrite           replace an existing target
  -q, --quiet               print nothing but errors
  -n, --name=NAME           name of the target machine
  -dm, --diskMode=MODE      thin, thick, monolithicSparse, monolithicFlat, eagerZeroedThick,
                            twoGbMaxExtentSparse, twoGbMaxExtentFlat, streamOptimized
  -tt, --targetType=TYPE    VMX, OVF or OVA
  -st, --sourceType=TYPE    VMX, OVF or OVA
  --skipManifestCheck       do not check the source manifest
  --skipManifestGeneration  write no manifest
  --shaAlgorithm=ALGO       SHA1, SHA256 (default) or SHA512
  --allowExtraConfig        copy the package's extra configuration into the .vmx
  --powerOffSource          power off a running source machine first
  --acceptAllEulas, --noSSLVerify, --compress=N, --X:... are accepted
  -v, --version             print the version
";

fn main() -> ExitCode {
    let mut o = Opts { sha: "sha256".into(), ..Default::default() };
    let mut pos = Vec::new();
    for a in std::env::args().skip(1) {
        if !a.starts_with('-') || a == "-" {
            pos.push(a);
            continue;
        }
        let (k, v) = match a.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (a.clone(), None),
        };
        let truthy = v.as_deref().map(|v| !v.eq_ignore_ascii_case("false")).unwrap_or(true);
        match k.trim_start_matches('-').to_ascii_lowercase().as_str() {
            "lax" => o.lax = truthy,
            "o" | "overwrite" => o.overwrite = truthy,
            "q" | "quiet" => o.quiet = truthy,
            "n" | "name" => o.name = v,
            "dm" | "diskmode" => match v.as_deref().and_then(DiskMode::parse) {
                Some(m) => o.disk_mode = Some(m),
                None => {
                    println!("Error: Invalid disk mode: {}", v.unwrap_or_default());
                    return ExitCode::from(1);
                }
            },
            "tt" | "targettype" => o.target_type = v,
            "st" | "sourcetype" => o.source_type = v,
            "skipmanifestcheck" => o.skip_manifest_check = truthy,
            "skipmanifestgeneration" => o.skip_manifest_generation = truthy,
            "shaalgorithm" => o.sha = v.unwrap_or_default(),
            "allowextraconfig" | "allowallextraconfig" => o.allow_extra_config = truthy,
            "poweroffsource" => o.power_off_source = truthy,
            "v" | "version" => {
                println!("{VERSION}");
                return ExitCode::SUCCESS;
            }
            "h" | "help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            k if k.starts_with("x:") || k.starts_with("net:") || k.starts_with("prop:") => {}
            "acceptalleulas" | "nosslverify" | "compress" | "machineoutput" | "hidealleulas" | "noimageFiles" | "noimagefiles" | "exportflags"
            | "vmfolder" | "datastore" | "network" | "sourcepool" | "makedeltadisks" | "chunksize" | "decodebase64" | "skipdiskfilecheck"
            | "disablevmextensions" | "ipallocationpolicy" | "ipprotocol" | "locale" | "nopropertypolicy" | "vapptakesoverfromv" => {}
            other => {
                println!("Error: Unknown option: '{other}'");
                println!("Completed with errors");
                return ExitCode::from(1);
            }
        }
    }
    let mut t = Tool { o, cx: Ctx::new() };
    let r = (|| -> Res<()> {
        let Some(src) = pos.first() else {
            print!("{USAGE}");
            return fail("No source locator was given");
        };
        let src_path = canonical(Path::new(src));
        if !src_path.exists() {
            return fail(format!("Failed to open file: {src}"));
        }
        let sk = kind_of(src, t.o.source_type.as_deref()).ok_or_else(|| Failure(format!("Could not determine the source type of {src}")))?;
        let Some(dst) = pos.get(1) else { return t.probe(&src_path, sk) };
        let dst_path = canonical(Path::new(dst));
        let tk = match kind_of(dst, t.o.target_type.as_deref()) {
            Some(k) => k,
            None if sk == Kind::Vmx => return fail(format!("Could not determine the target type of {dst}: give -tt=OVF or -tt=OVA")),
            None => Kind::Vmx,
        };
        let dst_path = if tk != Kind::Vmx && dst_path.is_dir() {
            let name = t.o.name.clone().unwrap_or_else(|| src_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
            dst_path.join(name.clone()).join(format!("{name}.{}", if tk == Kind::Ova { "ova" } else { "ovf" }))
        } else {
            dst_path
        };
        match (sk, tk) {
            (Kind::Vmx, Kind::Vmx) => fail("A .vmx machine is copied with `vmrun clone`"),
            (Kind::Vmx, k) => t.vmx_to_package(&src_path, &dst_path, k),
            (k, Kind::Vmx) => t.package_to_vmx(&src_path, k, &dst_path),
            (a, b) => t.repackage(&src_path, a, &dst_path, b),
        }
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(m)) => {
            println!("Error: {m}");
            println!("Completed with errors");
            ExitCode::from(1)
        }
    }
}
