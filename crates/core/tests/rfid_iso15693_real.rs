//! Proxmark3 ISO 15693 dumps, read with the `proxmark-iso15693` template.
//!
//! The two real files in the sample collection, under `rfid/`, are the old
//! `15693` form, with the whole memory in one `raw` string. Point
//! `QUBERO_SAMPLES` at the collection, or keep it beside the repository as
//! `qubero-samples`. With neither, the tests of those files say so and pass.
//!
//! The newer forms (`15693 v2` to `v5`) have no real samples. Their fixtures,
//! in `tests/fixtures/rfid/iso15693/`, are made by hand from the writer facts
//! in `docs/rfid-proxmark-json.md`, and the dumps built inside the tests are
//! too.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const TEMPLATE: &str = "proxmark-iso15693";
const JSON: usize = 0;
const MEMORY: usize = 1;

/// The real dumps: the memory's size in bytes, and how many 4-byte blocks.
const REAL: &[(&str, u64, u64)] = &[("hotel-hf-15-3B9783520A8107E0-dump.json", 128, 32), ("hotel-hf-15-5478E376500104E0-dump.json", 112, 28)];

/// The hand-made dumps: the memory's size in bytes and its block size.
const FIXTURES: &[(&str, u64, u64)] = &[
    ("synthetic-15693-v2.json", 16, 4),
    ("synthetic-15693-v3.json", 32, 8),
    ("synthetic-15693-v4.json", 64, 8),
    ("synthetic-15693-v5-ndef.json", 112, 4),
];

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rfid/iso15693").join(name)).unwrap()
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

/// The bytes opened with the template they are recognised as, which has to
/// be this family's.
fn open_bytes(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    assert_eq!(sniffed(&bytes, name), Some(TEMPLATE), "{name}");
    (Evaluator::new(formats::template(TEMPLATE).unwrap()), Document::new(MemSource(bytes)))
}

fn made(json: &str) -> (Evaluator, Document<MemSource>) {
    open_bytes(json.as_bytes().to_vec(), "made.json")
}

/// A `15693 v5` dump with `card` as its `Card` members and `blocks` as its
/// blocks, numbered from 0.
fn v5(card: &str, blocks: &[&str]) -> (Evaluator, Document<MemSource>) {
    let blocks: Vec<String> = blocks.iter().enumerate().map(|(i, b)| format!("\"{i}\": \"{b}\"")).collect();
    made(&format!("{{\"Created\": \"proxmark3\", \"FileType\": \"15693 v5\", \"Card\": {{{card}}}, \"blocks\": {{{}}}}}", blocks.join(", ")))
}

/// The node a path of names reaches. A number steps to that element of a list.
fn named(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], names: &[&str]) -> Vec<usize> {
    let mut p = path.to_vec();
    for name in names {
        if let Ok(i) = name.parse::<usize>() {
            p.push(i);
            continue;
        }
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
    }
    p
}

/// What a member of `json.Card` is read as: the value under its string.
fn card_value(ev: &mut Evaluator, d: &Document<MemSource>, member: &str) -> Vec<usize> {
    let p = named(ev, d, &[JSON], &["Card", member]);
    [p, vec![0, 0]].concat()
}

fn at(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], names: &[&str]) -> NodeInfo {
    let p = named(ev, d, path, names);
    ev.node(d, &p).unwrap()
}

fn card_node(ev: &mut Evaluator, d: &Document<MemSource>, member: &str) -> NodeInfo {
    let p = card_value(ev, d, member);
    ev.node(d, &p).unwrap()
}

fn enum_of(v: Value) -> (i128, Option<String>) {
    match v {
        Value::Enum { raw, name, .. } => (raw, name),
        other => panic!("not an enum: {other:?}"),
    }
}

