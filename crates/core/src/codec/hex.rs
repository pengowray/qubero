//! Bytes written as hexadecimal text, two digits to a byte: `4821B89C` for the
//! four bytes `48 21 b8 9c`. How a Proxmark3 JSON dump writes a tag's UID and
//! each block of its memory.
//!
//! Not compression: every byte becomes two characters. The map is exact, and
//! the trace says it: each digit pair is one step that made one byte, so a byte
//! of the output leads back to its two digits and the two digits to the byte.
//! Spaces and tabs are read past, as the Proxmark3 loader reads past them, and
//! a run of them between pairs is a step of its own that writes nothing.
//!
//! [`hex_or_dash`] is the same for digits some of which the writer did not
//! know. MifareClassicTool writes `-` for each digit of a byte it could not
//! read, often the six bytes of key A. Such a byte is written as 0, and
//! [`unknown`] says which bytes they are, so that a reader of the output can
//! say they are unknown rather than 0.
//!
//! Not Intel HEX or S-records. Those are formats with records, addresses and
//! checksums of their own, and would be codecs of their own.

use std::ops::Range;

use crate::codec::{frames, Codec, Refusal, StepKind, Trace, TraceBuilder};

/// What stopped a string from decoding as hex, with what a reader needs to
/// find the place: the character and where it is, or how many digits there
/// were. [`hex`] hands the decoder's refusal on as a [`Refusal`] tag, which
/// carries no values; [`fault`] says the same thing in full for a mark on the
/// string itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// A character that is neither a hex digit nor a space or a tab. `at` is
    /// its byte offset in the run, from 0. Every byte before it is a digit or
    /// a blank, so `at` is also how many characters come before it.
    NotHex { ch: char, at: usize },
    /// The digits do not pair up: there are `digits` of them, an odd number.
    OddDigits { digits: usize },
}

impl Fault {
    pub fn refusal(self) -> Refusal {
        match self {
            Fault::NotHex { .. } => Refusal::NotHex,
            Fault::OddDigits { .. } => Refusal::OddHexDigits,
        }
    }

    /// The fault as a line for a mark on the string: `Not hex: "G" at
    /// character 5 of the string`, counting characters from 1.
    pub fn message(self) -> String {
        match self {
            Fault::NotHex { ch, at } => format!("Not hex: \"{}\" at character {} of the string", ch.escape_debug(), at + 1),
            Fault::OddDigits { digits } => format!("Odd number of hex digits: {digits}"),
        }
    }
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// The character at byte `at`, for a refusal that names it. The run is meant
/// to be text, but nothing has checked that it is UTF-8, so a byte that does
/// not start a character is named as the replacement character.
fn char_at(data: &[u8], at: usize) -> char {
    let end = (at + 4).min(data.len());
    let lead = &data[at..end];
    let text = match std::str::from_utf8(lead) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&lead[..e.valid_up_to()]).unwrap_or(""),
    };
    text.chars().next().unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// What a read of a byte whose digits are `-` says.
pub const UNKNOWN: &str = "unknown: the file has \"-\" in place of hex digits";

/// What the decoder makes of its input: the bytes, the trace, and which of
/// the bytes are unknown.
type Decoded = (Vec<u8>, Trace, Vec<Range<u64>>);

/// Two hex digits to a byte, the high nibble first, upper or lower case.
/// Spaces and tabs anywhere are read past. A pair with a blank between its two
/// digits is still one pair, and its step holds the blank, as a base64 group
/// split by a line break holds the break. Any other character is refused, and
/// so is an odd number of digits. An empty run is zero bytes.
pub fn hex(data: &[u8]) -> Result<(Vec<u8>, Trace), Refusal> {
    decode(data, false).map(|(out, trace, _)| (out, trace)).map_err(Fault::refusal)
}

/// [`hex`], with `-` allowed in place of a digit that is not known. A pair
/// with a `-` in it is one unknown byte, whichever digit is the `-`: it is
/// written as 0, is a step of its own kind, and is in [`unknown`].
pub fn hex_or_dash(data: &[u8]) -> Result<(Vec<u8>, Trace), Refusal> {
    decode(data, true).map(|(out, trace, _)| (out, trace)).map_err(Fault::refusal)
}

/// Which bytes of what [`hex_or_dash`] makes of `data` are unknown, in order.
/// Unknown bytes next to each other are one range. None when `data` will not
/// decode.
pub fn unknown(data: &[u8]) -> Vec<Range<u64>> {
    if !data.contains(&b'-') {
        return Vec::new();
    }
    decode(data, true).map_or_else(|_| Vec::new(), |(_, _, unknown)| unknown)
}

/// Whether [`hex_or_dash`] makes at least one known byte of `data`.
pub fn any_known(data: &[u8]) -> bool {
    decode(data, true).is_ok_and(|(out, _, unknown)| unknown.iter().map(|r| r.end - r.start).sum::<u64>() < out.len() as u64)
}

/// Why `data` would not decode as hex, or `None` if it would.
pub fn fault(data: &[u8]) -> Option<Fault> {
    decode(data, false).err()
}

