//! Proxmark3 EM4x50 dumps, read with the `proxmark-em4x50` template, and the
//! memory on its own.
//!
//! The sample collection has no EM4x50 dump, so every one here is synthetic,
//! written in the test with made-up numbers. No tag was read to make them.
//! The expected values are worked out by hand from the EM4450/EM4550 data
//! sheet, Rev. B, Fig. 5 and Fig. 6, with the sums in the comments.

const TEMPLATE: &str = "proxmark-em4x50";
const MEMORY_TEMPLATE: &str = "rfid-em4x50-memory";

use qubero_core::document::Document;
use qubero_core::eval::{CopyState, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const JSON: usize = 0;
const MEMORY: usize = 1;

/// A dump as the client writes it: `Card` as given, and each page under its
/// number. An empty page is left out.
fn dump(file_type: &str, card: &str, pages: &[&str]) -> String {
    let blocks: Vec<String> = pages.iter().enumerate().filter(|(_, p)| !p.is_empty()).map(|(i, p)| format!("\"{i}\":\"{p}\"")).collect();
    format!(r#"{{"Created":"proxmark3","FileType":"{file_type}","Card":{{{card}}},"blocks":{{{}}}}}"#, blocks.join(","))
}

struct Read {
    ev: Evaluator,
    d: Document<MemSource>,
    /// Where the memory starts: inside the dump, or the whole file.
    root: Vec<usize>,
}

/// The dump read with the template it is recognised as, which has to be
/// `TEMPLATE`.
fn open(json: String) -> Read {
    let bytes = json.into_bytes();
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, "dump.json"), Some(TEMPLATE));
    Read { ev: Evaluator::new(formats::template(TEMPLATE).unwrap()), d: Document::new(MemSource(bytes)), root: vec![MEMORY, 0] }
}

/// The memory on its own, with no dump around it.
fn bare(bytes: Vec<u8>) -> Read {
    Read { ev: Evaluator::new(formats::template(MEMORY_TEMPLATE).unwrap()), d: Document::new(MemSource(bytes)), root: vec![] }
}

