//! The file formats of PRESTO, the pulsar search and analysis programs by
//! Scott Ransom (<https://github.com/scottransom/presto>). The GBNCC and LOTAAS
//! surveys publish their results in these files.
//!
//! No document describes them. PRESTO's C source is the definition, and each
//! module below names the functions it was read from.
//!
//! - [`pfd`]: `.pfd`, the profiles `prepfold` folds a candidate into.
//! - [`rfifind`]: `.mask` and `.stats`, the interference that `rfifind` found
//!   and the statistics it found it with.
//! - [`inf`]: `.inf`, the text file that describes the `.dat` or `.fft` file
//!   of the same name.
//! - [`series`]: `.dat` and `.fft`, a time series and its Fourier transform.
//!
//! Not read: `.cand`, the candidate list `accelsearch` writes. It is an array
//! of the C structure `fourierprops`, written with `fwrite`, and the structure
//! has a different size on different machines: 88 bytes where a `double` is
//! aligned to 8 bytes, as on 64-bit Linux and macOS, and 80 bytes where it is
//! aligned to 4, as on 32-bit x86. The file has no header to say which, other
//! PRESTO programs write other structures under the same extension, and no
//! public file was found to test a reading against.

pub mod inf;
pub mod pfd;
pub mod rfifind;
pub mod series;

use crate::template::{Expr as E, TableFact, TableShape, Time, Ty as T};

/// A Modified Julian Date: days of 86,400 seconds from midnight at the start
/// of 1858-11-17, which is 40,587 days before 1970-01-01. PRESTO writes 0 for
/// a date it does not have.
fn mjd() -> Time {
    Time::counted(-40_587 * 86_400, 86_400_000_000_000).unset_float(0.0)
}

/// A whole number of values, or as many as fit in what is left of a file cut
/// short.
fn as_many_as_fit(count: E, bytes_each: i128) -> E {
    count.at_least(E::lit(0)).at_most(E::Remaining.div(E::lit(bytes_each)))
}

/// A list of single numbers, one to a row, with the column's name and unit.
fn column(name: &str, unit: &str, row_word: &str, facts: Vec<TableFact>) -> TableShape {
    TableShape {
        columns: Some(E::lit(1)),
        names: vec![name.into()],
        units: vec![unit.into()],
        row_word: Some(row_word.into()),
        facts,
        ..Default::default()
    }
}

/// A run of `count` numbers of the type `elem`, or as many as the file has.
fn run(elem: T, bytes_each: i128, count: E) -> T {
    T::array(elem, as_many_as_fit(count, bytes_each))
}
