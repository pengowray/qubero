//! Proxmark3 MIFARE DESFire card images and key files, read with the
//! `proxmark-desfire` template.
//!
//! The real files live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each test on them says so and passes. The
//! samples have no old `mfdes` key file, no transaction MAC file, no record
//! file written as `Data`, no signature and no file that was not read, so the
//! fixtures in `fixtures/rfid/desfire/` are made by hand from the dump
//! format's description, with a made-up UID.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLES: &[&str] = &[
    "hf-mfdes-ev1-4k-empty.json",
    "hf-mfdes-ev1-4k-empty-keys.json",
    "hf-mfdes-ev1-8k-empty.json",
    "hf-mfdes-ev1-8k-empty-keys.json",
    "hf-mfdes-ev1-8k-test.json",
    "hf-mfdes-ev1-8k-test-keys.json",
];

const TEMPLATE: &str = "proxmark-desfire";

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rfid/desfire").join(name)).unwrap()
}

/// The bytes opened with the template they are recognised as, which has to be
/// `proxmark-desfire`.
fn open_bytes(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, name), Some(TEMPLATE), "{name}");
    (Evaluator::new(formats::template(TEMPLATE).unwrap()), Document::new(MemSource(bytes)))
}

fn open(name: &str) -> Option<(Evaluator, Document<MemSource>)> {
    let bytes = std::fs::read(rfid_dir()?.join(name)).unwrap();
    Some(open_bytes(bytes, name))
}

/// The node a path of names reaches from the root. `>` steps into a JSON
/// string's reading: through the decoded run to what it is read as.
fn path(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<usize> {
    let mut p = Vec::new();
    for name in names {
        if *name == ">" {
            p.extend([0, 0]);
            continue;
        }
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
    }
    p
}

fn int(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> i128 {
    let p = path(ev, d, names);
    ev.node(d, &p).unwrap().value.as_int().unwrap_or_else(|| panic!("{names:?} is not a number"))
}

fn enum_name(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> String {
    let p = path(ev, d, names);
    match ev.node(d, &p).unwrap().value {
        Value::Enum { name: Some(n), .. } => n,
        v => panic!("{names:?} is {v:?}"),
    }
}

/// How many bytes a JSON string's reading holds.
fn reading_bytes(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> u64 {
    let p = path(ev, d, names);
    ev.node(d, &[p.as_slice(), &[0, 0]].concat()).unwrap().size_bits / 8
}

/// The first bytes of a run of bytes, as the listing previews them.
fn decoded(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<u8> {
    let p = path(ev, d, names);
    match ev.node(d, &p).unwrap().value {
        Value::Bytes { preview, .. } => preview.to_vec(),
        v => panic!("{names:?} is {v:?}"),
    }
}

/// Every node read and every constraint asked. What does not read or does not
/// hold is returned, by the name of the node.
fn failures(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<String> {
    fn walk(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], out: &mut Vec<String>) {
        let n = match ev.node(d, path) {
            Ok(n) => n,
            Err(e) => return out.push(format!("{path:?} does not read: {e:?}")),
        };
        match ev.valid_of(d, path) {
            Ok(Some(v)) if !v.ok => out.push(format!("{path:?}: {}", v.text)),
            Err(EvalError::Failed(e)) => out.push(format!("{path:?} ({}) cannot be checked: {e}", n.name)),
            Err(e) => out.push(format!("{path:?} ({}) cannot be checked: {e:?}", n.name)),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            walk(ev, d, &[path, &[i]].concat(), out);
        }
    }
    let mut out = Vec::new();
    walk(ev, d, &[], &mut out);
    out
}

#[test]
fn every_desfire_sample_is_recognised_and_reads_with_no_failures() {
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { return };
        let found = failures(&mut ev, &d);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        // No memory: the JSON is all there is.
        assert_eq!(ev.node(&d, &[]).unwrap().child_count, 1, "{name}");
        assert!(ev.node(&d, &[]).unwrap().open_anywhere.is_empty(), "{name}");
    }
}

#[test]
fn the_version_answers_give_the_generation_and_storage_size() {
    for (name, bytes) in [("hf-mfdes-ev1-4k-empty.json", 4096), ("hf-mfdes-ev1-8k-empty.json", 8192), ("hf-mfdes-ev1-8k-test.json", 8192)] {
        let Some((mut ev, d)) = open(name) else { return };
        for v in ["VersionHW", "VersionSW"] {
            assert_eq!(enum_name(&mut ev, &d, &["json", "Card", v, ">", "vendor"]), "NXP", "{name}");
            assert_eq!(enum_name(&mut ev, &d, &["json", "Card", v, ">", "type"]), "DESFire", "{name}");
            assert_eq!(enum_name(&mut ev, &d, &["json", "Card", v, ">", "major_version"]), "EV1", "{name}");
            assert_eq!(int(&mut ev, &d, &["json", "Card", v, ">", "storage_bytes"]), bytes, "{name} {v}");
        }
        let prod = ["json", "Card", "VersionProd", ">"];
        assert_eq!(int(&mut ev, &d, &[&prod[..], &["production_week"]].concat()), 0x27, "{name}");
        assert_eq!(int(&mut ev, &d, &[&prod[..], &["fab_key_bit"]].concat()), 0, "{name}");
        assert_eq!(int(&mut ev, &d, &[&prod[..], &["production_year"]].concat()), 0x17, "{name}");
        assert_eq!(int(&mut ev, &d, &["json", "Card", "SAK", ">"]), 0x20, "{name}");
    }
}

#[test]
fn applications_read_their_key_settings_and_key_counts() {
    let Some((mut ev, d)) = open("hf-mfdes-ev1-8k-test.json") else { return };
    // AID, KeyType as the file writes it, NumKeysRaw's key type and count.
    for (aid, key_type, count, key_bytes) in [("000000", "DES or 2TDEA", 1, 16), ("010203", "AES", 3, 16), ("112233", "DES or 2TDEA", 2, 16), ("AABBCC", "3TDEA", 5, 24)] {
        let app = ["json", "Applications", aid];
        assert_eq!(enum_name(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "key_type"]].concat()), key_type, "{aid}");
        assert_eq!(int(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "key_count"]].concat()), count, "{aid}");
        assert_eq!(int(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "iso_file_ids"]].concat()), 0, "{aid}");
        assert_eq!(reading_bytes(&mut ev, &d, &[&app[..], &["Keys", "0", "Key"]].concat()), key_bytes, "{aid}");
    }
    // 0x0F at the card level: every flag set; 0x0B in an application: key 0
    // changes the keys, and creating and deleting needs the master key.
    assert_eq!(int(&mut ev, &d, &["json", "Applications", "000000", "KeySettings", ">", "flags"]), 0xF);
    assert_eq!(int(&mut ev, &d, &["json", "Applications", "010203", "KeySettings", ">", "flags"]), 0xB);
    assert_eq!(enum_name(&mut ev, &d, &["json", "Applications", "010203", "KeySettings", ">", "change_key_access"]), "key 0");
    assert_eq!(int(&mut ev, &d, &["json", "Applications", "010203", "ISOFileID", ">"]), 0x1234);
    assert_eq!(reading_bytes(&mut ev, &d, &["json", "Applications", "010203", "DFName"]), 5);
}

