//! Proxmark3 LEGIC Prime dumps, read with the `proxmark-legic` template.
//!
//! Every dump here is synthetic: made in the test, with made-up IDs and data,
//! from the layout in the module doc of `formats/rfid/legic.rs`. No card was
//! read to make them, and the sample collection has no LEGIC Prime dump.

use qubero_core::document::Document;
use qubero_core::eval::{CopyState, EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const DUMP: &str = "proxmark-legic";
const MEMORY: &str = "rfid-legic-memory";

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
// Made-up cards

/// CRC-8/LEGIC, a bit at a time: polynomial 0x63 reflected, initial value
/// 0x55, and the bits of the result reversed.
fn crc(bytes: &[u8]) -> u8 {
    let mut c = 0x55u8;
    for b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 == 1 { 0xC6 } else { 0 };
        }
    }
    c.reverse_bits()
}

const UID: [u8; 4] = [0x5A, 0x01, 0x02, 0x03];

/// One segment without the XOR: its header, with the CRC, then its data.
/// `flags` is the high half of header byte 1 (bit 6 valid, bit 7 last), and
/// `protection` is header byte 3.
fn segment(flags: u8, wrp: u8, protection: u8, data: &[u8]) -> Vec<u8> {
    let len = data.len() + 5;
    let mut s = vec![len as u8, flags | (len >> 8) as u8, wrp, protection];
    s.push(crc(&[&UID[..], &s].concat()));
    s.extend(data);
    s
}

/// A segmented card of `size` bytes, without the XOR.
fn plain_card(size: usize, segments: &[Vec<u8>]) -> Vec<u8> {
    let mut m = UID.to_vec();
    m.push(crc(&UID));
    m.extend([0x60, 0xEA, 0x9F, 0xFF, 0, 0, 0, 0x11]);
    // The backup: segment 1, not dirty, and a copy of its header.
    m.push(1);
    m.extend(segments.first().map_or(vec![0; 5], |s| s[..5].to_vec()));
    m.push(0);
    m.extend([0, 0]);
    assert_eq!(m.len(), 22);
    m.extend(segments.concat());
    assert!(m.len() <= size);
    m.resize(size, 0);
    m
}

/// The same bytes as the card stores them.
fn stored(plain: &[u8]) -> Vec<u8> {
    plain.iter().enumerate().map(|(i, b)| if i < 22 { *b } else { b ^ plain[4] }).collect()
}

/// Two segments: the first valid, with a 4-byte stamp and 8 bytes of data, the
/// second deleted and the last, which no reader without its 2-byte stamp reads.
fn two_segments() -> Vec<Vec<u8>> {
    vec![
        segment(0x40, 5, 0x40, &[0x5B, 0xAD, 0xC0, 0xDE, 1, 2, 3, 4, 5, 6, 7, 8]),
        segment(0x80, 2, 0xA0, &[0x00, 0x77, 9, 9]),
    ]
}

