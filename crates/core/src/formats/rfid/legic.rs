//! LEGIC Prime dumps: FileTypes `legic` (one `raw` string) and `legic v2`
//! (16-byte blocks, the last one shorter).
//!
//! A LEGIC Prime tag is 22 bytes (MIM22), 256 (MIM256) or 1024 (MIM1024).
//! Bytes 0 to 3 are the UID and byte 4 is its CRC. Bytes 5 and 6 are the
//! decremental field (DCF), which says whether the tag is new, a master token
//! or a data card. A segmented data card has a backup of one segment header
//! at bytes 13 to 19, and its segments from byte 22 on.
//!
//! The tag stores every byte from 22 on XORed with byte 4. `hf legic dump`
//! saves the bytes as the tag stores them, and `hf legic dump --de` saves them
//! with that XOR undone. The file does not say which of the two it is, so
//! [`segment_encoding`] finds out from the CRC of the first segment's header.
//! The template IR has no codec that XORs a run with a byte from the file, so
//! a segment's header and stamp are decoded one value at a time, and its data
//! is shown as the file has it.
//!
//! Sources:
//! - Henryk Plötz and Karsten Nohl, "Peeling Away Layers of an RFID Security
//!   System", SAR-PR-2011-03, sections 3.1 (card layout, segment headers) and
//!   4 (stamps and master tokens). Its list of token types gives 0x30 to 0x6F
//!   as IAM, and its text calls 0x30 and 0x31 SAM.
//! - Henryk Plötz and Karsten Nohl's EUSecWest 2010 slides on LEGIC Prime,
//!   which give 0x30 to 0x6F as SAM.
//! - The Proxmark3 client at commit a40cdad2, `cmdhflegic.c` and
//!   `fileutils.c`: which bytes a dump has, the values that mark a segmented
//!   card, and that the header CRC covers the UID and the header with the XOR
//!   undone.
//! - The CRC is CRC-8/LEGIC: polynomial 0x63, initial value 0x55, reflected,
//!   with the bits of the result reversed. Its check value is 0xC6.
//!
//! Not checked, for want of a source or a real dump:
//! - Whether an unsegmented data card has its bytes from 22 on XORed too. The
//!   paper says it of the payload in general, and the Proxmark3 client prints
//!   them without undoing it. They are shown as the file has them.
//! - What bytes 9 to 12 and 20 to 21 of a segmented card are for. The paper
//!   gives their values alone.
//! - The CRCs of the backup area and of a master token are named and not
//!   checked: the paper does not give the first one's initial value, and the
//!   second covers a stamp of varying length.
//! - The Proxmark3 client names a master token with 0xEC in byte 6 "XAM". No
//!   second source gives that value, so it is not named here.

use super::proxmark;
use crate::template::{Endian::Big, Endian::Little, Expr as E, JsonSchema, Template, Ty as T, Until, Valid};

pub(super) fn template(name: &str) -> Template {
    let uid = proxmark::hex_sized("UID", UID, T::bytes(E::lit(UID)), "UID should be 4 bytes (8 hex digits)");
    let schema = proxmark::dump(JsonSchema::object(Some("Card"), vec![("UID", uid)]), vec![("raw", proxmark::hex_bytes("raw"))]);
    let memory = T::matches(E::within(&["json", "FileType"]), vec![("legic", proxmark::joined_raw(memory(true)))], proxmark::joined_blocks(16, memory(true)));
    proxmark::template(name, schema, memory)
}

pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

/// How many bytes the UID has, at the start of the memory.
const UID: i128 = 4;
/// Where the UID's CRC is.
const UID_CRC: i128 = 4;
/// Where the segments start, and the length of the part before them.
const HEADER: i128 = 22;
/// A segment's header, in bytes. The segment's length counts it too.
const SEGMENT_HEADER: i128 = 5;
/// The backup area has 7 bits for a segment's number, counted from 1.
const MAX_SEGMENTS: i128 = 127;

/// `len` bytes from byte `at` of the memory, as one number, first byte
/// highest.
fn at(at: i128, len: u32) -> E {
    E::PeekIn { at: Box::new(E::lit(at * 8)), bits: len * 8, endian: Big }
}

/// Whether the dump has bytes `at` to `at + len`.
fn have(at: i128, len: i128) -> E {
    E::readable(E::lit(at), E::lit(len))
}

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

