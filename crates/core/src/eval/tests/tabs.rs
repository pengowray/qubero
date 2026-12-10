use super::*;

/// What the two streams of [`two_streams`] hold: a number and the rest, then
/// a length, that many letters and a byte for each stream in the file.
const FIRST_STREAM: [u8; 3] = [0x12, 0x34, 0xff];
const SECOND_STREAM: [u8; 6] = [3, b'a', b'b', b'c', 7, 8];

/// A file holding a list of streams the way a PDB does: the sizes are a table
/// at the front, and each stream's contents name that table, the list's own
/// count, and which element of the list they are in. `packed` says whether
/// each stream is a zlib run or a run of the file joined as a stream of its
/// own.
///
/// None of those names is inside the stream, so a tab over one reads only if
/// it asks the reading of the file.
fn two_streams(packed: bool) -> (Template, Document<MemSource>) {
    let size = || E::elem("sizes", E::idx());
    let inner = T::sized(
        size(),
        T::switch(
            E::idx(),
            vec![
                (0, T::structure("First", vec![("a", T::u16(Big)), ("rest", T::bytes(E::Remaining))])),
                (
                    1,
                    T::structure(
                        "Second",
                        vec![
                            ("len", T::u8()),
                            ("text", T::text(StrLen::Fixed(E::field("len")), Encoding::Ascii)),
                            ("each", T::array(T::u8(), E::field("count"))),
                        ],
                    ),
                ),
            ],
            T::bytes(E::Remaining),
        ),
    );
    let runs: Vec<Vec<u8>> = if packed {
        [&FIRST_STREAM[..], &SECOND_STREAM[..]].iter().map(|s| miniz_oxide::deflate::compress_to_vec_zlib(s, 6)).collect()
    } else {
        vec![FIRST_STREAM.to_vec(), SECOND_STREAM.to_vec()]
    };
    let stream = if packed {
        vec![("stream", T::decoded(E::elem("runs", E::idx()), crate::codec::Codec::Zlib, inner))]
    } else {
        vec![
            ("data", T::bytes(size())),
            ("stream", T::stitched(vec![Step::field("data")], None, Some(size()), inner)),
        ]
    };
    let t = Template::new(
        "streams",
        T::structure(
            "Streams",
            vec![
                ("count", T::u8()),
                ("sizes", T::array(T::u8(), E::field("count"))),
                ("runs", T::array(T::u8(), E::field("count"))),
                ("streams", T::array(T::structure("Stream", stream), E::field("count"))),
            ],
        ),
    );
    let mut bytes = vec![2, FIRST_STREAM.len() as u8, SECOND_STREAM.len() as u8, runs[0].len() as u8, runs[1].len() as u8];
    bytes.extend(runs.concat());
    (t, doc(&bytes))
}

/// The path of the stream in element `i` of [`two_streams`]' list.
fn stream_at(packed: bool, i: usize) -> Vec<usize> {
    vec![3, i, if packed { 0 } else { 1 }]
}

/// A stream opened as a tab reads the fields it read inside the file, names
/// from outside it and all, and reads them as the tab's own: counted from the
/// front of the tab, and in the tab's own bytes.
fn a_tab_reads_names_from_outside_its_stream(packed: bool) {
    let (t, d) = two_streams(packed);
    let mut e = Evaluator::new(t);
    let second = e.open_space(&d, 0, &stream_at(packed, 1)).unwrap().expect("the second stream opens");
    assert_eq!(e.space(second).unwrap().bytes(), SECOND_STREAM);
    let root = e.tab_node(&d, second, &[]).unwrap();
    // Which element of the list the stream is in is what picked the type, so a
    // tab that lost its place reads the first stream's type over the second's
    // bytes rather than failing.
    assert_eq!((root.type_name.as_str(), root.child_count), ("Second", 3));
    assert_eq!((root.path.as_slice(), root.offset_bits, root.space), (&[][..], 0, 0));
    assert!(!root.space_root, "the tab's own root is not a stream inside it");
    let text = e.tab_node(&d, second, &[1]).unwrap();
    assert_eq!((text.value, text.offset_bits, text.path), (Value::Str("abc".into()), 8, vec![1]));
    // A count taken from the top of the file.
    let each = e.tab_node(&d, second, &[2]).unwrap();
    assert_eq!(each.child_count, 2);
    assert_eq!(e.tab_node(&d, second, &[2, 1]).unwrap().value, Value::UInt(8));

    let first = e.open_space(&d, 0, &stream_at(packed, 0)).unwrap().expect("the first stream opens");
    assert_eq!(e.tab_node(&d, first, &[]).unwrap().type_name, "First");
    assert_eq!(e.tab_node(&d, first, &[0]).unwrap().value, Value::UInt(0x1234));

    // The views over the bytes ask by the tab's bits and are answered in the
    // tab's paths: the byte under the cursor, and the column beside them.
    let root = e.space(second).unwrap().view().expect("read where it was declared").root.clone();
    assert_eq!(root, [stream_at(packed, 1), vec![0]].concat());
    let mut tab = Tab::new(&mut e, &d, root);
    assert_eq!(tab.locate(2 * 8).unwrap(), [1]);
    assert_eq!(tab.locate(5 * 8).unwrap(), [2, 1]);
    let spans: Vec<_> = tab.spans(0, 6 * 8, 16).unwrap().into_iter().map(|s| (s.path, s.offset_bits / 8, s.size_bits / 8)).collect();
    assert_eq!(spans, [(vec![0], 0, 1), (vec![1], 1, 3), (vec![2, 0], 4, 1), (vec![2, 1], 5, 1)]);
    // What settled a field inside the tab keeps its place; what settled it
    // from outside keeps its name and has no row in the tab to go to.
    let each: Vec<_> = tab.origins(&[2]).unwrap().into_iter().map(|o| (o.label, o.path)).collect();
    assert!(each.contains(&("count".into(), vec![])), "{each:?}");
    let text: Vec<_> = tab.origins(&[1]).unwrap().into_iter().map(|o| (o.label, o.path)).collect();
    assert!(text.contains(&("len".into(), vec![0])), "{text:?}");
}

