//! Proxmark3 Topaz dumps, read with the `proxmark-topaz` template.
//!
//! Every dump here is synthetic: made in the test, with made-up IDs and data,
//! from the layout in the module doc of `formats/rfid/topaz.rs`. No tag was
//! read to make them, and the sample collection has no Topaz dump.

use qubero_core::document::Document;
use qubero_core::eval::{CopyState, EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const DUMP: &str = "proxmark-topaz";
const MEMORY: &str = "rfid-topaz-memory";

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

    fn int(&mut self, names: &[&str]) -> i128 {
        let v = self.node(names).value;
        v.as_int().unwrap_or_else(|| panic!("{names:?} is {v:?}"))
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

    /// The members of the JSON that a field is the same as, and whether they
    /// agree.
    fn copies(&mut self, names: &[&str]) -> Vec<(String, CopyState)> {
        let p = self.path(names);
        self.ev.copies(&self.d, &p).unwrap().into_iter().map(|c| (c.name.clone(), c.state.clone())).collect()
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

const UID: [u8; 7] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x25];

/// An NDEF Message TLV with one text record of `len` letters.
fn text_tlv(len: usize) -> Vec<u8> {
    let payload = [&[2, b'e', b'n'][..], &vec![b'A'; len]].concat();
    let mut record = match u8::try_from(payload.len()) {
        Ok(n) => vec![0xD1, 1, n, b'T'],
        Err(_) => [&[0xC1, 1][..], &(payload.len() as u32).to_be_bytes(), b"T"].concat(),
    };
    record.extend(payload);
    let mut tlv = vec![3];
    match record.len() {
        n @ 0..0xFF => tlv.push(n as u8),
        n => tlv.extend([&[0xFF][..], &(n as u16).to_be_bytes()].concat()),
    }
    tlv.extend(record);
    tlv
}

/// Blocks 0 to 0xE with `data` after the capability container.
fn static_blocks(size_code: u8, data: &[u8]) -> Vec<u8> {
    let mut m = UID.to_vec();
    m.push(0);
    m.extend([0xE1, 0x10, size_code, 0x00]);
    m.extend(data);
    assert!(m.len() <= 0x68);
    m.resize(0x68, 0);
    m.extend([0; 8]);
    // The lock bits as they leave the factory, from the data sheet's Table 7:
    // blocks 0, 0xD and 0xE locked.
    m.extend([0x01, 0x60, 0, 0, 0, 0, 0, 0]);
    assert_eq!(m.len(), 120);
    m
}

fn topaz_96() -> Vec<u8> {
    static_blocks(0x0E, &[text_tlv(5), vec![0xFE]].concat())
}

/// A Topaz 512 with libnfc-nci's two control TLVs, then a text record of 200
/// letters, which goes on past block 0xC into block 0x10. Returns the memory.
fn topaz_512() -> Vec<u8> {
    let data = [vec![1, 3, 0xF2, 0x30, 0x33, 2, 3, 0xF0, 0x02, 0x03], text_tlv(200), vec![0xFE]].concat();
    let (first, second) = data.split_at(0x68 - 12);
    let mut m = static_blocks(0x3F, first);
    // From the factory LOCK-1 is 0xE0 (Table 20 of the Topaz 512 data sheet):
    // blocks 0xD, 0xE and 0xF locked.
    m[113] = 0xE0;
    // Block 0xF: 2 OTP bytes, then the lock bits. Blocks 0x10 and 0x3F are
    // locked.
    m.extend([0, 0, 1, 0, 0, 0, 0, 0x80]);
    m.extend(second);
    m.resize(512, 0);
    m
}

fn topaz(h0r1: &str, size: u16, memory: &[u8], missing: &[usize]) -> String {
    let card = format!(r#""UID": "{}", "H0R1": "{h0r1}", "Size": "{}""#, hex(&UID), hex(&size.to_le_bytes()));
    format!(r#"{{"Created": "proxmark3", "FileType": "topaz", "Card": {{{card}}}, "blocks": {{{}}}}}"#, blocks(memory, 8, missing))
}

#[test]
fn a_topaz_96_dump() {
    let mut o = dump(&topaz("1148", 120, &topaz_96(), &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "Topaz 96");
    assert_eq!(o.copies(&["blocks", "uid"]), [("Card.UID".to_string(), CopyState::Same)]);
    assert_eq!(o.word(&["blocks", "uid", "manufacturer_code"]), "Innovision / Broadcom");
    assert_eq!(o.at(&["blocks", "uid", "manufacturer_code"]), (6, 1));
    // TMS 0x0E: (14 + 1) blocks of 8 bytes.
    assert_eq!(o.int(&["blocks", "capability_container", "memory_size"]), 120);
    assert_eq!(o.word(&["blocks", "capability_container", "write_access"]), "always");
    assert_eq!(o.at(&["blocks", "ndef_data"]), (12, 92));
    assert_eq!(o.word(&["blocks", "ndef_data", "tlvs", "0", "type"]), "NDEF Message");
    assert_eq!(o.word(&["blocks", "ndef_data", "tlvs", "1", "type"]), "Terminator");
    assert_eq!(o.at(&["blocks", "block_d"]), (104, 8));
    assert_eq!(o.at(&["blocks", "block_e"]), (112, 8));
    for absent in ["block_f", "ndef_area", "user_memory", "rest"] {
        assert!(!o.there(&["blocks", absent]), "{absent}");
    }
    assert!(!o.there(&["ndef"]) && !o.there(&["missing_bytes"]));
}

/// The names of the bits that are set, as a flags field lists them.
fn set(o: &mut Open, names: &[&str]) -> Vec<String> {
    match o.node(names).value {
        Value::Flags { set, .. } => set,
        other => panic!("{names:?} is {other:?}"),
    }
}

/// The data sheet's Table 7: LOCK-0 is 0x01 and LOCK-1 is 0x60 on a tag from
/// the factory.
#[test]
fn the_factory_lock_bits() {
    let mut o = bare(&topaz_96());
    assert_eq!(set(&mut o, &["blocks", "block_e", "lock_0"]), ["block 0x0 read-only"]);
    assert_eq!(set(&mut o, &["blocks", "block_e", "lock_1"]), ["block 0xD read-only", "block 0xE read-only"]);
    assert_eq!(o.at(&["blocks", "block_e", "otp"]), (114, 6));
}

/// By hand: 0xF2 is page 15 and byte 2, and 0x33 says pages of 2^3 bytes, so
/// the lock bits start at 15 * 8 + 2 = 122, where block 0xF has its lock_2.
/// OTP-6 and OTP-7 start at 15 * 8 + 0 = 120.
#[test]
fn a_topaz_512_dump_joins_the_two_parts_of_the_ndef_data() {
    let mut o = dump(&topaz("124C", 512, &topaz_512(), &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "Topaz 512");
    assert_eq!(o.int(&["blocks", "capability_container", "memory_size"]), 512);
    assert_eq!(o.at(&["blocks", "ndef_area"]), (12, 92));
    assert_eq!(o.at(&["blocks", "ndef_area_2"]), (128, 384));
    assert_eq!(set(&mut o, &["blocks", "block_e", "lock_1"]), ["block 0xD read-only", "block 0xE read-only", "block 0xF read-only"]);
    assert_eq!(o.at(&["blocks", "block_f", "otp"]), (120, 2));
    assert_eq!(o.at(&["blocks", "block_f", "lock_2"]), (122, 1));
    assert_eq!(set(&mut o, &["blocks", "block_f", "lock_2"]), ["block 0x10 read-only"]);
    assert_eq!(set(&mut o, &["blocks", "block_f", "lock_7"]), ["block 0x3F read-only"]);
    let tlv = |n: &'static str, rest: &[&'static str]| [&["ndef", "0", "tlvs", n][..], rest].concat();
    assert_eq!(o.word(&tlv("0", &["type"])), "Lock Control");
    assert_eq!(o.int(&tlv("0", &["value", "address"])), 122);
    assert_eq!(o.int(&tlv("0", &["value", "size"])), 48);
    assert_eq!(o.int(&tlv("1", &["value", "address"])), 120);
    assert_eq!(o.word(&tlv("2", &["type"])), "NDEF Message");
    // 200 letters, a 3-byte language prefix, and a 4-byte record header.
    assert_eq!(o.int(&tlv("2", &["length"])), 207);
    assert_eq!(o.word(&tlv("3", &["type"])), "Terminator");
}

/// The old client's file of a Topaz 512: HR0 and `Size` say 512 bytes, and the
/// 15 static blocks are all there is.
#[test]
fn an_old_dump_of_a_larger_tag_says_what_is_missing() {
    let mut o = dump(&topaz("124C", 512, &topaz_512()[..120], &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "Topaz 512");
    assert_eq!(o.int(&["missing_bytes"]), 392);
    assert_eq!(o.word(&["blocks", "ndef_data", "tlvs", "2", "type"]), "NDEF Message");
    assert!(!o.there(&["blocks", "block_f"]));
}

/// 120 bytes of memory with a capability container of 512 bytes is a Topaz 512
/// cut short, in a dump whose `Card` does not say so and on its own.
#[test]
fn the_capability_container_tells_a_cut_topaz_512_from_a_topaz_96() {
    let m = &topaz_512()[..120];
    let no_card = format!(r#"{{"FileType": "topaz", "blocks": {{{}}}}}"#, blocks(m, 8, &[]));
    for mut o in [bare(m), dump(&no_card)] {
        o.is_clean();
        assert_eq!(o.word(&["tag"]), "Topaz 512");
        assert_eq!(o.int(&["missing_bytes"]), 392);
        assert!(set(&mut o, &["blocks", "block_e", "lock_1"]).contains(&"block 0xF read-only".to_string()));
    }
    // A smaller size than the memory has does not change the tag.
    let mut m = topaz_512();
    m[10] = 0x0E;
    assert_eq!(bare(&m).word(&["tag"]), "Topaz 512");
    // Bit 7 has no block on a Topaz 96, and is noted as a bit without a name.
    let mut m = topaz_96();
    m[113] = 0xE0;
    let mut o = bare(&m);
    assert!(o.marked(false).is_empty());
    assert_eq!(o.ev.node(&o.d, &[]).unwrap().problems_within, (0, 1));
}

#[test]
fn a_dump_without_the_header_rom_is_named_by_its_size() {
    let json = topaz("1148", 120, &topaz_96(), &[]);
    for without in [json.replacen(r#""H0R1": "1148", "#, "", 1), json.replacen("\"1148\"", "\"\"", 1).replacen("\"7800\"", "\"\"", 1)] {
        let mut o = dump(&without);
        assert_eq!(o.word(&["tag"]), "Topaz 96");
    }
    let no_card = format!(r#"{{"FileType": "topaz", "blocks": {{{}}}}}"#, blocks(&topaz_512(), 8, &[]));
    let mut o = dump(&no_card);
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "Topaz 512");
}

#[test]
fn a_tag_without_ndef_data() {
    let mut m = topaz_512();
    m[8] = 0;
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.at(&["blocks", "user_memory"]), (8, 96));
    assert_eq!(o.at(&["blocks", "user_memory_2"]), (128, 384));
    assert!(!o.there(&["blocks", "capability_container"]) && !o.there(&["ndef"]));
    // The first 120 bytes alone have nothing that tells them from a Topaz 96, so
    // the lock bit of block 0xF is noted as a bit without a name.
    let mut o = bare(&m[..120]);
    assert!(o.marked(false).is_empty());
    assert_eq!(o.word(&["tag"]), "Topaz 96");
    assert_eq!(o.ev.node(&o.d, &[]).unwrap().problems_within, (0, 1));
    assert!(!o.there(&["blocks", "user_memory_2"]) && !o.there(&["blocks", "ndef_data"]));
}

/// Without block 1 nothing says that the tag holds NDEF data. Without block 5
/// the message is cut, and the blocks after it keep their places.
#[test]
fn a_missing_block_hides_only_its_own_bytes() {
    for memory in [topaz_96(), topaz_512()] {
        let size = memory.len() as u16;
        let h0r1 = if size == 120 { "1148" } else { "124C" };
        for missing in [1, 2, 5, 0xD, 0x10] {
            let mut o = dump(&topaz(h0r1, size, &memory, &[missing]));
            assert!(o.marked(true).is_empty(), "block {missing} of {size}");
            assert_eq!(o.copies(&["blocks", "uid"])[0].1, CopyState::Same);
            assert_eq!(set(&mut o, &["blocks", "block_e", "lock_0"]), ["block 0x0 read-only"]);
            assert_eq!(o.at(&["blocks", "block_e"]), (112, 8));
            assert_eq!(o.there(&["blocks", "capability_container"]), missing != 1);
            if missing == 5 && size == 512 {
                assert_eq!(o.int(&["ndef", "0", "tlvs", "1", "value", "address"]), 120);
            }
        }
    }
}

#[test]
fn unread_digits_in_the_lock_bits_leave_the_otp_bits() {
    let json = topaz("1148", 120, &topaz_96(), &[]).replacen("\"0160000000000000\"", "\"01-0000000000000\"", 1);
    let mut o = dump(&json);
    assert!(o.marked(true).is_empty());
    assert!(o.unread(&["blocks", "block_e", "lock_1"]));
    assert_eq!(set(&mut o, &["blocks", "block_e", "lock_0"]), ["block 0x0 read-only"]);
    assert_eq!(o.bytes(&["blocks", "block_e", "otp"]), [0; 6]);
}

#[test]
fn other_sizes() {
    // Larger than a Topaz 512: block 0xF is bytes, and the NDEF data still goes
    // on at block 0x10.
    let mut m = topaz_512();
    m.resize(1024, 0);
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "unknown size, 1024 bytes");
    assert_eq!(o.at(&["blocks", "block_f"]), (120, 8));
    assert_eq!(o.at(&["blocks", "ndef_area_2"]), (128, 896));
    // Cut short at each block after the NDEF message, which ends in block 3.
    for blocks in 4..15 {
        bare(&topaz_96()[..blocks * 8]).is_clean();
    }
    let mut o = bare(&topaz_96()[..11]);
    o.is_clean();
    assert_eq!((o.count(&["blocks"]), o.at(&["rest"])), (1, (8, 3)));
    let mut o = bare(&vec![0; 4096]);
    o.is_clean();
    assert_eq!(o.count(&["blocks"]), 512);
}

#[test]
fn wrong_lengths_in_card_are_marked_and_a_wrong_uid_differs() {
    let json = topaz("1148", 120, &topaz_96(), &[]);
    assert_eq!(dump(&json.replacen("\"1148\"", "\"11\"", 1)).marked(false), ["bytes"]);
    assert_eq!(dump(&json.replacen("\"7800\"", "\"780000\"", 1)).marked(false), ["bytes"]);
    assert_eq!(dump(&json.replacen("\"01020304050625\"", "\"0102030405\"", 1)).marked(false), ["bytes"]);
    let mut o = dump(&json.replacen("\"01020304050625\"", "\"01020304050725\"", 1));
    assert_eq!(o.copies(&["blocks", "uid"]), [("Card.UID".to_string(), CopyState::Differs)]);
}

#[test]
fn the_memory_alone_reads_the_same() {
    let mut o = bare(&topaz_512());
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "Topaz 512");
    assert_eq!(o.word(&["ndef", "0", "tlvs", "2", "type"]), "NDEF Message");
    assert!(o.copies(&["blocks", "uid"]).is_empty());
}
