//! Proxmark3 CryptoRF dumps, read with the `proxmark-cryptorf` template.
//!
//! Every memory here is synthetic: made in the test, with made-up IDs, keys
//! and passwords, from the layout in the module doc of
//! `formats/rfid/cryptorf.rs`. No tag was read to make them, and the sample
//! collection has no CryptoRF dump.

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const DUMP: &str = "proxmark-cryptorf";
const MEMORY: &str = "rfid-cryptorf-memory";

/// A dump, or a tag's bare memory, open in the template `template`.
struct Open {
    ev: Evaluator,
    d: Document<MemSource>,
    /// The path to the memory's layout.
    root: Vec<usize>,
}

/// The JSON opened with the template it is recognised as, which has to be
/// this family's.
fn dump(json: &str) -> Open {
    let bytes = json.as_bytes().to_vec();
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    assert_eq!(formats::sniff_named(head, bytes.len() as u64, "made.json"), Some(DUMP));
    Open { ev: Evaluator::new(formats::template(DUMP).unwrap()), d: Document::new(MemSource(bytes)), root: vec![1, 0] }
}

/// The bytes opened with the family's template for a memory on its own.
fn bare(bytes: &[u8]) -> Open {
    Open { ev: Evaluator::new(formats::template(MEMORY).unwrap()), d: Document::new(MemSource(bytes.to_vec())), root: vec![] }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

impl Open {
    /// The path a list of names reaches from the memory's layout. A number
    /// steps to that element of a list.
    fn path(&mut self, names: &[&str]) -> Vec<usize> {
        let mut p = self.root.clone();
        for name in names {
            match name.parse::<usize>() {
                Ok(i) => p.push(i),
                Err(_) => p = self.ev.child_named(&self.d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}")),
            }
        }
        p
    }

    fn node(&mut self, names: &[&str]) -> NodeInfo {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap_or_else(|e| panic!("{names:?}: {e:?}"))
    }

    fn int(&mut self, names: &[&str]) -> i128 {
        let v = self.node(names).value;
        v.as_int().unwrap_or_else(|| panic!("{names:?} is {v:?}"))
    }

    /// The name an enum gives its value.
    fn word(&mut self, names: &[&str]) -> String {
        match self.node(names).value {
            Value::Enum { name: Some(n), .. } => n,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    fn bytes(&mut self, names: &[&str]) -> Vec<u8> {
        match self.node(names).value {
            Value::Bytes { preview, .. } => preview,
            other => panic!("{names:?} is {other:?}"),
        }
    }

    /// Where a field is in the memory, and how long, in bytes. A field with
    /// bytes missing from the dump has both too.
    fn at(&mut self, names: &[&str]) -> (u64, u64) {
        let p = self.path(names);
        let n = self.ev.row(&self.d, &p).unwrap();
        (n.offset_bits / 8, n.size_bits / 8)
    }

    fn there(&mut self, names: &[&str]) -> bool {
        !self.node(names).absent
    }

    fn count(&mut self, names: &[&str]) -> u64 {
        self.node(names).child_count
    }

    /// Whether the field's bytes are missing from the dump.
    fn unread(&mut self, names: &[&str]) -> bool {
        let p = self.path(names);
        matches!(self.ev.node(&self.d, &p), Err(EvalError::Failed(_)))
    }

    /// The names of the fields marked as wrong values, in the whole file. Every
    /// node is read on the way. One that does not read is a failure, unless
    /// `holes` says that the dump has bytes missing.
    fn marked(&mut self, holes: bool) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(vec![], holes, &mut out);
        out
    }

    fn walk(&mut self, path: Vec<usize>, holes: bool, out: &mut Vec<String>) {
        let n = match self.ev.node(&self.d, &path) {
            Ok(n) => n,
            Err(_) if holes => return,
            Err(e) => panic!("{path:?} does not read: {e:?}"),
        };
        match self.ev.valid_of(&self.d, &path) {
            Ok(Some(v)) if !v.ok => out.push(n.name.to_string()),
            Err(e) if !holes => panic!("{path:?} ({}) cannot be checked: {e:?}", n.name),
            _ => {}
        }
        for i in 0..n.child_count as usize {
            self.walk([path.as_slice(), &[i]].concat(), holes, out);
        }
    }

    /// Every node reads, and nothing is marked as a wrong value.
    fn is_clean(&mut self) {
        assert_eq!(self.marked(false), Vec::<String>::new());
        assert_eq!(self.ev.node(&self.d, &[]).unwrap().problems_within, (0, 0));
    }
}

/// A dump's `blocks`: `memory` in pieces of `size` bytes keyed by number,
/// without the blocks in `missing`.
fn blocks(memory: &[u8], size: usize, missing: &[usize]) -> String {
    let all = memory.chunks(size).enumerate().filter(|(n, _)| !missing.contains(n));
    all.map(|(n, b)| format!("\"{n}\": \"{}\"", hex(b))).collect::<Vec<_>>().join(", ")
}

// ---------------------------------------------------------------------------
// Made-up tags

fn cryptorf(memory: &[u8], missing: &[usize]) -> String {
    format!(r#"{{"Created": "proxmark3", "FileType": "cryptorf", "blocks": {{{}}}}}"#, blocks(memory, 8, missing))
}

/// Configuration memory with every register at the value the data sheet gives
/// as its default, and the density code `code`.
fn configuration(code: u8) -> Vec<u8> {
    let rf = code == 0x22;
    let mut m = vec![0xFF; 256];
    m[..8].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 1, 2, 3, code]);
    m[8..16].copy_from_slice(&[0x10, 0x31, 0, 0, 0xAA, 0xBB, 0xC2, 0x01]);
    m[0x10..0x18].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    m[0x18] = if rf { 0x7C } else { 0xFF };
    if rf {
        for counter in [0x50, 0x60, 0x70, 0x80, 0xB0, 0xB4, 0xB8, 0xBC, 0xC0, 0xC4, 0xE8, 0xEC] {
            m[counter] = 0x55;
        }
    }
    m
}

#[test]
fn every_chip_by_its_density_code() {
    for (code, chip, zones) in [
        (0x22, "AT88RF04C, 4 Kbit", 4),
        (0x33, "AT88SC0808CRF, 8 Kbit", 8),
        (0x44, "AT88SC1616CRF, 16 Kbit", 16),
        (0x54, "AT88SC3216CRF, 32 Kbit", 16),
        (0x64, "AT88SC6416CRF, 64 Kbit", 16),
    ] {
        for mut o in [dump(&cryptorf(&configuration(code), &[])), bare(&configuration(code))] {
            o.is_clean();
            assert_eq!(o.word(&["anticollision", "density_code"]), chip);
            assert_eq!(o.count(&["zones"]), zones);
            assert_eq!(o.at(&["zones"]), (0x20, zones * 2));
            assert_eq!(o.there(&["reserved_zones"]), zones < 16);
            assert_eq!(o.at(&["issuer_code"]), (0x40, 16));
            assert_eq!(o.at(&["key_sets", "3"]), (0x80, 16));
            assert_eq!(o.at(&["secret_seeds", "3"]), (0xA8, 8));
            assert_eq!(o.at(&["forbidden"]), (0xF0, 16));
            assert_eq!(o.word(&["zones", "1", "password"]), "no password");
            assert_eq!(o.word(&["zones", "1", "security"]), "none");
            assert_eq!(o.word(&["password_sets", "1", "read_attempts"]), "no failed attempts");
            let set_7: &[&str] = if code == 0x22 { &["password_set_7"] } else { &["password_sets", "7"] };
            assert_eq!(o.at(set_7), (0xE8, 8));
        }
    }
}

/// Register values worked out by hand from the data sheet's Figures H-1, H-5
/// and H-7 and Tables I-3 and J-9.
#[test]
fn the_registers_of_an_at88sc1616crf() {
    let mut m = configuration(0x44);
    // Zone 2, AR 0x92 = 10 010 0 1 0 and then PR 0x4D = 01 00 1 101: a
    // password to write, security 010 (reserved), write lock on.
    // Zone 3, AR 0x5F = 01 011 1 1 1 and PR 0xFA = 11 11 1 010.
    m[0x24..0x28].copy_from_slice(&[0x92, 0x4D, 0x5F, 0xFA]);
    // DCR 0x6F = 0 1 1 0 1 111: supervisor mode and extended trials on.
    m[0x18] = 0x6F;
    // One failed write password, and a read password that is locked.
    m[0xB0..0xB8].copy_from_slice(&[0xEE, 0xA1, 0xA2, 0xA3, 0x00, 0xB1, 0xB2, 0xB3]);
    m[0x60] = 0xC0;
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["zones", "2", "password"]), "password to write");
    assert_eq!(o.word(&["zones", "2", "security"]), "reserved");
    assert_eq!(o.word(&["zones", "2", "write_lock_mode"]), "on");
    assert_eq!(o.word(&["zones", "2", "modify_forbidden"]), "off");
    assert_eq!(o.word(&["zones", "2", "program_only"]), "on");
    assert_eq!(o.int(&["zones", "2", "key_set"]), 1);
    assert_eq!(o.int(&["zones", "2", "program_only_key_set"]), 0);
    assert_eq!(o.int(&["zones", "2", "password_set"]), 5);
    assert_eq!(o.word(&["zones", "3", "password"]), "passwords to read and write");
    assert_eq!(o.word(&["zones", "3", "security"]), "authentication to read and write");
    assert_eq!(o.int(&["zones", "3", "password_set"]), 2);
    assert_eq!(o.word(&["dcr", "sme"]), "on");
    assert_eq!(o.word(&["dcr", "uat"]), "off");
    assert_eq!(o.word(&["dcr", "eta"]), "on");
    assert_eq!(o.word(&["password_sets", "0", "write_attempts"]), "1 failed attempt");
    assert_eq!(o.bytes(&["password_sets", "0", "write_password"]), [0xA1, 0xA2, 0xA3]);
    assert_eq!(o.word(&["password_sets", "0", "read_attempts"]), "locked");
    assert_eq!(o.bytes(&["password_sets", "0", "read_password"]), [0xB1, 0xB2, 0xB3]);
    assert_eq!(o.word(&["key_sets", "1", "attempts"]), "6 failed attempts");
    assert_eq!(o.word(&["anticollision", "rbmax"]), "24 bytes");
    assert_eq!(o.word(&["anticollision", "afi", "family"]), "identification");
    assert_eq!(o.bytes(&["anticollision", "cmc"]), [0xAA, 0xBB, 0xC2, 0x01]);
}

