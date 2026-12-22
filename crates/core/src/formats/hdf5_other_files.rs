//! Which datasets of an HDF5 file have their values in other files, found from
//! the front of the file.
//!
//! There are two ways for a dataset to have its values somewhere else:
//!
//! - External storage: an external data files message (type 0x07) names files
//!   with the dataset's bytes in them. See [`super::hdf5_external`].
//! - A virtual dataset: a data layout message (type 0x08) of class 3 gives the
//!   address of an object in a global heap collection, and that object is a
//!   list of mappings. Each mapping names a source file, a dataset in it, and
//!   which elements of that dataset go where.
//!
//! This looks for the bytes of those messages in place of reading the file from
//! its root group, which can mean reading a header for each of its objects.
//! What it takes for a message has to have the message's type in front of it,
//! and the address in it has to be of a heap that is there. The header of a
//! dataset that was deleted can still be in the file, and is counted.
//!
//! The mappings' layout is from `H5Dvirtual.c` in the HDF5 library, and the
//! selections' from `H5Shyper.c`, `H5Spoint.c`, `H5Sall.c` and `H5Snone.c`.

use std::collections::{HashMap, HashSet};

/// The datasets of one kind, and the files their values are in.
#[derive(Debug, Default, PartialEq)]
pub struct OtherFiles<'a> {
    pub datasets: usize,
    /// The names as the file spells them, each once, in the order the file has
    /// them. A virtual dataset's can have `%b` in it, which stands for a
    /// number: 0 for the first file, 1 for the next.
    pub files: Vec<&'a [u8]>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Hdf5OtherFiles<'a> {
    pub external: OtherFiles<'a>,
    /// Virtual datasets with a source in another file. One whose sources are
    /// all in the file itself is not counted.
    pub virtual_: OtherFiles<'a>,
}

/// The longest file name that is read.
const NAME_LIMIT: usize = 4096;

/// The name a virtual dataset has for a source in its own file.
const SAME_FILE: &[u8] = b".";

/// The datasets of an HDF5 file that have their values in other files. `front`
/// is the file's first bytes, and a dataset described past them is missed.
pub fn hdf5_other_files(front: &[u8]) -> Hdf5OtherFiles<'_> {
    let mut found = Hdf5OtherFiles::default();
    if !front.starts_with(b"\x89HDF\r\n\x1a\n") {
        return found;
    }
    // Names of files made to be slow to read could be read many times over. No
    // file that a program wrote has more of them than it has bytes.
    let mut left = front.len();
    let (mut external, mut sources) = (HashSet::new(), HashSet::new());
    let mut heaps = Heaps { front, left: front.len(), collections: HashMap::new(), mapped: HashMap::new() };
    let mut at = 0;
    while at + 14 <= front.len() && left > 0 {
        let mut body = 1;
        if front[at..].starts_with(&[1, 0, 0, 0]) {
            if let Some((names, len)) = external_names(front, at, &mut left) {
                found.external.datasets += 1;
                found.external.files.extend(names.into_iter().filter(|name| external.insert(*name)));
                body = len;
            }
        } else if matches!(front[at], 4 | 5) && front[at + 1] == 3 {
            if let Some(names) = heaps.sources(at) {
                if !names.is_empty() {
                    found.virtual_.datasets += 1;
                    found.virtual_.files.extend(names.iter().copied().filter(|name| sources.insert(*name)));
                }
                body = 14;
            }
        }
        at += body;
    }
    found
}

/// Whether the message whose body starts at `at` is of type `kind` and has at
/// least `len` bytes. The three shapes are a version 1 object header's, a
/// version 2's, and a version 2's that keeps the order messages were made in.
fn is_message(front: &[u8], at: usize, kind: u8, len: usize) -> bool {
    let before = |back: usize| at.checked_sub(back).map(|from| &front[from..at]);
    let holds = |size: &[u8]| u16::from_le_bytes([size[0], size[1]]) as usize >= len;
    before(8).is_some_and(|h| h[0] == kind && h[1] == 0 && holds(&h[2..]) && h[5..] == [0, 0, 0])
        || before(4).is_some_and(|h| h[0] == kind && holds(&h[1..]))
        || before(6).is_some_and(|h| h[0] == kind && holds(&h[1..]))
}

