//! EM4205/EM4305 and EM4469/EM4569 dumps: FileTypes `EM4205/EM4305` and
//! `EM4469/EM4569`.
//!
//! The memory is 16 words of 32 bits, 64 bytes. The dump writes each word as
//! 8 hex digits, most significant first, so bit 0 of a word is the low bit of
//! its last byte. The chip sends a word bit 0 first.
//!
//! - Word 0: chip type, resonant capacitor and customer code.
//! - Word 1: the UID, set at the factory.
//! - Word 2: the password. The chip never sends it, so the dump holds the
//!   password the reader was given, or zeroes.
//! - Word 3: user data on EM4205/EM4305; the protection word on EM4x69.
//! - Word 4: the configuration word.
//! - Words 5 to 13: user data, the start of which the chip sends when it is
//!   read without a command (the default read).
//! - Words 14 and 15 (EM4205/EM4305): the protection words, one of them
//!   active. On EM4x69 they are user data.
//!
//! When the configuration word sets the chip up as an EM4100 or an FDX-B
//! (ISO 11784/11785 animal) tag, the credential in words 5 onward is decoded
//! into zero-bit fields placed before word 5.
//!
//! Facts from `docs/rfid-tag-layouts.md` sections 5, 7 and 8 and
//! `docs/rfid-proxmark-json.md`, and from how the Proxmark3 client prints
//! words 0 and 4, in our own words. The layouts doc reads the data sheet's
//! chip type and capacitor bits with ct1 and ct5 as the high bits, which
//! makes EM4205 1 and swaps 210 pF and 250 pF; the client reads ct4 and ct6
//! as the high bits, so EM4205 is 8. The client's numbers are used. The one
//! public sample cannot settle it: its chip type, 1001, and capacitor, 11,
//! read the same either way.

use super::proxmark::{self, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Step, Template, Ty as T, Valid};

pub(super) fn template(name: &str) -> Template {
    let word = |member: &str, type_name: &str, ty: T| hex_sized(type_name, 4, ty, &format!("{member} should be 4 bytes (8 hex digits)"));
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", word("UID", "UID", hex_word())),
            ("Config", word("Config", "configuration word", config())),
            ("Protection1", word("Protection1", "protection word", protection())),
            ("Protection2", word("Protection2", "protection word", protection())),
            ("Protection", word("Protection", "protection word", protection_x69())),
        ],
    );
    let schema = proxmark::dump(card, vec![]);
    proxmark::template(name, schema, joined_words(memory(true)))
}

/// The dump's `blocks` joined as [`proxmark::joined_blocks`] does with 4-byte
/// slots, but always at least 64 bytes long: a dump that leaves out its last
/// words has holes there, and keeps the layout, as one missing a word in the
/// middle does.
fn joined_words(layout: T) -> T {
    let slot = E::lit(4);
    T::stitched_at(vec![Step::field("json"), Step::field("blocks"), Step::each(), Step::stream()], E::JsonKey(0).mul(slot.clone()), Some(slot), Some(E::lit(64)), layout)
}

/// The memory on its own, with no JSON around it.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(false))
}

/// Chip types, by bits ct4 to ct1 of word 0 read as a number.
const CHIPS: &[(i128, &str)] = &[(4, "EM4469"), (8, "EM4205"), (9, "EM4305"), (12, "EM4369")];

/// Resonant capacitor, by bits ct6 and ct5. 2 is 75 pF on an EM4469, so it
/// is named by both.
const CAPACITORS: &[(i128, &str)] = &[(0, "none"), (1, "250 pF"), (2, "210 pF (75 pF on EM4469)"), (3, "330 pF")];

/// Data rates, by bits co5 to co0: a bit lasts 2n + 2 carrier cycles.
const DATA_RATES: &[(i128, &str)] = &[(3, "RF/8"), (7, "RF/16"), (15, "RF/32"), (19, "RF/40"), (31, "RF/64")];

const ENCODERS: &[(i128, &str)] = &[
    (0, "NRZ"),
    (1, "Manchester"),
    (2, "Bi-phase"),
    (3, "Miller"),
    (4, "PSK1"),
    (5, "PSK2"),
    (6, "PSK3"),
    (8, "FSK1"),
    (9, "FSK2"),
];

