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
        // MifareClassicTool wrote `-` for the six bytes of a key A it did not
        // have.
        let expect: &[(u64, u64)] = match *name {
            "mct-UID_611AFB10-partial.json" => &[(0xC0, 0x40)],
            "mct-2025-04-17_13-15-23.json" => &[(0x1F0, 6)],
            _ => &[],
        };
        let found: Vec<_> = facts.holes.iter().map(|h| (h.at, h.len)).collect();
        assert_eq!(found, expect, "{name}: {:?}", facts.holes);
        assert!(facts.notes.is_empty(), "{name}: {:?}", facts.notes);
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
    // The memory tab's annotation column, over the whole memory: the fields in
    // the hole saying why, and the fields on either side of it.
    let root = ev.space(id).unwrap().view().cloned().expect("a tab of a stream").root;
    // A stretch that starts inside the hole, as a hex view scrolled to it asks.
    let near = qubero_core::eval::Tab::new(&mut ev, &d, root.clone()).spans(0xD0 * 8, 0x120 * 8, 200).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(near.iter().any(|s| s.unread.is_some() && s.offset_bits == 0xC0 * 8), "{near:?}");
    let spans = qubero_core::eval::Tab::new(&mut ev, &d, root).spans(0, 1024 * 8, 10_000).unwrap_or_else(|e| panic!("{e:?}"));
    let missing: Vec<_> = spans.iter().filter(|s| s.unread.as_ref().is_some_and(|u| u.why.contains("missing"))).collect();
    // The whole sector is missing: an entry for its data and one for its
    // trailer, not one for each field of the trailer.
    let said: Vec<_> = missing.iter().map(|s| (s.name.as_str(), s.offset_bits / 8, s.size_bits / 8)).collect();
    assert_eq!(said, [("data", 0xC0, 0x30), ("trailer", 0xF0, 0x10)]);
    assert!(spans.iter().any(|s| s.name == "uid" && s.offset_bits == 0));
    assert!(spans.iter().any(|s| s.name == "key_a" && s.offset_bits == 0x130 * 8));
}

/// Key A of sector 7 is `------------` in the file. Those six bytes are
/// unknown, and the access bits, the user byte and key B after them read.
#[test]
fn an_unknown_key_leaves_the_rest_of_its_trailer() {
    let Some((mut ev, d)) = open("mct-2025-04-17_13-15-23.json") else { return };
    let p = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "7", "trailer", "key_a"]);
    match ev.node(&d, &p) {
        Err(EvalError::Failed(why)) => assert_eq!(why, "unknown: the file has \"-\" in place of hex digits"),
        other => panic!("{other:?}"),
    }
    let trailer = node(&mut ev, &d, &["sectors", "7", "trailer", "access_bits", "trailer"]);
    assert_eq!(trailer.value.as_int(), Some(0b001));
    assert_eq!(node(&mut ev, &d, &["sectors", "7", "trailer", "access_bits", "data_0"]).value.as_int(), Some(0));
    assert_eq!(node(&mut ev, &d, &["sectors", "7", "trailer", "user_byte"]).value.as_int(), Some(0x87));
    let key_b = node(&mut ev, &d, &["sectors", "7", "trailer", "key_b"]);
    assert_eq!((key_b.offset_bits / 8, key_b.size_bits / 8), (0x1FA, 6));
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    assert_eq!(&ev.space(id).unwrap().held().unwrap()[0x1FA..0x200], &[0x0F, 0x35, 0xD5, 0x66, 0x06, 0x53]);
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

/// Reading the JSON: Card.SAK is the byte its digits stand for, named for
/// the card that answers with it.
#[test]
fn card_members_read_as_bytes() {
    for (name, sak, card) in [("s20-empty.json", 0x09, "MIFARE Classic Mini"), ("hotel-hf-mf-537366DA-dump.json", 0x88, "MIFARE Classic 1K (Infineon)")] {
        let Some((mut ev, d)) = open(name) else { return };
        let p = named(&mut ev, &d, &[JSON], &["Card", "SAK"]);
        match ev.node(&d, &[p.clone(), vec![0, 0]].concat()).unwrap().value {
            Value::Enum { raw, name: Some(n), .. } => assert_eq!((raw, n.as_str()), (sak, card), "{name}"),
            other => panic!("{name}: SAK is {other:?}"),
        }
    }
}

