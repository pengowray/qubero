//! MIFARE Ultralight and NTAG dumps: FileType `mfu`.
//!
//! The memory is 4-byte pages. Pages 0 to 3 are the same on every variant:
//! the 7-byte UID split around its two check bytes, BCC0 and BCC1, an
//! internal byte, the two static lock bytes, and page 3, which a tag that
//! holds NDEF data uses as its NFC Forum Type 2 capability container (CC).
//! User memory follows. After it the variants differ: Ultralight has
//! nothing more, Ultralight C has its lock, counter, authentication and key
//! pages, and Ultralight EV1 and NTAG21x have a dynamic lock page on the
//! larger sizes and then the configuration pages CFG0 and CFG1, the password
//! PWD and the password acknowledge PACK.
//!
//! Which variant a dump is comes from `Card.Version`, the tag's answer to
//! GET_VERSION, when it names a known product, and otherwise from how many
//! bytes of memory the dump holds. Ultralight and Ultralight C do not answer
//! GET_VERSION, and Proxmark3 then writes zeroes. Page counts, from NXP's data
//! sheets: Ultralight 16, Ultralight C 48, Ultralight EV1 20 or 41, NTAG210
//! 20, NTAG212 41, NTAG213 45, NTAG215 135 and NTAG216 231. A memory of
//! another size, with no `Card.Version` naming its variant, reads pages 0 to
//! 3 and then the rest as user memory. A dump that stops part way through
//! its variant's pages has the pages it holds and none after them.
//!
//! The page layout is chosen per field, rather than by one switch over the
//! whole memory, so that a dump with no `Card.Version` member, which the
//! variant cannot then be worked out from, still reads pages 0 to 3: a path
//! to a JSON member that is not there fails, and nothing can ask first
//! whether it is there.
//!
//! The JSON's `Card` also has members that are not in the memory: the
//! GET_VERSION answer, the originality signature, three one-way counters and
//! their tearing flags. The dump's memory lists what it can of them first, in
//! `card`. The signature is 32 bytes, too long for a computed number, so it is
//! only in the JSON.
//!
//! Where page 3 is a CC, user memory is read as TLVs up to the Terminator
//! TLV, and an NDEF Message TLV as its records, with URI and text records
//! read as what they say. A shared NDEF reader is later work; this one is
//! small and stays here until then.

use super::proxmark::{self, hex_bytes, hex_sized};
use crate::template::{Endian::Big, Endian::Little, Expr as E, JsonSchema, Template, Ty as T, Until, Valid};

pub(super) fn template(name: &str) -> Template {
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", hex_bytes("UID")),
            ("Version", hex_sized("Version", 8, version_reading(), "Version should be 8 bytes (16 hex digits)")),
            ("TBO_0", hex_bytes("TBO_0")),
            ("TBO_1", hex_bytes("TBO_1")),
            ("Signature", hex_sized("signature", 32, T::bytes(E::lit(32)), "Signature should be 32 bytes (64 hex digits)")),
            ("Counter0", counter_reading()),
            ("Tearing0", tearing_reading()),
            ("Counter1", counter_reading()),
            ("Tearing1", tearing_reading()),
            ("Counter2", counter_reading()),
            ("Tearing2", tearing_reading()),
        ],
    );
    let schema = proxmark::dump(card, vec![]);
    proxmark::template(name, schema, proxmark::joined_blocks(4, memory(true)))
}

/// The memory on its own, with no JSON around it: the variant comes from the
/// memory's size alone.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

// The variants, by a number used only inside this file.
const ULTRALIGHT: i128 = 1;
const ULTRALIGHT_C: i128 = 2;
const EV1_11: i128 = 3;
const EV1_21: i128 = 4;
const NTAG210: i128 = 5;
const NTAG212: i128 = 6;
const NTAG213: i128 = 7;
const NTAG215: i128 = 8;
const NTAG216: i128 = 9;

const TAGS: &[(i128, &str)] = &[
    (-ULTRALIGHT, "MIFARE Ultralight"),
    (-ULTRALIGHT_C, "MIFARE Ultralight C"),
    (-EV1_11, "MIFARE Ultralight EV1 (MF0UL11)"),
    (-EV1_21, "MIFARE Ultralight EV1 (MF0UL21)"),
    (-NTAG210, "NTAG210"),
    (-NTAG212, "NTAG212"),
    (-NTAG213, "NTAG213"),
    (-NTAG215, "NTAG215"),
    (-NTAG216, "NTAG216"),
];

/// What sets each variant's layout apart: how many pages it has, the first
/// page after user memory, and what comes after user memory.
struct Variant {
    code: i128,
    pages: i128,
    user_end: i128,
    dynamic_lock: DynamicLock,
    config: Config,
}

#[derive(Clone, Copy, PartialEq)]
enum DynamicLock {
    None,
    /// MF0UL21's lock bytes 2 to 4, whose bits are not named here, and a
    /// reserved byte.
    Bytes,
    Ntag212,
    Ntag213,
    Ntag215,
    Ntag216,
    /// Ultralight C's page 0x28: lock bytes 2 and 3, and two unused bytes.
    UltralightC,
}

#[derive(Clone, Copy, PartialEq)]
enum Config {
    None,
    UltralightC,
    Ev1,
    /// NTAG210 and NTAG212: a UID mirror and no NFC counter.
    Ntag210,
    /// NTAG213, NTAG215 and NTAG216.
    Ntag,
}

