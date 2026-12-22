//! EM4x50 dumps (EM4450 and EM4550): FileType `EM4X50`.
//!
//! The memory is 34 words of 32 bits, 136 bytes:
//!
//! - Word 0: the password. The chip never sends it.
//! - Word 1: the protection word. Which words need the password to be read,
//!   and which cannot be written.
//! - Word 2: the control word. Which words the chip sends on its own, and
//!   whether it checks the password.
//! - Words 3 to 31: user data.
//! - Words 32 and 33: the device serial number and device identification,
//!   written by laser when the chip is made.
//!
//! Source: EM Microelectronic-Marin, EM4450/EM4550 data sheet, Rev. B, 01/03,
//! "Memory Organisation", Fig. 5 (memory map, protection and control words)
//! and Fig. 6 (the order of a word's bits). The data sheets of other EM4x50
//! chips, such as the EM4150, were not read.
//!
//! Byte and bit order. The data sheet numbers the bits of a word D0 to D31,
//! and the chip sends D0 first. The Proxmark3 client stores the bits in the
//! order they arrive, the first in the top bit of the first byte, so D`n` is
//! bit `7 - n % 8` of byte `n / 8`. The data sheet's 8-bit word numbers, such
//! as D0 to D7 of the control word, have D0 as their low bit. A word number
//! is therefore one byte of the dump with its 8 bits in the opposite order:
//! word 31 (0x1F) is written as `F8`. Two parts of the client agree: it
//! reverses the bits of the control word's first two bytes before it uses
//! them as word numbers, and it tests D16 and D17 as bits 7 and 6 of the
//! third byte.
//!
//! The client always saves 34 words, and repeats words 1, 2, 32 and 33 in
//! `Card`. See `EM4X50` in `docs/rfid-proxmark-json.md`.
//!
//! Not verified: what a chip sends in place of word 0 when a reader asks for
//! it. The data sheet says only that the password cannot be read out. The dump
//! in RfidResearchGroup/proxmark3 issue 1684 has zeroes there, but it is not
//! evidence: its reporter found that the tag was not an EM4x50.
//!
//! The data sheet describes no mode that copies another kind of tag, so no
//! credential is decoded.

use super::proxmark::{self, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Step, Template, Ty as T, Valid};

/// 34 words of 4 bytes.
const MEMORY_BYTES: i128 = 136;

pub(super) fn template(name: &str) -> Template {
    let word = |member: &str, type_name: &str, ty: T| hex_sized(type_name, 4, ty, &format!("{member} should be 4 bytes (8 hex digits)"));
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("Protection", word("Protection", "protection word", protection())),
            ("Config", word("Config", "control word", control())),
            ("Serial", word("Serial", "device serial number", plain_word())),
            ("UID", word("UID", "device identification", plain_word())),
        ],
    );
    proxmark::template(name, proxmark::dump(card, vec![]), joined_words(memory(true)))
}

/// The memory on its own, with no JSON around it.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

/// The dump's `blocks` in 4-byte slots, always at least 136 bytes long, so
/// that a dump without its last words has holes there and keeps the layout.
fn joined_words(layout: T) -> T {
    let slot = E::lit(4);
    T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(slot.clone()), Some(slot), Some(E::lit(MEMORY_BYTES)), layout)
}

/// The 34 words, then anything after them. Bytes on their own that are fewer
/// than 136 read as words with no names. `in_dump` says whether the dump's
/// JSON is around the memory, and so whether `Card` repeats some words.
fn memory(in_dump: bool) -> T {
    let mut fields: Vec<(String, T)> = vec![
        ("tag".into(), T::enumeration("Em4x50Tag", T::computed(E::lit(4450)), &[(4450, "EM4x50")])),
        ("password".into(), plain_word()),
        ("protection".into(), T::sized(E::lit(4), protection())),
        ("control".into(), T::sized(E::lit(4), control())),
    ];
    fields.extend((3..32).map(|n| (format!("word_{n}"), plain_word())));
    fields.push(("serial".into(), plain_word()));
    fields.push(("device_id".into(), plain_word()));
    fields.push(("rest".into(), T::when(E::Remaining, T::bytes(E::Remaining))));
    let words = T::structure("Em4x50Memory", fields.iter().map(|(n, t)| (n.as_str(), t.clone())).collect())
        .field_doc("password", "Word 0. The chip never sends its password, so in a dump read from a tag these bytes are not the password. A dump saved from Proxmark3's emulator memory can hold it.")
        .field_doc("protection", "Word 1: the words that need the password to be read, and the words that cannot be written. All zeroes can mean that this word is itself read protected, and that the reader did not log in with the password.")
        .field_doc("control", "Word 2: the words the chip sends on its own, and the password check. All zeroes can mean that this word is read protected, and that the reader did not log in with the password.")
        .field_doc("word_3", "Words 3 to 31 are user data. A read-protected word reads as zeroes when the reader did not log in with the password.")
        .field_doc("serial", "Word 32: the device serial number, written by laser when the chip is made.")
        .field_doc("device_id", "Word 33: the device identification, written by laser when the chip is made. Proxmark3 calls it the UID.")
        .field_doc("rest", "Bytes after word 33. An EM4x50 has 34 words.");
    if in_dump {
        return [("protection", "Protection"), ("control", "Config"), ("serial", "Serial"), ("device_id", "UID")]
            .iter()
            .fold(words, |w, (field, member)| proxmark::copied_in_card(w, field, member));
    }
    T::switch(E::SpaceSize.less_than(E::lit(MEMORY_BYTES)), vec![(1, proxmark::blocks(4))], words)
}

