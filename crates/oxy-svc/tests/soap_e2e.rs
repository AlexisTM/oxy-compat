// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! End-to-end SOAP tests: a real HTTP client against vboxwebsrv on a
//! temporary store, the engine on its simulated runtime.

mod common;

use common::*;

const E_NOTIMPL: i64 = 0x8000_4001u32 as i32 as i64;
const VBOX_E_OBJECT_NOT_FOUND: i64 = 0x80BB_0001u32 as i32 as i64;
const VBOX_E_INVALID_VM_STATE: i64 = 0x80BB_0002u32 as i32 as i64;
const E_INVALIDARG: i64 = 0x8007_0057u32 as i32 as i64;

fn create_registered(env: &Env, vbox: &str, name: &str) -> String {
    let m = ret(&env.call(
        "IVirtualBox_createMachine",
        &[
            ("_this", vbox),
            ("settingsFile", ""),
            ("name", name),
            ("platform", "x86"),
            ("osTypeId", "Ubuntu_64"),
            ("flags", ""),
            ("cipher", ""),
            ("passwordId", ""),
            ("password", ""),
        ],
    ));
    env.call("IVirtualBox_registerMachine", &[("_this", vbox), ("machine", &m)]);
    m
}

#[test]
fn wsdl_is_served() {
    let env = start();
    let body = ureq::get(&format!("{}?wsdl", env.url)).call().unwrap().into_string().unwrap();
    assert_eq!(body, oxy_svc::api::VBOXWEB_WSDL);
    let svc = ureq::get(&format!("{}vboxwebService.wsdl", env.url)).call().unwrap().into_string().unwrap();
    assert!(svc.contains(&format!("<soap:address location=\"{}\"/>", env.url)), "{svc}");
    let r = ureq::get(&env.url).call();
    assert!(matches!(r, Err(ureq::Error::Status(405, _))));
}