const VARIANTS: &[Variant] = &[
    Variant { code: ULTRALIGHT, pages: 16, user_end: 16, dynamic_lock: DynamicLock::None, config: Config::None },
    Variant { code: ULTRALIGHT_C, pages: 48, user_end: 0x28, dynamic_lock: DynamicLock::UltralightC, config: Config::UltralightC },
    Variant { code: EV1_11, pages: 20, user_end: 0x10, dynamic_lock: DynamicLock::None, config: Config::Ev1 },
    Variant { code: EV1_21, pages: 41, user_end: 0x24, dynamic_lock: DynamicLock::Bytes, config: Config::Ev1 },
    Variant { code: NTAG210, pages: 20, user_end: 0x10, dynamic_lock: DynamicLock::None, config: Config::Ntag210 },
    Variant { code: NTAG212, pages: 41, user_end: 0x24, dynamic_lock: DynamicLock::Ntag212, config: Config::Ntag210 },
    Variant { code: NTAG213, pages: 45, user_end: 0x28, dynamic_lock: DynamicLock::Ntag213, config: Config::Ntag },
    Variant { code: NTAG215, pages: 135, user_end: 0x82, dynamic_lock: DynamicLock::Ntag215, config: Config::Ntag },
    Variant { code: NTAG216, pages: 231, user_end: 0xE2, dynamic_lock: DynamicLock::Ntag216, config: Config::Ntag },
];

/// Byte `n` of the memory.
fn byte(n: i128) -> E {
    E::PeekIn { at: Box::new(E::lit(n * 8)), bits: 8, endian: Big }
}

/// Whether page 3 is a Type 2 capability container: its first byte is the
/// NDEF magic number 0xE1. Not when that byte is missing from the dump.
fn has_cc() -> E {
    E::readable(E::lit(12), E::lit(1)).both(byte(12).equal_to(E::lit(0xE1)))
}

/// The variant from the memory's size, 0 for a size no variant has.
/// Ultralight EV1 and NTAG210 both have 20 pages, and Ultralight EV1 and
/// NTAG212 both 41. An NTAG always holds a CC in page 3, so a CC there is
/// taken to mean the NTAG. An Ultralight EV1 formatted for NDEF holds one
/// too, and is then misnamed; `tag`'s doc says so.
fn variant_by_size() -> E {
    VARIANTS.iter().rev().filter(|v| !matches!(v.code, NTAG210 | NTAG212)).fold(E::lit(0), |rest, var| {
        let twin = VARIANTS.iter().find(|t| t.pages == var.pages && t.code != var.code);
        let code = match twin {
            Some(ntag) => E::cond(has_cc(), E::lit(ntag.code), E::lit(var.code)),
            None => E::lit(var.code),
        };
        E::cond(E::SpaceSize.equal_to(E::lit(var.pages * 4)), code, rest)
    })
}

/// GET_VERSION's product type and storage size bytes, for each variant that
/// answers it. Ultralight and Ultralight C do not.
const VERSIONS: &[(i128, i128, i128)] = &[
    (EV1_11, 0x03, 0x0B),
    (EV1_21, 0x03, 0x0E),
    (NTAG210, 0x04, 0x0B),
    (NTAG212, 0x04, 0x0E),
    (NTAG213, 0x04, 0x0F),
    (NTAG215, 0x04, 0x11),
    (NTAG216, 0x04, 0x13),
];

fn version_member(field: &str) -> E {
    E::within(&["json", "Card", "Version", field])
}

/// The variant `Card.Version` names, or `otherwise` when it names none.
fn variant_by_version(otherwise: E) -> E {
    let product = version_member("product_type");
    let size = version_member("storage_size");
    VERSIONS.iter().rev().fold(otherwise, |rest, &(code, p, s)| {
        E::cond(product.clone().equal_to(E::lit(p)).both(size.clone().equal_to(E::lit(s))), E::lit(code), rest)
    })
}

/// The variant: from `Card.Version` in a dump, when it is not all zeroes and
/// names a known product, and otherwise from the memory's size. Worked out
/// once, by `tag`; the fields after it read it from there.
fn variant(dump: bool) -> E {
    if !dump {
        return variant_by_size();
    }
    let zero = E::bytes_eq(E::within(&["json", "Card", "Version"]), &[0; 8]);
    E::cond(zero, variant_by_size(), variant_by_version(variant_by_size()))
}

/// The variant, as `tag` holds it: the variant's number made negative, or
/// the memory's size in bytes when it is no known variant.
fn tag_value(dump: bool) -> E {
    let v = variant(dump);
    E::cond(v.clone().equal_to(E::lit(0)), E::SpaceSize, E::lit(0).sub(v))
}

/// The variant, read back from `tag`: 0 for no known variant.
fn variant_from_tag() -> E {
    let tag = E::field("tag");
    E::cond(tag.clone().less_than(E::lit(0)), E::lit(0).sub(tag), E::lit(0))
}

/// `pick(variant)` for each variant, as one expression, and `otherwise` for
/// a memory of no known variant.
fn per_variant(pick: impl Fn(&Variant) -> i128, otherwise: E) -> E {
    let v = variant_from_tag();
    VARIANTS.iter().rev().fold(otherwise, |rest, var| E::cond(v.clone().equal_to(E::lit(var.code)), E::lit(pick(var)), rest))
}

fn rest() -> T {
    T::when(E::Remaining, T::bytes(E::Remaining))
}

