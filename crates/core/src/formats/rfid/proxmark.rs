//! What every Proxmark3 dump shares: the members of the JSON object that all
//! families write, the hex readings on them, and the join that turns
//! `blocks` into the tag's memory.
//!
//! Also the generic template, `proxmark`, for the `raw` FileType and for a
//! FileType the table does not know, and the stub every family reads with
//! until its own file is written: the JSON with hex readings on `blocks` and
//! `raw`, and the memory as blocks of the family's size.

use super::{Family, Memory};
use crate::template::{Endian::Little, Expr as E, JsonSchema, SameAs, Step, Template, Ty as T, Until, Valid};

/// A member holding bytes written as hex digits, read as a run of bytes as
/// long as the digits make.
pub(super) fn hex_bytes(type_name: &str) -> JsonSchema {
    JsonSchema::hex(type_name, T::bytes(E::Remaining))
}

/// One block of the tag's memory, written as hex digits. A digit may be `-`,
/// which MifareClassicTool writes for the bytes it could not read. Those bytes
/// are unknown in the memory, and the rest of the block reads.
pub(super) fn hex_block() -> JsonSchema {
    JsonSchema::hex_or_dash("block", T::bytes(E::Remaining))
}

/// A member holding a fixed number of bytes written as hex digits, read as
/// `ty` when the digits make that many bytes. Any other number of bytes reads
/// as bytes with `wrong_size` marked on them, rather than failing on a value
/// that runs past the end.
pub(super) fn hex_sized(type_name: &str, bytes: i128, ty: T, wrong_size: &str) -> JsonSchema {
    let other = T::structure("WrongSize", vec![("bytes", T::bytes(E::Remaining))])
        .field_valid("bytes", Valid::Expr { expr: E::lit(0), msg: Some(wrong_size.into()) });
    JsonSchema::hex(type_name, T::switch(E::SpaceSize.equal_to(E::lit(bytes)), vec![(1, ty)], other))
}

/// The members of `Card` that every family with an ISO 14443-A answer to
/// select writes, then `extra`. The writer takes them from what the card sent
/// when it was selected; for MIFARE Classic it derives them from block 0.
/// ATQA is two bytes written in the order the card sent them, low byte first.
/// `sak` is the SAK byte's type, so that a family can name the values its
/// cards answer with.
pub(super) fn card(sak: T, extra: Vec<(&str, JsonSchema)>) -> JsonSchema {
    let mut members = vec![
        ("UID", hex_bytes("UID")),
        ("ATQA", hex_sized("ATQA", 2, T::hex_number(T::u16(Little)), "ATQA should be 2 bytes (4 hex digits)")),
        ("SAK", hex_sized("SAK", 1, sak, "SAK should be 1 byte (2 hex digits)")),
        ("ATS", hex_bytes("ATS")),
    ];
    members.extend(extra);
    JsonSchema::object(Some("Card"), members)
}

/// The dump's JSON object: `Card` as given, `blocks` with each block read as
/// bytes, then `extra`. `Created` and `FileType` stay text. Members a family
/// does not name read as plain JSON.
pub(super) fn dump(card: JsonSchema, extra: Vec<(&str, JsonSchema)>) -> JsonSchema {
    let mut members = vec![("Card", card), ("blocks", JsonSchema::table("blocks", hex_block()))];
    members.extend(extra);
    JsonSchema::object(Some("Proxmark3 dump"), members)
}

/// The tag's memory: each entry of `json.blocks` decoded and placed at its key
/// times `block_bytes`, in a slot of that many bytes, read as `layout`. A
/// block missing from the file leaves a hole that reads as missing, and the
/// blocks after it stay where their numbers put them.
pub(super) fn joined_blocks(block_bytes: u32, layout: T) -> T {
    let size = E::lit(i128::from(block_bytes));
    T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(size.clone()), Some(size), None, layout)
}

/// The dump's JSON, which may have comments in it: the client does not write
/// them, and people who share dumps add them by hand.
fn json(schema: JsonSchema) -> T {
    T::json_as(schema.with_comments())
}

