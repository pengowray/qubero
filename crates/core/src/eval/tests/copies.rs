// Fields that repeat other fields: the bytes of a tag's memory that a
// Proxmark3 dump also writes in `Card` and `SectorKeys`. The dumps are made by
// hand, and no card has these numbers.

use super::*;
use crate::eval::{CopyState, Tab};

const MEMORY: usize = 1;

const CARD: &str = r#"{"UID": "01020304", "ATQA": "0400", "SAK": "08"}"#;
const KEYS: &str = r#"{"0": {"KeyA": "A0A1A2A3A4A5", "KeyB": "B0B1B2B3B4B5", "AccessConditions": "FF078069"}, "1": {"KeyA": "A0A1A2A3A4A5", "KeyB": "B0B1B2B3B4B5", "AccessConditions": "FF078069"}}"#;
const BLOCK_0: &str = "01020304040804006263646566676869";
const TRAILER: &str = "A0A1A2A3A4A5FF078069B0B1B2B3B4B5";

/// Two sectors of a MIFARE Classic, with `rest` after the blocks.
fn classic(card: Option<&str>, keys: Option<&str>, blocks: &[(u32, &str)]) -> String {
    let card = card.map(|c| format!("\"Card\": {c},\n")).unwrap_or_default();
    let keys = keys.map(|k| format!(",\n\"SectorKeys\": {k}")).unwrap_or_default();
    let blocks: Vec<_> = blocks.iter().map(|(n, b)| format!("\"{n}\": \"{b}\"")).collect();
    format!("{{\"FileType\": \"mfcard\",\n{card}\"blocks\": {{{}}}{keys}}}", blocks.join(",\n"))
}

const ZERO: &str = "00000000000000000000000000000000";

fn blocks() -> Vec<(u32, &'static str)> {
    vec![(0, BLOCK_0), (1, ZERO), (2, ZERO), (3, TRAILER), (4, ZERO), (5, ZERO), (6, ZERO), (7, TRAILER)]
}

fn open(text: &str) -> (Evaluator, Document<MemSource>) {
    (Evaluator::new(crate::formats::template("proxmark-mfc").unwrap()), doc(text.as_bytes()))
}

fn at(ev: &mut Evaluator, d: &Document<MemSource>, from: &[usize], names: &[&str]) -> Vec<usize> {
    let mut p = from.to_vec();
    for name in names {
        match name.parse::<usize>() {
            Ok(i) => p.push(i),
            Err(_) => p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}")),
        }
    }
    p
}