/// The whole memory. A memory too short for pages 0 to 3 is only bytes.
fn memory(dump: bool) -> T {
    let mut head: Vec<(&str, T)> = Vec::new();
    if dump {
        head.push(("card", T::sized(E::lit(0), card())));
    }
    head.push(("tag", T::sized(E::lit(0), tag(dump))));
    let tag_doc = if dump {
        "Which tag this is: from the dump's Card.Version when it names one, or else from how many bytes of memory the dump holds. A tag of another size shows the byte count. By size alone, Ultralight EV1 and NTAG210 or NTAG212 look the same: a CC in page 3 is taken to mean the NTAG, and a dump without page 3 is named Ultralight EV1."
    } else {
        "Which tag this is, from how many bytes of memory there are. A tag of another size shows the byte count. By size alone, Ultralight EV1 and NTAG210 or NTAG212 look the same: a CC in page 3 is taken to mean the NTAG, and a dump without page 3 is named Ultralight EV1."
    };
    let short = {
        let mut fields = head.clone();
        fields.push(("rest", rest()));
        T::structure("UltralightMemory", fields).field_doc("tag", tag_doc).field_doc("rest", "Too few bytes for pages 0 to 3.")
    };
    let mut fields = head;
    fields.extend(pages_0_to_3());
    fields.push(("user_memory", user_memory()));
    fields.push(("dynamic_lock", dynamic_lock()));
    fields.extend(config());
    fields.push(("rest", rest()));
    let bcc0 = E::lit(0x88).bit_xor(byte(0)).bit_xor(byte(1)).bit_xor(byte(2));
    let bcc1 = byte(4).bit_xor(byte(5)).bit_xor(byte(6)).bit_xor(byte(7));
    let full = T::structure("UltralightMemory", fields)
        .field_doc("tag", tag_doc)
        .field_doc("uid_0_2", "UID bytes 0 to 2 (SN0 to SN2). Byte 0 is the manufacturer's code, 0x04 for NXP.")
        .field_valid("bcc0", Valid::Expr { expr: E::This.equal_to(bcc0), msg: Some("BCC0 is not 0x88 XOR the first three UID bytes".into()) })
        .field_doc("bcc0", "Check byte: 0x88 (the cascade tag) XOR the first three UID bytes.")
        .field_doc("uid_3_6", "UID bytes 3 to 6 (SN3 to SN6).")
        .field_valid("bcc1", Valid::Expr { expr: E::This.equal_to(bcc1), msg: Some("BCC1 is not the XOR of the last four UID bytes".into()) })
        .field_doc("bcc1", "Check byte: the last four UID bytes XORed together.")
        .field_doc("internal", "Reserved for the manufacturer.")
        .field_doc("static_lock_0", "Static lock byte 0. A lock bit makes its page read-only for good. A block-locking bit makes those lock bits read-only.")
        .field_doc("static_lock_1", "Static lock byte 1: one lock bit for each of pages 8 to 15.")
        .field_doc("page_3", "The capability container (CC) on a tag that holds NDEF data. Otherwise one-time programmable bits.")
        .field_doc("user_memory", "The pages for the tag's own data.")
        .field_doc("pwd", "Password. A tag always reads this page as zeroes; Proxmark3 fills it in when it knows the password.")
        .field_doc("key", "3DES key, with each page's 4 bytes in reverse order. A tag never reads it back; Proxmark3 fills it in when it knows the key.")
        .field_doc("rest", "Bytes after the last page this tag has.");
    T::sized(E::Remaining, T::switch(E::SpaceSize.less_than(E::lit(16)), vec![(1, short)], full))
}

/// The tag's name, or how many bytes the memory has when it is none of the
/// variants.
fn tag(dump: bool) -> T {
    T::enumeration("UltralightTag", T::computed(tag_value(dump)), TAGS)
}

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

/// Pages 0 to 3, the same on every variant.
fn pages_0_to_3() -> Vec<(&'static str, T)> {
    // Lock byte 0, bits 0 to 7: three block-locking bits, then the lock bits
    // for pages 3 to 7. Lock byte 1 holds the lock bits for pages 8 to 15.
    let lock_0 = T::flags(
        "StaticLock0",
        T::u8(),
        &[
            (0, "lock bit for page 3 read-only"),
            (1, "lock bits for pages 4 to 9 read-only"),
            (2, "lock bits for pages 10 to 15 read-only"),
            (3, "page 3 read-only"),
            (4, "page 4 read-only"),
            (5, "page 5 read-only"),
            (6, "page 6 read-only"),
            (7, "page 7 read-only"),
        ],
    );
    let lock_1 = T::flags(
        "StaticLock1",
        T::u8(),
        &[
            (0, "page 8 read-only"),
            (1, "page 9 read-only"),
            (2, "page 10 read-only"),
            (3, "page 11 read-only"),
            (4, "page 12 read-only"),
            (5, "page 13 read-only"),
            (6, "page 14 read-only"),
            (7, "page 15 read-only"),
        ],
    );
    let cc = || has_cc();
    let page_3 = T::structure(
        "Page3",
        vec![
            ("magic", T::when(cc(), T::enumeration_hex("CcMagic", T::u8(), &[(0xE1, "NDEF magic number")]))),
            ("version", T::when(cc(), hex_u8())),
            ("data_area_size", T::when(cc(), T::u8())),
            ("access", T::when(cc(), T::enumeration_hex("CcAccess", T::u8(), &[(0x00, "read and write"), (0x0F, "read only")]))),
            ("otp", T::when(cc().negate(), T::bytes(E::lit(4)))),
        ],
    )
    .field_doc("magic", "0xE1 when the tag holds NDEF data. Page 3 is then the capability container (CC).")
    .field_doc("version", "Mapping version: major in the high nibble, minor in the low. 0x10 is 1.0.")
    .field_doc("data_area_size", "Size of the data area in units of 8 bytes: 18 is 144 bytes.")
    .field_doc("access", "High nibble: read access. Low nibble: write access. 0 means allowed, 0xF means not allowed.")
    .field_doc("otp", "One-time programmable bits: once a bit is set to 1, it stays 1.");
    vec![
        ("uid_0_2", T::bytes(E::lit(3))),
        ("bcc0", hex_u8()),
        ("uid_3_6", T::bytes(E::lit(4))),
        ("bcc1", hex_u8()),
        ("internal", hex_u8()),
        ("static_lock_0", lock_0),
        ("static_lock_1", lock_1),
        ("page_3", T::sized(E::lit(4), page_3)),
    ]
}