#[test]
fn files_read_their_type_rights_and_contents() {
    let Some((mut ev, d)) = open("hf-mfdes-ev1-8k-test.json") else { return };
    let file = |aid: &'static str, f: &'static str| ["json", "Applications", aid, "Files", f];
    for (aid, f, ty) in [("010203", "01", "standard data"), ("010203", "02", "backup data"), ("112233", "00", "value"), ("112233", "01", "linear record"), ("AABBCC", "05", "cyclic record"), ("AABBCC", "03", "standard data")] {
        assert_eq!(enum_name(&mut ev, &d, &[&file(aid, f)[..], &["TypeRaw", ">"]].concat()), ty, "{aid} {f}");
    }
    // "1200": read with key 1, write with key 2, both and changing with key 0.
    let rights = [&file("010203", "02")[..], &["AccessRights", ">"]].concat();
    let right = |ev: &mut Evaluator, which: &str| enum_name(ev, &d, &[&rights[..], &[which]].concat());
    assert_eq!([right(&mut ev, "read"), right(&mut ev, "write"), right(&mut ev, "read_write"), right(&mut ev, "change")], ["key 1", "key 2", "key 0", "key 0"]);
    let free = [&file("010203", "01")[..], &["AccessRights", ">", "change"]].concat();
    assert_eq!(enum_name(&mut ev, &d, &free), "free access");
    // Data is as long as FileSize says, and opens as text the test wrote.
    assert_eq!(reading_bytes(&mut ev, &d, &[&file("010203", "01")[..], &["Data"]].concat()), 256);
    assert_eq!(reading_bytes(&mut ev, &d, &[&file("010203", "02")[..], &["Data"]].concat()), 128);
    assert_eq!(reading_bytes(&mut ev, &d, &[&file("AABBCC", "03")[..], &["Data"]].concat()), 64);
    // The reading lies over the digits, so its first bytes are the first
    // digits of the string.
    let data = path(&mut ev, &d, &[&file("010203", "01")[..], &["Data"]].concat());
    let start = ev.node(&d, &[data.as_slice(), &[0]].concat()).unwrap().offset_bits / 8;
    assert_eq!(&d.source().0[start as usize..start as usize + 18], b"50726F786D61726B33");
    // The reading decodes the digits: the test card's text, and a record's.
    assert_eq!(&decoded(&mut ev, &d, &[&file("010203", "01")[..], &["Data", ">"]].concat())[..13], b"Proxmark3 DES");
    assert_eq!(&decoded(&mut ev, &d, &[&file("112233", "01")[..], &["Records", "1", ">"]].concat())[..13], b"linear rec #0");
    // Records are RecordSize bytes each.
    assert_eq!(reading_bytes(&mut ev, &d, &[&file("112233", "01")[..], &["Records", "1"]].concat()), 16);
    assert_eq!(reading_bytes(&mut ev, &d, &[&file("AABBCC", "05")[..], &["Records", "0"]].concat()), 24);
}

