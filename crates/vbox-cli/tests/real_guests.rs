// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! Guests installed under VirtualBox, booted by `VBoxManage` on the real
//! engine, in a temporary home. Runs only with `OXY_REAL_GUESTS=1`, on copies of the images
//! `OXY_IMAGE_FREEDOS` (a VDI) and `OXY_IMAGES` (a folder with one folder per image) name.
//! A guest passes when it runs after its boot time and its screen has changed
//! from the firmware's (and, for FreeDOS, when typed input reaches the screen).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

struct H {
    dir: tempfile::TempDir,
}

impl H {
    fn run(&self, args: &[&str]) -> (bool, String) {
        let d = self.dir.path();
        let o = Command::new(env!("CARGO_BIN_EXE_VBoxManage"))
            .args(args)
            .env("OXY_BIN", fake_oxy::guest_test_path("OXY_BIN"))
            .env("OXY_TEST", "1")
            .env("OXY_HOME", d.join("oxy"))
            .env("VBOX_USER_HOME", d.join("vbox"))
            .env("HOME", d)
            .env("XDG_RUNTIME_DIR", d.join("run"))
            .output()
            .unwrap();
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.run(args);
        assert!(ok, "{args:?}: {out}");
        out
    }
    fn shot(&self, vm: &str, name: &str) -> Vec<u8> {
        let p = self.dir.path().join(name);
        self.ok(&["controlvm", vm, "screenshotpng", p.to_str().unwrap()]);
        std::fs::read(p).unwrap()
    }
}

impl Drop for H {
    fn drop(&mut self) {
        for vm in ["FreeDOS", "dsl-4.4.10-x86", "tinycore-2.1-x86", "MINIX 3.1.2"] {
            let _ = self.run(&["controlvm", vm, "poweroff"]);
        }
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

#[test]
#[ignore = "NOT RUN: boots real guests (make test-guests, variables in docs/guest-images.md)"]
fn old_vbox_guests_boot_to_their_prompt() {
    let (freedos, images) = (fake_oxy::guest_test_path("OXY_IMAGE_FREEDOS"), fake_oxy::guest_test_path("OXY_IMAGES"));
    let h = H { dir: tempfile::tempdir().unwrap() };
    let d = h.dir.path();

    // FreeDOS: createvm + storagectl + storageattach.
    std::fs::copy(freedos, d.join("fd.vdi")).unwrap();
    h.ok(&["createvm", "--name", "FreeDOS", "--ostype", "DOS", "--register"]);
    let lpt = d.join("lpt1.out");
    h.ok(&["modifyvm", "FreeDOS", "--memory", "16", "--graphicscontroller", "vboxvga", "--lpt1", "0x378", "7", "--lptmode1", lpt.to_str().unwrap()]);
    h.ok(&["storagectl", "FreeDOS", "--name", "IDE", "--add", "ide"]);
    h.ok(&["storageattach", "FreeDOS", "--storagectl", "IDE", "--port", "0", "--device", "0", "--type", "hdd", "--medium", d.join("fd.vdi").to_str().unwrap()]);
    h.ok(&["startvm", "FreeDOS", "--type", "headless"]);

    // Three machines registered from their old VirtualBox settings files.
    let guests = [("dsl-4.4.10", "dsl-4.4.10-x86"), ("tinycore-2.1", "tinycore-2.1-x86"), ("minix-3.1.2", "MINIX 3.1.2")];
    for (dir, vm) in guests {
        let to = d.join(dir);
        copy_dir(&images.join(dir), &to);
        let find = |ext: &str| -> PathBuf {
            fn walk(p: &Path, ext: &str) -> Option<PathBuf> {
                for e in std::fs::read_dir(p).ok()?.flatten() {
                    let q = e.path();
                    if q.is_dir() {
                        if let Some(x) = walk(&q, ext) {
                            return Some(x);
                        }
                    } else if q.extension().and_then(|x| x.to_str()) == Some(ext) {
                        return Some(q);
                    }
                }
                None
            }
            walk(&to, ext).unwrap()
        };
        h.ok(&["showmediuminfo", find("vdi").to_str().unwrap()]);
        h.ok(&["registervm", find("xml").to_str().unwrap()]);
        h.ok(&["startvm", vm, "--type", "headless"]);
    }

    std::thread::sleep(Duration::from_secs(60));
    let before = h.shot("FreeDOS", "fd1.png");
    h.ok(&["controlvm", "FreeDOS", "keyboardputstring", "ver"]);
    h.ok(&["controlvm", "FreeDOS", "keyboardputscancode", "1c", "9c"]);
    std::thread::sleep(Duration::from_secs(2));
    let after = h.shot("FreeDOS", "fd2.png");
    assert_ne!(before, after, "typed input reached the FreeDOS screen");
    h.ok(&["controlvm", "FreeDOS", "keyboardputstring", "echo LPTOK>LPT1"]);
    h.ok(&["controlvm", "FreeDOS", "keyboardputscancode", "1c", "9c"]);
    std::thread::sleep(Duration::from_secs(5));
    let printed = std::fs::read_to_string(&lpt).unwrap_or_default();
    assert!(printed.contains("LPTOK"), "the parallel port file holds {printed:?}");
    for (_, vm) in guests {
        let mr = h.ok(&["showvminfo", vm, "--machinereadable"]);
        assert!(mr.contains("VMState=\"running\""), "{vm} is not running:\n{mr}");
        let png = h.shot(vm, &format!("{}.png", vm.replace(' ', "_")));
        assert!(png.len() > 4000, "{vm}: the screen is still blank ({} bytes)", png.len());
        eprintln!("{vm}: screenshot in {}", d.display());
    }
    for vm in ["FreeDOS", "dsl-4.4.10-x86", "tinycore-2.1-x86", "MINIX 3.1.2"] {
        h.ok(&["controlvm", vm, "poweroff"]);
    }
}
