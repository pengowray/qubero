//! Topaz (NFC Forum Type 1) dumps: FileType `topaz`.
//!
//! Memory is 8-byte blocks. A Topaz 96 has 15 of them, 0x0 to 0xE: the UID in
//! block 0, 96 bytes of user memory in blocks 0x1 to 0xC, a reserved block and
//! the block with the lock and OTP bits. A Topaz 512 has the same 15 blocks,
//! block 0xF with more OTP and lock bits, and user memory again from block 0x10
//! to 0x3F. The two header ROM bytes, HR0 and HR1, are outside the memory. A
//! dump has them in `Card.H0R1`.
//!
//! On a tag with more than 15 blocks the NDEF data goes from block 0xC
//! straight to block 0x10, so the two parts of the user memory are joined
//! before their TLVs are read. Which blocks are passed over is fixed here. A
//! tag could name others with its Lock Control and Memory Control TLVs.
//!
//! Sources:
//! - Innovision Research and Technology, "Topaz IC Full Datasheet (non-NDA)",
//!   M2000-1057-02 revision 02, June 2007: sections 6 (header ROM), 7 (memory
//!   map), 14 (lock bits, Table 7) and 15 (UID format).
//! - Broadcom, "BCM20203T512 Advance Data Sheet", 20203T512-DS102-R, January
//!   2011: section 2 (header ROM and memory map, Tables 1 and 2), "Lock
//!   Control/Status Bits" in section 5 (Figures 14 to 17), and section 8 (what a
//!   tag has from the factory and once it is set up for NDEF data).
//! - Android 13's libnfc-nci, `tags_defs.h` (the capability container), and
//!   `rw_t1t.cc` (the control TLVs it writes on a Topaz 512).
//! - The Proxmark3 client at commit a40cdad2, `cmdhftopaz.c` and
//!   `fileutils.c`: what a dump has, and which blocks the NDEF data passes
//!   over.
//!
//! Not checked: the NFC Forum's Type 1 Tag specification was not opened. Jewel
//! tags are of the same family and nothing was found on how they differ, so no
//! tag is named Jewel.

use super::ndef::{self, Tlvs};
use super::proxmark;
use crate::template::{Endian::Big, Endian::Little, Expr as E, JsonSchema, Step, Template, Ty as T};

pub(super) fn template(name: &str) -> Template {
    let header_rom = T::structure("HeaderRom", vec![("hr0", T::enumeration_hex("HR0", T::u8(), &[(HR0_TOPAZ_96, "Topaz 96"), (HR0_TOPAZ_512, "Topaz 512")])), ("hr1", hex_u8())])
        .field_doc("hr0", "Says which tag this is. The high digit is 1 on a tag that can hold NDEF data.")
        .field_doc("hr1", "Reserved. The data sheet tells readers to ignore it.");
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", proxmark::hex_sized("UID", UID, T::bytes(E::lit(UID)), "UID should be 7 bytes (14 hex digits)")),
            ("H0R1", proxmark::hex_sized("header ROM", 2, header_rom, "H0R1 should be 2 bytes (4 hex digits)")),
            ("Size", proxmark::hex_sized("memory size", 2, T::u16(Little), "Size should be 2 bytes (4 hex digits)")),
        ],
    );
    proxmark::template(name, proxmark::dump(card, vec![]), proxmark::joined_blocks(8, memory(true)))
}

pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

const BLOCK: i128 = 8;
const UID: i128 = 7;

/// HR0 of the two tags.
const HR0_TOPAZ_96: i128 = 0x11;
const HR0_TOPAZ_512: i128 = 0x12;

/// Where the user memory starts after the capability container, and where its
/// first part ends: blocks 0x1 to 0xC.
const CC: i128 = BLOCK;
const CC_LEN: i128 = 4;
const USER: i128 = CC + CC_LEN;
const USER_END: i128 = 0xD * BLOCK;
/// Where a tag with more than 15 blocks goes on.
const STATIC: i128 = 0xF * BLOCK;
const TOPAZ_512: i128 = 512;
/// The most memory a capability container's size byte can give.
const MAX: i128 = 2048;

