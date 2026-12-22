//! HDF5 external storage: a dataset whose values are in other files.
//!
//! A dataset created with an external file list has two messages that matter
//! here. Its data layout message says "contiguous" and has the undefined
//! address, because the HDF5 file has none of the values. Its external data
//! files message (type 0x07) lists the files that have them: a name, the
//! offset in that file where the values start, and how many bytes the file
//! has room for. LOFAR's beamformed observations are written this way: the
//! `_bf.h5` file has the metadata, and the samples are in a `_bf.raw` file
//! with no header.
//!
//! Section IV.A.2.h of the HDF5 File Format Specification, version 3.0,
//! defines the message:
//!
//! - The names are in a local heap that belongs to the message, not in the
//!   local heap of the group the dataset is in. Each name is at an offset into
//!   that heap's data segment, and the name at offset zero is always empty.
//! - The slots are in the order of the array addresses they stand for. So the
//!   dataset is the slots' byte ranges, one after another, and each range is
//!   as long as its slot's size field says, whatever the length of the file.
//!   Reading past the end of a file gives zeros.
//! - A size of all ones is `H5F_UNLIMITED` in the HDF5 library: the file has
//!   no limit, which a dataset that can grow needs.
//!
//! [`super::hdf5_folder`] reads the values themselves, from a folder with the
//! HDF5 file and the external files.

use super::hdf5::{addr, at_address, length};
use super::hdf5_index::datatype_copy;
use crate::template::{Encoding, Endian::Little, Expr as E, StrLen, Ty as T};

/// The named type of the message's body, which the layout message places a
/// second time to name the files.
pub(super) const EXTERNAL_FILES: &str = "ExternalFiles";

/// The named type of what a contiguous layout with no address holds, when the
/// dataset has an external data files message. `hdf5` says which files have
/// the values, and `hdf5zip` replaces the type with one that reads them.
pub(super) const EXTERNAL_STORAGE: &str = "ExternalStorage";

/// The size a slot has when its file has no limit.
const UNLIMITED: i128 = u64::MAX as i128;

/// How many bytes one slot is: three lengths of eight bytes.
const SLOT_BYTES: i128 = 24;

/// The body of the external data files message.
pub(super) fn external_files() -> T {
    let file = T::structure_named(
        "ExternalFile",
        "name",
        "",
        vec![
            ("name_offset", length()),
            (
                "name",
                // Named through `names`, because the heap of the group the
                // dataset is in has a field called `data_segment_address` too.
                T::at_origin(
                    E::within(&["names", "data_segment_address"]).add(E::field("name_offset")),
                    T::text(StrLen::Terminated { end: 0, or_end: false }, Encoding::Utf8),
                ),
            ),
            ("offset", length()),
            ("size", T::unset_int_named(length(), UNLIMITED, "unlimited").counted_as("bytes")),
        ],
    )
    .field_doc("offset", "Where this dataset's values start in the external file, in bytes from the start of the external file.")
    .field_doc("size", "The number of bytes reserved for this dataset in the external file, or \"unlimited\". If the external file is too short, HDF5 libraries return zeros for the missing values.")
    // `name_offset` counts from the start of the heap's data segment, and
    // `offset` counts in the external file.
    .positions(&["name_offset"])
    .counted_as("file");
    T::structure(
        "ExternalFiles",
        vec![
            ("version", T::u8()),
            ("reserved", T::bytes(E::lit(3))),
            ("allocated_slots", T::u16(Little)),
            ("used_slots", T::u16(Little)),
            ("heap_address", addr()),
            ("names", at_address("heap_address", name_heap())),
            ("files", T::array(file, E::field("used_slots")).counted_as("files")),
            // Sized by the two counts: the layout message places this structure
            // a second time, outside the message's own window.
            ("unused_slots", T::bytes(E::field("allocated_slots").sub(E::field("used_slots")).at_least(E::lit(0)).mul(E::lit(SLOT_BYTES)).at_most(E::Remaining))),
        ],
    )
}

/// The local heap holding the files' names. It has the layout of a group's
/// local heap and no b-tree beside it: the group's heap type places the tree at
/// `btree_address`, which from here is the address in the group around the
/// dataset, so that group's tree would be placed again under this message.
fn name_heap() -> T {
    T::structure(
        "LocalHeap",
        vec![
            ("signature", T::magic(b"HEAP")),
            ("version", T::u8()),
            ("reserved", T::bytes(E::lit(3))),
            ("data_segment_size", length()),
            ("free_list_offset", length()),
            ("data_segment_address", addr()),
            ("data", at_address("data_segment_address", T::bytes(E::field("data_segment_size")))),
        ],
    )
    .positions(&["free_list_offset"])
}