/// The user pages, up to the variant's first page after them, or to the end
/// of a memory of no known variant. Read as TLVs when page 3 is a CC.
fn user_memory() -> T {
    let end = per_variant(|v| v.user_end * 4, E::SpaceSize);
    let len = end.sub(E::lit(16)).at_most(E::Remaining);
    // Each field asks whether page 3 is a CC, as page 3's own fields do, and
    // whether the dump has the first TLV's type and length, in page 4.
    let has_cc = || has_cc().both(E::readable(E::lit(16), E::lit(2)));
    let fields = vec![
        ("tlvs", T::when(has_cc(), T::repeat(tlv(), Until::Cond(E::field("type").equal_to(E::lit(0xFE)))))),
        ("after_terminator", T::when(has_cc().both(E::Remaining), T::bytes(E::Remaining))),
        ("data", T::when(has_cc().negate(), T::bytes(E::Remaining))),
    ];
    let pages = T::structure("UserMemory", fields)
        .field_doc("tlvs", "TLV blocks: each is a type byte, a length and a value. NFC readers stop at the Terminator TLV.")
        .field_doc("after_terminator", "Bytes after the Terminator TLV. NFC readers stop at the terminator and ignore them.");
    T::when(E::Remaining, T::sized(len, pages))
}

const TLV_TYPES: &[(i128, &str)] =
    &[(0x00, "NULL"), (0x01, "Lock Control"), (0x02, "Memory Control"), (0x03, "NDEF Message"), (0xFD, "Proprietary"), (0xFE, "Terminator")];

/// One TLV. NULL and Terminator are one byte with no length; a run of NULL
/// bytes, which is padding, is read as one. The length is one byte, or 0xFF
/// and then two bytes, high byte first. A value longer than the bytes left is
/// cut to them, so a TLV of a type this does not know, or bytes that are not
/// TLVs at all, still read.
fn tlv() -> T {
    let ty = E::field("type");
    let has_length = ty.clone().not_equal(E::lit(0x00)).both(ty.clone().not_equal(E::lit(0xFE))).both(E::Remaining);
    let len = E::cond(E::field("length").equal_to(E::lit(0xFF)), E::field("long_length"), E::field("length")).at_most(E::Remaining);
    let three = |t: T| T::switch(E::Remaining.equal_to(E::lit(3)), vec![(1, t)], T::bytes(E::Remaining));
    let value = T::switch(ty.clone(), vec![(0x01, three(lock_control())), (0x02, three(memory_control())), (0x03, ndef_message())], T::bytes(E::Remaining));
    let long = has_length.clone().both(E::field("length").equal_to(E::lit(0xFF))).both(E::Remaining.greater_or_equal(E::lit(2)));
    T::structure(
        "Tlv",
        vec![
            ("type", T::enumeration_hex("TlvType", T::u8(), TLV_TYPES)),
            ("padding", T::when(ty.clone().equal_to(E::lit(0)).both(E::run(&[0])), T::bytes(E::run(&[0])))),
            ("length", T::when(has_length.clone(), T::u8())),
            ("long_length", T::when(long, T::u16(Big))),
            ("value", T::when(has_length, T::sized(len, value))),
        ],
    )
    .field_doc("padding", "More NULL TLVs: padding, one byte each.")
    .field_doc("long_length", "The length, when the length byte is 0xFF.")
}

/// Where a stretch of the memory is, as a Lock Control or Memory Control TLV
/// writes it: a page number and a byte offset in one byte, then a size, then
/// a byte whose low nibble says how big those pages are.
fn control(name: &str, size_doc: &str, high_nibble: &str, high_doc: &str, address_doc: &str) -> T {
    let address = E::field("page_addr").mul(E::pow2(E::field("bytes_per_page"))).add(E::field("byte_offset"));
    T::structure(
        name,
        vec![
            ("page_addr", bits(4)),
            ("byte_offset", bits(4)),
            ("size", T::u8()),
            (high_nibble, bits(4)),
            ("bytes_per_page", bits(4)),
            ("address", T::computed(address)),
        ],
    )
    .field_doc("page_addr", "Page number, in pages of 2^bytes_per_page bytes.")
    .field_doc("size", size_doc)
    .field_doc(high_nibble, high_doc)
    .field_doc("bytes_per_page", "Pages here are 2^n bytes.")
    .field_doc("address", address_doc)
}

/// Where the tag's dynamic lock bits are. NTAG213 writes 01 03 A0 0C 34:
/// page 10 of 16-byte pages, so byte 160, which is page 0x28 of 4 bytes.
fn lock_control() -> T {
    let address = "Where the dynamic lock bits start, in bytes from the start of the memory.";
    control("LockControl", "How many dynamic lock bits there are. 0 means 256.", "bytes_locked_per_bit", "Each lock bit locks 2^n bytes.", address)
}

/// A stretch of the memory set aside, not for NDEF data.
fn memory_control() -> T {
    let address = "Where the reserved bytes start, in bytes from the start of the memory.";
    control("MemoryControl", "How many bytes are set aside. 0 means 256.", "rfu", "Reserved.", address)
}

const TNF: &[(i128, &str)] = &[
    (0, "empty"),
    (1, "NFC Forum well-known type"),
    (2, "media type"),
    (3, "absolute URI"),
    (4, "NFC Forum external type"),
    (5, "unknown"),
    (6, "unchanged"),
    (7, "reserved"),
];

/// An NDEF message: records, up to the one marked as the message's end.
fn ndef_message() -> T {
    T::repeat(ndef_record(), Until::Cond(E::field("me")))
}

