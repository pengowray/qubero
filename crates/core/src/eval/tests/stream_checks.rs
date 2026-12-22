// Checksums whose field, or whose covered bytes, are in a stream: unpacked
// from one run, or joined from several. The check in the file itself is tested
// in `eval/check.rs`.

use super::*;
use crate::checksum::crc32;
use crate::codec::Codec;
use crate::eval::{BytesOf, Tab};
use crate::template::{Check, Checksum, Covers, Named};
use std::sync::Arc;

/// A record in a stream: a CRC-32 and the eight bytes after it.
fn sealed() -> T {
    T::structure("Sealed", vec![("crc", T::u32(Big)), ("body", T::bytes(E::lit(8)))])
        .field_check("crc", Check::of(Checksum::Crc32, Covers::Run { at: E::lit(4), len: E::lit(8) }))
}

const BODY: &[u8; 8] = b"contents";

fn sealed_bytes(good: bool) -> Vec<u8> {
    let sum = if good { crc32(BODY) } else { crc32(BODY) ^ 1 };
    [&sum.to_be_bytes()[..], BODY].concat()
}

fn mismatch() -> String {
    format!("Mismatch: computed {:#010x}", crc32(BODY))
}

fn mark(ev: &mut Evaluator, d: &Document<impl Source>, path: &[usize]) -> Option<String> {
    ev.node(d, path).unwrap().problem.map(|p| p.text)
}

/// Three pages of a byte and four bytes of data, and the stream their data
/// makes, as the second field.
fn paged() -> Template {
    let page = T::structure("Page", vec![("number", T::u8()), ("data", T::bytes(E::lit(4)))]);
    let data = vec![Step::field("pages"), Step::each(), Step::field("data")];
    Template::new("paged", T::structure("File", vec![("pages", T::array(page, E::lit(3))), ("joined", T::stitched(data, None, None, sealed()))]))
}

fn pages(stream: &[u8]) -> Vec<u8> {
    stream.chunks(4).enumerate().flat_map(|(i, c)| [&[i as u8][..], c].concat()).collect()
}

/// The checksum in the stream joined from the pages.
const JOINED_CRC: &[usize] = &[1, 0, 0];

#[test]
fn a_wrong_checksum_in_a_joined_stream_is_marked() {
    for good in [true, false] {
        let d = doc(&pages(&sealed_bytes(good)));
        let mut ev = Evaluator::new(paged());
        // The sum covers the second and third parts, and the checksum is read
        // first.
        assert_eq!(mark(&mut ev, &d, JOINED_CRC), (!good).then(mismatch));
        let info = ev.check_of(&d, JOINED_CRC).unwrap().expect("a check");
        assert_eq!((info.over, info.space), (Some((4, 8)), ev.node(&d, JOINED_CRC).unwrap().space));
        assert_ne!(info.space, 0);
        assert_eq!(ev.run_check(&d, JOINED_CRC).unwrap().expect("a verdict").ok, good);
        assert_eq!(ev.node(&d, &[]).unwrap().problems_within, (u32::from(!good), 0));
    }
}

/// The verdict is dropped by an edit to the bytes it was about, made in the
/// file, and by one to the checksum, made in the stream.
#[test]
fn an_edit_on_either_side_drops_a_verdict_in_a_stream() {
    let mut d = doc(&pages(&sealed_bytes(true)));
    let mut ev = Evaluator::new(paged());
    assert_eq!(mark(&mut ev, &d, JOINED_CRC), None);
    let last = d.len_bytes() - 1;
    for (byte, marked) in [(b'S', true), (b's', false)] {
        d.overwrite_bytes(last, &[byte]);
        ev.invalidate_from(last * 8);
        assert_eq!(mark(&mut ev, &d, JOINED_CRC).is_some(), marked);
        assert_eq!(ev.run_check(&d, JOINED_CRC).unwrap().expect("a verdict").ok, !marked);
    }
    // The checksum is the first page's data, a byte into the file.
    let sum = crc32(BODY);
    for (stored, marked) in [(sum ^ 1, true), (sum, false)] {
        d.overwrite_bytes(1, &stored.to_be_bytes());
        ev.invalidate_from(8);
        assert_eq!(mark(&mut ev, &d, JOINED_CRC).is_some(), marked);
    }
    // The same while the stream is open as a tab. The edit closes the tab's
    // stream, and the tab opens it again.
    let id = ev.open_space(&d, 0, &[1]).unwrap().expect("opens");
    assert!(ev.tab_node(&d, id, &[0]).unwrap().problem.is_none());
    d.overwrite_bytes(last, b"S");
    ev.invalidate_from(last * 8);
    let id = ev.open_space(&d, 0, &[1]).unwrap().expect("opens");
    assert_eq!(ev.tab_node(&d, id, &[0]).unwrap().problem.map(|p| p.text.starts_with("Mismatch")), Some(true));
}

