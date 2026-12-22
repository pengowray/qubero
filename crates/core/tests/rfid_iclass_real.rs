//! Proxmark3 iCLASS dumps, read with the `proxmark-iclass` template.
//!
//! The two real dumps live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each test that needs them says so and
//! passes. The other tests read dumps made here, from the block layout in
//! `docs/rfid-tag-layouts.md` (section 3): no real dump of a card in
//! non-secured page mode, of an SR card, or of an unencrypted legacy card
//! was at hand.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLES: &[&str] = &["hf-iclass-dump.json", "hf-iclass-se-weird.json"];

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

fn opened(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    assert_eq!(sniffed(&bytes, name), Some("proxmark-iclass"), "{name}");
    let template = formats::template("proxmark-iclass").unwrap();
    (Evaluator::new(template), Document::new(MemSource(bytes)))
}

/// A sample opened with the template it is recognised as, which has to be
/// `proxmark-iclass`.
fn open(name: &str) -> Option<(Evaluator, Document<MemSource>)> {
    Some(opened(bytes_of(name)?, name))
}

/// A dump made here: `blocks` given as (number, hex) pairs.
fn made(blocks: &[(u32, &str)]) -> (Evaluator, Document<MemSource>) {
    let blocks: Vec<String> = blocks.iter().map(|(n, hex)| format!("\"{n}\": \"{hex}\"")).collect();
    let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"iclass\", \"blocks\": {{{}}}}}", blocks.join(", "));
    opened(json.into_bytes(), "made.json")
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

fn has(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> bool {
    let (last, parent) = names.split_last().unwrap();
    let p = named(ev, d, &[MEMORY, 0], parent);
    match ev.child_named(d, &p, last).unwrap() {
        Some(c) => !ev.node(d, &c).unwrap().absent,
        None => false,
    }
}

fn node(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> NodeInfo {
    let p = named(ev, d, &[MEMORY, 0], names);
    ev.node(d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
}

/// Where a field of the memory is and how long, in bytes.
fn place(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> (u64, u64) {
    let n = node(ev, d, names);
    (n.offset_bits / 8, n.size_bits / 8)
}

fn int(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> i128 {
    match node(ev, d, names).value {
        Value::Enum { raw, .. } => raw,
        v => v.as_int().unwrap_or_else(|| panic!("{names:?} is {v:?}")),
    }
}

fn enum_name(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> String {
    match node(ev, d, names).value {
        Value::Enum { name: Some(n), .. } => n,
        v => panic!("{names:?} is {v:?}"),
    }
}

/// Every node under `path`, read, and every constraint asked. A node that
/// does not read is a failure unless it lies in a hole of the memory.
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
    if n.problem.is_some() {
        failures.push(format!("{path:?} ({}) is marked: {:?}", n.name, n.problem));
    }
    for i in 0..n.child_count as usize {
        let mut child = path.to_vec();
        child.push(i);
        read_all(ev, d, &child, holes, failures);
    }
}

/// Reads the whole dump and says what failed outside the memory's holes.
fn failures(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<String> {
    let facts = ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream");
    let holes: Vec<String> = facts.holes.iter().map(|h| h.why.clone()).collect();
    let mut failures = Vec::new();
    read_all(ev, d, &[], &holes, &mut failures);
    failures
}

/// The memory's bytes, as the blocks of the dump give them.
fn memory_bytes(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<u8> {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().expect("small enough to open");
    ev.space(id).unwrap().held().expect("held whole").to_vec()
}

#[test]
fn both_dumps_are_recognised_and_read_with_no_failures() {
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { return };
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().expect("a joined stream");
        assert_eq!(facts.slot, Some(8), "{name}");
        assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{name}: {facts:?}");
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 152, "{name}");
        let failures = failures(&mut ev, &d);
        assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
    }
}

/// Blocks 0 to 5 in secured page mode, each where its number puts it, with
/// the values the blocks hold. Both cards are HID 2k cards with the usual
/// block 1, 12 FF FF FF 7F 1F FF 3C: application limit 0x12, so application
/// 1 is blocks 6 to 18, and crypt 11, secured page with keys not locked.
#[test]
fn the_header_blocks_are_in_place() {
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { return };
        let memory = memory_bytes(&mut ev, &d);
        for (i, field) in ["csn", "configuration", "epurse", "kd", "kc", "aia"].iter().enumerate() {
            assert_eq!(place(&mut ev, &d, &["header", field]), (i as u64 * 8, 8), "{name} {field}");
        }
        assert_eq!(&memory[8..16], &[0x12, 0xFF, 0xFF, 0xFF, 0x7F, 0x1F, 0xFF, 0x3C], "{name}");
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "app_limit"]), 0x12);
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "chip_config"]), 0x7F);
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "mem_config"]), 0x1F);
        // 0x3C is 0 01 11 10 0.
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "fuses", "fpers"]), 0);
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "fuses", "coding"]), 0b01);
        assert_eq!(enum_name(&mut ev, &d, &["header", "configuration", "fuses", "crypt"]), "secured page, keys not locked");
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "fuses", "fprod"]), 0b10);
        assert_eq!(int(&mut ev, &d, &["header", "configuration", "fuses", "ra"]), 0);
        assert_eq!(place(&mut ev, &d, &["applications", "application_1"]), (48, 13 * 8), "{name}");
        assert!(!has(&mut ev, &d, &["applications", "application_2"]), "{name}");
        assert!(!has(&mut ev, &d, &["applications", "data"]), "{name}");
        assert!(!has(&mut ev, &d, &["header", "data"]), "{name}");
        assert!(!has(&mut ev, &d, &["rest"]), "{name}");
        // The CSN ends E0 12 on HID cards, as an ISO 15693 UID ends in E0.
        assert_eq!(&memory[6..8], &[0x12, 0xE0], "{name}");
    }
}

