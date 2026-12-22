//! HDF5 datasets whose values are in external files, read against h5py.
//!
//! `tools/hdf5_external_reference.py` writes the reference,
//! `tests/fixtures/hdf5_external/reference.tsv`: one fact a line, whose kinds
//! its module doc lists. The files are in the sample collection:
//!
//! - `lofar/`, two LOFAR beamformed observations from the examples of the DAL
//!   library. Each is an HDF5 file and a `.raw` file with its samples, which is
//!   cut far shorter than the dataset's shape says.
//! - `hdf5/external-two-files/`, made by the collection's
//!   `tools/make_hdf5_external_samples.py`: one dataset in two files, with a row
//!   and a value that start in the first file and end in the second. The ZIP
//!   beside it is the one the web app builds of that folder.
//! - `hdf5/external-two-folders.zip`, made by `make_hdf5_external_folders.py`
//!   there: two folders with an HDF5 file each, whose datasets' values count up
//!   from a number. That script's doc says what is unusual about each dataset.
//!
//! Each HDF5 file is read on its own, which gives the message and the shape,
//! and in a ZIP of its folder, which gives the values too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, KindWalk, Value};
use qubero_core::formats::{self, h5ad};
use qubero_core::source::MemSource;

type Doc = Document<MemSource>;

struct Fact {
    kind: String,
    at: String,
    value: String,
}

/// The reference, by HDF5 file.
fn reference() -> BTreeMap<String, Vec<Fact>> {
    let mut out: BTreeMap<String, Vec<Fact>> = BTreeMap::new();
    for line in include_str!("fixtures/hdf5_external/reference.tsv").lines().filter(|l| !l.starts_with('#')) {
        let [kind, file, at, value] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("bad line {line}") };
        out.entry(file.into()).or_default().push(Fact { kind: kind.into(), at: at.into(), value: value.into() });
    }
    out
}

/// The collection, when it has these files.
fn collection() -> Option<PathBuf> {
    let found = qubero_samples::roots().into_iter().find(|r| r.join("hdf5/external-two-files").exists() && r.join("lofar").exists());
    if found.is_none() {
        eprintln!("skipped: no sample collection with lofar/ and hdf5/external-two-files/");
    }
    found
}

/// A ZIP of the folder `dir` that stores every file, named `dir/file`.
/// `hdf5_first` is the order the web app writes them in; without it they are
/// in reverse, which in every one of these folders puts a file of values
/// before the HDF5 file it is for.
fn zip_of(dir: &Path, hdf5_first: bool) -> Vec<u8> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort_by_key(|p| (hdf5_first && p.extension().is_none_or(|e| e != "h5"), p.clone()));
    if !hdf5_first {
        files.reverse();
        files.sort_by_key(|p| p.extension().is_some_and(|e| e == "h5"));
    }
    let named = |path: &PathBuf| format!("{}/{}", dir.file_name().unwrap().to_string_lossy(), path.file_name().unwrap().to_string_lossy());
    zip_files(&files.iter().map(|p| (named(p), std::fs::read(p).unwrap())).collect::<Vec<_>>())
}

