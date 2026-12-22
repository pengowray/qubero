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
//! # Files
//!
//! This file holds the table of FileTypes, every template name, and the
//! recogniser. `proxmark.rs` holds what every dump shares, the generic
//! template, and the stub that a family reads with until its own file is
//! written. `mad.rs` holds the MIFARE Application Directory, which only
//! `mfc.rs` reads, and `ndef.rs` also holds the NDEF types every family reads
//! with. Each family has a file of its own, and each family file provides
//! the same functions, which only this file calls:
//!
//! - `pub(super) fn template(name: &str) -> Template`: the dump template,
//!   given the name it is registered under ([`Family::template_name`]).
//! - `pub(super) fn memory_template(name: &str) -> Template`: the tag's memory
//!   on its own, with no JSON around it, for the families that have one
//!   ([`Family::memory_template_name`]). Chosen by name only, never
//!   recognised. Build the memory type from one function with a Rust
//!   parameter saying whether the dump is around it (design A4), so that the
//!   dump template and this one read the memory the same way.
//!
//! A family file may change anything inside itself, but the names, the table
//! and the dispatch below are shared, so that the families can be written at
//! the same time without editing one file.

mod cryptorf;
mod desfire;
mod em4x05;
mod em4x50;
mod fm11rf08s;
mod fudan;
mod hitag;
mod iclass;
mod iso15693;
mod legic;
mod lto;
mod mad;
mod mfc;
mod mfp;
mod mfu;
mod ndef;
mod proxmark;
mod st25tb;
mod t55xx;
mod topaz;

use crate::template::{Template, Ty};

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
    /// No one family: the `raw` FileType, which `mem dump` and the MAD
    /// write, and FileTypes the table does not know whose dump has `blocks`.
    /// Read by the generic template in `proxmark.rs`.
    Generic,
}

impl Family {
    /// Every family, the generic one last.
    pub const ALL: &'static [Family] = &[
        Family::Mfc,
        Family::Fm11rf08s,
        Family::Mfu,
        Family::Iclass,
        Family::St25tb,
        Family::Iso15693,
        Family::T55xx,
        Family::Em4x05,
        Family::Em4x50,
        Family::Hitag,
        Family::Legic,
        Family::Topaz,
        Family::Lto,
        Family::Cryptorf,
        Family::Fudan,
        Family::Ndef,
        Family::Desfire,
        Family::Mfp,
        Family::Generic,
    ];

    /// The template that reads this family's dumps.
    pub fn template_name(self) -> &'static str {
        match self {
            Family::Mfc => "proxmark-mfc",
            Family::Fm11rf08s => "proxmark-fm11rf08s",
            Family::Mfu => "proxmark-mfu",
            Family::Iclass => "proxmark-iclass",
            Family::St25tb => "proxmark-st25tb",
            Family::Iso15693 => "proxmark-iso15693",
            Family::T55xx => "proxmark-t55xx",
            Family::Em4x05 => "proxmark-em4x05",
            Family::Em4x50 => "proxmark-em4x50",
            Family::Hitag => "proxmark-hitag",
            Family::Legic => "proxmark-legic",
            Family::Topaz => "proxmark-topaz",
            Family::Lto => "proxmark-lto",
            Family::Cryptorf => "proxmark-cryptorf",
            Family::Fudan => "proxmark-fudan",
            Family::Ndef => "proxmark-ndef",
            Family::Desfire => "proxmark-desfire",
            Family::Mfp => "proxmark-mfp",
            Family::Generic => "proxmark",
        }
    }

    /// The template that reads this family's memory on its own, as raw
    /// bytes with no JSON around them: what the companion app opens a tag's
    /// memory with. Nothing for the families with no memory (DESFire, MIFARE
    /// Plus), for FM11RF08S, whose memory is a MIFARE Classic 1K and reads
    /// with `rfid-mfc-memory`, and for the generic dump, which knows no
    /// layout.
    pub fn memory_template_name(self) -> Option<&'static str> {
        Some(match self {
            Family::Mfc => "rfid-mfc-memory",
            Family::Mfu => "rfid-mfu-memory",
            Family::Iclass => "rfid-iclass-memory",
            Family::St25tb => "rfid-st25tb-memory",
            Family::Iso15693 => "rfid-iso15693-memory",
            Family::T55xx => "rfid-t55xx-memory",
            Family::Em4x05 => "rfid-em4x05-memory",
            Family::Em4x50 => "rfid-em4x50-memory",
            Family::Hitag => "rfid-hitag-memory",
            Family::Legic => "rfid-legic-memory",
            Family::Topaz => "rfid-topaz-memory",
            Family::Lto => "rfid-lto-memory",
            Family::Cryptorf => "rfid-cryptorf-memory",
            Family::Fudan => "rfid-fudan-memory",
            Family::Ndef => "rfid-ndef-memory",
            Family::Fm11rf08s | Family::Desfire | Family::Mfp | Family::Generic => return None,
        })
    }

    /// The rows of the table for this family.
    pub fn kinds(self) -> impl Iterator<Item = &'static Kind> {
        KINDS.iter().filter(move |k| k.family == self)
    }

    /// The block size of the family's first row that has one: what a stub
    /// reads the memory in when nothing else says. ISO 15693 tags come with 4
    /// and 8 byte blocks, and this is 4.
    pub fn block_bytes(self) -> Option<u32> {
        self.kinds().find_map(|k| k.memory.block_bytes())
    }
}