/// What a contiguous layout reads at the undefined address: the external
/// storage when another message of the same object lists files, and nothing
/// for a dataset no value was ever written to.
pub(super) fn no_address() -> T {
    T::switch(E::sibling(&["body", "used_slots"]), vec![(0, T::bytes(E::lit(0)))], T::Named(EXTERNAL_STORAGE.into()))
}

/// The files a dataset's values are in, by name, and then `values`: how the
/// template for a folder reads the values, with the dataset's datatype and
/// dataspace messages placed a second time for it. `None` for an HDF5 file opened on its own, whose
/// note says where the values are instead.
///
/// The message is placed a second time, as `list`, so that everything here can
/// name it: it is another element of the list of messages, which only
/// `Expr::Sibling` can reach, and only one number at a time.
pub(super) fn external_storage(values: Option<T>) -> T {
    let count = || E::within(&["list", "used_slots"]);
    let name = |i: E| T::computed_text(E::elem_within(&["list", "files"], i, &["name"]));
    // `allocated_slots` is four bytes into the message, and only this message
    // has a field of that name.
    let list = T::at_origin(E::start_of(E::sibling(&["body", "allocated_slots"])).sub(E::lit(4)), T::Named(EXTERNAL_FILES.into()));
    let mut fields = vec![
        ("list", list),
        ("file", T::when(count().equal_to(E::lit(1)), name(E::lit(0)))),
        ("files", T::when(E::lit(1).less_than(count()), T::array(name(E::idx()), count()).counted_as("files"))),
    ];
    let Some(values) = values else {
        return T::structure_named("ExternalStorage", "file", "", fields).field_aside("list").machinery(&["list"]).doc(NOT_IN_THIS_FILE);
    };
    // Only a dataspace has a number of dimensions, one byte in: the search is
    // among the object's other messages, so a layout message's own is not it.
    let dataspace = T::at_origin(E::start_of(E::sibling(&["body", "dimensionality"])).sub(E::lit(1)), T::Named("Dataspace".into()));
    fields.push(("datatype", datatype_copy()));
    fields.push(("dataspace", dataspace));
    fields.push(("values", values));
    T::structure_named("ExternalStorage", "file", "", fields)
        .field_aside("list")
        .field_aside("datatype")
        .field_aside("dataspace")
        .machinery(&["list", "datatype", "dataspace"])
}

/// The note on a dataset with external storage in an HDF5 file opened on its
/// own.
const NOT_IN_THIS_FILE: &str = "This dataset's values are in external files. To see the values, open a folder that contains both this HDF5 file and its external files.";