/// Parts packed with deflate are unpacked by a reader looking at them and not
/// by the check, so a checksum is marked once its bytes have been looked at.
#[test]
fn a_check_unpacks_no_part_of_a_joined_stream() {
    let packed = |b: &[u8]| miniz_oxide::deflate::compress_to_vec(b, 6);
    let stream = sealed_bytes(false);
    let (first, second) = (packed(&stream[..4]), packed(&stream[4..]));
    let bytes = [&[first.len() as u8, 4][..], &first, &[second.len() as u8, 8], &second].concat();
    let page = T::structure("Page", vec![("len", T::u8()), ("unpacked_len", T::u8()), ("data", T::decoded(E::field("len"), Codec::Deflate, T::bytes(E::Remaining)))]);
    let data = vec![Step::field("pages"), Step::each(), Step::field("data")];
    let t = || Template::new("packed", T::structure("File", vec![("pages", T::array(page.clone(), E::lit(2))), ("joined", T::stitched(data.clone(), Some(E::field("unpacked_len")), None, sealed()))]));
    let d = doc(&bytes);
    let mut ev = Evaluator::new(t());
    // The checksum is in the first part, so reading it unpacks that one.
    ev.field_bytes(&d, JOINED_CRC, 4).unwrap();
    let before = ev.spaces.decodes.get();
    assert_eq!(mark(&mut ev, &d, JOINED_CRC), None);
    assert_eq!(ev.spaces.decodes.get(), before, "the check unpacked a part");
    ev.field_bytes(&d, &[1, 0, 1], 8).unwrap();
    assert_eq!(mark(&mut ev, &d, JOINED_CRC), Some(mismatch()));
    // Asked for, it unpacks what it needs.
    let mut ev = Evaluator::new(t());
    assert!(!ev.run_check(&d, JOINED_CRC).unwrap().expect("a verdict").ok);
}

/// A record with a checksum in the middle of a file too large to hold whole.
/// Its sum is taken when the part of the stream it covers is decoded.
#[test]
fn a_check_in_an_indexed_stream_decodes_no_span_unasked() {
    let limits = crate::codec::lazy::Limits { whole: 64 << 10, spacing: 16 << 10, checkpoints: 32, span_cache: 1 << 20, ..Default::default() };
    let filler: Vec<u8> = (0..20_000).flat_map(|i| format!("line {i} of a long stream\n").into_bytes()).collect();
    // The checksum covers the next 40,000 bytes, more than one span of them.
    let mut content = (crc32(&filler[..40_000]) ^ 1).to_be_bytes().to_vec();
    content.extend_from_slice(&filler);
    let d = doc(&miniz_oxide::deflate::compress_to_vec(&content, 6));
    let inner = T::structure("Long", vec![("crc", T::u32(Big)), ("body", T::bytes(E::Remaining))])
        .field_check("crc", Check::of(Checksum::Crc32, Covers::Run { at: E::lit(4), len: E::lit(40_000) }));
    let mut ev = Evaluator::new(Template::new("long", T::structure("File", vec![("z", T::decoded(E::Remaining, Codec::Deflate, inner))])));
    ev.spaces.set_lazy_limits(limits);
    let crc = [0, 0, 0];
    assert_eq!(mark(&mut ev, &d, &crc), None);
    let space = ev.node(&d, &crc).unwrap().space;
    let index = ev.spaces.lazy(space).expect("read through an index").clone();
    assert!(index.holds(0, 4) && !index.holds(4, 40_000));
    // Reading the covered bytes, as scrolling to them does, makes the check
    // happen, and it decodes nothing more.
    let mut read = vec![0; 40_000];
    index.read(4, &mut read).unwrap();
    assert!(index.holds(4, 40_000));
    assert!(mark(&mut ev, &d, &crc).is_some_and(|m| m.starts_with("Mismatch")));
    assert!(!ev.run_check(&d, &crc).unwrap().expect("a verdict").ok);
}

/// A sum over what a run unpacks to, with the checksum in the file. It is
/// taken unasked once something else has unpacked the run, and never past
/// the limit.
#[test]
fn a_checksum_of_an_unpacked_run_is_taken_once_the_run_is_open() {
    for (len, marked) in [(200, true), (super::super::check::EAGER_CHECK_BYTES as usize + 1, false)] {
        let mut bytes = miniz_oxide::deflate::compress_to_vec_zlib(&vec![b'a'; len], 6);
        *bytes.last_mut().unwrap() ^= 1;
        let d = doc(&bytes);
        let mut ev = Evaluator::new(crate::formats::builtin("zlib").unwrap());
        assert_eq!(mark(&mut ev, &d, &[7]), None);
        assert_eq!(ev.spaces.get(&[6]), None, "the check opened the stream");
        ev.node(&d, &[6, 0]).unwrap();
        assert_eq!(mark(&mut ev, &d, &[7]).is_some(), marked, "{len}");
        assert!(!ev.run_check(&d, &[7]).unwrap().expect("a verdict").ok);
    }
}

