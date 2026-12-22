//! T5577 and T5555 dumps: FileTypes `t55x7` and `t5555`.
//!
//! A T55x7 (T5577, ATA5577, T5557) has eight 32-bit blocks on page 0 and four
//! on page 1. The dump keeps them as `blocks."0"` to `"7"` (page 0) and
//! `"8"` to `"11"` (page 1), each word most significant byte first, with the
//! lock bits left out. Page 0 block 0 is the configuration block, which says
//! how the tag sends its data: bit rate, modulation, and the last block sent
//! (MAXBLK). Blocks 1 to MAXBLK are what a reader sees, sent from the top bit
//! of block 1 on, so a T5577 written to look like another tag holds that
//! tag's whole over-the-air frame there. Page 0 block 7 is the password when
//! the configuration's PWD bit is set. Page 1 block 0 is page 0 block 0 read
//! again, blocks 1 and 2 are the factory's traceability data and block 3 is
//! the analogue front end's option register.
//!
//! The configuration has two layouts on a T5577: basic mode, which is the
//! e5550 and T5557 compatible one, and extended mode, chosen by master key 6
//! or 9 with the X-mode bit set. A T5555 (Q5) has a third layout of its own.
//! Its layout here is from the Proxmark3 client's printout and has not been
//! checked against a T5555 data sheet. Nothing in the Proxmark3 client writes
//! a `t5555` dump, so it has no sample.
//!
//! A T5555 has eight blocks and no page 1, so a `t5555` dump's bytes after
//! block 7 are read as `rest`.
//!
//! The emulated tag is recognised from the configuration's modulation and
//! the start of block 1, which is where the frame's own header is sent:
//! Manchester with nine 1 bits is EM4100, FSK2a (on a T5555, FSK2) with the
//! preamble 0x1D is HID Prox, and bi-phase with ten 0 bits and a 1 is an
//! FDX-B (ISO 11784 and 11785) animal tag. Other tags cloned onto a T5577
//! share these modulations (AWID and Paradox use FSK2a, Viking uses
//! Manchester, Jablotron uses bi-phase), so the modulation alone would read
//! their data as the wrong tag. The frame is read a second time over blocks
//! 1 to MAXBLK as the `credential` field, bit by bit, beside the blocks
//! themselves, which stay where the dump puts them.
//!
//! Facts not checked against a primary source: the HID Prox frame (preamble
//! 0x1D, Manchester pairs 01 for 0 and 10 for 1, and the fixed bit 37 and
//! sentinel ahead of the Wiegand bits), and the FDX-B CRC, which is the
//! Proxmark3 client's (polynomial 0x1021, initial value 0, sent bits fed in
//! the order sent, result read least significant bit first).

use super::proxmark::{self, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T, Valid};

/// Which configuration layout the dump's chip has. The dump says which in
/// its FileType; memory with no JSON around it is read as a T5577.
#[derive(Clone, Copy, PartialEq)]
enum Chip {
    T5577,
    T5555,
}

pub(super) fn template(name: &str) -> Template {
    let config = hex_sized("configuration block", 4, T::hex_number(T::u32(Big)), "The configuration block should be 4 bytes (8 hex digits)");
    let card = JsonSchema::object(Some("Card"), vec![("ConfigBlock", config)]);
    let schema = proxmark::dump(card, vec![]);
    let memory = T::matches(
        E::within(&["json", "FileType"]),
        vec![("t5555", proxmark::joined_blocks(4, proxmark::copied_in_card(memory(Chip::T5555), "configuration", "ConfigBlock")))],
        proxmark::joined_blocks(4, proxmark::copied_in_card(memory(Chip::T5577), "configuration", "ConfigBlock")),
    );
    proxmark::template(name, schema, memory)
}

/// The memory on its own, read as a T5577's.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory(Chip::T5577))
}

// ---------------------------------------------------------------------------
// Reading bits

/// A field of `bits` bits, most significant bit first.
fn bits(bits: u32) -> T {
    T::UInt { bits, endian: Big }
}

/// Joins `terms` with `op` as a balanced tree, so that a sum of 64 terms is
/// six levels deep rather than 64.
fn fold(mut terms: Vec<E>, op: fn(E, E) -> E) -> E {
    if terms.len() == 1 {
        return terms.pop().unwrap();
    }
    let right = terms.split_off(terms.len() / 2);
    op(fold(terms, op), fold(right, op))
}

fn or(a: E, b: E) -> E {
    a.bit_or(b)
}

fn xor(a: E, b: E) -> E {
    a.bit_xor(b)
}

/// The bit `skip` bits on from where the asking field starts, as 0 or 1.
fn sent(skip: u32) -> E {
    E::peek_at(E::lit(i128::from(skip)), 1, Big)
}

