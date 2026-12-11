//! LTO cartridge memory dumps: FileType `lto`.
//!
//! The chip in an LTO tape cartridge is read in 32-byte blocks. Block 0
//! describes the chip. Block 1 says which blocks are write-inhibited, and then
//! has the protected page table, at byte 36. The rest is pages. A page table
//! is a list of page ids and start addresses, ending with an entry whose id is
//! 0xFFF and a CRC. The protected table lists the pages written when the
//! cartridge was made, and its last entry has the address of the unprotected
//! table, which lists the pages that drives update. Numbers are big-endian, but
//! for the chip's serial number.
//!
//! # Where the facts come from
//!
//! - The fixed part, the page tables, the page ids and every page of version 0:
//!   Standard ECMA-319, 1st edition (June 2001), *384-Track Magnetic Tape
//!   Cartridges, Ultrium-1 Format*, annex D (tables D.1 to D.26). The length
//!   of a data set: the same standard, 13.1.
//! - The pages of an LTO-2 cartridge that are not version 0: the memories
//!   of real HP and Imation cartridges, published as XML in `petruchito`'s
//!   GitHub gist (6b0f9eb8a3a35a38fa468acd5f427585). The cartridge
//!   manufacturer's information is version 1 with ECMA-319's fields and length.
//!   The tape directory is version 1 and 1,808 bytes: a 16-byte header and 64
//!   entries of 28 bytes, as many as an LTO-2 tape has wraps. The header and
//!   each entry end with a CRC that comes out right on the published values,
//!   which is what shows the lengths. What the six numbers of an entry are is
//!   not documented anywhere that was found, so they have no names here.
//! - The usage information of 96 bytes: the `flipper-lto-cm-reader` project's
//!   parser, read for format facts only, and the LTO-6 memory in issue 2 of
//!   `Kevin-Nakamoto/LTO-CM-Analyzer`. That issue has no dump in its text, but
//!   it has what a tool printed that read one 96-byte page with ECMA-319's
//!   offsets. Those numbers, put back into the bytes they came from and read
//!   with the offsets here, are a thread count just below the last four that
//!   IBM's ITDT lists for the cartridge, and totals below ITDT's. That page is
//!   not one of the four ITDT lists, so this is a consistency check and no more.
//!   It covers the drive id to the read retries. The four error counts after
//!   them are from the parser alone.
//! - The cartridge type codes of LTO-2 to LTO-9, the WORM bit, and the thread
//!   count in a 64-byte cartridge status page: `flipper-lto-cm-reader` alone.
//!   Its authors tested it on LTO-5 (0x10) and cleaning cartridges (0x8000)
//!   only. Three codes were seen in data from a real cartridge: 0x01 for LTO-1
//!   and 0x08 for LTO-4 in the Proxmark3 issues below, and 0x02 for LTO-2 in
//!   the gist. The codes of LTO-3 and LTO-6 to LTO-9 and the WORM bit have this
//!   one source. `habibkaratas/hp-tape-tools` disagrees: it reads the low byte
//!   as the generation number from 3 up, which would make the real LTO-4
//!   cartridge an LTO-8.
//! - The memory's size: 4 KB for LTO-1 to LTO-3 and 8 KB for LTO-4 and LTO-5,
//!   from Fujifilm's LTO-CM note 08-4.
//! - The TapeAlert flags: *IBM TotalStorage LTO Ultrium Tape Drive: SCSI
//!   Reference*, GA32-0450-07, table 55. Flags 1, 2,
//!   13, 14, 26, 29, 35, 49, 50 and 58: HP's *LTO Ultrium Tape Drives
//!   Technical Reference Manual, Volume 2: Software Integration*, for LTO-5
//!   (second edition, March 2010) and LTO-6 (first edition, October 2012), the
//!   TapeAlert flags table. Flag 50 is a warning there.
//! - The length of a data set on LTO-2 (the same as LTO-1) and LTO-3: the
//!   Wikipedia article *Linear Tape-Open*. For LTO-4 and later the sources that
//!   were found disagree or round, so there is no size in gigabytes for them.
//! - The dump: `cmdhflto.c` of the Proxmark3 client, read for format facts
//!   only. It always saves 8,160 bytes (255 blocks). How many of them it read
//!   depends on the chip type, which is also in bytes 6 and 7 of block 0. On a
//!   type 1 chip (4 KB) it reads 101 blocks, so the dump is zeros from byte
//!   3,232 on. On a type 2 chip (8 KB) it reads 95, so the dump is zeros from
//!   byte 3,040 on. On any other chip it reads all 255, so a 16 KB memory is
//!   cut at byte 8,160.
//! - Real cartridges that these layouts were compared with: the traces of an
//!   LTO-1 and an LTO-4 cartridge in issues 1026 and 1048 of the Proxmark3
//!   repository. Both cartridges had not been used yet, so their unprotected
//!   page tables list no pages.
//!
//! # Blocks that the client did not read
//!
//! A zero that the client never read must not look like a value. So a block of
//! zeros past the last one that the client reads from the chip is left out of
//! the memory, and its bytes read as missing. The dump does
//! not mark such a block, so the template goes by the block's number, the chip
//! type and the zeros. A later block that has anything but zeros stays, since
//! some program did read it. When
//! block 0 or its chip type is missing, the limit is the lowest
//! one, 95 blocks. The memory on its own has no limit: another program may have
//! read all of it.
//!
//! # How pages are found
//!
//! The standard allows no unused bytes between pages and has the table's
//! entries in the order of the pages. The pages are read in that order, each
//! one as long as the distance to where the next entry says its page starts.
//! They are read one after another, rather than each placed at its address,
//! because the hex view of a joined stream has no names for placed fields.
//!
//! In a damaged table an address can be past the end, or lower than the one
//! before it, and two entries can have the same address. An address is used
//! only when the page there starts with the id the table gives it. Otherwise
//! the page is as long as its own length field says, and the next one follows.
//! A pad or defect entry with the same address as the next entry has no page.
//! Up to four such entries in a row are passed over. If there are more of them
//! further on, the list of pages ends there.
//! Each page starts after the one before it, so no damage makes a loop or two
//! pages over the same bytes. The wrong address is marked in the table.
//!
//! A page's layout is chosen by the id, version and length at its start, or by
//! the table's entry when those bytes are missing. Every question about bytes
//! that may be missing or unknown asks first whether they are there
//! ([`E::Readable`]), so one unread byte costs only the field it is in.
//!
//! A memory whose block 1 has no page table, or where it is missing, is read as
//! plain blocks, then `rest`.
//!
//! # CRCs
//!
//! Each CRC is declared as a checksum ([`Checksum::ReedSolomonLto`], ECMA-319,
//! 13.2), so a wrong one is marked:
//!
//! - A page table's CRC is over all its entries, and most pages end with a CRC
//!   over the rest of the page. The tape write pass has no CRC. The tape
//!   directory has one for each wrap section, over the 12 bytes before it.
//! - The LTO-2 tape directory has a CRC at byte 12 over the bytes before it,
//!   and one for each wrap, over the 24 bytes before it. ECMA-319 does not have
//!   this layout. Every one of these CRCs that the gist has is right.
//! - On the real LTO-4 cartridge, the unprotected page table starts with a pad
//!   entry for 0 bytes, and its CRC is right only without that entry. The
//!   table lists no pages. So in an unused table of that shape the CRC is
//!   checked over the entries after the first. With pages in the table, it is
//!   not known what the CRC covers, and it is not checked.
//! - A page CRC of 0 is not checked. The client saves zeros for the blocks it
//!   does not read, and in a memory without the JSON around it nothing marks
//!   them, so a page that it read half of has a CRC of 0.
//! - A page is not checked when the page table has another address for it and it
//!   does not start with a known page id. It may then not be a page at all.
//! - A CRC with bytes missing from the dump is not checked. The inspector says
//!   that it can't be, and why.
//!
//! # Not checked
//!
//! - A CRC in the 64-byte status page, the 96-byte usage information, or any
//!   page whose version or length is not known here. No source says what those
//!   CRCs cover.
//! - The CRC of an application specific page against a real cartridge. The gist
//!   leaves out the data of that page.
//! - 16 KB of memory for LTO-6 to LTO-8 and 32 KB for LTO-9. The LTO-9 size is
//!   in Wikipedia's *Linear Tape-Open* and in the README of `hp-tape-tools`.
//! - That chip type 3 is 16 KB. The client reads 8,160 bytes of it and names no
//!   size. Types 1 and 2 are 4 KB and 8 KB on the real LTO-1 and LTO-4
//!   cartridges.
//! - The unit of the maximum tape speed on LTO-5 and later.
//! - Any page of LTO-3 and later, but for the fields named above. A page whose
//!   version or length is not one of those above has its id and length, and the
//!   rest of it is bytes.
//! - This template against a file that the Proxmark3 client saved.
//!
//! An `lto` dump has no `Card` member, so nothing in the JSON repeats bytes of
//! the memory and no field has a `same_as`.