fn v2(memory: &[u8], missing: &[usize]) -> String {
    format!(r#"{{"Created": "proxmark3", "FileType": "legic v2", "Card": {{"UID": "{}"}}, "blocks": {{{}}}}}"#, hex(&UID), blocks(memory, 16, missing))
}

/// The check value CRC-8/LEGIC is catalogued with.
#[test]
fn the_crc_made_here_has_the_catalogued_check_value() {
    assert_eq!(crc(b"123456789"), 0xC6);
}

/// Segment headers of the two segments, worked out by hand from the paper:
/// 12 data bytes and a 5-byte header make 17 (0x11), and bytes 22 to 38 are
/// the first segment, so the second starts at 39.
fn has_the_two_segments(o: &mut Open) {
    assert_eq!(o.word(&["kind"]), "segmented data card");
    assert_eq!(o.int(&["dcf"]), 60000);
    assert_eq!(o.count(&["segments"]), 2);
    let first = |f: &'static str| ["segments", "0", f];
    assert_eq!(o.at(&first("stored_length")), (22, 2));
    assert_eq!(o.int(&first("length")), 17);
    assert_eq!(o.word(&first("state")), "valid");
    assert_eq!(o.word(&first("last")), "more segments follow");
    assert_eq!((o.int(&first("wrp")), o.int(&first("wrc"))), (5, 4));
    assert_eq!(o.word(&first("rd")), "any reader may read");
    let stamp: Vec<i128> = ["0", "1", "2", "3"].iter().map(|i| o.int(&["segments", "0", "stamp", i])).collect();
    assert_eq!(stamp, [0x5B, 0xAD, 0xC0, 0xDE]);
    assert_eq!(o.at(&first("data")), (27, 12));
    let second = |f: &'static str| ["segments", "1", f];
    assert_eq!(o.at(&second("stored_length")), (39, 2));
    assert_eq!(o.word(&second("state")), "deleted");
    assert_eq!(o.word(&second("last")), "last segment");
    assert_eq!(o.word(&second("rd")), "only readers with the stamp may read");
    assert_eq!(o.count(&["segments", "1", "stamp"]), 2);
    assert_eq!(o.int(&["segments", "1", "stamp", "0"]), 0);
    assert_eq!(o.at(&["after_segments"]).0, 48);
}

#[test]
fn a_mim256_dump_reads_with_the_xor_on() {
    let memory = stored(&plain_card(256, &two_segments()));
    let mut o = dump(&v2(&memory, &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "LEGIC Prime MIM256");
    assert_eq!(o.word(&["segment_encoding"]), "XORed with the UID's CRC");
    has_the_two_segments(&mut o);
    assert_eq!(o.int(&["uid", "manufacturer_code"]), 0x5A);
    assert_eq!(o.int(&["uid_crc"]), i128::from(crc(&UID)));
    assert_eq!(o.int(&["backup", "segment_number"]), 1);
    // The data is as the file has it.
    assert_eq!(o.bytes(&["segments", "0", "data"])[0], 0x5B ^ crc(&UID));
    assert_eq!(o.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Same)]);
}

#[test]
fn a_dump_saved_with_the_xor_undone_is_told_apart() {
    let mut o = dump(&v2(&plain_card(256, &two_segments()), &[]));
    o.is_clean();
    assert_eq!(o.word(&["segment_encoding"]), "XOR undone");
    has_the_two_segments(&mut o);
    assert_eq!(o.bytes(&["segments", "0", "data"])[0], 0x5B);
}