/// A number made of the bits at `positions`, the first of them its least
/// significant bit: how FDX-B sends each of its fields.
fn lsb_first(positions: impl Iterator<Item = u32>) -> E {
    fold(positions.enumerate().map(|(k, p)| sent(p).shl(E::lit(k as i128))).collect(), or)
}

/// A number made of the bits at `positions`, the first of them its most
/// significant bit.
fn msb_first(positions: &[u32]) -> E {
    let n = positions.len() as i128;
    fold(positions.iter().enumerate().map(|(k, &p)| sent(p).shl(E::lit(n - 1 - k as i128))).collect(), or)
}

/// The XOR of the four low bits of `x`: 1 when an odd number of them are set.
fn parity4(x: E) -> E {
    fold((0..4).map(|b| x.clone().bit(b)).collect(), xor)
}

/// A bit that should be `want`.
fn should_be(want: i128, msg: &str) -> Valid {
    Valid::Expr { expr: E::This.equal_to(E::lit(want)), msg: Some(msg.into()) }
}

// ---------------------------------------------------------------------------
// The configuration block

/// The configuration block as one number. Block 0 is always at the start of
/// the memory, so any field can read it.
fn config() -> E {
    E::PeekIn { at: Box::new(E::lit(0)), bits: 32, endian: Big }
}

/// `width` bits of the configuration from bit `top` down, bit 0 being the
/// last bit of the block. Only those bits are read, so that a dump with
/// another byte of the block unknown still has them.
fn config_bits(top: u32, width: u32) -> E {
    E::PeekIn { at: Box::new(E::lit(i128::from(31 - top))), bits: width, endian: Big }
}

/// Whether byte `n` of the configuration is in the dump.
fn have_config_byte(n: i128) -> E {
    E::readable(E::lit(n), E::lit(1))
}

/// Whether the master key is one that extended mode has: 6 or 9.
fn extended_key() -> E {
    let key = config_bits(31, 4);
    key.clone().equal_to(E::lit(6)).either(key.equal_to(E::lit(9)))
}

fn x_mode() -> E {
    config_bits(17, 1).equal_to(E::lit(1))
}

/// 1 when a T5577's configuration is in extended mode: master key 6 or 9
/// with the X-mode bit set. Either of the two is enough to say it is not, so
/// the one that is in the dump is asked first.
fn extended() -> E {
    E::cond(have_config_byte(1), x_mode().both(extended_key()), extended_key().both(x_mode()))
}

/// Whether the dump has enough of a T5577's configuration for [`extended`].
fn mode_is_known() -> E {
    let key = || have_config_byte(0);
    E::cond(have_config_byte(1), key().either(x_mode().negate()), key().both(extended_key().negate()))
}

fn modulation_of(chip: Chip) -> E {
    match chip {
        Chip::T5577 => config_bits(16, 5),
        Chip::T5555 => config_bits(6, 3),
    }
}

fn max_block_of(chip: Chip) -> E {
    match chip {
        Chip::T5577 => config_bits(7, 3),
        Chip::T5555 => config_bits(3, 3),
    }
}

fn pwd_of(chip: Chip) -> E {
    match chip {
        Chip::T5577 => config_bits(4, 1),
        Chip::T5555 => config_bits(10, 1),
    }
}

const BIT_RATES: &[(i128, &str)] = &[(0, "RF/8"), (1, "RF/16"), (2, "RF/32"), (3, "RF/40"), (4, "RF/50"), (5, "RF/64"), (6, "RF/100"), (7, "RF/128")];

const MODULATIONS: &[(i128, &str)] = &[
    (0, "direct"),
    (1, "PSK1"),
    (2, "PSK2"),
    (3, "PSK3"),
    (4, "FSK1"),
    (5, "FSK2"),
    (6, "FSK1a"),
    (7, "FSK2a"),
    (8, "Manchester"),
    (16, "bi-phase"),
];

const EXTENDED_MODULATIONS: &[(i128, &str)] = &[
    (0, "direct"),
    (1, "PSK1"),
    (2, "PSK2"),
    (3, "PSK3"),
    (4, "FSK1"),
    (5, "FSK2"),
    (6, "FSK1a"),
    (7, "FSK2a"),
    (8, "Manchester"),
    (16, "bi-phase"),
    (24, "differential bi-phase"),
];

/// Values 4 and 5 are FSK1 and FSK2, as the Proxmark3 source's T5555
/// constants name them: its HID clone for a T5555 writes FSK2 with the
/// inverse bit set to send HID's FSK2a. The Proxmark3 client's printout of a
/// T5555 configuration calls the same values FSK1a and FSK2a.
const T5555_MODULATIONS: &[(i128, &str)] =
    &[(0, "Manchester"), (1, "PSK1"), (2, "PSK2"), (3, "PSK3"), (4, "FSK1"), (5, "FSK2"), (6, "bi-phase"), (7, "NRZ (direct)")];

