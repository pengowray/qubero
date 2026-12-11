//! MIFARE Classic dumps: FileTypes `mfcard`, `mfc v2` and `mfc v3`.
//!
//! The memory is 16-byte blocks grouped into sectors. Sectors 0 to 31 have 4
//! blocks and sectors 32 to 39 have 16, so a Mini is 5 sectors, a 1K 16, a 2K
//! 32 and a 4K 40. The last block of every sector is its trailer: key A, the
//! access bits, a user byte and key B. Block 0 is the manufacturer block,
//! which starts with the UID.
//!
//! The sectors repeat while a whole sector fits, up to 40, rather than being
//! counted from the card's size, so a partial dump or a card of an unlisted
//! size still reads, and nothing about the sectors' sizes depends on their
//! bytes: a sector missing from the file is a hole, and the sectors after it
//! stay at the offsets their numbers give.
//!
//! A card with a MIFARE Application Directory has it read again after the
//! sectors, along with the NDEF data in the sectors it names: see `mad.rs`.
//!
//! The three FileTypes differ only in `Card`: `mfc v3` adds `ATS` and
//! `SIGNATURE`, and older `mfcard` files from some tools have no `Card` at
//! all. One schema with every member serves all three.

use super::mad;
use super::proxmark::{self, hex_bytes};
use crate::template::{Endian::Big, Endian::Little, Expr as E, JsonSchema, SameAs, Template, Ty as T, Until, Valid};

pub(super) fn template(name: &str) -> Template {
    let sak = T::enumeration_hex("ClassicSak", T::u8(), SAKS);
    let card = proxmark::card(sak, vec![("SIGNATURE", hex_bytes("signature"))]);
    let sector_keys = JsonSchema::object(
        Some("sector keys"),
        vec![("KeyA", hex_bytes("key")), ("KeyB", hex_bytes("key")), ("AccessConditions", hex_bytes("access bits and user byte"))],
    );
    let schema = proxmark::dump(card, vec![("SectorKeys", JsonSchema::table("SectorKeys", sector_keys))]);
    mad::with_types(proxmark::template(name, schema, proxmark::joined_blocks(16, memory(true))))
}

/// The memory on its own, with no JSON around it. The layout reads only the
/// memory's own bytes, so it is the same as in the dump but for the links to
/// `Card` and `SectorKeys`.
pub(super) fn memory_template(name: &str) -> Template {
    mad::with_types(Template::new(name, memory(false)))
}

/// The card's names, by the SAK it answers a select with. 0x08 and 0x18 are
/// NXP's; the others are values seen on Classic cards from other makers.
const SAKS: &[(i128, &str)] = &[
    (0x08, "MIFARE Classic 1K"),
    (0x09, "MIFARE Classic Mini"),
    (0x18, "MIFARE Classic 4K"),
    (0x88, "MIFARE Classic 1K (Infineon)"),
    (0x28, "MIFARE Classic emulated on SmartMX"),
    (0x38, "MIFARE Classic emulated on SmartMX"),
];

/// The card's names, by how many bytes of memory the dump holds.
const TAGS: &[(i128, &str)] = &[(320, "MIFARE Classic Mini"), (1024, "MIFARE Classic 1K"), (2048, "MIFARE Classic 2K"), (4096, "MIFARE Classic 4K")];

/// A card has at most 40 sectors: blocks are numbered with one byte, so
/// block 255, the last block of a 4K card, is the highest there can be.
const MAX_SECTORS: i128 = 40;

