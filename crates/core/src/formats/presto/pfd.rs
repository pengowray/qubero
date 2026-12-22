//! PRESTO `prepfold` output (`.pfd`): one pulsar candidate, folded. The data
//! are cut into `npart` parts in time and `nsub` subbands in frequency, and
//! each is folded at the candidate's period into a profile of `proflen` bins.
//! The file also has the trial DMs, periods and period derivatives that
//! `prepfold` searched, and the best of each.
//!
//! Read from `write_prepfoldinfo` and `read_prepfoldinfo` in PRESTO's
//! `src/prepfold_utils.c`, and the structures in `include/prepfold.h` and
//! `include/presto.h`. The file has no signature and no version number.
//!
//! - The numbers are in the byte order of the machine that wrote them. The C
//!   reader swaps the bytes when `npart` is not from 1 to 10000, and so does
//!   this.
//! - Each of the three `pow` values is a `float` that `prepfold` writes with
//!   the size of a `double`, so four bytes of whatever the structure's padding
//!   held follow it.
//! - A file from before the sky position was recorded has nothing between
//!   `pgdev` and `dt`. PRESTO up to version 4.0 told the two apart by whether
//!   the bytes there could be the text of a position, and the current reader
//!   always takes 32 bytes. Here the position is left out only when the bytes
//!   cannot be its text and the file's length is the one it would have without
//!   it. An old file that was also cut short is therefore read wrongly from
//!   `dt` on. No file from before the position was found to test with.
//! - A file cut short has as many profile bins and statistics records as fit.

use super::{as_many_as_fit, column, mjd, run};
use crate::template::{ColumnGroups, Encoding, Endian, Expr as E, StrLen, TableFact, TableShape, Template, Ty as T};

/// The most parts `read_prepfoldinfo` believes before it swaps the bytes.
const MOST_PARTS: i128 = 10_000;

/// The size of what has the same size in every file, between `pgdev` and the
/// lists: nine doubles, three positions of 32 bytes, and seven doubles.
const FIXED: i128 = 9 * 8 + 3 * 32 + 7 * 8;

/// The size of the two position strings.
const POSITION: i128 = 32;

/// The characters of a position: numbers, or the word `Unknown`, and the zero
/// bytes after either.
const POSITION_TEXT: &[u8] = b"0123456789:.-Unkow\0";

/// The size of a `foldstats` record: seven doubles.
const STATS: i128 = 7 * 8;

/// A string: its length and its characters, with no zero byte after them.
fn string(e: Endian) -> T {
    T::structure_named("String", "", "text", vec![("length", T::i32(e)), ("text", T::text(StrLen::Fixed(E::field("length")), Encoding::Utf8))])
        .machinery(&["length"])
}

/// One of the three `position` structures: a flag and three numbers.
fn position(name: &str, e: Endian, pow: &str, docs: [&str; 3]) -> T {
    T::structure(
        name,
        vec![("pow", T::F32(e)), ("padding", T::bytes(E::lit(4))), ("p1", T::F64(e)), ("p2", T::F64(e)), ("p3", T::F64(e))],
    )
    .field_doc("pow", pow)
    .field_doc("padding", "4 bytes of unset memory: prepfold writes this float with the size of a double.")
    .field_doc("p1", docs[0])
    .field_doc("p2", docs[1])
    .field_doc("p3", docs[2])
    .machinery(&["padding"])
}

/// A best period, topocentric or barycentric.
fn best_period(name: &str, e: Endian) -> T {
    position(name, e, "Unused: prepfold sets only fold.pow.", ["Period, in seconds.", "First derivative of the period, in s/s.", "Second derivative of the period, in s/s^2."])
}

fn orbit(e: Endian) -> T {
    let d = || T::F64(e);
    T::structure("Orbit", vec![("p", d()), ("e", d()), ("x", d()), ("w", d()), ("t", d()), ("pd", d()), ("wd", d())])
        .field_doc("p", "Orbital period, in seconds. 0 when the candidate was folded without an orbit.")
        .field_doc("e", "Eccentricity.")
        .field_doc("x", "Projected semi-major axis, in light-seconds.")
        .field_doc("w", "Longitude of periastron, in degrees.")
        .field_doc("t", "Time of periastron passage, as an MJD.")
        .field_doc("pd", "First derivative of the orbital period, in s/s.")
        .field_doc("wd", "Advance of periastron, in degrees per second.")
}

/// How many profiles: one for each subband of each part.
fn profiles() -> E {
    E::field("npart").mul(E::field("nsub"))
}

