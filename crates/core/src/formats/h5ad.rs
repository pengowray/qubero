//! What an HDF5 file holds, in the file's own terms rather than the
//! template's.
//!
//! The template describes an HDF5 file exactly and says nothing about what it
//! is *for*. A reader opening a Zebrahub `.h5ad` wants to be told that it is an
//! AnnData object of 1,251 cells by 32,060 genes, that `X` is a sparse matrix
//! kept as three arrays, and that `obs` is a table of eighteen columns. All of
//! that is written in the file, in attributes AnnData agreed on and in the
//! dataspace and datatype messages every object carries; none of it is a field
//! the template could name, because it is a reading of many fields at once.
//!
//! So this walks the group tree the template already places and gathers, for
//! every object it meets: the path it goes by, what AnnData calls it
//! (`encoding-type`), the shape of its dataspace, what one element is, and how
//! its bytes are stored. That is a contents list for any HDF5 file, and the
//! `.h5ad` conventions on top of it are two attributes and a name.
//!
//! Reading `encoding-type` is what the global heap was for. The attribute's
//! value is a variable-length string, which is a length, the address of a heap
//! collection and an index into it; the objects in a collection have no fixed
//! size, so the one with that index is found by walking the collection. That
//! walk used to be written out here, because a field could not do it. It can
//! now: the note carries an `object` field placed at whatever the search
//! found, and what is left here is one step through the address.
//!
//! The walk is bounded: a file with more objects than [`LIMIT`] says how many
//! it showed and how many there were, rather than growing without end. Group
//! cycles cannot spin it, since an object header already seen is not opened
//! again.

use crate::document::Document;
use crate::eval::{Evaluator, Value, R};
use crate::source::Source;

/// How many objects one walk reports. A single-cell atlas has a few hundred;
/// a file with more than this is one where a list was never going to be the
/// answer anyway.
pub const LIMIT: usize = 512;

/// How far down the group tree the walk goes. Nothing anyone writes nests this
/// deep, and a file whose links form a ring cannot make the walk longer than
/// this even if the check below somehow missed one.
const MAX_DEPTH: usize = 32;

/// Where an object's bytes are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Storage {
    /// A group holds no elements of its own.
    None,
    /// One run of bytes, and how many.
    Contiguous(u64),
    /// In other files: how many bytes the dataset comes to, how many files,
    /// and the names of the first sixteen, in the order their bytes make up
    /// the dataset.
    External { bytes: u64, count: u64, files: Vec<String> },
    /// Chunks of these dimensions, through these filters, named as the file
    /// names them.
    Chunked { dims: Vec<u64>, filters: Vec<String> },
    /// Written into the object header itself, which is what a tiny dataset
    /// gets instead of a run of its own.
    Compact(u64),
}

/// One object of the file: a group or a dataset.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// Where it is in the template, so picking it can move the cursor.
    pub path: Vec<usize>,
    /// The path it goes by inside the file: `/obs/n_genes`.
    pub name: String,
    /// True for a group, which is a name for other objects and nothing else.
    pub group: bool,
    /// What AnnData calls it, from the `encoding-type` attribute: `dataframe`,
    /// `csr_matrix`, `array`, `categorical`. Empty for a file that keeps no
    /// such attribute, which is every HDF5 file that is not an `.h5ad`.
    pub encoding: String,
    /// The dataspace, longest dimension first as the file writes it.
    pub shape: Vec<u64>,
    /// What one element is: `f32`, `i64`, `20-byte text`, `variable-length`.
    pub element: String,
    pub storage: Storage,
    /// Where the object header is, for a reader who wants the address.
    pub address: u64,
}

/// What the walk made of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Contents {
    pub objects: Vec<Object>,
    /// How many objects there were, where that is more than were kept.
    pub total: usize,
    /// The root group's `encoding-type`, which is `anndata` for an `.h5ad`
    /// written by a library that stamps it. Older ones do not, so this is
    /// empty for plenty of files that are one.
    pub encoding: String,
    /// Whether the file is an AnnData object: it says so, or it has the three
    /// things one always has.
    pub anndata: bool,
    /// What that kind of file counts in: rows of `obs` and rows of `var`,
    /// which are cells and genes. Zero where the file does not say.
    pub rows: u64,
    pub columns: u64,
}

