//! Proxmark3 EM4x05 and EM4x69 dumps, read with the `proxmark-em4x05`
//! template.
//!
//! One real dump, from the sample collection under `rfid/`: an EM4305 set
//! up to send an EM4100 ID. Point `QUBERO_SAMPLES` at the collection, or keep
//! it beside the repository as `qubero-samples`; with neither, that test says
//! so and passes. The collection has no FDX-B or EM4469 dump, so the two in
//! `fixtures/rfid/em4x05/` are synthetic, written by `make.py` there. They
//! follow `docs/rfid-tag-layouts.md` sections 5, 7 and 8, except for the chip
//! type and capacitor in word 0, which follow the Proxmark3 client's bit
//! order (see the module doc of `formats/rfid/em4x05.rs`).

use std::path::Path;

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLE: &str = "kyber-s2-mace-windu.json";
const FDXB: &str = "synthetic-em4305-fdxb.json";
const EM4469: &str = "synthetic-em4469-em4100.json";

const JSON: usize = 0;
const MEMORY: usize = 1;

fn sample(name: &str) -> Option<Vec<u8>> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    Some(std::fs::read(dir?.join(name)).unwrap())
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rfid/em4x05").join(name)).unwrap()
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

/// The dump opened with the template it is recognised as, which has to be
/// `proxmark-em4x05`.
fn open(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    assert_eq!(sniffed(&bytes, name), Some("proxmark-em4x05"), "{name}");
    (Evaluator::new(formats::template("proxmark-em4x05").unwrap()), Document::new(MemSource(bytes)))
}

fn named(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], names: &[&str]) -> Vec<usize> {
    let mut p = path.to_vec();
    for name in names {
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
    }
    p
}

fn node(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> NodeInfo {
    let p = named(ev, d, &[MEMORY, 0], names);
    ev.node(d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
}

fn int(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> i128 {
    let n = node(ev, d, names);
    n.value.as_int().unwrap_or_else(|| panic!("{names:?} is {:?}", n.value))
}

fn enum_name(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> String {
    match node(ev, d, names).value {
        Value::Enum { name: Some(n), .. } => n,
        other => panic!("{names:?} is {other:?}"),
    }
}

fn absent(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> bool {
    node(ev, d, names).absent
}

/// Whether the constraint on the field holds.
fn holds(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> bool {
    let p = named(ev, d, &[MEMORY, 0], names);
    ev.valid_of(d, &p).unwrap().unwrap_or_else(|| panic!("{names:?} has no constraint")).ok
}

/// Every node under `path`, read, with every constraint asked. A node that
/// does not read, or a constraint that does not hold, is a failure.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], failures: &mut Vec<String>) {
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(e) => return failures.push(format!("{path:?} does not read: {e:?}")),
    };
    match ev.valid_of(d, path) {
        Ok(Some(v)) if !v.ok => failures.push(format!("{path:?} ({}) does not hold: {v:?}", n.name)),
        Err(e) => failures.push(format!("{path:?} ({}) cannot be checked: {e:?}", n.name)),
        _ => {}
    }
    for i in 0..n.child_count as usize {
        read_all(ev, d, &[path, &[i]].concat(), failures);
    }
}

/// The dump reads whole: 64 bytes of memory in 4-byte slots, no holes, and
/// nothing that fails or does not hold.
fn reads_cleanly(ev: &mut Evaluator, d: &Document<MemSource>, name: &str) {
    let facts = ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream");
    assert_eq!(facts.slot, Some(4), "{name}");
    assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{name}: {facts:?}");
    assert_eq!(ev.node(d, &[MEMORY, 0]).unwrap().size_bits, 64 * 8, "{name}");
    let mut failures = Vec::new();
    read_all(ev, d, &[], &mut failures);
    assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
}

/// The real dump: an EM4305 with the default customer code, set up as an
/// EM4100 at RF/64 with Manchester encoding, whose words 5 and 6 hold the ID
/// 0000000C07. Word 14 is the protection word in use and protects word 1.
#[test]
fn the_kyber_dump_is_an_em4305_sending_an_em4100_id() {
    let Some(bytes) = sample(SAMPLE) else { return };
    let (mut ev, d) = open(bytes, SAMPLE);
    reads_cleanly(&mut ev, &d, SAMPLE);
    let ev = &mut ev;
    assert_eq!(enum_name(ev, &d, &["tag"]), "EM4305");
    assert_eq!(int(ev, &d, &["chip", "chip_type"]), 9);
    assert_eq!(int(ev, &d, &["chip", "customer_code"]), 0x200);
    assert_eq!(enum_name(ev, &d, &["chip", "capacitor"]), "330 pF");
    assert_eq!(int(ev, &d, &["uid"]), 0x81A1_480D);
    assert_eq!(node(ev, &d, &["uid"]).offset_bits, 32);
    assert_eq!(int(ev, &d, &["password"]), 0);
    assert_eq!(enum_name(ev, &d, &["config", "data_rate"]), "RF/64");
    assert_eq!(enum_name(ev, &d, &["config", "encoder"]), "Manchester");
    assert_eq!(int(ev, &d, &["config", "last_word_read"]), 6);
    assert_eq!(int(ev, &d, &["config", "read_login"]), 0);
    assert_eq!(node(ev, &d, &["config", "data_rate"]).offset_bits, 4 * 32 + 26);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "id"]), 0xC07);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "customer_id"]), 0);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "card_number"]), 3079);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "row_parity_errors"]), 0);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "column_parity_errors"]), 0);
    assert!(absent(ev, &d, &["default_read", "fdx_b"]));
    assert_eq!(int(ev, &d, &["word_5"]), 0x0000_01FF);
    assert_eq!(int(ev, &d, &["word_9"]), 0x070D_0000);
    assert_eq!(int(ev, &d, &["protection_1", "active"]), 1);
    assert_eq!(int(ev, &d, &["protection_1", "write_protected"]), 0b10);
    assert_eq!(int(ev, &d, &["protection_2", "active"]), 0);
    assert_eq!(node(ev, &d, &["protection_2"]).offset_bits, 15 * 32);
    // The Card members are read as the words they repeat.
    let p = named(ev, &d, &[JSON], &["Card", "UID"]);
    assert_eq!(ev.node(&d, &[p, vec![0, 0]].concat()).unwrap().value.as_int(), Some(0x81A1_480D));
    let p = named(ev, &d, &[JSON], &["Card", "Config"]);
    let encoder = named(ev, &d, &[p, vec![0, 0]].concat(), &["encoder"]);
    assert_eq!(ev.node(&d, &encoder).unwrap().value.as_int(), Some(1));
}

