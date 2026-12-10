//! Proxmark3 MIFARE Ultralight and NTAG dumps, read with the `proxmark-mfu`
//! template.
//!
//! The files live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each sample test says so and passes. The
//! variants with no sample (Ultralight C, the larger Ultralight EV1, NTAG210,
//! NTAG212 and NTAG215) are dumps made by hand here, from the page layouts
//! in NXP's data sheets.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLES: &[&str] = &[
    "ntag216-empty.json",
    "metro-taipei-hf-mfu-0457C5EAB42A80-dump.json",
    "offzone-badge-hf-mfu-044A2F92161E90-dump.json",
    "hf-mfu-04ECA16A7B1390-dump.json",
    "niimbot-t15-30-210.json",
    COMMENTED,
];

/// A dump whose owner added `// repeat` after 16 of its 48 blocks.
const COMMENTED: &str = "metro-taichung-hf-mfu-048BF7EA186A80-dump-24h-commented.json";

const JSON: usize = 0;
const MEMORY: usize = 1;

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

fn evaluate(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    assert_eq!(sniffed(&bytes, name), Some("proxmark-mfu"), "{name}");
    (Evaluator::new(formats::template("proxmark-mfu").unwrap()), Document::new(MemSource(bytes)))
}

/// The sample opened with the template it is recognised as, which has to be
/// `proxmark-mfu`.
fn open(name: &str) -> Option<(Evaluator, Document<MemSource>)> {
    let bytes = std::fs::read(rfid_dir()?.join(name)).unwrap();
    Some(evaluate(bytes, name))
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

/// A node of the memory, by names under its root.
fn node(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> NodeInfo {
    let p = named(ev, d, &[MEMORY, 0], names);
    ev.node(d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
}

/// Whether the memory has a field of this name that is there.
fn present(ev: &mut Evaluator, d: &Document<MemSource>, name: &str) -> bool {
    match ev.child_named(d, &[MEMORY, 0], name).unwrap() {
        Some(p) => !ev.node(d, &p).unwrap().absent,
        None => false,
    }
}

/// Where a node of the memory is and how long, in bytes.
fn place(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> (u64, u64) {
    let n = node(ev, d, names);
    (n.offset_bits / 8, n.size_bits / 8)
}

fn enum_name(n: &NodeInfo) -> String {
    match &n.value {
        Value::Enum { name: Some(name), .. } => name.clone(),
        other => panic!("{}: {other:?}", n.name),
    }
}

/// What a node whose bytes are not in the file says when it is read.
const HOLE: &str = "missing from the file";

/// Every node under `path`, read, and every constraint asked. A node whose
/// bytes are in a hole of the memory is passed over. Any other node that
/// does not read, a constraint that does not hold, or a mark on a value, is
/// a failure, unless the node is named in `marked`.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], marked: &[&str], failures: &mut Vec<String>) {
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(EvalError::Failed(why)) if why.contains(HOLE) => return,
        Err(e) => return failures.push(format!("{path:?} does not read: {e:?}")),
    };
    match ev.valid_of(d, path) {
        Ok(Some(v)) if !v.ok => failures.push(format!("{path:?} ({}) does not hold: {v:?}", n.name)),
        Err(EvalError::Failed(why)) if why.contains(HOLE) => {}
        Err(e) => failures.push(format!("{path:?} ({}) cannot be checked: {e:?}", n.name)),
        _ => {}
    }
    if n.problem.is_some() && !marked.contains(&n.name.as_str()) {
        failures.push(format!("{path:?} ({}) is marked: {:?}", n.name, n.problem));
    }
    for i in 0..n.child_count as usize {
        read_all(ev, d, &[path, &[i]].concat(), marked, failures);
    }
}

fn reads_cleanly(ev: &mut Evaluator, d: &Document<MemSource>, what: &str) {
    reads_cleanly_but(ev, d, what, &[]);
}

/// The same, with marks allowed on the fields named in `marked`.
fn reads_cleanly_but(ev: &mut Evaluator, d: &Document<MemSource>, what: &str, marked: &[&str]) {
    let mut failures = Vec::new();
    read_all(ev, d, &[], marked, &mut failures);
    assert!(failures.is_empty(), "{what}:\n{}", failures.join("\n"));
}

#[test]
fn every_sample_reads_with_no_refusals_holes_or_marks() {
    for name in SAMPLES {
        let Some((mut ev, d)) = open(name) else { return };
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().expect("a joined stream");
        assert_eq!(facts.slot, Some(4), "{name}");
        assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{name}: {facts:?}");
        // The Niimbot label's user memory is not TLVs, so two of the bytes
        // read as TLV types are marked as types no one defined.
        let marked: &[&str] = if name.starts_with("niimbot") { &["type"] } else { &[] };
        reads_cleanly_but(&mut ev, &d, name, marked);
    }
}

/// Each sample's size and tag, which its Card.Version and its size agree on.
#[test]
fn each_sample_is_named_by_its_version() {
    for (name, bytes, tag) in [
        ("ntag216-empty.json", 924, "NTAG216"),
        ("metro-taipei-hf-mfu-0457C5EAB42A80-dump.json", 64, "MIFARE Ultralight"),
        ("offzone-badge-hf-mfu-044A2F92161E90-dump.json", 180, "NTAG213"),
        ("hf-mfu-04ECA16A7B1390-dump.json", 80, "MIFARE Ultralight EV1 (MF0UL11)"),
        ("niimbot-t15-30-210.json", 180, "NTAG213"),
        // 48 pages is the size of an Ultralight C.
        (COMMENTED, 192, "MIFARE Ultralight C"),
    ] {
        let Some((mut ev, d)) = open(name) else { return };
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, bytes * 8, "{name}");
        assert_eq!(enum_name(&node(&mut ev, &d, &["tag"])), tag, "{name}");
    }
}

/// The comments in the annotated dump are left out of the memory, and are
/// still bytes of the JSON: each is in the member it follows, and nothing in
/// the file is left to no field.
#[test]
fn a_dump_with_comments_reads_its_memory_and_keeps_the_comments() {
    let Some((mut ev, d)) = open(COMMENTED) else { return };
    let text = std::fs::read(rfid_dir().unwrap().join(COMMENTED)).unwrap();
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let memory = ev.space(id).unwrap().held().unwrap().to_vec();
    assert_eq!(&memory[..8], &[0x04, 0x8B, 0xF7, 0xF0, 0xEA, 0x18, 0x6A, 0x80]);
    // Pages 12 to 19 repeat pages 4 to 11, as the comments say.
    assert_eq!(memory[12 * 4..20 * 4], memory[4 * 4..12 * 4]);
    assert_eq!(&memory[47 * 4..], b"CAN!");
    let at = text.windows(9).position(|w| w == b"// repeat").unwrap() as u64 * 8;
    let blocks = ev.child_named(&d, &[JSON], "blocks").unwrap().unwrap();
    let block_12 = ev.child_named(&d, &blocks, "12").unwrap().unwrap();
    assert_eq!(ev.locate(&d, at).unwrap(), block_12);
    let digits = ev.node(&d, &[block_12.as_slice(), &[0]].concat()).unwrap();
    assert_eq!(digits.size_bits, 8 * 8);
    assert!(digits.offset_bits + digits.size_bits < at);
    let spans = ev.spans(&d, 0, text.len() as u64 * 8, 10_000).unwrap();
    assert!(spans.iter().all(|s| !s.gap), "{spans:?}");
}

/// The UID's two check bytes hold on every sample, the clone's included,
/// and the UID halves are where the data sheet puts them.
#[test]
fn pages_0_to_3_are_the_uid_its_check_bytes_and_the_cc() {
    let Some((mut ev, d)) = open("ntag216-empty.json") else { return };
    assert_eq!(place(&mut ev, &d, &["uid_0_2"]), (0, 3));
    assert_eq!(place(&mut ev, &d, &["bcc0"]), (3, 1));
    assert_eq!(place(&mut ev, &d, &["uid_3_6"]), (4, 4));
    assert_eq!(place(&mut ev, &d, &["bcc1"]), (8, 1));
    assert_eq!(node(&mut ev, &d, &["internal"]).value.as_int(), Some(0x48));
    assert_eq!(node(&mut ev, &d, &["page_3", "data_area_size"]).value.as_int(), Some(0x6D));
    assert_eq!(enum_name(&node(&mut ev, &d, &["page_3", "magic"])), "NDEF magic number");
    // An Ultralight with no CC: page 3 is four bytes of OTP.
    let Some((mut ev, d)) = open("metro-taipei-hf-mfu-0457C5EAB42A80-dump.json") else { return };
    assert_eq!(place(&mut ev, &d, &["page_3", "otp"]), (12, 4));
    assert!(!present(&mut ev, &d, "cfg0"));
    assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 48));
}