/// Where a dump keeps the tag's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// In `blocks`, each this many bytes, keyed by block number. The last
    /// block of `legic v2` and `ndef` may be shorter.
    Blocks(u32),
    /// In `blocks`, each as many bytes as `Card.bytesperpage` says: ISO 15693
    /// `v4` and `v5`.
    BlocksSizedByCard,
    /// In one hex string, `raw`, the whole memory.
    Raw,
    /// Nowhere: a key file or a nonce capture.
    None,
}

impl Memory {
    pub fn block_bytes(self) -> Option<u32> {
        match self {
            Memory::Blocks(n) => Some(n),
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
    /// Where the dump keeps the tag's memory, so that its template has a
    /// `memory` field.
    pub memory: Memory,
}

impl Kind {
    pub fn has_memory(&self) -> bool {
        self.memory != Memory::None
    }
}

const fn kind(file_type: &'static str, family: Family, memory: Memory) -> Kind {
    Kind { file_type, family, memory }
}

use Memory::{Blocks, BlocksSizedByCard, Raw};

/// Every FileType the Proxmark3 client writes or loads, from the catalogue in
/// `docs/rfid-proxmark-json.md`. `settings` and `hid credential` are left out:
/// they are not tag dumps, and the plain JSON reader serves them.
pub const KINDS: &[Kind] = &[
    kind("raw", Family::Generic, Raw),
    kind("mfcard", Family::Mfc, Blocks(16)),
    kind("mfc v2", Family::Mfc, Blocks(16)),
    kind("mfc v3", Family::Mfc, Blocks(16)),
    kind("fm11rf08s_nonces", Family::Fm11rf08s, Memory::None),
    kind("fm11rf08s_nonces_with_data", Family::Fm11rf08s, Blocks(16)),
    kind("fudan", Family::Fudan, Blocks(4)),
    kind("mfu", Family::Mfu, Blocks(4)),
    kind("hitag", Family::Hitag, Blocks(4)),
    kind("hitag1", Family::Hitag, Blocks(4)),
    kind("hitag2", Family::Hitag, Blocks(4)),
    kind("hitags", Family::Hitag, Blocks(4)),
    kind("hitagu", Family::Hitag, Blocks(4)),
    kind("iclass", Family::Iclass, Blocks(8)),
    kind("t55x7", Family::T55xx, Blocks(4)),
    kind("t5555", Family::T55xx, Blocks(4)),
    kind("14b", Family::St25tb, Raw),
    kind("14b v2", Family::St25tb, Blocks(4)),
    kind("15693", Family::Iso15693, Raw),
    kind("15693 v2", Family::Iso15693, Blocks(4)),
    kind("15693 v3", Family::Iso15693, Blocks(8)),
    kind("15693 v4", Family::Iso15693, BlocksSizedByCard),
    kind("15693 v5", Family::Iso15693, BlocksSizedByCard),
    kind("legic", Family::Legic, Raw),
    kind("legic v2", Family::Legic, Blocks(16)),
    kind("EM4205/EM4305", Family::Em4x05, Blocks(4)),
    kind("EM4469/EM4569", Family::Em4x05, Blocks(4)),
    kind("EM4X50", Family::Em4x50, Blocks(4)),
    kind("topaz", Family::Topaz, Blocks(8)),
    kind("lto", Family::Lto, Blocks(32)),
    kind("cryptorf", Family::Cryptorf, Blocks(8)),
    kind("ndef", Family::Ndef, Blocks(16)),
    kind("mfp", Family::Mfp, Memory::None),
    kind("mfpkeys", Family::Mfp, Memory::None),
    kind("mfdes", Family::Desfire, Memory::None),
    kind("mfdes v1", Family::Desfire, Memory::None),
    kind("mfdes v2", Family::Desfire, Memory::None),
];

/// The row for a FileType, if the client knows it.
pub fn kind_of(file_type: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.file_type == file_type)
}

/// Every template name this module serves: each family's dump template, then
/// each memory template. `BUILTIN` lists the same names, and a test checks
/// that the two agree.
pub fn template_names() -> impl Iterator<Item = &'static str> {
    Family::ALL.iter().map(|f| f.template_name()).chain(Family::ALL.iter().filter_map(|f| f.memory_template_name()))
}

