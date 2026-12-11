//! Proxmark3 Hitag 1, 2, S and µ dumps, read with the `proxmark-hitag`
//! template, and the memory on its own.
//!
//! The sample collection has no Hitag dump, so every one here is synthetic,
//! written in the test with made-up IDs. No tag was read to make them. The
//! settings are bytes the data sheets print, or worked out from them by hand
//! in the comments. The EM4100 and FDX-B IDs were worked out apart from the
//! template; the sums are in the comments.

const TEMPLATE: &str = "proxmark-hitag";
const MEMORY_TEMPLATE: &str = "rfid-hitag-memory";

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

/// The EM4100 ID 1A2B3C4D5E: nine 1 bits, then each hex digit with its even
/// parity bit, then the parity of the 4 columns, then a 0.
///
/// 111111111 00011 10100 00101 10111 00110 11000 01001 11011 01010 11101 1111 0
const EM4100: [&str; 2] = ["FF8E85B9", "B09DABBE"];
const EM4100_ID: i128 = 0x1A_2B3C_4D5E;

/// An FDX-B animal tag: country 999 (a test tag), national ID 123456789012,
/// CRC B70B (CRC-16/KERMIT of the 8 data bytes).
///
/// It starts 0000000000 1, then the low byte of the ID, 0x14, least
/// significant bit first with a 1 after it: 00101000 1.
const FDX_B: [&str; 4] = ["0025158C", "CDF6779F", "80407A1E", "D8040201"];

const USER: [&str; 4] = ["11111111", "22222222", "33333333", "44444444"];

fn none() -> Vec<String> {
    vec![]
}

fn check_em4100(r: &mut Read, at: u64) {
    assert_eq!(r.word(&["emulation", "emulates"]), "EM4100");
    assert_eq!(r.int(&["emulation", "credential", "id"]), EM4100_ID);
    assert_eq!(r.at(&["emulation", "credential"]), (at, 8));
}

fn check_fdx_b(r: &mut Read, at: u64) {
    assert_eq!(r.word(&["emulation", "emulates"]), "FDX-B (animal tag)");
    assert_eq!(r.int(&["emulation", "credential", "country"]), 999);
    assert_eq!(r.int(&["emulation", "credential", "national_id"]), 123_456_789_012);
    assert_eq!(r.int(&["emulation", "credential", "crc"]), 0xB70B);
    assert_eq!(r.at(&["emulation", "credential"]), (at, 16));
}

// ---------------------------------------------------------------------------
// Hitag 2

/// A Hitag 2 with the password and key it is delivered with (data sheet 5.3)
/// and a configuration byte: page 1 password 4D494B52 or key low 4D494B52,
/// page 2 reserved bytes then key high 4F4E, page 3 password TAG AA4854.
fn hitag_2(configuration: &str, user: [&str; 4]) -> Vec<String> {
    let mut pages: Vec<String> = ["01020304", "4D494B52", "00004F4E"].map(String::from).into();
    pages.push(format!("{configuration}AA4854"));
    pages.extend(user.map(String::from));
    pages
}

