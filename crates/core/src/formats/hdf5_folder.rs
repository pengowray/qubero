//! A folder with HDF5 files and the external files their datasets' values are
//! in, opened as a ZIP whose entries are stored.
//!
//! An HDF5 dataset with external storage has its values in files that have no
//! header (see [`super::hdf5_external`]), so neither file can be read alone:
//! the HDF5 file has the shape and the element type, and the external file has
//! the numbers. Opened together as one archive they share one space, and the
//! name in the HDF5 file leads to the entry of that name.
//!
//! The archive's records read as any archive's do. After them, `hdf5_files`
//! places each HDF5 file at its entry's bytes, with an origin of its own,
//! because an address in an HDF5 file counts from the start of that file. The
//! HDF5 template is the one a lone `.h5` file has, with one named type
//! replaced: [`EXTERNAL_STORAGE`], which here has the values as well as the
//! files' names.
//!
//! **Which entry is the external file.** HDF5 opens a relative name from the
//! working directory, and a file written with an absolute name is usually
//! moved later. So the name is looked for relative to the HDF5 file's own
//! folder, and then by its last part in that folder.
//!
//! **What is read.** The dataset is its slots' byte ranges one after another,
//! each as long as the slot's size field says. HDF5 fills in zeros where a
//! file is shorter than its slot. This template reads as far as the files have
//! bytes and shows the last part of a row as bytes, so that a value on screen
//! is always a value in a file. A dataset in one file is placed at that file's
//! bytes; a dataset in several is joined, since a row can start in one file and
//! end in the next.
//!
//! An entry has to be stored to be read, and a folder opened in Qubero always
//! is. In an archive some other program compressed, an external file that is
//! compressed is named and not read.

use std::sync::Arc;

use super::hdf5::{elements, hdf5_part, Described};
use super::hdf5_external::{external_storage, EXTERNAL_STORAGE};
use super::zipentries::{entries, entries_of, Entry};
use crate::eval::{Descriptions, R};
use crate::template::{Built, Expr as E, KeyPart, KeyValue, SchemaBuilder, Step, TableShape, Template, Ty as T};

/// The schema kind of the node that lists the HDF5 files.
const FILES: &str = "hdf5 files in a zip";

/// The schema kind of one dataset's values.
const VALUES: &str = "hdf5 external values";

/// The archive's records. Not called `records`, because a version 2 b-tree node
/// has a field of that name, and a dataset can be found through one: a search
/// outwards from the dataset would stop there.
const RECORDS: &str = "zip_records";

/// The field with the HDF5 files, one field for each.
pub(super) const HDF5_FILES: &str = "hdf5_files";

/// The named type of an HDF5 file placed in the archive.
const HDF5_FILE: &str = "Hdf5File";

const SIGNATURE: &[u8] = b"\x89HDF\r\n\x1a\n";

/// The classes of datatype whose elements are plain numbers.
const NUMBERS: [i128; 2] = [0, 1];

/// A folder of HDF5 files and their external files, as a ZIP: the archive's
/// records, and the HDF5 files.
pub fn hdf5_zip() -> Template {
    let hdf5 = hdf5_part();
    let root = T::structure(
        "Hdf5Zip",
        vec![
            (RECORDS, super::zip::records(true)),
            (HDF5_FILES, T::schema(FILES, vec![Step::field(RECORDS), Step::each()], vec![KeyPart::TextLit("HDF5".into())])),
        ],
    )
    .field_unfolded(RECORDS);
    Template::new("hdf5zip", root)
        .with_part(&hdf5)
        .with_type(HDF5_FILE, hdf5.root)
        .with_type(EXTERNAL_STORAGE, external_storage(Some(values())))
        .with_schema(FILES, Arc::new(Files))
        .with_schema(VALUES, Arc::new(Values))
}

/// The builder for [`FILES`].
#[derive(Debug)]
struct Files;