/// The JSON's `Card` holds blocks 0 to 5 again, read as hex, and its
/// Configuration reads as block 1 does.
#[test]
fn card_repeats_blocks_0_to_5() {
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { return };
        let memory = memory_bytes(&mut ev, &d);
        for (i, key) in ["CSN", "Configuration", "Epurse", "Kd", "Kc", "AIA"].iter().enumerate() {
            let p = named(&mut ev, &d, &[JSON], &["Card", key]);
            let reading = ev.node(&d, &[p.clone(), vec![0, 0]].concat()).unwrap();
            assert_eq!(reading.size_bits, 64, "{name} {key}");
            let id = ev.open_space(&d, 0, &[p, vec![0]].concat()).unwrap().expect("a decoded run");
            let held = ev.space(id).unwrap().held().unwrap().to_vec();
            assert_eq!(held, &memory[i * 8..i * 8 + 8], "{name} {key}");
        }
        let p = named(&mut ev, &d, &[JSON], &["Card", "Configuration"]);
        let limit = ev.child_named(&d, &[p, vec![0, 0]].concat(), "app_limit").unwrap().unwrap();
        assert_eq!(ev.node(&d, &limit).unwrap().value.as_int(), Some(0x12), "{name}");
    }
}

/// hf-iclass-dump is a legacy card: block 6 is 03 03 03 03 00 03 E0 17, an
/// access control block whose last byte, 0x17, says blocks 7 to 9 are
/// encrypted. Blocks 8 and 9 are the same eight bytes, as the encryption of
/// two equal blocks is. The rest of application 1 is FF.
#[test]
fn a_legacy_card_has_its_credential_in_blocks_6_to_9() {
    let Some((mut ev, d)) = open("hf-iclass-dump.json") else { return };
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS legacy");
    let ac = ["applications", "application_1", "access_control"];
    assert_eq!(place(&mut ev, &d, &ac), (48, 32));
    let field = |f: &'static str| [&ac[..], &["config", f]].concat();
    assert_eq!(enum_name(&mut ev, &d, &field("app_subtype")), "standard");
    assert_eq!(enum_name(&mut ev, &d, &field("app_type")), "access control");
    assert_eq!(enum_name(&mut ev, &d, &field("encryption")), "3DES");
    assert_eq!(int(&mut ev, &d, &field("has_sentinel")), 1);
    // Encrypted, so block 7 is bytes, not a Wiegand number.
    let pacs = node(&mut ev, &d, &[&ac[..], &["pacs"]].concat());
    assert_eq!((pacs.offset_bits / 8, pacs.size_bits / 8, pacs.child_count), (56, 8, 0));
    let memory = memory_bytes(&mut ev, &d);
    assert_eq!(&memory[64..72], &memory[72..80]);
    assert_eq!(place(&mut ev, &d, &[&ac[..], &["other_data"]].concat()), (72, 8));
    // Blocks 10 to 18, labelled by block number, and no SIO.
    assert_eq!(node(&mut ev, &d, &["applications", "application_1", "blocks"]).child_count, 9);
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "0"]), (80, 8));
    for i in 0..9 {
        assert_eq!(node(&mut ev, &d, &["applications", "application_1", "blocks", &i.to_string()]).child_count, 0, "block {}", 10 + i);
    }
}

