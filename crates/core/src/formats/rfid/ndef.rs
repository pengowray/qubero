//! NDEF messages read from any tag: FileType `ndef`. The memory is the
//! message, not the tag's memory.
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::{Endian::Big, Expr as E, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::Ndef)
}

pub(super) fn memory_template(name: &str) -> Template {
    proxmark::stub_memory_template(name, Family::Ndef)
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

const TLV_TYPES: &[(i128, &str)] =
    &[(0x00, "NULL"), (0x01, "Lock Control"), (0x02, "Memory Control"), (0x03, "NDEF Message"), (0xFD, "Proprietary"), (0xFE, "Terminator")];

/// One TLV. NULL and Terminator are one byte with no length; a run of NULL
/// bytes, which is padding, is read as one. The length is one byte, or 0xFF
/// and then two bytes, high byte first. A value longer than the bytes left is
/// cut to them, so a TLV of a type this does not know, or bytes that are not
/// TLVs at all, still read.
pub(super) fn tlv() -> T {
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
pub(super) fn ndef_message() -> T {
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
