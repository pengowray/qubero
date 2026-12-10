//! Tag dumps written by the Proxmark3 client (RRG/Iceman) as JSON.
//!
//! A dump is one JSON object. `FileType` says which kind of tag it came from,
//! and for most kinds `blocks` holds the tag's memory, one hex string per
//! block, keyed by block number. Each family's template reads the JSON with
//! hex readings on the strings that hold bytes, then joins the blocks by their
//! numbers into the tag's memory and reads that with the family's layout.
//!
//! The facts here come from `docs/rfid-proxmark-json.md` and
//! `docs/rfid-tag-layouts.md`, written in our own words. Proxmark3 is GPL and
//! none of its code is copied.
//!
//! Only MIFARE Classic has a template so far. The table lists every FileType
//! the client writes or loads, so that the recogniser and the families added
//! later share one list.

mod mfc;
mod proxmark;

use crate::template::Template;

/// A tag family: the tags whose dumps one template reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// MIFARE Classic Mini, 1K, 2K and 4K.
    Mfc,
    /// A FM11RF08S nonce capture, with or without a 1K memory.
    Fm11rf08s,
    /// MIFARE Ultralight and NTAG.
    Mfu,
    Iclass,
    /// ST25TB and SRx, through ISO 14443-B.
    St25tb,
    Iso15693,
    T55xx,
    /// EM4205/EM4305 and EM4469/EM4569.
    Em4x05,
    Em4x50,
    Hitag,
    /// LEGIC Prime.
    Legic,
    /// Topaz or Jewel, NFC Forum Type 1.
    Topaz,
    /// LTO cartridge memory.
    Lto,
    Cryptorf,
    /// Fudan FM11RF005SH and FM11RF08.
    Fudan,
    /// An NDEF message read from any tag.
    Ndef,
    /// DESFire card images and key files.
    Desfire,
    /// MIFARE Plus key files.
    Mfp,
    /// The whole memory in one `raw` string: `mem dump` and the MAD.
    Raw,
}

impl Family {
    /// The template that reads this family's dumps, for the families that
    /// have one yet.
    pub fn template_name(self) -> Option<&'static str> {
        match self {
            Family::Mfc => Some("proxmark-mfc"),
            _ => None,
        }
    }
}

/// One row of the table: a FileType and what its dump holds.
#[derive(Debug, Clone, Copy)]
pub struct Kind {
    /// The `FileType` string, exactly as the client writes it.
    pub file_type: &'static str,
    pub family: Family,
    /// Bytes in each entry of `blocks`. Nothing for a dump with no `blocks`
    /// (one `raw` string, or keys only), and for the ISO 15693 versions that
    /// give the size in `Card.bytesperpage`.
    pub block_bytes: Option<u32>,
    /// Whether the dump holds the tag's memory, so that its template has a
    /// `memory` field. Key files and nonce captures do not.
    pub has_memory: bool,
}

const fn kind(file_type: &'static str, family: Family, block_bytes: Option<u32>, has_memory: bool) -> Kind {
    Kind { file_type, family, block_bytes, has_memory }
}

/// Every FileType the Proxmark3 client writes or loads, from the catalogue in
/// `docs/rfid-proxmark-json.md`. `settings` and `hid credential` are left out:
/// they are not tag dumps, and the plain JSON reader serves them.
pub const KINDS: &[Kind] = &[
    kind("raw", Family::Raw, None, true),
    kind("mfcard", Family::Mfc, Some(16), true),
    kind("mfc v2", Family::Mfc, Some(16), true),
    kind("mfc v3", Family::Mfc, Some(16), true),
    kind("fm11rf08s_nonces", Family::Fm11rf08s, None, false),
    kind("fm11rf08s_nonces_with_data", Family::Fm11rf08s, Some(16), true),
    kind("fudan", Family::Fudan, Some(4), true),
    kind("mfu", Family::Mfu, Some(4), true),
    kind("hitag", Family::Hitag, Some(4), true),
    kind("hitag1", Family::Hitag, Some(4), true),
    kind("hitag2", Family::Hitag, Some(4), true),
    kind("hitags", Family::Hitag, Some(4), true),
    kind("hitagu", Family::Hitag, Some(4), true),
    kind("iclass", Family::Iclass, Some(8), true),
    kind("t55x7", Family::T55xx, Some(4), true),
    kind("t5555", Family::T55xx, Some(4), true),
    kind("14b", Family::St25tb, None, true),
    kind("14b v2", Family::St25tb, Some(4), true),
    kind("15693", Family::Iso15693, None, true),
    kind("15693 v2", Family::Iso15693, Some(4), true),
    kind("15693 v3", Family::Iso15693, Some(8), true),
    kind("15693 v4", Family::Iso15693, None, true),
    kind("15693 v5", Family::Iso15693, None, true),
    kind("legic", Family::Legic, None, true),
    kind("legic v2", Family::Legic, Some(16), true),
    kind("EM4205/EM4305", Family::Em4x05, Some(4), true),
    kind("EM4469/EM4569", Family::Em4x05, Some(4), true),
    kind("EM4X50", Family::Em4x50, Some(4), true),
    kind("topaz", Family::Topaz, Some(8), true),
    kind("lto", Family::Lto, Some(32), true),
    kind("cryptorf", Family::Cryptorf, Some(8), true),
    kind("ndef", Family::Ndef, Some(16), true),
    kind("mfp", Family::Mfp, None, false),
    kind("mfpkeys", Family::Mfp, None, false),
    kind("mfdes", Family::Desfire, None, false),
    kind("mfdes v1", Family::Desfire, None, false),
    kind("mfdes v2", Family::Desfire, None, false),
];