impl SchemaBuilder for Files {
    fn build(&self, _key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
        let mut names = Vec::new();
        let mut from = Vec::new();
        for e in entries(table)? {
            let whole = e.stored() && !e.encrypted() && e.len >= SIGNATURE.len() as i128;
            // The signature is just after the entry's header, which has been
            // read already, so this asks for no other part of the archive.
            if whole && table.bytes(e.at as u64, SIGNATURE.len() as u64)? == SIGNATURE {
                names.push((format!("file_{}", names.len()), e.index(), e.len));
                from.push(Some(e.record));
            }
        }
        let place = |&(_, record, len): &(String, usize, i128)| {
            T::at_space(E::entry_of(&[RECORDS], entry_name(record)), T::sized(E::lit(len), T::origin(T::Named(HDF5_FILE.into()))))
        };
        let mut ty = T::structure("Hdf5Files", names.iter().map(|n| (n.0.as_str(), place(n))).collect());
        for (field, record, _) in &names {
            ty = ty.field_named_from(field, entry_name(*record));
        }
        Ok(Built { ty, from: None, members_from: from })
    }

    fn key_text(&self, _key: &[KeyValue]) -> String {
        "HDF5 files".to_string()
    }
}

/// The name of the archive's record `record`, as an expression.
fn entry_name(record: usize) -> E {
    E::elem_within(&[RECORDS], E::lit(record as i128), &["body", "name"])
}

/// The archive's records, as the first field of the template, and where a
/// record has the name of its file.
const ARCHIVE: usize = 0;
const NAME: [&str; 2] = ["body", "name"];

/// One dataset's values, built from its list of external files.
///
/// The key is the numbers of the layout and the datatype. Two datasets can have
/// the same ones: what tells them apart is the list the builder walks, since a
/// built type is kept for the list it came from.
fn values() -> T {
    let datatype = |name: &str| E::within(&["datatype", name]);
    let key = vec![
        KeyPart::Int(E::field("size")),
        KeyPart::Int(datatype("size")),
        KeyPart::Int(datatype("class")),
    ];
    T::schema(VALUES, vec![Step::field("list"), Step::field("files"), Step::each()], key)
}

/// The builder for [`VALUES`].
#[derive(Debug)]
struct Values;

/// A run of the dataset's bytes that is there to read, in one entry.
struct Piece {
    /// The entry, and where in it the run starts.
    record: usize,
    offset: i128,
    len: i128,
    /// Which slot of the list the run is, and that slot's node.
    slot: usize,
    from: Vec<usize>,
}

impl Piece {
    /// The run's bytes from `skip` on, `len` of them, read as `ty`.
    fn place(&self, skip: i128, len: i128, ty: T) -> T {
        T::at_space(E::entry_of(&[RECORDS], entry_name(self.record)).add(E::lit(self.offset + skip)), T::sized(E::lit(len), ty))
    }
}

/// Why the pieces end before the dataset does, when an external file could not
/// be read at all.
enum Stop {
    Missing(usize),
    Compressed(usize),
    Encrypted(usize),
}

