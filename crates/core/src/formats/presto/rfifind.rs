//! What PRESTO's `rfifind` writes about the interference in an observation. It
//! cuts the data into `numint` intervals in time and `numchan` frequency
//! channels, works out three statistics for each interval of each channel
//! (`.stats`), and lists the ones too contaminated to use (`.mask`).
//!
//! Read from `write_mask` and `read_mask` in PRESTO's `src/mask.c` and
//! `write_statsfile` and `read_statsfile` in `src/rfifind.c`. Neither file has
//! a signature. Both are in the byte order of the machine that wrote them, and
//! neither C reader swaps the bytes, so only little-endian files are read
//! here.
//!
//! In a mask, the channels of an interval are listed only when some of them
//! are masked. `rfifind` lists nothing for an interval with every channel
//! masked, so its count in `num_chans_per_int` is the only record of it.

use super::{mjd, run};
use crate::template::{Endian::Little, Expr as E, TableFact, TableShape, Template, Ty as T};

/// The size of a mask's header: six doubles and three counts.
const MASK_HEADER: usize = 6 * 8 + 3 * 4;

/// The size of a statistics file's header: five counts.
const STATS_HEADER: u64 = 5 * 4;

/// The channels masked in one interval.
fn interval() -> T {
    let masked = || E::elem("num_chans_per_int", E::idx());
    let some = masked().greater_than(E::lit(0)).both(masked().less_than(E::within(&["numchan"])));
    T::structure_named(
        "Interval",
        "",
        "channels",
        vec![("count", T::computed(masked())), ("channels", run(T::i32(Little), 4, E::cond(some, masked(), E::lit(0))))],
    )
    .field_doc("count", "Number of channels masked in this interval.")
    .field_doc("channels", "The masked channels. Empty when every channel is masked: count is then the same as numchan.")
    .counted_as("interval")
}

pub fn mask() -> Template {
    let int = || T::i32(Little);
    let d = || T::F64(Little);
    let facts = vec![
        TableFact::named("numchan", E::field("numchan")),
        TableFact::named("numint", E::field("numint")),
        TableFact::named("dtint", E::field("dtint")).in_unit("s"),
        TableFact::named("timesigma", E::field("timesigma")),
        TableFact::named("freqsigma", E::field("freqsigma")),
        TableFact::named("lofreq", E::field("lofreq")).in_unit("MHz"),
        TableFact::named("dfreq", E::field("dfreq")).in_unit("MHz"),
    ];
    let counts = TableShape {
        columns: Some(E::lit(1)),
        names: vec!["channels masked".into()],
        units: vec!["".into()],
        row_word: Some("interval".into()),
        rate: Some(E::real(1.0).div(E::field("dtint"))),
        facts,
        ..Default::default()
    };
    Template::new(
        "prestomask",
        T::structure(
            "Interference mask",
            vec![
                ("timesigma", d()),
                ("freqsigma", d()),
                ("mjd", d()),
                ("dtint", d()),
                ("lofreq", d()),
                ("dfreq", d()),
                ("numchan", int()),
                ("numint", int()),
                ("ptsperint", int()),
                ("num_zap_chans", int()),
                ("zap_chans", run(int(), 4, E::field("num_zap_chans"))),
                ("num_zap_ints", int()),
                ("zap_ints", run(int(), 4, E::field("num_zap_ints"))),
                ("num_chans_per_int", run(int(), 4, E::field("numint"))),
                ("chans", T::array(interval(), E::len_of("num_chans_per_int"))),
            ],
        )
        .field_doc("timesigma", "Threshold for the averages and standard deviations, in sigma.")
        .field_doc("freqsigma", "Threshold for the power spectra, in sigma.")
        .field_doc("mjd", "Start of the first interval, as an MJD.")
        .field_doc("dtint", "Length of an interval, in seconds.")
        .field_doc("lofreq", "Frequency of the lowest channel, in MHz.")
        .field_doc("dfreq", "Width of a channel, in MHz.")
        .field_doc("numchan", "Number of channels.")
        .field_doc("numint", "Number of intervals.")
        .field_doc("ptsperint", "Number of samples in an interval.")
        .field_doc("num_zap_chans", "Number of channels masked for the whole observation.")
        .field_doc("zap_chans", "Channels masked for the whole observation, counted from 0.")
        .field_doc("num_zap_ints", "Number of intervals masked in every channel.")
        .field_doc("zap_ints", "Intervals masked in every channel, counted from 0.")
        .field_doc("num_chans_per_int", "Number of channels masked in each interval.")
        .field_doc("chans", "The channels masked in each interval, counted from 0.")
        .field_time("mjd", mjd())
        .field_table("num_chans_per_int", counts)
        .machinery(&["num_zap_chans", "num_zap_ints"]),
    )
}