/// A ZIP that stores these files, in this order.
fn zip_files(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut shared = [20u16, 0x0800, 0, 0, 0x21].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        for v in [0, data.len() as u32, data.len() as u32] {
            shared.extend_from_slice(&v.to_le_bytes());
        }
        shared.extend_from_slice(&(name.len() as u16).to_le_bytes());
        shared.extend_from_slice(&[0, 0]);
        directory.extend_from_slice(b"PK\x01\x02\x14\x00");
        directory.extend_from_slice(&shared);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&(out.len() as u32).to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&[&b"PK\x03\x04"[..], &shared, name.as_bytes(), data].concat());
    }
    let at = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    for v in [files.len() as u16; 2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn open(bytes: Vec<u8>, template: &str) -> (Evaluator, Doc) {
    let len = bytes.len();
    let head = &bytes[..len.min(formats::SNIFF_WINDOW)];
    let tail = &bytes[len.saturating_sub(formats::SNIFF_TAIL_WINDOW)..];
    assert_eq!(formats::sniff_ends(head, tail, len as u64), Some(template));
    (Evaluator::new(formats::builtin(template).unwrap()), Document::new(MemSource(bytes)))
}

fn child(ev: &mut Evaluator, doc: &Doc, at: &[usize], names: &[&str]) -> Vec<usize> {
    let mut at = at.to_vec();
    for name in names {
        at = match name.parse() {
            Ok(i) => [&at[..], &[i]].concat(),
            Err(_) => ev.child_named(doc, &at, name).unwrap().unwrap_or_else(|| panic!("no {name} under {at:?}")),
        };
        let kind = ev.node(doc, &at).unwrap().type_name;
        if kind.starts_with("at ") || kind.starts_with("joined ") {
            at.push(0);
        }
    }
    at
}

fn value(ev: &mut Evaluator, doc: &Doc, at: &[usize]) -> Value {
    ev.node(doc, at).unwrap_or_else(|e| panic!("{at:?}: {e:?}")).value
}

fn int(ev: &mut Evaluator, doc: &Doc, at: &[usize], names: &[&str]) -> i128 {
    let at = child(ev, doc, at, names);
    value(ev, doc, &at).as_int().unwrap_or_else(|| panic!("{names:?} is not a number"))
}

fn text(ev: &mut Evaluator, doc: &Doc, at: &[usize], names: &[&str]) -> String {
    let at = child(ev, doc, at, names);
    match value(ev, doc, &at) {
        Value::Str(s) => s,
        other => panic!("{names:?} holds {other:?}"),
    }
}

/// The first node of the type `kind` at `at` or below it.
fn find(ev: &mut Evaluator, doc: &Doc, at: &[usize], kind: &str, depth: usize) -> Option<Vec<usize>> {
    let node = ev.node(doc, at).unwrap();
    if node.type_name == kind {
        return Some(at.to_vec());
    }
    if depth == 0 || node.child_count > 100 {
        return None;
    }
    (0..node.child_count as usize).find_map(|i| find(ev, doc, &[at, &[i]].concat(), kind, depth - 1))
}

/// One element, as the number its type holds: a node gives an `f32` in the
/// fewest digits that read back as it.
fn element(ev: &mut Evaluator, doc: &Doc, at: &[usize]) -> f64 {
    match value(ev, doc, at) {
        Value::Float(v) => (v as f32) as f64,
        other => other.as_int().unwrap_or_else(|| panic!("{at:?} holds {other:?}")) as f64,
    }
}

/// What one HDF5 file's facts come to, read with the dataset's object header
/// at `header`. `base` is where the HDF5 file starts, and `folder` says whether
/// the files with the values are there.
fn check(ev: &mut Evaluator, doc: &Doc, header: &[usize], base: u64, folder: bool, facts: &[Fact]) -> (usize, Vec<String>) {
    let message = find(ev, doc, header, "ExternalFiles", 8).expect("the message");
    let storage = find(ev, doc, header, "ExternalStorage", 8).expect("the layout's external storage");
    let mut wrong = Vec::new();
    let mut checked = 0;
    // Where the rows are, the run of their elements, and how many elements a row
    // has. A dataset in several files has its rows one level further in.
    let (mut within, mut run, mut columns) = (Vec::new(), Vec::new(), 0);
    if folder {
        within = child(ev, doc, &storage, &["values"]);
        if ev.child_named(doc, &within, "joined").unwrap().is_some() {
            within = child(ev, doc, &within, &["joined"]);
        }
        run = child(ev, doc, &within, &["rows", "elements"]);
        columns = ev.table_shape(doc, &run).unwrap().expect("a table").columns.unwrap() as usize;
    }
    for fact in facts {
        let at: Vec<usize> = fact.at.split(',').skip(1).map(|n| n.parse().unwrap()).collect();
        let got = match fact.kind.as_str() {
            "message" => {
                let place = ev.node(doc, &message).unwrap().offset_bits / 8 - base;
                let of = |ev: &mut Evaluator, name: &str| int(ev, doc, &message, &[name]);
                format!("{place},{},{},{},{}", of(ev, "version"), of(ev, "allocated_slots"), of(ev, "used_slots"), of(ev, "heap_address"))
            }
            "slot" => {
                let slot = at[0].to_string();
                let of = |ev: &mut Evaluator, name: &str| int(ev, doc, &message, &["files", &slot, name]);
                let name = text(ev, doc, &message, &["files", &slot, "name"]);
                // The layout names the same file.
                let named = match int(ev, doc, &message, &["used_slots"]) {
                    1 => text(ev, doc, &storage, &["file"]),
                    _ => text(ev, doc, &storage, &["files", &slot]),
                };
                assert_eq!(named, name);
                format!("{name},{},{}", of(ev, "offset"), of(ev, "size"))
            }
            "shape" => {
                let space = find(ev, doc, header, "Dataspace", 8).expect("the dataspace");
                let count = int(ev, doc, &space, &["dimensionality"]);
                (0..count).map(|i| int(ev, doc, &space, &["dimensions", &i.to_string()]).to_string()).collect::<Vec<_>>().join(",")
            }
            // The rest is in the other files.
            _ if !folder => continue,
            "type" => {
                match ev.node(doc, &run).unwrap().type_name.as_str() {
                    "f32 be[]" => ">f4".into(),
                    "i16 le[]" => "<i2".into(),
                    other => other.to_string(),
                }
            }
            "there" => {
                let rows = ev.node(doc, &run).unwrap().child_count as usize / columns;
                let part = match ev.child_named(doc, &within, "part_row").unwrap() {
                    Some(_) => {
                        let at = child(ev, doc, &within, &["part_row"]);
                        ev.node(doc, &at).unwrap().size_bits / 8
                    }
                    None => 0,
                };
                format!("{rows},{part},{}", int(ev, doc, &storage, &["values", "unread_bytes"]))
            }
            "value" => {
                let got = element(ev, doc, &[&run[..], &[at[0] * columns + at[1]]].concat());
                if got == fact.value.parse::<f64>().unwrap() { fact.value.clone() } else { got.to_string() }
            }
            "sum" => {
                let got: f64 = (0..columns).fold(0.0, |sum, c| sum + element(ev, doc, &[&run[..], &[at[0] * columns + c]].concat()));
                if got == fact.value.parse::<f64>().unwrap() { fact.value.clone() } else { got.to_string() }
            }
            other => panic!("no check for a {other} fact"),
        };
        checked += 1;
        if got != fact.value {
            wrong.push(format!("{} at {}: {got}, and h5py has {}", fact.kind, fact.at, fact.value));
        }
    }
    (checked, wrong)
}

/// The dataset the facts are about, among the objects of the document. A folder
/// with several HDF5 files has each file's objects under the file's name.
fn dataset(ev: &mut Evaluator, doc: &Doc, file: &str, name: &str) -> h5ad::Object {
    let found = h5ad::contents(ev, doc).unwrap();
    let under = format!("/{}{name}", file.rsplit('/').next().unwrap());
    found.objects.into_iter().find(|o| o.name == name || o.name == under).unwrap_or_else(|| panic!("{file} has no {name}"))
}

fn dataset_name(facts: &[Fact]) -> &str {
    facts[0].at.split(',').next().unwrap()
}

#[test]
fn an_hdf5_file_says_which_external_files_it_has() {
    let Some(root) = collection() else { return };
    let mut checked = 0;
    for (file, facts) in &reference() {
        let (mut ev, doc) = open(std::fs::read(root.join(file)).unwrap(), "hdf5");
        let object = dataset(&mut ev, &doc, file, dataset_name(facts));
        let h5ad::Storage::External { count, files, .. } = &object.storage else { panic!("{file}: {:?}", object.storage) };
        assert_eq!(*count as usize, files.len());
        assert_eq!(files.len(), facts.iter().filter(|f| f.kind == "slot").count());
        let (n, wrong) = check(&mut ev, &doc, &object.path, 0, false, facts);
        assert!(wrong.is_empty(), "{file}: {wrong:#?}");
        eprintln!("{file}: {n} facts");
        checked += n;
    }
    assert_eq!(checked, 10);
}

#[test]
fn a_folder_s_values_are_the_ones_h5py_reads() {
    let Some(root) = collection() else { return };
    for hdf5_first in [true, false] {
        let mut checked = 0;
        for (file, facts) in &reference() {
            let zip = zip_of(root.join(file).parent().unwrap(), hdf5_first);
            checked += check_zip(zip, file, facts);
        }
        assert_eq!(checked, 600);
    }
}

fn check_zip(zip: Vec<u8>, file: &str, facts: &[Fact]) -> usize {
    let h5 = file.rsplit('/').next().unwrap();
    let base = zip.windows(h5.len()).position(|w| w == h5.as_bytes()).expect("the entry") + h5.len();
    let (mut ev, doc) = open(zip, "hdf5zip");
    let object = dataset(&mut ev, &doc, file, dataset_name(facts));
    let (n, wrong) = check(&mut ev, &doc, &object.path, base as u64, true, facts);
    assert!(wrong.is_empty(), "{file}: {} of {n} facts differ: {:#?}", wrong.len(), &wrong[..wrong.len().min(20)]);
    eprintln!("{file}: {n} facts from the folder");
    n
}

/// The ZIP in the collection, which the web app's own code built.
#[test]
fn a_zip_the_web_app_built_reads_the_same() {
    let Some(root) = collection() else { return };
    let file = "hdf5/external-two-files/scan.h5";
    let zip = std::fs::read(root.join("hdf5/external-two-files.zip")).unwrap();
    assert_eq!(check_zip(zip, file, &reference()[file]), 356);
}

/// The files of a ZIP that stores them, in the order they are in it.
fn unzipped(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut at) = (Vec::new(), 0);
    while zip[at..].starts_with(b"PK\x03\x04") {
        let half = |i: usize| u16::from_le_bytes([zip[at + i], zip[at + i + 1]]) as usize;
        let size = u32::from_le_bytes(zip[at + 18..at + 22].try_into().unwrap()) as usize;
        let name = at + 30;
        let data = name + half(26) + half(28);
        out.push((String::from_utf8(zip[name..name + half(26)].to_vec()).unwrap(), zip[data..data + size].to_vec()));
        at = data + size;
    }
    out
}

