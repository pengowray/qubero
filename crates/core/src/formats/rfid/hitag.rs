//! Hitag dumps: FileTypes `hitag`, `hitag1`, `hitag2`, `hitags` and `hitagu`.
//!
//! All have pages of 4 bytes. The bytes of a page are in the order the tag
//! sends them, the least significant byte first on Hitag S; the first bit
//! received is the top bit of the first byte.
//!
//! # Hitag 2
//!
//! 8 pages. Source: HT2 DC20 S20 HITAG 2 Transponders, Product Specification
//! 3.0, July 2006, sections 5.1 (pages), 5.2.1 (modes), 5.2.3 (configuration
//! byte) and 5.3 (values on delivery).
//!
//! The configuration byte is "the first 8 bits of Page 3", and so byte 0 of
//! the page in a dump. Bit 7 is its top bit: the data sheet's value for
//! password mode, 0x06, sets bits 1 and 2.
//!
//! In crypto mode the data sheet puts 16 key bits and 16 reserved bits in
//! page 2 without saying which come first. The Proxmark3 client builds the
//! 48-bit key from bytes 2 and 3 of page 2, then page 1. Its firmware uses
//! the same order in its cipher, and so do the values on delivery (key high
//! 0x4F4E, key low 0x4D494B52). The password-mode layout was checked against
//! two public dumps (RfidResearchGroup/proxmark3 issues 1981 and 2702).
//!
//! When a page does not answer in crypto mode, the firmware writes the key
//! the reader was given into pages 1 and 2, and zeroes into any other page.
//! Nothing in the file says that it did.
//!
//! # Hitag S
//!
//! 1, 8 or 64 pages. Source: Philips HITAG S, HTS IC H32/H56/H48, Product
//! Specification Rev. 3.0, 12 November 2003, sections 6 (pages), 8.1
//! (configuration), 8.2 (values on delivery) and 12 (TTF mode). Pages are
//! sent least significant byte first and each byte most significant bit
//! first (section 12.1), so the first byte of page 1 is CON0. The layout was
//! checked against a public dump of a Hitag S 256 (Proxmark/proxmark3 issue
//! 932, which prints each page's bytes in the opposite order): its pages 4
//! and 5 are an EM4100 ID with every parity right.
//!
//! The fourth byte of the UID is a product identifier (section 6.1.1). On a
//! Hitag S its high digit is 7 to F and its low digit is not 5 or 6. So the
//! byte can rule out a genuine Hitag S and cannot rule out another tag: the
//! Proxmark3 client lists Hitag 2 types with the high digits 1 to 9, and the
//! Hitag 2 and Hitag 1 data sheets say nothing of the byte. A clone can have
//! any value: on one F8310 clone the high digit is 4
//! (RfidResearchGroup/proxmark3 issue 2904).
//!
//! `82xx` clones of the tag use some of CON0's reserved bits for settings of
//! their own, and page 2 is the whole of their 4-byte password. Those are
//! known only from the Proxmark3 project (its client, and
//! `doc/magic_cards_notes.md`), and the settings are not named here.
//!
//! The client takes the size of the dump from the configuration bytes the tag
//! sends when it is selected, and the pages from reads that can each fail. A
//! page that was not read is zeroes, so page 1 can be zeroes in a dump of any
//! size.
//!
//! # Hitag 1
//!
//! 64 pages. Source: HT1 MOA3 S30 HITAG 1 Chip Module, Rev. 1.1, 19 August
//! 1997, sections 5.1 (pages), 5.3.2 (configuration page) and 5.5 (keys and
//! logdata). The short data sheet, Rev. 3.1, 10 December 2014, has the same
//! page map.
//!
//! Not decoded: the bits of the configuration page. The data sheet numbers
//! its bytes 0 to 3 and does not say in which order they are sent. No
//! Proxmark3 command writes a `hitag1` dump, so there is nothing to check an
//! order against.
//!
//! # Hitag µ
//!
//! 4, 16 or 55 user blocks. Source: NXP HITAG µ, HTMS1x01/HTMS8x01, Rev. 3.4,
//! 21 May 2015, sections 9.1 (blocks), 13.4.1 and 14.11 (TTF data) and 14.12
//! (IC reference values).
//!
//! The tag sends each block least significant bit first, so each byte of the
//! dump has its bits in the opposite order to the data sheet's. Proxmark3's
//! firmware agrees: it reverses the bits of each configuration byte before it
//! sends them to the client.
//!
//! `Card.ICR` is not the IC reference of a tag made by NXP. The reply to GET
//! SYSTEM INFORMATION is an error flag, 40 bits of serial number, 8 bits of
//! manufacturer code and then the IC reference (Table 44), and the firmware
//! keeps bits 9 to 16 (`htu_select_tag` in `armsrc/hitagu.c`). On an NXP tag
//! those are the second byte of the serial number. The firmware appears to be
//! written for `8265` clones, which was not checked on a tag. It chooses how
//! many blocks to read by this byte, and the client chooses how many to save:
//! 4 user blocks for a value it does not know, so most dumps of an NXP tag
//! have no block 4 or later. The names this template gives the tag rest on the
//! same byte, or on the size that follows from it.
//!
//! An entry is also zeroes when the firmware failed to read that block of an
//! `8265`.
//!
//! The dump has two entries after the user blocks. The firmware reads only
//! the user blocks, so the two are not from the tag: they are zeroes, and on
//! an Advanced+ dump whatever follows the block array in the reply. The
//! tag's configuration (block 0xFF) and password (block 0xFE) are not in the
//! file.
//!
//! From the client and not in the data sheet: IC reference 0x80, an `8265`
//! clone with 15 user blocks, and an EM4100 ID in blocks 0 and 1, which the
//! client writes to such clones.
//!
//! # The old `hitag` FileType
//!
//! Twelve client releases from v4.16191 to v4.21611 were read to see what
//! wrote it. Up to v4.18341 it is only the Hitag 2 dump, 48 bytes: the 8
//! pages and 16 bytes that follow them in the firmware's buffer. From
//! v4.18589 the Hitag 2 dump is 32 bytes. From v4.20142 the Hitag S dump (4,
//! 32 or 256 bytes) has this FileType too, and so has the Hitag µ dump
//! (24, 68, 72 or 228 bytes). The size tells them apart, except that 32
//! bytes can be a Hitag 2 or a Hitag S 256. Page 1 of a 32-byte Hitag S has
//! memory type 1, since the client takes the size from it, or is all zeroes
//! because it was not read. A dump with anything else there is a Hitag 2.
//! Otherwise both readings are shown, and the fourth byte of the UID can say
//! that the tag is not a genuine Hitag S.
//!
//! Memory on its own has no FileType, and is told apart the same way. 256
//! bytes can then be a Hitag 1 too. Memory type 0 or 1 means a Hitag S with
//! fewer than 64 pages, so 256 bytes with one of those in page 1 are a Hitag
//! 1, unless page 1 is all zeroes.
//!
//! # IDs the tag sends on its own
//!
//! A Hitag 2 in public mode A or B, a Hitag S in TTF mode and a Hitag µ in
//! TTF mode send pages 4 onward (blocks 0 onward on Hitag µ) without a
//! command. They are decoded as an EM4100 or FDX-B ID when the bits have
//! that ID's fixed bits. A Hitag µ dump does not say whether TTF mode is on,
//! and an EM4100 ID has only ten fixed bits, so there the parity of each of its
//! ten rows has to be right too. An FDX-B ID has 24 fixed bits, which user data
//! has by chance once in 16 million.
//!
//! For Hitag S, section 12.1 gives the order the bits are sent in, and the
//! client writes EM4100 IDs to pages 4 and 5 in that order. For Hitag 2, the data sheet names the two modes' standards and not
//! the order of the bits: that the pages are sent in the order the dump has
//! them is from the client's simulator.

