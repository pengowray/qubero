//! Proxmark3 T5577 and T5555 dumps, read with the `proxmark-t55xx` template.
//!
//! The one real dump lives in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, the tests on it say so and pass.
//!
//! The rest are synthetic, made by hand under `tests/fixtures/rfid/t55xx/`
//! from the facts in `docs/rfid-tag-layouts.md` (sections 4 to 7): an EM4100,
//! the same with a password, an HID Prox 26-bit card, an FDX-B animal tag,
//! and a T5555 written as an EM4100. No card was read to make them.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const JANTEK: &str = "jantek-lf-t55xx-FF806049-4A602806-FF942050-06F29460-dump.json";

const FIXTURES: &[&str] = &[
    "synthetic-t55x7-em4100.json",
    "synthetic-t55x7-em4100-password.json",
    "synthetic-t55x7-hid-h10301.json",
    "synthetic-t55x7-fdxb.json",
    "synthetic-t5555-em4100.json",
];

const MEMORY: usize = 1;

fn sample(name: &str) -> Option<Vec<u8>> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    Some(std::fs::read(dir?.join(name)).unwrap())
}

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rfid/t55xx").join(name);
    std::fs::read(p).unwrap()
}

struct Dump {
    ev: Evaluator,
    d: Document<MemSource>,
}

/// The file opened with the template it is recognised as, which has to be
/// `proxmark-t55xx`.
fn open(bytes: Vec<u8>, name: &str) -> Dump {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, name), Some("proxmark-t55xx"), "{name}");
    Dump { ev: Evaluator::new(formats::template("proxmark-t55xx").unwrap()), d: Document::new(MemSource(bytes)) }
}