/// The collection's ZIP of two folders, or nothing when it is not there.
fn two_folders() -> Option<Vec<u8>> {
    std::fs::read(collection()?.join("hdf5/external-two-folders.zip")).map_err(|e| eprintln!("skipped: no hdf5/external-two-folders.zip: {e}")).ok()
}

/// The numbers of the run `at`, and how many columns its table has.
fn numbers(ev: &mut Evaluator, doc: &Doc, at: &[usize]) -> (Vec<f64>, u64) {
    let columns = ev.table_shape(doc, at).unwrap().expect("a table").columns.unwrap();
    let count = ev.node(doc, at).unwrap().child_count as usize;
    ((0..count).map(|i| element(ev, doc, &[at, &[i]].concat())).collect(), columns)
}

/// Each dataset has its own file's values, wherever in its object header the
/// messages about it are and whatever size it was made with. Two folders have
/// an external file of the same name.
#[test]
fn datasets_in_two_folders_have_their_own_files_values() {
    let Some(zip) = two_folders() else { return };
    let files = unzipped(&zip);
    // The HDF5 files last, and one of them between the other's files.
    let mut backwards = files.clone();
    backwards.reverse();
    let mut between = files.clone();
    let second = between.remove(1);
    between.insert(4, second);
    let count_up = |first: u32, rows: u32, columns: u32| (first..first + rows * columns).map(f64::from).collect::<Vec<_>>();
    for (order, zip) in [("as it is", zip), ("backwards", zip_files(&backwards)), ("between", zip_files(&between))] {
        let (mut ev, doc) = open(zip, "hdf5zip");
        let found = h5ad::contents(&mut ev, &doc).unwrap();
        for (run, name, first, rows, columns, storages) in [
            ("run1", "counts", 0, 4, 3, 1),
            ("run1", "six", 100, 6, 4, 6),
            ("run1", "attributes", 200, 6, 4, 1),
            ("run1", "grown", 300, 10, 3, 1),
            ("run1", "shortened", 400, 2, 3, 1),
            ("run2", "counts", 1000, 4, 3, 1),
            ("run2", "eight", 1100, 8, 4, 8),
        ] {
            let object = found.objects.iter().find(|o| o.name.contains(run) && o.name.ends_with(&format!("/{name}"))).unwrap_or_else(|| panic!("no {run} {name}"));
            let h5ad::Storage::External { count, bytes, .. } = object.storage else { panic!("{run} {name}: {:?}", object.storage) };
            let width = if storages > 1 || name == "attributes" { 4 } else { 2 };
            assert_eq!((count, bytes), (storages, u64::from(rows * columns * width)), "{run} {name}");
            // Up to 14 levels down, for a layout message in a second block.
            let storage = find(&mut ev, &doc, &object.path, "ExternalStorage", 14).expect("the layout's external storage");
            let mut values = child(&mut ev, &doc, &storage, &["values"]);
            for note in ["missing_file", "unread_bytes"] {
                assert_eq!(ev.child_named(&doc, &values, note).unwrap(), None, "{run} {name} {order}");
            }
            if storages > 1 {
                values = child(&mut ev, &doc, &values, &["joined"]);
            }
            let run_of = child(&mut ev, &doc, &values, &["rows", "elements"]);
            let got = numbers(&mut ev, &doc, &run_of);
            assert_eq!(got, (count_up(first, rows, columns), columns as u64), "{run} {name} {order}");
        }
    }
}