/// NTAG216: user memory to page 0xE1, the dynamic lock page at 0xE2, then
/// CFG0, CFG1, PWD and PACK.
#[test]
fn ntag216_has_its_configuration_pages_at_the_end() {
    let Some((mut ev, d)) = open("ntag216-empty.json") else { return };
    assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 0xE2 * 4 - 16));
    assert_eq!(place(&mut ev, &d, &["dynamic_lock"]), (0xE2 * 4, 4));
    assert_eq!(node(&mut ev, &d, &["dynamic_lock", "rfui"]).value.as_int(), Some(0xBD));
    assert_eq!(place(&mut ev, &d, &["cfg0"]), (0xE3 * 4, 4));
    assert_eq!(node(&mut ev, &d, &["cfg0", "auth0"]).value.as_int(), Some(0xFF));
    assert_eq!(node(&mut ev, &d, &["cfg0", "mirror", "strg_mod_en"]).value.as_int(), Some(1));
    assert_eq!(enum_name(&node(&mut ev, &d, &["cfg0", "mirror", "mirror_conf"])), "no mirror");
    assert_eq!(node(&mut ev, &d, &["cfg1", "access", "authlim"]).value.as_int(), Some(0));
    assert_eq!(place(&mut ev, &d, &["pwd"]), (0xE5 * 4, 4));
    assert_eq!(place(&mut ev, &d, &["pack"]), (0xE6 * 4, 4));
    assert!(!present(&mut ev, &d, "rest"));
    // The NDEF area holds an empty NDEF Message TLV, then the terminator.
    let tlvs = node(&mut ev, &d, &["user_memory", "tlvs"]);
    assert_eq!(tlvs.child_count, 2);
    assert_eq!(enum_name(&node(&mut ev, &d, &["user_memory", "tlvs", "0", "type"])), "NDEF Message");
    assert_eq!(node(&mut ev, &d, &["user_memory", "tlvs", "0", "length"]).value.as_int(), Some(0));
    assert_eq!(enum_name(&node(&mut ev, &d, &["user_memory", "tlvs", "1", "type"])), "Terminator");
    assert_eq!(place(&mut ev, &d, &["user_memory", "after_terminator"]), (19, 0xE2 * 4 - 19));
}