/// The AT88RF04C's own registers: Figures H-3, H-6 and H-8 and Table I-5. Its
/// default DCR is 0x7C: supervisor mode, the write checksum timeout and the
/// read checksum option are on.
#[test]
fn the_registers_of_an_at88rf04c() {
    let mut m = configuration(0x22);
    // Zone 0, AR 0xD6 = 11 010 1 1 0 and KR 0x68 = 01 10 1 000. Bit 0 of the AR
    // is program only (PGO) in zone 1, and reserved in the other zones.
    m[0x20..0x22].copy_from_slice(&[0xD6, 0x68]);
    m[0x22] = 0xFE;
    m[0xE8] = 0xAA;
    let mut o = bare(&m);
    o.is_clean();
    assert_eq!(o.word(&["zones", "0", "security"]), "authentication to read, encryption to write");
    assert_eq!((o.int(&["zones", "0", "key_set"]), o.int(&["zones", "0", "read_only_key_set"])), (1, 2));
    assert_eq!(o.int(&["zones", "0", "password_set"]), 0);
    assert_eq!(["sme", "uat", "wcs", "rcs"].map(|f| o.word(&["dcr", f])), ["on", "off", "on", "on"]);
    assert_eq!(o.int(&["anticollision", "hwr"]), 0xC201);
    assert_eq!(o.bytes(&["anticollision", "cmc"]), [0xAA, 0xBB]);
    assert_eq!(o.word(&["password_set_7", "write_attempts"]), "locked");
    assert_eq!(o.word(&["zones", "1", "program_only"]), "on");
    assert_eq!([0, 1, 2, 3].map(|z| o.there(&["zones", ["0", "1", "2", "3"][z], "program_only"])), [false, true, false, false]);
    assert_eq!(o.int(&["zones", "0", "rfu_0"]), 0);
    assert_eq!(o.at(&["udsn"]), (0x10, 8));
    assert_eq!(o.at(&["reserved_passwords"]), (0xC8, 32));
}