/// The whole memory: the card's name, the whole sectors, whatever is left,
/// then the application directory and NDEF data of a card that has them.
/// Shared: `fm11rf08s.rs` reads its 1K memory with this. A template that has it
/// needs the types [`mad::with_types`] adds.
///
/// `in_dump` is whether it is the memory of a dump whose JSON has `Card` and
/// `SectorKeys`, which repeat the UID, SAK, ATQA, keys and access bits. An
/// FM11RF08S capture has neither member, and memory on its own has no JSON.
///
/// The sectors are counted before each is read, by whether a whole one still
/// fits, rather than read until the memory ends. Read to the end, a memory
/// shorter than sector 0 would fail outright, and the bytes of a sector the
/// dump stops part way through would belong to nothing. Those bytes go in
/// `rest` instead, and so do bytes past sector 39: a stray block number such
/// as 10000000 makes a memory of 160 MB, nearly all of it missing, and
/// reading it as sectors would walk six hundred thousand of them.
pub(super) fn memory(in_dump: bool) -> T {
    let sector_bytes = E::cond(E::idx().less_than(E::lit(32)), E::lit(64), E::lit(256));
    let another = E::idx().less_than(E::lit(MAX_SECTORS)).both(E::Remaining.less_than(sector_bytes).negate());
    let mut fields = vec![
        ("tag", T::enumeration("ClassicCard", T::computed(E::SpaceSize), TAGS)),
        ("sectors", T::repeat(sector(in_dump), Until::While(another))),
        ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
    ];
    fields.extend(mad::fields());
    let memory = T::structure("ClassicMemory", fields)
    .field_doc("tag", "Which card this is, from how many bytes of memory the dump holds. A partial dump or a card of another size shows the byte count.")
    .field_doc("rest", "Bytes after the last whole sector: a sector the dump stops part way through, or blocks numbered past 255, which no MIFARE Classic card has.")
    .field_doc("mad", mad::MAD_DOC)
    .field_doc("mad_sector_16", mad::MAD_SECTOR_16_DOC)
    .field_doc("ndef_may_be_incomplete", mad::NDEF_MAY_BE_INCOMPLETE_DOC)
    .field_doc("ndef", mad::NDEF_DOC);
    // Sized, so that a field of it that fails does not fail the memory around
    // it.
    T::sized(E::Remaining, memory)
}

/// Sector 0 holds the manufacturer block, sectors 1 to 31 are 4 blocks, and
/// from sector 32 on they are 16. Chosen by the sector's number alone.
fn sector(in_dump: bool) -> T {
    let small = T::structure("Sector", vec![("data", T::array(block(), E::lit(3))), ("trailer", trailer(in_dump))]);
    let large = T::structure("LargeSector", vec![("data", T::array(block(), E::lit(15))), ("trailer", trailer(in_dump))])
        .field_doc("data", "Sectors 32 to 39 of a 4K card have 15 data blocks. Each access condition covers five of them.");
    let first = T::structure("Sector0", vec![("manufacturer", manufacturer(in_dump)), ("data", T::array(block(), E::lit(2))), ("trailer", trailer(in_dump))]);
    T::switch(E::idx(), vec![(0, first)], T::switch(E::idx().less_than(E::lit(32)), vec![(1, small)], large))
}

/// A byte shown in hex, the way people who work with these cards write the
/// card-level bytes: SAK 0x08, not 8.
fn hex_u8() -> T {
    T::hex_number(T::u8())
}

fn block() -> T {
    T::bytes(E::lit(16))
}

/// Byte `n` of the memory. Block 0 is always at the start of the memory, so
/// the manufacturer block can look at its own bytes before deciding how they
/// are laid out.
fn byte(n: i128) -> E {
    E::PeekIn { at: Box::new(E::lit(n * 8)), bits: 8, endian: Big }
}

/// The XOR of the first four bytes: what BCC holds after a 4-byte UID.
fn uid_xor() -> E {
    byte(0).bit_xor(byte(1)).bit_xor(byte(2)).bit_xor(byte(3))
}

/// Whether block 0 starts with a 7-byte UID. The rule the Proxmark3 client
/// uses to fill in `Card` from block 0: a 4-byte UID when byte 4 is its BCC
/// and the top two bits of byte 6 are clear; otherwise a 7-byte UID when the
/// top two bits of byte 8 are 01, which is the UID size field of an ATQA for
/// a 7-byte UID. Anything else is taken as a 4-byte UID, with its BCC marked
/// wrong.
///
/// Read from the block rather than from `Card.UID`, because some writers
/// leave `Card` out, and the layout should read memory that came without any
/// JSON.
fn seven_byte_uid() -> E {
    let four = byte(4).equal_to(uid_xor()).both(byte(6).shr(E::lit(6)).equal_to(E::lit(0)));
    four.negate().both(byte(8).shr(E::lit(6)).equal_to(E::lit(1)))
}

/// Not in NXP's data sheets. The Proxmark3 project's notes on block 0 have it
/// (`magic_cards_notes.md`), and the cards it tells apart by block 0 have the
/// pairs 08 and 88, and 09 and 89. Infineon's cards answer with 88 too, so a
/// stored 88 does not say what the card answers with.
const STORED_SAK: &str = "Many NXP cards store the SAK in memory with 0x80 added, and answer readers without it.";

const NO_UID: &str = "Card.UID is empty. Proxmark3 then writes SAK 00 and ATQA 0000 as placeholders.";