pub fn stats() -> Template {
    let int = || T::i32(Little);
    let values = || run(T::F32(Little), 4, E::field("numint").mul(E::field("numchan")));
    let table = TableShape {
        columns: Some(E::field("numchan")),
        column_word: Some("channel".into()),
        row_word: Some("interval".into()),
        facts: vec![
            TableFact::named("numchan", E::field("numchan")),
            TableFact::named("numint", E::field("numint")),
            TableFact::named("ptsperint", E::field("ptsperint")),
        ],
        ..Default::default()
    };
    Template::new(
        "prestostats",
        T::structure(
            "Interference statistics",
            vec![
                ("numchan", int()),
                ("numint", int()),
                ("ptsperint", int()),
                ("lobin", int()),
                ("numbetween", int()),
                ("datapow", values()),
                ("dataavg", values()),
                ("datastd", values()),
            ],
        )
        .field_doc("numchan", "Number of channels.")
        .field_doc("numint", "Number of intervals.")
        .field_doc("ptsperint", "Number of samples in an interval.")
        .field_doc("lobin", "Lowest bin searched in each power spectrum.")
        .field_doc("numbetween", "Points tested for each bin of a power spectrum: 1 is the bin itself, and 2 adds the point halfway to the next bin.")
        .field_doc("datapow", "Highest normalised power in the power spectrum, for each interval and channel.")
        .field_doc("dataavg", "Average of the samples, for each interval and channel.")
        .field_doc("datastd", "Standard deviation of the samples, for each interval and channel.")
        .field_table("datapow", table.clone())
        .field_table("dataavg", table.clone())
        .field_table("datastd", table)
        .payload(&["datapow", "dataavg", "datastd"]),
    )
}

fn int_at(head: &[u8], at: usize) -> Option<i32> {
    head.get(at..at + 4).map(|b| i32::from_le_bytes(b.try_into().expect("four bytes")))
}

/// Whether a file named `.mask` is one. Its counts and lists have to come to
/// exactly the file's length, and every channel and interval listed has to be
/// one the header says there is. A mask with more intervals than the window
/// holds is judged by the part in the window.
///
/// The two lists for the whole observation can be in any order, with repeats.
/// rfifind writes the channels and intervals named on its command line as they
/// were typed, and then adds the ones it rejects itself.
pub fn is_named_mask(head: &[u8], len: u64) -> bool {
    mask_adds_up(head, len) == Some(true)
}

fn mask_adds_up(head: &[u8], len: u64) -> Option<bool> {
    let double = |i: usize| head.get(i * 8..i * 8 + 8).map(|b| f64::from_le_bytes(b.try_into().expect("eight bytes")));
    let header: Vec<f64> = (0..6).map(double).collect::<Option<_>>()?;
    let numchan = int_at(head, 48)?;
    let numint = int_at(head, 52)?;
    // dtint is a length of time, and the rest only have to be numbers.
    if !header.iter().all(|v| v.is_finite()) || header[3] <= 0.0 || numchan < 1 || numint < 1 || int_at(head, 56)? < 1 {
        return Some(false);
    }
    // A list and its count: where it ends, if it is in the window whole.
    let whole = head.len() as u64 == len;
    let list = |at: usize, below: i32| -> Option<Option<usize>> {
        let n = int_at(head, at)?;
        let end = usize::try_from(n).ok().and_then(|n| n.checked_mul(4)).and_then(|n| n.checked_add(at + 4));
        let Some(end) = end.filter(|e| *e as u64 <= len) else { return Some(None) };
        let values: Vec<i32> = (at + 4..end).step_by(4).map_while(|at| int_at(head, at)).collect();
        Some(values.iter().all(|v| (0..below).contains(v)).then_some(end))
    };
    let mut at = MASK_HEADER;
    for below in [numchan, numint] {
        match list(at, below) {
            Some(Some(end)) => at = end,
            Some(None) => return Some(false),
            None => return Some(!whole),
        }
    }
    let mut end = at as u64 + 4 * numint as u64;
    for i in 0..numint as usize {
        let Some(n) = int_at(head, at + 4 * i) else { return Some(!whole && end <= len) };
        if !(0..=numchan).contains(&n) {
            return Some(false);
        }
        end += if n < numchan { 4 * n as u64 } else { 0 };
    }
    Some(end == len)
}