/// The names of the external files of the datasets in an HDF5 file, each once,
/// in the order the file has them. `front` is the file's first bytes, and a
/// dataset past them is missed.
///
/// This looks for the bytes of the external data files message in place of
/// reading the file from its root group, which can mean reading a header for
/// each of its objects. What it takes for a message has to give the address of
/// a local heap that is there, and an offset into that heap for each name.
pub fn hdf5_external_names(front: &[u8]) -> Vec<&[u8]> {
    let mut names: Vec<&[u8]> = Vec::new();
    if !front.starts_with(b"\x89HDF\r\n\x1a\n") {
        return names;
    }
    for at in 0..front.len().saturating_sub(16) {
        if front[at..].starts_with(&[1, 0, 0, 0]) {
            for name in message_names(front, at).unwrap_or_default() {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

/// The names in the external data files message whose body starts at `at`, or
/// nothing when the bytes there are not one.
fn message_names(front: &[u8], at: usize) -> Option<Vec<&[u8]>> {
    let short = |at: usize| Some(u16::from_le_bytes(front.get(at..at + 2)?.try_into().ok()?) as usize);
    let word = |at: usize| usize::try_from(u64::from_le_bytes(front.get(at..at.checked_add(8)?)?.try_into().ok()?)).ok();
    let (allocated, used, heap) = (short(at + 4)?, short(at + 6)?, word(at + 8)?);
    if used == 0 || used > allocated || !front.get(heap..)?.starts_with(b"HEAP\0\0\0\0") {
        return None;
    }
    let (size, start) = (word(heap + 8)?, word(heap + 24)?);
    let held = front.get(start..start.checked_add(size)?)?;
    (0..used)
        .map(|i| {
            let from = held.get(word(at + 16 + i * SLOT_BYTES as usize)?..)?;
            let name = &from[..from.iter().position(|&b| b == 0)?];
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::hdf5::tests::{addr_bytes, int_at, named, one_link_file, put, LINK};
    use crate::document::Document;
    use crate::eval::{Evaluator, Value};
    use crate::formats::h5ad::{contents, Storage};
    use crate::formats::hdf5;
    use crate::source::MemSource;

    /// One slot as a test writes it: a file name, the offset in that file, and
    /// the bytes reserved there, with all ones for no limit.
    pub(crate) type Slot<'a> = (&'a str, u64, u64);

    /// Where the dataset's object header is in [`external_file`].
    const HEADER: u64 = 512;
    const NAMES: u64 = 1024;
    const NAMES_DATA: u64 = 1056;

    /// A file whose one dataset, `alpha`, has rows of three signed 16-bit
    /// little-endian numbers in external files. `None` for the slots leaves
    /// the external data files message out.
    pub(crate) fn external_file(rows: u64, slots: Option<&[Slot]>) -> Vec<u8> {
        let mut f = one_link_file();
        // The link in the one symbol table node goes to the new header.
        put(&mut f, 232 + 16, &addr_bytes(HEADER));
        let mut messages = Vec::new();
        let mut message = |kind: u16, body: &[u8]| {
            messages.extend_from_slice(&kind.to_le_bytes());
            messages.extend_from_slice(&(body.len().next_multiple_of(8) as u16).to_le_bytes());
            messages.extend_from_slice(&[0; 4]);
            messages.extend_from_slice(body);
            messages.resize(messages.len().next_multiple_of(8), 0);
        };
        let mut space = vec![1, 2, 0, 0, 0, 0, 0, 0];
        space.extend_from_slice(&rows.to_le_bytes());
        space.extend_from_slice(&3u64.to_le_bytes());
        message(1, &space);
        message(3, &[0x10, 0x08, 0, 0, 2, 0, 0, 0, 0, 0, 16, 0]);
        if let Some(slots) = slots {
            let mut body = vec![1, 0, 0, 0];
            // One more slot allocated than used.
            body.extend_from_slice(&(slots.len() as u16 + 1).to_le_bytes());
            body.extend_from_slice(&(slots.len() as u16).to_le_bytes());
            body.extend_from_slice(&NAMES.to_le_bytes());
            let mut names = vec![0u8; 8];
            for (name, offset, size) in slots {
                for v in [names.len() as u64, *offset, *size] {
                    body.extend_from_slice(&v.to_le_bytes());
                }
                names.extend_from_slice(name.as_bytes());
                names.resize((names.len() + 1).next_multiple_of(8), 0);
            }
            body.extend_from_slice(&[0; 24]);
            message(7, &body);
            put(&mut f, NAMES, b"HEAP");
            put(&mut f, NAMES + 8, &(names.len() as u64).to_le_bytes());
            put(&mut f, NAMES + 16, &1u64.to_le_bytes());
            put(&mut f, NAMES + 24, &NAMES_DATA.to_le_bytes());
            put(&mut f, NAMES_DATA, &names);
        }
        let mut layout = vec![3, 1];
        layout.extend_from_slice(&u64::MAX.to_le_bytes());
        layout.extend_from_slice(&(rows * 6).to_le_bytes());
        message(8, &layout);
        let count = 3 + slots.is_some() as u16;
        put(&mut f, HEADER, &[1, 0]);
        put(&mut f, HEADER + 2, &count.to_le_bytes());
        put(&mut f, HEADER + 4, &1u32.to_le_bytes());
        put(&mut f, HEADER + 8, &(messages.len() as u32).to_le_bytes());
        assert!(HEADER + 16 + messages.len() as u64 <= NAMES, "the header ran into the names");
        put(&mut f, HEADER + 16, &messages);
        f
    }

    /// The names from the dataset's link to the field its layout message has
    /// for the values, which is the last message of the header.
    fn data_of(ev: &mut Evaluator, doc: &Document<MemSource>, messages: usize) -> Vec<usize> {
        named(ev, doc, LINK, &["object", "messages", &(messages - 1).to_string(), "body", "body", "storage", "data"])
    }

    #[test]
    fn the_names_are_found_without_reading_the_file_s_groups() {
        use super::hdf5_external_names as names;
        let f = external_file(10, Some(&[("b.raw", 16, 33), ("sub/a.raw", 0, 9), ("b.raw", 49, u64::MAX)]));
        assert_eq!(names(&f), [&b"b.raw"[..], b"sub/a.raw"]);
        // The link to the dataset is a name in a heap too, and is not a file.
        assert!(names(&external_file(10, None)).is_empty());
        for end in 0..f.len() {
            names(&f[..end]);
        }
        let mut moved = f.clone();
        put(&mut moved, NAMES, b"PEAH");
        assert!(names(&moved).is_empty(), "the message's heap is not there");
    }

    #[test]
    fn the_message_names_each_file_through_its_own_heap() {
        let f = external_file(10, Some(&[("b.raw", 16, 33), ("a.raw", 0, u64::MAX)]));
        let doc = Document::new(MemSource(f));
        let mut ev = Evaluator::new(hdf5());
        let body = named(&mut ev, &doc, LINK, &["object", "messages", "2", "body"]);
        for (field, want) in [("version", 1), ("allocated_slots", 3), ("used_slots", 2), ("heap_address", NAMES as i128)] {
            let at = named(&mut ev, &doc, &body, &[field]);
            assert_eq!(int_at(&mut ev, &doc, &at), want, "{field}");
        }
        let unused = named(&mut ev, &doc, &body, &["unused_slots"]);
        assert_eq!(ev.node(&doc, &unused).unwrap().size_bits, 24 * 8);
        // The heap has no `tree`: `btree_address` is in scope from the group
        // around the dataset, and that group's tree is not this message's.
        let heap = named(&mut ev, &doc, &body, &["names"]);
        assert!(ev.child_named(&doc, &heap, "tree").unwrap().is_none());
        for (i, name, offset) in [(0, "b.raw", 16), (1, "a.raw", 0)] {
            let file = named(&mut ev, &doc, &body, &["files", &i.to_string()]);
            assert!(ev.node(&doc, &file).unwrap().name.contains(name));
            let at = named(&mut ev, &doc, &file, &["name"]);
            assert_eq!(ev.node(&doc, &at).unwrap().value, Value::Str(name.into()));
            let at = named(&mut ev, &doc, &file, &["offset"]);
            assert_eq!(int_at(&mut ev, &doc, &at), offset);
        }
        let limited = named(&mut ev, &doc, &body, &["files", "0", "size"]);
        assert_eq!(int_at(&mut ev, &doc, &limited), 33);
        let unlimited = named(&mut ev, &doc, &body, &["files", "1", "size"]);
        let Value::Unset { name, .. } = ev.node(&doc, &unlimited).unwrap().value else { panic!("a size with no limit") };
        assert_eq!(name.as_deref(), Some("unlimited"));
    }

    #[test]
    fn the_layout_says_which_file_has_the_values() {
        let f = external_file(10, Some(&[("a.raw", 0, u64::MAX)]));
        let doc = Document::new(MemSource(f));
        let mut ev = Evaluator::new(hdf5());
        let data = data_of(&mut ev, &doc, 4);
        let node = ev.node(&doc, &data).unwrap();
        assert_eq!((node.type_name.as_str(), node.size_bits), ("ExternalStorage", 0));
        assert!(node.name.contains("a.raw"), "{}", node.name);
        let file = named(&mut ev, &doc, &data, &["file"]);
        assert_eq!(ev.node(&doc, &file).unwrap().value, Value::Str("a.raw".into()));
        let found = contents(&mut ev, &doc).unwrap();
        assert_eq!(found.objects[1].storage, Storage::External { bytes: 60, count: 1, files: vec!["a.raw".into()] });
    }

    #[test]
    fn several_files_are_listed_in_order() {
        let f = external_file(10, Some(&[("b.raw", 16, 33), ("a.raw", 0, 27)]));
        let doc = Document::new(MemSource(f));
        let mut ev = Evaluator::new(hdf5());
        let data = data_of(&mut ev, &doc, 4);
        for (i, name) in [(0, "b.raw"), (1, "a.raw")] {
            let file = named(&mut ev, &doc, &data, &["files", &i.to_string()]);
            assert_eq!(ev.node(&doc, &file).unwrap().value, Value::Str(name.into()));
        }
        let found = contents(&mut ev, &doc).unwrap();
        assert_eq!(found.objects[1].storage, Storage::External { bytes: 60, count: 2, files: vec!["b.raw".into(), "a.raw".into()] });
    }

    /// A message with no used slot names no file, and a dataset with no
    /// message was never written to. Both have no values, and neither is
    /// reported as external storage.
    #[test]
    fn no_slots_and_no_message_are_not_external_storage() {
        for (slots, messages) in [(Some(&[][..]), 4), (None, 3)] {
            let f = external_file(10, slots);
            let doc = Document::new(MemSource(f));
            let mut ev = Evaluator::new(hdf5());
            if slots.is_some() {
                let files = named(&mut ev, &doc, LINK, &["object", "messages", "2", "body", "files"]);
                assert_eq!(ev.node(&doc, &files).unwrap().child_count, 0);
            }
            let data = data_of(&mut ev, &doc, messages);
            let node = ev.node(&doc, &data).unwrap();
            assert_eq!((node.type_name.as_str(), node.size_bits), ("bytes[]", 0));
            let found = contents(&mut ev, &doc).unwrap();
            assert_eq!(found.objects[1].storage, Storage::Contiguous(60));
        }
    }
}
