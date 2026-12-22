//! iCLASS and PicoPass dumps: FileType `iclass`.
//!
//! The memory is 8-byte blocks. Block 0 is the card serial number (CSN) and
//! block 1 the configuration. In secured page mode, the usual one, blocks 2
//! to 5 are the e-purse, the debit key Kd, the credit key Kc and the
//! application issuer area (AIA); application 1 runs from block 6 to the
//! application limit in block 1, and application 2 from the block after it
//! to the end. In non-secured page mode block 2 is the AIA and the blocks
//! after it are plain data.
//!
//! On HID access control cards application 1 holds the credential: a legacy
//! card keeps it in blocks 6 to 9, its PACS (Wiegand) data in block 7 and
//! usually encrypted; an SE card keeps a signed SIO, a DER structure, in its
//! place; an SR card has both, the SIO after the legacy blocks. Nothing here
//! decrypts anything.
//!
//! Every block is at the place its number gives. The bytes choose only how
//! a block is read and whether blocks 2 to 5 hold keys, never where a block
//! is, so a block missing from the file is a hole and the blocks after it
//! stay in place. A question about a block that may be missing asks first
//! whether its bytes are there ([`E::Readable`]), so a missing block never
//! costs another one:
//!
//! - Without block 1 the memory is read as secured page mode, and application
//!   1 runs to the end of the dump, since its limit is not known.
//! - Without block 6 there are no access control fields, and blocks 6 to 9
//!   are plain blocks.
//! - Without block 10 a card with access control blocks is `iCLASS legacy or
//!   SR`, since block 10 is what tells the two apart.
//! - An SIO with a byte missing is read as plain blocks.
//!
//! The same goes for a block whose digits are `-` in the byte asked about.
//! Each block field is present only when the memory is long enough to hold
//! it, so the layout reads memory of any length, an empty one included.
//!
//! The dump's `Card` repeats blocks 0 to 5 under their own names.

use super::proxmark::{self, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    let block = |n: &str| hex_sized(n, 8, T::bytes(E::lit(8)), &format!("{n} should be 8 bytes (16 hex digits)"));
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("CSN", block("CSN")),
            ("Configuration", hex_sized("Configuration", 8, configuration(), "Configuration should be 8 bytes (16 hex digits)")),
            ("Epurse", block("Epurse")),
            ("Kd", block("Kd")),
            ("Kc", block("Kc")),
            ("AIA", block("AIA")),
        ],
    );
    proxmark::template(name, proxmark::dump(card, vec![]), proxmark::joined_blocks(8, memory(true)))
}

/// The memory on its own, with no JSON around it. The layout reads only the
/// memory's own bytes, so it is the same as in the dump but for the links to
/// `Card`.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

const BLOCK: i128 = 8;

/// An iCLASS page has 256 blocks (2 KiB), numbered with one byte. Bytes
/// from block 256 on, which only a stray block number puts in a dump, are
/// `rest`.
const MAX_BLOCKS: i128 = 256;

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

fn block() -> T {
    T::bytes(E::lit(BLOCK))
}

fn room(bytes: i128) -> E {
    E::Remaining.greater_or_equal(E::lit(bytes))
}

/// Byte `n` of the memory. Blocks are always where their numbers put them,
/// so a field can look at a block before or after its own.
fn byte(n: i128) -> E {
    E::PeekIn { at: Box::new(E::lit(n * 8)), bits: 8, endian: Big }
}

/// Whether the dump has bytes `n` to `n + len` of the memory.
fn have(n: i128, len: i128) -> E {
    E::readable(E::lit(n), E::lit(len))
}

/// Whether the dump has the next `len` bytes, from where this is asked.
fn have_here(len: E) -> E {
    E::readable(E::SpacePos, len)
}

/// The application limit, block 1 byte 0.
const APP_LIMIT: i128 = BLOCK;

/// The fuses byte, block 1 byte 7.
const FUSES: i128 = BLOCK + 7;