/// The Ultralight EV1 sample: no CC, so user memory is bytes, and its own
/// CFG layout, with MOD and VCTID where NTAG has MIRROR and a reserved byte.
#[test]
fn ultralight_ev1_has_its_own_configuration_pages() {
    let Some((mut ev, d)) = open("hf-mfu-04ECA16A7B1390-dump.json") else { return };
    assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 48));
    assert_eq!(place(&mut ev, &d, &["user_memory", "data"]), (16, 48));
    assert!(!present(&mut ev, &d, "dynamic_lock"));
    assert_eq!(place(&mut ev, &d, &["cfg0"]), (64, 4));
    assert_eq!(node(&mut ev, &d, &["cfg0", "mod"]).value.as_int(), Some(0x04));
    assert_eq!(node(&mut ev, &d, &["cfg0", "auth0"]).value.as_int(), Some(0xFF));
    assert_eq!(node(&mut ev, &d, &["cfg1", "vctid"]).value.as_int(), Some(0x05));
    assert_eq!(place(&mut ev, &d, &["pack"]), (76, 4));
}

/// The OFFZONE badge holds a URI record. A second NDEF Message TLV comes
/// after the terminator, where a reader does not look: it stays bytes.
#[test]
fn offzone_badge_holds_a_uri_record() {
    let Some((mut ev, d)) = open("offzone-badge-hf-mfu-044A2F92161E90-dump.json") else { return };
    assert_eq!(node(&mut ev, &d, &["user_memory", "tlvs"]).child_count, 2);
    assert_eq!(node(&mut ev, &d, &["user_memory", "tlvs", "0", "length"]).value.as_int(), Some(0x37));
    let record = ["user_memory", "tlvs", "0", "value", "0"];
    let at = |more: &[&'static str]| [&record[..], more].concat();
    assert_eq!(node(&mut ev, &d, &at(&["me"])).value.as_int(), Some(1));
    assert_eq!(enum_name(&node(&mut ev, &d, &at(&["tnf"]))), "NFC Forum well-known type");
    assert_eq!(enum_name(&node(&mut ev, &d, &at(&["payload", "prefix"]))), "https://");
    assert_eq!(node(&mut ev, &d, &at(&["payload", "uri"])).value, Value::Str("t.me/TBankOffzoneBot?start=offzone_pwdsearch_begin".into()));
    assert_eq!(enum_name(&node(&mut ev, &d, &["user_memory", "tlvs", "1", "type"])), "Terminator");
    assert_eq!(place(&mut ev, &d, &["user_memory", "after_terminator"]), (74, 160 - 74));
    assert_eq!(place(&mut ev, &d, &["dynamic_lock"]), (160, 4));
}

/// The Niimbot label's user memory starts with a Lock Control TLV whose last
/// byte is not NTAG213's, and then bytes that are not TLVs. They read as
/// TLVs of types no one defined, each cut to the memory that is left.
#[test]
fn niimbot_label_reads_its_tlvs_however_they_look() {
    let Some((mut ev, d)) = open("niimbot-t15-30-210.json") else { return };
    let lock = ["user_memory", "tlvs", "0", "value"];
    assert_eq!(node(&mut ev, &d, &[&lock[..], &["page_addr"]].concat()).value.as_int(), Some(10));
    assert_eq!(node(&mut ev, &d, &[&lock[..], &["size"]].concat()).value.as_int(), Some(12));
    let tlvs = node(&mut ev, &d, &["user_memory", "tlvs"]);
    assert_eq!((tlvs.offset_bits / 8, tlvs.size_bits / 8), (16, 144));
    // The UID is not NXP's: the label is a clone that answers GET_VERSION as
    // an NTAG213.
    assert_eq!(node(&mut ev, &d, &["uid_0_2"]).value, Value::Bytes { len: 3, preview: vec![0x1D, 0xEB, 0xC5] });
}

/// The Card members that are not in the memory: what GET_VERSION said, and
/// the counters and their tearing flags.
#[test]
fn the_card_group_reads_from_the_json() {
    let Some((mut ev, d)) = open("ntag216-empty.json") else { return };
    assert_eq!(enum_name(&node(&mut ev, &d, &["card", "version", "product_type"])), "NTAG");
    assert_eq!(enum_name(&node(&mut ev, &d, &["card", "version", "storage_size"])), "888 bytes");
    assert_eq!(node(&mut ev, &d, &["card", "counter_2"]).value.as_int(), Some(0));
    assert_eq!(node(&mut ev, &d, &["card", "tearing_2"]).value.as_int(), Some(0xBD));
    let card = node(&mut ev, &d, &["card"]);
    assert_eq!(card.size_bits, 0);
    // The JSON's Version reads as the same answer.
    let p = named(&mut ev, &d, &[JSON], &["Card", "Version"]);
    let product = named(&mut ev, &d, &[p, vec![0, 0]].concat(), &["product_type"]);
    assert_eq!(enum_name(&ev.node(&d, &product).unwrap()), "NTAG");
    // An Ultralight does not answer GET_VERSION: the dump has zeroes, and
    // the card group has no version.
    let Some((mut ev, d)) = open("metro-taipei-hf-mfu-0457C5EAB42A80-dump.json") else { return };
    let p = named(&mut ev, &d, &[MEMORY, 0], &["card", "version"]);
    assert!(ev.node(&d, &p).unwrap().absent);
}

/// The counter and tearing members Proxmark3 writes in every Card.
const COUNTERS: &str = r#""Counter0": "000000", "Tearing0": "BD", "Counter1": "000000", "Tearing1": "BD", "Counter2": "000000", "Tearing2": "BD""#;

/// A dump made by hand: `pages` pages, a 7-byte NXP UID with its check
/// bytes, page 3 as `cc`, zeroes after, and `Card.Version` as `version`, or
/// no `Card` when `version` is empty.
fn made(pages: usize, version: &str, cc: &str) -> (Evaluator, Document<MemSource>) {
    made_with(pages, version, cc, &[], "")
}

/// The same, without the pages in `missing`, and with `extra` members added
/// to `blocks`.
fn made_with(pages: usize, version: &str, cc: &str, missing: &[usize], extra: &str) -> (Evaluator, Document<MemSource>) {
    let page = |n: usize| match n {
        0 => "041122BF".to_string(),
        1 => "33445566".to_string(),
        2 => "44480000".to_string(),
        3 => cc.to_string(),
        4 if cc.starts_with("E1") => "0300FE00".to_string(),
        _ => "00000000".to_string(),
    };
    let mut blocks: Vec<String> = (0..pages).filter(|n| !missing.contains(n)).map(|n| format!("\"{n}\": \"{}\"", page(n))).collect();
    if !extra.is_empty() {
        blocks.push(extra.to_string());
    }
    let card = if version.is_empty() { String::new() } else { format!("\"Card\": {{\"Version\": \"{version}\", {COUNTERS}}}, ") };
    let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"mfu\", {card}\"blocks\": {{{}}}}}", blocks.join(", "));
    evaluate(json.into_bytes(), "made.json")
}