/// A checksum in a stream of data in the file. The offsets are in the space
/// of the data.
#[test]
fn a_checksum_in_a_stream_can_cover_bytes_of_the_file() {
    let inner = T::structure("Inner", vec![("crc", T::u32(Big))])
        .field_check("crc", Check::of(Checksum::Crc32, Covers::Field { name: Named::here("data") }));
    let t = Template::new("out", T::structure("File", vec![("z", T::decoded(E::Remaining.sub(E::lit(8)), Codec::Deflate, inner)), ("data", T::bytes(E::lit(8)))]));
    for good in [true, false] {
        let packed = miniz_oxide::deflate::compress_to_vec(&sealed_bytes(good)[..4], 6);
        let d = doc(&[&packed[..], BODY].concat());
        let mut ev = Evaluator::new(t.clone());
        assert_eq!(mark(&mut ev, &d, &[0, 0, 0]), (!good).then(mismatch));
        let info = ev.check_of(&d, &[0, 0, 0]).unwrap().expect("a check");
        assert_eq!((info.space, info.over), (0, Some((packed.len() as u64, 8))));
        assert_eq!(ev.run_check(&d, &[0, 0, 0]).unwrap().expect("a verdict").ok, good);
        // The tab over the stream says the data is outside it.
        let mut tab = Tab::new(&mut ev, &d, vec![0, 0]);
        let space = tab.check_of(&[0]).unwrap().expect("a check").space;
        assert_eq!(tab.place_of(space).unwrap(), BytesOf::Outside);
    }

    // In the file's own tab, the offsets of a run in a stream are said to be
    // in that stream.
    let d = doc(&pages(&sealed_bytes(true)));
    let mut ev = Evaluator::new(paged());
    let mut tab = Tab::new(&mut ev, &d, Vec::new());
    let info = tab.check_of(JOINED_CRC).unwrap().expect("a check");
    assert_eq!(tab.place_of(info.space).unwrap(), BytesOf::Joined);
    let d = doc(&miniz_oxide::deflate::compress_to_vec(&sealed_bytes(true), 6));
    let mut ev = Evaluator::new(Template::new("t", T::structure("File", vec![("z", T::decoded(E::Remaining, Codec::Deflate, sealed()))])));
    let mut tab = Tab::new(&mut ev, &d, Vec::new());
    let info = tab.check_of(&[0, 0, 0]).unwrap().expect("a check");
    assert_eq!(tab.place_of(info.space).unwrap(), BytesOf::Unpacked);
    let mut tab = Tab::new(&mut ev, &d, vec![0, 0]);
    let info = tab.check_of(&[0]).unwrap().expect("a check");
    assert_eq!(tab.place_of(info.space).unwrap(), BytesOf::Tab);
}

/// A checksum that blanks its own bytes does so in the stream both are in.
#[test]
fn a_checksum_in_a_stream_can_cover_its_own_bytes() {
    let record = T::structure("Record", vec![("head", T::u8()), ("sum", T::u8()), ("tail", T::u8())])
        .field_check("sum", Check::of(Checksum::Sum8, Covers::Run { at: E::lit(0), len: E::lit(3) }).blanking(b' '));
    let t = Template::new("t", T::structure("File", vec![("pad", T::u8()), ("z", T::decoded(E::Remaining, Codec::Deflate, T::array(record, E::lit(2))))]));
    let content = [1, 35, 2, 1, 36, 2];
    let d = doc(&[&[0][..], &miniz_oxide::deflate::compress_to_vec(&content, 6)].concat());
    let mut ev = Evaluator::new(t);
    assert_eq!(mark(&mut ev, &d, &[1, 0, 0, 1]), None);
    assert_eq!(mark(&mut ev, &d, &[1, 0, 1, 1]), Some("Mismatch: computed 0x23".into()));
    assert_eq!(ev.check_of(&d, &[1, 0, 1, 1]).unwrap().unwrap().blanked.map(|b| (b.at, b.len)), Some((4, 1)));
}

/// A record read from blocks of hex digits placed by their number. Bytes that
/// are not in the file, or that the digits do not give, cannot be summed, and
/// the check says so.
#[test]
fn a_checksum_over_missing_bytes_is_not_checked() {
    let block = T::structure("Block", vec![("number", T::u8()), ("digits", T::decoded(E::lit(8), Codec::HexOrDash, T::bytes(E::Remaining)))]);
    let data = vec![Step::field("blocks"), Step::each(), Step::field("digits")];
    let joined = T::stitched_at(data, E::field("number").mul(E::lit(4)), Some(E::lit(4)), None, sealed());
    let t = Template::new("blocks", T::structure("File", vec![("blocks", T::array(block, E::Remaining.div(E::lit(9)))), ("joined", joined)]));
    let stream = sealed_bytes(false);
    let digits: Vec<String> = stream.chunks(4).map(|c| c.iter().map(|b| format!("{b:02X}")).collect()).collect();
    let file = |blocks: &[(u8, &str)]| -> Vec<u8> { blocks.iter().flat_map(|(n, d)| [&[*n][..], d.as_bytes()].concat()).collect() };
    let checked = |bytes: &[u8]| {
        let d = doc(bytes);
        let mut ev = Evaluator::new(t.clone());
        let mark = ev.row(&d, JOINED_CRC).unwrap().problem.map(|p| p.text);
        assert!(ev.check_of(&d, JOINED_CRC).unwrap().is_some(), "the field is still a checksum");
        (mark, ev.run_check(&d, JOINED_CRC).map(|v| v.unwrap().ok).map_err(failure))
    };
    let [a, b, c] = [&digits[0][..], &digits[1], &digits[2]];
    assert_eq!(checked(&file(&[(0, a), (1, b), (2, c)])), (Some(mismatch()), Ok(false)));

    let cannot = "Can't check this: some of the bytes the checksum covers can't be read";
    let (mark, why) = checked(&file(&[(0, a), (2, c)]));
    assert_eq!((mark, why), (None, Err(format!("{cannot} (missing from the file)."))));
    let (mark, why) = checked(&file(&[(0, a), (1, "5A--5A5A"), (2, c)]));
    assert_eq!((mark, why), (None, Err(format!("{cannot} ({})." , crate::codec::hex::UNKNOWN))));
    let (mark, why) = checked(&file(&[(0, a), (1, "5AzZ5A5A"), (2, c)]));
    assert_eq!(mark, None);
    assert!(why.as_ref().is_err_and(|w| w.starts_with(cannot)), "{why:?}");
    let (mark, why) = checked(&file(&[(1, b), (2, c)]));
    assert_eq!((mark, why), (None, Err("Can't check this: the stored checksum can't be read (missing from the file).".into())));
}