/// hf-iclass-se-weird keeps no legacy credential: blocks 6 to 11 are FF, and
/// an SIO starts at block 12, which its AIA, FF FF FF 00 0C FF FF FF, also
/// names in bytes 3 and 4. The SIO is a DER SEQUENCE of 0x33 bytes, 53 with
/// its tag and length, so it ends in block 18 at byte 149, and three bytes
/// of block 18 are left after it. An SIO at block 12 rather than block 6 is
/// why the card does not count as SE. The SIO is the seventh element of
/// application 1's blocks, labelled by the block it starts in.
#[test]
fn an_sio_is_found_where_it_starts() {
    let Some((mut ev, d)) = open("hf-iclass-se-weird.json") else { return };
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
    assert!(!has(&mut ev, &d, &["applications", "application_1", "access_control"]));
    assert_eq!(node(&mut ev, &d, &["applications", "application_1", "blocks"]).child_count, 7);
    let sio = ["applications", "application_1", "blocks", "6"];
    let at = |more: &[&'static str]| [&sio[..], more].concat();
    assert_eq!(place(&mut ev, &d, &sio), (96, 56));
    assert_eq!(node(&mut ev, &d, &sio).name.trim_end(), "[6] block 12");
    assert_eq!(place(&mut ev, &d, &at(&["der"])), (96, 53));
    assert_eq!(int(&mut ev, &d, &at(&["der", "tag"])), 0x30);
    assert_eq!(int(&mut ev, &d, &at(&["der", "length"])), 0x33);
    assert_eq!(place(&mut ev, &d, &at(&["rest"])), (149, 3));
    // The SEQUENCE holds six elements, the last tagged A9; A6 and A7 are
    // constructed and read as the elements inside them.
    assert_eq!(node(&mut ev, &d, &at(&["der", "value"])).child_count, 6);
    let tags: Vec<i128> = (0..6).map(|i| int(&mut ev, &d, &[&sio[..], &["der", "value", &i.to_string(), "tag"]].concat())).collect();
    assert_eq!(tags, [0x81, 0x83, 0xA5, 0xA6, 0xA7, 0xA9]);
    assert_eq!(node(&mut ev, &d, &at(&["der", "value", "3", "value"])).child_count, 2);
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks"]).1, place(&mut ev, &d, &["applications", "application_1"]).1);
}

const CSN: &str = "6DC25B15FEFF12E0";
const CONFIG_SECURED: &str = "12FFFFFF7F1FFF3C";
const FF: &str = "FFFFFFFFFFFFFFFF";

/// Blocks 0 to 5 of a secured card, then the given blocks from 6 on.
fn secured_with(from_6: &[&'static str]) -> Vec<(u32, &'static str)> {
    let mut b = vec![(0, CSN), (1, CONFIG_SECURED), (2, "FFFFFFFF05FEFFFF"), (3, FF), (4, FF), (5, FF)];
    b.extend(from_6.iter().enumerate().map(|(i, h)| (6 + i as u32, *h)));
    b
}

/// An unencrypted legacy block 7 holds a 1 and then the Wiegand bits: a
/// 26-bit H10301 credential here.
#[test]
fn an_unencrypted_pacs_block_gives_the_wiegand_bits() {
    // 0x14: subtype 1, access control, not encrypted. Block 7 is
    // 0x0000000006000F42: its highest 1 is bit 26, and the 26 bits below it
    // are 0x2000F42.
    let (mut ev, d) = made(&secured_with(&["030303030003E014", "0000000006000F42", "0000000000000000", "0000000000000000"]));
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    let pacs = ["applications", "application_1", "access_control", "pacs"];
    assert_eq!(int(&mut ev, &d, &[&pacs[..], &["wiegand_length"]].concat()), 26);
    assert_eq!(int(&mut ev, &d, &[&pacs[..], &["wiegand"]].concat()), 0x2000F42);
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS legacy");
}

/// Without the sentinel bit in block 6 (byte 6 0x60 rather than 0xE0) the
/// Wiegand length is not known, so only block 7's value is shown. Encryption
/// type 1 is named DES.
#[test]
fn a_pacs_block_without_a_sentinel_shows_only_its_value() {
    let (mut ev, d) = made(&secured_with(&["0303030300036014", "0000000006000F42", "0000000000000000", "0000000000000000"]));
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    let ac = ["applications", "application_1", "access_control"];
    assert_eq!(int(&mut ev, &d, &[&ac[..], &["config", "has_sentinel"]].concat()), 0);
    assert_eq!(int(&mut ev, &d, &[&ac[..], &["pacs", "value"]].concat()), 0x6000F42);
    assert!(!has(&mut ev, &d, &[&ac[..], &["pacs", "wiegand_length"]].concat()));
    assert!(!has(&mut ev, &d, &[&ac[..], &["pacs", "wiegand"]].concat()));
    let (mut ev, d) = made(&secured_with(&["030303030003E015", FF, FF, FF]));
    assert_eq!(enum_name(&mut ev, &d, &[&ac[..], &["config", "encryption"]].concat()), "DES");
}

/// The fault in reading `path`, which has to be a missing block.
fn missing(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) {
    let p = named(ev, d, &[MEMORY, 0], names);
    match ev.node(d, &p) {
        Err(EvalError::Failed(why)) => assert!(why.contains("missing from the file"), "{names:?}: {why}"),
        other => panic!("{names:?}: {other:?}"),
    }
}

/// A block missing in the middle of application 1 is a hole in its list of
/// blocks, and the blocks around it read, each where its number puts it.
#[test]
fn a_missing_block_in_application_1_keeps_the_blocks_around_it() {
    let mut blocks = secured_with(&[FF; 13]);
    blocks.retain(|(n, _)| *n != 12);
    blocks.push((19, FF));
    let (mut ev, d) = made(&blocks);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    let app = ["applications", "application_1"];
    assert_eq!(place(&mut ev, &d, &app), (48, 104));
    let list = [&app[..], &["blocks"]].concat();
    assert_eq!(place(&mut ev, &d, &list), (48, 104));
    missing(&mut ev, &d, &[&list[..], &["6"]].concat());
    let after = node(&mut ev, &d, &[&list[..], &["7"]].concat());
    assert_eq!((after.offset_bits / 8, after.name.trim_end()), (104, "[7] block 13"));
    assert_eq!(place(&mut ev, &d, &["applications", "application_2"]), (152, 8));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
}

/// Block 6 says how blocks 7 to 9 are read. Without it they are plain
/// blocks, the tag is plain iCLASS, and an SIO at block 10 is still read.
#[test]
fn a_missing_block_6_leaves_plain_blocks() {
    let mut blocks = secured_with(&[FF, "0000000006000F42", FF, FF, "300A810238A68302", "0410A5020500FFFF", FF, FF, FF, FF, FF, FF, FF]);
    blocks.retain(|(n, _)| *n != 6);
    blocks.push((19, "0102030405060708"));
    let (mut ev, d) = made(&blocks);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
    let app = ["applications", "application_1"];
    assert!(!has(&mut ev, &d, &[&app[..], &["access_control"]].concat()));
    let list = [&app[..], &["blocks"]].concat();
    missing(&mut ev, &d, &[&list[..], &["0"]].concat());
    assert_eq!(node(&mut ev, &d, &[&list[..], &["1"]].concat()).value, raw(&[0, 0, 0, 0, 6, 0, 0x0F, 0x42]));
    assert_eq!(place(&mut ev, &d, &[&list[..], &["4", "der"]].concat()), (80, 12));
    assert_eq!(place(&mut ev, &d, &["header", "aia"]), (40, 8));
    assert_eq!(place(&mut ev, &d, &app), (48, 104));
    assert_eq!(place(&mut ev, &d, &["applications", "application_2"]), (152, 8));
}

/// Block 10 tells a legacy card from an SR card, so without it the tag names
/// both. The blocks either side of it read.
#[test]
fn a_missing_block_10_is_a_legacy_or_sr_card() {
    let mut blocks = secured_with(&["030303030003E017", FF, FF, FF, FF, "0102030405060708", FF, FF, FF, FF, FF, FF, FF]);
    blocks.retain(|(n, _)| *n != 10);
    blocks.push((19, FF));
    let (mut ev, d) = made(&blocks);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS legacy or SR");
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "access_control"]), (48, 32));
    let list = ["applications", "application_1", "blocks"];
    assert_eq!(place(&mut ev, &d, &list), (80, 72));
    missing(&mut ev, &d, &[&list[..], &["0"]].concat());
    let after = node(&mut ev, &d, &[&list[..], &["1"]].concat());
    assert_eq!((after.name.trim_end(), after.value), ("[1] block 11", raw(&[1, 2, 3, 4, 5, 6, 7, 8])));
    assert_eq!(place(&mut ev, &d, &["applications", "application_2"]), (152, 8));
    // A dump that ends before block 10 is a legacy card's, as it was.
    let (mut ev, d) = made(&secured_with(&["030303030003E017", FF, FF, FF]));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS legacy");
}