const PSK_CARRIERS: &[(i128, &str)] = &[(0, "RF/2"), (1, "RF/4"), (2, "RF/8")];

/// A 6-bit rate `n` and the bit rate it gives, RF/(2n+2): extended mode's
/// and the T5555's.
fn rate_fields() -> Vec<(&'static str, T)> {
    vec![("bit_rate_n", bits(6)), ("bit_rate", T::computed_text(E::words("RF/{}", E::field("bit_rate_n").mul(E::lit(2)).add(E::lit(2)))))]
}

const RATE_N_DOC: &str = "n in the bit rate RF/(2n+2): the number of carrier periods per data bit.";
const MAX_BLOCK_DOC: &str = "The last block the tag sends when read. Blocks 1 to MAXBLK are sent in order, over and over.";
const PWD_DOC: &str = "1 when the tag needs the password in page 0 block 7 before it can be written.";
const AOR_DOC: &str = "Answer on request: 1 when the tag stays silent until a reader wakes it with the password.";
const INIT_DELAY_DOC: &str = "1 when the tag waits about 67 ms after power-on before it sends.";

/// A T5577's configuration in basic mode, the layout compatible with the
/// e5550 and T5557.
fn basic_config() -> T {
    T::structure(
        "BasicConfiguration",
        vec![
            ("master_key", bits(4)),
            ("reserved", bits(7)),
            ("bit_rate", T::enumeration("BitRate", bits(3), BIT_RATES)),
            ("x_mode", bits(1)),
            ("modulation", T::enumeration("Modulation", bits(5), MODULATIONS)),
            ("psk_carrier", T::enumeration("PskCarrier", bits(2), PSK_CARRIERS)),
            ("aor", bits(1)),
            ("otp", bits(1)),
            ("max_block", bits(3)),
            ("pwd", bits(1)),
            ("st", bits(1)),
            ("fast_write", bits(1)),
            ("inverse_data", bits(1)),
            ("init_delay", bits(1)),
        ],
    )
    .field_valid("reserved", should_be(0, "Should be 0"))
    .field_doc("master_key", "6 or 9 with X-mode set selects extended mode. 6 also locks out the chip's test mode.")
    .field_doc("bit_rate", "Carrier periods per data bit.")
    .field_doc("x_mode", "1 selects extended mode when the master key is 6 or 9.")
    .field_doc("psk_carrier", "The subcarrier for PSK modulation. Other modulations ignore it.")
    .field_doc("aor", AOR_DOC)
    .field_doc("otp", "One-time programmable in extended mode. The data sheet says basic mode keeps this bit 0.")
    .field_doc("max_block", MAX_BLOCK_DOC)
    .field_doc("pwd", PWD_DOC)
    .field_doc("st", "Sequence terminator: 1 when the tag marks the start of each repeat of the data blocks.")
    .field_doc("fast_write", "Fast write in extended mode. The data sheet says basic mode keeps this bit 0.")
    .field_doc("inverse_data", "Inverse data in extended mode. The data sheet says basic mode keeps this bit 0.")
    .field_doc("init_delay", INIT_DELAY_DOC)
}

/// A T5577's configuration in extended mode.
fn extended_config() -> T {
    let mut fields = vec![("master_key", bits(4)), ("reserved", bits(4))];
    fields.extend(rate_fields());
    fields.extend([
        ("x_mode", bits(1)),
        ("modulation", T::enumeration("ExtendedModulation", bits(5), EXTENDED_MODULATIONS)),
        ("psk_carrier", T::enumeration("PskCarrier", bits(2), PSK_CARRIERS)),
        ("aor", bits(1)),
        ("otp", bits(1)),
        ("max_block", bits(3)),
        ("pwd", bits(1)),
        ("sst", bits(1)),
        ("fast_write", bits(1)),
        ("inverse_data", bits(1)),
        ("init_delay", bits(1)),
    ]);
    T::structure("ExtendedConfiguration", fields)
        .field_valid("reserved", should_be(0, "Should be 0"))
        .field_doc("master_key", "6 or 9, with X-mode set: extended mode.")
        .field_doc("bit_rate_n", RATE_N_DOC)
        .field_doc("x_mode", "1: extended mode.")
        .field_doc("psk_carrier", "The subcarrier for PSK modulation. Other modulations ignore it.")
        .field_doc("aor", AOR_DOC)
        .field_doc("otp", "One-time programmable (OTP).")
        .field_doc("max_block", MAX_BLOCK_DOC)
        .field_doc("pwd", PWD_DOC)
        .field_doc("sst", "Sequence start marker: 1 when the tag marks the start of each repeat of the data blocks.")
        .field_doc("fast_write", "1 when the reader may write to the tag with the faster downlink timing.")
        .field_doc("inverse_data", "1 when the tag sends each data bit inverted.")
        .field_doc("init_delay", INIT_DELAY_DOC)
}