/// The same hole under a tab that reads the stream as a file of its own,
/// where the bytes are held as zeroes.
#[test]
fn a_checksum_over_a_hole_in_a_tabs_own_bytes_is_not_checked() {
    let held = |holes| {
        let source = crate::eval::SpaceSource::Holed(Arc::new(crate::eval::Holed::new(Arc::new(sealed_bytes(false)), holes)));
        Document::new(source)
    };
    let hole = crate::source::Unreadable { at: 8, len: 2, why: "missing from the file".into() };
    for (holes, expected) in [(vec![], Ok(false)), (vec![hole], Err("Can't check this: some of the bytes the checksum covers can't be read (missing from the file).".to_string()))] {
        let d = held(holes);
        let mut ev = Evaluator::new(Template::new("sealed", sealed()));
        assert_eq!(mark(&mut ev, &d, &[0]), expected.is_ok().then(mismatch));
        assert_eq!(ev.run_check(&d, &[0]).map(|v| v.unwrap().ok).map_err(failure), expected);
    }
}

/// A run over what hex digits come to, some of which the file does not give.
#[test]
fn a_checksum_over_unknown_digits_is_not_checked() {
    let t = Template::new("t", T::structure("File", vec![("sum", T::u8()), ("digits", T::decoded(E::lit(6), Codec::HexOrDash, T::bytes(E::Remaining)))])
        .field_check("sum", Check::of(Checksum::Sum8, Covers::Unpacked { name: Named::here("digits"), len: None })));
    for (digits, expected) in [("010203", Some(true)), ("010204", Some(false)), ("01--05", None)] {
        let d = doc(&[&[6][..], digits.as_bytes()].concat());
        let mut ev = Evaluator::new(t.clone());
        ev.children(&d, &[1], 0, 1).unwrap();
        assert_eq!(mark(&mut ev, &d, &[0]).is_some(), expected == Some(false), "{digits}");
        match ev.run_check(&d, &[0]) {
            Ok(v) => assert_eq!(v.map(|v| v.ok), expected, "{digits}"),
            Err(e) => assert!(expected.is_none() && failure(e).starts_with("Can't check this: some of the bytes")),
        }
    }
}

/// Bytes of the file that have not arrived leave the checksum unmarked, and
/// the same question marks it once they have.
#[test]
fn a_checksum_in_a_stream_waits_for_the_file() {
    let bytes = pages(&sealed_bytes(false));
    let mut store = crate::source::ChunkStore::new(bytes.len() as u64, 5, 8);
    store.insert(0, bytes[..5].into());
    store.insert(1, bytes[5..10].into());
    let mut d = Document::new(store);
    let mut ev = Evaluator::new(paged());
    assert_eq!(mark(&mut ev, &d, JOINED_CRC), None);
    assert!(matches!(ev.run_check(&d, JOINED_CRC), Err(EvalError::Pending(_))));
    d.source_mut().insert(2, bytes[10..].into());
    assert_eq!(mark(&mut ev, &d, JOINED_CRC), Some(mismatch()));
}

/// A PNG whose IDAT is in two chunks, with a wrong Adler-32 at the end of the
/// joined data.
#[test]
fn a_pngs_adler_32_is_checked_over_the_joined_image_data() {
    let chunk = |ty: &[u8], data: &[u8]| {
        let body = [ty, data].concat();
        [&(data.len() as u32).to_be_bytes()[..], &body, &crc32(&body).to_be_bytes()].concat()
    };
    for good in [true, false] {
        let mut idat = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 10, 20, 30], 6);
        if !good {
            *idat.last_mut().unwrap() ^= 1;
        }
        let file = [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 1, 8, 0, 0, 0, 0]),
            chunk(b"IDAT", &idat[..5]),
            chunk(b"IDAT", &idat[5..]),
            chunk(b"IEND", &[]),
        ]
        .concat();
        let d = doc(&file);
        let mut ev = Evaluator::new(crate::formats::builtin("png").unwrap());
        let adler = [2, 0, 7];
        assert_eq!(ev.node(&d, &adler).unwrap().name, "adler32");
        assert_eq!(mark(&mut ev, &d, &adler), None);
        let v = ev.run_check(&d, &adler).unwrap().expect("a verdict");
        assert_eq!((v.ok, v.computed.as_str()), (good, "0x0068003d"));
        // The check opened the stream.
        assert_eq!(mark(&mut ev, &d, &adler).is_some(), !good);
    }
}

