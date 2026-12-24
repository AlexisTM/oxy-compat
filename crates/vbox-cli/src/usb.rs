// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! usbfilter, bandwidthctl and `list usbhost`: host USB devices and disk
//! rate limits on the engine's `oxy usb` and `disk.<n>.bps`.

use serde_json::Value;
use vbox_manage::cmd::control::{BandwidthCtl, BandwidthCtlAction, BandwidthGroupType as BwKind};
use vbox_manage::cmd::net::{UsbFilter, UsbFilterAction as Act, UsbFilterSpec, UsbFilterTarget};
use vbox_manage::output::list as lo;
use vbox_manage::output::showvminfo as si;
use vbox_model::{BandwidthGroup, BandwidthGroupType, UsbDeviceFilter, UsbFilterAction};

use crate::api::*;
use crate::*;

/// Host USB devices as `list usbhost` shows them; the address is the
/// engine's port path, which `controlvm usbattach` takes.
pub fn host_devices(cx: &Cx) -> Vec<lo::HostUsbDevice> {
    let list = cx.oxy.run(&["usb", "ls"]).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let mut out = Vec::new();
    for d in list.iter().filter(|d| d.get("hub").and_then(Value::as_bool) != Some(true)) {
        let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let id = s("id");
        let (v, p) = id.split_once(':').unwrap_or(("0", "0"));
        let port = s("port");
        let mut uuid = [0u8; 16];
        for (i, b) in format!("{id}@{port}").bytes().enumerate() {
            uuid[i % 16] = uuid[i % 16].wrapping_mul(31).wrapping_add(b);
        }
        out.push(lo::HostUsbDevice {
            id: vbox_model::Uuid::from_bytes(uuid).to_string(),
            vendor_id: u16::from_str_radix(v, 16).unwrap_or(0),
            product_id: u16::from_str_radix(p, 16).unwrap_or(0),
            port: port.rsplit(['-', '.']).next().and_then(|x| x.parse().ok()).unwrap_or(0),
            version: 2,
            device_info: vec![s("manufacturer"), s("product")],
            address: port.clone(),
            port_path: port,
            state: if d.get("access").and_then(Value::as_bool) == Some(true) { lo::UsbDeviceState::Available } else { lo::UsbDeviceState::Unavailable },
            ..lo::HostUsbDevice::default()
        });
    }
    out
}

/// The cameras of this computer: the first node of each records.
pub fn webcams() -> Vec<lo::Webcam> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
    let mut nodes: Vec<(u32, String)> = std::fs::read_dir("/sys/class/video4linux")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| read(e.path().join("index")) == "0")
        .filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("video")?.parse().ok()?, read(e.path().join("name")))))
        .collect();
    nodes.sort();
    nodes.into_iter().enumerate().map(|(i, (n, name))| lo::Webcam { name, path: format!("/dev/video{n}"), alias: format!(".{}", i + 1) }).collect()
}

fn apply_spec(f: &mut UsbDeviceFilter, s: &UsbFilterSpec) {
    let put = |d: &mut String, v: &Option<String>| {
        if let Some(v) = v {
            *d = v.clone();
        }
    };
    put(&mut f.name, &s.name);
    put(&mut f.vendor_id, &s.vendor_id);
    put(&mut f.product_id, &s.product_id);
    put(&mut f.revision, &s.revision);
    put(&mut f.manufacturer, &s.manufacturer);
    put(&mut f.product, &s.product);
    put(&mut f.serial_number, &s.serial_number);
    put(&mut f.port, &s.port);
    put(&mut f.remote, &s.remote);
    if let Some(a) = s.active {
        f.active = a;
    }
    if let Some(m) = s.masked_interfaces {
        f.masked_interfaces = m;
    }
    if let Some(a) = s.action {
        f.action = Some(match a {
            Act::Ignore => UsbFilterAction::Ignore,
            Act::Hold => UsbFilterAction::Hold,
        });
    }
}

