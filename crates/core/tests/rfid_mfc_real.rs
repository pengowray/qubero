//! Proxmark3 MIFARE Classic dumps, read with the `proxmark-mfc` template.
//!
//! The files live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each test says so and passes.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

/// Every MIFARE Classic dump in the collection.
const CLASSIC: &[&str] = &[
    "synthetic-mfcard-1k-uid4.json",
    "synthetic-mfcard-1k-uid7.json",
    "synthetic-mfcard-2k-uid4.json",
    "synthetic-mfcard-4k-uid4.json",
    "synthetic-mfcard-mini-uid4.json",
    "synthetic-mfc-v2-1k-uid4.json",
    "synthetic-mfc-v3-1k-uid4.json",
    "f02pm3-4821B89C.json",
    "f02pm3-hf-mf-4821B89C-dump.json",
    "mct-2025-04-17_13-15-23.json",
    "mct-cargada_prueba.json",
    "mct-UID_611AFB10-partial.json",
    "s20-empty.json",
    "hotel-hf-mf-537366DA-dump.json",
    "hotel-hf-mf-93DB59CA-dump.json",
    "bambu-F41ABACF-dump.json",
    "bambu-hf-mf-D40F8BD4-dump.json",
];

const JSON: usize = 0;
const MEMORY: usize = 1;

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

