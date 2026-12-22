//! Proxmark3 FM11RF08S nonce captures, read with the `proxmark-fm11rf08s`
//! template.
//!
//! The one real capture, with data, lives in the sample collection under
//! `rfid/`. Point `QUBERO_SAMPLES` at it, or keep it beside the repository
//! as `qubero-samples`; with neither, the tests that need it say so and
//! pass. The captures without data are synthetic, in
//! `tests/fixtures/rfid/fm11rf08s/`.

use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLE: &str = "bambu-hf-mf-3A6C98F4-nonces_with_data.json";
const TEMPLATE: &str = "proxmark-fm11rf08s";

const JSON: usize = 0;
const MEMORY: usize = 1;

/// The real capture, or `None` when no samples folder has it, so a
/// collection older than the sample is reported as missing it.
fn sample() -> Option<Vec<u8>> {
    let Some(path) = sample_path() else {
        eprintln!("{} (looked for rfid/{SAMPLE})", qubero_samples::missing());
        return None;
    };
    Some(std::fs::read(path).unwrap())
}

fn sample_path() -> Option<PathBuf> {
    qubero_samples::roots().into_iter().map(|r| r.join("rfid").join(SAMPLE)).find(|p| p.is_file())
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

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rfid/fm11rf08s").join(name)).unwrap()
}

/// The bytes opened with the template they are recognised as, which has to
/// be this family's.
fn open(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, name), Some(TEMPLATE), "{name}");
    (Evaluator::new(formats::template(TEMPLATE).unwrap()), Document::new(MemSource(bytes)))
}

/// The node a path of names reaches: field names, and in the JSON member
/// keys, so `"32"` is the member keyed 32, not the 33rd. Only the sectors of
/// the memory are a list, and a number steps to that element of it.
fn named(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], names: &[&str]) -> Vec<usize> {
    let mut p = path.to_vec();
    for name in names {
        if let (Ok(i), Some(&MEMORY)) = (name.parse::<usize>(), p.first()) {
            p.push(i);
            continue;
        }
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
    }
    p
}

/// Every node under `path` read and every constraint asked; what does not
/// read or does not hold is listed.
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