/// An attribute can move a dataset's datatype to the second block of its object
/// header, after the layout message that needs it.
#[test]
fn a_dataset_with_attributes_keeps_its_type() {
    let Some(zip) = two_folders() else { return };
    let (_, alone) = unzipped(&zip).into_iter().find(|(name, _)| name.ends_with("run1/scan.h5")).unwrap();
    let (mut ev, doc) = open(alone, "hdf5");
    let object = h5ad::contents(&mut ev, &doc).unwrap().objects.into_iter().find(|o| o.name == "/inside").unwrap();
    let storage = find(&mut ev, &doc, &object.path, "Contiguous", 14).expect("the layout's storage");
    let run = child(&mut ev, &doc, &storage, &["data", "elements"]);
    assert_eq!(ev.node(&doc, &run).unwrap().type_name, "f32 le[]");
    let count = ev.node(&doc, &run).unwrap().child_count as usize;
    let got: Vec<f64> = (0..count).map(|i| element(&mut ev, &doc, &[&run[..], &[i]].concat())).collect();
    assert_eq!(got, (500..512).map(f64::from).collect::<Vec<_>>());
}

/// Every byte of a folder is counted once: the archive's own reading of an
/// entry is a second reading of bytes the HDF5 file and its values have, and
/// `kinds_real` picks a template by a file's first bytes, which is not always
/// enough to pick this one.
#[test]
fn a_folder_s_bytes_are_counted_once() {
    let Some(root) = collection() else { return };
    for dir in ["lofar", "hdf5/external-two-files"] {
        let zip = zip_of(&root.join(dir), true);
        let bits = zip.len() as u64 * 8;
        let (mut ev, doc) = open(zip, "hdf5zip");
        ev.set_slice(Some(5_000));
        let mut walk = KindWalk::new(bits);
        let out = loop {
            ev.begin_slice();
            let out = ev.kind_totals_step(&doc, &mut walk).unwrap();
            if out.done {
                break out;
            }
        };
        let sum: u64 = out.totals.iter().map(|t| t.bits).sum();
        assert_eq!(sum, out.covered_bits, "{dir}");
        assert!(out.reached_bits <= bits && out.covered_bits + out.unmapped_bits <= out.reached_bits, "{dir}: {} covered and {} unmapped of {}, in {bits}", out.covered_bits, out.unmapped_bits, out.reached_bits);
        eprintln!("{dir}: {}% of {} bytes covered", out.covered_bits * 100 / bits, bits / 8);
    }
}