fn bytes_of(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

impl Read {
    /// The path the names reach from the memory. A field read over bytes
    /// somewhere else has what is there as its one child: this steps into it.
    fn find(&mut self, names: &[&str]) -> Option<Vec<usize>> {
        let mut p = self.root.clone();
        for name in names {
            p = match name.parse::<usize>() {
                Ok(i) => [p, vec![i]].concat(),
                Err(_) => self.ev.child_named(&self.d, &p, name).unwrap()?,
            };
            while let Ok(n) = self.ev.node(&self.d, &p) {
                let inner = [p.as_slice(), &[0]].concat();
                if n.child_count != 1 || self.ev.node(&self.d, &inner).map_or(true, |i| i.name != n.name) {
                    break;
                }
                p = inner;
            }
        }
        Some(p)
    }

    fn path(&mut self, names: &[&str]) -> Vec<usize> {
        self.find(names).unwrap_or_else(|| panic!("no {names:?}"))
    }

    fn node(&mut self, names: &[&str]) -> NodeInfo {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
    }

    /// Whether the field is there and can be read.
    fn has(&mut self, names: &[&str]) -> bool {
        let Some(p) = self.find(names) else { return false };
        self.ev.node(&self.d, &p).is_ok_and(|n| !n.absent && n.problem.is_none())
    }

    fn int(&mut self, names: &[&str]) -> i128 {
        let n = self.node(names);
        n.value.as_int().unwrap_or_else(|| panic!("{names:?} is {:?}", n.value))
    }

    /// The name an enum gives its value.
    fn word(&mut self, names: &[&str]) -> String {
        match self.node(names).value {
            Value::Enum { name: Some(n), .. } => n,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    /// The field's bytes of the memory, as hex digits.
    fn hex(&mut self, names: &[&str]) -> String {
        match self.node(names).value {
            Value::Bytes { preview, .. } => preview.iter().map(|b| format!("{b:02X}")).collect(),
            other => panic!("{names:?} is {other:?}"),
        }
    }

    fn at(&mut self, names: &[&str]) -> (u64, u64) {
        let n = self.node(names);
        (n.offset_bits / 8, n.size_bits / 8)
    }

    fn holes(&mut self) -> Vec<(u64, u64)> {
        let facts = self.ev.joined_facts(&self.d, &[MEMORY]).unwrap().expect("a joined stream");
        assert_eq!(facts.slot, Some(4));
        assert!(facts.notes.is_empty(), "{facts:?}");
        facts.holes.iter().map(|h| (h.at, h.len)).collect()
    }

    /// Every field from the root of the file down that does not read, or
    /// whose check does not hold.
    fn failures(&mut self) -> Vec<String> {
        let mut out = vec![];
        self.walk(&[], "", &mut out);
        out
    }

    fn walk(&mut self, path: &[usize], under: &str, out: &mut Vec<String>) {
        let n = match self.ev.node(&self.d, path) {
            Ok(n) => n,
            Err(_) => return out.push(format!("{under}{path:?}")),
        };
        let name = format!("{under}/{}", n.name);
        match self.ev.valid_of(&self.d, path) {
            Ok(Some(v)) if !v.ok => out.push(name.clone()),
            Err(_) => out.push(name.clone()),
            _ if n.problem.is_some() => out.push(name.clone()),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            self.walk(&[path, &[i]].concat(), &name, out);
        }
    }

    /// The copies of the field in `Card`: the member's name and whether the
    /// two agree.
    fn copies(&mut self, names: &[&str]) -> Vec<(String, CopyState)> {
        let p = self.path(names);
        self.ev.copies(&self.d, &p).unwrap().into_iter().map(|c| (c.name, c.state)).collect()
    }

    /// The path of a member of `Card`, down to what its hex digits are read
    /// as.
    fn in_card(&mut self, member: &str) -> Vec<usize> {
        let card = self.ev.child_named(&self.d, &[JSON], "Card").unwrap().expect("a Card");
        let p = self.ev.child_named(&self.d, &card, member).unwrap().unwrap_or_else(|| panic!("no {member}"));
        [p, vec![0, 0]].concat()
    }
}

/// Words 4 to 6 need the password to be read, words 0 to 2 cannot be written.
///
/// The chip sends bit 0 of a word first, and the first bit is the top bit of
/// a byte in the dump, so each 8-bit number has its bits in the opposite
/// order: 4 = 00000100 is sent 00100000 = 20, 6 = 00000110 is sent 01100000 =
/// 60, 0 is 00, 2 = 00000010 is sent 01000000 = 40.
const PROTECTION: &str = "20600040";

/// The chip sends words 3 to 31, checks the password, does not read after
/// write, and has bit 18, the first user bit, set.
///
/// 3 = 00000011 is sent 11000000 = C0 and 31 = 00011111 is sent 11111000 =
/// F8. Then bits 16, 17, 18 = 1, 0, 1 and five 0 bits: 10100000 = A0.
const CONTROL: &str = "C0F8A000";

const SERIAL: &str = "0A0B0C0D";
const DEVICE_ID: &str = "1122AABB";
const CARD: &str = r#""Protection":"20600040","Config":"C0F8A000","Serial":"0A0B0C0D","UID":"1122AABB""#;

/// 34 words. Word n of the user data is n written twice in two bytes.
fn words() -> Vec<String> {
    let mut words: Vec<String> = (0..34).map(|n| format!("{n:02X}00{n:02X}FF")).collect();
    words[0] = "00000000".into();
    words[1] = PROTECTION.into();
    words[2] = CONTROL.into();
    words[32] = SERIAL.into();
    words[33] = DEVICE_ID.into();
    words
}

fn open_words(words: &[String], card: &str) -> Read {
    open(dump("EM4X50", card, &words.iter().map(|w| w.as_str()).collect::<Vec<_>>()))
}

fn check_settings(r: &mut Read) {
    assert_eq!(r.word(&["tag"]), "EM4x50");
    for (field, number) in [("first_read_protected", 4), ("last_read_protected", 6), ("first_write_inhibited", 0), ("last_write_inhibited", 2)] {
        assert_eq!(r.int(&["protection", field]), number, "{field}");
    }
    assert_eq!(r.int(&["control", "first_word_read"]), 3);
    assert_eq!(r.int(&["control", "last_word_read"]), 31);
    assert_eq!(r.word(&["control", "password_check"]), "on");
    assert_eq!(r.word(&["control", "read_after_write"]), "off");
    // Bit 18 is the first of the 14 bits sent.
    assert_eq!(r.int(&["control", "user_bits"]), 1 << 13);
    assert_eq!(r.hex(&["word_3"]), "030003FF");
    assert_eq!(r.at(&["word_31"]), (31 * 4, 4));
    assert_eq!((r.hex(&["serial"]), r.at(&["serial"])), (SERIAL.into(), (128, 4)));
    assert_eq!((r.hex(&["device_id"]), r.at(&["device_id"])), (DEVICE_ID.into(), (132, 4)));
}

#[test]
fn a_dump_reads_its_protection_and_control_words() {
    let mut r = open_words(&words(), CARD);
    assert_eq!(r.holes(), []);
    assert_eq!(r.failures(), Vec::<String>::new());
    check_settings(&mut r);
    assert!(!r.has(&["rest"]));
}

/// `Card` repeats words 1, 2, 32 and 33, and its settings read the same way.
#[test]
fn the_card_members_are_copies() {
    let mut r = open_words(&words(), CARD);
    for (field, member) in [("protection", "Card.Protection"), ("control", "Card.Config"), ("serial", "Card.Serial"), ("device_id", "Card.UID")] {
        assert_eq!(r.copies(&[field]), [(member.to_string(), CopyState::Same)], "{field}");
    }
    let config = r.in_card("Config");
    let last = r.ev.child_named(&r.d, &config, "last_word_read").unwrap().unwrap();
    assert_eq!(r.ev.node(&r.d, &last).unwrap().value.as_int(), Some(31));
    // A word edited in `blocks` and not in `Card`.
    let mut changed = words();
    changed[32] = "0A0B0C0E".into();
    let mut r = open_words(&changed, CARD);
    assert_eq!(r.copies(&["serial"]), [("Card.Serial".to_string(), CopyState::Differs)]);
    assert_eq!(r.copies(&["device_id"]), [("Card.UID".to_string(), CopyState::Same)]);
}

#[test]
fn a_missing_word_is_a_hole_and_the_rest_read() {
    for gone in [2, 20, 33] {
        let mut some = words();
        some[gone] = String::new();
        let mut r = open_words(&some, "");
        assert_eq!(r.holes(), [(gone as u64 * 4, 4)], "without {gone}");
        assert_eq!(r.int(&["protection", "first_read_protected"]), 4, "without {gone}");
        assert_eq!(r.hex(&["word_31"]), "1F001FFF", "without {gone}");
        assert_eq!(r.has(&["device_id"]), gone != 33, "without {gone}");
        assert_eq!(r.has(&["control", "last_word_read"]), gone != 2);
    }
}

/// `--` is a byte that could not be read. The other bytes of the word, and
/// the words after it, still read.
#[test]
fn an_unread_byte_hides_only_its_own_field() {
    let mut some = words();
    some[1] = "20--0040".into();
    some[2] = "--F8A000".into();
    let mut r = open_words(&some, "");
    assert!(!r.has(&["protection", "last_read_protected"]));
    assert_eq!(r.int(&["protection", "first_read_protected"]), 4);
    assert_eq!(r.int(&["protection", "last_write_inhibited"]), 2);
    assert!(!r.has(&["control", "first_word_read"]));
    assert_eq!(r.int(&["control", "last_word_read"]), 31);
    assert_eq!(r.word(&["control", "password_check"]), "on");
    assert_eq!(r.hex(&["word_3"]), "030003FF");
    // No mark on the last word for the first one being unknown.
    let p = r.path(&["control", "last_word_read"]);
    let mark = r.ev.valid_of(&r.d, &p);
    assert!(matches!(&mark, Ok(None)) || mark.as_ref().is_ok_and(|v| v.as_ref().is_some_and(|v| v.ok)), "{mark:?}");
}

/// Word numbers past 33, the last word.
#[test]
fn a_control_word_with_impossible_word_numbers_is_marked() {
    // 34 = 00100010 is sent 01000100 = 44, and 33 = 00100001 is sent 84.
    for (control, field) in [("44840000", "first_word_read"), ("C0440000", "last_word_read")] {
        let mut some = words();
        some[2] = control.into();
        let mut r = open_words(&some, "");
        for number in ["first_word_read", "last_word_read"] {
            let p = r.path(&["control", number]);
            assert_eq!(r.ev.valid_of(&r.d, &p).unwrap().unwrap().ok, number != field, "{control} {number}");
        }
    }
}

#[test]
fn a_member_of_card_of_the_wrong_length_is_marked() {
    let mut r = open_words(&words(), r#""Config":"C0F8A0","UID":"1122AABB""#);
    let p = [r.in_card("Config"), vec![0]].concat();
    assert_eq!(r.ev.valid_of(&r.d, &p).unwrap().unwrap().text, "Fails the check: Config should be 4 bytes (8 hex digits)");
    check_settings(&mut r);
}

#[test]
fn words_past_the_last_are_rest() {
    let mut more = words();
    more.push("DEADBEEF".into());
    let mut r = open_words(&more, CARD);
    assert_eq!(r.at(&["rest"]), (136, 4));
    check_settings(&mut r);
}

#[test]
fn the_memory_template_reads_bare_bytes() {
    let bytes = bytes_of(&words().concat());
    let mut r = bare(bytes.clone());
    assert_eq!(r.failures(), Vec::<String>::new());
    check_settings(&mut r);
    // Fewer bytes than an EM4x50 has are words with no names.
    let mut r = bare(bytes[..42].to_vec());
    assert_eq!(r.failures(), Vec::<String>::new());
    assert_eq!(r.node(&["blocks"]).child_count, 10);
    assert_eq!(r.at(&["rest"]), (40, 2));
}