const PSK_CARRIERS: &[(i128, &str)] = &[(0, "RF/2"), (1, "RF/8"), (2, "RF/4")];

const DELAYS: &[(i128, &str)] = &[(0, "none"), (1, "BP/8"), (2, "BP/4"), (3, "none")];

/// The words and the decoded credential. In a dump, the FileType says which
/// chip family the words are laid out for, so that a dump missing word 0
/// still reads, and `tag` is marked when word 0 names a chip of the other
/// family. A dump's memory is always at least 64 bytes; see [`joined_words`].
/// On its own, the memory is laid out by the chip type in word 0, and a
/// memory shorter than 64 bytes reads as words.
fn memory(in_dump: bool) -> T {
    if in_dump {
        let copied = |words: T, fields: &[(&str, &str)]| fields.iter().fold(words, |w, (field, member)| proxmark::copied_in_card(w, field, member));
        let x05 = words_x05().field_valid("tag", family_check(&[8, 9], "EM4205/EM4305"));
        let x05 = copied(x05, &[("uid", "UID"), ("config", "Config"), ("protection_1", "Protection1"), ("protection_2", "Protection2")]);
        let x69 = words_x69().field_valid("tag", family_check(&[4, 12], "EM4469/EM4569"));
        let x69 = copied(x69, &[("uid", "UID"), ("config", "Config"), ("protection", "Protection")]);
        T::matches(E::within(&["json", "FileType"]), vec![("EM4469/EM4569", x69)], x05)
    } else {
        let whole = T::switch(chip_type(), vec![(4, words_x69()), (12, words_x69())], words_x05());
        T::switch(E::SpaceSize.less_than(E::lit(64)), vec![(1, proxmark::blocks(4))], whole)
    }
}

/// Bits ct4 to ct1 of word 0.
fn chip_type() -> E {
    word_bits(0, 4, 4)
}

/// Holds when the chip type is one of `chips`, the family `file_type` names.
fn family_check(chips: &[i128], file_type: &str) -> Valid {
    let expr = chips.iter().map(|&c| E::This.equal_to(E::lit(c))).reduce(E::either).unwrap();
    Valid::Expr { expr, msg: Some(format!("Chip type in word 0 does not match FileType {file_type}").into()) }
}

/// `width` bits of word `n` of the memory, from bit `top` down, bit 0 being
/// the last bit of the word. Only those bits are read, so that a dump with
/// another byte of the word unknown still has them.
fn word_bits(n: u32, top: u32, width: u32) -> E {
    E::PeekIn { at: Box::new(E::lit(i128::from(n * 32 + 31 - top))), bits: width, endian: Big }
}

fn hex_word() -> T {
    T::hex_number(T::u32(Big))
}

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

fn hex_bits(n: u32) -> T {
    T::hex_number(bits(n))
}

/// The fields every chip has at the start: the chip's name, then words 0 to 2.
fn head() -> Vec<(&'static str, T)> {
    vec![
        ("tag", T::enumeration("ChipType", T::computed(chip_type()), CHIPS)),
        ("chip", chip_word()),
        ("uid", hex_word()),
        ("password", hex_word()),
    ]
}

fn numbered_words(from: u32, to: u32) -> Vec<(String, T)> {
    (from..=to).map(|n| (format!("word_{n}"), hex_word())).collect()
}

fn layout(name: &str, fields: Vec<(String, T)>) -> T {
    let mut all: Vec<(String, T)> = head().into_iter().map(|(n, t)| (n.to_string(), t)).collect();
    all.extend(fields);
    all.push(("rest".into(), T::when(E::Remaining, T::bytes(E::Remaining))));
    let refs: Vec<(&str, T)> = all.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
    T::structure(name, refs)
        .field_doc("tag", "The chip's name, from the chip type bits in word 0.")
        .field_doc("uid", "Word 1: the chip's serial number, set at the factory.")
        .field_doc("password", "Word 2. The chip never sends its password, so a dump holds the password the reader used, or zeroes.")
        .field_doc("rest", "Bytes after word 15. An EM4x05 or EM4x69 chip has 16 words.")
        .field_doc("default_read", "The ID in the user data words, decoded, when the configuration word sets the chip to send them as an EM4100 or FDX-B tag does.")
}

