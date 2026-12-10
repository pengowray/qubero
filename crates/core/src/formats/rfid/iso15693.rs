//! ISO 15693 dumps: FileTypes `15693` (one `raw` string), `15693 v2` and `v3`
//! (4- and 8-byte blocks), `15693 v4` and `v5` (block size in
//! `Card.bytesperpage`).
//!
//! The memory is a run of blocks, all the same size: 4 bytes on most tags, 8
//! or 32 on some. The `v4` and `v5` dumps say the size in `Card`, and the
//! memory is read in blocks of that size; the older forms have no `Card`,
//! and the size is the one the FileType implies (4 for `15693` and `v2`, 8
//! for `v3`).
//!
//! A tag formatted for NFC (an NFC Forum Type 5 tag) starts with a
//! capability container, whose first byte is 0xE1 or 0xE2, and the NDEF data
//! area follows it, in the TLV blocks `ndef.rs` reads.
//!
//! `Card` holds what the tag said about itself that is not in its memory:
//! the UID, DSFID, AFI, the lock status of each block, and the emulator's
//! state. The UID is written least significant byte first, as the tag sends
//! it, so it ends in 0xE0.

use super::ndef;
use super::proxmark::{self, hex_bytes, hex_sized};
use crate::template::{Endian::Big, Endian::Little, Expr as E, JsonSchema, Template, Ty as T, Until, Valid};

pub(super) fn template(name: &str) -> Template {
    let schema = proxmark::dump(card(), vec![("raw", hex_bytes("raw"))]);
    proxmark::template(name, schema, joined_memory())
}

/// The memory on its own, with no JSON around it, in 4-byte blocks: the size
/// most ISO 15693 tags have. Bare memory does not record its block size.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(4))
}

/// The block sizes ISO 15693 tags are made with. A `v4` or `v5` dump with
/// one of these sizes has its blocks placed in slots of that size, and read
/// as blocks.
const BLOCK_SIZES: &[u32] = &[4, 8, 16, 32];

/// The memory, by FileType. `15693` keeps it in `raw`, in 4-byte blocks as
/// the client of the time read them; `v2` and `v3` in 4- and 8-byte blocks;
/// `v4` and `v5` (and a FileType this family does not list) in blocks of
/// `Card.bytesperpage` bytes.
///
/// Any other `bytesperpage`, including one of the wrong size, places each
/// block by its own length and reads the memory as bytes. A dump with no
/// `bytesperpage`, which Proxmark3 will not load either, has a memory that
/// fails to read: a template cannot ask whether a JSON member is there.
fn joined_memory() -> T {
    let cases = BLOCK_SIZES.iter().map(|&n| (i128::from(n), proxmark::joined_blocks(n, memory(n)))).collect();
    let by_card = T::switch(E::within(&["json", "Card", "bytesperpage"]), cases, proxmark::joined_blocks_own_size(T::bytes(E::Remaining)));
    T::matches(
        E::within(&["json", "FileType"]),
        vec![
            ("15693", proxmark::joined_raw(memory(4))),
            ("15693 v2", proxmark::joined_blocks(4, memory(4))),
            ("15693 v3", proxmark::joined_blocks(8, memory(8))),
        ],
        by_card,
    )
}

/// The members of `Card` that `v4` and `v5` write. Every one is hex.
fn card() -> JsonSchema {
    let byte = |name: &str, ty: T| hex_sized(name, 1, ty, &format!("{name} should be 1 byte (2 hex digits)"));
    let page_count = T::structure("WrongSize", vec![("bytes", T::bytes(E::Remaining))])
        .field_valid("bytes", Valid::Expr { expr: E::lit(0), msg: Some("pagescount should be 1 byte (v4) or 2 bytes (v5)".into()) });
    let page_count = T::switch(E::SpaceSize, vec![(1, T::u8()), (2, T::u16(Little))], page_count);
    JsonSchema::object(
        Some("Card"),
        vec![
            ("uid", hex_sized("uid", 8, uid(), "uid should be 8 bytes (16 hex digits)")),
            ("dsfid", byte("dsfid", hex_u8())),
            ("dsfidlock", byte("dsfidlock", lock())),
            ("afi", byte("afi", afi())),
            ("afilock", byte("afilock", lock())),
            ("bytesperpage", byte("bytesperpage", T::u8())),
            ("pagescount", JsonSchema::hex("pagescount", page_count)),
            ("ic", byte("ic", hex_u8())),
            ("locks", JsonSchema::hex("locks", T::array(block_security_status(), E::Remaining))),
            ("random", hex_sized("random", 2, T::bytes(E::lit(2)), "random should be 2 bytes (4 hex digits)")),
            ("privacypasswd", hex_sized("privacypasswd", 4, T::bytes(E::lit(4)), "privacypasswd should be 4 bytes (8 hex digits)")),
            ("state", byte("state", emulator_state())),
        ],
    )
}

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

