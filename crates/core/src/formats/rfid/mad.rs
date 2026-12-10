//! The MIFARE Application Directory (MAD) of a MIFARE Classic card, and the
//! NDEF data in the sectors it names.
//!
//! A MAD says which application each sector belongs to. Version 1 is blocks 1
//! and 2 of sector 0, with a 2-byte application identifier (AID) for each of
//! sectors 1 to 15. Version 2 adds the first three blocks of sector 16, with
//! AIDs for sectors 17 to 39. The general purpose byte (GPB) in sector 0's
//! trailer says whether the card has a MAD and which version. The facts are
//! from NXP AN10787 rev. 7.5: sections 2 and 3, and Table 16 for the function
//! cluster codes.
//!
//! NXP AN1305 rev. 1.3 describes NDEF on these cards. Its sectors have AID
//! 0xE103, and its TLV blocks run through the data blocks of those sectors in
//! order, from one sector to the next: the trailers hold no NDEF data, and a
//! TLV block may start in sector 15 and end in sector 17, past the directory in
//! sector 16. [`ndef`] joins those data blocks and reads the TLV blocks.
//!
//! The directory starts with a CRC-8 (polynomial 0x1D, initial value 0xC7) of
//! the bytes after it. No [`Checksum`](crate::checksum::Checksum) computes
//! that one, so it is shown and not checked.

use super::ndef::{self, Tlvs};
use crate::template::{Endian::Big, Endian::Little, Expr as E, Step, Template, Ty as T};

/// The name a template's type table has an AID's type under. A directory has
/// up to 38 AIDs, and naming the type keeps its long list of clusters in the
/// template once.
const AID_TYPE: &str = "MadAid";

/// `template` with the type that [`fields`] refers to by name. Every template
/// that reads a MIFARE Classic memory needs it.
pub(super) fn with_types(template: Template) -> Template {
    template.with_type(AID_TYPE, aid())
}

/// Where the two parts of the directory start: block 1, and sector 16.
const PART_1: i128 = 16;
const PART_2: i128 = 1024;

/// The AID of a sector that holds NDEF data.
const NDEF_AID: i128 = 0xE103;

/// `bits` bits at byte `at` of the memory.
fn peek(at: E, bits: u32, endian: crate::template::Endian) -> E {
    E::PeekIn { at: Box::new(at.mul(E::lit(8))), bits, endian }
}

fn byte(n: i128) -> E {
    peek(E::lit(n), 8, Big)
}

/// Whether sector 0's general purpose byte (byte 9 of block 3) says there is
/// a MAD of this version: bit 7 set, the version in bits 1 and 0, and the
/// reserved bits 5 to 2 clear. Bit 6, set on a card with more than one
/// application, may be either.
fn gpb_says(version: i128) -> E {
    let gpb = byte(3 * 16 + 9);
    gpb.clone().equal_to(E::lit(0x80 | version)).either(gpb.equal_to(E::lit(0xC0 | version)))
}

/// Whether the `blocks` blocks from byte `start` look like a directory: the
/// info byte names a sector there can be, and the blocks are not all zeroes,
/// whose CRC would be wrong. Blocks of 0xFF, as on erased memory, fail on the
/// info byte.
fn looks_written(start: i128, blocks: i128) -> E {
    let info = byte(start + 1);
    let info_ok = info.clone().less_than(E::lit(0x28)).both(info.not_equal(E::lit(0x10)));
    let half = |i: i128| peek(E::lit(start + i * 8), 64, Big).not_equal(E::lit(0));
    info_ok.both((1..blocks * 2).fold(half(0), |any, i| any.either(half(i))))
}

/// Whether the memory has a MAD: the general purpose byte says so, and
/// blocks 1 and 2 look like one.
fn has_mad() -> E {
    E::SpaceSize.greater_or_equal(E::lit(64)).both(gpb_says(1).either(gpb_says(2))).both(looks_written(PART_1, 2))
}

/// Whether the memory has the second part of a version 2 MAD: the whole of
/// sector 16, with a directory in it.
fn has_part_2() -> E {
    E::SpaceSize.greater_or_equal(E::lit(PART_2 + 64)).both(gpb_says(2)).both(looks_written(PART_2, 3))
}