/// The ID the chip sends in its default read, decoded, when word 4 sets the
/// chip up as an EM4100 or an FDX-B tag. Takes no room, and is fixed at no
/// room whatever word 4 says, so that a dump missing word 4 fails only this
/// field rather than the whole memory.
fn credentials() -> Vec<(String, T)> {
    let sends = T::structure("DefaultRead", vec![("em4100", T::when(emulates(1, 6), em4100())), ("fdx_b", T::when(emulates(2, 8), fdx_b()))]);
    vec![("default_read".into(), T::sized(E::lit(0), sends))]
}

/// EM4205 and EM4305: words 3 and 5 to 13 are user data, and 14 and 15 are
/// the protection words.
fn words_x05() -> T {
    let mut fields = vec![("word_3".to_string(), hex_word()), ("config".into(), config())];
    fields.extend(credentials());
    fields.extend(numbered_words(5, 13));
    fields.push(("protection_1".into(), protection()));
    fields.push(("protection_2".into(), protection()));
    layout("Em4x05Memory", fields)
        .field_doc("word_3", "User data.")
        .field_doc("protection_1", "Word 14. Of words 14 and 15, the one with its active bit set is the protection word in use; the other reads as zeroes.")
        .field_doc("protection_2", "Word 15. Of words 14 and 15, the one with its active bit set is the protection word in use; the other reads as zeroes.")
}

/// EM4469 and EM4369: word 3 is the protection word, and 5 to 15 are user
/// data.
fn words_x69() -> T {
    let mut fields = vec![("protection".to_string(), protection_x69()), ("config".into(), config())];
    fields.extend(credentials());
    fields.extend(numbered_words(5, 15));
    layout("Em4x69Memory", fields)
}

/// Word 0, from bit 31 down to bit 0.
fn chip_word() -> T {
    T::structure(
        "ChipWord",
        vec![
            ("ct19_31", bits(13)),
            ("customer_code", hex_bits(10)),
            ("ct7_8", bits(2)),
            ("capacitor", T::enumeration("ResonantCapacitor", bits(2), CAPACITORS)),
            ("chip_type", T::enumeration("ChipType", bits(4), CHIPS)),
            ("ct0", bits(1)),
        ],
    )
    .machinery(&["ct19_31", "ct7_8", "ct0"])
    .field_doc("customer_code", "Bits ct18 to ct9. 0x200 unless the chip was made for a customer.")
    .field_doc("capacitor", "Bits ct6 and ct5: the resonant capacitor built into the chip.")
    .field_doc("chip_type", "Bits ct4 to ct1.")
}

