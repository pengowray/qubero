// A stream joined from the blocks of a JSON dump, each placed by its key: the
// shape of a Proxmark3 MIFARE Classic dump, made small and by hand. Each test
// writes a dump with one thing wrong with it, or nothing, and checks where
// every block lands and what the bytes no block gives read as.

use super::*;
use crate::codec::StepKind;
use crate::template::{JsonSchema, Until};

/// The dump's root: the JSON, then the memory joined from `blocks`, each
/// block at its key times 16 in a slot of 16 bytes. The memory reads as
/// 16-byte blocks to its end, each a first byte and the rest, so a test can
/// read a block's first byte by its number. `keys` is an object whose values
/// are one hex byte each, for the keyed lookup.
fn template() -> Template {
    let schema = JsonSchema::object(
        None,
        vec![
            ("blocks", JsonSchema::table("blocks", JsonSchema::hex("block", T::bytes(E::Remaining)))),
            ("keys", JsonSchema::table("keys", JsonSchema::hex("key", T::u8()))),
        ],
    );
    let block = T::structure("Block", vec![("first", T::u8()), ("rest", T::bytes(E::lit(15)))]);
    let memory = T::stitched_at(
        vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()],
        E::JsonKey(0).mul(E::lit(16)),
        Some(E::lit(16)),
        None,
        T::repeat(block, Until::End),
    );
    Template::new(
        "dump",
        T::structure(
            "Dump",
            vec![
                ("json", T::json_as(schema)),
                ("memory", memory),
                ("key_10", T::computed(E::json_member(&["json", "keys"], E::lit(10), &[]))),
                ("key_1", T::computed(E::json_member(&["json", "keys"], E::lit(1), &[]))),
                ("key_4", T::computed(E::json_member(&["json", "keys"], E::lit(4), &[]))),
            ],
        ),
    )
}

const MEMORY: usize = 1;

/// Sixteen bytes of block `n`: the block number, then 1 to 15.
fn block(n: u8) -> String {
    let mut s = format!("{n:02X}");
    for i in 1..16u8 {
        s.push_str(&format!("{i:02X}"));
    }
    s
}

/// A dump whose `blocks` are `members`, in the order given, and whose `keys`
/// are keyed 10, 1 written as "01", and 1 again.
fn dump(members: &[(&str, String)]) -> String {
    let blocks: Vec<String> = members.iter().map(|(k, v)| format!("\"{k}\": \"{v}\"")).collect();
    format!("{{\n  \"blocks\": {{\n    {}\n  }},\n  \"keys\": {{\"10\": \"0A\", \"01\": \"01\", \"1\": \"FF\"}}\n}}\n", blocks.join(",\n    "))
}

fn numbered(keys: &[u8]) -> Vec<(String, String)> {
    keys.iter().map(|&k| (k.to_string(), block(k))).collect()
}

fn as_refs(members: &[(String, String)]) -> Vec<(&str, String)> {
    members.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}

/// The first byte of block `n` of the memory, read through the listing.
fn first_byte(ev: &mut Evaluator, d: &Document<MemSource>, n: usize) -> R<Value> {
    ev.node(d, &[MEMORY, 0, n, 0]).map(|info| info.value)
}

fn facts(ev: &mut Evaluator, d: &Document<MemSource>) -> crate::eval::JoinFacts {
    ev.joined_facts(d, &[MEMORY]).unwrap().expect("a joined stream")
}

/// A tool that sorts keys as text writes "10" before "2". Each block still
/// goes where its number says.
#[test]
fn blocks_keyed_as_text_land_by_number() {
    let mut keys: Vec<u8> = (0..12).collect();
    keys.sort_by_key(|k| k.to_string());
    assert_eq!(&keys[..4], &[0, 1, 10, 11]);
    let text = dump(&as_refs(&numbered(&keys)));
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let memory = ev.node(&d, &[MEMORY]).unwrap();
    assert_eq!(memory.child_count, 1);
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    assert_eq!(inside.size_bits, 12 * 16 * 8);
    for n in 0..12 {
        assert_eq!(first_byte(&mut ev, &d, n).unwrap(), Value::UInt(n as u128), "block {n}");
    }
    let f = facts(&mut ev, &d);
    assert_eq!((f.slot, f.holes.len(), f.notes.len()), (Some(16), 0, 0), "{f:?}");
    // A byte of block 10 names the member it came from by its key.
    let hit = ev.part_of(&d, inside.space, 10 * 16 + 3).unwrap().unwrap();
    assert_eq!((hit.label.as_str(), hit.in_part, hit.part_len, hit.slot), ("json.blocks.10", 3, 16, Some(16)));
    assert_eq!(hit.index, 10);
    assert_eq!(hit.parts, 12);
    // The key a computed field reads from inside a member.
    let at_10 = ev.node(&d, &[0, 0, 2]).unwrap();
    assert_eq!(at_10.name, "10");
}