/// Whether a file is a `.stats` file by its bytes: the three tables its header
/// describes have to end exactly where the file does.
pub fn is_stats(head: &[u8], len: u64) -> bool {
    let ints: Option<Vec<i32>> = (0..5).map(|i| int_at(head, i * 4)).collect();
    let Some(ints) = ints else { return false };
    let [numchan, numint, ptsperint, lobin, numbetween] = ints[..] else { return false };
    if numchan < 1 || numint < 1 || ptsperint < 1 || lobin < 0 || !(1..=2).contains(&numbetween) {
        return false;
    }
    u128::from(STATS_HEADER) + 12 * numchan as u128 * numint as u128 == u128::from(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::source::MemSource;

    /// A mask of 6 channels and 4 intervals, whose lists are these.
    fn mask_file(counts: &[i32], channels: &[i32]) -> Vec<u8> {
        let mut out: Vec<u8> = [10.0, 4.0, 55267.4, 2.5, 1100.0, 1.5f64].iter().flat_map(|v| v.to_le_bytes()).collect();
        for v in [6, 4, 2400, 1, 3, 1, 2].iter().chain(counts).chain(channels) {
            out.extend(i32::to_le_bytes(*v));
        }
        out
    }

    fn open(b: &[u8], t: Template) -> (Document<MemSource>, Evaluator) {
        (Document::new(MemSource(b.to_vec())), Evaluator::new(t))
    }

    fn at(ev: &mut Evaluator, d: &Document<MemSource>, name: &str) -> Vec<usize> {
        ev.child_named(d, &[], name).unwrap().unwrap()
    }

    #[test]
    fn a_mask_lists_no_channels_for_an_interval_masked_whole() {
        let b = mask_file(&[1, 2, 6, 0], &[3, 3, 5]);
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a_rfifind.mask"), Some("prestomask"));
        let (d, mut ev) = open(&b, mask());
        let chans = at(&mut ev, &d, "chans");
        let shown: Vec<(Option<i128>, u64)> = (0..4)
            .map(|i| {
                let count = ev.node(&d, &[chans.clone(), vec![i, 0]].concat()).unwrap().value.as_int();
                (count, ev.node(&d, &[chans.clone(), vec![i, 1]].concat()).unwrap().child_count)
            })
            .collect();
        assert_eq!(shown, [(Some(1), 1), (Some(2), 2), (Some(6), 0), (Some(0), 0)]);
        assert_eq!(ev.node(&d, &[chans, vec![1, 1, 1]].concat()).unwrap().value.as_int(), Some(5));
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, b.len() as u64 * 8);
        let counts = at(&mut ev, &d, "num_chans_per_int");
        let shape = ev.table_shape(&d, &counts).unwrap().expect("a table");
        assert_eq!((shape.rate, shape.names.as_slice()), (Some(0.4), ["channels masked".to_string()].as_slice()));
    }

    #[test]
    fn channels_masked_by_hand_are_in_the_order_they_were_typed() {
        // `-zapchan 5,5`, `-zapints 3,1`, and channel 2 rejected by rfifind.
        let mut b: Vec<u8> = [10.0, 4.0, 55267.4, 2.5, 1100.0, 1.5f64].iter().flat_map(|v| v.to_le_bytes()).collect();
        for v in [6, 4, 2400, 3, 5, 5, 2, 2, 3, 1, 0, 0, 0, 0] {
            b.extend(i32::to_le_bytes(v));
        }
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a_rfifind.mask"), Some("prestomask"));
        let (d, mut ev) = open(&b, mask());
        let zap = at(&mut ev, &d, "zap_chans");
        let listed: Vec<Option<i128>> = (0..3).map(|i| ev.node(&d, &[zap.as_slice(), &[i]].concat()).unwrap().value.as_int()).collect();
        assert_eq!(listed, [Some(5), Some(5), Some(2)]);
    }

    #[test]
    fn a_mask_that_does_not_add_up_is_not_believed() {
        let named = |b: &[u8]| is_named_mask(b, b.len() as u64);
        assert!(named(&mask_file(&[1, 2, 6, 0], &[3, 3, 5])));
        // A channel too few, more channels than there are, a negative count,
        // and nothing but zeros.
        assert!(!named(&mask_file(&[1, 2, 6, 0], &[3, 3])));
        assert!(!named(&mask_file(&[1, 7, 6, 0], &[3, 3, 5])));
        assert!(!named(&mask_file(&[1, -2, 6, 0], &[3, 3, 5])));
        assert!(!named(&[0; 256]));
        let mut b = mask_file(&[1, 2, 6, 0], &[3, 3, 5]);
        // The one masked channel is number 6 of 6, counted from 0.
        b[64..68].copy_from_slice(&6i32.to_le_bytes());
        assert!(!named(&b));
        b[60..64].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(!named(&b));
        // The lists stop at the end of the file, whatever the count says.
        let (d, mut ev) = open(&b, mask());
        let zap = at(&mut ev, &d, "zap_chans");
        assert_eq!(ev.node(&d, &zap).unwrap().child_count, (b.len() as u64 - 64) / 4);
        assert!(!is_named_mask(&b[..40], 40));
    }

    #[test]
    fn a_mask_longer_than_the_window_is_judged_by_the_part_in_it() {
        let numint = 20_000;
        let mut b = mask_file(&[], &[]);
        b[52..56].copy_from_slice(&i32::to_le_bytes(numint));
        b.extend((0..numint).flat_map(|_| 1i32.to_le_bytes()));
        b.extend((0..numint).flat_map(|_| 3i32.to_le_bytes()));
        let len = b.len() as u64;
        assert!(is_named_mask(&b, len));
        let head = &b[..crate::formats::SNIFF_WINDOW];
        assert!(is_named_mask(head, len));
        // Too short for even the counts.
        assert!(!is_named_mask(head, 60_000));
    }

    fn stats_file(numchan: i32, numint: i32) -> Vec<u8> {
        let mut out: Vec<u8> = [numchan, numint, 2400, 5, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        out.extend((0..numchan * numint * 3).flat_map(|i| (i as f32).to_le_bytes()));
        out
    }

    #[test]
    fn statistics_are_three_tables_of_channels() {
        let b = stats_file(3, 4);
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a_rfifind.stats"), Some("prestostats"));
        let (d, mut ev) = open(&b, stats());
        for (name, first) in [("datapow", 0.0), ("dataavg", 12.0), ("datastd", 24.0)] {
            let run = at(&mut ev, &d, name);
            assert_eq!(ev.node(&d, &run).unwrap().child_count, 12);
            assert_eq!(ev.node(&d, &[run.clone(), vec![0]].concat()).unwrap().value, Value::Float(first));
            let shape = ev.table_shape(&d, &run).unwrap().expect("a table");
            assert_eq!((shape.columns, shape.row_word.as_deref()), (Some(3), Some("interval")));
        }
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, b.len() as u64 * 8);
    }

    #[test]
    fn statistics_of_16_channels_are_not_a_playstation_image() {
        let b = stats_file(16, 2);
        assert_eq!(b[..4], [0x10, 0, 0, 0]);
        assert_eq!(crate::formats::sniff(&b, b.len() as u64), Some("prestostats"));
        // One value short, and it is no longer what the header says.
        assert_ne!(crate::formats::sniff(&b[..b.len() - 4], b.len() as u64 - 4), Some("prestostats"));
    }

    #[test]
    fn statistics_cut_short_are_read_to_the_end_and_not_recognised() {
        let b = stats_file(3, 4);
        let cut = &b[..20 + 4 * 14 + 2];
        assert!(!is_stats(cut, cut.len() as u64));
        let (d, mut ev) = open(cut, stats());
        let counts = ["datapow", "dataavg", "datastd"].map(|name| {
            let run = at(&mut ev, &d, name);
            ev.node(&d, &run).unwrap().child_count
        });
        assert_eq!(counts, [12, 2, 0]);
        // Counts whose product is past 32 bits, and a negative one.
        assert!(!is_stats(&stats_file(3, 4), 20 + 12 * 13));
        let mut huge = b.clone();
        huge[..8].fill(0x7f);
        assert!(!is_stats(&huge, b.len() as u64));
        huge[..4].fill(0xff);
        assert!(!is_stats(&huge, b.len() as u64));
    }
}