fn open_2(pages: &[String]) -> Read {
    let card = format!(r#""UID":"01020304","Config":"{}","Blocks":8"#, pages[3]);
    open(dump("hitag2", &card, &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
}

/// The five values the data sheet gives for the configuration byte.
#[test]
fn the_standard_hitag_2_configurations() {
    for (byte, mode, authentication) in [
        ("06", "Hitag 2", "password mode"),
        ("0E", "Hitag 2", "crypto mode"),
        ("02", "public mode A", "password mode"),
        ("00", "public mode B", "password mode"),
        ("04", "public mode C", "password mode"),
    ] {
        let mut r = open_2(&hitag_2(byte, USER));
        assert_eq!(r.failures(), none(), "{byte}");
        assert_eq!(r.holes(), [], "{byte}");
        assert_eq!(r.word(&["tag"]), "Hitag 2");
        assert_eq!(r.hex(&["uid"]), "01020304");
        assert_eq!(r.word(&["configuration", "mode"]), mode, "{byte}");
        assert_eq!(r.word(&["configuration", "authentication"]), authentication, "{byte}");
        assert_eq!(r.word(&["configuration", "coding"]), "Manchester", "{byte}");
        for lock in ["pages_1_and_2", "page_3", "pages_4_and_5", "pages_6_and_7"] {
            assert_eq!(r.word(&["configuration", lock]), "read/write", "{byte} {lock}");
        }
        assert_eq!(r.hex(&["configuration", "password_tag"]), "AA4854");
        assert_eq!((r.hex(&["page_7"]), r.at(&["page_7"])), ("44444444".into(), (28, 4)));
        assert!(!r.has(&["rest"]));
        // The user pages here are no ID, whatever the mode.
        assert_eq!(r.word(&["emulation", "emulates"]), "none", "{byte}");
        let crypto = byte == "0E";
        assert_eq!(r.has(&["password"]), !crypto);
        assert_eq!(r.has(&["key"]), crypto);
        if crypto {
            assert_eq!(r.int(&["key"]), 0x4F4E_4D49_4B52);
            assert_eq!(r.hex(&["key_low"]), "4D494B52");
            assert_eq!((r.hex(&["key_high"]), r.at(&["key_high"])), ("4F4E".into(), (10, 2)));
        } else {
            assert_eq!(r.hex(&["password"]), "4D494B52");
        }
    }
}

/// Each lock bit on its own, from the figure in data sheet 5.2.3: bit 7 pages
/// 1 and 2, bit 6 page 3, bit 5 pages 4 and 5, bit 4 pages 6 and 7, bit 0
/// biphase.
#[test]
fn each_bit_of_the_hitag_2_configuration() {
    for (byte, field, word) in [
        ("86", "pages_1_and_2", "locked"),
        ("46", "page_3", "read-only"),
        ("26", "pages_4_and_5", "read-only"),
        ("16", "pages_6_and_7", "read-only"),
        ("07", "coding", "biphase"),
    ] {
        let mut r = open_2(&hitag_2(byte, USER));
        assert_eq!(r.word(&["configuration", field]), word);
        let others = ["pages_1_and_2", "page_3", "pages_4_and_5", "pages_6_and_7"].into_iter().filter(|f| *f != field);
        for other in others {
            assert_eq!(r.word(&["configuration", other]), "read/write", "{byte} {other}");
        }
    }
}

#[test]
fn a_hitag_2_in_a_public_mode_shows_the_id_it_sends() {
    let mut r = open_2(&hitag_2("02", [EM4100[0], EM4100[1], "00000000", "00000000"]));
    assert_eq!(r.failures(), none());
    check_em4100(&mut r, 16);
    let mut r = open_2(&hitag_2("00", FDX_B));
    assert_eq!(r.failures(), none());
    check_fdx_b(&mut r, 16);
    // The same pages in password mode are only user data.
    let mut r = open_2(&hitag_2("06", FDX_B));
    assert_eq!(r.word(&["emulation", "emulates"]), "none");
}

#[test]
fn a_missing_hitag_2_page_is_a_hole_and_the_rest_read() {
    for gone in 0..8 {
        let mut pages = hitag_2("02", [EM4100[0], EM4100[1], USER[2], USER[3]]);
        pages[gone].clear();
        let mut r = open(dump("hitag2", "", &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()));
        assert_eq!(r.holes(), [(gone as u64 * 4, 4)], "without {gone}");
        assert_eq!(r.word(&["tag"]), "Hitag 2");
        assert_eq!(r.has(&["uid"]), gone != 0);
        assert_eq!(r.has(&["configuration", "mode"]), gone != 3);
        assert_eq!(r.has(&["page_7"]), gone != 7);
        assert_eq!(r.has(&["page_6"]), gone != 6);
        // Which of the two page 1 holds is in page 3.
        assert_eq!(r.has(&["password"]), gone != 1 && gone != 3, "without {gone}");
        assert_eq!(r.has(&["page_1"]), gone == 3, "without {gone}");
        let sent = if [3, 4, 5].contains(&gone) { "none" } else { "EM4100" };
        assert_eq!(r.word(&["emulation", "emulates"]), sent, "without {gone}");
    }
}

/// An unread byte of the password leaves the configuration byte, and one of
/// the key leaves the rest of the key.
#[test]
fn unread_bytes_of_a_hitag_2() {
    let mut pages = hitag_2("0E", USER);
    pages[3] = "0E--4854".into();
    pages[2] = "00004F--".into();
    let mut r = open(dump("hitag2", "", &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()));
    assert_eq!(r.word(&["configuration", "authentication"]), "crypto mode");
    assert_eq!(r.hex(&["key_low"]), "4D494B52");
    assert!(!r.has(&["key"]));
    assert_eq!(r.hex(&["page_4"]), "11111111");
    pages[3] = "--AA4854".into();
    let mut r = open(dump("hitag2", "", &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()));
    assert!(!r.has(&["configuration", "mode"]));
    assert_eq!(r.hex(&["configuration", "password_tag"]), "AA4854");
    assert_eq!(r.hex(&["page_1"]), "4D494B52");
    assert_eq!(r.hex(&["page_7"]), "44444444");
}

#[test]
fn a_hitag_2_card_repeats_pages_0_and_3() {
    let mut r = open_2(&hitag_2("0E", USER));
    assert_eq!(r.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Same)]);
    assert_eq!(r.copies(&["configuration"]), [("Card.Config".to_string(), CopyState::Same)]);
    let pages = hitag_2("0E", USER);
    let mut r = open(dump("hitag2", r#""UID":"01020305","Config":"0EAA48""#, &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()));
    assert_eq!(r.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Differs)]);
    let p = [r.in_card("Config"), vec![0]].concat();
    assert_eq!(r.ev.valid_of(&r.d, &p).unwrap().unwrap().text, "Fails the check: Config should be 4 bytes (8 hex digits)");
}

// ---------------------------------------------------------------------------
// Hitag S

fn open_s(pages: &[&str]) -> Read {
    let card = match pages.get(1) {
        Some(config) if pages.len() >= 8 => format!(r#""UID":"{}","Config":"{config}","Blocks":{}"#, pages[0], pages.len()),
        _ => format!(r#""UID":"{}","Blocks":{}"#, pages[0], pages.len()),
    };
    open(dump("hitags", &card, pages))
}

/// A Hitag S 256 as data sheet 8.2.2 delivers it: page 1 is AA 00 00 CON0 and
/// pages 2 and 3 are 4E4F5448 and 524B494D, each printed most significant
/// byte first, so the other way round in the dump.
#[test]
fn a_hitag_s_256_as_delivered() {
    let mut r = open_s(&["010203E4", "010000AA", "48544F4E", "4D494B52", USER[0], USER[1], USER[2], USER[3]]);
    assert_eq!(r.failures(), none());
    assert_eq!(r.holes(), []);
    assert_eq!(r.word(&["tag"]), "Hitag S 256");
    assert_eq!(r.hex(&["uid"]), "010203E4");
    for (field, word) in [
        ("memory_type", "256 bits"),
        ("authentication", "plain mode"),
        ("ttf_mode", "off"),
        ("ttf_data_rate", "4 kbit/s"),
        ("ttf_coding", "Manchester"),
        ("configuration_lock", "read/write"),
        ("key_lock", "read/write"),
    ] {
        assert_eq!(r.word(&["configuration", field]), word, "{field}");
    }
    assert_eq!(r.int(&["configuration", "read_only_pages"]), 0);
    assert_eq!(r.int(&["configuration", "reserved"]), 0xAA);
    assert!(!r.has(&["configuration", "password_high"]));
    assert_eq!(r.hex(&["page_2"]), "48544F4E");
    assert_eq!(r.hex(&["page_3"]), "4D494B52");
    assert_eq!(r.at(&["page_7"]), (28, 4));
    assert!(!r.has(&["pages_8_to_63"]) && !r.has(&["rest"]));
    assert_eq!(r.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Same)]);
    assert_eq!(r.copies(&["configuration"]), [("Card.Config".to_string(), CopyState::Same)]);
}

/// A Hitag S 2048 in authentication mode with everything locked.
///
/// CON0 = 02: memory type 2. CON1 = 11101011 = EB: AUT 1, TTFC 1 (biphase),
/// TTFDR 10 (2 kbit/s), TTFM 10 (pages 4 to 7), LCON 1, LKP 1. CON2 = 81:
/// LCK7 (pages 4 and 5) and LCK0 (pages 48 to 63).
#[test]
fn a_hitag_s_2048_in_authentication_mode_sending_fdx_b() {
    let mut pages = vec!["010203E4", "02EB81AA", "48544F4E", "4D494B52", FDX_B[0], FDX_B[1], FDX_B[2], FDX_B[3]];
    pages.resize(63, "00000000");
    pages.push("3F3F3F3F");
    let mut r = open_s(&pages);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag S 2048");
    for (field, word) in [
        ("memory_type", "2048 bits"),
        ("authentication", "authentication mode"),
        ("ttf_mode", "sends pages 4 to 7"),
        ("ttf_data_rate", "2 kbit/s"),
        ("ttf_coding", "biphase"),
        ("configuration_lock", "read-only"),
        ("key_lock", "locked"),
    ] {
        assert_eq!(r.word(&["configuration", field]), word, "{field}");
    }
    assert_eq!(r.int(&["configuration", "read_only_pages"]), 0x81);
    let Value::Flags { set: mut names, .. } = r.node(&["configuration", "read_only_pages"]).value else { panic!("not flags") };
    names.sort();
    assert_eq!(names, ["pages 4 and 5", "pages 48 to 63"]);
    assert_eq!(r.int(&["configuration", "password_high"]), 0xAA);
    assert_eq!((r.hex(&["password_low"]), r.at(&["password_low"])), ("4854".into(), (8, 2)));
    assert_eq!((r.hex(&["key_high"]), r.hex(&["key_low"])), ("4F4E".into(), "4D494B52".into()));
    assert_eq!(r.node(&["pages_8_to_63"]).child_count, 56);
    assert_eq!(r.hex(&["pages_8_to_63", "55"]), "3F3F3F3F");
    check_fdx_b(&mut r, 16);
}

/// CON1 = 04: TTFM 01, pages 4 and 5.
#[test]
fn a_hitag_s_sending_an_em4100_id() {
    let mut r = open_s(&["010203E4", "01040000", USER[0], USER[1], EM4100[0], EM4100[1], USER[2], USER[3]]);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["configuration", "ttf_mode"]), "sends pages 4 and 5");
    check_em4100(&mut r, 16);
    // With TTF mode off the tag sends nothing.
    let mut r = open_s(&["010203E4", "01000000", USER[0], USER[1], EM4100[0], EM4100[1], USER[2], USER[3]]);
    assert_eq!(r.word(&["emulation", "emulates"]), "none");
}