/// Each block in turn left out, from a legacy card with an SIO after its
/// credential and from an SE card: the one block is a hole, and every other
/// block is read by a field.
#[test]
fn any_one_block_can_be_missing() {
    let sio = ["300A810238A68302", "0410A5020500FFFF"];
    for from_6 in [vec!["030303030003E014", "0000000006000F42", FF, FF, sio[0], sio[1], FF, FF, FF, FF, FF, FF, FF, FF, FF], vec![sio[0], sio[1], FF, FF, FF, FF, FF, FF, FF, FF, FF, FF, FF, FF]] {
        let whole = secured_with(&from_6);
        for gone in 0..whole.len() as u32 - 1 {
            let mut blocks = whole.clone();
            blocks.retain(|(n, _)| *n != gone);
            let (mut ev, d) = made(&blocks);
            assert!(failures(&mut ev, &d).is_empty(), "block {gone}: {:?}", failures(&mut ev, &d));
            // The tag always reads.
            enum_name(&mut ev, &d, &["tag"]);
            let mut read = vec![false; whole.len()];
            covered_blocks(&mut ev, &d, &[MEMORY, 0], &mut read);
            let unread: Vec<_> = read.iter().enumerate().filter(|(_, r)| !**r).map(|(n, _)| n as u32).collect();
            assert_eq!(unread, [gone], "block {gone} missing");
        }
    }
}