/// Walk the file and say what is in it.
pub fn contents<S: Source>(ev: &mut Evaluator, doc: &Document<S>) -> R<Contents> {
    let mut out = Contents {
        objects: Vec::new(),
        total: 0,
        encoding: String::new(),
        anndata: false,
        rows: 0,
        columns: 0,
    };
    let folder = folder_files(ev, doc)?;
    if folder.len() > 1 {
        several_files(ev, doc, folder, &mut out)?;
        return Ok(out);
    }
    let Some(root) = root_header(ev, doc)? else { return Ok(out) };
    let mut seen = vec![addr_of(ev, doc, &root)];
    walk(ev, doc, &root, "", &mut out, &mut seen, 0)?;
    out.encoding = out.objects.iter().find(|o| o.name == "/").map(|o| o.encoding.clone()).unwrap_or_default();
    // AnnData writes the two numbers everything else in the file is measured
    // in as the shape of its obs and var tables.
    for object in &out.objects {
        match object.name.as_str() {
            "/obs/_index" | "/obs/cell_id" => out.rows = object.shape.first().copied().unwrap_or(0),
            "/var/_index" | "/var/gene_id" => out.columns = object.shape.first().copied().unwrap_or(0),
            _ => {}
        }
    }
    // A sparse `X` carries the two numbers as an attribute, which is the one
    // place they are written when the matrix is not a dataset.
    if let Some(shape) = out.objects.iter().find(|o| o.name == "/X").map(|o| o.shape.clone()) {
        if shape.len() == 2 {
            out.rows = shape[0];
            out.columns = shape[1];
        }
    }
    let has = |name: &str| out.objects.iter().any(|o| o.name == name);
    out.anndata = out.encoding == "anndata" || (has("/X") && has("/obs") && has("/var"));
    Ok(out)
}

/// The HDF5 files of a folder read by `hdf5zip`: each one's name in the archive,
/// and its structure. Empty for every other document.
fn folder_files<S: Source>(ev: &mut Evaluator, doc: &Document<S>) -> R<Vec<(String, Vec<usize>)>> {
    let names = ev.field_names(doc, &[])?.unwrap_or_default();
    let Some(at) = names.iter().position(|n| n == super::hdf5_folder::HDF5_FILES) else { return Ok(Vec::new()) };
    let fields = ev.field_names(doc, &[at])?.unwrap_or_default();
    let mut out = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        // The name of the row is the field's, and then the entry's.
        let name = ev.node(doc, &[at, i])?.name;
        let name = name.strip_prefix(field.as_str()).unwrap_or(&name).trim_matches([' ', '/']);
        out.push((name.to_string(), vec![at, i, 0]));
    }
    Ok(out)
}

/// The contents of a folder with more than one HDF5 file: a group for each
/// file, named by its path from the innermost folder that has all of them, and
/// the file's own objects under it.
fn several_files<S: Source>(ev: &mut Evaluator, doc: &Document<S>, files: Vec<(String, Vec<usize>)>, out: &mut Contents) -> R<()> {
    let folder = |path: &[usize], name: String| Object {
        path: path.to_vec(),
        name,
        group: true,
        encoding: "folder".to_string(),
        shape: Vec::new(),
        element: String::new(),
        storage: Storage::None,
        address: 0,
    };
    let folders: Vec<Vec<&str>> = files.iter().map(|(name, _)| name.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev().collect()).collect();
    let shared = (0..folders[0].len()).take_while(|&i| folders.iter().all(|f| f.get(i) == Some(&folders[0][i]))).count();
    let above = &files[0].1[..1];
    out.objects.push(folder(above, "/".to_string()));
    for ((name, file), folders) in files.iter().zip(&folders) {
        let mut under = String::new();
        for part in &folders[shared..] {
            under = format!("{under}/{part}");
            if !out.objects.iter().any(|o| o.name == under) {
                out.objects.push(folder(above, under.clone()));
            }
        }
        let name = format!("{under}/{}", name.rsplit('/').next().unwrap_or(name));
        let Some(root) = root_of(ev, doc, file)? else { continue };
        let mut seen = vec![addr_of(ev, doc, &root)];
        walk(ev, doc, &root, &name, out, &mut seen, 0)?;
    }
    out.total += out.objects.iter().filter(|o| o.encoding == "folder").count();
    Ok(())
}

