//! PSRDADA files (`.dada`): an ASCII header and then raw samples. The header
//! is lines of `KEY value # comment`, padded with NUL bytes to `HDR_SIZE`
//! bytes, 4096 in every file seen. MeerKAT, Effelsberg and the MWA write it:
//! an MWAX voltage subfile (`.sub`) opens with one, and VCSBeam writes one
//! beside each VDIF file as a `.hdr` of nothing else.
//!
//! The DADA specification (the header chapter of the DADA software
//! specification in the psrdada repository) lists the keys and says a value is
//! whatever follows its key on the line. It says nothing about the samples.
//! What is read of them here is from baseband's DADA reader: 8-bit samples are
//! signed, and with one channel a time sample is each polarisation in turn,
//! real then imaginary when `NDIM` is 2. A value is the first word after its
//! key, as baseband reads it; the rest of the line is kept beside it.
//!
//! The header ends at the first NUL byte. The samples start at `HDR_SIZE`,
//! or at 4096 when no line gives it, as baseband assumes.
//!
//! What is read and what is not:
//!
//! - 8-bit samples with `NCHAN` 1 and `NPOL` 1 to 4 are a table: one row a
//!   time sample, `1 / TSAMP` rows a second (`TSAMP` is in microseconds), one
//!   column a polarisation, or two with complex samples. The keys are compared
//!   as the header writes them, so `NBIT 8.0` or `NCHAN unset` leaves the data
//!   as bytes rather than failing.
//! - Other widths stay bytes. baseband reads only 8-bit DADA samples, and no
//!   file of another width was at hand.
//! - MeerKAT's `MKBF` instrument writes heaps: 256 complex samples of the first
//!   channel, then of each later channel, then the same for the other
//!   polarisation. The order is baseband's (`MKBFPayload`), and the power of
//!   each run of 256 in `sample_mkbf.dada` bears it out: it follows the band
//!   for 1,024 runs, then starts again. Read when `RESOLUTION` is the size of
//!   such a heap, one table a channel, since the samples of one time are not
//!   together in the file.
//! - Any other file with more than one channel stays bytes: baseband reads
//!   those as time, then polarisation, then channel, but the header does not
//!   say so, and no such file was at hand.
//! - An `ORDER` key, which some writers add, has to agree with that order for
//!   the table to be made: `TP`, `TFP`, `FTP` or `TPF`.
//! - What follows the header of an MWAX subfile (a metadata block and voltage
//!   blocks) is not read. Its header has an `MWAX_SUB_VER` line, and has no
//!   `NCHAN` or `NDIM` (by the mock subfile `mwax_mover` writes for its tests),
//!   so it stays bytes either way.

use crate::template::{Encoding, Endian::Little, Expr as E, StrLen, TableFact, TableShape, Template, Ty as T, Until};

/// The header size baseband assumes when no line gives one.
const DEFAULT_HDR_SIZE: i128 = 4096;

/// The value of the line whose key is `key`: text, or nothing.
fn value(key: &str) -> E {
    E::tagged_text("lines", &["key"], key, &["value"])
}

/// The same value read as a whole number, or 0 when no line has it.
fn number(key: &str) -> E {
    E::trunc(E::real_text(value(key)))
}

/// A line that gives a key: the key, its value, and the rest of the line,
/// which is a comment or more words.
fn keyed() -> T {
    const BLANK: &[u8] = b" \t\r";
    const ENDS: &[u8] = b" \t\r\n#";
    let word = || T::text(StrLen::Fixed(E::run_except(ENDS)), Encoding::Ascii);
    let line = T::structure_named(
        "Line",
        "key",
        "value",
        vec![
            ("indent", T::bytes(E::run(BLANK))),
            ("key", word()),
            ("gap", T::bytes(E::run(BLANK))),
            ("value", word()),
            ("rest", T::text(StrLen::Fixed(E::run_except(b"\n")), Encoding::Ascii)),
            ("newline", T::bytes(E::Remaining)),
        ],
    )
    .field_doc("rest", "The rest of the line: a comment, or more words after the value.")
    .machinery(&["indent", "gap", "newline"])
    .counted_as("line");
    T::sized(E::to_marker(b'\n', &[]).add(E::lit(1)).at_most(E::Remaining), line)
}