/// A header with a 12-bit length: 0x12C bytes, with the high 4 bits in the
/// low half of byte 1.
#[test]
fn a_mim1024_card_has_segments_longer_than_255_bytes() {
    let card = plain_card(1024, &[segment(0x40, 0, 0, &[7; 0x12C - 5]), segment(0xC0, 0, 0, &[8; 3])]);
    for memory in [stored(&card), card] {
        let mut o = dump(&format!(r#"{{"FileType": "legic", "raw": "{}"}}"#, hex(&memory)));
        o.is_clean();
        assert_eq!(o.word(&["tag"]), "LEGIC Prime MIM1024");
        assert_eq!(o.int(&["segments", "0", "length"]), 0x12C);
        assert_eq!(o.at(&["segments", "1", "stored_length"]).0, 22 + 0x12C);
        assert!(!o.there(&["segments", "0", "stamp"]));
        assert_eq!(o.count(&["segments"]), 2);
    }
}

/// A MIM22 tag has no room for segments. This one is a master token: a SAM63
/// (type 0x31, and OLE set) for the stamp 5B AD C0 DE, so byte 6 is
/// 0xFC - 4 = 0xF8 and byte 7 is 0x44.
#[test]
fn a_mim22_master_token() {
    let mut m = UID.to_vec();
    m.push(crc(&UID));
    m.extend([0xB1, 0xF8, 0x44, 0x5B, 0xAD, 0xC0, 0xDE]);
    m.resize(21, 0);
    m.push(crc(&[&UID[..], &[0xF8, 0xB1, 0x44, 0x5B, 0xAD, 0xC0, 0xDE]].concat()));
    let mut o = dump(&v2(&m, &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "LEGIC Prime MIM22");
    assert_eq!(o.word(&["kind"]), "master token");
    assert_eq!(o.word(&["master_token", "token_type"]), "SAM63, adds a stamp to a reader");
    assert_eq!(o.int(&["master_token", "ole"]), 1);
    assert_eq!(o.bytes(&["master_token", "stamp"]), [0x5B, 0xAD, 0xC0, 0xDE]);
    assert_eq!(o.int(&["master_token", "protection", "wrc"]), 4);
    assert_eq!(o.int(&["master_token", "protection", "wrp"]), 4);
    assert_eq!(o.at(&["master_token", "crc"]), (21, 1));
    assert!(!o.there(&["dcf"]) && !o.there(&["segments"]) && !o.there(&["data"]));
}

#[test]
fn a_new_tag_and_an_unsegmented_card() {
    let mut m = UID.to_vec();
    m.push(crc(&UID));
    m.extend([0xFF, 0xFF]);
    m.resize(256, 0);
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["kind"]), "new tag");
    assert_eq!(o.at(&["data"]), (7, 249));
    m[5..10].copy_from_slice(&[0x60, 0xEA, 0x82, 0x12, 0x34]);
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["kind"]), "unsegmented data card");
    assert_eq!(o.int(&["protection", "wrp"]), 2);
    assert_eq!(o.word(&["protection", "rd"]), "only readers with the stamp may read");
    assert_eq!(o.at(&["data"]), (8, 248));
    // A DCF above every data card's and below every token's.
    m[6] = 0xEC;
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["kind"]), "not known");
    assert_eq!(o.at(&["data"]), (7, 249));
}

#[test]
fn wrong_crcs_are_marked() {
    let mut m = stored(&plain_card(256, &two_segments()));
    m[4 + 22] ^= 1;
    let mut o = dump(&v2(&m, &[]));
    assert_eq!(o.marked(false), ["crc"]);
    // The length still says the XOR is on.
    has_the_two_segments(&mut o);
    let mut m = plain_card(256, &two_segments());
    m[4] ^= 1;
    let mut o = dump(&v2(&m, &[]));
    assert_eq!(o.marked(false), ["uid_crc"]);
    assert_eq!(o.word(&["segment_encoding"]), "XOR undone");
    has_the_two_segments(&mut o);
}

/// The UID and byte 4 disagree. When byte 4 is the wrong one, the key comes from
/// the UID, with the XOR on too. When a UID byte is the wrong one, the first
/// segment's CRC holds with byte 4 and not with the UID's CRC.
#[test]
fn a_wrong_uid_crc_and_a_wrong_uid_leave_the_segments() {
    for plain in [false, true] {
        for byte in [4, 2] {
            let mut m = plain_card(256, &two_segments());
            if !plain {
                m = stored(&m);
            }
            m[byte] ^= 1;
            let mut o = bare(&m);
            assert_eq!(o.marked(false), ["uid_crc"]);
            assert_eq!(o.int(&["xor_key"]), i128::from(crc(&UID)));
            has_the_two_segments(&mut o);
        }
    }
}

/// Byte 22 is 0x05 with the XOR undone, and the UID is picked so that its CRC is
/// 0x80: the length fits the memory both ways, and the CRC holds neither way.
#[test]
fn a_damaged_first_header_is_marked_when_the_xor_cannot_be_told() {
    let uid = (0..=255u8).map(|b| [0x5A, 1, 2, b]).find(|uid| crc(uid) == 0x80).unwrap();
    let mut m = uid.to_vec();
    m.push(0x80);
    m.extend([0x60, 0xEA, 0x9F, 0xFF, 0, 0, 0, 0x11]);
    m.extend([0; 9]);
    m.extend([0x05, 0x40, 0, 0, 0x55]);
    m.resize(256, 0);
    assert!([0, 0x80].iter().all(|k| crc(&[&uid[..], &[5 ^ k, 0x40 ^ k, *k, *k]].concat()) != 0x55 ^ k));
    let mut o = bare(&m);
    assert_eq!(o.marked(false), ["segment_encoding"]);
    assert_eq!(o.word(&["segment_encoding"]), "not known");
    assert_eq!(o.at(&["data"]), (22, 234));
}

