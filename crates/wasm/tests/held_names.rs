//! A stream opened under the name of the file it holds, the way the web opens
//! one: the file's name is given before its template, and a stream's tab reads
//! its own streams under the name the stream was given.
//!
//! A Rubin alert has no signature, only a zero byte and a schema number, and
//! is recognised by its `.avro` extension. Inside a ZIP entry called
//! `x.avro.gz`, written the way Python's `gzip.compress` writes it, with no
//! name in the gzip header, it is two levels down: the entry is a gzip because
//! its bytes say so, and what the gzip holds is called `x.avro` because the
//! entry is called `x.avro.gz`. The files are made here, so these run
//! everywhere.

use qubero_core::checksum::crc32;
use qubero_wasm::Editor;
use serde_json::Value;

const CHUNK: u32 = 64 * 1024;

/// The front of a framed alert: a zero, schema 9.0, and some of a record.
fn framed_alert() -> Vec<u8> {
    let mut v = vec![0];
    v.extend_from_slice(&900u32.to_be_bytes());
    v.extend_from_slice(b"\x84\xb4\x82\x80\xc0\xea\xb1\x8e\x1c\x00\x00 the rest of the record");
    v
}

/// One gzip member with no name in its header.
fn gzip_of(content: &[u8]) -> Vec<u8> {
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    gz.extend(miniz_oxide::deflate::compress_to_vec(content, 6));
    gz.extend(crc32(content).to_le_bytes());
    gz.extend((content.len() as u32).to_le_bytes());
    gz
}

/// A ZIP of one entry called `name`, stored as it is, and the end record.
fn zip_of(name: &str, data: &[u8]) -> Vec<u8> {
    let mut v = b"PK\x03\x04".to_vec();
    v.extend_from_slice(&20u16.to_le_bytes());
    v.extend_from_slice(&[0; 12]); // flags, method 0, times, crc
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&(name.len() as u16).to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(name.as_bytes());
    v.extend_from_slice(data);
    v.extend_from_slice(b"PK\x05\x06");
    v.extend_from_slice(&[0; 18]);
    v
}

/// An editor over `file`, fed whole.
fn editor(file: &[u8]) -> Editor {
    let mut ed = Editor::new(file.len() as f64, CHUNK, 64);
    for (i, part) in file.chunks(CHUNK as usize).enumerate() {
        ed.feed_chunk(i as f64, part);
    }
    ed
}

/// What `open_space` answered, failing on anything but a tab.
fn opened(ed: &mut Editor, space: u32, path: &[u32]) -> Value {
    let reply: Value = serde_json::from_str(&ed.open_space(space, path)).unwrap();
    assert_eq!(reply["status"], "ok", "opening {path:?} from space {space}: {reply}");
    assert_ne!(reply["node"]["space"], 0.0, "opening {path:?} from space {space} gave no space: {reply}");
    reply["node"].clone()
}

#[test]
fn a_gzip_in_a_zip_entry_holds_the_entry_name_less_the_gz() {
    let mut ed = editor(&zip_of("alerts/x.avro.gz", &gzip_of(&framed_alert())));
    ed.set_name("bundle.zip");
    assert!(ed.set_template("zip"));

    // The entry's row says what it holds before it is opened.
    let row: Value = serde_json::from_str(&ed.template_node(0, &[0, 0, 1, 14])).unwrap();
    assert_eq!(row["node"]["held"]["name"], "x.avro.gz", "{row}");
    assert_eq!(row["node"]["held"]["from"]["kind"], "field");
    assert_eq!(row["node"]["held"]["from"]["field"], "name");

    let entry = opened(&mut ed, 0, &[0, 0, 1, 14]);
    assert_eq!(entry["template"], "gzip", "{entry}");
    assert_eq!(entry["held"]["name"], "x.avro.gz");
    let entry_space = entry["space"].as_f64().unwrap() as u32;

    // The entry's tab has a reading of its own, and that reading is told the
    // entry's name, so the gzip inside it holds `x.avro`.
    let alert = opened(&mut ed, entry_space, &[1]);
    assert_eq!(alert["template"], "avro", "{alert}");
    assert_eq!(alert["held"]["name"], "x.avro");
    assert_eq!(alert["held"]["from"]["kind"], "file");
    assert_eq!(alert["held"]["from"]["suffix"], ".gz");
    assert_eq!(alert["held"]["from"]["with"], "");

    // Asked again, the same tab with the same name.
    assert_eq!(opened(&mut ed, entry_space, &[1]), alert);
}

#[test]
fn a_name_given_after_the_template_reads_the_file_again() {
    let mut ed = editor(&gzip_of(&framed_alert()));
    assert!(ed.set_template("gzip"));
    let nameless = opened(&mut ed, 0, &[1]);
    assert_ne!(nameless["template"], "avro", "{nameless}");
    assert!(nameless["held"].is_null(), "{nameless}");

    ed.set_name("x.avro.gz");
    let named = opened(&mut ed, 0, &[1]);
    assert_eq!(named["template"], "avro", "{named}");
    assert_eq!(named["held"]["name"], "x.avro");
}