impl SchemaBuilder for Values {
    fn build(&self, key: &[KeyValue], table: &mut dyn Descriptions) -> R<Built> {
        let number = |i: usize| key.get(i).and_then(KeyValue::as_int).unwrap_or(0);
        let (layout_size, width, class) = (number(0), number(1), number(2));
        let slots = table.records()?;
        let shape = dimensions(table, &slots)?;
        // A dataset in external files can be made longer or shorter after it is
        // created. The HDF5 library then writes the new shape and leaves the
        // layout message's size as it was, so the size is worked out from the
        // shape. A datatype this does not read has a size of 0.
        let counted = shape.iter().flatten().try_fold(width, |n, &d| n.checked_mul(d)).filter(|_| shape.is_some() && width > 0);
        let size = counted.unwrap_or(layout_size);
        let rows = shape.as_ref().and_then(|s| s.first().copied()).unwrap_or(1);
        let width = width.max(1);
        let (pieces, stop) = pieces(table, slots, size)?;
        let there: i128 = pieces.iter().map(|p| p.len).sum();
        // The dataset's size is its rows times the size of one row, so a size
        // that does not divide by the rows leaves the values as one column.
        let row = if rows > 0 && size % rows == 0 && size / rows % width == 0 { (size / rows).max(width) } else { width };
        let whole = there / row * row;
        let columns = row / width;
        let run = || {
            let run = elements(Described::Inside, E::lit(whole));
            match NUMBERS.contains(&class) || columns == 1 {
                true => run.field_table("elements", TableShape { columns: Some(E::lit(columns)), row_word: Some("row".into()), ..Default::default() }),
                false => run,
            }
        };
        let mut out: Vec<(&str, T, Option<Vec<usize>>)> = Vec::new();
        match pieces.as_slice() {
            [] => {}
            [one] => {
                if whole > 0 {
                    out.push(("rows", one.place(0, whole, run()), Some(one.from.clone())));
                }
                if whole < there {
                    out.push(("part_row", one.place(whole, there - whole, T::bytes(E::Remaining)), Some(one.from.clone())));
                }
            }
            several => {
                let names: Vec<String> = (0..several.len()).map(|i| format!("part_{i}")).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut parts = T::structure("ExternalParts", names.iter().zip(several).map(|(n, p)| (*n, p.place(0, p.len, T::bytes(E::Remaining)))).collect());
                for (name, piece) in names.iter().zip(several) {
                    parts = parts.field_named_from(name, slot_name(piece.slot));
                }
                let mut joined = Vec::new();
                if whole > 0 {
                    joined.push(("rows", T::sized(E::lit(whole), run())));
                }
                if whole < there {
                    joined.push(("part_row", T::bytes(E::Remaining)));
                }
                out.push(("parts", parts, None));
                out.push(("joined", T::stitched(vec![Step::field("parts"), Step::fields(&names)], None, Some(E::lit(there)), T::structure("JoinedParts", joined)), None));
            }
        }
        let stopped = match stop {
            None => None,
            Some(Stop::Missing(slot)) => Some(("missing_file", slot, MISSING_FILE)),
            Some(Stop::Compressed(slot)) => Some(("compressed_file", slot, COMPRESSED_FILE)),
            Some(Stop::Encrypted(slot)) => Some(("encrypted_file", slot, ENCRYPTED_FILE)),
        };
        if let Some((field, slot, _)) = stopped {
            out.push((field, T::computed_text(slot_name(slot)), None));
        }
        if there < size {
            out.push(("unread_bytes", T::computed(E::lit(size - there)), None));
        }
        let members_from = out.iter().map(|(_, _, from)| from.clone()).collect();
        let has = |name: &str| out.iter().any(|(n, _, _)| *n == name);
        let (part_row, unread) = (has("part_row"), has("unread_bytes"));
        let mut ty = T::structure("ExternalValues", out.into_iter().map(|(name, ty, _)| (name, ty)).collect());
        if part_row {
            ty = ty.field_doc("part_row", PART_ROW);
        }
        if let Some((field, _, why)) = stopped {
            ty = ty.field_doc(field, why);
        }
        if unread {
            ty = ty.field_doc("unread_bytes", UNREAD_BYTES);
        }
        Ok(Built { ty, from: None, members_from })
    }

    fn key_text(&self, _key: &[KeyValue]) -> String {
        "values in external files".to_string()
    }
}

/// The name the list of external files has in slot `slot`, as an expression.
fn slot_name(slot: usize) -> E {
    E::elem_within(&["list", "files"], E::lit(slot as i128), &["name"])
}

/// How long the dataset is in each dimension, from the copy of its dataspace
/// message beside the list of files. `slots` are the elements of that list.
fn dimensions(table: &mut dyn Descriptions, slots: &[Vec<usize>]) -> R<Option<Vec<i128>>> {
    let Some(first) = slots.first() else { return Ok(None) };
    // The structure with both is the nearest one the list can be found from.
    for up in 1..first.len() {
        let around = &first[..first.len() - up];
        if table.find(around, &["list", "files", "0"])?.as_ref() != Some(first) {
            continue;
        }
        let Some(dimensions) = table.find(around, &["dataspace", "dimensions"])? else { return Ok(None) };
        let mut out = Vec::new();
        for i in 0..table.count(&dimensions)? as usize {
            let Some(n) = table.int(&[dimensions.as_slice(), &[i]].concat())? else { return Ok(None) };
            out.push(n);
        }
        return Ok(Some(out));
    }
    Ok(None)
}