/// One line of the header: a comment, a blank line, or a key and its value.
fn line() -> T {
    let comment = T::structure_named("Comment", "", "text", vec![("text", T::text(StrLen::Terminated { end: b'\n', or_end: true }, Encoding::Ascii))])
        .counted_as("line");
    let blank = T::structure("Blank line", vec![("newline", T::bytes(E::lit(1)))]).counted_as("line");
    T::switch(E::peek(8, Little), vec![(i128::from(b'#'), comment), (i128::from(b'\n'), blank)], keyed())
}

/// Bytes the template does not read as samples.
fn unread(name: &str, why: &str) -> T {
    T::structure(name, vec![("bytes", T::bytes(E::Remaining))]).field_doc("bytes", why)
}

/// The column names of a time sample of `npol` polarisations, `ndim` values
/// each.
fn names(npol: u32, ndim: u32) -> (Vec<std::sync::Arc<str>>, Vec<std::sync::Arc<str>>) {
    let mut names = Vec::new();
    let mut titles = Vec::new();
    for p in 0..npol {
        let parts: &[(&str, &str)] = if ndim == 2 { &[(" real", ", real part"), (" imaginary", ", imaginary part")] } else { &[("", "")] };
        for (part, spelled) in parts {
            names.push(format!("pol {p}{part}").into());
            titles.push(format!("Polarisation [{p}] (of {npol}){spelled}").into());
        }
    }
    (names, titles)
}

fn shape(npol: u32, ndim: u32) -> TableShape {
    let (names, titles) = names(npol, ndim);
    let units = vec!["".into(); names.len()];
    TableShape {
        columns: Some(E::lit(i128::from(npol * ndim))),
        names,
        units,
        titles,
        column_word: Some("value".into()),
        row_word: Some("sample".into()),
        rate: Some(E::real(1e6).div(E::real_text(value("TSAMP")))),
        facts: facts(),
        ..Default::default()
    }
}

/// The header lines that describe the samples, shown above a table of them.
fn facts() -> Vec<TableFact> {
    vec![
        TableFact::named("NBIT", value("NBIT")),
        TableFact::named("NDIM", value("NDIM")).noted_when(2, "complex"),
        TableFact::named("NPOL", value("NPOL")),
        TableFact::named("NCHAN", value("NCHAN")),
        TableFact::named("TSAMP", value("TSAMP")).in_unit("us"),
        TableFact::named("FREQ", value("FREQ")).in_unit("MHz"),
        TableFact::named("BW", value("BW")).in_unit("MHz"),
    ]
}

/// The samples as a table of signed bytes, `npol` polarisations of `ndim`
/// values each a time sample, in whole time samples.
fn table(npol: u32, ndim: u32) -> T {
    let per_sample = i128::from(npol * ndim);
    let values = T::array(T::Int { bits: 8, endian: Little }, E::Remaining.div(E::lit(per_sample)).mul(E::lit(per_sample)));
    T::structure("Samples", vec![("samples", values), ("part_row", T::bytes(E::Remaining))])
        .payload(&["samples"])
        .field_table("samples", shape(npol, ndim))
        .field_doc("part_row", "The start of a time sample the file ends before finishing.")
}

/// Bytes the header does not lay out as samples.
fn not_laid_out() -> T {
    unread("Sample bytes", "Read as samples only when the header gives NBIT 8, NCHAN 1, NPOL 1 to 4 and NDIM 1 or 2.")
}

/// The samples, when the header says enough to lay them out: each key
/// compared as the text the header writes.
fn samples() -> T {
    let by_ndim = |npol: u32| T::matches(value("NDIM"), vec![("1", table(npol, 1)), ("2", table(npol, 2))], not_laid_out());
    let pols: Vec<(String, T)> = (1..=4u32).map(|p| (p.to_string(), by_ndim(p))).collect();
    let by_npol = T::matches(value("NPOL"), pols.iter().map(|(k, t)| (k.as_str(), t.clone())).collect(), not_laid_out());
    let by_width = T::matches(value("NBIT"), vec![("8", by_npol)], not_laid_out());
    T::matches(value("NCHAN"), vec![("1", by_width)], not_laid_out())
}

/// Complex samples of one channel that an MKBF heap holds in a row.
const HEAP_SAMPLES: i128 = 256;