/// A 7z of two files in a folder each, whose header is packed. The header's
/// CRCs are about streams the template places no fields for, so there is no
/// check, and they are not compared with the one stream it does place, which
/// is the header. Written by 7-Zip, of two files of numbers.
#[test]
fn the_file_checksums_in_a_packed_7z_header_are_not_checked() {
    let hex = concat!(
        "377abcaf271c0004f2f06692e8000000000000002100000000000000cc028347001882828f224ef8a655f7f099a5250d9045915a51b49bcaacdc0532",
        "ec85529fb1486defdce84bb961bae09c537f98c8a9540efc3d2ad306d766443d5664a6cd3dd7c71f44f418e00fbfbe05fac500001a8bfd4d4451f057",
        "38f872d0a2c5b38c637271a7ead125384d4979955d68642181c0dcb49318b4b66cff76365aa6cfa53493fe9530f6ee3d1ac2ec25dfc6354409139dba",
        "bd6756849d3a5e7c918f763f5b22c10582ca0000813307ae319cab579ed88543e131fa2da23e6568eda7190442d6ebaf25f3ff2651bd681c3593a735",
        "77bbf818e327d11b96d18493b341a25f861830aa2ab97960170680a601094200070b01000123030101055d001000000c4e0a012ba1d0b00000",
    );
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let d = doc(&bytes);
    let mut ev = Evaluator::new(crate::formats::builtin("7z").unwrap());
    for i in 0..2 {
        let crc = [7, 2, 0, 0, 2, 3, 5, 2, i];
        let n = ev.node(&d, &crc).unwrap();
        assert_eq!((n.type_name.as_str(), n.problem), ("u32 le", None));
        assert_eq!(ev.check_of(&d, &crc).unwrap(), None);
        assert_eq!(ev.run_check(&d, &crc).unwrap(), None);
    }
}

/// A PNG of three pixels, with `idats` as its image data.
fn png(idats: &[&[u8]]) -> Vec<u8> {
    let chunk = |ty: &[u8], data: &[u8]| {
        let body = [ty, data].concat();
        [&(data.len() as u32).to_be_bytes()[..], &body, &crc32(&body).to_be_bytes()].concat()
    };
    let mut file = [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 1, 8, 0, 0, 0, 0])].concat();
    for idat in idats {
        file.extend(chunk(b"IDAT", idat));
    }
    file.extend(chunk(b"IEND", &[]));
    file
}

fn scanline() -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(&[0, 10, 20, 30], 6)
}

/// The Adler-32 of a PNG's image data.
const ADLER: &[usize] = &[2, 0, 7];

/// What marking and running the check at `path` give, once its stream is open:
/// whether it is marked, and the verdict or the reason there is none.
fn checked(ev: &mut Evaluator, d: &Document<impl Source>, path: &[usize]) -> (bool, Result<bool, String>) {
    let ran = match ev.run_check(d, path) {
        Ok(v) => Ok(v.expect("a check").ok),
        Err(e) => Err(failure(e)),
    };
    (mark(ev, d, path).is_some(), ran)
}

fn ended(bytes: &str) -> String {
    format!("Can't check this: the compressed data ends {bytes} before this field, so this field may not be the checksum.")
}

/// Extra bytes after the zlib stream, which other readers of PNG ignore. The
/// last 4 bytes of the image data are then not the Adler-32.
#[test]
fn a_png_with_bytes_after_its_zlib_stream_has_no_mismatch() {
    for (extra, expected) in [
        (&b""[..], Ok(true)),
        (&[0], Err(ended("1 byte"))),
        (&[0, 0, 0, 0], Err(ended("4 bytes"))),
        (&[1, 2, 3, 4, 5, 6, 7, 8], Err(ended("8 bytes"))),
    ] {
        let d = doc(&png(&[&[&scanline()[..], extra].concat()]));
        let mut ev = Evaluator::new(crate::formats::builtin("png").unwrap());
        // Laying out the closed stream unpacks nothing.
        let adler = ev.node(&d, ADLER).unwrap();
        assert!(adler.problem.is_none());
        assert!(ev.spaces.get(&[2, 0, 6]).is_none(), "{extra:?}: the stream was opened");
        assert_eq!(checked(&mut ev, &d, ADLER), (false, expected), "{extra:?}");
        // Opening it moves no field.
        assert_eq!(ev.node(&d, ADLER).unwrap().offset_bits, adler.offset_bits);
    }
}

