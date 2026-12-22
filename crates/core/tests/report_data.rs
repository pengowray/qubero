//! What the core gives the report view, read against real files: the format
//! profile, the byte ledger, the extent audit and the directories.
//!
//! Most of the files are the ones the eight hand-written reports were made
//! from (see `docs/DESIGN-report-view.md`), so the numbers here are the ones
//! those reports checked two ways. The rest are the damaged files the sample
//! collection keeps for the reader's sake: a WAV whose RIFF size overshoots
//! the file, one whose RIFF size stops short of its last chunk, and a MAT file
//! whose first element runs past the end.
//!
//! The files live in the sample collection rather than here. Point
//! `QUBERO_SAMPLES` at it, or keep it beside the repository as
//! `qubero-samples`. With neither, each test says so and passes.

use qubero_core::document::Document;
use qubero_core::eval::{template_profile, Evaluator, KindWalk, Ledger, ReportWalk, TEXT_MIN_CHARS};
use qubero_core::formats;
use qubero_core::source::MemSource;

fn open(kind: &str, name: &str, template: &str) -> Option<(Document<MemSource>, Evaluator)> {
    let path = qubero_samples::roots().into_iter().map(|r| r.join(kind).join(name)).find(|p| p.exists())?;
    let doc = Document::new(MemSource(std::fs::read(&path).unwrap()));
    Some((doc, Evaluator::new(formats::template(template).expect("a template"))))
}

/// The walk, run to its end in goes of `slice` elements, or in one.
fn walk(doc: &Document<MemSource>, ev: &mut Evaluator, slice: Option<u64>) -> ReportWalk {
    ev.set_slice(slice);
    let mut w = ReportWalk::new(doc.len_bits());
    for _ in 0..1_000_000 {
        ev.begin_slice();
        ev.report_step(doc, &mut w).expect("a step");
        if w.done() {
            return w;
        }
    }
    panic!("the walk did not finish");
}

/// The bits of every row in `group` with role `role`.
fn bits(l: &Ledger, group: &str, role: &str) -> u64 {
    l.rows.iter().filter(|r| r.group == group && r.role == role).map(|r| r.bits).sum()
}

#[test]
fn a_midi_file_groups_its_events_by_what_they_are_and_keeps_its_lengths_apart() {
    let Some((doc, mut ev)) = open("midi", "format1-smpte-three-tracks.mid", "midi") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let l = w.ledger();
    assert!(l.done);
    // Every bit in exactly one row.
    assert_eq!(l.counted_bits, l.file_bits);
    // Meta events are grouped by the status that picked them, and their
    // bytes are content; the chunk IDs and sizes are machinery of their
    // chunk.
    assert!(bits(&l, "meta", "content") > 0);
    assert!(bits(&l, "note on ch2", "content") > 0);
    // `MThd`, its size, and the bit that says the division is in frames,
    // which picks how the rest of the division reads.
    assert_eq!(bits(&l, "MThd", "machinery"), 8 * 8 + 1);
    assert_eq!(l.rows.iter().filter(|r| r.role == "gap").count(), 0);
    // The file profile: big-endian 32-bit chunk sizes, and MIDI's own
    // variable-length numbers, one per event at least.
    let p = w.profile();
    assert!(p.done);
    let size = p.rows.iter().find(|r| r.category == "number" && r.width == 32).expect("32-bit numbers");
    assert_eq!((size.order, size.fields), ("big", 4));
    let vlq = p.rows.iter().find(|r| r.category == "varint" && r.kind == "vlq").expect("vlq");
    assert!(vlq.fields >= 20, "{} vlqs", vlq.fields);
    assert_eq!(p.facts.every_field_follows, Some(true));
}