// ---------------------------------------------------------------------------
// The CRC

/// CRC-8/LEGIC of four zero bytes.
const CRC_OF_ZEROES: i128 = 0x58;

/// What each bit of four bytes, the lowest bit of the last byte first, changes
/// in the CRC that ends with them. A CRC is linear, so the CRC of any four
/// bytes is [`CRC_OF_ZEROES`] XORed with the entry of every bit that is set.
const CRC_BITS: [i128; 32] = [
    0xC8, 0x64, 0x32, 0x19, 0xBD, 0xEF, 0xC6, 0x63, 0x11, 0xB9, 0xED, 0xC7, 0xD2, 0x69, 0x85, 0xF3, //
    0x7A, 0x3D, 0xAF, 0xE6, 0x73, 0x88, 0x44, 0x22, 0x34, 0x1A, 0x0D, 0xB7, 0xEA, 0x75, 0x8B, 0xF4,
];

/// What each bit of a CRC changes in the CRC of the same bytes with four zero
/// bytes after them.
const CRC_AFTER_FOUR: [i128; 8] = [0xF4, 0x8B, 0x75, 0xEA, 0xB7, 0x0D, 0x1A, 0x34];

/// CRC-8/LEGIC of eight zero bytes: [`CRC_AFTER_FOUR`] for the bits that are
/// set in [`CRC_OF_ZEROES`].
const CRC_OF_EIGHT_ZEROES: i128 = 0x47;

/// What each bit of four bytes, in the order of [`CRC_BITS`], changes in the
/// CRC of those bytes with four zero bytes after them.
const CRC_BITS_AFTER_FOUR: [i128; 32] = [
    0xC4, 0x62, 0x31, 0xA9, 0xE5, 0xC3, 0xD0, 0x68, 0x43, 0x90, 0x48, 0x24, 0x12, 0x09, 0xB5, 0xEB, //
    0xC1, 0xD1, 0xD9, 0xDD, 0xDF, 0xDE, 0x6F, 0x86, 0xCF, 0xD6, 0x6B, 0x84, 0x42, 0x21, 0xA1, 0xE1,
];

/// The entries of `table` for the bits that are set in `x`, XORed together.
/// The terms are paired up into a tree, so 32 of them are five levels deep.
fn xor_of_set_bits(x: &E, table: &[i128]) -> E {
    let mut terms: Vec<E> = table.iter().enumerate().map(|(i, &k)| x.clone().bit(i as u32).mul(E::lit(k))).collect();
    while terms.len() > 1 {
        terms = terms.chunks(2).map(|c| c.iter().cloned().reduce(E::bit_xor).unwrap()).collect();
    }
    terms.pop().unwrap()
}

/// The CRC that the UID's four bytes should have.
fn uid_crc() -> E {
    E::lit(CRC_OF_ZEROES).bit_xor(xor_of_set_bits(&at(0, 4), &CRC_BITS))
}

/// The CRC that a segment header should have: over the UID and then the
/// header's first four bytes, `header`. It is worked out from the UID, so a
/// wrong byte 4 does not make every segment's CRC wrong, and from byte 4 in a
/// dump that has not read the UID.
fn header_crc(header: &E) -> E {
    let from_uid = E::lit(CRC_OF_EIGHT_ZEROES).bit_xor(xor_of_set_bits(&at(0, 4), &CRC_BITS_AFTER_FOUR));
    E::cond(have(0, UID), from_uid, xor_of_set_bits(&uid_key(), &CRC_AFTER_FOUR)).bit_xor(xor_of_set_bits(header, &CRC_BITS))
}

/// The UID's CRC as the memory's `xor_key` field has it.
fn uid_key() -> E {
    E::within(&["xor_key"])
}

// ---------------------------------------------------------------------------
// The whole memory

const SIZES: &[(i128, &str)] = &[(22, "LEGIC Prime MIM22"), (256, "LEGIC Prime MIM256"), (1024, "LEGIC Prime MIM1024")];