/// Whether the document is read as an HDF5 file, whole or inside a format that
/// carries one, which is the question every HDF5 panel has to ask before it
/// offers itself.
///
/// Asked of the reading rather than of the template's name, because the name
/// answers it wrongly both ways round. A MATLAB file is read by `mat` whether
/// it is level 5, which is a run of elements with no group or tree anywhere in
/// it, or level 7.3, which is an HDF5 file behind a 512-byte user block. Which
/// of the two it is was settled when the template's switch picked an arm from
/// the header's version, and what that arm reads is the signature and
/// superblock this looks for. A NetCDF-4 file and an `.h5ad` are read by
/// `hdf5` itself and need nothing more, and so will any other format that
/// takes in HDF5's vocabulary to read one.
///
/// Cheap enough to ask on every change to the document: it reads a handful of
/// fields near the front and never opens a list, so a level 5 file of a
/// million elements answers after reading its header. Pending while those
/// bytes have not arrived.
pub fn holds_hdf5<S: Source>(ev: &mut Evaluator, doc: &Document<S>) -> R<bool> {
    Ok(file_root(ev, doc)?.is_some())
}

/// The object header of the root group, which every other object hangs under.
pub(crate) fn root_header<S: Source>(ev: &mut Evaluator, doc: &Document<S>) -> R<Option<Vec<usize>>> {
    let Some(file) = file_root(ev, doc)? else { return Ok(None) };
    root_of(ev, doc, &file)
}

/// The object header of the root group of the HDF5 file whose structure is at
/// `file`.
fn root_of<S: Source>(ev: &mut Evaluator, doc: &Document<S>, file: &[usize]) -> R<Option<Vec<usize>>> {
    let Some(sb) = ev.child_named(doc, file, "superblock")? else { return Ok(None) };
    // Version 0 and 1 name the root group with a symbol table entry; the later
    // ones name its object header outright.
    let entry = ev.child_named(doc, &sb, "root_group")?;
    let Some(entry) = entry else { return Ok(None) };
    if ev.child_named(doc, &entry, "object")?.is_some() {
        let object = ev.child_named(doc, &entry, "object")?.expect("just asked");
        return Ok(inside(ev, doc, &object)?);
    }
    Ok(inside(ev, doc, &entry)?)
}

/// The structure holding the signature and the superblock, which is the whole
/// HDF5 file: the root of the tree for a file that opens with the signature,
/// and one or two fields down for one that does not.
///
/// A file behind a user block reads as the block and then the file, and a
/// MATLAB 7.3 file as its MAT header and then the same two. Asking only the
/// root for a superblock found none in either, so a user-block file answered
/// "nothing in it" here and "no B-tree" to a cursor that had not moved.
///
/// Searched two levels down and only through a structure of a handful of
/// fields, which is what a wrapper around one embedded file is. Nothing but a
/// structure is looked inside, and a structure is known by its field names
/// alone: asking `node` instead counted the children of whatever it was asked
/// about, and a level 5 MATLAB file's elements are a list that runs to the end
/// of the file, so the question [`holds_hdf5`] asks on every change walked the
/// whole of it to answer no.
///
/// For a folder, the first HDF5 file in it.
pub(crate) fn file_root<S: Source>(ev: &mut Evaluator, doc: &Document<S>) -> R<Option<Vec<usize>>> {
    if let Some((_, file)) = folder_files(ev, doc)?.into_iter().next() {
        return Ok(Some(file));
    }
    let mut level: Vec<Vec<usize>> = vec![Vec::new()];
    for _ in 0..3 {
        let mut below = Vec::new();
        for at in level {
            // A field that will not read is not the file, and the one beside
            // it may be.
            let names = match ev.field_names(doc, &at) {
                Ok(Some(names)) => names,
                Ok(None) => continue,
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => continue,
            };
            if names.iter().any(|n| n == "superblock") && names.iter().any(|n| n == "signature") {
                return Ok(Some(at));
            }
            if names.len() > 4 {
                continue;
            }
            for i in 0..names.len() {
                let mut one = at.clone();
                one.push(i);
                below.push(one);
            }
        }
        level = below;
    }
    Ok(None)
}

