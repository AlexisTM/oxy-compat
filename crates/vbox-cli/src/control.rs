// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! startvm, controlvm, discardstate, snapshot.

use serde_json::Value;
use vbox_manage::cmd::control as ct;
use vbox_manage::cmd::vm as cv;
use vbox_model::*;

use crate::api::*;
use crate::*;

const FILE: &str = "VBoxManageControlVM.cpp";
const SFILE: &str = "VBoxManageSnapshot.cpp";

fn need_engine(cx: &mut Cx, vm: &Vm, site: &Site) -> Result<String, Exit> {
    match vm.engine_ref() {
        Some(e) => Ok(e.to_string()),
        None => {
            let e = vm_state(format!("Machine '{}' is not currently running", vm.m.name));
            cx.com_error(&e, site);
            Err(Exit::FAILURE)
        }
    }
}

pub fn startvm(cx: &mut Cx, a: &cv::StartVm) -> Res {
    let mut worst = Ok(());
    for name in &a.vms {
        let r = start_one(cx, name, a);
        if r.is_err() {
            worst = r;
        }
    }
    worst
}

fn start_one(cx: &mut Cx, name: &str, a: &cv::StartVm) -> Res {
    if let Some(p) = &a.password {
        let pw = match crate::encrypt::read_password(p) {
            Ok(pw) => pw,
            Err(e) => return Err(cx.fail(e.message)),
        };
        let id = a.password_id.clone().unwrap_or_default();
        cx.store.passwords.insert(id, pw);
    }
    let site = Site::machine("LaunchVMProcess(a->session, sessionType.raw(), ComSafeArrayAsInParam(aBstrEnv), progress.asOutParam())", "VBoxManageMisc.cpp", 820);
    let mut vm = cx.vm(name, Site::find_machine("VBoxManageMisc.cpp", 790))?;
    if vm.is_running() {
        let e = vm_state(format!("The machine '{}' is already locked by a session (or being locked or unlocked)", vm.m.name));
        cx.com_error(&e, &site);
        return Err(Exit::FAILURE);
    }
    let r = cx.push(&mut vm);
    cx.check(r, site.clone())?;
    let eng = vm.engine_ref().unwrap_or_default().to_string();
    cx.out(format!("Waiting for VM \"{}\" to power on...\n", name));
    let key = vm.m.encryption.key_id.clone();
    let r = match cx.store.passwords.get(&key).filter(|_| vm.m.encryption.is_encrypted()).cloned() {
        Some(pw) => crate::encrypt::with_password_file(&pw, |f| cx.oxy.run(&["start", &eng, "--no-wait", "--password-file", f]).map_err(VError::from)),
        None => cx.oxy.start(&eng).map_err(VError::from),
    };
    let started = match r {
        Ok(v) => v,
        Err(e) => {
            cx.com_error(&e, &site);
            return Err(Exit::FAILURE);
        }
    };
    for w in started.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        cx.warning(w);
    }
    cx.out(format!("VM \"{}\" has been successfully started.\n", name));
    if wants_window(cx, &vm, a)
        && let Err(why) = cx.oxy.open_screen(&eng)
    {
        cx.warning(format!("the machine runs without a window: {why}. `--type headless` asks for none"));
    }
    Ok(())
}

/// The window `startvm` opens: what the command asks for, else the machine's default, else the
/// system's, else a window.
fn wants_window(cx: &Cx, vm: &Vm, a: &cv::StartVm) -> bool {
    let kind = match &a.session_type {
        Some(cv::SessionType::Gui) => return true,
        Some(cv::SessionType::Headless | cv::SessionType::Capture) => return false,
        Some(cv::SessionType::Other(t)) => t.clone(),
        None => {
            let own = vm.m.extra_data.get(&format!("{}DefaultFrontend", modifyvm::HIDDEN_PREFIX)).filter(|f| !f.is_empty());
            own.unwrap_or(&cx.store.cfg().system_properties.default_frontend).clone()
        }
    };
    !matches!(kind.to_ascii_lowercase().as_str(), "headless" | "capture")
}

fn nat_rule(r: &ct::NatRule) -> PortForward {
    PortForward {
        name: r.name.clone(),
        protocol: if r.proto == ct::NatProtocol::Udp { NatProtocol::Udp } else { NatProtocol::Tcp },
        host_ip: r.host_ip.clone(),
        host_port: r.host_port,
        guest_ip: r.guest_ip.clone(),
        guest_port: r.guest_port,
    }
}