/// A dump made by hand, with `blocks` 0 to `count - 1`: block 0 with a
/// 4-byte UID and its BCC, a transport trailer at the end of each 4-block
/// sector, and zeroes elsewhere. `card` and `extra` are put in as given.
fn made(count: usize, card: &str, extra: &str) -> (Evaluator, Document<MemSource>) {
    let block = |n: usize| match n {
        0 => "11223344440804006263646566676869".to_string(),
        n if n % 4 == 3 => "FFFFFFFFFFFFFF078069FFFFFFFFFFFF".to_string(),
        _ => "00".repeat(16),
    };
    let blocks: Vec<String> = (0..count).map(|n| format!("\"{n}\": \"{}\"", block(n))).chain(extra.split_terminator(';').map(String::from)).collect();
    let json = format!("{{\"FileType\": \"mfc v2\", {card}\"blocks\": {{{}}}}}", blocks.join(", "));
    let bytes = json.into_bytes();
    assert_eq!(sniffed(&bytes, "made.json"), Some("proxmark-mfc"));
    (Evaluator::new(formats::template("proxmark-mfc").unwrap()), Document::new(MemSource(bytes)))
}

/// How many sectors there are, and where `rest` starts and how long it is,
/// when there is one. Asked of the sizes, since reading `rest` itself fails
/// when it starts in a hole.
fn sectors_and_rest(ev: &mut Evaluator, d: &Document<MemSource>, what: &str) -> (u64, Option<(u64, u64)>) {
    let memory = ev.node(d, &[MEMORY, 0]).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let sectors = node(ev, d, &["sectors"]);
    let p = ev.child_named(d, &[MEMORY, 0], "rest").unwrap().unwrap_or_else(|| panic!("{what}: no rest"));
    let at = sectors.size_bits / 8;
    let rest = match ev.node(d, &p) {
        Ok(n) if n.absent => None,
        _ => Some((at, memory.size_bits / 8 - at)),
    };
    (sectors.child_count, rest)
}

/// A dump that stops part way through a sector keeps the sectors it has
/// whole, and the bytes after them are `rest`, rather than the memory
/// failing or the bytes belonging to nothing.
#[test]
fn bytes_after_the_last_whole_sector_are_the_rest() {
    for (blocks, sectors, rest) in [
        (1, 0, Some((0, 16))),
        (3, 0, Some((0, 48))),
        (4, 1, None),
        (63, 15, Some((960, 48))),
        (64, 16, None),
        (129, 32, Some((2048, 16))),
        (140, 32, Some((2048, 192))),
    ] {
        let (mut ev, d) = made(blocks, "", "");
        assert_eq!(sectors_and_rest(&mut ev, &d, &format!("{blocks} blocks")), (sectors, rest), "{blocks} blocks");
        let mut failures = Vec::new();
        read_all(&mut ev, &d, &[], &[], &mut failures);
        assert!(failures.is_empty(), "{blocks} blocks:\n{}", failures.join("\n"));
    }
}