/// What a field that reads its contents somewhere else points at, where it
/// points at anything.
pub(crate) fn inside<S: Source>(ev: &mut Evaluator, doc: &Document<S>, path: &[usize]) -> R<Option<Vec<usize>>> {
    if ev.node(doc, path)?.child_count == 0 {
        return Ok(None);
    }
    let mut p = path.to_vec();
    p.push(0);
    Ok(Some(p))
}

fn addr_of<S: Source>(ev: &mut Evaluator, doc: &Document<S>, path: &[usize]) -> u64 {
    ev.node(doc, path).map(|n| n.offset_bits / 8).unwrap_or(0)
}

/// One object: what its messages say about it, and then its links.
fn walk<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    header: &[usize],
    name: &str,
    out: &mut Contents,
    seen: &mut Vec<u64>,
    depth: usize,
) -> R<()> {
    let messages = collect_messages(ev, doc, header, 0)?;
    let mut object = Object {
        path: header.to_vec(),
        name: if name.is_empty() { "/".to_string() } else { name.to_string() },
        group: false,
        encoding: String::new(),
        shape: Vec::new(),
        element: String::new(),
        storage: Storage::None,
        address: addr_of(ev, doc, header),
    };
    let mut links: Vec<(String, Vec<usize>)> = Vec::new();
    let mut filters: Vec<String> = Vec::new();
    let mut external: (u64, Vec<String>) = (0, Vec::new());
    let mut element_size = 0;
    for message in &messages {
        let Some(kind) = ev.child_named(doc, message, "type")? else { continue };
        let kind = ev.node(doc, &kind)?.value.as_int().unwrap_or(-1);
        let Some(body) = ev.child_named(doc, message, "body")? else { continue };
        match kind {
            // Dataspace, datatype, layout: what a dataset is.
            0x01 => object.shape = dimensions(ev, doc, &body)?,
            0x03 => {
                object.element = element_name(ev, doc, &body)?;
                element_size = element_bytes(ev, doc, &body)?;
            }
            0x07 => external = external_names(ev, doc, &body)?,
            0x08 => object.storage = storage(ev, doc, &body, &filters)?,
            0x0b => filters = filter_names(ev, doc, &body)?,
            0x0c => match attribute(ev, doc, &body)? {
                Some((key, text, _)) if key == "encoding-type" => object.encoding = text,
                // A sparse matrix is a group, so it has no dataspace of its
                // own: how big it is, is written here and nowhere else.
                Some((key, _, numbers)) if key == "shape" && object.shape.is_empty() => {
                    object.shape = numbers;
                }
                _ => {}
            },
            // A group, in either of the two ways one is written.
            0x11 => {
                object.group = true;
                links.extend(symbol_table_links(ev, doc, &body)?);
            }
            0x06 => {
                object.group = true;
                if let Some(link) = link_message(ev, doc, &body)? {
                    links.push(link);
                }
            }
            // A group with more links than fit as messages keeps them in a
            // fractal heap instead, and they are links all the same.
            0x02 => {
                object.group = true;
                links.extend(heap_links(ev, doc, &body)?);
            }
            _ => {}
        }
    }
    // The filter pipeline may be read after the layout message that needs it.
    if let Storage::Chunked { dims, filters: had } = &object.storage {
        if had.is_empty() && !filters.is_empty() {
            object.storage = Storage::Chunked { dims: dims.clone(), filters: filters.clone() };
        }
    }
    // So may the list of external files, which is what says that a contiguous
    // layout's values are not in this file.
    if let (Storage::Contiguous(bytes), true) = (&object.storage, external.0 > 0) {
        // The layout message has the size from when the dataset was made, and a
        // dataset in external files can be made longer or shorter afterwards.
        let counted = object.shape.iter().try_fold(element_size, |n, &d| n.checked_mul(d)).filter(|_| element_size > 0);
        object.storage = Storage::External { bytes: counted.unwrap_or(*bytes), count: external.0, files: external.1 };
    }
    if out.objects.len() < LIMIT {
        out.objects.push(object);
    }
    out.total += 1;
    if depth >= MAX_DEPTH {
        return Ok(());
    }
    links.sort_by(|a, b| a.0.cmp(&b.0));
    // A group written both ways at once, or a heap block whose free space
    // still holds a link that was moved, can name the same thing twice. The
    // first of them is the answer: they are sorted by name, so the two sit
    // together and the later one adds nothing.
    links.dedup_by(|a, b| a.0 == b.0);
    for (link_name, header) in links {
        if out.total >= LIMIT * 4 {
            return Ok(());
        }
        let at = addr_of(ev, doc, &header);
        // A hard link can point back at a group already open, which is a legal
        // file and a walk with no end. An object read once is read once.
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        let full = format!("{}/{}", name.trim_end_matches('/'), link_name);
        match walk(ev, doc, &header, &full, out, seen, depth + 1) {
            Ok(()) => {}
            Err(e) if e.interrupted() => return Err(e),
            // One object that will not read says nothing about the others.
            Err(_) => continue,
        }
    }
    Ok(())
}