use std::sync::Arc;

use super::proxmark;
use crate::checksum::Checksum;
use crate::template::{Check, Covers, Endian::Big, Endian::Little, Expr as E, JsonSchema, Step, Template, Ty as T, Until, Valid};

pub(super) fn template(name: &str) -> Template {
    let block = |ty: T| JsonSchema::hex_or_dash("block", T::switch(E::SpaceSize.equal_to(E::lit(BLOCK)), vec![(1, ty)], wrong_size()));
    let blocks = JsonSchema { members: vec![("0".to_string(), Arc::new(block(block_0())))], ..JsonSchema::table("blocks", block(T::bytes(E::lit(BLOCK)))) };
    let schema = JsonSchema::object(Some("Proxmark3 dump"), vec![("blocks", blocks)]);
    let in_block_0 = |field: &str| E::json_member(&["json", "blocks"], E::lit(0), &[field]);
    let read = E::cond(E::bytes_in(in_block_0("bytes")).equal_to(E::lit(BLOCK)), in_block_0("blocks_read"), E::lit(TYPE_2_READ));
    let layout = memory();
    // The memory's own length goes with the limit, so that a 4 KB memory is
    // not 8,160 bytes long.
    let cases = vec![(TYPE_1_READ, joined(TYPE_1_READ, 4096, layout.clone())), (TYPE_2_READ, joined(TYPE_2_READ, 8192, layout.clone()))];
    proxmark::template(name, schema, T::switch(read, cases, proxmark::joined_blocks(BLOCK as u32, layout)))
}

/// How many blocks the Proxmark3 client reads of a type 1 and a type 2 chip.
const TYPE_1_READ: i128 = 101;
const TYPE_2_READ: i128 = 95;

/// Block 0 in the JSON, with the number of blocks that the client reads from
/// a chip of its type. Worked out here because the memory cannot be asked for
/// its own chip type before it is joined.
fn block_0() -> T {
    let kind = || E::PeekIn { at: Box::new(E::lit(6 * 8)), bits: 16, endian: Big };
    let read = E::cond(
        E::readable(E::lit(6), E::lit(2)),
        E::cond(kind().equal_to(E::lit(1)), E::lit(TYPE_1_READ), E::cond(kind().equal_to(E::lit(2)), E::lit(TYPE_2_READ), E::lit(255))),
        E::lit(TYPE_2_READ),
    );
    T::structure("Block0", vec![("bytes", T::bytes(E::lit(BLOCK))), ("blocks_read", T::computed(read))])
        .field_doc("blocks_read", "How many blocks the Proxmark3 client reads from a chip of this type. The client saves later blocks as zeros without reading them, so the memory shows them as missing. If the chip type is missing from the dump, this is 95, the lowest number.")
}

/// The memory joined from the dump's blocks, `len` bytes long, without the
/// blocks of zeros from block `read` on. See the module's "Blocks that the
/// client did not read".
fn joined(read: i128, len: i128, layout: T) -> T {
    let zeros = E::run(b"0").equal_to(E::lit(2 * BLOCK));
    let was_read = E::JsonKey(0).less_than(E::lit(read)).either(zeros.negate());
    // A place below 0 is no place, so the block is left out.
    let at = E::cond(was_read, E::JsonKey(0).mul(E::lit(BLOCK)), E::lit(-1));
    let from = vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()];
    T::stitched_at(from, at, Some(E::lit(BLOCK)), Some(E::lit(len)), layout)
}

/// The memory on its own, with no JSON around it.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory())
}

const BLOCK: i128 = 32;

/// Where the protected page table starts: ECMA-319, D.2.3.
const PROTECTED_TABLE: i128 = 36;

/// A page table with no end is read up to this many entries. ECMA-319's
/// example has 15.
const MAX_ENTRIES: i128 = 64;

/// Page ids with a meaning of their own: ECMA-319, table D.8.
const CARTRIDGE: i128 = 0x001;
const PAD: i128 = 0xFFC;
const DEFECT: i128 = 0xFFD;
const EMPTY: i128 = 0xFFE;
const END: i128 = 0xFFF;

const PAGE_IDS: &[(i128, &str)] = &[
    (CARTRIDGE, "cartridge manufacturer's information"),
    (0x002, "media manufacturer's information"),
    (0x101, "initialisation data"),
    (0x102, "tape write pass"),
    (0x103, "tape directory"),
    (0x104, "EOD information"),
    (0x105, "cartridge status and tape alert flags"),
    (0x106, "mechanism related data"),
    (0x107, "suspended append writes"),
    (0x108, "usage information 0"),
    (0x109, "usage information 1"),
    (0x10A, "usage information 2"),
    (0x10B, "usage information 3"),
    (0x200, "application specific data"),
    (PAD, "pad"),
    (DEFECT, "defect"),
    (EMPTY, "empty"),
    (END, "end of page table"),
];

/// How long each page is in ECMA-319, for a page whose length nothing in the
/// dump says.
const STANDARD_LENGTHS: &[(i128, i128)] = &[(0x102, 48), (0x103, 1552), (0x105, 32), (0x106, 384), (0x107, 128), (0x200, 1056)];

fn wrong_size() -> T {
    T::structure("WrongSize", vec![("bytes", T::bytes(E::Remaining))])
        .field_valid("bytes", Valid::Expr { expr: E::lit(0), msg: Some("A block should be 32 bytes (64 hex digits)".into()) })
}

// ---------------------------------------------------------------------------
// Reading bytes that may be missing

fn bits(bits: u32) -> T {
    T::UInt { bits, endian: Big }
}

/// Names for the values that a source names, and `other` for the rest, which
/// are not marked: later generations have values that no source was found for.
fn known(name: &str, inner: T, cases: &[(i128, &str)], other: &str) -> T {
    let mut named = T::enum_ranged(name, inner, cases, &[(0, 1, other)]);
    if let T::Enum { def, .. } = &mut named {
        Arc::make_mut(def).hex = true;
    }
    named
}

fn hex_u16() -> T {
    T::hex_number(T::u16(Big))
}

fn room(bytes: i128) -> E {
    E::Remaining.greater_or_equal(E::lit(bytes))
}

/// Whether the memory has the `len` bytes from address `at`.
fn have(at: E, len: i128) -> E {
    E::readable(at, E::lit(len))
}

/// The two bytes at address `at`.
fn word(at: E) -> E {
    E::PeekIn { at: Box::new(at.mul(E::lit(8))), bits: 16, endian: Big }
}

/// The page id in a word that has a page version and a page id, as a page
/// table's entry and a page's header both start with.
fn id_at(at: E) -> E {
    E::PeekIn { at: Box::new(at.mul(E::lit(8)).add(E::lit(4))), bits: 12, endian: Big }
}

