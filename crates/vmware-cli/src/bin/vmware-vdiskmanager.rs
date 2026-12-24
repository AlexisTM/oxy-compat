// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! `vmware-vdiskmanager`: create, convert, grow, compact and rename VMDK
//! files through the engine's disk commands.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oxy_client::Oxy;
use oxy_vmware::VmdkDescriptor;
use vmware_cli::disks::{self, DiskMode};
use vmware_cli::{Failure, Res, canonical, fail};

const USAGE: &str = "Usage: vmware-vdiskmanager OPTIONS <disk-name> | <mount-point>
Offline disk manipulation utility
  Operations, only one may be specified at a time:
     -c                   : create disk.  Additional creation options must be specified.
     -d                   : defragment the specified virtual disk.
     -e                   : check for disk consistency.
     -k                   : shrink the specified virtual disk.
     -n <source-disk>     : rename the specified virtual disk; the new name follows.
     -r <source-disk>     : convert the specified disk; need to specify destination disk-type.
     -x <new-capacity>    : expand the disk to the specified capacity.
  Additional options for create and convert:
     -a <adapter>         : (for use with -c only) adapter type (ide, buslogic, lsilogic).
     -s <size>            : capacity of the virtual disk (KB, MB, GB, TB; M and G work too)
     -t <disk-type>       : disk type id
  Disk types:
      0                   : single growable virtual disk
      1                   : growable virtual disk split in 2GB files
      2                   : preallocated virtual disk
      3                   : preallocated virtual disk split in 2GB files
      4                   : preallocated ESX-type virtual disk
      5                   : compressed disk optimized for streaming
      6                   : thin provisioned virtual disk - ESX 3.x and above
";

fn size_arg(s: &str) -> Res<u64> {
    let t = s.trim();
    let split = t.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(t.len());
    let (n, unit) = t.split_at(split);
    let n: f64 = n.parse().map_err(|_| Failure(format!("Invalid size: {s}")))?;
    let mul: u64 = match unit.trim().to_ascii_uppercase().trim_end_matches('B') {
        "" => 1 << 20,
        "K" => 1 << 10,
        "M" => 1 << 20,
        "G" => 1 << 30,
        "T" => 1 << 40,
        _ => return fail(format!("Invalid size: {s}")),
    };
    Ok(((n * mul as f64) as u64).div_ceil(1 << 20) << 20)
}

fn mode_of(t: &str) -> Res<DiskMode> {
    Ok(match t {
        "0" | "1" | "6" => DiskMode::Sparse,
        "2" | "3" | "4" => DiskMode::Flat,
        "5" => DiskMode::Stream,
        _ => return fail(format!("Invalid disk type: {t}")),
    })
}

fn s(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn adapter_arg(a: &str) -> Res<&'static str> {
    Ok(match a.to_ascii_lowercase().as_str() {
        "ide" => "ide",
        "buslogic" => "buslogic",
        "lsilogic" => "lsilogic",
        "legacyesx" => "legacyESX",
        other => return fail(format!("Invalid adapter type '{other}': use ide, buslogic or lsilogic")),
    })
}

fn rename(src: &Path, dst: &Path) -> Res<()> {
    let desc = VmdkDescriptor::read(src).ok().filter(|d| !d.embedded);
    let Some(d) = desc else {
        std::fs::rename(src, dst)?;
        return Ok(());
    };
    let mut text = std::fs::read_to_string(src)?;
    let dir = src.parent().unwrap_or(Path::new("."));
    let old_stem = src.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let new_stem = dst.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    for e in d.extents.iter().filter_map(|e| e.file.as_deref()) {
        let to = e.replacen(&old_stem, &new_stem, 1);
        std::fs::rename(dir.join(e), dst.parent().unwrap_or(Path::new(".")).join(&to))?;
        text = text.replace(&format!("\"{e}\""), &format!("\"{to}\""));
    }
    std::fs::write(dst, text)?;
    std::fs::remove_file(src)?;
    Ok(())
}