/// Marks in `read` each block that a field with no fields of its own, and
/// that reads, has a byte of.
fn covered_blocks(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], read: &mut [bool]) {
    let Ok(n) = ev.node(d, path) else { return };
    if n.child_count == 0 && n.size_bits > 0 {
        for block in n.offset_bits / 64..(n.offset_bits + n.size_bits).div_ceil(64) {
            read[block as usize] = true;
        }
    }
    for i in 0..n.child_count as usize {
        covered_blocks(ev, d, &[path, &[i]].concat(), read);
    }
}

/// Bytes written as `-` in the blocks that other fields are read by. Each
/// field that needs the byte goes without it, and the rest of the block and
/// the fields after it read.
#[test]
fn unknown_bytes_in_blocks_1_6_7_and_an_sio() {
    let sio = ["300A810238A68302", "0410A5020500FFFF"];
    let app = ["applications", "application_1"];
    let reading = |from_6: &[&'static str], config: &'static str| {
        let mut blocks = secured_with(from_6);
        blocks[1].1 = config;
        let (mut ev, d) = made(&blocks);
        assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
        (ev, d)
    };
    // The application limit.
    let (mut ev, d) = reading(&[FF; 15], "--FFFFFF7F1FFF3C");
    assert_eq!(place(&mut ev, &d, &app), (48, 120));
    assert!(has(&mut ev, &d, &["header", "epurse"]));
    assert_eq!(enum_name(&mut ev, &d, &["header", "configuration", "fuses", "crypt"]), "secured page, keys not locked");
    // The fuses.
    let (mut ev, d) = reading(&[FF; 15], "12FFFFFF7F1FFF--");
    assert_eq!(place(&mut ev, &d, &app), (48, 104));
    assert!(has(&mut ev, &d, &["header", "kd"]));
    // The byte with `has_sentinel`, then a byte of the PACS data.
    let wiegand = [&app[..], &["access_control", "pacs", "wiegand"]].concat();
    for (config, pacs) in [("030303030003--14", "0000000006000F42"), ("030303030003E014", "00000000--000F42")] {
        let (mut ev, d) = reading(&[config, pacs, FF, FF], CONFIG_SECURED);
        assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS legacy");
        assert!(!has(&mut ev, &d, &wiegand), "{config} {pacs}");
    }
    // The byte that says block 6 is an access control block.
    let (mut ev, d) = reading(&["030303030003E0--", FF, FF, FF], CONFIG_SECURED);
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
    assert!(!has(&mut ev, &d, &[&app[..], &["access_control"]].concat()));
    // A byte inside the SIO, the length of its third value: the SIO keeps its
    // place and the values before that one, and the block after it reads.
    let mut blocks = secured_with(&[sio[0], "0410A5--0500FFFF", FF]);
    blocks[1].1 = CONFIG_SECURED;
    let (mut ev, d) = made(&blocks);
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS SE");
    let list = [&app[..], &["blocks"]].concat();
    assert_eq!(node(&mut ev, &d, &list).child_count, 2);
    assert_eq!(place(&mut ev, &d, &[&list[..], &["0", "der"]].concat()), (48, 12));
    assert_eq!(node(&mut ev, &d, &[&list[..], &["0", "der", "value", "1", "value"]].concat()).value, raw(&[4, 0x10]));
    assert_eq!(node(&mut ev, &d, &[&list[..], &["1"]].concat()).value, raw(&[0xFF; 8]));
    // A byte after the SIO's end, in its last block, costs nothing.
    let (mut ev, d) = reading(&[sio[0], "0410A5020500FF--", FF], CONFIG_SECURED);
    assert_eq!(place(&mut ev, &d, &[&app[..], &["blocks", "0", "der"]].concat()), (48, 12));
}

/// An SR card: the legacy blocks, then an SIO from block 10. An SE card: an
/// SIO from block 6, and no legacy blocks.
#[test]
fn sr_and_se_cards_are_named() {
    // 30 0A and 10 bytes of value: 12 bytes, so the SIO takes two blocks.
    let sio_blocks = ["300A810238A68302", "0410A5020500FFFF"];
    let (mut ev, d) = made(&secured_with(&["030303030003E017", FF, FF, FF, sio_blocks[0], sio_blocks[1]]));
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS SR");
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "0"]), (80, 16));
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "0", "der"]), (80, 12));
    let (mut ev, d) = made(&secured_with(&[sio_blocks[0], sio_blocks[1], FF]));
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS SE");
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "0"]), (48, 16));
    assert_eq!(node(&mut ev, &d, &["applications", "application_1", "blocks"]).child_count, 2);
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "1"]), (64, 8));
}