/// A T5555's configuration.
fn t5555_config() -> T {
    let mut fields = vec![("master_key", bits(4)), ("reserved", bits(8)), ("page_select", bits(1)), ("fast_write", bits(1))];
    fields.extend(rate_fields());
    fields.extend([
        ("aor", bits(1)),
        ("pwd", bits(1)),
        ("psk_carrier", T::enumeration("PskCarrier", bits(2), PSK_CARRIERS)),
        ("inverse_data", bits(1)),
        ("modulation", T::enumeration("T5555Modulation", bits(3), T5555_MODULATIONS)),
        ("max_block", bits(3)),
        ("st", bits(1)),
    ]);
    T::structure("T5555Configuration", fields)
        .field_valid("master_key", should_be(6, "Should be 6"))
        .field_valid("reserved", should_be(0, "Should be 0"))
        .field_doc("bit_rate_n", RATE_N_DOC)
        .field_doc("aor", AOR_DOC)
        .field_doc("pwd", PWD_DOC)
        .field_doc("psk_carrier", "The subcarrier for PSK modulation. Other modulations ignore it.")
        .field_doc("inverse_data", "1 when the tag sends each data bit inverted.")
        .field_doc("modulation", "With inverse_data set to 1, FSK1 is sent as FSK1a and FSK2 as FSK2a.")
        .field_doc("max_block", MAX_BLOCK_DOC)
        .field_doc("st", "Sequence terminator: 1 when the tag marks the start of each repeat of the data blocks.")
}

fn configuration(chip: Chip) -> T {
    let layout = match chip {
        // Both modes as fields of one structure, each there only in its own
        // mode, rather than a switch: the structure reads its fields apart
        // from the blocks beside it.
        Chip::T5577 => {
            let modes = T::structure("Configuration", vec![("basic_mode", T::when(extended().negate(), basic_config())), ("extended_mode", T::when(extended(), extended_config()))])
                .field_doc("basic_mode", "The layout compatible with the e5550 and T5557, used unless the master key is 6 or 9 with X-mode set.")
                .field_doc("extended_mode", "The layout used when the master key is 6 or 9 with X-mode set.");
            // Without the bytes that say which mode it is, block 0 is 4 bytes.
            T::switch(mode_is_known(), vec![(1, modes)], T::bytes(E::lit(4)))
        }
        Chip::T5555 => t5555_config(),
    };
    T::sized(E::lit(4), layout)
}

// ---------------------------------------------------------------------------
// Pages

fn word() -> T {
    T::hex_number(T::u32(Big))
}

/// Page 0 block 7: the password when the configuration's PWD bit is set,
/// and otherwise user data. When the dump does not have the PWD bit, 4 bytes
/// that are not named as either.
fn block_7(chip: Chip) -> T {
    let pwd = pwd_of(chip);
    let pwd_byte = match chip {
        Chip::T5577 => 3,
        Chip::T5555 => 2,
    };
    let block = T::structure("Block7", vec![("password", T::when(pwd.clone(), word())), ("data", T::when(pwd.negate(), T::bytes(E::lit(4))))]);
    T::sized(E::lit(4), T::switch(have_config_byte(pwd_byte), vec![(1, block)], T::bytes(E::lit(4))))
}

/// Manufacturers, by the code in the traceability data.
const MANUFACTURERS: &[(i128, &str)] = &[(0x15, "Atmel (Microchip)"), (0x39, "Silicon Craft"), (0x65, "Tendyron")];

const CHIP_IDS: &[(i128, &str)] = &[(1, "ATA5577M1"), (2, "ATA5577M2"), (3, "ATA5577M3")];

/// Page 1 blocks 1 and 2: the factory's traceability data, locked at the
/// factory. Copies and clones often have zeroes here.
fn traceability() -> T {
    T::structure(
        "Traceability",
        vec![
            ("acl", T::hex_number(T::u8())),
            ("manufacturer", T::enumeration_hex("Manufacturer", T::u8(), MANUFACTURERS)),
            ("chip_id", T::enumeration("ChipId", bits(5), CHIP_IDS)),
            ("ic_revision", bits(3)),
            ("year", bits(4)),
            ("quarter", bits(2)),
            ("lot", bits(14)),
            ("wafer", bits(5)),
            ("die", bits(15)),
        ],
    )
    .field_doc("acl", "Allocation class: 0xE0 on an Atmel chip.")
    .field_doc("year", "The last digit of the year the chip was made.")
    .field_doc("lot", "Production lot number.")
    .field_doc("die", "The die's number on its wafer.")
}