/// MeerKAT's MKBF heaps, each one polarisation after another, each of those
/// one channel after another, and each channel a table of its samples.
fn mkbf_heaps() -> T {
    let channel = T::structure("Channel", vec![("samples", T::array(T::Int { bits: 8, endian: Little }, E::lit(2 * HEAP_SAMPLES)))])
        .payload(&["samples"])
        .field_table(
            "samples",
            TableShape {
                columns: Some(E::lit(2)),
                names: vec!["real".into(), "imaginary".into()],
                units: vec!["".into(); 2],
                titles: vec!["Real part".into(), "Imaginary part".into()],
                row_word: Some("sample".into()),
                rate: Some(E::real(1e6).div(E::real_text(value("TSAMP")))),
                facts: facts(),
                ..Default::default()
            },
        )
        .counted_as("channel");
    let polarisation = T::structure("Polarisation", vec![("channels", T::array(channel, E::within(&["channel_count"])))])
        .field_elem_named_from("channels", E::words("channel {}", E::idx()))
        .counted_as("polarisation");
    let heap = T::structure("Heap", vec![("polarisations", T::array(polarisation, E::within(&["polarisation_count"])))])
        .field_elem_named_from("polarisations", E::words("polarisation {}", E::idx()))
        .counted_as("heap");
    T::structure(
        "MKBF heaps",
        vec![
            ("polarisation_count", T::computed(number("NPOL"))),
            ("channel_count", T::computed(number("NCHAN"))),
            ("heap_bytes", T::computed(E::field("polarisation_count").mul(E::field("channel_count")).mul(E::lit(2 * HEAP_SAMPLES)))),
            ("heaps", T::array(heap, E::Remaining.div(E::field("heap_bytes")))),
            ("part_heap", T::bytes(E::Remaining)),
        ],
    )
    .field_elem_named_from("heaps", E::words("heap {}", E::idx()))
    .field_doc("heaps", "Each heap holds 256 samples in time: every channel of polarisation 0, then every channel of polarisation 1.")
    .field_doc("part_heap", "The start of a heap the file ends before finishing.")
}

/// What an `MKBF` header describes: heaps when they come to the size the
/// `RESOLUTION` line gives, and bytes otherwise.
fn mkbf() -> T {
    let bytes = || unread("MKBF heaps", "Read as samples only when the header gives NBIT 8, NDIM 2, and a RESOLUTION of NPOL x NCHAN x 512 bytes, the size of a heap of 256 samples.");
    let size = number("NPOL").mul(number("NCHAN")).mul(E::lit(2 * HEAP_SAMPLES));
    let fits = size.clone().equal_to(number("RESOLUTION")).mul(size.greater_than(E::lit(0)));
    let by_size = T::switch(fits, vec![(1, mkbf_heaps())], bytes());
    T::matches(value("NBIT"), vec![("8", T::matches(value("NDIM"), vec![("2", by_size)], bytes()))], bytes())
}

/// What follows the header.
fn data() -> T {
    let mwax = unread("MWAX blocks", "An MWAX subfile's metadata block and voltage blocks, which are not read.");
    let ordered = T::matches(
        value("ORDER"),
        vec![("TP", samples()), ("TFP", samples()), ("FTP", samples()), ("TPF", samples())],
        unread("Sample bytes", "Not read as samples: ORDER gives an order other than time, then polarisation."),
    );
    let by_order = T::switch(value("ORDER").equal_to(E::lit(0)), vec![(1, samples())], ordered);
    let by_instrument = T::matches(value("INSTRUMENT"), vec![("MKBF", mkbf())], by_order);
    T::switch(value("MWAX_SUB_VER").equal_to(E::lit(0)), vec![(1, by_instrument)], mwax)
}

