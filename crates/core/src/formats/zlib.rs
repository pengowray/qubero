//! A zlib stream, RFC 1950: two bytes of header, deflate, and a checksum of
//! what the deflate stream would produce.
//!
//! Nothing here announces itself. The two header bytes are a compression
//! method and a window size in one nibble each, a preset-dictionary bit, a
//! compression level, and five bits chosen so that the pair read as a
//! big-endian number is a multiple of 31. That last rule is the whole of the
//! evidence a file is one of these, which is why the sniffer asks about it
//! after every format with a signature has spoken.
//!
//! The deflate stream in the middle has no length on it. In a file that is one
//! zlib stream it is as long as the decoder finds it to be, the way a gzip
//! member's is, so the checksum is read from right after it and any bytes
//! after that are in a field of their own.
//!
//! A stream inside another format ([`part`]) is everything between the header
//! and the last four bytes. Finding where it ends would mean decoding every
//! one just to list the file around it: a PNG's image data, or each record of
//! a ROOT file. If the stream turns out to end earlier, the checksum is not
//! compared, and the reason is given (see `Evaluator::ends_before`).

use crate::codec::Codec;
use crate::template::{Check, Checksum, Covers, Named, Endian::Big, Expr as E, Part, Template, Ty as T};

/// The compression level the header names, which says how hard the encoder
/// tried rather than anything a decoder needs.
const LEVELS: &[(i128, &str)] = &[(0, "fastest"), (1, "fast"), (2, "default"), (3, "best compression")];

pub fn zlib() -> Template {
    let root = T::structure("ZlibStream", fields(E::stream_len(Codec::Deflate).or(E::Remaining.sub(E::lit(4))), super::decoded_text(), true));
    let root = sealed(root).field_doc("after_stream", "Bytes in the file after the end of the zlib stream.");
    Template::new("zlib", root.field_holds("compressed", super::held_by_outer_name(super::ZLIB_SUFFIXES)))
}

/// The same stream, for a format that carries one inside itself. A ROOT record
/// compressed with `ZL` is a nine-byte block header and then exactly this.
///
/// `inner` is what the deflate stream turns out to hold, which is the caller's
/// business: a file of its own holds text, and a ROOT record holds an object.
pub fn part(inner: T) -> Part {
    Part::new(sealed(T::structure("ZlibStream", fields(E::Remaining.sub(E::lit(4)), inner, false))))
}

/// The fields of a stream whose deflate data is `stream` bytes long, with one
/// for the bytes after the checksum when `after` says there can be some.
fn fields(stream: E, inner: T, after: bool) -> Vec<(&'static str, T)> {
    let mut fields = vec![
        // The window the encoder used, as a power of two from 256
        // bytes up, and the method, which has only ever been deflate.
        ("cinfo", T::UInt { bits: 4, endian: Big }),
        ("cm", T::enumeration("ZlibMethod", T::UInt { bits: 4, endian: Big }, &[(8, "deflate")])),
        ("flevel", T::enumeration("ZlibLevel", T::UInt { bits: 2, endian: Big }, LEVELS)),
        ("fdict", T::UInt { bits: 1, endian: Big }),
        // The five bits that make the header a multiple of 31.
        ("fcheck", T::UInt { bits: 5, endian: Big }),
        // The Adler-32 of a dictionary the two ends agreed on
        // beforehand, written only when the bit above says there is
        // one. The dictionary itself is not in the file.
        ("dictid", T::present_if(E::field("fdict"), T::u32(Big))),
        // Deflate. The bytes stay the compressed run they are and
        // stay where they are; what comes out of them is read as
        // fields of its own. The two header bytes are not part of it,
        // which is why this is raw deflate and not zlib.
        ("compressed", T::decoded(stream, Codec::Deflate, inner)),
        // Adler-32 of the uncompressed data, big-endian, which is the
        // one thing in this format that is not little-endian.
        ("adler32", T::u32(Big)),
    ];
    if after {
        fields.push(("after_stream", T::when(E::lit(0).less_than(E::Remaining), T::bytes(E::Remaining))));
    }
    fields
}

/// The stream's checksum: what came out of the stream, not the stream. A zlib
/// decoder checks this on its way past and refuses the run if it is wrong, so a
/// stream that opened at all has already passed; what this adds is saying so,
/// and saying it of a run the decoder never looked at.
fn sealed(stream: T) -> T {
    stream.field_check(
        "adler32",
        Check::of(Checksum::Adler32, Covers::Unpacked { name: Named::here("compressed"), len: None }),
    )
}