#[test]
fn logon_version_and_refs() {
    let env = start();
    let vbox = env.logon();
    assert_eq!(vbox.len(), 33);
    assert_eq!(&vbox[16..17], "-");
    assert!(vbox[..16].chars().chain(vbox[17..].chars()).all(|c| c.is_ascii_hexdigit()));
    let v = env.get(&vbox, "IVirtualBox_getVersion");
    assert_eq!(v, format!("{}.{}.{}", oxy_svc::api::VERSION_MAJOR, oxy_svc::api::VERSION_MINOR, oxy_svc::api::VERSION_BUILD));
    assert_eq!(env.get(&vbox, "IVirtualBox_getAPIVersion"), format!("{}_{}", oxy_svc::api::VERSION_MAJOR, oxy_svc::api::VERSION_MINOR));
    assert_eq!(env.get(&vbox, "IManagedObjectRef_getInterfaceName"), "IVirtualBox");
    let host = env.get(&vbox, "IVirtualBox_getHost");
    assert!(env.get(&host, "IHost_getProcessorCount").parse::<u32>().unwrap() >= 1);
    assert!(env.get(&host, "IHost_getMemorySize").parse::<u32>().unwrap() > 0);
    assert_eq!(env.get(&host, "IHost_getOperatingSystem"), "Linux");
    assert_eq!(env.get(&vbox, "IVirtualBox_getHost"), host, "same object, same reference");
    let sp = env.get(&vbox, "IVirtualBox_getSystemProperties");
    assert_eq!(env.get(&sp, "ISystemProperties_getMaxGuestCPUCount"), "64");
    let t = env.call("IVirtualBox_getGuestOSType", &[("_this", &vbox), ("id", "Ubuntu_64")]);
    assert_eq!(first(&t, "returnval/is64Bit"), "true");
    assert_eq!(first(&t, "returnval/familyId"), "Linux");
    let types = env.call("IVirtualBox_getGuestOSTypes", &[("_this", &vbox)]);
    assert!(all(&types, "returnval").len() > 50);
    env.call("IVirtualBox_setExtraData", &[("_this", &vbox), ("key", "test/key"), ("value", "v1")]);
    assert_eq!(ret(&env.call("IVirtualBox_getExtraData", &[("_this", &vbox), ("key", "test/key")])), "v1");
    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    assert_eq!(env.get(&s, "IManagedObjectRef_getInterfaceName"), "ISession");
    assert_eq!(env.get(&s, "ISession_getState"), "Unlocked");
    env.call("IManagedObjectRef_release", &[("_this", &host)]);
    let f = env.try_call("IHost_getProcessorCount", &[("_this", &host)]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault");
    assert_eq!(f.bad_object, host);
    env.call("IWebsessionManager_logoff", &[("refIVirtualBox", &vbox)]);
    let f = env.try_call("IVirtualBox_getVersion", &[("_this", &vbox)]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault");
}

#[test]
fn authentication() {
    let env = start_with(|o| o.authentication = Some("VBoxAuthSimple".into()));
    let digest = "5e884898da28047151d0e56f8dc6292773603d0d6aabbdd62a11ef721d1542d8";
    env.core.set_global_extra_data("VBoxAuthSimple/users/alice", digest).unwrap();
    let ok = env.try_call("IWebsessionManager_logon", &[("username", "alice"), ("password", "password")]);
    assert!(ok.is_ok());
    let f = env.try_call("IWebsessionManager_logon", &[("username", "alice"), ("password", "nope")]).unwrap_err();
    assert_eq!(f.kind, "RuntimeFault");
    assert_eq!(f.result_code, 0x8000_4005u32 as i32 as i64);
    assert_eq!(env.core.global_config().unwrap().system_properties.web_service_auth_library, "VBoxAuthSimple");
}

#[test]
fn fault_shapes() {
    let env = start();
    let vbox = env.logon();
    let f = env.try_call("IVirtualBox_getVersion", &[("_this", "0000000000000001-0000000000000001")]).unwrap_err();
    assert_eq!((f.status, f.code.as_str(), f.kind.as_str()), (500, "SOAP-ENV:Client", "InvalidObjectFault"));
    assert_eq!(f.bad_object, "0000000000000001-0000000000000001");
    assert!(f.string.contains("Invalid managed object reference"));

    let f = env.try_call("IVirtualBox_findMachine", &[("_this", &vbox), ("nameOrId", "nope")]).unwrap_err();
    assert_eq!(f.kind, "RuntimeFault");
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);
    assert!(f.string.starts_with("VirtualBox error: apirc=0x80bb0001 "), "{}", f.string);
    let info = f.error_info.clone();
    assert_eq!(env.get(&info, "IManagedObjectRef_getInterfaceName"), "IVirtualBoxErrorInfo");
    assert_eq!(env.get(&info, "IVirtualBoxErrorInfo_getResultCode"), VBOX_E_OBJECT_NOT_FOUND.to_string());
    assert_eq!(env.get(&info, "IVirtualBoxErrorInfo_getInterfaceID"), "2ce10519-3c09-45d8-a12d-e887786146b7");
    assert_eq!(env.get(&info, "IVirtualBoxErrorInfo_getComponent"), "VirtualBox");
    assert!(env.get(&info, "IVirtualBoxErrorInfo_getText").contains("nope"));
    assert_eq!(env.get(&info, "IVirtualBoxErrorInfo_getNext"), "");

    let f = env.try_call("IVirtualBox_getCloudProviderManager", &[("_this", &vbox)]).unwrap_err();
    assert_eq!(f.kind, "RuntimeFault");
    assert_eq!(f.result_code, E_NOTIMPL);
    assert_eq!(env.get(&f.error_info, "IVirtualBoxErrorInfo_getComponent"), "VirtualBox");

    let host = env.get(&vbox, "IVirtualBox_getHost");
    let f = env.try_call("IMachine_getName", &[("_this", &host)]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault", "wrong interface for the reference");

    // Host USB devices: what the engine lists, by UUID and address.
    let devs = all(&env.call("IHost_getUSBDevices", &[("_this", &host)]), "returnval");
    if let Some(d) = devs.first() {
        let id = env.get(d, "IUSBDevice_getId");
        let addr = env.get(d, "IUSBDevice_getAddress");
        let by_id = ret(&env.call("IHost_findUSBDeviceById", &[("_this", &host), ("id", &id)]));
        assert_eq!(env.get(&by_id, "IUSBDevice_getAddress"), addr);
        let by_addr = ret(&env.call("IHost_findUSBDeviceByAddress", &[("_this", &host), ("name", &addr)]));
        assert_eq!(env.get(&by_addr, "IUSBDevice_getId"), id);
        assert!(!env.get(d, "IHostUSBDevice_getState").is_empty());
    }
    let f = env.try_call("IHost_findUSBDeviceByAddress", &[("_this", &host), ("name", "9-9.9")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);

    let f = env.try_call("IVirtualBox_noSuchMethod", &[("_this", &vbox)]).unwrap_err();
    assert_eq!(f.kind, "");
    assert!(f.string.contains("noSuchMethod"));

    let f = env.try_call("IVirtualBox_getMachineStates", &[("_this", &vbox), ("machines", "zzz")]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault");

    let (status, text) = env.raw("<not-soap/>");
    assert_eq!(status, 500);
    assert!(text.contains("SOAP-ENV:Fault"));
}

#[test]
fn object_reference_expiry() {
    let env = start_with(|o| {
        o.timeout = 1;
        o.check_interval = 1;
    });
    let vbox = env.logon();
    env.get(&vbox, "IVirtualBox_getVersion");
    std::thread::sleep(std::time::Duration::from_millis(3500));
    let f = env.try_call("IVirtualBox_getVersion", &[("_this", &vbox)]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault");
    let again = env.logon();
    assert_ne!(again[..16], vbox[..16], "a new websession");
}

#[test]
fn machine_lifecycle() {
    let env = start();
    let vbox = env.logon();
    let m = create_registered(&env, &vbox, "vm1");
    let id = env.get(&m, "IMachine_getId");
    assert_eq!(ret(&env.call("IVirtualBox_findMachine", &[("_this", &vbox), ("nameOrId", "vm1")])), m);
    assert_eq!(all(&env.call("IVirtualBox_getMachines", &[("_this", &vbox)]), "returnval"), vec![m.clone()]);
    assert_eq!(env.get(&m, "IMachine_getState"), "PoweredOff");
    assert_eq!(env.get(&m, "IMachine_getOSTypeId"), "Ubuntu_64");

    let f = env.try_call("IMachine_setMemorySize", &[("_this", &m), ("memorySize", "1024")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_INVALID_VM_STATE, "not mutable outside a session");

    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    assert_eq!(env.get(&s, "ISession_getState"), "Locked");
    assert_eq!(env.get(&s, "ISession_getType"), "WriteLock");
    assert_eq!(env.get(&m, "IMachine_getSessionState"), "Locked");
    let sm = env.get(&s, "ISession_getMachine");
    assert_ne!(sm, m, "the session machine is a separate object");
    env.call("IMachine_setMemorySize", &[("_this", &sm), ("memorySize", "1024")]);
    env.call("IMachine_setCPUCount", &[("_this", &sm), ("CPUCount", "2")]);
    env.call("IMachine_setDescription", &[("_this", &sm), ("description", "made over SOAP")]);
    assert_eq!(env.get(&sm, "IMachine_getSettingsModified"), "true");
    assert_eq!(env.get(&m, "IMachine_getMemorySize"), "128", "not saved yet");
    let gfx = env.get(&sm, "IMachine_getGraphicsAdapter");
    env.call("IGraphicsAdapter_setVRAMSize", &[("_this", &gfx), ("VRAMSize", "64")]);
    env.call("IGraphicsAdapter_setGraphicsControllerType", &[("_this", &gfx), ("graphicsControllerType", "VMSVGA")]);
    let plat = env.get(&sm, "IMachine_getPlatform");
    env.call("IPlatform_setChipsetType", &[("_this", &plat), ("chipsetType", "ICH9")]);
    let x86 = env.get(&plat, "IPlatform_getX86");
    env.call("IPlatformX86_setCPUProperty", &[("_this", &x86), ("property", "PAE"), ("value", "false")]);
    let fw = env.get(&sm, "IMachine_getFirmwareSettings");
    env.call("IFirmwareSettings_setFirmwareType", &[("_this", &fw), ("firmwareType", "EFI")]);
    let nic = ret(&env.call("IMachine_getNetworkAdapter", &[("_this", &sm), ("slot", "0")]));
    env.call("INetworkAdapter_setAttachmentType", &[("_this", &nic), ("attachmentType", "NAT")]);
    env.call("INetworkAdapter_setAdapterType", &[("_this", &nic), ("adapterType", "Virtio")]);
    let nat = env.get(&nic, "INetworkAdapter_getNATEngine");
    env.call(
        "INATEngine_addRedirect",
        &[("_this", &nat), ("name", "ssh"), ("proto", "TCP"), ("hostIP", ""), ("hostPort", "2222"), ("guestIP", ""), ("guestPort", "22")],
    );
    let audio = env.get(&sm, "IMachine_getAudioSettings");
    let adapter = env.get(&audio, "IAudioSettings_getAdapter");
    env.call("IAudioAdapter_setEnabled", &[("_this", &adapter), ("enabled", "true")]);
    let vrde = env.get(&sm, "IMachine_getVRDEServer");
    env.call("IVRDEServer_setVRDEProperty", &[("_this", &vrde), ("key", "TCP/Ports"), ("value", "5000")]);
    let usbf = env.get(&sm, "IMachine_getUSBDeviceFilters");
    let filt = ret(&env.call("IUSBDeviceFilters_createDeviceFilter", &[("_this", &usbf), ("name", "f1")]));
    env.call("IUSBDeviceFilter_setVendorId", &[("_this", &filt), ("vendorId", "abcd")]);
    env.call("IUSBDeviceFilters_insertDeviceFilter", &[("_this", &usbf), ("position", "0"), ("filter", &filt)]);
    env.call("IMachine_setAutostartEnabled", &[("_this", &sm), ("autostartEnabled", "true")]);
    env.call("IMachine_setAutostopType", &[("_this", &sm), ("autostopType", "SaveState")]);
    env.call("IMachine_setBootOrder", &[("_this", &sm), ("position", "1"), ("device", "HardDisk")]);

    let ctl = ret(&env.call("IMachine_addStorageController", &[("_this", &sm), ("name", "SATA"), ("connectionType", "SATA")]));
    assert_eq!(env.get(&ctl, "IStorageController_getControllerType"), "IntelAhci");
    env.call("IStorageController_setPortCount", &[("_this", &ctl), ("portCount", "4")]);

    let disk_path = env.dir.path().join("disk1.vdi");
    let disk = ret(&env.call(
        "IVirtualBox_createMedium",
        &[("_this", &vbox), ("format", "VDI"), ("location", disk_path.to_str().unwrap()), ("accessMode", "ReadWrite"), ("aDeviceTypeType", "HardDisk")],
    ));
    assert_eq!(env.get(&disk, "IMedium_getState"), "NotCreated");
    let p = ret(&env.call("IMedium_createBaseStorage", &[("_this", &disk), ("logicalSize", &(64u64 << 20).to_string()), ("variant", "Standard")]));
    env.wait(&p);
    assert_eq!(env.get(&disk, "IMedium_getState"), "Created");
    assert_eq!(env.get(&disk, "IMedium_getLogicalSize"), (64u64 << 20).to_string());
    assert!(disk_path.exists());
    env.call("IMachine_attachDevice", &[("_this", &sm), ("name", "SATA"), ("controllerPort", "0"), ("device", "0"), ("type", "HardDisk"), ("medium", &disk)]);
    env.call("IMachine_attachDeviceWithoutMedium", &[("_this", &sm), ("name", "SATA"), ("controllerPort", "1"), ("device", "0"), ("type", "DVD")]);
    env.call("IMachine_saveSettings", &[("_this", &sm)]);
    assert_eq!(env.get(&sm, "IMachine_getSettingsModified"), "false");
    env.call("ISession_unlockMachine", &[("_this", &s)]);
    assert_eq!(env.get(&s, "ISession_getState"), "Unlocked");
    let f = env.try_call("IMachine_getName", &[("_this", &sm)]).unwrap_err();
    assert_eq!(f.result_code, 0x8007_0005u32 as i32 as i64, "session machine is gone after unlock");

    let uuid: vbox_model::Uuid = id.parse().unwrap();
    let v = env.core.machine_info(&uuid).unwrap().machine;
    assert_eq!(v.hardware.memory.size_mb, 1024);
    assert_eq!(v.hardware.cpu.count, 2);
    assert_eq!(v.description, "made over SOAP");
    assert_eq!(v.hardware.display.vram_mb, 64);
    assert_eq!(v.hardware.display.controller, vbox_model::GraphicsControllerType::VmSvga);
    assert_eq!(v.hardware.platform.chipset, vbox_model::ChipsetType::Ich9);
    assert!(!v.hardware.cpu.x86.pae);
    assert_eq!(v.hardware.firmware.kind, vbox_model::FirmwareType::Efi);
    let n0 = v.hardware.adapter(0).unwrap();
    assert_eq!(n0.attachment, vbox_model::NetworkAttachmentType::Nat);
    assert_eq!(n0.kind, vbox_model::NetworkAdapterType::Virtio);
    assert_eq!(n0.nat.port_forwards[0].host_port, 2222);
    assert!(v.hardware.audio.enabled);
    assert_eq!(v.hardware.vrde.properties.get("TCP/Ports").map(String::as_str), Some("5000"));
    assert_eq!(v.hardware.usb.device_filters[0].vendor_id, "abcd");
    assert_eq!(v.hardware.boot_order[0], vbox_model::BootDevice::HardDisk);
    let c = v.hardware.controller("SATA").unwrap();
    assert_eq!(c.port_count, 4);
    assert_eq!(c.attachments.len(), 2);

    assert_eq!(env.get(&m, "IMachine_getAutostartEnabled"), "true");
    assert_eq!(env.get(&m, "IMachine_getAutostopType"), "SaveState");
    let atts = env.call("IMachine_getMediumAttachments", &[("_this", &m)]);
    assert_eq!(all(&atts, "returnval").len(), 2);
    let a = env.call("IMachine_getMediumAttachment", &[("_this", &m), ("name", "SATA"), ("controllerPort", "0"), ("device", "0")]);
    assert_eq!(first(&a, "returnval/controller"), "SATA");
    assert_eq!(first(&a, "returnval/type"), "HardDisk");
    assert_eq!(first(&a, "returnval/machine"), m);
    assert_eq!(env.get(&first(&a, "returnval/medium"), "IMedium_getId"), env.get(&disk, "IMedium_getId"));
    assert_eq!(ret(&env.call("IMachine_getExtraData", &[("_this", &m), ("key", "nothing")])), "");

    let disks = all(&env.call("IVirtualBox_getHardDisks", &[("_this", &vbox)]), "returnval");
    assert_eq!(disks.len(), 1);
    assert_eq!(env.get(&disks[0], "IMedium_getMachineIds"), id);
}

#[test]
fn run_pause_snapshot_poweroff_with_events() {
    let env = start();
    let vbox = env.logon();
    let m = create_registered(&env, &vbox, "runner");
    let id: vbox_model::Uuid = env.get(&m, "IMachine_getId").parse().unwrap();

    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    let sm = env.get(&s, "ISession_getMachine");
    let ctl = ret(&env.call("IMachine_addStorageController", &[("_this", &sm), ("name", "SATA"), ("connectionType", "SATA")]));
    let _ = ctl;
    let disk_path = env.dir.path().join("run.vdi");
    let disk = ret(&env.call(
        "IVirtualBox_createMedium",
        &[("_this", &vbox), ("format", "VDI"), ("location", disk_path.to_str().unwrap()), ("accessMode", "ReadWrite"), ("aDeviceTypeType", "HardDisk")],
    ));
    env.wait(&ret(&env.call("IMedium_createBaseStorage", &[("_this", &disk), ("logicalSize", "16777216"), ("variant", "Standard")])));
    env.call("IMachine_attachDevice", &[("_this", &sm), ("name", "SATA"), ("controllerPort", "0"), ("device", "0"), ("type", "HardDisk"), ("medium", &disk)]);
    env.call("IMachine_saveSettings", &[("_this", &sm)]);
    env.call("ISession_unlockMachine", &[("_this", &s)]);

    let es = env.get(&vbox, "IVirtualBox_getEventSource");
    let listener = env.get(&es, "IEventSource_createListener");
    env.call("IEventSource_registerListener", &[("_this", &es), ("listener", &listener), ("interesting", "OnMachineStateChanged"), ("interesting", "SnapshotEvent"), ("active", "false")]);
    let none = env.call("IEventSource_getEvent", &[("_this", &es), ("listener", &listener), ("timeout", "0")]);
    assert_eq!(ret(&none), "");

    let p = ret(&env.call("IMachine_launchVMProcess", &[("_this", &m), ("session", &s), ("name", "headless")]));
    env.wait(&p);
    assert_eq!(env.get(&p, "IProgress_getPercent"), "100");
    assert_eq!(env.get(&m, "IMachine_getState"), "Running");
    assert_eq!(env.get(&s, "ISession_getType"), "Remote");
    assert_eq!(env.engine_state(&id.to_string()), "running");

    let mut states = Vec::new();
    loop {
        let e = ret(&env.call("IEventSource_getEvent", &[("_this", &es), ("listener", &listener), ("timeout", "1000")]));
        if e.is_empty() {
            break;
        }
        assert_eq!(env.get(&e, "IEvent_getType"), "OnMachineStateChanged");
        assert_eq!(env.get(&e, "IMachineEvent_getMachineId"), id.to_string());
        states.push(env.get(&e, "IMachineStateChangedEvent_getState"));
        env.call("IEventSource_eventProcessed", &[("_this", &es), ("listener", &listener), ("event", &e)]);
        if states.last().map(String::as_str) == Some("Running") {
            break;
        }
    }
    assert_eq!(states, vec!["Starting", "Running"]);

    let console = env.get(&s, "ISession_getConsole");
    assert_eq!(env.get(&console, "IConsole_getState"), "Running");
    env.call("IConsole_pause", &[("_this", &console)]);
    assert_eq!(env.get(&m, "IMachine_getState"), "Paused");
    assert_eq!(env.engine_state(&id.to_string()), "paused");
    env.call("IConsole_resume", &[("_this", &console)]);
    assert_eq!(env.get(&m, "IMachine_getState"), "Running");
    env.call("IConsole_reset", &[("_this", &console)]);
    assert_eq!(env.engine_state(&id.to_string()), "running");
    assert!(all(&env.call("IConsole_getUSBDevices", &[("_this", &console)]), "returnval").is_empty());
    let nobody = "6b1c5e2a-0000-4000-8000-000000000001";
    let f = env.try_call("IConsole_detachUSBDevice", &[("_this", &console), ("id", nobody)]).unwrap_err();
    assert_eq!(f.result_code, E_INVALIDARG);
    let f = env.try_call("IConsole_findUSBDeviceById", &[("_this", &console), ("id", nobody)]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);
    let f = env.try_call("IConsole_attachUSBDevice", &[("_this", &console), ("id", nobody), ("captureFilename", "")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);

    let sm = env.get(&s, "ISession_getMachine");
    let snap = env.call("IMachine_takeSnapshot", &[("_this", &sm), ("name", "snap1"), ("description", "first"), ("pause", "false")]);
    env.wait(&ret(&snap));
    let snap_id = first(&snap, "id");
    assert_eq!(env.get(&m, "IMachine_getSnapshotCount"), "1");
    let so = ret(&env.call("IMachine_findSnapshot", &[("_this", &m), ("nameOrId", "snap1")]));
    assert_eq!(env.get(&so, "ISnapshot_getId"), snap_id);
    assert_eq!(env.get(&so, "ISnapshot_getName"), "snap1");
    assert_eq!(env.get(&so, "ISnapshot_getOnline"), "true");
    assert_eq!(env.get(&m, "IMachine_getCurrentSnapshot"), so);

    let mut saw_taken = false;
    for _ in 0..20 {
        let e = ret(&env.call("IEventSource_getEvent", &[("_this", &es), ("listener", &listener), ("timeout", "500")]));
        if e.is_empty() {
            break;
        }
        if env.get(&e, "IEvent_getType") == "OnSnapshotTaken" {
            assert_eq!(env.get(&e, "ISnapshotEvent_getSnapshotId"), snap_id);
            saw_taken = true;
        }
    }
    assert!(saw_taken);

    let dp = ret(&env.call("IMachine_deleteSnapshot", &[("_this", &sm), ("id", &snap_id)]));
    env.wait(&dp);
    assert_eq!(env.get(&m, "IMachine_getSnapshotCount"), "0");
    assert_eq!(env.get(&m, "IMachine_getState"), "Running");

    let pd = ret(&env.call("IConsole_powerDown", &[("_this", &console)]));
    env.wait(&pd);
    assert_eq!(env.get(&m, "IMachine_getState"), "PoweredOff");
    assert_eq!(env.get(&s, "ISession_getState"), "Unlocked");

    env.call("IEventSource_unregisterListener", &[("_this", &es), ("listener", &listener)]);
    let f = env.try_call("IEventSource_getEvent", &[("_this", &es), ("listener", &listener), ("timeout", "0")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_NOT_FOUND);
}

#[test]
fn launch_failure_reaches_progress() {
    let env = start();
    let vbox = env.logon();
    let m = create_registered(&env, &vbox, "broken");
    env.core.set_engine_env("OXY_SIM_FAIL_START", "fake spawn failure");
    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    let p = ret(&env.call("IMachine_launchVMProcess", &[("_this", &m), ("session", &s), ("name", "headless")]));
    env.call("IProgress_waitForCompletion", &[("_this", &p), ("timeout", "-1")]);
    assert_eq!(env.get(&p, "IProgress_getResultCode"), (0x80BB_0003u32 as i32).to_string());
    let info = env.get(&p, "IProgress_getErrorInfo");
    assert!(env.get(&info, "IVirtualBoxErrorInfo_getText").contains("fake spawn failure"));
    assert_eq!(env.get(&m, "IMachine_getState"), "PoweredOff");
    assert_eq!(env.get(&s, "ISession_getState"), "Unlocked");
}

#[test]
fn unregister_and_delete() {
    let env = start();
    let vbox = env.logon();
    let m = create_registered(&env, &vbox, "doomed");
    let path = std::path::PathBuf::from(env.get(&m, "IMachine_getSettingsFilePath"));
    assert!(path.exists());
    let media = env.call("IMachine_unregister", &[("_this", &m), ("cleanupMode", "DetachAllReturnHardDisksOnly")]);
    let refs = all(&media, "returnval");
    let mut args = vec![("_this", m.as_str())];
    args.extend(refs.iter().map(|r| ("media", r.as_str())));
    let p = ret(&env.call("IMachine_deleteConfig", &args));
    env.wait(&p);
    assert!(!path.exists());
    assert!(env.try_call("IVirtualBox_findMachine", &[("_this", &vbox), ("nameOrId", "doomed")]).is_err());
}

#[test]
fn every_wsdl_operation_dispatches() {
    let wsdl = oxy_svc::api::VBOXWEB_WSDL;
    let pt = &wsdl[wsdl.find("<wsdl:portType").unwrap()..wsdl.find("</wsdl:portType>").unwrap()];
    let ops: Vec<&str> = pt.split("<wsdl:operation name=\"").skip(1).map(|s| &s[..s.find('"').unwrap()]).collect();
    assert_eq!(ops.len(), oxy_svc::api::OPS.len());
    for o in &ops {
        assert!(oxy_svc::api::find_op(o).is_some(), "{o} missing from the dispatch table");
    }
    let env = start();
    let vbox = env.logon();
    let f = env.try_call("IPerformanceCollector_getMetricNames", &[("_this", &vbox)]).unwrap_err();
    assert_eq!(f.kind, "InvalidObjectFault", "dispatched, then rejected for the wrong interface");
}

fn machine_with_disk(env: &Env, vbox: &str, name: &str) -> String {
    let m = create_registered(env, vbox, name);
    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    let sm = env.get(&s, "ISession_getMachine");
    env.call("IMachine_addStorageController", &[("_this", &sm), ("name", "SATA"), ("connectionType", "SATA")]);
    let path = env.dir.path().join(format!("{name}.vdi"));
    let disk = ret(&env.call(
        "IVirtualBox_createMedium",
        &[("_this", vbox), ("format", "VDI"), ("location", path.to_str().unwrap()), ("accessMode", "ReadWrite"), ("aDeviceTypeType", "HardDisk")],
    ));
    env.wait(&ret(&env.call("IMedium_createBaseStorage", &[("_this", &disk), ("logicalSize", "8388608"), ("variant", "Standard")])));
    env.call("IMachine_attachDevice", &[("_this", &sm), ("name", "SATA"), ("controllerPort", "0"), ("device", "0"), ("type", "HardDisk"), ("medium", &disk)]);
    env.call("IMachine_saveSettings", &[("_this", &sm)]);
    env.call("ISession_unlockMachine", &[("_this", &s)]);
    m
}

#[test]
fn appliance_export_read_interpret_import() {
    let env = start();
    let vbox = env.logon();
    let m = machine_with_disk(&env, &vbox, "exported");
    let ova = env.dir.path().join("out.ova");
    let app = env.get(&vbox, "IVirtualBox_createAppliance");
    let vsd = ret(&env.call("IMachine_exportTo", &[("_this", &m), ("appliance", &app), ("location", ova.to_str().unwrap())]));
    env.call("IVirtualSystemDescription_addDescription", &[("_this", &vsd), ("type", "Product"), ("VBoxValue", "oxybox test"), ("extraConfigValue", "")]);
    let p = ret(&env.call("IAppliance_write", &[("_this", &app), ("format", "ovf-1.0"), ("options", "CreateManifest"), ("path", ova.to_str().unwrap())]));
    env.wait(&p);
    assert!(ova.exists());

    let app2 = env.get(&vbox, "IVirtualBox_createAppliance");
    env.wait(&ret(&env.call("IAppliance_read", &[("_this", &app2), ("file", ova.to_str().unwrap())])));
    env.call("IAppliance_interpret", &[("_this", &app2)]);
    assert_eq!(env.get(&app2, "IAppliance_getPath"), ova.display().to_string());
    assert_eq!(all(&env.call("IAppliance_getDisks", &[("_this", &app2)]), "returnval").len(), 1);
    let vsds = all(&env.call("IAppliance_getVirtualSystemDescriptions", &[("_this", &app2)]), "returnval");
    assert_eq!(vsds.len(), 1);
    let d = env.call("IVirtualSystemDescription_getDescription", &[("_this", &vsds[0])]);
    let types = all(&d, "types");
    let mut vbox_values = all(&d, "VBoxValues");
    let extra = all(&d, "extraConfigValues");
    assert!(types.contains(&"HardDiskImage".to_string()));
    assert!(types.contains(&"Product".to_string()));
    let name_at = types.iter().position(|t| t == "Name").unwrap();
    assert_eq!(vbox_values[name_at], "exported");
    vbox_values[name_at] = "imported".into();
    for (i, t) in types.iter().enumerate() {
        if t == "SettingsFile" || t == "HardDiskImage" {
            vbox_values[i] = vbox_values[i].replace("/exported/", "/imported/").replace("exported.vbox", "imported.vbox");
        }
    }
    let names = env.call("IVirtualSystemDescription_getValuesByType", &[("_this", &vsds[0]), ("type", "Name"), ("which", "Auto")]);
    assert_eq!(ret(&names), "exported");
    let mut args = vec![("_this", vsds[0].as_str())];
    args.extend(types.iter().map(|_| ("enabled", "true")));
    args.extend(vbox_values.iter().map(|v| ("VBoxValues", v.as_str())));
    args.extend(extra.iter().map(|v| ("extraConfigValues", v.as_str())));
    env.call("IVirtualSystemDescription_setFinalValues", &args);
    let p = ret(&env.call("IAppliance_importMachines", &[("_this", &app2)]));
    env.wait(&p);
    let ids = all(&env.call("IAppliance_getMachines", &[("_this", &app2)]), "returnval");
    assert_eq!(ids.len(), 1);
    let im = ret(&env.call("IVirtualBox_findMachine", &[("_this", &vbox), ("nameOrId", &ids[0])]));
    assert_eq!(env.get(&im, "IMachine_getName"), "imported");
    assert_eq!(all(&env.call("IMachine_getMediumAttachments", &[("_this", &im)]), "returnval").len(), 1);
}

#[test]
fn clone_machine() {
    let env = start();
    let vbox = env.logon();
    let m = machine_with_disk(&env, &vbox, "source");
    let target = ret(&env.call(
        "IVirtualBox_createMachine",
        &[("_this", &vbox), ("settingsFile", ""), ("name", "copy"), ("platform", "x86"), ("osTypeId", ""), ("flags", ""), ("cipher", ""), ("passwordId", ""), ("password", "")],
    ));
    let p = ret(&env.call("IMachine_cloneTo", &[("_this", &m), ("target", &target), ("mode", "MachineState")]));
    env.wait(&p);
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &target)]);
    let c = ret(&env.call("IVirtualBox_findMachine", &[("_this", &vbox), ("nameOrId", "copy")]));
    assert_eq!(c, target);
    assert_eq!(env.get(&c, "IMachine_getOSTypeId"), "Ubuntu_64");
    let a = env.call("IMachine_getMediumAttachment", &[("_this", &c), ("name", "SATA"), ("controllerPort", "0"), ("device", "0")]);
    let disk = first(&a, "returnval/medium");
    let src_disk = first(&env.call("IMachine_getMediumAttachment", &[("_this", &m), ("name", "SATA"), ("controllerPort", "0"), ("device", "0")]), "returnval/medium");
    assert_ne!(env.get(&disk, "IMedium_getId"), env.get(&src_disk, "IMedium_getId"), "a full clone has its own disk");
}

#[test]
fn soap12_and_keepalive() {
    let env = start();
    let body = "<?xml version=\"1.0\"?><e:Envelope xmlns:e=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:v=\"http://www.virtualbox.org/\"><e:Body><v:IWebsessionManager_logon><username>a</username><password>b</password></v:IWebsessionManager_logon></e:Body></e:Envelope>";
    let r = ureq::post(&env.url).set("Content-Type", "application/soap+xml").send_string(body).unwrap();
    assert_eq!(r.header("Content-Type"), Some("application/soap+xml; charset=utf-8"));
    let text = r.into_string().unwrap();
    assert!(text.contains("http://www.w3.org/2003/05/soap-envelope"));
    let agent = ureq::agent();
    let vbox = env.logon();
    for _ in 0..5 {
        let r = agent.post(&env.url).send_string(&envelope("IVirtualBox_getVersion", &[("_this", &vbox)])).unwrap();
        assert_eq!(r.header("Connection"), Some("keep-alive"));
    }
}
