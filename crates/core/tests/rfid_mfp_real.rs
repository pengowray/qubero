//! Proxmark3 MIFARE Plus key files, read with the `proxmark-mfp` template.
//!
//! No real key file was at hand. The files here are written in this test, with
//! made-up UIDs and keys, from the members the Proxmark3 client writes
//! (`docs/rfid-proxmark-json.md`). Expected values are worked out by hand.

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

type Doc = Document<MemSource>;

const KEY_1: &str = "101112131415161718191A1B1C1D1E1F";
const KEY_2: &str = "202122232425262728292A2B2C2D2E2F";

fn opened(json: &str) -> (Evaluator, Doc) {
    let bytes = json.as_bytes().to_vec();
    assert_eq!(formats::sniff_named(&bytes, bytes.len() as u64, "made.json"), Some("proxmark-mfp"));
    (Evaluator::new(formats::template("proxmark-mfp").unwrap()), Document::new(MemSource(bytes)))
}

/// A key file of `file_type` whose `SectorKeys` is `keys`.
fn made(file_type: &str, keys: &str) -> (Evaluator, Doc) {
    opened(&format!(
        r#"{{"Created": "proxmark3", "FileType": "{file_type}", "Card": {{"UID": "04A1B2C3D4E5F6", "SAK": "20", "ATQA": "0044", "ATS": "0C75778402C10521222324"}}, "SectorKeys": {{{keys}}}}}"#
    ))
}

/// The node a path of names reaches from the JSON. `>` steps into a string's
/// reading.
fn path(ev: &mut Evaluator, d: &Doc, names: &[&str]) -> Vec<usize> {
    let mut p = vec![0];
    for name in names {
        if *name == ">" {
            p.extend([0, 0]);
            continue;
        }
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} in {names:?}"));
    }
    p
}