/// The names in the external data files message whose body starts at `at`, and
/// how long the body is, or nothing when the bytes there are not one.
fn external_names<'a>(front: &'a [u8], at: usize, left: &mut usize) -> Option<(Vec<&'a [u8]>, usize)> {
    let mut body = Reader { bytes: front, at: at + 4 };
    let (allocated, used, heap) = (body.number(2)?, body.number(2)?, body.number(8)?);
    let len = 16 + 24 * allocated;
    if used == 0 || used > allocated || !is_message(front, at, 7, len) || !front.get(heap..)?.starts_with(b"HEAP\0\0\0\0") {
        return None;
    }
    let mut header = Reader { bytes: front, at: heap + 8 };
    let (size, _free, start) = (header.number(8)?, header.skip(8)?, header.number(8)?);
    let held = front.get(start..start.checked_add(size)?)?;
    let mut names = Vec::new();
    for _ in 0..used {
        let name = Reader { bytes: held, at: body.number(8)? }.name();
        body.skip(16)?;
        *left = left.saturating_sub(name.map_or(NAME_LIMIT, |name| name.len() + 1));
        names.push(name.filter(|name| !name.is_empty() && *left > 0)?);
    }
    Some((names, len))
}

/// The global heap collections that virtual layout messages point into.
struct Heaps<'a> {
    front: &'a [u8],
    /// Collections do not overlap, so together they are no longer than the
    /// file. A file made to look as if they did would be read once for each.
    left: usize,
    /// Where each collection's objects are, by their indexes.
    collections: HashMap<usize, HashMap<usize, &'a [u8]>>,
    /// The files each object names, for objects that are a list of mappings.
    mapped: HashMap<(usize, usize), Option<Vec<&'a [u8]>>>,
}

impl<'a> Heaps<'a> {
    /// The other files that the virtual layout message whose body starts at
    /// `at` names, or nothing when the bytes there are not one.
    fn sources(&mut self, at: usize) -> Option<&Vec<&'a [u8]>> {
        let mut body = Reader { bytes: self.front, at: at + 2 };
        let (address, index) = (body.number(8)?, body.number(4)?);
        if !is_message(self.front, at, 8, 14) || !self.front.get(address..)?.starts_with(b"GCOL\x01") {
            return None;
        }
        if !self.collections.contains_key(&address) {
            let objects = self.objects(address).unwrap_or_default();
            self.collections.insert(address, objects);
        }
        let object = *self.collections[&address].get(&index)?;
        self.mapped.entry((address, index)).or_insert_with(|| mapped_files(object)).as_ref()
    }

    fn objects(&mut self, address: usize) -> Option<HashMap<usize, &'a [u8]>> {
        let size = Reader { bytes: self.front, at: address + 8 }.number(8)?;
        self.left = self.left.checked_sub(size)?;
        let mut all = Reader { bytes: self.front.get(address..address.checked_add(size)?)?, at: 16 };
        let mut objects = HashMap::new();
        // Object zero is the free space at the end.
        while let Some(index) = all.number(2).filter(|&index| index != 0) {
            all.skip(6)?;
            let len = all.number(8)?;
            objects.insert(index, all.take(len)?);
            all.at = all.at.next_multiple_of(8);
        }
        Some(objects)
    }
}

/// The files in a virtual dataset's list of mappings, each once and without
/// the dataset's own file, or nothing when `block` is not such a list.
fn mapped_files(block: &[u8]) -> Option<Vec<&[u8]>> {
    let mut r = Reader { bytes: block, at: 0 };
    let version = r.number(1)?;
    let count = r.number(8)?;
    if version > 1 || count > block.len() {
        return None;
    }
    // By mapping, because a later mapping in version 1 can give the number of
    // an earlier one in place of a name.
    let mut files: Vec<&[u8]> = Vec::new();
    for _ in 0..count {
        let flags = if version == 1 { r.number(1)? } else { 0 };
        if flags > 7 {
            return None;
        }
        files.push(match flags {
            f if f & 4 != 0 => SAME_FILE,
            f if f & 1 != 0 => files.get(r.number(8)?)?,
            _ => r.name()?,
        });
        if flags & 2 != 0 {
            r.skip(8)?;
        } else {
            r.name()?;
        }
        r.skip_selection()?;
        r.skip_selection()?;
    }
    // What is left is the checksum.
    if r.at + 4 != block.len() {
        return None;
    }
    let mut seen = HashSet::new();
    Some(files.into_iter().filter(|name| *name != SAME_FILE && seen.insert(*name)).collect())
}