#[test]
fn a_hitag_s_32_is_one_page() {
    let mut r = open_s(&["010203E4"]);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag S 32");
    assert_eq!(r.hex(&["uid"]), "010203E4");
    assert!(!r.has(&["configuration"]) && !r.has(&["rest"]));
}

#[test]
fn missing_pages_and_unread_bytes_of_a_hitag_s() {
    let pages = ["010203E4", "01800000", "48544F4E", "4D494B52", USER[0], USER[1], USER[2], USER[3]];
    // Without its last page the dump is shorter, and keeps the layout.
    let mut r = open(dump("hitags", "", &pages[..7]));
    assert_eq!(r.word(&["tag"]), "Hitag S 256");
    assert_eq!(r.hex(&["key_low"]), "4D494B52");
    assert!(!r.has(&["page_7"]));
    assert_eq!(r.failures(), none());
    // Without page 1, pages 2 and 3 have no names.
    let mut some = pages;
    some[1] = "";
    let mut r = open(dump("hitags", "", &some));
    assert_eq!(r.holes(), [(4, 4)]);
    assert_eq!(r.word(&["tag"]), "Hitag S 256");
    assert_eq!(r.hex(&["page_2"]), "48544F4E");
    assert_eq!(r.hex(&["page_7"]), "44444444");
    // CON2 unread.
    some[1] = "0180--AA";
    let mut r = open(dump("hitags", "", &some));
    assert_eq!(r.word(&["configuration", "authentication"]), "authentication mode");
    assert!(!r.has(&["configuration", "read_only_pages"]));
    assert_eq!(r.int(&["configuration", "password_high"]), 0xAA);
    assert_eq!(r.hex(&["key_low"]), "4D494B52");
    // CON1 unread.
    some[1] = "01--00AA";
    let mut r = open(dump("hitags", "", &some));
    assert_eq!(r.word(&["tag"]), "Hitag S 256");
    assert_eq!(r.word(&["configuration", "memory_type"]), "256 bits");
    assert_eq!(r.int(&["configuration", "read_only_pages"]), 0);
    assert_eq!(r.hex(&["page_3"]), "4D494B52");
    assert_eq!(r.hex(&["page_4"]), "11111111");
}