/// The tag has 00 in bytes that were never written, and the UID's CRC in bytes
/// where a reader wrote zeroes. Neither is a segment.
#[test]
fn a_segmented_card_with_no_segments_is_not_marked() {
    for fill in [0, crc(&UID)] {
        let mut m = plain_card(256, &[]);
        m[22..].fill(fill);
        let mut o = bare(&m);
        o.is_clean();
        assert_eq!(o.word(&["segment_encoding"]), "no segments on the card");
        assert!(!o.there(&["segments"]));
        assert_eq!(o.at(&["data"]), (22, 234));
    }
}

/// A `-` digit in each byte of the marker and of the two segment headers. The
/// segment's length, and so the next segment, needs its first two bytes alone.
#[test]
fn an_unread_byte_hides_what_that_byte_says() {
    for memory in [stored(&plain_card(256, &two_segments())), plain_card(256, &two_segments())] {
        for byte in [4, 5, 6, 7, 8, 9, 12, 13, 20, 24, 25, 26, 30, 41, 42, 43] {
            let at = byte % 16 * 2;
            let line = hex(&memory[byte / 16 * 16..byte / 16 * 16 + 16]);
            let cut = format!("{}-{}", &line[..at], &line[at + 1..]);
            let mut o = dump(&v2(&memory, &[]).replacen(&format!("\"{line}\""), &format!("\"{cut}\""), 1));
            assert!(o.marked(true).is_empty(), "byte {byte}");
            assert_eq!(o.word(&["kind"]), "segmented data card", "byte {byte}");
            assert_eq!(o.count(&["segments"]), 2, "byte {byte}");
            assert_eq!(o.at(&["segments", "1", "data"]), (44, 4), "byte {byte}");
            let hidden = [(24, "0", "wrp"), (25, "0", "wrc"), (25, "0", "rd"), (26, "0", "crc"), (41, "1", "wrp"), (42, "1", "wrc"), (43, "1", "crc")];
            for (at, segment, field) in hidden {
                assert_eq!(o.unread(&["segments", segment, field]), byte == at, "{field} of segment {segment}, byte {byte}");
            }
        }
    }
}

#[test]
fn a_length_that_runs_past_the_memory_is_marked_and_ends_the_list() {
    let mut segments = two_segments();
    let mut long = vec![0xFF, 0x4F, 0, 0];
    long.push(crc(&[&UID[..], &long].concat()));
    segments.insert(1, long);
    let mut o = dump(&v2(&stored(&plain_card(256, &segments)), &[]));
    assert_eq!(o.marked(false), ["length"]);
    assert_eq!(o.count(&["segments"]), 2);
    assert_eq!(o.int(&["segments", "1", "length"]), 0xFFF);
    assert_eq!(o.at(&["segments", "1", "data"]), (44, 212));
    // Shorter than its own header.
    segments[1] = vec![4, 0x40, 0, 0, crc(&[&UID[..], &[4, 0x40, 0, 0]].concat())];
    let mut o = dump(&v2(&stored(&plain_card(256, &segments)), &[]));
    assert_eq!(o.marked(false), ["length"]);
    assert_eq!(o.count(&["segments"]), 2);
    assert_eq!(o.at(&["after_segments"]), (44, 212));
}

/// Segments of 5 bytes with nothing in them, one after another to the end of
/// the card: the list ends at 127 segments, the most the backup area can
/// number.
#[test]
fn the_list_of_segments_ends_at_127() {
    let many = vec![segment(0x40, 0, 0, &[]); 200];
    let mut o = bare(&stored(&plain_card(1024, &many)));
    o.is_clean();
    assert_eq!(o.count(&["segments"]), 127);
    assert_eq!(o.at(&["after_segments"]), (22 + 127 * 5, 1024 - 22 - 127 * 5));
}