/// The configuration word, word 4, from bit 31 down to bit 0. Bits marked
/// for one chip read as 0 on the others.
fn config() -> T {
    T::structure(
        "ConfigWord",
        vec![
            ("co27_31", bits(5)),
            ("pigeon_mode", bits(1)),
            ("invert_data", bits(1)),
            ("reader_talks_first", bits(1)),
            ("disable_allowed", bits(1)),
            ("read_after_write", bits(1)),
            ("write_hk_login", bits(1)),
            ("write_login", bits(1)),
            ("read_hk_login", bits(1)),
            ("read_login", bits(1)),
            ("last_word_read", bits(4)),
            ("delayed_on", T::enumeration("DelayedOn", bits(2), DELAYS)),
            ("psk_carrier", T::enumeration("PskCarrier", bits(2), PSK_CARRIERS)),
            ("encoder", T::enumeration("Encoder", bits(4), ENCODERS)),
            ("data_rate", T::enumeration("DataRate", bits(6), DATA_RATES)),
        ],
    )
    .machinery(&["co27_31"])
    .field_doc("pigeon_mode", "Bit co26, EM4305 only. The default read sends word 5, then the low 16 bits of words 6 and 7, over and over.")
    .field_doc("invert_data", "Bit co25, EM4369 only: the chip sends each bit inverted.")
    .field_doc("reader_talks_first", "Bit co24 (RTF): the chip sends nothing until a reader sends it a command.")
    .field_doc("disable_allowed", "Bit co23: the chip accepts the Disable command.")
    .field_doc("read_after_write", "Bit co22, EM4x69 only.")
    .field_doc("write_hk_login", "Bit co21, EM4x69 only.")
    .field_doc("write_login", "Bit co20: writing a word needs the password first.")
    .field_doc("read_hk_login", "Bit co19, EM4x69 only.")
    .field_doc("read_login", "Bit co18: reading any word but 0 and 1 needs the password first.")
    .field_doc("last_word_read", "Bits co17 to co14 (LWR): the default read sends word 5 to this word, then starts again.")
    .field_doc("delayed_on", "Bits co13 and co12: how long the chip waits before it starts sending, in bit periods (BP).")
    .field_doc("psk_carrier", "Bits co11 and co10: the PSK subcarrier. Used only with a PSK encoder; 0 on an EM4305.")
    .field_doc("encoder", "Bits co9 to co6: how the chip encodes the bits it sends. An EM4305 has Manchester and Bi-phase.")
    .field_doc("data_rate", "Bits co5 to co0, a number n: each bit the chip sends lasts 2n + 2 carrier cycles, so 15 is RF/32 and 31 is RF/64.")
}

/// Which words a protection word protects, by bit.
const PROTECTED: &[(u32, &str)] = &[
    (0, "word 0"),
    (1, "word 1"),
    (2, "word 2"),
    (3, "word 3"),
    (4, "word 4"),
    (5, "word 5"),
    (6, "word 6"),
    (7, "word 7"),
    (8, "word 8"),
    (9, "word 9"),
    (10, "word 10"),
    (11, "word 11"),
    (12, "word 12"),
    (13, "word 13"),
];

/// An EM4205/EM4305 protection word, word 14 or 15, from bit 31 down.
fn protection() -> T {
    T::structure(
        "ProtectionWord",
        vec![
            ("pr16_31", bits(16)),
            ("active", bits(1)),
            ("protects_14_15", bits(1)),
            ("write_protected", T::flags("WriteProtected", bits(14), PROTECTED)),
        ],
    )
    .machinery(&["pr16_31"])
    .field_doc("active", "Bit pr15: this is the protection word in use.")
    .field_doc("protects_14_15", "Bit pr14: words 14 and 15 are write protected.")
    .field_doc("write_protected", "Bits pr13 to pr0: the words that cannot be written.")
}

/// An EM4x69 protection word, word 3: two bits for each word, word 15's at
/// the top.
fn protection_x69() -> T {
    let names: Vec<String> = (0..16).rev().map(|n| format!("word_{n}_lock")).collect();
    let fields: Vec<(&str, T)> = names.iter().map(|n| (n.as_str(), bits(2))).collect();
    T::structure("Em4x69Protection", fields).doc("Two bits for each word, word 15 at the top. A word whose two bits are not 0 is write protected.")
}

/// Whether word 4 sets the chip up to send a credential: this `encoder`,
/// the default read ending at word `last`, inverted data off and pigeon mode
/// off. A chip that sends its bits inverted is not decoded.
fn emulates(encoder: i128, last: i128) -> E {
    word_bits(4, 9, 4)
        .equal_to(E::lit(encoder))
        .both(word_bits(4, 17, 4).equal_to(E::lit(last)))
        .both(word_bits(4, 26, 2).equal_to(E::lit(0)))
}

/// Bit `i` of what the default read sends: bit 0 of word 5 first.
fn sent(i: u32) -> E {
    word_bits(5 + i / 32, i % 32, 1)
}

/// The terms joined by `op` as a balanced tree, so that the expression is
/// only as deep as the log of how many terms there are.
fn tree(mut terms: Vec<E>, op: fn(E, E) -> E) -> E {
    match terms.len() {
        0 => E::lit(0),
        1 => terms.pop().unwrap(),
        n => {
            let right = terms.split_off(n / 2);
            op(tree(terms, op), tree(right, op))
        }
    }
}

