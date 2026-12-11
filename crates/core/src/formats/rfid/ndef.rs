//! NDEF messages, and the TLV blocks tags keep them in, shared by every
//! family whose memory holds them. Also FileType `ndef`.
//!
//! An NDEF message is a list of records, each with a type and a payload. URI,
//! text, Smart Poster and Android application records are read as what they
//! say, and any other payload is bytes. Most tags wrap the message in TLV
//! blocks: a type byte, a length of one byte or three, and a value.
//!
//! # FileType `ndef`
//!
//! The Proxmark3 client writes one when it reads the NDEF data of a tag, in
//! 16-byte blocks, the last of which may be short. What the blocks hold
//! depends on the tag. From a Type 4 tag (`hf 14a`, `hf 14b`, `hf st25ta`) it
//! is the message. From MIFARE Classic, Plus and Ultralight (`hf mf`, `hf
//! mfp`, `hf mfu`) it is the tag's TLV blocks up to the terminator, with the
//! message inside one of them. [`memory`] reads both, and tells them apart by
//! the first byte.
//!
//! # Sources
//!
//! - What a FileType `ndef` dump holds: the Proxmark3 client's behaviour, read
//!   for the facts only.
//! - TLV blocks on Type 2 tags: the Type 2 names in `tags_defs.h` of Android's
//!   libnfc-nci list all six types. The memory contents at delivery in NXP's
//!   NTAG213/215/216 data sheet have a Lock Control TLV.
//! - TLV blocks on MIFARE Classic: NXP AN1305 rev. 1.3, section 2.2, lists NDEF
//!   Message, Proprietary, NULL and Terminator TLVs.
//! - TLV blocks on Type 5 tags: the same four types, from the
//!   `I93_ICODE_TLV_TYPE` names in `tags_defs.h`. ST AN4911 and AN5091 have
//!   the NDEF Message and Terminator TLVs. The NFC Forum Type 5 Tag
//!   specification itself was not read.
//! - Smart Poster: NFC Forum Smart Poster RTD 1.0, section 3.
//! - Android application record, the record header's flags, the URI prefixes
//!   and the UTF-8 text record: checked against `NdefRecord.java` in Android
//!   13. The NFC Forum's NDEF, URI RTD and Text RTD specifications themselves
//!   were not read, so the text record's UTF-16 bit is from memory.

use super::proxmark;
use crate::template::{Endian::Big, Expr as E, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    proxmark::template(name, proxmark::generic_schema(), proxmark::joined_blocks(16, memory()))
}

pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory())
}