/// A dump missing blocks 12 to 15, as MifareClassicTool writes one when it
/// could not read sector 3. Block 16 stays at 0x100, and the bytes between
/// are a hole that reads as missing.
#[test]
fn missing_blocks_leave_a_hole_and_the_rest_stay_in_place() {
    let keys: Vec<u8> = (0..12).chain(16..20).collect();
    let text = dump(&as_refs(&numbered(&keys)));
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    assert_eq!(inside.size_bits, 20 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 16).unwrap(), Value::UInt(16));
    assert_eq!(ev.node(&d, &[MEMORY, 0, 16]).unwrap().offset_bits, 0x100 * 8);
    assert_eq!(first_byte(&mut ev, &d, 19).unwrap(), Value::UInt(19));
    // A block in the hole is placed, and reading it says why it can't.
    assert_eq!(ev.node(&d, &[MEMORY, 0, 12]).unwrap().offset_bits, 0xC0 * 8);
    match first_byte(&mut ev, &d, 12) {
        Err(EvalError::Failed(why)) => assert!(why.contains("missing from the file"), "{why}"),
        other => panic!("{other:?}"),
    }
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len, h.why.as_str())).collect();
    assert_eq!(holes, [(0xC0, 0x40, "missing from the file")]);
    assert!(f.notes.is_empty(), "{f:?}");
    // Nothing comes of a byte in the hole.
    assert_eq!(ev.part_of(&d, inside.space, 0xC0).unwrap(), None);

    // Opened as a tab of its own, the hole reads as zeroes the source owns
    // up to, with a step of the trace that reads nothing.
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().expect("320 bytes is well under the cap");
    let space = ev.space(id).unwrap();
    let bytes = space.held().expect("held whole").to_vec();
    assert_eq!(bytes.len(), 320);
    assert_eq!(&bytes[0xC0..0x100], &[0u8; 0x40][..]);
    assert_eq!(bytes[0x100], 16);
    assert!(space.source().may_be_unreadable());
    let hole = ev.unreadable(id, 0xB0, 0x20).expect("a hole there");
    assert_eq!((hole.at, hole.len, hole.why.as_str()), (0xC0, 0x40, "missing from the file"));
    assert_eq!(ev.unreadable(id, 0x100, 0x10), None);
    let space = ev.space(id).unwrap();
    space.trace().check_tiles().unwrap();
    // The trace has a step for the hole that reads nothing. It is no step of
    // any run, so asked as a byte of a run it is nothing.
    let step = space.trace().map_out(0xD0).expect("a step for the hole");
    assert_eq!((step.kind, step.out_bytes.clone(), step.in_bits.is_empty()), (StepKind::Missing, 0xC0..0x100, true));
    assert_eq!(space.run_at(0xD0), None);
    assert_eq!(space.map_out(0xD0), Ok(None));
    // A block's byte maps to its own digit pair.
    let step = space.map_out(0x101).unwrap().unwrap();
    assert_eq!(step.kind, StepKind::Hex(1));
    assert_eq!(space.run_at(0x101).map(|r| r.out_bytes.clone()), Some(0x100..0x110));
    // The tab reads the hole as the listing does.
    let row = ev.tab_node(&d, id, &[12, 0]).unwrap();
    assert_eq!(row.value, Value::Unread { len: 1 });
    assert_eq!(row.unread.map(|u| (u.bits, u.of, u.why)), Some((8, 8, "missing from the file".into())));
    assert_eq!(ev.tab_node(&d, id, &[16, 0]).unwrap().value, Value::UInt(16));

    // The annotation column over the whole tab: the fields either side of
    // the hole, and over the hole the fields of its four blocks,
    // each saying why.
    let root = ev.space(id).unwrap().view().cloned().expect("a tab of a stream").root;
    let spans = crate::eval::tab::Tab::new(&mut ev, &d, root).spans(0, 320 * 8, 10_000).unwrap();
    let missing: Vec<_> = spans.iter().filter(|s| s.unread.is_some()).collect();
    assert!(missing.iter().all(|s| !s.gap && s.unread.as_ref().unwrap().why.contains("missing")), "{missing:?}");
    let said: Vec<_> = missing.iter().map(|s| (s.name.as_str(), s.offset_bits / 8, s.size_bits / 8)).collect();
    assert_eq!(said, (12..16).flat_map(|n| [("first", n * 16, 1), ("rest", n * 16 + 1, 15)]).collect::<Vec<_>>());
    assert!(spans.iter().any(|s| !s.gap && s.offset_bits < 0xC0 * 8), "fields before the hole");
    assert!(spans.iter().any(|s| !s.gap && s.offset_bits >= 0x100 * 8), "fields after the hole");
}

