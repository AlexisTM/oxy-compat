// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! import and export of OVF/OVA appliances. The descriptor (VirtualBox's
//! extensions included) is read and written by `vbox-settings`; the disks are
//! converted by `oxy disk convert`.

use std::path::{Path, PathBuf};

use vbox_manage::cmd::appliance as ap;
use vbox_model::*;
use vbox_settings::ovf;

use crate::api::*;
use crate::store::abs;
use crate::*;

const FILE: &str = "VBoxManageAppliance.cpp";

struct Planned {
    name: String,
    ostype: String,
    dir: PathBuf,
    /// (unit, disk ref index, target path)
    disks: Vec<(u32, usize, PathBuf)>,
}

fn plan(cx: &Cx, a: &ap::Import, app: &ovf::Appliance) -> Vec<Planned> {
    let mut out = Vec::new();
    for (i, s) in app.systems().iter().enumerate() {
        let opts = a.vsys.get(&(i as u32));
        let name = opts.and_then(|o| o.vmname.clone()).unwrap_or_else(|| s.machine.name.clone());
        let ostype = opts.and_then(|o| o.ostype.clone()).unwrap_or_else(|| s.machine.os_type.clone());
        let base = opts.and_then(|o| o.basefolder.as_deref());
        let group: Vec<String> = opts.and_then(|o| o.group.clone()).into_iter().collect();
        let settings = vm::settings_path(cx, &name, base, &group);
        let dir = settings.parent().unwrap_or(Path::new("/")).to_path_buf();
        let first_disk_unit = 4 + s.machine.hardware.network_adapters.iter().filter(|n| n.enabled).count() as u32
            + s.machine.hardware.storage_controllers.len() as u32;
        let mut disks = Vec::new();
        for (k, d) in s.disks.iter().enumerate() {
            if d.device != DeviceType::HardDisk {
                continue;
            }
            let unit = first_disk_unit + k as u32;
            let default = dir.join(Path::new(d.href.as_deref().unwrap_or("disk.vmdk")).file_name().unwrap_or_default());
            let target = opts.and_then(|o| o.units.get(&unit)).and_then(|u| u.disk.clone()).map(|p| if Path::new(&p).is_absolute() { PathBuf::from(p) } else { dir.join(p) }).unwrap_or(default);
            disks.push((unit, k, target));
        }
        out.push(Planned { name, ostype, dir, disks });
    }
    out
}

fn describe(app: &ovf::Appliance, plans: &[Planned]) -> String {
    let mut o = String::new();
    for (i, (s, p)) in app.systems().iter().zip(plans).enumerate() {
        let hw = &s.machine.hardware;
        o.push_str(&format!("Virtual system {i}:\n"));
        o.push_str(&format!(" 0: Suggested OS type: \"{}\"\n    (change with \"--vsys {i} --ostype <type>\"; use \"list ostypes\" to list all possible values)\n", p.ostype));
        o.push_str(&format!(" 1: Suggested VM name \"{}\"\n    (change with \"--vsys {i} --vmname <name>\")\n", p.name));
        o.push_str(&format!(" 2: Number of CPUs: {}\n    (change with \"--vsys {i} --cpus <n>\")\n", hw.cpu.count));
        o.push_str(&format!(" 3: Guest memory: {} MB\n    (change with \"--vsys {i} --memory <MB>\")\n", hw.memory.size_mb));
        let mut unit = 4;
        for n in hw.network_adapters.iter().filter(|n| n.enabled) {
            o.push_str(&format!(" {unit}: Network adapter: orig NAT, config 3, extra slot={};type={}\n", n.slot, n.kind.as_str()));
            unit += 1;
        }
        for c in &hw.storage_controllers {
            let label = match c.bus() {
                StorageBus::Ide => "IDE controller",
                StorageBus::Sata => "SATA controller",
                StorageBus::Scsi => "SCSI controller",
                StorageBus::Sas => "SAS controller",
                StorageBus::Floppy => "Floppy controller",
                _ => "Storage controller",
            };
            o.push_str(&format!(" {unit}: {label}, type {}\n    (disable with \"--vsys {i} --unit {unit} --ignore\")\n", c.kind.as_str()));
            unit += 1;
        }
        for (u, k, target) in &p.disks {
            let d = &s.disks[*k];
            let ctl = s.machine.hardware.storage_controllers.iter().position(|c| c.name == d.controller).map(|x| x + 4 + hw.network_adapters.iter().filter(|n| n.enabled).count()).unwrap_or(0);
            o.push_str(&format!(
                " {u}: Hard disk image: source image={}, target path={}, controller={ctl};channel={}\n    (change target path with \"--vsys {i} --unit {u} --disk path\";\n    disable with \"--vsys {i} --unit {u} --ignore\")\n",
                d.href.as_deref().unwrap_or(""),
                target.display(),
                d.port
            ));
        }
    }
    o
}