/// An EM4305 set up as an FDX-B animal tag: Bi-phase at RF/32, default read
/// to word 8. Made by hand: country 999, national ID 123456789012, the
/// animal bit set.
#[test]
fn an_fdx_b_tag_reads_its_country_and_national_id() {
    let (mut ev, d) = open(fixture(FDXB), FDXB);
    reads_cleanly(&mut ev, &d, FDXB);
    let ev = &mut ev;
    assert_eq!(enum_name(ev, &d, &["tag"]), "EM4305");
    assert_eq!(enum_name(ev, &d, &["config", "encoder"]), "Bi-phase");
    assert_eq!(enum_name(ev, &d, &["config", "data_rate"]), "RF/32");
    assert!(absent(ev, &d, &["default_read", "em4100"]));
    assert_eq!(enum_name(ev, &d, &["default_read", "fdx_b", "country_code"]), "test tag");
    assert_eq!(int(ev, &d, &["default_read", "fdx_b", "country_code"]), 999);
    assert_eq!(int(ev, &d, &["default_read", "fdx_b", "national_id"]), 123_456_789_012);
    assert_eq!(int(ev, &d, &["default_read", "fdx_b", "animal"]), 1);
    assert_eq!(int(ev, &d, &["default_read", "fdx_b", "data_block"]), 0);
    assert_eq!(int(ev, &d, &["default_read", "fdx_b", "crc"]), 0xB70B);
    assert!(holds(ev, &d, &["default_read", "fdx_b", "crc"]));
    assert!(holds(ev, &d, &["default_read", "fdx_b", "header"]));
    assert_eq!(int(ev, &d, &["protection_1", "active"]), 1);
}

/// One bit of the national ID changed: the CRC no longer matches, and
/// nothing else is marked.
#[test]
fn a_changed_fdx_b_bit_breaks_the_crc() {
    let text = String::from_utf8(fixture(FDXB)).unwrap();
    let changed = text.replacen("\"5\": \"31A8A400\"", "\"5\": \"31A8AC00\"", 1);
    assert_ne!(text, changed, "the fixture's word 5 changed");
    let (mut ev, d) = open(changed.into_bytes(), FDXB);
    assert!(!holds(&mut ev, &d, &["default_read", "fdx_b", "crc"]));
    assert!(holds(&mut ev, &d, &["default_read", "fdx_b", "header"]));
    assert!(holds(&mut ev, &d, &["default_read", "fdx_b", "control_bit_errors"]));
}