/// Every message of an object header, following the continuations that hold
/// the ones that did not fit. Those nest: a header with a lot to say writes a
/// continuation whose last message is another continuation, so this follows
/// them as far as they go.
pub(crate) fn collect_messages<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    header: &[usize],
    depth: usize,
) -> R<Vec<Vec<usize>>> {
    let Some(messages) = ev.child_named(doc, header, "messages")? else { return Ok(Vec::new()) };
    collect_from(ev, doc, &messages, depth)
}

/// One list of messages, and the lists its continuations point at.
fn collect_from<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    list: &[usize],
    depth: usize,
) -> R<Vec<Vec<usize>>> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        return Ok(out);
    }
    let n = ev.node(doc, list)?.child_count;
    for i in 0..n {
        let mut message = list.to_vec();
        message.push(i as usize);
        let Some(kind) = ev.child_named(doc, &message, "type")? else { continue };
        if ev.node(doc, &kind)?.value.as_int() != Some(0x10) {
            out.push(message);
            continue;
        }
        // A continuation: the messages it points at are this object's own. A
        // version 2 header wraps them in a signed block and a version 1 one
        // does not; either way what is wanted is the list inside.
        let Some(body) = ev.child_named(doc, &message, "body")? else { continue };
        let Some(pointer) = ev.child_named(doc, &body, "messages")? else { continue };
        let Some(inner) = inside(ev, doc, &pointer)? else { continue };
        let inner = ev.child_named(doc, &inner, "messages")?.unwrap_or(inner);
        match collect_from(ev, doc, &inner, depth + 1) {
            Ok(more) => out.extend(more),
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => continue,
        }
    }
    Ok(out)
}

/// The dimensions of a dataspace.
fn dimensions<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<Vec<u64>> {
    let Some(dims) = ev.child_named(doc, body, "dimensions")? else { return Ok(Vec::new()) };
    let n = ev.node(doc, &dims)?.child_count;
    let mut out = Vec::new();
    for i in 0..n.min(8) {
        let mut d = dims.clone();
        d.push(i as usize);
        out.push(ev.node(doc, &d)?.value.as_int().unwrap_or(0).max(0) as u64);
    }
    Ok(out)
}