pub fn dada() -> Template {
    // The header ends at HDR_SIZE, not at the first NUL, so the `HDR_SIZE`
    // line is read where it is written before the lines are: a header padded
    // with blanks rather than NULs would otherwise run on into the samples.
    // baseband stops at whichever comes first, and so does this.
    // Only the digits are read here, so a value that is not a number leaves
    // the lines to end at the first NUL, and the padding says what is wrong.
    const DIGITS: &[u8] = b"0123456789";
    let found = E::to_bytes(b"HDR_SIZE");
    let digits = T::switch(E::run(DIGITS).greater_than(E::lit(0)), vec![(1, T::decimal(StrLen::Fixed(E::run(DIGITS))))], T::computed(E::lit(0)));
    let size_line = T::structure("HDR_SIZE line", vec![("key", T::bytes(E::lit(8))), ("gap", T::bytes(E::run(b" \t"))), ("value", digits)]);
    let none = T::structure("HDR_SIZE line", vec![("value", T::computed(E::lit(0)))]);
    let probe = T::switch(found.clone().less_than(E::lit(DEFAULT_HDR_SIZE)), vec![(1, T::at(found, size_line))], none);
    let bound = E::within(&["hdr_size_line", "value"]).or(E::lit(DEFAULT_HDR_SIZE));
    let hdr_size = number("HDR_SIZE").or(E::lit(DEFAULT_HDR_SIZE));
    Template::new(
        "dada",
        T::structure(
            "PSRDADA",
            vec![
                ("hdr_size_line", probe),
                ("lines", T::sized(E::run_except(&[0]).at_most(bound), T::repeat(line(), Until::End))),
                ("padding", T::bytes(hdr_size.sub(E::size_of("lines")).at_least(E::lit(0)).at_most(E::Remaining))),
                ("data", data()),
            ],
        )
        .field_doc("padding", "NUL bytes that fill the header to HDR_SIZE.")
        .machinery(&["hdr_size_line", "padding"]),
    )
}

/// The header text: the bytes before the first NUL, at most 4096 of them, if
/// they are all printable ASCII, tabs and line ends.
fn header_text(head: &[u8]) -> Option<&[u8]> {
    let end = head.iter().take(4096).position(|b| *b == 0).unwrap_or(head.len().min(4096));
    let text = &head[..end];
    text.iter().all(|b| matches!(b, b'\t' | b'\r' | b'\n' | 0x20..=0x7e)).then_some(text)
}

/// The first word of each line.
fn keys(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|b| *b == b'\n').filter_map(|l| l.split(|b| *b == b' ' || *b == b'\t').find(|w| !w.is_empty()))
}

/// Whether the front of a file is a PSRDADA header: text that opens with a
/// `HEADER` line and has an `HDR_SIZE` line, or has both `HDR_SIZE` and
/// `HDR_VERSION` lines anywhere (MeerKAT's MKBF headers are sorted by key, so
/// they open with whatever key comes first).
pub fn is_dada(head: &[u8], _len: u64) -> bool {
    let Some(text) = header_text(head) else { return false };
    let mut keys = keys(text).peekable();
    let opens = keys.peek() == Some(&&b"HEADER"[..]);
    let (mut size, mut version) = (false, false);
    for k in keys {
        size |= k == b"HDR_SIZE";
        version |= k == b"HDR_VERSION";
    }
    size && (opens || version)
}