/// The statistics of one profile. `part` and `subband` are worked out from
/// where the record is in the list.
fn stats(e: Endian) -> T {
    let d = || T::F64(e);
    T::structure(
        "Profile statistics",
        vec![
            ("part", T::computed(E::idx().div(E::within(&["nsub"]).at_least(E::lit(1))))),
            ("subband", T::computed(E::idx().modulo(E::within(&["nsub"]).at_least(E::lit(1))))),
            ("numdata", d()),
            ("data_avg", d()),
            ("data_var", d()),
            ("numprof", d()),
            ("prof_avg", d()),
            ("prof_var", d()),
            ("redchi", d()),
        ],
    )
    .field_doc("part", "Which part of the observation the profile is from, counted from 0.")
    .field_doc("subband", "Which subband the profile is from, counted from 0.")
    .field_doc("numdata", "Number of samples folded. For event data, the length of the part divided by dt.")
    .field_doc("data_avg", "Average of the samples.")
    .field_doc("data_var", "Variance of the samples.")
    .field_doc("numprof", "Number of bins in the profile.")
    .field_doc("prof_avg", "Average of the profile bins.")
    .field_doc("prof_var", "Variance the profile bins would have from noise alone.")
    .field_doc("redchi", "Reduced chi-squared of the profile against a flat line. NaN when the subband has no signal.")
    .counted_as("profile")
}

/// A row for each part and a column for each bin of each subband.
fn profile_table() -> TableShape {
    TableShape {
        columns: Some(E::field("nsub").mul(E::field("proflen"))),
        column_word: Some("bin".into()),
        groups: Some(ColumnGroups::new(E::field("nsub"), "subband", "Subband")),
        row_word: Some("part".into()),
        facts: vec![
            TableFact::named("npart", E::field("npart")),
            TableFact::named("nsub", E::field("nsub")),
            TableFact::named("proflen", E::field("proflen")),
            TableFact::named("p_topo", E::within(&["topo", "p1"])).in_unit("s"),
            TableFact::named("p_bary", E::within(&["bary", "p1"])).in_unit("s"),
            TableFact::named("bestdm", E::field("bestdm")).in_unit("pc/cm3"),
            TableFact::named("dt", E::field("dt")).in_unit("s"),
            TableFact::named("lofreq", E::field("lofreq")).in_unit("MHz"),
            TableFact::named("chan_wid", E::field("chan_wid")).in_unit("MHz"),
        ],
        ..Default::default()
    }
}