use super::docs_where_present;
use super::proxmark::{self, hex_sized};
use super::t55xx::{em4100_frame, fdx_b};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Step, Template, Ty as T, Valid};

pub(super) fn template(name: &str) -> Template {
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", uid_in_card()),
            // Page 1 on a Hitag S and page 3 on a Hitag 2. A reading of a JSON
            // member cannot ask for the FileType beside it, so the settings are
            // decoded only in the memory, which this is a copy of.
            ("Config", hex_sized("Config", 4, page(), "Config should be 4 bytes (8 hex digits)")),
            // Only `hitagu` has it.
            ("ICR", hex_sized("ICR", 1, icr(), "ICR should be 1 byte (2 hex digits)")),
        ],
    );
    proxmark::template(name, proxmark::dump(card, vec![]), joined())
}

/// `Card.UID`: 6 bytes on a Hitag µ, as the tag sends them, and page 0 on
/// the others.
fn uid_in_card() -> JsonSchema {
    let wrong = T::structure("WrongSize", vec![("bytes", T::bytes(E::Remaining))])
        .field_valid("bytes", Valid::Expr { expr: E::lit(0), msg: Some("UID should be 4 bytes, or 6 on a Hitag µ".into()) });
    JsonSchema::hex("UID", T::switch(E::SpaceSize, vec![(4, page()), (6, T::hex_number(bits(48)))], wrong))
}

/// The memory on its own, with no JSON around it.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, by_size(Around::Nothing))
}

/// What is around the memory, and so what of `Card` the layout can use.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    Nothing,
    /// A dump whose FileType names the tag.
    Dump,
    /// A dump with the old FileType `hitag`. Its `Card` has only `UID`, the
    /// first 4 bytes of the memory whatever the tag is.
    OldDump,
}

/// The memory, by FileType. A `hitag2` dump is always at least 32 bytes long,
/// so that one without its last page has a hole there.
fn joined() -> T {
    T::matches(
        E::within(&["json", "FileType"]),
        vec![
            ("hitag1", joined_pages(None, hitag_1(Around::Dump))),
            ("hitag2", joined_pages(Some(E::lit(32)), hitag_2(Around::Dump))),
            ("hitags", joined_pages(None, hitag_s(Around::Dump))),
            ("hitagu", joined_pages(None, hitag_u(Around::Dump))),
        ],
        joined_pages(None, by_size(Around::OldDump)),
    )
}

/// The dump's `blocks` in 4-byte slots, at least `len` bytes long.
fn joined_pages(len: Option<E>, layout: T) -> T {
    let slot = E::lit(4);
    T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(slot.clone()), Some(slot), len, layout)
}

