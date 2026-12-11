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
//! The directory starts with a CRC-8 of the bytes after it:
//! [`Checksum::Crc8Mad`].
//!
//! A dump can be missing some blocks of the directory. Each question about it
//! asks first whether the bytes are there, so the sectors whose AIDs can be
//! read are named, and their NDEF data joined, without the others.

use super::ndef::{self, Tlvs};
use crate::checksum::Checksum;
use crate::template::{Check, Covers, Endian::Big, Endian::Little, Expr as E, Step, Template, Ty as T, Valid};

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

/// Where the general purpose byte is: byte 9 of block 3.
const GPB: i128 = 3 * 16 + 9;

/// Whether sector 0's general purpose byte says there is a MAD of this
/// version: bit 7 set, the version in bits 1 and 0, and the reserved bits 5 to
/// 2 clear. Bit 6, set on a card with more than one application, may be
/// either. Fails when the byte is missing from the dump.
fn gpb_says(version: i128) -> E {
    let gpb = peek(E::lit(GPB), 8, Big);
    gpb.clone().equal_to(E::lit(0x80 | version)).either(gpb.equal_to(E::lit(0xC0 | version)))
}

/// Whether the `blocks` blocks from byte `start` are all 0x00 or all 0xFF, as
/// on a card where no directory was written. Neither can be a directory: an
/// info byte of 0xFF points at no sector, and the CRC of zeroes is not zero.
/// With some of the bytes missing, the general purpose byte decides.
fn blank(start: i128, blocks: i128) -> E {
    let all = |half: i128| (1..blocks * 2).fold(peek(E::lit(start), 64, Big).equal_to(E::lit(half)), |all, i| all.both(peek(E::lit(start + i * 8), 64, Big).equal_to(E::lit(half))));
    E::readable(E::lit(start), E::lit(blocks * 16)).both(all(0).either(all(0xFFFF_FFFF_FFFF_FFFF)))
}

/// Whether the memory has a MAD: the general purpose byte says so, and blocks
/// 1 and 2 are not blank. With the general purpose byte missing from the dump
/// there is no telling, and the answer is no.
fn has_mad() -> E {
    E::SpaceSize.greater_or_equal(E::lit(64)).both(E::readable(E::lit(GPB), E::lit(1))).both(gpb_says(1).either(gpb_says(2))).both(blank(PART_1, 2).negate())
}

/// Whether a memory that has a MAD has the second part of a version 2 one:
/// the whole of sector 16, with a directory in it.
fn has_part_2() -> E {
    E::SpaceSize.greater_or_equal(E::lit(PART_2 + 64)).both(gpb_says(2)).both(blank(PART_2, 3).negate())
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
        ("ndef_may_be_incomplete", T::when(has_mad().both(missing()), ndef_may_be_incomplete())),
        ("ndef", T::when(has_mad().both(joins_any()), ndef())),
    ]
}

pub(super) const MAD_DOC: &str = "MIFARE Application Directory (MAD): which application each of sectors 1 to 15 belongs to. The MAD is stored in blocks 1 and 2 of sector 0.";
pub(super) const MAD_SECTOR_16_DOC: &str = "Second part of the MIFARE Application Directory (MAD), used in MAD version 2: which application each of sectors 17 to 39 belongs to. It is stored in the first three blocks of sector 16.";
pub(super) const NDEF_MAY_BE_INCOMPLETE_DOC: &str = "Shown when the dump is missing something that may be part of the NDEF data. The value says what is missing.";
pub(super) const NDEF_DOC: &str = "The NDEF data: the data blocks of the sectors that the MAD lists as NDEF, joined in order without the sector trailers. If the dump has no AID for a sector next to an NDEF sector, the NDEF sectors after the sector without an AID are left out, because that sector may hold part of the NDEF message.";

/// Whether the AID of sector `sector` is in the dump, and not in a missing
/// block or past the end.
fn known(sector: i128) -> E {
    E::readable(E::lit(aid_at(sector)), E::lit(2))
}