/// Non-secured page mode (crypt 01, fuses 0x2C): no keys, the AIA in block
/// 2, and data from block 3.
#[test]
fn non_secured_page_mode_has_the_aia_in_block_2() {
    let (mut ev, d) = made(&[(0, CSN), (1, "12FFFFFF7F1FFF2C"), (2, "FFFFFF000CFFFFFF"), (3, "0011223344556677"), (4, FF), (5, FF), (6, FF), (7, FF)]);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(enum_name(&mut ev, &d, &["header", "configuration", "fuses", "crypt"]), "non-secured page");
    for field in ["epurse", "kd", "kc"] {
        assert!(!has(&mut ev, &d, &["header", field]), "{field}");
    }
    for field in ["application_1", "application_2"] {
        assert!(!has(&mut ev, &d, &["applications", field]), "{field}");
    }
    assert_eq!(place(&mut ev, &d, &["header", "aia"]), (16, 8));
    assert_eq!(node(&mut ev, &d, &["header", "data"]).child_count, 3);
    assert_eq!(place(&mut ev, &d, &["header", "data", "0"]), (24, 8));
    assert_eq!(place(&mut ev, &d, &["applications", "data"]), (48, 16));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
}

/// Blocks past the application limit are application 2, labelled by their
/// block numbers.
#[test]
fn blocks_past_the_limit_are_application_2() {
    let mut blocks = secured_with(&[FF; 13]);
    blocks.extend([(19, "0102030405060708"), (20, FF)]);
    let (mut ev, d) = made(&blocks);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    assert_eq!(place(&mut ev, &d, &["applications", "application_1"]), (48, 104));
    assert_eq!(place(&mut ev, &d, &["applications", "application_2"]), (152, 16));
    let p = named(&mut ev, &d, &[MEMORY, 0], &["applications", "application_2", "0"]);
    let label = ev.node(&d, &p).unwrap().name;
    assert_eq!(label.trim_end(), "[0] block 19");
}

