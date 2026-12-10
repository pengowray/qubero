//! What every Proxmark3 dump shares: the members of the JSON object that all
//! families write, the hex readings on them, and the join that turns
//! `blocks` into the tag's memory.

use crate::template::{Endian::Little, Expr as E, JsonSchema, Step, Template, Ty as T};

/// A member holding bytes written as hex digits, read as a run of bytes as
/// long as the digits make.
pub(super) fn hex_bytes(type_name: &str) -> JsonSchema {
    JsonSchema::hex(type_name, T::bytes(E::Remaining))
}

/// The members of `Card` that every family with an ISO 14443-A answer to
/// select writes, then `extra`. The writer takes them from what the card sent
/// when it was selected; for MIFARE Classic it derives them from block 0.
/// ATQA is two bytes written in the order the card sent them, low byte first.
pub(super) fn card(extra: Vec<(&str, JsonSchema)>) -> JsonSchema {
    let mut members = vec![
        ("UID", hex_bytes("UID")),
        ("ATQA", JsonSchema::hex("ATQA", T::u16(Little))),
        ("SAK", JsonSchema::hex("SAK", T::u8())),
        ("ATS", hex_bytes("ATS")),
    ];
    members.extend(extra);
    JsonSchema::object(Some("Card"), members)
}

/// The dump's JSON object: `Card` as given, `blocks` with each block read as
/// bytes, then `extra`. `Created` and `FileType` stay text. Members a family
/// does not name read as plain JSON.
pub(super) fn dump(card: JsonSchema, extra: Vec<(&str, JsonSchema)>) -> JsonSchema {
    let mut members = vec![("Card", card), ("blocks", JsonSchema::table("blocks", hex_bytes("block")))];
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

/// A dump's template: the JSON first, so that the memory can read from it,
/// then the memory.
pub(super) fn template(name: &str, schema: JsonSchema, memory: T) -> Template {
    Template::new(name, T::structure("ProxmarkDump", vec![("json", T::json_as(schema)), ("memory", memory)]))
}