/// The whole file, in one byte order.
fn file(e: Endian) -> T {
    let lists = E::field("numdms").add(E::field("numperiods")).add(E::field("numpdots")).mul(E::lit(8));
    let bins = profiles().mul(E::field("proflen"));
    let after_position = E::lit(FIXED).add(lists).add(bins.clone().mul(E::lit(8))).add(profiles().mul(E::lit(STATS)));
    // In a file with no position, these bytes are `dt` and `startT`. A `dt`
    // from 1e-10 to 1e10 seconds has a byte that is not in the text of a
    // position, because of its exponent.
    let position_text = E::run(POSITION_TEXT).greater_than(E::lit(POSITION / 2 - 1));
    let has_position = E::Remaining.not_equal(after_position).either(position_text);
    let half = || T::text(StrLen::Padded { size: E::lit(POSITION / 2), pad: 0 }, Encoding::Ascii);
    let int = || T::i32(e);
    let d = || T::F64(e);
    T::structure(
        "Prepfold",
        vec![
            ("numdms", int()),
            ("numperiods", int()),
            ("numpdots", int()),
            ("nsub", int()),
            ("npart", int()),
            ("proflen", int()),
            ("numchan", int()),
            ("pstep", int()),
            ("pdstep", int()),
            ("dmstep", int()),
            ("ndmfact", int()),
            ("npfact", int()),
            ("filenm", string(e)),
            ("candnm", string(e)),
            ("telescope", string(e)),
            ("pgdev", string(e)),
            ("rastr", T::when(has_position, half())),
            ("decstr", T::when(E::bytes_in(E::field("rastr")).greater_than(E::lit(0)), half())),
            ("dt", d()),
            ("startT", d()),
            ("endT", d()),
            ("tepoch", d()),
            ("bepoch", d()),
            ("avgvoverc", d()),
            ("lofreq", d()),
            ("chan_wid", d()),
            ("bestdm", d()),
            ("topo", best_period("Topocentric period", e)),
            ("bary", best_period("Barycentric period", e)),
            (
                "fold",
                position(
                    "Folding frequency",
                    e,
                    "1 when the data were folded at barycentric periods, 0 when at topocentric ones. Always 1 for event data.",
                    ["Frequency, in Hz.", "First derivative of the frequency, in Hz/s.", "Second derivative of the frequency, in Hz/s^2."],
                ),
            ),
            ("orb", orbit(e)),
            ("dms", run(d(), 8, E::field("numdms"))),
            ("periods", run(d(), 8, E::field("numperiods"))),
            ("pdots", run(d(), 8, E::field("numpdots"))),
            ("profiles", run(d(), 8, bins)),
            ("stats", T::array(stats(e), as_many_as_fit(profiles(), STATS))),
        ],
    )
    .field_doc("numdms", "Number of trial DMs. 0 when the data have one subband.")
    .field_doc("numperiods", "Number of trial periods.")
    .field_doc("numpdots", "Number of trial period derivatives.")
    .field_doc("nsub", "Number of subbands folded.")
    .field_doc("npart", "Number of parts the observation is cut into.")
    .field_doc("proflen", "Number of bins in a profile.")
    .field_doc("numchan", "Number of frequency channels in the data.")
    .field_doc("pstep", "Smallest step between trial periods, in profile bins.")
    .field_doc("pdstep", "Smallest step between trial period derivatives, in profile bins.")
    .field_doc("dmstep", "Smallest step between trial DMs, in profile bins.")
    .field_doc("ndmfact", "Sets the number of trial DMs: 2 * ndmfact * proflen + 1.")
    .field_doc("npfact", "Sets the number of trial periods and of trial period derivatives: 2 * npfact * proflen + 1 of each, or 201 for a fold without a search and with more than 100 bins.")
    .field_doc("filenm", "Name of the data file that was folded.")
    .field_doc("candnm", "Name of the candidate.")
    .field_doc("pgdev", "PGPLOT device the plot was drawn to.")
    .field_doc("rastr", "Right ascension (J2000), hh:mm:ss.ssss.")
    .field_doc("decstr", "Declination (J2000), dd:mm:ss.ssss.")
    .field_doc("dt", "Sampling interval, in seconds. For event data, the length of one profile bin.")
    .field_doc("startT", "Where folding started, as a fraction of the observation.")
    .field_doc("endT", "Where folding stopped, as a fraction of the observation.")
    .field_doc("tepoch", "Topocentric start time, as an MJD. 0 when there is none.")
    .field_doc("bepoch", "Barycentric start time, as an MJD. 0 when there is none.")
    .field_doc("avgvoverc", "Average velocity of the telescope away from the source, as a fraction of the speed of light. 0 when prepfold did no barycentring.")
    .field_doc("lofreq", "Centre frequency of the lowest channel, in MHz.")
    .field_doc("chan_wid", "Width of a channel, in MHz.")
    .field_doc("bestdm", "Best dispersion measure, in pc/cm^3.")
    .field_doc("topo", "Best period at the telescope.")
    .field_doc("bary", "Best period at the barycentre of the solar system.")
    .field_doc("fold", "Spin frequency the data were folded at, before the search for the best period.")
    .field_doc("orb", "Binary orbit used to fold the data.")
    .field_doc("dms", "Trial DMs, in pc/cm^3.")
    .field_doc("periods", "Trial periods, in seconds.")
    .field_doc("pdots", "Trial period derivatives, in s/s.")
    .field_doc("profiles", "Folded profiles: every bin of a subband, then the next subband, then the next part.")
    .field_doc("stats", "Statistics for each profile, in the same order as the profiles.")
    .field_time("tepoch", mjd())
    .field_table("dms", column("DM", "pc/cm3", "trial", Vec::new()))
    .field_table("periods", column("period", "s", "trial", Vec::new()))
    .field_table("pdots", column("period derivative", "s/s", "trial", Vec::new()))
    .field_table("profiles", profile_table())
    .field_table("stats", TableShape { row_word: Some("profile".into()), ..Default::default() })
    .payload(&["profiles"])
}

pub fn pfd() -> Template {
    let npart = |e: Endian| E::peek_at(E::lit(4 * 32), 32, e);
    let believed = |e: Endian| npart(e).greater_than(E::lit(0)).both(npart(e).less_or_equal(E::lit(MOST_PARTS)));
    let by_order = T::switch(believed(Endian::Little), vec![(1, file(Endian::Little))], file(Endian::Big));
    let root = T::switch(E::Remaining.less_than(E::lit(20)), vec![(1, T::bytes(E::Remaining))], by_order);
    Template::new("pfd", root)
}