#[test]
fn a_sqlite_file_groups_its_pages_and_finds_the_free_space_in_them() {
    let Some((doc, mut ev)) = open("sqlite", "page512-overflow-freelist.db", "sqlite") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let l = w.ledger();
    assert!(l.done);
    assert_eq!(l.counted_bits, l.file_bits, "every byte once, cells placed over free space included");
    // Pages group by what the template reads them as: leaf, interior,
    // overflow and free. 26 free pages are leaves of the freelist, whole.
    assert_eq!(bits(&l, "FreelistLeaf", "content"), 26 * 512 * 8);
    assert!(bits(&l, "Overflow", "content") > 0);
    // The free space in the B-tree pages is a gap, nearly all of it zero.
    let leaf = l.rows.iter().find(|r| r.group == "TableLeaf" && r.role == "gap").expect("gaps in leaf pages");
    assert_eq!(leaf.unscanned_bits, 0);
    assert!(leaf.zero_bits > 0 && leaf.zero_bits <= leaf.bits);
    // Every length in the file fits the part it sizes, a spilled payload
    // included: its cell holds only what the page keeps, as the format says.
    let a = w.audit();
    assert!(a.checks.is_empty(), "{:?}", a.checks);
    assert!(a.counts.iter().any(|(v, n)| *v == "fits" && *n > 0));
    // Each page's cell pointers are a directory of its cells.
    let d = w.directories();
    assert!(d.done);
    let first = d.lists.iter().find(|l| l.name == "cell_pointers").expect("cell pointers");
    assert_eq!(first.entries[0].targets[0].via, "offsets");
}

#[test]
fn a_riff_size_past_the_end_of_the_file_is_found() {
    let Some((doc, mut ev)) = open("wav", "xc1060673-kuhls-pipistrelle-data-size-short.wav", "wav") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let a = w.audit();
    let riff = a.checks.iter().find(|c| c.length_name == "size" && c.part_name == "chunks").expect("the RIFF size");
    assert_eq!(riff.verdict, "past-file");
    assert!(riff.length_invalid, "the template's own bound on it fails too");
    assert_eq!(riff.stated.unwrap() - riff.read.unwrap(), 8 * 8, "eight bytes past the end");
    // The D500X block is the data chunk's, and so is every sample.
    let l = w.ledger();
    assert!(bits(&l, "data", "content") >= 300_980 * 8);
}

/// The bat recorder's WAV with one byte of its D500X block changed, so the
/// template no longer knows the block and reads it as the first 490 samples:
/// what any recorder does whose block the template has no case for.
fn unknown_recorder() -> Option<Document<MemSource>> {
    let path = qubero_samples::roots().into_iter().map(|r| r.join("wav").join("xc1060673-kuhls-pipistrelle-data-size-short.wav")).find(|p| p.exists())?;
    let mut bytes = std::fs::read(&path).unwrap();
    // The firmware version, `D500X V2.2.6 ...`, which is how the template
    // tells the block is there.
    assert_eq!(&bytes[0xf0..0xf5], b"D500X");
    bytes[0xf0] = b'E';
    Some(Document::new(MemSource(bytes)))
}

#[test]
fn text_read_as_samples_is_found_inside_the_samples() {
    let Some(doc) = unknown_recorder() else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let mut ev = Evaluator::new(formats::template("wav").unwrap());
    let w = walk(&doc, &mut ev, None);
    let t = w.text_in_numbers();
    assert!(t.done);
    assert_eq!(t.min_chars as usize, TEXT_MIN_CHARS);
    assert_eq!(t.runs.len(), 1, "{t:#?}");
    let r = &t.runs[0];
    assert_eq!((r.name.as_str(), r.what.as_str(), r.element_bits), ("samples", "i16 le", 16));
    assert_eq!(r.offset_bits, 0x2c * 8);
    // Twelve of the block's sixteen lines are 20 characters or longer. None of
    // the real samples after the block reads as text that long.
    assert_eq!(r.texts, 12);
    assert_eq!(r.first.len(), 5);
    assert_eq!(r.first[0].offset_bits, 0xf0 * 8);
    assert_eq!(r.first[0].text, "E500X V2.2.6 140516, 17:19:14");
    assert!(r.first.iter().all(|x| x.offset_bits < 0x400 * 8 && x.encoding == "ASCII"));
    // In small goes, the same answer.
    let mut ev = Evaluator::new(formats::template("wav").unwrap());
    let stepped = walk(&doc, &mut ev, Some(50));
    assert_eq!(stepped.text_in_numbers(), t);
}