/// A byte of a `.raw` file in the archive leads to the value it is part of,
/// which is what a click in the hex view asks.
#[test]
fn a_byte_of_an_external_file_leads_to_its_value() {
    let Some(root) = collection() else { return };
    let zip = zip_of(&root.join("lofar"), true);
    let raws = ["L30042_SAP000_B000_S0_P000_bf.raw", "L63876_SAP000_B000_S0_P000_bf.raw"].map(|name| {
        let raw = std::fs::read(root.join("lofar").join(name)).unwrap();
        let at = (0..zip.len()).find(|i| zip[*i..].starts_with(&raw)).unwrap();
        (name, raw, at)
    });
    let (mut ev, doc) = open(zip, "hdf5zip");
    for (name, raw, at) in raws {
        for value in [0, 1, 1000, 3839] {
            // The third byte of the four.
            let path = ev.locate(&doc, (at + value * 4 + 2) as u64 * 8).unwrap();
            assert_eq!(ev.node(&doc, &path).unwrap().offset_bits as usize, (at + value * 4) * 8, "{name}");
            let want = f32::from_be_bytes(raw[value * 4..value * 4 + 4].try_into().unwrap());
            assert_eq!(element(&mut ev, &doc, &path), want as f64, "{name}, value {value}");
        }
    }
}

