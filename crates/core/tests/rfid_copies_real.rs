//! Which bytes of a tag's memory a Proxmark3 dump repeats in its JSON, and
//! whether the two agree, for every public dump in the collection.
//!
//! The files live in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, the tests say so and pass.

use std::collections::BTreeMap;
use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{CopyState, Evaluator};
use qubero_core::formats;
use qubero_core::source::MemSource;

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

/// The dumps that repeat anything, with how many fields of the memory are the
/// same as a JSON member. A dump not listed repeats nothing: it has no `Card`
/// or `SectorKeys`, or its memory has none of what `Card` says.
///
/// A MIFARE Classic dump has 3 in block 0 and 4 in each sector's trailer, the
/// access bits and the user byte both being in `AccessConditions`. A MIFARE
/// Ultralight UID is in two pieces.
const SAME: &[(&str, usize)] = &[
    ("bambu-F41ABACF-dump.json", 3 + 4 * 16),
    ("bambu-hf-mf-D40F8BD4-dump.json", 3 + 4 * 16),
    ("f02pm3-4821B89C.json", 3 + 4 * 16),
    ("f02pm3-hf-mf-4821B89C-dump.json", 3 + 4 * 16),
    ("hf-iclass-dump.json", 6),
    ("hf-iclass-se-weird.json", 6),
    ("hf-mfu-04ECA16A7B1390-dump.json", 2),
    ("hotel-hf-mf-537366DA-dump.json", 3 + 4 * 16),
    ("hotel-hf-mf-93DB59CA-dump.json", 3 + 4 * 16),
    ("jantek-lf-t55xx-FF806049-4A602806-FF942050-06F29460-dump.json", 1),
    ("kyber-s2-mace-windu.json", 4),
    ("metro-taichung-hf-mfu-048BF7EA186A80-dump-24h-commented.json", 2),
    ("metro-taipei-hf-mfu-0457C5EAB42A80-dump.json", 2),
    ("niimbot-t15-30-210.json", 2),
    ("ntag216-empty.json", 2),
    ("offzone-badge-hf-mfu-044A2F92161E90-dump.json", 2),
    ("s20-empty.json", 2 + 4 * 5),
    ("synthetic-mfc-v2-1k-uid4.json", 3 + 4 * 16),
    ("synthetic-mfc-v3-1k-uid4.json", 3 + 4 * 16),
    ("synthetic-mfcard-1k-uid4.json", 3 + 4 * 16),
    ("synthetic-mfcard-1k-uid7.json", 3 + 4 * 16),
    ("synthetic-mfcard-2k-uid4.json", 3 + 4 * 32),
    ("synthetic-mfcard-4k-uid4.json", 3 + 4 * 40),
    ("synthetic-mfcard-mini-uid4.json", 3 + 4 * 5),
];

/// The one public dump where the two differ, and they differ as they often do:
/// block 0 has 89 for the SAK, and `Card` has 09.
const USUAL: (&str, &str) = ("s20-empty.json", "Card.SAK");

fn is_json(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e == "json")
}

/// Every copy in a dump, found the way the inspector finds them: the index of
/// the JSON's copies, by the member each is of.
fn tally(bytes: Vec<u8>, name: &str) -> Option<BTreeMap<String, Vec<CopyState>>> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    let template = formats::sniff_named(head, bytes.len() as u64, name)?;
    let mut ev = Evaluator::new(formats::template(template)?);
    let d = Document::new(MemSource(bytes));
    let mut out: BTreeMap<String, Vec<CopyState>> = BTreeMap::new();
    let mut todo = vec![vec![1]];
    while let Some(at) = todo.pop() {
        let Ok(n) = ev.node(&d, &at) else { continue };
        for c in ev.copies(&d, &at).unwrap() {
            out.entry(c.name.clone()).or_default().push(c.state.clone());
            let said = n.copy_differs.is_some();
            assert_eq!(said, c.state == CopyState::Differs, "{name} {}", n.name);
            // The JSON member leads back to the field.
            let back = ev.copies(&d, &c.path).unwrap();
            assert!(back.iter().any(|b| b.path == at && b.state == c.state), "{name}: {} does not lead back to {}", c.name, n.name);
        }
        if n.composite {
            todo.extend((0..n.child_count.min(64) as usize).map(|i| [at.as_slice(), &[i]].concat()));
        }
    }
    Some(out)
}

#[test]
fn the_public_dumps_repeat_what_their_memory_has() {
    let Some(dir) = rfid_dir() else { return };
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| is_json(p)).collect();
    names.sort();
    for p in names {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let Some(found) = tally(std::fs::read(&p).unwrap(), &name) else { continue };
        let of = |state: &CopyState| found.values().flatten().filter(|s| *s == state).count();
        let same = SAME.iter().find(|(n, _)| *n == name).map_or(0, |(_, n)| *n);
        let usual: Vec<_> = found.iter().filter(|(_, s)| s.iter().any(|s| matches!(s, CopyState::DiffersAsUsual(_)))).map(|(l, _)| l.as_str()).collect();
        let expected: &[&str] = if name == USUAL.0 { &[USUAL.1] } else { &[] };
        assert_eq!(of(&CopyState::Same), same, "{name}: {found:?}");
        assert_eq!(of(&CopyState::Differs), 0, "{name}: {found:?}");
        assert_eq!(usual, expected, "{name}");
        assert_eq!(found.values().flatten().count(), same + expected.len(), "{name}: nothing is left uncompared: {found:?}");
    }
}