/// Little-endian numbers and names, one after another. Everything it reads
/// is nothing when it would go past the end.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(bytes)
    }

    fn skip(&mut self, len: usize) -> Option<()> {
        self.take(len).map(|_| ())
    }

    fn number(&mut self, width: usize) -> Option<usize> {
        let mut le = [0; 8];
        le.get_mut(..width)?.copy_from_slice(self.take(width)?);
        usize::try_from(u64::from_le_bytes(le)).ok()
    }

    /// A name and the zero byte after it.
    fn name(&mut self) -> Option<&'a [u8]> {
        let from = self.bytes.get(self.at..)?;
        let len = from.iter().take(NAME_LIMIT).position(|&b| b == 0)?;
        self.at += len + 1;
        Some(&from[..len])
    }

    /// Which elements of a dataset a mapping takes or fills: none, all, points
    /// or hyperslabs.
    fn skip_selection(&mut self) -> Option<()> {
        const NONE: usize = 0;
        const POINTS: usize = 1;
        const HYPERSLABS: usize = 2;
        const ALL: usize = 3;
        let (kind, version) = (self.number(4)?, self.number(4)?);
        let len = match (kind, version) {
            (NONE | ALL, 1) => 8,
            (POINTS | HYPERSLABS, 1) => {
                self.skip(4)?;
                self.number(4)?
            }
            (POINTS, 2) => {
                let (width, rank) = (self.number(1)?, self.number(4)?);
                self.number(width)?.checked_mul(rank)?.checked_mul(width)?
            }
            (HYPERSLABS, 2) => {
                self.skip(1)?;
                self.number(4)?
            }
            (HYPERSLABS, 3) => {
                let (regular, width, rank) = (self.number(1)? & 1 != 0, self.number(1)?, self.number(4)?);
                // A start, a stride, a count and a block size for each
                // dimension, or the first and last corner of each block.
                let blocks = if regular { 2 } else { self.number(width)? };
                blocks.checked_mul(2)?.checked_mul(rank)?.checked_mul(width)?
            }
            _ => return None,
        };
        self.skip(len)
    }
}

#[cfg(test)]
mod tests {
    use super::super::hdf5::tests::put;
    use super::super::hdf5_external::tests::{external_file, NAMES};
    use super::*;

    #[test]
    fn external_files_are_named_once_and_their_datasets_counted() {
        let f = external_file(10, Some(&[("b.raw", 16, 33), ("sub/a.raw", 0, 9), ("b.raw", 49, u64::MAX)]));
        let found = hdf5_other_files(&f);
        assert_eq!(found.external, OtherFiles { datasets: 1, files: vec![b"b.raw", b"sub/a.raw"] });
        assert_eq!(found.virtual_, OtherFiles::default());
        // The link to the dataset is a name in a heap too, and is not a file.
        assert_eq!(hdf5_other_files(&external_file(10, None)), Hdf5OtherFiles::default());
        for end in 0..f.len() {
            hdf5_other_files(&f[..end]);
        }
        let mut moved = f.clone();
        put(&mut moved, NAMES, b"PEAH");
        assert_eq!(hdf5_other_files(&moved), Hdf5OtherFiles::default(), "the message's heap is not there");
    }

    fn name(block: &mut Vec<u8>, name: &str) {
        block.extend_from_slice(name.as_bytes());
        block.push(0);
    }

    fn numbers(block: &mut Vec<u8>, width: usize, values: &[u64]) {
        for v in values {
            block.extend_from_slice(&v.to_le_bytes()[..width]);
        }
    }