/// A dump that is missing block 1 still reads: the configuration is a hole,
/// and the blocks after it stay in place.
#[test]
fn a_missing_configuration_block_is_a_hole() {
    let (mut ev, d) = made(&[(0, CSN), (2, "FFFFFFFF05FEFFFF"), (3, FF), (4, FF), (5, FF), (6, FF)]);
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
    assert_eq!(facts.holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(8, 8)]);
    assert!(failures(&mut ev, &d).is_empty(), "{:?}", failures(&mut ev, &d));
    // The CSN and the blocks after block 1 still read, each in its place.
    assert_eq!(place(&mut ev, &d, &["header", "csn"]), (0, 8));
    assert_eq!(place(&mut ev, &d, &["applications"]), (48, 8));
    // Read as a secured card's, the usual kind.
    missing(&mut ev, &d, &["header", "configuration", "app_limit"]);
    assert_eq!(place(&mut ev, &d, &["header", "epurse"]), (16, 8));
    assert_eq!(place(&mut ev, &d, &["header", "aia"]), (40, 8));
    assert_eq!(place(&mut ev, &d, &["applications", "application_1", "blocks", "0"]), (48, 8));
    assert!(!has(&mut ev, &d, &["applications", "application_2"]));
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "iCLASS");
}

/// Dumps that stop early, and one with a stray block number, read without
/// failing: whatever whole blocks there are, and `rest`.
#[test]
fn short_and_stray_dumps_read() {
    for blocks in [
        vec![(0, CSN)],
        vec![(0, CSN), (1, CONFIG_SECURED)],
        vec![(0, CSN), (1, CONFIG_SECURED), (2, FF), (3, FF)],
        vec![(0, CSN), (1, CONFIG_SECURED), (2, FF), (3, FF), (4, FF), (5, FF), (6, "030303030003E017")],
        vec![(0, CSN), (1, CONFIG_SECURED), (2, "FFFF")],
        vec![(0, CSN), (1, "12FFFFFF7F1FFF3C"), (100000, FF)],
    ] {
        let (mut ev, d) = made(&blocks);
        let f = failures(&mut ev, &d);
        assert!(f.is_empty(), "{blocks:?}: {f:?}");
    }
    // Block 100000 makes 800,008 bytes of memory. Application 2 stops at
    // block 255, the last an iCLASS page has, and the bytes after it are
    // `rest`, read as one run of bytes rather than a hundred thousand blocks.
    let (mut ev, d) = made(&[(0, CSN), (1, CONFIG_SECURED), (100000, FF)]);
    assert_eq!(place(&mut ev, &d, &["applications", "application_2"]), (152, 2048 - 152));
    // The rest is mostly missing from the file, so its value does not read:
    // only that it is there, and how long the applications are, is asked.
    let apps = named(&mut ev, &d, &[MEMORY, 0], &["applications"]);
    assert!(ev.child_named(&d, &apps, "rest").unwrap().is_some());
    assert_eq!(place(&mut ev, &d, &["applications"]), (48, 800_008 - 48));
    // Without block 1, application 1 runs to the end, and stops there too.
    let (mut ev, d) = made(&[(0, CSN), (2, FF), (3, FF), (4, FF), (5, FF), (6, FF), (300, FF)]);
    assert_eq!(place(&mut ev, &d, &["applications", "application_1"]), (48, 2048 - 48));
    missing(&mut ev, &d, &["applications", "rest"]);
}