/// What one element of a dataset is, in a word.
fn element_bytes<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<u64> {
    Ok(match ev.child_named(doc, body, "size")? {
        Some(p) => ev.node(doc, &p)?.value.as_int().unwrap_or(0).max(0) as u64,
        None => 0,
    })
}

fn element_name<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<String> {
    let class = match ev.child_named(doc, body, "class")? {
        Some(p) => ev.node(doc, &p)?.value.as_int().unwrap_or(-1),
        None => -1,
    };
    let size = element_bytes(ev, doc, body)?;
    let signed = match ev.child_named(doc, body, "bit_field")? {
        Some(p) => ev.node(doc, &p)?.value.as_int().unwrap_or(0) & 8 == 8,
        None => false,
    };
    Ok(match (class, size) {
        (0, n) if signed => format!("i{}", n * 8),
        (0, n) => format!("u{}", n * 8),
        (1, 2) => "f16".into(),
        (1, 4) => "f32".into(),
        (1, 8) => "f64".into(),
        (3, n) => format!("{n}-byte text"),
        (6, n) => format!("{n}-byte compound"),
        (8, _) => "enumerated".into(),
        (9, _) => "variable-length".into(),
        (_, 0) => String::new(),
        (_, n) => format!("{n}-byte element"),
    })
}

/// Where a dataset's bytes are, from its layout message.
fn storage<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    body: &[usize],
    filters: &[String],
) -> R<Storage> {
    let Some(layout) = ev.child_named(doc, body, "body")? else { return Ok(Storage::None) };
    let Some(class) = ev.child_named(doc, &layout, "layout_class")? else { return Ok(Storage::None) };
    let class = ev.node(doc, &class)?.value.as_int().unwrap_or(-1);
    let Some(store) = ev.child_named(doc, &layout, "storage")? else { return Ok(Storage::None) };
    let size = |ev: &mut Evaluator, doc: &Document<S>| -> R<u64> {
        Ok(match ev.child_named(doc, &store, "size")? {
            Some(p) => ev.node(doc, &p)?.value.as_int().unwrap_or(0).max(0) as u64,
            None => 0,
        })
    };
    Ok(match class {
        0 => Storage::Compact(size(ev, doc)?),
        1 => Storage::Contiguous(size(ev, doc)?),
        2 => {
            let mut dims = Vec::new();
            if let Some(list) = ev.child_named(doc, &store, "chunk_dimensions")? {
                let n = ev.node(doc, &list)?.child_count;
                for i in 0..n.min(8) {
                    let mut d = list.clone();
                    d.push(i as usize);
                    dims.push(ev.node(doc, &d)?.value.as_int().unwrap_or(0).max(0) as u64);
                }
            }
            Storage::Chunked { dims, filters: filters.to_vec() }
        }
        _ => Storage::None,
    })
}

/// How many files a dataset's external data files message lists, and the names
/// of the first sixteen.
fn external_names<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<(u64, Vec<String>)> {
    let Some(list) = ev.child_named(doc, body, "files")? else { return Ok((0, Vec::new())) };
    let n = ev.node(doc, &list)?.child_count;
    let mut out = Vec::new();
    for i in 0..n.min(16) {
        let mut file = list.clone();
        file.push(i as usize);
        let Some(name) = ev.child_named(doc, &file, "name")? else { continue };
        let Some(name) = inside(ev, doc, &name)? else { continue };
        out.push(ev.text_value(doc, &name)?.0.trim_end_matches('\0').to_string());
    }
    Ok((n, out))
}

/// The filters a dataset's chunks were written through, in that order.
fn filter_names<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<Vec<String>> {
    let Some(list) = ev.child_named(doc, body, "filters")? else { return Ok(Vec::new()) };
    let n = ev.node(doc, &list)?.child_count;
    let mut out = Vec::new();
    for i in 0..n.min(16) {
        let mut filter = list.clone();
        filter.push(i as usize);
        let Some(id) = ev.child_named(doc, &filter, "filter_id")? else { continue };
        let raw = ev.node(doc, &id)?.value.as_int().unwrap_or(-1);
        out.push(match super::hdf5_chunk::filter_name(raw.clamp(0, i128::from(u16::MAX)) as u16) {
            Some(name) => name.to_string(),
            None => format!("filter {raw}"),
        });
    }
    Ok(out)
}