pub fn import(cx: &mut Cx, a: &ap::Import) -> Res {
    if a.cloud {
        return Err(cx.fail("Cloud import is not supported by this VBoxManage"));
    }
    let path = abs(&a.ovf);
    cx.err_text("0%...10%...20%...30%...40%...50%...60%...70%...80%...90%...100%\n");
    cx.out(format!("Interpreting {}...\n", path.display()));
    let r = ovf::import(&path, &ovf::ImportOptions::default()).map_err(VError::from);
    let app = cx.check(r, Site::new("ApplianceWrap", "IAppliance", "Read(Bstr(pszAbsFilePath).raw(), progressRead.asOutParam())", FILE, 400))?;
    cx.out("OK.\n");
    let plans = plan(cx, a, &app);
    cx.out(describe(&app, &plans));
    if a.dry_run {
        return Ok(());
    }
    let keep_macs = a.options.iter().any(|o| format!("{o:?}").contains("KeepAllMacs"));
    let mut res: VResult<()> = Ok(());
    let mut created = Vec::new();
    for (s, p) in app.systems().iter().zip(&plans) {
        let mut made: Vec<(PathBuf, Uuid)> = Vec::new();
        let r: VResult<()> = (|| {
            std::fs::create_dir_all(&p.dir).map_err(|e| file_error(e.to_string()))?;
            let tmp = p.dir.join(".import");
            let extracted = ovf::extract_disks(&app, &tmp)?;
            let mut m = s.machine.clone();
            m.uuid = Uuid::new_v4();
            m.name = p.name.clone();
            m.os_type = p.ostype.clone();
            m.media = MediaRegistry::default();
            if !keep_macs {
                for n in m.hardware.network_adapters.iter_mut() {
                    n.mac_address = vbox_model::profile::generate_mac();
                }
            }
            for (_, k, target) in &p.disks {
                let d = &s.disks[*k];
                let Some(src) = d.href.as_ref().and_then(|h| extracted.iter().find(|x| &x.href == h)).map(|x| x.path.clone()) else { continue };
                let fmt = match target.extension().and_then(|e| e.to_str()).unwrap_or("vdi") {
                    "vmdk" => "vmdk",
                    "vhd" => "vhd",
                    "qcow2" => "qcow2",
                    _ => "vdi",
                };
                let ts = target.display().to_string();
                cx.oxy.convert_package_disk(&src, &tmp, target, &["--format", fmt])?;
                let _ = std::fs::remove_file(&src);
                let nu = crate::media::file_uuid(cx, target).filter(|u| *u != d.medium).unwrap_or_else(Uuid::new_v4);
                cx.store.add_medium(DeviceType::HardDisk, Medium::new(nu, ts, fmt.to_ascii_uppercase()), None);
                made.push((target.clone(), nu));
                for c in m.hardware.storage_controllers.iter_mut() {
                    for at in c.attachments.iter_mut() {
                        if at.medium == Some(d.medium) {
                            at.medium = Some(nu);
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&tmp);
            for c in m.hardware.storage_controllers.iter_mut() {
                c.attachments.retain(|at| at.kind != DeviceType::HardDisk || at.medium.is_some_and(|u| cx.store.medium(&u).is_some()));
            }
            cx.store.save_global()?;
            let settings = p.dir.join(format!("{}.vbox", p.name));
            cx.store.save_machine(&m, &settings)?;
            cx.store.register(m.uuid, &settings)?;
            let mut vm = Vm { m, path: settings, link: None, engine: None };
            cx.push(&mut vm)?;
            created.push(vm.m.name.clone());
            Ok(())
        })();
        if r.is_err() {
            let _ = std::fs::remove_dir_all(p.dir.join(".import"));
            if !cx.store.cfg().machines.iter().any(|m| Path::new(&m.settings_file).starts_with(&p.dir)) {
                for (f, u) in &made {
                    let _ = std::fs::remove_file(f);
                    cx.store.remove_medium(u);
                }
                let _ = cx.store.save_global();
            }
            let _ = std::fs::remove_dir(&p.dir);
            res = r;
            break;
        }
    }
    cx.progress_done(res.as_ref().map(|_| ()));
    match res {
        Ok(()) => {
            cx.out("Successfully imported the appliance.\n");
            Ok(())
        }
        Err(e) => {
            cx.error("Appliance import failed");
            cx.com_error(&e, &Site::new("ApplianceWrap", "IAppliance", "ImportMachines(ComSafeArrayAsInParam(options), progress.asOutParam())", FILE, 1200));
            Err(Exit::FAILURE)
        }
    }
}

pub fn export(cx: &mut Cx, a: &ap::Export) -> Res {
    let out = abs(&a.output);
    let mut vms = Vec::new();
    for n in &a.machines {
        vms.push(cx.vm(n, Site::find_machine(FILE, 1500))?);
    }
    let tmp = out.parent().unwrap_or(Path::new(".")).join(format!(".export-{}", std::process::id()));
    let r: VResult<ovf::ExportReport> = (|| {
        std::fs::create_dir_all(&tmp).map_err(|e| file_error(e.to_string()))?;
        let mut disks = Vec::new();
        for vm in &vms {
            for c in &vm.m.hardware.storage_controllers {
                for at in c.attachments.iter().filter(|x| x.kind == DeviceType::HardDisk) {
                    let Some(u) = at.medium else { continue };
                    let Some(loc) = cx.store.location(&vm.m, &u) else { continue };
                    let dst = tmp.join(format!("{}-disk{}.vmdk", vm.m.name.replace(' ', "_"), disks.len() + 1));
                    let ds = dst.display().to_string();
                    cx.oxy.run(&["disk", "convert", &loc, &ds, "--format", "vmdk", "--variant", "stream"])?;
                    let cap = cx.oxy.run(&["disk", "show", &ds]).ok().and_then(|v| v.get("size").and_then(|s| s.as_u64()));
                    disks.push(ovf::ExportDisk { medium: u, source: dst, capacity: cap });
                }
            }
        }
        let mut systems: Vec<ovf::ExportSystem> = vms.iter().map(|v| ovf::ExportSystem::new(&v.m)).collect();
        for (i, s) in systems.iter_mut().enumerate() {
            if let Some(o) = a.vsys.get(&(i as u32)) {
                if let Some(v) = &o.product {
                    s.product.product = v.clone();
                }
                if let Some(v) = &o.vendor {
                    s.product.vendor = v.clone();
                }
                if let Some(v) = &o.version {
                    s.product.version = v.clone();
                }
            }
        }
        let opts = ovf::ExportOptions { manifest: if a.manifest { Some(ovf::ManifestAlgorithm::Sha256) } else { None }, ..Default::default() };
        let rep = if out.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("ova")) {
            ovf::export_ova(&systems, &disks, &out, &opts)?
        } else {
            ovf::export_ovf(&systems, &disks, &out, &opts)?
        };
        Ok(rep)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    cx.progress_done(r.as_ref().map(|_| ()));
    match r {
        Ok(_) => {
            cx.out(format!("Successfully exported {} machine(s).\n", vms.len()));
            Ok(())
        }
        Err(e) => {
            cx.com_error(&e, &Site::new("ApplianceWrap", "IAppliance", "Write(Bstr(strOvfFormat).raw(), ComSafeArrayAsInParam(options), Bstr(pszAbsFilePath).raw(), progress.asOutParam())", FILE, 1800));
            Err(Exit::FAILURE)
        }
    }
}