/// The layout of each variant with no sample: where user memory ends and
/// which pages come after it. The first page of a made dump's UID gives
/// BCC0 0xBF and BCC1 0x44.
#[test]
fn each_variant_has_its_pages_after_user_memory() {
    for (pages, version, cc, tag, user_end, after) in [
        (48, "0000000000000000", "00000000", "MIFARE Ultralight C", 0x28, &["dynamic_lock", "counter", "auth0", "auth1", "key"][..]),
        (41, "0004030101000E03", "00000000", "MIFARE Ultralight EV1 (MF0UL21)", 0x24, &["dynamic_lock", "cfg0", "cfg1", "pwd", "pack"][..]),
        (20, "0004040101000B03", "E1100600", "NTAG210", 0x10, &["cfg0", "cfg1", "pwd", "pack"][..]),
        (41, "0004040101000E03", "E1101000", "NTAG212", 0x24, &["dynamic_lock", "cfg0", "cfg1", "pwd", "pack"][..]),
        (135, "0004040201001103", "E1103E00", "NTAG215", 0x82, &["dynamic_lock", "cfg0", "cfg1", "pwd", "pack"][..]),
    ] {
        let (mut ev, d) = made(pages, version, cc);
        let what = format!("{tag}, {pages} pages");
        reads_cleanly(&mut ev, &d, &what);
        assert_eq!(enum_name(&node(&mut ev, &d, &["tag"])), tag, "{what}");
        assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, user_end * 4 - 16), "{what}");
        let mut at = user_end * 4;
        for name in after {
            let (offset, size) = place(&mut ev, &d, &[name]);
            assert_eq!(offset, at, "{what}: {name}");
            at += size;
        }
        assert_eq!(at, pages as u64 * 4, "{what}");
        assert!(!present(&mut ev, &d, "rest"), "{what}");
    }
}