/// One NDEF record. Each length is cut to the bytes left, so a record that
/// says it is longer than its TLV still reads. A record whose header does not
/// fit in the bytes left reads those bytes as `cut_header`; the fields after
/// it then have no bytes, which is how each knows its length field is absent.
fn ndef_record() -> T {
    let cut = |e: E| e.at_most(E::Remaining);
    let well_known = |t: &[u8]| {
        E::field("tnf").equal_to(E::lit(1)).both(E::field("type_length").equal_to(E::lit(t.len() as i128))).both(E::bytes_eq(E::field("type"), t))
    };
    let kind = E::cond(well_known(b"U"), E::lit(1), E::cond(well_known(b"T"), E::lit(2), E::lit(0)));
    let payload = T::switch(kind, vec![(1, uri_record()), (2, text_record())], T::bytes(E::Remaining));
    let fits = |n: E| E::Remaining.greater_or_equal(n);
    // The bytes after the flags byte: the type length, the payload length
    // (1 byte in a short record, else 4) and the ID length when IL is set.
    let header = E::lit(1).add(E::cond(E::field("sr"), E::lit(1), E::lit(4))).add(E::field("il"));
    T::structure(
        "NdefRecord",
        vec![
            ("mb", bits(1)),
            ("me", bits(1)),
            ("cf", bits(1)),
            ("sr", bits(1)),
            ("il", bits(1)),
            ("tnf", T::enumeration("Tnf", bits(3), TNF)),
            ("cut_header", T::when(fits(header).negate().both(E::Remaining), T::bytes(E::Remaining))),
            ("type_length", T::when(E::Remaining, T::u8())),
            ("payload_length", T::when(E::Remaining, T::switch(E::field("sr"), vec![(1, T::u8())], T::u32(Big)))),
            ("id_length", T::when(E::field("il").both(E::Remaining), T::u8())),
            // Each of these is there only when the header was whole, which
            // is when there are bytes left: a cut header took them all.
            ("type", T::when(E::Remaining, T::utf8(cut(E::field("type_length"))))),
            ("id", T::when(E::field("il").both(E::Remaining), T::bytes(cut(E::field("id_length"))))),
            ("payload", T::when(E::Remaining, T::sized(cut(E::field("payload_length")), payload))),
        ],
    )
    .field_doc("mb", "Message begin: the first record of the message.")
    .field_doc("me", "Message end: the last record of the message.")
    .field_doc("cf", "Chunk flag: the payload continues in the next record.")
    .field_doc("sr", "Short record: the payload length is one byte, not four.")
    .field_doc("il", "ID length present: the record has an ID.")
    .field_doc("tnf", "Type name format: how to read the type.")
    .field_doc("cut_header", "The record header is cut short: these are the bytes left in the TLV.")
}

/// The prefixes a URI record's first byte stands for, from the NFC Forum URI
/// record type definition.
const URI_PREFIXES: &[(i128, &str)] = &[
    (0x00, "no prefix"),
    (0x01, "http://www."),
    (0x02, "https://www."),
    (0x03, "http://"),
    (0x04, "https://"),
    (0x05, "tel:"),
    (0x06, "mailto:"),
    (0x07, "ftp://anonymous:anonymous@"),
    (0x08, "ftp://ftp."),
    (0x09, "ftps://"),
    (0x0A, "sftp://"),
    (0x0B, "smb://"),
    (0x0C, "nfs://"),
    (0x0D, "ftp://"),
    (0x0E, "dav://"),
    (0x0F, "news:"),
    (0x10, "telnet://"),
    (0x11, "imap:"),
    (0x12, "rtsp://"),
    (0x13, "urn:"),
    (0x14, "pop:"),
    (0x15, "sip:"),
    (0x16, "sips:"),
    (0x17, "tftp:"),
    (0x18, "btspp://"),
    (0x19, "btl2cap://"),
    (0x1A, "btgoep://"),
    (0x1B, "tcpobex://"),
    (0x1C, "irdaobex://"),
    (0x1D, "file://"),
    (0x1E, "urn:epc:id:"),
    (0x1F, "urn:epc:tag:"),
    (0x20, "urn:epc:pat:"),
    (0x21, "urn:epc:raw:"),
    (0x22, "urn:epc:"),
    (0x23, "urn:nfc:"),
];

fn uri_record() -> T {
    T::structure("UriRecord", vec![("prefix", T::when(E::Remaining, T::enumeration_hex("UriPrefix", T::u8(), URI_PREFIXES))), ("uri", T::utf8(E::Remaining))])
        .field_doc("prefix", "Stands for the start of the URI, which is not written out.")
        .field_doc("uri", "The rest of the URI, after the prefix.")
}

fn text_record() -> T {
    T::structure(
        "TextRecord",
        vec![
            ("utf16", T::when(E::Remaining, bits(1))),
            ("rfu", T::when(E::Remaining, bits(1))),
            ("language_length", T::when(E::Remaining, bits(6))),
            ("language", T::when(E::Remaining, T::utf8(E::field("language_length").at_most(E::Remaining)))),
            ("text", T::when(E::Remaining, T::switch(E::field("utf16"), vec![(1, T::bytes(E::Remaining))], T::utf8(E::Remaining)))),
        ],
    )
    .field_doc("utf16", "1 when the text is UTF-16, 0 when it is UTF-8.")
    .field_doc("language", "IANA language code, such as en.")
}