/// A block written twice keeps the first in the file, whether the second
/// spells its number the same way or as "01".
#[test]
fn a_repeated_block_keeps_the_first() {
    let members = vec![("0", block(0)), ("1", block(1)), ("1", block(0x41)), ("01", block(0x42)), ("2", block(2))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 3 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(1));
    let f = facts(&mut ev, &d);
    let blocks = ev.node(&d, &[0, 0]).unwrap();
    assert_eq!(blocks.child_count, 5);
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(2, crate::eval::PartNote::Repeated), (3, crate::eval::PartNote::Repeated)]);
    // The keyed lookup agrees: "01" and "1" are both member 1, and the first
    // in the file is the one found.
    assert_eq!(ev.node(&d, &[3]).unwrap().value.as_int(), Some(1));
    assert_eq!(ev.node(&d, &[2]).unwrap().value.as_int(), Some(10));
    match ev.node(&d, &[4]) {
        Err(EvalError::Failed(why)) => assert_eq!(why, "json.keys has no member keyed 4"),
        other => panic!("{other:?}"),
    }
}

/// A short block before another leaves the rest of its slot a hole; a short
/// last block ends the memory where its bytes end.
#[test]
fn a_short_block_leaves_the_rest_of_its_slot_missing() {
    let short = |n: u8| block(n)[..20].to_string();
    let members = vec![("0", block(0)), ("1", short(1)), ("2", block(2)), ("3", short(3))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    // The memory ends with the last block's ten bytes, which are too few for
    // one more 16-byte block of the layout.
    assert_eq!(inside.size_bits, 3 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 2).unwrap(), Value::UInt(2));
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(26, 6)]);
    assert_eq!(f.holes[0].why, "missing from the file: json.blocks.1 gives 10 of the 16 bytes");
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Short { len: 10, slot: 16 })]);
    // The block's own bytes still read.
    let hit = ev.part_of(&d, inside.space, 16 + 9).unwrap().unwrap();
    assert_eq!((hit.label.as_str(), hit.part_len), ("json.blocks.1", 10));
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let space = ev.space(id).unwrap();
    assert_eq!(space.len_bytes(), 3 * 16 + 10);
    space.trace().check_tiles().unwrap();
}

/// A block longer than its slot is cut to it: the memory has its first 16
/// bytes, and the block after it is where its number says.
#[test]
fn a_long_block_is_cut_to_its_slot() {
    let long = format!("{}EEFF", block(1));
    let members = vec![("0", block(0)), ("1", long), ("2", block(2))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    assert_eq!(inside.size_bits, 3 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(1));
    assert_eq!(first_byte(&mut ev, &d, 2).unwrap(), Value::UInt(2));
    let rest = ev.node(&d, &[MEMORY, 0, 1, 1]).unwrap();
    assert_eq!(rest.size_bits, 15 * 8);
    let f = facts(&mut ev, &d);
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Cut { len: 18, slot: 16 })]);
    assert!(f.holes.is_empty());
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let space = ev.space(id).unwrap();
    assert_eq!(&space.bytes()[16..32], &(0..16u8).map(|i| if i == 0 { 1 } else { i }).collect::<Vec<_>>()[..]);
    assert_eq!(space.bytes()[32], 2);
    space.trace().check_tiles().unwrap();
}

/// A key that is not a number places nothing, and is noted.
#[test]
fn a_key_that_is_not_a_number_places_nothing() {
    let members = vec![("0", block(0)), ("x", block(0x77)), ("+1", block(0x78)), ("1", block(1))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 2 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(1));
    let f = facts(&mut ev, &d);
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Unplaced), (2, crate::eval::PartNote::Unplaced)]);
}

