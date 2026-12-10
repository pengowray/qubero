//! Every Proxmark3 dump in the sample collection is recognised as its family's
//! template and reads, and JSON files from other programs stay plain JSON.
//!
//! The family a file belongs to comes from its `FileType` and the table in
//! `formats::rfid`, so this test does not change when a family's stub is
//! replaced by its own template. What each family reads is checked in that
//! family's own test, `rfid_<family>_real.rs`.
//!
//! The files live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each test says so and passes.

use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator};
use qubero_core::formats::{self, rfid};
use qubero_core::json;
use qubero_core::source::MemSource;

/// Samples that are not read here, with why. One that is no longer in the
/// collection fails the test, so this list cannot go stale.
const LEFT_OUT: &[(&str, &str)] = &[
    // `//` comments after its values, which is not JSON. Listed in
    // `KNOWN_FAILURES` in `samples_real` until a lenient parse reads it
    // (docs/DESIGN-rfid-dumps.md, section C).
    ("metro-taichung-hf-mfu-048BF7EA186A80-dump-24h-commented.json", "has comments"),
];

fn samples_root() -> Option<PathBuf> {
    let root = qubero_samples::roots().into_iter().find(|r| r.join("rfid").is_dir());
    if root.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    root
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

/// The `FileType` of a dump, read with the JSON parser rather than with the
/// recogniser under test.
fn file_type(bytes: &[u8]) -> String {
    let val = json::parse(bytes).expect("a dump is JSON");
    let json::Kind::Object(members) = val.kind else { panic!("a dump is a JSON object") };
    match members.into_iter().find(|(k, _)| k == "FileType").map(|(_, v)| v.kind) {
        Some(json::Kind::Text(s)) => s,
        other => panic!("FileType is {other:?}"),
    }
}

/// The template a dump of this FileType should be read with: its family's,
/// or the generic one for a FileType the table does not know.
fn expected_template(file_type: &str) -> &'static str {
    rfid::kind_of(file_type).map_or(rfid::Family::Generic, |k| k.family).template_name()
}

/// Every node under `path`, read, and every constraint on it asked. A node
/// that does not read, or a constraint that does not hold, is a failure
/// unless the node lies in a hole of the memory, which says why when read:
/// `holes` holds those reasons.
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
fn every_dump_is_recognised_as_its_family_and_reads() {
    let Some(root) = samples_root() else { return };
    let mut names: Vec<String> = std::fs::read_dir(root.join("rfid")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for (left, _) in LEFT_OUT {
        assert!(names.iter().any(|n| n == left), "{left} is listed in LEFT_OUT but not in the collection");
    }
    let mut failures = Vec::new();
    let mut read = 0;
    for name in names.iter().filter(|n| n.ends_with(".json") && !LEFT_OUT.iter().any(|(l, _)| l == n)) {
        let bytes = std::fs::read(root.join("rfid").join(name)).unwrap();
        let want = expected_template(&file_type(&bytes));
        let got = sniffed(&bytes, name);
        if got != Some(want) {
            failures.push(format!("{name}: recognised as {got:?}, not {want}"));
            continue;
        }
        let mut ev = Evaluator::new(formats::template(want).unwrap());
        let d = Document::new(MemSource(bytes));
        let mut holes = Vec::new();
        let mut said = "no memory".to_string();
        if let Some(memory) = ev.child_named(&d, &[], "memory").unwrap() {
            if let Some(facts) = ev.joined_facts(&d, &memory).unwrap() {
                holes = facts.holes.iter().map(|h| h.why.clone()).collect();
                let bytes = ev.node(&d, &[memory, vec![0]].concat()).map_or(0, |n| n.size_bits / 8);
                let gaps: Vec<_> = facts.holes.iter().map(|h| format!("0x{:x}+0x{:x}", h.at, h.len)).collect();
                said = format!("memory {bytes} bytes, slot {:?}, holes {gaps:?}, notes {}", facts.slot, facts.notes.len());
            }
        }
        eprintln!("{name} as {want}: {said}");
        let before = failures.len();
        read_all(&mut ev, &d, &[], &holes, &mut failures);
        for f in &mut failures[before..] {
            *f = format!("{name} as {want}: {f}");
        }
        read += 1;
    }
    eprintln!("{read} dumps read");
    assert!(read > 0);
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
}

fn json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            json_files(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            out.push(p);
        }
    }
}

/// JSON from other programs is not taken for a dump, wherever it is in the
/// collection outside `rfid/`.
#[test]
fn other_json_in_the_collection_is_not_a_dump() {
    let Some(root) = samples_root() else { return };
    let mut files = Vec::new();
    json_files(&root, &mut files);
    let others: Vec<_> = files.iter().filter(|p| !p.starts_with(root.join("rfid"))).collect();
    assert!(!others.is_empty());
    for p in others {
        let bytes = std::fs::read(p).unwrap();
        let got = sniffed(&bytes, &p.to_string_lossy());
        assert!(!got.is_some_and(|g| g.starts_with("proxmark") || g.starts_with("rfid-")), "{} recognised as {got:?}", p.display());
    }
    // The ones made for JSON readers are still JSON.
    for name in ["jsontestsuite-duplicated-key-and-value.json", "jsontestsuite-escaped-null-in-key.json", "jsontestsuite-unicode-escapes.json"] {
        let bytes = std::fs::read(root.join("json").join(name)).unwrap();
        assert_eq!(sniffed(&bytes, name), Some("json"), "{name}");
    }
}