/// The header of a `.pfd` file as far as its length depends on it: the counts,
/// and where the strings end.
struct Counts {
    /// The file's length by the header, with the position strings.
    whole: u128,
}

/// The counts at the front of a file, in the byte order the C reader would
/// read them in, or nothing when they cannot be a `.pfd` file's: a negative
/// count, no profiles, or strings that are not text.
fn counts(head: &[u8]) -> Option<Counts> {
    let raw = |at: usize| head.get(at..at + 4).map(|b| <[u8; 4]>::try_from(b).expect("four bytes"));
    let parts = |n: i32| (1..=MOST_PARTS as i32).contains(&n);
    let little = parts(i32::from_le_bytes(raw(16)?));
    let int = |at: usize| raw(at).map(|b| if little { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) });
    let count = |at: usize| int(at).and_then(|n| u128::try_from(n).ok());
    let lists = count(0)? + count(4)? + count(8)?;
    let (nsub, npart, proflen) = (count(12)?, int(16)?, count(20)?);
    if !parts(npart) || nsub == 0 || proflen == 0 {
        return None;
    }
    // numchan, the three steps and the two factors.
    if (24..48).step_by(4).any(|at| count(at).is_none()) {
        return None;
    }
    let mut at = 48;
    for _ in 0..4 {
        let length = usize::try_from(count(at)?).ok()?;
        let text = head.get(at + 4..(at + 4).checked_add(length)?)?;
        if text.iter().any(|b| *b < b' ' || *b == 0x7f) {
            return None;
        }
        at += 4 + length;
    }
    let profiles = nsub * npart as u128;
    let whole = at as u128 + POSITION as u128 + FIXED as u128 + 8 * lists + 8 * profiles * proflen + STATS as u128 * profiles;
    Some(Counts { whole })
}

/// Whether a file is a `.pfd` file by its bytes: the counts in its header come
/// to exactly the file's length, with or without the position strings.
pub fn is_pfd(head: &[u8], len: u64) -> bool {
    counts(head).is_some_and(|c| c.whole == u128::from(len) || c.whole - POSITION as u128 == u128::from(len))
}