/// The dynamic lock page, on the variants that have one, when the memory
/// reaches it.
fn dynamic_lock() -> T {
    let kind = |k: DynamicLock| k as i128;
    let which = per_variant(|v| kind(v.dynamic_lock), E::lit(kind(DynamicLock::None)));
    let ntag = |name: &str, lock_bits: [&[(u32, &str)]; 3]| {
        T::structure(
            name,
            vec![
                ("lock_0", T::flags("DynamicLock0", T::u8(), lock_bits[0])),
                ("lock_1", T::flags("DynamicLock1", T::u8(), lock_bits[1])),
                ("lock_2", T::flags("DynamicLock2", T::u8(), lock_bits[2])),
                ("rfui", hex_u8()),
            ],
        )
        .field_doc("lock_0", "Dynamic lock byte 0. Each lock bit makes a group of pages read-only for good.")
        .field_doc("lock_2", "Dynamic lock byte 2: block-locking bits. Each makes the lock bits for a group of pages read-only.")
        .field_doc("rfui", "Reserved. NTAG21x reads 0xBD here.")
    };
    let ntag212 = ntag(
        "Ntag212DynamicLock",
        [
            &[
                (0, "pages 16 and 17 read-only"),
                (1, "pages 18 and 19 read-only"),
                (2, "pages 20 and 21 read-only"),
                (3, "pages 22 and 23 read-only"),
                (4, "pages 24 and 25 read-only"),
                (5, "pages 26 and 27 read-only"),
                (6, "pages 28 and 29 read-only"),
                (7, "pages 30 and 31 read-only"),
            ],
            &[(0, "pages 32 and 33 read-only"), (1, "pages 34 and 35 read-only")],
            &[
                (0, "lock bits for pages 16 to 19 read-only"),
                (1, "lock bits for pages 20 to 23 read-only"),
                (2, "lock bits for pages 24 to 27 read-only"),
                (3, "lock bits for pages 28 to 31 read-only"),
                (4, "lock bits for pages 32 to 35 read-only"),
            ],
        ],
    );
    let ntag213 = ntag(
        "Ntag213DynamicLock",
        [
            &[
                (0, "pages 16 and 17 read-only"),
                (1, "pages 18 and 19 read-only"),
                (2, "pages 20 and 21 read-only"),
                (3, "pages 22 and 23 read-only"),
                (4, "pages 24 and 25 read-only"),
                (5, "pages 26 and 27 read-only"),
                (6, "pages 28 and 29 read-only"),
                (7, "pages 30 and 31 read-only"),
            ],
            &[(0, "pages 32 and 33 read-only"), (1, "pages 34 and 35 read-only"), (2, "pages 36 and 37 read-only"), (3, "pages 38 and 39 read-only")],
            &[
                (0, "lock bits for pages 16 to 19 read-only"),
                (1, "lock bits for pages 20 to 23 read-only"),
                (2, "lock bits for pages 24 to 27 read-only"),
                (3, "lock bits for pages 28 to 31 read-only"),
                (4, "lock bits for pages 32 to 35 read-only"),
                (5, "lock bits for pages 36 to 39 read-only"),
            ],
        ],
    );
    let ntag215 = ntag(
        "Ntag215DynamicLock",
        [
            &[
                (0, "pages 16 to 31 read-only"),
                (1, "pages 32 to 47 read-only"),
                (2, "pages 48 to 63 read-only"),
                (3, "pages 64 to 79 read-only"),
                (4, "pages 80 to 95 read-only"),
                (5, "pages 96 to 111 read-only"),
                (6, "pages 112 to 127 read-only"),
                (7, "pages 128 and 129 read-only"),
            ],
            &[],
            &[
                (0, "lock bits for pages 16 to 47 read-only"),
                (1, "lock bits for pages 48 to 79 read-only"),
                (2, "lock bits for pages 80 to 111 read-only"),
                (3, "lock bits for pages 112 to 129 read-only"),
            ],
        ],
    );
    let ntag216 = ntag(
        "Ntag216DynamicLock",
        [
            &[
                (0, "pages 16 to 31 read-only"),
                (1, "pages 32 to 47 read-only"),
                (2, "pages 48 to 63 read-only"),
                (3, "pages 64 to 79 read-only"),
                (4, "pages 80 to 95 read-only"),
                (5, "pages 96 to 111 read-only"),
                (6, "pages 112 to 127 read-only"),
                (7, "pages 128 to 143 read-only"),
            ],
            &[
                (0, "pages 144 to 159 read-only"),
                (1, "pages 160 to 175 read-only"),
                (2, "pages 176 to 191 read-only"),
                (3, "pages 192 to 207 read-only"),
                (4, "pages 208 to 223 read-only"),
                (5, "pages 224 and 225 read-only"),
            ],
            &[
                (0, "lock bits for pages 16 to 47 read-only"),
                (1, "lock bits for pages 48 to 79 read-only"),
                (2, "lock bits for pages 80 to 111 read-only"),
                (3, "lock bits for pages 112 to 143 read-only"),
                (4, "lock bits for pages 144 to 175 read-only"),
                (5, "lock bits for pages 176 to 207 read-only"),
                (6, "lock bits for pages 208 to 225 read-only"),
            ],
        ],
    );
    let bytes = T::structure("DynamicLock", vec![("lock_bytes", T::bytes(E::lit(3))), ("rfui", hex_u8())])
        .field_doc("lock_bytes", "Lock bytes 2 to 4. Each lock bit makes a group of pages read-only for good.");
    let ulc = T::structure("UltralightCLock", vec![("lock_2", hex_u8()), ("lock_3", hex_u8()), ("unused", T::bytes(E::lit(2)))])
        .field_doc("lock_2", "Lock byte 2. Its bits make groups of pages from 0x10 on read-only.")
        .field_doc("lock_3", "Lock byte 3. Its bits make groups of pages from 0x10 on read-only.");
    let cases = vec![
        (kind(DynamicLock::Bytes), bytes),
        (kind(DynamicLock::Ntag212), ntag212),
        (kind(DynamicLock::Ntag213), ntag213),
        (kind(DynamicLock::Ntag215), ntag215),
        (kind(DynamicLock::Ntag216), ntag216),
        (kind(DynamicLock::UltralightC), ulc),
    ];
    let present = which.clone().not_equal(E::lit(kind(DynamicLock::None))).both(E::Remaining.greater_or_equal(E::lit(4)));
    T::when(present, T::switch(which, cases, T::bytes(E::lit(4))))
}