/// Page 1: page 0 block 0 again, the traceability data and the option
/// register.
fn page_1() -> T {
    T::structure(
        "Page1",
        vec![("block_0", T::if_room(word())), ("traceability", T::if_room(T::sized(E::lit(8), traceability()))), ("block_3", T::if_room(word()))],
    )
    .field_valid("block_0", Valid::Expr { expr: E::This.equal_to(config()), msg: Some("Differs from the configuration block in page 0".into()) })
    .field_doc("block_0", "The configuration block: page 1 block 0 reads page 0 block 0.")
    .field_doc("traceability", "Blocks 1 and 2: who made the chip, and when. Written and locked at the factory.")
    .field_doc("block_3", "The analogue front end's option register.")
}

// ---------------------------------------------------------------------------
// What the tag emulates

const EMULATIONS: &[(i128, &str)] = &[
    (NONE, "not decoded"),
    (EM4100, "EM4100"),
    (HID, "HID Prox"),
    (FDX_B, "FDX-B"),
    (NO_EM4100_HEADER, "not decoded: no EM4100 header"),
    (NO_HID_PREAMBLE, "not decoded: no HID Prox preamble"),
    (NO_FDX_B_HEADER, "not decoded: no FDX-B header"),
];

const NONE: i128 = 0;
const EM4100: i128 = 1;
const HID: i128 = 2;
const FDX_B: i128 = 3;
const NO_EM4100_HEADER: i128 = 4;
const NO_HID_PREAMBLE: i128 = 5;
const NO_FDX_B_HEADER: i128 = 6;

/// The first `width` bits of block 1, the first bits the tag sends.
fn block_1_top(width: u32) -> E {
    E::PeekIn { at: Box::new(E::lit(32)), bits: width, endian: Big }
}

/// Which tag the memory is set up to look like: the configuration's
/// modulation says which tag to try, and the start of block 1 has to be that
/// tag's header. A modulation with the wrong header gives the `NO_` value
/// for the tag tried. `NONE` for any other modulation, and when the memory
/// stops before block 1.
fn emulation(chip: Chip) -> E {
    let m = modulation_of(chip);
    let is = |v: i128| m.clone().equal_to(E::lit(v));
    let (em, hid, fdx) = match chip {
        Chip::T5577 => (is(8), is(7), is(16).either(is(24).both(extended()))),
        Chip::T5555 => (is(0), is(5), is(6)),
    };
    let check = |header: E, yes: i128, no: i128| E::cond(header, E::lit(yes), E::lit(no));
    let kind = E::cond(
        em,
        check(block_1_top(9).equal_to(E::lit(0x1FF)), EM4100, NO_EM4100_HEADER),
        E::cond(
            hid,
            check(block_1_top(8).equal_to(E::lit(0x1D)), HID, NO_HID_PREAMBLE),
            E::cond(fdx, check(block_1_top(11).equal_to(E::lit(1)), FDX_B, NO_FDX_B_HEADER), E::lit(NONE)),
        ),
    );
    E::cond(E::SpaceSize.less_than(E::lit(8)), E::lit(NONE), kind)
}

/// How many bytes the tag sends when read: blocks 1 to MAXBLK, as far as the
/// memory holds them.
fn sent_bytes(chip: Chip) -> E {
    E::cond(E::SpaceSize.less_than(E::lit(4)), E::lit(0), E::Min(Box::new(max_block_of(chip).mul(E::lit(4))), Box::new(E::SpaceSize.sub(E::lit(4)))))
}

/// The emulated tag's frame, read over blocks 1 onward, when the tag sends
/// enough bytes to hold it. Nothing otherwise.
fn credential(chip: Chip) -> T {
    let room = |bytes: i128| E::lit(bytes - 1).less_than(sent_bytes(chip));
    let frames = sent_bytes(chip).div(E::lit(8));
    // Each 64 bits with the EM4100 header is a frame. Bits without it are
    // left as bytes rather than marked as a frame with errors.
    let header = E::cond(E::peek_at(E::lit(0), 9, Big).equal_to(E::lit(0x1FF)), E::lit(1), E::lit(0));
    let frame = T::switch(header, vec![(1, em4100_frame())], T::bytes(E::lit(8)));
    let em = T::when(room(8), T::at_space(E::lit(4), T::array(frame, frames)));
    let hid = T::when(room(12), T::at_space(E::lit(4), T::sized(E::lit(12), hid_prox())));
    let fdx = T::when(room(16), T::at_space(E::lit(4), T::sized(E::lit(16), fdx_b())));
    T::switch(emulation(chip), vec![(EM4100, em), (HID, hid), (FDX_B, fdx)], T::when(E::lit(0), T::bytes(E::lit(0))))
}

