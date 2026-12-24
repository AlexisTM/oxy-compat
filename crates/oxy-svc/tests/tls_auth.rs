// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques
// SPDX-FileCopyrightText: 2006-2026 Oracle and/or its affiliates

//! TLS with an encrypted key and password file, and the authentication
//! libraries other than `null` and `VBoxAuthSimple`.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;

use openssl::asn1::Asn1Time;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::rsa::Rsa;
use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode};
use openssl::symm::Cipher;
use openssl::x509::{X509Builder, X509NameBuilder};

fn self_signed(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "localhost").unwrap();
    let name = name.build();
    let mut b = X509Builder::new().unwrap();
    b.set_version(2).unwrap();
    b.set_subject_name(&name).unwrap();
    b.set_issuer_name(&name).unwrap();
    b.set_pubkey(&key).unwrap();
    b.set_not_before(&Asn1Time::days_from_now(0).unwrap()).unwrap();
    b.set_not_after(&Asn1Time::days_from_now(1).unwrap()).unwrap();
    b.sign(&key, MessageDigest::sha256()).unwrap();
    let cert = b.build();
    let mut pem = key.private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), b"hunter2").unwrap();
    pem.extend_from_slice(&cert.to_pem().unwrap());
    let keyfile = dir.join("server.pem");
    std::fs::write(&keyfile, pem).unwrap();
    let pw = dir.join("pw.txt");
    std::fs::write(&pw, "hunter2\n").unwrap();
    (keyfile, pw)
}

#[test]
fn tls_with_encrypted_key() {
    let tmp = tempfile::tempdir().unwrap();
    let (keyfile, pw) = self_signed(tmp.path());
    let env = common::start_with(|o| {
        o.ssl = true;
        o.keyfile = Some(keyfile.clone());
        o.passwordfile = Some(pw.display().to_string());
        o.dhfile = Some("2048".into());
        o.randfile = Some(pw.clone());
    });
    let port = env.ws.port();
    let mut c = SslConnector::builder(SslMethod::tls_client()).unwrap();
    c.set_verify(SslVerifyMode::NONE);
    let c = c.build();
    let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut s = c.connect("localhost", tcp).unwrap();
    let body = common::envelope("IWebsessionManager_logon", &[("username", "a"), ("password", "b")]);
    write!(s, "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains("IWebsessionManager_logonResponse"));

    let plain = ureq::post(&format!("http://127.0.0.1:{port}/")).timeout(std::time::Duration::from_secs(5)).send_string(&body).is_ok();
    assert!(!plain, "plain HTTP must not work on a TLS port");
}

#[test]
fn pam_denies_unknown_users() {
    let env = common::start_with(|o| o.authentication = Some("VBoxAuth".into()));
    let f = env.try_call("IWebsessionManager_logon", &[("username", "no-such-user-oxybox"), ("password", "x")]).unwrap_err();
    assert_eq!(f.kind, "RuntimeFault");
}

#[test]
fn external_auth_library() {
    let have_cc = Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success());
    if !have_cc {
        eprintln!("SKIPPED: no C compiler to build a test AuthEntry3 library");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("auth.c");
    std::fs::write(
        &src,
        "#include <string.h>\nint AuthEntry3(const char *c, const void *u, int g, const char *user, const char *pw, const char *d, int logon, unsigned id)\n{ return logon && strcmp(c, \"webservice\") == 0 && strcmp(user, \"good\") == 0 && strcmp(pw, \"pw\") == 0 ? 1 : 0; }\n",
    )
    .unwrap();
    let lib = tmp.path().join("libtestauth.so");
    assert!(Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(&lib).arg(&src).status().unwrap().success());
    let env = common::start_with(|o| o.authentication = Some(lib.display().to_string()));
    assert!(env.try_call("IWebsessionManager_logon", &[("username", "good"), ("password", "pw")]).is_ok());
    assert!(env.try_call("IWebsessionManager_logon", &[("username", "good"), ("password", "bad")]).is_err());
}