/// NTAG210 and NTAG212 have a UID mirror and no NFC counter, so CFG0 has no
/// MIRROR_CONF or STRG_MOD_EN and CFG1's ACCESS has no counter bits. NTAG212's
/// dynamic lock bits are named.
#[test]
fn ntag210_and_212_have_their_own_configuration_pages() {
    for (pages, version, cc) in [(20, "0004040101000B03", "E1100600"), (41, "0004040101000E03", "E1101000")] {
        let (mut ev, d) = made(pages, version, cc);
        let what = format!("{pages} pages");
        reads_cleanly(&mut ev, &d, &what);
        let has = |ev: &mut Evaluator, parent: &[&str], name: &str| {
            let p = named(ev, &d, &[MEMORY, 0], parent);
            ev.child_named(&d, &p, name).unwrap().is_some()
        };
        assert!(has(&mut ev, &["cfg0", "mirror"], "mirror_byte"), "{what}");
        for name in ["mirror_conf", "strg_mod_en"] {
            assert!(!has(&mut ev, &["cfg0", "mirror"], name), "{what}: {name}");
        }
        assert!(has(&mut ev, &["cfg1", "access"], "authlim"), "{what}");
        for name in ["nfc_cnt_en", "nfc_cnt_pwd_prot"] {
            assert!(!has(&mut ev, &["cfg1", "access"], name), "{what}: {name}");
        }
    }
    let (mut ev, d) = made(41, "0004040101000E03", "E1101000");
    assert_eq!(place(&mut ev, &d, &["dynamic_lock", "lock_2"]), (0x24 * 4 + 2, 1));
}