/// An edit to the file drops the tab with the rest of the reading, and the
/// stream opened again reads what the edit left.
#[test]
fn a_tab_opened_again_after_an_edit_reads_the_edit() {
    let (t, mut d) = two_streams(false);
    let mut e = Evaluator::new(t);
    let second = e.open_space(&d, 0, &stream_at(false, 1)).unwrap().expect("the second stream opens");
    assert_eq!(e.tab_node(&d, second, &[1]).unwrap().value, Value::Str("abc".into()));
    let at = e.node(&d, &[3, 1, 0]).unwrap().offset_bits / 8 + 1;
    d.overwrite_bytes(at, b"z");
    e.invalidate_from(at * 8);
    assert!(e.space(second).is_none(), "the tab went with the reading");
    let again = e.open_space(&d, 0, &stream_at(false, 1)).unwrap().expect("it opens again");
    assert_eq!(e.tab_node(&d, again, &[1]).unwrap().value, Value::Str("zbc".into()));
    assert_eq!(&e.space(again).unwrap().bytes()[1..4], b"zbc");
}

#[test]
fn a_joined_stream_open_as_a_tab_reads_names_from_outside_it() {
    a_tab_reads_names_from_outside_its_stream(false);
}

#[test]
fn an_unpacked_stream_open_as_a_tab_reads_names_from_outside_it() {
    a_tab_reads_names_from_outside_its_stream(true);
}

/// A stream whose contents put a structure at an offset counted inside the
/// stream, the way a FlatBuffers table is reached: the root is one byte of
/// offset, and the structure is past it, where none of the root's own fields
/// reach. A tab over the stream finds the structure by where it was placed.
#[test]
fn a_tab_finds_what_its_stream_placed() {
    const STREAM: [u8; 6] = [4, 0xee, 0xee, 0xee, 0x12, 0x34];
    let inner = T::structure(
        "Pointer",
        vec![("offset", T::u8()), ("thing", T::at_space(E::field("offset"), T::structure("Thing", vec![("a", T::u16(Big))])))],
    );
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&STREAM, 6);
    let t = Template::new(
        "placed",
        T::structure("File", vec![("len", T::u8()), ("stream", T::decoded(E::field("len"), crate::codec::Codec::Zlib, inner))]),
    );
    let d = doc(&[&[packed.len() as u8][..], &packed].concat());
    let mut e = Evaluator::new(t);
    let id = e.open_space(&d, 0, &[1]).unwrap().expect("the stream opens");
    let root = e.space(id).unwrap().view().expect("read where it was declared").root.clone();
    let mut tab = Tab::new(&mut e, &d, root);
    assert_eq!(tab.locate(4 * 8).unwrap(), [1, 0, 0]);
    assert_eq!(tab.locate(2 * 8).unwrap(), Vec::<usize>::new(), "the bytes between are the root's");
    let spans: Vec<_> = tab.spans(0, 6 * 8, 16).unwrap().into_iter().map(|s| (s.gap, s.offset_bits / 8, s.size_bits / 8)).collect();
    assert_eq!(spans, [(false, 0, 1), (true, 1, 3), (false, 4, 2)]);
}