#[test]
fn numbers_read_where_they_are_hold_no_text() {
    let files = [
        ("wav", "xc1060673-kuhls-pipistrelle-data-size-short.wav", "wav"),
        ("wav", "pcm-s16le-stereo-44100.wav", "wav"),
        // Each of these had long runs of text in its numbers before one of
        // the rules in `textnum.rs`: 32 characters or more in the SEG-Y,
        // FITS and torch files, 16 or more in the IEEE WAV. Floats close
        // together have one byte the same in each (SEG-Y, IEEE WAV), and
        // numbers whose high byte stays the same read as UTF-16 (FITS, the
        // torch tensor).
        ("wav", "ieee-float32-stereo-48000.wav", "wav"),
        ("segy", "small.sgy", "segy"),
        ("fits", "test0.fits", "fits"),
        ("torch", "long-storage-zip.pt", "torchzip"),
    ];
    for (kind, name, template) in files {
        let Some((doc, mut ev)) = open(kind, name, template) else {
            eprintln!("{}", qubero_samples::missing());
            return;
        };
        let w = walk(&doc, &mut ev, None);
        let t = w.text_in_numbers();
        assert!(t.done, "{name}");
        assert!(t.numeric_bytes > 0, "{name}");
        assert_eq!(t.scanned_bytes, t.numeric_bytes, "{name}");
        assert!(t.runs.is_empty(), "{name}: {t:#?}");
    }
}

#[test]
fn a_riff_size_short_of_its_last_chunk_is_stretched_and_the_chunk_read() {
    let Some((doc, mut ev)) = open("wav", "guano-past-riff-size-pcm16.wav", "wav") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let a = w.audit();
    let riff = a.checks.iter().find(|c| c.part_name == "chunks").expect("the RIFF size");
    assert_eq!(riff.verdict, "stretched");
    assert_eq!(riff.read.unwrap() - riff.stated.unwrap(), 40 * 8);
    let l = w.ledger();
    // Each GUANO line is a record of its own, so the lines are counted under
    // their own group and the zero bytes after them under the chunk.
    assert_eq!(
        bits(&l, "GuanoField", "content") + bits(&l, "guan", "content"),
        160 * 8,
        "the GUANO text is read, not left a gap"
    );
    assert_eq!(bits(&l, "guan", "content"), 48 * 8, "the zero bytes after the last line");
    assert_eq!(l.rows.iter().filter(|r| r.role == "gap").count(), 0);
    // The kind totals take the chunk in too, as the listing does.
    let mut ev = Evaluator::new(formats::template("wav").unwrap());
    let mut kinds = KindWalk::new(doc.len_bits());
    let t = ev.kind_totals_step(&doc, &mut kinds).expect("totals");
    assert!(t.done);
    assert_eq!((t.covered_bits, t.unmapped_bits), (doc.len_bits(), 0));
}

#[test]
fn a_mat_file_whose_first_element_runs_past_the_end_says_so() {
    let Some((doc, mut ev)) = open("mat/does-not-read", "malformed1.mat", "mat") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let a = w.audit();
    assert!(a.done);
    assert!(a.root_failed.is_some());
    let c = &a.checks[0];
    assert_eq!((c.verdict, c.length_name.as_str(), c.length_value), ("past-file", "bytes", Some(658_840)));
}