// ---------------------------------------------------------------------------
// Hitag 1

#[test]
fn a_hitag_1_reads_its_page_map() {
    let pages: Vec<String> = (0..64).map(|n| format!("{n:02X}{n:02X}{n:02X}{n:02X}")).collect();
    let mut r = open(dump("hitag1", r#""UID":"00000000","Blocks":64"#, &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()));
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag 1");
    let single = ["uid", "configuration", "key_a", "key_b", "logdata_1b", "logdata_0a", "logdata_1a", "logdata_0b"];
    for (n, field) in single.iter().enumerate() {
        assert_eq!(r.at(&[field]), (n as u64 * 4, 4), "{field}");
    }
    for (field, from, to) in [("secret_pages", 8, 15), ("pages_16_to_31", 16, 31), ("public_pages", 32, 63)] {
        assert_eq!(r.at(&[field]), (from * 4, (to - from + 1) * 4), "{field}");
        assert_eq!(r.node(&[field]).child_count, to - from + 1, "{field}");
    }
    assert!(!r.has(&["rest"]));
    assert_eq!(r.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Same)]);
    // A dump of the first 16 pages, with page 1 missing.
    let mut some: Vec<&str> = pages[..16].iter().map(|p| p.as_str()).collect();
    some[1] = "";
    let mut r = open(dump("hitag1", "", &some));
    assert_eq!(r.holes(), [(4, 4)]);
    assert_eq!(r.hex(&["key_a"]), "02020202");
    assert_eq!(r.at(&["secret_pages"]), (32, 32));
    assert!(!r.has(&["configuration"]) && !r.has(&["public_pages"]));
}

