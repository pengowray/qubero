//! VDIF (`.vdif`): the VLBI Data Interchange Format, a run of frames of
//! sampled voltages. Correlators exchange VLBI data in it, and the MWA writes
//! its tied-array voltage beams in it, beside a text `.hdr` that is a PSRDADA
//! header (see `dada.rs`).
//!
//! Read from the VDIF specification, release 1.1.1 (June 2014), at
//! vlbi.org. A frame is a header and a data array. The header is eight
//! little-endian 32-bit words, or the first four of them when its legacy bit
//! is set, and each field is a run of bits in a word, counted from bit 0. So
//! the fields are read here from the bottom of each word up, one after another,
//! which puts the low bits of a word in its first byte as little-endian order
//! does. The frame length in word 2 counts the header too, in units of 8 bytes.
//! Every frame stands alone: a file may interleave several threads, each with
//! its own thread ID, and a thread may skip frames.
//!
//! Words 4 to 7 are read as the extended data version (EDV) in the top byte of
//! word 4 says. EDV 1 (NICT), 2 (ALMA), 3 (VLBA) and 4 (multiplexed) are read
//! from their descriptions on vlbi.org; any other EDV, and EDV 0, leaves them
//! as words named by their place.
//!
//! The data array is samples packed from the least significant bit of each
//! 32-bit word upward, a sample never split across two words. A complete
//! sample is every channel at one time, the first channel in the lowest bits,
//! and with complex data each channel is its real part (`I`) and then its
//! imaginary part (`Q`). Samples are offset binary: 0 is the most negative
//! level and all ones the most positive. They are shown as those codes. The
//! levels a reader turns them into are not in the specification; baseband
//! maps 2-bit codes 0 to 3 to -3.316505, -1, 1 and 3.316505, and notes that
//! mark5access uses 3.3359 for the outer level.
//!
//! What is read and what is not:
//!
//! - 1, 2, 4, 8, 16 and 32 bits a sample are a table: one row a complete
//!   sample, one column a channel, or two with complex data. That is every
//!   width the specification allows with more than one channel.
//! - Other widths, with one channel, are read word by word: as many samples as
//!   fit, and the unused bits at the top. With more than one channel the
//!   specification does not define them, and the data array stays words.
//! - The table has no rate. Only EDV 1 and 3 write one, and readers disagree on
//!   what it counts: baseband doubles it for real data.
//! - The time of a frame is its reference epoch plus `seconds`, which counts
//!   leap seconds, so it is worked out on TAI and turned into UTC. It is the
//!   second the frame is in; the frame starts `frame_nr` frames into it.

use crate::eval::leap_seconds;
use crate::template::{ColumnGroups, Endian::Little, Expr as E, TableFact, TableShape, Template, Time, Ty as T, Until};

/// The size of a header with all eight words, and of a legacy one.
const FULL: u64 = 32;
const LEGACY: u64 = 16;

/// The widest complex table given a name for each column; wider ones number
/// them by channel and part. 2^10 is the 1,024 channels the ARO CHIME
/// recorder writes.
const NAMED_LOG2_CHANNELS: u32 = 10;

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Little }
}

/// Which of words 0 to 3 a header field is in.
fn word_of(name: &str) -> Option<&'static str> {
    match name {
        "seconds" | "legacy" | "invalid" => Some("word0"),
        "frame_nr" | "ref_epoch" | "unassigned" => Some("word1"),
        "frame_length" | "log2_channels" | "version" | "frame_bytes" | "channels" => Some("word2"),
        "station_id" | "thread_id" | "bits_per_sample_minus_1" | "complex" | "bits_per_sample" => Some("word3"),
        _ => None,
    }
}

/// A field of the frame's header, from beside the header.
fn header_field(name: &str) -> E {
    match word_of(name) {
        Some(word) => E::within(&["header", word, name]),
        None => E::within(&["header", name]),
    }
}

/// A field of words 0 to 3, from inside the header.
fn word_field(name: &str) -> E {
    E::within(&[word_of(name).expect("a field of words 0 to 3"), name])
}

/// One 32-bit word of a header, its fields from bit 0 up, shown on one row as
/// the specification draws it. A field read low bit first that crosses into
/// the next byte and ends inside it, such as the 30 bits of `seconds`, is only
/// drawn in the annotation column whole as part of its word.
fn word(name: &str, fields: Vec<(&str, T)>) -> T {
    T::inline_structure(name, fields)
}

/// The date each value of the 6-bit reference epoch stands for: half-years
/// from 2000-01-01.
fn epoch_date(k: i64) -> (i64, u32) {
    (2000 + k / 2, if k % 2 == 0 { 1 } else { 7 })
}

