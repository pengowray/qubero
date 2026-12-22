//! PRESTO time series (`.dat`) and their Fourier transforms (`.fft`). Neither
//! has a header: a `.dat` file is 32-bit floats and nothing else, and what
//! they are, when they were taken and how far apart they are is in the text
//! file with the same name and the extension `.inf`.
//!
//! Read from `src/realfft.c`, `src/fastffts.c` and `src/readfile.c` in PRESTO,
//! which choose the layout by the file's extension. A `.fft` file is the first
//! half of the transform of `N` real samples, `N / 2` complex numbers. The
//! first of them is two real numbers: the value at zero frequency, and the
//! value at the Nyquist frequency where its imaginary part would be.
//!
//! PRESTO writes both in the byte order of the machine it runs on and never
//! swaps them, so only little-endian files are read here.

use super::run;
use crate::template::{Endian::Little, Expr as E, TableShape, Template, Ty as T};

pub fn dat() -> Template {
    let table = TableShape {
        columns: Some(E::lit(1)),
        names: vec!["value".into()],
        units: vec!["".into()],
        row_word: Some("sample".into()),
        ..Default::default()
    };
    Template::new(
        "prestodat",
        T::structure("Time series", vec![("samples", run(T::F32(Little), 4, E::Remaining)), ("part_sample", T::bytes(E::Remaining))])
            .field_doc("samples", "For a time series from PRESTO, the .inf file with the same name gives the sampling interval and the start time.")
            .field_doc("part_sample", "An incomplete sample at the end of the file.")
            .field_table("samples", table)
            .payload(&["samples"]),
    )
}

/// One bin of a transform. The first holds two real numbers.
fn bin() -> T {
    let f = || T::F32(Little);
    let first = T::structure("Bin", vec![("dc", f()), ("nyquist", f())])
        .field_doc("dc", "The value at zero frequency: the sum of the samples, before any normalisation.")
        .field_doc("nyquist", "The value at the Nyquist frequency.")
        .counted_as("bin");
    let other = T::structure("Bin", vec![("real", f()), ("imaginary", f())]).counted_as("bin");
    T::sized(E::lit(8), T::switch(E::idx(), vec![(0, first)], other))
}

pub fn fft() -> Template {
    let table = TableShape { names: vec!["real".into(), "imaginary".into()], row_word: Some("bin".into()), ..Default::default() };
    Template::new(
        "prestofft",
        T::structure("Fourier transform", vec![("bins", run(bin(), 8, E::Remaining)), ("part_bin", T::bytes(E::Remaining))])
            .field_doc("bins", "Bin k is the frequency k / T, where T is the length of the time series in seconds. Bin 0 has the zero and Nyquist frequencies.")
            .field_doc("part_bin", "An incomplete bin at the end of the file.")
            .field_table("bins", table)
            .payload(&["bins"]),
    )
}

/// How many values there have to be before they are believed. Four random
/// bytes pass the test below about half the time.
const FEWEST: usize = 64;

/// Whether the front of a file can be 32-bit floats that were measured or
/// worked out: every value is zero or has a size from 1e-20 to 1e20, and some
/// are not zero. That range leaves out small integers, which read as floats
/// below 1e-38, letters, which read as 1e22 and more, and most of what packed
/// data comes to. Two kinds of file could still pass and are asked about by
/// themselves: text that is all digits, and doubles that were 32-bit floats or
/// small whole numbers before, whose lowest 29 bits are zero.
fn is_floats(head: &[u8]) -> bool {
    let value = |b: &[u8]| f32::from_le_bytes(b.try_into().expect("four bytes"));
    let values = || head.chunks_exact(4).map(value);
    let in_range = values().all(|v| v == 0.0 || (1e-20..=1e20).contains(&v.abs()));
    let text = head.iter().all(|b| matches!(b, b'\t' | b'\r' | b'\n' | 0x20..=0x7e));
    let doubles = values().step_by(2).all(|v| v.to_bits() & 0x1fff_ffff == 0);
    head.len() / 4 >= FEWEST && in_range && !text && !doubles
}