/// What the field of the memory at `names` is compared with, and the outcome.
fn copy(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Option<(String, String, CopyState)> {
    let p = at(ev, d, &[MEMORY, 0], names);
    let found = ev.copies(d, &p).unwrap();
    assert!(found.len() <= 1, "{found:?}");
    found.into_iter().next().map(|o| {
        assert!(o.in_json);
        (o.part.map(|p| format!("{}, {p}", o.name)).unwrap_or(o.name), o.value, o.state)
    })
}

const SAK: &[&str] = &["sectors", "0", "manufacturer", "sak"];
const UID: &[&str] = &["sectors", "0", "manufacturer", "uid"];

fn not_compared(why: &str) -> CopyState {
    CopyState::NotCompared(why.into())
}

/// Every field with a copy, in a whole dump: each the same, each naming the
/// member it is in, and a trailer looking up its own sector's keys.
#[test]
fn a_whole_dump_has_every_copy_the_same() {
    let text = classic(Some(CARD), Some(KEYS), &blocks());
    let (mut ev, d) = open(&text);
    for (names, name, value) in [
        (UID, "Card.UID", "01 02 03 04"),
        (SAK, "Card.SAK", "08"),
        (&["sectors", "0", "manufacturer", "atqa"], "Card.ATQA", "04 00"),
        (&["sectors", "0", "trailer", "key_a"], "SectorKeys.0.KeyA", "a0 a1 a2 a3 a4 a5"),
        (&["sectors", "1", "trailer", "key_a"], "SectorKeys.1.KeyA", "a0 a1 a2 a3 a4 a5"),
        (&["sectors", "1", "trailer", "access_bits"], "SectorKeys.1.AccessConditions, bytes 1 to 3 of 4", "ff 07 80"),
        (&["sectors", "1", "trailer", "user_byte"], "SectorKeys.1.AccessConditions, byte 4 of 4", "69"),
        (&["sectors", "1", "trailer", "key_b"], "SectorKeys.1.KeyB", "b0 b1 b2 b3 b4 b5"),
    ] {
        assert_eq!(copy(&mut ev, &d, names), Some((name.into(), value.into(), CopyState::Same)), "{names:?}");
    }
    assert_eq!(copy(&mut ev, &d, &["sectors", "0", "manufacturer", "bcc"]), None);
}

/// A 7-byte UID is laid out in block 0 another way, and is still the whole of
/// `Card.UID`.
#[test]
fn a_seven_byte_uid_is_compared_whole() {
    let mut b = blocks();
    b[0].1 = "01020304050607084400626364656667";
    let (mut ev, d) = open(&classic(Some(r#"{"UID": "01020304050607", "ATQA": "4400", "SAK": "08"}"#), None, &b));
    assert_eq!(copy(&mut ev, &d, UID), Some(("Card.UID".into(), "01 02 03 04 05 06 07".into(), CopyState::Same)));
    assert_eq!(copy(&mut ev, &d, SAK).unwrap().2, CopyState::Same);
}

/// A difference is said on the field and is not a wrong value: nothing is
/// invalid, undefined or counted.
#[test]
fn a_difference_is_marked_and_counted_nowhere() {
    let (mut ev, d) = open(&classic(Some(r#"{"UID": "01020304", "SAK": "09"}"#), None, &blocks()));
    let p = at(&mut ev, &d, &[MEMORY, 0], SAK);
    let n = ev.node(&d, &p).unwrap();
    assert_eq!((n.copy_differs.as_deref(), n.problem), (Some("Card.SAK in the JSON has a different value: 09"), None));
    assert_eq!(ev.node(&d, &[]).unwrap().problems_within, (0, 0));
    let uid = at(&mut ev, &d, &[MEMORY, 0], UID);
    assert_eq!(ev.node(&d, &uid).unwrap().copy_differs, None);
    // Both rows of the view of the memory's bytes: the one with the mark.
    let marked: Vec<_> = Tab::new(&mut ev, &d, vec![MEMORY, 0]).spans(0, 128 * 8, 1000).unwrap().into_iter().filter(|s| s.copy_differs.is_some()).map(|s| s.name).collect();
    assert_eq!(marked, ["sak"]);
}

/// The access bits are a structure, which has no entry beside the bytes: the
/// first field in it has the mark, and the structure's own row has it too.
#[test]
fn a_structure_that_differs_is_marked_on_its_first_field() {
    let keys = r#"{"1": {"AccessConditions": "FF078169"}}"#;
    let (mut ev, d) = open(&classic(None, Some(keys), &blocks()));
    let marked: Vec<_> = Tab::new(&mut ev, &d, vec![MEMORY, 0]).spans(0, 128 * 8, 1000).unwrap().into_iter().filter(|s| s.copy_differs.is_some()).map(|s| (s.name, s.offset_bits / 8)).collect();
    assert_eq!(marked, [("c2_inverted".to_string(), 7 * 16 + 6)]);
    let p = at(&mut ev, &d, &[MEMORY, 0], &["sectors", "1", "trailer", "access_bits"]);
    assert_eq!(ev.node(&d, &p).unwrap().copy_differs.as_deref(), Some("SectorKeys.1.AccessConditions in the JSON has a different value in bytes 1 to 3 of 4: ff 07 81"));
}

/// The reasons two fields are not compared, each said once, and no mark.
#[test]
fn a_member_that_cannot_be_compared_says_why() {
    for (uid, why) in [
        (r#""""#, "Card.UID is empty"),
        (r#""0102030""#, "Card.UID: Odd number of hex digits: 7"),
        (r#""0102030G""#, "Card.UID: Not hex: \"G\" at character 8 of the string"),
        (r#""010203""#, "Card.UID has 3 bytes, expected 4"),
        (r#""01020304050607""#, "Card.UID has 7 bytes, expected 4"),
        ("16909060", "Card.UID is not a string"),
        ("null", "Card.UID is not a string"),
    ] {
        let (mut ev, d) = open(&classic(Some(&format!("{{\"UID\": {uid}}}")), None, &blocks()));
        let (name, value, state) = copy(&mut ev, &d, UID).unwrap();
        assert_eq!((name.as_str(), value.as_str(), state), ("Card.UID", "", not_compared(why)), "{uid}");
        let p = at(&mut ev, &d, &[MEMORY, 0], UID);
        let n = ev.node(&d, &p).unwrap();
        assert_eq!((n.copy_differs, n.problem), (None, None), "{uid}");
    }
}

/// What is not in the file is not compared with, and is not worth saying: a
/// dump without `Card`, without `SectorKeys`, or with one sector's keys left
/// out, has nothing more to show on the fields than any other file.
#[test]
fn a_member_that_is_absent_gives_nothing() {
    let key_b = &["sectors", "1", "trailer", "key_b"][..];
    for (card, keys) in [
        (None, None),
        (Some("{}"), Some("{}")),
        (Some("[]"), Some("[]")),
        (Some(r#"{"SIGNATURE": ""}"#), Some(r#"{"0": {"KeyB": "B0B1B2B3B4B5"}}"#)),
        (Some("7"), Some(r#"{"1": {"KeyA": "B0B1B2B3B4B5"}}"#)),
        (None, Some(r#"{"1": 7}"#)),
    ] {
        let (mut ev, d) = open(&classic(card, keys, &blocks()));
        for names in [UID, SAK, key_b] {
            assert_eq!(copy(&mut ev, &d, names), None, "{card:?} {keys:?} {names:?}");
            let p = at(&mut ev, &d, &[MEMORY, 0], names);
            assert_eq!(ev.node(&d, &p).unwrap().copy_differs, None);
        }
    }
}

/// A dump with blocks missing: the fields in the hole are compared with
/// nothing, say so, and still give what the JSON has for them.
#[test]
fn a_field_in_a_hole_gives_what_the_json_has() {
    let mut b = blocks();
    b.remove(3);
    let (mut ev, d) = open(&classic(Some(CARD), Some(KEYS), &b));
    let missing = || not_compared("bytes of key_a are missing");
    assert_eq!(copy(&mut ev, &d, &["sectors", "0", "trailer", "key_a"]), Some(("SectorKeys.0.KeyA".into(), "a0 a1 a2 a3 a4 a5".into(), missing())));
    assert_eq!(copy(&mut ev, &d, &["sectors", "1", "trailer", "key_a"]).unwrap().2, CopyState::Same);
    assert_eq!(copy(&mut ev, &d, SAK).unwrap().2, CopyState::Same);

    // The same for digits written as `-`, in only the bytes they are in.
    let mut b = blocks();
    b[3].1 = "------------FF078069B0B1B2B3B4B5";
    let (mut ev, d) = open(&classic(Some(CARD), Some(KEYS), &b));
    assert_eq!(copy(&mut ev, &d, &["sectors", "0", "trailer", "key_a"]).unwrap().2, missing());
    assert_eq!(copy(&mut ev, &d, &["sectors", "0", "trailer", "key_b"]).unwrap().2, CopyState::Same);
}

/// From a JSON member, the fields of the memory declared the same as it. A
/// member the memory has nothing of gives nothing.
#[test]
fn a_json_member_leads_to_the_bytes_that_repeat_it() {
    let (mut ev, d) = open(&classic(Some(r#"{"UID": "01020304", "SAK": "09", "Note": "x"}"#), Some(KEYS), &blocks()));
    let mut from = |names: &[&str]| {
        let p = at(&mut ev, &d, &[0], names);
        ev.copies(&d, &p).unwrap().into_iter().map(|o| (o.name, o.value, o.state)).collect::<Vec<_>>()
    };
    assert_eq!(from(&["Card", "UID"]), [("sectors[0].manufacturer.uid".into(), "01 02 03 04".into(), CopyState::Same)]);
    assert_eq!(from(&["Card", "SAK"]), [("sectors[0].manufacturer.sak".into(), "08".into(), CopyState::Differs)]);
    assert_eq!(
        from(&["SectorKeys", "1", "AccessConditions"]),
        [
            ("sectors[1].trailer.access_bits".into(), "ff 07 80".into(), CopyState::Same),
            ("sectors[1].trailer.user_byte".into(), "69".into(), CopyState::Same),
        ]
    );
    assert_eq!(from(&["Card", "Note"]), []);
    assert_eq!(from(&["Card"]), []);
    assert_eq!(from(&["blocks", "3"]), []);
    // The digits inside the string are the member too.
    let mut inside = at(&mut ev, &d, &[0], &["Card", "UID"]);
    inside.extend([0, 0]);
    assert_eq!(ev.copies(&d, &inside).unwrap().len(), 1);
}

/// An edit to either side compares the two again, in one evaluator that has
/// already given an answer.
#[test]
fn an_edit_to_either_side_compares_them_again() {
    let text = classic(Some(CARD), Some(KEYS), &blocks());
    let (mut ev, mut d) = open(&text);
    let state = |ev: &mut Evaluator, d: &Document<MemSource>| {
        let there = copy(ev, d, SAK).unwrap();
        let member = at(ev, d, &[0], &["Card", "SAK"]);
        let back = ev.copies(d, &member).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].state, there.2);
        let p = at(ev, d, &[MEMORY, 0], SAK);
        assert_eq!(ev.node(d, &p).unwrap().copy_differs.is_some(), there.2 == CopyState::Differs);
        (there.1, back[0].value.clone(), there.2)
    };
    let put = |ev: &mut Evaluator, d: &mut Document<MemSource>, at: usize, digits: &str| {
        d.overwrite_bytes(at as u64, digits.as_bytes());
        ev.invalidate_from(at as u64 * 8);
    };
    let sak = text.find("\"SAK\": \"").unwrap() + 8;
    let block = text.find(BLOCK_0).unwrap() + 10;
    assert_eq!(state(&mut ev, &d), ("08".into(), "08".into(), CopyState::Same));
    put(&mut ev, &mut d, sak, "18");
    assert_eq!(state(&mut ev, &d), ("18".into(), "08".into(), CopyState::Differs));
    put(&mut ev, &mut d, block, "18");
    assert_eq!(state(&mut ev, &d), ("18".into(), "18".into(), CopyState::Same));
    // SectorKeys is written after the blocks, so this edit is past the memory.
    let keys = text.find("\"KeyA\": \"").unwrap() + 9;
    put(&mut ev, &mut d, keys, "FF");
    assert_eq!(copy(&mut ev, &d, &["sectors", "0", "trailer", "key_a"]).unwrap().2, CopyState::Differs);
    assert_eq!(copy(&mut ev, &d, &["sectors", "1", "trailer", "key_a"]).unwrap().2, CopyState::Same);
    put(&mut ev, &mut d, sak, "0G");
    assert!(matches!(copy(&mut ev, &d, SAK).unwrap().2, CopyState::NotCompared(_)));
}

/// In the memory's own tab the JSON is outside the tab, so the copy gives the
/// digits' bits in the file, and only those of the bytes compared.
#[test]
fn a_tab_over_the_memory_gives_the_bits_of_the_file() {
    let text = classic(Some(CARD), Some(KEYS), &blocks());
    let (mut ev, d) = open(&text);
    let digits = |text: &str, from: &str, skip: usize, n: usize| {
        let i = text.find(from).unwrap() + from.len() + skip;
        (i as u64 * 8, (i + n) as u64 * 8)
    };
    for (names, place) in [
        (SAK, digits(&text, "\"SAK\": \"", 0, 2)),
        (UID, digits(&text, "\"UID\": \"", 0, 8)),
        (&["sectors", "0", "trailer", "user_byte"], digits(&text, "\"AccessConditions\": \"", 6, 2)),
    ] {
        let p = at(&mut ev, &d, &[MEMORY, 0], names);
        let found = Tab::new(&mut ev, &d, vec![MEMORY, 0]).copies(&p[2..]).unwrap();
        assert_eq!(found.iter().map(|o| (o.path.clone(), o.in_file)).collect::<Vec<_>>(), [(vec![], Some(place))], "{names:?}");
    }
}

/// Memory on its own has no JSON to repeat it, and neither has a capture of an
/// FM11RF08S, whose memory is the same type.
#[test]
fn memory_without_the_json_is_compared_with_nothing() {
    for name in ["mfc", "mfu", "iclass", "t55xx", "em4x05"] {
        let template = crate::formats::template(&format!("rfid-{name}-memory")).unwrap();
        let mut ev = Evaluator::new(template);
        let d = Document::new(MemSource((0..=255u8).cycle().take(1024).collect()));
        let mut todo = vec![vec![]];
        let mut seen = 0;
        while let Some(p) = todo.pop() {
            let Ok(n) = ev.node(&d, &p) else { continue };
            seen += 1;
            assert_eq!((n.copy_differs, ev.copies(&d, &p).unwrap()), (None, vec![]), "{name} {}", n.name);
            todo.extend((0..n.child_count.min(40) as usize).map(|i| [p.as_slice(), &[i]].concat()));
        }
        assert!(seen > 10, "{name} reads");
    }
}

/// The other families' `Card` members, one dump each with one value that
/// differs.
#[test]
fn the_other_families_compare_their_card_members() {
    let dump = |kind: &str, card: &str, blocks: &[&str]| {
        let blocks: Vec<_> = blocks.iter().enumerate().map(|(i, b)| format!("\"{i}\": \"{b}\"")).collect();
        format!("{{\"FileType\": \"{kind}\", \"Card\": {{{card}}}, \"blocks\": {{{}}}}}", blocks.join(", "))
    };
    let all = |template: &str, text: &str| {
        let mut ev = Evaluator::new(crate::formats::template(template).unwrap());
        let d = doc(text.as_bytes());
        let mut out = Vec::new();
        let mut todo = vec![vec![MEMORY, 0]];
        while let Some(p) = todo.pop() {
            let Ok(n) = ev.node(&d, &p) else { continue };
            for o in ev.copies(&d, &p).unwrap() {
                out.push(format!("{} / {}{} / {}", n.name, o.name, o.part.map(|p| format!(", {p}")).unwrap_or_default(), if o.state == CopyState::Same { "same" } else { "differs" }));
            }
            todo.extend((0..n.child_count as usize).rev().map(|i| [p.as_slice(), &[i]].concat()));
        }
        out
    };
    let mfu = dump("mfu", r#""UID": "01020304050608""#, &["0102038B", "04050607", "04480000", "00000000"]);
    assert_eq!(all("proxmark-mfu", &mfu), ["uid_0_2 / Card.UID, bytes 1 to 3 of 7 / same", "uid_3_6 / Card.UID, bytes 4 to 7 of 7 / differs"]);
    let t55 = dump("t55x7", r#""ConfigBlock": "00148041""#, &["00148040", "00000000"]);
    assert_eq!(all("proxmark-t55xx", &t55), ["configuration / Card.ConfigBlock / differs"]);
    let iclass = dump("iclass", r#""CSN": "0102030405060708", "AIA": "FFFFFFFFFFFFFFFE""#, &["0102030405060708", "12FFFFFF7F1FFF3C", "FFFFFFFFFFFFFFFF", "FFFFFFFFFFFFFFFF", "FFFFFFFFFFFFFFFF", "FFFFFFFFFFFFFFFF"]);
    assert_eq!(all("proxmark-iclass", &iclass), ["csn / Card.CSN / same", "aia / Card.AIA / differs"]);
    let words = ["00040072", "01020304", "00000000", "00000000", "0001805F"];
    let em = dump("EM4205/EM4305", r#""UID": "01020305", "Config": "0001805F""#, &words);
    assert_eq!(all("proxmark-em4x05", &em), ["uid / Card.UID / differs", "config / Card.Config / same"]);
    let em = dump("EM4469/EM4569", r#""Protection": "00000001""#, &words);
    assert_eq!(all("proxmark-em4x05", &em), ["protection / Card.Protection / differs"]);
}

/// The relation is in the template as text, where the Template tab shows it.
#[test]
fn the_template_says_what_is_the_same_as_what() {
    let text = crate::template_text::render(&crate::formats::template("proxmark-mfc").unwrap());
    assert!(text.contains("same as "), "{text}");
    assert!(!crate::template_text::render(&crate::formats::template("rfid-mfc-memory").unwrap()).contains("same as "));
}