/// Blocks 6 and 7: the access control configuration and the PACS data.
const CONFIG: i128 = 6 * BLOCK;
const PACS: i128 = 7 * BLOCK;

/// Bits 4 and 3 of the fuses byte: the page mode.
const NON_SECURED: i128 = 1;

/// Whether blocks 2 to 5 hold the e-purse, the keys and the AIA, and
/// application 1 starts at block 6. Every page mode but non-secured page mode
/// lays the blocks out this way, which is the rule the Proxmark3 client
/// writes its `Card` by. A memory without the fuses byte is read this way
/// too. `config` is the path to block 1 from where this is asked.
fn secured(config: &[&str]) -> E {
    let crypt = [config, &["fuses", "crypt"]].concat();
    E::cond(have(FUSES, 1), E::within(&crypt).not_equal(E::lit(NON_SECURED)), E::lit(1))
}

/// How each block of a list is labelled: by its block number, the way
/// people who work with these cards count them.
fn by_block_number() -> E {
    E::words("block {}", E::SpacePos.div(E::lit(BLOCK)))
}

/// Blocks while a whole one fits, up to block 255.
fn blocks() -> T {
    let another = below_max_block().both(room(BLOCK));
    T::repeat(block(), Until::While(another))
}

/// Whether the next block's number, from where it starts, is below 256.
fn below_max_block() -> E {
    E::SpacePos.less_than(E::lit(MAX_BLOCKS * BLOCK))
}

/// The whole blocks of what is left, as many bytes as they make.
fn whole_blocks() -> E {
    E::Remaining.sub(E::Remaining.modulo(E::lit(BLOCK)))
}