/// Whether these bytes open a zlib stream. Method 8, a window no larger than
/// the format allows, and the header's own check: the two bytes as a
/// big-endian number are a multiple of 31.
pub fn is_zlib(head: &[u8]) -> bool {
    let (Some(&cmf), Some(&flg)) = (head.first(), head.get(1)) else { return false };
    // A stream with a preset dictionary needs the dictionary to be read at
    // all, and a file holding one on its own is not a thing anybody writes.
    cmf & 0x0f == 8 && cmf >> 4 <= 7 && flg & 0x20 == 0 && (cmf as u16 * 256 + flg as u16) % 31 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        document::Document,
        eval::{Evaluator, Value},
        source::MemSource,
    };

    fn stream(body: &[u8]) -> Vec<u8> {
        let mut v = vec![0x78, 0x9c];
        v.extend_from_slice(body);
        v.extend_from_slice(&1u32.to_be_bytes());
        v
    }

    #[test]
    fn the_header_is_two_bytes_and_the_body_runs_to_the_checksum() {
        let d = Document::new(MemSource(stream(&[0x03, 0x00])));
        let mut e = Evaluator::new(zlib());
        assert_eq!(e.node(&d, &[0]).unwrap().value.as_int(), Some(7));
        assert_eq!(e.node(&d, &[1]).unwrap().value, Value::Enum { raw: 8, name: Some("deflate".into()), hex: false });
        assert_eq!(e.node(&d, &[5]).unwrap().size_bits, 0);
        assert_eq!(e.node(&d, &[6]).unwrap().offset_bits, 2 * 8);
        assert_eq!(e.node(&d, &[6]).unwrap().size_bits, 2 * 8);
        // The compressed run keeps its own length whatever it holds.
        assert_eq!(e.node(&d, &[6]).unwrap().space, 0);
        assert_eq!(e.node(&d, &[7]).unwrap().value.as_int(), Some(1));
    }

    /// A file that is one zlib stream reads as the text inside it. This is
    /// the whole of what someone opening `notes.txt.z` wants.
    #[test]
    fn the_text_inside_the_stream_is_what_the_stream_reads_as() {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(b"hello", 6);
        let d = Document::new(MemSource(packed.clone()));
        let mut e = Evaluator::new(zlib());
        // The compressed run is still the run it is, in the file, at its own
        // length: the deflate bytes between the header and the checksum.
        let run = e.node(&d, &[6]).unwrap();
        assert_eq!(run.offset_bits, 2 * 8);
        assert_eq!(run.size_bits, (packed.len() as u64 - 6) * 8);
        assert_eq!(run.space, 0);
        assert_eq!(run.child_count, 2);
        assert_eq!(run.refused, None);
        // And what came out of it counts from its own start.
        let text = e.node(&d, &[6, 0, 0]).unwrap();
        assert_eq!(text.value, Value::Str("hello".into()));
        assert_eq!((text.offset_bits, text.size_bits, text.space), (0, 5 * 8, 1));
        assert!(!text.editable);
    }

    #[test]
    fn the_check_bits_are_what_recognises_one() {
        assert!(is_zlib(&[0x78, 0x9c]));
        assert!(is_zlib(&[0x78, 0x01]));
        assert!(is_zlib(&[0x78, 0xda]));
        // The right method, the wrong five bits.
        assert!(!is_zlib(&[0x78, 0x9d]));
        // Not deflate.
        assert!(!is_zlib(&[0x79, 0x9c]));
    }

    /// Bytes after the stream are in a field of their own, and the checksum is
    /// the 4 bytes right after the deflate data.
    #[test]
    fn bytes_after_the_stream_are_not_its_checksum() {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(b"hello", 6);
        for extra in [0usize, 1, 4, 9] {
            let d = Document::new(MemSource([&packed[..], &vec![0xaa; extra]].concat()));
            let mut e = Evaluator::new(zlib());
            let sum = e.node(&d, &[7]).unwrap();
            assert_eq!((sum.offset_bits / 8, sum.size_bits / 8), (packed.len() as u64 - 4, 4));
            let verdict = e.run_check(&d, &[7]).unwrap().expect("a check");
            assert!(verdict.ok, "{extra} bytes after the stream");
            assert!(e.node(&d, &[7]).unwrap().problem.is_none());
            let after = e.node(&d, &[8]).unwrap();
            assert_eq!((after.name.as_str(), after.size_bits / 8), ("after_stream", extra as u64));
        }
        // A checksum that is wrong is still marked, with bytes after it or not.
        for extra in [0usize, 4] {
            let mut bytes = packed.clone();
            *bytes.last_mut().unwrap() ^= 1;
            bytes.resize(packed.len() + extra, 0);
            let d = Document::new(MemSource(bytes));
            let mut e = Evaluator::new(zlib());
            assert!(!e.run_check(&d, &[7]).unwrap().expect("a check").ok);
            assert!(e.node(&d, &[7]).unwrap().problem.is_some());
        }
    }

    /// A file cut off in or before its checksum still reads as its text.
    #[test]
    fn a_stream_cut_off_before_its_checksum_still_opens() {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(b"hello", 6);
        for cut in [1, 4] {
            let d = Document::new(MemSource(packed[..packed.len() - cut].to_vec()));
            let mut e = Evaluator::new(zlib());
            assert_eq!(e.node(&d, &[6, 0, 0]).unwrap().value, Value::Str("hello".into()), "{cut} bytes short");
            assert!(!matches!(e.run_check(&d, &[7]), Ok(Some(_))));
        }
    }
}
