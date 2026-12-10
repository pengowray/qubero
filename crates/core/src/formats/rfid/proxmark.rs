//! What every Proxmark3 dump shares: the members of the JSON object that all
//! families write, the hex readings on them, and the join that turns
//! `blocks` into the tag's memory.

use crate::template::{Endian::Little, Expr as E, JsonSchema, Step, Template, Ty as T, Valid};

/// A member holding bytes written as hex digits, read as a run of bytes as
/// long as the digits make.
pub(super) fn hex_bytes(type_name: &str) -> JsonSchema {
    JsonSchema::hex(type_name, T::bytes(E::Remaining))
}

/// A member holding a fixed number of bytes written as hex digits, read as
/// `ty` when the digits make that many bytes. Any other number of bytes reads
/// as bytes with `wrong_size` marked on them, rather than failing on a value
/// that runs past the end.
fn hex_sized(type_name: &str, bytes: i128, ty: T, wrong_size: &str) -> JsonSchema {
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
/// then the memory. The memory takes up no bytes of the file, so the cursor
/// never lands on it, and a view offers to open it wherever the cursor is.
pub(super) fn template(name: &str, schema: JsonSchema, memory: T) -> Template {
    Template::new(name, T::structure("ProxmarkDump", vec![("json", T::json_as(schema)), ("memory", memory)]).open_anywhere(&["memory"]))
}