/// Bytes that belong to no field of the HDF5 file, such as the unused end of a
/// symbol table, are its ZIP entry's `data`. That entry is only as long as the
/// unused bytes, so the Fields column names every field after them.
#[test]
fn a_folder_s_hdf5_file_has_the_same_fields_as_the_file_alone() {
    let Some(root) = collection() else { return };
    let mut cases: Vec<(String, Vec<u8>, Vec<u8>)> = Vec::new();
    for (dir, file) in [("hdf5/external-two-files", "scan.h5"), ("lofar", "L30042_SAP000_B000_S0_P000_bf.h5")] {
        cases.push((file.into(), zip_of(&root.join(dir), true), std::fs::read(root.join(dir).join(file)).unwrap()));
    }
    // An archive of many small records, which a plain ZIP shows as one entry.
    if let Some(zip) = two_folders() {
        cases.extend(unzipped(&zip).into_iter().filter(|(name, _)| name.ends_with(".h5")).map(|(name, alone)| (name, zip.clone(), alone)));
    }
    for (file, zip, alone) in cases {
        let base = (0..zip.len()).find(|i| zip[*i..].starts_with(&alone)).unwrap() as u64;
        let len = alone.len() as u64;
        let (mut one, one_doc) = open(alone, "hdf5");
        let (mut all, all_doc) = open(zip, "hdf5zip");
        let mut compared = 0;
        // A screenful of the hex view at a time, which is how the app asks. A
        // field that starts before the screenful is left to the one before it.
        for from in (0..len).step_by(768) {
            let to = (from + 768).min(len);
            let named = |ev: &mut Evaluator, doc: &Doc, base: u64| -> Vec<(u64, u64, String)> {
                let spans = ev.spans(doc, (base + from) * 8, (base + to) * 8, 4000).unwrap();
                spans
                    .into_iter()
                    .filter(|s| !s.gap && s.size_bits > 0 && s.offset_bits >= (base + from) * 8)
                    .map(|s| (s.offset_bits - base * 8, s.size_bits, s.name))
                    .collect()
            };
            let want = named(&mut one, &one_doc, 0);
            let got = named(&mut all, &all_doc, base);
            for field in &want {
                assert!(got.contains(field), "{file}: {field:?} of the file alone is missing from the folder, bytes {from} to {to}");
            }
            compared += want.len();
        }
        assert!(compared > 100, "{file}: only {compared} fields compared");
    }
}

/// The datasets with their values in other files, as h5py lists them, found
/// from the bytes of the file. `stack-latest.h5` has HDF5 2.0's version of a
/// list of mappings, and `/copy` in both takes its values from the same file.
#[test]
fn the_datasets_with_values_in_other_files_are_counted() {
    let Some(root) = collection() else { return };
    let parts = ["part-0.h5", "part-1.h5", "part-2.h5"];
    let cases: [(&str, usize, &[&str], usize, &[&str]); 8] = [
        ("hdf5/external-two-files/scan.h5", 1, &["a-first.dat", "b-second.dat"], 0, &[]),
        ("lofar/L30042_SAP000_B000_S0_P000_bf.h5", 1, &["L30042_SAP000_B000_S0_P000_bf.raw"], 0, &[]),
        ("lofar/L63876_SAP000_B000_S0_P000_bf.h5", 1, &["L63876_SAP000_B000_S0_P000_bf.raw"], 0, &[]),
        ("hdf5/virtual-datasets/stack.h5", 0, &[], 2, &parts),
        ("hdf5/virtual-datasets/stack-latest.h5", 0, &[], 2, &parts),
        ("hdf5/virtual-datasets/growing.h5", 0, &[], 1, &["part-%b.h5"]),
        ("hdf5/virtual-datasets/part-0.h5", 0, &[], 0, &[]),
        ("hdf5/groups-and-datasets.h5", 0, &[], 0, &[]),
    ];
    for (name, external, external_files, virtual_, source_files) in cases {
        let Ok(file) = std::fs::read(root.join(name)) else {
            eprintln!("skipped: no {name}");
            continue;
        };
        let found = formats::hdf5_other_files(&file);
        let names = |found: &formats::OtherFiles| found.files.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect::<Vec<_>>();
        assert_eq!((found.external.datasets, names(&found.external)), (external, external_files.iter().map(|n| n.to_string()).collect()), "{name}");
        assert_eq!((found.virtual_.datasets, names(&found.virtual_)), (virtual_, source_files.iter().map(|n| n.to_string()).collect()), "{name}");
    }
}