/// Every node under `path`, read, with each constraint asked. A node that
/// does not read, or a constraint that does not hold, is a failure, unless
/// it lies in a hole of the memory, which says why when read: `holes` holds
/// those reasons.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], holes: &[String], failures: &mut Vec<String>) {
    let in_hole = |e: &EvalError| matches!(e, EvalError::Failed(why) if holes.iter().any(|h| why.contains(h.as_str())));
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(e) if in_hole(&e) => return,
        Err(e) => return failures.push(format!("{path:?} does not read: {e:?}")),
    };
    if let Some(p) = &n.problem {
        failures.push(format!("{path:?} ({}) is marked: {p:?}", n.name));
    }
    match ev.valid_of(d, path) {
        Ok(Some(v)) if !v.ok => failures.push(format!("{path:?} ({}) does not hold: {v:?}", n.name)),
        Err(e) if in_hole(&e) => {}
        Err(e) => failures.push(format!("{path:?} ({}) cannot be checked: {e:?}", n.name)),
        _ => {}
    }
    for i in 0..n.child_count as usize {
        let mut child = path.to_vec();
        child.push(i);
        read_all(ev, d, &child, holes, failures);
    }
}

/// Reads the whole dump and gives the memory's size, its slot and the
/// reasons for its holes. Fails on any node outside a hole that does not
/// read or is marked.
fn read_clean(ev: &mut Evaluator, d: &Document<MemSource>, what: &str) -> (u64, Option<u64>, Vec<(u64, u64)>) {
    let facts = ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream");
    let holes: Vec<String> = facts.holes.iter().map(|h| h.why.clone()).collect();
    let mut failures = Vec::new();
    read_all(ev, d, &[], &holes, &mut failures);
    assert!(failures.is_empty(), "{what}:\n{}", failures.join("\n"));
    assert!(facts.notes.is_empty(), "{what}: {:?}", facts.notes);
    let size = ev.node(d, &[MEMORY, 0]).unwrap().size_bits / 8;
    (size, facts.slot, facts.holes.iter().map(|h| (h.at, h.len)).collect())
}