/// The pages after user memory and the dynamic lock page: each there only
/// on the variants that have it, when the memory reaches it.
fn config() -> Vec<(&'static str, T)> {
    let kind = |k: Config| k as i128;
    let which = per_variant(|v| kind(v.config), E::lit(kind(Config::None)));
    let on = |kinds: &[Config], bytes: i128, t: T| {
        let any = kinds.iter().fold(E::lit(0), |acc, &k| acc.either(which.clone().equal_to(E::lit(kind(k)))));
        T::when(any.both(E::Remaining.greater_or_equal(E::lit(bytes))), t)
    };
    let pwd = [Config::Ntag, Config::Ntag210, Config::Ev1];
    let per_config = |ntag: T, ntag210: T, ev1: T| T::switch(which.clone(), vec![(kind(Config::Ntag), ntag), (kind(Config::Ntag210), ntag210)], ev1);
    let ulc = [Config::UltralightC];
    vec![
        ("cfg0", on(&pwd, 4, per_config(ntag_cfg0(), ntag210_cfg0(), ev1_cfg0()))),
        ("cfg1", on(&pwd, 4, per_config(ntag_cfg1(), ntag210_cfg1(), ev1_cfg1()))),
        ("pwd", on(&pwd, 4, T::bytes(E::lit(4)))),
        ("pack", on(&pwd, 4, pack())),
        ("counter", on(&ulc, 4, ulc_counter())),
        ("auth0", on(&ulc, 4, ulc_auth0())),
        ("auth1", on(&ulc, 4, ulc_auth1())),
        ("key", on(&ulc, 16, T::bytes(E::lit(16)))),
    ]
}

fn auth0_doc() -> &'static str {
    "First page that needs the password. A page past the last one turns password protection off."
}

fn prot() -> T {
    T::enumeration("Prot", bits(1), &[(0, "writing needs the password"), (1, "reading and writing need the password")])
}

fn ntag_cfg0() -> T {
    let mirror = T::structure(
        "Mirror",
        vec![
            ("mirror_conf", T::enumeration("MirrorConf", bits(2), &[(0, "no mirror"), (1, "UID"), (2, "NFC counter"), (3, "UID and NFC counter")])),
            ("mirror_byte", bits(2)),
            ("rfui_3", bits(1)),
            ("strg_mod_en", bits(1)),
            ("rfui_1_0", bits(2)),
        ],
    )
    .field_doc("mirror_conf", "What the tag shows as ASCII text in user memory when it is read: its UID, its NFC counter, or both.")
    .field_doc("mirror_byte", "Byte within mirror_page where the mirror starts.")
    .field_doc("strg_mod_en", "1: strong modulation.");
    T::structure("NtagCfg0", vec![("mirror", mirror), ("rfui", hex_u8()), ("mirror_page", hex_u8()), ("auth0", hex_u8())])
        .field_doc("mirror_page", "Page where the mirror starts. 0x00 to 0x03 turn the mirror off.")
        .field_doc("auth0", auth0_doc())
}

/// NTAG210 and NTAG212 mirror only the UID, and turn the mirror on with
/// MIRROR_PAGE alone.
fn ntag210_cfg0() -> T {
    let mirror = T::structure("Ntag210Mirror", vec![("rfui_7_6", bits(2)), ("mirror_byte", bits(2)), ("rfui_3_0", bits(4))])
        .field_doc("mirror_byte", "Byte within mirror_page where the UID mirror starts.");
    T::structure("Ntag210Cfg0", vec![("mirror", mirror), ("rfui", hex_u8()), ("mirror_page", hex_u8()), ("auth0", hex_u8())])
        .field_doc("mirror_page", "Page where the UID mirror starts: the tag shows its UID there as ASCII text when it is read. 0x00 to 0x03 turn the mirror off.")
        .field_doc("auth0", auth0_doc())
}

fn ntag210_cfg1() -> T {
    let access = T::structure("Ntag210Access", vec![("prot", prot()), ("cfglck", bits(1)), ("rfui", bits(3)), ("authlim", bits(3))])
        .field_doc("cfglck", "1: CFG0 and CFG1 can no longer be written.")
        .field_doc("authlim", authlim_doc());
    T::structure("Ntag210Cfg1", vec![("access", access), ("rfui", T::bytes(E::lit(3)))])
}

fn authlim_doc() -> &'static str {
    "How many wrong passwords the tag allows. After that many, the password-protected pages cannot be reached again. 0 means no limit."
}

fn ntag_cfg1() -> T {
    let access = T::structure(
        "NtagAccess",
        vec![("prot", prot()), ("cfglck", bits(1)), ("rfui", bits(1)), ("nfc_cnt_en", bits(1)), ("nfc_cnt_pwd_prot", bits(1)), ("authlim", bits(3))],
    )
    .field_doc("cfglck", "1: CFG0 and CFG1 can no longer be written.")
    .field_doc("nfc_cnt_en", "1: the NFC counter counts each read.")
    .field_doc("nfc_cnt_pwd_prot", "1: reading the NFC counter needs the password.")
    .field_doc("authlim", authlim_doc());
    T::structure("NtagCfg1", vec![("access", access), ("rfui", T::bytes(E::lit(3)))])
}

fn ev1_cfg0() -> T {
    T::structure("Ev1Cfg0", vec![("mod", T::flags("Mod", T::u8(), &[(2, "strong modulation")])), ("rfui", T::bytes(E::lit(2))), ("auth0", hex_u8())])
        .field_doc("auth0", auth0_doc())
}