/// An attribute: its name, what it says where that is a string, and the
/// numbers it holds where it holds numbers. A sparse matrix is a group with no
/// dataspace of its own and its shape written here, which is the one place a
/// contents list can learn how big it is.
fn attribute<S: Source>(ev: &mut Evaluator, doc: &Document<S>, body: &[usize]) -> R<Option<(String, String, Vec<u64>)>> {
    let Some(name) = ev.child_named(doc, body, "name")? else { return Ok(None) };
    let Value::Str(name) = ev.node(doc, &name)?.value else { return Ok(None) };
    let Some(data) = ev.child_named(doc, body, "data")? else { return Ok(None) };
    let Some(elements) = ev.child_named(doc, &data, "elements")? else { return Ok(None) };
    let count = ev.node(doc, &elements)?.child_count;
    if count == 0 {
        return Ok(Some((name, String::new(), Vec::new())));
    }
    let mut numbers = Vec::new();
    let mut text = String::new();
    for i in 0..count.min(8) {
        let mut element = elements.clone();
        element.push(i as usize);
        match ev.node(doc, &element)?.value {
            Value::Str(s) if i == 0 => text = s,
            // A variable-length string is a note saying where the string is,
            // and the note now carries the string: the template searches the
            // global heap collection for the object with that index and places
            // a field over its bytes. This used to be a walk written out here,
            // because a field could not do it.
            Value::Composite { .. } if i == 0 => {
                text = vlen_string(ev, doc, &element)?.unwrap_or_default();
            }
            other => {
                if let Some(n) = other.as_int() {
                    numbers.push(n.max(0) as u64);
                }
            }
        }
    }
    Ok(Some((name, text, numbers)))
}

/// The string a variable-length element points at, read off the field the note
/// carries: `object` is placed at the heap object the search found, so this is
/// one step through the address and then the text.
fn vlen_string<S: Source>(ev: &mut Evaluator, doc: &Document<S>, at: &[usize]) -> R<Option<String>> {
    let Some(object) = ev.child_named(doc, at, "object")? else { return Ok(None) };
    let Some(inner) = inside(ev, doc, &object)? else { return Ok(None) };
    match ev.text_value(doc, &inner) {
        Ok((text, _)) => Ok(Some(text.trim_end_matches('\0').to_string())),
        Err(e) if e.interrupted() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The links a symbol table message leads to: every entry of every node of the
/// b-tree under the heap it names.
fn symbol_table_links<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    body: &[usize],
) -> R<Vec<(String, Vec<usize>)>> {
    let mut out = Vec::new();
    let Some(heap) = ev.child_named(doc, body, "heap")? else { return Ok(out) };
    let Some(heap) = inside(ev, doc, &heap)? else { return Ok(out) };
    let Some(tree) = ev.child_named(doc, &heap, "tree")? else { return Ok(out) };
    let Some(tree) = inside(ev, doc, &tree)? else { return Ok(out) };
    nodes(ev, doc, &tree, &mut out, 0)?;
    Ok(out)
}

/// One node of a group's b-tree, and the nodes under it.
fn nodes<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    node: &[usize],
    out: &mut Vec<(String, Vec<usize>)>,
    depth: usize,
) -> R<()> {
    if depth > MAX_DEPTH || out.len() > LIMIT * 4 {
        return Ok(());
    }
    // A leaf holds the links themselves.
    if let Some(symbols) = ev.child_named(doc, node, "symbols")? {
        let n = ev.node(doc, &symbols)?.child_count;
        for i in 0..n {
            let mut link = symbols.clone();
            link.push(i as usize);
            let Some(name) = ev.child_named(doc, &link, "name")? else { continue };
            let Some(name) = inside(ev, doc, &name)? else { continue };
            let Value::Str(name) = ev.node(doc, &name)?.value else { continue };
            let Some(object) = ev.child_named(doc, &link, "object")? else { continue };
            let Some(header) = inside(ev, doc, &object)? else { continue };
            out.push((name, header));
        }
        return Ok(());
    }
    let Some(entries) = ev.child_named(doc, node, "entries")? else { return Ok(()) };
    let n = ev.node(doc, &entries)?.child_count;
    for i in 0..n {
        let mut entry = entries.clone();
        entry.push(i as usize);
        let Some(child) = ev.child_named(doc, &entry, "child")? else { continue };
        let Some(child) = inside(ev, doc, &child)? else { continue };
        match nodes(ev, doc, &child, out, depth + 1) {
            Ok(()) => {}
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => continue,
        }
    }
    Ok(())
}

