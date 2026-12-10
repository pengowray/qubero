//! Proxmark3 T5577 and T5555 dumps, read with the `proxmark-t55xx` template.
//!
//! The one real dump lives in the sample collection, under `rfid/`. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, the tests on it say so and pass.
//!
//! The rest are synthetic, in `tests/fixtures/rfid/t55xx/`, written by a
//! short script (not kept) from the facts in `docs/rfid-tag-layouts.md`
//! (sections 4 to 7): an EM4100, the same with a password, an HID Prox
//! 26-bit card, an FDX-B animal tag with its CRC worked out as CRC-16/KERMIT
//! over its 8 data bytes, and a T5555 written as an EM4100. No card was read
//! to make them. The HID card, facility code 118 and card number 1603, has
//! the 44 data bits 0x02006EC0C86.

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
        let n = self.ev.node(&self.d, &p).unwrap_or_else(|e| panic!("{p:?}: {e:?}"));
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
    /// does not hold, is listed by its path of names, unless it lies in a
    /// hole of the memory and says so.
    fn failures(&mut self) -> Vec<String> {
        let facts = self.ev.joined_facts(&self.d, &[MEMORY]).unwrap().expect("a joined stream");
        let holes: Vec<String> = facts.holes.iter().map(|h| h.why.clone()).collect();
        let mut out = Vec::new();
        self.read_all(&[], "", &holes, &mut out);
        out
    }

    fn read_all(&mut self, path: &[usize], names: &str, holes: &[String], out: &mut Vec<String>) {
        let in_hole = |e: &EvalError| matches!(e, EvalError::Failed(why) if holes.iter().any(|h| why.contains(h.as_str())));
        let n = match self.ev.node(&self.d, path) {
            Ok(n) => n,
            Err(e) if in_hole(&e) => return,
            Err(e) => return out.push(format!("{names} does not read: {e:?}")),
        };
        let names = if path.is_empty() { String::new() } else { format!("{names}/{}", n.name) };
        match self.ev.valid_of(&self.d, path) {
            Ok(Some(v)) if !v.ok => out.push(format!("{names} does not hold")),
            Err(e) if in_hole(&e) => {}
            Err(e) => out.push(format!("{names} cannot be checked: {e:?}")),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            let child = [path, &[i]].concat();
            self.read_all(&child, &names, holes, out);
        }
    }
}

/// The EM4100 fixture with block `n` taken out.
fn em4100_without_block(n: usize) -> Vec<u8> {
    let text = String::from_utf8(fixture("synthetic-t55x7-em4100.json")).unwrap();
    let key = format!("\"{n}\": ");
    let at = text.find(&key).unwrap();
    let end = text[at..].find('\n').unwrap() + at + 1;
    text[..at].trim_end_matches([' ']).to_string().into_bytes().into_iter().chain(text[end..].bytes().skip_while(|b| *b == b' ')).collect()
}

/// A missing block is a hole: the blocks after it stay at their offsets, and
/// what reads the hole says so rather than failing.
#[test]
fn a_missing_block_is_a_hole_and_the_rest_stay_in_place() {
    for n in [0, 1, 2] {
        let bytes = em4100_without_block(n);
        let mut t = open(bytes, "hole");
        let facts = t.ev.joined_facts(&t.d, &[MEMORY]).unwrap().unwrap();
        let found: Vec<_> = facts.holes.iter().map(|h| (h.at, h.len)).collect();
        assert_eq!(found, vec![(4 * n as u64, 4)], "block {n}");
        let failures = t.failures();
        assert!(failures.is_empty(), "block {n}:\n{}", failures.join("\n"));
        // Without block 0 or block 1 nothing says what the tag emulates, and
        // the field says a block is missing.
        let emulation = t.ev.child_named(&t.d, &[MEMORY, 0], "emulation").unwrap().unwrap();
        let emulates = [emulation.as_slice(), &[0]].concat();
        match (n, t.ev.node(&t.d, &emulates)) {
            (0 | 1, Err(EvalError::Failed(why))) => assert!(why.contains("missing from the file"), "{why}"),
            (2, Ok(node)) => assert!(matches!(node.value, Value::Enum { raw: 1, .. }), "{:?}", node.value),
            (_, other) => panic!("block {n}: emulates is {other:?}"),
        }
        // Block 3 is still the fourth word, and page 1 still in its place.
        let block_3 = t.path(&["block_3"]);
        assert_eq!(t.ev.node(&t.d, &block_3).unwrap().offset_bits / 8, 12);
        let page_1 = t.path(&["page_1", "block_0"]);
        assert_eq!(t.ev.node(&t.d, &page_1).unwrap().offset_bits / 8, 32);
    }
}

