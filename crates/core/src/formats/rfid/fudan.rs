//! Fudan Microelectronics dumps: FileType `fudan`.
//!
//! `hf fudan dump` reads a tag without authenticating. It reads 64 blocks from
//! an FM11RF008M and 8 blocks from an FM11RF005M, FM11RF005SH or FM11RF08SH,
//! and keeps 4 bytes of each. The file does not say which of them it read, and
//! the sizes do not tell the last three apart, so a dump of 8 or 64 blocks
//! reads as numbered blocks. Only a memory of 16 blocks, all that an FM11RF005M
//! has, is read with a layout.
//!
//! The client at the commit below writes the JSON from the wrong bytes: it
//! hands the memory to a writer that expects a record with the card's UID,
//! ATQA, SAK and a pointer to the memory. `Card.UID` then holds the first bytes
//! of the memory, `Card.ATQA` and `Card.SAK` hold others, and `blocks` is read
//! from an address made of unrelated bytes. The `.bin` file written with it has
//! the memory, with other bytes in any block that the client could not read, and
//! the memory template reads it. A JSON file that another program
//! wrote may have the right blocks, and the two can't be told apart, so this
//! reads `blocks` as they are and says in the docs what the client does. No
//! field is compared with `Card`.
//!
//! Sources:
//! - Shanghai Fudan Microelectronics, "FM11RF005M 512Bits Contactless Smart
//!   Card IC Functional Specification", version 1.1, May 2008: section 5.1,
//!   Table 5-1 (access rights) and Table 5-2 (chip code).
//! - The Proxmark3 client at commit a40cdad2, `cmdhffudan.c` and
//!   `fileutils.c`. Its own comment calls its list of chip types unsure.
//!
//! Not checked: no data sheet was found for the FM11RF005SH, FM11RF008M or
//! FM11RF08SH. That an FM11RF005SH has the FM11RF005M's layout, and that the
//! blocks of the other two are 16 bytes long with 4 of them in the dump, are
//! not known, and the docs shown to the reader do not say so.

use super::proxmark;
use crate::template::{Expr as E, JsonSchema, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    let uid = T::structure("FudanCardUid", vec![("bytes", T::bytes(E::Remaining))])
        .doc("May not be the tag's UID. Proxmark3's hf fudan dump writes the first bytes of the tag's memory here by mistake, and other bytes of the memory in ATQA and SAK.");
    let mut card = proxmark::card(T::hex_number(T::u8()), vec![]);
    card.members.retain(|(name, _)| name != "UID");
    card.members.insert(0, ("UID".into(), std::sync::Arc::new(JsonSchema::hex("UID", uid))));
    proxmark::template(name, proxmark::dump(card, vec![]), proxmark::joined_blocks(4, memory(true)))
}

pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

const BLOCK: i128 = 4;
/// All the memory of an FM11RF005M: 16 blocks.
const FM11RF005M: i128 = 16 * BLOCK;

/// The chips `hf fudan dump` reads this many bytes from, and the one whose
/// whole memory is 64 bytes.
const CHIPS: &[(i128, &str)] = &[(8 * BLOCK, "FM11RF005M, FM11RF005SH or FM11RF08SH"), (FM11RF005M, "FM11RF005M"), (64 * BLOCK, "FM11RF008M")];

/// The memory. `in_dump` is whether a dump's JSON is around it.
fn memory(in_dump: bool) -> T {
    let room = |bytes: i128| E::Remaining.greater_or_equal(E::lit(bytes));
    let another = || E::idx().less_than(E::lit(proxmark::MAX_BLOCKS)).both(room(BLOCK));
    let is_005m = || E::SpaceSize.equal_to(E::lit(FM11RF005M));
    let blocks_doc = match in_dump {
        true => "The dump's blocks, with 4 bytes of each. If Proxmark3's hf fudan dump wrote this file, these bytes are not the tag's memory. The .bin file that the command writes along with the JSON file has the tag's memory, except for blocks that the command could not read. On an FM11RF005M, block 0 is the customer ID and manufacturer ID, 2 bytes each, and block 1 is the serial number.",
        false => "4 bytes of each block. On an FM11RF005M, block 0 is the customer ID and manufacturer ID, 2 bytes each, and block 1 is the serial number.",
    };
    T::structure(
        "FudanMemory",
        vec![
            ("chip", T::enum_ranged("FudanChip", T::computed(E::SpaceSize), CHIPS, &[(0, 1, "unknown size, {n} bytes")])),
            ("fm11rf005m", T::when(is_005m(), fm11rf005m())),
            ("blocks", T::when(is_005m().negate().both(room(BLOCK)), T::repeat(T::bytes(E::lit(BLOCK)), Until::While(another())))),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_elem_named_from("blocks", E::words("block {}", E::idx()))
    .field_doc("chip", "Chips that match the size of this memory: Proxmark3 reads that many bytes from the chip, or the chip has that many bytes in all. The file does not say which chip it is.")
    .field_doc("blocks", blocks_doc)
    .field_doc("rest", "Bytes after the last whole block.")
}

/// All 16 blocks of an FM11RF005M.
fn fm11rf005m() -> T {
    let blocks = |n: i128| T::array(T::bytes(E::lit(BLOCK)), E::lit(n));
    T::structure(
        "Fm11rf005m",
        vec![("customer_id", T::bytes(E::lit(2))), ("manufacturer_id", T::bytes(E::lit(2))), ("serial_number", T::bytes(E::lit(4))), ("data", blocks(6)), ("protected_data", blocks(8))],
    )
    .field_elem_named_from("data", E::words("block {}", E::idx().add(E::lit(2))))
    .field_elem_named_from("protected_data", E::words("block {}", E::idx().add(E::lit(8))))
    .doc("This memory is read as an FM11RF005M's because it has 64 bytes. The file does not say which chip it is, and the layouts of the FM11RF005SH and FM11RF08SH were not checked.")
    .field_doc("customer_id", "Customer ID (CID). Blocks 0 and 1 are read-only.")
    .field_doc("manufacturer_id", "Manufacturer ID (MID).")
    .field_doc("serial_number", "Chip serial number (SN), different on every chip.")
    .field_doc("data", "Blocks 2 to 7. Any reader can read them. Writing needs authentication.")
    .field_doc("protected_data", "Blocks 8 to 15. Both reading and writing need authentication.")
}