/// Seconds on TAI from 2000-01-01T00:00:00 UTC to the start of reference
/// epoch `k`, as an expression of the field holding `k`: the days, and the
/// leap seconds the table has between the two dates.
fn epoch_seconds(k: E) -> E {
    let y = k.clone().div(E::lit(2));
    let half = k.clone().modulo(E::lit(2));
    let leap_year = y.clone().modulo(E::lit(4)).equal_to(E::lit(0));
    let days = y.clone().mul(E::lit(365)).add(y.add(E::lit(3)).div(E::lit(4))).add(half.mul(E::lit(181).add(leap_year)));
    let mut seconds = days.mul(E::lit(86_400));
    let (y0, m0) = epoch_date(0);
    let mut before = leap_seconds::tai_minus_utc(y0, m0);
    for j in 1..64 {
        let (y, m) = epoch_date(j);
        let now = leap_seconds::tai_minus_utc(y, m);
        if now != before {
            seconds = seconds.add(E::lit(j - 1).less_than(k.clone()).mul(E::lit(now - before)));
        }
        before = now;
    }
    seconds
}

/// 2000-01-01T00:00:00 UTC read on TAI, which was 32 seconds ahead then, as
/// nanoseconds from 1970-01-01 on TAI.
fn tai_2000_nanos() -> i128 {
    (946_684_800 + i128::from(leap_seconds::tai_minus_utc(2000, 1))) * 1_000_000_000
}

fn yes_no(name: &str, no: &str, yes: &str) -> T {
    T::enumeration(name, bits(1), &[(0, no), (1, yes)])
}

const SYNC: i128 = 0xACAB_FEED;

fn sync_pattern() -> T {
    T::enumeration_hex("VdifSync", T::u32(Little), &[(SYNC, "ACABFEED")])
}

fn rate_unit() -> T {
    T::enumeration("VdifRateUnit", bits(1), &[(0, "kHz"), (1, "MHz")])
}

/// Word 4 of EDV 1 and 3: the sample rate, its unit, the EDV, and the rate in
/// hertz worked out from the first two.
fn rate_word() -> T {
    let hz = E::field("sample_rate").mul(E::cond(E::field("sample_rate_unit"), E::lit(1_000_000), E::lit(1_000)));
    word("Word 4", vec![("sample_rate", bits(23)), ("sample_rate_unit", rate_unit()), ("edv", T::u8()), ("sample_rate_hz", T::computed(hz))])
        .reads_as(&[("sample_rate", "sample rate {} Hz", ""), ("edv", "EDV", "")])
        .line_shows("sample_rate", "sample_rate_hz")
        .field_doc("sample_rate", "In the unit sample_rate_unit gives. baseband reads it as half the sample rate for real data.")
}

/// Words 4 to 7 when nothing says what they hold.
fn plain_words(name: &str) -> T {
    T::structure(
        name,
        vec![
            ("word4", word("Word 4", vec![("user_data", bits(24)), ("edv", T::u8())]).reads_as(&[("user_data", "user data", "0"), ("edv", "EDV", "")])),
            ("word5", T::u32(Little)),
            ("word6", T::u32(Little)),
            ("word7", T::u32(Little)),
        ],
    )
}

/// Words 4 to 7, by the EDV in the top byte of word 4.
fn extended() -> T {
    let edv1 = T::structure(
        "EDV 1 (NICT)",
        vec![("word4", rate_word()), ("sync_pattern", sync_pattern()), ("das_id", T::bytes(E::lit(8)))],
    )
    .field_doc("das_id", "Station name or data acquisition system ID.");
    let edv2 = T::structure(
        "EDV 2 (ALMA)",
        vec![
            (
                "word4",
                word("Word 4", vec![("sync_identifier", bits(24)), ("edv", T::u8())]).reads_as(&[("sync_identifier", "sync ID", ""), ("edv", "EDV", "")]).field_doc(
                    "sync_identifier",
                    "ALMA's phasing cards write 0xA5AE5 in the top 20 bits; of the low 4, bit 0 is the polarisation, bits 1 and 2 the quadrant, and bit 3 is 1 for the baseline correlator. Other writers use 0 to 0x7FFFFF.",
                ),
            ),
            ("word5", T::u32(Little)),
            ("psn", T::u64(Little)),
        ],
    )
    .field_doc("word5", "ALMA: the phasing card's status word.")
    .field_doc("psn", "Packet serial number of the VDIF Transport Protocol packet the frame came in.");
    let edv3 = T::structure(
        "EDV 3 (VLBA)",
        vec![
            ("word4", rate_word()),
            ("sync_pattern", sync_pattern()),
            ("loif_tuning", T::u32(Little)),
            (
                "word7",
                word(
                    "Word 7",
                    vec![
                        (
                            "personality",
                            T::enumeration_hex("VdifPersonality", T::u8(), &[(0x00, "PFBG"), (0x80, "DDC Mark 5B"), (0x81, "DDC complex"), (0x82, "DDC VDIF")]),
                        ),
                        ("minor_rev", bits(4)),
                        ("major_rev", bits(4)),
                        ("sideband", T::enumeration("VdifSideband", bits(1), &[(0, "lower"), (1, "upper")])),
                        ("subband", bits(3)),
                        ("if_nr", bits(4)),
                        ("dbe_unit", bits(4)),
                        ("unassigned", bits(4)),
                    ],
                )
                .reads_as(&[
                    ("personality", "personality", ""),
                    ("major_rev", "major rev", ""),
                    ("minor_rev", "minor rev", ""),
                    ("sideband", "{} sideband", ""),
                    ("subband", "subband", ""),
                    ("if_nr", "IF", ""),
                    ("dbe_unit", "DBE unit", ""),
                ])
                .field_doc("sideband", "Relative to the input IF, not the net sideband.")
                .machinery(&["unassigned"]),
            ),
        ],
    )
    .field_doc("loif_tuning", "The digital back end's tuning frequency in Hz, not the sky frequency.");
    let edv4 = T::structure(
        "EDV 4 (multiplexed)",
        vec![
            (
                "word4",
                word("Word 4", vec![("unused", bits(16)), ("validity_mask_length", T::u8()), ("edv", T::u8())])
                    .reads_as(&[("validity_mask_length", "mask length", ""), ("edv", "EDV", "")])
                    .machinery(&["unused"]),
            ),
            ("sync_pattern", sync_pattern()),
            ("validity_mask_high", T::u32(Little)),
            ("validity_mask_low", T::u32(Little)),
        ],
    )
    .field_doc("validity_mask_low", "Bit 0 is channel 0; a set bit means the channel's data is valid.");
    T::switch(
        E::peek_at(E::lit(24), 8, Little),
        vec![(0, plain_words("EDV 0")), (1, edv1), (2, edv2), (3, edv3), (4, edv4)],
        plain_words("Extended user data"),
    )
}