/// Where the AID of sector `sector` is, in bytes. Each part has the AIDs at
/// twice the sector's number past its start, after the CRC and info byte that
/// take the place of an AID for the sector the directory is in.
fn aid_at(sector: i128) -> i128 {
    if sector < 16 { PART_1 + sector * 2 } else { PART_2 + (sector - 16) * 2 }
}

/// The directory's fields and the NDEF data, for the end of the memory's
/// structure, after `sectors`. Each takes no room there, since the sectors
/// have already read the same bytes, and none of them is there on a card
/// without a MAD.
pub(super) fn fields() -> Vec<(&'static str, T)> {
    vec![
        ("mad", T::when(has_mad(), T::at_space(E::lit(PART_1), directory("Mad", 1..=15)))),
        ("mad_sector_16", T::when(has_mad().both(has_part_2()), T::at_space(E::lit(PART_2), directory("MadSector16", 17..=39)))),
        ("ndef", T::when(has_mad().both(any_ndef_sector()), ndef())),
    ]
}

pub(super) const MAD_DOC: &str = "MIFARE Application Directory (MAD): which application each of sectors 1 to 15 belongs to. The MAD is stored in blocks 1 and 2 of sector 0.";
pub(super) const MAD_SECTOR_16_DOC: &str = "Second part of the MIFARE Application Directory (MAD), used in MAD version 2: which application each of sectors 17 to 39 belongs to. It is stored in the first three blocks of sector 16.";
pub(super) const NDEF_DOC: &str = "The NDEF data: the data blocks of every sector that the MAD lists as NDEF, joined in order without the sector trailers.";

/// Whether the directory names any NDEF sector. Every AID is read, with no
/// stopping at the first match, so that a directory with a block missing
/// makes the `ndef` field fail: [`ndef`] joins the whole of a sector whose
/// AID it cannot read.
fn any_ndef_sector() -> E {
    let named = |sectors: std::ops::RangeInclusive<i128>| sectors.fold(E::lit(0), |n, s| n.add(peek(E::lit(aid_at(s)), 16, Little).equal_to(E::lit(NDEF_AID))));
    named(1..=15).add(E::cond(has_part_2(), named(17..=39), E::lit(0)))
}

/// The data blocks of the NDEF sectors, joined and read as TLV blocks.
///
/// The walk goes to the data blocks of every sector and takes none of the
/// bytes of a sector that is not an NDEF one. How many to take is worked out
/// in the sector, where `Idx` is the sector's number.
fn ndef() -> T {
    let sector = E::idx;
    let part_1 = peek(sector().mul(E::lit(2)).add(E::lit(PART_1)), 16, Little);
    let part_2 = peek(sector().sub(E::lit(16)).mul(E::lit(2)).add(E::lit(PART_2)), 16, Little);
    let directory = sector().equal_to(E::lit(0)).either(sector().equal_to(E::lit(16)));
    let aid = E::cond(directory, E::lit(0), E::cond(sector().less_than(E::lit(16)), part_1, E::cond(has_part_2(), part_2, E::lit(0))));
    let bytes = E::cond(aid.equal_to(E::lit(NDEF_AID)), E::size_of("data"), E::lit(0));
    T::stitched(vec![Step::field("sectors"), Step::each(), Step::field("data")], Some(bytes), None, ndef::tlv_area("NdefData", Tlvs::Plain))
}

/// One part of the directory: the CRC, the info byte, and the AID of each of
/// `sectors`.
fn directory(name: &str, sectors: std::ops::RangeInclusive<i128>) -> T {
    let names: Vec<String> = sectors.map(|s| format!("sector_{s}")).collect();
    let mut fields = vec![("crc", T::hex_number(T::u8())), ("rfu", T::UInt { bits: 2, endian: Big }), ("publisher_sector", T::UInt { bits: 6, endian: Big })];
    fields.extend(names.iter().map(|n| (n.as_str(), T::Named(AID_TYPE.into()))));
    T::structure(name, fields)
        .machinery(&["crc", "rfu"])
        .field_doc("crc", "CRC-8 of the MAD bytes after this one. Qubero does not check this CRC.")
        .field_doc("rfu", "Reserved for future use.")
        .field_doc("publisher_sector", "Number of the sector that belongs to the card publisher, who issued the card and maintains the MAD. 0 means the publisher has no sector on the card.")
}