/// Two streams of [`a_tab_finds_what_its_stream_placed`]'s kind, holding the
/// same bytes, so each places a `Thing` at the same offset in its own space.
fn two_placing_streams() -> (Template, Document<MemSource>) {
    const STREAM: [u8; 6] = [4, 0xee, 0xee, 0xee, 0x12, 0x34];
    let inner = || {
        T::structure(
            "Pointer",
            vec![("offset", T::u8()), ("thing", T::at_space(E::field("offset"), T::structure("Thing", vec![("a", T::u16(Big))])))],
        )
    };
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&STREAM, 6);
    let t = Template::new(
        "placed",
        T::structure(
            "File",
            vec![
                ("len", T::u8()),
                ("first", T::decoded(E::field("len"), crate::codec::Codec::Zlib, inner())),
                ("len2", T::u8()),
                ("second", T::decoded(E::field("len2"), crate::codec::Codec::Zlib, inner())),
            ],
        ),
    );
    let bytes = [&[packed.len() as u8][..], &packed, &[packed.len() as u8], &packed].concat();
    (t, doc(&bytes))
}

/// The walk over the file goes into a stream only for an offset counted from
/// the start of the file, and these two streams count theirs from their own
/// start. So the file's index has nothing from either, and no stream has a
/// walk of its own until a tab over it asks.
#[test]
fn the_files_index_leaves_out_what_a_stream_places_in_itself() {
    let (t, d) = two_placing_streams();
    let mut e = Evaluator::new(t);
    while !e.placed.done(0) {
        e.index_placements(&d, 0).unwrap();
    }
    assert!(e.placed.file.stretches.is_empty(), "{:?}", e.placed.file.stretches);
    assert!(e.placed.streams.is_empty());
}

/// Each tab finds the `Thing` its own stream placed, and the two streams'
/// stretches stay apart though they are at the same offsets. The file's own
/// cursor, on a byte of the second stream's compressed bytes, is on that
/// stream.
#[test]
fn two_streams_placing_at_the_same_offset_keep_their_stretches_apart() {
    let (t, d) = two_placing_streams();
    let mut e = Evaluator::new(t);
    for field in [1, 3] {
        let id = e.open_space(&d, 0, &[field]).unwrap().expect("the stream opens");
        let root = e.space(id).unwrap().view().expect("read where it was declared").root.clone();
        let mut tab = Tab::new(&mut e, &d, root);
        assert_eq!(tab.locate(4 * 8).unwrap(), [1, 0, 0], "stream {field}");
    }
    assert_eq!(e.placed.streams.len(), 2);
    let mut tops: Vec<usize> = Vec::new();
    for walk in e.placed.streams.values() {
        assert_eq!(walk.stretches.len(), 1);
        assert!(walk.stretches[0].path.starts_with(&walk.root), "{:?} is not under {:?}", walk.stretches[0].path, walk.root);
        tops.push(walk.root[0]);
    }
    tops.sort();
    assert_eq!(tops, [1, 3]);
    // The second stream's compressed bytes start after the first length, the
    // first stream and the second length.
    let first = e.node(&d, &[1]).unwrap().size_bits / 8;
    let inside_second = (1 + first + 1 + 2) * 8;
    assert_eq!(e.locate(&d, inside_second).unwrap().first(), Some(&3));
}

/// A tab over a stream that can place nothing starts no walk, so a gap in it
/// costs nothing. Before, it drove the walk over the whole file.
#[test]
fn a_tab_over_a_stream_that_places_nothing_starts_no_walk() {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&[1, 2, 3, 4, 5, 6], 6);
    let t = Template::new(
        "plain",
        T::structure(
            "File",
            vec![
                ("len", T::u8()),
                // One byte of the six, so the other five are a gap.
                ("stream", T::decoded(E::field("len"), crate::codec::Codec::Zlib, T::structure("Head", vec![("a", T::u8())]))),
                // Something for the file's walk to find, were it started.
                ("first", T::at(E::lit(0), T::u8())),
            ],
        ),
    );
    let d = doc(&[&[packed.len() as u8][..], &packed].concat());
    let mut e = Evaluator::new(t);
    let id = e.open_space(&d, 0, &[1]).unwrap().expect("the stream opens");
    let root = e.space(id).unwrap().view().expect("read where it was declared").root.clone();
    let mut tab = Tab::new(&mut e, &d, root);
    tab.spans(0, 6 * 8, 16).unwrap();
    tab.locate(3 * 8).unwrap();
    drop(tab);
    assert_eq!(e.placed.file.opened, 0);
    assert!(e.placed.streams.is_empty());
}