// ---------------------------------------------------------------------------
// EM4100

/// One EM4100 frame of 64 bits: nine 1 bits, ten rows of four data bits each
/// followed by its even parity bit, four column parity bits, and a 0.
pub(super) fn em4100_frame() -> T {
    let nibble = |i: u32| E::peek_at(E::lit(i128::from(9 + 5 * i)), 4, Big);
    let id = fold((0..10).map(|i| nibble(i).shl(E::lit(i128::from(4 * (9 - i))))).collect(), or);
    let customer = nibble(0).shl(E::lit(4)).bit_or(nibble(1));
    let number = fold((2..10).map(|i| nibble(i).shl(E::lit(i128::from(4 * (9 - i))))).collect(), or);
    let row = T::structure("Row", vec![("data", T::hex_number(bits(4))), ("parity", bits(1))])
        .field_valid("parity", Valid::Expr { expr: E::This.equal_to(parity4(E::field("data"))), msg: Some("Row parity is wrong: the row should have an even number of 1 bits".into()) });
    let columns = fold((0..10).map(|i| E::elem_field("rows", E::lit(i), &["data"])).collect(), xor);
    T::structure(
        "EM4100Frame",
        vec![
            ("id", T::enumeration_hex("hex", T::computed(id), &[])),
            ("customer_id", T::enumeration_hex("hex", T::computed(customer), &[])),
            ("card_number", T::computed(number)),
            ("header", bits(9)),
            ("rows", T::array(row, E::lit(10))),
            ("column_parity", bits(4)),
            ("stop", bits(1)),
        ],
    )
    .machinery(&["rows"])
    .shut(&["rows"])
    .field_valid("header", should_be(0x1FF, "The header should be nine 1 bits"))
    .field_valid("column_parity", Valid::Expr { expr: E::This.equal_to(columns), msg: Some("Column parity is wrong: each column of the 10 rows should have an even number of 1 bits".into()) })
    .field_valid("stop", should_be(0, "The stop bit should be 0"))
    .field_doc("id", "The 10 hex digits of the ID, from the data bits of the 10 rows.")
    .field_doc("customer_id", "The first 2 hex digits of the ID: the version or customer code.")
    .field_doc("card_number", "The last 8 hex digits of the ID, in decimal.")
    .field_doc("rows", "Each row: 4 bits of the ID, then an even parity bit.")
    .field_doc("column_parity", "Even parity of each of the 4 bit columns of the rows.")
}

// ---------------------------------------------------------------------------
// HID Prox

const MANCHESTER: &[(i128, &str)] = &[(0b01, "0"), (0b10, "1")];

/// 2 to the power `n`, less 1: the low `n` bits set.
fn mask(n: u32) -> E {
    E::lit((1i128 << n) - 1)
}