/// Whether the AID of sector `sector` is known and is the NDEF one.
fn is_ndef(sector: i128) -> E {
    known(sector).both(peek(E::lit(aid_at(sector)), 16, Little).equal_to(E::lit(NDEF_AID)))
}

/// Where sector `sector` ends, in bytes.
fn sector_end(sector: i128) -> i128 {
    if sector < 32 { (sector + 1) * 64 } else { 2048 + (sector - 31) * 256 }
}

/// Why [`ndef`] may not have all the NDEF data, as [`MISSING`] names it: 1
/// when some sector's AID is missing, 2 when the dump ends before a sector that
/// the directory lists as NDEF, 3 for both, and 0 when it has all of it.
fn missing() -> E {
    let no_aid = |first: i128, last: i128| E::readable(E::lit(aid_at(first)), E::lit((last - first + 1) * 2)).negate();
    let past_end = |rest: E, s: i128| E::SpaceSize.less_than(E::lit(sector_end(s))).both(is_ndef(s)).either(rest);
    let no_aids = no_aid(1, 15).either(gpb_says(2).both(no_aid(17, 39)));
    let no_sectors = (1..=15).rev().fold(gpb_says(2).both((17..=39).rev().fold(E::lit(0), past_end)), past_end);
    no_aids.add(no_sectors.mul(E::lit(2)))
}

const MISSING: &[(i128, &str)] = &[(1, "sector AIDs missing"), (2, "NDEF sectors missing"), (3, "sector AIDs and NDEF sectors missing")];

fn ndef_may_be_incomplete() -> T {
    T::enumeration("NdefMissing", T::computed(missing()), MISSING)
        .enum_doc(1, "The dump has no AID for at least one sector. That sector may hold NDEF data.")
        .enum_doc(2, "The MAD lists at least one sector as NDEF that is past the end of the dump.")
        .enum_doc(3, "The dump has no AID for at least one sector, which may hold NDEF data. The MAD also lists at least one sector as NDEF that is past the end of the dump.")
}

/// The pairs of sectors that are next to each other, as the NDEF data counts
/// them: sector 17 comes after sector 15. `version_2` is for the pairs that
/// need the second part of the directory.
fn neighbours(version_2: bool) -> Vec<(i128, i128)> {
    match version_2 {
        false => (1..=14).map(|s| (s, s + 1)).collect(),
        true => std::iter::once((15, 17)).chain((17..=38).map(|s| (s, s + 1))).collect(),
    }
}

/// The first sector that is not joined: the second of the first two
/// neighbours of which one is NDEF and the other has no AID in the dump, or 40
/// when there are none.
///
/// AN1305 says the NDEF sectors are contiguous, sector 16 aside. So when a
/// sector without an AID comes right before or after an NDEF one, part of the
/// message may be in it. An NDEF sector after it is then not the next part of
/// the message, nor its start, and would read as TLV blocks that are not there.
fn join_end() -> E {
    let end = |rest: E, (s, next): (i128, i128)| E::cond(E::cond(known(s), is_ndef(s).both(known(next).negate()), is_ndef(next)), E::lit(next), rest);
    let version_2 = neighbours(true).into_iter().rev().fold(E::lit(40), end);
    neighbours(false).into_iter().rev().fold(E::cond(gpb_says(2), version_2, E::lit(40)), end)
}

/// Whether [`ndef`] has any sector to join: the first NDEF sector the dump
/// does not end before is below [`join_end`]. Blocks of that sector may still
/// be missing.
fn joins_any() -> E {
    let first = |rest: E, s: i128| E::cond(is_ndef(s).both(E::SpaceSize.greater_or_equal(E::lit(sector_end(s)))), E::lit(s), rest);
    let version_2 = (17..=39).rev().fold(E::lit(40), first);
    let first = (1..=15).rev().fold(E::cond(gpb_says(2), version_2, E::lit(40)), first);
    first.less_than(join_end())
}