fn or_all(terms: Vec<E>) -> E {
    tree(terms, E::bit_or)
}

fn xor_all(terms: Vec<E>) -> E {
    tree(terms, E::bit_xor)
}

fn sum_all(terms: Vec<E>) -> E {
    tree(terms, E::add)
}

fn computed_hex(name: &str, e: E) -> T {
    T::enumeration_hex(name, T::computed(e), &[])
}

/// The 64 bits of an EM4100 ID as the chip sends them, in words 5 and 6:
/// nine 1 bits, ten rows of four data bits each followed by an even parity
/// bit, four column parity bits, and a 0 stop bit. The data bits of a row
/// are sent most significant first.
fn em4100() -> T {
    let data_bit = |k: u32, m: u32| sent(9 + 5 * k + m);
    let id = or_all((0..10).flat_map(|k| (0..4).map(move |m| (k, m))).map(|(k, m)| data_bit(k, m).shl(E::lit(i128::from(39 - (4 * k + m))))).collect());
    let header = or_all((0..9).map(|i| sent(i).shl(E::lit(i128::from(i)))).collect());
    let rows = sum_all((0..10).map(|k| xor_all((0..5).map(|m| sent(9 + 5 * k + m)).collect())).collect());
    let columns = sum_all((0..4).map(|c| xor_all((0..10).map(|k| data_bit(k, c)).chain([sent(59 + c)]).collect())).collect());
    T::structure(
        "Em4100",
        vec![
            ("id", computed_hex("Em4100Id", id.clone())),
            ("customer_id", computed_hex("Em4100Customer", id.clone().shr(E::lit(32)))),
            ("card_number", T::computed(id.and(E::lit(0xFFFF_FFFFi128)))),
            ("header", computed_hex("Em4100Header", header)),
            ("row_parity_errors", T::computed(rows)),
            ("column_parity_errors", T::computed(columns)),
            ("stop_bit", T::computed(sent(63))),
        ],
    )
    .machinery(&["header", "row_parity_errors", "column_parity_errors", "stop_bit"])
    .field_valid("header", Valid::Expr { expr: E::This.equal_to(E::lit(0x1FF)), msg: Some("An EM4100 ID starts with nine 1 bits".into()) })
    .field_valid("row_parity_errors", Valid::Eq(E::lit(0)))
    .field_valid("column_parity_errors", Valid::Eq(E::lit(0)))
    .field_valid("stop_bit", Valid::Eq(E::lit(0)))
    .doc("The EM4100 ID in words 5 and 6. The configuration word sets the chip to send them as an EM4100 tag does: Manchester encoding, with the default read ending at word 6.")
    .field_doc("id", "The 40-bit ID. EM4100 readers print it as 10 hex digits, with leading zeros.")
    .field_doc("customer_id", "The first 2 hex digits of the ID: the version or customer ID.")
    .field_doc("card_number", "The last 8 hex digits of the ID, in decimal.")
    .field_doc("header", "Nine 1 bits, sent first. Shown as a number whose bit 0 is the first bit sent, so 0x1ff.")
    .field_doc("row_parity_errors", "How many of the 10 rows of the ID have odd parity. Each row is 4 data bits and an even parity bit.")
    .field_doc("column_parity_errors", "How many of the 4 column parity bits are wrong.")
    .field_doc("stop_bit", "The last bit sent, 0.")
}

/// Data bit `j` of an FDX-B telegram: after the 11-bit header the data is
/// sent in groups of 8 bits, each followed by a 1 control bit.
fn fdx_bit(j: u32) -> E {
    sent(11 + 9 * (j / 8) + j % 8)
}

/// Data bits `from` to `from + width - 1`, the first of them the least
/// significant.
fn fdx_bits(from: u32, width: u32) -> E {
    or_all((0..width).map(|k| fdx_bit(from + k).shl(E::lit(i128::from(k)))).collect())
}