/// With no Card.Version, the 20- and 41-page variants are told apart by
/// whether page 3 holds a CC.
#[test]
fn without_a_version_a_cc_means_ntag() {
    for (pages, cc, tag) in [
        (20, "00000000", "MIFARE Ultralight EV1 (MF0UL11)"),
        (20, "E1100600", "NTAG210"),
        (41, "00000000", "MIFARE Ultralight EV1 (MF0UL21)"),
        (41, "E1101000", "NTAG212"),
    ] {
        let (mut ev, d) = made(pages, "0000000000000000", cc);
        assert_eq!(enum_name(&node(&mut ev, &d, &["tag"])), tag, "{pages} pages, CC {cc}");
    }
}

/// An NTAG216 dump that stops after 45 pages: Card.Version still names it,
/// so all 45 pages after page 3 are user memory, with no configuration
/// pages read out of the middle of it as an NTAG213's would be.
#[test]
fn a_partial_dump_is_user_memory_to_its_end() {
    let (mut ev, d) = made(45, "0004040201001303", "E1106D00");
    reads_cleanly(&mut ev, &d, "partial NTAG216");
    assert_eq!(enum_name(&node(&mut ev, &d, &["tag"])), "NTAG216");
    assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 45 * 4 - 16));
    for name in ["dynamic_lock", "cfg0", "pwd", "rest"] {
        assert!(!present(&mut ev, &d, name), "{name}");
    }
}

/// A memory of a size no variant has, and with no Version, is pages 0 to 3
/// and then user memory to the end; one too short for pages 0 to 3 is bytes.
#[test]
fn odd_sizes_still_read() {
    let (mut ev, d) = made(30, "0000000000000000", "00000000");
    reads_cleanly_but(&mut ev, &d, "30 pages", &["tag"]);
    let tag = node(&mut ev, &d, &["tag"]);
    assert_eq!(tag.value, Value::Enum { raw: 120, name: None, hex: false });
    assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 120 - 16));
    let (mut ev, d) = made(2, "0000000000000000", "00000000");
    reads_cleanly_but(&mut ev, &d, "2 pages", &["tag"]);
    assert_eq!(place(&mut ev, &d, &["rest"]), (0, 8));
    assert!(!present(&mut ev, &d, "bcc0"));
}

