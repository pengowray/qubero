// Proxmark3 dumps that are not whole, or not quite JSON: comments after the
// values, and bytes the program that wrote the dump could not read. The dumps
// are made by hand.

use super::*;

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
}