fn bytes_of(name: &str) -> Option<Vec<u8>> {
    Some(std::fs::read(rfid_dir()?.join(name)).unwrap())
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

/// The file opened with the template it is recognised as, which has to be
/// `proxmark-mfc`.
fn open(name: &str) -> Option<(Evaluator, Document<MemSource>)> {
    let bytes = bytes_of(name)?;
    assert_eq!(sniffed(&bytes, name), Some("proxmark-mfc"), "{name}");
    let template = formats::template("proxmark-mfc").unwrap();
    Some((Evaluator::new(template), Document::new(MemSource(bytes))))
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

fn node(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> NodeInfo {
    let p = named(ev, d, &[MEMORY, 0], names);
    ev.node(d, &p).unwrap()
}

/// Every node under `path`, read. A node that does not read is a failure
/// unless it lies in a hole of the memory, which says why when read: `holes`
/// holds those reasons. Each constraint is asked too, and one that does not
/// hold is a failure: none of these samples has a wrong BCC or access bits
/// that disagree with their inverted copies.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], holes: &[String], failures: &mut Vec<String>) {
    let in_hole = |e: &EvalError| matches!(e, EvalError::Failed(why) if holes.iter().any(|h| why.contains(h.as_str())));
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(e) if in_hole(&e) => return,
        Err(e) => return failures.push(format!("{path:?} does not read: {e:?}")),
    };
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

#[test]
fn every_classic_dump_is_recognised_and_reads_with_no_refusals_but_holes() {
    for name in CLASSIC {
        let Some((mut ev, d)) = open(name) else { return };
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().expect("a joined stream");
        assert_eq!(facts.slot, Some(16), "{name}");
        let holes: Vec<String> = facts.holes.iter().map(|h| h.why.clone()).collect();
        let mut failures = Vec::new();
        read_all(&mut ev, &d, &[], &holes, &mut failures);
        assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
        // Two files have holes: one is missing sector 3, and in the other
        // MifareClassicTool wrote `-` for the key A digits it could not read.
        let expect: &[(u64, u64)] = match *name {
            "mct-UID_611AFB10-partial.json" => &[(0xC0, 0x40)],
            "mct-2025-04-17_13-15-23.json" => &[(0x1F0, 0x10)],
            _ => &[],
        };
        let found: Vec<_> = facts.holes.iter().map(|h| (h.at, h.len)).collect();
        assert_eq!(found, expect, "{name}: {:?}", facts.holes);
        let notes = if *name == "mct-2025-04-17_13-15-23.json" { 1 } else { 0 };
        assert_eq!(facts.notes.len(), notes, "{name}: {:?}", facts.notes);
    }
}

/// The card's name and how many sectors it has, for each size.
#[test]
fn each_size_is_named_and_has_its_sectors() {
    for (name, bytes, sectors, tag) in [
        ("synthetic-mfcard-mini-uid4.json", 320, 5, "MIFARE Classic Mini"),
        ("synthetic-mfcard-1k-uid4.json", 1024, 16, "MIFARE Classic 1K"),
        ("synthetic-mfcard-2k-uid4.json", 2048, 32, "MIFARE Classic 2K"),
        ("synthetic-mfcard-4k-uid4.json", 4096, 40, "MIFARE Classic 4K"),
        ("s20-empty.json", 320, 5, "MIFARE Classic Mini"),
    ] {
        let Some((mut ev, d)) = open(name) else { return };
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, bytes * 8, "{name}");
        assert_eq!(node(&mut ev, &d, &["sectors"]).child_count, sectors, "{name}");
        match node(&mut ev, &d, &["tag"]).value {
            Value::Enum { name: Some(n), .. } => assert_eq!(n, tag, "{name}"),
            other => panic!("{name}: tag is {other:?}"),
        }
    }
}

/// A 4K card's last eight sectors are 16 blocks each: sector 32 starts at
/// 0x800, sector 39 at 0xF00, and each ends in a trailer at its last block.
#[test]
fn a_4k_card_has_large_sectors_from_32() {
    let Some((mut ev, d)) = open("synthetic-mfcard-4k-uid4.json") else { return };
    let at = |ev: &mut Evaluator, names: &[&str]| {
        let n = node(ev, &d, names);
        (n.offset_bits / 8, n.size_bits / 8)
    };
    assert_eq!(at(&mut ev, &["sectors", "31"]), (0x7C0, 64));
    assert_eq!(at(&mut ev, &["sectors", "32"]), (0x800, 256));
    assert_eq!(at(&mut ev, &["sectors", "39"]), (0xF00, 256));
    assert_eq!(at(&mut ev, &["sectors", "39", "trailer"]), (0xFF0, 16));
    assert_eq!(node(&mut ev, &d, &["sectors", "39", "data"]).child_count, 15);
}

/// The blocks of a dump, each at its key times 16, read straight from the
/// JSON: what the memory should be.
fn blocks_by_key(bytes: &[u8]) -> Vec<u8> {
    use qubero_core::json::{parse, Kind};
    let root = parse(bytes).unwrap();
    let Kind::Object(members) = root.kind else { panic!("not an object") };
    let blocks = members.into_iter().find(|(k, _)| k == "blocks").unwrap().1;
    let Kind::Object(blocks) = blocks.kind else { panic!("blocks is not an object") };
    let mut memory = vec![0u8; blocks.len() * 16];
    for (key, val) in blocks {
        let Kind::Text(hex) = val.kind else { panic!("block {key} is not a string") };
        let at = key.parse::<usize>().unwrap() * 16;
        for (i, pair) in hex.as_bytes().chunks(2).enumerate() {
            memory[at + i] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
    }
    memory
}

/// The two f02pm3 files are dumps of the same card, one with its block keys
/// sorted as text ("10" before "2"). Joined by number, each gives the blocks
/// in number order. They are not the same bytes: one has key A filled in
/// where the other has zeroes, in the trailers of sectors 1 to 5, and block
/// 12 differs. Every other block is the same in both.
#[test]
fn the_f02pm3_pair_join_by_number() {
    let mut memories = Vec::new();
    for name in ["f02pm3-4821B89C.json", "f02pm3-hf-mf-4821B89C-dump.json"] {
        let Some((mut ev, d)) = open(name) else { return };
        let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().expect("1 KiB is under the cap");
        let memory = ev.space(id).unwrap().held().expect("held whole").to_vec();
        assert_eq!(memory, blocks_by_key(&bytes_of(name).unwrap()), "{name}");
        memories.push(memory);
    }
    assert_eq!(memories[0].len(), 1024);
    assert_eq!(&memories[0][..4], &[0x48, 0x21, 0xB8, 0x9C]);
    let differ: Vec<usize> = (0..64).filter(|b| memories[0][b * 16..b * 16 + 16] != memories[1][b * 16..b * 16 + 16]).collect();
    assert_eq!(differ, [7, 11, 12, 15, 19, 23]);
}

/// MifareClassicTool could not read sector 3, so blocks 12 to 15 are not in
/// the file. Their bytes are a hole, and sector 4 stays at 0x100.
#[test]
fn a_partial_dump_leaves_a_hole_and_keeps_sector_4_in_place() {
    let Some((mut ev, d)) = open("mct-UID_611AFB10-partial.json") else { return };
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 1024 * 8);
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
    let holes: Vec<_> = facts.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(0xC0, 0x40)]);
    let sector_4 = node(&mut ev, &d, &["sectors", "4"]);
    assert_eq!(sector_4.offset_bits / 8, 0x100);
    // Sector 4's trailer reads, and so does its key.
    let key_a = node(&mut ev, &d, &["sectors", "4", "trailer", "key_a"]);
    assert_eq!(key_a.offset_bits / 8, 0x130);
    // Sector 3's key is in the hole and says so.
    let p = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "3", "trailer", "key_a"]);
    match ev.node(&d, &p) {
        Err(EvalError::Failed(why)) => assert!(why.contains("missing from the file"), "{why}"),
        other => panic!("{other:?}"),
    }
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let hole = ev.unreadable(id, 0xC0, 0x40).expect("a hole there");
    assert_eq!((hole.at, hole.len), (0xC0, 0x40));
    assert_eq!(ev.unreadable(id, 0x100, 0x10), None);
}