#[test]
fn every_synthetic_dump_reads_with_every_check_holding() {
    for name in FIXTURES {
        let mut t = open(fixture(name), name);
        let bytes = if name.contains("t5555") { 32 } else { 48 };
        assert_eq!(t.memory_bytes(), bytes, "{name}");
        let failures = t.failures();
        assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
    }
}

#[test]
fn an_em4100_reads_its_configuration_its_frame_and_its_traceability_data() {
    let mut t = open(fixture("synthetic-t55x7-em4100.json"), "em4100");
    assert_eq!(t.word(&["tag"]), "T5577");
    assert_eq!(t.word(&["configuration", "basic_mode", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["configuration", "basic_mode", "modulation"]), "Manchester");
    assert_eq!(t.int(&["configuration", "basic_mode", "max_block"]), 2);
    assert_eq!(t.int(&["configuration", "basic_mode", "pwd"]), 0);
    assert_eq!(t.word(&["emulation", "emulates"]), "EM4100");
    // MAXBLK 2: blocks 1 and 2, one frame.
    assert_eq!(t.int(&["emulation", "credential"]), 1);
    assert_eq!(t.int(&["emulation", "credential", "0", "id"]), 0x11_2233_4455);
    assert_eq!(t.int(&["emulation", "credential", "0", "customer_id"]), 0x11);
    assert_eq!(t.int(&["emulation", "credential", "0", "card_number"]), 0x2233_4455);
    assert_eq!(t.int(&["emulation", "credential", "0", "rows", "9", "data"]), 0x5);
    assert_eq!(t.int(&["emulation", "credential", "0", "header"]), 0x1FF);
    // The frame is a second reading of blocks 1 and 2, which stay as blocks.
    let block_1 = t.path(&["block_1"]);
    assert_eq!(t.ev.node(&t.d, &block_1).unwrap().offset_bits / 8, 4);
    // No password: block 7 is user data.
    assert!(t.absent(&["block_7", "password"]));
    assert!(matches!(t.value(&["block_7", "data"]), Value::Bytes { len: 4, .. }));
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
    assert_eq!(t.int(&["configuration", "basic_mode", "pwd"]), 1);
    assert_eq!(t.int(&["block_7", "password"]), 0x5124_3648);
    assert!(t.absent(&["block_7", "data"]));
    assert_eq!(t.int(&["emulation", "credential", "0", "id"]), 0x0F_00BA_4321);
}

#[test]
fn an_hid_prox_card_decodes_its_manchester_bits_and_its_26_bit_number() {
    let mut t = open(fixture("synthetic-t55x7-hid-h10301.json"), "hid");
    assert_eq!(t.word(&["configuration", "basic_mode", "bit_rate"]), "RF/50");
    assert_eq!(t.word(&["configuration", "basic_mode", "modulation"]), "FSK2a");
    assert_eq!(t.int(&["configuration", "basic_mode", "max_block"]), 3);
    assert_eq!(t.word(&["emulation", "emulates"]), "HID Prox");
    assert_eq!(t.int(&["emulation", "credential", "preamble"]), 0x1D);
    assert_eq!(t.int(&["emulation", "credential", "manchester"]), 44);
    assert_eq!(t.word(&["emulation", "credential", "manchester", "6"]), "1");
    assert_eq!(t.word(&["emulation", "credential", "manchester", "7"]), "0");
    assert_eq!(t.int(&["emulation", "credential", "data"]), 0x020_06EC_0C86);
    assert_eq!(t.int(&["emulation", "credential", "wiegand_bits"]), 26);
    assert_eq!(t.int(&["emulation", "credential", "h10301", "facility_code"]), 118);
    assert_eq!(t.int(&["emulation", "credential", "h10301", "card_number"]), 1603);
}

#[test]
fn an_fdx_b_tag_decodes_its_country_national_id_and_crc() {
    let mut t = open(fixture("synthetic-t55x7-fdxb.json"), "fdxb");
    // 903F0082: master key 9 with X-mode, so extended mode.
    assert_eq!(t.int(&["configuration", "extended_mode", "master_key"]), 9);
    assert_eq!(t.int(&["configuration", "extended_mode", "bit_rate_n"]), 15);
    assert_eq!(t.word(&["configuration", "extended_mode", "bit_rate"]), "RF/32");
    assert_eq!(t.word(&["configuration", "extended_mode", "modulation"]), "bi-phase");
    assert_eq!(t.int(&["configuration", "extended_mode", "max_block"]), 4);
    assert_eq!(t.int(&["configuration", "extended_mode", "inverse_data"]), 1);
    assert_eq!(t.word(&["emulation", "emulates"]), "FDX-B");
    assert_eq!(t.int(&["emulation", "credential", "country"]), 999);
    assert_eq!(t.int(&["emulation", "credential", "national_id"]), 12345);
    assert_eq!(t.int(&["emulation", "credential", "animal"]), 1);
    assert_eq!(t.int(&["emulation", "credential", "data_block"]), 0);
    assert_eq!(t.int(&["emulation", "credential", "crc"]), 0x383A);
    assert_eq!(t.int(&["emulation", "credential", "header"]), 1);
    // 12345 is 0x3039: sent low byte first, each byte low bit first.
    assert_eq!(t.int(&["emulation", "credential", "groups", "0", "value"]), 0x39);
    assert_eq!(t.int(&["emulation", "credential", "groups", "0", "bits"]), 0x9C);
    assert_eq!(t.int(&["emulation", "credential", "groups", "1", "value"]), 0x30);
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
    assert_eq!(failures, vec!["/memory/memory/emulation/credential/credential/crc does not hold".to_string()]);
}

#[test]
fn a_t5555_reads_its_own_configuration_layout() {
    let mut t = open(fixture("synthetic-t5555-em4100.json"), "t5555");
    assert_eq!(t.word(&["tag"]), "T5555");
    assert_eq!(t.int(&["configuration", "master_key"]), 6);
    assert_eq!(t.word(&["configuration", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["configuration", "modulation"]), "Manchester");
    assert_eq!(t.int(&["configuration", "max_block"]), 2);
    assert_eq!(t.word(&["emulation", "emulates"]), "EM4100");
    assert_eq!(t.int(&["emulation", "credential", "0", "id"]), 0x11_2233_4455);
    // Eight blocks and no page 1.
    assert_eq!(t.ev.child_named(&t.d, &[MEMORY, 0], "page_1").unwrap(), None);
    assert!(t.absent(&["rest"]));
}

/// A T5555 dump padded to 12 blocks with zeroes keeps the padding as `rest`,
/// rather than reading it as a page 1 that differs from block 0.
#[test]
fn a_t5555_padded_to_12_blocks_reads_the_padding_as_rest() {
    let mut words = vec![0x6001_F004, 0xFF8C_6529, 0x8C94_A940];
    words.resize(12, 0);
    let mut t = open(dump("t5555", &words), "t5555");
    assert_eq!(t.memory_bytes(), 48);
    assert_eq!(t.size(&["rest"]), 128);
    let failures = t.failures();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Values 4 and 5 of a T5555's modulation are FSK1 and FSK2. An HID Prox
/// written to a T5555 sets FSK2 with the inverse bit to send FSK2a.
#[test]
fn a_t5555_hid_prox_is_fsk2_with_inverse_data() {
    // Master key 6, RF/50, inverse data, FSK2, MAXBLK 3.
    let config = 0x6000_0000 | (24 << 12) | 0x80 | 0x50 | (3 << 1);
    let mut words = vec![config];
    words.extend(hid_blocks(0x020_06EC_0C86));
    let mut t = open(dump("t5555", &words), "t5555");
    assert_eq!(t.word(&["configuration", "modulation"]), "FSK2");
    assert_eq!(t.int(&["configuration", "inverse_data"]), 1);
    assert_eq!(t.word(&["emulation", "emulates"]), "HID Prox");
}

/// A dump with `blocks` holding `words`, for a chip `file_type`.
fn dump(file_type: &str, words: &[u32]) -> Vec<u8> {
    let blocks: Vec<String> = words.iter().enumerate().map(|(i, w)| format!("\"{i}\":\"{w:08X}\"")).collect();
    format!(r#"{{"Created":"proxmark3","FileType":"{file_type}","blocks":{{{}}}}}"#, blocks.join(",")).into_bytes()
}

/// The three blocks of an HID Prox frame carrying the 44 data bits `data`:
/// the preamble 0x1D, then each bit as a Manchester pair, 01 for 0, 10 for 1.
fn hid_blocks(data: u64) -> [u32; 3] {
    let mut frame: u128 = 0x1D;
    for i in (0..44).rev() {
        frame = frame << 2 | if data >> i & 1 == 1 { 0b10 } else { 0b01 };
    }
    [(frame >> 64) as u32, (frame >> 32) as u32, frame as u32]
}

/// Tags cloned onto a T5577 with the same modulation as EM4100, HID Prox or
/// FDX-B, but another frame, are not decoded as those tags, and so get no
/// marks for headers and parity that belong to another protocol. The words
/// are made up, with each protocol's start: Viking's preamble 0xF2, AWID's
/// 0x01, and a bi-phase frame without the FDX-B header.
#[test]
fn another_tag_with_the_same_modulation_is_not_decoded() {
    let cases = [
        ([0x0008_8040, 0xF200_1234, 0x5678_9A00], "not decoded: no EM4100 header"),
        ([0x0010_7060, 0x011D_8E21, 0x1D8E_2100], "not decoded: no HID Prox preamble"),
        ([0x0015_0040, 0xFFFF_0000, 0x1234_5678], "not decoded: no FDX-B header"),
    ];
    for (words, want) in cases {
        let mut t = open(dump("t55x7", &words), want);
        assert_eq!(t.word(&["emulation", "emulates"]), want);
        assert!(t.absent(&["emulation", "credential"]), "{want}");
        let failures = t.failures();
        assert!(failures.is_empty(), "{want}: {}", failures.join("\n"));
    }
}

/// With MAXBLK 4 and only blocks 1 and 2 an EM4100 frame, blocks 3 and 4 are
/// left as bytes, with no marks.
#[test]
fn em4100_blocks_without_the_header_stay_bytes() {
    let mut t = open(dump("t55x7", &[0x0014_8080, 0xFF80_6049, 0x4A60_2806, 0, 0]), "em4100");
    assert_eq!(t.int(&["configuration", "basic_mode", "max_block"]), 4);
    assert_eq!(t.int(&["emulation", "credential"]), 2);
    assert_eq!(t.int(&["emulation", "credential", "0", "header"]), 0x1FF);
    assert!(matches!(t.value(&["emulation", "credential", "1"]), Value::Bytes { len: 8, .. }));
    let failures = t.failures();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// An HID Prox card with bit 37 of its data clear has 37 Wiegand bits.
#[test]
fn an_hid_card_without_bit_37_has_37_wiegand_bits() {
    let mut words = vec![0x0010_7060];
    words.extend(hid_blocks(0x0_1234_5678));
    let mut t = open(dump("t55x7", &words), "hid");
    assert_eq!(t.int(&["emulation", "credential", "data"]), 0x0_1234_5678);
    assert_eq!(t.int(&["emulation", "credential", "wiegand_bits"]), 37);
    assert!(t.absent(&["emulation", "credential", "h10301"]));
    // The 26-bit fixture's blocks come out of the same encoding.
    assert_eq!(hid_blocks(0x020_06EC_0C86), [0x1D55_5955, 0x5569_A9A5, 0x55A5_9569]);
}

/// The docs of the fields inside `emulation` are where the reader sees them.
#[test]
fn the_emulation_fields_have_their_docs() {
    let mut t = open(fixture("synthetic-t55x7-em4100.json"), "em4100");
    let emulation = t.ev.child_named(&t.d, &[MEMORY, 0], "emulation").unwrap().unwrap();
    assert!(t.ev.node(&t.d, &emulation).unwrap().doc.is_some());
    for name in ["emulates", "credential"] {
        let p = t.ev.child_named(&t.d, &emulation, name).unwrap().unwrap();
        assert!(t.ev.node(&t.d, &p).unwrap().doc.is_some(), "{name}");
    }
}

/// A memory shorter than the configuration block reads, with nothing
/// emulated and the bytes in `rest`.
#[test]
fn a_dump_that_stops_early_reads_as_far_as_it_goes() {
    let short = br#"{"Created":"proxmark3","FileType":"t55x7","blocks":{"0":"00148040","1":"FF800000"}}"#.to_vec();
    let mut t = open(short, "short");
    assert_eq!(t.memory_bytes(), 8);
    assert_eq!(t.size(&["block_1"]), 32);
    assert_eq!(t.size(&["block_2"]), 0);
    assert_eq!(t.size(&["block_7"]), 0);
    assert!(t.absent(&["emulation", "credential"]));
    assert!(t.failures().is_empty(), "{:?}", t.failures());
    let tiny = br#"{"Created":"proxmark3","FileType":"t55x7","blocks":{"0":"0014"}}"#.to_vec();
    let mut t = open(tiny, "tiny");
    assert_eq!(t.word(&["emulation", "emulates"]), "not decoded");
    assert_eq!(t.size(&["configuration"]), 0);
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
    let cred = ev.child_named(&d, &[1], "credential").unwrap().unwrap();
    let id = ev.child_named(&d, &[cred.as_slice(), &[0, 0]].concat(), "id").unwrap().unwrap();
    assert_eq!(ev.node(&d, &id).unwrap().value.as_int(), Some(0x01_0422_3050));
}

/// The one real dump: a T5577 set to RF/64 Manchester with MAXBLK 4, so it
/// sends two 64-bit frames. The first is a whole EM4100 frame. The second
/// has the EM4100 header, column parity and stop bit, so it is read as a
/// frame, but the parity bit of its second row is wrong, so it is marked.
/// A single flipped row parity bit would give exactly that.
#[test]
fn the_jantek_dump_sends_two_em4100_frames() {
    let Some(bytes) = sample(JANTEK) else { return };
    let mut t = open(bytes, JANTEK);
    assert_eq!(t.memory_bytes(), 48);
    let failures = t.failures();
    assert_eq!(failures, vec!["/memory/memory/emulation/credential/credential/[1]/rows/[1]/parity does not hold".to_string()]);
    assert_eq!(t.word(&["configuration", "basic_mode", "bit_rate"]), "RF/64");
    assert_eq!(t.word(&["configuration", "basic_mode", "modulation"]), "Manchester");
    assert_eq!(t.int(&["configuration", "basic_mode", "max_block"]), 4);
    // Basic mode, with the inverse data bit set, which the data sheet says
    // basic mode keeps 0.
    assert_eq!(t.int(&["configuration", "basic_mode", "inverse_data"]), 1);
    assert_eq!(t.word(&["emulation", "emulates"]), "EM4100");
    assert_eq!(t.int(&["emulation", "credential"]), 2);
    assert_eq!(t.int(&["emulation", "credential", "0", "id"]), 0x01_0422_3050);
    assert_eq!(t.int(&["page_1", "block_0"]), 0x0014_8C82);
    assert_eq!(t.int(&["page_1", "traceability", "acl"]), 0);
}