/// The same when the stream is too large to hold whole and is read through an
/// index, whose pass has the Adler-32 without a trace to look at.
#[test]
fn an_indexed_stream_that_ends_early_has_no_mismatch() {
    let body: Vec<u8> = (0..40_000u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&body, 6);
    let t = || Template::new("t", T::structure("File", vec![("stream", crate::formats::zlib::part(T::bytes(E::Remaining)).root)]));
    for (extra, expected) in [(&b""[..], Ok(true)), (&[0; 5], Err(ended("5 bytes")))] {
        let d = doc(&[&packed[..], extra].concat());
        let mut ev = Evaluator::new(t());
        ev.spaces.set_lazy_limits(crate::codec::lazy::Limits { whole: 8192, ..ev.spaces.lazy_limits() });
        assert_eq!(checked(&mut ev, &d, &[0, 7]), (false, expected));
        let space = ev.node(&d, &[0, 6, 0]).unwrap().space;
        assert!(ev.spaces.lazy(space).is_some(), "read through an index");
    }
}

/// A gzip member that comes to more than the measuring walk counts is laid out
/// back from the end of the file, so bytes after the member move the fields.
#[test]
fn a_gzip_member_too_long_to_measure_has_no_mismatch() {
    let body: Vec<u8> = (0..40_000u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).collect();
    let member = [
        &[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3][..],
        &miniz_oxide::deflate::compress_to_vec(&body, 6),
        &crc32(&body).to_le_bytes(),
        &(body.len() as u32).to_le_bytes(),
    ]
    .concat();
    for (extra, expected) in [(0, Ok(true)), (3, Err(ended("3 bytes")))] {
        let d = doc(&[&member[..], &vec![0; extra]].concat());
        let mut ev = Evaluator::new(crate::formats::gzip());
        ev.spaces.set_lazy_limits(crate::codec::lazy::Limits { measure: 8192, ..ev.spaces.lazy_limits() });
        let sum = ev.child_named(&d, &[0, 0], "crc32").unwrap().expect("a member");
        assert_eq!(checked(&mut ev, &d, &sum), (false, expected));
    }
}

/// A file that is one zlib stream is laid out back from its end too, so bytes
/// after the stream leave the checksum uncompared, not marked as wrong.
#[test]
fn a_zlib_file_with_bytes_after_the_stream_has_no_mismatch() {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(BODY, 6);
    for (extra, expected) in [(0, Ok(true)), (4, Err(ended("4 bytes")))] {
        let d = doc(&[&packed[..], &vec![0xaa; extra]].concat());
        let mut ev = Evaluator::new(crate::formats::builtin("zlib").unwrap());
        assert_eq!(checked(&mut ev, &d, &[7]), (false, expected));
    }
}

/// Image data split in awkward places still has its Adler-32 compared, and
/// image data without all of one is never a mismatch.
#[test]
fn a_pngs_adler_32_is_found_however_its_image_data_is_split() {
    let z = scanline();
    let n = z.len();
    let bytes: Vec<&[u8]> = z.chunks(1).collect();
    for (what, idats, good) in [
        ("split in the Adler-32", vec![&z[..n - 2], &z[n - 2..]], true),
        ("an empty chunk last", vec![&z[..], &[]], true),
        ("an empty chunk first", vec![&[], &z[..]], true),
        ("a chunk a byte", bytes, true),
        ("no Adler-32", vec![&z[..n - 4]], false),
        ("an Adler-32 cut short", vec![&z[..n - 1]], false),
        ("extra bytes in a chunk of their own", vec![&z[..], &[0; 5]], false),
    ] {
        let d = doc(&png(&idats));
        let mut ev = Evaluator::new(crate::formats::builtin("png").unwrap());
        let (marked, ran) = checked(&mut ev, &d, ADLER);
        assert!(!marked, "{what}");
        assert_eq!(ran.clone().ok(), good.then_some(true), "{what}: {ran:?}");
    }
}

/// A deflate run whose checksum is somewhere a header puts it is compared even
/// when the data stops early: the place of the checksum does not depend on it.
#[test]
fn a_checksum_in_front_of_a_run_that_ends_early_is_compared() {
    let packed = [miniz_oxide::deflate::compress_to_vec(BODY, 6), vec![0; 3]].concat();
    let t = Template::new("t", T::structure("File", vec![("crc", T::u32(Big)), ("data", T::decoded(E::Remaining, Codec::Deflate, T::bytes(E::Remaining)))])
        .field_check("crc", Check::of(Checksum::Crc32, Covers::Unpacked { name: Named::here("data"), len: None })));
    for good in [true, false] {
        let d = doc(&[&(crc32(BODY) ^ u32::from(!good)).to_be_bytes()[..], &packed].concat());
        let mut ev = Evaluator::new(t.clone());
        assert_eq!(checked(&mut ev, &d, &[0]), (!good, Ok(good)));
    }
}

