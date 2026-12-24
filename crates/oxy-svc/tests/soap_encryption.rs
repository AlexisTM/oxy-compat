// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! IMedium, IMachine and IConsole encryption over SOAP.

mod common;

use common::*;

const VBOX_E_PASSWORD_INCORRECT: i64 = 0x80BB_000Du32 as i32 as i64;
const VBOX_E_OBJECT_IN_USE: i64 = 0x80BB_000Cu32 as i32 as i64;

#[test]
fn medium_and_machine_encryption() {
    let env = start();
    let vbox = env.logon();

    let path = env.dir.path().join("enc.vdi");
    let disk = ret(&env.call(
        "IVirtualBox_createMedium",
        &[("_this", &vbox), ("format", "VDI"), ("location", path.to_str().unwrap()), ("accessMode", "ReadWrite"), ("aDeviceTypeType", "HardDisk")],
    ));
    env.wait(&ret(&env.call("IMedium_createBaseStorage", &[("_this", &disk), ("logicalSize", "8388608"), ("variant", "Standard")])));
    // The engine keeps a disk's key store with the machine using it, so the disk is attached first.
    let holder = ret(&env.call(
        "IVirtualBox_createMachine",
        &[("_this", &vbox), ("settingsFile", ""), ("name", "holder"), ("platform", "x86"), ("osTypeId", "Ubuntu_64"), ("flags", ""), ("cipher", ""), ("passwordId", ""), ("password", "")],
    ));
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &holder)]);
    let hs = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &holder), ("session", &hs), ("lockType", "Write")]);
    let hm = env.get(&hs, "ISession_getMachine");
    env.call("IMachine_addStorageController", &[("_this", &hm), ("name", "SATA"), ("connectionType", "SATA")]);
    env.call("IMachine_attachDevice", &[("_this", &hm), ("name", "SATA"), ("controllerPort", "0"), ("device", "0"), ("type", "HardDisk"), ("medium", &disk)]);
    env.call("IMachine_saveSettings", &[("_this", &hm)]);
    env.call("ISession_unlockMachine", &[("_this", &hs)]);
    let f = env.try_call("IMedium_getEncryptionSettings", &[("_this", &disk)]).unwrap_err();
    assert_eq!(f.result_code, 0x80BB_0009u32 as i32 as i64);

    let p = ret(&env.call(
        "IMedium_changeEncryption",
        &[("_this", &disk), ("currentPassword", ""), ("cipher", "AES-XTS256-PLAIN64"), ("newPassword", "s3cret"), ("newPasswordId", "d1")],
    ));
    env.wait(&p);
    let s = env.call("IMedium_getEncryptionSettings", &[("_this", &disk)]);
    assert_eq!((first(&s, "cipher").as_str(), ret(&s).as_str()), ("AES-XTS256-PLAIN64", "d1"));
    env.call("IMedium_checkEncryptionPassword", &[("_this", &disk), ("password", "s3cret")]);
    let f = env.try_call("IMedium_checkEncryptionPassword", &[("_this", &disk), ("password", "nope")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_PASSWORD_INCORRECT);

    let m = ret(&env.call(
        "IVirtualBox_createMachine",
        &[
            ("_this", &vbox),
            ("settingsFile", ""),
            ("name", "sealed"),
            ("platform", "x86"),
            ("osTypeId", "Ubuntu_64"),
            ("flags", ""),
            ("cipher", "AES-256"),
            ("passwordId", "vm"),
            ("password", "vmpw"),
        ],
    ));
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &m)]);
    let cfg = env.get(&m, "IMachine_getSettingsFilePath");
    assert!(std::fs::read_to_string(&cfg).unwrap().contains("<MachineEncrypted"));
    let s = env.call("IMachine_getEncryptionSettings", &[("_this", &m)]);
    assert_eq!((first(&s, "cipher").as_str(), first(&s, "passwordId").as_str()), ("AES-256", "vm"));
    env.call("IMachine_checkEncryptionPassword", &[("_this", &m), ("password", "vmpw")]);
    let f = env.try_call("IMachine_addEncryptionPassword", &[("_this", &m), ("id", "vm"), ("password", "bad")]).unwrap_err();
    assert_eq!(f.result_code, VBOX_E_PASSWORD_INCORRECT);

    let p = ret(&env.call(
        "IMachine_changeEncryption",
        &[("_this", &m), ("currentPassword", "vmpw"), ("cipher", "AES-128"), ("newPassword", "next"), ("newPasswordId", "vm2"), ("force", "false")],
    ));
    env.wait(&p);
    let s = env.call("IMachine_getEncryptionSettings", &[("_this", &m)]);
    assert_eq!((first(&s, "cipher").as_str(), first(&s, "passwordId").as_str()), ("AES-128", "vm2"));

    let session = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    let p = ret(&env.call("IMachine_launchVMProcess", &[("_this", &m), ("session", &session), ("name", "headless"), ("environmentChanges", "")]));
    env.wait(&p);
    let console = env.get(&session, "ISession_getConsole");
    env.call("IConsole_addEncryptionPassword", &[("_this", &console), ("id", "extra"), ("password", "x"), ("clearOnSuspend", "false")]);
    let f = env
        .try_call("IConsole_addEncryptionPassword", &[("_this", &console), ("id", "extra"), ("password", "x"), ("clearOnSuspend", "false")])
        .unwrap_err();
    assert_eq!(f.result_code, VBOX_E_OBJECT_IN_USE);
    env.call("IConsole_removeEncryptionPassword", &[("_this", &console), ("id", "extra")]);
    let f = env.try_call("IConsole_removeEncryptionPassword", &[("_this", &console), ("id", "extra")]).unwrap_err();
    assert_eq!(f.result_code, 0x80BB_0001u32 as i32 as i64);
    env.call("IConsole_clearAllEncryptionPasswords", &[("_this", &console)]);
    env.wait(&ret(&env.call("IConsole_powerDown", &[("_this", &console)])));

    env.call("IMachine_addEncryptionPassword", &[("_this", &m), ("id", "vm2"), ("password", "next")]);
    env.call("IMachine_removeEncryptionPassword", &[("_this", &m), ("id", "vm2")]);
    assert_eq!(env.get(&m, "IMachine_getAccessible"), "false");
    env.call("IMachine_addEncryptionPassword", &[("_this", &m), ("id", "vm2"), ("password", "next")]);
    assert_eq!(env.get(&m, "IMachine_getAccessible"), "true");
    let p = ret(&env.call(
        "IMachine_changeEncryption",
        &[("_this", &m), ("currentPassword", "next"), ("cipher", ""), ("newPassword", ""), ("newPasswordId", ""), ("force", "false")],
    ));
    env.wait(&p);
    assert!(!std::fs::read_to_string(&cfg).unwrap().contains("MachineEncrypted"));
}