/// A block that is not hex is a hole with the reason, and the blocks after it
/// are still placed.
#[test]
fn a_block_that_is_not_hex_is_a_hole_with_the_reason() {
    let bad = format!("0G{}", &block(1)[2..]);
    let odd = block(2)[..31].to_string();
    let members = vec![("0", block(0)), ("1", bad), ("2", odd), ("3", block(3))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 4 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 3).unwrap(), Value::UInt(3));
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len, h.why.as_str())).collect();
    assert_eq!(
        holes,
        [
            (16, 16, "couldn't decode json.blocks.1 (not hex: \"G\" at character 2 of the string)"),
            (32, 16, "couldn't decode json.blocks.2 (odd number of hex digits: 31)"),
        ]
    );
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Undecoded), (2, crate::eval::PartNote::Undecoded)]);
    match first_byte(&mut ev, &d, 1) {
        Err(EvalError::Failed(why)) => assert!(why.starts_with("couldn't decode json.blocks.1"), "{why}"),
        other => panic!("{other:?}"),
    }
    // Two holes next to each other, each with its own reason, in the tab.
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    assert_eq!(ev.unreadable(id, 0, 64).map(|u| u.at), Some(16));
    assert_eq!(ev.unreadable(id, 32, 32).map(|u| u.at), Some(32));
    ev.space(id).unwrap().trace().check_tiles().unwrap();
}

/// The template text writes where each part goes.
#[test]
fn the_template_text_writes_at() {
    let text = crate::template_text::render(&template());
    assert!(text.contains("stitched(from json.blocks[].(stream), at key * 16, each 16)"), "{text}");
    assert!(text.contains("json.keys[key 10]"), "{text}");
}

/// How long it takes to resolve the memory of a 4K card's 256 blocks, in
/// the build the tests run in. Printed only: run with `--nocapture` to see
/// it. The design (F3) warned that copying the JSON tree at every step of a
/// path made this grow with the square of the block count.
#[test]
fn time_to_join_256_blocks() {
    let keys: Vec<u8> = (0..=255).collect();
    let text = dump(&as_refs(&numbered(&keys)));
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let started = std::time::Instant::now();
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(inside.size_bits, 256 * 16 * 8);
    let opened = std::time::Instant::now();
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let opening = opened.elapsed();
    assert_eq!(ev.space(id).unwrap().bytes()[255 * 16], 255);
    println!("256 blocks: resolved in {elapsed:?}, opened as a tab in {opening:?}");
}

/// A key far past any card's memory places nothing rather than making a
/// stream of exabytes, and one past what a number holds does the same.
#[test]
fn a_key_too_large_for_any_card_places_nothing() {
    for huge in ["1000000000000000000", "100000000000000000000"] {
        let members = vec![("0", block(0)), (huge, block(0x55)), ("1", block(1))];
        let text = dump(&members);
        let d = doc(text.as_bytes());
        let mut ev = Evaluator::new(template());
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 2 * 16 * 8, "{huge}");
        let f = facts(&mut ev, &d);
        let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
        assert_eq!(notes, [(1, crate::eval::PartNote::Unplaced)], "{huge}");
    }
}

/// Holes at the front, holes past the last block when the stream is given a
/// length, and no blocks at all. The trace tiles in each, and a bit of the
/// block after a hole maps to that block's step, not the hole's.
#[test]
fn holes_at_either_end_and_an_empty_dump_tile() {
    // Block 0 missing: the trace starts with the hole.
    let text = dump(&as_refs(&numbered(&[1, 2])));
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(1));
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let space = ev.space(id).unwrap();
    space.trace().check_tiles().unwrap();
    assert_eq!(space.trace().map_out(0).map(|s| s.kind), Some(StepKind::Missing));
    let run = space.run_at(16).expect("block 1's run").clone();
    let first_bit = run.run_offset_bits;
    let step = space.map_in(first_bit).unwrap().expect("a step for block 1's first digits");
    assert_eq!((step.kind, step.out_bytes.clone()), (StepKind::Hex(1), 16..17));

    // No blocks at all: an empty memory.
    let text = dump(&[]);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).map(|n| n.size_bits).unwrap_or(0), 0);
}

