//! Proxmark3 Fudan dumps, read with the `proxmark-fudan` template.
//!
//! Every dump here is synthetic: made in the test, with made-up IDs and data,
//! from the layout in the module doc of `formats/rfid/fudan.rs`. No tag was
//! read to make them, and the sample collection has no Fudan dump.

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const DUMP: &str = "proxmark-fudan";
const MEMORY: &str = "rfid-fudan-memory";

/// A dump, or a tag's bare memory, open in the template `template`.
struct Open {
    ev: Evaluator,
    d: Document<MemSource>,
    /// The path to the memory's layout.
    root: Vec<usize>,
}

/// The JSON opened with the template it is recognised as, which has to be
/// this family's.
fn dump(json: &str) -> Open {
    let bytes = json.as_bytes().to_vec();
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, "made.json"), Some(DUMP));
    Open { ev: Evaluator::new(formats::template(DUMP).unwrap()), d: Document::new(MemSource(bytes)), root: vec![1, 0] }
}

/// The bytes opened with the family's template for a memory on its own.
fn bare(bytes: &[u8]) -> Open {
    Open { ev: Evaluator::new(formats::template(MEMORY).unwrap()), d: Document::new(MemSource(bytes.to_vec())), root: vec![] }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

impl Open {
    /// The path a list of names reaches from the memory's layout. A number
    /// steps to that element of a list.
    fn path(&mut self, names: &[&str]) -> Vec<usize> {
        let mut p = self.root.clone();
        for name in names {
            match name.parse::<usize>() {
                Ok(i) => p.push(i),
                Err(_) => p = self.ev.child_named(&self.d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}")),
            }
        }
        p
    }

    fn node(&mut self, names: &[&str]) -> NodeInfo {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
    }

    /// The name an enum gives its value.
    fn word(&mut self, names: &[&str]) -> String {
        match self.node(names).value {
            Value::Enum { name: Some(n), .. } => n,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    fn bytes(&mut self, names: &[&str]) -> Vec<u8> {
        match self.node(names).value {
            Value::Bytes { preview, .. } => preview,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    /// Where a field is in the memory, and how long, in bytes. A field with
    /// bytes missing from the dump has both too.
    fn at(&mut self, names: &[&str]) -> (u64, u64) {
        let p = self.path(names);
        let n = self.ev.row(&self.d, &p).unwrap();
        (n.offset_bits / 8, n.size_bits / 8)
    }

    fn there(&mut self, names: &[&str]) -> bool {
        !self.node(names).absent
    }

    fn count(&mut self, names: &[&str]) -> u64 {
        self.node(names).child_count
    }

    /// Whether the field's bytes are missing from the dump.
    fn unread(&mut self, names: &[&str]) -> bool {
        let p = self.path(names);
        matches!(self.ev.node(&self.d, &p), Err(EvalError::Failed(_)))
    }

    /// The names of the fields marked as wrong values, in the whole file. Every
    /// node is read on the way. One that does not read is a failure, unless
    /// `holes` says that the dump has bytes missing.
    fn marked(&mut self, holes: bool) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(vec![], holes, &mut out);
        out
    }

    fn walk(&mut self, path: Vec<usize>, holes: bool, out: &mut Vec<String>) {
        let n = match self.ev.node(&self.d, &path) {
            Ok(n) => n,
            Err(_) if holes => return,
            Err(e) => panic!("{path:?} does not read: {e:?}"),
        };
        match self.ev.valid_of(&self.d, &path) {
            Ok(Some(v)) if !v.ok => out.push(n.name.to_string()),
            Err(e) if !holes => panic!("{path:?} ({}) cannot be checked: {e:?}", n.name),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            self.walk([path.as_slice(), &[i]].concat(), holes, out);
        }
    }

    /// Every node reads, and nothing is marked as a wrong value.
    fn is_clean(&mut self) {
        assert_eq!(self.marked(false), Vec::<String>::new());
        assert_eq!(self.ev.node(&self.d, &[]).unwrap().problems_within, (0, 0));
    }
}

/// A dump's `blocks`: `memory` in pieces of `size` bytes keyed by number,
/// without the blocks in `missing`.
fn blocks(memory: &[u8], size: usize, missing: &[usize]) -> String {
    let all = memory.chunks(size).enumerate().filter(|(n, _)| !missing.contains(n));
    all.map(|(n, b)| format!("\"{n}\": \"{}\"", hex(b))).collect::<Vec<_>>().join(", ")
}

// ---------------------------------------------------------------------------
// Made-up tags

/// `n` blocks, block `b` holding its number 4 times.
fn memory(n: u8) -> Vec<u8> {
    (0..n).flat_map(|b| [b; 4]).collect()
}

fn fudan(card: &str, memory: &[u8], missing: &[usize]) -> String {
    format!(r#"{{"Created": "proxmark3", "FileType": "fudan", "Card": {{{card}}}, "blocks": {{{}}}}}"#, blocks(memory, 4, missing))
}

const CARD: &str = r#""UID": "01020304", "ATQA": "0300", "SAK": "0A""#;

/// The sizes `hf fudan dump` reads: 8 blocks, or 64 from an FM11RF008M.
#[test]
fn the_sizes_the_client_reads() {
    for (n, chip) in [(8, "FM11RF005M, FM11RF005SH or FM11RF08SH"), (64, "FM11RF008M")] {
        for mut o in [dump(&fudan(CARD, &memory(n), &[])), bare(&memory(n))] {
            o.is_clean();
            assert_eq!(o.word(&["chip"]), chip);
            assert_eq!(o.count(&["blocks"]), u64::from(n));
            assert_eq!(o.at(&["blocks", "3"]), (12, 4));
            assert_eq!(o.bytes(&["blocks", "3"]), [3; 4]);
            assert!(!o.there(&["fm11rf005m"]) && !o.there(&["rest"]));
        }
    }
}

/// By hand from Table 5-2 of the specification: block 0 is the CID in bytes 0
/// and 1 and the MID in bytes 2 and 3, and block 1, bytes 4 to 7, is the serial
/// number. Table 5-1 splits the rest at block 8, byte 32.
#[test]
fn a_whole_fm11rf005m() {
    let mut m = memory(16);
    m[..8].copy_from_slice(&[0xC1, 0xC2, 0x31, 0x32, 1, 2, 3, 4]);
    for mut o in [dump(&fudan(CARD, &m, &[])), bare(&m)] {
        o.is_clean();
        assert_eq!(o.word(&["chip"]), "FM11RF005M");
        assert_eq!(o.bytes(&["fm11rf005m", "customer_id"]), [0xC1, 0xC2]);
        assert_eq!(o.bytes(&["fm11rf005m", "manufacturer_id"]), [0x31, 0x32]);
        assert_eq!(o.bytes(&["fm11rf005m", "serial_number"]), [1, 2, 3, 4]);
        assert_eq!(o.at(&["fm11rf005m", "data"]), (8, 24));
        assert_eq!(o.at(&["fm11rf005m", "protected_data"]), (32, 32));
        assert_eq!(o.bytes(&["fm11rf005m", "protected_data", "0"]), [8; 4]);
        assert!(!o.there(&["blocks"]));
    }
}

#[test]
fn a_missing_block_and_unread_digits() {
    for n in [8, 16, 64] {
        let json = fudan(CARD, &memory(n), &[3]).replacen("\"05050505\"", "\"0505--05\"", 1);
        let mut o = dump(&json);
        assert!(o.marked(true).is_empty());
        let block = |b: u8| match n {
            16 => ["fm11rf005m", "data"].map(str::to_string).into_iter().chain([(b - 2).to_string()]).collect::<Vec<_>>(),
            _ => vec!["blocks".into(), b.to_string()],
        };
        for b in 2..8u8 {
            let names = block(b);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            assert_eq!(o.unread(&names), b == 3 || b == 5, "block {b} of {n}");
            assert_eq!(o.at(&names), (u64::from(b) * 4, 4));
        }
    }
}

#[test]
fn other_sizes() {
    let mut o = bare(&[1; 30]);
    o.is_clean();
    assert_eq!(o.word(&["chip"]), "unknown size, 30 bytes");
    assert_eq!((o.count(&["blocks"]), o.at(&["rest"])), (7, (28, 2)));
    bare(&[1; 3]).is_clean();
    // A stray block number makes a large memory. The list stops.
    let mut o = dump(r#"{"FileType": "fudan", "blocks": {"0": "00000000", "100000": "01020304"}}"#);
    assert!(o.marked(true).is_empty());
    assert_eq!(o.count(&["blocks"]), 4096);
}

/// `Card` is not compared with the memory: the client fills it from the wrong
/// bytes. The lengths of `ATQA` and `SAK` are checked.
#[test]
fn card_is_read_and_never_compared() {
    let mut o = dump(&fudan(CARD, &memory(16), &[]));
    let p = o.path(&["fm11rf005m", "serial_number"]);
    assert!(o.ev.copies(&o.d, &p).unwrap().is_empty());
    let mut o = dump(&fudan(&CARD.replace("\"0A\"", "\"0A0A\""), &memory(8), &[]));
    assert_eq!(o.marked(false), ["bytes"]);
    // What the client writes: as many bytes of memory as byte 10 says.
    dump(&fudan(r#""UID": """#, &memory(8), &[])).is_clean();
    dump(&fudan(&format!(r#""UID": "{}""#, hex(&memory(8))), &memory(8), &[])).is_clean();
}