/// The template for a template name this module serves.
pub fn template(name: &str) -> Option<Template> {
    if let Some(&f) = Family::ALL.iter().find(|f| f.template_name() == name) {
        return Some(match f {
            Family::Mfc => mfc::template(name),
            Family::Fm11rf08s => fm11rf08s::template(name),
            Family::Mfu => mfu::template(name),
            Family::Iclass => iclass::template(name),
            Family::St25tb => st25tb::template(name),
            Family::Iso15693 => iso15693::template(name),
            Family::T55xx => t55xx::template(name),
            Family::Em4x05 => em4x05::template(name),
            Family::Em4x50 => em4x50::template(name),
            Family::Hitag => hitag::template(name),
            Family::Legic => legic::template(name),
            Family::Topaz => topaz::template(name),
            Family::Lto => lto::template(name),
            Family::Cryptorf => cryptorf::template(name),
            Family::Fudan => fudan::template(name),
            Family::Ndef => ndef::template(name),
            Family::Desfire => desfire::template(name),
            Family::Mfp => mfp::template(name),
            Family::Generic => proxmark::generic_template(name),
        });
    }
    let &f = Family::ALL.iter().find(|f| f.memory_template_name() == Some(name))?;
    Some(match f {
        Family::Mfc => mfc::memory_template(name),
        Family::Mfu => mfu::memory_template(name),
        Family::Iclass => iclass::memory_template(name),
        Family::St25tb => st25tb::memory_template(name),
        Family::Iso15693 => iso15693::memory_template(name),
        Family::T55xx => t55xx::memory_template(name),
        Family::Em4x05 => em4x05::memory_template(name),
        Family::Em4x50 => em4x50::memory_template(name),
        Family::Hitag => hitag::memory_template(name),
        Family::Legic => legic::memory_template(name),
        Family::Topaz => topaz::memory_template(name),
        Family::Lto => lto::memory_template(name),
        Family::Cryptorf => cryptorf::memory_template(name),
        Family::Fudan => fudan::memory_template(name),
        Family::Ndef => ndef::memory_template(name),
        Family::Fm11rf08s | Family::Desfire | Family::Mfp | Family::Generic => return None,
    })
}