/// A 7-byte UID: no BCC, SAK at byte 7 and ATQA at bytes 8 and 9.
#[test]
fn a_7_byte_uid_puts_sak_at_byte_7() {
    let Some((mut ev, d)) = open("synthetic-mfcard-1k-uid7.json") else { return };
    let uid = node(&mut ev, &d, &["sectors", "0", "manufacturer", "uid"]);
    assert_eq!(uid.size_bits, 7 * 8);
    let sak = node(&mut ev, &d, &["sectors", "0", "manufacturer", "sak"]);
    assert_eq!((sak.offset_bits / 8, sak.value.as_int()), (7, Some(0x08)));
    let atqa = node(&mut ev, &d, &["sectors", "0", "manufacturer", "atqa"]);
    assert_eq!((atqa.offset_bits / 8, atqa.value.as_int()), (8, Some(0x0044)));
    let p = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "0", "manufacturer"]);
    assert_eq!(ev.child_named(&d, &p, "bcc").unwrap(), None);
}

/// A 4-byte UID: BCC at byte 4, then SAK and ATQA. The BCC holds.
#[test]
fn a_4_byte_uid_has_its_bcc_then_sak() {
    let Some((mut ev, d)) = open("s20-empty.json") else { return };
    let uid = node(&mut ev, &d, &["sectors", "0", "manufacturer", "uid"]);
    assert_eq!(uid.size_bits, 4 * 8);
    let p = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "0", "manufacturer", "bcc"]);
    assert!(ev.valid_of(&d, &p).unwrap().expect("a constraint").ok);
    // The file's Card.SAK says 09; block 0 holds 89.
    let sak = node(&mut ev, &d, &["sectors", "0", "manufacturer", "sak"]);
    assert_eq!((sak.offset_bits / 8, sak.value.as_int()), (5, Some(0x89)));
}

/// The transport access bits, FF 07 80: every data block open to either key,
/// and the trailer's condition 001.
#[test]
fn transport_access_bits_read_as_conditions() {
    let Some((mut ev, d)) = open("s20-empty.json") else { return };
    let cond = |ev: &mut Evaluator, field: &str| match node(ev, &d, &["sectors", "0", "trailer", "access_bits", field]).value {
        Value::Enum { raw, .. } => raw,
        other => panic!("{field}: {other:?}"),
    };
    assert_eq!(cond(&mut ev, "data_0"), 0);
    assert_eq!(cond(&mut ev, "data_2"), 0);
    assert_eq!(cond(&mut ev, "trailer"), 1);
    let user = node(&mut ev, &d, &["sectors", "0", "trailer", "user_byte"]);
    assert_eq!(user.value.as_int(), Some(0x69));
}

/// Reading the JSON: Card.SAK is the byte its digits stand for.
#[test]
fn card_members_read_as_bytes() {
    let Some((mut ev, d)) = open("s20-empty.json") else { return };
    let p = named(&mut ev, &d, &[JSON], &["Card", "SAK"]);
    let reading = ev.node(&d, &[p.clone(), vec![0, 0]].concat()).unwrap();
    assert_eq!(reading.value.as_int(), Some(0x09));
}

/// JSON that is not a Classic dump stays JSON: an Ultralight dump and a
/// nonce capture, whose families have no template yet, and the JSON files
/// elsewhere in the collection.
#[test]
fn other_json_is_still_json() {
    let Some(dir) = rfid_dir() else { return };
    for name in ["ntag216-empty.json", "bambu-hf-mf-3A6C98F4-nonces_with_data.json", "hf-iclass-dump.json"] {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        assert_eq!(sniffed(&bytes, name), Some("json"), "{name}");
    }
    let json_dir = dir.parent().unwrap().join("json");
    let mut seen = 0;
    for entry in std::fs::read_dir(&json_dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let name = path.to_string_lossy();
        assert_ne!(sniffed(&bytes, &name), Some("proxmark-mfc"), "{name}");
        seen += 1;
    }
    assert!(seen > 0, "no JSON files in {}", json_dir.display());
}