#[test]
fn a_key_file_reads_its_keys_by_algorithm() {
    let Some((mut ev, d)) = open("hf-mfdes-ev1-8k-test-keys.json") else { return };
    for (aid, algorithm, keys, bytes) in [("010203", "AES", 3, 16), ("112233", "2TDEA", 2, 16), ("AABBCC", "3TDEA", 5, 24)] {
        let table = path(&mut ev, &d, &["json", "Applications", aid, algorithm]);
        assert_eq!(ev.node(&d, &table).unwrap().child_count, keys, "{aid}");
        assert_eq!(reading_bytes(&mut ev, &d, &["json", "Applications", aid, algorithm, "0", "Key"]), bytes, "{aid}");
    }
}

/// The failures in a fixture: which constraint failed, by message, sorted.
fn fixture_failures(name: &str) -> (Evaluator, Document<MemSource>, Vec<String>) {
    let (mut ev, d) = open_bytes(fixture(name), name);
    let mut found: Vec<String> = failures(&mut ev, &d).into_iter().map(|f| f.split_once(": Fails the check: ").map(|(_, m)| m.to_string()).unwrap_or(f)).collect();
    found.sort();
    (ev, d, found)
}

#[test]
fn an_old_key_file_reads_its_tables_and_marks_a_short_key() {
    let (mut ev, d, found) = fixture_failures("synthetic-mfdes-old-keys.json");
    assert_eq!(found, ["An AES key should be 16 bytes (32 hex digits)"]);
    for (algorithm, bytes) in [("DES", 8), ("3DES", 16), ("AES", 16), ("K3KDES", 24)] {
        assert_eq!(reading_bytes(&mut ev, &d, &["json", algorithm, "0", "Key"]), bytes, "{algorithm}");
    }
}

/// The old key file has the ATQA high byte first and the newer two have it low
/// byte first. The cards are all DESFire, whose ATQA is 0x0344.
#[test]
fn the_atqa_is_read_in_the_byte_order_of_its_filetype() {
    let value = |ev: &mut Evaluator, d: &Document<MemSource>| int(ev, d, &["json", "Card", "ATQA", ">"]);
    for name in ["synthetic-mfdes-old-keys.json", "synthetic-mfdes-v2-keys.json", "synthetic-mfdes-v1-files.json"] {
        let (mut ev, d) = open_bytes(fixture(name), name);
        assert_eq!(value(&mut ev, &d), 0x0344, "{name}");
    }
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { continue };
        assert_eq!(value(&mut ev, &d), 0x0344, "{name}");
    }
}

#[test]
fn a_v2_key_file_marks_a_key_too_long_for_its_algorithm() {
    let (mut ev, d, found) = fixture_failures("synthetic-mfdes-v2-keys.json");
    assert_eq!(found, ["A DES key should be 8 bytes (16 hex digits)"]);
    assert_eq!(reading_bytes(&mut ev, &d, &["json", "Applications", "F00001", "AES", "3", "Key"]), 16);
}