/// A lock flag the client keeps as a boolean: the DSFID's or the AFI's.
fn lock() -> T {
    T::enumeration("Lock", T::u8(), &[(0, "not locked"), (1, "locked")])
}

/// One block's security status byte, as Read Single Block returns it with
/// the option flag set. Bit 0 is the lock flag; the other bits are RFU, and
/// some vendors use them, so a value with them set is named by its bit 0.
fn block_security_status() -> T {
    let cases = &[(0, "not locked"), (1, "locked")];
    T::enum_ranged("BlockSecurityStatus", T::u8(), cases, &[(2, 2, "not locked, RFU bits set"), (3, 2, "locked, RFU bits set")])
}

/// The emulator's state when the dump was saved, as the client keeps it.
const STATES: &[(i128, &str)] = &[(0, "no field"), (1, "ready"), (2, "activated"), (3, "selected"), (4, "quiet")];

fn emulator_state() -> T {
    T::enumeration("EmulatorState", T::u8(), STATES)
        .enum_doc(2, "Proxmark3 lists this state, but its emulator never enters it.")
        .enum_doc(4, "The ISO 15693 quiet state: the tag answers only commands addressed to its UID. Proxmark3 calls it silenced.")
}

/// IC manufacturer codes from the ISO/IEC 7816-6 register: the ones seen on
/// ISO 15693 tags.
const MANUFACTURERS: &[(i128, &str)] = &[
    (0x02, "STMicroelectronics"),
    (0x04, "NXP"),
    (0x05, "Infineon"),
    (0x07, "Texas Instruments"),
    (0x16, "EM Microelectronic"),
];

/// NXP's IC type codes, the byte after the manufacturer code.
const NXP_CHIPS: &[(i128, &str)] = &[(0x01, "ICODE SLI, SLIX or SLIX2"), (0x02, "ICODE SLI-S or SLIX-S"), (0x03, "ICODE SLI-L or SLIX-L")];

/// The 8-byte UID, least significant byte first: the serial number, the IC
/// manufacturer code, then 0xE0.
fn uid() -> T {
    T::structure(
        "Uid",
        vec![
            ("serial_number", T::hex_number(T::UInt { bits: 48, endian: Little })),
            ("manufacturer", T::enum_ranged("IcManufacturer", T::u8(), MANUFACTURERS, &[(0, 1, "unlisted manufacturer")])),
            ("chip", T::when(E::field("manufacturer").equal_to(E::lit(0x04)), T::enum_ranged("NxpChip", T::computed(E::field("serial_number").shr(E::lit(40))), NXP_CHIPS, &[(0, 1, "unlisted NXP chip")]))),
            ("allocation_class", hex_u8()),
        ],
    )
    .field_valid("allocation_class", Valid::Expr { expr: E::This.equal_to(E::lit(0xE0)), msg: Some("Should be 0xE0 on an ISO 15693 tag".into()) })
    .field_doc("serial_number", "The 48-bit serial number the manufacturer assigns, shown most significant byte first. On NXP tags its top byte is the IC type.")
    .field_doc("manufacturer", "IC manufacturer code, from the register in ISO/IEC 7816-6.")
    .field_doc("chip", "The IC type, from the top byte of the serial number.")
    .field_doc("allocation_class", "0xE0 on every ISO 15693 tag.")
}

/// Application family identifier: the kind of application the tag is for.
/// The high nibble is the family and the low nibble a sub-family within it.
/// A reader can ask only for tags of one family.
fn afi() -> T {
    let families: &[(i128, &str)] = &[
        (0x0, "all families"),
        (0x1, "transport"),
        (0x2, "financial"),
        (0x3, "identification"),
        (0x4, "telecommunication"),
        (0x5, "medical"),
        (0x6, "multimedia"),
        (0x7, "gaming"),
        (0x8, "data storage"),
        (0x9, "item management"),
        (0xA, "express parcels"),
        (0xB, "postal services"),
        (0xC, "airline bags"),
    ];
    let nibble = || T::UInt { bits: 4, endian: Big };
    T::structure("Afi", vec![("family", T::enum_ranged("AfiFamily", nibble(), families, &[(0xD, 1, "reserved for future use")])), ("sub_family", nibble())])
        .field_doc("sub_family", "0 means every sub-family of the family.")
}