/// The data blocks of the NDEF sectors, joined and read as TLV blocks.
///
/// The walk goes to the data blocks of every sector and takes none of the
/// bytes of a sector that is not an NDEF one. How many to take is worked out
/// in the sector, where `Idx` is the sector's number. It must never fail: a
/// sector whose length cannot be worked out is joined whole.
fn ndef() -> T {
    let sector = E::idx;
    let at = E::cond(sector().less_than(E::lit(16)), sector().mul(E::lit(2)).add(E::lit(PART_1)), sector().sub(E::lit(16)).mul(E::lit(2)).add(E::lit(PART_2)));
    let has_aid = E::cond(sector().less_than(E::lit(16)), sector(), sector().not_equal(E::lit(16)).both(gpb_says(2)));
    let is_ndef = has_aid.both(E::readable(at.clone(), E::lit(2))).both(peek(at, 16, Little).equal_to(E::lit(NDEF_AID)));
    let bytes = E::cond(is_ndef.both(sector().less_than(join_end())), E::size_of("data"), E::lit(0));
    T::stitched(vec![Step::field("sectors"), Step::each(), Step::field("data")], Some(bytes), None, ndef::tlv_area("NdefData", Tlvs::Plain))
}

/// One part of the directory: the CRC, the info byte, and the AID of each of
/// `sectors`.
fn directory(name: &str, sectors: std::ops::RangeInclusive<i128>) -> T {
    // The CRC is over the info byte and the AIDs, 2 bytes each.
    let summed = (sectors.clone().count() as i128) * 2 + 1;
    let pointer = E::This.less_than(E::lit(0x28)).both(E::This.not_equal(E::lit(0x10)));
    let names: Vec<String> = sectors.map(|s| format!("sector_{s}")).collect();
    let mut fields = vec![("crc", T::hex_number(T::u8())), ("rfu", T::UInt { bits: 2, endian: Big }), ("publisher_sector", T::UInt { bits: 6, endian: Big })];
    fields.extend(names.iter().map(|n| (n.as_str(), T::Named(AID_TYPE.into()))));
    // The check on `crc` has an effect only when the memory is the file itself,
    // and not in a dump: see docs/DESIGN-rfid-dumps.md, section G, item 20.
    T::structure(name, fields)
        .machinery(&["crc", "rfu"])
        .field_doc("crc", "CRC-8 of all the MAD bytes after this byte.")
        .field_check("crc", Check::of(Checksum::Crc8Mad, Covers::Run { at: E::lit(1), len: E::lit(summed) }))
        .field_valid("publisher_sector", Valid::Expr { expr: pointer, msg: Some("Not a valid publisher sector: must be 0 to 15 or 17 to 39".into()) })
        .field_doc("rfu", "Reserved for future use.")
        .field_doc("publisher_sector", "Number of the sector that belongs to the card publisher, who issued the card and maintains the MAD. 0 means the publisher has no sector on the card.")
}

/// The AID on two hotel cards in the sample collection. The Proxmark3 client's
/// AID list is said to give it to dormakaba, for a hotel system; that list was
/// not opened to check. AN10787 gives cluster 0x90 to television, so the
/// cluster's name would be wrong here.
const DORMAKABA_AID: i128 = 0x9051;

/// The AIDs with a meaning of their own: the administration codes, NDEF, and
/// one whose owner is known.
const AIDS: &[(i128, &str)] = &[
    (0x0000, "free"),
    (0x0001, "defective"),
    (0x0002, "reserved"),
    (0x0003, "additional directory information"),
    (0x0004, "card holder information"),
    (0x0005, "sector not on this card"),
    (DORMAKABA_AID, "dormakaba hotel system"),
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
    // An AID in a missing block takes the case of a fixed size, so that the
    // AIDs after it have a place and read.
    T::switch(E::cond(E::readable(E::SpacePos, E::lit(2)), is_known, E::lit(1)), vec![(1, known)], other)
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