/// The same for a file whose name says it is one (`.dada`, an MWAX `.sub`, a
/// VCSBeam `.hdr`): text with an `HDR_SIZE` line is enough.
pub fn is_named_dada(head: &[u8], _len: u64) -> bool {
    header_text(head).is_some_and(|text| keys(text).any(|k| k == b"HDR_SIZE"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::source::MemSource;

    /// A header of these lines padded with NULs to `size`, then `data`.
    fn file(lines: &str, size: usize, data: &[u8]) -> Vec<u8> {
        let mut out = lines.as_bytes().to_vec();
        assert!(out.len() <= size);
        out.resize(size, 0);
        out.extend_from_slice(data);
        out
    }

    const EFFELSBERG: &str = "HEADER       DADA                # Distributed aquisition and data analysis\n\
HDR_VERSION  1.0                 # Version of this ASCII header\n\
HDR_SIZE     4096                # Size of the header in bytes\n\
\n\
# time of the rising edge of the first time sample\n\
UTC_START    2013-07-02-01:37:40    # yyyy-mm-dd-hh:mm:ss.fs\n\
FREQ       320.0000         # observation frequency\n\
BW           16              # bandwidth of in MHz (-ve lower sb)\n\
TSAMP        0.0625               # sampling interval in microseconds\n\
NBIT         8                   # number of bits per sample\n\
NDIM         2                   # dimension of samples (2=complex, 1=real)\n\
NPOL         2                   # number of polarizations observed\n\
NCHAN        1  \t\t# number of channels here\n\
DSB          1\n\
# end of header\n";

    fn text(ev: &mut Evaluator, d: &Document<MemSource>, at: &[usize]) -> String {
        match ev.node(d, at).unwrap().value {
            Value::Str(s) => s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_header_is_lines_and_the_samples_follow_at_hdr_size() {
        let data: Vec<u8> = [0xda, 0xda, 0xda, 0xda, 0xda, 0xda, 0xd8, 0x00, 0x97, 0x3c, 0x55, 0xf1, 1, 2].to_vec();
        let b = file(EFFELSBERG, 4096, &data);
        assert!(is_dada(&b, b.len() as u64));
        assert_eq!(crate::formats::sniff(&b, b.len() as u64), Some("dada"));
        let d = Document::new(MemSource(b.clone()));
        let mut ev = Evaluator::new(dada());
        // 15 lines, from HEADER to the end-of-header comment.
        let lines = ev.child_named(&d, &[], "lines").unwrap().unwrap();
        assert_eq!(ev.node(&d, &lines).unwrap().child_count, 15);
        let first = [lines.clone(), vec![0]].concat();
        assert_eq!(text(&mut ev, &d, &[first.clone(), vec![1]].concat()), "HEADER");
        assert_eq!(text(&mut ev, &d, &[first, vec![3]].concat()), "DADA");
        let padding = ev.node(&d, &[2]).unwrap();
        assert_eq!(padding.offset_bits + padding.size_bits, 4096 * 8);
        let samples = vec![3, 0];
        assert_eq!(ev.node(&d, &samples).unwrap().offset_bits, 4096 * 8);
        let run = ev.node(&d, &samples).unwrap();
        assert_eq!((run.type_name.as_str(), run.child_count), ("i8[]", 12));
        assert_eq!(ev.node(&d, &[samples.clone(), vec![0]].concat()).unwrap().value.as_int(), Some(-38));
        let shape = ev.table_shape(&d, &samples).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(4));
        assert_eq!(shape.rate, Some(16_000_000.0));
        assert_eq!(shape.names, ["pol 0 real", "pol 0 imaginary", "pol 1 real", "pol 1 imaginary"]);
        let facts: Vec<(&str, &str, &str)> = shape.facts.iter().map(|f| (f.label.as_str(), f.value.as_str(), f.unit.as_str())).collect();
        assert_eq!(facts[1], ("NDIM", "2", ""));
        assert_eq!(shape.facts[1].note, "complex");
        assert_eq!(facts[4], ("TSAMP", "0.0625", "us"));
        // Two bytes of a time sample left over.
        let part = ev.node(&d, &[3, 1]).unwrap();
        assert_eq!(part.size_bits, 16);
    }

    #[test]
    fn a_file_of_only_a_header_has_no_data() {
        let b = file(EFFELSBERG, 4096, &[]);
        let d = Document::new(MemSource(b.clone()));
        let mut ev = Evaluator::new(dada());
        let data = ev.node(&d, &[3]).unwrap();
        assert_eq!((data.offset_bits, data.size_bits), (4096 * 8, 0));
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, b.len() as u64 * 8);
    }

    #[test]
    fn hdr_size_need_not_be_4096() {
        let lines = EFFELSBERG.replace("HDR_SIZE     4096", "HDR_SIZE     1024");
        let b = file(&lines, 1024, &[5; 8]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        let run = ev.node(&d, &[3, 0]).unwrap();
        assert_eq!((run.offset_bits / 8, run.child_count), (1024, 8));
    }

    #[test]
    fn a_header_whose_layout_does_not_add_up_leaves_the_data_as_bytes() {
        for (from, to) in [
            ("NCHAN        1", "NCHAN        8"),
            ("NDIM         2", "NDIM         3"),
            ("NBIT         8", "NBIT         2"),
            ("NBIT         8", "NBIT         16"),
            // Values that are not numbers, or not written as baseband writes
            // them, are not guessed at.
            ("NCHAN        1", "NCHAN        unset"),
            ("NPOL         2", "NPOL"),
            ("NBIT         8", "NBIT         8.0"),
            ("NPOL         2", "NPOL         9"),
        ] {
            let b = file(&EFFELSBERG.replace(from, to), 4096, &[1; 32]);
            let d = Document::new(MemSource(b.clone()));
            let mut ev = Evaluator::new(dada());
            let data = ev.node(&d, &[3]).unwrap();
            assert_eq!(data.type_name, "Sample bytes", "{to}");
            let bytes = ev.node(&d, &[3, 0]).unwrap();
            assert_eq!(bytes.size_bits, 32 * 8, "{to}");
            assert_eq!(ev.table_shape(&d, &[3, 0]).unwrap(), None, "{to}");
        }
        // As does an MKBF file whose RESOLUTION is not the size of a heap.
        let b = file(&format!("{EFFELSBERG}INSTRUMENT MKBF\n"), 4096, &[1; 32]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        assert_eq!(ev.node(&d, &[3]).unwrap().type_name, "MKBF heaps");
        assert_eq!(ev.node(&d, &[3, 0]).unwrap().size_bits, 32 * 8);
        // As does an ORDER that puts channels or polarisations first.
        let b = file(&format!("{EFFELSBERG}ORDER PT\n"), 4096, &[1; 32]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        assert_eq!(ev.node(&d, &[3]).unwrap().type_name, "Sample bytes");
        let b = file(&format!("{EFFELSBERG}ORDER FTP # one channel\n"), 4096, &[1; 32]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        assert_eq!(ev.node(&d, &[3, 0]).unwrap().type_name, "i8[]");
        // A TSAMP that is not a number leaves the table without a rate.
        let b = file(&EFFELSBERG.replace("TSAMP        0.0625", "TSAMP        unset"), 4096, &[1; 32]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        let shape = ev.table_shape(&d, &[3, 0]);
        assert!(matches!(shape, Ok(Some(ref s)) if s.rate.is_none()), "{shape:?}");
    }

    /// Three heaps of 2 polarisations and 4 channels, the third cut short.
    /// Each byte is made from where it is, so that a heap, polarisation,
    /// channel or sample read from the wrong place does not match.
    #[test]
    fn mkbf_heaps_are_a_table_a_channel() {
        const HEADER: &str = "HDR_SIZE 4096\nHDR_VERSION 1.0\nINSTRUMENT MKBF\nNBIT 8\nNCHAN 4\nNDIM 2\nNPOL 2\nRESOLUTION 4096\nTSAMP 2.0\n";
        let at = |h: usize, p: usize, c: usize, i: usize| ((h * 101 + p * 53 + c * 17 + i * 7) % 256) as u8;
        let mut data = Vec::new();
        for h in 0..3 {
            for p in 0..2 {
                for c in 0..4 {
                    data.extend((0..512).map(|i| at(h, p, c, i)));
                }
            }
        }
        data.truncate(2 * 4096 + 700);
        let d = Document::new(MemSource(file(HEADER, 4096, &data)));
        let mut ev = Evaluator::new(dada());
        let heaps = ev.child_named(&d, &[3], "heaps").unwrap().unwrap();
        assert_eq!(ev.node(&d, &heaps).unwrap().child_count, 2);
        for (h, p, c, i) in [(0, 0, 0, 0), (0, 0, 1, 3), (0, 1, 0, 511), (1, 0, 3, 256), (1, 1, 3, 511)] {
            let run = [heaps.clone(), vec![h, 0, p, 0, c, 0]].concat();
            let value = ev.node(&d, &[run, vec![i]].concat()).unwrap();
            assert_eq!(value.value.as_int(), Some(i128::from(at(h, p, c, i) as i8)), "{h} {p} {c} {i}");
        }
        let run = [heaps.clone(), vec![1, 0, 1, 0, 3, 0]].concat();
        assert_eq!(ev.node(&d, &run).unwrap().child_count, 512);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!((shape.columns, shape.rate), (Some(2), Some(500_000.0)));
        assert_eq!(shape.names, ["real", "imaginary"]);
        let part = ev.child_named(&d, &[3], "part_heap").unwrap().unwrap();
        assert_eq!(ev.node(&d, &part).unwrap().size_bits, 700 * 8);
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, d.len_bits());
    }

    #[test]
    fn an_mwax_subfile_reads_as_its_header_and_bytes() {
        // The header mwax_mover's write_mock_subfile writes, cut to the keys
        // that matter here, and data after it.
        let header = "HDR_SIZE 4096\nPOPULATED 1\nOBS_ID 1234567890\nMODE MWAX_VCS\nNBIT 8\nNPOL 2\nNTIMESAMPLES 64000\n\
NINPUTS 256\nSAMPLE_RATE 1280000\nIDX_METAFITS 32+1\nMWAX_SUB_VER 2\n";
        let b = file(header, 4096, &[3; 256]);
        assert!(!is_dada(&b, b.len() as u64));
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "1234567890_1234567898_123.sub"), Some("dada"));
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        let data = ev.node(&d, &[3]).unwrap();
        assert_eq!((data.type_name.as_str(), data.offset_bits / 8, data.size_bits / 8), ("MWAX blocks", 4096, 256));
        // Even one that also says NCHAN 1 and NDIM 2.
        let b = file(&format!("{header}NCHAN 1\nNDIM 2\n"), 4096, &[3; 256]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        assert_eq!(ev.node(&d, &[3]).unwrap().type_name, "MWAX blocks");
    }

    #[test]
    fn an_hdr_size_that_is_not_a_number_is_said_where_it_is_used() {
        let b = file(&EFFELSBERG.replace("HDR_SIZE     4096", "HDR_SIZE     big"), 4096, &[1; 8]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        // The header lines still read.
        let lines = ev.child_named(&d, &[], "lines").unwrap().unwrap();
        assert_eq!(ev.node(&d, &lines).unwrap().child_count, 15);
        // Where the samples start is not known, and the padding says why.
        let padding = format!("{:?}", ev.node(&d, &[2]));
        assert!(padding.contains("big") && padding.contains("is not a number"), "{padding}");
    }

    #[test]
    fn a_header_that_does_not_open_with_header_needs_hdr_version() {
        let sorted = "ADC_SAMPLE_RATE     1088000000\nBW           544.000000             \nHDR_SIZE            4096\nHDR_VERSION         1.0\n";
        let b = file(sorted, 4096, &[]);
        assert!(is_dada(&b, b.len() as u64));
        let only_size = "BW 544\nHDR_SIZE 4096\n";
        let b = file(only_size, 4096, &[]);
        assert!(!is_dada(&b, b.len() as u64));
        assert!(is_named_dada(&b, b.len() as u64));
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "obs.sub"), Some("dada"));
        // Binary before the first NUL is not a header.
        let mut bad = file(EFFELSBERG, 4096, &[]);
        bad[10] = 0x80;
        assert!(!is_dada(&bad, bad.len() as u64));
    }

    #[test]
    fn a_line_without_a_value_or_a_newline_still_reads() {
        let b = file("HEADER DADA\nHDR_SIZE 64\nFLAG\nLAST value", 64, &[]);
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dada());
        let lines = ev.child_named(&d, &[], "lines").unwrap().unwrap();
        assert_eq!(ev.node(&d, &lines).unwrap().child_count, 4);
        let last = [lines, vec![3]].concat();
        assert_eq!(text(&mut ev, &d, &[last, vec![3]].concat()), "value");
        assert_eq!(ev.node(&d, &[2]).unwrap().offset_bits + ev.node(&d, &[2]).unwrap().size_bits, 64 * 8);
    }

    /// A header padded with blanks rather than NULs still ends at HDR_SIZE,
    /// as baseband reads it, and the samples start there.
    #[test]
    fn a_header_padded_with_blanks_ends_at_hdr_size() {
        for pad in [b' ', b'\n'] {
            let mut b = EFFELSBERG.as_bytes().to_vec();
            b.resize(4096, pad);
            b.extend_from_slice(&[7; 1000]);
            b.push(0);
            let d = Document::new(MemSource(b));
            let mut ev = Evaluator::new(dada());
            let lines = ev.child_named(&d, &[], "lines").unwrap().unwrap();
            let lines = ev.node(&d, &lines).unwrap();
            assert!(lines.offset_bits + lines.size_bits <= 4096 * 8, "{}", pad);
            assert_eq!(ev.node(&d, &[3, 0]).unwrap().offset_bits, 4096 * 8, "{}", pad);
        }
    }
}