/// The header: words 0 to 3, words 4 to 7 unless the legacy bit is set, and
/// what the fields come to.
fn header() -> T {
    let epochs: Vec<(i128, String)> = (0..64)
        .map(|k| {
            let (y, m) = epoch_date(k);
            (i128::from(k), format!("{y}-{m:02}-01"))
        })
        .collect();
    let epoch_cases: Vec<(i128, &str)> = epochs.iter().map(|(k, s)| (*k, s.as_str())).collect();
    let room = E::lit(i128::from(FULL - LEGACY) - 1).less_than(E::Remaining);
    T::structure(
        "Header",
        vec![
            (
                "word0",
                word(
                    "Word 0",
                    vec![
                        ("seconds", bits(30)),
                        ("legacy", yes_no("VdifLegacy", "32-byte header", "16-byte header")),
                        ("invalid", yes_no("VdifInvalid", "valid", "invalid")),
                    ],
                )
                .reads_as(&[("seconds", "seconds", ""), ("legacy", "", "32-byte header"), ("invalid", "", "valid")])
                .field_doc("seconds", "Seconds since the reference epoch, leap seconds included."),
            ),
            (
                "word1",
                word("Word 1", vec![("frame_nr", bits(24)), ("ref_epoch", T::enumeration("VdifEpoch", bits(6), &epoch_cases)), ("unassigned", bits(2))])
                    .reads_as(&[("frame_nr", "frame {} within the second", ""), ("ref_epoch", "epoch", "")])
                    .field_doc("frame_nr", "Counts from 0 in each second, for each thread.")
                    .field_doc("ref_epoch", "Half-years since 2000-01-01.")
                    .machinery(&["unassigned"]),
            ),
            (
                "word2",
                word(
                    "Word 2",
                    vec![
                        ("frame_length", bits(24)),
                        ("log2_channels", bits(5)),
                        ("version", bits(3)),
                        ("frame_bytes", T::computed(E::field("frame_length").mul(E::lit(8)))),
                        ("channels", T::computed(E::pow2(E::field("log2_channels")))),
                    ],
                )
                .reads_as(&[("frame_length", "frame length {} bytes", ""), ("log2_channels", "{} channels", ""), ("version", "version", "")])
                .line_shows("frame_length", "frame_bytes")
                .line_shows("log2_channels", "channels")
                .field_doc("frame_length", "The whole frame, header included, in units of 8 bytes."),
            ),
            (
                "word3",
                word(
                    "Word 3",
                    vec![
                        ("station_id", T::u16(Little)),
                        ("thread_id", bits(10)),
                        ("bits_per_sample_minus_1", bits(5)),
                        ("complex", yes_no("VdifComplex", "real", "complex")),
                        ("bits_per_sample", T::computed(E::field("bits_per_sample_minus_1").add(E::lit(1)))),
                    ],
                )
                .reads_as(&[
                    ("station_id", "station", ""),
                    ("thread_id", "thread", ""),
                    ("bits_per_sample_minus_1", "{} bits per sample", ""),
                    ("complex", "{} data", ""),
                ])
                .line_shows("bits_per_sample_minus_1", "bits_per_sample")
                .field_doc("station_id", "A number, or two ASCII letters with the first in the high byte. baseband reads it as letters when the high byte is from 0x30 to 0x7F."),
            ),
            ("extended", T::switch(word_field("legacy").equal_to(E::lit(0)).mul(room), vec![(1, extended())], T::bytes(E::lit(0)))),
            ("time", T::computed(word_field("seconds").add(epoch_seconds(word_field("ref_epoch"))))),
        ],
    )
    .field_time("time", Time::atomic(tai_2000_nanos(), 1_000_000_000))
    .field_doc("time", "The second the frame starts in: ref_epoch plus seconds. The frame starts frame_nr frames after it.")
}

/// What the samples are, in words a hover can show.
const ENCODING: &str = "Offset binary codes: 0 is the most negative level, all ones the most positive. \
baseband reads 2-bit codes 0 to 3 as -3.32, -1, +1 and +3.32.";