    /// One of each kind of selection in each version, for two dimensions.
    fn selections() -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        let mut add = |parts: &[(usize, &[u64])]| {
            let mut s = Vec::new();
            for (width, values) in parts {
                numbers(&mut s, *width, values);
            }
            all.push(s);
        };
        add(&[(4, &[0, 1, 0, 0])]);
        add(&[(4, &[3, 1, 0, 0])]);
        add(&[(4, &[1, 1, 0, 8 + 4 * 2 * 3, 2, 3, 0, 1, 2, 3, 4, 5])]);
        add(&[(4, &[1, 2]), (1, &[2]), (4, &[2]), (2, &[3, 0, 1, 2, 3, 4, 5])]);
        add(&[(4, &[2, 1, 0, 8 + 8 * 2, 2, 1, 0, 0, 3, 9])]);
        add(&[(4, &[2, 2]), (1, &[1]), (4, &[4 + 32 * 2, 2]), (8, &[0, 1, u64::MAX, 1, 0, 1, 1, 10])]);
        add(&[(4, &[2, 3]), (1, &[1, 4]), (4, &[2, 0, 1, 1, 4, 0, 1, 1, 10])]);
        add(&[(4, &[2, 3]), (1, &[0, 2]), (4, &[2]), (2, &[2, 0, 0, 3, 3, 1, 5, 3, 9])]);
        all
    }

    /// Every selection is skipped by its own length: a name after one reads.
    #[test]
    fn a_mapping_of_any_selections_is_read_past() {
        let kinds = selections();
        let mut block = vec![0];
        numbers(&mut block, 8, &[kinds.len() as u64]);
        for (i, kind) in kinds.iter().enumerate() {
            name(&mut block, &format!("{i}.h5"));
            name(&mut block, "data");
            block.extend_from_slice(kind);
            block.extend_from_slice(&kinds[kinds.len() - 1 - i]);
        }
        block.extend_from_slice(&[0; 4]);
        let files = mapped_files(&block).unwrap();
        assert_eq!(files.len(), kinds.len());
        assert_eq!(files[7], b"7.h5");
        for end in 0..block.len() {
            assert_eq!(mapped_files(&block[..end]), None, "cut at {end}");
        }
    }

    /// Version 1 gives a repeated name as the number of an earlier mapping, and
    /// has a flag for the dataset's own file.
    #[test]
    fn a_shared_name_is_the_earlier_mapping_s() {
        let all = &selections()[1];
        let mut block = vec![1];
        numbers(&mut block, 8, &[4]);
        let mapping = |block: &mut Vec<u8>, flags: u8, file: Option<&str>, earlier: &[u64]| {
            block.push(flags);
            if let Some(file) = file {
                name(block, file);
            }
            numbers(block, 8, earlier);
            if flags & 2 == 0 {
                name(block, "/entry/data/data");
            }
            block.extend_from_slice(all);
            block.extend_from_slice(all);
        };
        mapping(&mut block, 0, Some("long-name-0.h5"), &[]);
        mapping(&mut block, 4, None, &[]);
        mapping(&mut block, 2, Some("long-name-2.h5"), &[0]);
        mapping(&mut block, 3, None, &[2, 0]);
        block.extend_from_slice(&[0; 4]);
        assert_eq!(mapped_files(&block).unwrap(), [&b"long-name-0.h5"[..], b"long-name-2.h5"]);
    }

    /// A file made of headers that each claim the whole file is searched once
    /// and not once for each.
    #[test]
    fn collections_that_overlap_are_not_all_read() {
        let mut f = b"\x89HDF\r\n\x1a\n".to_vec();
        while f.len() < 1 << 20 {
            let at = f.len() as u64;
            f.extend_from_slice(b"GCOL\x01\0\0\0");
            numbers(&mut f, 8, &[(1 << 20) - at]);
            // A layout message that points at this collection.
            f.extend_from_slice(&[8, 14, 0, 0, 4, 3]);
            numbers(&mut f, 8, &[at]);
            numbers(&mut f, 4, &[1]);
            f.resize(f.len().next_multiple_of(8), 0);
        }
        let start = std::time::Instant::now();
        assert_eq!(hdf5_other_files(&f), Hdf5OtherFiles::default());
        assert!(start.elapsed().as_secs() < 5);
    }
}