pub fn controlvm(cx: &mut Cx, a: &ct::ControlVm) -> Res {
    use ct::ControlVmAction as A;
    let mut vm = cx.vm(&a.vm, Site::find_machine(FILE, 470))?;
    let site = Site::console(a.subcommand.to_string(), FILE, 500);
    if let Some(w) = &a.warning {
        cx.warning(w.clone());
    }
    let running = vm.is_running();
    let changes_settings = matches!(
        a.action,
        A::NatPfAdd { .. } | A::NatPfDelete { .. } | A::Nic { .. } | A::SetLinkState { .. } | A::CpuExecutionCap(_) | A::GuestMemoryBalloon(_)
            | A::PlugCpu(_) | A::UnplugCpu(_) | A::AutostartEnabled(_) | A::AutostartDelay(_) | A::ClipboardMode(_) | A::Vrde(_) | A::VrdePort(_)
    );
    if !running && !changes_settings {
        let e = vm_state(format!("Machine '{}' is not currently running", vm.m.name));
        cx.com_error(&e, &Site::machine("LockMachine(a->session, LockType_Shared)", FILE, 480));
        return Err(Exit::FAILURE);
    }
    if !running {
        let e = vm_state(format!("Machine '{}' is not currently running", vm.m.name));
        cx.com_error(&e, &Site::machine("LockMachine(a->session, LockType_Shared)", FILE, 480));
        return Err(Exit::FAILURE);
    }
    let eng = need_engine(cx, &vm, &site)?;
    let r: VResult<()> = match &a.action {
        A::Pause => cx.oxy.run(&["pause", &eng]).map(|_| ()).map_err(Into::into),
        A::Resume => cx.oxy.run(&["resume", &eng]).map(|_| ()).map_err(Into::into),
        A::Reset => cx.oxy.run(&["reset", &eng]).map(|_| ()).map_err(Into::into),
        A::PowerOff => {
            let r = cx.oxy.stop(&eng, true, None).map(|_| ()).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            r
        }
        A::SaveState => {
            let r = cx.oxy.run(&["save", &eng]).map(|_| ()).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            r
        }
        A::AcpiPowerButton | A::Shutdown { force: false } => cx.oxy.run(&["stop", &eng, "--no-wait"]).map(|_| ()).map_err(Into::into),
        A::Shutdown { force: true } => cx.oxy.stop(&eng, true, None).map(|_| ()).map_err(Into::into),
        // The guest starts anew in the same VM process, as with VirtualBox.
        A::Reboot { force: true } => cx.oxy.run(&["reset", &eng]).map(|_| ()).map_err(Into::into),
        A::Reboot { force: false } => match cx.store.passwords.get(&vm.m.encryption.key_id).filter(|_| vm.m.encryption.is_encrypted()).cloned() {
            Some(pw) => crate::encrypt::with_password_file(&pw, |f| cx.oxy.run(&["restart", &eng, "--password-file", f]).map(|_| ()).map_err(VError::from)),
            None => cx.oxy.run(&["restart", &eng]).map(|_| ()).map_err(Into::into),
        },
        A::AcpiSleepButton => Err(not_supported("The engine has no sleep button")),
        A::KeyboardPutScancode(codes) => {
            let hex: Vec<String> = codes.iter().map(|c| format!("{c:02x}")).collect();
            let mut args = vec!["key", eng.as_str(), "--scancode"];
            args.extend(hex.iter().map(String::as_str));
            cx.oxy.run(&args).map(|_| ()).map_err(Into::into)
        }
        A::KeyboardPutString(words) => {
            let text = words.join(" ");
            cx.oxy.run_text(&["type", &eng], &[&text]).map(|_| ()).map_err(Into::into)
        }
        A::KeyboardPutFile(f) => match std::fs::read_to_string(store::abs(f)) {
            Ok(t) => cx.oxy.run_text(&["type", &eng], &[&t]).map(|_| ()).map_err(Into::into),
            Err(e) => Err(file_error(e.to_string())),
        },
        A::ScreenshotPng { file, .. } => {
            let p = store::abs(file).display().to_string();
            cx.oxy.run(&["screen", &eng, "--png", &p]).map(|_| ()).map_err(Into::into)
        }
        A::NatPfAdd { nic, rule } => {
            let slot = nic.saturating_sub(1);
            match vm.m.hardware.adapter_mut(slot) {
                Some(n) if n.nat.port_forwards.iter().any(|r| r.name == rule.name) => {
                    Err(invalid_arg("A NAT rule of this name already exists"))
                }
                Some(n) => {
                    n.nat.port_forwards.push(nat_rule(rule));
                    cx.sync(&mut vm)
                }
                None => Err(invalid_arg("Invalid NIC number")),
            }
        }
        A::NatPfDelete { nic, name } => {
            let slot = nic.saturating_sub(1);
            match vm.m.hardware.adapter_mut(slot) {
                Some(n) if n.nat.port_forwards.iter().any(|r| &r.name == name) => {
                    n.nat.port_forwards.retain(|r| &r.name != name);
                    cx.sync(&mut vm)
                }
                _ => Err(invalid_arg("A NAT rule of this name does not exist")),
            }
        }
        A::SetLinkState { nic, connected } => match vm.m.hardware.adapter_mut(nic.saturating_sub(1)) {
            Some(n) => {
                n.cable_connected = *connected;
                cx.sync(&mut vm)
            }
            None => Err(invalid_arg("Invalid NIC number")),
        },
        A::Nic { nic, attachment } => match vm.m.hardware.adapter_mut(nic.saturating_sub(1)) {
            Some(n) => {
                let before = n.clone();
                match attachment {
                    ct::NicAttachment::Null => n.attachment = NetworkAttachmentType::Null,
                    ct::NicAttachment::Nat(net) => {
                        n.attachment = NetworkAttachmentType::Nat;
                        if let Some(x) = net {
                            n.nat.network = x.clone();
                        }
                    }
                    ct::NicAttachment::Bridged(i) => {
                        n.attachment = NetworkAttachmentType::Bridged;
                        n.bridged_interface = i.clone();
                    }
                    ct::NicAttachment::Intnet(i) => {
                        n.attachment = NetworkAttachmentType::Internal;
                        n.internal_network = i.clone();
                    }
                    ct::NicAttachment::HostOnly(i) => {
                        n.attachment = NetworkAttachmentType::HostOnly;
                        n.host_only_interface = i.clone();
                    }
                    ct::NicAttachment::Generic(d) => {
                        n.attachment = NetworkAttachmentType::Generic;
                        n.generic_driver = d.clone();
                    }
                    ct::NicAttachment::NatNetwork(i) => {
                        n.attachment = NetworkAttachmentType::NatNetwork;
                        n.nat_network = i.clone();
                    }
                }
                // An adapter started on a host tap queue cannot be moved while the machine runs.
                let r = cx.sync(&mut vm);
                if r.is_err() && let Some(n) = vm.m.hardware.adapter_mut(nic.saturating_sub(1)) {
                    *n = before;
                    let _ = cx.store.save_machine(&vm.m, &vm.path);
                }
                r
            }
            None => Err(invalid_arg("Invalid NIC number")),
        },
        A::PlugCpu(n) | A::UnplugCpu(n) => {
            let on = matches!(a.action, A::PlugCpu(_));
            let pair = format!("cpu.{n}.online={on}");
            let r = cx.oxy.set(&eng, &[pair]).map(|_| ()).map_err(VError::from);
            if r.is_ok() {
                let att = &mut vm.m.hardware.cpu.attached;
                if on {
                    if !att.contains(n) {
                        att.push(*n);
                    }
                } else {
                    att.retain(|x| x != n);
                }
                let _ = cx.store.save_machine(&vm.m, &vm.path);
            }
            r
        }
        A::CpuExecutionCap(c) => {
            vm.m.hardware.cpu.execution_cap = *c;
            cx.sync(&mut vm)
        }
        A::GuestMemoryBalloon(mb) => {
            let r = cx.oxy.set(&eng, &[format!("balloon.target={}M", mb)]).map(|_| ()).map_err(VError::from);
            if r.is_ok() {
                vm.m.hardware.memory_balloon_mb = *mb;
                let _ = cx.store.save_machine(&vm.m, &vm.path);
            }
            r
        }
        A::ClipboardMode(m) => {
            vm.m.hardware.clipboard_mode = match m {
                ct::ClipboardMode::Disabled => TransferMode::Disabled,
                ct::ClipboardMode::HostToGuest => TransferMode::HostToGuest,
                ct::ClipboardMode::GuestToHost => TransferMode::GuestToHost,
                ct::ClipboardMode::Bidirectional => TransferMode::Bidirectional,
            };
            cx.sync(&mut vm)
        }
        A::SetVideoModeHint { width, height, display, enabled, .. } => {
            let model = vm.engine.as_ref().and_then(|e| e.pointer("/spec/display/model")).and_then(Value::as_str).unwrap_or("vga");
            if model != "virtio-gpu" {
                Err(not_supported("The guest sees a standard VGA adapter, which takes no hint: choose the mode inside the guest. A current Linux guest with the graphics controller VMSVGA gets an adapter that does with --accelerate3d on or --monitorcount above 1"))
            } else if *display != 0 || !enabled {
                Err(not_supported("The engine takes a mode for the first monitor only, and switches none off"))
            } else {
                cx.oxy.set(&eng, &[format!("display.mode={width}x{height}")]).map(|_| ()).map_err(Into::into)
            }
        }
        A::WebcamAttach { path, settings } => webcam_attach(cx, &vm, &eng, path, settings),
        A::WebcamDetach { path } => match webcam(&vm) {
            Some(at) if path.is_empty() || camera_path(path) == camera_path(&at) => cx.oxy.set(&eng, &["camera.enabled=false".into()]).map(|_| ()).map_err(Into::into),
            _ => Err(not_found(format!("The webcam '{path}' is not attached to this machine"))),
        },
        A::WebcamList => {
            if let Some(p) = webcam(&vm) {
                cx.out(format!("{p}\n"));
            }
            Ok(())
        }
        A::AutostartEnabled(b) => {
            vm.m.autostart.enabled = *b;
            cx.sync(&mut vm)
        }
        A::AutostartDelay(d) => {
            vm.m.autostart.delay = *d;
            cx.store.save_machine(&vm.m, &vm.path)
        }
        A::UsbAttach { device, .. } | A::UsbDetach { device, .. } => {
            let attach = matches!(a.action, A::UsbAttach { .. });
            let addr = match device {
                ct::UsbDevice::Address(addr) => Ok(addr.clone()),
                ct::UsbDevice::Uuid(u) => {
                    let want = u.to_string();
                    crate::usb::host_devices(cx).into_iter().find(|d| d.id.eq_ignore_ascii_case(&want)).map(|d| d.address).ok_or_else(|| {
                        not_found(if attach {
                            format!("USB device with UUID {{{want}}} is not currently attached to this host")
                        } else {
                            format!("USB device with UUID {{{want}}} is not attached to this VM")
                        })
                    })
                }
            };
            addr.and_then(|addr| {
                cx.oxy.run(&["usb", if attach { "attach" } else { "detach" }, &eng, &addr])?;
                if attach {
                    session_only_usb(cx, &eng, &addr)?;
                }
                Ok(())
            })
        }
        A::Vrde(_) | A::VrdePort(_) => Err(not_supported("The screen server of a running machine cannot be changed; use modifyvm while it is off")),
        other => Err(not_supported(format!("controlvm {} is not available with the oxy engine ({other:?})", a.subcommand).split(" (").next().unwrap_or("").to_string())),
    };
    cx.check(r, site)
}