// ---------------------------------------------------------------------------
// Hitag µ

const MICRO: [(&str, &str, usize); 4] = [("10", "Hitag µ, possibly Standard", 4), ("20", "Hitag µ, possibly Advanced", 16), ("30", "Hitag µ, possibly Advanced+", 55), ("80", "Hitag µ, probably an 8265 clone", 15)];

/// What a dump with no `Card.ICR` is called. 24 bytes can be a Standard, or a
/// tag of any type whose `Card.ICR` Proxmark3 did not know.
fn named_by_size(name: &'static str, user_blocks: usize) -> &'static str {
    if user_blocks == 4 { "Hitag µ" } else { name }
}

/// The blocks a Hitag µ dump has: the FDX-B ID, then user blocks, then the
/// two entries that are not from the tag.
fn micro(user_blocks: usize, first: &[&str]) -> Vec<String> {
    let mut blocks: Vec<String> = (0..user_blocks).map(|n| format!("{n:02X}0000{n:02X}")).collect();
    for (b, f) in blocks.iter_mut().zip(first) {
        *b = f.to_string();
    }
    blocks.extend(["00000000".to_string(), "00000000".to_string()]);
    blocks
}

#[test]
fn every_hitag_micro_has_its_user_blocks_and_padding() {
    for (icr, name, user_blocks) in MICRO {
        let blocks = micro(user_blocks, &FDX_B);
        let blocks: Vec<&str> = blocks.iter().map(|b| b.as_str()).collect();
        let card = format!(r#""UID":"0102030405E6","ICR":"{icr}","Blocks":{}"#, blocks.len());
        let mut r = open(dump("hitagu", &card, &blocks));
        assert_eq!(r.failures(), none(), "{name}");
        assert_eq!(r.word(&["tag"]), name);
        assert_eq!(r.int(&["uid"]), 0x0102_0304_05E6);
        check_fdx_b(&mut r, 0);
        assert_eq!(r.hex(&["block_3"]), FDX_B[3]);
        let end = user_blocks as u64 * 4;
        assert_eq!(r.at(&["padding"]), (end, 8), "{name}");
        assert_eq!(r.has(&["user_blocks"]), user_blocks > 4);
        if user_blocks > 4 {
            assert_eq!(r.at(&["user_blocks"]), (16, end - 16), "{name}");
        }
        // `Card` repeats nothing of a Hitag µ's blocks.
        assert_eq!(r.copies(&["block_0"]), []);
        let p = r.in_card("ICR");
        let Value::Enum { name: Some(said), .. } = r.ev.node(&r.d, &p).unwrap().value else { panic!("ICR is not named") };
        assert_eq!(said, name);
        // The memory on its own has only its size to go by.
        let mut r = bare(bytes_of(&blocks.concat()));
        assert_eq!(r.failures(), none(), "{name}");
        assert_eq!(r.word(&["tag"]), named_by_size(name, user_blocks));
        assert_eq!(r.at(&["padding"]), (end, 8), "{name}");
        assert!(!r.has(&["uid"]));
    }
}

#[test]
fn a_hitag_micro_with_other_first_blocks_an_unknown_icr_or_no_card() {
    let em = micro(4, &EM4100);
    let em: Vec<&str> = em.iter().map(|b| b.as_str()).collect();
    let mut r = open(dump("hitagu", r#""UID":"0102030405E6","ICR":"55""#, &em));
    // `Card.ICR` can have any value on a tag made by NXP, so it is not marked.
    assert_eq!(r.failures(), none());
    let p = r.in_card("ICR");
    assert_eq!(r.ev.node(&r.d, &p).unwrap().value.as_int(), Some(0x55));
    assert_eq!(r.word(&["tag"]), "Hitag µ");
    assert_eq!(r.at(&["padding"]), (16, 8));
    check_em4100(&mut r, 0);
    for wrong in ["", "1020"] {
        let mut r = open(dump("hitagu", &format!(r#""ICR":"{wrong}""#), &em));
        assert_eq!(r.word(&["tag"]), "Hitag µ");
        let card = r.ev.child_named(&r.d, &[JSON], "Card").unwrap().unwrap();
        let p = r.ev.child_named(&r.d, &card, "ICR").unwrap().unwrap();
        let said: Vec<String> = [vec![], vec![0], vec![0, 0], vec![0, 0, 0]].iter().filter_map(|more| r.ev.valid_of(&r.d, &[p.clone(), more.clone()].concat()).ok()??.text.into()).collect();
        assert!(said.iter().any(|s| s.contains("ICR should be 1 byte (2 hex digits)")), "{wrong:?}: {said:?}");
    }
    // Erased blocks start with nine 1 bits and are no ID.
    let erased = ["FFFFFFFF"; 6];
    let mut r = open(dump("hitagu", r#""ICR":"10""#, &erased));
    assert_eq!(r.word(&["emulation", "emulates"]), "none");
    // No Card: told by size, with no UID.
    let mut r = open(dump("hitagu", "", &erased));
    assert_eq!(r.word(&["tag"]), "Hitag µ");
    assert!(!r.has(&["uid"]));
    // A missing block and an unread byte, with the IC reference known.
    let mut some: Vec<&str> = em.clone();
    some[1] = "";
    some[2] = "02--0002";
    some.pop();
    let mut r = open(dump("hitagu", r#""UID":"0102","ICR":"10""#, &some));
    assert_eq!(r.word(&["tag"]), "Hitag µ, possibly Standard");
    assert_eq!(r.word(&["emulation", "emulates"]), "none");
    assert_eq!(r.hex(&["block_3"]), "03000003");
    assert_eq!(r.at(&["padding"]), (16, 4));
    assert!(!r.has(&["uid"]));
    let p = [r.in_card("UID"), vec![0]].concat();
    assert!(!r.ev.valid_of(&r.d, &p).unwrap().unwrap().ok);
}

/// Nothing in a Hitag µ dump says that the tag sends an EM4100 ID, so the ten
/// rows of the ID have to have the right parity before it is called one.
#[test]
fn user_data_of_a_hitag_micro_with_wrong_parities_is_not_an_em4100_id() {
    // Nine 1 bits and a last 0 bit, and ten rows of 11111, which is odd.
    let mut r = open(dump("hitagu", r#""ICR":"80""#, &["FFFFFFFF", "FFFFFFF0", "00000000", "00000000"]));
    assert_eq!(r.word(&["emulation", "emulates"]), "none");
    assert_eq!(r.failures(), none());
    // One wrong bit in any one row is enough.
    for row in 0..10 {
        let mut id = u64::from_str_radix(&EM4100.concat(), 16).unwrap();
        id ^= 1 << (63 - 9 - 5 * row);
        let id = format!("{id:016X}");
        let mut r = open(dump("hitagu", r#""ICR":"80""#, &[&id[..8], &id[8..], "00000000", "00000000"]));
        assert_eq!(r.word(&["emulation", "emulates"]), "none", "row {row}");
    }
}

// ---------------------------------------------------------------------------
// The old FileType, and memory on its own

fn old(pages: &[String]) -> Read {
    let card = format!(r#""UID":"{}""#, pages[0]);
    open(dump("hitag", &card, &pages.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
}

/// What Hitag 2, S and µ dumps saved with FileType `hitag` read as, by size.
#[test]
fn the_old_file_type_is_told_apart_by_size() {
    // 48 bytes: a Hitag 2 and 16 bytes that are not from the tag.
    let mut pages = hitag_2("02", [EM4100[0], EM4100[1], USER[2], USER[3]]);
    pages.extend(vec!["00000000".to_string(); 4]);
    let mut r = old(&pages);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag 2");
    assert_eq!(r.at(&["rest"]), (32, 16));
    check_em4100(&mut r, 16);
    assert_eq!(r.copies(&["uid"]), [("Card.UID".to_string(), CopyState::Same)]);
    assert_eq!(r.copies(&["configuration"]), []);

    // 32 bytes whose page 1 cannot be a Hitag S 256's: its first byte, 50,
    // ends in 00, and memory type 01 is the 256-bit one.
    let mut pages = hitag_2("06", USER);
    pages[1] = "50515253".into();
    let mut r = old(&pages);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag 2");
    assert_eq!(r.hex(&["password"]), "50515253");

    // 4 and 256 bytes: a Hitag S.
    let mut r = old(&["010203E4".to_string()]);
    assert_eq!(r.word(&["tag"]), "Hitag S 32");
    let mut pages = vec!["010203E4".to_string(), "02000000".into()];
    pages.resize(64, "00000000".into());
    let mut r = old(&pages);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag S 2048");

    // 24, 68, 72 and 228 bytes: a Hitag µ, whose `Card.UID` is block 0.
    for (_, name, user_blocks) in MICRO {
        let mut r = old(&micro(user_blocks, &FDX_B));
        assert_eq!(r.failures(), none(), "{name}");
        assert_eq!(r.word(&["tag"]), named_by_size(name, user_blocks));
        assert_eq!(r.copies(&["block_0"]), [("Card.UID".to_string(), CopyState::Same)]);
        assert!(!r.has(&["uid"]));
    }

    // Any other size: pages with no names.
    let mut r = old(&hitag_2("06", USER)[..7]);
    assert_eq!(r.failures(), none());
    assert_eq!(r.node(&["blocks"]).child_count, 7);
}

/// A page 1 of zeroes was not read, so its memory type says nothing.
#[test]
fn a_hitag_s_with_page_1_unread_is_named_by_its_size() {
    for (pages, name) in [(8, "Hitag S 256"), (64, "Hitag S 2048")] {
        let mut dumped = vec!["010203E4", "00000000"];
        dumped.resize(pages, "11111111");
        let mut r = open_s(&dumped);
        assert_eq!(r.failures(), none());
        assert_eq!(r.word(&["tag"]), name);
        assert_eq!(r.hex(&["page_7"]), "11111111");
    }
    // A memory type smaller than the dump, and one that is larger.
    let mut pages = vec!["010203E4", "01000000"];
    pages.resize(64, "11111111");
    assert_eq!(open_s(&pages).word(&["tag"]), "Hitag S 2048");
    pages[1] = "02000000";
    assert_eq!(open_s(&pages[..8]).word(&["tag"]), "Hitag S 2048");
    // A size that no Hitag S has, and no memory type to go by.
    pages[1] = "00000000";
    assert_eq!(open_s(&pages[..7]).word(&["tag"]), "Hitag S");
}

/// The fourth byte of the UID (HITAG S data sheet 6.1.1): 7 to F as the high
/// digit, and not 5 or 6 as the low digit, on a genuine Hitag S. The memory
/// is that of a Hitag 2 whose password has the low bits 01 in its first byte,
/// as a Hitag S 256 has: 4D494B52 is the one it is delivered with, and
/// BDF5E846 is the one Paxton uses.
#[test]
fn the_uid_can_rule_out_a_genuine_hitag_s() {
    let clone = "Hitag 2 or a clone of Hitag S 256";
    let both = "Hitag 2 or Hitag S 256";
    for password in ["4D494B52", "BDF5E846", "00000000"] {
        for (last, name) in [("04", clone), ("14", clone), ("6F", clone), ("70", both), ("74", both), ("75", clone), ("76", clone), ("77", both), ("E4", both), ("E5", clone), ("F6", clone), ("FF", both)] {
            let mut pages = hitag_2("06", USER);
            pages[0] = format!("010203{last}");
            pages[1] = password.into();
            for mut r in [old(&pages), bare(bytes_of(&pages.concat()))] {
                assert_eq!(r.failures(), none());
                assert_eq!(r.word(&["tag"]), name, "{password} {last}");
                assert_eq!(r.hex(&["as_hitag_2", "password"]), password);
                assert_eq!(r.word(&["as_hitag_s", "tag"]), "Hitag S 256");
            }
        }
    }
    // With that byte unread, nothing is ruled out.
    let mut pages = hitag_2("06", USER);
    pages[0] = "010203--".into();
    assert_eq!(old(&pages).word(&["tag"]), both);
}

/// The password a Hitag 2 is delivered with starts 4D, which ends in 01 as a
/// Hitag S 256's memory type does. Both readings are shown.
#[test]
fn bytes_that_fit_two_tags_are_read_as_both() {
    let pages = hitag_2("0E", USER);
    for mut r in [old(&pages), bare(bytes_of(&pages.concat()))] {
        assert_eq!(r.failures(), none());
        assert_eq!(r.word(&["tag"]), "Hitag 2 or a clone of Hitag S 256");
        assert_eq!(r.hex(&["uid"]), "01020304");
        assert_eq!(r.node(&["pages"]).child_count, 7);
        assert_eq!(r.word(&["as_hitag_2", "configuration", "authentication"]), "crypto mode");
        assert_eq!(r.int(&["as_hitag_2", "key"]), 0x4F4E_4D49_4B52);
        assert_eq!(r.at(&["as_hitag_2", "page_7"]), (28, 4));
        assert_eq!(r.word(&["as_hitag_s", "configuration", "memory_type"]), "256 bits");
    }
    // Page 1 missing.
    let mut some = pages.clone();
    some[1].clear();
    let mut r = old(&some);
    assert_eq!(r.word(&["tag"]), "Hitag 2 or a clone of Hitag S 256");
    assert_eq!(r.word(&["as_hitag_2", "configuration", "mode"]), "Hitag 2");
    assert_eq!(r.hex(&["pages", "6"]), "44444444");
}

#[test]
fn the_memory_template_reads_bare_bytes() {
    let mut r = bare(bytes_of("010203E4"));
    assert_eq!(r.word(&["tag"]), "Hitag S 32");
    // 256 bytes: a Hitag 1 when the memory type is not a 2048-bit tag's.
    let mut bytes = bytes_of("010203E4020000AA");
    bytes.resize(256, 0);
    let mut r = bare(bytes.clone());
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag 1 or Hitag S 2048");
    assert_eq!(r.at(&["as_hitag_1", "public_pages"]), (128, 128));
    assert_eq!(r.node(&["as_hitag_s", "pages_8_to_63"]).child_count, 56);
    // Page 1 of zeroes may be one that was not read.
    bytes[4..8].fill(0);
    assert_eq!(bare(bytes.clone()).word(&["tag"]), "Hitag 1 or Hitag S 2048");
    bytes[3] = 0x04;
    assert_eq!(bare(bytes.clone()).word(&["tag"]), "Hitag 1 or a clone of Hitag S 2048");
    bytes[4] = 0xFD;
    assert_eq!(bare(bytes.clone()).word(&["tag"]), "Hitag 1");
    bytes[4] = 0xFC;
    let mut r = bare(bytes);
    assert_eq!(r.failures(), none());
    assert_eq!(r.word(&["tag"]), "Hitag 1");
    let mut r = bare(bytes_of(&hitag_2("06", USER).concat().replace("4D494B52", "50515253")));
    assert_eq!(r.word(&["tag"]), "Hitag 2");
    // A size no tag has.
    for len in [0, 1, 3, 10, 33, 260] {
        let mut r = bare(vec![0x5A; len]);
        assert_eq!(r.failures(), none(), "{len}");
        assert_eq!(r.node(&["blocks"]).child_count, len as u64 / 4, "{len}");
    }
}