impl Dump {
    /// The path a list of names reaches inside the memory. A number steps to
    /// that element of a list.
    fn path(&mut self, names: &[&str]) -> Vec<usize> {
        let mut p = vec![MEMORY, 0];
        for name in names {
            if let Ok(i) = name.parse::<usize>() {
                p.push(i);
                continue;
            }
            p = self.ev.child_named(&self.d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
            p = self.inside(p);
        }
        p
    }

    /// A field read somewhere else (the credential, read again over the
    /// blocks) has the field read there as its one child, under the same
    /// name: this steps into it.
    fn inside(&mut self, mut p: Vec<usize>) -> Vec<usize> {
        let n = self.ev.node(&self.d, &p).unwrap();
        if n.child_count == 1 {
            let child = [p.as_slice(), &[0]].concat();
            if self.ev.node(&self.d, &child).unwrap().name == n.name {
                p = child;
            }
        }
        p
    }

    fn size(&mut self, names: &[&str]) -> u64 {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap().size_bits
    }

    fn value(&mut self, names: &[&str]) -> Value {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap().value
    }

    fn int(&mut self, names: &[&str]) -> i128 {
        self.value(names).as_int().unwrap_or_else(|| panic!("{names:?} is not a number"))
    }

    /// The name an enum gives its value, or the text of a text field.
    fn word(&mut self, names: &[&str]) -> String {
        match self.value(names) {
            Value::Enum { name: Some(n), .. } => n,
            Value::Str(s) => s,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    fn absent(&mut self, names: &[&str]) -> bool {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap().absent
    }

    /// How many bytes the memory has, after checking the join found 4-byte
    /// slots and no holes.
    fn memory_bytes(&mut self) -> u64 {
        let facts = self.ev.joined_facts(&self.d, &[MEMORY]).unwrap().expect("a joined stream");
        assert_eq!(facts.slot, Some(4));
        assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{facts:?}");
        self.ev.node(&self.d, &[MEMORY, 0]).unwrap().size_bits / 8
    }

    /// Every node read, and every constraint asked. What does not read, or
    /// does not hold, is listed by its path of names.
    fn failures(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        self.read_all(&[], "", &mut out);
        out
    }

    fn read_all(&mut self, path: &[usize], names: &str, out: &mut Vec<String>) {
        let n = match self.ev.node(&self.d, path) {
            Ok(n) => n,
            Err(e) => return out.push(format!("{names} does not read: {e:?}")),
        };
        let names = if path.is_empty() { String::new() } else { format!("{names}/{}", n.name) };
        match self.ev.valid_of(&self.d, path) {
            Ok(Some(v)) if !v.ok => out.push(format!("{names} does not hold")),
            Err(EvalError::Failed(why)) => out.push(format!("{names} cannot be checked: {why}")),
            Err(e) => out.push(format!("{names} cannot be checked: {e:?}")),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            let child = [path, &[i]].concat();
            self.read_all(&child, &names, out);
        }
    }
}

#[test]
fn every_synthetic_dump_reads_with_every_check_holding() {
    for name in FIXTURES {
        let mut t = open(fixture(name), name);
        assert_eq!(t.memory_bytes(), 48, "{name}");
        let failures = t.failures();
        assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
    }
}

#[test]
fn an_em4100_reads_its_configuration_its_frame_and_its_traceability_data() {
    let mut t = open(fixture("synthetic-t55x7-em4100.json"), "em4100");
    assert_eq!(t.word(&["tag"]), "T5577");
    assert_eq!(t.word(&["page_0", "configuration", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["page_0", "configuration", "modulation"]), "Manchester");
    assert_eq!(t.int(&["page_0", "configuration", "max_block"]), 2);
    assert_eq!(t.int(&["page_0", "configuration", "pwd"]), 0);
    assert_eq!(t.word(&["emulates"]), "EM4100");
    // MAXBLK 2: blocks 1 and 2, one frame.
    assert_eq!(t.int(&["credential"]), 1);
    assert_eq!(t.int(&["credential", "0", "id"]), 0x11_2233_4455);
    assert_eq!(t.int(&["credential", "0", "customer_id"]), 0x11);
    assert_eq!(t.int(&["credential", "0", "card_number"]), 0x2233_4455);
    assert_eq!(t.int(&["credential", "0", "rows", "9", "data"]), 0x5);
    assert_eq!(t.int(&["credential", "0", "header"]), 0x1FF);
    // The frame is a second reading of blocks 1 and 2, which stay as blocks.
    assert_eq!(t.int(&["page_0", "data"]), 6);
    let block_1 = t.path(&["page_0", "data", "0"]);
    let node = t.ev.node(&t.d, &block_1).unwrap();
    assert_eq!((node.name.as_str(), node.offset_bits / 8), ("[0] block 1", 4));
    // No password: block 7 is user data.
    assert!(matches!(t.value(&["page_0", "block_7"]), Value::Bytes { len: 4, .. }));
    // Page 1.
    assert_eq!(t.int(&["page_1", "block_0"]), 0x0014_8040);
    assert_eq!(t.int(&["page_1", "traceability", "acl"]), 0xE0);
    assert_eq!(t.word(&["page_1", "traceability", "manufacturer"]), "Atmel (Microchip)");
    assert_eq!(t.word(&["page_1", "traceability", "chip_id"]), "ATA5577M1");
    for (field, want) in [("ic_revision", 2), ("year", 6), ("quarter", 3), ("lot", 0x1234), ("wafer", 7), ("die", 0x2345)] {
        assert_eq!(t.int(&["page_1", "traceability", field]), want, "{field}");
    }
    assert!(t.absent(&["rest"]));
}

#[test]
fn block_7_is_the_password_when_pwd_is_set() {
    let mut t = open(fixture("synthetic-t55x7-em4100-password.json"), "password");
    assert_eq!(t.int(&["page_0", "configuration", "pwd"]), 1);
    assert_eq!(t.int(&["page_0", "block_7", "password"]), 0x5124_3648);
    assert_eq!(t.int(&["credential", "0", "id"]), 0x0F_00BA_4321);
}

#[test]
fn an_hid_prox_card_decodes_its_manchester_bits_and_its_26_bit_number() {
    let mut t = open(fixture("synthetic-t55x7-hid-h10301.json"), "hid");
    assert_eq!(t.word(&["page_0", "configuration", "bit_rate"]), "RF/50");
    assert_eq!(t.word(&["page_0", "configuration", "modulation"]), "FSK2a");
    assert_eq!(t.int(&["page_0", "configuration", "max_block"]), 3);
    assert_eq!(t.word(&["emulates"]), "HID Prox");
    assert_eq!(t.int(&["credential", "preamble"]), 0x1D);
    assert_eq!(t.int(&["credential", "manchester"]), 44);
    assert_eq!(t.word(&["credential", "manchester", "6"]), "1");
    assert_eq!(t.word(&["credential", "manchester", "7"]), "0");
    assert_eq!(t.int(&["credential", "data"]), 0x020_06EC_0C86);
    assert_eq!(t.int(&["credential", "wiegand_bits"]), 26);
    assert_eq!(t.int(&["credential", "h10301", "facility_code"]), 118);
    assert_eq!(t.int(&["credential", "h10301", "card_number"]), 1603);
}

#[test]
fn an_fdx_b_tag_decodes_its_country_national_id_and_crc() {
    let mut t = open(fixture("synthetic-t55x7-fdxb.json"), "fdxb");
    // 903F0082: master key 9 with X-mode, so extended mode.
    assert_eq!(t.int(&["page_0", "configuration", "master_key"]), 9);
    assert_eq!(t.int(&["page_0", "configuration", "bit_rate_n"]), 15);
    assert_eq!(t.word(&["page_0", "configuration", "bit_rate"]), "RF/32");
    assert_eq!(t.word(&["page_0", "configuration", "modulation"]), "bi-phase");
    assert_eq!(t.int(&["page_0", "configuration", "max_block"]), 4);
    assert_eq!(t.int(&["page_0", "configuration", "inverse_data"]), 1);
    assert_eq!(t.word(&["emulates"]), "FDX-B");
    assert_eq!(t.int(&["credential", "country"]), 999);
    assert_eq!(t.int(&["credential", "national_id"]), 12345);
    assert_eq!(t.int(&["credential", "animal"]), 1);
    assert_eq!(t.int(&["credential", "data_block"]), 0);
    assert_eq!(t.int(&["credential", "crc"]), 0x383A);
    assert_eq!(t.int(&["credential", "header"]), 1);
    // 12345 is 0x3039: sent low byte first, each byte low bit first.
    assert_eq!(t.int(&["credential", "groups", "0", "value"]), 0x39);
    assert_eq!(t.int(&["credential", "groups", "0", "bits"]), 0x9C);
    assert_eq!(t.int(&["credential", "groups", "1", "value"]), 0x30);
}

/// A wrong CRC is marked, and the fields around it still read.
#[test]
fn a_wrong_fdx_b_crc_is_marked() {
    let text = String::from_utf8(fixture("synthetic-t55x7-fdxb.json")).unwrap();
    // Flip the bottom bit of block 3's third byte, which is inside the CRC.
    let at = text.find("\"3\": \"").unwrap() + 6;
    let b3 = u32::from_str_radix(&text[at..at + 8], 16).unwrap() ^ 0x100;
    let text = format!("{}{b3:08X}{}", &text[..at], &text[at + 8..]);
    let mut t = open(text.into_bytes(), "fdxb");
    let failures = t.failures();
    assert_eq!(failures, vec!["/memory/memory/credential/credential/crc does not hold".to_string()]);
}

#[test]
fn a_t5555_reads_its_own_configuration_layout() {
    let mut t = open(fixture("synthetic-t5555-em4100.json"), "t5555");
    assert_eq!(t.word(&["tag"]), "T5555");
    assert_eq!(t.int(&["page_0", "configuration", "master_key"]), 6);
    assert_eq!(t.word(&["page_0", "configuration", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["page_0", "configuration", "modulation"]), "Manchester");
    assert_eq!(t.int(&["page_0", "configuration", "max_block"]), 2);
    assert_eq!(t.word(&["emulates"]), "EM4100");
    assert_eq!(t.int(&["credential", "0", "id"]), 0x11_2233_4455);
}

/// A memory shorter than the configuration block reads, with nothing
/// emulated and the bytes in `rest`.
#[test]
fn a_dump_that_stops_early_reads_as_far_as_it_goes() {
    let short = br#"{"Created":"proxmark3","FileType":"t55x7","blocks":{"0":"00148040","1":"FF800000"}}"#.to_vec();
    let mut t = open(short, "short");
    assert_eq!(t.memory_bytes(), 8);
    assert_eq!(t.int(&["page_0", "data"]), 1);
    assert_eq!(t.size(&["page_0", "block_7"]), 0);
    assert!(t.absent(&["credential"]));
    assert!(t.failures().is_empty(), "{:?}", t.failures());
    let tiny = br#"{"Created":"proxmark3","FileType":"t55x7","blocks":{"0":"0014"}}"#.to_vec();
    let mut t = open(tiny, "tiny");
    assert_eq!(t.word(&["emulates"]), "other (not decoded)");
    assert_eq!(t.size(&["page_0", "configuration"]), 0);
    assert!(t.failures().is_empty(), "{:?}", t.failures());
}

/// The memory template reads 48 bare bytes the same way.
#[test]
fn the_memory_template_reads_bare_bytes() {
    let mut bytes = vec![0x00, 0x14, 0x80, 0x40];
    bytes.extend([0xFF, 0x80, 0x60, 0x49, 0x4A, 0x60, 0x28, 0x06]);
    bytes.resize(48, 0);
    let mut ev = Evaluator::new(formats::template("rfid-t55xx-memory").unwrap());
    let d = Document::new(MemSource(bytes));
    // The credential, the list it reads elsewhere, and its first frame.
    let cred = ev.child_named(&d, &[], "credential").unwrap().unwrap();
    let id = ev.child_named(&d, &[cred.as_slice(), &[0, 0]].concat(), "id").unwrap().unwrap();
    assert_eq!(ev.node(&d, &id).unwrap().value.as_int(), Some(0x01_0422_3050));
}

/// The one real dump: a T5577 set to RF/64 Manchester with MAXBLK 4, so it
/// sends two 64-bit frames. The first is a whole EM4100 frame. The second
/// has the EM4100 header and column parity, but the parity of its second row
/// is wrong, so it is marked.
#[test]
fn the_jantek_dump_sends_two_em4100_frames() {
    let Some(bytes) = sample(JANTEK) else { return };
    let mut t = open(bytes, JANTEK);
    assert_eq!(t.memory_bytes(), 48);
    let failures = t.failures();
    assert_eq!(failures, vec!["/memory/memory/credential/credential/[1]/rows/[1]/parity does not hold".to_string()]);
    assert_eq!(t.word(&["page_0", "configuration", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["page_0", "configuration", "modulation"]), "Manchester");
    assert_eq!(t.int(&["page_0", "configuration", "max_block"]), 4);
    // Basic mode, with the inverse data bit set, which the data sheet says
    // basic mode keeps 0.
    assert_eq!(t.int(&["page_0", "configuration", "inverse_data"]), 1);
    assert_eq!(t.word(&["emulates"]), "EM4100");
    assert_eq!(t.int(&["credential"]), 2);
    assert_eq!(t.int(&["credential", "0", "id"]), 0x01_0422_3050);
    assert_eq!(t.int(&["page_1", "block_0"]), 0x0014_8C82);
    assert_eq!(t.int(&["page_1", "traceability", "acl"]), 0);
}