/// Block 0. NXP defines only the UID and calls the rest manufacturer data;
/// most cards put SAK and ATQA right after the UID and its BCC.
///
/// Without the first 9 bytes the block does not say how long the UID is. A dump
/// is then read by the length of `Card.UID`, and memory on its own, or a dump
/// with no such member, as having a 4-byte UID. So a field with bytes missing is
/// still listed, with what `Card` has for it.
///
/// A dump's `Card` has the same UID, SAK and ATQA, with the ATQA's bytes in the
/// order block 0 has them.
fn manufacturer(in_dump: bool) -> T {
    let sak = "Often the SAK the card answers a select with. NXP calls this byte manufacturer data, so a card may hold something else here.";
    let atqa = "Often the ATQA the card answers a request with, low byte first. NXP calls these bytes manufacturer data, so a card may hold something else here.";
    let uid4 = T::structure(
        "ManufacturerBlock",
        vec![("uid", T::bytes(E::lit(4))), ("bcc", hex_u8()), ("sak", hex_u8()), ("atqa", T::hex_number(T::u16(Little))), ("manufacturer_data", T::bytes(E::lit(8)))],
    )
    .field_valid("bcc", Valid::Expr { expr: E::This.equal_to(uid_xor()), msg: Some("BCC is not the XOR of the four UID bytes".into()) })
    .field_doc("bcc", "Block check character: the four UID bytes XORed together.")
    .field_doc("sak", sak)
    .field_doc("atqa", atqa);
    let uid7 = T::structure(
        "ManufacturerBlock7",
        vec![("uid", T::bytes(E::lit(7))), ("sak", hex_u8()), ("atqa", T::hex_number(T::u16(Little))), ("manufacturer_data", T::bytes(E::lit(6)))],
    )
    .field_doc("uid", "A 7-byte UID. Byte 0 is the manufacturer's code, 0x04 for NXP. There is no BCC in block 0 after a 7-byte UID.")
    .field_doc("sak", sak)
    .field_doc("atqa", atqa);
    let copied = |block: T| match in_dump {
        true => {
            let card = |member: &str| E::within(&["json", "Card", member]);
            block
                .field_same_as("uid", SameAs::whole(card("UID")))
                .field_same_as("sak", SameAs::whole(card("SAK")).usually_set(&[0x80], STORED_SAK).unless_empty(card("UID"), NO_UID))
                .field_same_as("atqa", SameAs::whole(card("ATQA")).unless_empty(card("UID"), NO_UID))
        }
        false => block,
    };
    let (uid4, uid7) = (copied(uid4), copied(uid7));
    // 1 for a 7-byte UID.
    let by_card = if in_dump { E::bytes_in(E::within(&["json", "Card", "UID"])).equal_to(E::lit(7)) } else { E::lit(0) };
    let layout = E::cond(E::readable(E::lit(0), E::lit(9)), seven_byte_uid(), by_card);
    T::sized(E::lit(16), T::switch(layout, vec![(1, uid7)], uid4))
}

/// The last block of a sector: the keys and who may do what with the blocks.
///
/// `SectorKeys` has the same 16 bytes under the sector's number: both keys, and
/// the access bits with the user byte after them as one `AccessConditions`.
fn trailer(in_dump: bool) -> T {
    let trailer = T::structure(
        "SectorTrailer",
        vec![("key_a", T::bytes(E::lit(6))), ("access_bits", access_bits()), ("user_byte", hex_u8()), ("key_b", T::bytes(E::lit(6)))],
    )
    .field_doc("key_a", "A card always reads key A as zeroes. The reader fills it in from the key it logged in with.")
    .field_doc("user_byte", "General purpose byte (GPB), free for the card's user. 0x69 on a new card.")
    .field_doc("key_b", "Key B, or 6 bytes of data when the access bits let key A read it.");
    if !in_dump {
        return trailer;
    }
    // The nearest list around a trailer is the sectors, so its index is the
    // sector's number.
    let member = |name: &str| E::json_member(&["json", "SectorKeys"], E::idx(), &[name]);
    trailer
        .field_same_as("key_a", SameAs::whole(member("KeyA")))
        .field_same_as("access_bits", SameAs::part(member("AccessConditions"), 0, 4))
        .field_same_as("user_byte", SameAs::part(member("AccessConditions"), 3, 4))
        .field_same_as("key_b", SameAs::whole(member("KeyB")))
}

/// Bits 3 to 0 of each nibble: the trailer, then data blocks 2, 1 and 0.
const BLOCK_BITS: &[(u32, &str)] = &[(0, "block 0"), (1, "block 1"), (2, "block 2"), (3, "trailer")];

/// Data block conditions, by C1 C2 C3 read as a 3-bit number.
const DATA_ACCESS: &[(i128, &str)] = &[
    (0b000, "read and write: key A or B"),
    (0b010, "read: key A or B; write: never"),
    (0b100, "read: key A or B; write: key B"),
    (0b110, "value block; read: key A or B; write: key B"),
    (0b001, "value block; read: key A or B; write: never"),
    (0b011, "read and write: key B"),
    (0b101, "read: key B; write: never"),
    (0b111, "read and write: never"),
];

