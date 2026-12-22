// Proxmark3 dumps that are not whole, or not quite JSON: comments after the
// values, and bytes the program that wrote the dump could not read. The dumps
// are made by hand.

use super::*;
use crate::source::UnreadState::{self, Missing, Mixed, Unknown};

const MEMORY: usize = 1;

fn read_with(name: &str, text: &str) -> (Evaluator, Document<MemSource>) {
    (Evaluator::new(crate::formats::template(name).unwrap()), doc(text.as_bytes()))
}

/// The memory of a dump as a tab of its own holds it, with its holes.
fn memory(ev: &mut Evaluator, d: &Document<MemSource>) -> (Vec<u8>, Vec<(u64, u64, String)>) {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().expect("the memory opens");
    let space = ev.space(id).unwrap();
    space.trace().check_tiles().unwrap();
    let bytes = space.held().unwrap().to_vec();
    let facts = ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream");
    (bytes, facts.holes.into_iter().map(|h| (h.at, h.len, h.why)).collect())
}

/// Every byte of the file is in some field, and is counted once.
fn covered(ev: &mut Evaluator, d: &Document<MemSource>, text: &str) {
    let bits = text.len() as u64 * 8;
    let spans = ev.spans(d, 0, bits, 10_000).unwrap();
    assert!(spans.iter().all(|s| !s.gap), "{spans:#?}");
    let mut walk = crate::eval::KindWalk::new(bits);
    let totals = loop {
        let out = ev.kind_totals_step(d, &mut walk).unwrap();
        if out.done {
            break out;
        }
    };
    assert_eq!((totals.unmapped_bits, totals.covered_bits), (0, bits), "{totals:?}");
}

/// Comments before, between and after blocks, with quotes, braces and a
/// block of their own in them. The memory has the blocks and nothing from a
/// comment, and each comment is in the bytes of the member it follows.
#[test]
fn comments_are_left_out_of_the_memory_and_stay_in_the_file() {
    let text = concat!(
        "// made with \"hf mfu dump\" {\n",
        "{\n  \"Created\": \"http://example.test/*\", // a // in a string is text\n",
        "  \"FileType\": \"mfu\",\n  \"blocks\": { // pages\n",
        "    \"0\": \"04010203\", // \"UID\" }\n",
        "    // \"9\": \"FFFFFFFF\",\n",
        "    /* two\n lines */ \"1\": \"04050607\" // before the comma\n    ,\n",
        "    \"2\" /* key */ : /* value */ \"08090A0B\", // repeat\n",
        "    \"3\": \"E1101200\" // the last }\n  }\n} // end\n",
    );
    assert_eq!(crate::formats::rfid::proxmark_template(text.as_bytes(), text.len() as u64), Some("proxmark-mfu"));
    let (mut ev, d) = read_with("proxmark-mfu", text);
    let (bytes, holes) = memory(&mut ev, &d);
    assert_eq!(bytes, [4, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0xE1, 0x10, 0x12, 0]);
    assert!(holes.is_empty(), "{holes:?}");
    covered(&mut ev, &d, text);

    let at = |needle: &str| text.find(needle).unwrap() as u64 * 8;
    let created = ev.node(&d, &[0, 0]).unwrap();
    assert_eq!(created.value, Value::Str("http://example.test/*".into()));
    for (comment, member) in [("// a // in", &[0, 0][..]), ("// \"UID\" }", &[0, 2, 0]), ("// \"9\"", &[0, 2, 0]), ("/* two", &[0, 2, 0]), ("// before", &[0, 2, 1]), ("/* value", &[0, 2, 2]), ("// repeat", &[0, 2, 2])] {
        assert_eq!(ev.locate(&d, at(comment)).unwrap(), member, "{comment}");
    }
    // After the last member, a comment is the object's, as its brace is.
    assert_eq!(ev.locate(&d, at("// the last")).unwrap(), [0, 2]);
    // The digits of a block are its digits and nothing else.
    let digits = ev.node(&d, &[0, 2, 2, 0]).unwrap();
    assert_eq!((digits.offset_bits, digits.size_bits), (at("08090A0B"), 8 * 8));
}

/// An edit to a block of a dump with comments changes its digits only.
#[test]
fn a_block_in_a_dump_with_comments_can_be_edited() {
    let text = "{\"FileType\": \"mfu\", \"blocks\": {\"0\": \"04010203\" // UID\n}}";
    let (mut ev, mut d) = read_with("proxmark-mfu", text);
    let Ok(w) = ev.prepare_write(&d, &[0, 1, 0], "AABBCCDD") else { panic!("the block can be edited") };
    d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
    ev.invalidate_from(w.offset_bits);
    assert_eq!(memory(&mut ev, &d).0, [0xAA, 0xBB, 0xCC, 0xDD]);
}

/// Comments are allowed in a dump and nowhere else: the JSON reader still
/// refuses them, and a dump with another mistake is still refused.
#[test]
fn only_a_dump_may_have_comments() {
    // Told as JSON by its first two bytes, and refused when it is parsed.
    let text = "{\"a\": 1 // x\n}";
    assert_eq!(crate::formats::sniff_named(text.as_bytes(), text.len() as u64, "a.json"), Some("json"));
    // One that does not start that way is parsed first, and is not told.
    let spaced = "\n{\"a\": 1 // x\n}";
    assert_eq!(crate::formats::sniff_named(spaced.as_bytes(), spaced.len() as u64, "a.json"), None);
    let (mut ev, d) = read_with("json", text);
    assert!(ev.node(&d, &[0]).is_err());
    let text = "{\"FileType\": \"mfu\", // x\n}";
    let (mut ev, d) = read_with("proxmark-mfu", text);
    match ev.node(&d, &[0, 0]) {
        Err(EvalError::Failed(why)) => assert_eq!(why, "this isn't JSON: expected a string at byte 25, found '}'"),
        other => panic!("{other:?}"),
    }
}

/// The template says that the JSON may have comments in it.
#[test]
fn the_template_text_says_comments_are_allowed() {
    let of = |name: &str| crate::template_text::render(&crate::formats::template(name).unwrap());
    assert!(of("proxmark-mfu").contains("json: json json with comments Proxmark3 dump {"), "{}", of("proxmark-mfu"));
    assert!(!of("claudetheme").contains("with comments"));
    for (name, inside) in [("proxmark-mfc", true), ("claudetheme", false)] {
        assert_eq!(of(name).contains("hex, - for unknown digits"), inside, "{name}");
    }
}

const UNKNOWN: &str = crate::codec::hex::UNKNOWN;

/// A 1K dump of `blocks`, each 16 bytes of hex digits unless the test says
/// otherwise.
fn classic(blocks: &[(u8, &str)]) -> String {
    let members: Vec<String> = blocks.iter().map(|(n, hex)| format!("    \"{n}\": \"{hex}\"")).collect();
    format!("{{\n  \"Created\": \"MifareClassicTool\",\n  \"FileType\": \"mfcard\",\n  \"blocks\": {{\n{}\n  }}\n}}\n", members.join(",\n"))
}

const DATA: &str = "000102030405060708090A0B0C0D0E0F";
const TRAILER: &str = "------------FF078069FFFFFFFFFFFF";

fn at(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<usize> {
    let mut p = vec![MEMORY, 0];
    for name in names {
        match name.parse::<usize>() {
            Ok(i) => p.push(i),
            Err(_) => p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}")),
        }
    }
    p
}