/// The facts above a frame's table.
fn facts() -> Vec<TableFact> {
    vec![
        TableFact::named("bits_per_sample", header_field("bits_per_sample")),
        TableFact::named("channels", header_field("channels")),
        TableFact::named("data type", header_field("complex")),
        TableFact::named("frame_bytes", header_field("frame_bytes")),
        TableFact::named("thread_id", header_field("thread_id")),
        TableFact::named("station_id", header_field("station_id")),
    ]
}

/// Values in a complete sample: every channel, twice over when complex.
fn per_sample() -> E {
    header_field("channels").mul(header_field("complex").add(E::lit(1)))
}

/// The run of codes, `n` bits each, in whole complete samples.
fn run(n: u32) -> T {
    let sample_bits = per_sample().mul(E::lit(i128::from(n))).at_least(E::lit(1));
    let rows = E::Remaining.mul(E::lit(8)).div(sample_bits);
    T::array(bits(n), rows.mul(per_sample()))
}

/// The table of one frame's samples, in the shape given.
fn table(shape: TableShape) -> T {
    let values = T::switch(
        header_field("bits_per_sample_minus_1"),
        vec![(0, run(1)), (1, run(2)), (3, run(4)), (7, run(8)), (15, run(16)), (31, run(32))],
        T::bytes(E::Remaining),
    );
    T::structure("Samples", vec![("samples", values), ("unused", T::bytes(E::Remaining))])
        .payload(&["samples"])
        .field_table("samples", shape)
        .field_doc("samples", ENCODING)
        .field_doc("unused", "Bytes after the last complete sample.")
}

fn shape() -> TableShape {
    TableShape { columns: Some(per_sample()), row_word: Some("sample".into()), facts: facts(), ..Default::default() }
}

/// Complex data with `channels` channels: each named, real then imaginary.
fn complex_shape(channels: u32) -> TableShape {
    let mut names = Vec::new();
    let mut titles = Vec::new();
    for c in 0..channels {
        for (part, spelled) in [("real", "real part"), ("imaginary", "imaginary part")] {
            names.push(if channels == 1 { part.into() } else { format!("channel {c} {part}").into() });
            titles.push(format!("Channel [{c}] (of {channels}), {spelled}").into());
        }
    }
    let units = vec!["".into(); names.len()];
    TableShape { names, units, titles, column_word: None, ..shape() }
}

/// A frame's samples as a table, when they are a width the specification
/// packs evenly.
fn samples() -> T {
    let real = table(TableShape { column_word: Some("channel".into()), ..shape() });
    let named = (0..=NAMED_LOG2_CHANNELS).map(|n| (i128::from(n), table(complex_shape(1 << n)))).collect();
    // Wider than that: numbered by channel and by part, real first.
    let grouped = table(TableShape {
        column_word: Some("part".into()),
        groups: Some(ColumnGroups::new(header_field("channels"), "channel", "Channel")),
        ..shape()
    });
    T::switch(header_field("complex"), vec![(0, real)], T::switch(header_field("log2_channels"), named, grouped))
}

/// How many values of `n` bits a word holds: as many as fit, and with complex
/// data whole pairs of them, or one part a word when a pair does not fit.
fn per_word(n: u32, complex: bool) -> u32 {
    match complex {
        false => 32 / n,
        true if 2 * n <= 32 => 2 * (32 / (2 * n)),
        true => 1,
    }
}

/// A word of `n`-bit values and the bits above them.
fn sample_word(n: u32, complex: bool) -> T {
    let count = per_word(n, complex);
    let mut fields = vec![("values", T::array(bits(n), E::lit(i128::from(count))))];
    if count * n < 32 {
        fields.push(("unused_bits", bits(32 - count * n)));
    }
    T::inline_structure("Word", fields).machinery(&["unused_bits"]).counted_as("word")
}

/// One channel of samples at a width that is not a power of two, a word at a
/// time.
fn single_channel_words() -> T {
    let mut cases = Vec::new();
    for n in 1..=32u32 {
        if n.is_power_of_two() {
            continue;
        }
        let each = match per_word(n, false) == per_word(n, true) {
            true => sample_word(n, false),
            false => T::switch(header_field("complex"), vec![(0, sample_word(n, false))], sample_word(n, true)),
        };
        cases.push((i128::from(n - 1), T::array(each, E::Remaining.div(E::lit(4)))));
    }
    T::structure(
        "Sample words",
        vec![("words", T::switch(header_field("bits_per_sample_minus_1"), cases, T::bytes(E::lit(0)))), ("unused", T::bytes(E::Remaining))],
    )
    .field_doc("words", ENCODING)
}

/// The data array.
fn data() -> T {
    let width = header_field("bits_per_sample_minus_1");
    let power_of_two = width.clone().add(E::lit(1)).and(width).equal_to(E::lit(0));
    let multi = T::structure("Words", vec![("words", T::array(T::u32(Little), E::Remaining.div(E::lit(4)))), ("unused", T::bytes(E::Remaining))])
        .field_doc("words", "The specification defines more than one channel only at 1, 2, 4, 8, 16 and 32 bits a sample.");
    let other = T::switch(header_field("channels").equal_to(E::lit(1)), vec![(1, single_channel_words())], multi);
    T::switch(power_of_two, vec![(1, samples())], other)
}