/// A word as its 4 bytes, in the order the chip sends them.
fn plain_word() -> T {
    T::bytes(E::lit(4))
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

/// The 8 bits of `x` in the opposite order.
fn reversed(x: E) -> E {
    let bit = |b: u32| x.clone().bit(b).shl(E::lit(i128::from(7 - b)));
    let four = |a: u32| bit(a).bit_or(bit(a + 1)).bit_or(bit(a + 2).bit_or(bit(a + 3)));
    four(0).bit_or(four(4))
}

/// Four 8-bit word numbers at most: each byte as the dump holds it, named
/// with `_bits` at the end, then the word number it stands for.
fn word_numbers(names: &[&str]) -> Vec<(String, T)> {
    names
        .iter()
        .flat_map(|name| {
            let raw = format!("{name}_bits");
            let number = T::computed(reversed(E::field(&raw)));
            [(raw, T::hex_number(T::u8())), (name.to_string(), number)]
        })
        .collect()
}

const RAW_DOC: &str = "The word number as the chip sends it: least significant bit first.";

fn word_of(name: &str, numbers: &[&str], more: Vec<(&str, T)>) -> T {
    let mut fields = word_numbers(numbers);
    fields.extend(more.into_iter().map(|(n, t)| (n.to_string(), t)));
    let raw: Vec<String> = numbers.iter().map(|n| format!("{n}_bits")).collect();
    let raw: Vec<&str> = raw.iter().map(|r| r.as_str()).collect();
    let word = T::structure(name, fields.iter().map(|(n, t)| (n.as_str(), t.clone())).collect()).machinery(&raw);
    raw.iter().fold(word, |w, r| w.field_doc(r, RAW_DOC))
}

/// Word 1.
fn protection() -> T {
    word_of("ProtectionWord", &["first_read_protected", "last_read_protected", "first_write_inhibited", "last_write_inhibited"], vec![])
        .field_doc("first_read_protected", "Bits 0 to 7: the first word that needs the password to be read. Without the password it reads as zeroes.")
        .field_doc("last_read_protected", "Bits 8 to 15: the last word that needs the password to be read.")
        .field_doc("first_write_inhibited", "Bits 16 to 23: the first word that cannot be written. When the range covers words 1 and 2, the protection and control words cannot be changed again.")
        .field_doc("last_write_inhibited", "Bits 24 to 31: the last word that cannot be written.")
}

/// Word 2.
fn control() -> T {
    let switch = || T::enumeration("OnOff", bits(1), &[(0, "off"), (1, "on")]);
    // Each number is checked alone: a check that also read the other one could
    // not be worked out when the other's byte is missing from the dump.
    let word_exists = || Valid::Expr { expr: E::This.less_than(E::lit(34)), msg: Some("Should be 33 or less: an EM4x50 has words 0 to 33".into()) };
    word_of("ControlWord", &["first_word_read", "last_word_read"], vec![("password_check", switch()), ("read_after_write", switch()), ("user_bits", bits(14))])
        .field_valid("first_word_read", word_exists())
        .field_valid("last_word_read", word_exists())
        .field_doc("first_word_read", "Bits 0 to 7: in standard read mode, the first word the chip sends. It sends first_word_read to last_word_read over and over, without a command.")
        .field_doc("last_word_read", "Bits 8 to 15: in standard read mode, the last word the chip sends.")
        .field_doc("password_check", "Bit 16. When it is off, words 3 to 31 can be written without the password, unless they are write inhibited. Words 0 to 2 always need the password.")
        .field_doc("read_after_write", "Bit 17: the chip sends a word back after writing it.")
        .field_doc("user_bits", "Bits 18 to 31, free for the user.")
}