/// The value under a member read as hex: the member's reading, then the
/// value the switch on its size chose.
fn hex_value(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Value {
    let p = named(ev, d, &[JSON], names);
    ev.node(d, &[p, vec![0, 0]].concat()).unwrap_or_else(|e| panic!("{names:?}: {e:?}")).value
}

fn digits(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<i128> {
    let p = named(ev, d, &[JSON], names);
    let p = [p, vec![0, 0]].concat();
    (0..4).map(|i| ev.node(d, &[p.clone(), vec![i]].concat()).unwrap().value.as_int().unwrap()).collect()
}

/// The capture with data: every node reads, no constraint fails, and the
/// memory is a whole MIFARE Classic 1K with no holes.
#[test]
fn the_capture_with_data_reads_whole() {
    let Some(bytes) = sample() else { return };
    let (mut ev, d) = open(bytes, SAMPLE);
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[], &mut failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().expect("a joined stream");
    assert_eq!(facts.slot, Some(16));
    assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{facts:?}");
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 1024);
    let sectors = named(&mut ev, &d, &[MEMORY, 0], &["sectors"]);
    assert_eq!(ev.node(&d, &sectors).unwrap().child_count, 16);
    let tag = named(&mut ev, &d, &[MEMORY, 0], &["tag"]);
    match ev.node(&d, &tag).unwrap().value {
        Value::Enum { name: Some(n), .. } => assert_eq!(n, "MIFARE Classic 1K"),
        other => panic!("tag is {other:?}"),
    }
    // The memory is the blocks of the file, each at its number times 16.
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().expect("1 KiB is under the cap");
    let memory = ev.space(id).unwrap().held().expect("held whole").to_vec();
    assert_eq!(memory, blocks_by_key(&std::fs::read(sample_path().unwrap()).unwrap()));
    assert_eq!(&memory[..4], &[0x3A, 0x6C, 0x98, 0xF4]);
    // Block 0 has a 4-byte UID, and its BCC holds.
    let uid = named(&mut ev, &d, &[MEMORY, 0], &["sectors", "0", "manufacturer", "uid"]);
    let uid = ev.node(&d, &uid).unwrap();
    assert_eq!(uid.size_bits, 32);
    assert_eq!(ev.node(&d, &[]).unwrap().open_anywhere, vec![MEMORY]);
}

/// The nonces read as the numbers their digits spell, sector 32 included,
/// and the parity error digits as four values of 0 or 1.
#[test]
fn the_nonces_read_as_numbers() {
    let Some(bytes) = sample() else { return };
    let (mut ev, d) = open(bytes, SAMPLE);
    let raw = |v: Value| match v {
        Value::Enum { raw, hex: true, .. } => raw,
        other => panic!("{other:?}"),
    };
    assert_eq!(raw(hex_value(&mut ev, &d, &["nt", "0", "a"])), 0xDC253E99);
    assert_eq!(raw(hex_value(&mut ev, &d, &["nt", "15", "b"])), 0x0DC00FB6);
    assert_eq!(raw(hex_value(&mut ev, &d, &["nt", "32", "a"])), 0x07C4A69B);
    assert_eq!(raw(hex_value(&mut ev, &d, &["nt_enc", "32", "b"])), 0x4972A91E);
    assert_eq!(digits(&mut ev, &d, &["par_err", "32", "a"]), [1, 1, 1, 0]);
    assert_eq!(digits(&mut ev, &d, &["par_err", "32", "b"]), [0, 0, 1, 1]);
    // Sector 32 is named for what it is; the others are sectors.
    let type_of = |ev: &mut Evaluator, names: &[&str]| {
        let p = named(ev, &d, &[JSON], names);
        ev.node(&d, &p).unwrap().type_name
    };
    assert_eq!(type_of(&mut ev, &["nt", "32"]), "advanced verification sector");
    assert_eq!(type_of(&mut ev, &["nt_enc", "7"]), "sector");
    assert_eq!(type_of(&mut ev, &["par_err", "0", "a"]), "par_err");
    // Every map has the 16 sectors of a 1K card and sector 32.
    for map in ["nt", "nt_enc", "par_err"] {
        let p = named(&mut ev, &d, &[JSON], &[map]);
        assert_eq!(ev.node(&d, &p).unwrap().child_count, 17, "{map}");
    }
}

/// A capture without data reads, and its memory is absent, so the memory
/// is not offered.
#[test]
fn a_capture_without_data_has_no_memory() {
    let (mut ev, d) = open(fixture("synthetic-nonces.json"), "synthetic-nonces.json");
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[], &mut failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(ev.node(&d, &[MEMORY]).unwrap().absent);
    assert_eq!(digits(&mut ev, &d, &["par_err", "5", "a"]), [1, 0, 1, 0]);
    // Each parity digit is named for the byte of nt_enc it checks.
    let p = [named(&mut ev, &d, &[JSON], &["par_err", "5", "a"]), vec![0, 0]].concat();
    let names: Vec<String> = (0..4).map(|i| ev.node(&d, &[p.clone(), vec![i]].concat()).unwrap().name).collect();
    assert_eq!(names, ["nt_enc_byte_0", "nt_enc_byte_1", "nt_enc_byte_2", "nt_enc_byte_3"]);
    match hex_value(&mut ev, &d, &["nt", "2", "a"]) {
        Value::Enum { raw, .. } => assert_eq!(raw, 0x01020504),
        other => panic!("{other:?}"),
    }
}

/// A nonce or a parity error string of the wrong length, and a digit other
/// than 0 or 1, are marked where they are, and nothing else fails.
#[test]
fn wrong_values_are_marked() {
    let (mut ev, d) = open(fixture("synthetic-nonces-faults.json"), "synthetic-nonces-faults.json");
    let mut failures = Vec::new();
    read_all(&mut ev, &d, &[], &mut failures);
    // Each fault is reported on a node under the member that holds it.
    for (names, what) in [
        (&["nt", "1", "a"][..], "nt should be 4 bytes (8 hex digits)"),
        (&["par_err", "3", "a"][..], "par_err should be 2 bytes (4 hex digits)"),
        (&["par_err", "2", "b"][..], "Parity error digit should be 0 or 1"),
    ] {
        let p = format!("{:?}", named(&mut ev, &d, &[JSON], names));
        let under = p.trim_end_matches(']');
        assert!(failures.iter().any(|f| f.strip_prefix(under).is_some_and(|r| r.starts_with([',', ']'])) && f.contains(what)), "{names:?}: expected {what:?} among\n{}", failures.join("\n"));
    }
    assert_eq!(failures.len(), 3, "{}", failures.join("\n"));
    assert!(failures.iter().all(|f| !f.contains("does not read")), "{}", failures.join("\n"));
}
