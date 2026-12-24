// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! `INvramStore` and `IUefiVariableStore` over SOAP, on the simulated engine
//! with the engine's firmware templates.

mod common;

use common::*;
use fake_oxy::certificate as cert;
use oxy_svc::rt::base64::{decode, encode};

const OBJECT_NOT_FOUND: i64 = 0x80BB_0001u32 as i32 as i64;
const INVALID_VM_STATE: i64 = 0x80BB_0002u32 as i32 as i64;
const INVALID_OBJECT_STATE: i64 = 0x80BB_0007u32 as i32 as i64;
const NOT_SUPPORTED: i64 = 0x80BB_0009u32 as i32 as i64;
const E_INVALIDARG: i64 = 0x8007_0057u32 as i32 as i64;
const OWNER: &str = "6b1c5e2a-0102-4304-8506-000000000001";
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";

#[test]
#[ignore = "NOT RUN: needs the engine (make test-engine)"]
fn variables_and_own_keys_through_the_store_object() {
    let env = start();
    let vbox = env.logon();
    let m = ret(&env.call(
        "IVirtualBox_createMachine",
        &[("_this", &vbox), ("settingsFile", ""), ("name", "fw"), ("platform", "x86"), ("osTypeId", "Debian_64"), ("flags", ""), ("cipher", ""), ("passwordId", ""), ("password", "")],
    ));
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &m)]);
    let s = ret(&env.call("IWebsessionManager_getSessionObject", &[("refIVirtualBox", &vbox)]));
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    let sm = env.get(&s, "ISession_getMachine");
    let nv = env.get(&sm, "IMachine_getNonVolatileStore");
    assert_eq!(env.get(&nv, "IManagedObjectRef_getInterfaceName"), "INvramStore");
    assert!(env.get(&nv, "INvramStore_getNonVolatileStorageFile").ends_with("fw/fw.nvram"));
    assert_eq!(env.try_call("INvramStore_getUefiVariableStore", &[("_this", &nv)]).unwrap_err().result_code, OBJECT_NOT_FOUND, "BIOS firmware");

    // EFI chosen in the session and the store made before the settings are saved.
    let fw = env.get(&sm, "IMachine_getFirmwareSettings");
    env.call("IFirmwareSettings_setFirmwareType", &[("_this", &fw), ("firmwareType", "EFI")]);
    assert_eq!(env.try_call("INvramStore_initUefiVariableStore", &[("_this", &nv), ("size", "7")]).unwrap_err().result_code, E_INVALIDARG);
    env.call("INvramStore_initUefiVariableStore", &[("_this", &nv), ("size", "0")]);
    let u = env.get(&nv, "INvramStore_getUefiVariableStore");
    assert_eq!(env.get(&u, "IManagedObjectRef_getInterfaceName"), "IUefiVariableStore");
    assert!(env.call("IUefiVariableStore_queryVariables", &[("_this", &u)]).is_empty());

    let add = |name: &str, attrs: &[&str], data: &[u8]| {
        let d = encode(data);
        let mut a = vec![("_this", u.as_str()), ("name", name), ("owner", OWNER)];
        a.extend(attrs.iter().map(|x| ("attributes", *x)));
        a.push(("data", &d));
        env.try_call("IUefiVariableStore_addVariable", &a).map(drop).map_err(|f| f.result_code)
    };
    add("Mine", &["NonVolatile", "BootServiceAccess", "RuntimeAccess"], &[0, 255, 7]).unwrap();
    add("Hidden", &["NonVolatile", "BootServiceAccess"], b"x").unwrap();
    assert_eq!(add("Bad", &["NonVolatile", "BootServiceAccess", "AuthTimeBasedWriteAccess"], b"x"), Err(NOT_SUPPORTED));
    assert_eq!(add("Bad", &["BootServiceAccess"], b"x"), Err(E_INVALIDARG));
    let query = |name: &str| env.call("IUefiVariableStore_queryVariableByName", &[("_this", &u), ("name", name)]);
    let q = query("Mine");
    assert_eq!((first(&q, "owner").as_str(), all(&q, "attributes")), (OWNER, vec!["NonVolatile".into(), "BootServiceAccess".to_string(), "RuntimeAccess".into()]));
    assert_eq!(decode(&first(&q, "data")).unwrap(), [0, 255, 7]);
    assert_eq!(all(&query("Hidden"), "attributes"), ["NonVolatile", "BootServiceAccess"]);
    env.call("IUefiVariableStore_changeVariable", &[("_this", &u), ("name", "Mine"), ("data", &encode(b"new"))]);
    assert_eq!(decode(&first(&query("Mine"), "data")).unwrap(), b"new");
    let l = env.call("IUefiVariableStore_queryVariables", &[("_this", &u)]);
    assert_eq!((all(&l, "names"), all(&l, "owners")), (vec!["Mine".to_string(), "Hidden".into()], vec![OWNER.to_string(); 2]));
    env.call("IUefiVariableStore_deleteVariable", &[("_this", &u), ("name", "Hidden"), ("owner", OWNER)]);
    assert_eq!(env.try_call("IUefiVariableStore_queryVariableByName", &[("_this", &u), ("name", "Hidden")]).unwrap_err().result_code, OBJECT_NOT_FOUND);
    env.call("IUefiVariableStore_deleteVariable", &[("_this", &u), ("name", "Mine"), ("owner", OWNER)]);
    env.call("ISession_unlockMachine", &[("_this", &s)]);

    // A machine that never had a variable store, with nobody's keys but the user's.
    let m = ret(&env.call(
        "IVirtualBox_createMachine",
        &[("_this", &vbox), ("settingsFile", ""), ("name", "own"), ("platform", "x86"), ("osTypeId", "Windows11_64"), ("flags", ""), ("cipher", ""), ("passwordId", ""), ("password", "")],
    ));
    let nv = env.get(&m, "IMachine_getNonVolatileStore");
    assert_eq!(env.try_call("INvramStore_initUefiVariableStore", &[("_this", &nv), ("size", "0")]).unwrap_err().result_code, INVALID_OBJECT_STATE, "not registered yet");
    env.call("IVirtualBox_registerMachine", &[("_this", &vbox), ("machine", &m)]);
    let u = env.get(&nv, "INvramStore_getUefiVariableStore");
    assert_eq!(env.try_call("IUefiVariableStore_setSecureBootEnabled", &[("_this", &u), ("secureBootEnabled", "true")]).unwrap_err().result_code, INVALID_VM_STATE, "outside a session");
    env.call("IMachine_lockMachine", &[("_this", &m), ("session", &s), ("lockType", "Write")]);
    let sm = env.get(&s, "ISession_getMachine");
    env.call("IMachine_setDescription", &[("_this", &sm), ("description", "pending")]);
    let nv = env.get(&sm, "IMachine_getNonVolatileStore");
    let u = env.get(&nv, "INvramStore_getUefiVariableStore");
    let sign = |op: &str, arg: &str, data: &[u8], kind: &str| {
        let d = encode(data);
        env.try_call(op, &[("_this", &u), (arg, &d), ("owner", OWNER), ("signatureType", kind)]).map(drop).map_err(|f| f.result_code)
    };
    sign("IUefiVariableStore_addKek", "keyEncryptionKey", &cert(2), "X509").unwrap();
    sign("IUefiVariableStore_addSignatureToDb", "signature", &cert(3), "X509").unwrap();
    sign("IUefiVariableStore_addSignatureToDbx", "signature", &[9; 32], "Sha256").unwrap();
    assert_eq!(sign("IUefiVariableStore_addSignatureToDbx", "signature", &[9; 31], "Sha256"), Err(E_INVALIDARG));
    let secure = |on: &str| env.try_call("IUefiVariableStore_setSecureBootEnabled", &[("_this", &u), ("secureBootEnabled", on)]).map(drop).map_err(|f| f.result_code);
    assert_eq!(secure("true"), Err(INVALID_OBJECT_STATE), "no platform key yet");
    env.call("IUefiVariableStore_enrollPlatformKey", &[("_this", &u), ("platformKey", &encode(&cert(1))), ("owner", OWNER)]);
    secure("true").unwrap();
    assert_eq!(env.get(&u, "IUefiVariableStore_getSecureBootEnabled"), "true");
    let data = |n: &str| decode(&first(&env.call("IUefiVariableStore_queryVariableByName", &[("_this", &u), ("name", n)]), "data")).unwrap();
    assert!(data("PK").ends_with(&cert(1)));
    assert_eq!((data("KEK").len(), data("db").len(), data("dbx").len()), (304, 304, 76), "only the user's keys");
    sign("IUefiVariableStore_addSignatureToMok", "signature", &cert(5), "X509").unwrap();
    assert!(data("MokList").ends_with(&cert(5)));
    env.call("IUefiVariableStore_enrollDefaultMsSignatures", &[("_this", &u)]);
    let has = |n: &str, c: u8| data(n).windows(260).any(|w| w == cert(c));
    assert!(data("db").len() > 2000 && has("db", 3) && data("KEK").len() > 2000 && has("KEK", 2), "Microsoft's beside the user's");
    env.call("IUefiVariableStore_enrollOraclePlatformKey", &[("_this", &u)]);
    assert!(!data("PK").ends_with(&cert(1)) && data("PK").len() > 300);
    assert!(has("db", 3) && has("KEK", 2) && data("dbx").len() == 76 && data("MokList").ends_with(&cert(5)), "the platform key alone changed");

    // The settings pending in the session keep what the store changed.
    env.call("IMachine_saveSettings", &[("_this", &sm)]);
    env.call("ISession_unlockMachine", &[("_this", &s)]);
    assert_eq!(env.get(&m, "IMachine_getDescription"), "pending");
    let id = env.get(&m, "IMachine_getId");
    assert_eq!(env.oxy.show(&id).unwrap()["spec"]["boot"]["secure"], true);
    assert_eq!(all(&env.call("IUefiVariableStore_queryVariables", &[("_this", &u)]), "owners").iter().filter(|o| *o == GLOBAL).count(), 2);
}