/// One frame, or what is left of one at the end of a file cut short.
fn frame() -> T {
    let size = header_field("frame_bytes").sub(E::size_of("header")).at_least(E::lit(0)).at_most(E::Remaining);
    let whole = T::structure("Frame", vec![("header", header()), ("data", T::sized(size, data()))]).counted_as("frame");
    let part = T::structure("Part of a header", vec![("bytes", T::bytes(E::Remaining))]);
    T::switch(E::Remaining.less_than(E::lit(LEGACY as i128)), vec![(1, part)], whole)
}

pub fn vdif() -> Template {
    Template::new("vdif", T::structure("VDIF", vec![("frames", T::repeat(frame(), Until::End))]))
}

/// The fields of words 0 to 3 a sniff checks.
struct Words {
    legacy: bool,
    version: u32,
    frame_bytes: u64,
}

fn words(b: &[u8]) -> Option<Words> {
    let w = |i: usize| b.get(4 * i..4 * i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let (w0, w2) = (w(0)?, w(2)?);
    Some(Words { legacy: w0 >> 30 & 1 == 1, version: w2 >> 29, frame_bytes: u64::from(w2 & 0xff_ffff) * 8 })
}

/// Whether a file named `.vdif` starts with a VDIF frame header: version 0 or
/// 1, a frame longer than its header and no longer than the file, and, where
/// the file and the window reach that far, a second header at the end of the
/// first frame with the same header length and version. Frame length and
/// station are not compared: the specification lets threads of one stream
/// differ in both (sections 12.1 and 12.2). VDIF has no signature, so this is asked only of a file whose name
/// says it is one.
pub fn is_named_vdif(head: &[u8], len: u64) -> bool {
    let Some(first) = words(head) else { return false };
    let header = if first.legacy { LEGACY } else { FULL };
    if first.version > 1 || first.frame_bytes <= header || first.frame_bytes > len || (head.len() as u64) < header {
        return false;
    }
    let at = first.frame_bytes as usize;
    if first.frame_bytes + LEGACY > len || at + LEGACY as usize > head.len() {
        // One frame, or a second beyond the window, which says nothing.
        return true;
    }
    let Some(second) = words(&head[at..]) else { return true };
    second.legacy == first.legacy && second.version == first.version
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Moment, Value};
    use crate::source::MemSource;

    /// A frame header's four words, as the specification places the fields.
    #[allow(clippy::too_many_arguments)]
    fn words4(legacy: bool, seconds: u32, epoch: u32, frame_nr: u32, frame_bytes: u32, log2_ch: u32, complex: bool, bits: u32, thread: u32) -> Vec<u8> {
        let w0 = (u32::from(legacy) << 30) | seconds;
        let w1 = (epoch << 24) | frame_nr;
        let w2 = (1 << 29) | (log2_ch << 24) | (frame_bytes / 8);
        let w3 = (u32::from(complex) << 31) | ((bits - 1) << 26) | (thread << 16) | 0x4566;
        [w0, w1, w2, w3].iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A whole frame: header, EDV 0 words when not legacy, and `data`.
    fn frame(legacy: bool, log2_ch: u32, complex: bool, bits: u32, data: &[u8]) -> Vec<u8> {
        let header = if legacy { 16 } else { 32 };
        let mut out = words4(legacy, 100, 28, 3, (header + data.len()) as u32, log2_ch, complex, bits, 5);
        if !legacy {
            out.extend_from_slice(&[0; 16]);
        }
        out.extend_from_slice(data);
        out
    }

    fn values(ev: &mut Evaluator, d: &Document<MemSource>, run: &[usize]) -> Vec<i128> {
        let n = ev.node(d, run).unwrap().child_count as usize;
        (0..n).map(|i| ev.node(d, &[run.to_vec(), vec![i]].concat()).unwrap().value.as_int().unwrap()).collect()
    }

    /// The field called `name` in the structure at `at`, or in one of its
    /// words.
    fn named(ev: &mut Evaluator, d: &Document<MemSource>, at: &[usize], name: &str) -> Vec<usize> {
        if let Some(p) = ev.child_named(d, at, name).unwrap() {
            return p;
        }
        let n = ev.node(d, at).unwrap().child_count as usize;
        (0..n)
            .find_map(|i| ev.child_named(d, &[at.to_vec(), vec![i]].concat(), name).ok().flatten())
            .unwrap_or_else(|| panic!("no {name} under {at:?}"))
    }

    /// The run of codes in frame `f`.
    fn run_of(ev: &mut Evaluator, d: &Document<MemSource>, f: usize) -> Vec<usize> {
        let at = vec![0, f, 1, 0];
        assert_eq!(ev.node(d, &at).unwrap().name, "samples");
        at
    }

    #[test]
    fn two_bit_samples_are_read_from_the_low_bits_up() {
        // Codes 0, 1, 2, 3 then 3, 2, 1, 0, then the rest of the 8 bytes.
        let data = [0b11_10_01_00, 0b00_01_10_11, 0, 0, 0xff, 0xff, 0xff, 0xff];
        let b = frame(false, 0, false, 2, &data);
        let d = Document::new(MemSource(b.clone()));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(&values(&mut ev, &d, &run)[..8], &[0, 1, 2, 3, 3, 2, 1, 0]);
        assert_eq!(ev.node(&d, &run).unwrap().child_count, 32);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(1));
        assert_eq!(shape.rate, None);
        let facts: Vec<(&str, &str)> = shape.facts.iter().map(|f| (f.label.as_str(), f.value.as_str())).collect();
        assert_eq!(facts[0], ("bits_per_sample", "2"));
        assert_eq!(facts[4], ("thread_id", "5"));
        // The frame is the file.
        assert_eq!(ev.node(&d, &[0]).unwrap().size_bits, b.len() as u64 * 8);
    }

    #[test]
    fn the_header_fields_are_where_the_specification_puts_them() {
        let b = frame(false, 3, true, 4, &[0; 64]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let field = |ev: &mut Evaluator, name: &str| {
            let at = named(ev, &d, &[0, 0, 0], name);
            ev.node(&d, &at).unwrap().value.as_int().unwrap()
        };
        assert_eq!(field(&mut ev, "seconds"), 100);
        assert_eq!(field(&mut ev, "ref_epoch"), 28);
        assert_eq!(field(&mut ev, "frame_nr"), 3);
        assert_eq!(field(&mut ev, "version"), 1);
        assert_eq!(field(&mut ev, "frame_bytes"), 96);
        assert_eq!(field(&mut ev, "channels"), 8);
        assert_eq!(field(&mut ev, "bits_per_sample"), 4);
        assert_eq!(field(&mut ev, "thread_id"), 5);
        assert_eq!(field(&mut ev, "station_id"), 0x4566);
        assert_eq!(field(&mut ev, "complex"), 1);
        assert_eq!(ev.node(&d, &[0, 0, 0, 0, 0]).unwrap().size_bits, 30);
        assert_eq!(ev.node(&d, &[0, 0, 0]).unwrap().size_bits, 32 * 8);
    }

    /// The one-line reading of each header word: worked-out values rather than
    /// the coded ones, and each part still over its own bits.
    #[test]
    fn a_header_word_reads_as_the_values_it_codes() {
        let lines = |b: Vec<u8>| -> Vec<String> {
            let d = Document::new(MemSource(b));
            let mut ev = Evaluator::new(vdif());
            (0..4).map(|w| ev.node(&d, &[0, 0, 0, w]).unwrap().line.expect("a line")).collect()
        };
        // The listing draws each word a part at a time, so the line has to be
        // all there is on the row: no worked-out value after it.
        let b = frame(false, 3, true, 4, &[0; 64]);
        let d = Document::new(MemSource(b.clone()));
        let spans = Evaluator::new(vdif()).spans(&d, 0, 16 * 8, 100).unwrap();
        let rows: Vec<(&str, usize, bool)> = spans.iter().map(|s| (s.name.as_str(), s.pieces.len(), s.worth.is_some())).collect();
        assert_eq!(rows, [("word0", 0, false), ("word1", 2, false), ("word2", 3, false), ("word3", 4, false)]);
        let many = lines(b);
        assert_eq!(many[1], "frame 3 within the second \u{b7} epoch 2014-01-01");
        assert_eq!(many[2], "frame length 96 bytes \u{b7} 8 channels \u{b7} version 1");
        assert_eq!(many[3], "station 17766 \u{b7} thread 5 \u{b7} 4 bits per sample \u{b7} complex data");
        let one = lines(frame(false, 0, false, 1, &[0; 8]));
        assert_eq!(one[2], "frame length 40 bytes \u{b7} 1 channel \u{b7} version 1");
        assert_eq!(one[3], "station 17766 \u{b7} thread 5 \u{b7} 1 bit per sample \u{b7} real data");
    }

    #[test]
    fn the_time_counts_leap_seconds_from_the_reference_epoch() {
        // ARO CHIME's first frame (baseband's sample_arochime.vdif): epoch 0,
        // 514,629,935 seconds, which is 2016-04-22T08:45:31 once the four leap
        // seconds since 2000 are counted, and 08:45:35 if they were not.
        let mut b = words4(false, 514_629_935, 0, 0, 40, 0, false, 2, 0);
        b.extend_from_slice(&[0; 24]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let at = ev.child_named(&d, &[0, 0, 0], "time").unwrap().unwrap();
        let info = ev.time_of(&d, &at).unwrap().expect("a time");
        // 2016-04-22T08:45:31Z.
        assert_eq!(info.moment, Moment::At { unix_seconds: 1_461_314_731, nanos: 0 });
        // And epoch 28 (2014-01-01) with no leap second since.
        assert_eq!(epoch_seconds_value(28), 5114 * 86_400 + 3);
    }

    fn epoch_seconds_value(k: i128) -> i128 {
        let mut b = words4(false, 0, k as u32, 0, 40, 0, false, 2, 0);
        b.extend_from_slice(&[0; 24]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let at = ev.child_named(&d, &[0, 0, 0], "time").unwrap().unwrap();
        ev.node(&d, &at).unwrap().value.as_int().unwrap()
    }

    #[test]
    fn a_legacy_header_is_sixteen_bytes() {
        let b = [frame(true, 0, false, 8, &[1, 2, 3, 4, 5, 6, 7, 8]), frame(true, 0, false, 8, &[9; 8])].concat();
        let d = Document::new(MemSource(b.clone()));
        let mut ev = Evaluator::new(vdif());
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 2);
        assert_eq!(ev.node(&d, &[0, 0, 0]).unwrap().size_bits, 16 * 8);
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(values(&mut ev, &d, &run), [1, 2, 3, 4, 5, 6, 7, 8]);
        let second = run_of(&mut ev, &d, 1);
        assert_eq!(ev.node(&d, &second).unwrap().offset_bits, (24 + 16) * 8);
    }

    #[test]
    fn complex_data_is_each_channel_real_then_imaginary() {
        // Two channels of 8-bit complex samples: I0 Q0 I1 Q1 for each time.
        let data: Vec<u8> = (0..16).collect();
        let b = frame(false, 1, true, 8, &data);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(ev.node(&d, &run).unwrap().child_count, 16);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(4));
        assert_eq!(shape.names, ["channel 0 real", "channel 0 imaginary", "channel 1 real", "channel 1 imaginary"]);
        assert_eq!(shape.titles[1], "Channel [0] (of 2), imaginary part");
        // One channel: just real and imaginary.
        let b = frame(false, 0, true, 4, &[0x21, 0x43, 0, 0, 0, 0, 0, 0]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!(shape.names, ["real", "imaginary"]);
        // The low nibble is I, then Q.
        assert_eq!(&values(&mut ev, &d, &run)[..4], &[1, 2, 3, 4]);
        // Past 1024 channels the columns are numbered in groups, one group a
        // channel, real then imaginary.
        let b = frame(false, 11, true, 1, &[0; 512]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(4096));
        assert!(shape.names.is_empty());
        assert_eq!(shape.column_word.as_deref(), Some("part"));
        assert!(shape.groups.is_some());
    }

    #[test]
    fn one_and_four_bit_samples_fill_a_byte_from_the_bottom() {
        let b = frame(false, 3, false, 1, &[0b1000_0001, 0, 0, 0, 0, 0, 0, 0]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(&values(&mut ev, &d, &run)[..8], &[1, 0, 0, 0, 0, 0, 0, 1]);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(8));
        let b = frame(false, 1, false, 4, &[0xa5, 0x3c, 0, 0, 0, 0, 0, 0]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(&values(&mut ev, &d, &run)[..4], &[5, 10, 12, 3]);
    }

    #[test]
    fn odd_widths_leave_the_top_bits_of_each_word_unused() {
        // 3 bits: ten samples a word and two bits over. Samples 0 to 9 are
        // 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, and the top two bits are set.
        let mut w: u32 = 0b11 << 30;
        for (i, v) in [1u32, 2, 3, 4, 5, 6, 7, 0, 1, 2].iter().enumerate() {
            w |= v << (3 * i);
        }
        let data = [w.to_le_bytes(), 0u32.to_le_bytes()].concat();
        let b = frame(false, 0, false, 3, &data);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let words = vec![0, 0, 1, 0];
        assert_eq!(ev.node(&d, &words).unwrap().child_count, 2);
        let first = [words.clone(), vec![0, 0]].concat();
        assert_eq!(values(&mut ev, &d, &first), [1, 2, 3, 4, 5, 6, 7, 0, 1, 2]);
        let unused = ev.node(&d, &[words, vec![0, 1]].concat()).unwrap();
        assert_eq!((unused.size_bits, unused.value.as_int()), (2, Some(3)));
        // Six bits complex: two pairs a word, not five values.
        let b = frame(false, 0, true, 6, &[0; 8]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let first = vec![0, 0, 1, 0, 0, 0];
        assert_eq!(ev.node(&d, &first).unwrap().child_count, 4);
        // More than one channel at an odd width stays words.
        let b = frame(false, 3, true, 5, &[0; 8]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        assert_eq!(ev.node(&d, &[0, 0, 1]).unwrap().type_name, "Words");
    }

    #[test]
    fn a_frame_cut_short_keeps_the_samples_it_has() {
        let mut b = [frame(false, 0, false, 8, &[7; 16]), frame(false, 0, false, 8, &[8; 16])].concat();
        b.truncate(b.len() - 5);
        let d = Document::new(MemSource(b.clone()));
        let mut ev = Evaluator::new(vdif());
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 2);
        let run = run_of(&mut ev, &d, 1);
        assert_eq!(values(&mut ev, &d, &run), [8; 11]);
        assert_eq!(ev.node(&d, &[0]).unwrap().size_bits, b.len() as u64 * 8);
        // Cut inside a header, what is left is bytes.
        let mut b = frame(false, 0, false, 8, &[7; 8]);
        b.extend_from_slice(&[1, 2, 3]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        assert_eq!(ev.node(&d, &[0, 1]).unwrap().type_name, "Part of a header");
    }

    #[test]
    fn a_zero_frame_length_still_moves_on() {
        let mut b = words4(false, 0, 0, 0, 0, 0, false, 2, 0);
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&frame(false, 0, false, 8, &[1; 8]));
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 2);
    }

    #[test]
    fn edv_3_words_are_read() {
        // sample.vdif's first header (baseband): EDV 3, 16 MHz, VLBA.
        let mut b = words4(false, 14_363_767, 28, 0, 5032, 0, false, 2, 1);
        for w in [0x0380_0010u32, 0xACAB_FEED, 0x3340_0000, 0xf203_1583] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.resize(5032, 0x55);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let ext = ev.child_named(&d, &[0, 0, 0], "extended").unwrap().unwrap();
        assert_eq!(ev.node(&d, &ext).unwrap().type_name, "EDV 3 (VLBA)");
        let get = |ev: &mut Evaluator, name: &str| {
            let at = named(ev, &d, &ext, name);
            ev.node(&d, &at).unwrap().value.as_int().unwrap()
        };
        assert_eq!(get(&mut ev, "sample_rate_hz"), 16_000_000);
        let line = |ev: &mut Evaluator, name: &str| {
            let at = ev.child_named(&d, &ext, name).unwrap().unwrap();
            ev.node(&d, &at).unwrap().line.expect("a line")
        };
        assert_eq!(line(&mut ev, "word4"), "sample rate 16,000,000 Hz \u{b7} EDV 3");
        assert!(line(&mut ev, "word7").starts_with("personality 0x83 (unrecognised) \u{b7} major rev 1"), "{}", line(&mut ev, "word7"));
        assert_eq!(get(&mut ev, "edv"), 3);
        assert_eq!(get(&mut ev, "sync_pattern"), SYNC);
        assert_eq!(get(&mut ev, "loif_tuning"), 0x3340_0000);
        assert_eq!(get(&mut ev, "personality"), 0x83);
        assert_eq!(get(&mut ev, "dbe_unit"), 2);
        assert_eq!(get(&mut ev, "sideband"), 1);
        let run = run_of(&mut ev, &d, 0);
        assert_eq!(ev.node(&d, &run).unwrap().child_count, 20_000);
        assert!(matches!(ev.node(&d, &[run, vec![0]].concat()).unwrap().value, Value::UInt(1)));
    }

    /// The annotation column's entries over the whole file: none a gap, and
    /// together every byte.
    fn column_covers(b: Vec<u8>) {
        let len = b.len() as u64;
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(vdif());
        let spans = ev.spans(&d, 0, len * 8, 10_000).unwrap();
        let gaps: Vec<_> = spans.iter().filter(|s| s.gap).map(|s| (s.offset_bits, s.size_bits, s.name.clone())).collect();
        let all: Vec<_> = spans.iter().map(|s| (s.offset_bits, s.size_bits, s.name.as_str(), s.gap)).collect();
        assert!(gaps.is_empty(), "gaps {gaps:?} in {all:?}");
        let mut at = 0;
        for s in &spans {
            assert!(s.offset_bits <= at, "nothing covers bit {at} before {} at {}", s.name, s.offset_bits);
            at = at.max(s.offset_bits + s.size_bits);
        }
        assert_eq!(at, len * 8);
    }

    #[test]
    fn the_annotation_column_names_every_byte_of_a_frame() {
        // EDV 3 words, 2-bit samples.
        let mut b = words4(false, 14_363_767, 28, 0, 64, 0, false, 2, 1);
        for w in [0x0380_0010u32, 0xACAB_FEED, 0x3340_0000, 0xf203_1583] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.resize(64, 0x55);
        column_covers([b.clone(), b].concat());
        // A legacy header, 3-bit words, and a frame cut short.
        column_covers(frame(true, 0, false, 3, &[0xff; 16]));
        column_covers(frame(false, 0, true, 6, &[0x0f; 16]));
        let mut b = [frame(false, 0, false, 8, &[7; 16]), frame(false, 0, false, 8, &[8; 16])].concat();
        b.truncate(b.len() - 5);
        column_covers(b);
    }

    #[test]
    fn a_named_vdif_file_is_checked_before_it_is_believed() {
        let b = [frame(false, 0, false, 2, &[0; 8]), frame(false, 0, false, 2, &[0; 8])].concat();
        assert!(is_named_vdif(&b, b.len() as u64));
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "scan.vdif"), Some("vdif"));
        assert_ne!(crate::formats::sniff_named(&b, b.len() as u64, "scan.bin"), Some("vdif"));
        // A second header of another VDIF version is not one stream.
        let mut c = b.clone();
        c[40 + 11] |= 0x40;
        assert!(!is_named_vdif(&c, c.len() as u64));
        // Threads of one stream may come from different stations.
        let mut c = b.clone();
        c[40 + 12] = 0x42;
        c[40 + 13] = 0x41;
        assert!(is_named_vdif(&c, c.len() as u64));
        // A frame longer than the file is not either.
        assert!(!is_named_vdif(&b[..30], 30));
        // Nor is a frame length of zero.
        let z = words4(false, 0, 0, 0, 0, 0, false, 2, 0);
        assert!(!is_named_vdif(&z, 1000));
    }
}