/// The stream given a length past its last block ends in a hole, and one
/// given a length short of its blocks still holds them all.
#[test]
fn a_length_past_the_blocks_ends_in_a_hole_and_a_shorter_one_cuts_nothing() {
    let with_len = |len: u64| {
        let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex("block", T::bytes(E::Remaining))))]);
        let memory = T::stitched_at(
            vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()],
            E::JsonKey(0).mul(E::lit(16)),
            Some(E::lit(16)),
            Some(E::lit(len as i128)),
            T::bytes(E::Remaining),
        );
        Template::new("dump", T::structure("Dump", vec![("json", T::json_as(schema)), ("memory", memory)]))
    };
    let text = format!("{{\"blocks\": {{\"0\": \"{}\", \"1\": \"{}\"}}}}", block(0), block(1));
    let d = doc(text.as_bytes());

    let mut ev = Evaluator::new(with_len(64));
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 64 * 8);
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(32, 32)]);
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    let space = ev.space(id).unwrap();
    space.trace().check_tiles().unwrap();
    assert_eq!(space.trace().map_out(63).map(|s| s.kind), Some(StepKind::Missing));

    let mut ev = Evaluator::new(with_len(8));
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 32 * 8);
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    assert_eq!(ev.space(id).unwrap().bytes()[16], 1);
}

/// Placed a few blocks at a go, the claims carry across goes: the same
/// blocks land in the same places, with no note made twice.
#[test]
fn a_walk_cut_into_goes_places_the_same() {
    let members = vec![("0", block(0)), ("1", block(1)), ("1", block(0x41)), ("x", block(0x77)), ("3", block(3)), ("2", block(2))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut whole = Evaluator::new(template());
    let want = facts(&mut whole, &d);
    let mut ev = Evaluator::new(template());
    ev.set_slice(Some(1));
    let mut goes = 0;
    loop {
        goes += 1;
        assert!(goes < 200, "the walk is not getting any further");
        ev.begin_slice();
        match ev.joined_facts(&d, &[MEMORY]) {
            Ok(Some(f)) => {
                assert_eq!(format!("{f:?}"), format!("{want:?}"));
                break;
            }
            Ok(None) => panic!("not joined"),
            Err(EvalError::Busy { .. }) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(goes > 2, "{goes}");
    ev.set_slice(None);
    for n in 0..4 {
        assert_eq!(first_byte(&mut ev, &d, n).unwrap(), Value::UInt(n as u128));
    }
}

/// Typing new digits into a block changes the memory.
#[test]
fn an_edit_to_a_block_changes_the_memory() {
    let text = dump(&as_refs(&numbered(&[0, 1, 2])));
    let mut d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(1));
    let w = match ev.prepare_write(&d, &[0, 0, 1], &format!("7E{}", &block(1)[2..])) {
        Ok(w) => w,
        Err(e) => panic!("{e:?}"),
    };
    d.replace_bits(w.offset_bits, &w.data, w.n_bits, w.old_bits);
    ev.invalidate_from(w.offset_bits);
    assert_eq!(first_byte(&mut ev, &d, 1).unwrap(), Value::UInt(0x7E));
    assert_eq!(first_byte(&mut ev, &d, 2).unwrap(), Value::UInt(2));
}

/// A memory with each block at its key in bytes and no slot, so a block
/// takes only as many bytes as it has. The memory reads as one byte after
/// another.
fn slotless() -> Template {
    let schema = JsonSchema::object(None, vec![("blocks", JsonSchema::table("blocks", JsonSchema::hex("block", T::bytes(E::Remaining))))]);
    let memory = T::stitched_at(
        vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()],
        E::JsonKey(0),
        None,
        None,
        T::repeat(T::u8(), Until::End),
    );
    Template::new("dump", T::structure("Dump", vec![("json", T::json_as(schema)), ("memory", memory)]))
}

/// With no slot, a block that will not decode or is empty takes no room.
/// One placed inside another block's bytes is passed over, and the parts
/// after it still tile the stream.
#[test]
fn a_block_with_no_room_inside_another_is_passed_over() {
    for inside in ["zz", ""] {
        let text = format!("{{\"blocks\": {{\"0\": \"00112233\", \"2\": \"{inside}\", \"6\": \"4455\"}}}}");
        let d = doc(text.as_bytes());
        let mut ev = Evaluator::new(slotless());
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 8 * 8, "{inside:?}");
        let f = facts(&mut ev, &d);
        let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len, h.why.as_str())).collect();
        assert_eq!(holes, [(4, 2, "missing from the file")], "{inside:?}");
        let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().expect("8 bytes opens");
        let space = ev.space(id).unwrap();
        assert_eq!(space.len_bytes(), 8, "{inside:?}");
        assert_eq!(&space.bytes()[..4], &[0x00, 0x11, 0x22, 0x33]);
        assert_eq!(&space.bytes()[6..], &[0x44, 0x55]);
        space.trace().check_tiles().unwrap();
        let inner = ev.node(&d, &[MEMORY, 0]).unwrap().space;
        let hit = ev.part_of(&d, inner, 2).unwrap().unwrap();
        assert_eq!(hit.label.as_str(), "json.blocks.0", "{inside:?}");
    }
}