fn ev1_cfg1() -> T {
    let access = T::structure("Ev1Access", vec![("prot", prot()), ("cfglck", bits(1)), ("rfui", bits(3)), ("authlim", bits(3))])
        .field_doc("cfglck", "1: CFG0 and CFG1 can no longer be written.")
        .field_doc("authlim", authlim_doc());
    T::structure("Ev1Cfg1", vec![("access", access), ("vctid", hex_u8()), ("rfui", T::bytes(E::lit(2)))])
        .field_doc("vctid", "Virtual card type identifier: the tag's answer to VCSL.")
}

fn pack() -> T {
    T::structure("PackPage", vec![("pack", T::bytes(E::lit(2))), ("rfui", T::bytes(E::lit(2)))])
        .field_doc("pack", "Password acknowledge: what the tag answers a right password with.")
}

fn ulc_counter() -> T {
    T::structure("UltralightCCounter", vec![("value", T::u16(Little)), ("unused", T::bytes(E::lit(2)))])
        .field_doc("value", "16-bit one-way counter: it can only go up.")
}

fn ulc_auth0() -> T {
    T::structure("UltralightCAuth0", vec![("auth0", hex_u8()), ("unused", T::bytes(E::lit(3)))])
        .field_doc("auth0", "First page that needs authentication. 0x30 turns authentication off.")
}

fn ulc_auth1() -> T {
    let auth1 = T::enumeration("Auth1", bits(1), &[(0, "reading and writing need authentication"), (1, "writing needs authentication")]);
    T::structure("UltralightCAuth1", vec![("unused_bits", bits(7)), ("auth1", auth1), ("unused", T::bytes(E::lit(3)))])
}

const VENDORS: &[(i128, &str)] = &[(0x04, "NXP")];
const PRODUCT_TYPES: &[(i128, &str)] = &[(0x03, "MIFARE Ultralight"), (0x04, "NTAG")];
const STORAGE_SIZES: &[(i128, &str)] = &[(0x0B, "48 bytes"), (0x0E, "128 bytes"), (0x0F, "144 bytes"), (0x11, "504 bytes"), (0x13, "888 bytes")];

/// The GET_VERSION answer, as `Card.Version` holds it. All zeroes when the
/// tag did not answer.
fn version_reading() -> T {
    let version = T::structure(
        "Version",
        vec![
            ("header", hex_u8()),
            ("vendor", T::enumeration_hex("Vendor", T::u8(), VENDORS)),
            ("product_type", T::enumeration_hex("ProductType", T::u8(), PRODUCT_TYPES)),
            ("product_subtype", T::enumeration_hex("ProductSubtype", T::u8(), &[(0x01, "17 pF"), (0x02, "50 pF")])),
            ("major_version", hex_u8()),
            ("minor_version", hex_u8()),
            ("storage_size", T::enumeration_hex("StorageSize", T::u8(), STORAGE_SIZES)),
            ("protocol", T::enumeration_hex("Protocol", T::u8(), &[(0x03, "ISO/IEC 14443-3")])),
        ],
    )
    .field_doc("product_subtype", "The tag's input capacitance.")
    .field_doc("storage_size", "User memory size. Bits 7 to 1 are n: the size is 2^n bytes, or between 2^n and 2^(n+1) bytes when bit 0 is set.");
    let none = T::structure("NoVersion", vec![("zeroes", T::bytes(E::lit(8)))])
        .field_doc("zeroes", "All zeroes: the tag did not answer GET_VERSION. MIFARE Ultralight and Ultralight C do not.");
    T::switch(E::peek(64, Big).equal_to(E::lit(0)), vec![(1, none)], version)
}

const TEARING_DOC: &str = "0xBD when the last change to the counter finished.";

/// A one-way counter as READ_CNT answers it: 3 bytes, low byte first.
fn counter_reading() -> JsonSchema {
    hex_sized("counter", 3, T::UInt { bits: 24, endian: Little }, "A counter should be 3 bytes (6 hex digits)")
}

fn tearing_reading() -> JsonSchema {
    hex_sized("tearing flag", 1, hex_u8(), "A tearing flag should be 1 byte (2 hex digits)")
}

/// The `Card` members that are not in the memory, read from the JSON: what
/// GET_VERSION said, when the tag answered, and the counters and their
/// tearing flags.
fn card() -> T {
    let from = |member: &str| E::within(&["json", "Card", member]);
    let answered = E::bytes_eq(from("Version"), &[0; 8]).negate();
    let version = T::structure(
        "CardVersion",
        vec![
            ("vendor", T::enumeration_hex("Vendor", T::computed(version_member("vendor")), VENDORS)),
            ("product_type", T::enumeration_hex("ProductType", T::computed(version_member("product_type")), PRODUCT_TYPES)),
            ("storage_size", T::enumeration_hex("StorageSize", T::computed(version_member("storage_size")), STORAGE_SIZES)),
        ],
    );
    let counter = |n: &str| T::computed(from(n));
    let tearing = |n: &str| T::enumeration_hex("Tearing", T::computed(from(n)), &[]);
    T::structure(
        "Card",
        vec![
            ("version", T::when(answered, version)),
            ("counter_0", counter("Counter0")),
            ("tearing_0", tearing("Tearing0")),
            ("counter_1", counter("Counter1")),
            ("tearing_1", tearing("Tearing1")),
            ("counter_2", counter("Counter2")),
            ("tearing_2", tearing("Tearing2")),
        ],
    )
    .doc("From the JSON file. These values are not stored in the tag's memory.")
    .field_doc("version", "The tag's answer to GET_VERSION, from Card.Version.")
    .field_doc("counter_2", "On NTAG21x, the NFC counter.")
    .field_doc("tearing_0", TEARING_DOC)
    .field_doc("tearing_1", TEARING_DOC)
    .field_doc("tearing_2", TEARING_DOC)
}