pub fn discardstate(cx: &mut Cx, a: &cv::DiscardState) -> Res {
    let vm = cx.vm(&a.vm, Site::find_machine("VBoxManageMisc.cpp", 900))?;
    let site = Site::machine("DiscardSavedState(true)", "VBoxManageMisc.cpp", 920);
    if vm.state() != "saved" {
        let e = vm_state(format!("Cannot discard the saved state as the machine is not in the saved state (machine state: {})", vm.vbox_state().as_str()));
        cx.com_error(&e, &site);
        return Err(Exit::FAILURE);
    }
    let eng = need_engine(cx, &vm, &site)?;
    let r = cx.oxy.stop(&eng, true, None).map(|_| ()).map_err(VError::from);
    cx.check(r, site)
}

fn engine_snapshots(cx: &Cx, eng: &str) -> Vec<Value> {
    cx.oxy.run(&["snapshot", "ls", eng]).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn snap_uuid(id: &str) -> Uuid {
    store::parse_uuid(id).unwrap_or_else(|| {
        let mut b = [0u8; 16];
        for (i, c) in id.bytes().enumerate() {
            b[i % 16] ^= c.wrapping_mul(31).wrapping_add(i as u8);
        }
        Uuid::from_bytes(b)
    })
}

/// The engine's snapshot tree as the model's, keeping each snapshot's settings.
fn mirror_snapshots(cx: &Cx, vm: &mut Vm) {
    let Some(eng) = vm.engine_ref().map(str::to_string) else { return };
    let tree = engine_snapshots(cx, &eng);
    let mut old: Vec<Snapshot> = Vec::new();
    if let Some(s) = &vm.m.snapshot {
        s.for_each(&mut |x: &Snapshot| old.push(Snapshot { children: Vec::new(), ..x.clone() }));
    }
    fn conv(v: &Value, old: &[Snapshot], hw: &Hardware, current: &mut Option<Uuid>) -> Snapshot {
        let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
        let u = snap_uuid(id);
        let prev = old.iter().find(|o| o.uuid == u);
        if v.get("current").and_then(Value::as_bool) == Some(true) {
            *current = Some(u);
        }
        Snapshot {
            uuid: u,
            name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
            description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
            timestamp: v.get("created").and_then(Value::as_str).unwrap_or_default().to_string(),
            state_file: if v.get("memory").and_then(Value::as_bool) == Some(true) { "memory.state".into() } else { String::new() },
            hardware: prev.map(|p| p.hardware.clone()).unwrap_or_else(|| hw.clone()),
            children: v.get("children").and_then(Value::as_array).map(|c| c.iter().map(|x| conv(x, old, hw, current)).collect()).unwrap_or_default(),
            ..Snapshot::default()
        }
    }
    let mut current = None;
    let roots: Vec<Snapshot> = tree.iter().map(|t| conv(t, &old, &vm.m.hardware, &mut current)).collect();
    vm.m.snapshot = roots.into_iter().next().map(Box::new);
    vm.m.current_snapshot = current;
}

fn find_snap<'a>(m: &'a Machine, key: &str) -> Option<&'a Snapshot> {
    let mut found = None;
    if let Some(s) = &m.snapshot {
        s.for_each(&mut |x: &Snapshot| {
            if found.is_none() && (x.name == key || store::parse_uuid(key) == Some(x.uuid)) {
                found = Some(x);
            }
        });
    }
    found
}