const NEW: i128 = 0;
const MASTER_TOKEN: i128 = 1;
const SEGMENTED: i128 = 2;
const UNSEGMENTED: i128 = 3;
const UNKNOWN: i128 = 4;
const KINDS: &[(i128, &str)] = &[
    (NEW, "new tag"),
    (MASTER_TOKEN, "master token"),
    (SEGMENTED, "segmented data card"),
    (UNSEGMENTED, "unsegmented data card"),
    (UNKNOWN, "not known"),
];

/// What the DCF and the two bytes after it say the tag is. The highest DCF
/// the paper has seen on a data card is 0xEA60, and a master token has 0xFC
/// less its stamp's length in byte 6. The longest stamp is 12 bytes, the length
/// that gives the lowest DCF the paper has for a token.
fn kind() -> E {
    let dcf = || at(6, 1).mul(E::lit(256)).add(at(5, 1));
    let marker = || have(7, 2).both(at(7, 2).equal_to(E::lit(0x9FFF)));
    let data_card = || E::cond(have(7, 2), E::cond(marker(), E::lit(SEGMENTED), E::lit(UNSEGMENTED)), E::lit(UNKNOWN));
    let master = at(6, 1).greater_or_equal(E::lit(0xF0)).both(at(6, 1).greater_than(E::lit(0xFC)).negate());
    let by_dcf = E::cond(dcf().equal_to(E::lit(0xFFFF)), E::lit(NEW), E::cond(dcf().greater_than(E::lit(0xEA60)), E::lit(UNKNOWN), data_card()));
    let without_byte_5 = E::cond(marker(), E::lit(SEGMENTED), E::lit(UNKNOWN));
    E::cond(have(6, 1).both(master), E::lit(MASTER_TOKEN), E::cond(have(5, 2), by_dcf, without_byte_5))
}

fn is(kind: i128) -> E {
    E::field("kind").equal_to(E::lit(kind))
}

const XORED: i128 = 0;
const PLAIN: i128 = 1;
const NOT_KNOWN: i128 = 2;
const ENCODINGS: &[(i128, &str)] = &[(XORED, "XORed with the UID's CRC"), (PLAIN, "XOR undone"), (NOT_KNOWN, "not known")];

/// Four copies of a byte, to XOR four bytes with it.
fn four_times(key: E) -> E {
    key.mul(E::lit(0x0101_0101))
}

/// Whether the dump still has the XOR on the bytes from 22 on. The first
/// segment header's CRC holds for one of the two readings. When it holds for
/// neither, the header is damaged, and the reading whose length fits in the
/// memory is taken when the other's does not.
fn segment_encoding() -> E {
    let header = |key: E| at(HEADER, 4).bit_xor(four_times(key));
    let holds = |key: E| header_crc(&header(key.clone())).equal_to(at(HEADER + 4, 1).bit_xor(key));
    let fits = |key: E| {
        let len = || length_of(header(key.clone()));
        len().greater_or_equal(E::lit(SEGMENT_HEADER)).both(len().greater_than(E::SpaceSize.sub(E::lit(HEADER))).negate())
    };
    let by_length = E::cond(
        fits(uid_key()),
        E::cond(fits(E::lit(0)), E::lit(NOT_KNOWN), E::lit(XORED)),
        E::cond(fits(E::lit(0)), E::lit(PLAIN), E::lit(NOT_KNOWN)),
    );
    let by_crc = E::cond(holds(uid_key()), E::lit(XORED), E::cond(holds(E::lit(0)), E::lit(PLAIN), by_length));
    E::cond(has_key().both(have(HEADER, SEGMENT_HEADER)), by_crc, E::lit(NOT_KNOWN))
}

/// Whether the dump has the UID's CRC, or the UID to work it out from.
fn has_key() -> E {
    have(UID_CRC, 1).either(have(0, UID))
}

/// The byte that a segment's bytes are XORed with in this dump: the UID's
/// CRC, or 0 when the XOR is undone already.
fn segment_key() -> E {
    E::cond(E::within(&["segment_encoding"]).equal_to(E::lit(XORED)), uid_key(), E::lit(0))
}

