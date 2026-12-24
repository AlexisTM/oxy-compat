// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

//! What `oxyc` starts, which files it opens, and what it makes of the tools' output, with
//! stand-ins for the engine and for the programs of others.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn oxyc(dir: &Path, args: &[&str]) -> Output {
    // Beside stand-ins of the package's own tools.
    let me = dir.join("bin/oxyc");
    if !me.exists() {
        script(dir, "VBoxManage", "echo \"VBoxManage got $*\"; exit 7");
        script(dir, "oxy", "echo \"$@\" >> \"$HOME/asked\"; case \"$1\" in ls) echo '[]';; *) echo '{\"name\": \"box\", \"state\": \"running\"}';; esac");
        std::fs::copy(env!("CARGO_BIN_EXE_oxyc"), &me).unwrap();
    }
    Command::new(&me)
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("OXY_HOME", dir.join("oxy"))
        .env("OXY_VMWARE_HOME", dir.join("v"))
        .env("OXY_BIN", dir.join("bin/oxy"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.join("others").display()))
        .output()
        .unwrap()
}

fn script(dir: &Path, name: &str, body: &str) {
    at(&dir.join("bin").join(name), body);
}

fn other(dir: &Path, name: &str, body: &str) {
    at(&dir.join("others").join(name), body);
}

fn at(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_tool_gets_its_arguments_and_gives_its_exit_code() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let o = oxyc(d, &["vboxmanage", "startvm", "a b", "--type", "headless"]);
    assert!(o.status.code() == Some(7) && text(&o).contains("VBoxManage got startvm a b --type headless"), "{o:?}");
    let o = oxyc(d, &["vagrant", "up"]);
    assert!(!o.status.success() && text(&o).contains("vagrant is not installed"), "{o:?}");
    other(d, "vagrant", "echo \"$1 with $(command -v VBoxManage) $VAGRANT_DEFAULT_PROVIDER\"");
    let o = oxyc(d, &["vagrant", "up"]);
    assert!(text(&o).contains(&format!("up with {} virtualbox", d.canonicalize().unwrap().join("bin/VBoxManage").display())), "{o:?}");
    assert!(text(&oxyc(d, &["virsh", "list"])).contains("knows no tool `virsh`"));
}

#[test]
fn run_takes_the_files_it_knows_and_their_folders_and_nothing_else() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    for (f, body) in [("c/Vagrantfile", "Vagrant.configure"), ("c/x.vmx", "virtualHW.version = \"19\""), ("n/fake.vmx", "hello"), ("n/other.txt", "hello")] {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::write(d.join(f), body).unwrap();
    }
    let o = oxyc(d, &["run", "c"]);
    assert!(text(&o).contains("is a Vagrant project") && text(&o).contains("vagrant is not installed"), "{o:?}");
    for p in ["n", "n/fake.vmx", "n/other.txt", "gone"] {
        assert!(text(&oxyc(d, &["run", p])).contains("no machine file of another product"), "{p}");
    }
}

#[test]
fn a_packer_build_is_opened_from_where_it_says_it_put_it() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::create_dir_all(d.join("p")).unwrap();
    std::fs::create_dir_all(d.join("far, away")).unwrap();
    std::fs::write(d.join("p/box.pkr.hcl"), "build {}").unwrap();
    let out = d.join("far, away/box.ova");
    let said = out.display().to_string().replace(',', "%!(PACKER_COMMA)");
    other(d, "packer", &format!("[ $1 = init ] && exit 0\necho 1,x,ui,say,building%!\\(PACKER_COMMA\\) wait\necho '1,x,artifact,0,file,0,{said}.log'\necho '1,x,artifact,0,file,1,{said}'\ntouch '{0}' '{0}.log'", out.display()));
    let o = oxyc(d, &["--show", "run", "p/box.pkr.hcl"]);
    assert!(o.status.success() && text(&o).contains("building, wait") && text(&o).contains("box is running"), "{o:?}");
    assert!(text(&o).contains(&format!("oxy create '{}'", out.display())), "--show prints the engine's commands: {}", text(&o));
    assert!(std::fs::read_to_string(d.join("asked")).unwrap().contains(&format!("create {}", out.display())));
    other(d, "packer", "[ $1 = init ] && exit 0; exit 1");
    assert!(!oxyc(d, &["run", "p/box.pkr.hcl"]).status.success());
}