/// Why `data` would not decode with `codec`, which is one of the two here.
/// `None` if it would, and for any other codec.
pub fn fault_in(codec: Codec, data: &[u8]) -> Option<Fault> {
    match codec {
        Codec::Hex => fault(data),
        Codec::HexOrDash => decode(data, true).err(),
        _ => None,
    }
}

fn decode(data: &[u8], dashes: bool) -> Result<Decoded, Fault> {
    decode_with(data, dashes, TraceBuilder::default())
}

/// The decoder, with the builder passed in so that a test can give it a small
/// budget and reach the path where the trace gives up on steps.
fn decode_with(data: &[u8], dashes: bool, mut builder: TraceBuilder) -> Result<Decoded, Fault> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut unknown: Vec<Range<u64>> = Vec::new();
    // The digit at `i`, and nothing for a `-` standing in for one.
    let nibble = |i: usize| match data[i] {
        b'-' if dashes => Ok(None),
        c => digit(c).map(Some).ok_or(Fault::NotHex { ch: char_at(data, i), at: i }),
    };
    let mut given_up = false;
    let mut step = |builder: &mut TraceBuilder, read: usize, wrote: usize, kind: StepKind| {
        if given_up {
            return;
        }
        if builder.over_budget() {
            given_up = true;
            return;
        }
        builder.push(read as u64 * 8, wrote as u64, kind);
    };
    let mut i = 0;
    while i < data.len() {
        if is_blank(data[i]) {
            let start = i;
            while i < data.len() && is_blank(data[i]) {
                i += 1;
            }
            step(&mut builder, start, out.len(), StepKind::Ignored);
            continue;
        }
        let start = i;
        let high = nibble(i)?;
        i += 1;
        while i < data.len() && is_blank(data[i]) {
            i += 1;
        }
        if i == data.len() {
            return Err(Fault::OddDigits { digits: out.len() * 2 + 1 });
        }
        let low = nibble(i)?;
        i += 1;
        let (byte, kind) = match (high, low) {
            (Some(high), Some(low)) => (high << 4 | low, StepKind::Hex(high << 4 | low)),
            _ => {
                let at = out.len() as u64;
                match unknown.last_mut() {
                    Some(last) if last.end == at => last.end += 1,
                    _ => unknown.push(at..at + 1),
                }
                (0, StepKind::HexUnknown)
            }
        };
        step(&mut builder, start, out.len(), kind);
        out.push(byte);
    }
    let trace = if given_up {
        frames::whole(data.len(), out.len())
    } else {
        builder.finish_at(data.len() as u64 * 8, out.len() as u64);
        builder.done()
    };
    Ok((out, trace, unknown))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_digits_make_a_byte_high_nibble_first() {
        let (out, trace) = hex(b"4821B89C").unwrap();
        assert_eq!(out, [0x48, 0x21, 0xb8, 0x9c]);
        trace.check_tiles().unwrap();
        assert_eq!(trace.len(), 4);
        assert_eq!(trace.out_bytes(), 4);
    }

    #[test]
    fn the_codec_is_named_hex_and_decodes() {
        use crate::codec::{decode, decode_traced, Codec, CodecKind};
        assert_eq!(Codec::Hex.as_str(), "hex");
        assert_eq!(Codec::Hex.kind(), CodecKind::Encoding);
        assert_eq!(decode(Codec::Hex, b"4821").unwrap(), [0x48, 0x21]);
        assert_eq!(decode_traced(Codec::Hex, b"4821G").err(), Some(Refusal::NotHex));
    }

    #[test]
    fn upper_and_lower_case_read_the_same() {
        assert_eq!(hex(b"abcdef").unwrap().0, hex(b"ABCDEF").unwrap().0);
        assert_eq!(hex(b"aBcD").unwrap().0, [0xab, 0xcd]);
    }

    #[test]
    fn each_byte_leads_back_to_its_two_digits() {
        let text = b"00 7f\tFF";
        let (out, trace) = hex(text).unwrap();
        assert_eq!(out, [0x00, 0x7f, 0xff]);
        trace.check_tiles().unwrap();
        for (k, at) in [(0u64, 0u64), (1, 3), (2, 6)] {
            let s = trace.map_out(k).unwrap();
            assert_eq!(s.out_bytes, k..k + 1);
            assert_eq!(s.in_bits, at * 8..(at + 2) * 8);
            assert_eq!(s.kind, StepKind::Hex(out[k as usize]));
        }
        // And from a digit to its byte.
        assert_eq!(trace.map_in(4 * 8).unwrap().out_bytes, 1..2);
    }

    #[test]
    fn spaces_and_tabs_are_read_past_as_steps_of_their_own() {
        let (out, trace) = hex(b"  48 \t21  ").unwrap();
        assert_eq!(out, [0x48, 0x21]);
        trace.check_tiles().unwrap();
        let kinds: Vec<StepKind> = (0..trace.len()).map(|k| trace.step(k).unwrap().kind).collect();
        assert_eq!(kinds, [StepKind::Ignored, StepKind::Hex(0x48), StepKind::Ignored, StepKind::Hex(0x21), StepKind::Ignored]);
        assert_eq!(trace.map_in(4 * 8).unwrap().out_bytes, 1..1);
        assert_eq!(trace.map_in(4 * 8).unwrap().in_bits, 4 * 8..6 * 8);
        // A blank between the two digits of a pair is part of the pair.
        let (out, trace) = hex(b"4 8").unwrap();
        assert_eq!(out, [0x48]);
        assert_eq!(trace.len(), 1);
        assert_eq!(trace.step(0).unwrap().in_bits, 0..24);
    }

    #[test]
    fn a_trace_over_its_budget_becomes_one_block_that_still_tiles() {
        let (out, trace, _) = decode_with(b"00 11 22 33", false, TraceBuilder::with_budget(2)).unwrap();
        assert_eq!(out, [0x00, 0x11, 0x22, 0x33]);
        trace.check_tiles().unwrap();
        assert_eq!(trace.len(), 1);
        let s = trace.step(0).unwrap();
        assert_eq!(s.kind, StepKind::Block);
        assert_eq!(s.in_bits, 0..11 * 8);
        assert_eq!(s.out_bytes, 0..4);
    }

    #[test]
    fn an_empty_run_is_no_bytes() {
        let (out, trace) = hex(b"").unwrap();
        assert!(out.is_empty());
        trace.check_tiles().unwrap();
        assert_eq!(hex(b"   ").unwrap().0, b"");
    }

    #[test]
    fn an_odd_number_of_digits_is_refused() {
        assert_eq!(hex(b"482").err(), Some(Refusal::OddHexDigits));
        assert_eq!(fault(b"48 2 ").unwrap(), Fault::OddDigits { digits: 3 });
        assert_eq!(fault(b"4").unwrap().message(), "Odd number of hex digits: 1");
    }

    #[test]
    fn a_character_that_is_not_hex_is_refused_by_name_and_place() {
        assert_eq!(hex(b"4821G0").err(), Some(Refusal::NotHex));
        assert_eq!(fault(b"4821G0").unwrap(), Fault::NotHex { ch: 'G', at: 4 });
        assert_eq!(fault(b"4821G0").unwrap().message(), "Not hex: \"G\" at character 5 of the string");
        // The second digit of a pair, a line break, and a character past ASCII.
        assert_eq!(fault(b"4x").unwrap(), Fault::NotHex { ch: 'x', at: 1 });
        assert_eq!(fault(b"48\n21").unwrap(), Fault::NotHex { ch: '\n', at: 2 });
        assert_eq!(fault("48é".as_bytes()).unwrap(), Fault::NotHex { ch: 'é', at: 2 });
        assert_eq!(fault(b"48\xff").unwrap(), Fault::NotHex { ch: char::REPLACEMENT_CHARACTER, at: 2 });
        // MifareClassicTool's `-` for a digit it could not read is refused
        // here, and read by `hex_or_dash`.
        assert_eq!(fault(b"--").unwrap(), Fault::NotHex { ch: '-', at: 0 });
        assert_eq!(fault(b"4821"), None);
    }

    /// A pair with a `-` in it, as either digit or both, is one unknown byte.
    /// Blanks take no part in where the bytes are.
    #[test]
    fn a_pair_with_a_dash_is_one_unknown_byte() {
        let text = b"-- --48 -1 2- FF- -";
        let (out, trace) = hex_or_dash(text).unwrap();
        assert_eq!(out, [0, 0, 0x48, 0, 0, 0xFF, 0]);
        assert_eq!(unknown(text), [0..2, 3..5, 6..7]);
        trace.check_tiles().unwrap();
        let step = trace.map_out(3).unwrap();
        assert_eq!((step.kind, step.in_bits.clone(), step.out_bytes.clone()), (StepKind::HexUnknown, 8 * 8..10 * 8, 3..4));
        assert_eq!(trace.map_out(2).unwrap().kind, StepKind::Hex(0x48));
        assert_eq!(trace.map_out(6).unwrap().in_bits, 16 * 8..19 * 8);
        // Digits with no `-` read as `hex` reads them.
        assert_eq!(hex_or_dash(b"48 21").unwrap().0, hex(b"48 21").unwrap().0);
        assert!(unknown(b"4821").is_empty());
    }

    /// A `-` excuses nothing else: another character and an odd number of
    /// digits are refused with the messages `hex` gives.
    #[test]
    fn other_characters_are_still_refused_beside_a_dash() {
        assert_eq!(fault_in(Codec::HexOrDash, b"--4G").unwrap().message(), "Not hex: \"G\" at character 4 of the string");
        assert_eq!(fault_in(Codec::HexOrDash, b"---").unwrap().message(), "Odd number of hex digits: 3");
        assert_eq!(fault_in(Codec::HexOrDash, b"--"), None);
        assert_eq!(fault_in(Codec::Hex, b"--").unwrap().message(), "Not hex: \"-\" at character 1 of the string");
        assert!(unknown(b"--4G").is_empty());
    }
}