fn run(args: &[String]) -> Res<()> {
    let oxy = Oxy::default();
    let mut op: Option<(char, Option<String>)> = None;
    let (mut size, mut kind, mut adapter, mut pos) = (None, None, None::<String>, Vec::new());
    let mut i = 0;
    let next = |i: &mut usize| -> Res<String> {
        *i += 1;
        args.get(*i).cloned().ok_or_else(|| Failure("an option is missing its value".into()))
    };
    while i < args.len() {
        match args[i].as_str() {
            "-c" => op = Some(('c', None)),
            "-d" => op = Some(('d', None)),
            "-e" => op = Some(('e', None)),
            "-k" => op = Some(('k', None)),
            "-R" => op = Some(('e', None)),
            "-n" => op = Some(('n', Some(next(&mut i)?))),
            "-r" => op = Some(('r', Some(next(&mut i)?))),
            "-x" => op = Some(('x', Some(next(&mut i)?))),
            "-a" => adapter = Some(next(&mut i)?),
            "-s" => size = Some(next(&mut i)?),
            "-t" => kind = Some(next(&mut i)?),
            "-q" => {}
            "-p" | "-u" | "-m" => return fail("This operation mounts guest file systems, which these tools do not do"),
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            a => pos.push(a.to_string()),
        }
        i += 1;
    }
    let Some((op, val)) = op else {
        print!("{USAGE}");
        return fail("No operation was given");
    };
    let disk = pos.last().map(|p| canonical(Path::new(p))).ok_or_else(|| Failure("No disk name was given".into()))?;
    match op {
        'c' => {
            let bytes = size_arg(size.as_deref().ok_or_else(|| Failure("Creating a disk needs -s <size>".into()))?)?;
            let mode = mode_of(kind.as_deref().unwrap_or("0"))?;
            let ad = adapter_arg(adapter.as_deref().unwrap_or("ide"))?;
            println!("Creating disk '{}'", disk.display());
            let sz = format!("{}M", bytes >> 20);
            if mode == DiskMode::Stream {
                let tmp = PathBuf::from(format!("{}.tmp.vmdk", s(&disk)));
                oxy.run(&["disk", "create", &s(&tmp), &sz, "--format", "vmdk"])?;
                let r = disks::to_stream_vmdk(&oxy, &tmp, &disk, ad);
                let _ = std::fs::remove_file(&tmp);
                r?;
            } else {
                let mut a = vec!["disk", "create", disk.to_str().unwrap_or_default(), &sz, "--format", "vmdk", "--adapter", ad];
                if mode == DiskMode::Flat {
                    a.push("--fixed");
                }
                oxy.run(&a)?;
            }
            println!("  Create: 100% done.");
            println!("Virtual disk creation successful.");
        }
        'd' => {
            disks::compact(&oxy, &disk)?;
            println!("  Defragment: 100% done.");
            println!("Defragmentation completed successfully.");
        }
        'k' => {
            disks::compact(&oxy, &disk)?;
            println!("  Shrink: 100% done.");
            println!("Shrink completed successfully.");
        }
        'e' => {
            disks::info(&oxy, &disk)?;
            println!("The virtual disk, '{}', is correctly formed.", disk.display());
        }
        'x' => {
            let bytes = size_arg(&val.unwrap_or_default())?;
            oxy.change_disk("resize", &disk, Some(&format!("{}M", bytes >> 20)))?;
            println!("  Grow: 100% done.");
            println!("Disk expansion completed successfully.");
        }
        'r' => {
            let src = canonical(Path::new(&val.unwrap_or_default()));
            let mode = mode_of(kind.as_deref().unwrap_or("0"))?;
            let ad = adapter_arg(&adapter.clone().or_else(|| disks::adapter_of(&src)).unwrap_or_else(|| "ide".into()))?;
            println!("Creating disk '{}'", disk.display());
            disks::convert(&oxy, &src, &disk, mode, ad)?;
            println!("  Convert: 100% done.");
            println!("Virtual disk conversion successful.");
        }
        'n' => {
            let src = canonical(Path::new(&val.unwrap_or_default()));
            rename(&src, &disk)?;
            println!("Virtual disk rename successful.");
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(m)) => {
            eprintln!("{m}");
            ExitCode::from(1)
        }
    }
}