/// Block 2 (bytes 32 to 47) has the rest of the first segment and all the
/// second one's header. Without it, the first segment keeps its place.
#[test]
fn a_missing_block_hides_only_its_own_bytes() {
    let memory = stored(&plain_card(256, &two_segments()));
    let mut o = dump(&v2(&memory, &[2]));
    assert!(o.marked(true).is_empty());
    assert_eq!(o.count(&["segments"]), 1);
    assert_eq!(o.int(&["segments", "0", "length"]), 17);
    assert_eq!(o.at(&["after_segments"]).0, 39);
    // Without block 1 there is no segment header. Block 0 reads as before.
    let mut o = dump(&v2(&memory, &[1]));
    assert!(o.marked(true).is_empty());
    assert_eq!(o.word(&["kind"]), "segmented data card");
    assert_eq!(o.word(&["segment_encoding"]), "not known");
    assert!(!o.there(&["segments"]));
    assert!(o.unread(&["unused"]));
    assert_eq!(o.int(&["uid_crc"]), i128::from(crc(&UID)));
}

/// The UID's CRC is the byte every segment byte is XORed with. A dump that
/// has `-` for it still has the UID, which gives the same byte.
#[test]
fn an_unread_uid_crc_is_worked_out_from_the_uid() {
    let json = v2(&stored(&plain_card(256, &two_segments())), &[]);
    let start = format!("\"{}", hex(&[&UID[..], &[crc(&UID)]].concat()));
    let cut = json.replacen(&start, &format!("\"{}--", hex(&UID)), 1);
    assert_ne!(json, cut);
    let mut o = dump(&cut);
    assert!(o.marked(true).is_empty());
    assert!(o.unread(&["uid_crc"]));
    has_the_two_segments(&mut o);
}

/// One unread digit in the DCF's low byte leaves the kind of card known from
/// the two bytes after the DCF.
#[test]
fn an_unread_dcf_leaves_the_card_segmented() {
    let json = v2(&stored(&plain_card(256, &two_segments())), &[]).replacen("60EA9FFF", "6-EA9FFF", 1);
    let mut o = dump(&json);
    assert!(o.marked(true).is_empty());
    assert!(o.unread(&["dcf"]));
    assert_eq!(o.word(&["kind"]), "segmented data card");
    assert_eq!(o.count(&["segments"]), 2);
}

/// A dump that ends early has the layout it would have had, and its tag is
/// not named. Below 22 bytes, or above 1024, it is plain blocks.
#[test]
fn other_sizes() {
    let mut o = dump(&v2(&stored(&plain_card(256, &two_segments()))[..240], &[]));
    o.is_clean();
    assert_eq!(o.word(&["tag"]), "unknown size, 240 bytes");
    has_the_two_segments(&mut o);
    let mut o = bare(&[1; 20]);
    o.is_clean();
    assert_eq!((o.count(&["blocks"]), o.at(&["rest"])), (1, (16, 4)));
    let mut o = bare(&vec![0; 2048]);
    o.is_clean();
    assert_eq!(o.count(&["blocks"]), 128);
}

#[test]
fn a_card_uid_that_differs_or_has_the_wrong_length() {
    let json = v2(&stored(&plain_card(256, &two_segments())), &[]);
    let card = format!("\"UID\": \"{}\"", hex(&UID));
    let mut o = dump(&json.replacen(&card, "\"UID\": \"5A010204\"", 1));
    assert_eq!(o.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Differs)]);
    let mut o = dump(&json.replacen(&card, "\"UID\": \"5A0102\"", 1));
    assert_eq!(o.marked(false), ["bytes"]);
}

#[test]
fn the_memory_alone_reads_the_same() {
    let mut o = bare(&stored(&plain_card(256, &two_segments())));
    o.is_clean();
    has_the_two_segments(&mut o);
    assert!(o.copies(&["uid"]).is_empty());
}