/// An EM4469 sending the EM4100 ID 1A2B3C4D5E, with words 0 and 1 locked
/// in its protection word, word 3. Made by hand.
#[test]
fn an_em4469_has_its_protection_word_at_word_3() {
    let (mut ev, d) = open(fixture(EM4469), EM4469);
    reads_cleanly(&mut ev, &d, EM4469);
    let ev = &mut ev;
    assert_eq!(enum_name(ev, &d, &["tag"]), "EM4469");
    assert_eq!(int(ev, &d, &["protection", "word_0_lock"]), 1);
    assert_eq!(int(ev, &d, &["protection", "word_1_lock"]), 1);
    assert_eq!(int(ev, &d, &["protection", "word_2_lock"]), 0);
    assert_eq!(node(ev, &d, &["protection", "word_0_lock"]).offset_bits, 3 * 32 + 30);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "id"]), 0x1A_2B3C_4D5E);
    assert_eq!(int(ev, &d, &["default_read", "em4100", "customer_id"]), 0x1A);
    assert_eq!(node(ev, &d, &["word_15"]).offset_bits, 15 * 32);
    let p = named(ev, &d, &[MEMORY, 0], &[]);
    assert_eq!(ev.child_named(&d, &p, "protection_1").unwrap(), None);
}

/// In a dump the FileType chooses the layout, whatever chip type word 0
/// holds: here one the template does not name. `tag` is marked, since the
/// chip type is not one of the FileType's chips.
#[test]
fn an_unnamed_chip_type_follows_the_file_type() {
    let text = String::from_utf8(fixture(EM4469)).unwrap().replacen("\"0\": \"00040048\"", "\"0\": \"00040040\"", 1);
    let (mut ev, d) = open(text.into_bytes(), EM4469);
    assert_eq!(int(&mut ev, &d, &["tag"]), 0);
    assert!(!holds(&mut ev, &d, &["tag"]));
    assert_eq!(int(&mut ev, &d, &["protection", "word_1_lock"]), 1);
}

/// An EM4305's word 0 in a dump whose FileType is EM4469/EM4569: the layout
/// follows the FileType, and `tag` is marked as not matching it.
#[test]
fn a_chip_type_from_the_other_family_is_marked() {
    let text = String::from_utf8(fixture(EM4469)).unwrap().replacen("\"0\": \"00040048\"", "\"0\": \"00040072\"", 1);
    let (mut ev, d) = open(text.into_bytes(), EM4469);
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "EM4305");
    let p = named(&mut ev, &d, &[MEMORY, 0], &["tag"]);
    let v = ev.valid_of(&d, &p).unwrap().unwrap();
    assert!(!v.ok);
    assert!(v.text.contains("Chip type in word 0 does not match FileType EM4469/EM4569"), "{}", v.text);
    assert_eq!(int(&mut ev, &d, &["protection", "word_1_lock"]), 1);
}

/// A dump with fewer than 16 words keeps the layout, with the words it
/// leaves out as holes. A short last word is a hole too.
#[test]
fn a_short_dump_keeps_the_layout() {
    let dump = r#"{"Created":"proxmark3","FileType":"EM4205/EM4305","blocks":{"0":"00040072","1":"81A1480D","2":"0000"}}"#;
    let (mut ev, d) = open(dump.as_bytes().to_vec(), "short.json");
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 64 * 8);
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
    assert_eq!(facts.holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(10, 54)]);
    assert_eq!(enum_name(&mut ev, &d, &["tag"]), "EM4305");
    assert_eq!(int(&mut ev, &d, &["uid"]), 0x81A1_480D);
    let p = named(&mut ev, &d, &[MEMORY, 0], &["password"]);
    assert!(ev.node(&d, &p).is_err());
}

/// The kyber dump without its last word: only word 15 is a hole, and the
/// rest of the memory reads with its full layout.
#[test]
fn a_dump_missing_its_last_word_keeps_the_layout() {
    let Some(bytes) = sample(SAMPLE) else { return };
    let text = String::from_utf8(bytes).unwrap();
    let start = text.find("\"15\": ").unwrap();
    let end = start + text[start..].find('\n').unwrap() + 1;
    let mut dump = text.clone();
    dump.replace_range(start..end, "");
    // The line before now ends in a comma, which JSON does not allow.
    let comma = dump[..start].rfind(',').unwrap();
    dump.replace_range(comma..comma + 1, "");
    let (mut ev, d) = open(dump.into_bytes(), SAMPLE);
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
    assert_eq!(facts.holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(60, 4)]);
    assert_eq!(enum_name(&mut ev, &d, &["config", "encoder"]), "Manchester");
    assert_eq!(int(&mut ev, &d, &["default_read", "em4100", "id"]), 0xC07);
    assert_eq!(int(&mut ev, &d, &["protection_1", "active"]), 1);
    let p = named(&mut ev, &d, &[MEMORY, 0], &["protection_2"]);
    assert!(ev.node(&d, &p).is_err() || ev.node(&d, &[p, vec![0]].concat()).is_err());
}