/// A memory no FileType names the tag of: the layout of the tag with this
/// many bytes, or plain blocks when no tag has.
fn by_size(around: Around) -> T {
    // Byte 0 of page 1 is CON0 on a Hitag S, with the memory type in its
    // low two bits. A page 1 of zeroes may be one that was not read.
    let zeroes = E::cond(E::readable(E::lit(4), E::lit(4)), bits_at(32, 32).equal_to(E::lit(0)), E::lit(0));
    let memory_type = |test: E| if_known(4, zeroes.clone().negate().both(test));
    let type_bits = || bits_at(38, 2);
    let in_32 = T::switch(memory_type(type_bits().equal_to(E::lit(1)).negate()), vec![(1, hitag_2(around))], either_tag(HITAG_2_OR_S_256, HITAG_2_OR_S_256_CLONE, around));
    let in_256 = match around {
        Around::OldDump => hitag_s(around),
        _ => T::switch(memory_type(type_bits().less_than(E::lit(2))), vec![(1, hitag_1(around))], either_tag(HITAG_1_OR_S_2048, HITAG_1_OR_S_2048_CLONE, around)),
    };
    let mut cases = vec![(4, hitag_s(around)), (32, in_32), (48, hitag_2(around)), (256, in_256)];
    cases.extend(MICRO_SIZES.iter().map(|&(bytes, ..)| (bytes, hitag_u(around))));
    T::switch(E::SpaceSize, cases, proxmark::blocks(4))
}

const HITAG_1: i128 = 1;
const HITAG_2: i128 = 2;
const HITAG_S: i128 = 10;
const HITAG_S_32: i128 = 11;
const HITAG_S_256: i128 = 12;
const HITAG_S_2048: i128 = 13;
const MICRO: i128 = 20;
const MICRO_STANDARD: i128 = 21;
const MICRO_ADVANCED: i128 = 22;
const MICRO_ADVANCED_PLUS: i128 = 23;
const MICRO_8265: i128 = 24;
const HITAG_2_OR_S_256: i128 = 30;
const HITAG_1_OR_S_2048: i128 = 31;
const HITAG_2_OR_S_256_CLONE: i128 = 32;
const HITAG_1_OR_S_2048_CLONE: i128 = 33;

const TAGS: &[(i128, &str)] = &[
    (HITAG_1, "Hitag 1"),
    (HITAG_2, "Hitag 2"),
    (HITAG_S, "Hitag S"),
    (HITAG_S_32, "Hitag S 32"),
    (HITAG_S_256, "Hitag S 256"),
    (HITAG_S_2048, "Hitag S 2048"),
    (MICRO, "Hitag µ"),
    (MICRO_STANDARD, STANDARD),
    (MICRO_ADVANCED, ADVANCED),
    (MICRO_ADVANCED_PLUS, ADVANCED_PLUS),
    (MICRO_8265, CLONE_8265),
    (HITAG_2_OR_S_256, "Hitag 2 or Hitag S 256"),
    (HITAG_1_OR_S_2048, "Hitag 1 or Hitag S 2048"),
    (HITAG_2_OR_S_256_CLONE, "Hitag 2 or a clone of Hitag S 256"),
    (HITAG_1_OR_S_2048_CLONE, "Hitag 1 or a clone of Hitag S 2048"),
];

// The names that come from `Card.ICR`, which is the wrong byte on a tag made by
// NXP. See the top of this file.
const STANDARD: &str = "Hitag µ, possibly Standard";
const ADVANCED: &str = "Hitag µ, possibly Advanced";
const ADVANCED_PLUS: &str = "Hitag µ, possibly Advanced+";
const CLONE_8265: &str = "Hitag µ, probably an 8265 clone";

fn tag(code: E) -> T {
    T::sized(E::lit(0), T::enumeration("HitagType", T::computed(code), TAGS))
}

fn page() -> T {
    T::bytes(E::lit(4))
}