/// A counter byte that the data sheet gives no count for is noted as a value
/// without a name.
#[test]
fn a_counter_with_no_meaning_is_noted() {
    let mut m = configuration(0x44);
    m[0xB0] = 0x12;
    let mut o = bare(&m);
    // Reading every field is what finds it.
    assert!(o.marked(false).is_empty());
    assert_eq!(o.ev.node(&o.d, &[]).unwrap().problems_within, (0, 1));
}

/// The two sizes `hf cryptorf dump` saves, 4 bytes at a time, and the 1024
/// bytes of `esave`.
#[test]
fn the_dumps_the_client_saves_are_blocks() {
    for (bytes, count) in [(64, 16), (512, 128), (1024, 128)] {
        let m: Vec<u8> = (0..bytes).map(|i| i as u8).collect();
        for mut o in [dump(&cryptorf(&m, &[])), bare(&m)] {
            o.is_clean();
            assert_eq!(o.count(&["blocks"]), count);
            assert_eq!(o.at(&["blocks", "2"]), if bytes == 1024 { (16, 8) } else { (8, 4) });
        }
    }
}

#[test]
fn a_missing_block_and_unread_digits() {
    // JSON block 4 is the zones' first 8 bytes, and block 3 has the DCR.
    let json = cryptorf(&configuration(0x44), &[4]).replacen("\"1122334401020344\"", "\"112233440102--44\"", 1);
    let mut o = dump(&json);
    assert!(o.marked(true).is_empty());
    assert!(o.unread(&["zones", "0", "password"]) && o.unread(&["anticollision", "application_data"]));
    assert_eq!(o.word(&["zones", "4", "password"]), "no password");
    assert_eq!(o.word(&["anticollision", "density_code"]), "AT88SC1616CRF, 16 Kbit");
    assert_eq!(o.at(&["issuer_code"]), (0x40, 16));
    // Without the density code the memory can't be told from any other.
    let mut o = dump(&cryptorf(&configuration(0x44), &[0]));
    assert!(o.marked(true).is_empty());
    assert_eq!(o.count(&["blocks"]), 32);
    assert!(o.unread(&["blocks", "0"]) && !o.unread(&["blocks", "1"]));
    // A missing block in a dump of 4-byte blocks takes two of them.
    let mut o = dump(&cryptorf(&[9; 64], &[1]));
    let unread: Vec<usize> = (0..16).filter(|i| o.unread(&["blocks", &i.to_string()])).collect();
    assert_eq!(unread, [2, 3]);
}

#[test]
fn other_sizes_and_other_density_codes() {
    let mut o = bare(&configuration(0x45));
    o.is_clean();
    assert_eq!(o.count(&["blocks"]), 32);
    let mut o = bare(&configuration(0x44)[..250]);
    o.is_clean();
    assert_eq!((o.count(&["blocks"]), o.at(&["rest"])), (31, (248, 2)));
    bare(&[1]).is_clean();
}