/// A last block that will not decode still takes its slot, as a hole that
/// says why, rather than leaving the stream to end before it.
#[test]
fn a_last_block_that_is_not_hex_is_a_hole_with_the_reason() {
    let members = vec![("0", block(0)), ("1", "zz".to_string())];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 2 * 16 * 8);
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(16, 16)]);
    assert!(f.holes[0].why.starts_with("couldn't decode json.blocks.1"), "{}", f.holes[0].why);
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Undecoded)]);
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().unwrap();
    assert_eq!(ev.unreadable(id, 0, 32).map(|u| u.at), Some(16));
    ev.space(id).unwrap().trace().check_tiles().unwrap();
}

/// A short block followed only by one that will not decode is still short:
/// the rest of its slot says which block gave too few bytes.
#[test]
fn a_short_block_before_one_that_is_not_hex_is_noted() {
    let members = vec![("0", block(0)[..16].to_string()), ("1", "zz".to_string())];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(8, 8), (16, 16)]);
    assert_eq!(f.holes[0].why, "missing from the file: json.blocks.0 gives 8 of the 16 bytes");
    let notes: Vec<_> = f.notes.iter().map(|(p, n)| (p[2], *n)).collect();
    assert_eq!(notes, [(1, crate::eval::PartNote::Undecoded), (0, crate::eval::PartNote::Short { len: 8, slot: 16 })]);
}

/// One stray block number far past the rest makes a stream too large to
/// hold whole that is nearly all hole. The memory still reads where its
/// blocks are, and opening it as a tab is refused as too large, not as a
/// part that failed.
#[test]
fn a_stray_key_past_the_cap_refuses_the_tab_as_too_large() {
    let members = vec![("0", block(0)), ("100000000", block(0x55))];
    let text = dump(&members);
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 100_000_001 * 16 * 8);
    assert_eq!(first_byte(&mut ev, &d, 0).unwrap(), Value::UInt(0));
    let f = facts(&mut ev, &d);
    let holes: Vec<_> = f.holes.iter().map(|h| (h.at, h.len)).collect();
    assert_eq!(holes, [(16, 100_000_000 * 16 - 16)]);
    assert_eq!(ev.open_space(&d, 0, &[MEMORY]).unwrap(), None);
    assert_eq!(ev.open_refusal(&[MEMORY]), Some(crate::codec::Refusal::TooLargeOutput));
}

/// The annotation column of the memory tab over a hole, when the JSON's own
/// hex strings were decoded first, so that the stitched space's number among
/// the decoded spaces is not the tab's number: the fields in the hole are
/// still said to be missing, asked from its start or from inside it.
#[test]
fn a_hole_spans_its_whole_stretch_whatever_the_space_numbers() {
    let keys: Vec<u8> = (0..12).chain(16..20).collect();
    let text = dump(&as_refs(&numbered(&keys)));
    let d = doc(text.as_bytes());
    let mut ev = Evaluator::new(template());
    // The keys' strings, each decoded into a space of its own.
    for k in 0..3 {
        ev.node(&d, &[0, 1, k, 0, 0]).unwrap();
    }
    let inside = ev.node(&d, &[MEMORY, 0]).unwrap();
    let id = ev.open_space(&d, 0, &[MEMORY]).unwrap().expect("320 bytes is well under the cap");
    assert_ne!(inside.space, id, "the test needs the two numberings to differ");
    let root = ev.space(id).unwrap().view().cloned().expect("a tab of a stream").root;
    for from in [0u64, 0xC0, 0xD0] {
        let spans = crate::eval::tab::Tab::new(&mut ev, &d, root.clone()).spans(from * 8, 320 * 8, 10_000).unwrap();
        let missing: Vec<_> = spans.iter().filter(|s| s.unread.as_ref().is_some_and(|u| u.why.contains("missing"))).collect();
        let first = from.max(0xC0);
        let at: Vec<_> = missing.iter().map(|s| (s.offset_bits / 8, s.size_bits / 8)).collect();
        assert_eq!(at, (first / 16..16).flat_map(|n| [(n * 16, 1), (n * 16 + 1, 15)]).collect::<Vec<_>>(), "from {from:#x}");
    }
}