/// The memory template reads bare memory of any length, an empty one
/// included.
#[test]
fn the_memory_template_reads_bare_bytes() {
    let template = formats::template("rfid-iclass-memory").unwrap();
    let block1: [u8; 8] = [0x12, 0xFF, 0xFF, 0xFF, 0x7F, 0x1F, 0xFF, 0x3C];
    for len in [0usize, 5, 8, 10, 16, 44, 152, 160] {
        let mut bytes: Vec<u8> = (0..len).map(|i| i as u8).collect();
        if len >= 16 {
            bytes[8..16].copy_from_slice(&block1);
        }
        let mut ev = Evaluator::new(template.clone());
        let d = Document::new(MemSource(bytes));
        let mut failures = Vec::new();
        read_all(&mut ev, &d, &[], &[], &mut failures);
        assert!(failures.is_empty(), "{len} bytes: {failures:?}");
    }
}


/// A `Card` member of the wrong length is marked, not a failure.
#[test]
fn a_card_member_of_the_wrong_length_is_marked() {
    let json = format!(
        "{{\"Created\": \"proxmark3\", \"FileType\": \"iclass\", \"Card\": {{\"CSN\": \"6DC2\", \"Configuration\": \"{CONFIG_SECURED}\"}}, \"blocks\": {{\"0\": \"{CSN}\", \"1\": \"{CONFIG_SECURED}\"}}}}"
    );
    let (mut ev, d) = opened(json.into_bytes(), "made.json");
    // Every node reads, and the one fault is on the CSN's bytes: its check
    // does not hold, and it is marked for that.
    let mut found = Vec::new();
    read_all(&mut ev, &d, &[], &[], &mut found);
    let csn = named(&mut ev, &d, &[JSON], &["Card", "CSN"]);
    let under = format!("{:?}", &csn[..]);
    let under = under.trim_end_matches(']');
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().all(|f| f.starts_with(under) && f.contains("CSN should be 8 bytes")), "{found:?}");
}



/// What a field of bytes reads as when it holds these.
fn raw(bytes: &[u8]) -> Value {
    Value::Bytes { preview: bytes.to_vec(), len: bytes.len() as u64 }
}