/// CRC-16/KERMIT (polynomial 0x1021, reflected, initial value 0) over 8
/// bytes. The CRC has no initial or final XOR, so it is linear: the CRC of
/// any message is the XOR of the CRCs of its set bits on their own. This is
/// the CRC of the message with only data bit `j` set.
fn crc_of_bit(j: u32) -> i128 {
    let mut crc: u16 = 0;
    for byte in 0..8 {
        crc ^= if byte == j / 8 { 1 << (j % 8) } else { 0 };
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0x8408 } else { crc >> 1 };
        }
    }
    i128::from(crc)
}

/// The FDX-B telegram (ISO 11784/11785) this chip sends, in words 5 to 8: an
/// 11-bit header, 0000000000 then 1, then 104 data bits in 13 groups of 8,
/// each group followed by a 1 control bit. Each field is sent least
/// significant bit first.
fn fdx_b() -> T {
    let header = or_all((0..11).map(|i| sent(i).shl(E::lit(i128::from(i)))).collect());
    let control = sum_all((0..13).map(|g| E::lit(1).sub(sent(11 + 9 * g + 8))).collect());
    let crc = xor_all((0..64).map(|j| fdx_bit(j).mul(E::lit(crc_of_bit(j)))).collect());
    T::structure(
        "FdxB",
        vec![
            ("country_code", T::enumeration("CountryCode", T::computed(fdx_bits(38, 10)), &[(999, "test tag")])),
            ("national_id", T::computed(fdx_bits(0, 38))),
            ("data_block", T::computed(fdx_bits(48, 1))),
            ("reserved", T::computed(fdx_bits(49, 14))),
            ("animal", T::computed(fdx_bits(63, 1))),
            ("crc", computed_hex("FdxBCrc", fdx_bits(64, 16))),
            ("extension", computed_hex("FdxBExtension", fdx_bits(80, 24))),
            ("header", computed_hex("FdxBHeader", header)),
            ("control_bit_errors", T::computed(control)),
        ],
    )
    .machinery(&["header", "control_bit_errors"])
    .field_valid("crc", Valid::Expr { expr: E::This.equal_to(crc), msg: Some("CRC does not match the first 64 data bits".into()) })
    .field_valid("header", Valid::Expr { expr: E::This.equal_to(E::lit(0x400)), msg: Some("An FDX-B telegram starts with ten 0 bits and a 1".into()) })
    .field_valid("control_bit_errors", Valid::Eq(E::lit(0)))
    .doc("The FDX-B animal ID (ISO 11784/11785) in words 5 to 8. The configuration word sets the chip to send them as an FDX-B tag does: Bi-phase encoding, with the default read ending at word 8.")
    .field_doc("country_code", "A country's ISO 3166 numeric code, a manufacturer's code from 900 to 998, or 999 for a test tag.")
    .field_doc("national_id", "The animal's number within its country or manufacturer code, up to 12 digits.")
    .field_doc("data_block", "1 when the extension holds data.")
    .field_doc("reserved", "14 bits that ISO 11784 reserves.")
    .field_doc("animal", "1 when the tag is used to identify an animal.")
    .field_doc("crc", "CRC-16 of the first 64 data bits.")
    .field_doc("extension", "24 bits of extra data, such as a temperature on a sensor tag. The CRC does not cover them.")
    .field_doc("header", "Ten 0 bits and a 1, sent first. Shown as a number whose bit 0 is the first bit sent, so 0x400.")
    .field_doc("control_bit_errors", "How many of the 13 control bits are 0. Each group of 8 data bits is followed by a 1.")
}

#[cfg(test)]
mod tests {
    use super::crc_of_bit;

    /// The CRC of 8 bytes, worked out bit by bit, is the XOR of the CRCs of
    /// their set bits.
    #[test]
    fn the_crc_is_the_xor_of_each_set_bits_crc() {
        let msg = b"12345678";
        let mut direct: u16 = 0;
        for b in msg {
            direct ^= u16::from(*b);
            for _ in 0..8 {
                direct = if direct & 1 == 1 { (direct >> 1) ^ 0x8408 } else { direct >> 1 };
            }
        }
        let by_bits = (0..64).filter(|j| msg[(j / 8) as usize] >> (j % 8) & 1 == 1).fold(0, |acc, j| acc ^ crc_of_bit(j));
        assert_eq!(by_bits, i128::from(direct));
    }
}