pub fn snapshot(cx: &mut Cx, a: &ct::Snapshot) -> Res {
    use ct::SnapshotAction as S;
    let mut vm = cx.vm(&a.vm, Site::find_machine(SFILE, 430))?;
    let site = Site::machine("TakeSnapshot", SFILE, 500);
    let Some(eng) = vm.engine_ref().map(str::to_string) else {
        let e = vm_state("The machine has no engine counterpart");
        cx.com_error(&e, &site);
        return Err(Exit::FAILURE);
    };
    mirror_snapshots(cx, &mut vm);
    match &a.action {
        S::Take { name, description, live, .. } => {
            let mut args = vec!["snapshot", eng.as_str()];
            if let Some(d) = description {
                args.push("--description");
                args.push(d);
            }
            if *live || vm.is_running() {
                args.push("--memory");
            }
            let r = cx.oxy.run_text(&args, &[name]).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            let v = cx.check(r, Site::machine("TakeSnapshot(Bstr(name).raw(), Bstr(desc).raw(), fPause, bstrSnapshotId.asOutParam(), progress.asOutParam())", SFILE, 520))?;
            mirror_snapshots(cx, &mut vm);
            let _ = cx.store.save_machine(&vm.m, &vm.path);
            let id = v.get("id").and_then(Value::as_str).map(snap_uuid).or(vm.m.current_snapshot).unwrap_or_default();
            cx.out(format!("Snapshot taken. UUID: {id}\n"));
            Ok(())
        }
        S::Delete(n) => {
            let Some(s) = find_snap(&vm.m, n).cloned() else {
                let e = not_found(format!("Could not find a snapshot named '{n}'"));
                cx.com_error(&e, &Site::machine("FindSnapshot(Bstr(a->argv[2]).raw(), pSnapshot.asOutParam())", SFILE, 560));
                return Err(Exit::FAILURE);
            };
            let sname = engine_snap_name(cx, &eng, &s);
            let r = cx.oxy.run_text(&["snapshot", "rm", "-y"], &[&eng, &sname]).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            cx.check(r, Site::machine("DeleteSnapshot(bstrSnapGuid.raw(), progress.asOutParam())", SFILE, 570))?;
            mirror_snapshots(cx, &mut vm);
            let _ = cx.store.save_machine(&vm.m, &vm.path);
            Ok(())
        }
        S::Restore(n) | S::ShowVmInfo(n) if find_snap(&vm.m, n).is_none() => {
            let e = not_found(format!("Could not find a snapshot named '{n}'"));
            cx.com_error(&e, &Site::machine("FindSnapshot(Bstr(a->argv[2]).raw(), pSnapshot.asOutParam())", SFILE, 600));
            Err(Exit::FAILURE)
        }
        S::Restore(n) => {
            let s = find_snap(&vm.m, n).cloned().unwrap_or_default();
            cx.out(format!("Restoring snapshot '{}' ({})\n", s.name, s.uuid));
            let r = cx.oxy.run_text(&["rollback", "-y"], &[&eng, &engine_snap_name(cx, &eng, &s)]).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            cx.check(r, Site::machine("RestoreSnapshot(pSnapshot, progress.asOutParam())", SFILE, 610))?;
            // The engine's disks are others now: layers over the snapshot's.
            vm.engine = cx.engine_of(&vm.m.uuid).map(|x| x.1);
            vm.m.hardware = s.hardware.clone();
            mirror_snapshots(cx, &mut vm);
            let r = cx.sync(&mut vm);
            cx.check(r, Site::machine("RestoreSnapshot", SFILE, 610))
        }
        S::RestoreCurrent => {
            let Some(cur) = vm.m.current_snapshot.and_then(|u| find_snap(&vm.m, &u.to_string()).cloned()) else {
                let e = invalid_arg("This machine does not have any snapshots");
                cx.com_error(&e, &Site::machine("COMGETTER(CurrentSnapshot)(pSnapshot.asOutParam())", SFILE, 630));
                return Err(Exit::FAILURE);
            };
            cx.out(format!("Restoring snapshot '{}' ({})\n", cur.name, cur.uuid));
            let r = cx.oxy.run_text(&["rollback", "-y"], &[&eng, &engine_snap_name(cx, &eng, &cur)]).map_err(VError::from);
            cx.progress_done(r.as_ref().map(|_| ()));
            cx.check(r, Site::machine("RestoreSnapshot(pSnapshot, progress.asOutParam())", SFILE, 640))?;
            // The engine's disks are others now: layers over the snapshot's.
            vm.engine = cx.engine_of(&vm.m.uuid).map(|x| x.1);
            vm.m.hardware = cur.hardware.clone();
            let r = cx.sync(&mut vm);
            cx.check(r, Site::machine("RestoreSnapshot", SFILE, 640))
        }
        S::Edit(ops) => {
            let target = ops.iter().find_map(|o| match o {
                ct::SnapshotEditOp::Select(n) => Some(n.clone()),
                _ => None,
            });
            let target = target.or_else(|| vm.m.current_snapshot.map(|u| u.to_string()));
            let Some(s) = target.and_then(|t| find_snap(&vm.m, &t).cloned()) else {
                return Err(cx.fail("Could not find the snapshot to edit"));
            };
            let sname = engine_snap_name(cx, &eng, &s);
            let mut args = vec!["snapshot".to_string(), "edit".into()];
            for o in ops {
                match o {
                    ct::SnapshotEditOp::Rename(n) => args.extend(["--name".into(), n.clone()]),
                    ct::SnapshotEditOp::Describe(d) => args.extend(["--description".into(), d.clone()]),
                    _ => {}
                }
            }
            let a2: Vec<&str> = args.iter().map(String::as_str).collect();
            let r = cx.oxy.run_text(&a2, &[&eng, &sname]).map(|_| ()).map_err(VError::from);
            cx.check(r, Site::new("SnapshotWrap", "ISnapshot", "COMSETTER(Name)(Bstr(a->argv[4]).raw())", SFILE, 700))?;
            mirror_snapshots(cx, &mut vm);
            let r = cx.store.save_machine(&vm.m, &vm.path);
            cx.check(r, Site::machine("SaveSettings()", SFILE, 710))
        }
        S::ShowVmInfo(n) => {
            let s = find_snap(&vm.m, n).cloned().unwrap_or_default();
            info::show_snapshot(cx, &vm, &s);
            Ok(())
        }
        S::List(details) => {
            let Some(root) = vm.m.snapshot.as_deref() else {
                cx.out("This machine does not have any snapshots\n");
                return Err(Exit::FAILURE);
            };
            fn tree(s: &Snapshot) -> vbox_manage::output::snapshot::Snapshot {
                vbox_manage::output::snapshot::Snapshot {
                    name: s.name.clone(),
                    uuid: s.uuid.to_string(),
                    description: s.description.clone(),
                    children: s.children.iter().map(tree).collect(),
                }
            }
            let mut out = String::new();
            let cur = vm.m.current_snapshot.map(|u| u.to_string());
            vbox_manage::output::snapshot::show_snapshots(&mut out, &tree(root), cur.as_deref(), *details == ct::SnapshotListDetails::MachineReadable);
            cx.out(out);
            Ok(())
        }
        S::Dump => Err(cx.fail("snapshot dump is not available with the oxy engine")),
    }
}

