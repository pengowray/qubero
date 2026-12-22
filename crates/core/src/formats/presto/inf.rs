//! PRESTO `.inf` files: the text beside a `.dat` or `.fft` file that says what
//! it is. A line for each fact, with its label, an equals sign and its value,
//! and then notes to the end of the file.
//!
//! Read from `readinf` and `writeinf` in PRESTO's `src/ioinf.c`. The reader
//! goes by the order of the lines and never looks at a label, so labels have
//! changed over the years: `(1 yes, 0 no)` was `(1=yes, 0=no)`. It takes the
//! value from after character 40 of the line, counted from 0, when that is an
//! equals sign, and from after the last equals sign in the line when it is
//! not. A line is divided the same way here.
//!
//! The numbers stay text, as the file has them. A date is an MJD with fifteen
//! decimal places, which is more than a double holds.

use crate::template::{Encoding, Endian::Little, Expr as E, StrLen, Template, Ty as T, Until};

/// What every `.inf` file opens with: the label of its first line.
pub const LABEL: &[u8] = b" Data file name without suffix ";

/// The front of the line the notes start after.
const NOTES: &[u8] = b" Any additional notes";

/// The first four letters of the label of an on/off line, as a number.
const ON_OFF: i128 = u32::from_le_bytes(*b" On/") as i128;

const BLANK: &[u8] = b" \t";

/// The bytes before the equals sign that ends a line's label, by the rule in
/// `read_inf_line_valstr`. The whole line when there is none.
fn to_equals() -> E {
    let usual = E::cond(E::Remaining.greater_than(E::lit(40)), E::peek_at(E::lit(40 * 8), 8, Little), E::lit(0));
    E::cond(usual.equal_to(E::lit(i128::from(b'='))), E::lit(40), E::to_last_bytes(b"="))
}

/// Everything before the equals sign, in two fields: the label, and the spaces
/// that pad it. The label ends at its last closing bracket, or at the first
/// two spaces when it has none.
fn label() -> T {
    let bracket = E::to_last_bytes(b")");
    let length = E::cond(bracket.clone().less_than(E::Remaining), bracket.add(E::lit(1)), E::to_bytes(b"  "));
    let pieces = vec![
        ("indent", T::bytes(E::run(BLANK))),
        ("text", T::text(StrLen::Fixed(length), Encoding::Utf8)),
        ("padding", T::bytes(E::Remaining)),
    ];
    T::sized(to_equals(), T::structure_named("Label", "", "text", pieces).machinery(&["indent", "padding"]))
}

/// A label and its value.
fn labelled() -> T {
    T::structure_named(
        "Line",
        "label.text",
        "value",
        vec![
            ("label", label()),
            ("equals", T::bytes(E::lit(1))),
            ("gap", T::bytes(E::run(BLANK))),
            ("value", T::text(StrLen::Fixed(E::run_except(b"\r\n")), Encoding::Utf8)),
            ("newline", T::bytes(E::Remaining)),
        ],
    )
    .machinery(&["equals", "gap", "newline"])
    .counted_as("line")
}

/// One stretch of samples that has data, for a time series with breaks in it:
/// ` On/Off bin pair #  1                   =  0          , 131071`.
fn on_off() -> T {
    let number = |skip: &[u8], ends: &[u8]| T::decimal(StrLen::token(skip, ends));
    T::structure(
        "Line",
        vec![
            ("label", T::text(StrLen::Fixed(E::to_bytes(b"#").add(E::lit(1)).at_most(E::Remaining)), Encoding::Utf8)),
            ("number", number(BLANK, BLANK)),
            ("padding", T::bytes(E::run(b" \t="))),
            ("first", number(BLANK, b" ,")),
            ("last", number(b" ,", b" \r\n")),
            ("newline", T::bytes(E::Remaining)),
        ],
    )
    .field_doc("first", "First sample of this stretch of data.")
    .field_doc("last", "Last sample of this stretch of data.")
    .machinery(&["label", "padding", "newline"])
    .counted_as("line")
}

/// A line with no equals sign, or an empty one.
fn other() -> T {
    T::structure_named("Line", "", "text", vec![("text", T::text(StrLen::Fixed(E::Remaining), Encoding::Utf8))]).counted_as("line")
}

fn line() -> T {
    let front = E::cond(E::Remaining.greater_than(E::lit(4)), E::peek(32, Little), E::lit(0));
    let kind = T::switch(to_equals().less_than(E::Remaining), vec![(1, T::switch(front, vec![(ON_OFF, on_off())], labelled()))], other());
    T::sized(E::to_bytes(b"\n").add(E::lit(1)).at_most(E::Remaining), kind)
}

