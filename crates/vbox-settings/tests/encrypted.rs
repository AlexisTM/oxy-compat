// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

use vbox_model::{HardwareProfile, Machine, Uuid};
use vbox_settings::{Error, MachineFile, Password, crypt, encryption_header};

fn key_store(pw: &Password) -> String {
    crypt::new_key_store(crypt::SETTINGS_CIPHER, &pw.0).unwrap()
}

fn machine(pw: &Password) -> Machine {
    let mut m = Machine::new("Secret VM", "Ubuntu_64", HardwareProfile::Compat);
    m.uuid = Uuid::parse_str("5b3c7a2e-1d2f-4c5b-9a8e-0123456789ab").unwrap();
    m.description = "top secret".into();
    m.hardware.firmware.nvram_path = "Secret VM.nvram".into();
    m.hardware.firmware.nvram_key_id = "vm".into();
    m.hardware.firmware.nvram_key_store = key_store(pw);
    m.encryption.key_id = "vm".into();
    m.encryption.key_store = key_store(pw);
    m.encryption.log_key_id = "vm".into();
    m.encryption.log_key_store = key_store(pw);
    m
}

#[test]
fn encrypted_file_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("Secret VM.vbox");
    let pw = Password::from("hunter2");
    let m = machine(&pw);
    let mut f = MachineFile::new(m.clone());
    f.set_password(Some(pw.clone()));
    f.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("<MachineEncrypted uuid=\"{5b3c7a2e-1d2f-4c5b-9a8e-0123456789ab}\" keyId=\"vm\" keyStore=\""));
    assert!(!text.contains("<Machine ") && !text.contains("top secret") && !text.contains("Secret VM.nvram"));
    let h = encryption_header(&text).unwrap().unwrap();
    assert_eq!((h.uuid, h.key_id.as_str(), h.key_store.as_str()), (m.uuid, "vm", m.encryption.key_store.as_str()));

    match MachineFile::parse(&text) {
        Err(Error::PasswordRequired { uuid, key_id }) => {
            assert_eq!(uuid, "{5b3c7a2e-1d2f-4c5b-9a8e-0123456789ab}");
            assert_eq!(key_id, "vm");
        }
        r => panic!("{r:?}"),
    }
    match MachineFile::parse_with_password(&text, &Password::from("wrong")) {
        Err(e @ Error::PasswordIncorrect { .. }) => assert_eq!(
            e.to_string(),
            "Config decryption of the machine {5b3c7a2e-1d2f-4c5b-9a8e-0123456789ab} failed. Incorrect or unknown password"
        ),
        r => panic!("{r:?}"),
    }

    let mut back = MachineFile::load_with_password(&path, &pw).unwrap();
    assert_eq!(back.machine, m);
    back.save(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "untouched file must stay byte stable");
    assert_eq!(back.try_to_xml().unwrap(), text);

    back.machine.description = "changed".into();
    back.save(&path).unwrap();
    let t2 = std::fs::read_to_string(&path).unwrap();
    assert_ne!(t2, text);
    assert_eq!(MachineFile::parse_with_password(&t2, &pw).unwrap().machine.description, "changed");

    let mut nopw = MachineFile::parse_with_password(&t2, &pw).unwrap();
    nopw.set_password(None);
    assert!(matches!(nopw.save(&path), Err(Error::PasswordRequired { .. })));
    assert!(matches!(nopw.try_to_xml(), Err(Error::PasswordRequired { .. })));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), t2);
}

#[test]
fn decrypting_writes_plain_machine() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("a.vbox");
    let pw = Password::from("pw");
    let mut f = MachineFile::new(machine(&pw));
    f.set_password(Some(pw.clone()));
    f.save(&path).unwrap();
    let mut f = MachineFile::load_with_password(&path, &pw).unwrap();
    f.machine.encryption.key_id.clear();
    f.machine.encryption.key_store.clear();
    f.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("<Machine ") && !text.contains("MachineEncrypted"));
    let back = MachineFile::parse(&text).unwrap();
    assert_eq!(back.machine.description, "top secret");
    assert_eq!(back.machine.encryption.log_key_id, "vm");
    assert_eq!(back.machine.hardware.firmware.nvram_key_id, "vm");
    assert!(text.contains("logKeyId=\"vm\"") && text.contains("<NVRAM path=\"Secret VM.nvram\" keyId=\"vm\" keyStore=\""));
}

/// A file sealed the way VirtualBox seals it: the `<Machine>` document on its
/// own with the namespace, data reused on a write that changes nothing.
#[test]
fn virtualbox_sealed_file() {
    let pw = Password::from("vbox");
    let uuid = "{0f0e0d0c-0b0a-0908-0706-050403020100}";
    let inner = format!(
        "<?xml version=\"1.0\"?>\n<Machine xmlns=\"http://www.virtualbox.org/\" uuid=\"{uuid}\" name=\"vb\" OSType=\"Other\" snapshotFolder=\"Snapshots\" lastStateChange=\"2024-01-01T00:00:00Z\">\n  <Hardware>\n    <Memory RAMSize=\"256\"/>\n  </Hardware>\n</Machine>\n"
    );
    let ks = key_store(&pw);
    let (dek, cipher) = crypt::unlock_key_store(&ks, &pw.0).unwrap();
    let u = Uuid::parse_str(&uuid[1..37]).unwrap();
    let data = crypt::seal(&dek, &cipher, &u, inner.as_bytes()).unwrap();
    let text = format!(
        "<?xml version=\"1.0\"?>\n<VirtualBox xmlns=\"http://www.virtualbox.org/\" version=\"1.19-linux\">\n  <MachineEncrypted uuid=\"{}\" keyId=\"{}\" keyStore=\"{}\">{}</MachineEncrypted>\n</VirtualBox>\n",
        uuid, "id1", ks, data
    );
    let f = MachineFile::parse_with_password(&text, &pw).unwrap();
    assert_eq!(f.machine.name, "vb");
    assert_eq!(f.machine.hardware.memory.size_mb, 256);
    assert_eq!(f.machine.encryption.key_id, "id1");
    let out = f.try_to_xml().unwrap();
    let h = encryption_header(&out).unwrap().unwrap();
    assert_eq!(h.key_store, ks);
    let back = MachineFile::parse_with_password(&out, &pw).unwrap();
    assert_eq!(back.machine, f.machine);
    assert_eq!(back.try_to_xml().unwrap(), out);
}