/// The memory of an `ndef` dump: a message, or TLV blocks holding one.
///
/// The first byte of a message is its first record's flags, which have the
/// message-begin bit (0x80) set, so it is never a TLV type below 0x80. The two
/// TLV types above that, 0xFD and 0xFE, would be flags with both the message-end
/// bit and the chunk bit set, which no record may have.
///
/// Each field asks for itself which of the two it is, so that a dump whose
/// block 0 is missing has fields that fail one at a time.
fn memory() -> T {
    let first = E::PeekIn { at: Box::new(E::lit(0)), bits: 8, endian: Big };
    let is_type = TYPE_2_TLVS.iter().fold(E::lit(0), |any, &(t, _)| any.either(first.clone().equal_to(E::lit(t))));
    let in_tlvs = || E::cond(E::SpaceSize, is_type.clone(), E::lit(0));
    let memory = T::structure(
        "NdefMemory",
        vec![
            ("tlvs", T::when(in_tlvs(), tlvs(Tlvs::Type2))),
            ("message", T::when(in_tlvs().negate().both(E::Remaining), ndef_message())),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_doc("tlvs", "TLV blocks, as a MIFARE Classic, MIFARE Plus, Ultralight or NTAG tag stores them. The NDEF message is the value of the NDEF Message TLV.")
    .field_doc("message", "The NDEF message: a list of records.")
    .field_doc("rest", "Bytes after the Terminator TLV, or after the NDEF message when there are no TLV blocks.");
    T::sized(E::Remaining, memory)
}

/// Which TLV types a tag may hold.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tlvs {
    /// Type 2 tags (Ultralight and NTAG): the Lock Control and Memory Control
    /// TLVs too.
    Type2,
    /// MIFARE Classic and Type 5 tags: NULL, NDEF Message, Proprietary and
    /// Terminator.
    Plain,
}

const TYPE_2_TLVS: &[(i128, &str)] =
    &[(0x00, "NULL"), (0x01, "Lock Control"), (0x02, "Memory Control"), (0x03, "NDEF Message"), (0xFD, "Proprietary"), (0xFE, "Terminator")];
const PLAIN_TLVS: &[(i128, &str)] = &[(0x00, "NULL"), (0x03, "NDEF Message"), (0xFD, "Proprietary"), (0xFE, "Terminator")];

pub(super) const TLVS_DOC: &str = "TLV blocks: each is a type byte, a length and a value. NFC readers stop at the Terminator TLV.";
pub(super) const AFTER_TERMINATOR_DOC: &str = "Bytes after the Terminator TLV. NFC readers stop at the terminator and ignore them.";

/// TLVs up to the Terminator TLV, or to the end of the bytes when there is
/// none.
pub(super) fn tlvs(kind: Tlvs) -> T {
    T::repeat(tlv(kind), Until::Cond(E::field("type").equal_to(E::lit(0xFE))))
}

/// A tag's whole NDEF data area: its TLVs, then the bytes after the
/// Terminator TLV. It runs to the end of the bytes it is given.
pub(super) fn tlv_area(name: &str, kind: Tlvs) -> T {
    T::structure(name, vec![("tlvs", T::when(E::Remaining, tlvs(kind))), ("after_terminator", T::when(E::Remaining, T::bytes(E::Remaining)))])
        .field_doc("tlvs", TLVS_DOC)
        .field_doc("after_terminator", AFTER_TERMINATOR_DOC)
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

/// One TLV. NULL and Terminator are one byte with no length; a run of NULL
/// bytes, which is padding, is read as one. The length is one byte, or 0xFF
/// and then two bytes, high byte first. A value longer than the bytes left is
/// cut to them, so a TLV of a type this does not know, or bytes that are not
/// TLVs at all, still read.
fn tlv(kind: Tlvs) -> T {
    let ty = E::field("type");
    let has_length = ty.clone().not_equal(E::lit(0x00)).both(ty.clone().not_equal(E::lit(0xFE))).both(E::Remaining);
    let is_long = || E::field("length").equal_to(E::lit(0xFF));
    let len = E::cond(is_long(), E::field("long_length"), E::field("length")).at_most(E::Remaining);
    let three = |t: T| T::switch(E::Remaining.equal_to(E::lit(3)), vec![(1, t)], T::bytes(E::Remaining));
    let mut values = vec![(0x03, ndef_message())];
    let mut types = PLAIN_TLVS;
    if kind == Tlvs::Type2 {
        values.extend([(0x01, three(lock_control())), (0x02, three(memory_control()))]);
        types = TYPE_2_TLVS;
    }
    let value = T::switch(ty.clone(), values, T::bytes(E::Remaining));
    let long = has_length.clone().both(is_long());
    T::structure(
        "Tlv",
        vec![
            ("type", T::enumeration_hex("TlvType", T::u8(), types)),
            ("padding", T::when(ty.clone().equal_to(E::lit(0)).both(E::run(&[0])), T::bytes(E::run(&[0])))),
            ("length", T::when(has_length.clone(), T::u8())),
            // When there is one, it takes the last byte, and the fields after
            // it are absent for having no bytes left.
            ("cut_length", T::when(long.clone().both(E::Remaining.equal_to(E::lit(1))), T::bytes(E::lit(1)))),
            ("long_length", T::when(long, T::u16(Big))),
            ("value", T::when(has_length, T::sized(len, value))),
        ],
    )
    .machinery(&["padding"])
    .payload(&["type"])
    .field_doc("padding", "More NULL TLVs: padding, one byte each.")
    .field_doc("cut_length", "The first byte of a 2-byte length. A length byte of 0xFF means that a 2-byte length follows, but the data ends before its second byte.")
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
    message(false)
}

/// A message, or the message inside a Smart Poster. The record types that
/// mean something only in a Smart Poster are read only there, and a Smart
/// Poster in a Smart Poster stays bytes, which ends the recursion here.
fn message(in_poster: bool) -> T {
    T::repeat(ndef_record(in_poster), Until::Cond(E::field("me")))
}

/// One NDEF record. Each length is cut to the bytes left, so a record that
/// says it is longer than its TLV still reads. A record whose header does not
/// fit in the bytes left reads those bytes as `cut_header`; the fields after
/// it then have no bytes, which is how each knows its length field is absent.
fn ndef_record(in_poster: bool) -> T {
    let cut = |e: E| e.at_most(E::Remaining);
    let typed = |tnf: i128, t: &str| {
        let lengths = E::field("tnf").equal_to(E::lit(tnf)).both(E::field("type_length").equal_to(E::lit(t.len() as i128)));
        lengths.both(E::bytes_eq(E::field("type"), t.as_bytes()))
    };
    // The payloads read as what they say: the type name format, the type and
    // what the payload is.
    let mut known = vec![(1, "U", uri_record()), (1, "T", text_record()), (4, "android.com:pkg", application_record())];
    if in_poster {
        known.extend([(1, "act", action_record()), (1, "s", size_record()), (1, "t", media_type_record())]);
    } else {
        known.push((1, "Sp", message(true)));
    }
    let kind = known.iter().enumerate().rev().fold(E::lit(0), |rest, (i, &(tnf, t, _))| E::cond(typed(tnf, t), E::lit(i as i128 + 1), rest));
    let payloads = known.into_iter().enumerate().map(|(i, (_, _, ty))| (i as i128 + 1, ty)).collect();
    let payload = T::switch(kind, payloads, T::bytes(E::Remaining));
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
    .machinery(&["mb", "me", "cf", "sr", "il"])
    .payload(&["type"])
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
    .machinery(&["rfu"])
    .field_doc("utf16", "1 when the text is UTF-16, 0 when it is UTF-8.")
    .field_doc("language", "IANA language code, such as en.")
}

/// An Android application record: the app Android opens the tag with.
fn application_record() -> T {
    T::structure("ApplicationRecord", vec![("package", T::utf8(E::Remaining))])
        .field_doc("package", "Package name of the Android app to start when the tag is scanned. If the app is not installed, Android opens the app's page in the app store.")
}

/// The bytes of a payload that is longer or shorter than its record type
/// says, absent when there are none.
fn rest() -> (&'static str, T) {
    ("rest", T::when(E::Remaining, T::bytes(E::Remaining)))
}

/// A Smart Poster's action record: what a reader is asked to do with the URI.
fn action_record() -> T {
    let actions = &[(0, "open"), (1, "save for later"), (2, "open for editing")];
    let action = T::enumeration("SmartPosterAction", T::u8(), actions)
        .enum_doc(0, "Open the link, make the call or send the message, depending on the URI.")
        .enum_doc(1, "Bookmark the link, or save the phone number or message.")
        .enum_doc(2, "Open the link, phone number or message in an editor.");
    T::structure("ActionRecord", vec![("action", T::when(E::Remaining, action)), rest()])
        .field_doc("action", "What the phone that scans the tag should do with the URI.")
        .field_doc("rest", "Bytes after the action. The payload of an action record should be 1 byte long.")
}

/// A Smart Poster's size record: how large the thing its URI names is.
fn size_record() -> T {
    T::structure("SizeRecord", vec![("size", T::when(E::Remaining.greater_or_equal(E::lit(4)), T::u32(Big))), rest()])
        .field_doc("size", "Size in bytes of the file the URI links to.")
        .field_doc("rest", "Bytes that were not read as the size. The payload of a size record should be 4 bytes long.")
}

/// A Smart Poster's type record: the media type of what its URI names.
fn media_type_record() -> T {
    T::structure("TypeRecord", vec![("media_type", T::utf8(E::Remaining))])
        .field_doc("media_type", "Media type of the file the URI links to, such as image/png.")
}