/// A part that the file says is longer than it is, with its run open as a
/// stream of its own. Drawing a checksum over the part decodes nothing and
/// starts no index pass.
#[test]
fn a_check_over_a_part_of_the_wrong_length_starts_no_pass() {
    let packed = miniz_oxide::deflate::compress_to_vec(&[7; 3000], 6);
    let run = T::structure("Run", vec![("z", T::decoded(E::lit(packed.len() as i128), Codec::Deflate, T::bytes(E::Remaining)))]);
    // The checksum field has no bytes, so that reading it reaches no part.
    let inner = T::structure("Inner", vec![("crc", T::computed(E::lit(5))), ("body", T::bytes(E::lit(2000)))])
        .field_check("crc", Check::of(Checksum::Crc32, Covers::Field { name: Named::here("body") }));
    for (claimed, marked) in [(3000, true), (50_000, false)] {
        let joined = T::stitched(vec![Step::field("run"), Step::field("z")], Some(E::lit(claimed)), None, inner.clone());
        let d = doc(&packed);
        let mut ev = Evaluator::new(Template::new("t", T::structure("File", vec![("run", run.clone()), ("joined", joined)])));
        ev.spaces.set_lazy_limits(crate::codec::lazy::Limits { whole: 8192, ..ev.spaces.lazy_limits() });
        assert_eq!(mark(&mut ev, &d, JOINED_CRC), None, "nothing is open yet");
        ev.node(&d, &[0, 0, 0]).unwrap();
        let before = (ev.spaces.decodes.get(), ev.spaces.passes.get());
        assert_eq!(mark(&mut ev, &d, JOINED_CRC).is_some(), marked, "{claimed}");
        assert_eq!((ev.spaces.decodes.get(), ev.spaces.passes.get()), before, "{claimed}");
    }
}

/// Many parts, each a hex string far longer than the 16 bytes of it the stream
/// keeps. The text that has to be read is counted over all of them.
#[test]
fn the_text_a_check_decodes_is_limited_over_all_its_parts() {
    const PARTS: usize = 200;
    for (digits, taken) in [(32, true), (320, true), (330, false), (32_000, false)] {
        let block = T::structure("Block", vec![("digits", T::decoded(E::lit(digits as i128), Codec::HexOrDash, T::bytes(E::Remaining)))]);
        let data = vec![Step::field("blocks"), Step::each(), Step::field("digits")];
        let record = T::structure("Sealed", vec![("crc", T::u32(Big)), ("body", T::bytes(E::Remaining))])
            .field_check("crc", Check::of(Checksum::Crc32, Covers::Run { at: E::lit(0), len: E::lit(PARTS as i128 * 16) }).blanking(0));
        let joined = T::stitched_at(data, E::idx().mul(E::lit(16)), Some(E::lit(16)), None, record);
        let t = Template::new("blocks", T::structure("File", vec![("blocks", T::array(block, E::lit(PARTS as i128))), ("joined", joined)]));
        let d = doc(&vec![b'0'; PARTS * digits]);
        let mut ev = Evaluator::new(t);
        // Places every part, and reads the first, which holds the checksum.
        // What that decodes is not the check's doing.
        ev.resolve(&d, &[1, 0]).unwrap();
        ev.field_bytes(&d, JOINED_CRC, 4).unwrap();
        let before = ev.spaces.decodes.get();
        assert_eq!(mark(&mut ev, &d, JOINED_CRC).is_some(), taken, "{digits} digits");
        let decoded = ev.spaces.decodes.get() - before;
        assert_eq!(decoded as usize, if taken { PARTS - 1 } else { 0 }, "{digits} digits");
    }
}

/// A checksum in a stream unpacked from a joined one, over a field of the
/// joined one. In a tab of the unpacked stream, that field is in neither the
/// tab nor the file.
#[test]
fn a_run_between_the_tab_and_the_file_is_in_the_stream_around_the_tab() {
    let packed = miniz_oxide::deflate::compress_to_vec(&crc32(BODY).to_be_bytes(), 6);
    let pad = (4 - packed.len() % 4) % 4;
    let stream = [&vec![0; pad][..], &packed, BODY].concat();
    let inner = T::structure("Inner", vec![("crc", T::u32(Big))]).field_check("crc", Check::of(Checksum::Crc32, Covers::Field { name: Named::here("data") }));
    let middle = T::structure("Middle", vec![
        ("pad", T::bytes(E::lit(pad as i128))),
        ("packed", T::decoded(E::Remaining.sub(E::lit(8)), Codec::Deflate, inner)),
        ("data", T::bytes(E::lit(8))),
    ]);
    let page = T::structure("Page", vec![("number", T::u8()), ("data", T::bytes(E::lit(4)))]);
    let data = vec![Step::field("pages"), Step::each(), Step::field("data")];
    let t = Template::new("t", T::structure("File", vec![("pages", T::array(page, E::lit(stream.len() as i128 / 4))), ("joined", T::stitched(data, None, None, middle))]));
    let d = doc(&pages(&stream));
    let mut ev = Evaluator::new(t);
    let at = (stream.len() as u64 - 8, 8);
    for (root, path, place) in [
        (vec![], vec![1, 0, 1, 0, 0], BytesOf::Joined),
        (vec![1, 0], vec![1, 0, 0], BytesOf::Tab),
        (vec![1, 0, 1, 0], vec![0], BytesOf::Around),
    ] {
        let mut tab = Tab::new(&mut ev, &d, root.clone());
        let info = tab.check_of(&path).unwrap().expect("a check");
        assert_eq!((info.over, tab.place_of(info.space).unwrap()), (Some(at), place), "tab at {root:?}");
        assert!(tab.run_check(&path).unwrap().expect("a verdict").ok);
    }
}