fn one_of(value: E, of: &[i128]) -> E {
    of.iter().map(|&n| value.clone().equal_to(E::lit(n))).reduce(E::either).unwrap_or(E::lit(0))
}

// ---------------------------------------------------------------------------
// The memory

/// The whole memory.
fn memory() -> T {
    let paged = T::structure(
        "LtoMemory",
        vec![
            ("tag", tag()),
            ("chip", chip()),
            ("write_inhibit", write_inhibit()),
            ("protected", page_area("ProtectedPages")),
            ("unlisted", T::when(unprotected_is_further_on(), T::bytes(protected_end().sub(E::SpacePos)))),
            ("unprotected", T::when(table_starts_at(E::SpacePos), page_area("UnprotectedPages"))),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_doc("tag", "The cartridge's generation, from the cartridge type in the cartridge manufacturer's information page. If the dump does not have a known cartridge type, this is \"LTO cartridge\".")
    .field_doc("chip", "Block 0: the memory chip's own serial number, size and type.")
    .field_doc("protected", "The page table and pages written when the cartridge was made. Write-inhibited once the cartridge has been initialised.")
    .field_doc("unlisted", "Bytes between the last protected page and the unprotected page table that are in no page.")
    .field_doc("unprotected", "The page table and pages that tape drives update.")
    .field_doc("rest", "Bytes after the last page.");
    let no_table = T::structure(
        "LtoMemory",
        vec![
            ("tag", tag()),
            ("chip", T::when(room(BLOCK), chip())),
            ("blocks", T::repeat(T::bytes(E::lit(BLOCK)), Until::While(E::idx().less_than(E::lit(proxmark::MAX_BLOCKS)).both(room(BLOCK))))),
            ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
        ],
    )
    .field_elem_named_from("blocks", E::words("block {}", E::SpacePos.div(E::lit(BLOCK))))
    .field_doc("tag", "The generation is not known without the page table, so this is \"LTO cartridge\".")
    .field_doc("chip", "Block 0: the memory chip's own serial number, size and type.")
    .field_doc("blocks", "Blocks 1 onward, as bytes. The page table that says where the pages start should be at byte 36, and is missing or not readable.")
    .field_doc("rest", "Bytes after the last whole block.");
    // Sized, so that a field that fails does not fail the memory around it.
    T::sized(E::Remaining, T::switch(has_page_table(), vec![(1, paged)], no_table))
}

/// The entries of the protected page table that are in block 1: it has room
/// for seven words after the write-inhibit bytes, the last of them the CRC.
fn entries_in_block_1() -> impl DoubleEndedIterator<Item = i128> {
    (0..6).map(|i| PROTECTED_TABLE + 4 * i)
}

/// Whether block 1 has a page table: one entry for the cartridge
/// manufacturer's information, which every cartridge has, or the entry that
/// ends the table. Each entry is asked about on its own, so that a table with
/// an unknown byte is still found.
fn has_page_table() -> E {
    let entry = |at: i128| have(E::lit(at), 2).both(one_of(id_at(E::lit(at)), &[CARTRIDGE, END]));
    room(2 * BLOCK).both(entries_in_block_1().map(entry).reduce(E::either).unwrap())
}

/// Codes in the low byte of the cartridge type.
const GENERATIONS: &[(i128, &str)] = &[
    (0x01, "LTO-1"),
    (0x02, "LTO-2"),
    (0x04, "LTO-3"),
    (0x08, "LTO-4"),
    (0x10, "LTO-5"),
    (0x20, "LTO-6"),
    (0x40, "LTO-7"),
    (0x80, "LTO-8"),
    (0x81, "LTO-9"),
];

/// What `tag` is for a cleaning cartridge: the bit that says so in the type.
const CLEANING: i128 = 0x8000;

/// The cartridge's name, from the cartridge type at byte 22 of the cartridge
/// manufacturer's information, which is found through the protected page table.
/// Read from the bytes rather than from the page's fields, since the name comes
/// before them.
fn tag() -> T {
    let page = entries_in_block_1().rev().fold(E::lit(0), |rest, at| {
        let listed = have(E::lit(at), 4).both(id_at(E::lit(at)).equal_to(E::lit(CARTRIDGE)));
        E::cond(listed, word(E::lit(at + 2)), rest)
    });
    let there = have(page.clone(), 2).both(id_at(page.clone()).equal_to(E::lit(CARTRIDGE))).both(have(page.clone().add(E::lit(22)), 2));
    let code = || word(page.clone().add(E::lit(22)));
    let low = || code().and(E::lit(0xFF));
    let generations: Vec<i128> = GENERATIONS.iter().map(|&(code, _)| code).collect();
    let kind = E::cond(code().and(E::lit(CLEANING)), E::lit(CLEANING), E::cond(one_of(low(), &generations), low(), E::lit(0)));
    let mut names = vec![(0, "LTO cartridge".to_string()), (CLEANING, "LTO cleaning cartridge".to_string())];
    names.extend(GENERATIONS.iter().map(|(code, name)| (*code, format!("{name} cartridge"))));
    let names: Vec<_> = names.iter().map(|(code, name)| (*code, name.as_str())).collect();
    T::enumeration("LtoCartridge", T::computed(E::cond(there, kind, E::lit(0))), &names)
}

/// Block 0: ECMA-319, D.2.1.
fn chip() -> T {
    let byte = |n: i128| E::PeekIn { at: Box::new(E::lit(n * 8)), bits: 8, endian: Big };
    let xor = byte(0).bit_xor(byte(1)).bit_xor(byte(2)).bit_xor(byte(3));
    T::structure(
        "CartridgeMemoryChip",
        vec![
            ("serial_number", T::hex_number(T::u32(Little))),
            ("check_byte", T::hex_number(T::u8())),
            ("size_kb", T::u8()),
            ("type", known("ChipType", T::u16(Big), &[(1, "4 KB"), (2, "8 KB"), (3, "16 KB")], "type with no known name")),
            ("manufacturer_data", T::bytes(E::lit(24))),
        ],
    )
    .field_valid("check_byte", Valid::Expr { expr: E::This.equal_to(xor), msg: Some("The check byte is not the XOR of the four serial number bytes".into()) })
    .field_doc("serial_number", "The memory chip's serial number, low byte first. The top 4 bits are the chip manufacturer's number. The Proxmark3 client prints the same 4 bytes in the order they are stored. The cartridge has a serial number of its own, in the cartridge manufacturer's information page.")
    .field_doc("check_byte", "The four serial number bytes XORed together.")
    .field_doc("size_kb", "Size of the memory in units of 1,024 bytes: 4 for LTO-1 to LTO-3, 8 for LTO-4 and LTO-5, 16 for LTO-6 to LTO-8, 32 for LTO-9.")
    .field_doc("type", "Number for the type of memory chip. Type 1 has 4 KB, type 2 has 8 KB and type 3 has 16 KB.")
    .field_doc("manufacturer_data", "Data whose meaning is defined by the chip's manufacturer, not by ECMA-319.")
}

/// The first 4 bytes of block 1: ECMA-319, D.2.2.
fn write_inhibit() -> T {
    T::structure(
        "WriteInhibit",
        vec![
            ("last_inhibited_block", T::u8()),
            ("block_1_protected", T::enumeration_hex("Block1Protected", T::u8(), &[(0, "no, cartridge not initialised"), (1, "yes, cartridge initialised")])),
            ("reserved", T::bytes(E::lit(2))),
        ],
    )
    .field_doc("last_inhibited_block", "Number of the last write-inhibited block. Blocks 0 through this number cannot be written.")
    .field_doc("block_1_protected", "Whether block 1 is write-inhibited. Block 1 contains this field and the protected page table.")
}

// ---------------------------------------------------------------------------
// Page tables

/// The address of the page table's entry `i`, asked by a field beside
/// `entries` or inside one of its pages.
fn entry(i: E) -> E {
    E::start_of(E::elem("entries", i))
}

/// Whether the page table has an entry `i`.
fn listed(i: E) -> E {
    i.less_than(E::len_of("entries"))
}

/// Whether the dump has entry `i`'s page version and page id.
fn have_id(i: E) -> E {
    listed(i.clone()).both(have(entry(i), 2))
}

/// Whether the dump has entry `i`'s start address, and what it is.
fn have_start(i: E) -> E {
    listed(i.clone()).both(have(entry(i).add(E::lit(2)), 2))
}

fn start(i: E) -> E {
    word(entry(i).add(E::lit(2)))
}

/// Whether the page at address `at` starts with the word that entry `i` has.
fn is_page_of(at: E, i: E) -> E {
    have(at.clone(), 2).both(have_id(i.clone())).both(word(at).equal_to(word(entry(i))))
}

/// Whether entry `i` has one of these page ids.
fn entry_is(i: E, ids: &[i128]) -> E {
    have_id(i.clone()).both(one_of(id_at(entry(i)), ids))
}

/// Whether the four bytes before this place are the entry that ends a page
/// table.
fn after_the_end() -> E {
    let before = || E::SpacePos.sub(E::lit(4));
    have(before(), 2).both(id_at(before()).equal_to(E::lit(END)))
}

/// A page table and its pages: the entries, the CRC, then each page in turn.
fn page_area(name: &str) -> T {
    // Asked where the next entry would start, so the table started `idx`
    // entries back.
    let table = || E::SpacePos.sub(E::idx().mul(E::lit(4)));
    // Four bytes before the first page, where the CRC is. Looked for as well
    // as the entry that ends the table, which can be damaged or unread.
    let first_page = || word(table().add(E::lit(2)));
    // The entry's page has no header to compare with it, or there is no page.
    let headerless = one_of(id_at(table()), &[PAD, DEFECT, EMPTY]);
    let at_crc = have(table(), 4)
        .both(E::SpacePos.add(E::lit(4)).equal_to(first_page()))
        .both(have(first_page(), 2).negate().either(headerless).either(word(first_page()).equal_to(word(table()))));
    let ended = E::idx().greater_than(E::lit(0)).both(after_the_end().either(at_crc));
    let another = E::idx().less_than(E::lit(MAX_ENTRIES)).both(room(4)).both(ended.negate());
    let gap = || start(E::lit(0)).sub(E::SpacePos);
    let before_first = have_start(E::lit(0)).both(E::SpacePos.add(E::lit(4)).equal_to(start(E::lit(0))));
    let has_gap = have_start(E::lit(0)).both(gap().greater_than(E::lit(0))).both(is_page_of(start(E::lit(0)), E::lit(0)));
    let has_empty_pads = first_empty_pad().less_than(E::lit(MAX_ENTRIES));
    // See "CRCs" in the module doc.
    // A table that is cut short has no CRC. `size_of` can't be asked, because
    // it fails when the CRC is missing from the dump.
    let has_crc = || E::start_of(E::field("gap")).greater_than(E::start_of(E::field("crc")));
    let first_is_empty_pad = || is_empty_pad(E::lit(0));
    let unused = entry_is(E::lit(1), &[EMPTY, END]).either(entry_is(E::lit(2), &[EMPTY, END]));
    let without_first = Check::of(Checksum::ReedSolomonLto, Covers::Run { at: E::lit(4), len: E::size_of("entries").sub(E::lit(4)) });
    T::structure(
        name,
        vec![
            ("entries", T::repeat(page_entry(), Until::While(another))),
            ("empty_pads", T::when(has_empty_pads.clone(), empty_pads())),
            ("crc", T::when(after_the_end().either(before_first).both(room(4)), crc())),
            ("gap", T::when(has_gap, T::bytes(gap()))),
            ("pages", T::switch(has_empty_pads, vec![(1, pages(after_empty_pads))], pages(E::idx))),
        ],
    )
    .field_doc("entries", "The page table: the id and start address of each page, in the order the pages are stored.")
    .field_doc("empty_pads", "Pad or defect entries without a page. Each has the same start address as the next entry, so its page would have 0 bytes.")
    .field_check("crc", crc_over(E::size_of("entries")).only_when(has_crc().both(first_is_empty_pad().negate())))
    .field_check("crc", without_first.only_when(has_crc().both(first_is_empty_pad()).both(unused)))
    .field_doc("crc", "Check bytes of the page table: a Reed-Solomon code over its entries.")
    .field_doc("gap", "Bytes between the page table and the first page.")
    .field_doc("pages", "The pages that the page table lists, in the same order.")
}

/// One entry of a page table: ECMA-319, table D.7.
///
/// The start address is marked when it is lower than the entry before has, or,
/// in the first entry, when it is inside the table. Equal is allowed, since
/// empty entries have the address of the table's end.
fn page_entry() -> T {
    // Where this entry's address is, and the address of the entry before.
    let here = || E::start_of(E::field("page_version"));
    let before = || here().sub(E::lit(2));
    let lowest = E::cond(E::idx(), E::cond(have(before(), 2), word(before()), E::lit(0)), here().add(E::lit(8)));
    // Byte 5 of block 0. A dump can be shorter than the memory, and an address
    // past the end of the dump is then not wrong.
    let size = || E::PeekIn { at: Box::new(E::lit(5 * 8)), bits: 8, endian: Big };
    let memory_bytes = E::cond(have(E::lit(5), 1).both(size()), size().mul(E::lit(1024)), E::lit(1 << 16));
    T::structure("PageTableEntry", vec![("page_version", bits(4)), ("page_id", page_id()), ("start", hex_u16())])
        .named_by("page_id")
        .field_valid(
            "start",
            Valid::Expr {
                expr: E::This.less_than(lowest).negate().both(E::This.less_or_equal(memory_bytes)),
                msg: Some("Start address is lower than the previous entry's start address, or past the end of the memory".into()),
            },
        )
        .field_doc("page_version", "Version of the page's layout. 0 in ECMA-319. Later LTO generations have pages with higher versions.")
        .field_doc("start", "Address of the page's first byte. In an empty entry, and in the entry named \"end of page table\", this is the address after the last page.")
        .counted_as("entry")
}

fn page_id() -> T {
    known("PageId", bits(12), PAGE_IDS, "page with no known name")
}

/// Every CRC of the cartridge memory: ECMA-319, 13.2.
fn crc() -> T {
    T::hex_number(T::u32(Big))
}

/// What a CRC is checked against: the first `len` bytes of its structure.
fn crc_over(len: E) -> Check {
    Check::of(Checksum::ReedSolomonLto, Covers::Run { at: E::lit(0), len })
}

/// Whether the CRC beside this place is anything but 0. A client that stops
/// reading early saves zeros for the rest of a page, so 0 is taken for a CRC
/// that is not there. A CRC that is missing from the dump counts as there, and
/// the check then says why it can't be made.
fn crc_is_there() -> E {
    let at = || E::start_of(E::field("crc"));
    E::cond(have(at(), 4), E::PeekIn { at: Box::new(at().mul(E::lit(8))), bits: 32, endian: Big }.not_equal(E::lit(0)), E::lit(1))
}

/// Where the protected page table's last entry says the unprotected page table
/// starts, or 0 when block 1 has no such entry that can be read.
fn protected_end() -> E {
    entries_in_block_1().rev().fold(E::lit(0), |rest, at| {
        let last = have(E::lit(at), 4).both(id_at(E::lit(at)).equal_to(E::lit(END)));
        E::cond(last, word(E::lit(at + 2)), rest)
    })
}

fn unprotected_is_further_on() -> E {
    protected_end().greater_than(E::SpacePos).both(table_starts_at(protected_end()))
}

/// Whether an unprotected page table seems to start at address `at`: one of a
/// few entries has the id of an unprotected page, or is empty or the end, and
/// an address after the table. The entries asked about are in two blocks, so
/// that a missing block does not hide the table.
fn table_starts_at(at: E) -> E {
    let entry = |i: i128| {
        let e = || at.clone().add(E::lit(4 * i));
        let id = || id_at(e());
        let unprotected = id().shr(E::lit(8)).equal_to(E::lit(1)).either(one_of(id(), &[0x200, PAD, DEFECT, EMPTY, END]));
        have(e(), 4).both(unprotected).both(word(e().add(E::lit(2))).greater_than(at.clone().add(E::lit(4 * i))))
    };
    [0, 1, 2, 8, 9, 10].into_iter().map(entry).reduce(E::either).unwrap()
}

// ---------------------------------------------------------------------------
// Pages

/// Page ids that a page has at its own start. A pad or defect page has no
/// header.
fn is_page_id(id: E) -> E {
    let ids: Vec<i128> = PAGE_IDS.iter().map(|&(id, _)| id).filter(|&id| id < PAD).collect();
    one_of(id, &ids)
}

/// Whether entry `i` is for a pad or defect page of 0 bytes: the next entry has
/// the same start address. The factory page table of an LTO-4 cartridge starts
/// with one.
fn is_empty_pad(i: E) -> E {
    let next = || i.clone().add(E::lit(1));
    entry_is(i.clone(), &[PAD, DEFECT]).both(have_start(i.clone())).both(have_start(next())).both(start(i.clone()).equal_to(start(next())))
}

/// The number of the first such entry, or [`MAX_ENTRIES`] when there is none.
/// The entries are halved each time to keep the expression shallow.
fn first_empty_pad() -> E {
    fn among(from: i128, to: i128) -> E {
        if to - from > 1 {
            let mid = (from + to) / 2;
            return among(from, mid).at_most(among(mid, to));
        }
        E::cond(is_empty_pad(E::lit(from)), E::lit(from), E::lit(MAX_ENTRIES))
    }
    among(0, MAX_ENTRIES)
}

/// Which entries those are. They are taken to be one after another, up to four
/// of them. If there are more further on, `pages` ends before them.
fn empty_pads() -> T {
    let another = |i: i128, rest: E| E::cond(is_empty_pad(E::field("first_entry").add(E::lit(i))), E::lit(1).add(rest), E::lit(0));
    let count = E::lit(1).add(another(1, another(2, another(3, E::lit(0)))));
    T::structure("EmptyPads", vec![("first_entry", T::computed(first_empty_pad())), ("count", T::computed(count))])
        .field_doc("first_entry", "Number of the first pad or defect entry without a page. Entry numbers start at 0.")
        .field_doc("count", "How many pad or defect entries without a page there are, one after another.")
}

/// The entry of the page at this place, in a table that has empty pads.
fn after_empty_pads() -> E {
    let first = E::within(&["empty_pads", "first_entry"]);
    E::idx().add(E::cond(E::idx().less_than(first), E::lit(0), E::within(&["empty_pads", "count"])))
}

/// The pages, where `i` is the number of the entry for the page at this place.
fn pages(i: fn() -> E) -> T {
    let here = page_here(i).both(is_empty_pad(i()).negate());
    T::repeat(T::sized(page_bytes(i), page(i)), Until::While(here))
}

/// Whether the page table has another page, asked where it would start. Where
/// the entry's page id is unknown, the page's own header or the next entry has
/// to say it is one.
fn page_here(i: fn() -> E) -> E {
    let second = || word(E::SpacePos.add(E::lit(2)));
    // Empty entries all have the address after the last page, so an address
    // further on in the next entry means that this one is a page.
    let next = i().add(E::lit(1));
    let page_after = have_start(next.clone()).both(start(next).greater_than(E::SpacePos));
    // The start of a page table looks like a page header. But its second word
    // is the address of a page with the same id as its first.
    let a_table = have(second(), 2).both(word(second()).equal_to(word(E::SpacePos)));
    let header = have(E::SpacePos, 4).both(is_page_id(id_at(E::SpacePos))).both(second().greater_or_equal(E::lit(32))).both(a_table.negate());
    listed(i()).both(E::Remaining).both(E::cond(have_id(i()), entry_is(i(), &[EMPTY, END]).negate(), header.either(page_after)))
}

/// How many bytes the page at this place has. See the module's
/// "How pages are found".
fn page_bytes(i: fn() -> E) -> E {
    let next = || i().add(E::lit(1));
    let further_on = || have_start(next()).both(start(next()).greater_than(E::SpacePos));
    let to_next = || start(next()).sub(E::SpacePos);
    let own = || word(E::SpacePos.add(E::lit(2)));
    let own_is_right = have(E::SpacePos, 4).both(is_page_id(id_at(E::SpacePos))).both(own().greater_or_equal(E::lit(32)));
    let standard = STANDARD_LENGTHS.iter().fold(E::lit(64), |rest, &(id, len)| E::cond(entry_is(i(), &[id]), E::lit(len), rest));
    let len = E::cond(further_on().both(is_page_of(start(next()), next())), to_next(), E::cond(own_is_right, own(), E::cond(further_on(), to_next(), standard)));
    len.at_most(E::Remaining)
}

/// The number a page's layout is chosen by: its version and id, and its length.
fn layout(version: i128, id: i128, len: i128) -> i128 {
    (version << 12 | id) << 16 | len
}

/// One page, in exactly its own bytes.
fn page(i: fn() -> E) -> T {
    let listed_as = || E::cond(have_id(i()), word(entry(i())), E::lit(0));
    let has_header = have(E::SpacePos, 2).both(is_page_id(id_at(E::SpacePos)));
    let blank = have(E::SpacePos, 4).both(E::peek(32, Big).equal_to(E::lit(0)));
    // A page with nothing in the dump is bytes too, since it could not say its
    // own name. Asked of its start, middle and end.
    let last = || E::Remaining.sub(E::lit(4));
    let nothing = [E::lit(0), last().div(E::lit(2)), last()].into_iter().map(|at| have(E::SpacePos.add(at), 4).negate()).reduce(E::both).unwrap();
    let headless = room(4).negate().either(entry_is(i(), &[PAD, DEFECT])).either(blank).either(nothing);
    // The source for the 96-byte usage information and the 64-byte status page
    // goes by the page's length, not its version, so those two are looked up
    // as version 0.
    let first_word = || E::cond(has_header.clone(), word(E::SpacePos), listed_as());
    let id = || first_word().and(E::lit(0xFFF));
    let usage_ids: Vec<i128> = (0x108..=0x10B).collect();
    let any_version = E::Remaining.equal_to(E::lit(96)).both(one_of(id(), &usage_ids)).either(E::Remaining.equal_to(E::lit(64)).both(id().equal_to(E::lit(0x105))));
    let on = E::cond(headless, E::lit(0), E::cond(any_version, id(), first_word()).mul(E::lit(1 << 16)).add(E::Remaining));
    let no_header = T::structure("PageBytes", vec![("listed_as", known("PageId", T::computed(listed_as().and(E::lit(0xFFF))), PAGE_IDS, "page with no known name")), ("bytes", T::bytes(E::Remaining))])
        .named_by("listed_as")
        .field_doc("listed_as", "The page id in this page's entry in the page table.")
        .field_doc("bytes", "The page's bytes. They do not start with a page header, or all of them are missing from the dump.");
    let mut cases = vec![
        (0, no_header),
        (layout(0, CARTRIDGE, 64), cartridge_manufacturer()),
        (layout(1, CARTRIDGE, 64), cartridge_manufacturer()),
        (layout(0, 0x002, 64), media_manufacturer()),
        (layout(0, 0x101, 64), initialisation()),
        (layout(0, 0x102, 48), write_pass()),
        (layout(0, 0x103, 1552), directory()),
        (layout(1, 0x103, 1808), directory_v1()),
        (layout(0, 0x104, 64), eod()),
        (layout(0, 0x105, 32), status()),
        (layout(0, 0x106, 384), mechanism()),
        (layout(0, 0x107, 128), suspended_appends()),
        (layout(0, 0x200, 1056), application()),
    ];
    cases.extend((0x108..=0x10B).map(|id| (layout(0, id, 64), usage())));
    cases.push((layout(0, 0x105, 64), status_64()));
    cases.extend(usage_ids.iter().map(|&id| (layout(0, id, 96), usage_96())));
    let other = page_of("Page", vec![("data", T::bytes(E::Remaining))]).field_doc("data", "The rest of the page. The meaning of these bytes is not known for a page of this version and length.");
    // Case 0 has no page header to check.
    let cases = cases.into_iter().map(|(on, ty)| (on, if on == 0 { ty } else { checked(ty, i) })).collect();
    T::switch(on, cases, checked(other, i))
}

/// A page with its CRC checked, and its version, id and length compared with
/// its entry in the page table. No change to a page without a header.
fn checked(page: T, i: fn() -> E) -> T {
    let next = || i().add(E::lit(1));
    let listed_id = E::cond(have_id(i()), id_at(entry(i())), E::This);
    let distance = || start(next()).sub(start(i()));
    let overlaps = have_start(i()).both(have_start(next())).both(distance().greater_than(E::lit(0))).both(E::This.greater_than(distance()));
    // With a damaged page table, this may not be where a page starts, and then
    // the CRC would be marked wrong for no reason. So the CRC is checked only
    // when the table has this address or the page starts with a known id.
    let here = || E::start_of(E::field("page_version"));
    let placed = have_start(i()).both(start(i()).equal_to(here())).either(have(here(), 2).both(is_page_id(id_at(here()))));
    let listed_version = E::cond(have_id(i()), word(entry(i())).shr(E::lit(12)), E::This);
    // Some pages have no CRC, and for some no source says what it covers.
    let has_crc = matches!(&page, T::Struct(s) if s.has_field("crc"));
    let page = if has_crc { page.field_check("crc", crc_over(E::start_of(E::field("crc")).sub(here())).only_when(crc_is_there().both(placed))) } else { page };
    page.field_valid("page_version", Valid::Expr { expr: E::This.equal_to(listed_version), msg: Some("The page table has a different page version for this page".into()) })
        .field_valid("page_id", Valid::Expr { expr: E::This.equal_to(listed_id), msg: Some("The page table has a different page id for this page".into()) })
        .field_valid("page_length", Valid::Expr { expr: overlaps.negate(), msg: Some("Page length is more than the distance to the next start address in the page table".into()) })
}

/// A page with these fields after its id and length.
fn page_of(name: &str, fields: Vec<(&str, T)>) -> T {
    let mut all = vec![("page_version", bits(4)), ("page_id", page_id()), ("page_length", T::u16(Big))];
    all.extend(fields);
    T::structure(name, all)
        .named_by("page_id")
        .field_doc("page_length", "Length of the page in bytes, including the page id and CRC.")
}

/// The same, for a page that ends with a CRC.
fn page_with_crc(name: &str, mut fields: Vec<(&str, T)>) -> T {
    fields.push(("crc", crc()));
    page_of(name, fields).field_doc("crc", "Check bytes of the page: a Reed-Solomon code over all the bytes before it.")
}

/// Text in a field of `len` bytes. It is padded with spaces, and the standard
/// has all zeros where there is no text.
fn text(len: i128) -> T {
    let zeros = have(E::SpacePos, 1).both(E::peek(8, Big).equal_to(E::lit(0)));
    T::switch(zeros, vec![(1, T::utf8_padded(E::lit(len), 0))], T::utf8_padded(E::lit(len), b' '))
}

/// How many of the next `len` bytes are text, without the spaces and zeros
/// after it. All of them when some cannot be read.
///
/// The end is the highest of a number for each byte, halving the bytes each
/// time, because an expression nested 48 deep would take too much stack.
fn trimmed(len: i128) -> E {
    fn end(from: i128, to: i128) -> E {
        if to - from > 1 {
            let mid = (from + to) / 2;
            return end(from, mid).at_least(end(mid, to));
        }
        let byte = || E::peek_at(E::lit(from * 8), 8, Big);
        E::cond(one_of(byte(), &[0, i128::from(b' ')]), E::lit(0), E::lit(to))
    }
    E::cond(have(E::SpacePos, len), end(0, len), E::lit(len))
}

/// ECMA-319, table D.11.
fn cartridge_manufacturer() -> T {
    let mut types = vec![(CLEANING, "cleaning cartridge".to_string())];
    for &(code, name) in GENERATIONS {
        types.push((code, name.to_string()));
        types.push((code | CLEANING, "cleaning cartridge".to_string()));
        // There is no WORM cartridge before LTO-3.
        if code > 2 {
            types.push((code | 0x2000, format!("{name} WORM")));
        }
    }
    let types: Vec<_> = types.iter().map(|(code, name)| (*code, name.as_str())).collect();
    page_with_crc(
        "CartridgeManufacturersInformation",
        vec![
            ("manufacturer", text(8)),
            ("cartridge_serial_number", text(10)),
            ("cartridge_type", known("CartridgeType", T::u16(Big), &types, "type with no known name")),
            ("date_of_manufacture", text(8)),
            ("tape_length", T::u16(Big)),
            ("tape_length_m", T::computed_real(E::field("tape_length").div(E::real(4.0)))),
            ("tape_thickness", T::u16(Big)),
            ("empty_reel_inertia", T::u16(Big)),
            ("hub_radius", T::u16(Big)),
            ("full_reel_radius", T::u16(Big)),
            ("maximum_tape_speed", T::u16(Big)),
            ("licence_code", text(4)),
            ("manufacturer_data", T::bytes(E::lit(12))),
        ],
    )
    .field_doc("manufacturer", "The cartridge manufacturer's vendor code.")
    .field_doc("cartridge_serial_number", "The cartridge's serial number, given by its manufacturer.")
    .field_doc("cartridge_type", "The tape in the cartridge: its LTO generation, and whether it is a cleaning or WORM (write once, read many) cartridge.")
    .field_doc("date_of_manufacture", "Year, month and day (YYYYMMDD) that the cartridge memory was first programmed.")
    .field_doc("tape_length", "Nominal length of the tape in units of 0.25 m.")
    .field_doc("tape_length_m", "Nominal length of the tape in metres.")
    .field_doc("tape_thickness", "Nominal thickness of the tape in units of 1/1,024 micrometre. 9,114 for LTO-1, which is 8.9 micrometres.")
    .field_doc("empty_reel_inertia", "Nominal inertia of the empty reel in units of 1/256 x 10^-6 kg m^2.")
    .field_doc("hub_radius", "Nominal radius of the reel's hub in units of 1/1,024 mm. 22,528 is 22 mm.")
    .field_doc("full_reel_radius", "Nominal radius of the full reel in units of 1/1,024 mm.")
    .field_doc("maximum_tape_speed", "The highest speed the tape can be used at, in mm/s. The unit is not confirmed for LTO-5 and later.")
    .field_doc("licence_code", "Text agreed between companies that exchange tapes. ECMA-319 does not define it.")
    .field_doc("manufacturer_data", "Data whose meaning is defined by the cartridge's manufacturer, not by ECMA-319.")
}

/// ECMA-319, table D.12.
fn media_manufacturer() -> T {
    let padding = || E::lit(48).sub(E::size_of("servowriter_manufacturer"));
    page_with_crc("MediaManufacturersInformation", vec![("servowriter_manufacturer", T::utf8(trimmed(48))), ("padding", T::when(padding(), T::bytes(padding()))), ("reserved", T::bytes(E::lit(8)))])
        .field_doc("servowriter_manufacturer", "The manufacturer text that is also encoded in the tape's servo tracks, which were written when the tape was made.")
        .field_doc("padding", "The spaces or zeros that fill the rest of the 48 bytes for the servowriter manufacturer.")
}

/// ECMA-319, table D.13.
fn initialisation() -> T {
    let position = || T::u32(Big);
    page_with_crc(
        "InitialisationData",
        vec![
            ("drive_manufacturer", text(8)),
            ("drive_id", text(10)),
            ("format_type", known("TapeFormat", T::u16(Big), &GENERATIONS[..2], "format with no known name")),
            ("lp1_position", position()),
            ("lp2_position", position()),
            ("lp3_position", position()),
            ("lp4_position", position()),
            ("lp5_position", position()),
            ("lp6_position", position()),
            ("reserved", T::bytes(E::lit(12))),
        ],
    )
    .field_doc("drive_manufacturer", "Vendor code of the drive that last initialised the tape.")
    .field_doc("drive_id", "Identifier of the drive that last initialised the tape, usually its serial number.")
    .field_doc("format_type", "Format of the data on the tape.")
    .field_doc("lp1_position", "Longitudinal position of logical point 1, about 7 m from the start of the tape. Positions are in units of 7.2 mm.")
    .field_doc("lp2_position", "Longitudinal position of logical point 2, the start of the calibration region, in units of 7.2 mm.")
    .field_doc("lp3_position", "Longitudinal position of logical point 3, the start of the user data region, in units of 7.2 mm.")
    .field_doc("lp4_position", "Longitudinal position of logical point 4, the current end of the user data region, in units of 7.2 mm.")
    .field_doc("lp5_position", "Longitudinal position of logical point 5, the furthest that the user data region can reach, in units of 7.2 mm.")
    .field_doc("lp6_position", "Longitudinal position of logical point 6, the end of the reverse servo acquisition region, in units of 7.2 mm.")
}

/// ECMA-319, table D.16.
fn write_pass() -> T {
    page_of("TapeWritePass", vec![("reserved", T::bytes(E::lit(12))), ("parts", T::array(T::u32(Big), E::lit(8))), ("tape_write_pass", T::computed(E::sum_of("parts")))])
        .field_doc("parts", "Eight numbers whose sum is the tape write pass.")
        .field_doc("tape_write_pass", "The highest write pass number recorded on the tape. Calculated as the sum of the eight numbers in parts.")
}

/// ECMA-319, tables D.17 and D.18.
fn directory() -> T {
    let section = T::structure("WrapSection", vec![("data_set_id", T::unset_int_named(T::u32(Big), 0xFFFF_FFFF, "none")), ("record_count", T::u32(Big)), ("file_mark_count", T::u32(Big)), ("crc", crc())])
        .field_doc("data_set_id", "The last data set written in this wrap section. 0xFFFFFFFF (none) means the wrap section has no valid data set, and the counts beside this field have no meaning.")
        .field_doc("record_count", "Number of records that start in this wrap section.")
        .field_doc("file_mark_count", "Number of file marks in this wrap section.")
        .field_check("crc", crc_over(E::lit(12)).only_when(wrap_is_checked()))
        .field_doc("crc", "Check bytes of this wrap section's entry: a Reed-Solomon code over the 12 bytes before it.")
        .counted_as("wrap section");
    page_of("TapeDirectory", vec![("fid_write_pass", T::u32(Big)), ("reserved", T::bytes(E::lit(8))), ("wrap_sections", T::array(section, E::lit(96)))])
        .field_doc("fid_write_pass", FID_WRITE_PASS)
        .field_doc("wrap_sections", "What is written in each wrap section (half of a wrap), in order from the beginning of the tape.")
}

/// Whether the CRC of an entry in the tape directory can be checked: it is
/// there, and the page does not start with something other than a directory.
fn wrap_is_checked() -> E {
    let page = || E::start_of(E::field("page_version"));
    crc_is_there().both(have(page(), 2).negate().either(id_at(page()).equal_to(E::lit(0x103))))
}

const FID_WRITE_PASS: &str = "Probably the tape write pass in which the FID (format identification data set) was written. ECMA-319 lists this field without a definition.";

/// The tape directory of an LTO-2 cartridge: see the module doc.
fn directory_v1() -> T {
    let wrap = T::structure("Wrap", vec![("values", T::array(T::hex_number(T::u32(Big)), E::lit(6))), ("crc", crc())])
        .field_doc("values", "Six numbers whose meanings are not documented. They are 0xFFFFFFFF or 0 for a wrap that has not been written.")
        .field_check("crc", crc_over(E::lit(24)).only_when(wrap_is_checked()))
        .field_doc("crc", "Check bytes of this wrap's entry: a Reed-Solomon code over the 24 bytes before it.")
        .counted_as("wrap");
    page_of("TapeDirectory", vec![("fid_write_pass", T::u32(Big)), ("unknown", T::bytes(E::lit(4))), ("crc", crc()), ("wraps", T::array(wrap, E::lit(64)))])
        .field_doc("fid_write_pass", FID_WRITE_PASS)
        .field_doc("crc", "Check bytes of the first 12 bytes of the page: a Reed-Solomon code.")
        .field_doc("wraps", "One entry for each of an LTO-2 tape's 64 wraps.")
}

/// ECMA-319, table D.19.
fn eod() -> T {
    page_with_crc(
        "EodInformation",
        vec![
            ("tape_write_pass", T::u32(Big)),
            ("thread_count", T::u32(Big)),
            ("record_count", T::UInt { bits: 48, endian: Big }),
            ("file_mark_count", T::UInt { bits: 48, endian: Big }),
            ("data_set_number", T::u32(Big)),
            ("wrap_section", T::u32(Big)),
            (
                "validity",
                T::enumeration("EodValidity", T::u16(Big), &[(0, "position of EOD is unknown"), (1, "position of EOD is valid"), (2, "backup in progress, no EOD on the tape"), (3, "backup failed, EOD not written")]),
            ),
            ("first_cq_set", T::u16(Big)),
            ("position", T::u32(Big)),
            ("reserved", T::bytes(E::lit(20))),
        ],
    )
    .field_doc("tape_write_pass", "Tape write pass when EOD (end of data) was last written.")
    .field_doc("thread_count", "How many times the cartridge had been loaded when EOD was written.")
    .field_doc("record_count", "Number of records on the tape before EOD.")
    .field_doc("file_mark_count", "Number of file marks on the tape before EOD.")
    .field_doc("data_set_number", "Number of the EOD data set.")
    .field_doc("wrap_section", "Number of the wrap section that EOD is in, from 0.")
    .field_doc("validity", "Whether the position of EOD in this page is valid. During a backup, and after a failed backup, the other fields describe a data set that is not the EOD data set.")
    .field_doc("first_cq_set", "Absolute number of the first CQ set (codeword quad set) in the EOD data set.")
    .field_doc("position", "Longitudinal position at which EOD was written, in units of 7.2 mm.")
}

/// TapeAlert flags by number. See the module doc for which manual each is from.
const TAPE_ALERTS: &[(u32, &str)] = &[
    (1, "severe trouble reading"),
    (2, "severe trouble writing"),
    (3, "hard error"),
    (4, "media performance degraded, data at risk"),
    (5, "read failure, tape or drive faulty"),
    (6, "write failure, tape or drive faulty"),
    (7, "end of media life"),
    (8, "not data grade"),
    (9, "write-protected"),
    (10, "unload prevented"),
    (11, "cleaning cartridge loaded"),
    (12, "unsupported format"),
    (13, "tape snapped or damaged, can be ejected"),
    (14, "tape snapped or damaged, can't be ejected"),
    (15, "cartridge memory chip failed"),
    (16, "forced eject"),
    (17, "read-only format"),
    (18, "tape directory corrupted"),
    (19, "nearing end of media life"),
    (20, "clean the drive now"),
    (21, "clean the drive soon"),
    (22, "cleaning cartridge used up"),
    (23, "invalid cleaning cartridge"),
    (26, "cooling fan failure"),
    (29, "preventive maintenance needed"),
    (30, "hardware fault, reset needed"),
    (31, "hardware fault"),
    (32, "interface fault"),
    (33, "eject and reload the tape"),
    (34, "firmware download failed"),
    (35, "drive humidity problem"),
    (36, "drive temperature problem"),
    (37, "drive voltage problem"),
    (38, "drive failure predicted"),
    (39, "diagnostics required"),
    (49, "native capacity reduced"),
    (50, "lost media statistics"),
    (51, "tape directory invalid at unload"),
    (52, "system area write failure"),
    (53, "system area read failure"),
    (55, "loading failure"),
    (56, "unload failure"),
    (58, "drive firmware fault"),
    (59, "WORM integrity check failed"),
    (60, "WORM overwrite attempted"),
];

const THREAD_COUNT: &str = "How many times the cartridge has been loaded: the number of times a drive pulled the tape out by its leader pin.";

/// ECMA-319, table D.14.
fn status() -> T {
    let alerts: Vec<_> = TAPE_ALERTS.iter().map(|&(flag, name)| (64 - flag, name)).collect();
    page_with_crc(
        "CartridgeStatus",
        vec![
            ("tape_alert_flags", T::flags("TapeAlert", T::u64(Big), &alerts)),
            ("thread_count", T::u32(Big)),
            ("cartridge_status", T::enumeration("UnloadStatus", T::u16(Big), &[(0, "unloaded normally"), (1, "not unloaded normally, drive was not writing"), (2, "not unloaded normally, drive was writing")])),
            ("reserved", T::bytes(E::lit(10))),
        ],
    )
    .field_doc("tape_alert_flags", "Warnings and errors that the drive reported since the cartridge was last loaded. Flag 1 is the highest bit.")
    .field_doc("thread_count", THREAD_COUNT)
    .field_doc("cartridge_status", "How the cartridge was last removed from a drive.")
}

/// The 64-byte form: see the module doc.
fn status_64() -> T {
    page_of("CartridgeStatus", vec![("unknown", T::bytes(E::lit(8))), ("thread_count", T::u32(Big)), ("data", T::bytes(E::Remaining))])
        .field_doc("thread_count", THREAD_COUNT)
        .field_doc("data", "The rest of the page, whose meaning is not known.")
}

/// Bytes of user data in a data set, for the generations with a source for it,
/// and 0 for the rest. Asked by the generation in `tag`.
fn data_set_bytes() -> E {
    let tag = || E::field("tag");
    E::cond(one_of(tag(), &[0x01, 0x02]), E::lit(403_884), E::cond(tag().equal_to(E::lit(0x04)), E::lit(1_616_940), E::lit(0)))
}

fn gigabytes(of: &str) -> T {
    T::when(data_set_bytes(), T::computed_real(E::field(of).mul(data_set_bytes()).div(E::real(1e9))))
}

/// ECMA-319, table D.15.
fn usage() -> T {
    usage_docs(page_with_crc("UsageInformation", usage_fields(10, vec![("suspended_writes_at_append", T::u16(Big))])))
        .field_doc("suspended_writes_at_append", "Number of times a tracking error stopped a write at the position where data was being appended.")
}

/// The 96-byte form: see the module doc.
fn usage_96() -> T {
    let mut fields = usage_fields(16, vec![("unknown", T::bytes(E::lit(4)))]);
    fields.push(("data", T::bytes(E::Remaining)));
    usage_docs(page_of("UsageInformation", fields)).field_doc("data", "The rest of the page, whose meaning is not known.")
}

fn usage_fields(drive_id: i128, after_id: Vec<(&'static str, T)>) -> Vec<(&'static str, T)> {
    let mut fields = vec![("drive_manufacturer", text(8)), ("drive_id", text(drive_id))];
    fields.extend(after_id);
    fields.extend([
        ("thread_count", T::u32(Big)),
        ("data_sets_written", T::u64(Big)),
        ("gigabytes_written_at_most", gigabytes("data_sets_written")),
        ("data_sets_read", T::u64(Big)),
        ("gigabytes_read_at_most", gigabytes("data_sets_read")),
        ("write_retries", T::u32(Big)),
        ("read_retries", T::u32(Big)),
        ("unrecovered_write_errors", T::u16(Big)),
        ("unrecovered_read_errors", T::u16(Big)),
        ("suspended_writes", T::u16(Big)),
        ("fatal_suspended_writes", T::u16(Big)),
    ]);
    fields
}

fn usage_docs(page: T) -> T {
    const GIGABYTES: &str = "In units of 1,000,000,000 bytes. Compressed data is counted at its compressed size. This is calculated as if every data set was full, so the real amount can be lower. A full data set has 403,884 bytes on LTO-1 and LTO-2, and 1,616,940 bytes on LTO-3.";
    page.field_doc("drive_manufacturer", "Vendor code of the drive that wrote this page.")
        .field_doc("drive_id", "Identifier of the drive that wrote this page, usually its serial number.")
        .field_doc("thread_count", "How many times the cartridge had been loaded when this page was written. The four usage information pages are for the last four loads. The page with the highest thread count is the latest.")
        .field_doc("data_sets_written", "Number of data sets written to the tape in the cartridge's lifetime.")
        .field_doc("gigabytes_written_at_most", &format!("Upper limit for the data written to the tape in the cartridge's lifetime. {GIGABYTES}"))
        .field_doc("data_sets_read", "Number of data sets read from the tape in the cartridge's lifetime.")
        .field_doc("gigabytes_read_at_most", &format!("Upper limit for the data read from the tape in the cartridge's lifetime. {GIGABYTES}"))
        .field_doc("write_retries", "Number of write retries in the cartridge's lifetime.")
        .field_doc("read_retries", "Number of read retries in the cartridge's lifetime.")
        .field_doc("unrecovered_write_errors", "Number of write errors that retries did not correct.")
        .field_doc("unrecovered_read_errors", "Number of read errors that retries did not correct.")
        .field_doc("suspended_writes", "Number of writes that were stopped because of a tracking error and completed at a later position on the tape.")
        .field_doc("fatal_suspended_writes", "Number of writes that were stopped because of a tracking error and could not be completed.")
}

/// ECMA-319, table D.20.
fn mechanism() -> T {
    page_with_crc("MechanismRelated", vec![("drive_manufacturer", text(8)), ("data", T::bytes(E::lit(368)))])
        .field_doc("drive_manufacturer", "Vendor code of the drive that wrote this page.")
        .field_doc("data", "Data whose meaning is defined by the drive's manufacturer, not by ECMA-319.")
}

/// ECMA-319, tables D.22 and D.23.
fn suspended_appends() -> T {
    let append = T::structure("SuspendedAppend", vec![("data_set_id", T::u32(Big)), ("tape_write_pass", T::u32(Big))])
        .field_doc("data_set_id", "Data set that was being written when the write stopped.")
        .field_doc("tape_write_pass", "Tape write pass of that data set.")
        .counted_as("suspended append");
    page_with_crc("SuspendedAppendWrites", vec![("reserved", T::bytes(E::lit(4))), ("suspended_appends", T::array(append, E::lit(14))), ("reserved_2", T::bytes(E::lit(4)))])
        .field_doc("suspended_appends", "One entry for each time a drive had to stop writing while it was appending data. The data set in the entry may have a newer copy on the tape, up to 4 m after the first copy.")
}

/// ECMA-319, table D.21.
fn application() -> T {
    page_with_crc("ApplicationSpecific", vec![("data", T::bytes(E::lit(1024))), ("reserved", T::bytes(E::lit(24)))])
        .field_doc("data", "Data that backup software stored in the cartridge memory. ECMA-319 does not define it.")
}