/// The AIDs with a meaning of their own: the administration codes, and NDEF.
const AIDS: &[(i128, &str)] = &[
    (0x0000, "free"),
    (0x0001, "defective"),
    (0x0002, "reserved"),
    (0x0003, "additional directory information"),
    (0x0004, "card holder information"),
    (0x0005, "sector not on this card"),
    (NDEF_AID, "NFC Forum NDEF"),
];

/// A sector's AID, low byte first. One this knows is named. NXP registers the
/// others and publishes no list in AN10787, so they show the AID and the kind
/// of application that its high byte, the function cluster, stands for.
fn aid() -> T {
    let known = T::enumeration_hex("Aid", T::u16(Little), AIDS)
        .enum_doc(0x0001, "The sector can't be used: for example, its keys are destroyed or unknown.")
        .enum_doc(0x0005, "The card's memory is too small to include this sector.");
    let names: Vec<(i128, &str)> = (0..=0xFF).map(|code| (code, cluster_name(code))).collect();
    let other = T::structure(
        "RegisteredAid",
        vec![("aid", T::hex_number(T::u16(Little))), ("cluster", T::enumeration_hex("FunctionCluster", T::computed(E::field("aid").shr(E::lit(8))), &names))],
    )
    .field_doc("aid", "Application identifier (AID): the application this sector belongs to. NXP assigns AIDs to application owners.")
    .field_doc("cluster", "Function cluster: the kind of application, from the high byte of the AID.");
    let is_known = AIDS.iter().fold(E::lit(0), |any, &(aid, _)| any.either(E::peek(16, Little).equal_to(E::lit(aid))));
    T::switch(is_known, vec![(1, known)], other)
}

/// What a function cluster code stands for: AN10787 Table 16.
fn cluster_name(code: i128) -> &'static str {
    match code {
        0x00 => "card administration",
        0x01..=0x07 | 0x11 | 0xF8..=0xFF => "miscellaneous",
        0x08 => "airlines",
        0x09 => "ferries",
        0x10 => "railways",
        0x12 => "transport",
        0x14 => "security solutions",
        0x18 => "city traffic",
        0x19 => "Czech Railways",
        0x20 => "buses",
        0x21 => "multimodal transit",
        0x28 => "taxis",
        0x30 => "road tolls",
        0x31 => "generic transport",
        0x38 => "company services",
        0x40 => "city cards",
        0x47 | 0x48 | 0x51..=0x54 | 0x56 => "access control and security",
        0x49 => "VIGIK",
        0x4A => "Netherlands Ministry of Defence",
        0x4B => "Bosch Telecom, Germany",
        0x4C => "European Union institutions",
        0x50 => "ski tickets",
        0x55 => "SOAA offline access",
        0x58 => "academic services",
        0x60 => "food",
        0x68 => "non-food trade",
        0x70 => "hotels",
        0x71 => "loyalty",
        0x75 => "airport services",
        0x78 => "car rental",
        0x79 => "Dutch government",
        0x80 => "administration services",
        0x88 => "electronic purse",
        0x90 => "television",
        0x91 => "cruise ships",
        0x95 => "IOPTA",
        0x97 => "metering",
        0x98 => "telephone",
        0xA0 => "health services",
        0xA8 => "warehouses",
        0xB0 => "electronic trade",
        0xB8 => "banking",
        0xC0 => "entertainment and sports",
        0xC8 => "car parking",
        0xC9 => "fleet management",
        0xD0 => "fuel",
        0xD8 => "information services",
        0xE0 => "press",
        0xE1 => "NFC Forum",
        0xE8 => "computers",
        0xF0 => "mail",
        _ => "reserved",
    }
}