/// The engine's name of a snapshot, found by its id.
fn engine_snap_name(cx: &Cx, eng: &str, s: &Snapshot) -> String {
    fn walk(v: &[Value], u: &Uuid) -> Option<String> {
        for x in v {
            if snap_uuid(x.get("id").and_then(Value::as_str).unwrap_or_default()) == *u {
                return x.get("name").and_then(Value::as_str).map(str::to_string);
            }
            if let Some(n) = x.get("children").and_then(Value::as_array).and_then(|c| walk(c, u)) {
                return Some(n);
            }
        }
        None
    }
    walk(&engine_snapshots(cx, eng), &s.uuid).unwrap_or_else(|| s.name.clone())
}

/// A device given with `controlvm usbattach` lasts for the session: it never
/// keeps the machine from starting later.
fn session_only_usb(cx: &Cx, eng: &str, addr: &str) -> VResult<()> {
    let v = cx.oxy.show(eng)?;
    let usb = v.get("spec").and_then(|s| s.get("usb")).and_then(Value::as_object).cloned().unwrap_or_default();
    for (k, item) in usb.iter().filter(|(k, _)| k.parse::<usize>().is_ok()) {
        if item.get("host").and_then(Value::as_str) == Some(addr) {
            cx.oxy.set(eng, &[format!("usb.{k}.optional=true")])?;
        }
    }
    Ok(())
}

