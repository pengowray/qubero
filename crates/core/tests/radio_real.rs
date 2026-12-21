//! Radio telescope files, read against what independent readers make of them.
//!
//! `tools/radio_reference.py` writes the reference: one fact a line, read
//! there with astropy, h5py, hdf5plugin and numpy, and read here through a
//! template. Its module doc lists the kinds of fact.
//!
//! Two sets of files are checked, each against a reference of its own:
//!
//! - The small ones in the sample collection (`psrfits/`, `sigproc/`,
//!   `guppi/`, `vdif/`, `dada/` and `hdf5/filterbank-bitshuffle.h5`),
//!   against `tests/fixtures/radio/reference.tsv`.
//!   `tools/make_radio_samples.py` in the collection writes most of them; the
//!   PSRFITS ones are cut from the three observations below, the VDIF and
//!   PSRDADA files are baseband's test data, and the rest are made from
//!   seeded random numbers.
//! - Whole observations, in `qubero2-extras/radio` beside the checkout or an
//!   ancestor of it, or wherever `QUBERO_RADIO` points, against the
//!   `radio_reference.tsv` in that folder: two PSRFITS files and the first
//!   row of a third (Parkes UWL, 8 bits, four polarisation products), two
//!   Breakthrough Listen filterbank files in HDF5, three Breakthrough Listen
//!   SIGPROC filterbank files and one GUPPI raw file, 395 bytes to 1.2 GB
//!   each. The Breakthrough Listen files state no licence, so none of them is
//!   cut into the collection.
//!
//! Without a folder the test that reads it says so and passes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

/// One line of a reference: what kind of fact, where in the file, the value.
struct Fact {
    kind: String,
    at: String,
    value: String,
}

/// A reference, by file, in the order the files were written.
fn reference(text: &str) -> BTreeMap<String, Vec<Fact>> {
    let mut out: BTreeMap<String, Vec<Fact>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let [kind, file, at, value] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("bad line {line}") };
        out.entry(file.into()).or_default().push(Fact { kind: kind.into(), at: at.into(), value: value.into() });
    }
    out
}

type Doc = Document<MemSource>;

/// The numbers a fact's place is written as, `3,0,15` and so on.
fn numbers(at: &str) -> Vec<usize> {
    at.split(',').map(|n| n.parse().unwrap_or_else(|_| panic!("not a number in {at}"))).collect()
}

/// Whether two values written as text are the same number, or the same text
/// where either is not a number. A float is compared to a part in 10^12,
/// since the two sides print one differently.
fn same(got: &str, want: &str) -> bool {
    match (got.trim().parse::<f64>(), want.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) => a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs()),
        _ => got.trim() == want.trim(),
    }
}

fn child(ev: &mut Evaluator, doc: &Doc, at: &[usize], name: &str) -> Option<Vec<usize>> {
    ev.child_named(doc, at, name).unwrap_or_else(|e| panic!("{name} under {at:?}: {e:?}"))
}

fn step(at: &[usize], i: usize) -> Vec<usize> {
    let mut p = at.to_vec();
    p.push(i);
    p
}

// ------------------------------------------------------------------ FITS

/// Where a unit's fields are: its cards, and its data.
const CARDS: usize = 0;
const DATA: usize = 3;
/// Where a table's rows are in its data.
const ROWS: usize = 1;

/// The value of the card with this keyword, as the text or the number it is.
fn card(ev: &mut Evaluator, doc: &Doc, hdu: usize, key: &str) -> Option<String> {
    let cards = [0, hdu, CARDS];
    let n = ev.node(doc, &cards).unwrap().child_count as usize;
    for i in 0..n {
        let at = step(&cards, i);
        let key_at = child(ev, doc, &at, "key")?;
        let Value::Str(k) = ev.node(doc, &key_at).unwrap().value else { continue };
        if k.trim() != key {
            continue;
        }
        let body = child(ev, doc, &at, "body")?;
        let value = child(ev, doc, &body, "value")?;
        return Some(match ev.node(doc, &value).unwrap().value {
            Value::Str(s) => s.trim().to_string(),
            // A quoted string: the text of its first piece.
            Value::Composite { .. } => {
                let parts = child(ev, doc, &value, "parts")?;
                let text = child(ev, doc, &step(&parts, 0), "text")?;
                match ev.node(doc, &text).unwrap().value {
                    Value::Str(s) => s.trim().to_string(),
                    other => panic!("{key}: {other:?}"),
                }
            }
            other => other.as_int().map(|n| n.to_string()).unwrap_or_else(|| panic!("{key}: {other:?}")),
        });
    }
    None
}

/// One cell of one row of a table: `rows[row].cells[column]`.
fn cell(hdu: usize, row: usize, column: usize) -> Vec<usize> {
    vec![0, hdu, DATA, ROWS, row, 0, column]
}

/// The run of samples in a row's `DATA` cell, which is the row's last cell.
fn search_samples(ev: &mut Evaluator, doc: &Doc, hdu: usize, row: usize) -> Vec<usize> {
    let cells = vec![0, hdu, DATA, ROWS, row, 0];
    let last = ev.node(doc, &cells).unwrap().child_count as usize - 1;
    let data = step(&cells, last);
    let node = ev.node(doc, &data).unwrap();
    assert!(node.name.ends_with("DATA"), "the last cell is {}", node.name);
    assert_eq!(node.type_name, "Search samples", "{}", node.name);
    child(ev, doc, &data, "samples").expect("a run of samples")
}

fn sample(ev: &mut Evaluator, doc: &Doc, run: &[usize], i: usize) -> i128 {
    let node = ev.node(doc, &step(run, i)).unwrap_or_else(|e| panic!("sample {i}: {e:?}"));
    node.value.as_int().unwrap_or_else(|| panic!("sample {i} is {:?}", node.value))
}