/// Checksums at the same offset of different streams, one good and one bad,
/// and the same two again in a stream of their own.
#[test]
fn checksums_at_one_offset_of_several_streams_are_told_apart() {
    let packed = |b: &[u8]| miniz_oxide::deflate::compress_to_vec(b, 6);
    let (a, b) = (packed(&sealed_bytes(true)), packed(&sealed_bytes(false)));
    let nested = packed(&[&a[..], &b].concat());
    let one = |len: usize| T::decoded(E::lit(len as i128), Codec::Deflate, sealed());
    let pair = || vec![("a", one(a.len())), ("b", one(b.len()))];
    let mut fields = pair();
    fields.push(("nested", T::decoded(E::Remaining, Codec::Deflate, T::structure("Pair", pair()))));
    let d = doc(&[&a[..], &b, &nested].concat());
    let mut ev = Evaluator::new(Template::new("t", T::structure("File", fields)));
    for (path, bad) in [(vec![0, 0, 0], false), (vec![1, 0, 0], true), (vec![2, 0, 0, 0, 0], false), (vec![2, 0, 1, 0, 0], true)] {
        assert_eq!(checked(&mut ev, &d, &path), (bad, Ok(!bad)), "{path:?}");
    }
}

/// Every mismatch marked under the root, opening every stream on the way.
/// Drawn twice, since opening a stream can mark a field already drawn.
fn all_marks(ev: &mut Evaluator, d: &Document<impl Source>) -> Vec<(Vec<usize>, String)> {
    let mut out = Vec::new();
    for _ in 0..2 {
        out.clear();
        let mut stack = vec![vec![]];
        while let Some(path) = stack.pop() {
            let Ok(n) = ev.node(d, &path) else { continue };
            if let Some(p) = n.problem.filter(|p| p.text.starts_with("Mismatch")) {
                out.push((path.clone(), p.text));
            }
            stack.extend((0..n.child_count.min(40)).rev().map(|i| [&path[..], &[i as usize]].concat()));
        }
    }
    out
}

/// The marks after a run of edits and undos are the marks of a reading that
/// starts from the bytes as they are now.
#[test]
fn marks_after_edits_match_a_fresh_reading() {
    let template = || crate::formats::builtin("png").unwrap();
    let mut z = scanline();
    z.extend([0; 4]);
    for (idat, extra) in [(scanline(), 0), (z, 4)] {
        let bytes = png(&[&idat[..5], &idat[5..]]);
        let mut d = doc(&bytes);
        let mut ev = Evaluator::new(template());
        let (mut seed, mut seen) = (0x1234_5678u64, 0);
        let mut next = |m: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % m as u64) as usize
        };
        for step in 0..120 {
            if step % 5 == 4 {
                d.undo();
                ev.invalidate();
            } else {
                let (at, bit) = (next(bytes.len()) as u64, next(8));
                let mut byte = [0];
                assert!(d.read_bytes(at, &mut byte).is_empty());
                d.overwrite_bytes(at, &[byte[0] ^ 1 << bit]);
                ev.invalidate_from(at * 8);
            }
            let mut now = vec![0; d.len_bytes() as usize];
            assert!(d.read_bytes(0, &mut now).is_empty());
            let marks = all_marks(&mut ev, &d);
            assert_eq!(marks, all_marks(&mut Evaluator::new(template()), &doc(&now)), "{extra} extra bytes, step {step}");
            seen += marks.len();
        }
        assert!(seen > 0);
    }
}

/// The marks of a file whose chunks arrive one at a time, in any order, are
/// marks the whole file has, and all of them once it is all there.
#[test]
fn marks_while_a_file_arrives_are_the_whole_files() {
    let mut wrong = scanline();
    *wrong.last_mut().unwrap() ^= 1;
    for idat in [scanline(), wrong, [scanline(), vec![0; 4]].concat()] {
        let bytes = png(&[&idat[..5], &idat[5..]]);
        let template = || crate::formats::builtin("png").unwrap();
        let whole = all_marks(&mut Evaluator::new(template()), &doc(&bytes));
        for stride in [1, 3, 5] {
            let chunks: Vec<&[u8]> = bytes.chunks(16).collect();
            let mut d = Document::new(crate::source::ChunkStore::new(bytes.len() as u64, 16, 64));
            let mut ev = Evaluator::new(template());
            let mut missing: Vec<usize> = (0..chunks.len()).collect();
            let mut at = 0;
            while !missing.is_empty() {
                at = (at + stride) % missing.len();
                let k = missing.remove(at);
                d.source_mut().insert(k as u64, chunks[k].into());
                for m in all_marks(&mut ev, &d) {
                    assert!(whole.contains(&m), "{m:?} with {missing:?} to come");
                }
            }
            assert_eq!(all_marks(&mut ev, &d), whole);
        }
    }
}