/// The host camera a running machine has, as `webcam list` shows it.
fn webcam(vm: &Vm) -> Option<String> {
    let c = vm.engine.as_ref()?.pointer("/spec/camera")?;
    let on = c.get("enabled").and_then(Value::as_bool) == Some(true);
    on.then(|| c.get("device").and_then(Value::as_str).unwrap_or(".0").to_string())
}

/// The device of a webcam: a path, or the alias `list webcams` gives. The default one has none.
fn camera_path(path: &str) -> Option<String> {
    let alias = path.strip_prefix('.').and_then(|n| n.parse::<usize>().ok());
    match alias {
        Some(0) => None,
        Some(n) => Some(usb::webcams().get(n - 1).map_or_else(|| path.to_string(), |c| c.path.clone())),
        None => Some(path.to_string()).filter(|p| !p.is_empty()),
    }
}

fn webcam_attach(cx: &mut Cx, vm: &Vm, eng: &str, path: &str, settings: &str) -> VResult<()> {
    if vm.engine.as_ref().and_then(|e| e.pointer("/spec/usb/controller")).and_then(Value::as_str).unwrap_or("none") == "none" {
        return Err(vm_state("The webcam is a USB device and the machine has no USB controller: power it off and use `modifyvm --usb-xhci on`"));
    }
    if webcam(vm).is_some() {
        return Err(VError::new(ResultCode::ObjectInUse, "The engine gives a machine one webcam, and it has one already"));
    }
    if !settings.is_empty() {
        cx.warning(format!("webcam settings \"{settings}\": the engine takes none, the guest chooses among what the camera offers"));
    }
    let mut pairs = vec!["camera.enabled=true".to_string()];
    pairs.extend(camera_path(path).map(|p| format!("camera.device={p}")));
    cx.oxy.set(eng, &pairs)?;
    Ok(())
}