fn value(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> R<Value> {
    let p = at(ev, d, names);
    ev.node(d, &p).map(|n| n.value)
}

/// Key A written as `-` is unknown, and the trailer's other ten bytes read.
/// The sector before is missing from the file, which is a hole of its own
/// with its own reason.
#[test]
fn an_unknown_key_a_leaves_the_rest_of_the_trailer() {
    let text = classic(&[(0, DATA), (1, DATA), (2, DATA), (3, TRAILER), (8, DATA), (9, DATA), (10, DATA), (11, TRAILER)]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let (bytes, holes) = memory(&mut ev, &d);
    assert_eq!(bytes.len(), 192);
    let said: Vec<_> = holes.iter().map(|(at, len, why)| (*at, *len, why.as_str())).collect();
    assert_eq!(said, [(0x30, 6, UNKNOWN), (0x40, 0x40, "missing from the file"), (0xB0, 6, UNKNOWN)]);
    assert!(ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap().notes.is_empty());
    for sector in ["0", "2"] {
        match value(&mut ev, &d, &["sectors", sector, "trailer", "key_a"]) {
            Err(EvalError::Failed(why)) => assert_eq!(why, UNKNOWN),
            other => panic!("{other:?}"),
        }
        assert_eq!(value(&mut ev, &d, &["sectors", sector, "trailer", "access_bits", "trailer"]).unwrap().as_int(), Some(1));
        assert_eq!(value(&mut ev, &d, &["sectors", sector, "trailer", "user_byte"]).unwrap().as_int(), Some(0x69));
        let key_b = at(&mut ev, &d, &["sectors", sector, "trailer", "key_b"]);
        assert_eq!(ev.node(&d, &key_b).unwrap().size_bits, 48);
    }
    covered(&mut ev, &d, &text);

    // In the memory tab, a read says each hole it reaches, and a byte of
    // either kind of hole is told apart.
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let hole = |ev: &Evaluator, at, len| ev.unreadable(id, at, len).map(|u| (u.at, u.len, u.why));
    assert_eq!(hole(&ev, 0x20, 0x40), Some((0x30, 6, UNKNOWN.to_string())));
    assert_eq!(hole(&ev, 0x36, 0x40), Some((0x40, 0x40, "missing from the file".to_string())));
    assert_eq!(hole(&ev, 0x36, 10), None);
    // An unknown byte leads back to its two dashes, and the byte after the
    // key to its own digits.
    let space = ev.space(id).unwrap();
    let step = space.map_out(0xB0).unwrap().unwrap();
    assert_eq!((step.kind, step.in_bits), (crate::codec::StepKind::HexUnknown, 0..16));
    assert_eq!(space.map_out(0xB6).unwrap().unwrap().kind, crate::codec::StepKind::Hex(0xFF));
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap().space;
    let hit = ev.part_of(&d, inside, 0xB6).unwrap().unwrap();
    assert_eq!((hit.label.as_str(), hit.in_part, hit.part_len, hit.index, hit.parts), ("json.blocks.11", 6, 16, 7, 8));
    assert_eq!(ev.part_of(&d, inside, 0xB2).unwrap().unwrap().in_part, 2);

    // The annotation column has one entry over each hole, which is the field
    // the bytes are in: key A, or the sector's data and its trailer where the
    // sector is missing.
    let spans = tab_spans(&mut ev, &d, 0, 192);
    assert_eq!(unread(&spans), [("key_a", 0x30, 6, 6, Unknown), ("data", 0x40, 0x30, 0x30, Missing), ("trailer", 0x70, 0x10, 0x10, Missing), ("key_a", 0xB0, 6, 6, Unknown)]);
    assert!(spans.iter().any(|s| s.name == "key_b" && s.offset_bits == 0xBA * 8));
}

/// The entries of the memory tab's annotation column over the bytes from
/// `from` to `to`. In order, and no byte in two of them.
fn tab_spans(ev: &mut Evaluator, d: &Document<MemSource>, from: u64, to: u64) -> Vec<Span> {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().unwrap();
    let root = ev.space(id).unwrap().view().cloned().unwrap().root;
    let spans = crate::eval::tab::Tab::new(ev, d, root).spans(from * 8, to * 8, 10_000).unwrap();
    for pair in spans.windows(2) {
        assert!(pair[0].offset_bits + pair[0].size_bits <= pair[1].offset_bits, "from {from:#x}: {pair:#?}");
    }
    spans
}

/// The entries with bytes that cannot be read: name, start, length, how many
/// of the bytes, and why.
fn unread(spans: &[Span]) -> Vec<(&str, u64, u64, u64, UnreadState)> {
    spans.iter().filter_map(|s| s.unread.as_ref().map(|u| (s.name.as_str(), s.offset_bits / 8, s.size_bits / 8, u.bits / 8, u.state))).collect()
}

/// One unknown byte in a block is said of that byte, and the entry is the
/// block. It is the same one entry asked for from any byte of the block.
#[test]
fn one_unknown_byte_is_one_byte_of_its_field() {
    let text = classic(&[(0, DATA), (1, "0001020304050607--090A0B0C0D0E0F"), (2, DATA), (3, TRAILER)]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    for from in [0, 0x10, 0x17, 0x18, 0x19, 0x1F] {
        let spans = tab_spans(&mut ev, &d, from, 0x30);
        assert_eq!(unread(&spans), [("[0]", 0x10, 0x10, 1, Unknown)], "from {from:#x}");
        assert!(spans.iter().all(|s| !s.gap), "from {from:#x}: {spans:?}");
    }
    // Two kinds of hole in one field.
    let text = classic(&[(0, DATA), (1, "--010203"), (2, DATA), (3, TRAILER)]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let spans = tab_spans(&mut ev, &d, 0, 0x30);
    assert_eq!(unread(&spans), [("[0]", 0x10, 0x10, 13, Mixed)]);
    let why = &spans.iter().find_map(|s| s.unread.as_ref()).unwrap().why;
    assert!(why.lines().count() == 2 && why.contains(UNKNOWN) && why.contains("missing from the file"), "{why}");
}

/// Page 4 of an Ultralight dump, missing or with the first TLV's type or
/// length unknown.
/// User memory is bytes then, and everything else on the tag still reads.
#[test]
fn an_ultralight_without_page_4_keeps_the_rest_of_its_fields() {
    for page_4 in ["", "\"4\":\"--05D101\",", "\"4\":\"03--D101\","] {
        let rest: String = (5..16).map(|n| format!(",\"{n}\":\"0102030{:X}\"", n)).collect();
        let text = format!("{{\"FileType\":\"mfu\",\"Card\":{{\"Version\":\"0000000000000000\"}},\"blocks\":{{\"0\":\"04010203\",\"1\":\"04050607\",\"2\":\"00000000\",{page_4}\"3\":\"E1101200\"{rest}}}}}");
        let (mut ev, d) = read_with("proxmark-mfu", &text);
        let spans = tab_spans(&mut ev, &d, 0, 64);
        assert!(spans.iter().any(|s| s.name == "bcc1"), "{page_4}: {spans:?}");
        // Asked from a page after it too.
        assert!(tab_spans(&mut ev, &d, 0x20, 64).iter().any(|s| s.offset_bits <= 0x20 * 8), "{page_4}");
        let unread = unread(&spans);
        assert!(unread.iter().any(|u| (u.0, u.1, u.2) == ("data", 0x10, 48)), "{page_4}: {unread:?}");
        covered(&mut ev, &d, &text);
    }
}

/// Page 5 of an Ultralight dump missing, so that the length of the first
/// record in the NDEF message is not known. The message, whose length is in
/// page 4, is one gap, and the TLV before it and the bytes after it are named.
#[test]
fn an_ndef_record_of_unknown_length_costs_only_its_message() {
    let rest: String = (6..16).map(|n| format!(",\"{n}\":\"0102030{:X}\"", n)).collect();
    let text = format!(
        "{{\"FileType\":\"mfu\",\"Card\":{{\"Version\":\"0000000000000000\"}},\"blocks\":{{\"0\":\"04010203\",\"1\":\"04050607\",\"2\":\"00000000\",\"3\":\"E1101200\",\"4\":\"0305D101\"{rest}}}}}"
    );
    let (mut ev, d) = read_with("proxmark-mfu", &text);
    for from in [16, 18, 19, 21] {
        let spans = tab_spans(&mut ev, &d, from, 64);
        let gap: Vec<_> = spans.iter().filter(|s| s.gap).map(|s| (s.offset_bits / 8, s.size_bits / 8, s.value.clone())).collect();
        assert_eq!(gap, [(18, 5, Value::Str("missing from the file".into()))], "from {from}");
        assert!(spans.iter().any(|s| s.offset_bits == 23 * 8 && !s.gap), "from {from}: {spans:?}");
    }
}

/// Where a field is placed by bytes that cannot be read, the structure it is
/// in ends in one gap that says so, and the fields outside it are placed.
#[test]
fn a_field_that_cannot_be_placed_costs_only_its_own_structure() {
    let inner = T::structure("Inner", vec![("n", T::u8()), ("run", T::bytes(E::field("n"))), ("tail", T::bytes(E::Remaining))]);
    let memory = T::structure("Memory", vec![("head", T::u8()), ("inner", T::sized(E::lit(6), inner)), ("after", T::u8())]);
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
    let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
    let text = r#"{"blocks":{"0":"11--0203040506AA"}}"#;
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(Template::new("t", root));
    let spans = tab_spans(&mut ev, &d, 0, 8);
    let said: Vec<_> = spans.iter().map(|s| (s.name.as_str(), s.offset_bits / 8, s.size_bits / 8, s.gap)).collect();
    assert_eq!(said, [("head", 0, 1, false), ("n", 1, 1, false), ("inner", 2, 5, true), ("after", 7, 1, false)]);
    assert_eq!(spans[2].value, Value::Str(UNKNOWN.into()));
    // Asked which field is at a byte of the gap, the answer is the structure.
    let names: Vec<_> = [1, 4, 7].into_iter().map(|byte| located(&mut ev, &d, byte).0).collect();
    assert_eq!(names, ["n", "inner", "after"]);
}

/// The fields that gave `readable` its place and its length are where its
/// answer came from.
#[test]
fn readable_comes_from_the_fields_it_names() {
    let root = T::structure("R", vec![("n", T::u8()), ("m", T::u8()), ("x", T::when(E::readable(E::field("n"), E::field("m")), T::u8()))]);
    let (mut ev, d) = (Evaluator::new(Template::new("t", root)), doc(&[1, 2, 3, 4]));
    let paths: Vec<_> = ev.origins(&d, &[2]).unwrap().into_iter().map(|o| o.path).collect();
    assert_eq!(paths, [vec![0], vec![1]]);
}

/// `readable` sees a hole in the bytes a joined stream's part is stored in.
#[test]
fn readable_sees_a_hole_under_a_stored_part() {
    let again = T::structure("Q", vec![("first", T::computed(E::readable(E::lit(0), E::lit(1)))), ("second", T::computed(E::readable(E::lit(1), E::lit(1)))), ("b", T::bytes(E::Remaining))]);
    let block = T::structure("P", vec![("part", T::bytes(E::Remaining)), ("again", T::stitched(vec![Step::field("part")], None, None, again))]);
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", block)))]);
    let d = doc(br#"{"blocks":{"0":"--010203"}}"#);
    let mut ev = Evaluator::new(Template::new("t", T::structure("D", vec![("json", T::json_as(schema))])));
    let inner = [0, 0, 0, 0, 0, 1, 0];
    let value = |ev: &mut Evaluator, i: usize| ev.node(&d, &[&inner[..], &[i]].concat()).unwrap().value.as_int();
    assert_eq!((value(&mut ev, 0), value(&mut ev, 1)), (Some(0), Some(1)));
}

/// An unlisted `FileType` is a dump when its blocks are hex, `-` digits and
/// blanks included, with at least one byte known.
#[test]
fn a_generic_dump_may_have_unknown_bytes() {
    let named = |block: &str| {
        let text = format!("{{\"FileType\":\"xyz\",\"blocks\":{{\"0\":\"{block}\",\"1\":\"--------\"}}}}");
        crate::formats::rfid::proxmark_template(text.as_bytes(), text.len() as u64)
    };
    let generic = named("00112233");
    assert!(generic.is_some());
    assert_eq!(named("----2233"), generic);
    assert_eq!(named("00 11 -- 33"), generic);
    for no in ["--------", "", "0-------", "00112g33", "001"] {
        assert_eq!(named(no), None, "{no:?}");
    }
}

/// One pair unknown in the middle of a block, a pair with one `-`, pairs
/// with blanks round them, and unknown pairs at the end of a short block and
/// past the end of a long one.
#[test]
fn single_unknown_pairs_are_one_byte_each() {
    let text = classic(&[
        (0, "00010203--05F-07-809--0B0C0D0E0F"),
        (1, "00 -- 02 -\t- 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F"),
        (2, "0001--"),
        (3, "000102030405060708090A0B0C0D0E----"),
        (4, "000102030405060708090A0B0C0D----1011"),
        (5, DATA),
    ]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let (bytes, holes) = memory(&mut ev, &d);
    let said: Vec<_> = holes.iter().map(|(at, len, why)| (*at, *len, why == UNKNOWN)).collect();
    assert_eq!(
        said,
        [(4, 1, true), (6, 1, true), (8, 1, true), (10, 1, true), (0x11, 1, true), (0x13, 1, true), (0x22, 1, true), (0x23, 13, false), (0x3F, 1, true), (0x4E, 2, true)]
    );
    assert_eq!((bytes[5], bytes[7], bytes[9], bytes[0x14], bytes[0x50]), (5, 7, 9, 4, 0));
    let notes: Vec<_> = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap().notes.into_iter().map(|(p, n)| (p[2], n)).collect();
    assert_eq!(notes, [(3, crate::eval::PartNote::Cut { len: 17, slot: 16 }), (4, crate::eval::PartNote::Cut { len: 18, slot: 16 }), (2, crate::eval::PartNote::Short { len: 3, slot: 16 })]);
}

/// A block with a `-` and a character that is no digit is refused for that
/// character, as a whole, and so is one with an odd number of digits. A hex
/// string that is not a block is refused for a `-`.
#[test]
fn a_dash_is_allowed_in_blocks_only() {
    let text = classic(&[(0, "--0G02030405060708090A0B0C0D0E0F"), (1, "---"), (2, DATA)]).replacen("\"blocks\"", "\"Card\": {\"UID\": \"01--0304\"},\n  \"blocks\"", 1);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let (_, holes) = memory(&mut ev, &d);
    let said: Vec<_> = holes.iter().map(|(at, len, why)| (*at, *len, why.as_str())).collect();
    assert_eq!(
        said,
        [
            (0, 16, "couldn't decode json.blocks.0 (not hex: \"G\" at character 4 of the string)"),
            (16, 16, "couldn't decode json.blocks.1 (odd number of hex digits: 3)"),
        ]
    );
    let problem = |ev: &mut Evaluator, p: &[usize]| ev.node(&d, p).unwrap().problem.map(|p| p.text);
    assert_eq!(problem(&mut ev, &[0, 2, 0]).as_deref(), Some("Not hex: \"-\" at character 3 of the string"));
    assert_eq!(problem(&mut ev, &[0, 3, 0]).as_deref(), Some("Not hex: \"G\" at character 4 of the string"));
    assert_eq!(problem(&mut ev, &[0, 3, 2]), None);
}

/// In the JSON, a block with unknown bytes keeps its row and its text, and
/// what it reads as has the same holes.
#[test]
fn a_block_with_unknown_bytes_keeps_its_text_in_the_json() {
    let text = classic(&[(3, TRAILER)]);
    let (mut ev, mut d) = read_with("proxmark-mfc", &text);
    let block = ev.node(&d, &[0, 2, 0]).unwrap();
    assert_eq!((block.value.clone(), block.problem.clone()), (Value::Str("?? ?? ?? ?? ?? ?? ff 07 80 69 ff ff ff ff ff ff".into()), None));
    assert_eq!(block.edit_text.as_deref(), Some(TRAILER));
    assert!(ev.node(&d, &[0, 2, 0, 0]).unwrap().refused.is_none());
    match ev.node(&d, &[0, 2, 0, 0, 0]) {
        Err(EvalError::Failed(why)) => assert_eq!(why, UNKNOWN),
        other => panic!("{other:?}"),
    }
    let id = ev.open_space(&d, 0, &[0, 2, 0, 0]).unwrap().unwrap();
    assert_eq!(ev.unreadable(id, 0, 16).map(|u| (u.at, u.len)), Some((0, 6)));
    assert_eq!(ev.space(id).unwrap().bytes()[6], 0xFF);
    // Typing the key in makes it known. A `-` may be typed too, and another
    // character may not.
    assert!(ev.prepare_write(&d, &[0, 2, 0], "--0G").is_err());
    assert!(ev.prepare_write(&d, &[0, 2, 0], TRAILER).is_ok());
    let Ok(w) = ev.prepare_write(&d, &[0, 2, 0], "A0A1A2A3A4A5FF078069FFFFFFFFFFFF") else { panic!("hex digits") };
    d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
    ev.invalidate_from(w.offset_bits);
    let (bytes, holes) = memory(&mut ev, &d);
    assert_eq!((bytes[0x30], holes.len()), (0xA0, 1), "{holes:?}");
}

/// Whether bytes can be read, asked inside a stream with two kinds of hole,
/// inside the hex string one of them is in, of the file, and of a memory
/// opened as a tab. A stretch that is not inside the space is 0 as well, and
/// so is a negative one.
#[test]
fn readable_says_whether_bytes_are_there() {
    use crate::template::JsonSchema;
    let ask = |at: i64, len: i64| T::computed(E::readable(E::lit(at), E::lit(len)));
    let asks: Vec<(i64, i64, i128)> = vec![
        (0, 4, 1), // Block 0.
        (0, 5, 0), // Into the unknown byte 4.
        (4, 1, 0),
        (5, 3, 1),
        (5, 4, 0), // Into block 2, which is missing.
        (8, 4, 0),
        (11, 1, 0),
        (12, 4, 1), // To the end.
        (12, 5, 0), // Past it.
        (16, 0, 1),
        (17, 0, 0),
        (-1, 2, 0),
        (4, -1, 0),
        (i64::MAX, i64::MAX, 0),
        (0, 0, 1),
    ];
    let inner = || T::structure("Asks", asks.iter().map(|&(at, len, _)| ("ask", ask(at, len))).chain([("rest", T::bytes(E::Remaining))]).collect());
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", inner())))]);
    let joined = T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(E::lit(4)), Some(E::lit(4)), None, inner());
    let root = T::structure("Dump", vec![("json", T::json_as(schema)), ("memory", joined)]);
    let text = r#"{"blocks":{"0":"00010203","1":"--050607","3":"0C0D0E0F"}}"#;
    let (mut ev, d) = (Evaluator::new(Template::new("t", root)), doc(text.as_bytes()));
    let said = |ev: &mut Evaluator, p: &[usize]| ev.node(&d, p).unwrap().value.as_int().unwrap();
    for (i, &(at, len, want)) in asks.iter().enumerate() {
        assert_eq!(said(&mut ev, &[1, 0, i]), want, "{len} bytes at {at} of the memory");
    }
    // Block 1 alone, as its string reads: one unknown byte and three known.
    for (i, &(at, len, _)) in asks.iter().enumerate() {
        let want = (at, len) == (0, 0);
        assert_eq!(said(&mut ev, &[0, 0, 1, 0, 0, i]), i128::from(want), "{len} bytes at {at} of the block");
    }
    // The file itself has no holes.
    let root = T::structure("File", vec![("inside", ask(0, 3)), ("past", ask(1, 3)), ("here", T::computed(E::readable(E::SpacePos, E::Remaining)))]);
    let (mut ev, f) = (Evaluator::new(Template::new("t", root)), doc(b"abc"));
    let all: Vec<_> = (0..3).map(|i| ev.node(&f, &[i]).unwrap().value.as_int().unwrap()).collect();
    assert_eq!(all, [1, 0, 1]);
}

/// The memory of a dump as a tab of its own answers as the dump does: the
/// holes are in the tab's bytes.
#[test]
fn readable_answers_the_same_in_the_memory_tab() {
    let ff = "FFFFFFFFFFFFFFFF";
    let blocks: Vec<String> = (0..16).filter(|n| *n != 10).map(|n| format!("\"{n}\": \"{}\"", match n { 1 => "12FFFFFF7F1FFF3C", 6 => "030303030003E017", _ => ff })).collect();
    let text = format!("{{\"FileType\": \"iclass\", \"blocks\": {{{}}}}}", blocks.join(", "));
    let (mut ev, d) = read_with("proxmark-iclass", &text);
    let tag = |ev: &mut Evaluator, d: &Document<MemSource>, p: &[usize]| ev.node(d, p).unwrap().value;
    let here = tag(&mut ev, &d, &[MEMORY, 0, 0]);
    assert!(matches!(&here, Value::Enum { name: Some(n), .. } if n == "iCLASS legacy or SR"), "{here:?}");
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let tab = Document::new(ev.space(id).unwrap().source().clone());
    let mut of_tab = Evaluator::new(crate::formats::template("rfid-iclass-memory").unwrap());
    assert_eq!(of_tab.node(&tab, &[0]).unwrap().value, here);
}

/// The template's text says which bytes are asked about.
#[test]
fn readable_is_written_out_in_the_template() {
    let root = T::structure("R", vec![("n", T::u8()), ("x", T::when(E::readable(E::SpacePos.add(E::field("n")), E::lit(2)), T::u16(Big)))]);
    let text = crate::template_text::render(&Template::new("t", root));
    assert!(text.contains("readable(2 bytes at pos in space + n)"), "{text}");
}

/// What a Classic dump still says when bytes other fields are chosen by are
/// not in it: the tag comes from the size, and each sector's blocks and
/// trailer fields read on their own.
#[test]
fn unread_bytes_in_a_classic_dump_cost_only_their_own_field() {
    let tag = |ev: &mut Evaluator, d: &Document<MemSource>| match value(ev, d, &["tag"]).unwrap() {
        Value::Enum { name: Some(n), .. } => n,
        other => panic!("{other:?}"),
    };
    let failed = |v: R<Value>| match v {
        Err(EvalError::Failed(why)) => why,
        other => panic!("{other:?}"),
    };
    // The UID's check byte is one the manufacturer block's layout asks for.
    // Without it, and with no `Card` to say how long the UID is, the block is
    // read as having a 4-byte one.
    let filler: Vec<(u8, &str)> = (4..20).map(|n| (n, if n % 4 == 3 { TRAILER } else { DATA })).collect();
    for (block_0, why) in [(None, "missing from the file"), (Some("01020304--0804006263646566676869"), UNKNOWN)] {
        let mut blocks: Vec<(u8, &str)> = block_0.map(|b| (0, b)).into_iter().collect();
        blocks.extend([(1, DATA), (2, DATA), (3, "FFFFFFFFFFFFFF--8069------------")]);
        blocks.extend(&filler);
        let (mut ev, d) = read_with("proxmark-mfc", &classic(&blocks));
        assert_eq!(tag(&mut ev, &d), "MIFARE Classic Mini");
        let first = |ev: &mut Evaluator, field: &str| value(ev, &d, &["sectors", "0", "manufacturer", field]);
        assert_eq!(failed(first(&mut ev, "bcc")), why);
        match block_0 {
            Some(_) => assert_eq!((first(&mut ev, "uid").unwrap(), first(&mut ev, "sak").unwrap().as_int()), (raw(&[1, 2, 3, 4]), Some(8))),
            None => assert_eq!((failed(first(&mut ev, "uid")), failed(first(&mut ev, "sak"))), (why.into(), why.into())),
        }
        for block in ["0", "1"] {
            assert_eq!(value(&mut ev, &d, &["sectors", "0", "data", block]).unwrap(), raw(&(0..16).collect::<Vec<u8>>()));
        }
        // Access bits with one of their three bytes unknown: the conditions
        // need all three, and the byte after them does not.
        let t = ["sectors", "0", "trailer"];
        assert_eq!(failed(value(&mut ev, &d, &[&t[..], &["access_bits", "trailer"]].concat())), UNKNOWN);
        assert_eq!(value(&mut ev, &d, &[&t[..], &["user_byte"]].concat()).unwrap().as_int(), Some(0x69));
        assert_eq!(value(&mut ev, &d, &[&t[..], &["key_a"]].concat()).unwrap(), raw(&[0xFF; 6]));
        assert_eq!(failed(value(&mut ev, &d, &[&t[..], &["key_b"]].concat())), UNKNOWN);
        assert_eq!(value(&mut ev, &d, &["sectors", "1", "trailer", "user_byte"]).unwrap().as_int(), Some(0x69));
    }
}

/// What a field of bytes reads as when it holds these.
fn raw(bytes: &[u8]) -> Value {
    Value::Bytes { preview: bytes.to_vec(), len: bytes.len() as u64 }
}

/// The rows the memory tab lists under the field `names` leads to, each as
/// its name and what it shows, and why there are not more.
fn rows(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> (Vec<(String, String)>, Option<String>) {
    let p = at(ev, d, names);
    let (found, rest) = ev.children_ready(d, &p, 0, 100);
    let said = found.iter().map(|n| (n.name.clone(), shown_row(n))).collect();
    let why = match rest {
        Ok(()) => None,
        Err(EvalError::Failed(why)) => Some(why),
        Err(e) => panic!("{e:?}"),
    };
    (said, why)
}

fn shown_row(n: &NodeInfo) -> String {
    match &n.unread {
        Some(u) if n.composite => format!("{} fields, {} of {} unknown", n.child_count, u.bits / 8, u.of / 8),
        Some(u) => {
            assert!(n.problem.is_none() && !n.editable, "{n:?}");
            assert_eq!(n.value.as_int(), None, "an unread field is not a number");
            format!("{} of {} {}", u.bits / 8, u.of / 8, u.state.as_str())
        }
        None if n.composite => format!("{} fields", n.child_count),
        None => listing::brief(&n.value),
    }
}

/// The trailer's children in a list are all there, key A with no value.
#[test]
fn a_trailer_with_an_unknown_key_a_has_a_row_for_each_field() {
    let text = classic(&[(0, DATA), (1, DATA), (2, DATA), (3, TRAILER), (8, DATA), (9, DATA), (10, DATA), (11, TRAILER)]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let (said, why) = rows(&mut ev, &d, &["sectors", "0", "trailer"]);
    assert_eq!(why, None);
    let names: Vec<_> = said.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    assert_eq!(names[0], ("key_a", "6 of 6 unknown"), "{names:?}");
    assert_eq!(names[1].0, "access_bits");
    assert!(names.contains(&("key_b", "ff ff ff ff ff ff")), "{names:?}");
    // The sector missing from the file: each field says so.
    let (said, why) = rows(&mut ev, &d, &["sectors", "1", "trailer"]);
    assert_eq!((why, said[0].1.as_str()), (None, "6 of 6 missing"), "{said:?}");
    // Nothing is counted as wrong.
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().problems_within.0, 0);
    // `node`, which everything working from a value asks, still fails.
    assert!(value(&mut ev, &d, &["sectors", "0", "trailer", "key_a"]).is_err());
}

/// A block of the JSON text with unknown digits is one row like the others,
/// showing the bytes there are, and is edited as its digits.
#[test]
fn a_block_with_unknown_bytes_is_one_row() {
    let text = classic(&[(0, DATA), (1, "0001020304050607--090A0B0C0D0E0F"), (2, "--------------------------------"), (3, TRAILER)]);
    let (mut ev, d) = read_with("proxmark-mfc", &text);
    let blocks = [0, 2];
    let found = ev.children(&d, &blocks, 0, 10).unwrap();
    let said: Vec<_> = found.iter().map(|n| (n.name.as_str(), listing::brief(&n.value), n.child_count, n.editable, n.unread.as_ref().map(|u| (u.bits / 8, u.of / 8)))).collect();
    assert_eq!(said[0].1, "00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f");
    assert_eq!(said[1], ("1", "00 01 02 03 04 05 06 07 ?? 09 0a 0b 0c 0d 0e 0f".to_string(), 0, true, Some((1, 16))));
    assert_eq!(said[2].1, ["??"; 16].join(" "));
    assert_eq!(said[3].1, "?? ?? ?? ?? ?? ?? ff 07 80 69 ff ff ff ff ff ff");
    assert_eq!(found[1].edit_text.as_deref(), Some("0001020304050607--090A0B0C0D0E0F"));
    assert_eq!((found[1].size_bits, found[1].composite, found[1].list), (found[0].size_bits, found[0].composite, found[0].list));
    covered(&mut ev, &d, &text);
    // The hex view has one entry for it too, over its key and its digits.
    let at = text.find("--090A").unwrap() as u64 * 8;
    let span = ev.spans(&d, at, at + 8, 10).unwrap().remove(0);
    assert_eq!((span.path.as_slice(), span.value.clone(), span.unread), (&[0, 2, 1][..], found[1].value.clone(), None));
}

/// The digits of a block with unknown bytes can be written back as they are,
/// and the unknown ones replaced by known ones.
#[test]
fn a_block_with_unknown_bytes_can_be_edited() {
    let text = classic(&[(0, DATA), (1, "0001020304050607--090A0B0C0D0E0F"), (2, DATA), (3, TRAILER)]);
    let (mut ev, mut d) = read_with("proxmark-mfc", &text);
    for (digits, shown) in [("0001020304050607--090A0B0C0D0E0F", "??"), ("0001020304050607AA090A0B0C0D0E0F", "aa"), ("0001020304050607--090A0B0C0D0E0F", "??")] {
        let w = ev.prepare_write(&d, &[0, 2, 1], digits).unwrap_or_else(|e| panic!("{digits}: {e:?}"));
        d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
        ev.invalidate_from(w.offset_bits);
        let row = ev.children(&d, &[0, 2], 1, 2).unwrap().remove(0);
        assert_eq!(listing::brief(&row.value), format!("00 01 02 03 04 05 06 07 {shown} 09 0a 0b 0c 0d 0e 0f"));
    }
}

/// Where a length is in a hole, the fields before it are listed, and the list
/// ends with why there are no more. The same for a list that cannot say how
/// many elements it has.
#[test]
fn the_fields_before_an_unknown_length_are_listed() {
    let inner = T::structure("Inner", vec![("n", T::u8()), ("run", T::bytes(E::field("n"))), ("tail", T::u8())]);
    let tlv = T::structure("Tlv", vec![("tag", T::u8()), ("len", T::u8()), ("value", T::bytes(E::field("len")))]);
    let memory = T::structure("Memory", vec![("head", T::u8()), ("inner", inner), ("after", T::u8())]);
    let list = T::structure("Memory", vec![("head", T::u8()), ("tlvs", T::repeat(tlv.clone(), Until::End))]);
    let read = |memory: T, digits: &str| {
        let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
        let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
        (Evaluator::new(Template::new("t", root)), doc(format!("{{\"blocks\":{{\"0\":\"{digits}\"}}}}").as_bytes()))
    };
    let own = |names: &[&str], ev: &mut Evaluator, d: &Document<MemSource>| rows(ev, d, names);
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());

    let (mut ev, d) = read(memory, "11--0203040506AA");
    // `inner` has no size, so it and everything after it runs to the end.
    assert_eq!(own(&[], &mut ev, &d), (vec![pair("head", "17"), pair("inner", "3 fields, 1 of 7 unknown")], Some(UNKNOWN.into())));
    assert_eq!(own(&["inner"], &mut ev, &d), (vec![pair("n", "1 of 1 unknown")], Some(UNKNOWN.into())));

    let (mut ev, d) = read(list, "1103020A0B04--0C0D");
    assert_eq!(own(&[], &mut ev, &d), (vec![pair("head", "17"), pair("tlvs", "2 fields")], None));
    assert_eq!(own(&["tlvs"], &mut ev, &d).0, [pair("[0]", "3 fields"), pair("[1]", "3 fields, 1 of 4 unknown")]);
    assert_eq!(own(&["tlvs", "1"], &mut ev, &d), (vec![pair("tag", "4"), pair("len", "1 of 1 unknown")], Some(UNKNOWN.into())));

    // With a field after the list, that field has those bytes.
    let (mut ev, d) = read(T::structure("Memory", vec![("tlvs", T::repeat(tlv, Until::End)), ("rest", T::bytes(E::Remaining))]), "03020A0B04--0C0D");
    assert_eq!(own(&[], &mut ev, &d), (vec![pair("tlvs", "1 fields"), pair("rest", "1 of 4 unknown")], None));
    assert_eq!(own(&["tlvs"], &mut ev, &d), (vec![pair("[0]", "3 fields")], None));
}

/// A field worked out from a byte in a hole has no value, and has no bytes of
/// its own in one.
#[test]
fn a_value_worked_out_from_an_unknown_byte_is_a_row() {
    let memory = T::structure("Memory", vec![("n", T::u8()), ("twice", T::computed(E::mul(E::field("n"), E::lit(2)))), ("after", T::u8())]);
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
    let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
    let (mut ev, d) = (Evaluator::new(Template::new("t", root)), doc(br#"{"blocks":{"0":"--07"}}"#));
    let (said, why) = rows(&mut ev, &d, &[]);
    let said: Vec<_> = said.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    assert_eq!((said, why), (vec![("n", "1 of 1 unknown"), ("twice", "0 of 0 unknown"), ("after", "7")], None));
}

/// The cells of a run go on after an element in a hole, and that one says so.
#[test]
fn cells_after_a_hole_are_read() {
    let memory = T::structure("Memory", vec![("run", T::array(T::u8(), E::lit(8)))]);
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
    let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
    let (mut ev, d) = (Evaluator::new(Template::new("t", root)), doc(br#"{"blocks":{"0":"0102--0405----08"}}"#));
    let run = at(&mut ev, &d, &["run"]);
    let cells = ev.run_cells(&d, &run, 0, 64, 100).unwrap();
    let said: Vec<_> = cells.iter().map(|c| (c.text.as_str(), c.unread.as_ref().map(|u| u.state))).collect();
    let gone = ("", Some(Unknown));
    assert_eq!(said, [("1", None), ("2", None), gone, ("4", None), ("5", None), gone, gone, ("8", None)]);
}

/// A list that cannot say how many elements it has, because its count is
/// unknown, counts the ones that fit. The one after them does not fit, which
/// is not for a hole, so it is no element.
#[test]
fn a_list_of_unknown_count_counts_the_elements_that_fit() {
    let pair = T::structure("Pair", vec![("a", T::u8()), ("b", T::u8())]);
    let memory = T::structure("Memory", vec![("n", T::u8()), ("pairs", T::array(pair, E::field("n")))]);
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
    let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
    let (mut ev, d) = (Evaluator::new(Template::new("t", root)), doc(br#"{"blocks":{"0":"--0102030405060708"}}"#));
    let list = at(&mut ev, &d, &["pairs"]);
    let shown = ev.row(&d, &list).unwrap();
    let (found, _) = ev.children_ready(&d, &list, 0, shown.child_count);
    assert_eq!((shown.child_count, found.len()), (4, 4));
}

/// A dump of `kind` whose blocks of 4 bytes are numbered from 0, `None` for
/// one that is missing.
fn words(kind: &str, card: &str, blocks: &[Option<&str>]) -> String {
    let members: Vec<String> = blocks.iter().enumerate().filter_map(|(n, b)| b.map(|b| format!("\"{n}\": \"{b}\""))).collect();
    format!("{{\"Created\": \"proxmark3\", \"FileType\": \"{kind}\", \"Card\": {{{card}}}, \"blocks\": {{{}}}}}", members.join(", "))
}

/// What reads at `names` in the JSON's tab and cannot be read, or the value.
fn says(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> String {
    let p = at(ev, d, names);
    shown_row(&ev.row(d, &p).unwrap())
}

/// The field the inspector shows for byte `byte` of the memory tab, and the
/// field of `Card` that the nearest structure with a copy repeats.
fn located(ev: &mut Evaluator, d: &Document<MemSource>, byte: u64) -> (String, Vec<(String, CopyState)>) {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().unwrap();
    let root = ev.space(id).unwrap().view().cloned().unwrap().root;
    let mut tab = crate::eval::tab::Tab::new(ev, d, root);
    let mut path = tab.locate(byte * 8).unwrap();
    let name = tab.node(&path).unwrap().name;
    loop {
        let found = tab.copies(&path).unwrap();
        if !found.is_empty() || path.pop().is_none() {
            return (name, found.into_iter().map(|c| (c.name, c.state)).collect());
        }
    }
}

/// What the report of the memory tab says of its lengths.
fn tab_audit(ev: &mut Evaluator, d: &Document<MemSource>) -> Vec<(String, &'static str, String)> {
    let id = ev.open_space(d, 0, &[MEMORY]).unwrap().unwrap();
    let bits = ev.space(id).unwrap().held().unwrap().len() as u64 * 8;
    let root = ev.space(id).unwrap().view().cloned().unwrap().root;
    let mut tab = crate::eval::tab::Tab::new(ev, d, root);
    let mut walk = tab.report_walk(bits);
    loop {
        tab.report_step(&mut walk).unwrap();
        let audit = tab.report_audit(&walk);
        if audit.done {
            return audit.checks.into_iter().map(|c| (c.part_name, c.verdict, c.why)).collect();
        }
    }
}

/// The T5577's block 0 with one byte unknown, or missing. Extended mode needs
/// bytes 0 and 1 only, and either can be enough to rule it out. The blocks
/// that are in the dump keep their fields, and the configuration is still
/// listed as a copy of `Card.ConfigBlock`, not compared.
#[test]
fn a_t5577_configuration_with_an_unknown_byte_keeps_the_rest() {
    let dump = |block_0: Option<&str>| {
        let mut blocks = vec![Some("00000000"); 12];
        blocks[0] = block_0;
        (blocks[1], blocks[2], blocks[7]) = (Some("FF806028"), Some("0C048142"), Some("01020304"));
        words("t55x7", "\"ConfigBlock\": \"00148040\"", &blocks)
    };
    // Block 0, the fields in `configuration`, and whether block 7 is known to be data.
    for (block_0, inside, block_7) in [
        (Some("001480--"), "2 fields", "bytes"),
        (Some("0014--40"), "2 fields", "data"),
        (Some("00--8040"), "2 fields", "data"),
        (Some("--148040"), "2 fields", "data"),
        // Master key 6, so X-mode decides, and it is unknown.
        (Some("60--8040"), "4 of 4 unknown", "data"),
        (None, "4 of 4 missing", "bytes"),
    ] {
        let text = dump(block_0);
        let (mut ev, d) = read_with("proxmark-t55xx", &text);
        let config = at(&mut ev, &d, &["configuration"]);
        let row = ev.row(&d, &config).unwrap();
        let said = format!("{block_0:?}: {row:?}");
        match inside {
            "2 fields" => assert!(row.composite && row.child_count == 2, "{said}"),
            unread if block_0.is_none() => assert_eq!(shown_row(&row), unread, "{said}"),
            // Byte 1 has the X-mode bit, and with it the mode is unknown.
            _ => assert_eq!(shown_row(&row), "1 of 4 unknown", "{said}"),
        }
        // Byte 3 has the bit that makes block 7 the password.
        let names: &[&str] = if block_7 == "data" { &["block_7", "data"] } else { &["block_7"] };
        assert_eq!(value(&mut ev, &d, names).unwrap(), raw(&[1, 2, 3, 4]), "{said}");
        assert!(tab_spans(&mut ev, &d, 0, 48).iter().all(|s| !s.gap), "{said}");
        for byte in 0..4 {
            let (name, copies) = located(&mut ev, &d, byte);
            assert!(matches!(&copies[..], [(card, CopyState::NotCompared(_))] if card == "Card.ConfigBlock"), "{said}: byte {byte}, {name}, {copies:?}");
        }
        // Nothing here is a length that does not match its part.
        assert_eq!(tab_audit(&mut ev, &d), [], "{said}");
        covered(&mut ev, &d, &text);
    }
}

/// On a T5555 the PWD bit is in byte 2 of block 0.
#[test]
fn a_t5555_block_7_is_named_by_byte_2_of_its_configuration() {
    for (block_0, names) in [("6001F0--", &["block_7", "data"][..]), ("6001--04", &["block_7"]), ("--01F004", &["block_7", "data"])] {
        let mut blocks = vec![Some("00000000"); 8];
        (blocks[0], blocks[1], blocks[2], blocks[7]) = (Some(block_0), Some("FF8C6529"), Some("8C94A940"), Some("01020304"));
        let (mut ev, d) = read_with("proxmark-t55xx", &words("t5555", "\"ConfigBlock\": \"6001F004\"", &blocks));
        assert_eq!(value(&mut ev, &d, names).unwrap(), raw(&[1, 2, 3, 4]), "{block_0}");
        assert_eq!(tab_audit(&mut ev, &d), [], "{block_0}");
        assert!(tab_spans(&mut ev, &d, 0, 32).iter().all(|s| !s.gap), "{block_0}");
        let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
        assert_eq!((facts.len, facts.holes.len()), (32, 1));
    }
}

/// An EM4x05's word 4 with a byte unknown that says how the tag answers. The
/// structure it decides is empty, and says what it depends on. The unique
/// number's and the words' own bytes cost only what is worked out from them.
#[test]
fn em4x05_fields_read_only_the_bits_they_need() {
    let dump = |n: usize, word: Option<&str>| {
        let mut blocks: Vec<Option<&str>> = "00040072 81A1480D 00000000 00009443 0001805F 140601FF 42812030 00000000 00000000 070D0000 00000000 00000000 00000000 00000000 00008002 00000000".split(' ').map(Some).collect();
        blocks[n] = word;
        words("EM4205/EM4305", "", &blocks)
    };
    let whole = dump(0, Some("00040072"));
    let (mut ev, d) = read_with("proxmark-em4x05", &whole);
    let tag = says(&mut ev, &d, &["tag"]);
    let id = says(&mut ev, &d, &["default_read", "em4100", "id"]);
    for (n, word) in [(0, "--040072"), (0, "00--0072"), (0, "0004--72"), (4, "00--805F"), (4, "000180--")] {
        let (mut ev, d) = read_with("proxmark-em4x05", &dump(n, Some(word)));
        // Byte 1 of word 4 has bits 17 and 16 of the last word sent.
        if word != "00--805F" && word != "000180--" {
            assert_eq!((says(&mut ev, &d, &["tag"]), says(&mut ev, &d, &["default_read", "em4100", "id"])), (tag.clone(), id.clone()), "{word}");
        }
    }
    for word in [Some("0001--5F"), None] {
        let (mut ev, d) = read_with("proxmark-em4x05", &dump(4, word));
        let state = if word.is_some() { "unknown" } else { "missing" };
        assert_eq!(says(&mut ev, &d, &["default_read"]), format!("0 of 0 {state}"), "{word:?}");
    }
}

/// An ISO 15693 tag's capability container with its memory length unknown is
/// still one, in a memory that has room for a message.
#[test]
fn an_unknown_memory_length_leaves_the_nfc_fields() {
    let text = words("15693 v2", "\"uid\": \"0011223344556677\"", &[Some("E140--00"), Some("0305D101"), Some("01550061"), Some("FE000000")]);
    let (mut ev, d) = read_with("proxmark-iso15693", &text);
    let cc = ["nfc", "0", "capability_container"];
    assert_eq!(value(&mut ev, &d, &[&cc[..], &["major_version"]].concat()).unwrap().as_int(), Some(1));
    assert_eq!(says(&mut ev, &d, &[&cc[..], &["mlen"]].concat()), "1 of 1 unknown");
}

/// An iCLASS card's SIO with a byte of one value unknown keeps its tags and
/// lengths, and the values around that one.
#[test]
fn an_sio_with_an_unknown_byte_is_still_one() {
    let ff = "FFFFFFFFFFFFFFFF";
    let blocks: Vec<String> = (0..19).map(|n| format!("\"{n}\": \"{}\"", match n { 1 => "12FFFFFF7F1FFF3C", 6 => "030303030003E017", 10 => "300A8102--A68302", 11 => "0410A5020500FFFF", _ => ff })).collect();
    let text = format!("{{\"FileType\": \"iclass\", \"blocks\": {{{}}}}}", blocks.join(", "));
    let (mut ev, d) = read_with("proxmark-iclass", &text);
    let der = ["applications", "application_1", "blocks", "0", "der", "value"];
    assert_eq!(says(&mut ev, &d, &[&der[..], &["0", "value"]].concat()), "1 of 2 unknown");
    assert_eq!(says(&mut ev, &d, &[&der[..], &["1", "value"]].concat()), "04 10");
}

/// The part of block 0 that holds MAXBLK unknown, or block 0 missing. The
/// credential is read only when the tag sends enough blocks, so whether there
/// is one is not known, and its row says why.
#[test]
fn a_t55x7_credential_depends_on_the_configuration_block() {
    for (block_0, emulates, credential) in [(Some("00148C82"), "EM4100", "1 fields"), (Some("00148C--"), "EM4100", "0 of 0 unknown"), (None, "0 of 0 missing", "0 of 0 missing")] {
        let mut blocks = vec![block_0, Some("FF806049"), Some("4A602806"), Some("FF942050"), Some("06F29460")];
        blocks.extend([Some("00000000"); 3]);
        blocks.extend([Some("00148C82"), Some("00000000"), Some("00000000"), Some("00000000")]);
        let text = words("t55x7", "\"ConfigBlock\": \"00148C82\"", &blocks);
        let (mut ev, d) = read_with("proxmark-t55xx", &text);
        let (said, why) = rows(&mut ev, &d, &["emulation"]);
        assert_eq!(said, [("emulates".to_string(), emulates.to_string()), ("credential".to_string(), credential.to_string())], "{block_0:?}");
        assert_eq!(why, None, "{block_0:?}");
        let (after, why) = rows(&mut ev, &d, &[]);
        assert_eq!((after[3].0.as_str(), after[3].1.as_str(), why), ("block_1", "ff 80 60 49", None), "{block_0:?}");
        let p = at(&mut ev, &d, &["emulation", "credential"]);
        let row = ev.row(&d, &p).unwrap();
        assert_eq!(row.size_bits, 0);
        if block_0 != Some("00148C82") {
            assert_eq!(row.type_name, "", "{block_0:?}");
        }
        assert!(row.aside && row.doc.is_some_and(|doc| doc.starts_with("What the tag sends when read")), "{block_0:?}");
        // Opening a row with nothing under it is not an error in the reader.
        if block_0 != Some("00148C82") {
            assert_eq!(ev.children_ready(&d, &p, 0, 10).0.len(), 0, "{block_0:?}");
        }
        covered(&mut ev, &d, &text);
    }
}

/// A memory of three bytes, `-- 07 08`, read as `fields`: the first is unknown.
fn after_an_unknown_count(fields: Vec<(&str, T)>) -> (Evaluator, Document<MemSource>) {
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))))]);
    let memory = T::structure("M", [vec![("n", T::u8())], fields].concat());
    let root = T::structure("D", vec![("json", T::json_as(schema)), ("memory", T::stitched(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], None, None, memory))]);
    (Evaluator::new(Template::new("t", root)), doc(br#"{"blocks":{"0":"--0708"}}"#))
}

/// A list of worked-out values takes no bytes, however many there are. With
/// its count unknown it is one row that says so, and what comes after it is
/// where it would be.
#[test]
fn a_computed_list_of_unknown_length_keeps_its_row_and_the_fields_after_it() {
    let list = || T::array(T::computed(E::idx()), E::field("n"));
    let said = |ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]| {
        let (said, why) = rows(ev, d, names);
        assert_eq!(why, None);
        said.into_iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>()
    };
    let (mut ev, d) = after_an_unknown_count(vec![("list", list()), ("after", T::u8())]);
    assert_eq!(said(&mut ev, &d, &[]), ["n: 1 of 1 unknown", "list: 0 of 0 unknown", "after: 7"]);
    assert_eq!(rows(&mut ev, &d, &["list"]).0, []);
    let (mut ev, d) = after_an_unknown_count(vec![("after", T::u8()), ("list", list())]);
    assert_eq!(said(&mut ev, &d, &[]), ["n: 1 of 1 unknown", "after: 7", "list: 0 of 0 unknown"]);
    // In a structure with no bytes, so with no bytes left over to say it of.
    let inner = T::structure("W", vec![("k", T::computed(E::lit(4))), ("list", list())]);
    let (mut ev, d) = after_an_unknown_count(vec![("w", inner), ("after", T::u8())]);
    assert_eq!(said(&mut ev, &d, &["w"]), ["k: 4", "list: 0 of 0 unknown"]);
    assert_eq!(says(&mut ev, &d, &["after"]), "7");
}

/// A field with no bytes of its own that is there only under an unknown
/// condition has a row. One that would have bytes has none, since how many
/// bytes to draw is not known.
#[test]
fn a_field_of_no_bytes_under_an_unknown_condition_has_a_row() {
    let elsewhere = || T::at_space(E::lit(1), T::u8());
    for (what, ty) in [("a value", T::when(E::field("n"), T::computed(E::lit(3)))), ("a place", T::when(E::field("n"), elsewhere())), ("a choice", T::switch(E::field("n"), vec![(1, elsewhere())], T::computed(E::lit(0))))] {
        let (mut ev, d) = after_an_unknown_count(vec![("p", ty)]);
        let (said, why) = rows(&mut ev, &d, &[]);
        assert_eq!((said[1].0.as_str(), said[1].1.as_str(), why), ("p", "0 of 0 unknown", None), "{what}");
        // Which of the two types it has is not known, so it names neither.
        let path = at(&mut ev, &d, &["p"]);
        let type_name = ev.row(&d, &path).unwrap().type_name;
        assert_eq!(type_name.is_empty(), what == "a choice", "{what}: {type_name}");
    }
    let (mut ev, d) = after_an_unknown_count(vec![("p", T::when(E::field("n"), T::u8()))]);
    let (said, why) = rows(&mut ev, &d, &[]);
    assert_eq!((said.len(), why.as_deref()), (1, Some(UNKNOWN)));
}