#[test]
fn a_card_image_with_every_kind_of_file_reads() {
    let (mut ev, d, found) = fixture_failures("synthetic-mfdes-v1-files.json");
    // The one wrong value in the file: a 3-byte key.
    assert_eq!(found, ["A key should be 8, 16 or 24 bytes (16, 32 or 48 hex digits)"]);
    assert_eq!(enum_name(&mut ev, &d, &["json", "Card", "VersionHW", ">", "major_version"]), "EV3");
    assert_eq!(reading_bytes(&mut ev, &d, &["json", "Card", "Signature"]), 56);
    let prod = ["json", "Card", "VersionProd", ">"];
    // 0x85: the top bit is FabKey's, and the week is 05.
    assert_eq!(int(&mut ev, &d, &[&prod[..], &["production_week"]].concat()), 0x05);
    assert_eq!(int(&mut ev, &d, &[&prod[..], &["fab_key_bit"]].concat()), 1);
    assert_eq!(int(&mut ev, &d, &[&prod[..], &["production_year"]].concat()), 0x21);
    let app = ["json", "Applications", "A1B2C3"];
    // 0xEB: each key changes itself; configuration changeable, directory
    // list without master key, master key changeable.
    assert_eq!(enum_name(&mut ev, &d, &[&app[..], &["KeySettings", ">", "change_key_access"]].concat()), "the key being changed");
    assert_eq!(int(&mut ev, &d, &[&app[..], &["KeySettings", ">", "flags"]].concat()), 0xB);
    // 0xA4: AES, the ISO file ID bit set, 4 keys.
    assert_eq!(enum_name(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "key_type"]].concat()), "AES");
    assert_eq!(int(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "iso_file_ids"]].concat()), 1);
    assert_eq!(int(&mut ev, &d, &[&app[..], &["NumKeysRaw", ">", "key_count"]].concat()), 4);
    // Key 1 has a version and no key.
    assert_eq!(int(&mut ev, &d, &[&app[..], &["Keys", "1", "Version", ">"]].concat()), 0x01);
    let key1 = path(&mut ev, &d, &[&app[..], &["Keys", "1"]].concat());
    assert!(ev.child_named(&d, &key1, "Key").unwrap().is_none());
    let file = |f: &'static str, rest: &[&'static str]| [&app[..], &["Files", f], rest].concat();
    // The transaction MAC file's 12 bytes, and the record file that did not
    // split into whole records, as Data.
    assert_eq!(enum_name(&mut ev, &d, &file("0F", &["TypeRaw", ">"])), "transaction MAC");
    assert_eq!(reading_bytes(&mut ev, &d, &file("0F", &["Data"])), 12);
    assert_eq!(enum_name(&mut ev, &d, &file("0F", &["AccessRights", ">", "read"])), "no access");
    assert_eq!(enum_name(&mut ev, &d, &file("0F", &["AccessRights", ">", "write"])), "key 0");
    assert_eq!(reading_bytes(&mut ev, &d, &file("01", &["Data"])), 11);
    assert_eq!(int(&mut ev, &d, &file("01", &["ISOFileID", ">"])), 0xE104);
    let extra = file("01", &["AdditionalAccessRights", "0", ">"]);
    let right = |ev: &mut Evaluator, which: &str| enum_name(ev, &d, &[&extra[..], &[which]].concat());
    assert_eq!([right(&mut ev, "read"), right(&mut ev, "write"), right(&mut ev, "read_write"), right(&mut ev, "change")], ["key 1", "no access", "free access", "key 2"]);
    // A value file has its limits as JSON numbers. LimitedCredit 0x03:
    // limited credit and free GetValue.
    assert_eq!(int(&mut ev, &d, &file("02", &["LimitedCredit", ">"])), 3);
    // A file that was not read has no Data.
    let unread = path(&mut ev, &d, &file("03", &[]));
    assert!(ev.child_named(&d, &unread, "Data").unwrap().is_none());
}

#[test]
fn a_version_names_its_generation_by_type_and_major_version() {
    let (mut ev, d, found) = fixture_failures("synthetic-mfdes-v1-other-versions.json");
    assert!(found.is_empty(), "{found:?}");
    // MIFARE Plus with major version 0x22, which on a DESFire would be EV2 XL,
    // and storage_size 0xFF, which no DESFire answers.
    let hw = ["json", "Card", "VersionHW", ">"];
    assert_eq!(enum_name(&mut ev, &d, &[&hw[..], &["type"]].concat()), "MIFARE Plus");
    assert_eq!(enum_name(&mut ev, &d, &[&hw[..], &["major_version"]].concat()), "0x22");
    let storage_bytes = path(&mut ev, &d, &[&hw[..], &["storage_bytes"]].concat());
    assert!(ev.node(&d, &storage_bytes).unwrap().absent);
    // DESFire on a microcontroller, major version 0x43: EV3.
    let sw = ["json", "Card", "VersionSW", ">"];
    assert_eq!(enum_name(&mut ev, &d, &[&sw[..], &["type"]].concat()), "DESFire on a microcontroller");
    assert_eq!(enum_name(&mut ev, &d, &[&sw[..], &["major_version"]].concat()), "EV3");
}
