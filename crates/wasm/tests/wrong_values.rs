//! What the web reads about a value its format rules out, or has no name for.
//!
//! The bytes are built here rather than taken from the sample collection: a
//! file with a signature that does not match and a colour type PNG rules out
//! is exactly the file nobody keeps. The PNG template is applied by name for
//! the same reason, since bytes with the wrong signature sniff as nothing.

use qubero_wasm::Editor;
use serde_json::Value;

/// One PNG chunk: its length, its type, its data and a CRC of zero. Nothing
/// here sums a chunk, so the sum is not what is under test.
fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0; 4]);
    out
}

/// A one-pixel PNG with `signature` in front of it and `color_type` in its
/// header, so either can be made wrong on its own.
fn png(signature: &[u8], color_type: u8) -> Vec<u8> {
    let mut b = signature.to_vec();
    let mut ihdr = 1u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    b.extend_from_slice(&chunk(b"IHDR", &ihdr));
    b.extend_from_slice(&chunk(b"IEND", b""));
    b
}

fn editor(bytes: Vec<u8>) -> Editor {
    let chunk = 64 * 1024;
    let mut ed = Editor::new(bytes.len() as f64, chunk, 1024);
    for (i, part) in bytes.chunks(chunk as usize).enumerate() {
        ed.feed_chunk(i as f64, part);
    }
    assert!(ed.set_template("png"), "no png template");
    ed
}

fn node(ed: &mut Editor, path: &[u32]) -> Value {
    let reply: Value = serde_json::from_str(&ed.template_node(0, path)).unwrap();
    assert_eq!(reply["status"], "ok", "{path:?}: {reply}");
    reply["node"].clone()
}

#[test]
fn a_signature_that_does_not_match_is_invalid_and_says_what_was_wanted() {
    let mut ed = editor(png(b"PK\x03\x04\r\n\x1a\n", 6));
    let sig = node(&mut ed, &[0]);
    assert_eq!(sig["problem"]["tier"], "invalid", "{sig}");
    assert_eq!(sig["problem"]["text"], "Does not match: expected \"\\x89PNG\\r\\n\\x1a\\n\"", "{sig}");
    // The value column says what the bytes are and nothing about what they
    // are not: the reason lives in `problem` now.
    assert!(!sig["value"].as_str().unwrap().contains("does not match"), "{sig}");
    // And `ok` is gone, so nothing in the web is reading a field that is not
    // sent any more.
    assert!(sig["ok"].is_null(), "{sig}");
    // The root counts it, without having read the rest of the file to do so.
    let root = node(&mut ed, &[]);
    assert_eq!(root["problems_within"][0], 1, "{root}");
    assert!(root["problem"].is_null(), "{root}");
}

#[test]
fn a_signature_that_matches_carries_no_problem() {
    let mut ed = editor(png(b"\x89PNG\r\n\x1a\n", 6));
    let sig = node(&mut ed, &[0]);
    assert!(sig["problem"].is_null(), "{sig}");
    let color = node(&mut ed, &[1, 0, 2, 3]);
    assert!(color["problem"].is_null(), "{color}");
    assert_eq!(color["value"], "rgba (6)", "{color}");
}

#[test]
fn a_colour_type_the_format_rules_out_is_invalid_and_lists_the_allowed_ones() {
    // PNG declares which colour types exist, so a ninth is not a value
    // Qubero has no name for: the format rules it out, and the constraint
    // outranks the missing name.
    let mut ed = editor(png(b"\x89PNG\r\n\x1a\n", 9));
    let color = node(&mut ed, &[1, 0, 2, 3]);
    assert_eq!(color["problem"]["tier"], "invalid", "{color}");
    assert_eq!(color["problem"]["text"], "Unknown or invalid: must be one of 0, 2, 3, 4, 6", "{color}");
    assert_eq!(color["value"], "9 (unrecognised)", "{color}");
    // The header the field sits in counts it, and so does the file.
    let ihdr = node(&mut ed, &[1, 0, 2]);
    assert_eq!(ihdr["problems_within"], serde_json::json!([1, 0]), "{ihdr}");
    let root = node(&mut ed, &[]);
    assert_eq!(root["problems_within"], serde_json::json!([1, 0]), "{root}");
}

#[test]
fn a_span_carries_the_verdict_the_node_carries() {
    let mut ed = editor(png(b"PK\x03\x04\r\n\x1a\n", 6));
    let reply: Value = serde_json::from_str(&ed.spans(0, 0.0, 512.0, 64)).unwrap();
    assert_eq!(reply["status"], "ok", "{reply}");
    let spans = reply["node"].as_array().expect("spans");
    let sig = spans.iter().find(|s| s["path"] == serde_json::json!([0])).unwrap_or_else(|| panic!("no signature span: {reply}"));
    assert_eq!(sig["problem"]["tier"], "invalid", "{sig}");
    assert_eq!(sig["problem"]["text"], "Does not match: expected \"\\x89PNG\\r\\n\\x1a\\n\"", "{sig}");
}