/// Every fact about one PSRFITS file. Returns how many were checked.
fn check_psrfits(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    let mut ev = Evaluator::new(formats::builtin("fits").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    for fact in facts {
        match fact.kind.as_str() {
            "card" => {
                let (hdu, key) = fact.at.split_once(',').unwrap();
                let got = card(&mut ev, doc, hdu.parse().unwrap(), key).unwrap_or_else(|| "no such card".into());
                if !same(&got, &fact.value) {
                    differ(fact, got);
                }
            }
            "rows" => {
                let got = ev.node(doc, &[0, fact.at.parse().unwrap(), DATA, ROWS]).unwrap().child_count;
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "float" => {
                let [hdu, row, column, i] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let node = ev.node(doc, &step(&cell(hdu, row, column), i)).unwrap();
                let Value::Float(got) = node.value else { panic!("{}: {:?}", fact.at, node.value) };
                // An `E` column holds f32s, which the node gives in the
                // fewest digits that read back as the f32 (`308.1786`) and
                // the reference as the f64 it widens to.
                let f32s = node.type_name.starts_with("f32");
                let agree = if f32s { same_element(&got.to_string(), &fact.value, "f32") } else { same(&got.to_string(), &fact.value) };
                if !agree {
                    differ(fact, got.to_string());
                }
            }
            "sample" => {
                let [hdu, row, i] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let run = search_samples(&mut ev, doc, hdu, row);
                let got = sample(&mut ev, doc, &run, i);
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "sum" => {
                let [hdu, row, first, count] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let run = search_samples(&mut ev, doc, hdu, row);
                let got: i128 = (first..first + count).map(|i| sample(&mut ev, doc, &run, i)).sum();
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            // The table the first row's samples are: columns a time sample,
            // polarisations, and their names. The cards the table shows are
            // checked against the reference's own card facts.
            "shape" => {
                let hdu: usize = fact.at.parse().unwrap();
                let run = search_samples(&mut ev, doc, hdu, 0);
                let shape = ev.table_shape(doc, &run).unwrap().expect("a table");
                let groups = shape.groups.clone().expect("polarisations");
                let mut got = vec![shape.columns.unwrap_or(0).to_string(), groups.count.to_string()];
                got.extend(groups.names);
                if got.join(",") != fact.value {
                    differ(fact, got.join(","));
                }
                for f in &shape.facts {
                    let want = facts.iter().find(|c| c.kind == "card" && c.at == format!("{hdu},{}", f.label));
                    let shown = f.value.trim().trim_matches('\'').trim();
                    match want {
                        Some(c) if same(shown, &c.value) => {}
                        Some(c) => differ(fact, format!("the table shows {} {shown}, the card is {}", f.label, c.value)),
                        None => {}
                    }
                }
                // And every one of these cards the file has is shown.
                for key in ["POL_TYPE", "ZERO_OFF", "SIGNINT"] {
                    let has = facts.iter().any(|c| c.kind == "card" && c.at == format!("{hdu},{key}"));
                    if has && !shape.facts.iter().any(|f| f.label == key) {
                        differ(fact, format!("the table does not show {key}"));
                    }
                }
            }
            other => panic!("{file}: a {other} fact is not one a PSRFITS file has"),
        }
    }
    // The rows fill the table: nothing in a row is left unread, and the
    // table is the rows and no heap.
    let sub = (0..ev.node(doc, &[0]).unwrap().child_count as usize).last().unwrap();
    let rows = ev.node(doc, &[0, sub, DATA, ROWS]).unwrap();
    let width: u64 = card(&mut ev, doc, sub, "NAXIS1").unwrap().parse().unwrap();
    assert_eq!(rows.size_bits, rows.child_count * width * 8, "{file}: the rows are not NAXIS2 rows of NAXIS1 bytes");
    let cells = ev.node(doc, &[0, sub, DATA, ROWS, 0, 0]).unwrap();
    assert_eq!(cells.size_bits, width * 8, "{file}: the cells of a row do not fill it");
    assert_eq!(formats::fits_contents(&doc_head(doc)), Some("psrfits-search"), "{file}");
    facts.len()
}

/// The front of a file, as much as the sniff window takes.
fn doc_head(doc: &Doc) -> Vec<u8> {
    let n = (doc.len_bits() / 8).min(formats::SNIFF_WINDOW as u64);
    let mut head = vec![0u8; n as usize];
    assert!(doc.read_bytes(0, &mut head).is_empty(), "the head of the file");
    head
}

// ------------------------------------------------------------------ HDF5

/// Whether the panel's text for an element and the reference's are the same
/// number. The panel writes an f32 in the fewest digits that read back as it,
/// `34392010` for the f32 numpy prints as `34392008.0`, so an f32 is compared
/// as an f32.
fn same_element(got: &str, want: &str, element_type: &str) -> bool {
    match (element_type, got.parse::<f64>(), want.parse::<f64>()) {
        ("f32", Ok(a), Ok(b)) => a as f32 == b as f32,
        _ => same(got, want),
    }
}

/// The 64-bit FNV-1a hash, as `tools/radio_reference.py` works it out.
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Every fact about one filterbank file in HDF5. Returns how many were
/// checked.
///
/// A chunk is found by where it is in the file, the way the hex view finds
/// it, and asked for the reading the chunk panel shows: its size unpacked and
/// its first elements. That is the template's own path to the chunk, its
/// filters and its datatype. The whole of the unpacked chunk is checked by
/// its hash, through the same decoder, given the filters the reference read.
fn check_h5(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    use qubero_core::eval::Explain;
    use qubero_core::formats::hdf5_chunk::{decode, Filter};
    let mut ev = Evaluator::new(formats::builtin("hdf5").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    let mut filters: Vec<Filter> = Vec::new();
    for fact in facts {
        match fact.kind.as_str() {
            "filter" => {
                filters = fact
                    .value
                    .split(';')
                    .map(|f| {
                        let (id, cd) = f.split_once(':').unwrap();
                        Filter { id: id.parse().unwrap(), client_data: cd.split(',').filter(|c| !c.is_empty()).map(|c| c.parse().unwrap()).collect() }
                    })
                    .collect();
            }
            "chunk" => {
                let v: Vec<&str> = fact.value.split(',').collect();
                let (offset, packed, unpacked): (u64, u64, u64) = (v[0].parse().unwrap(), v[1].parse().unwrap(), v[2].parse().unwrap());
                let (hash, first) = (v[3], &v[4..]);
                // The chunk node, which is the field at that byte or one of
                // its ancestors.
                let at = ev.locate(doc, offset * 8).unwrap();
                let chunk = (0..=at.len()).rev().map(|n| at[..n].to_vec()).find(|p| ev.node(doc, p).unwrap().type_name == "FilteredChunk");
                let Some(chunk) = chunk else {
                    differ(fact, format!("no filtered chunk at byte {offset}, only {at:?}"));
                    continue;
                };
                let node = ev.node(doc, &chunk).unwrap();
                if (node.offset_bits, node.size_bits) != (offset * 8, packed * 8) {
                    differ(fact, format!("a chunk of {} bytes at byte {}", node.size_bits / 8, node.offset_bits / 8));
                    continue;
                }
                match ev.explain(doc, &chunk, None) {
                    Ok(Explain::Hdf5Chunk { decoded_bytes, values, problem, element_type, .. }) => {
                        let shown: Vec<&str> = values.iter().take(first.len()).map(String::as_str).collect();
                        let agree = problem.is_none()
                            && decoded_bytes == unpacked
                            && shown.len() == first.len()
                            && shown.iter().zip(first).all(|(a, b)| same_element(&a.replace(',', ""), b, &element_type));
                        if !agree {
                            differ(fact, format!("{decoded_bytes} bytes, {element_type} {shown:?}, {problem:?}"));
                        }
                    }
                    other => {
                        differ(fact, format!("{other:?}"));
                        continue;
                    }
                }
                let mut bytes = vec![0u8; packed as usize];
                assert!(doc.read_bytes(offset, &mut bytes).is_empty());
                // The element width is in bitshuffle's client data.
                let got = decode(&bytes, &filters, 0, 0);
                if format!("{:016x}", fnv1a(&got.bytes)) != hash {
                    differ(fact, format!("unpacked bytes hash {:016x}, {:?}", fnv1a(&got.bytes), got.problem));
                }
            }
            other => panic!("{file}: a {other} fact is not one an HDF5 file has"),
        }
    }
    facts.len()
}

// --------------------------------------------------------------- SIGPROC

/// A value as the reference writes it: a whole number, a float in the fewest
/// digits that read back as it, or text.
fn value_text(ev: &mut Evaluator, doc: &Doc, at: &[usize]) -> String {
    match ev.node(doc, at).unwrap().value {
        Value::Float(f) => f.to_string(),
        Value::Str(s) => s,
        Value::Composite { .. } => match child(ev, doc, at, "text") {
            Some(text) => value_text(ev, doc, &text),
            None => String::new(),
        },
        Value::Bytes { .. } => String::new(),
        other => other.as_int().map(|n| n.to_string()).unwrap_or_else(|| format!("{other:?}")),
    }
}

/// `hhmmss.s` as hours, or `ddmmss.s` as degrees.
fn sexagesimal(v: f64) -> f64 {
    let a = v.abs();
    let (whole, minutes, seconds) = ((a / 10_000.0).trunc(), ((a % 10_000.0) / 100.0).trunc(), a % 100.0);
    (whole + minutes / 60.0 + seconds / 3600.0).copysign(v)
}

/// What a run's elements are, in the words `same_element` takes: `f32` for
/// a run of floats, and anything else for the rest.
fn element_type(ev: &mut Evaluator, doc: &Doc, run: &[usize]) -> &'static str {
    if ev.node(doc, run).unwrap().type_name.starts_with("f32") { "f32" } else { "" }
}

/// The header record of a filterbank file whose keyword is `key`.
fn fil_record(ev: &mut Evaluator, doc: &Doc, key: &str) -> Option<Vec<usize>> {
    let n = ev.node(doc, &[0]).unwrap().child_count as usize;
    (0..n).map(|i| vec![0, i]).find(|at| {
        let k = child(ev, doc, at, "keyword").unwrap();
        ev.node(doc, &k).unwrap().value == Value::Str(key.into())
    })
}

/// Every fact about one SIGPROC filterbank file. Returns how many were
/// checked.
fn check_fil(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    let mut ev = Evaluator::new(formats::builtin("sigproc").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    let samples = vec![1, 0];
    for fact in facts {
        match fact.kind.as_str() {
            "key" => {
                let (i, key) = fact.at.split_once(',').unwrap();
                let at = vec![0, i.parse().unwrap()];
                let k = child(&mut ev, doc, &at, "keyword").unwrap();
                let got_key = value_text(&mut ev, doc, &k);
                let v = child(&mut ev, doc, &at, "value").unwrap();
                let got = value_text(&mut ev, doc, &v);
                if got_key != key || !same(&got, &fact.value) {
                    differ(fact, format!("{got_key} {got}"));
                }
            }
            "h5key" => {
                let mut got = match fil_record(&mut ev, doc, &fact.at) {
                    Some(at) => {
                        let v = child(&mut ev, doc, &at, "value").unwrap();
                        value_text(&mut ev, doc, &v)
                    }
                    None => "no such record".into(),
                };
                // The filterbank writes a position as `hhmmss.s` and
                // `ddmmss.s`, and the HDF5 copy as hours and degrees.
                if matches!(fact.at.as_str(), "src_raj" | "src_dej") {
                    got = sexagesimal(got.parse().unwrap()).to_string();
                }
                if !same(&got, &fact.value) {
                    differ(fact, got);
                }
            }
            "data" => {
                let want: Vec<u64> = fact.value.split(',').map(|v| v.parse().unwrap()).collect();
                let run = ev.node(doc, &samples).unwrap();
                let shape = ev.table_shape(doc, &samples).unwrap().expect("a table");
                let got = [run.offset_bits / 8, shape.columns.unwrap_or(0), run.child_count / shape.columns.unwrap_or(1).max(1)];
                if got[..] != want[..] {
                    differ(fact, format!("{got:?}"));
                }
            }
            "value" => {
                let at = step(&samples, fact.at.parse().unwrap());
                let got = value_text(&mut ev, doc, &at);
                if !same_element(&got, &fact.value, element_type(&mut ev, doc, &samples)) {
                    differ(fact, got);
                }
            }
            "sum" => {
                let [first, count] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                // Each value as the number it is on disk, an f32 widened,
                // which is what the reference sums.
                let f32s = element_type(&mut ev, doc, &samples) == "f32";
                let got: f64 = (first..first + count)
                    .map(|i| {
                        let text = value_text(&mut ev, doc, &step(&samples, i));
                        if f32s { f64::from(text.parse::<f32>().unwrap()) } else { text.parse::<f64>().unwrap() }
                    })
                    .sum();
                if !same(&got.to_string(), &fact.value) {
                    differ(fact, got.to_string());
                }
            }
            other => panic!("{file}: a {other} fact is not one a filterbank file has"),
        }
    }
    assert_eq!(formats::sniff(&doc_head(doc), doc.len_bits() / 8), Some("sigproc"), "{file}");
    facts.len()
}

// ----------------------------------------------------------------- GUPPI

/// The run of values in one channel of one block.
fn guppi_channel(ev: &mut Evaluator, doc: &Doc, block: usize, channel: usize) -> Vec<usize> {
    let channels = child(ev, doc, &[0, block, 2], "channels").expect("the channels");
    let at = step(&step(&channels, channel), 0);
    assert_eq!(ev.node(doc, &at).unwrap().name, "samples");
    at
}

/// Every fact about one GUPPI raw file. Returns how many were checked.
fn check_raw(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    let mut ev = Evaluator::new(formats::builtin("guppi").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    for fact in facts {
        match fact.kind.as_str() {
            "block" => {
                let b: usize = fact.at.parse().unwrap();
                let block = ev.node(doc, &[0, b]).unwrap();
                let cards = ev.node(doc, &[0, b, 0]).unwrap();
                let data = ev.node(doc, &[0, b, 2]).unwrap();
                let got = format!("{},{},{},{}", block.offset_bits / 8, cards.child_count, data.offset_bits / 8, data.size_bits / 8);
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "card" => {
                let (b, key) = fact.at.split_once(',').unwrap();
                let got = card(&mut ev, doc, b.parse().unwrap(), key).unwrap_or_else(|| "no such card".into());
                if !same(&got, &fact.value) {
                    differ(fact, got);
                }
            }
            "sample" => {
                let [b, c, i] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let run = guppi_channel(&mut ev, doc, b, c);
                let got = sample(&mut ev, doc, &run, i);
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "sum" => {
                let [b, c, first, count] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let run = guppi_channel(&mut ev, doc, b, c);
                let got: i128 = (first..first + count).map(|i| sample(&mut ev, doc, &run, i)).sum();
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            other => panic!("{file}: a {other} fact is not one a GUPPI raw file has"),
        }
    }
    // The blocks fill the file.
    let blocks = ev.node(doc, &[0]).unwrap();
    assert_eq!(blocks.size_bits, doc.len_bits(), "{file}: the blocks do not fill the file");
    assert_eq!(formats::sniff(&doc_head(doc), doc.len_bits() / 8), Some("guppi"), "{file}");
    facts.len()
}

// ------------------------------------------------------------------ VDIF

/// A field of a frame's header, or of its words 4 to 7.
fn vdif_field(ev: &mut Evaluator, doc: &Doc, frame: usize, ext: bool, name: &str) -> String {
    let mut at = vec![0, frame, 0];
    if ext {
        at = child(ev, doc, &at, "extended").expect("words 4 to 7");
    }
    // A field of the header or of words 4 to 7 itself, or of one of the
    // 32-bit words they are read as.
    let n = ev.node(doc, &at).unwrap().child_count as usize;
    let found = child(ev, doc, &at, name).or_else(|| (0..n).find_map(|i| ev.child_named(doc, &step(&at, i), name).ok().flatten()));
    match found {
        Some(at) => value_text(ev, doc, &at),
        None => "no such field".into(),
    }
}

/// The run of codes in a frame's data array, or its words.
fn vdif_data(frame: usize) -> Vec<usize> {
    vec![0, frame, 1, 0]
}

/// Every fact about one VDIF file. Returns how many were checked.
fn check_vdif(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    for fact in facts {
        let at = numbers(&fact.at.split(',').filter(|p| p.parse::<usize>().is_ok()).collect::<Vec<_>>().join(","));
        match fact.kind.as_str() {
            "frame" => {
                let f = at[0];
                let frame = ev.node(doc, &[0, f]).unwrap();
                let header = ev.node(doc, &[0, f, 0]).unwrap();
                let got = format!("{},{},{}", frame.offset_bits / 8, header.size_bits / 8, frame.size_bits / 8);
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "field" | "ext" => {
                let name = fact.at.split_once(',').unwrap().1;
                let got = vdif_field(&mut ev, doc, at[0], fact.kind == "ext", name);
                if !same(&got, &fact.value) {
                    differ(fact, got);
                }
            }
            "time" => {
                let time = child(&mut ev, doc, &[0, at[0], 0], "time").expect("time");
                let got = match ev.time_of(doc, &time).unwrap().map(|t| t.moment) {
                    Some(qubero_core::eval::Moment::At { unix_seconds, nanos: 0 }) => unix_seconds.to_string(),
                    other => format!("{other:?}"),
                };
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "shape" => {
                let run = vdif_data(at[0]);
                let node = ev.node(doc, &run).unwrap();
                let got = match fact.value.starts_with("words") {
                    false => match ev.table_shape(doc, &run).unwrap() {
                        Some(shape) => {
                            let columns = shape.columns.unwrap_or(0);
                            format!("{columns},{}", node.child_count / columns.max(1))
                        }
                        None => format!("no table at {} ({})", node.name, node.type_name),
                    },
                    true => {
                        let per_word = match node.child_count {
                            0 => 1,
                            _ => match ev.node(doc, &step(&run, 0)).unwrap().child_count {
                                0 => 1,
                                _ => ev.node(doc, &step(&step(&run, 0), 0)).unwrap().child_count,
                            },
                        };
                        format!("words,{},{per_word}", node.child_count)
                    }
                };
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "sample" => {
                let run = vdif_data(at[0]);
                let got = sample(&mut ev, doc, &run, at[1]);
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "sum" => {
                let run = vdif_data(at[0]);
                let got: i128 = (at[1]..at[1] + at[2]).map(|i| sample(&mut ev, doc, &run, i)).sum();
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "word" => {
                let values = step(&step(&vdif_data(at[0]), at[1]), 0);
                let got = sample(&mut ev, doc, &values, at[2]);
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            other => panic!("{file}: a {other} fact is not one a VDIF file has"),
        }
    }
    // The frames fill the file.
    assert_eq!(ev.node(doc, &[0]).unwrap().size_bits, doc.len_bits(), "{file}: the frames do not fill the file");
    let name = Path::new(file).file_name().unwrap().to_str().unwrap();
    assert_eq!(formats::sniff_named(&doc_head(doc), doc.len_bits() / 8, name), Some("vdif"), "{file}");
    facts.len()
}

// --------------------------------------------------------------- PSRDADA

/// Every fact about one PSRDADA file. Returns how many were checked.
fn check_dada(doc: &Doc, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    let mut ev = Evaluator::new(formats::builtin("dada").unwrap());
    let mut differ = |fact: &Fact, got: String| wrong.push(format!("{file} {} {}: {got}, reference {}", fact.kind, fact.at, fact.value));
    let lines = child(&mut ev, doc, &[], "lines").expect("the header lines");
    let data = child(&mut ev, doc, &[], "data").expect("the data");
    let samples = step(&data, 0);
    for fact in facts {
        match fact.kind.as_str() {
            "key" => {
                let (line, key) = fact.at.split_once(',').unwrap();
                let at = step(&lines, line.parse().unwrap());
                let got_key = child(&mut ev, doc, &at, "key").map(|k| value_text(&mut ev, doc, &k));
                // The value's own bytes: a long one is shortened when shown.
                let got = child(&mut ev, doc, &at, "value").map(|v| {
                    let node = ev.node(doc, &v).unwrap();
                    let mut bytes = vec![0u8; (node.size_bits / 8) as usize];
                    assert!(doc.read_bytes(node.offset_bits / 8, &mut bytes).is_empty());
                    String::from_utf8(bytes).unwrap()
                });
                if got_key.as_deref() != Some(key) || got.as_deref() != Some(fact.value.as_str()) {
                    differ(fact, format!("{got_key:?} {got:?}"));
                }
            }
            "data" => {
                let node = ev.node(doc, &data).unwrap();
                let got = format!("{},{}", node.offset_bits / 8, node.size_bits / 8);
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "shape" => {
                let got = match ev.table_shape(doc, &samples).unwrap() {
                    Some(shape) => {
                        let columns = shape.columns.unwrap_or(0);
                        format!("{columns},{}", ev.node(doc, &samples).unwrap().child_count / columns.max(1))
                    }
                    None => "bytes".into(),
                };
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "rate" => {
                let got = ev.table_shape(doc, &samples).unwrap().and_then(|s| s.rate).map_or("none".into(), |r| r.to_string());
                if !same(&got, &fact.value) {
                    differ(fact, got);
                }
            }
            "sample" => {
                let got = sample(&mut ev, doc, &samples, fact.at.parse().unwrap());
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "sum" => {
                let [first, count] = numbers(&fact.at)[..] else { panic!("{}", fact.at) };
                let got: i128 = (first..first + count).map(|i| sample(&mut ev, doc, &samples, i)).sum();
                if got.to_string() != fact.value {
                    differ(fact, got.to_string());
                }
            }
            "heaps" => {
                let heaps = child(&mut ev, doc, &data, "heaps").expect("the heaps");
                let mut count = |at: &[usize]| ev.node(doc, at).unwrap().child_count;
                let deeper = |at: &[usize]| [at.to_vec(), vec![0, 0]].concat();
                let (pols, channels) = (deeper(&heaps), deeper(&deeper(&heaps)));
                let got = format!("{},{},{},{},2", count(&heaps), count(&pols), count(&channels), count(&deeper(&channels)) / 2);
                if got != fact.value {
                    differ(fact, got);
                }
            }
            "heaprate" | "heapsample" | "heapsum" => {
                let at = numbers(&fact.at);
                let heaps = child(&mut ev, doc, &data, "heaps").expect("the heaps");
                let run = [heaps, vec![at[0], 0, at[1], 0, at[2], 0]].concat();
                let mut value = |i: usize| sample(&mut ev, doc, &run, i);
                let got = match fact.kind.as_str() {
                    "heapsample" => format!("{},{}", value(2 * at[3]), value(2 * at[3] + 1)),
                    "heapsum" => format!("{},{}", (0..256).map(|t| value(2 * t)).sum::<i128>(), (0..256).map(|t| value(2 * t + 1)).sum::<i128>()),
                    _ => ev.table_shape(doc, &run).unwrap().and_then(|s| s.rate).map_or("none".into(), |r| r.to_string()),
                };
                if got != fact.value && !(fact.kind == "heaprate" && same(&got, &fact.value)) {
                    differ(fact, got);
                }
            }
            other => panic!("{file}: a {other} fact is not one a PSRDADA file has"),
        }
    }
    assert_eq!(ev.node(doc, &[]).unwrap().size_bits, doc.len_bits(), "{file}: the template does not cover the file");
    assert_eq!(formats::sniff(&doc_head(doc), doc.len_bits() / 8), Some("dada"), "{file}");
    facts.len()
}

/// What baseband's own tests assert about its sample files, each value
/// copied from the test that asserts it, read here through the templates.
/// The 2-bit samples baseband asserts are its levels (-3.3, -1, 1, 3.3, cast
/// to int as -3, -1, 1, 3), which are the codes 0, 1, 2 and 3 in order.
#[test]
fn the_values_basebands_tests_assert_are_what_the_templates_read() {
    let Some(root) = qubero_samples::roots().into_iter().find(|r| r.join("vdif/sample.vdif").exists()) else {
        eprintln!("skipped: no sample collection with vdif/sample.vdif");
        return;
    };
    let open = |file: &str| Document::new(MemSource(std::fs::read(root.join(file)).unwrap()));
    let codes = |levels: [i128; 12]| levels.map(|l| match l {
        -3 => 0,
        -1 => 1,
        1 => 2,
        3 => 3,
        _ => panic!("{l}"),
    });
    let first_12 = |ev: &mut Evaluator, doc: &Doc, frame: usize| -> Vec<i128> {
        let run = vdif_data(frame);
        (0..12).map(|i| sample(ev, doc, &run, i)).collect()
    };

    // vdif/tests/test_vdif.py, TestVDIF.test_header, test_payload and
    // test_frameset, on sample.vdif.
    let doc = open("vdif/sample.vdif");
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    assert_eq!(ev.node(&doc, &[0, 0, 0]).unwrap().size_bits / 8, 32, "header.nbytes");
    assert_eq!(vdif_field(&mut ev, &doc, 0, true, "edv"), "3", "header.edv");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "frame_bytes"), "5032", "header.frame_nbytes");
    assert_eq!(ev.node(&doc, &[0, 0, 1]).unwrap().size_bits / 8, 5000, "header.payload_nbytes");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "thread_id"), "1", "header['thread_id']");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "bits_per_sample"), "2", "header.bps");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "channels"), "1", "header.nchan");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "complex"), "0", "header['complex_data']");
    // header.ref_time is 2014-01-01, and header.time is MJD 56824 and 21367 s.
    let epoch = child(&mut ev, &doc, &[0, 0, 0, 1], "ref_epoch").unwrap();
    assert!(matches!(ev.node(&doc, &epoch).unwrap().value, Value::Enum { name: Some(ref n), .. } if n == "2014-01-01"));
    let time = child(&mut ev, &doc, &[0, 0, 0], "time").unwrap();
    let moment = ev.time_of(&doc, &time).unwrap().unwrap().moment;
    assert_eq!(moment, qubero_core::eval::Moment::At { unix_seconds: (56824 - 40587) * 86400 + 21367, nanos: 0 }, "header.time");
    // payload.shape == (20000, 1), and the first 12 samples.
    let run = vdif_data(0);
    assert_eq!(ev.node(&doc, &run).unwrap().child_count, 20000, "samples_per_frame");
    assert_eq!(first_12(&mut ev, &doc, 0), codes([1, 1, 1, -3, 1, 1, -3, -3, -3, 3, 3, -1]), "payload[:12, 0]");
    // The first frameset is the 8 frames with frame_nr 0, threads 0 to 7;
    // in the file they come in the order 1, 3, 5, 7, 0, 2, 4, 6.
    let threads: Vec<String> = (0..8).map(|f| vdif_field(&mut ev, &doc, f, false, "thread_id")).collect();
    assert_eq!(threads, ["1", "3", "5", "7", "0", "2", "4", "6"]);
    assert_eq!(first_12(&mut ev, &doc, 4), codes([-1, -1, 3, -1, 1, -1, 3, -1, 1, 3, -1, 1]), "frameset.frames[0][:12, 0]");
    assert_eq!(first_12(&mut ev, &doc, 1), codes([-1, 1, -1, 1, -3, -1, 3, -1, 3, -3, 1, 3]), "frameset.frames[3][:12, 0]");
    // 16 frames of 20,000 samples in 8 threads: a stream of shape (40000, 8).
    assert_eq!(ev.node(&doc, &[0]).unwrap().child_count, 16);
    // test_find_header: the frames find_header lands on, as frame number and
    // thread. The first 8 have frame_nr 0.
    for (frame, frame_nr, thread) in [(1, "0", "3"), (3, "0", "7"), (4, "0", "0"), (7, "0", "6"), (8, "1", "1"), (14, "1", "4"), (15, "1", "6")] {
        let got = (vdif_field(&mut ev, &doc, frame, false, "frame_nr"), vdif_field(&mut ev, &doc, frame, false, "thread_id"));
        assert_eq!(got, (frame_nr.to_string(), thread.to_string()), "frame {frame}: frame_nr, thread_id");
        assert_eq!(ev.node(&doc, &[0, frame]).unwrap().offset_bits / 8, frame as u64 * 5032, "frame {frame} at frame {frame} times frame_nbytes");
    }

    // test_vlbi_vdif and TestFindHeader.test_find_header_via_edv: the same
    // shape, (40000, 8), and EDV 3.
    let doc = open("vdif/sample_vlbi.vdif");
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    assert_eq!(vdif_field(&mut ev, &doc, 0, true, "edv"), "3", "VLBI header.edv");
    assert_eq!(ev.node(&doc, &[0]).unwrap().child_count, 16, "VLBI 16 frames");
    assert_eq!(ev.node(&doc, &vdif_data(0)).unwrap().child_count, 20000, "VLBI samples_per_frame");

    // test_vdif.py, the MWA, ARO CHIME and 1-bit files.
    let doc = open("vdif/sample_mwa.vdif");
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    let run = vdif_data(0);
    let shape = ev.table_shape(&doc, &run).unwrap().unwrap();
    assert_eq!(ev.node(&doc, &run).unwrap().child_count / shape.columns.unwrap(), 128, "MWA samples_per_frame");
    assert_eq!(vdif_field(&mut ev, &doc, 0, true, "edv"), "0", "MWA header.edv");
    let time = child(&mut ev, &doc, &[0, 0, 0], "time").unwrap();
    // 2015-10-03T20:49:45.
    assert_eq!(ev.time_of(&doc, &time).unwrap().unwrap().moment, qubero_core::eval::Moment::At { unix_seconds: 1_443_905_385, nanos: 0 });

    let doc = open("vdif/sample_arochime.vdif");
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    let run = vdif_data(0);
    let shape = ev.table_shape(&doc, &run).unwrap().unwrap();
    // One complete sample a frame, of 1024 complex channels: shape (5, 2, 1024)
    // over the 10 frames in 2 threads.
    assert_eq!((shape.columns, ev.node(&doc, &run).unwrap().child_count), (Some(2048), 2048), "ARO samples_per_frame 1");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "frame_nr"), "308109");
    assert_eq!(vdif_field(&mut ev, &doc, 0, true, "edv"), "0", "ARO header0.edv");
    // d.shape == (5, 2, 1024): 10 frames, in 2 threads.
    assert_eq!(ev.node(&doc, &[0]).unwrap().child_count, 10, "ARO 10 frames");
    let threads: std::collections::BTreeSet<String> = (0..10).map(|f| vdif_field(&mut ev, &doc, f, false, "thread_id")).collect();
    assert_eq!(threads.len(), 2, "ARO 2 threads: {threads:?}");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "complex"), "1", "ARO d.dtype.kind == 'c'");
    // 2016-04-22T08:45:31.788759040: the second is 08:45:31, and the fraction
    // is frame_nr frames into it.
    let time = child(&mut ev, &doc, &[0, 0, 0], "time").unwrap();
    assert_eq!(ev.time_of(&doc, &time).unwrap().unwrap().moment, qubero_core::eval::Moment::At { unix_seconds: 1_461_314_731, nanos: 0 });

    let doc = open("vdif/sample_bps1.vdif");
    let mut ev = Evaluator::new(formats::builtin("vdif").unwrap());
    assert_eq!(ev.node(&doc, &[0, 0, 1]).unwrap().size_bits / 8, 8000, "payload_nbytes");
    assert_eq!(vdif_field(&mut ev, &doc, 0, true, "edv"), "0", "bps1 header0.edv");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "bits_per_sample"), "1", "bps1 header0.bps");
    assert_eq!(vdif_field(&mut ev, &doc, 0, false, "channels"), "16", "bps1 header0.nchan");
    let run = vdif_data(0);
    let shape = ev.table_shape(&doc, &run).unwrap().unwrap();
    assert_eq!((shape.columns, ev.node(&doc, &run).unwrap().child_count / 16), (Some(16), 4000), "nchan 16, samples_per_frame 4000");
    // The first four complete samples, as +1 and -1 (code 1 and code 0).
    let rows: [[i128; 16]; 4] = [
        [1, -1, -1, -1, 1, -1, -1, 1, -1, 1, -1, 1, -1, -1, -1, 1],
        [-1, -1, 1, -1, 1, 1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1],
        [1, 1, -1, -1, 1, 1, 1, 1, 1, -1, 1, 1, -1, 1, 1, 1],
        [1, -1, 1, -1, 1, 1, 1, -1, 1, -1, 1, 1, 1, -1, -1, -1],
    ];
    for (r, row) in rows.iter().enumerate() {
        let got: Vec<i128> = (0..16).map(|c| sample(&mut ev, &doc, &run, r * 16 + c) * 2 - 1).collect();
        assert_eq!(got, row, "bps1 row {r}");
    }

    // dada/tests/test_dada.py, on sample.dada.
    let doc = open("dada/sample.dada");
    let mut ev = Evaluator::new(formats::builtin("dada").unwrap());
    let data = child(&mut ev, &doc, &[], "data").unwrap();
    let node = ev.node(&doc, &data).unwrap();
    assert_eq!((node.offset_bits / 8, node.size_bits / 8), (4096, 64000), "header.nbytes, payload_nbytes");
    let samples = step(&data, 0);
    let shape = ev.table_shape(&doc, &samples).unwrap().unwrap();
    assert_eq!(shape.rate, Some(16e6), "sample_rate 16 MHz");
    assert_eq!(ev.node(&doc, &samples).unwrap().child_count / 4, 16000, "payload.shape (16000, 2, 1)");
    // payload[:3]: [[-38-38j, -38-38j], [-38-38j, -40+0j], [-105+60j, 85-15j]].
    let got: Vec<i128> = (0..12).map(|i| sample(&mut ev, &doc, &samples, i)).collect();
    assert_eq!(got, [-38, -38, -38, -38, -38, -38, -40, 0, -105, 60, 85, -15], "payload[:3]");
    // test_header: the keys it reads.
    for (key, want) in [("NDIM", "2"), ("NCHAN", "1"), ("UTC_START", "2013-07-02-01:37:40"), ("OBS_OFFSET", "6400000000")] {
        assert_eq!(dada_key(&mut ev, &doc, key).as_deref(), Some(want), "header['{key}']");
    }

    // sample_meerkat.dada: data shape (14336, 2).
    let doc = open("dada/sample_meerkat.dada");
    let mut ev = Evaluator::new(formats::builtin("dada").unwrap());
    let data = child(&mut ev, &doc, &[], "data").unwrap();
    let samples = step(&data, 0);
    let shape = ev.table_shape(&doc, &samples).unwrap().unwrap();
    assert_eq!((shape.columns, ev.node(&doc, &samples).unwrap().child_count / 2), (Some(2), 14336), "meerkat shape (14336, 2)");
    // test_meerkat_header: sample_shape (2, 1).
    assert_eq!(dada_key(&mut ev, &doc, "NPOL").as_deref(), Some("2"), "meerkat NPOL");
    assert_eq!(dada_key(&mut ev, &doc, "NCHAN").as_deref(), Some("1"), "meerkat NCHAN");

    // sample_mkbf.dada, TestMKBF.test_header: NPOL 2, NCHAN 1024. test_data
    // reads one heap of (2, 1024, 256) complex samples.
    let doc = open("dada/sample_mkbf.dada");
    let mut ev = Evaluator::new(formats::builtin("dada").unwrap());
    assert_eq!(dada_key(&mut ev, &doc, "NPOL").as_deref(), Some("2"), "MKBF header['NPOL']");
    assert_eq!(dada_key(&mut ev, &doc, "NCHAN").as_deref(), Some("1024"), "MKBF header['NCHAN']");
    // test_data reads the data from byte 4096 to the end.
    let data = child(&mut ev, &doc, &[], "data").unwrap();
    let node = ev.node(&doc, &data).unwrap();
    assert_eq!((node.offset_bits / 8, node.size_bits / 8), (4096, 1_052_672 - 4096), "MKBF data from 4096");
}

/// The value of a PSRDADA header key, as its bytes, or None if no line has it.
fn dada_key(ev: &mut Evaluator, doc: &Doc, key: &str) -> Option<String> {
    let lines = child(ev, doc, &[], "lines")?;
    let n = ev.node(doc, &lines).unwrap().child_count as usize;
    (0..n).find_map(|i| {
        let at = step(&lines, i);
        let k = child(ev, doc, &at, "key")?;
        if value_text(ev, doc, &k) != key {
            return None;
        }
        let v = child(ev, doc, &at, "value")?;
        let node = ev.node(doc, &v).unwrap();
        let mut bytes = vec![0u8; (node.size_bits / 8) as usize];
        assert!(doc.read_bytes(node.offset_bits / 8, &mut bytes).is_empty());
        Some(String::from_utf8(bytes).unwrap())
    })
}

// ------------------------------------------------------------------ both

/// Read every file a reference names from `dir`, each with the reader its
/// extension asks for. Returns how many facts were checked.
fn check_all(dir: &Path, facts: &BTreeMap<String, Vec<Fact>>, wrong: &mut Vec<String>) -> usize {
    let mut checked = 0;
    for (file, facts) in facts {
        let path = dir.join(file);
        let Ok(bytes) = std::fs::read(&path) else {
            wrong.push(format!("{file}: in the reference and not in {}", dir.display()));
            continue;
        };
        let doc = Document::new(MemSource(bytes));
        let n = match path.extension().and_then(|e| e.to_str()) {
            Some("sf") => check_psrfits(&doc, facts, file, wrong),
            Some("h5") => check_h5(&doc, facts, file, wrong),
            Some("fil") => check_fil(&doc, facts, file, wrong),
            Some("raw") => check_raw(&doc, facts, file, wrong),
            Some("vdif") => check_vdif(&doc, facts, file, wrong),
            Some("dada") => check_dada(&doc, facts, file, wrong),
            other => panic!("{file}: no check for a {other:?} file"),
        };
        eprintln!("{file}: {n} facts");
        checked += n;
    }
    checked
}

/// The small files in the sample collection.
#[test]
fn the_collections_radio_files_read_as_independent_readers_read_them() {
    let Some(root) = qubero_samples::root() else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    let facts = reference(include_str!("fixtures/radio/reference.tsv"));
    // A collection from before these files were added has none of them.
    let Some(root) = qubero_samples::roots().into_iter().find(|r| facts.keys().any(|f| r.join(f).exists())).or(Some(root)) else { return };
    if !facts.keys().any(|f| root.join(f).exists()) {
        eprintln!("skipped: {} has none of the radio samples", root.display());
        return;
    }
    let mut wrong = Vec::new();
    let checked = check_all(&root, &facts, &mut wrong);
    assert!(wrong.is_empty(), "{} of {checked} facts differ:\n{}", wrong.len(), wrong.join("\n"));
}

fn extras() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("QUBERO_RADIO") {
        return Some(PathBuf::from(p));
    }
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join("qubero2-extras").join("radio")).find(|p| p.join("radio_reference.tsv").exists())
}

/// Whole observations, where the folder that holds them is on this machine.
#[test]
fn whole_observations_read_as_independent_readers_read_them() {
    let Some(dir) = extras() else {
        eprintln!("skipped: no qubero2-extras/radio beside the checkout, and QUBERO_RADIO is not set");
        return;
    };
    let text = std::fs::read_to_string(dir.join("radio_reference.tsv")).expect("radio_reference.tsv");
    let mut wrong = Vec::new();
    let checked = check_all(&dir, &reference(&text), &mut wrong);
    assert!(wrong.is_empty(), "{} of {checked} facts differ:\n{}", wrong.len(), wrong.join("\n"));
}