pub fn usbfilter(cx: &mut Cx, a: &UsbFilter) -> Res {
    let (index, target) = match a {
        UsbFilter::Add { index, target, .. } | UsbFilter::Modify { index, target, .. } | UsbFilter::Remove { index, target } => (*index as usize, target),
    };
    let UsbFilterTarget::Vm(name) = target else {
        return Err(cx.fail("Global USB filters are not supported: the engine passes host devices to one machine at a time"));
    };
    let mut vm = cx.vm(name, Site::find_machine("VBoxManageUSB.cpp", 380))?;
    let site = Site::new("USBDeviceFiltersWrap", "IUSBDeviceFilters", "InsertDeviceFilter(index, flt)", "VBoxManageUSB.cpp", 420);
    let filters = &mut vm.m.hardware.usb.device_filters;
    let r: VResult<()> = match a {
        UsbFilter::Add { filter, .. } => {
            let mut f = UsbDeviceFilter::default();
            apply_spec(&mut f, filter);
            filters.insert(index.min(filters.len()), f);
            Ok(())
        }
        UsbFilter::Modify { filter, .. } => match filters.get_mut(index) {
            Some(f) => {
                apply_spec(f, filter);
                Ok(())
            }
            None => Err(invalid_arg("Invalid filter index")),
        },
        UsbFilter::Remove { .. } => {
            if index < filters.len() {
                filters.remove(index);
                Ok(())
            } else {
                Err(invalid_arg("Invalid filter index"))
            }
        }
    };
    cx.check(r, site.clone())?;
    let r = cx.sync(&mut vm);
    cx.check(r, site)
}

pub fn bandwidthctl(cx: &mut Cx, a: &BandwidthCtl) -> Res {
    if let Some(e) = &a.deferred_error {
        cx.print_pieces(e);
    }
    let mut vm = cx.vm(&a.vm, Site::find_machine("VBoxManageBandwidthControl.cpp", 260))?;
    let site = Site::new("BandwidthControlWrap", "IBandwidthControl", "CreateBandwidthGroup(Bstr(name).raw(), enmType, (LONG64)cMaxBytesPerSec)", "VBoxManageBandwidthControl.cpp", 150);
    let groups = &mut vm.m.hardware.io.bandwidth_groups;
    let r: VResult<()> = match &a.action {
        BandwidthCtlAction::Add { name, kind, max_bytes_per_sec } => {
            if groups.iter().any(|g| &g.name == name) {
                Err(VError::new(ResultCode::ObjectInUse, format!("Bandwidth group named '{name}' already exists")))
            } else {
                let kind = if *kind == BwKind::Network { BandwidthGroupType::Network } else { BandwidthGroupType::Disk };
                let max = if *max_bytes_per_sec == i64::MAX { 0 } else { *max_bytes_per_sec as u64 };
                groups.push(BandwidthGroup { name: name.clone(), kind, max_bytes_per_sec: max });
                Ok(())
            }
        }
        BandwidthCtlAction::Set { name, max_bytes_per_sec } => match groups.iter_mut().find(|g| &g.name == name) {
            Some(g) => {
                if let Some(m) = max_bytes_per_sec {
                    g.max_bytes_per_sec = *m as u64;
                }
                Ok(())
            }
            None => Err(not_found(format!("The bandwidth group '{name}' does not exist"))),
        },
        BandwidthCtlAction::Remove { name } => {
            let used = vm.m.hardware.storage_controllers.iter().flat_map(|c| &c.attachments).any(|x| &x.bandwidth_group == name);
            if used {
                Err(VError::new(ResultCode::ObjectInUse, format!("The bandwidth group '{name}' is in use")))
            } else if groups.iter().any(|g| &g.name == name) {
                groups.retain(|g| &g.name != name);
                Ok(())
            } else {
                Err(not_found(format!("The bandwidth group '{name}' does not exist")))
            }
        }
        BandwidthCtlAction::List { machine_readable } => {
            let list: Vec<si::BandwidthGroup> = groups
                .iter()
                .map(|g| si::BandwidthGroup {
                    name: g.name.clone(),
                    kind: if g.kind == BandwidthGroupType::Network { si::BandwidthGroupType::Network } else { si::BandwidthGroupType::Disk },
                    max_bytes_per_sec: g.max_bytes_per_sec as i64,
                })
                .collect();
            let mut out = String::new();
            si::show_bandwidth_groups(&mut out, &list, *machine_readable);
            cx.out(out);
            return Ok(());
        }
    };
    cx.check(r, site.clone())?;
    let r = cx.sync(&mut vm);
    cx.check(r, site)
}