/// A data block's condition, with what the two value block settings allow
/// beyond reading and writing.
fn data_access(condition: E) -> T {
    T::enumeration("DataAccess", T::computed(condition), DATA_ACCESS)
        .enum_doc(0b000, "Key A or B reads, writes, increments and decrements. The setting a new card comes with.")
        .enum_doc(0b110, "Key A or B reads and decrements; key B writes and increments.")
        .enum_doc(0b001, "Key A or B reads and decrements. No key writes or increments, so the value can only go down.")
}

/// Trailer conditions, by C1 C2 C3. Key A is never readable, so the names
/// say what can be written and whether key B can be read.
const TRAILER_ACCESS: &[(i128, &str)] = &[
    (0b000, "key A writes the keys; key B readable"),
    (0b010, "nothing writable; key B readable"),
    (0b100, "key B writes the keys"),
    (0b110, "nothing writable (110)"),
    (0b001, "key A writes the keys and access bits; key B readable"),
    (0b011, "key B writes the keys and access bits"),
    (0b101, "key B writes the access bits"),
    (0b111, "nothing writable (111)"),
];

/// The three access bytes. Each holds two nibbles, and each nibble holds one
/// of the condition bits C1, C2 or C3 for all four blocks, bit 0 for block 0
/// up to bit 3 for the trailer. C1, C2 and C3 are each stored twice, once as
/// they are and once inverted; a card treats a sector whose two copies
/// disagree as blocked.
///
/// The conditions come first, since they are what the bits mean, and are
/// worked out from the three bytes ahead of them. The nibbles follow in
/// `nibbles`, which the template calls machinery and says arrives shut in
/// the listing; the checks of each copy against its inverse are on those
/// nibbles.
fn access_bits() -> T {
    let nibble = || T::flags("AccessNibble", T::UInt { bits: 4, endian: Big }, BLOCK_BITS);
    // Bytes 6 to 8 of the trailer as one number: ~C2 ~C1, C1 ~C3, C3 C2.
    let c = |shift: u32, b: u32| E::peek(24, Big).shr(E::lit(i128::from(shift))).bit(b);
    let condition = |b: u32| c(12, b).shl(E::lit(2)).bit_or(c(0, b).shl(E::lit(1))).bit_or(c(4, b));
    let inverse = |name: &str| E::field(name).bit_xor(E::lit(0xf));
    let nibbles = T::structure(
        "AccessNibbles",
        vec![
            ("c2_inverted", nibble()),
            ("c1_inverted", nibble()),
            ("c1", nibble()),
            ("c3_inverted", nibble()),
            ("c3", nibble()),
            ("c2", nibble()),
        ],
    )
    .field_valid("c1", Valid::Expr { expr: E::This.equal_to(inverse("c1_inverted")), msg: Some("C1 does not match its inverted copy in byte 6".into()) })
    .field_valid("c3", Valid::Expr { expr: E::This.equal_to(inverse("c3_inverted")), msg: Some("C3 does not match its inverted copy in byte 7".into()) })
    .field_valid("c2", Valid::Expr { expr: E::This.equal_to(inverse("c2_inverted")), msg: Some("C2 does not match its inverted copy in byte 6".into()) });
    T::structure(
        "AccessBits",
        vec![
            ("data_0", data_access(condition(0))),
            ("data_1", data_access(condition(1))),
            ("data_2", data_access(condition(2))),
            ("trailer", T::enumeration("TrailerAccess", T::computed(condition(3)), TRAILER_ACCESS)),
            ("nibbles", nibbles),
        ],
    )
    .machinery(&["nibbles"])
    .shut(&["nibbles"])
    .field_doc("data_0", "Access condition C1 C2 C3 for data block 0, or for blocks 0 to 4 of a 16-block sector.")
    .field_doc("data_1", "Access condition C1 C2 C3 for data block 1, or for blocks 5 to 9 of a 16-block sector.")
    .field_doc("data_2", "Access condition C1 C2 C3 for data block 2, or for blocks 10 to 14 of a 16-block sector.")
    .field_doc("trailer", "Access condition C1 C2 C3 for the sector trailer: who may read and write the keys and the access bits.")
    .field_doc("nibbles", "C1, C2 and C3 as written in trailer bytes 6 to 8: one bit for each data block, or group of five blocks in a 16-block sector, and one for the trailer. Each also appears inverted, as a check.")
}
