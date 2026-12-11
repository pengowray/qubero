//! ST25TB and SRx dumps (SRI512, SRT512, SRIX4K and relatives), through
//! ISO 14443-B: FileTypes `14b` (one `raw` string, written by clients up to
//! about v4.16191) and `14b v2` (4-byte blocks).
//!
//! The memory is 32-bit blocks. Each block is stored as the card sends it,
//! least significant byte first, so a block read as a number is a
//! little-endian u32. Blocks 5 and 6 are count-down counters on every
//! card, blocks 7 to 15 are EEPROM that the OTP lock register can lock, and
//! blocks from 16 on are EEPROM. The card's system block has address 255
//! (0xFF), and its top bits are the OTP lock register.
//!
//! Where the system block goes. The writer puts it in `blocks` as one more
//! entry after the last memory block, keyed by the next number: `"128"` on a
//! 128-block card, `"16"` on a 16-block one. The join places every entry at
//! its key times 4, so the system block lands straight after the last memory
//! block, and this layout names the last 4 bytes the system block. Placing
//! it at 255 times 4 would leave a hole between, of bytes no card has, which
//! the memory tab would show as missing from the file.
//!
//! Which map the memory gets depends on its size, since the JSON has no
//! `Card` member to say which card it came from:
//!
//! - 128 or 64 blocks and the system block (516 or 260 bytes): the map of
//!   the SRIX4K, ST25TB04K and ST25TB02K. Blocks 0 to 4 are the resettable
//!   OTP area, the OTP lock register has 8 bits, for blocks 7 to 15.
//! - 16 blocks and the system block (68 bytes): the map the ST25TB512-AC
//!   and ST25TB512-AT data sheets share. Blocks 5 and 6 are the counters,
//!   and the OTP lock register has 16 bits, one for each of blocks 0 to 15.
//!   Blocks 0 to 4 are resettable OTP on the -AC (and the SRI512 it
//!   replaces) but plain lockable EEPROM on the -AT (and the SRT512), and
//!   the dump does not say which, so they are named by number only. The
//!   SRI512 and SRT512 data sheets were not checked.
//! - Any other size: 4-byte blocks and `rest`, with no areas named.
//!   `14b v2` is also written for Xerox tags and for ISO 14443-4B cards,
//!   whose bytes are file contents read with READ BINARY, not an SRx memory
//!   map.
//!
//! The old `14b` FileType is written for SRx cards only, and whether its
//! `raw` string held the system block is not known, so a raw memory of 16,
//! 64 or 128 blocks with no system block gets the card's map too.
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
    let memory = T::matches(E::within(&["json", "FileType"]), vec![("14b", proxmark::joined_raw(memory(true)))], proxmark::joined_blocks(4, memory(false)));
    proxmark::template(name, proxmark::generic_schema(), memory)
}

/// The memory on its own, with no JSON around it. A bare file may or may
/// not end with the system block, so it is read as an old `14b` raw string
/// is.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(true))
}

/// The card's names, by how many bytes of memory the dump holds: blocks of 4
/// bytes, and 4 more for the system block. The 16- and 128-block sizes are
/// from the Proxmark3 writer; the 64-block size is from the ST25TB02K data
/// sheet.
const TAGS: &[(i128, &str)] = &[(68, "SRI512, SRT512 or ST25TB512"), (260, "ST25TB02K"), (516, "SRIX4K or ST25TB04K")];

/// The most blocks read as blocks when the size is no card's; any bytes
/// after them are `rest`.
const MAX_BLOCKS: i128 = 128;

/// The memory, by its size. `raw` says whether a card's blocks with no
/// system block after them get the card's map, which only an old `14b` raw
/// string, written for SRx cards only, may hold.
fn memory(raw: bool) -> T {
    let mut cases = vec![(68, small_card(true)), (260, large_card(64, true)), (516, large_card(128, true))];
    if raw {
        cases.extend([(64, small_card(false)), (256, large_card(64, false)), (512, large_card(128, false))]);
    }
    T::switch(E::SpaceSize, cases, plain_blocks())
}

fn word() -> T {
    T::u32(Little)
}

fn block() -> T {
    T::bytes(E::lit(4))
}

fn tag() -> T {
    T::enumeration("St25tbCard", T::computed(E::SpaceSize), TAGS)
}

const TAG_DOC: &str = "Which card this is, from the memory size: 68 bytes for a 16-block card, 260 for 64 blocks, 516 for 128 blocks, each with the system block.";
const COUNTER_5_DOC: &str = "Block 5, a count-down counter. A write can only lower it. 4294967294 (0xFFFFFFFE) on a new card.";
const COUNTER_6_DOC: &str = "Block 6, a count-down counter. A write can only lower it. 4294967295 (0xFFFFFFFF) on a new card.";
const SYSTEM_DOC: &str = "The system block, address 255 (0xFF). The Proxmark3 client stores it as the entry after the last block.";