/// The EM4469 fixture with invert data (co25) set: the chip sends its bits
/// inverted, so the EM4100 ID is not decoded.
#[test]
fn inverted_data_is_not_decoded() {
    let text = String::from_utf8(fixture(EM4469)).unwrap();
    let config = text.find("\"4\": \"").map(|i| text[i + 6..i + 14].to_string()).unwrap();
    let inverted = format!("{:08X}", u32::from_str_radix(&config, 16).unwrap() | 1 << 25);
    let text = text.replacen(&format!("\"4\": \"{config}\""), &format!("\"4\": \"{inverted}\""), 1);
    let (mut ev, d) = open(text.into_bytes(), EM4469);
    assert_eq!(int(&mut ev, &d, &["config", "invert_data"]), 1);
    assert!(absent(&mut ev, &d, &["default_read", "em4100"]));
}

/// A Card member of the wrong size is marked with the member's name.
#[test]
fn a_wrong_size_card_member_names_the_member() {
    let text = String::from_utf8(fixture(FDXB)).unwrap();
    let config = text.find("\"Config\": \"").map(|i| text[i + 11..i + 19].to_string()).unwrap();
    let text = text.replacen(&format!("\"Config\": \"{config}\""), &format!("\"Config\": \"{}\"", &config[..6]), 1);
    let (mut ev, d) = open(text.into_bytes(), FDXB);
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[JSON], &mut failures);
    assert!(failures.iter().any(|f| f.contains("Config should be 4 bytes (8 hex digits)")), "{}", failures.join("\n"));
}

/// The memory template reads the 64 bytes of a dump's memory on their own,
/// the same way.
#[test]
fn the_memory_template_reads_bare_words() {
    let mut bytes = Vec::new();
    for word in ["00040072", "12345678", "00000000", "00000000", "0002008F", "31A8A400", "F9EE6FB3", "785E0201", "8040201B"] {
        bytes.extend((0..4).map(|i| u8::from_str_radix(&word[i * 2..i * 2 + 2], 16).unwrap()));
    }
    bytes.resize(64, 0);
    let mut ev = Evaluator::new(formats::template("rfid-em4x05-memory").unwrap());
    let d = Document::new(MemSource(bytes));
    let p = ev.child_named(&d, &[], "default_read").unwrap().unwrap();
    let p = ev.child_named(&d, &p, "fdx_b").unwrap().unwrap();
    let id = ev.child_named(&d, &p, "national_id").unwrap().unwrap();
    assert_eq!(ev.node(&d, &id).unwrap().value.as_int(), Some(123_456_789_012));
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[], &mut failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The FDX-B fixture with one block left out of the file. The memory still
/// reads, every other word reads, and only the fields over the missing word
/// fail, saying it is missing. Word 4 decides what the default read sends,
/// so without it `default_read` cannot be read.
#[test]
fn a_missing_word_fails_only_the_fields_over_it() {
    for (gone, readable, missing) in [("0", "uid", "chip"), ("4", "word_5", "default_read"), ("5", "word_6", "word_5")] {
        let text = String::from_utf8(fixture(FDXB)).unwrap();
        let start = text.find(&format!("\"{gone}\": ")).unwrap();
        let end = start + text[start..].find('\n').unwrap() + 1;
        let mut dump = text.clone();
        dump.replace_range(start..end, "");
        let (mut ev, d) = open(dump.into_bytes(), FDXB);
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
        let at: u64 = gone.parse::<u64>().unwrap() * 4;
        assert_eq!(facts.holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(at, 4)], "without {gone}");
        let mut failures = Vec::new();
        read_all(&mut ev, &d, &[], &mut failures);
        assert!(!failures.is_empty(), "without {gone}");
        assert!(failures.iter().all(|f| f.contains("missing from the file")), "without {gone}:\n{}", failures.join("\n"));
        let r = named(&mut ev, &d, &[MEMORY, 0], &[readable]);
        ev.node(&d, &r).unwrap_or_else(|e| panic!("without {gone}, {readable}: {e:?}"));
        let p = named(&mut ev, &d, &[MEMORY, 0], &[missing]);
        let fails = |ev: &mut Evaluator, p: &[usize]| -> bool {
            match ev.node(&d, p) {
                Err(_) => true,
                Ok(n) => (0..n.child_count as usize).any(|i| ev.node(&d, &[p, &[i]].concat()).is_err()),
            }
        };
        assert!(fails(&mut ev, &p), "without {gone}, {missing} reads");
    }
}