/// A PNG whose image data is in two IDAT chunks, with an Adler-32 one too
/// high, and where in the file its last byte is. The data is two scanline
/// bytes, stored.
fn png_with_wrong_adler() -> (Vec<u8>, usize) {
    let idat = [0x78, 0x01, 0x01, 0x02, 0x00, 0xfd, 0xff, 0x00, 0x05, 0x00, 0x07, 0x00, 0x07];
    let mut b = png(b"\x89PNG\r\n\x1a\n", 0);
    let end = b.len() - 12;
    b.splice(end..end, [chunk(b"IDAT", &idat[..9]), chunk(b"IDAT", &idat[9..])].concat());
    let last = b.len() - 12 - 4 - 1;
    (b, last)
}

fn ask(reply: String) -> Value {
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["status"], "ok", "{reply}");
    reply["node"].clone()
}

/// The check on the Adler-32 at the end of a PNG's joined image data. The
/// addresses it gives are in the joined stream, so it says so, and in the
/// stream's own tab they are the tab's.
#[test]
fn a_check_in_a_stream_says_which_bytes_its_addresses_are_in() {
    let (b, _) = png_with_wrong_adler();
    let mut ed = editor(b);
    assert_eq!(node(&mut ed, &[2, 0, 7])["name"], "adler32");
    let check = ask(ed.check_of(0, &[2, 0, 7]));
    assert_eq!((&check["place"], &check["unpacked_from"], &check["over"]), (&"joined".into(), &serde_json::json!([2.0, 7.0]), &Value::Null), "{check}");
    assert_eq!(check["stored_data"], false, "{check}");
    let verdict = ask(ed.run_check(0, &[2, 0, 7]));
    assert_eq!((&verdict["ok"], &verdict["computed"]), (&false.into(), &"0x00070006".into()), "{verdict}");
    assert_eq!(node(&mut ed, &[2, 0, 7])["problem"]["text"], "Mismatch: computed 0x00070006");

    let space = ask(ed.open_space(0, &[2]))["space"].as_f64().expect("the stream opens") as u32;
    let check = ask(ed.check_of(space, &[7]));
    assert_eq!((&check["place"], &check["unpacked_from"]), (&Value::Null, &serde_json::json!([2.0, 7.0])), "{check}");
    assert_eq!(ask(ed.template_node(space, &[7]))["problem"]["tier"], "invalid");

    // A check on a field of the file itself has addresses in the file.
    assert_eq!(ask(ed.check_of(0, &[1, 0, 3]))["place"], Value::Null);
}

/// An edit in the file's tab changes the mark in the tab of a stream that is
/// open beside it: to the checksum, and to the data the checksum is of.
#[test]
fn an_edit_in_the_file_changes_the_mark_in_an_open_streams_tab() {
    let (b, adler) = png_with_wrong_adler();
    // The last byte of the first chunk's data is the last scanline byte.
    let scanline = adler - 4 - 12;
    assert_eq!((b[adler], b[scanline]), (7, 5));
    let mut ed = editor(b);
    let space = ask(ed.open_space(0, &[2]))["space"].as_f64().expect("the stream opens") as u32;
    let marked = |ed: &mut Editor| {
        // Opened again, as the page does for a tab whose stream an edit closed.
        ask(ed.open_space(0, &[2]));
        ask(ed.template_node(space, &[7]));
        let verdict = ask(ed.run_check(space, &[7]));
        let mark = !ask(ed.template_node(space, &[7]))["problem"].is_null();
        assert_eq!(verdict["ok"], !mark, "{verdict}");
        assert_eq!(!node(ed, &[2, 0, 7])["problem"].is_null(), mark);
        mark
    };
    assert!(marked(&mut ed));
    ed.overwrite_bytes(adler as f64, &[6]);
    assert!(!marked(&mut ed), "the checksum is right now");
    ed.overwrite_bytes(scanline as f64, &[9]);
    assert!(marked(&mut ed), "the data is not what the checksum is of");
    ed.overwrite_bytes(scanline as f64, &[5]);
    assert!(!marked(&mut ed));
}

/// Undo, redo, and a byte inserted in front of everything, with the tab of the
/// stream left open.
#[test]
fn a_mark_in_an_open_streams_tab_follows_undo_and_inserted_bytes() {
    let (b, adler) = png_with_wrong_adler();
    let mut ed = editor(b);
    let space = ask(ed.open_space(0, &[2]))["space"].as_f64().expect("the stream opens") as u32;
    // Without opening the stream again, as a tab that nobody has clicked. A
    // field that can no longer be read has no mark.
    let marked = |ed: &mut Editor| {
        ed.run_check(space, &[7]);
        let reply: Value = serde_json::from_str(&ed.template_node(space, &[7])).unwrap();
        reply["node"]["problem"]["text"].as_str().is_some_and(|t| t.starts_with("Mismatch"))
    };
    assert!(marked(&mut ed));
    ed.overwrite_bytes(adler as f64, &[6]);
    assert!(!marked(&mut ed), "corrected");
    ed.undo();
    assert!(marked(&mut ed), "undone");
    ed.redo();
    assert!(!marked(&mut ed), "redone");
    ed.insert_bytes(0.0, &[0]);
    assert!(!marked(&mut ed), "no longer a PNG");
    ed.undo();
    ed.undo();
    assert!(marked(&mut ed), "both undone");
}