pub fn inf() -> Template {
    let to_newline = E::to_bytes(b"\n").add(E::lit(1)).at_most(E::Remaining);
    Template::new(
        "prestoinf",
        T::structure(
            "Observation details",
            vec![
                ("lines", T::sized(E::to_bytes(NOTES), T::repeat(line(), Until::End))),
                ("notes_label", T::text(StrLen::Fixed(to_newline), Encoding::Utf8)),
                ("notes", T::text(StrLen::Fixed(E::Remaining), Encoding::Utf8)),
            ],
        )
        .machinery(&["notes_label"]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::source::MemSource;

    const SERIES: &str = " Data file name without suffix          =  fold_DM12.5
 Telescope used                         =  GBT
 J2000 Declination     (dd:mm:ss.ssss)  =  -24:46:45.0000
 Epoch of observation (MJD)             =  55267.436250000000001
 Barycentered?           (1=yes, 0=no)  =  0
 Number of bins in the time series      =  471040     
 Any breaks in the data? (1 yes, 0 no)  =  1
 On/Off bin pair #  1                   =  0          , 235519
 On/Off bin pair #  2                   =  235520     , 471039
 Beam diameter=13=905
 Any additional notes:
    Project ID = AGBT10A.
    2 polns were summed.

";

    fn open(text: &str) -> (Document<MemSource>, Evaluator) {
        (Document::new(MemSource(text.as_bytes().to_vec())), Evaluator::new(inf()))
    }

    fn text(ev: &mut Evaluator, d: &Document<MemSource>, at: &[usize], names: &[&str]) -> String {
        let at = names.iter().fold(at.to_vec(), |at, name| ev.child_named(d, &at, name).unwrap().unwrap_or_else(|| panic!("no {name}")));
        match ev.node(d, &at).unwrap().value {
            Value::Str(s) => s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_line_is_a_label_and_a_value() {
        assert_eq!(crate::formats::sniff(SERIES.as_bytes(), SERIES.len() as u64), Some("prestoinf"));
        let (d, mut ev) = open(SERIES);
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 10);
        let mut line = |i: usize| (text(&mut ev, &d, &[0, i], &["label", "text"]), text(&mut ev, &d, &[0, i], &["value"]));
        assert_eq!(line(0), ("Data file name without suffix".into(), "fold_DM12.5".into()));
        // Spaces inside a label, and an equals sign inside one.
        assert_eq!(line(2), ("J2000 Declination     (dd:mm:ss.ssss)".into(), "-24:46:45.0000".into()));
        assert_eq!(line(4), ("Barycentered?           (1=yes, 0=no)".into(), "0".into()));
        // A line with no equals sign at character 40 is divided at its last.
        assert_eq!(line(9), ("Beam diameter=13".into(), "905".into()));
        assert_eq!(text(&mut ev, &d, &[], &["notes"]), "    Project ID = AGBT10A.\n    2 polns were summed.\n\n");
        assert_eq!(ev.node(&d, &[]).unwrap().size_bits, SERIES.len() as u64 * 8);
    }

    #[test]
    fn a_stretch_of_data_is_two_numbers() {
        let (d, mut ev) = open(SERIES);
        let mut number = |i: usize, name: &str| {
            let at = ev.child_named(&d, &[0, i], name).unwrap().unwrap();
            ev.node(&d, &at).unwrap().value.as_int()
        };
        assert_eq!((number(7, "number"), number(7, "first"), number(7, "last")), (Some(1), Some(0), Some(235_519)));
        assert_eq!((number(8, "number"), number(8, "first"), number(8, "last")), (Some(2), Some(235_520), Some(471_039)));
    }

    #[test]
    fn a_file_cut_short_keeps_its_lines() {
        for cut in [31, 40, 41, 44, 60, 330, 360] {
            let (d, mut ev) = open(&SERIES[..cut]);
            let lines = ev.node(&d, &[0]).unwrap();
            assert_eq!(lines.size_bits, cut as u64 * 8, "cut at {cut}");
            for i in 0..lines.child_count as usize {
                let line = ev.node(&d, &[0, i]).unwrap();
                for f in 0..line.child_count as usize {
                    ev.node(&d, &[0, i, f]).unwrap_or_else(|e| panic!("cut at {cut}, line {i}, field {f}: {e:?}"));
                }
            }
            assert_eq!(text(&mut ev, &d, &[], &["notes"]), "");
        }
    }
}