/// `ty`, `bytes` long, when the memory has that many bytes left.
fn room(bytes: i128, ty: T) -> T {
    T::when(E::lit(bytes - 1).less_than(E::Remaining), ty)
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

/// `width` bits of the memory, from bit `at` on, counting the top bit of
/// byte 0 as bit 0.
fn bits_at(at: i128, width: u32) -> E {
    E::PeekIn { at: Box::new(E::lit(at)), bits: width, endian: Big }
}

/// Pages `from` to `to`, as many of them as the memory has.
fn pages(from: i128, to: i128) -> T {
    let left = E::Remaining.div(E::lit(4));
    T::when(E::lit(3).less_than(E::Remaining), T::array(page(), left.at_most(E::lit(to - from + 1))))
}

fn rest() -> T {
    T::when(E::Remaining, T::bytes(E::Remaining))
}

/// `when` worked out only if the byte it reads, `at`, is in the dump; 0
/// otherwise.
fn if_known(at: i128, when: E) -> E {
    E::cond(E::readable(E::lit(at), E::lit(1)), when, E::lit(0))
}

/// The first of `cases` whose number `on` is, or `otherwise`.
fn pick(on: E, cases: impl DoubleEndedIterator<Item = (i128, i128)>, otherwise: E) -> E {
    cases.rev().fold(otherwise, |rest, (n, then)| E::cond(on.clone().equal_to(E::lit(n)), E::lit(then), rest))
}

/// The memory of a Hitag S or of another tag: `code`, or `clone` when the
/// product identifier in the UID is not a Hitag S's.
fn either_tag(code: i128, clone: i128, around: Around) -> T {
    let (high, low) = (bits_at(24, 4), bits_at(28, 4));
    let not_hitag_s = high.less_than(E::lit(7)).either(low.clone().equal_to(E::lit(5)).either(low.equal_to(E::lit(6))));
    T::switch(if_known(3, not_hitag_s), vec![(1, two_readings(clone, around))], two_readings(code, around))
}

/// A memory that two tags can have: both readings over the same bytes, then
/// the pages with no names.
fn two_readings(code: i128, around: Around) -> T {
    let over = |ty: T| T::sized(E::lit(0), T::at_space(E::lit(0), T::sized(E::SpaceSize, ty)));
    let (first, reading, why) = match code {
        HITAG_2_OR_S_256 => ("as_hitag_2", hitag_2(Around::Nothing), "These 32 bytes fit both a Hitag 2 and a Hitag S 256. as_hitag_2 and as_hitag_s are the same bytes read as each tag."),
        HITAG_2_OR_S_256_CLONE => (
            "as_hitag_2",
            hitag_2(Around::Nothing),
            "These 32 bytes are a Hitag 2, unless the tag is a clone of a Hitag S 256. The fourth byte of uid is not one that a genuine Hitag S has. as_hitag_2 and as_hitag_s are the same bytes read as each tag.",
        ),
        HITAG_1_OR_S_2048 => ("as_hitag_1", hitag_1(Around::Nothing), "These 256 bytes fit both a Hitag 1 and a Hitag S 2048. as_hitag_1 and as_hitag_s are the same bytes read as each tag."),
        _ => (
            "as_hitag_1",
            hitag_1(Around::Nothing),
            "These 256 bytes are a Hitag 1, unless the tag is a clone of a Hitag S 2048. The fourth byte of uid is not one that a genuine Hitag S has. as_hitag_1 and as_hitag_s are the same bytes read as each tag.",
        ),
    };
    let memory = T::structure(
        "HitagMemory",
        vec![("tag", tag(E::lit(code))), (first, over(reading)), ("as_hitag_s", over(hitag_s(Around::Nothing))), ("uid", page()), ("pages", T::array(page(), E::Remaining.div(E::lit(4))))],
    )
    .shut(&[first, "as_hitag_s"])
    .field_aside(first)
    .field_aside("as_hitag_s")
    .field_doc("tag", why)
    .field_doc("uid", UID_DOC)
    .field_doc("pages", "Pages 1 and up.");
    with_copies(memory, around, &[("uid", "UID")])
}

/// `fields` of the memory each said to hold what a member of `Card` repeats.
/// The old FileType has only `Card.UID`.
fn with_copies(memory: T, around: Around, fields: &[(&str, &str)]) -> T {
    let written = fields.iter().filter(|(_, member)| match around {
        Around::Nothing => false,
        Around::Dump => true,
        Around::OldDump => *member == "UID",
    });
    written.fold(memory, |m, (field, member)| proxmark::copied_in_card(m, field, member))
}

const UID_DOC: &str = "Page 0: the serial number, set when the tag is made. It cannot be changed.";

// ---------------------------------------------------------------------------
// The ID the tag sends on its own

const NONE: i128 = 0;
const EM4100: i128 = 1;
const FDX_B: i128 = 2;

/// Whether the 64 bits from byte `at` on can be an EM4100 ID: they start with
/// nine 1 bits and end with a 0.
fn is_em4100(at: i128) -> E {
    let fixed = bits_at(at * 8, 9).equal_to(E::lit(0x1FF)).both(bits_at(at * 8 + 63, 1).equal_to(E::lit(0)));
    E::cond(E::readable(E::lit(at), E::lit(8)), fixed, E::lit(0))
}

/// Whether the ten rows of an EM4100 ID from byte `at` on, 4 data bits and a
/// parity bit each, all have an even number of 1 bits.
fn em4100_rows_are_even(at: i128) -> E {
    let shifted = |n: i128| bits_at(at * 8 + 9, 50).shr(E::lit(n));
    // Bit 0 of each group of 5 is then the exclusive or of the whole group.
    let sums = shifted(0).bit_xor(shifted(1)).bit_xor(shifted(2).bit_xor(shifted(3)).bit_xor(shifted(4)));
    let lowest = (0..10).fold(0, |mask, row| mask | 1i128 << (5 * row));
    E::cond(E::readable(E::lit(at), E::lit(8)), sums.and(E::lit(lowest)).equal_to(E::lit(0)), E::lit(0))
}

/// Whether the 128 bits from byte `at` on can be an FDX-B ID: ten 0 bits and
/// a 1, then a 1 after every 8 bits.
fn is_fdx_b(at: i128) -> E {
    let control = |group: i128| bits_at(at * 8 + 11 + 9 * group + 8, 1);
    let some = |from: i128, to: i128| (from..to).map(control).reduce(E::both).unwrap();
    let fixed = bits_at(at * 8, 11).equal_to(E::lit(1)).both(some(0, 6).both(some(6, 13)));
    E::cond(E::readable(E::lit(at), E::lit(16)), fixed, E::lit(0))
}

/// The ID the tag sends without a command, from byte `at` on. `em4100` and
/// `fdx_b` say whether the tag's settings let it send each.
fn emulation(at: i128, em4100: E, fdx_b_set: E) -> T {
    let kind = E::cond(em4100.both(is_em4100(at)), E::lit(EM4100), E::cond(fdx_b_set.both(is_fdx_b(at)), E::lit(FDX_B), E::lit(NONE)));
    let nothing = T::when(E::lit(0), T::bytes(E::lit(0)));
    let credential = T::switch(
        E::field("emulates"),
        vec![(EM4100, T::at_space(E::lit(at), T::sized(E::lit(8), em4100_frame()))), (FDX_B, T::at_space(E::lit(at), T::sized(E::lit(16), fdx_b())))],
        nothing,
    );
    let fields = vec![("emulates", T::enumeration("EmulatedTag", T::computed(kind), &[(NONE, "none"), (EM4100, "EM4100"), (FDX_B, "FDX-B (animal tag)")])), ("credential", T::sized(E::lit(0), credential))];
    let emulation = T::structure("Emulation", fields)
        .field_aside("credential")
        .field_doc("emulates", "The tag whose ID this one sends without a command. Shown only when the bits have that ID's fixed bits.")
        .field_doc("credential", "The ID, decoded from the pages the tag sends.");
    T::sized(E::lit(0), emulation)
}

const EMULATION_DOC: &str = "The ID the tag sends without a command, when it is set up to look like another kind of tag.";

// ---------------------------------------------------------------------------
// Hitag 1

fn hitag_1(around: Around) -> T {
    let mut fields = vec![("tag", tag(E::lit(HITAG_1)))];
    fields.extend(["uid", "configuration", "key_a", "key_b", "logdata_1b", "logdata_0a", "logdata_1a", "logdata_0b"].map(|name| (name, room(4, page()))));
    fields.extend([("secret_pages", pages(8, 15)), ("pages_16_to_31", pages(16, 31)), ("public_pages", pages(32, 63)), ("rest", rest())]);
    let key = |page: u32, name: &str| format!("Page {page}: Key {name}. A tag never sends its keys, so a dump has zeroes here unless the program that saved it knew the key.");
    let logdata = |page: u32, name: &str| {
        let (who, key) = name.split_at(1);
        let from = if who == "0" { "the tag sends to a reader" } else { "a reader sends to the tag" };
        format!("Page {page}: Logdata {name}, the password {from} after authentication starts with Key {key}.")
    };
    let memory = T::structure("Hitag1Memory", fields)
        .field_doc("uid", UID_DOC)
        .field_doc("configuration", "Page 1: 2 bytes that set which blocks are secret, public, writable or read-only, and 2 bytes free for the user. The bits are not decoded, because the data sheet does not give the order the bytes are sent in.")
        .field_doc("key_a", &key(2, "A"))
        .field_doc("key_b", &key(3, "B"))
        .field_doc("logdata_1b", &logdata(4, "1B"))
        .field_doc("logdata_0a", &logdata(5, "0A"))
        .field_doc("logdata_1a", &logdata(6, "1A"))
        .field_doc("logdata_0b", &logdata(7, "0B"))
        .field_doc("secret_pages", "Pages 8 to 15, user data. They are read and written only after authentication, and encrypted.")
        .field_doc("pages_16_to_31", "Pages 16 to 31, user data. The configuration page makes them all secret or all public.")
        .field_doc("public_pages", "Pages 32 to 63, user data that any reader can read.")
        .field_doc("rest", "Bytes after page 63. A Hitag 1 has 64 pages.");
    with_copies(memory, around, &[("uid", "UID")])
}

// ---------------------------------------------------------------------------
// Hitag 2

const READ_WRITE: &[(i128, &str)] = &[(0, "read/write"), (1, "read-only")];

/// Page 3: the configuration byte from bit 7 down, then the password the tag
/// answers with.
fn config_2() -> T {
    let lock = || T::enumeration("PageAccess", bits(1), READ_WRITE);
    T::structure(
        "Hitag2Configuration",
        vec![
            ("pages_1_and_2", T::enumeration("KeyPageAccess", bits(1), &[(0, "read/write"), (1, "locked")])),
            ("page_3", lock()),
            ("pages_4_and_5", lock()),
            ("pages_6_and_7", lock()),
            ("authentication", T::enumeration("Authentication", bits(1), &[(0, "password mode"), (1, "crypto mode")])),
            ("mode", T::enumeration("Hitag2Mode", bits(2), &[(0, "public mode B"), (1, "public mode A"), (2, "public mode C"), (3, "Hitag 2")])),
            ("coding", coding()),
            ("password_tag", T::bytes(E::lit(3))),
        ],
    )
    .field_doc("pages_1_and_2", "Bit 7. Locked: page 1 cannot be read or written. Page 2 is read-only in password mode, and cannot be read or written in crypto mode. Cannot be set back to 0.")
    .field_doc("page_3", "Bit 6: access to this page. Cannot be set back to 0.")
    .field_doc("pages_4_and_5", "Bit 5.")
    .field_doc("pages_6_and_7", "Bit 4.")
    .field_doc("authentication", "Bit 3. Password mode: the reader sends a password, and data is sent unencrypted. Crypto mode: the reader proves it has the key, and data is encrypted.")
    .field_doc("mode", "Bits 2 and 1. In a public mode the tag sends its user pages over and over when no reader sends it a command: pages 4 and 5 in mode A (like an EM4100 tag), pages 4 to 7 in mode B (like an ISO 11784/11785 animal tag) and mode C (like a PCF793x).")
    .field_doc("coding", "Bit 0: how the tag encodes its bits when it answers commands. Public mode A always uses Manchester, and modes B and C biphase.")
    .field_doc("password_tag", "The password the tag sends back to the reader, so that the reader can check the tag.")
}

fn coding() -> T {
    T::enumeration("Coding", bits(1), &[(0, "Manchester"), (1, "biphase")])
}

fn hitag_2(around: Around) -> T {
    // Pages 1 and 2 hold a password or a key, by bit 3 of the configuration
    // byte. With that byte missing they have no names.
    let crypto = E::cond(E::readable(E::lit(12), E::lit(1)), bits_at(12 * 8 + 4, 1), E::lit(2));
    let mode = |n: i128| if_known(12, bits_at(12 * 8 + 5, 2).equal_to(E::lit(n)));
    let layout = |pages_1_and_2: Vec<(&'static str, T)>| {
        let mut fields = vec![("tag", tag(E::lit(HITAG_2))), ("emulation", emulation(16, mode(1), mode(0))), ("uid", room(4, page()))];
        fields.extend(pages_1_and_2);
        fields.push(("configuration", room(4, T::sized(E::lit(4), config_2()))));
        fields.extend(["page_4", "page_5", "page_6", "page_7"].map(|name| (name, room(4, page()))));
        fields.push(("rest", rest()));
        let memory = T::structure("Hitag2Memory", fields)
            .field_aside("emulation")
            .field_doc("emulation", EMULATION_DOC)
            .field_doc("uid", UID_DOC)
            .field_doc("configuration", "Page 3: the configuration byte, then the password the tag sends.")
            .field_doc("page_4", "Pages 4 to 7 are user data.")
            .field_doc("rest", "Bytes after page 7, which are not from the tag: a Hitag 2 has 8 pages. Proxmark3 releases up to v4.18341 saved 16 more bytes.");
        let memory = docs_where_present(memory, &[
            ("password", "Page 1: the password a reader sends to the tag. A tag whose pages 1 and 2 are locked does not send it."),
            ("reserved", "Reserved by the data sheet."),
            ("key", "The 48-bit key: the 2 bytes of key_high, then the 4 bytes of key_low."),
            ("key_low", "Page 1: the low 32 bits of the key. When the tag does not send this page, Proxmark3 saves the key the reader used."),
            ("key_high", "The high 16 bits of the key, in the last 2 bytes of page 2. When the tag does not send this page, Proxmark3 saves the key the reader used."),
        ]);
        with_copies(memory, around, &[("uid", "UID"), ("configuration", "Config")])
    };
    let key = bits_at(10 * 8, 16).shl(E::lit(32)).bit_or(bits_at(4 * 8, 32));
    let key = T::when(E::readable(E::lit(4), E::lit(4)).both(E::readable(E::lit(10), E::lit(2))), T::enumeration_hex("hex", T::computed(key), &[]));
    let two = || room(2, T::bytes(E::lit(2)));
    let crypto_pages = layout(vec![("key", T::sized(E::lit(0), key)), ("key_low", room(4, page())), ("reserved", two()), ("key_high", two())]);
    let password_pages = layout(vec![("password", room(4, page())), ("reserved", room(4, page()))]);
    T::switch(crypto, vec![(0, password_pages), (1, crypto_pages)], layout(vec![("page_1", room(4, page())), ("page_2", room(4, page()))]))
}

// ---------------------------------------------------------------------------
// Hitag S

/// The pages each bit of CON2 makes read-only.
const LOCKED_PAGES: &[(u32, &str)] = &[
    (0, "pages 48 to 63"),
    (1, "pages 32 to 47"),
    (2, "pages 24 to 31"),
    (3, "pages 16 to 23"),
    (4, "pages 12 to 15"),
    (5, "pages 8 to 11"),
    (6, "pages 6 and 7"),
    (7, "pages 4 and 5"),
];

/// Page 1: CON0, CON1, CON2, each from bit 7 down, then the high byte of the
/// password or a reserved byte.
fn config_s() -> T {
    let authentication = || E::field("authentication");
    T::structure(
        "HitagSConfiguration",
        vec![
            ("con0_reserved", bits(6)),
            ("memory_type", T::enumeration("MemoryType", bits(2), &[(0, "32 bits"), (1, "256 bits"), (2, "2048 bits"), (3, "reserved")])),
            ("authentication", T::enumeration("HitagSMode", bits(1), &[(0, "plain mode"), (1, "authentication mode")])),
            ("ttf_coding", coding()),
            ("ttf_data_rate", T::enumeration("TtfDataRate", bits(2), &[(0, "4 kbit/s"), (1, "8 kbit/s"), (2, "2 kbit/s"), (3, "2 kbit/s, Pigeon Race Standard")])),
            ("ttf_mode", T::enumeration("TtfMode", bits(2), &[(0, "off"), (1, "sends pages 4 and 5"), (2, "sends pages 4 to 7"), (3, "sends page 4")])),
            ("configuration_lock", T::enumeration("ConfigurationLock", bits(1), READ_WRITE)),
            ("key_lock", T::enumeration("KeyLock", bits(1), &[(0, "read/write"), (1, "locked")])),
            ("read_only_pages", T::flags("ReadOnlyPages", T::u8(), LOCKED_PAGES)),
            ("password_high", T::when(authentication(), hex_u8())),
            ("reserved", T::when(authentication().negate(), hex_u8())),
        ],
    )
    .machinery(&["con0_reserved"])
    .field_doc("con0_reserved", "CON0 bits 7 to 2, reserved by the data sheet. Some 82xx clones of the tag use them.")
    .field_doc("memory_type", "CON0 bits 1 and 0 (MEMT): how much memory the tag has. 32 bits is 1 page, 256 bits 8 pages, 2048 bits 64 pages.")
    .field_doc("authentication", "CON1 bit 7 (AUT). In authentication mode a reader has to prove it has the key, and pages 1 to 3 hold the password and key.")
    .field_doc("ttf_coding", "CON1 bit 6 (TTFC): how the tag encodes the bits it sends in TTF mode.")
    .field_doc("ttf_data_rate", "CON1 bits 5 and 4 (TTFDR): the data rate in TTF mode.")
    .field_doc("ttf_mode", "CON1 bits 3 and 2 (TTFM). Transponder talks first: the tag sends these pages over and over when no reader sends it a command.")
    .field_doc("configuration_lock", "CON1 bit 1 (LCON). Once set it cannot be cleared: CON1 is then read-only, and bits of read_only_pages can be set but not cleared.")
    .field_doc("key_lock", "CON1 bit 0 (LKP). Locked: in authentication mode the password and key cannot be read or written; in plain mode pages 2 and 3 are read-only.")
    .field_doc("read_only_pages", "CON2 (LCK0 to LCK7). When ttf_data_rate is Pigeon Race Standard, the last 2 bytes of page 5 can be written even when pages 4 and 5 are read-only.")
    .field_doc("password_high", "PWDH0: the first byte of the password the tag sends to a reader that has proved it has the key. Page 2 has the other two. FF can mean that the password is not in the dump: when key_lock is set, the tag sends FF in place of this byte.")
    .field_doc("reserved", "Reserved in plain mode.")
}

fn hitag_s(around: Around) -> T {
    let size = || pick(E::SpaceSize, [(4, HITAG_S_32), (32, HITAG_S_256), (256, HITAG_S_2048)].into_iter(), E::lit(HITAG_S));
    // The memory type counts only when the tag it names has room for the dump.
    // Type 0 never does here: its one page ends before this byte.
    let if_fits = |bytes: i128, code: i128| E::cond(E::SpaceSize.less_than(E::lit(bytes + 1)), E::lit(code), size());
    let memory_type = || bits_at(38, 2);
    let by_type = E::cond(
        memory_type().equal_to(E::lit(1)),
        if_fits(32, HITAG_S_256),
        E::cond(memory_type().equal_to(E::lit(2)), E::lit(HITAG_S_2048), E::cond(memory_type().equal_to(E::lit(3)), E::lit(HITAG_S), size())),
    );
    let code = E::cond(E::readable(E::lit(4), E::lit(1)), by_type, size());
    // Pages 2 and 3 hold the password and key, or user data, by the top bit
    // of CON1. With that byte missing they have no names.
    let authentication = E::cond(E::readable(E::lit(5), E::lit(1)), bits_at(40, 1), E::lit(0));
    let sends = |n: i128| if_known(5, bits_at(44, 2).equal_to(E::lit(n)));
    let layout = |pages_2_and_3: Vec<(&'static str, T)>| {
        let mut fields = vec![("tag", tag(code.clone())), ("emulation", emulation(16, sends(1), sends(2))), ("uid", room(4, page())), ("configuration", room(4, T::sized(E::lit(4), config_s())))];
        fields.extend(pages_2_and_3);
        fields.extend(["page_4", "page_5", "page_6", "page_7"].map(|name| (name, room(4, page()))));
        fields.extend([("pages_8_to_63", pages(8, 63)), ("rest", rest())]);
        let memory = T::structure("HitagSMemory", fields)
            .field_aside("emulation")
            .field_doc("tag", "Which Hitag S this is, from memory_type in page 1. When the dump is larger than that memory, or does not have page 1, this is from the size of the dump.")
            .field_doc("emulation", EMULATION_DOC)
            .field_doc("uid", UID_DOC)
            .field_doc("configuration", "Page 1: the configuration bytes CON0, CON1 and CON2. In authentication mode the fourth byte is the first byte of the password. All zeroes can mean that Proxmark3 could not read this page.")
            .field_doc("page_4", "Pages 4 to 63 are user data. A page that Proxmark3 could not read is zeroes in the dump.")
            .field_doc("pages_8_to_63", "User data, starting with page 8.")
            .field_doc("rest", "Bytes after page 63. A Hitag S has at most 64 pages.");
        let memory = docs_where_present(memory, &[
            ("password_low", "PWDL0 and PWDL1: the second and third bytes of the password the tag sends to a reader. Zeroes when key_lock is set, because the tag does not send this page. On clones marked 8268 or F8310, the 4 bytes of page 2 are one password that the reader sends."),
            ("key_high", "KEYH0 and KEYH1. Proxmark3 takes the 48-bit key as these 2 bytes and then the 4 bytes of key_low. Zeroes when key_lock is set, because the tag does not send this page."),
            ("key_low", "Page 3: KEYL0 to KEYL3. Zeroes when key_lock is set, because the tag does not send this page."),
            ("page_2", "User data. On clones marked 8268 or F8310, these 4 bytes are the password that the reader sends."),
            ("page_3", "User data."),
        ]);
        with_copies(memory, around, &[("uid", "UID"), ("configuration", "Config")])
    };
    let two = || room(2, T::bytes(E::lit(2)));
    let plain = layout(vec![("page_2", room(4, page())), ("page_3", room(4, page()))]);
    T::switch(authentication, vec![(1, layout(vec![("password_low", two()), ("key_high", two()), ("key_low", room(4, page()))]))], plain)
}

// ---------------------------------------------------------------------------
// Hitag µ

/// Dump size in bytes, `Card.ICR`, user blocks and tag. The dump has two
/// entries more than the tag has user blocks. 24 bytes are also what the
/// client saves for an IC reference it does not know.
const MICRO_SIZES: &[(i128, i128, i128, i128)] = &[(24, 0x10, 4, MICRO_STANDARD), (72, 0x20, 16, MICRO_ADVANCED), (228, 0x30, 55, MICRO_ADVANCED_PLUS), (68, 0x80, 15, MICRO_8265)];

/// `Card.ICR`. A value with no name is a plain number and not marked: on a tag
/// made by NXP this is a byte of the serial number, and can be anything.
fn icr() -> T {
    let doc = |means: &str| format!("{means} Proxmark3 reads this byte from the wrong place in the reply of a genuine tag. It is then the second byte of the serial number, and does not give the type.");
    let named = T::enumeration_hex("Icr", T::u8(), &[(0x10, STANDARD), (0x20, ADVANCED), (0x30, ADVANCED_PLUS), (0x80, CLONE_8265)])
        .enum_doc(0x10, &doc("The IC reference of a Hitag µ Standard."))
        .enum_doc(0x20, &doc("The IC reference of a Hitag µ Advanced."))
        .enum_doc(0x30, &doc("The IC reference of a Hitag µ Advanced+."))
        .enum_doc(0x80, &doc("Proxmark3 gives this value for clones marked 8265. It is not in NXP's data sheet."));
    T::switch(bits_at(0, 8), [0x10, 0x20, 0x30, 0x80].map(|value| (value, named.clone())).into(), hex_u8())
}

fn hitag_u(around: Around) -> T {
    let in_card = |member: &str| E::within(&["json", "Card", member]);
    let by_size = |of: fn(&(i128, i128, i128, i128)) -> i128, otherwise: E| pick(E::SpaceSize, MICRO_SIZES.iter().map(|m| (m.0, of(m))), otherwise);
    let by_icr = |of: fn(&(i128, i128, i128, i128)) -> i128, otherwise: E| pick(in_card("ICR"), MICRO_SIZES.iter().map(|m| (m.1, of(m))), otherwise);
    let known = |icr: E, size: E| match around {
        Around::Dump => E::cond(E::bytes_in(in_card("ICR")).equal_to(E::lit(1)), icr, size),
        _ => size,
    };
    // 24 bytes are a Standard, or any tag whose `Card.ICR` has no name.
    let code = known(by_icr(|m| m.3, E::lit(MICRO)), by_size(|m| if m.3 == MICRO_STANDARD { MICRO } else { m.3 }, E::lit(MICRO)));
    let user_blocks = known(by_icr(|m| m.2, E::lit(4)), by_size(|m| m.2, E::SpaceSize.div(E::lit(4))));
    let after_block_3 = user_blocks.sub(E::lit(4)).at_most(E::Remaining.div(E::lit(4)));
    let mut fields = vec![("tag", tag(code))];
    if around == Around::Dump {
        fields.push(("uid", T::sized(E::lit(0), T::when(E::bytes_in(in_card("UID")).equal_to(E::lit(6)), T::enumeration_hex("hex", T::computed(in_card("UID")), &[])))));
    }
    fields.push(("emulation", emulation(0, em4100_rows_are_even(0), E::lit(1))));
    fields.extend(["block_0", "block_1", "block_2", "block_3"].map(|name| (name, room(4, page()))));
    fields.extend([("user_blocks", T::when(E::lit(0).less_than(after_block_3.clone()), T::array(page(), after_block_3))), ("padding", rest())]);
    let memory = T::structure("HitagMicroMemory", fields)
        .field_aside("emulation")
        .field_doc("tag", "The type is from Card.ICR, or from the size of the dump, which Proxmark3 chooses by the same byte. Proxmark3 reads that byte from the wrong place in the reply of a genuine tag, so the type can be wrong, and blocks 4 and up can be missing from the dump.")
        .field_doc("emulation", "The ID in the first blocks, which the tag sends without a command in TTF mode. The dump does not have the tag's configuration, so an ID here does not mean that TTF mode is on.")
        .field_doc("block_0", "Blocks 0 to 3 are what the tag sends in TTF mode. A block that Proxmark3 could not read is zeroes in the dump. The bits are in the order the tag sends them, so each byte has its bits in the opposite order to the data sheet's.")
        .field_doc("user_blocks", "User data, starting with block 4. A block that Proxmark3 could not read is zeroes in the dump. The bits are in the order the tag sends them, so each byte has its bits in the opposite order to the data sheet's.")
        .field_doc("padding", "Not from the tag. Proxmark3 saves two entries after the last user block. The tag's configuration and password are not in the dump.");
    // Only a dump with its `Card` has the UID.
    let memory = docs_where_present(memory, &[("uid", "The 48-bit serial number, from Card.UID, with its bits in the order the tag sends them. The tag does not keep it in its user blocks.")]);
    match around {
        Around::OldDump => proxmark::copied_in_card(memory, "block_0", "UID"),
        _ => memory,
    }
}
