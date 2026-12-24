// SPDX-License-Identifier: GPL-3.0-only
// SPDX-FileCopyrightText: 2026 Alexis Paques

mod common;

use oxy_vmware::VmxFile;

#[test]
fn every_corpus_file_round_trips_byte_for_byte() {
    for ext in ["vmx", "vmsd"] {
        for (name, bytes) in common::corpus_files(ext) {
            let f = VmxFile::parse(&bytes);
            assert_eq!(f.to_bytes(), bytes, "{name}");
        }
    }
}

#[test]
fn declared_charsets_are_decoded() {
    let xp = VmxFile::parse(&common::corpus("ws5-winxp-legacy.vmx"));
    assert_eq!(xp.encoding(), "windows-1252");
    assert_eq!(xp.get("annotation"), Some("Café kiosk\r\n\"legacy\" build|do not upgrade"));
    let win10 = VmxFile::parse(&common::corpus("ws14-win10-desktop.vmx"));
    assert_eq!(win10.get("sharedFolder1.hostPath"), Some("D:\\Fotos Été 2023"));
    let sj = VmxFile::parse(&common::corpus("crlf-shiftjis-escapes.vmx"));
    assert_eq!(sj.encoding(), "Shift_JIS");
    assert_eq!(sj.get("displayName"), Some("開発用 VM \"test\""));
    assert_eq!(sj.get("annotation"), Some("メモ: 保存\r\ntab\tend"));
    assert_eq!(sj.get("scsi0:0.fileName"), Some("disk|pipe.vmdk"));
}

#[test]
fn keys_are_case_insensitive_and_duplicates_resolve_to_the_last() {
    let sj = VmxFile::parse(&common::corpus("crlf-shiftjis-escapes.vmx"));
    assert_eq!(sj.get("MEMSIZE"), Some("1536"));
    assert_eq!(sj.duplicate_keys(), vec!["memsize".to_string()]);
    assert_eq!(sj.warnings().len(), 1, "{:?}", sj.warnings());
    let xp = VmxFile::parse(&common::corpus("ws5-winxp-legacy.vmx"));
    assert_eq!(xp.get("ethernet0.virtualDev"), Some("vlance"));
    assert_eq!(xp.key_spelling("ethernet0.virtualdev"), Some("Ethernet0.virtualDev"));
}

#[test]
fn edits_keep_comments_unknown_keys_order_and_line_endings() {
    let src = common::corpus("crlf-shiftjis-escapes.vmx");
    let mut f = VmxFile::parse(&src);
    f.set("numvcpus", "2");
    f.set("scsi0:1.present", "TRUE");
    f.set("scsi0:1.fileName", "second.vmdk");
    f.remove("sound.present");
    let out = f.to_bytes();
    let g = VmxFile::parse(&out);
    assert_eq!(g.encoding(), "Shift_JIS");
    assert_eq!(g.get("custom.unknownKey"), Some("kept"));
    assert_eq!(g.get("numvcpus"), Some("2"));
    assert!(g.get("sound.present").is_none());
    assert_eq!(g.comments().map(str::trim).collect::<Vec<_>>(), vec!["Hand edited after a crash", "disk"]);
    let text = encoding_text(&out);
    assert!(text.contains("this line is not a key value pair\r\n"));
    let keys: Vec<&str> = g.entries().map(|e| e.key.as_str()).collect();
    let pos = |k: &str| keys.iter().rposition(|x| *x == k).unwrap();
    assert!(pos("scsi0:0.mode") < pos("scsi0:1.present") && pos("scsi0:1.present") < pos("scsi0:1.fileName"));
    assert!(pos("scsi0:1.fileName") < pos("memsize"), "new keys go next to their device");
    let untouched: Vec<&[u8]> =
        src.split(|&b| b == b'\n').filter(|l| !l.starts_with(b"numvcpus") && !l.starts_with(b"sound.present")).collect();
    for l in untouched {
        assert!(out.windows(l.len()).any(|w| w == l), "line {:?} lost", String::from_utf8_lossy(l));
    }
}

fn encoding_text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn unencodable_value_switches_the_file_to_utf8() {
    let mut f = VmxFile::parse(&common::corpus("ws5-winxp-legacy.vmx"));
    f.set("displayName", "XP ✓ 試験");
    let out = f.to_bytes();
    let g = VmxFile::parse(&out);
    assert_eq!(g.encoding(), "UTF-8");
    assert_eq!(g.get(".encoding"), Some("UTF-8"));
    assert_eq!(g.get("displayName"), Some("XP ✓ 試験"));
    assert_eq!(g.get("annotation"), Some("Café kiosk\r\n\"legacy\" build|do not upgrade"));
}

#[test]
fn bom_and_missing_final_newline_survive() {
    let src = b"\xEF\xBB\xBF.encoding = \"UTF-8\"\nfoo = bar # trailing\nbaz = \"q\"";
    let mut f = VmxFile::parse(src);
    assert_eq!(f.get("foo"), Some("bar"));
    assert_eq!(f.to_bytes(), src);
    f.set("new.key", "1");
    assert_eq!(f.to_bytes(), b"\xEF\xBB\xBF.encoding = \"UTF-8\"\nfoo = bar # trailing\nbaz = \"q\"\nnew.key = \"1\"\n");
}

#[test]
fn undeclared_non_utf8_falls_back_to_windows_1252() {
    let f = VmxFile::parse(b"displayName = \"caf\xe9\"\n");
    assert_eq!(f.encoding(), "windows-1252");
    assert_eq!(f.get("displayName"), Some("café"));
    let g = VmxFile::parse(b".encoding = \"x-no-such-charset\"\nk = \"v\"\n");
    assert_eq!(g.get("k"), Some("v"));
    assert!(g.warnings().iter().any(|w| w.contains("unsupported")));
}