/// A dump's template: the JSON first, so that the memory can read from it,
/// then the memory. The memory takes up no bytes of the file, so the cursor
/// never lands on it, and a view offers to open it wherever the cursor is.
pub(super) fn template(name: &str, schema: JsonSchema, memory: T) -> Template {
    Template::new(name, T::structure("ProxmarkDump", vec![("json", json(schema)), ("memory", memory)]).open_anywhere(&["memory"]))
}

/// A dump's template with no memory: a key file or a nonce capture.
pub(super) fn template_without_memory(name: &str, schema: JsonSchema) -> Template {
    Template::new(name, T::structure("ProxmarkDump", vec![("json", json(schema))]))
}

/// The tag's memory from the one hex string `json.raw`, read as `layout`:
/// the `raw` FileType, and the old `14b`, `15693` and `legic`.
pub(super) fn joined_raw(layout: T) -> T {
    T::stitched_at(vec![Step::field("json"), Step::field("raw"), Step::stream()], E::lit(0), None, None, layout)
}

/// The tag's memory from `json.blocks` when the block size is not known
/// ahead: each block placed at its key times its own length, in a slot of
/// that length. The length is half the block's hex digits, so a block with
/// spaces between its digits is placed too far on. A block shorter than the
/// others is placed at its key times its own length too, which puts it over
/// earlier blocks, where it is marked as overlapping them and left out.
///
/// What the generic template and a stub for ISO 15693 `v4` and `v5` use. A
/// family that knows its block size, or can read it from the JSON at the
/// `memory` field (`Card.bytesperpage`), should use [`joined_blocks`]: the
/// place of each block is worked out with the block as the frame, where no
/// other member of the JSON can be named.
pub(super) fn joined_blocks_own_size(layout: T) -> T {
    let size = E::Remaining.div(E::lit(2));
    T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(size.clone()), Some(size), None, layout)
}

/// Say that `field` of `memory` holds the bytes the dump repeats in the member
/// `member` of `Card`. Only for a memory with the dump's JSON around it.
pub(super) fn copied_in_card(memory: T, field: &str, member: &str) -> T {
    memory.field_same_as(field, SameAs::whole(E::within(&["json", "Card", member])))
}

/// A field that is not there, standing in for `memory` in a dump that has
/// none, such as a nonce capture without its data.
pub(super) fn no_memory() -> T {
    T::when(E::lit(0), T::bytes(E::lit(0)))
}

/// At most this many blocks are read as blocks; any bytes after them are
/// `rest`. No family's memory has more than 2,048 blocks, and a stray block
/// number such as `"10000000"` makes a memory of many megabytes, nearly all
/// of it missing, that would otherwise be walked a block at a time.
pub(super) const MAX_BLOCKS: i128 = 4096;

/// Memory read as blocks of `block_bytes` each, while a whole block fits, up
/// to [`MAX_BLOCKS`], then whatever is left. What every family reads its
/// memory as until its own layout is written.
pub(super) fn blocks(block_bytes: u32) -> T {
    let n = i128::from(block_bytes);
    let another = E::idx().less_than(E::lit(MAX_BLOCKS)).both(E::Remaining.less_than(E::lit(n)).negate());
    T::structure("Memory", vec![("blocks", T::repeat(T::bytes(E::lit(n)), Until::While(another))), ("rest", T::when(E::Remaining, T::bytes(E::Remaining)))])
        .field_doc("rest", "Bytes after the last whole block.")
}

/// The JSON of a dump that no family has typed yet: `blocks` and `raw` read
/// as hex, and every other member as plain JSON.
pub(super) fn generic_schema() -> JsonSchema {
    JsonSchema::object(Some("Proxmark3 dump"), vec![("blocks", JsonSchema::table("blocks", hex_block())), ("raw", hex_bytes("raw"))])
}

/// The memory of a dump whose FileType's row says it is kept `memory`, read
/// as `layout`.
fn memory_of(memory: Memory, layout: T) -> T {
    match memory {
        Memory::Blocks(n) => joined_blocks(n, layout),
        Memory::BlocksSizedByCard => joined_blocks_own_size(layout),
        Memory::Raw => joined_raw(layout),
        Memory::None => no_memory(),
    }
}