fn hex_u8() -> T {
    T::hex_number(T::u8())
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

fn block() -> T {
    T::bytes(E::lit(BLOCK))
}

fn room(bytes: i128) -> E {
    E::Remaining.greater_or_equal(E::lit(bytes))
}

/// Whether block 1 starts with the NDEF magic number 0xE1.
fn has_cc() -> E {
    let magic = E::PeekIn { at: Box::new(E::lit(CC * 8)), bits: 8, endian: Big };
    E::readable(E::lit(CC), E::lit(1)).both(magic.equal_to(E::lit(0xE1)))
}

fn is_static() -> E {
    E::SpaceSize.greater_than(E::lit(STATIC)).negate()
}

/// `Card`'s member `member`, or 0 when it is not there or is of another size
/// than the two bytes it should have.
fn card_number(member: &[&str]) -> E {
    let path = [&["json", "Card"], member].concat();
    E::cond(E::bytes_in(E::within(&path[..3])).equal_to(E::lit(2)), E::within(&path), E::lit(0))
}

const TAGS: &[(i128, &str)] = &[(STATIC, "Topaz 96"), (TOPAZ_512, "Topaz 512")];

/// How much memory the tag has, from the memory alone. A capability container
/// that gives more than there is says that the memory is cut short.
fn size_in_memory() -> E {
    let size_code = E::PeekIn { at: Box::new(E::lit((CC + 2) * 8)), bits: 8, endian: Big };
    let in_cc = || size_code.clone().add(E::lit(1)).mul(E::lit(BLOCK));
    let cut_short = has_cc().both(E::readable(E::lit(CC + 2), E::lit(1))).both(in_cc().greater_than(E::SpaceSize));
    E::cond(cut_short, in_cc(), E::SpaceSize)
}

/// The tag, as the size of its memory: from HR0 in a dump that has it, then
/// from `Card.Size`, then from the memory.
fn tag(in_dump: bool) -> E {
    if !in_dump {
        return size_in_memory();
    }
    let hr0 = || card_number(&["H0R1", "hr0"]);
    let by_size = card_number(&["Size"]).or(size_in_memory());
    E::cond(hr0().equal_to(E::lit(HR0_TOPAZ_96)), E::lit(STATIC), E::cond(hr0().equal_to(E::lit(HR0_TOPAZ_512)), E::lit(TOPAZ_512), by_size))
}

/// The memory. `in_dump` is whether a dump's JSON is around it.
fn memory(in_dump: bool) -> T {
    let missing = || E::field("tag").sub(E::SpaceSize);
    let fields = vec![
        ("tag", T::enum_ranged("TopazTag", T::computed(tag(in_dump)), TAGS, &[(0, 1, "unknown size, {n} bytes")])),
        ("missing_bytes", T::when(missing().greater_than(E::lit(0)), T::computed(missing()))),
        ("blocks", T::sized(E::Remaining, blocks(in_dump))),
        // A walk to two fields at once starts from the structure that has them,
        // which is why the blocks are in one of their own.
        ("ndef", T::when(has_cc().both(is_static().negate()), T::stitched(vec![Step::field("blocks"), Step::fields(&["ndef_area", "ndef_area_2"])], None, None, ndef::tlv_area("NdefData", Tlvs::Type2)))),
    ];
    let tag_doc = match in_dump {
        true => "The tag's type, worked out from HR0 in the dump's Card.H0R1. Without a known HR0, it is worked out from Card.Size, and without Card.Size, from the size in the capability container or the number of bytes of memory in the dump, whichever is larger.",
        false => "The tag's type, worked out from the size in the capability container or the number of bytes of memory, whichever is larger.",
    };
    let layout = T::structure("TopazMemory", fields)
        .field_doc("tag", tag_doc)
        .field_doc("missing_bytes", "How many bytes of the tag's memory are missing from the end. Proxmark3 up to release v4.23346 saves only the first 120 bytes of a larger tag.")
        .field_doc("ndef", "The NDEF data as a list of TLVs, from memory blocks 0x1 to 0xC joined with memory blocks 0x10 onward. Memory blocks 0xD to 0xF are always left out. The Lock Control and Memory Control TLVs are not used to decide which blocks to leave out.");
    let is_topaz = E::SpaceSize.greater_or_equal(E::lit(2 * BLOCK)).both(E::SpaceSize.greater_than(E::lit(MAX)).negate());
    T::sized(E::Remaining, T::switch(is_topaz, vec![(1, layout)], proxmark::blocks(8)))
}

/// The tag's blocks, in order.
fn blocks(in_dump: bool) -> T {
    // How much of the user memory's first part there is.
    let first_part = || E::lit(USER_END - USER).at_most(E::Remaining);
    let second_part = || E::Remaining.sub(E::Remaining.modulo(E::lit(BLOCK)));
    let fields = vec![
        ("uid", uid()),
        ("reserved", hex_u8()),
        ("capability_container", T::when(has_cc().both(room(CC_LEN)), capability_container())),
        // Without the NDEF magic number, all of blocks 1 to 0xC is the
        // application's own.
        ("user_memory", T::when(has_cc().negate().both(E::Remaining), T::bytes(E::lit(USER_END - CC).at_most(E::Remaining)))),
        ("ndef_data", T::when(has_cc().both(is_static()).both(E::Remaining), T::sized(first_part(), ndef::tlv_area("NdefData", Tlvs::Type2)))),
        ("ndef_area", T::when(has_cc().both(is_static().negate()), T::bytes(first_part()))),
        ("block_d", T::when(room(BLOCK), block())),
        ("block_e", T::when(room(BLOCK), block_e())),
        ("block_f", T::when(room(BLOCK), T::switch(E::SpaceSize, vec![(TOPAZ_512, topaz_512_block_f())], block()))),
        ("user_memory_2", T::when(has_cc().negate().both(room(BLOCK)), T::bytes(second_part()))),
        ("ndef_area_2", T::when(has_cc().both(room(BLOCK)), T::bytes(second_part()))),
        ("rest", T::when(E::Remaining, T::bytes(E::Remaining))),
    ];
    let blocks = T::structure("TopazBlocks", fields)
        .machinery(&["reserved"])
        .field_doc("reserved", "Reserved. The data sheet tells readers to ignore it.")
        .field_doc("user_memory", "Blocks 0x1 to 0xC: user memory. Shown as bytes because block 0x1 does not start with a capability container, or the dump does not have that block.")
        .field_doc("ndef_data", "Blocks 0x1 to 0xC after the capability container: the NDEF data, as TLVs.")
        .field_doc("ndef_area", "Blocks 0x1 to 0xC after the capability container: the first part of the NDEF data. The ndef field has both parts joined.")
        .field_doc("block_d", "Reserved for the chip's internal use.")
        .field_doc("block_e", "Lock bits and one-time programmable bits.")
        .field_doc("block_f", "Lock bits for blocks 0x10 to 0x3F and more one-time programmable bits, on a Topaz 512.")
        .field_doc("user_memory_2", "Block 0x10 onward: more user memory.")
        .field_doc("ndef_area_2", "Block 0x10 onward: the second part of the NDEF data.")
        .field_doc("rest", "Bytes after the last whole block.");
    match in_dump {
        true => proxmark::copied_in_card(blocks, "uid", "UID"),
        false => blocks,
    }
}

fn uid() -> T {
    T::structure("TopazUid", vec![("serial_number", T::bytes(E::lit(6))), ("manufacturer_code", T::enumeration_hex("TopazManufacturer", T::u8(), &[(0x25, "Innovision / Broadcom")]))])
        .field_doc("serial_number", "UID bytes 0 to 5.")
        .field_doc("manufacturer_code", "UID byte 6. On Topaz the manufacturer's code is the last byte of the UID.")
}

/// Block 1, bytes 0 to 3.
fn capability_container() -> T {
    T::structure(
        "CapabilityContainer",
        vec![
            ("magic", hex_u8()),
            ("version_major", bits(4)),
            ("version_minor", bits(4)),
            ("size_code", hex_u8()),
            ("memory_size", T::computed(E::field("size_code").add(E::lit(1)).mul(E::lit(BLOCK)))),
            ("read_access", T::enumeration_hex("ReadAccess", bits(4), &[(0x0, "always")])),
            ("write_access", T::enumeration_hex("WriteAccess", bits(4), &[(0x0, "always"), (0xF, "never")])),
        ],
    )
    .machinery(&["magic", "size_code"])
    .doc("The capability container (CC): marks the tag as holding NDEF data and says how to read that data.")
    .field_doc("magic", "0xE1: the tag holds NDEF data.")
    .field_doc("version_major", "Major version of the NDEF mapping the tag follows.")
    .field_doc("version_minor", "Minor version of the NDEF mapping the tag follows.")
    .field_doc("size_code", "The tag's memory size in 8-byte blocks, minus 1. 0x0E on a Topaz 96 and 0x3F on a Topaz 512.")
    .field_doc("memory_size", "The tag's memory size in bytes, from size_code.")
}

/// The names of lock bits `0..count`, where bit `n` is for block `first + n`.
fn lock_names(first: usize, count: u32) -> Vec<(u32, String)> {
    (0..count).map(|n| (n, format!("block 0x{:X} read-only", first + n as usize))).collect()
}

fn lock_byte(name: &str, first: usize, count: u32) -> T {
    let names = lock_names(first, count);
    T::flags(name, T::u8(), &names.iter().map(|(bit, label)| (*bit, label.as_str())).collect::<Vec<_>>())
}

/// Block 0xE.
fn block_e() -> T {
    T::structure("LockAndOtp", vec![("lock_0", lock_byte("Lock0", 0x0, 8)), ("lock_1", T::switch(E::within(&["tag"]).equal_to(E::lit(STATIC)), vec![(1, lock_byte("Lock1", 0x8, 7))], lock_byte("Lock1", 0x8, 8))), ("otp", T::bytes(E::lit(6)))])
        .field_doc("lock_0", "Lock bits for blocks 0x0 to 0x7. A lock bit that is set makes its block read-only for good. Block 0x0 is locked at the factory.")
        .field_doc("lock_1", "Lock bits for blocks 0x8 to 0xF. Blocks 0xD to 0xF are locked at the factory. On a Topaz 96, which has no block 0xF, bit 7 is not used.")
        .field_doc("otp", "One-time programmable (OTP): 48 bits that can be set to 1 and never cleared.")
}

/// Block 0xF of a Topaz 512: bytes 0 and 1 are OTP-6 and OTP-7, and bytes 2 to
/// 7 are LOCK-2 to LOCK-7.
fn topaz_512_block_f() -> T {
    let names: Vec<(String, T)> = (0..6usize).map(|n| (format!("lock_{}", n + 2), lock_byte(&format!("Lock{}", n + 2), 0x10 + n * 8, 8))).collect();
    let mut fields = vec![("otp", T::bytes(E::lit(2)))];
    fields.extend(names.iter().map(|(n, t)| (n.as_str(), t.clone())));
    T::structure("OtpAndLock", fields)
        .doc("Lock bits for blocks 0x10 to 0x3F. A lock bit that is set makes its block read-only for good.")
        .field_doc("otp", "One-time programmable (OTP): 16 more bits that can be set to 1 and never cleared.")
}