/// Whether a file named `.dat` is a time series. A great many other formats
/// use the extension, so the test is on every value in the window.
pub fn is_named_dat(head: &[u8], len: u64) -> bool {
    len % 4 == 0 && is_floats(head)
}

/// Whether a file named `.fft` is a transform.
pub fn is_named_fft(head: &[u8], len: u64) -> bool {
    len % 8 == 0 && is_floats(head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::source::MemSource;

    fn floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
        values.flat_map(f32::to_le_bytes).collect()
    }

    /// A made-up series: 2,000 samples about a level of 45.
    fn series() -> Vec<u8> {
        floats((0..2000).map(|i| 45.0 + ((i * 7919) % 101) as f32 * 0.1))
    }

    fn dat_like(b: &[u8]) -> bool {
        is_named_dat(b, b.len() as u64)
    }

    #[test]
    fn a_time_series_is_its_samples_and_a_part_of_one() {
        let mut b = series();
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a.dat"), Some("prestodat"));
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a.bin"), None);
        b.extend([1, 2, 3]);
        assert!(!dat_like(&b));
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(dat());
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 2000);
        assert_eq!(ev.node(&d, &[0, 0]).unwrap().value, Value::Float(45.0));
        assert_eq!(ev.node(&d, &[1]).unwrap().size_bits, 24);
    }

    #[test]
    fn a_transform_opens_with_the_zero_and_nyquist_frequencies() {
        let b = floats([90_000.0, -3.5, 1.5, 2.5, -4.0, 8.0].into_iter().chain((0..200).map(|i| i as f32 + 0.5)));
        assert_eq!(crate::formats::sniff_named(&b, b.len() as u64, "a.fft"), Some("prestofft"));
        let d = Document::new(MemSource(b));
        let mut ev = Evaluator::new(fft());
        assert_eq!(ev.node(&d, &[0]).unwrap().child_count, 103);
        let names = |ev: &mut Evaluator, i: usize| ev.field_names(&d, &[0, i]).unwrap().unwrap();
        assert_eq!((names(&mut ev, 0), names(&mut ev, 1)), (vec!["dc".into(), "nyquist".into()], vec!["real".into(), "imaginary".into()]));
        assert_eq!(ev.node(&d, &[0, 2, 1]).unwrap().value, Value::Float(8.0));
        let shape = ev.table_shape(&d, &[0]).unwrap().expect("a table");
        assert_eq!((shape.names, shape.row_word.as_deref()), (vec!["real".to_string(), "imaginary".to_string()], Some("bin")));
    }

    #[test]
    fn other_contents_of_a_dat_file_do_not_pass() {
        assert!(dat_like(&series()));
        // Zeros at the front of a series are samples like any other.
        assert!(dat_like(&[vec![0; 4000], series()].concat()));
        let no = |what: &str, b: Vec<u8>| assert!(!dat_like(&b[..b.len() / 8 * 8]), "{what}");
        no("zeros", vec![0; 8192]);
        no("too few", series()[..240].to_vec());
        no("digits", b"0123456789 1.50 ".repeat(100));
        no("letters", b"the quick brown fox ".repeat(100));
        no("16-bit text", "0123 456 ".repeat(100).encode_utf16().flat_map(u16::to_le_bytes).collect());
        no("small integers", (1..2000i32).flat_map(i32::to_le_bytes).collect());
        no("16-bit samples", (0..4000).flat_map(|i| (((i * 7919) % 2001) as i16 - 1000).to_le_bytes()).collect());
        no("whole numbers as doubles", (1..2000).flat_map(|i| f64::from(i).to_le_bytes()).collect());
        no("32-bit floats as doubles", (1..2000).flat_map(|i| f64::from(i as f32 * 0.37 - 350.0).to_le_bytes()).collect());
        no("doubles", (1..2000).flat_map(|i| (f64::from(i) * 0.1).to_le_bytes()).collect());
        no("a NaN", floats((0..2000).map(|i| if i == 900 { f32::NAN } else { 1.0 + i as f32 })));
        no("big-endian floats", (0..2000).flat_map(|i| (45.0 + i as f32 * 0.1).to_be_bytes()).collect());
    }
}