/// The bytes of the dataset that are in the archive, from its first byte to the
/// first one that is not there, and why they stop when a whole file is the
/// reason.
///
/// `slots` are the elements of the dataset's list of files, and `size` is how
/// many bytes the dataset is.
fn pieces(table: &mut dyn Descriptions, slots: Vec<Vec<usize>>, size: i128) -> R<(Vec<Piece>, Option<Stop>)> {
    let Some(first) = slots.first() else { return Ok((Vec::new(), None)) };
    let own = own_name(table, first)?;
    let mut out = Vec::new();
    let mut left = size;
    for (slot, at) in slots.into_iter().enumerate() {
        if left <= 0 {
            break;
        }
        let mut field = |name: &str| -> R<Option<Vec<usize>>> { table.find(&at, &[name]) };
        let (Some(name), Some(offset), Some(reserved)) = (field("name")?, field("offset")?, field("size")?) else { break };
        let name = table.text(&name)?;
        let offset = table.int(&offset)?.unwrap_or(0);
        // The library's "no limit" is all ones, which is more than any dataset
        // has left.
        let reserved = table.int(&reserved)?.unwrap_or(0).min(left);
        let Some(entry) = external_entry(table, &own, &name)? else {
            return Ok((out, Some(Stop::Missing(slot))));
        };
        if entry.encrypted() {
            return Ok((out, Some(Stop::Encrypted(slot))));
        }
        if !entry.stored() {
            return Ok((out, Some(Stop::Compressed(slot))));
        }
        let len = (entry.len - offset).clamp(0, reserved);
        if len > 0 {
            out.push(Piece { record: entry.index(), offset, len, slot, from: at });
        }
        // The next slot's bytes come after the whole of this slot's, so a file
        // that is short leaves a gap, and nothing is read past the gap.
        if len < reserved {
            break;
        }
        left -= reserved;
    }
    Ok((out, None))
}

/// The name in the archive of the HDF5 file that has the field at `path`, by
/// where the field is. Empty when no file of the archive has it.
fn own_name(table: &mut dyn Descriptions, path: &[usize]) -> R<String> {
    let at = table.node(path)?.offset_bits;
    // The records are in the order they are in the archive.
    let (mut before, mut end) = (0, table.count(&[ARCHIVE])? as usize);
    while before < end {
        let middle = before + (end - before) / 2;
        match table.node(&[ARCHIVE, middle])?.offset_bits <= at {
            true => before = middle + 1,
            false => end = middle,
        }
    }
    let Some(record) = before.checked_sub(1) else { return Ok(String::new()) };
    match table.find(&[ARCHIVE, record], &NAME)? {
        Some(name) => table.text(&name),
        None => Ok(String::new()),
    }
}

/// The entry that `name` means in the list of external files of the HDF5 file
/// called `own`: the name as a path from that file's folder, or else its last
/// part in that folder.
fn external_entry(table: &mut dyn Descriptions, own: &str, name: &str) -> R<Option<Entry>> {
    let own_path = own.replace('\\', "/");
    let dir = own_path.rfind('/').map_or("", |i| &own_path[..i]);
    let path = format!("{dir}/{}", name.replace('\\', "/"));
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let Some(leaf) = parts.last() else { return Ok(None) };
    let beside: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).chain([*leaf]).collect();
    for parts in [&parts, &beside] {
        // Written the way the archive writes the HDF5 file's own name.
        let mut path = parts.join(if own.contains('\\') { "\\" } else { "/" });
        if own_path.starts_with('/') {
            path.insert(0, own.chars().next().unwrap_or('/'));
        }
        if let Some(record) = table.labelled(&[ARCHIVE], &NAME, &path)? {
            return Ok(entries_of(table, vec![record])?.pop());
        }
    }
    Ok(None)
}