fn node(ev: &mut Evaluator, d: &Doc, names: &[&str]) -> NodeInfo {
    let p = path(ev, d, names);
    ev.node(d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
}

fn int(ev: &mut Evaluator, d: &Doc, names: &[&str]) -> i128 {
    match node(ev, d, names).value {
        Value::Enum { raw, .. } => raw,
        v => v.as_int().unwrap_or_else(|| panic!("{names:?} is {v:?}")),
    }
}

/// The messages of every check that fails, and every node that does not read.
fn failures(ev: &mut Evaluator, d: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![vec![]];
    while let Some(at) = todo.pop() {
        let n = match ev.node(d, &at) {
            Ok(n) => n,
            Err(e) => {
                out.push(format!("{at:?} does not read: {e:?}"));
                continue;
            }
        };
        if let Some(v) = ev.valid_of(d, &at).unwrap().filter(|v| !v.ok) {
            out.push(format!("{v:?}"));
        }
        if let Some(p) = &n.problem {
            if ev.valid_of(d, &at).unwrap().is_none_or(|v| v.ok) {
                out.push(format!("{} is marked: {p:?}", n.name));
            }
        }
        todo.extend((0..n.child_count as usize).map(|i| [at.as_slice(), &[i]].concat()));
    }
    out
}

/// Sector 2's key A is 0x4000 + 2 * 2, and its key B one more: the example in
/// Jinmuyu's guide is 0x4004 for key A of sector 2. Sector 39 is the last of a
/// 4K card, and its key B, 0x404F, the last key number there is.
#[test]
fn sector_keys_have_their_key_numbers() {
    let keys = format!(r#""0": {{"KeyA": "{KEY_1}", "KeyB": "{KEY_2}"}}, "2": {{"KeyA": "{KEY_1}", "KeyB": "{KEY_2}"}}, "32": {{"KeyA": "{KEY_1}"}}, "39": {{"KeyB": "{KEY_2}"}}"#);
    let (mut ev, d) = made("mfpkeys", &keys);
    assert_eq!(failures(&mut ev, &d), [] as [String; 0]);
    for (sector, key, number) in [("0", "KeyA", 0x4000i128), ("0", "KeyB", 0x4001), ("2", "KeyA", 0x4004), ("2", "KeyB", 0x4005), ("32", "KeyA", 0x4040), ("39", "KeyB", 0x404F)] {
        assert_eq!(int(&mut ev, &d, &["SectorKeys", sector, key, ">", "key_number"]), number, "{sector} {key}");
        let named = node(&mut ev, &d, &["SectorKeys", sector, key, ">", "key_number"]).value;
        let name = format!("sector {sector} key {}", &key[3..]);
        assert!(matches!(&named, Value::Enum { name: Some(n), .. } if *n == name), "{named:?}");
        let bytes = node(&mut ev, &d, &["SectorKeys", sector, key, ">", "key"]);
        assert_eq!(bytes.size_bits, 128);
        let first = if key == "KeyA" { 0x10 } else { 0x20 };
        assert!(matches!(&bytes.value, Value::Bytes { preview, .. } if preview[0] == first), "{:?}", bytes.value);
    }
    // Sector 32 has no key B, and nothing stands in for it.
    let sector = path(&mut ev, &d, &["SectorKeys", "32"]);
    assert!(ev.child_named(&d, &sector, "KeyB").unwrap().is_none());
}

/// The client has room for 64 sectors, and no card has more than 40. A key
/// under a higher number has no key number.
#[test]
fn a_sector_no_card_has_gets_no_key_number() {
    let (mut ev, d) = made("mfpkeys", &format!(r#""40": {{"KeyA": "{KEY_1}"}}"#));
    assert_eq!(failures(&mut ev, &d), [] as [String; 0]);
    assert!(node(&mut ev, &d, &["SectorKeys", "40", "KeyA", ">", "key_number"]).absent);
}

/// The ATQA of a card with a 7-byte UID is 0x0044, and this FileType has its
/// high byte first.
#[test]
fn card_has_the_answers_to_select() {
    let (mut ev, d) = made("mfpkeys", "");
    assert_eq!(int(&mut ev, &d, &["Card", "ATQA", ">"]), 0x0044);
    let sak = node(&mut ev, &d, &["Card", "SAK", ">"]).value;
    assert!(matches!(&sak, Value::Enum { raw: 0x20, name: Some(n), .. } if n == "MIFARE Plus, security level 3"), "{sak:?}");
    assert_eq!(node(&mut ev, &d, &["Card", "UID", ">"]).size_bits, 56);
    assert_eq!(node(&mut ev, &d, &["Card", "ATS", ">"]).size_bits, 88);
    // A key file has no memory, so there is nothing to open and nothing that
    // repeats Card's bytes.
    assert!(ev.child_named(&d, &[], "memory").unwrap().is_none());
    let uid = path(&mut ev, &d, &["Card", "UID"]);
    assert!(ev.copies(&d, &uid).unwrap().is_empty());
}

/// A card can be set up to answer with a SAK that other cards use.
#[test]
fn another_sak_is_not_marked() {
    let (mut ev, d) = opened(r#"{"FileType": "mfpkeys", "Card": {"UID": "04A1B2C3000000", "SAK": "28", "ATQA": "0004"}, "SectorKeys": {}}"#);
    assert_eq!(failures(&mut ev, &d), [] as [String; 0]);
    assert_eq!(int(&mut ev, &d, &["Card", "SAK", ">"]), 0x28);
}

/// FileType `mfp` saved sectors 4 to 7 under "1", so the key has the four
/// sectors it may be for and no key number.
#[test]
fn an_old_file_says_which_sectors_a_key_may_be_for() {
    let (mut ev, d) = made("mfp", &format!(r#""1": {{"KeyA": "{KEY_1}"}}"#));
    assert_eq!(failures(&mut ev, &d), [] as [String; 0]);
    assert_eq!(int(&mut ev, &d, &["SectorKeys", "1", "KeyA", ">", "first_sector"]), 4);
    assert_eq!(int(&mut ev, &d, &["SectorKeys", "1", "KeyA", ">", "last_sector"]), 7);
    let key = path(&mut ev, &d, &["SectorKeys", "1", "KeyA", ">"]);
    assert!(ev.child_named(&d, &key, "key_number").unwrap().is_none());
}

#[test]
fn strings_of_the_wrong_length_are_marked() {
    let json = format!(r#"{{"FileType": "mfpkeys", "Card": {{"UID": "04A1B2C3", "SAK": "2000", "ATQA": "44"}}, "SectorKeys": {{"0": {{"KeyA": "1011", "KeyB": "{KEY_2}00"}}}}}}"#);
    let (mut ev, d) = opened(&json);
    let found = failures(&mut ev, &d);
    for said in [
        "UID should be 7 bytes (14 hex digits)",
        "SAK should be 1 byte (2 hex digits)",
        "ATQA should be 2 bytes (4 hex digits)",
        "KeyA should be 16 bytes (32 hex digits)",
        "KeyB should be 16 bytes (32 hex digits)",
    ] {
        assert_eq!(found.iter().filter(|f| f.contains(said)).count(), 1, "{said}: {found:?}");
    }
    assert_eq!(found.len(), 5, "{found:?}");
}

/// A member of `SectorKeys` whose name is not a sector number: the key still
/// reads, and only its number does not.
#[test]
fn a_key_under_a_name_that_is_no_number_still_reads() {
    let (mut ev, d) = made("mfpkeys", &format!(r#""x": {{"KeyA": "{KEY_1}"}}"#));
    assert_eq!(node(&mut ev, &d, &["SectorKeys", "x", "KeyA", ">", "key"]).size_bits, 128);
    let found = failures(&mut ev, &d);
    assert_eq!(found.len(), 1, "{found:?}");
}