#[test]
fn a_zip_central_directory_points_at_each_local_header() {
    let Some((doc, mut ev)) = open("docx", "word16-table.docx", "zip") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let d = w.directories();
    assert!(d.done);
    let records = d.lists.iter().find(|l| l.path == vec![0]).expect("the records");
    assert_eq!(records.placing, 11);
    for e in &records.entries {
        let t = &e.targets[0];
        assert_eq!((t.via, t.aside), ("address", true));
        let file = e.name.split_once(' ').map(|(_, n)| n).expect("an entry names its file");
        assert!(t.name.ends_with(file), "{} lists {}", e.name, t.name);
        assert!(t.offset_bits < e.offset_bits, "the directory is after what it lists");
    }
    let p = w.profile();
    assert_eq!(p.facts.backward, 11);
    assert_eq!(p.facts.every_field_follows, Some(false));
    // The local headers are counted once, in the run of records.
    assert_eq!(w.ledger().counted_bits, doc.len_bits());
}

#[test]
fn elf_section_headers_point_at_their_names_and_their_sections() {
    let Some((doc, mut ev)) = open("elf", "busybox-x86_64", "elf") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let d = w.directories();
    let headers = d.lists.iter().find(|l| l.name == "section_headers").expect("the section headers");
    let text = headers.entries.iter().find(|e| e.name.ends_with(".text")).expect(".text");
    let vias: Vec<&str> = text.targets.iter().map(|t| t.via).collect();
    assert!(vias.contains(&"address") && vias.contains(&"offsets"), "{vias:?}");
    let code = text.targets.iter().find(|t| t.via == "offsets").unwrap();
    assert_eq!(code.size_bits, 890_662 * 8);
    // Parts are the header's own fields, since the header holds nearly all of
    // the file, and the sections are grouped by name.
    let l = w.ledger();
    let sections = l.rows.iter().find(|r| r.group == ".text").expect(".text in the ledger");
    assert_eq!(sections.part_name, "sections");
    assert_eq!(l.counted_bits, l.file_bits);
    let p = w.profile();
    assert!(p.facts.backward > 0, "the section headers come after the sections");
    let code = p.rows.iter().find(|r| r.category == "opaque" && r.kind == "code").expect("machine code");
    assert_eq!(code.detail, "x86-64");
}

#[test]
fn tiff_entries_point_at_the_values_that_do_not_fit_in_them() {
    let Some((doc, mut ev)) = open("tiff", "libtiff-quad-tile-jpeg-ii.tiff", "tiff") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let w = walk(&doc, &mut ev, None);
    let d = w.directories();
    let entries = d.lists.iter().find(|l| l.name == "entries").expect("the IFD entries");
    assert_eq!((entries.elements, entries.placing), (18, 8));
    let offsets = entries.entries.iter().find(|e| e.name.ends_with("tile offsets")).expect("tile offsets");
    assert_eq!(offsets.targets[0].size_bits, 48 * 8);
}

#[test]
fn a_walk_in_small_goes_answers_what_one_go_does() {
    let Some((doc, mut ev)) = open("sqlite", "page512-overflow-freelist.db", "sqlite") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let whole = walk(&doc, &mut ev, None);
    let mut ev = Evaluator::new(formats::template("sqlite").unwrap());
    let stepped = walk(&doc, &mut ev, Some(50));
    assert_eq!(whole.ledger(), stepped.ledger());
    assert_eq!(whole.profile(), stepped.profile());
    assert_eq!(whole.audit(), stepped.audit());
    assert_eq!(whole.directories(), stepped.directories());
    assert_eq!(whole.text_in_numbers(), stepped.text_in_numbers());
}

#[test]
fn a_template_profile_counts_what_png_declares() {
    let t = formats::template("png").unwrap();
    let p = template_profile(&t);
    assert!(p.done);
    assert!(p.rows.iter().any(|r| r.category == "checksum" && r.kind == "crc32"));
    assert!(p.rows.iter().any(|r| r.category == "number" && r.width == 32 && r.order == "big"));
    let data = p.choices.iter().find(|c| c.name == "data").expect("the chunk data switch");
    assert!(data.cases >= 2);
    // The chunks follow each other, but the ICC profile in an iCCP chunk and
    // the TIFF in an eXIf chunk place their data at offsets, so whether every
    // field follows depends on the file.
    assert_eq!(p.facts.every_field_follows, None);
}