const PART_ROW: &str = "The bytes of an incomplete row. Only the first part of this row could be read from the external files.";
const MISSING_FILE: &str = "No file with this name was found in the HDF5 file's folder. To see the values in it, open a folder that contains the HDF5 file and all of its external files.";
const COMPRESSED_FILE: &str = "The values in this file can't be read because the file is compressed in the ZIP. Extract the ZIP, then open the extracted folder.";
const ENCRYPTED_FILE: &str = "The values in this file can't be read because the file is encrypted in the ZIP. Extract the ZIP with its password, then open the extracted folder.";
const UNREAD_BYTES: &str = "The number of bytes at the end of this dataset that were not read. If an external file is too short, HDF5 libraries return zeros for the missing values.";

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::super::hdf5::tests::int_at;
    use super::super::hdf5_external::tests::{external_file, Slot};
    use super::*;
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::formats::h5ad::{contents, holds_hdf5};
    use crate::formats::{sniff_ends, SNIFF_TAIL_WINDOW, SNIFF_WINDOW};
    use crate::source::{MemSource, Missing, Source};

    const NO_LIMIT: u64 = u64::MAX;

    /// One entry of an archive a test writes.
    struct File<'a> {
        name: &'a str,
        method: u16,
        flags: u16,
        data: &'a [u8],
        /// How long the entry says it is, when that is more than `data`.
        len: u64,
    }

    fn stored<'a>(name: &'a str, data: &'a [u8]) -> File<'a> {
        File { name, method: 0, flags: 0, data, len: data.len() as u64 }
    }

    /// The runs of an archive's bytes that were written, each with its offset,
    /// and the archive's length. Everything between them is zeros.
    fn sparse(files: &[File]) -> (Vec<(u64, Vec<u8>)>, u64) {
        let (mut runs, mut directory, mut at) = (Vec::new(), Vec::new(), 0u64);
        for f in files {
            // ZIP64 sizes when they are needed, as the web app writes them.
            let wide = f.len >= 0xffff_ffff;
            let short = if wide { 0xffff_ffff } else { f.len as u32 };
            let mut shared = Vec::new();
            for v in [20, f.flags, f.method, 0, 0x21] {
                shared.extend_from_slice(&v.to_le_bytes());
            }
            for v in [0, short, short] {
                shared.extend_from_slice(&v.to_le_bytes());
            }
            shared.extend_from_slice(&(f.name.len() as u16).to_le_bytes());
            let mut extra = Vec::new();
            if wide {
                extra.extend_from_slice(&[1, 0, 16, 0]);
                extra.extend_from_slice(&f.len.to_le_bytes());
                extra.extend_from_slice(&f.len.to_le_bytes());
            }
            shared.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            let mut local = [&b"PK\x03\x04"[..], &shared, f.name.as_bytes(), &extra].concat();
            directory.extend_from_slice(b"PK\x01\x02\x14\x00");
            directory.extend_from_slice(&shared);
            directory.extend_from_slice(&[0; 10]);
            directory.extend_from_slice(&u32::try_from(at).unwrap_or(0xffff_ffff).to_le_bytes());
            directory.extend_from_slice(f.name.as_bytes());
            directory.extend_from_slice(&extra);
            let header = local.len() as u64;
            local.extend_from_slice(f.data);
            runs.push((at, local));
            at += header + f.len;
        }
        let mut end = directory.clone();
        end.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        end.extend_from_slice(&(files.len() as u16).to_le_bytes());
        end.extend_from_slice(&(files.len() as u16).to_le_bytes());
        end.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        end.extend_from_slice(&u32::try_from(at).unwrap_or(0xffff_ffff).to_le_bytes());
        end.extend_from_slice(&[0, 0]);
        let len = at + end.len() as u64;
        runs.push((at, end));
        (runs, len)
    }

    fn zip(files: &[File]) -> Vec<u8> {
        let (runs, len) = sparse(files);
        let mut out = vec![0; len as usize];
        for (at, run) in runs {
            out[at as usize..at as usize + run.len()].copy_from_slice(&run);
        }
        out
    }

    fn sniffed(zip: &[u8]) -> Option<&'static str> {
        sniff_ends(&zip[..zip.len().min(SNIFF_WINDOW)], &zip[zip.len().saturating_sub(SNIFF_TAIL_WINDOW)..], zip.len() as u64)
    }

    /// The numbers of a dataset of `rows` rows of three, as `external_file`
    /// types them: 0, 1, 2 and so on.
    fn numbers(rows: u16) -> Vec<u8> {
        (0..rows * 3).flat_map(|v| v.to_le_bytes()).collect()
    }

    fn open(zip: Vec<u8>) -> (Evaluator, Document<MemSource>) {
        assert_eq!(sniffed(&zip), Some("hdf5zip"));
        (Evaluator::new(hdf5_zip()), Document::new(MemSource(zip)))
    }

    /// The node of the one dataset's values, in the archive's HDF5 file `file`.
    fn values_of<S: Source>(ev: &mut Evaluator, doc: &Document<S>, file: usize) -> Vec<usize> {
        let found = contents(ev, doc).unwrap();
        let mut datasets = found.objects.iter().filter(|o| o.name.ends_with("/alpha"));
        let at = datasets.nth(file).expect("the dataset").path.clone();
        descend(ev, doc, &at, &["messages", "3", "body", "body", "storage", "data", "values"])
    }

    fn descend<S: Source>(ev: &mut Evaluator, doc: &Document<S>, from: &[usize], names: &[&str]) -> Vec<usize> {
        let mut at = from.to_vec();
        for name in names {
            at = match name.parse() {
                Ok(i) => [&at[..], &[i]].concat(),
                Err(_) => ev.child_named(doc, &at, name).unwrap().unwrap_or_else(|| panic!("no {name}")),
            };
            if ev.node(doc, &at).unwrap().type_name.starts_with("at ") {
                at.push(0);
            }
        }
        at
    }

    /// What the values node has: its fields, by name.
    fn fields(ev: &mut Evaluator, doc: &Document<MemSource>, values: &[usize]) -> Vec<String> {
        ev.field_names(doc, values).unwrap().expect("a structure")
    }

    /// Every element of the list at `elements`.
    fn all(ev: &mut Evaluator, doc: &Document<MemSource>, elements: &[usize]) -> Vec<i128> {
        (0..ev.node(doc, elements).unwrap().child_count as usize).map(|i| int_at(ev, doc, &[elements, &[i]].concat())).collect()
    }

    fn folder(slots: &[Slot], files: &[(&str, &[u8])]) -> (Evaluator, Document<MemSource>) {
        let h5 = external_file(10, Some(slots));
        let mut entries = vec![stored("run/scan.h5", &h5)];
        entries.extend(files.iter().map(|(name, data)| stored(name, data)));
        open(zip(&entries))
    }

    #[test]
    fn whole_rows_are_a_table_and_the_rest_is_bytes() {
        // Seven bytes before the values, and then five whole rows and one byte.
        let raw = [&[0xee; 7][..], &numbers(5), &[0x55]].concat();
        let (mut ev, doc) = folder(&[("scan.raw", 7, NO_LIMIT)], &[("run/scan.raw", &raw)]);
        assert!(holds_hdf5(&mut ev, &doc).unwrap());
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["rows", "part_row", "unread_bytes"]);
        let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
        assert_eq!(all(&mut ev, &doc, &elements), (0..15).collect::<Vec<_>>());
        let shape = ev.table_shape(&doc, &elements).unwrap().expect("a table");
        assert_eq!(shape.columns, Some(3));
        let part = descend(&mut ev, &doc, &values, &["part_row"]);
        let part = ev.node(&doc, &part).unwrap();
        assert_eq!((part.size_bits, part.value), (8, Value::Bytes { len: 1, preview: vec![0x55] }));
        let missing = descend(&mut ev, &doc, &values, &["unread_bytes"]);
        assert_eq!(int_at(&mut ev, &doc, &missing), 60 - 31);
    }

    #[test]
    fn a_file_with_every_row_has_nothing_left_over() {
        // Bytes past the end of the dataset are not part of it.
        let raw = [&numbers(10)[..], &[0xee; 9]].concat();
        let (mut ev, doc) = folder(&[("scan.raw", 0, NO_LIMIT)], &[("run/scan.raw", &raw)]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["rows"]);
        let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
        assert_eq!(all(&mut ev, &doc, &elements), (0..30).collect::<Vec<_>>());
    }

    #[test]
    fn a_file_shorter_than_one_row_has_no_rows() {
        let (mut ev, doc) = folder(&[("scan.raw", 0, NO_LIMIT)], &[("run/scan.raw", &[1, 0, 2, 0, 3])]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["part_row", "unread_bytes"]);
        // One that ends before the values start has nothing of them at all.
        let (mut ev, doc) = folder(&[("scan.raw", 64, NO_LIMIT)], &[("run/scan.raw", &[1, 0, 2, 0, 3])]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["unread_bytes"]);
        assert_eq!(int_at(&mut ev, &doc, &[&values[..], &[0]].concat()), 60);
    }

    #[test]
    fn a_missing_file_is_named() {
        // The second of two files, so that the first still reads.
        let (mut ev, doc) = folder(&[("a.raw1", 0, 12), ("gone.raw", 0, 48)], &[("run/a.raw1", &numbers(10))]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["rows", "missing_file", "unread_bytes"]);
        let missing = descend(&mut ev, &doc, &values, &["missing_file"]);
        assert_eq!(ev.node(&doc, &missing).unwrap().value, Value::Str("gone.raw".into()));
        let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
        assert_eq!(all(&mut ev, &doc, &elements), (0..6).collect::<Vec<_>>());
    }

    #[test]
    fn a_compressed_or_encrypted_file_is_named_and_not_read() {
        let h5 = external_file(10, Some(&[("scan.raw", 0, NO_LIMIT)]));
        for (method, flags, field) in [(8, 0, "compressed_file"), (0, 1, "encrypted_file")] {
            let raw = File { method, flags, ..stored("run/scan.raw", &[1; 40]) };
            let (mut ev, doc) = open(zip(&[stored("run/scan.h5", &h5), raw]));
            let values = values_of(&mut ev, &doc, 0);
            assert_eq!(fields(&mut ev, &doc, &values), [field, "unread_bytes"]);
        }
    }

    #[test]
    fn several_files_join_where_each_slot_ends() {
        // 21 bytes is three rows, one number and half of the next.
        let all_of_it = numbers(10);
        let (first, second) = all_of_it.split_at(21);
        let (first, second) = ([&[0xee; 4][..], first, &[0xee; 3]].concat(), [&[0xee; 9][..], second].concat());
        let (mut ev, doc) = folder(&[("b.raw", 4, 21), ("a.raw", 9, NO_LIMIT)], &[("run/a.raw", &second), ("run/b.raw", &first)]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["parts", "joined"]);
        let elements = descend(&mut ev, &doc, &values, &["joined", "0", "rows", "elements"]);
        assert_eq!(all(&mut ev, &doc, &elements), (0..30).collect::<Vec<_>>());
        assert_eq!(ev.table_shape(&doc, &elements).unwrap().expect("a table").columns, Some(3));
    }

    /// The second file's bytes start where the first one's slot ends, so what
    /// is in it is not the row after the last one there is.
    #[test]
    fn nothing_is_read_past_a_file_that_ends_before_its_slot() {
        let (mut ev, doc) = folder(&[("a.raw", 0, 24), ("b.raw", 0, 36)], &[("run/a.raw", &numbers(2)), ("run/b.raw", &numbers(6))]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["rows", "unread_bytes"]);
        let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
        assert_eq!(all(&mut ev, &doc, &elements), (0..6).collect::<Vec<_>>());
        assert_eq!(int_at(&mut ev, &doc, &[&values[..], &[1]].concat()), 60 - 12);
    }

    #[test]
    fn a_name_is_a_path_from_the_hdf5_file_s_folder() {
        let (good, bad) = (numbers(1), [9u8; 6]);
        for (name, at) in [
            ("scan.raw", "run/scan.raw"),
            ("./scan.raw", "run/scan.raw"),
            ("raw/scan.raw", "run/raw/scan.raw"),
            // A path that is not in this folder: its last part, beside the
            // HDF5 file.
            ("/data/2012/scan.raw", "run/scan.raw"),
            ("C:\\data\\scan.raw", "run/scan.raw"),
        ] {
            let (mut ev, doc) = folder(&[(name, 0, NO_LIMIT)], &[("other/scan.raw", &bad), ("scan.raw", &bad), (at, &good)]);
            let values = values_of(&mut ev, &doc, 0);
            let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
            assert_eq!(all(&mut ev, &doc, &elements), [0, 1, 2], "{name}");
        }
        // A file of that name in some other folder is not the one.
        let (mut ev, doc) = folder(&[("scan.raw", 0, NO_LIMIT)], &[("run/scan.rawer", &bad), ("run/sub/scan.raw", &bad)]);
        let values = values_of(&mut ev, &doc, 0);
        assert_eq!(fields(&mut ev, &doc, &values), ["missing_file", "unread_bytes"]);
    }

    #[test]
    fn each_hdf5_file_of_a_folder_reads_its_own_external_file() {
        let (one, two) = (external_file(10, Some(&[("1.raw", 0, NO_LIMIT)])), external_file(10, Some(&[("2.raw", 0, NO_LIMIT)])));
        let (first, second) = (numbers(1), [7u8, 0, 8, 0, 9, 0]);
        let (mut ev, doc) = open(zip(&[stored("run/1.raw", &first), stored("run/1.h5", &one), stored("run/2.h5", &two), stored("run/2.raw", &second)]));
        let found = contents(&mut ev, &doc).unwrap();
        let names: Vec<&str> = found.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["/", "/1.h5", "/1.h5/alpha", "/2.h5", "/2.h5/alpha"]);
        assert_eq!(found.total, names.len());
        for (i, want) in [[0, 1, 2], [7, 8, 9]].iter().enumerate() {
            let values = values_of(&mut ev, &doc, i);
            let elements = descend(&mut ev, &doc, &values, &["rows", "elements"]);
            assert_eq!(all(&mut ev, &doc, &elements), want);
        }
    }

    #[test]
    fn a_folder_is_recognised_by_an_external_file_it_has() {
        let (h5, raw) = (external_file(10, Some(&[("scan.raw", 0, NO_LIMIT)])), numbers(10));
        let plain = external_file(10, None);
        assert_eq!(sniffed(&zip(&[stored("run/scan.raw", &raw), stored("run/scan.h5", &h5)])), Some("hdf5zip"));
        // A data file longer than the front that is looked at, before the HDF5
        // file and after it.
        let long = vec![0; SNIFF_WINDOW + SNIFF_TAIL_WINDOW];
        assert_eq!(sniffed(&zip(&[stored("run/scan.raw", &long), stored("run/scan.h5", &h5)])), Some("hdf5zip"));
        assert_eq!(sniffed(&zip(&[stored("run/scan.h5", &h5), stored("run/scan.raw", &long)])), Some("hdf5zip"));
        for (other, h5) in [("run/else.raw", &h5), ("scan.raw", &h5), ("run/scan.raw", &plain)] {
            assert_eq!(sniffed(&zip(&[stored("run/scan.h5", h5), stored(other, &raw)])), Some("zip"), "{other}");
        }
    }

    /// An archive of tens of gigabytes with a few kilobytes of it written, which
    /// counts the bytes asked for.
    struct Sparse {
        runs: Vec<(u64, Vec<u8>)>,
        len: u64,
        read: RefCell<u64>,
    }

    impl Source for Sparse {
        fn len_bytes(&self) -> u64 {
            self.len
        }
        fn read_bytes(&self, offset: u64, out: &mut [u8]) -> Vec<Missing> {
            *self.read.borrow_mut() += out.len() as u64;
            out.fill(0);
            for (at, run) in &self.runs {
                let (from, to) = (offset.max(*at), (offset + out.len() as u64).min(at + run.len() as u64));
                if from < to {
                    out[(from - offset) as usize..(to - offset) as usize].copy_from_slice(&run[(from - at) as usize..(to - at) as usize]);
                }
            }
            Vec::new()
        }
    }

    /// A file made of heap headers that each claim the whole file is read as
    /// far as one heap, not once for each header.
    #[test]
    fn heaps_that_overlap_are_not_all_searched() {
        let mut front = b"\x89HDF\r\n\x1a\n".to_vec();
        front.resize(64, 0);
        front[40..48].copy_from_slice(b"scan.raw");
        while front.len() < 1 << 20 {
            front.extend_from_slice(b"HEAP\0\0\0\0");
            for v in [1u64 << 20, 0, 0] {
                front.extend_from_slice(&v.to_le_bytes());
            }
        }
        assert!(crate::formats::hdf5_heap_names(&front).contains(&b"scan.raw"[..]));
    }

    /// Neither one file of 48 GB nor two of 24 are read to show their values, and
    /// the last row is as quick to reach as the first.
    #[test]
    fn a_large_external_file_is_not_read_through() {
        let rows = 8_000_000_000u64;
        let half = rows * 3;
        for slots in [vec![("a.raw", 0, NO_LIMIT)], vec![("a.raw", 0, half), ("b.raw", 0, NO_LIMIT)]] {
            let h5 = external_file(rows, Some(&slots));
            let each = rows * 6 / slots.len() as u64;
            let mut files = vec![stored("run/scan.h5", &h5)];
            for (name, _, _) in &slots {
                files.push(File { name: if *name == "a.raw" { "run/a.raw" } else { "run/b.raw" }, method: 0, flags: 0, data: &[5, 0], len: each });
            }
            let (runs, len) = sparse(&files);
            let doc = Document::new(Sparse { runs, len, read: RefCell::new(0) });
            let mut ev = Evaluator::new(hdf5_zip());
            let values = values_of(&mut ev, &doc, 0);
            let names: &[&str] = if slots.len() == 1 { &["rows", "elements"] } else { &["joined", "0", "rows", "elements"] };
            let elements = descend(&mut ev, &doc, &values, names);
            assert_eq!(ev.node(&doc, &elements).unwrap().child_count, rows * 3);
            for (i, want) in [(0, 5), (rows as usize * 3 - 1, 0)] {
                let at = [&elements[..], &[i]].concat();
                assert_eq!(ev.node(&doc, &at).unwrap().value.as_int(), Some(want));
            }
            let read = *doc.source().read.borrow();
            assert!(read < 1 << 20, "{read} bytes read");
        }
    }
}