/// The `memory` field of a family's dump: the same for every FileType of the
/// family when their rows agree, and otherwise chosen by `json.FileType`. A
/// FileType the family does not list is read as blocks of their own length.
/// Nothing when no FileType of the family has a memory.
fn family_memory(family: Family, layout: impl Fn() -> T) -> Option<T> {
    let kinds: Vec<_> = family.kinds().collect();
    if kinds.iter().all(|k| !k.has_memory()) {
        return None;
    }
    if kinds.iter().all(|k| k.memory == kinds[0].memory) {
        return Some(memory_of(kinds[0].memory, layout()));
    }
    let cases = kinds.iter().map(|k| (k.file_type, memory_of(k.memory, layout()))).collect();
    Some(T::matches(E::within(&["json", "FileType"]), cases, joined_blocks_own_size(layout())))
}

/// A family's dump template until its own file replaces it: the generic JSON,
/// and the memory as blocks of the family's size.
pub(super) fn stub_template(name: &str, family: Family) -> Template {
    let size = family.block_bytes().unwrap_or(4);
    match family_memory(family, || blocks(size)) {
        Some(memory) => template(name, generic_schema(), memory),
        None => template_without_memory(name, generic_schema()),
    }
}

/// A family's memory on its own until its own file replaces it: blocks of the
/// family's size.
pub(super) fn stub_memory_template(name: &str, family: Family) -> Template {
    Template::new(name, blocks(family.block_bytes().unwrap_or(4)))
}

/// The generic template, `proxmark`: the generic JSON, and the memory from
/// `raw` for the FileTypes that keep it there, or else from `blocks`, placed
/// by their keys and their own length, as bytes.
pub(super) fn generic_template(name: &str) -> Template {
    let raw = super::KINDS.iter().filter(|k| k.memory == Memory::Raw).map(|k| (k.file_type, joined_raw(T::bytes(E::Remaining)))).collect();
    let memory = T::matches(E::within(&["json", "FileType"]), raw, joined_blocks_own_size(T::bytes(E::Remaining)));
    template(name, generic_schema(), memory)
}

#[cfg(test)]
mod tests {
    use super::{generic_template, stub_memory_template, stub_template};
    use crate::document::Document;
    use crate::eval::Evaluator;
    use crate::formats::rfid::Family;
    use crate::source::MemSource;
    use crate::template::Template;

    /// The template a test reads with: the stub for a family, built here
    /// rather than found by the family's name, so that these tests keep
    /// testing the stub once a family's own template replaces it.
    fn stub(family: Family) -> Template {
        stub_template("stub", family)
    }