/// The memory. `in_dump` is whether a dump's JSON is around it, whose `Card`
/// repeats the UID.
fn memory(in_dump: bool) -> T {
    let segments_follow = || is(SEGMENTED).both(E::Remaining);
    let decoded = || segments_follow().both(E::field("segment_encoding").not_equal(E::lit(NOT_KNOWN)));
    let layout = T::structure(
        "LegicPrimeMemory",
        vec![
            ("tag", T::enum_ranged("LegicTag", T::computed(E::SpaceSize), SIZES, &[(0, 1, "unknown size, {n} bytes")])),
            ("uid", uid()),
            ("uid_crc", hex_u8()),
            ("kind", T::enumeration("LegicKind", T::computed(kind()), KINDS)),
            ("master_token", T::when(is(MASTER_TOKEN), T::sized(E::lit(HEADER - 5), master_token()))),
            ("dcf", T::when(is(MASTER_TOKEN).negate(), T::u16(Little))),
            ("segmented_marker", T::when(is(SEGMENTED), T::bytes(E::lit(2)))),
            ("fixed", T::when(is(SEGMENTED), T::bytes(E::lit(4)))),
            ("backup", T::when(is(SEGMENTED), backup())),
            ("unused", T::when(is(SEGMENTED), T::bytes(E::lit(2)))),
            ("protection", T::when(is(UNSEGMENTED), protection("UnsegmentedProtection"))),
            ("xor_key", T::when(segments_follow().both(has_key()), T::enumeration_hex("XorKey", T::computed(E::cond(have(UID_CRC, 1), at(UID_CRC, 1), uid_crc())), &[]))),
            ("segment_encoding", T::when(segments_follow(), T::enumeration("SegmentEncoding", T::computed(segment_encoding()), ENCODINGS))),
            ("segments", T::when(decoded(), T::repeat(segment(), Until::Cond(last_to_read())))),
            ("after_segments", T::when(decoded(), T::bytes(E::Remaining))),
            ("data", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .machinery(&["fixed", "unused"])
    .field_elem_named_from("segments", E::words("segment {}", E::idx().add(E::lit(1))))
    .field_valid("uid_crc", Valid::Expr { expr: E::This.equal_to(uid_crc()), msg: Some("Not the CRC of the UID".into()) })
    .field_doc("tag", "The tag's type, worked out from the number of bytes of memory.")
    .field_doc("uid_crc", "CRC-8 of the four UID bytes, also called the MCC. The tag stores each byte from byte 22 onward XORed with this CRC.")
    .field_doc("kind", "What the tag is used as, worked out from the DCF and the two bytes after the DCF.")
    .field_doc("dcf", "Decremental field: a number that a reader can lower and can't raise. 65535 on a new tag, and 60000 or less on the data cards that have been studied.")
    .field_doc("segmented_marker", "Always 9F FF on a card with segments.")
    .field_doc("fixed", "Normally 00 00 00 11 on a card with segments. What these bytes are for is not known.")
    .field_doc("backup", "A copy of the segment header that a reader last changed. A reader writes the copy first, so that it can restore the header if the card is removed before the header is completely written.")
    .field_doc("unused", "Normally 00 00 on a card with segments. What these bytes are for is not known.")
    .field_doc("protection", "How a LEGIC reader protects the data. The tag itself lets any reader read and write the data.")
    .field_doc("xor_key", "The UID's CRC. When the dump does not have it, it is worked out from the UID.")
    .field_doc("segment_encoding", "Whether the bytes from byte 22 onward are still XORed with the UID's CRC, as the tag stores them, or have the XOR undone, as hf legic dump --de saves them. The file does not say which, so this is worked out from the CRC in the first segment's header, or from the segment's length when that CRC is wrong.")
    .field_doc("segments", "The card's applications, one after another. A LEGIC reader reads the segments up to the one marked as the last.")
    .field_doc("after_segments", "Bytes after the last segment that this program could read. In a dump that still has the XOR, each unused zero byte has the same value as the UID's CRC.")
    .field_doc("data", "Bytes shown as they are in the file. On an unsegmented data card they start with the stamp (the issuer's identifier).");
    let layout = match in_dump {
        true => proxmark::copied_in_card(layout, "uid", "UID"),
        false => layout,
    };
    let prime = E::SpaceSize.greater_or_equal(E::lit(HEADER)).both(E::SpaceSize.greater_than(E::lit(1024)).negate());
    T::sized(E::Remaining, T::switch(prime, vec![(1, layout)], proxmark::blocks(16)))
}

fn uid() -> T {
    T::structure("LegicUid", vec![("manufacturer_code", hex_u8()), ("serial_number", T::bytes(E::lit(3)))])
        .field_doc("manufacturer_code", "Manufacturer code (MCD).")
        .field_doc("serial_number", "Manufacturer serial number (MSN).")
}

// ---------------------------------------------------------------------------
// Bytes 5 to 21

/// Token types. The paper and the slides name the ranges; what a type means
/// within its range is not given.
fn token_types() -> Vec<(i128, &'static str)> {
    let range = |from: i128, to: i128, name: &'static str| (from..=to).map(move |t| (t, name));
    range(0x00, 0x2F, "IAM, creates segments")
        .chain([(0x30, "SAM64, removes a stamp from a reader"), (0x31, "SAM63, adds a stamp to a reader")])
        .chain(range(0x32, 0x6F, "SAM, changes a reader's stamps"))
        .chain(range(0x70, 0x7F, "GAM, creates master tokens"))
        .collect()
}

/// Bytes 5 to 21 of a master token. The DCF's two bytes are fields of their
/// own here.
fn master_token() -> T {
    let stamp = E::lit(0xFC).sub(E::field("dcf_high"));
    T::structure(
        "MasterToken",
        vec![
            ("ole", bits(1)),
            ("token_type", T::enumeration_hex("LegicTokenType", bits(7), &token_types())),
            ("dcf_high", hex_u8()),
            ("protection", protection("TokenProtection")),
            ("stamp", T::bytes(stamp)),
            ("unused", T::bytes(E::Remaining.sub(E::lit(1)))),
            ("crc", hex_u8()),
        ],
    )
    .doc("A master token is a card that gives a LEGIC reader or another token the right to use the segments with a given stamp (an issuer's identifier).")
    .field_doc("ole", "Organization level enable: 1 when the token may create other tokens.")
    .field_doc("token_type", "IAM: identification authorization medium. SAM: system authorization medium. GAM: general authorization medium.")
    .field_doc("dcf_high", "The high byte of the DCF: 0xFC minus the length of the stamp in bytes.")
    .field_doc("stamp", "The issuer's identifier. The token is for this stamp and every longer stamp that starts with it.")
    .field_doc("crc", "CRC-8 of the UID, then bytes 6, 5 and 7 of the memory, then the stamp. This program does not check the CRC.")
}

/// Byte 7 of a card without segments.
fn protection(name: &str) -> T {
    T::structure(name, vec![("rd", T::enumeration("ReadProtection", bits(1), READ_PROTECTION)), ("wrc", bits(3)), ("wrp", bits(4))])
        .field_doc("rd", RD_DOC)
        .field_doc("wrc", "Write control (WRC). On a SAM token, how many bytes of the stamp the reader stores.")
        .field_doc("wrp", "Write protection (WRP). On a master token, the length of the stamp in bytes.")
}

/// Bytes 13 to 19 of a segmented card.
fn backup() -> T {
    T::structure(
        "SegmentHeaderBackup",
        vec![("dirty", T::enumeration("BackupState", bits(1), &[(0, "segment header is complete"), (1, "segment header must be restored")])), ("segment_number", bits(7)), ("header", T::bytes(E::lit(SEGMENT_HEADER))), ("crc", hex_u8())],
    )
    .field_doc("segment_number", "Number of the segment whose header was copied. The first segment is 1.")
    .field_doc("header", "Backup copy of the segment's 5-byte header. Only bytes from byte 22 onward are stored XORed, and these come before byte 22.")
    .field_doc("crc", "CRC-8 of the six bytes before this one. This program does not check the CRC.")
}

const READ_PROTECTION: &[(i128, &str)] = &[(0, "any reader may read"), (1, "only readers with the stamp may read")];
const RD_DOC: &str = "Read protection (RD). LEGIC's readers obey it. The tag itself lets any reader read all its memory.";

// ---------------------------------------------------------------------------
// Segments

/// The length in a segment header's first four bytes: the low byte, then the
/// high four bits in the next byte's low half.
fn length_of(header: E) -> E {
    header.clone().shr(E::lit(24)).bit_or(E::bit_field(header, 19, 4).mul(E::lit(256)))
}

/// One segment. Its header as the dump has it, then what the header says with
/// the XOR undone, then the rest of the segment as the dump has it. A length
/// that runs past the memory, or is too short for the header, is marked, and
/// the data is cut to fit.
fn segment() -> T {
    // The first four bytes with the XOR undone.
    let plain = || E::field("stored_header").bit_xor(four_times(segment_key()));
    let byte = |shift: i128| plain().shr(E::lit(shift)).and(E::lit(0xFF));
    let data_len = E::cond(E::field("length").less_than(E::lit(SEGMENT_HEADER)), E::lit(0), E::field("length").sub(E::lit(SEGMENT_HEADER)).at_most(E::Remaining));
    let stamp_byte = E::peek_at(E::idx().mul(E::lit(8)), 8, Big).bit_xor(segment_key());
    let stamp_fits = E::field("wrc").both(E::field("wrc").greater_than(data_len.clone()).negate()).both(E::readable(E::SpacePos, E::field("wrc")));
    T::structure(
        "LegicSegment",
        vec![
            ("stored_header", T::hex_number(T::u32(Big))),
            ("stored_crc", hex_u8()),
            ("length", T::computed(length_of(plain()))),
            ("state", T::enumeration("SegmentState", T::computed(plain().bit(22)), &[(0, "deleted"), (1, "valid")])),
            ("last", T::enumeration("LastSegment", T::computed(plain().bit(23)), &[(0, "more segments follow"), (1, "last segment")])),
            ("wrp", T::computed(byte(8))),
            ("wrc", T::computed(E::bit_field(plain(), 6, 3))),
            ("rd", T::enumeration("ReadProtection", T::computed(plain().bit(7)), READ_PROTECTION)),
            ("crc", T::enumeration_hex("SegmentCrc", T::computed(E::field("stored_crc").bit_xor(segment_key())), &[])),
            ("stamp", T::when(stamp_fits, T::array(T::enumeration_hex("StampByte", T::computed(stamp_byte), &[]), E::field("wrc")))),
            ("data", T::bytes(data_len)),
        ],
    )
    .machinery(&["stored_header", "stored_crc"])
    .payload(&["data"])
    .field_valid("length", Valid::Expr { expr: wrong_length().negate(), msg: Some("Segment length is less than 5 bytes, or the segment runs past the end of the memory".into()) })
    .field_valid("crc", Valid::Expr { expr: E::This.equal_to(header_crc(&plain())), msg: Some("Not the CRC of the UID and this segment header".into()) })
    .field_doc("stored_header", "The first 4 bytes of the segment header, as the file has them. The fields from length to rd are read from them with the XOR undone.")
    .field_doc("stored_crc", "The header's CRC, as the file has it.")
    .field_doc("length", "Length of the segment in bytes, including its 5-byte header.")
    .field_doc("wrp", "Write protection (WRP): the number of bytes at the start of the segment's data that LEGIC readers never write to.")
    .field_doc("wrc", "Write control (WRC): the length of the stamp in bytes. The stamp is at the start of the segment's data.")
    .field_doc("rd", RD_DOC)
    .field_doc("crc", "The header's CRC with the XOR undone: a CRC-8 of the UID and the first four header bytes, also with the XOR undone.")
    .field_doc("stamp", "The issuer's identifier, with the XOR undone. A LEGIC reader writes to the segment only if it has been given this stamp.")
    .field_doc("data", "The segment's data, as the file has it, with the stamp first. Unless the dump has the XOR undone, each byte is XORed with the UID's CRC.")
}

/// Whether a segment's length is too short for its own header, or runs past
/// the memory. Worked out without the segment's data, part of which the dump
/// may not have.
fn wrong_length() -> E {
    let end = E::start_of(E::field("stored_header")).add(E::field("length"));
    E::field("length").less_than(E::lit(SEGMENT_HEADER)).either(end.greater_than(E::SpaceSize))
}

/// Whether the list of segments ends with the one this is asked of: it says
/// it is the last, its length cannot be followed, or the dump does not have the
/// next one's header.
fn last_to_read() -> E {
    let no_next = E::Remaining.less_than(E::lit(SEGMENT_HEADER)).either(E::readable(E::SpacePos, E::lit(SEGMENT_HEADER)).negate());
    E::field("last").either(wrong_length()).either(no_next).either(E::idx().greater_or_equal(E::lit(MAX_SEGMENTS - 1)))
}