/// A dump with no Card: the variant needs Card.Version, which is not there,
/// so the tag and the pages after page 3 do not read, and say why. Pages 0
/// to 3 still read.
#[test]
fn a_dump_without_card_still_reads_pages_0_to_3() {
    let (mut ev, d) = made(16, "", "00000000");
    assert_eq!(node(&mut ev, &d, &["bcc1"]).value.as_int(), Some(0x44));
    let bcc1 = named(&mut ev, &d, &[MEMORY, 0], &["bcc1"]);
    assert!(ev.valid_of(&d, &bcc1).unwrap().unwrap().ok);
    for name in ["tag", "user_memory", "rest"] {
        let p = named(&mut ev, &d, &[MEMORY, 0], &[name]);
        match ev.node(&d, &p) {
            Err(EvalError::Failed(why)) => assert!(why.contains("Card.Version"), "{name}: {why}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// The memory template reads bare memory, choosing the variant by size.
#[test]
fn the_memory_template_reads_bare_pages() {
    let mut memory = vec![0u8; 180];
    memory[..12].copy_from_slice(&[0x04, 0x11, 0x22, 0xBF, 0x33, 0x44, 0x55, 0x66, 0x44, 0x48, 0x00, 0x00]);
    memory[12..16].copy_from_slice(&[0xE1, 0x10, 0x12, 0x00]);
    memory[16..19].copy_from_slice(&[0x03, 0x00, 0xFE]);
    let mut ev = Evaluator::new(formats::template("rfid-mfu-memory").unwrap());
    let d = Document::new(MemSource(memory));
    reads_cleanly(&mut ev, &d, "bare NTAG213");
    let tag = ev.child_named(&d, &[], "tag").unwrap().unwrap();
    assert_eq!(enum_name(&ev.node(&d, &tag).unwrap()), "NTAG213");
    let lock = ev.child_named(&d, &[], "dynamic_lock").unwrap().unwrap();
    assert_eq!(ev.node(&d, &lock).unwrap().offset_bits / 8, 160);
    assert_eq!(ev.child_named(&d, &[], "card").unwrap(), None);
}

/// A record whose lengths run past its TLV, and a long-form TLV length,
/// still read.
#[test]
fn tlvs_and_records_cut_to_the_bytes_left() {
    // An NDEF TLV with a 3-byte length, 8, holding a URI record that claims
    // a 200-byte payload, in a 41-page NTAG212.
    let mut pages = vec!["03FF0008".to_string(), "D101C855".to_string(), "04616263".to_string(), "FE000000".to_string()];
    pages.resize(41 - 4, "00000000".into());
    let mut blocks = vec!["\"0\": \"041122BF\"".to_string(), "\"1\": \"33445566\"".into(), "\"2\": \"44480000\"".into(), "\"3\": \"E1101000\"".into()];
    blocks.extend(pages.iter().enumerate().map(|(i, p)| format!("\"{}\": \"{p}\"", i + 4)));
    let json = format!("{{\"FileType\": \"mfu\", \"Card\": {{\"Version\": \"0004040101000E03\", {COUNTERS}}}, \"blocks\": {{{}}}}}", blocks.join(", "));
    let (mut ev, d) = evaluate(json.into_bytes(), "long.json");
    reads_cleanly(&mut ev, &d, "long TLV");
    assert_eq!(node(&mut ev, &d, &["user_memory", "tlvs", "0", "long_length"]).value.as_int(), Some(8));
    let payload = ["user_memory", "tlvs", "0", "value", "0", "payload"];
    assert_eq!(place(&mut ev, &d, &payload).1, 4);
    let uri = node(&mut ev, &d, &[&payload[..], &["uri"]].concat());
    assert_eq!(uri.value, Value::Str("abc".into()));
    assert_eq!(enum_name(&node(&mut ev, &d, &["user_memory", "tlvs", "1", "type"])), "Terminator");
}


/// A 45-page NTAG213 with these pages from page 4 on, and zeroes after.
fn ntag213_with(user: &[&str]) -> (Evaluator, Document<MemSource>) {
    let mut pages = vec!["041122BF", "33445566", "44480000", "E1101200"];
    pages.extend_from_slice(user);
    pages.resize(45, "00000000");
    let blocks: Vec<String> = pages.iter().enumerate().map(|(i, p)| format!("\"{i}\": \"{p}\"")).collect();
    let json = format!("{{\"FileType\": \"mfu\", \"Card\": {{\"Version\": \"0004040201000F03\", {COUNTERS}}}, \"blocks\": {{{}}}}}", blocks.join(", "));
    evaluate(json.into_bytes(), "cut.json")
}

/// A record whose header runs past its TLV reads the bytes it has as
/// cut_header, and has no type, ID or payload: a TLV holding only the flags
/// byte, one whose IL flag is set with no room for the ID length, and a
/// long record (SR 0) with 2 of its 4 payload length bytes.
#[test]
fn a_record_header_cut_short_still_reads() {
    for (what, user, cut) in [
        ("flags only", &["0301D1FE"][..], 0),
        ("no room for the ID length", &["0302D900", "FE000000"][..], 1),
        ("no room for the payload length", &["0303C101", "00FE0000"][..], 2),
    ] {
        let (mut ev, d) = ntag213_with(user);
        reads_cleanly(&mut ev, &d, what);
        let record = |more: &'static str| vec!["user_memory", "tlvs", "0", "value", "0", more];
        let header = node(&mut ev, &d, &record("cut_header"));
        assert_eq!((header.absent, header.size_bits / 8), (cut == 0, cut), "{what}");
        for name in ["type_length", "payload_length", "type", "id", "payload"] {
            assert!(node(&mut ev, &d, &record(name)).absent, "{what}: {name}");
        }
        assert_eq!(enum_name(&node(&mut ev, &d, &["user_memory", "tlvs", "1", "type"])), "Terminator", "{what}");
    }
}

/// A text record: its language code and its text.
#[test]
fn a_text_record_reads_its_language_and_text() {
    let pages = ["041122BF", "33445566", "44480000", "E1101200", "030BD101", "07540265", "6E686921", "21FE0000"];
    let mut blocks: Vec<String> = pages.iter().enumerate().map(|(i, p)| format!("\"{i}\": \"{p}\"")).collect();
    blocks.extend((pages.len()..45).map(|i| format!("\"{i}\": \"00000000\"")));
    let json = format!("{{\"FileType\": \"mfu\", \"Card\": {{\"Version\": \"0004040201000F03\", {COUNTERS}}}, \"blocks\": {{{}}}}}", blocks.join(", "));
    let (mut ev, d) = evaluate(json.into_bytes(), "text.json");
    reads_cleanly(&mut ev, &d, "text record");
    let payload = ["user_memory", "tlvs", "0", "value", "0", "payload"];
    let at = |more: &'static str| [&payload[..], &[more]].concat();
    assert_eq!(node(&mut ev, &d, &at("language")).value, Value::Str("en".into()));
    assert_eq!(node(&mut ev, &d, &at("text")).value, Value::Str("hi!!".into()));
    assert_eq!(node(&mut ev, &d, &at("utf16")).value.as_int(), Some(0));
}

/// The holes in a dump's memory, as (offset, length) in bytes.
fn holes(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<(u64, u64)> {
    ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream").holes.iter().map(|h| (h.at, h.len)).collect()
}

/// Without page 3 there is no CC to say that user memory holds TLVs, so user
/// memory is plain bytes. It and the pages after it are placed and read.
#[test]
fn a_missing_cc_page_is_a_hole_and_the_rest_reads() {
    let (mut ev, d) = made_with(45, "0004040201000F03", "E1101200", &[3], "");
    assert_eq!(holes(&mut ev, &d), [(12, 4)]);
    reads_cleanly(&mut ev, &d, "page 3 missing");
    assert_eq!(place(&mut ev, &d, &["user_memory", "data"]), (16, 144));
    let p = named(&mut ev, &d, &[MEMORY, 0], &["page_3", "otp"]);
    match ev.node(&d, &p) {
        Err(EvalError::Failed(why)) => assert!(why.contains(HOLE), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(enum_name(&node(&mut ev, &d, &["tag"])), "NTAG213");
    assert_eq!(place(&mut ev, &d, &["dynamic_lock"]), (160, 4));
    assert_eq!(place(&mut ev, &d, &["pack"]), (176, 4));
}

/// By size alone, 20 pages are an Ultralight EV1 or an NTAG210, which a CC
/// in page 3 tells apart. Without page 3 the tag is named Ultralight EV1.
#[test]
fn a_missing_cc_page_names_the_ultralight_of_its_size() {
    let (mut with_cc, d) = made_with(20, "0000000000000000", "E1101200", &[], "");
    assert_eq!(enum_name(&node(&mut with_cc, &d, &["tag"])), "NTAG210");
    let (mut ev, d) = made_with(20, "0000000000000000", "E1101200", &[3], "");
    assert!(enum_name(&node(&mut ev, &d, &["tag"])).contains("Ultralight EV1"));
    reads_cleanly(&mut ev, &d, "page 3 missing");
}

/// A missing user page is a hole inside user memory, with and without
/// TLVs, and the configuration pages after it still read.
#[test]
fn a_missing_user_page_is_a_hole_inside_user_memory() {
    for cc in ["E1101200", "00000000"] {
        let (mut ev, d) = made_with(45, "0004040201000F03", cc, &[10], "");
        assert_eq!(holes(&mut ev, &d), [(40, 4)], "CC {cc}");
        reads_cleanly(&mut ev, &d, cc);
        assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 144), "CC {cc}");
        assert_eq!(node(&mut ev, &d, &["cfg0", "auth0"]).value.as_int(), Some(0), "CC {cc}");
    }
}

/// A block numbered far past any tag's last page makes a memory of 400 KB,
/// nearly all of it missing. It is no known variant, so after page 3 it is
/// all user memory, read without walking it a byte at a time.
#[test]
fn a_stray_block_number_reads_quickly() {
    for cc in ["E1101200", "00000000"] {
        let started = std::time::Instant::now();
        let (mut ev, d) = made_with(45, "0000000000000000", cc, &[], "\"100000\": \"01020304\"");
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 400_004, "CC {cc}");
        reads_cleanly_but(&mut ev, &d, cc, &["tag"]);
        assert_eq!(place(&mut ev, &d, &["user_memory"]), (16, 400_004 - 16), "CC {cc}");
        assert!(started.elapsed().as_secs() < 5, "CC {cc}: {:?}", started.elapsed());
    }
}