    /// The dump read with `template`: how many bytes its memory has and the slot
    /// the join found, or nothing when the dump has no memory field. Every
    /// node is read on the way, and one that does not read panics.
    fn memory(template: Template, dump: &str) -> Option<(u64, Option<u64>)> {
        let mut ev = Evaluator::new(template);
        let d = Document::new(MemSource(dump.as_bytes().to_vec()));
        fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize]) {
            let n = ev.node(d, path).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
            for i in 0..n.child_count as usize {
                read_all(ev, d, &[path, &[i]].concat());
            }
        }
        read_all(&mut ev, &d, &[]);
        let m = ev.child_named(&d, &[], "memory").unwrap()?;
        if ev.node(&d, &m).unwrap().absent {
            return None;
        }
        let facts = ev.joined_facts(&d, &m).unwrap().expect("a joined stream");
        assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{facts:?}");
        let bytes = ev.node(&d, &[m.as_slice(), &[0]].concat()).unwrap().size_bits / 8;
        Some((bytes, facts.slot))
    }

    #[test]
    fn an_unknown_file_type_is_placed_by_each_blocks_own_length() {
        let dump = r#"{"FileType":"xyz","blocks":{"1":"44556677","0":"00112233"}}"#;
        assert_eq!(memory(generic_template("proxmark"), dump), Some((8, Some(4))));
    }

    #[test]
    fn a_raw_string_is_the_whole_memory() {
        let dump = r#"{"Created":"proxmark3","FileType":"raw","raw":"0011223344"}"#;
        assert_eq!(memory(generic_template("proxmark"), dump), Some((5, None)));
        let old = r#"{"Created":"proxmark3","FileType":"15693","raw":"0011223344556677"}"#;
        assert_eq!(memory(stub(Family::Iso15693), old), Some((8, None)));
    }

    #[test]
    fn a_family_stub_reads_each_file_type_with_its_own_block_size() {
        let v3 = r#"{"FileType":"15693 v3","blocks":{"0":"0011223344556677","1":"8899AABBCCDDEEFF"}}"#;
        assert_eq!(memory(stub(Family::Iso15693), v3), Some((16, Some(8))));
        let v5 = r#"{"FileType":"15693 v5","Card":{"bytesperpage":"08"},"blocks":{"0":"0011223344556677","1":"8899AABBCCDDEEFF"}}"#;
        assert_eq!(memory(stub(Family::Iso15693), v5), Some((16, Some(8))));
        let v2 = r#"{"FileType":"14b v2","blocks":{"0":"00112233","1":"44556677"}}"#;
        assert_eq!(memory(stub(Family::St25tb), v2), Some((8, Some(4))));
    }

    #[test]
    fn a_nonce_capture_without_data_has_no_memory() {
        let nonces = r#"{"Created":"proxmark3","FileType":"fm11rf08s_nonces","nt":{"0":{"a":"01020304","b":"05060708"}}}"#;
        assert_eq!(memory(stub(Family::Fm11rf08s), nonces), None);
        // The root still names the memory as one to offer, and the field
        // says it is absent, which the web asks before offering it.
        let mut ev = Evaluator::new(stub(Family::Fm11rf08s));
        let d = Document::new(MemSource(nonces.as_bytes().to_vec()));
        assert_eq!(ev.node(&d, &[]).unwrap().open_anywhere, vec![1]);
        assert!(ev.node(&d, &[1]).unwrap().absent);
        let keys = r#"{"Created":"proxmark3","FileType":"mfpkeys","Card":{"UID":"04112233445566"}}"#;
        assert_eq!(memory(stub(Family::Mfp), keys), None);
    }

    #[test]
    fn a_stray_block_number_reads_as_capped_blocks_and_rest() {
        let dump = r#"{"FileType":"mfu","blocks":{"0":"00112233","100000":"44556677"}}"#;
        let mut ev = Evaluator::new(stub(Family::Mfu));
        let d = Document::new(MemSource(dump.as_bytes().to_vec()));
        let m = ev.child_named(&d, &[], "memory").unwrap().unwrap();
        let blocks = ev.child_named(&d, &[m.as_slice(), &[0]].concat(), "blocks").unwrap().unwrap();
        assert_eq!(ev.node(&d, &blocks).unwrap().child_count, super::MAX_BLOCKS as u64);
        // The rest is there, and mostly missing from the file, so its value
        // does not read: only that it is found is asked.
        assert!(ev.child_named(&d, &[m.as_slice(), &[0]].concat(), "rest").unwrap().is_some());
        assert_eq!(ev.node(&d, &[m.as_slice(), &[0]].concat()).unwrap().size_bits / 8, 400_004);
    }

    #[test]
    fn a_memory_template_reads_bare_bytes() {
        let mut ev = Evaluator::new(stub_memory_template("stub", Family::Mfu));
        let d = Document::new(MemSource((0u8..10).collect()));
        let blocks = ev.child_named(&d, &[], "blocks").unwrap().unwrap();
        assert_eq!(ev.node(&d, &blocks).unwrap().child_count, 2);
        let rest = ev.child_named(&d, &[], "rest").unwrap().unwrap();
        assert_eq!(ev.node(&d, &rest).unwrap().size_bits, 16);
    }

    /// The cost of placing blocks by their own length: a short last block
    /// lands over an earlier one, is noted, and is left out of the memory.
    #[test]
    fn a_short_last_block_of_unknown_size_is_noted_and_left_out() {
        let dump = r#"{"FileType":"xyz","blocks":{"0":"00112233","1":"44556677","2":"8899"}}"#;
        let mut ev = Evaluator::new(generic_template("proxmark"));
        let d = Document::new(MemSource(dump.as_bytes().to_vec()));
        let facts = ev.joined_facts(&d, &[1]).unwrap().unwrap();
        assert_eq!(facts.notes.len(), 1, "{facts:?}");
        assert_eq!(ev.node(&d, &[1, 0]).unwrap().size_bits / 8, 8);
    }
}