/// A block numbered far past 255, the last block a Classic card has, makes a
/// memory of 160 MB that is nearly all missing. It still has at most 40
/// sectors, the rest of it is one run of bytes, and the sectors between
/// block 63 and block 255 are missing from the file.
#[test]
fn a_stray_block_number_does_not_make_more_than_40_sectors() {
    let (mut ev, d) = made(64, "", "\"10000000\": \"00\"");
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 10_000_000 * 16 + 1);
    assert_eq!(sectors_and_rest(&mut ev, &d, "a stray block"), (40, Some((4096, 10_000_000 * 16 + 1 - 4096))));
    let p = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "39", "trailer", "key_a"]);
    match ev.node(&d, &p) {
        Err(EvalError::Failed(why)) => assert!(why.contains("missing from the file"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// An ATQA or SAK with the wrong number of digits reads as bytes marked with
/// how many there should be, not as a value that runs past its end.
#[test]
fn card_members_of_the_wrong_size_say_so() {
    let (mut ev, d) = made(64, "\"Card\": {\"UID\": \"11223344\", \"ATQA\": \"04\", \"SAK\": \"\"}, ", "");
    for (member, said) in [("ATQA", "ATQA should be 2 bytes (4 hex digits)"), ("SAK", "SAK should be 1 byte (2 hex digits)")] {
        let p = named(&mut ev, &d, &[JSON], &["Card", member]);
        let bytes = [p, vec![0, 0, 0]].concat();
        ev.node(&d, &bytes).unwrap_or_else(|e| panic!("{member}: {e:?}"));
        let verdict = ev.valid_of(&d, &bytes).unwrap().expect("a constraint");
        assert!(!verdict.ok, "{member}");
        assert!(format!("{verdict:?}").contains(said), "{member}: {verdict:?}");
    }
    let (mut ev, d) = made(64, "\"Card\": {\"ATQA\": \"0400\", \"SAK\": \"08\"}, ", "");
    let p = named(&mut ev, &d, &[JSON], &["Card", "ATQA"]);
    assert_eq!(ev.node(&d, &[p, vec![0, 0]].concat()).unwrap().value.as_int(), Some(0x0004));
}

/// A SAK no Classic card answers with is one fault: marked on the SAK row,
/// which has no rows inside it, and counted once on the rows above it,
/// whether or not the value under the string has been asked for on its own.
#[test]
fn a_wrong_value_in_a_folded_string_counts_once() {
    let (mut ev, d) = made(4, "\"Card\": {\"UID\": \"11223344\", \"SAK\": \"FF\"}, ", "");
    let card = named(&mut ev, &d, &[JSON], &["Card"]);
    let sak = named(&mut ev, &d, &[JSON], &["Card", "SAK"]);
    let row = ev.node(&d, &sak).unwrap();
    assert!(row.problem.is_some(), "{row:?}");
    assert_eq!((row.child_count, row.problems_within), (0, (0, 0)));
    let inner = ev.node(&d, &[sak, vec![0, 0]].concat()).unwrap();
    assert!(inner.problem.is_some(), "{inner:?}");
    let card = ev.node(&d, &card).unwrap();
    assert_eq!(card.problems_within.0 + card.problems_within.1, 1, "{:?}", card.problems_within);
}

/// The card-level bytes read in hex, as people who work with these cards
/// write them, each spelled with two digits a byte, and none of them is a
/// value an enum does not define.
#[test]
fn card_bytes_read_in_hex() {
    let (mut ev, d) = made(4, "", "");
    for (names, raw, want) in [
        (&["sectors", "0", "manufacturer", "bcc"][..], 0x44, "0x44"),
        (&["sectors", "0", "manufacturer", "sak"][..], 0x08, "0x08"),
        (&["sectors", "0", "manufacturer", "atqa"][..], 0x0004, "0x0004"),
        (&["sectors", "0", "trailer", "user_byte"][..], 0x69, "0x69"),
    ] {
        let n = node(&mut ev, &d, names);
        assert_eq!(n.value, Value::Enum { raw, name: Some(want.into()), hex: true }, "{names:?}");
        assert!(n.problem.is_none(), "{names:?}: {:?}", n.problem);
    }
}

/// The access conditions come before the nibbles they are read from, and a
/// nibble that disagrees with its inverted copy is still marked, on the
/// nibble and counted on the rows above it.
#[test]
fn access_bits_lead_with_the_conditions_and_still_check_the_copies() {
    let (mut ev, d) = made(3, "", "\"3\": \"FFFFFFFFFFFFFF078169FFFFFFFFFFFF\"");
    let bits = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "0", "trailer", "access_bits"]);
    let first = ev.node(&d, &[bits.clone(), vec![0]].concat()).unwrap();
    assert_eq!(first.name, "data_0");
    let c2 = named(&mut ev, &d, &bits, &["nibbles", "c2"]);
    let verdict = ev.valid_of(&d, &c2).unwrap().expect("a constraint");
    assert!(!verdict.ok, "{verdict:?}");
    // Counted once the nibble has been read, as a listing opening it would.
    assert!(ev.node(&d, &c2).unwrap().problem.is_some());
    assert!(ev.node(&d, &bits).unwrap().problems_within.0 > 0);
    // Byte 8 is 0x81: C2 has bit 0 set, so data block 0's condition is 010.
    match ev.node(&d, &[bits, vec![0]].concat()).unwrap().value {
        Value::Enum { raw, .. } => assert_eq!(raw, 0b010),
        other => panic!("{other:?}"),
    }
}

/// The template says the access bit nibbles arrive shut, and nothing else
/// in a trailer; and that the memory is offered wherever the cursor is.
#[test]
fn the_nibbles_arrive_shut_and_the_memory_is_offered_anywhere() {
    let (mut ev, d) = made(4, "", "");
    let bits = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "0", "trailer", "access_bits"]);
    let nibbles = named(&mut ev, &d, &bits, &["nibbles"]);
    assert!(ev.node(&d, &nibbles).unwrap().arrives_shut);
    assert!(!ev.node(&d, &bits).unwrap().arrives_shut);
    assert!(!ev.node(&d, &[bits, vec![0]].concat()).unwrap().arrives_shut);
    assert_eq!(ev.node(&d, &[]).unwrap().open_anywhere, vec![MEMORY]);
    assert!(ev.node(&d, &[JSON]).unwrap().open_anywhere.is_empty());
}

/// JSON that is not a Classic dump is not read as one: an Ultralight dump, a
/// nonce capture and an iCLASS dump, which go to their own families, and the
/// JSON files elsewhere in the collection.
#[test]
fn other_json_is_not_classic() {
    let Some(dir) = rfid_dir() else { return };
    for (name, family) in [
        ("ntag216-empty.json", "proxmark-mfu"),
        ("bambu-hf-mf-3A6C98F4-nonces_with_data.json", "proxmark-fm11rf08s"),
        ("hf-iclass-dump.json", "proxmark-iclass"),
    ] {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        assert_eq!(sniffed(&bytes, name), Some(family), "{name}");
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