/// The whole memory: the card's name, blocks 0 to 5, the blocks after them,
/// then whatever is left.
///
/// The sizes of `header` and `applications` come from the memory's length
/// alone, and only what is inside them depends on the bytes of block 1.
///
/// `in_dump` is whether a dump's JSON is around it, whose `Card` repeats the
/// header's blocks.
fn memory(in_dump: bool) -> T {
    let header_bytes = E::cond(whole_blocks().less_than(E::lit(6 * BLOCK)), whole_blocks(), E::lit(6 * BLOCK));
    T::structure(
        "IclassMemory",
        vec![
            ("tag", T::enumeration("IclassCard", T::computed(card_kind()), TAGS)),
            ("header", T::when(room(BLOCK), T::sized(header_bytes, header(in_dump)))),
            ("applications", T::when(room(BLOCK), T::sized(whole_blocks(), applications()))),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_doc("tag", "The card's kind, from blocks 6 to 10: iCLASS legacy has its credential in blocks 6 to 9, iCLASS SR has the same and an SIO from block 10, and iCLASS SE has an SIO from block 6. iCLASS legacy or SR when the dump has the credential but not block 10. Plain iCLASS when the blocks match none of these, or the dump does not have them.")
    .field_doc("header", "Blocks 0 to 5: the CSN, the configuration, and in secured page mode the e-purse, the keys and the AIA.")
    .field_doc("applications", "Blocks 6 onward: application 1, then application 2. Plain data blocks in non-secured page mode.")
    .field_doc("rest", "Bytes after the last whole block.")
}

/// Blocks 0 to 5, as many of them as the dump has.
fn header(in_dump: bool) -> T {
    let secured_and_room = || room(BLOCK).both(secured(&["configuration"]));
    let header = T::structure(
        "Header",
        vec![
            ("csn", T::when(room(BLOCK), block())),
            ("configuration", T::when(room(BLOCK), configuration())),
            ("epurse", T::when(secured_and_room(), block())),
            ("kd", T::when(secured_and_room(), block())),
            ("kc", T::when(secured_and_room(), block())),
            ("aia", T::when(room(BLOCK), block())),
            ("data", T::when(room(BLOCK), blocks())),
        ],
    )
    .field_elem_named_from("data", by_block_number())
    .field_doc("csn", "Card serial number. A reader selects the card by it, and the card's keys are diversified with it.")
    .field_doc("epurse", "E-purse. The card also sends it as its challenge when a reader authenticates.")
    .field_doc("kd", "Debit key for application 1, diversified for this card. A card never sends its keys when read: the Proxmark3 client fills in the key it authenticated with, or FF bytes when it did not.")
    .field_doc("kc", "Credit key for application 2, diversified for this card. A card never sends its keys when read: the Proxmark3 client fills in the key it authenticated with, or FF bytes when it did not.")
    .field_doc("aia", "Application issuer area. Block 5 in secured page mode, block 2 in non-secured page mode.")
    .field_doc("data", "Blocks 3 to 5 in non-secured page mode, which has no keys.");
    if !in_dump {
        return header;
    }
    [("csn", "CSN"), ("configuration", "Configuration"), ("epurse", "Epurse"), ("kd", "Kd"), ("kc", "Kc"), ("aia", "AIA")]
        .iter()
        .fold(header, |h, (field, member)| proxmark::copied_in_card(h, field, member))
}

/// Blocks 6 onward: in secured page mode, application 1 to the application
/// limit and application 2 after it; in non-secured page mode, data.
fn applications() -> T {
    let config = ["header", "configuration"];
    let secured_and_room = || room(BLOCK).both(secured(&config));
    T::structure(
        "Applications",
        vec![
            ("application_1", T::when(secured_and_room().both(application_1_bytes().greater_than(E::lit(0))), T::sized(application_1_bytes(), application_1()))),
            ("application_2", T::when(secured_and_room().both(below_max_block()), blocks())),
            ("data", T::when(room(BLOCK).both(secured(&config).negate()), blocks())),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_elem_named_from("application_2", by_block_number())
    .field_elem_named_from("data", by_block_number())
    .field_doc("application_1", "Application 1, from block 6 to the application limit in block 1. On HID access control cards it holds the credential. When the dump does not have the limit, all the blocks from block 6 are here, including any of application 2.")
    .field_doc("application_2", "Application 2, from the block after the application limit to the end of the dump.")
    .field_doc("data", "Blocks 6 onward in non-secured page mode, which has no applications.")
    .field_doc("rest", "Blocks numbered 256 and up. No iCLASS card has them: a page has blocks 0 to 255.")
}

/// The card's names, by what [`card_kind`] finds.
const TAGS: &[(i128, &str)] = &[(0, "iCLASS"), (1, "iCLASS legacy"), (2, "iCLASS SR"), (3, "iCLASS SE"), (4, "iCLASS legacy or SR")];

/// Whether 8 bytes from `at` (in bytes of the memory) look like a HID
/// access control configuration block: application type 1 (access control)
/// and subtype 1 (standard) in its last byte.
fn access_control_at(at: i128) -> E {
    have(at + 7, 1).both(byte(at + 7).shr(E::lit(2)).equal_to(E::lit(0b0001_01)))
}

/// Whether block `n` starts with a DER SEQUENCE tag, as an SIO does.
fn sio_at_block(n: i128) -> E {
    have(n * BLOCK, 1).both(byte(n * BLOCK).equal_to(E::lit(0x30)))
}

/// 1 legacy, 2 SR, 3 SE, 4 legacy or SR, 0 none of them, from the blocks where each kind
/// keeps its credential: legacy blocks 6 to 9, then an SIO in block 10 on
/// SR; an SIO in block 6 on SE. A dump that ends before block 10 is a legacy
/// card's, and one that goes on past a missing block 10 may be either's. Asked of fixed blocks, so the tag needs
/// nothing read before it; the page mode is read from the fuses byte, block
/// 1 byte 7, for the same reason. An SIO elsewhere in application 1 is
/// still read there, but does not name the card.
fn card_kind() -> E {
    let no_block_10 = E::SpaceSize.greater_than(E::lit(10 * BLOCK)).both(have(10 * BLOCK, 1).negate());
    E::cond(
        have(FUSES, 1).both(byte(FUSES).shr(E::lit(3)).and(E::lit(0b11)).equal_to(E::lit(NON_SECURED))),
        E::lit(0),
        E::cond(
            access_control_at(CONFIG),
            E::cond(sio_at_block(10), E::lit(2), E::cond(no_block_10, E::lit(4), E::lit(1))),
            E::cond(sio_at_block(6), E::lit(3), E::lit(0)),
        ),
    )
}

/// Block 1. Every byte but the fuses is shown as a number; what the chip and
/// memory configuration bytes encode is not named here.
fn configuration() -> T {
    T::structure(
        "Configuration",
        vec![
            ("app_limit", hex_u8()),
            ("otp", T::bytes(E::lit(2))),
            ("block_write_lock", hex_u8()),
            ("chip_config", hex_u8()),
            ("mem_config", hex_u8()),
            ("eas", hex_u8()),
            ("fuses", fuses()),
        ],
    )
    .field_doc("app_limit", "Application limit: the last block of application 1. Application 2 starts at the block after it. 0x12 on an HID 2k card.")
    .field_doc("otp", "One-time programmable (OTP) bits.")
    .field_doc("block_write_lock", "Block write lock bits.")
    .field_doc("chip_config", "Chip configuration.")
    .field_doc("mem_config", "Memory configuration: encodes the card's memory size.")
    .field_doc("eas", "Electronic article surveillance (EAS).")
}

/// The fuses byte, most significant bit first.
fn fuses() -> T {
    let bits = |n: u32| T::UInt { bits: n, endian: Big };
    T::structure(
        "Fuses",
        vec![
            ("fpers", T::enumeration("Fpers", bits(1), &[(0, "application mode"), (1, "personalization mode")])),
            ("coding", bits(2)),
            ("crypt", T::enumeration("Crypt", bits(2), CRYPT)),
            ("fprod", bits(2)),
            ("ra", bits(1)),
        ],
    )
    .field_doc("fpers", "FPERS fuse: personalization mode or application mode.")
    .field_doc("coding", "Coding: selects the radio protocol.")
    .field_doc("crypt", "Crypt: the page mode. In secured page modes blocks 3 and 4 hold the keys. Non-secured page mode has no keys, and block 2 is the AIA. 0 (no authentication) is read with the secured page layout, as the Proxmark3 client reads it.")
    .field_doc("fprod", "FPROD fuse bits.")
    .field_doc("ra", "RA: read access.")
}

const CRYPT: &[(i128, &str)] = &[
    (0b11, "secured page, keys not locked"),
    (0b10, "secured page, keys locked"),
    (NON_SECURED, "non-secured page"),
    (0b00, "no authentication"),
];

/// How many bytes application 1 has in this dump: blocks 6 to the
/// application limit, or to the last whole block the dump has when it ends
/// before the limit or does not have the limit. Never past block 255.
fn application_1_bytes() -> E {
    let limit = E::within(&["header", "configuration", "app_limit"]);
    let by_limit = limit.sub(E::lit(5)).mul(E::lit(BLOCK));
    let to_end = || whole_blocks().at_most(E::lit((MAX_BLOCKS - 6) * BLOCK));
    E::cond(have(APP_LIMIT, 1).both(by_limit.clone().less_than(to_end())), by_limit, to_end())
}

/// Application 1: on a legacy or SR card the access control blocks first;
/// then blocks, each a block or, where one starts, an SIO.
fn application_1() -> T {
    let unit = T::switch(sio_starts_here(), vec![(1, T::sized(sio_blocks_bytes(), sio()))], block());
    T::structure(
        "Application1",
        vec![
            ("access_control", T::when(room(4 * BLOCK).both(access_control_at(CONFIG)), access_control())),
            ("blocks", T::when(room(BLOCK), T::repeat(unit, Until::While(below_max_block().both(room(BLOCK)))))),
        ],
    )
    .field_elem_named_from("blocks", by_block_number())
    .field_doc("access_control", "HID access control credential, blocks 6 to 9, on legacy and SR cards.")
    .field_doc("blocks", "Blocks of application 1, from block 6, or from block 10 on cards with access control blocks. A block that starts with a DER SEQUENCE whose length fits in application 1 is read as an SIO.")
}

/// Blocks 6 to 9 of a legacy or SR card.
fn access_control() -> T {
    T::structure(
        "AccessControl",
        vec![("config", access_control_config()), ("pacs", pacs()), ("pacs_continued", block()), ("other_data", block())],
    )
    .field_doc("config", "Block 6: how the credential in blocks 7 to 9 is stored.")
    .field_doc("pacs", "Block 7: PACS data, the Wiegand bits a reader passes to the access control panel. When encryption in block 6 is not 0, the block is encrypted and shown as bytes; Proxmark3 can decrypt it with HID's key. When not encrypted and has_sentinel is 1, the Wiegand bits are right-aligned after a single 1 bit.")
    .field_doc("pacs_continued", "Block 8: the rest of the PACS data when it does not fit in block 7. Encrypted like block 7.")
    .field_doc("other_data", "Block 9: other data, and the PIN when the card has one. Encrypted like block 7.")
}

/// Block 6, the access control configuration, from community notes rather
/// than an HID datasheet: what bytes 0 to 3 hold is not described there.
fn access_control_config() -> T {
    let bits = |n: u32| T::UInt { bits: n, endian: Big };
    T::structure(
        "AccessControlConfig",
        vec![
            ("unknown", T::bytes(E::lit(4))),
            ("page", bits(3)),
            ("block", bits(5)),
            ("unknown_bits", bits(4)),
            ("folder", bits(2)),
            ("password_encryption", bits(2)),
            ("has_sentinel", bits(1)),
            ("user_id_offset", bits(2)),
            ("unknown_bit", bits(1)),
            ("pin_size", bits(4)),
            ("app_subtype", T::enumeration("AppSubtype", bits(4), &[(1, "standard"), (2, "configuration")])),
            ("app_type", T::enumeration("AppType", bits(2), &[(1, "access control"), (2, "configuration card base"), (3, "configuration card extension")])),
            ("encryption", T::enumeration("PacsEncryption", bits(2), &[(0, "not encrypted"), (1, "DES"), (2, "2K3DES"), (3, "3DES")])),
        ],
    )
    .field_doc("unknown", "Meaning not known. 03 03 03 03 on HID legacy cards.")
    .field_doc("has_sentinel", "1 when the PACS data in block 7 starts after a single 1 bit.")
    .field_doc("pin_size", "Number of PIN digits.")
    .field_doc("encryption", "How blocks 7 to 9 are encrypted. Encrypted HID cards hold 3 here, which makes this byte 0x17. DES for 1 and 2K3DES for 2 are from community notes and not seen on a real card.")
}

/// Block 7. When it is not encrypted and block 6 says it has a sentinel, the
/// Wiegand bits follow the highest 1 bit, which marks where they start.
/// Without the sentinel the length is not known, and only the value is shown.
fn pacs() -> T {
    let encrypted = E::within(&["config", "encryption"]).not_equal(E::lit(0));
    // Byte 6 of block 6 has `has_sentinel`.
    let have_both = || have(CONFIG + 6, 1).both(have(PACS, BLOCK));
    let decoded = || have_both().both(E::within(&["config", "has_sentinel"]).equal_to(E::lit(1))).both(E::field("value").not_equal(E::lit(0)));
    let value = || E::field("value");
    let length = || value().log2();
    let plain = T::structure(
        "Pacs",
        vec![
            ("value", T::hex_number(T::u64(Big))),
            ("wiegand_length", T::when(decoded(), T::computed(length()))),
            ("wiegand", T::when(decoded(), T::computed(value().and(E::pow2(length()).sub(E::lit(1)))))),
        ],
    )
    .field_doc("value", "The block as one number.")
    .field_doc("wiegand_length", "Number of Wiegand bits: the bits below the highest 1 bit. Shown only when has_sentinel in block 6 is 1.")
    .field_doc("wiegand", "The Wiegand bits as one number.");
    T::switch(encrypted, vec![(1, block())], plain)
}

/// Whether an SIO starts here: a DER SEQUENCE tag, then a length that fits
/// in what is left of application 1. Any of its other bytes can be missing
/// from the dump: an SIO keeps its place and length without them. Asked by each
/// element of `application_1.blocks` from where it starts.
fn sio_starts_here() -> E {
    let starts = room(2).both(have_here(E::lit(2))).both(E::peek(8, Big).equal_to(E::lit(0x30)));
    starts.both(sio_der_bytes().less_or_equal(E::Remaining))
}

/// Too many bytes for any SIO, for a length this template does not read or
/// the dump does not have.
const TOO_LONG: i128 = 1 << 32;

/// The whole DER structure's length in bytes, tag and length included, read
/// ahead of it: a one-byte length below 0x80, or 0x81 and one more byte.
fn sio_der_bytes() -> E {
    let len = || E::peek_at(E::lit(8), 8, Big);
    E::cond(
        len().less_than(E::lit(0x80)),
        len().add(E::lit(2)),
        E::cond(len().equal_to(E::lit(0x81)).both(have_here(E::lit(3))), E::peek_at(E::lit(16), 8, Big).add(E::lit(3)), E::lit(TOO_LONG)),
    )
}

/// The SIO's bytes rounded up to whole blocks, but not past application 1.
fn sio_blocks_bytes() -> E {
    let whole = sio_der_bytes().add(E::lit(BLOCK - 1)).div(E::lit(BLOCK)).mul(E::lit(BLOCK));
    E::cond(whole.clone().less_than(E::Remaining), whole, E::Remaining)
}

/// The SIO: a DER SEQUENCE and the bytes after it to the end of its block.
fn sio() -> T {
    T::structure("Sio", vec![("der", der(2)), ("rest", T::when(E::Remaining, T::bytes(E::Remaining)))])
        .doc("Secure Identity Object (SIO): the credential of SE and SR cards, signed by HID. Read as DER elements only: what each element means is HID's own, unpublished format.")
        .field_doc("rest", "Bytes after the SIO, up to the end of its last block.")
}

/// A DER element: tag, length, and value. A constructed element (tag bit 5
/// set) is read as the elements inside it, `depth` levels down; below that,
/// and for every other tag, the value is bytes. A length of 0x80 or more
/// other than 0x81 is not read as a long length, and its value is read as
/// far as it fits.
fn der(depth: u32) -> T {
    let length = || E::cond(E::field("length").equal_to(E::lit(0x81)), E::field("long_length"), E::field("length"));
    let len = E::cond(length().less_than(E::Remaining), length(), E::Remaining);
    let value = if depth == 0 {
        T::bytes(len)
    } else {
        let inner = T::repeat(der(depth - 1), Until::While(room(2)));
        T::switch(E::field("tag").and(E::lit(0x20)).not_equal(E::lit(0)), vec![(1, T::sized(len.clone(), inner))], T::bytes(len))
    };
    T::structure(
        "DerElement",
        vec![
            ("tag", hex_u8()),
            ("length", T::u8()),
            ("long_length", T::when(E::field("length").equal_to(E::lit(0x81)), T::u8())),
            ("value", value),
        ],
    )
    .field_doc("length", "Length of the value in bytes, or 0x81 when the length is in the next byte.")
    .field_doc("long_length", "Length of the value in bytes, when length is 0x81.")
}