/// The memory's bytes, when it is small enough to be held whole.
fn memory_bytes(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<u8> {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().expect("small enough to open");
    ev.space(id).unwrap().held().expect("held whole").to_vec()
}

/// The two hotel tags are the old form: the memory in `raw`, read as 4-byte
/// blocks, with no capability container. The memory is the bytes the `raw`
/// digits stand for.
#[test]
fn the_real_raw_dumps_read_as_4_byte_blocks() {
    let Some(dir) = rfid_dir() else { return };
    for &(name, size, count) in REAL {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        let (mut ev, d) = open_bytes(bytes.clone(), name);
        assert_eq!(read_clean(&mut ev, &d, name), (size, None, vec![]), "{name}");
        let blocks = named(&mut ev, &d, &[MEMORY, 0], &["blocks"]);
        assert_eq!(ev.node(&d, &blocks).unwrap().child_count, count, "{name}");
        let rest = named(&mut ev, &d, &[MEMORY, 0], &["rest"]);
        assert!(ev.node(&d, &rest).unwrap().absent, "{name}");
        let text = String::from_utf8(bytes).unwrap();
        let raw = text.split("\"raw\": \"").nth(1).unwrap().split('"').next().unwrap();
        let want: Vec<u8> = (0..raw.len()).step_by(2).map(|i| u8::from_str_radix(&raw[i..i + 2], 16).unwrap()).collect();
        assert_eq!(memory_bytes(&mut ev, &d), want, "{name}");
    }
}

/// Each hand-made dump is recognised, reads with nothing marked, and has the
/// block size its FileType or its `Card.bytesperpage` gives.
#[test]
fn every_fixture_reads_with_its_block_size() {
    for &(name, size, slot) in FIXTURES {
        let (mut ev, d) = open_bytes(fixture(name), name);
        assert_eq!(read_clean(&mut ev, &d, name), (size, Some(slot), vec![]), "{name}");
    }
}

/// The v4 fixture is 8 blocks of 8 bytes, block n holding 0x40 + 8n onward.
#[test]
fn a_v4_dump_reads_blocks_of_bytesperpage() {
    let (mut ev, d) = open_bytes(fixture("synthetic-15693-v4.json"), "v4");
    let blocks = named(&mut ev, &d, &[MEMORY, 0], &["blocks"]);
    assert_eq!(ev.node(&d, &blocks).unwrap().child_count, 8);
    let third = ev.node(&d, &[blocks, vec![3]].concat()).unwrap();
    assert_eq!((third.offset_bits / 8, third.size_bits / 8), (24, 8));
    assert_eq!(memory_bytes(&mut ev, &d), (0x40u8..0x80).collect::<Vec<_>>());
    let count = card_node(&mut ev, &d, "pagescount");
    assert_eq!(count.value.as_int(), Some(8));
}

/// The UID is written least significant byte first: serial number, then the
/// manufacturer code, then 0xE0. NXP's IC type is the serial number's top
/// byte.
#[test]
fn the_uid_reads_as_serial_manufacturer_and_chip() {
    let (mut ev, d) = open_bytes(fixture("synthetic-15693-v5-ndef.json"), "v5");
    let uid = card_value(&mut ev, &d, "uid");
    let serial = named(&mut ev, &d, &uid, &["serial_number"]);
    assert_eq!(enum_of(ev.node(&d, &serial).unwrap().value), (0x01_44_55_66_77_88, Some("0x014455667788".into())));
    let maker = named(&mut ev, &d, &uid, &["manufacturer"]);
    assert_eq!(enum_of(ev.node(&d, &maker).unwrap().value), (0x04, Some("NXP".into())));
    let chip = named(&mut ev, &d, &uid, &["chip"]);
    assert_eq!(enum_of(ev.node(&d, &chip).unwrap().value), (0x01, Some("ICODE SLI, SLIX or SLIX2".into())));
    let class = named(&mut ev, &d, &uid, &["allocation_class"]);
    assert!(ev.valid_of(&d, &class).unwrap().expect("a constraint").ok);

    // A TI tag has no NXP chip, and its UID ends in 0xE0 too.
    let (mut ev, d) = open_bytes(fixture("synthetic-15693-v4.json"), "v4");
    let uid = card_value(&mut ev, &d, "uid");
    let maker = named(&mut ev, &d, &uid, &["manufacturer"]);
    assert_eq!(enum_of(ev.node(&d, &maker).unwrap().value), (0x07, Some("Texas Instruments".into())));
    let chip = named(&mut ev, &d, &uid, &["chip"]);
    assert!(ev.node(&d, &chip).unwrap().absent);
}

/// A UID that does not end in 0xE0 is marked; a manufacturer code that is
/// not in the list is named as unlisted, not marked.
#[test]
fn a_uid_not_ending_in_e0_is_marked() {
    let (mut ev, d) = v5(r#""uid": "8877665544012CE1", "bytesperpage": "04", "pagescount": "0100""#, &["00000000"]);
    let uid = card_value(&mut ev, &d, "uid");
    let class = named(&mut ev, &d, &uid, &["allocation_class"]);
    let verdict = ev.valid_of(&d, &class).unwrap().expect("a constraint");
    assert!(!verdict.ok);
    assert!(format!("{verdict:?}").contains("Should be 0xE0"), "{verdict:?}");
    let maker = at(&mut ev, &d, &uid, &["manufacturer"]);
    assert_eq!(enum_of(maker.value), (0x2C, Some("unlisted manufacturer".into())));
    assert!(maker.problem.is_none(), "{:?}", maker.problem);
}

/// The other `Card` members: the AFI's family is its high nibble, the lock
/// flags and the emulator state are named, and `locks` has a flag a block.
#[test]
fn card_members_read_as_their_values() {
    let (mut ev, d) = open_bytes(fixture("synthetic-15693-v5-ndef.json"), "v5");
    let afi = card_value(&mut ev, &d, "afi");
    let family = at(&mut ev, &d, &afi, &["family"]);
    assert_eq!(enum_of(family.value), (3, Some("identification".into())));
    let sub = at(&mut ev, &d, &afi, &["sub_family"]);
    assert_eq!(sub.value.as_int(), Some(8));
    let lock = card_node(&mut ev, &d, "afilock");
    assert_eq!(enum_of(lock.value), (1, Some("locked".into())));
    let state = card_node(&mut ev, &d, "state");
    assert_eq!(enum_of(state.value), (3, Some("selected".into())));
    let count = card_node(&mut ev, &d, "pagescount");
    assert_eq!(count.value.as_int(), Some(28));
    let locks = card_value(&mut ev, &d, "locks");
    assert_eq!(ev.node(&d, &locks).unwrap().child_count, 28);
    assert_eq!(enum_of(ev.node(&d, &[locks.clone(), vec![0]].concat()).unwrap().value), (1, Some("locked".into())));
    assert_eq!(enum_of(ev.node(&d, &[locks, vec![1]].concat()).unwrap().value), (0, Some("not locked".into())));
}

/// A `pagescount` of 3 bytes is neither form, and says so.
#[test]
fn a_pagescount_of_the_wrong_size_is_marked() {
    let (mut ev, d) = v5(r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "010000""#, &["00000000"]);
    let p = [card_value(&mut ev, &d, "pagescount"), vec![0]].concat();
    let verdict = ev.valid_of(&d, &p).unwrap().expect("a constraint");
    assert!(!verdict.ok && format!("{verdict:?}").contains("1 byte (v4) or 2 bytes (v5)"), "{verdict:?}");
}

/// The NFC fixture: a 4-byte capability container, then the data area of
/// MLEN 13 times 8 bytes.
#[test]
fn an_nfc_tag_reads_its_capability_container() {
    let (mut ev, d) = open_bytes(fixture("synthetic-15693-v5-ndef.json"), "v5");
    let cc = named(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "capability_container"]);
    assert_eq!(ev.node(&d, &cc).unwrap().size_bits, 32);
    let field = |ev: &mut Evaluator, name: &str| at(ev, &d, &cc, &[name]).value;
    assert_eq!(enum_of(field(&mut ev, "magic_number")), (0xE1, Some("1-byte block addresses".into())));
    assert_eq!(field(&mut ev, "major_version").as_int(), Some(1));
    assert_eq!(field(&mut ev, "minor_version").as_int(), Some(0));
    assert_eq!(enum_of(field(&mut ev, "write_access")), (0, Some("always".into())));
    assert_eq!(field(&mut ev, "mlen").as_int(), Some(13));
    match field(&mut ev, "features") {
        Value::Flags { set, .. } => assert_eq!(set, ["MBREAD"]),
        other => panic!("{other:?}"),
    }
    let area = at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "data_area"]);
    assert_eq!((area.offset_bits / 8, area.size_bits / 8), (4, 104));
    // The blocks are read too, over the same bytes.
    assert_eq!(at(&mut ev, &d, &[MEMORY, 0], &["blocks"]).child_count, 28);
}