/// The 96-bit HID Prox frame: the preamble 0x1D, then 44 bits, each sent as
/// two bits (01 for 0, 10 for 1). The 44 bits are a header, a 1 bit marking
/// where the Wiegand bits start, and the Wiegand bits. A 26-bit card is
/// decoded as H10301.
fn hid_prox() -> T {
    let data = msb_first(&(0..44).map(|i| 8 + 2 * i).collect::<Vec<_>>());
    let below_37 = E::field("data").and(mask(37));
    // With bit 37 set, a 1 bit below it marks where the Wiegand bits start.
    // With bit 37 clear, the card has 37 Wiegand bits (H10304), as the
    // Proxmark3 client reads it.
    let bit_37 = E::field("data").bit(37);
    let length = T::when(
        bit_37.clone().both(below_37.clone().not_equal(E::lit(0))).either(bit_37.clone().negate().both(E::field("data").not_equal(E::lit(0)))),
        T::computed(E::cond(bit_37, below_37.clone().log2(), E::lit(37))),
    );
    let wiegand = E::field("data").and(mask(26));
    let w = |top: u32, width: u32| E::bit_field(wiegand.clone(), top, width);
    let even_over = fold((13..25).map(|b| wiegand.clone().bit(b)).collect(), xor);
    let odd_over = fold((1..13).map(|b| wiegand.clone().bit(b)).collect(), xor).bit_xor(E::lit(1));
    let h10301 = T::structure(
        "H10301",
        vec![
            ("facility_code", T::computed(w(24, 8))),
            ("card_number", T::computed(w(16, 16))),
            ("even_parity", T::computed(w(25, 1))),
            ("odd_parity", T::computed(w(0, 1))),
        ],
    )
    .field_valid("even_parity", Valid::Expr { expr: E::This.equal_to(even_over), msg: Some("Even parity is wrong for Wiegand bits 2 to 13".into()) })
    .field_valid("odd_parity", Valid::Expr { expr: E::This.equal_to(odd_over), msg: Some("Odd parity is wrong for Wiegand bits 14 to 25".into()) })
    .field_doc("even_parity", "Wiegand bit 1: makes bits 1 to 13 hold an even number of 1 bits.")
    .field_doc("odd_parity", "Wiegand bit 26: makes bits 14 to 26 hold an odd number of 1 bits.");
    T::structure(
        "HidProx",
        vec![
            ("data", T::enumeration_hex("hex", T::computed(data), &[])),
            ("wiegand_bits", length),
            ("h10301", T::when(E::field("data").bit(37).both(below_37.shr(E::lit(26)).equal_to(E::lit(1))), h10301)),
            ("preamble", T::hex_number(T::u8())),
            ("manchester", T::array(T::enumeration("ManchesterPair", bits(2), MANCHESTER), E::lit(44))),
        ],
    )
    .machinery(&["manchester"])
    .shut(&["manchester"])
    .field_valid("preamble", should_be(0x1D, "The preamble should be 0x1D"))
    .field_doc("data", "The 44 bits the Manchester pairs stand for.")
    .field_doc("wiegand_bits", "How many Wiegand bits the card has (26 for H10301).")
    .field_doc("h10301", "The standard 26-bit format: a parity bit, an 8-bit facility code, a 16-bit card number and a parity bit.")
    .field_doc("manchester", "Each data bit sent as two bits: 01 for 0, 10 for 1.")
}

// ---------------------------------------------------------------------------
// FDX-B

/// Where data bit `j` of an FDX-B frame is sent: after the 11-bit header,
/// in groups of 8 each followed by a control bit.
fn fdx_position(j: u32) -> u32 {
    11 + 9 * (j / 8) + j % 8
}

/// The data bits `from` to `from + width - 1`, least significant first.
fn fdx_field(from: u32, width: u32) -> E {
    lsb_first((from..from + width).map(fdx_position))
}

/// What the CRC of the 64 data bits would be with only data bit `i` set. The
/// CRC starts at 0 and has no final XOR, so the CRC of any 64 bits is the XOR
/// of these for the bits that are set. The register takes the bits in the
/// order they are sent, with polynomial 0x1021, and is read back least
/// significant bit first, as the CRC field is sent.
fn fdx_crc_of_bit(i: u32) -> u16 {
    let mut reg: u16 = 0;
    for k in 0..64 {
        let top = (reg >> 15) ^ u16::from(k == i);
        reg <<= 1;
        if top & 1 == 1 {
            reg ^= 0x1021;
        }
    }
    reg.reverse_bits()
}

/// The CRC the first 64 data bits should have, from the groups' values:
/// data bit `i` is bit `i % 8` of group `i / 8`. Worked out from the groups
/// rather than by peeking at the bits, because a check is asked after the
/// whole frame is read, where there is nothing left to peek at.
fn fdx_crc() -> E {
    let bit = |i: u32| E::elem_field("groups", E::lit(i128::from(i / 8)), &["value"]).bit(i % 8);
    fold((0..64).map(|i| bit(i).mul(E::lit(i128::from(fdx_crc_of_bit(i))))).collect(), xor)
}