/// The SRIX4K, ST25TB04K and ST25TB02K map: `blocks` blocks, then the
/// system block when `system` is set.
fn large_card(blocks: i128, system: bool) -> T {
    let mut fields = vec![];
    if system {
        fields.push(("tag", tag()));
    }
    fields.extend([
        ("resettable_otp", T::array(T::hex_number(word()), E::lit(5))),
        ("counter_5", word()),
        ("counter_6", word()),
        ("lockable_eeprom", T::array(block(), E::lit(9))),
        ("eeprom", T::array(block(), E::lit(blocks - 16))),
    ]);
    if system {
        fields.push(("system", system_block("SystemBlock", &LARGE_LOCK_BITS, 3, LARGE_LOCK_DOC)));
    }
    let memory = T::structure("St25tbMemory", fields)
        .field_doc("resettable_otp", "Blocks 0 to 4, each a 32-bit word. A write can only change bits from 1 to 0. A write to counter 6 (block 6) that changes any of its bits 21 to 31 sets every bit of these blocks back to 1.")
        .field_doc("counter_5", COUNTER_5_DOC)
        .field_doc("counter_6", COUNTER_6_DOC)
        .field_doc("lockable_eeprom", "Blocks 7 to 15. Clearing a bit of the OTP lock register in the system block makes them read-only for good: one bit for blocks 7 and 8, one each for blocks 9 to 15.")
        .field_doc("eeprom", "Blocks from 16 on, the user area.");
    if system { with_system_docs(memory) } else { memory }
}

/// What the two fields are that a card has only when its dump has a system
/// block.
fn with_system_docs(memory: T) -> T {
    memory.field_doc("tag", TAG_DOC).field_doc("system", SYSTEM_DOC)
}

/// The 16-block map, from the ST25TB512-AC and ST25TB512-AT data sheets,
/// then the system block when `system` is set.
fn small_card(system: bool) -> T {
    let mut fields = vec![];
    if system {
        fields.push(("tag", tag()));
    }
    fields.extend([
        ("blocks_0_to_4", T::array(T::hex_number(word()), E::lit(5))),
        ("counter_5", word()),
        ("counter_6", word()),
        ("lockable_eeprom", T::array(block(), E::lit(9))),
    ]);
    if system {
        fields.push(("system", system_block("SystemBlock16", &SMALL_LOCK_BITS, 2, SMALL_LOCK_DOC)));
    }
    let memory = T::structure("St25tb512Memory", fields)
        .field_doc("blocks_0_to_4", "Blocks 0 to 4, each a 32-bit word. On an SRI512 or ST25TB512-AC they are resettable OTP: a write can only change bits from 1 to 0, and a write to counter 6 that changes any of its bits 21 to 31 sets them all back to 1. On an SRT512 or ST25TB512-AT they are EEPROM. The dump does not say which card it is.")
        .field_doc("counter_5", COUNTER_5_DOC)
        .field_doc("counter_6", COUNTER_6_DOC)
        .field_doc("lockable_eeprom", "Blocks 7 to 15. Clearing a block's bit of the OTP lock register in the system block makes it read-only for good.");
    if system { with_system_docs(memory) } else { memory }
}

/// 4-byte blocks with no areas named, for a size that is no SRx card's.
fn plain_blocks() -> T {
    let fits = E::Remaining.greater_or_equal(E::lit(4));
    T::structure(
        "Blocks4",
        vec![
            ("blocks", T::repeat(block(), Until::While(E::idx().less_than(E::lit(MAX_BLOCKS)).both(fits)))),
            ("rest", T::when(E::Remaining.greater_than(E::lit(0)), T::bytes(E::Remaining))),
        ],
    )
    .field_doc("blocks", "4-byte blocks, numbered from 0. The memory is not the size of an SRx or ST25TB card's, so no areas are named.")
    .field_doc("rest", "Bytes after the last whole block, or after block 127.")
}

/// The 8-bit OTP lock register of the larger cards, bits 31 down to 24 as
/// byte 3 holds them, each named for the blocks it locks.
const LARGE_LOCK_BITS: [&str; 8] = ["block_15", "block_14", "block_13", "block_12", "block_11", "block_10", "block_9", "blocks_7_and_8"];

const LARGE_LOCK_DOC: &str = "OTP_Lock_Reg, bits 24 to 31 of the system block. A bit at 0 makes its blocks read-only for good. Bit 24 locks blocks 7 and 8; bits 25 to 31 lock blocks 9 to 15.";

/// The 16-bit OTP lock register of the 16-block cards: bit 16 + n locks
/// block n. Byte 2 holds bits 23 down to 16, then byte 3 bits 31 down to 24.
const SMALL_LOCK_BITS: [&str; 16] = [
    "block_7", "block_6", "block_5", "block_4", "block_3", "block_2", "block_1", "block_0", "block_15", "block_14", "block_13", "block_12", "block_11", "block_10", "block_9", "block_8",
];

const SMALL_LOCK_DOC: &str = "OTP_Lock_Reg, bits 16 to 31 of the system block. Bit 16 + n locks block n: a bit at 0 makes its block read-only for good.";

const LOCK: &[(i128, &str)] = &[(0, "locked"), (1, "writable")];

/// The system block, stored low byte first: the first `reserved` bytes,
/// then the OTP lock register in the rest. Every bit of it is OTP: once
/// cleared, it stays cleared.
///
/// Each lock bit is its own field, named for its blocks, rather than the
/// register being one set of flags: a flag names a bit that is set, and a
/// bit here locks its blocks when it is clear.
fn system_block(name: &str, bits: &[&'static str], reserved: i128, doc: &str) -> T {
    let bit = || T::enumeration("LockBit", T::UInt { bits: 1, endian: Big }, LOCK);
    let register = T::structure(&name.replace("SystemBlock", "OtpLockReg"), bits.iter().map(|b| (*b, bit())).collect());
    let reserved_doc = format!("Bits 0 to {} of the system block.", reserved * 8 - 1);
    T::structure(name, vec![("reserved", T::bytes(E::lit(reserved))), ("otp_lock_reg", register)])
        .field_doc("reserved", &reserved_doc)
        .field_doc("otp_lock_reg", doc)
}