/// The same for a file named `.pfd`, which may be cut short.
pub fn is_named_pfd(head: &[u8], len: u64) -> bool {
    counts(head).is_some_and(|c| c.whole >= u128::from(len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Moment, Value};
    use crate::source::MemSource;

    /// A file of `npart` parts of 2 subbands of 4 bins, with 1 trial DM, 3
    /// periods and 2 period derivatives, in either byte order. Bin `i` of the
    /// profiles is `100 + i`.
    fn file(order: Endian, npart: i32, position: bool) -> Vec<u8> {
        let little = order == Endian::Little;
        let int = |out: &mut Vec<u8>, v: i32| out.extend(if little { v.to_le_bytes() } else { v.to_be_bytes() });
        let double = |out: &mut Vec<u8>, v: f64| out.extend(if little { v.to_le_bytes() } else { v.to_be_bytes() });
        let float = |out: &mut Vec<u8>, v: f32| out.extend(if little { v.to_le_bytes() } else { v.to_be_bytes() });
        let mut out = Vec::new();
        for v in [1, 3, 2, 2, npart, 4, 64, 1, 2, 2, 1, 1] {
            int(&mut out, v);
        }
        for text in ["a.dat", "", "GBT", "a.pfd.ps/CPS"] {
            int(&mut out, text.len() as i32);
            out.extend(text.as_bytes());
        }
        if position {
            out.extend(b"17:48:04.8000\0\0\0-24:46:45.0000\0\0");
        }
        for v in [6.4e-5, 0.0, 1.0, 54721.5, 0.0, -1e-5, 1400.0, 0.5, 242.3] {
            double(&mut out, v);
        }
        for i in 0..3 {
            float(&mut out, i as f32);
            out.extend([0xfe, 0x7f, 0, 0]);
            for v in [0.25, -1e-12, 0.0] {
                double(&mut out, v);
            }
        }
        for i in 0..7 {
            double(&mut out, f64::from(i));
        }
        for i in 0..6 {
            double(&mut out, f64::from(i) + 0.5);
        }
        let profiles = npart * 2;
        for i in 0..profiles * 4 {
            double(&mut out, 100.0 + f64::from(i));
        }
        for i in 0..profiles * 7 {
            double(&mut out, 1000.0 + f64::from(i));
        }
        out
    }

    fn open(b: &[u8]) -> (Document<MemSource>, Evaluator) {
        (Document::new(MemSource(b.to_vec())), Evaluator::new(pfd()))
    }

    fn at(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<usize> {
        names.iter().fold(Vec::new(), |at, name| ev.child_named(d, &at, name).unwrap().unwrap_or_else(|| panic!("no {name}")))
    }

    fn value(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Value {
        let at = at(ev, d, names);
        ev.node(d, &at).unwrap().value
    }

    #[test]
    fn a_file_reads_the_same_in_either_byte_order() {
        for order in [Endian::Little, Endian::Big] {
            let b = file(order, 3, true);
            assert!(is_pfd(&b, b.len() as u64), "{order:?}");
            assert_eq!(crate::formats::sniff(&b, b.len() as u64), Some("pfd"), "{order:?}");
            let (d, mut ev) = open(&b);
            assert_eq!(value(&mut ev, &d, &["npart"]).as_int(), Some(3));
            assert_eq!(value(&mut ev, &d, &["filenm", "text"]), Value::Str("a.dat".into()));
            assert_eq!(value(&mut ev, &d, &["candnm", "text"]), Value::Str(String::new()));
            assert_eq!(value(&mut ev, &d, &["rastr"]), Value::Str("17:48:04.8000".into()));
            assert_eq!(value(&mut ev, &d, &["dt"]), Value::Float(6.4e-5));
            assert_eq!(value(&mut ev, &d, &["fold", "pow"]), Value::Float(2.0));
            assert_eq!(value(&mut ev, &d, &["fold", "p2"]), Value::Float(-1e-12));
            assert_eq!(value(&mut ev, &d, &["orb", "wd"]), Value::Float(6.0));
            let run = at(&mut ev, &d, &["profiles"]);
            assert_eq!(ev.node(&d, &run).unwrap().child_count, 24);
            assert_eq!(ev.node(&d, &[run, vec![23]].concat()).unwrap().value, Value::Float(123.0));
            assert_eq!(ev.node(&d, &[]).unwrap().size_bits, b.len() as u64 * 8);
        }
    }

    #[test]
    fn the_profiles_are_a_table_with_a_row_for_each_part() {
        let b = file(Endian::Little, 3, true);
        let (d, mut ev) = open(&b);
        let run = at(&mut ev, &d, &["profiles"]);
        let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
        assert_eq!((shape.columns, shape.row_word.as_deref(), shape.column_word.as_deref()), (Some(8), Some("part"), Some("bin")));
        let groups = shape.groups.expect("subbands");
        assert_eq!((groups.count, groups.word.as_str()), (2, "subband"));
        let facts: Vec<(&str, &str, &str)> = shape.facts.iter().map(|f| (f.label.as_str(), f.value.as_str(), f.unit.as_str())).collect();
        assert_eq!(facts[0], ("npart", "3", ""));
        assert_eq!(facts[3], ("p_topo", "0.25", "s"));
        assert_eq!(facts[5], ("bestdm", "242.3", "pc/cm3"));
    }

    #[test]
    fn a_statistics_record_says_which_part_and_subband_it_is_of() {
        let b = file(Endian::Big, 3, true);
        let (d, mut ev) = open(&b);
        let stats = at(&mut ev, &d, &["stats"]);
        assert_eq!(ev.node(&d, &stats).unwrap().child_count, 6);
        let fifth = [stats, vec![5]].concat();
        let field = |ev: &mut Evaluator, i: usize| ev.node(&d, &[fifth.clone(), vec![i]].concat()).unwrap().value;
        assert_eq!((field(&mut ev, 0).as_int(), field(&mut ev, 1).as_int()), (Some(2), Some(1)));
        assert_eq!(field(&mut ev, 2), Value::Float(1035.0));
    }

    #[test]
    fn a_start_time_is_a_date_and_zero_is_none() {
        let b = file(Endian::Little, 1, true);
        let (d, mut ev) = open(&b);
        let topo = at(&mut ev, &d, &["tepoch"]);
        // MJD 54721.5 is 2008-09-12T12:00:00 UTC.
        let time = ev.time_of(&d, &topo).unwrap().expect("a time");
        assert!(matches!(time.moment, Moment::At { unix_seconds: 1_221_220_800, .. }), "{:?}", time.moment);
        let mut b = b;
        let start = ev.node(&d, &topo).unwrap().offset_bits as usize / 8;
        b[start..start + 8].fill(0);
        let (d, mut ev) = open(&b);
        assert_eq!(ev.time_of(&d, &topo).unwrap().expect("a time").moment, Moment::Unset);
    }

    #[test]
    fn a_file_with_no_position_strings_reads_on_from_pgdev() {
        let b = file(Endian::Little, 3, false);
        assert!(is_pfd(&b, b.len() as u64));
        let (d, mut ev) = open(&b);
        assert_eq!(value(&mut ev, &d, &["dt"]), Value::Float(6.4e-5));
        assert_eq!(value(&mut ev, &d, &["bestdm"]), Value::Float(242.3));
        let rastr = at(&mut ev, &d, &["rastr"]);
        assert_eq!(ev.node(&d, &rastr).unwrap().size_bits, 0);
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, b.len() as u64 * 8);
    }

    #[test]
    fn a_file_cut_short_has_the_bins_that_are_there() {
        let whole = file(Endian::Little, 3, true);
        // Cut in the ninth bin of the profiles, which are 6 statistics records
        // and 24 bins from the end.
        let b = &whole[..whole.len() - 6 * 56 - 16 * 8 + 3];
        assert!(!is_pfd(b, b.len() as u64));
        assert!(is_named_pfd(b, b.len() as u64));
        assert_eq!(crate::formats::sniff_named(b, b.len() as u64, "cut.pfd"), Some("pfd"));
        let (d, mut ev) = open(b);
        let run = at(&mut ev, &d, &["profiles"]);
        assert_eq!(ev.node(&d, &run).unwrap().child_count, 8);
        assert_eq!(ev.node(&d, &[run, vec![7]].concat()).unwrap().value, Value::Float(107.0));
        let stats = at(&mut ev, &d, &["stats"]);
        assert_eq!(ev.node(&d, &stats).unwrap().child_count, 0);
        // And one cut before npart is left as bytes.
        let (d, mut ev) = open(&whole[..19]);
        assert_eq!(ev.node(&d, &[]).unwrap().type_name, "bytes[]");
    }

    #[test]
    fn a_file_cut_by_the_size_of_a_position_string_still_has_both() {
        let whole = file(Endian::Little, 3, true);
        // What is left of the file after one string, or before both, is then
        // as long as it would be in a file with no position strings.
        for cut in [16, 32, 48] {
            for unknown in [false, true] {
                let mut b = whole[..whole.len() - cut].to_vec();
                let position = 48 + 4 * 4 + 5 + 3 + 12;
                if unknown {
                    b[position..position + 32].copy_from_slice(b"Unknown\0\0\0\0\0\0\0\0\0Unknown\0\0\0\0\0\0\0\0\0");
                }
                let (d, mut ev) = open(&b);
                let want = if unknown { ["Unknown", "Unknown"] } else { ["17:48:04.8000", "-24:46:45.0000"] };
                assert_eq!(value(&mut ev, &d, &["rastr"]), Value::Str(want[0].into()), "cut by {cut}");
                assert_eq!(value(&mut ev, &d, &["decstr"]), Value::Str(want[1].into()), "cut by {cut}");
                assert_eq!(value(&mut ev, &d, &["dt"]), Value::Float(6.4e-5), "cut by {cut}");
            }
        }
    }

    #[test]
    fn counts_that_cannot_be_right_are_not_believed() {
        let good = file(Endian::Little, 3, true);
        let len = good.len() as u64;
        let with = |at: usize, v: i32| {
            let mut b = good.clone();
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            b
        };
        assert!(is_named_pfd(&good, len));
        // No parts in either byte order, a negative count, no bins, and a
        // string longer than the file.
        for (at, v) in [(16, 0), (4, -1), (12, 0), (20, 0), (48, i32::MAX), (48, -1)] {
            assert!(!is_pfd(&with(at, v), len) && !is_named_pfd(&with(at, v), len), "{v} at {at}");
        }
        // Counts whose product is past 64 bits come to a length that is not
        // the file's, and the lists stop at the end of the file.
        let mut b = with(12, i32::MAX);
        b[20..24].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(!is_pfd(&b, len));
        let (d, mut ev) = open(&b);
        let run = at(&mut ev, &d, &["profiles"]);
        let node = ev.node(&d, &run).unwrap();
        assert_eq!(node.offset_bits + node.size_bits, len * 8);
        assert!(!is_pfd(&[0; 4096], 4096));
        // Cut inside the strings, which end at byte 84.
        assert!(!is_pfd(&good[..80], len));
    }
}