/// The 128-bit FDX-B frame of ISO 11784 and 11785: 10 zeroes and a 1, then
/// 13 groups of 8 data bits, each group followed by a 1. Each field of the
/// data is sent least significant bit first.
pub(super) fn fdx_b() -> T {
    let group = T::structure("Group", vec![("bits", T::hex_number(T::u8())), ("value", T::enumeration_hex("hex", T::computed(reversed(E::field("bits"))), &[])), ("control", bits(1))])
        .field_valid("control", should_be(1, "The control bit should be 1"))
        .field_doc("bits", "The 8 data bits as a number: the first bit sent is the highest bit.")
        .field_doc("value", "The 8 data bits as a number: the first bit sent is the lowest bit.")
        .field_doc("control", "A 1 after every 8 data bits, so the 11-bit header cannot appear in the data.");
    T::structure(
        "FdxB",
        vec![
            ("country", T::computed(fdx_field(38, 10))),
            ("national_id", T::computed(fdx_field(0, 38))),
            ("animal", T::computed(fdx_field(63, 1))),
            ("data_block", T::computed(fdx_field(48, 1))),
            ("reserved", T::enumeration_hex("hex", T::computed(fdx_field(49, 14)), &[])),
            ("crc", T::enumeration_hex("hex", T::computed(fdx_field(64, 16)), &[])),
            ("extension", T::enumeration_hex("hex", T::computed(fdx_field(80, 24)), &[])),
            ("header", bits(11)),
            ("groups", T::array(group, E::lit(13))),
        ],
    )
    .machinery(&["groups"])
    .shut(&["groups"])
    .field_valid("crc", Valid::Expr { expr: E::This.equal_to(fdx_crc()), msg: Some("CRC is wrong for the first 64 data bits".into()) })
    .field_valid("header", should_be(1, "The header should be ten 0 bits and a 1"))
    .field_doc("country", "ISO 3166 numeric country code, or 900 to 998 for a manufacturer's code. 999 is a test tag.")
    .field_doc("national_id", "The 12-digit national identification code.")
    .field_doc("animal", "1 when the tag is used to identify an animal.")
    .field_doc("data_block", "1 when the extension holds data.")
    .field_doc("reserved", "14 bits that ISO 11784 reserves for later use.")
    .field_doc("crc", "CRC-16 (CCITT) of the first 64 data bits.")
    .field_doc("extension", "24 bits of extra data, used when data_block is 1.")
    .field_doc("header", "Ten 0 bits and a 1: the start of each frame.")
    .field_doc("groups", "The 104 data bits, in 13 groups of 8, each group followed by a control bit.")
}

/// The 8 bits of `x` in the opposite order.
fn reversed(x: E) -> E {
    fold((0..8).map(|b| x.clone().bit(b).shl(E::lit(i128::from(7 - b)))).collect(), or)
}

// ---------------------------------------------------------------------------
// The whole memory

const CHIPS: &[(i128, &str)] = &[(5577, "T5577"), (5555, "T5555")];

fn memory(chip: Chip) -> T {
    let code = match chip {
        Chip::T5577 => 5577,
        Chip::T5555 => 5555,
    };
    let emulation = T::structure("Emulation", vec![("emulates", T::enumeration("EmulatedTag", T::computed(emulation(chip)), EMULATIONS)), ("credential", T::sized(E::lit(0), credential(chip)))])
        .field_aside("credential")
        .field_doc("emulates", "The tag this chip is set up to look like, from the configuration's modulation and the header at the start of block 1.")
        .field_doc("credential", "What the tag sends when read: blocks 1 to MAXBLK, decoded as the tag it looks like.");
    let mut fields = vec![
        ("tag", T::enumeration("T55xxChip", T::computed(E::lit(code)), CHIPS)),
        ("emulation", emulation),
        ("configuration", T::if_room(configuration(chip))),
        ("block_1", T::if_room(T::bytes(E::lit(4)))),
        ("block_2", T::if_room(T::bytes(E::lit(4)))),
        ("block_3", T::if_room(T::bytes(E::lit(4)))),
        ("block_4", T::if_room(T::bytes(E::lit(4)))),
        ("block_5", T::if_room(T::bytes(E::lit(4)))),
        ("block_6", T::if_room(T::bytes(E::lit(4)))),
        ("block_7", T::if_room(block_7(chip))),
    ];
    // A T5555 has no page 1.
    if chip == Chip::T5577 {
        fields.push(("page_1", T::when(E::lit(3).less_than(E::Remaining), page_1())));
    }
    fields.push(("rest", T::when(E::Remaining, T::bytes(E::Remaining))));
    let memory = T::structure("T55xxMemory", fields)
        .field_doc("tag", "The chip, from the dump's FileType. A T5577 dump also fits a T5557 or an ATA5577.")
        .field_doc("emulation", "The tag this chip is set up to look like, and the data it sends decoded as that tag.");
    match chip {
        Chip::T5577 => memory
            .field_doc("configuration", "Page 0 block 0: how the tag sends its data. A reader never receives this block in a normal read.")
            .field_doc("block_1", "Page 0 block 1: user data, and the first block the tag sends when read. The tag sends blocks 1 to MAXBLK.")
            .field_doc("block_7", "Page 0 block 7: the password when the configuration's PWD bit is 1; otherwise user data.")
            .field_doc("page_1", "Page 1 blocks 0 to 3.")
            .field_doc("rest", "Bytes after page 1 block 3, which a T55x7 does not have."),
        Chip::T5555 => memory
            .field_doc("configuration", "Block 0: how the tag sends its data. A reader never receives this block in a normal read.")
            .field_doc("block_1", "Block 1: user data, and the first block the tag sends when read. The tag sends blocks 1 to MAXBLK.")
            .field_doc("block_7", "Block 7: the password when the configuration's PWD bit is 1; otherwise user data.")
            .field_doc("rest", "Bytes after block 7, which a T5555 does not have."),
    }
}