/// The row for a FileType, if the client knows it.
pub fn kind_of(file_type: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.file_type == file_type)
}

/// The template for a template name this module serves.
pub fn template(name: &str) -> Option<Template> {
    match name {
        "proxmark-mfc" => Some(mfc::template()),
        _ => None,
    }
}

/// Which template reads these bytes as a Proxmark3 dump, if any.
///
/// A dump is a JSON object whose `FileType` is a string the table knows and
/// whose family has a template. `Created` is not looked at: MifareClassicTool
/// and f02pm3 write their own name there, and the loader never reads it.
///
/// When the whole file is in `head` it is parsed. A longer file is looked
/// through for the `FileType` member instead, as the Claude theme probe does,
/// since the writers put it second, well inside the window.
pub fn proxmark_template(head: &[u8], len: u64) -> Option<&'static str> {
    let text = head.trim_ascii_start();
    if !text.starts_with(b"{") {
        return None;
    }
    let file_type = if len <= head.len() as u64 { parsed_file_type(head)? } else { scanned_file_type(text)? };
    kind_of(&file_type)?.family.template_name()
}

/// `FileType` from a parse of the whole file, when the root is an object and
/// the member is a string.
fn parsed_file_type(head: &[u8]) -> Option<String> {
    use crate::json::{parse, Kind};
    let Ok(val) = parse(head) else { return None };
    let Kind::Object(members) = val.kind else { return None };
    members.into_iter().find(|(k, _)| k == "FileType").and_then(|(_, v)| match v.kind {
        Kind::Text(s) => Some(s),
        _ => None,
    })
}

/// `FileType` found in the text, for a file too long to be parsed here: a
/// member of the root object, so the key, a colon, and a string with no
/// escapes in it. Every FileType in the table is plain ASCII, so a string
/// with a backslash is not one of them.
///
/// Only the root object's members count. A file of other things can hold a
/// dump record somewhere inside it, and is not a dump for that.
fn scanned_file_type(text: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"\"FileType\"";
    let mut depth = 0usize;
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b'"' => {
                if depth == 1 && text[i..].starts_with(KEY) {
                    let rest = text[i + KEY.len()..].trim_ascii_start();
                    if let Some(rest) = rest.strip_prefix(b":") {
                        let rest = rest.trim_ascii_start().strip_prefix(b"\"")?;
                        let end = rest.iter().position(|&b| b == b'"' || b == b'\\' || b == b'\n')?;
                        return (rest[end] == b'"').then(|| String::from_utf8_lossy(&rest[..end]).into_owned());
                    }
                }
                // Past the string, so that brackets inside it are not counted.
                i += 1;
                while i < text.len() && text[i] != b'"' {
                    i += if text[i] == b'\\' { 2 } else { 1 };
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_type_is_listed_twice() {
        for (i, k) in KINDS.iter().enumerate() {
            assert!(KINDS[i + 1..].iter().all(|o| o.file_type != k.file_type), "{} twice", k.file_type);
        }
    }

    #[test]
    fn a_classic_dump_is_told_by_its_file_type() {
        let dump = br#"{"Created":"MifareClassicTool","FileType":"mfcard","blocks":{}}"#;
        assert_eq!(proxmark_template(dump, dump.len() as u64), Some("proxmark-mfc"));
        let v2 = b"{\n  \"Created\": \"proxmark3\",\n  \"FileType\": \"mfc v2\"\n}";
        assert_eq!(proxmark_template(v2, v2.len() as u64), Some("proxmark-mfc"));
        // A family with no template yet, a FileType nobody writes, and one
        // that is not a string are all left to the JSON reader.
        for other in [&br#"{"FileType":"mfu"}"#[..], br#"{"FileType":"settings"}"#, br#"{"FileType":7}"#, br#"["FileType"]"#] {
            assert_eq!(proxmark_template(other, other.len() as u64), None, "{}", String::from_utf8_lossy(other));
        }
    }

    #[test]
    fn a_file_longer_than_the_window_is_told_by_the_text() {
        let head = b"{\n  \"Created\": \"proxmark3\",\n  \"FileType\" : \"mfc v3\",\n  \"blocks\": {";
        assert_eq!(proxmark_template(head, 1 << 20), Some("proxmark-mfc"));
        let other = b"{\n  \"FileType\": \"mfcards\",\n";
        assert_eq!(proxmark_template(other, 1 << 20), None);
        // A FileType inside something else in the file, or inside a string,
        // is not the file's.
        for other in [
            &b"{\"records\": [{\"FileType\": \"mfc v2\", \"blocks\": {}}]"[..],
            b"{\"note\": \"{\\\"FileType\\\": \\\"mfcard\\\"\", \"x\": {\"FileType\": \"mfcard\"}",
            b"{\"a\": \"}\", \"b\": [{\"FileType\": \"mfcard\"}",
        ] {
            assert_eq!(proxmark_template(other, 1 << 20), None, "{}", String::from_utf8_lossy(other));
        }
        let after = b"{\"Card\": {\"UID\": \"[{\"}, \"FileType\": \"mfcard\", \"blocks\": {";
        assert_eq!(proxmark_template(after, 1 << 20), Some("proxmark-mfc"));
    }
}