/// An 8-byte capability container, with MLEN 0, gives the size in bytes 6 and
/// 7; a data area larger than the memory stops where the memory does.
#[test]
fn an_8_byte_capability_container_and_a_short_memory() {
    let (mut ev, d) = v5(r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "0400""#, &["E2400001", "00000100", "03000000", "FE000000"]);
    assert_eq!(read_clean(&mut ev, &d, "8-byte CC"), (16, Some(4), vec![]));
    let cc = named(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "capability_container"]);
    assert_eq!(ev.node(&d, &cc).unwrap().size_bits, 64);
    let mlen = at(&mut ev, &d, &cc, &["extended_mlen"]);
    assert_eq!(mlen.value.as_int(), Some(0x100));
    let area = at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "data_area"]);
    assert_eq!((area.offset_bits / 8, area.size_bits / 8), (8, 8));
}

/// Memory too short for the capability container: MLEN 0 means 8 bytes and
/// there are 4, which read as one block.
#[test]
fn a_memory_too_short_for_its_capability_container() {
    let (mut ev, d) = v5(r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "0100""#, &["E2400001"]);
    assert_eq!(read_clean(&mut ev, &d, "short"), (4, Some(4), vec![]));
    assert!(at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0"]).absent);
    assert_eq!(at(&mut ev, &d, &[MEMORY, 0], &["blocks"]).child_count, 1);
}

/// A dump without block 0 has a hole there, and the blocks after it stay in
/// place and read.
#[test]
fn a_missing_block_0_is_a_hole() {
    let (mut ev, d) = made(r#"{"Created": "proxmark3", "FileType": "15693 v2", "blocks": {"1": "11111111", "2": "22222222", "3": "33333333"}}"#);
    assert_eq!(read_clean(&mut ev, &d, "no block 0"), (16, Some(4), vec![(0, 4)]));
    let blocks = named(&mut ev, &d, &[MEMORY, 0], &["blocks"]);
    let second = ev.node(&d, &[blocks, vec![1]].concat()).unwrap();
    assert_eq!(second.offset_bits / 8, 4);
}

/// A `bytesperpage` of the wrong size, or a block size other than 4, 8, 16
/// or 32: each block is placed by its own length, and the memory is read
/// as bytes. One of the wrong size is marked in the JSON.
#[test]
fn a_bad_bytesperpage_places_blocks_by_their_own_length() {
    for card in [r#""bytesperpage": "0004""#, r#""bytesperpage": "00""#, r#""bytesperpage": "01""#, r#""bytesperpage": "21""#, r#""bytesperpage": "02""#] {
        let (mut ev, d) = v5(card, &["00112233", "44556677"]);
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
        assert_eq!(facts.slot, Some(4), "{card}");
        let memory = ev.node(&d, &[MEMORY, 0]).unwrap();
        assert_eq!((memory.size_bits / 8, memory.child_count), (8, 0), "{card}");
    }
}

/// A `v5` dump with no `bytesperpage`, which Proxmark3 refuses to load, has
/// no memory: a template cannot ask whether a JSON member is there, and a
/// path to one that is not fails.
#[test]
fn a_missing_bytesperpage_fails_the_memory() {
    let (mut ev, d) = v5(r#""uid": "88776655440104E0""#, &["00112233"]);
    match ev.node(&d, &[MEMORY, 0]) {
        Err(EvalError::Failed(why)) => assert!(why.contains("no field named Card.bytesperpage"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// The memory template reads bare bytes with the same layout: here an NFC
/// tag's first 16 bytes, in 4-byte blocks.
#[test]
fn the_memory_template_reads_bare_bytes() {
    let mut ev = Evaluator::new(formats::template("rfid-iso15693-memory").unwrap());
    let d = Document::new(MemSource(vec![0xE1, 0x40, 0x01, 0x00, 0x03, 0x00, 0xFE, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[], &[], &mut failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(at(&mut ev, &d, &[], &["blocks"]).child_count, 4);
    let area = at(&mut ev, &d, &[], &["nfc", "0", "data_area"]);
    assert_eq!((area.offset_bits / 8, area.size_bits / 8), (4, 8));
}

/// The memory tab's annotation column over the whole memory, which is where
/// the capability container and the blocks over the same bytes meet: it
/// reads for a plain tag, an NFC tag and a dump without block 0. On a plain
/// tag the `nfc` row is there and the group under it is absent.
#[test]
fn the_memory_tab_annotates_every_form() {
    let mut dumps = vec![
        ("v5 NFC", fixture("synthetic-15693-v5-ndef.json")),
        ("no block 0", br#"{"Created": "proxmark3", "FileType": "15693 v2", "blocks": {"1": "11111111", "2": "22222222", "3": "33333333"}}"#.to_vec()),
    ];
    if let Some(dir) = rfid_dir() {
        dumps.push(("hotel", std::fs::read(dir.join(REAL[1].0)).unwrap()));
    }
    for (what, bytes) in dumps {
        let (mut ev, d) = open_bytes(bytes, what);
        let size = ev.node(&d, &[MEMORY, 0]).unwrap().size_bits;
        let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
        let root = ev.space(id).unwrap().view().cloned().expect("a tab of a stream").root;
        let spans = qubero_core::eval::Tab::new(&mut ev, &d, root).spans(0, size, 10_000).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let first: Vec<_> = spans.iter().filter(|s| s.offset_bits == 0).map(|s| s.name.clone()).collect();
        eprintln!("{what}: at byte 0: {first:?}");
        assert!(!first.is_empty(), "{what}: {spans:?}");
        if what == "hotel" {
            // The nfc row itself is there, a zero-size pointer to position 0;
            // only the group it points at is absent.
            let outer = at(&mut ev, &d, &[MEMORY, 0], &["nfc"]);
            assert!(!outer.absent && outer.child_count == 1 && outer.size_bits == 0, "{outer:?}");
            let nfc = at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0"]);
            assert!(nfc.absent && nfc.child_count == 0, "{nfc:?}");
        }
    }
}

/// The capability container's length comes from MLEN, not the magic number:
/// 0xE1 with MLEN 0 is 8 bytes long, and 0xE2 with an MLEN is 4. The magic
/// number says how the tag's blocks are addressed.
#[test]
fn the_capability_container_length_follows_mlen() {
    let card = r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "0400""#;
    let (mut ev, d) = v5(card, &["E1400009", "00000002", "03000000", "FE000000"]);
    assert_eq!(read_clean(&mut ev, &d, "E1 with MLEN 0"), (16, Some(4), vec![]));
    let cc = named(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "capability_container"]);
    assert_eq!(ev.node(&d, &cc).unwrap().size_bits, 64);
    assert_eq!(enum_of(at(&mut ev, &d, &cc, &["magic_number"]).value), (0xE1, Some("1-byte block addresses".into())));
    assert_eq!(at(&mut ev, &d, &cc, &["extended_mlen"]).value.as_int(), Some(2));
    // Byte 3 is 0x09: MBREAD and lock block.
    match at(&mut ev, &d, &cc, &["features"]).value {
        Value::Flags { set, .. } => assert_eq!(set, ["MBREAD", "lock block"]),
        other => panic!("{other:?}"),
    }
    let area = at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "data_area"]);
    assert_eq!((area.offset_bits / 8, area.size_bits / 8), (8, 8));

    let (mut ev, d) = v5(card, &["E2400100", "03000000", "FE000000", "00000000"]);
    assert_eq!(read_clean(&mut ev, &d, "E2 with MLEN 1"), (16, Some(4), vec![]));
    let cc = named(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "capability_container"]);
    assert_eq!(ev.node(&d, &cc).unwrap().size_bits, 32);
    assert_eq!(enum_of(at(&mut ev, &d, &cc, &["magic_number"]).value), (0xE2, Some("2-byte block addresses".into())));
    assert!(at(&mut ev, &d, &cc, &["extended_mlen"]).absent);
    let area = at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "data_area"]);
    assert_eq!((area.offset_bits / 8, area.size_bits / 8), (4, 8));
}

/// Read and write access of 0b10 are proprietary, and read without a mark.
#[test]
fn proprietary_access_is_named() {
    let card = r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "0200""#;
    let (mut ev, d) = v5(card, &["E14A0100", "03000000"]);
    assert_eq!(read_clean(&mut ev, &d, "proprietary"), (8, Some(4), vec![]));
    let cc = named(&mut ev, &d, &[MEMORY, 0], &["nfc", "0", "capability_container"]);
    assert_eq!(enum_of(at(&mut ev, &d, &cc, &["read_access"]).value), (2, Some("proprietary".into())));
    assert_eq!(enum_of(at(&mut ev, &d, &cc, &["write_access"]).value), (2, Some("proprietary".into())));
}

/// A block 0 that starts with 0xE1 but has a major version other than 1 is
/// not a capability container: the memory is plain blocks.
#[test]
fn a_false_e1_is_not_a_capability_container() {
    let card = r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "0200""#;
    let (mut ev, d) = v5(card, &["E1FFFFFF", "00000000"]);
    assert_eq!(read_clean(&mut ev, &d, "false E1"), (8, Some(4), vec![]));
    assert!(at(&mut ev, &d, &[MEMORY, 0], &["nfc", "0"]).absent);
}

/// A block security status byte with RFU bits set is named by its lock flag
/// in bit 0, and is not marked. An AFI family from 0xD up is
/// reserved for future use.
#[test]
fn security_status_rfu_bits_and_reserved_afi_families() {
    let card = r#""uid": "88776655440104E0", "afi": "E0", "bytesperpage": "04", "pagescount": "0100", "locks": "03""#;
    let (mut ev, d) = v5(card, &["00000000"]);
    assert_eq!(read_clean(&mut ev, &d, "RFU bits"), (4, Some(4), vec![]));
    let locks = card_value(&mut ev, &d, "locks");
    let status = ev.node(&d, &[locks, vec![0]].concat()).unwrap();
    assert!(status.problem.is_none(), "{:?}", status.problem);
    assert_eq!(enum_of(status.value), (3, Some("locked, RFU bits set".into())));
    let afi = card_value(&mut ev, &d, "afi");
    let family = at(&mut ev, &d, &afi, &["family"]);
    assert_eq!(enum_of(family.value), (0xE, Some("reserved for future use".into())));
    assert!(family.problem.is_none(), "{:?}", family.problem);
}