/// Which template reads these bytes as a Proxmark3 dump, if any.
///
/// A dump is a JSON object whose `FileType` is a string. A FileType the table
/// knows picks its family's template. One it does not know picks the generic
/// template when the root also has a `blocks` object whose members are all
/// hex strings, which needs a parse, so only a file inside the window can be
/// told that way. `Created` is not looked at: MifareClassicTool and f02pm3
/// write their own name there, and the loader never reads it.
///
/// When the whole file is in `head` it is parsed. A longer file is looked
/// through for the `FileType` member instead, as the Claude theme probe does,
/// since the writers put it second, well inside the window.
///
/// The text may have comments in it, which JSON does not allow. It is parsed
/// as JSON first. A file that has comments and is not a dump is left to the
/// JSON reader, which refuses it.
pub fn proxmark_template(head: &[u8], len: u64) -> Option<&'static str> {
    use crate::codec::{hex, Codec};
    use crate::json::{parse_allowing, past_spaces_and_comments, Kind as J};
    let text = past_spaces_and_comments(head);
    if !text.starts_with(b"{") {
        return None;
    }
    if len > head.len() as u64 {
        return Some(kind_of(&scanned_file_type(text)?)?.family.template_name());
    }
    let Ok(val) = parse_allowing(head, true) else { return None };
    let J::Object(members) = val.kind else { return None };
    let member = |name: &str| members.iter().find(|(k, _)| k == name).map(|(_, v)| &v.kind);
    let Some(J::Text(file_type)) = member("FileType") else { return None };
    if let Some(k) = kind_of(file_type) {
        return Some(k.family.template_name());
    }
    let Some(J::Object(blocks)) = member("blocks") else { return None };
    // What `proxmark::hex_block` reads, `-` digits included. Dashes alone are
    // not a sign of a dump, so one block has to have a byte that is known.
    let hex = |v: &J| matches!(v, J::Text(s) if !s.is_empty() && hex::fault_in(Codec::HexOrDash, s.as_bytes()).is_none());
    let known = |v: &J| matches!(v, J::Text(s) if hex::any_known(s.as_bytes()));
    (blocks.iter().all(|(_, v)| hex(&v.kind)) && blocks.iter().any(|(_, v)| known(&v.kind))).then_some(Family::Generic.template_name())
}