/// A part that a length sizes, holding one 4-byte number, and how the audit
/// judges the bytes after the number.
#[test]
fn zero_bytes_that_pad_a_part_are_not_a_wrong_length() {
    use qubero_core::template::{Endian, Expr as E, Template, Ty as T};
    let judge = |rest: &[u8], slice: Option<u64>| {
        let part = T::sized(E::field("length"), T::structure("Part", vec![("number", T::u32(Endian::Little))]));
        let t = Template::new("padded", T::structure("Padded", vec![("length", T::u8()), ("part", part), ("end", T::u8())]));
        let bytes = [&[4 + rest.len() as u8, 1, 2, 3, 4][..], rest, &[9]].concat();
        let (doc, mut ev) = (Document::new(MemSource(bytes)), Evaluator::new(t));
        let w = walk(&doc, &mut ev, slice);
        let a = w.audit();
        assert_eq!(a.counts.iter().map(|c| c.1).sum::<u64>(), 1, "one length, judged once");
        assert_eq!(a.checks.len(), usize::from(a.counts[0].0 != "fits"));
        a.counts[0].0
    };
    for slice in [None, Some(1)] {
        assert_eq!(judge(&[], slice), "fits");
        assert_eq!(judge(&[0; 4], slice), "fits", "4 zero bytes to a multiple of 8");
        assert_eq!(judge(&[0; 2], slice), "short", "6 is a multiple of 2, which takes 1 byte at most");
        assert_eq!(judge(&[0; 3], slice), "fits", "3 zero bytes to offset 8, from offset 1");
        assert_eq!(judge(&[0; 5], slice), "short", "neither 9 bytes nor offset 10 is a multiple of 8");
        assert_eq!(judge(&[0, 0, 0, 5], slice), "short", "bytes that are not zero");
        assert_eq!(judge(&[0; 12], slice), "short", "more than padding takes");
    }
}

/// The datatype of an HDF5 attribute is padded to 8 bytes, which its length
/// field leaves out.
#[test]
fn an_hdf5_file_s_padding_is_not_a_wrong_length() {
    let Some((doc, mut ev)) = open("lofar", "L30042_SAP000_B000_S0_P000_bf.h5", "hdf5") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let a = walk(&doc, &mut ev, None).audit();
    assert_eq!(a.counts, vec![("fits", 388)], "{:?}", a.checks);
}

/// The tables of an Arrow message's FlatBuffer are placed by offsets, and
/// fill the metadata that `metadata_size` sizes.
#[test]
fn the_tables_of_a_flatbuffer_fill_the_metadata_that_holds_them() {
    for (name, template) in [("columns-uncompressed.arrow", "arrow"), ("columns-legacy.arrow", "arrow"), ("columns.arrows", "arrowstream")] {
        let Some((doc, mut ev)) = open("arrow", name, template) else {
            eprintln!("{}", qubero_samples::missing());
            return;
        };
        let a = walk(&doc, &mut ev, None).audit();
        assert!(a.checks.is_empty(), "{name}: {:?}", a.checks);
    }
}

/// Bit-packed values that end inside the last byte of the part they are in.
#[test]
fn values_that_end_inside_the_last_byte_fill_their_part() {
    use qubero_core::template::{Endian, Expr as E, Template, Ty as T};
    let judge = |count: i128| {
        let packed = T::structure("Packed", vec![("values", T::array(T::UInt { bits: 5, endian: Endian::Big }, E::lit(count)))]);
        let t = Template::new("packed", T::structure("File", vec![("length", T::u8()), ("part", T::sized(E::field("length"), packed)), ("end", T::u8())]));
        let (doc, mut ev) = (Document::new(MemSource(vec![4, 255, 255, 255, 255, 9])), Evaluator::new(t));
        walk(&doc, &mut ev, None).audit().counts[0].0
    };
    assert_eq!(judge(6), "fits", "30 of 32 bits");
    assert_eq!(judge(4), "short", "20 of 32 bits");
}