/// The links in a group's fractal heap: every one in the root block, or in
/// each of the blocks the root block's table points at, and in the blocks of
/// any table that table points at in turn.
fn heap_links<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    body: &[usize],
) -> R<Vec<(String, Vec<usize>)>> {
    let mut out = Vec::new();
    let Some(heap) = ev.child_named(doc, body, "heap")? else { return Ok(out) };
    let Some(heap) = inside(ev, doc, &heap)? else { return Ok(out) };
    let Some(root) = ev.child_named(doc, &heap, "root_block")? else { return Ok(out) };
    let Some(root) = inside(ev, doc, &root)? else { return Ok(out) };
    heap_block_links(ev, doc, &root, &mut out, 0)?;
    Ok(out)
}

/// How many tables deep [`heap_block_links`] follows. A table's rows are
/// fewer than those of the table pointing at it, so a well-formed heap ends
/// on its own within a handful; this is the stop for one whose tables point
/// back at each other.
const HEAP_DEPTH: usize = 16;

/// The links in one block of a heap: the objects themselves, or, for a table,
/// the links in every block it points at.
fn heap_block_links<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    block: &[usize],
    out: &mut Vec<(String, Vec<usize>)>,
    depth: usize,
) -> R<()> {
    let Some(children) = ev.child_named(doc, block, "children")? else { return block_links(ev, doc, block, out) };
    if depth >= HEAP_DEPTH {
        return Ok(());
    }
    let n = ev.node(doc, &children)?.child_count;
    for i in 0..n.min(LIMIT as u64 * 4) {
        let mut entry = children.clone();
        entry.push(i as usize);
        let Some(child) = ev.child_named(doc, &entry, "block")? else { continue };
        let Some(child) = inside(ev, doc, &child)? else { continue };
        match heap_block_links(ev, doc, &child, out, depth + 1) {
            Ok(()) => {}
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => continue,
        }
    }
    Ok(())
}

/// The links in one block of a heap. What is not a link is not one: free
/// space keeps its own name and is stepped over.
fn block_links<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    block: &[usize],
    out: &mut Vec<(String, Vec<usize>)>,
) -> R<()> {
    let Some(links) = ev.child_named(doc, block, "links")? else { return Ok(()) };
    let n = ev.node(doc, &links)?.child_count;
    for i in 0..n {
        let mut link = links.clone();
        link.push(i as usize);
        match link_message(ev, doc, &link) {
            Ok(Some(found)) => out.push(found),
            Ok(None) => {}
            Err(e) if e.interrupted() => return Err(e),
            Err(_) => continue,
        }
    }
    Ok(())
}

/// A link message, which is how a group written by a newer library names what
/// is in it.
fn link_message<S: Source>(
    ev: &mut Evaluator,
    doc: &Document<S>,
    body: &[usize],
) -> R<Option<(String, Vec<usize>)>> {
    let Some(name) = ev.child_named(doc, body, "name")? else { return Ok(None) };
    let Value::Str(name) = ev.node(doc, &name)?.value else { return Ok(None) };
    let Some(target) = ev.child_named(doc, body, "target")? else { return Ok(None) };
    let Some(object) = ev.child_named(doc, &target, "object")? else { return Ok(None) };
    let Some(header) = inside(ev, doc, &object)? else { return Ok(None) };
    Ok(Some((name, header)))
}