/// `FileType` found in the text, for a file too long to be parsed here: a
/// member of the root object, so the key, a colon, and a string with no
/// escapes in it. Every FileType in the table is plain ASCII, so a string
/// with a backslash is not one of them.
///
/// Only the root object's members count. A file of other things can hold a
/// dump record somewhere inside it, and is not a dump for that.
fn scanned_file_type(text: &[u8]) -> Option<String> {
    use crate::json::past_spaces_and_comments as past;
    const KEY: &[u8] = b"\"FileType\"";
    let mut depth = 0usize;
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b'"' => {
                if depth == 1 && text[i..].starts_with(KEY) {
                    let rest = past(&text[i + KEY.len()..]);
                    if let Some(rest) = rest.strip_prefix(b":") {
                        let rest = past(rest).strip_prefix(b"\"")?;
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
            // Past a comment, so that brackets and quotes in it are not
            // counted.
            b'/' => {
                let after = text.len() - past(&text[i..]).len();
                if after > i {
                    i = after;
                    continue;
                }
                // A `/*` that does not end in the window hides the rest.
                if text[i..].starts_with(b"/*") {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// This structure with help text on those of its fields that `docs` names.
/// For a structure whose fields differ from one layout to another: it leaves
/// out the text of a field that this layout does not have, where `field_doc`
/// stops a debug build.
fn docs_where_present(ty: Ty, docs: &[(&str, &str)]) -> Ty {
    let names: Vec<String> = match &ty {
        Ty::Struct(s) => docs.iter().filter(|(name, _)| s.has_field(name)).map(|(name, _)| name.to_string()).collect(),
        _ => vec![],
    };
    docs.iter().filter(|(name, _)| names.iter().any(|n| n == name)).fold(ty, |ty, (name, doc)| ty.field_doc(name, doc))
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
        let mfu = br#"{"FileType":"mfu"}"#;
        assert_eq!(proxmark_template(mfu, mfu.len() as u64), Some("proxmark-mfu"));
        // A FileType that is not a dump, one nobody writes, and one that is
        // not a string are all left to the JSON reader.
        for other in [&br#"{"FileType":"settings"}"#[..], br#"{"FileType":"xyz"}"#, br#"{"FileType":7}"#, br#"["FileType"]"#] {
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

    /// Comments are read past wherever they are, with quotes and brackets in
    /// them, whether the file is parsed whole or looked through. A file with
    /// comments that is not a dump is not recognised here.
    #[test]
    fn a_dump_with_comments_is_told_by_its_file_type() {
        for dump in [
            &b"// my card {\n{\"Created\": \"proxmark3\", // \"FileType\": \"mfc v2\"\n\"FileType\" /* } */ : // x\n \"mfu\", \"blocks\": {\"0\": \"00112233\" // repeat }}\n}}"[..],
            b"{\"u\": \"http://x\", \"FileType\": \"mfu\" /* {\" */}",
        ] {
            assert_eq!(proxmark_template(dump, dump.len() as u64), Some("proxmark-mfu"));
            assert_eq!(proxmark_template(dump, 1 << 20), Some("proxmark-mfu"));
        }
        for other in [&b"{\"a\": 1 // x\n}"[..], b"{// \"FileType\": \"mfu\"\n}", b"{\"FileType\": \"mfu\" /* }"] {
            assert_eq!(proxmark_template(other, other.len() as u64), None, "{}", String::from_utf8_lossy(other));
        }
        assert_eq!(proxmark_template(b"{// \"FileType\": \"mfu\"\n \"a\": ", 1 << 20), None);
        let generic = b"{\"FileType\":\"xyz\",\"blocks\":{\"0\":\"00112233\" // x\n}}";
        assert_eq!(proxmark_template(generic, generic.len() as u64), Some("proxmark"));
    }

    #[test]
    fn every_template_name_is_listed_once_in_builtin_and_builds() {
        let builtin = crate::formats::builtin_names();
        for name in template_names() {
            assert_eq!(builtin.iter().filter(|b| **b == name).count(), 1, "{name}");
            let t = crate::formats::template(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(t.name, name);
        }
        let ours: Vec<_> = template_names().collect();
        for b in builtin.iter().filter(|b| b.starts_with("proxmark") || b.starts_with("rfid-")) {
            assert!(ours.contains(b), "{b} is in BUILTIN but rfid does not serve it");
        }
    }

    #[test]
    fn every_file_type_picks_its_family_and_no_memory_template_is_recognised() {
        for k in KINDS {
            let dump = format!(r#"{{"Created":"proxmark3","FileType":"{}","blocks":{{}}}}"#, k.file_type);
            let got = proxmark_template(dump.as_bytes(), dump.len() as u64);
            assert_eq!(got, Some(k.family.template_name()), "{}", k.file_type);
            assert!(!got.unwrap().ends_with("-memory"));
        }
    }

    #[test]
    fn an_unknown_file_type_with_hex_blocks_is_generic() {
        let dump = br#"{"FileType":"xyz","blocks":{"0":"00112233","1":"44556677"}}"#;
        assert_eq!(proxmark_template(dump, dump.len() as u64), Some("proxmark"));
        // Blocks that are not all hex, no blocks at all, and an unknown
        // FileType in a file too long to parse are left to the JSON reader.
        for other in [&br#"{"FileType":"xyz","blocks":{"0":"0011","1":"hello"}}"#[..], br#"{"FileType":"xyz","blocks":{}}"#, br#"{"FileType":"xyz"}"#] {
            assert_eq!(proxmark_template(other, other.len() as u64), None, "{}", String::from_utf8_lossy(other));
        }
        assert_eq!(proxmark_template(&dump[..30], 1 << 20), None);
    }
}