/// The memory: blocks of `block_bytes` each, and, when block 0 starts with
/// an NFC capability container, the container and its data area over the
/// same bytes. Read from the memory's own bytes alone, so the same type
/// serves the dump and the memory on its own.
///
/// The container is there when byte 0 is 0xE1 or 0xE2 and the major version
/// in byte 1 is 1. Byte 0 says how the tag's blocks are addressed, not how
/// long the container is: a container whose MLEN (byte 2) is 0 is 8 bytes
/// long, and has the size of the data area in bytes 6 and 7.
///
/// The `nfc` group takes up no room where it is declared, so that the blocks
/// are always read: a dump without block 0 cannot say whether the tag has a
/// container, and only that group fails, inside the hole, rather than the
/// whole memory. On a tag with no container the group's one element is
/// absent.
fn memory(block_bytes: u32) -> T {
    let n = i128::from(block_bytes);
    let peek = |byte: i128| E::PeekIn { at: Box::new(E::lit(byte * 8)), bits: 8, endian: Big };
    let room = |bytes: i128| E::SpaceSize.greater_or_equal(E::lit(bytes));
    let magic = peek(0).equal_to(E::lit(0xE1)).either(peek(0).equal_to(E::lit(0xE2)));
    let version_1 = peek(1).shr(E::lit(6)).equal_to(E::lit(1));
    let has_cc = E::cond(room(4), E::cond(magic.both(version_1), E::cond(peek(2).equal_to(E::lit(0)), room(8), E::lit(1)), E::lit(0)), E::lit(0));
    let cc = |field: &str| E::within(&["capability_container", field]);
    let eight = || cc("mlen").equal_to(E::lit(0));
    let cc_bytes = E::cond(eight(), E::lit(8), E::lit(4));
    let size = E::cond(eight(), cc("extended_mlen"), cc("mlen")).mul(E::lit(8));
    let left = E::SpaceSize.sub(cc_bytes);
    let size = E::cond(size.clone().less_than(left.clone()), size, left);
    let nfc = T::structure(
        "NfcType5",
        vec![
            ("capability_container", capability_container()),
            ("data_area", T::sized(size, ndef::tlv_area("DataArea", ndef::Tlvs::Plain))),
        ],
    )
    .field_doc("capability_container", "NFC Forum Type 5 capability container, at the start of block 0.")
    .field_doc("data_area", "The NFC data area after the capability container. It holds the NDEF message in TLV blocks. The data area is MLEN times 8 bytes long (MLEN is in the capability container), or shorter when the memory ends first.");
    let another = E::idx().less_than(E::lit(proxmark::MAX_BLOCKS)).both(E::Remaining.less_than(E::lit(n)).negate());
    T::structure(
        "Iso15693Memory",
        vec![
            ("nfc", T::at_space(E::lit(0), T::when(has_cc, nfc))),
            ("blocks", T::repeat(T::bytes(E::lit(n)), Until::While(another))),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_doc("nfc", "The NFC Forum Type 5 capability container and data area, on a tag formatted for NFC.")
    .field_doc("rest", "Bytes after the last whole block.")
}

/// The capability container in block 0: 4 bytes, or 8 when MLEN is 0 and
/// the size of the data area is in bytes 6 and 7.
fn capability_container() -> T {
    let bits = |n: u32| T::UInt { bits: n, endian: Big };
    let eight = || E::field("mlen").equal_to(E::lit(0));
    T::structure(
        "CapabilityContainer",
        vec![
            ("magic_number", T::enumeration_hex("CcMagic", T::u8(), &[(0xE1, "1-byte block addresses"), (0xE2, "2-byte block addresses")])),
            ("major_version", bits(2)),
            ("minor_version", bits(2)),
            ("read_access", T::enumeration("ReadAccess", bits(2), &[(0, "always"), (2, "proprietary")])),
            ("write_access", T::enumeration("WriteAccess", bits(2), &[(0, "always"), (2, "proprietary"), (3, "never")])),
            ("mlen", T::u8()),
            ("features", T::flags("CcFeatures", T::u8(), &[(0, "MBREAD"), (3, "lock block"), (4, "special frame")])),
            ("rfu", T::when(eight(), T::bytes(E::lit(2)))),
            ("extended_mlen", T::when(eight(), T::u16(Big))),
        ],
    )
    .field_doc("magic_number", "0xE1: the tag takes 1-byte block addresses. 0xE2: the tag takes 2-byte block addresses, with the extended commands.")
    .field_doc("mlen", "Size of the data area in units of 8 bytes. 0 means the capability container is 8 bytes long and the size is in extended_mlen.")
    .field_doc("features", "MBREAD: the tag supports Read Multiple Blocks. Lock block: the tag supports Lock Block. Special frame: the tag needs the special frame option for writes.")
    .field_doc("rfu", "Reserved for future use.")
    .field_doc("extended_mlen", "Size of the data area in units of 8 bytes, in an 8-byte capability container.")
}
