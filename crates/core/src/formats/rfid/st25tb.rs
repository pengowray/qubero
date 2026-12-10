//! ST25TB and SRx dumps (SRI512, SRT512, SRIX4K and relatives), through
//! ISO 14443-B: FileTypes `14b` (one `raw` string, written by clients up to
//! about v4.16191) and `14b v2` (4-byte blocks).
//!
//! The memory is 32-bit blocks. Each block is stored as the card sends it,
//! least significant byte first, so a block read as a number is a
//! little-endian u32. Blocks 0 to 4 are the resettable OTP area, blocks 5
//! and 6 are count-down counters, blocks 7 to 15 are EEPROM that the OTP
//! lock register can lock, and blocks from 16 on are EEPROM. The card's
//! system block has address 255 (0xFF).
//!
//! Where the system block goes. The writer puts it in `blocks` as one more
//! entry after the last memory block, keyed by the next number: `"128"` on a
//! 128-block card, `"16"` on a 16-block one. The join places every entry at
//! its key times 4, so the system block lands straight after the last memory
//! block, and this layout names the last 4 bytes the system block. Placing
//! it at 255 times 4 would leave a hole between, of bytes no card has, which
//! the memory tab would show as missing from the file.
//!
//! `14b v2` is also written for Xerox tags and for ISO 14443-4B cards, whose
//! bytes are file contents read with READ BINARY, not a memory map. The JSON
//! has no `Card` member to tell them apart, so the memory is read as an SRx
//! card's only when its size is one: 16, 64 or 128 blocks and the system
//! block. Any other size is blocks and `rest`, with the areas named as far
//! as the bytes go, and no system block. A memory of 16, 64 or 128 blocks
//! with no system block, which an old `14b` raw string may be, is read the
//! same way.
//!
//! The UID is in the card's ROM, not in its blocks, and the `14b v2` writer
//! writes no `Card` member, so the dump does not hold it; the Proxmark3
//! client puts it in the default file name only.
//!
//! Nothing in the layout reads the JSON, so the memory template reads the
//! same type as the dump.

use super::proxmark;
use crate::template::{Endian::Big, Endian::Little, Expr as E, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    let memory = T::matches(E::within(&["json", "FileType"]), vec![("14b", proxmark::joined_raw(memory()))], proxmark::joined_blocks(4, memory()));
    proxmark::template(name, proxmark::generic_schema(), memory)
}

/// The memory on its own, with no JSON around it: the blocks, then the
/// system block when the size says there is one.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory())
}

/// The card's names, by how many bytes of memory the dump holds: blocks of 4
/// bytes, and 4 more for the system block. The 16- and 128-block sizes are
/// from the Proxmark3 writer; 64 blocks is what a 2-kbit part's name gives,
/// not checked against a data sheet or a dump.
const TAGS: &[(i128, &str)] = &[(68, "SRI512, SRT512 or ST25TB512"), (260, "ST25TB02K"), (516, "SRIX4K or ST25TB04K")];

/// The largest card has 128 blocks; any after them are `rest`.
const MAX_BLOCKS: i128 = 128;

/// 1 when the memory's size is that of an SRx card's blocks and its system
/// block, and so its last 4 bytes are the system block.
fn has_system_block() -> E {
    TAGS.iter().map(|(bytes, _)| E::SpaceSize.equal_to(E::lit(*bytes))).reduce(E::either).unwrap()
}

/// Bytes left before the system block, or before the end when there is none.
fn room() -> E {
    E::Remaining.sub(has_system_block().mul(E::lit(4)))
}

/// Room for another whole block.
fn block_fits() -> E {
    room().greater_or_equal(E::lit(4))
}

/// Blocks while a whole one fits, up to `count`.
fn up_to(count: i128, block: T) -> T {
    T::repeat(block, Until::While(E::idx().less_than(E::lit(count)).both(block_fits())))
}

fn word() -> T {
    T::u32(Little)
}

fn memory() -> T {
    T::structure(
        "St25tbMemory",
        vec![
            ("tag", T::when(has_system_block(), T::enumeration("St25tbCard", T::computed(E::SpaceSize), TAGS))),
            ("resettable_otp", up_to(5, T::hex_number(word()))),
            ("counter_5", T::when(block_fits(), word())),
            ("counter_6", T::when(block_fits(), word())),
            ("lockable_eeprom", T::when(block_fits(), up_to(9, T::bytes(E::lit(4))))),
            ("eeprom", T::when(block_fits(), up_to(MAX_BLOCKS - 16, T::bytes(E::lit(4))))),
            ("rest", T::when(room().greater_than(E::lit(0)), T::bytes(room()))),
            ("system", T::when(has_system_block(), system_block())),
        ],
    )
    .field_doc("tag", "Which card this is, from how many bytes of memory the dump holds. Absent when the size is not one of these cards' sizes, and then the memory has no system block.")
    .field_doc("resettable_otp", "Blocks 0 to 4, each a 32-bit word. A write can only change bits from 1 to 0. Some updates of counter 6 set every bit of these blocks back to 1.")
    .field_doc("counter_5", "Block 5, a count-down counter. A write can only lower it. 4294967294 (0xFFFFFFFE) on a new card.")
    .field_doc("counter_6", "Block 6, a count-down counter. A write can only lower it. 4294967295 (0xFFFFFFFF) on a new card.")
    .field_doc("lockable_eeprom", "Blocks 7 to 15. Each can be made read-only for good by clearing its bit in the OTP lock register in the system block.")
    .field_doc("eeprom", "Blocks from 16 on, the user area.")
    .field_doc("rest", "Bytes after the last whole block, or after block 127.")
    .field_doc("system", "The system block, address 255 (0xFF). The Proxmark3 client stores it as the entry after the last block.")
}

/// The OTP lock register's bits, from bit 31 down to bit 24, as the byte
/// holds them, each by the blocks it locks.
const LOCK_BITS: &[&str] = &["block_15", "block_14", "block_13", "block_12", "block_11", "block_10", "block_9", "blocks_7_and_8"];

const LOCK: &[(i128, &str)] = &[(0, "locked"), (1, "writable")];

/// The system block, stored low byte first: bits 0 to 23 in bytes 0 to 2,
/// and the OTP lock register, bits 24 to 31, in byte 3. Every bit of it is
/// OTP: once cleared, it stays cleared.
///
/// Each lock bit is its own field, named for its blocks, rather than the
/// register being one set of flags: a flag names a bit that is set, and a
/// bit here locks its blocks when it is clear.
fn system_block() -> T {
    let bit = || T::enumeration("LockBit", T::UInt { bits: 1, endian: Big }, LOCK);
    let register = T::structure("OtpLockReg", LOCK_BITS.iter().map(|name| (*name, bit())).collect());
    T::structure("SystemBlock", vec![("reserved", T::bytes(E::lit(3))), ("otp_lock_reg", register)])
        .field_doc("reserved", "Bits 0 to 23 of the system block.")
        .field_doc("otp_lock_reg", "OTP_Lock_Reg, bits 24 to 31 of the system block. A bit at 0 makes its blocks read-only for good. Bit 24 locks blocks 7 and 8; bits 25 to 31 lock blocks 9 to 15.")
}
