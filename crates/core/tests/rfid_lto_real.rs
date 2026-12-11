//! LTO cartridge memory, read with the `proxmark-lto` and `rfid-lto-memory`
//! templates.
//!
//! No real dump was at hand. The three memories in `fixtures/rfid/lto` are
//! made by the script beside them, with made-up serial numbers, names and
//! counts, and real CRCs. `lto1.bin` has the page addresses of the example in
//! ECMA-319, tables D.24 to D.26. Expected values are worked out by hand from
//! the standard.

use std::collections::BTreeMap;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

type Doc = Document<MemSource>;

const LTO1: &[u8] = include_bytes!("fixtures/rfid/lto/lto1.bin");
const LTO2: &[u8] = include_bytes!("fixtures/rfid/lto/lto2.bin");
const LTO6: &[u8] = include_bytes!("fixtures/rfid/lto/lto6.bin");

/// Blocks the Proxmark3 client reads from a type 1 chip, and the blocks it
/// always saves.
const READ: usize = 101;
const SAVED: usize = 255;

/// What the Proxmark3 client saves for a chip with these bytes: 255 blocks,
/// and for a 4 KB chip only the first 101 of them read.
fn saved(memory: &[u8]) -> Vec<u8> {
    let mut out = memory[..memory.len().min(SAVED * 32)].to_vec();
    if memory.len() == 4096 {
        out.truncate(READ * 32);
    }
    out.resize(SAVED * 32, 0);
    out
}

/// The blocks of a dump, as the text of each.
struct Dump(BTreeMap<usize, String>);

impl Dump {
    fn of(memory: &[u8]) -> Dump {
        Dump(memory.chunks(32).map(|b| b.iter().map(|b| format!("{b:02X}")).collect()).enumerate().collect())
    }

    fn without(mut self, block: usize) -> Dump {
        self.0.remove(&block);
        self
    }

    /// With the bytes from `at` unread, as `-` digits.
    fn unread(mut self, at: usize, len: usize) -> Dump {
        for at in at..at + len {
            let i = at % 32 * 2;
            self.0.get_mut(&(at / 32)).unwrap().replace_range(i..i + 2, "--");
        }
        self
    }

    fn open(&self) -> File {
        let blocks: Vec<String> = self.0.iter().map(|(n, hex)| format!("\"{n}\": \"{hex}\"")).collect();
        let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"lto\", \"blocks\": {{{}}}}}", blocks.join(", "));
        let bytes = json.into_bytes();
        let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
        assert_eq!(formats::sniff_named(head, bytes.len() as u64, "made.json"), Some("proxmark-lto"));
        File { ev: Evaluator::new(formats::template("proxmark-lto").unwrap()), d: Document::new(MemSource(bytes)), memory: vec![1, 0] }
    }
}

/// `memory` with two bytes at `at` changed.
fn with_word(memory: &[u8], at: usize, word: u16) -> Vec<u8> {
    let mut out = memory.to_vec();
    out[at..at + 2].copy_from_slice(&word.to_be_bytes());
    out
}

struct File {
    ev: Evaluator,
    d: Doc,
    memory: Vec<usize>,
}

impl File {
    fn path(&mut self, names: &str) -> Vec<usize> {
        self.find(names).unwrap_or_else(|| panic!("no {names}"))
    }

    /// The node a dotted path of names and numbers reaches from the memory.
    fn find(&mut self, names: &str) -> Option<Vec<usize>> {
        let mut p = self.memory.clone();
        for name in names.split('.').filter(|n| !n.is_empty()) {
            match name.parse() {
                Ok(i) => p.push(i),
                Err(_) => p = self.ev.child_named(&self.d, &p, name).unwrap()?,
            }
        }
        Some(p)
    }

    fn node(&mut self, names: &str) -> NodeInfo {
        let p = self.path(names);
        self.ev.node(&self.d, &p).unwrap_or_else(|e| panic!("{names}: {e:?}"))
    }

    fn has(&mut self, names: &str) -> bool {
        self.find(names).is_some_and(|p| !self.ev.node(&self.d, &p).unwrap().absent)
    }

    fn int(&mut self, names: &str) -> i128 {
        match self.node(names).value {
            Value::Enum { raw, .. } => raw,
            v => v.as_int().unwrap_or_else(|| panic!("{names} is {v:?}")),
        }
    }

    fn text(&mut self, names: &str) -> String {
        match self.node(names).value {
            Value::Enum { name: Some(n), .. } => n,
            Value::Str(s) => s,
            v => panic!("{names} is {v:?}"),
        }
    }

    fn real(&mut self, names: &str) -> f64 {
        match self.node(names).value {
            Value::Float(v) => v,
            v => panic!("{names} is {v:?}"),
        }
    }

    /// Where a field is and how long, in bytes.
    fn place(&mut self, names: &str) -> (u64, u64) {
        let n = self.node(names);
        (n.offset_bits / 8, n.size_bits / 8)
    }

    /// The rows for the pages of a page table: name, address and length.
    fn pages(&mut self, area: &str) -> Vec<(String, u64, u64)> {
        let list = format!("{area}.pages");
        (0..self.node(&list).child_count)
            .map(|i| {
                let n = self.node(&format!("{list}.{i}"));
                (n.name.split_once("] ").map_or("", |(_, name)| name).to_string(), n.offset_bits / 8, n.size_bits / 8)
            })
            .collect()
    }

    /// Everything that does not read outside the memory's holes, and the
    /// message of every check that fails.
    fn failures(&mut self) -> Vec<String> {
        let holes: Vec<String> = match self.memory.split_last() {
            Some((_, stream)) => self.ev.joined_facts(&self.d, stream).unwrap().unwrap().holes.iter().map(|h| h.why.clone()).collect(),
            None => vec![],
        };
        let in_hole = |e: &EvalError| matches!(e, EvalError::Failed(why) if holes.iter().any(|h| why.contains(h.as_str())));
        let mut out = Vec::new();
        let mut todo = vec![vec![]];
        while let Some(at) = todo.pop() {
            let n = match self.ev.node(&self.d, &at) {
                Ok(n) => n,
                Err(e) if in_hole(&e) => continue,
                Err(e) => {
                    out.push(format!("{at:?} does not read: {e:?}"));
                    continue;
                }
            };
            match self.ev.valid_of(&self.d, &at) {
                Ok(Some(v)) if !v.ok => out.push(format!("{}: {v:?}", n.name)),
                Err(e) if !in_hole(&e) => out.push(format!("{at:?} cannot be checked: {e:?}")),
                _ => {}
            }
            if n.problem.is_some() && !matches!(self.ev.valid_of(&self.d, &at), Ok(Some(v)) if !v.ok) {
                out.push(format!("{} is marked: {:?}", n.name, n.problem));
            }
            todo.extend((0..n.child_count as usize).rev().map(|i| [at.as_slice(), &[i]].concat()));
        }
        out
    }
}

fn memory_file(memory: &[u8]) -> File {
    File { ev: Evaluator::new(formats::template("rfid-lto-memory").unwrap()), d: Document::new(MemSource(memory.to_vec())), memory: vec![] }
}

const NONE: [String; 0] = [];

/// Table D.26 of ECMA-319: name, address and length of each unprotected page.
const ECMA_PAGES: &[(&str, u64, u64)] = &[
    ("initialisation data", 256, 64),
    ("tape write pass", 320, 48),
    ("tape directory", 368, 1552),
    ("EOD information", 1920, 64),
    ("cartridge status and tape alert flags", 1984, 32),
    ("usage information 0", 2016, 64),
    ("usage information 1", 2080, 64),
    ("usage information 2", 2144, 64),
    ("usage information 3", 2208, 64),
    ("mechanism related data", 2272, 384),
    ("application specific data", 2656, 1056),
    ("suspended append writes", 3712, 128),
];

fn owned(pages: &[(&str, u64, u64)]) -> Vec<(String, u64, u64)> {
    pages.iter().map(|&(n, a, l)| (n.to_string(), a, l)).collect()
}

#[test]
fn a_proxmark_dump_of_an_lto_1_cartridge_reads_with_no_failures() {
    let mut f = Dump::of(&saved(LTO1)).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO-1 cartridge");
    assert_eq!(f.pages("protected"), owned(&[("cartridge manufacturer's information", 64, 64), ("media manufacturer's information", 128, 64)]));
    assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES));
    // The client reads no further than byte 3,232, so the last page is all
    // zeros. It keeps its place and its name, and is bytes.
    assert!(f.has("unprotected.pages.11.bytes"));
    assert_eq!(f.place("rest"), (3840, 8160 - 3840));
}

#[test]
fn the_chip_and_its_write_inhibit_bytes() {
    let mut f = memory_file(LTO1);
    assert_eq!(f.int("chip.serial_number"), 0x1234_5678);
    // 78 ^ 56 ^ 34 ^ 12.
    assert_eq!(f.int("chip.check_byte"), 0x08);
    assert_eq!(f.int("chip.size_kb"), 4);
    assert_eq!(f.int("chip.type"), 1);
    assert_eq!(f.int("write_inhibit.last_inhibited_block"), 7);
    assert_eq!(f.text("write_inhibit.block_1_protected"), "yes, cartridge initialised");

    let mut wrong = LTO1.to_vec();
    wrong[4] = 9;
    let failures = memory_file(&wrong).failures();
    assert!(failures.len() == 1 && failures[0].contains("XOR"), "{failures:?}");
}

#[test]
fn what_the_cartridge_is() {
    let mut f = memory_file(LTO1);
    let page = |name: &str| format!("protected.pages.0.{name}");
    assert_eq!(f.text(&page("manufacturer")), "EXAMPLE");
    assert_eq!(f.text(&page("cartridge_serial_number")), "EX00000042");
    assert_eq!(f.text(&page("cartridge_type")), "LTO-1");
    assert_eq!(f.text(&page("date_of_manufacture")), "20010615");
    // A type A cartridge: 2,436 quarters of a metre.
    assert_eq!(f.int(&page("tape_length")), 2436);
    assert_eq!(f.real(&page("tape_length_m")), 609.0);
    assert_eq!(f.int(&page("tape_thickness")), 9114);
    assert_eq!(f.int(&page("empty_reel_inertia")), 7270);
    assert_eq!(f.int(&page("hub_radius")), 22528);
    assert_eq!(f.int(&page("full_reel_radius")), 48128);
    assert_eq!(f.int(&page("maximum_tape_speed")), 5465);
    // All zeros, which is how the standard has no licence code.
    assert_eq!(f.text(&page("licence_code")), "");
    assert_eq!(f.place(&page("crc")), (124, 4));
    assert_eq!(f.text("protected.pages.1.servowriter_manufacturer").trim_end(), "EXAMPLE SERVO WRITER 7");
    assert_eq!(f.place("protected.pages.1.crc"), (188, 4));
}

#[test]
fn how_the_cartridge_was_used() {
    let mut f = memory_file(LTO1);
    assert_eq!(f.failures(), NONE);
    let page = |i: usize, name: &str| format!("unprotected.pages.{i}.{name}");
    assert_eq!(f.text(&page(0, "drive_manufacturer")), "DRIVECO");
    assert_eq!(f.text(&page(0, "format_type")), "LTO-1");
    assert_eq!(f.int(&page(0, "lp1_position")), 1000);
    assert_eq!(f.int(&page(0, "lp6_position")), 86554);
    assert_eq!(f.place(&page(0, "crc")), (316, 4));
    // 3 + 3 + 3 + 2 + 2 + 2 + 2 + 2.
    assert_eq!(f.int(&page(1, "tape_write_pass")), 19);

    assert_eq!(f.node(&page(2, "wrap_sections")).child_count, 96);
    assert_eq!(f.int(&page(2, "wrap_sections.1.data_set_id")), 7);
    assert_eq!(f.int(&page(2, "wrap_sections.1.record_count")), 20);
    assert_eq!(f.int(&page(2, "wrap_sections.1.file_mark_count")), 1);
    // The last one ends where the page does: 368 + 1,552.
    assert_eq!(f.place(&page(2, "wrap_sections.95.crc")), (1916, 4));

    assert_eq!(f.int(&page(3, "record_count")), 120);
    assert_eq!(f.int(&page(3, "file_mark_count")), 3);
    assert_eq!(f.int(&page(3, "data_set_number")), 8);
    assert_eq!(f.text(&page(3, "validity")), "position of EOD is valid");
    assert_eq!(f.int(&page(3, "first_cq_set")), 12);
    assert_eq!(f.int(&page(3, "position")), 43210);

    // TapeAlert flag 20: bit 7 of byte 0 is flag 1, so it is bit 4 of byte 2.
    let alerts = f.node(&page(4, "tape_alert_flags")).value;
    assert!(format!("{alerts:?}").contains("clean the drive now"), "{alerts:?}");
    assert_eq!(f.int(&page(4, "thread_count")), 5);
    assert_eq!(f.text(&page(4, "cartridge_status")), "unloaded normally");

    assert_eq!(f.text(&page(5, "drive_id")), "DR00000007");
    assert_eq!(f.int(&page(5, "thread_count")), 5);
    assert_eq!(f.int(&page(5, "data_sets_written")), 100_000);
    // 100,000 and 50,000 data sets of 403,884 bytes.
    assert!((f.real(&page(5, "gigabytes_written")) - 40.3884).abs() < 1e-9);
    assert!((f.real(&page(5, "gigabytes_read")) - 20.1942).abs() < 1e-9);
    for (name, value) in [("suspended_writes_at_append", 1), ("write_retries", 9), ("read_retries", 4), ("unrecovered_write_errors", 2), ("unrecovered_read_errors", 1), ("suspended_writes", 6), ("fatal_suspended_writes", 0)] {
        assert_eq!(f.int(&page(5, name)), value, "{name}");
    }
    assert_eq!(f.place(&page(5, "crc")), (2076, 4));

    assert_eq!(f.place(&page(9, "data")), (2284, 368));
    assert_eq!(f.place(&page(10, "data")), (2660, 1024));
    assert_eq!(f.int(&page(11, "suspended_appends.0.data_set_id")), 6);
    assert_eq!(f.int(&page(11, "suspended_appends.0.tape_write_pass")), 18);
    assert_eq!(f.place(&page(11, "suspended_appends.13")), (3824, 8));
    assert_eq!(f.place(&page(11, "crc")), (3836, 4));
}

#[test]
fn an_lto_2_cartridge_has_its_own_tape_directory() {
    let mut f = Dump::of(&saved(LTO2)).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO-2 cartridge");
    assert_eq!(f.text("protected.pages.0.cartridge_serial_number"), "EX00000042");
    assert_eq!(f.int("protected.pages.0.page_version"), 1);
    assert_eq!(f.place("unprotected.pages.2"), (368, 1808));
    assert_eq!(f.node("unprotected.pages.2.wraps").child_count, 64);
    assert_eq!(f.int("unprotected.pages.2.wraps.0.values.2"), 100);
    assert_eq!(f.place("unprotected.pages.2.wraps.63.crc"), (2172, 4));
    assert_eq!(f.int("unprotected.pages.4.thread_count"), 5);
    assert!((f.real("unprotected.pages.5.gigabytes_written") - 40.3884).abs() < 1e-9);
}

/// A 16 KB memory. The dump has the first 8,160 bytes of it, so it ends inside
/// one page and has none of the next, and neither is an error.
#[test]
fn a_16_kb_memory_is_cut_by_the_client() {
    let mut whole = memory_file(LTO6);
    assert_eq!(whole.failures(), NONE);
    assert_eq!(whole.text("tag"), "LTO-6 cartridge");
    assert_eq!(whole.text("protected.pages.0.cartridge_type"), "LTO-6 WORM");
    assert_eq!(whole.real("protected.pages.0.tape_length_m"), 846.0);
    assert_eq!(whole.int("unprotected.pages.1.thread_count"), 5);
    let page = |name: &str| format!("unprotected.pages.2.{name}");
    assert_eq!(whole.place(&page("")[..19]), (384, 96));
    assert_eq!(whole.text(&page("drive_id")), "DR0000000000006");
    assert_eq!(whole.int(&page("thread_count")), 5);
    assert_eq!(whole.int(&page("data_sets_written")), 100_000);
    assert_eq!(whole.int(&page("fatal_suspended_writes")), 0);
    assert_eq!(whole.int(&page("suspended_writes")), 6);
    // No source gives the size of an LTO-6 data set, so there are no bytes.
    assert!(!whole.has(&page("gigabytes_written")));
    assert_eq!(whole.place("unprotected.pages.9"), (8928, 64));
    assert_eq!(whole.place("rest"), (8992, 16384 - 8992));

    let mut f = Dump::of(&saved(LTO6)).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO-6 cartridge");
    assert_eq!(f.node("unprotected.pages").child_count, 9);
    assert_eq!(f.place("unprotected.pages.8"), (5920, 8160 - 5920));
    assert!(!f.has("rest"));
}

/// An 8 KB memory, LTO-4's and LTO-5's: the client saves all but its last
/// block.
#[test]
fn an_8_kb_memory() {
    let mut memory = LTO2.to_vec();
    memory.resize(8192, 0);
    memory[5] = 8;
    memory[64 + 22..64 + 24].copy_from_slice(&0x0010u16.to_be_bytes());
    let mut f = Dump::of(&saved(&memory)).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO-5 cartridge");
    assert_eq!(f.int("chip.size_kb"), 8);
    assert!(f.has("unprotected.pages.11.crc"));
    assert_eq!(f.place("rest"), (4096, 8160 - 4096));
}

#[test]
fn the_names_of_cartridges() {
    for (code, tag, kind) in [
        (0x0004, "LTO-3 cartridge", "LTO-3"),
        (0x2008, "LTO-4 cartridge", "LTO-4 WORM"),
        (0x0040, "LTO-7 cartridge", "LTO-7"),
        (0x0081, "LTO-9 cartridge", "LTO-9"),
        (0x8001, "LTO cleaning cartridge", "cleaning cartridge"),
    ] {
        let mut f = memory_file(&with_word(LTO1, 64 + 22, code));
        assert_eq!(f.text("tag"), tag);
        assert_eq!(f.text("protected.pages.0.cartridge_type"), kind);
    }
    // A type that no source names is not an error.
    let mut f = memory_file(&with_word(LTO1, 64 + 22, 3));
    assert_eq!(f.text("tag"), "LTO cartridge");
    assert_eq!(f.failures(), NONE);
    // LTO-3 has larger data sets: 100,000 of 1,616,940 bytes.
    let mut f = memory_file(&with_word(LTO1, 64 + 22, 4));
    assert!((f.real("unprotected.pages.5.gigabytes_written") - 161.694).abs() < 1e-9);
}

/// A missing block costs the fields that are in it, whichever block it is.
#[test]
fn any_one_block_can_be_missing() {
    let whole = owned(ECMA_PAGES);
    for block in 0..READ {
        let mut f = Dump::of(&saved(LTO1)).without(block).open();
        assert_eq!(f.failures(), NONE, "block {block}");
        if block == 1 {
            // Without the page table there is nothing to find the pages by.
            assert_eq!(f.text("tag"), "LTO cartridge");
            assert_eq!(f.node("blocks").child_count, 254);
            continue;
        }
        assert_eq!(f.text("tag"), if block == 2 { "LTO cartridge" } else { "LTO-1 cartridge" }, "block {block}");
        let places = |pages: Vec<(String, u64, u64)>| pages.into_iter().map(|(_, at, len)| (at, len)).collect::<Vec<_>>();
        let mut pages = places(whole.clone());
        if block == 7 {
            // The table's last 8 entries. The page they end with is one that
            // the client does not read, so nothing says it is there.
            pages.pop();
        }
        assert_eq!(places(f.pages("unprotected")), pages, "block {block}");
    }
}

/// One unread byte costs the field it is in, and no page moves.
#[test]
fn any_one_byte_can_be_unread() {
    for at in (0..READ * 32).filter(|at| *at < 72 || (192..256).contains(at) || at % 97 == 0) {
        let mut f = Dump::of(&saved(LTO1)).unread(at, 1).open();
        assert_eq!(f.failures(), NONE, "byte {at}");
        let pages = f.pages("unprotected");
        assert_eq!(pages.len(), ECMA_PAGES.len(), "byte {at}");
        for ((_, start, len), (name, s, l)) in pages.into_iter().zip(ECMA_PAGES) {
            assert_eq!((start, len), (*s, *l), "byte {at}, {name}");
        }
        if !(64 + 12..64 + 22).contains(&at) {
            assert_eq!(f.text("protected.pages.0.cartridge_serial_number"), "EX00000042", "byte {at}");
        }
    }
}

/// The entries of the unprotected page table start at byte 192, with the
/// address in the third and fourth byte of each.
#[test]
fn a_wrong_address_moves_no_page() {
    let last_entry = 192 + 4 * 14;
    for entry in 0..15 {
        for wrong in [0, 64, 192, 256, 1000, 3000, 0x0FFF, 0xFFFF] {
            let at = 192 + 4 * entry + 2;
            if LTO1[at..at + 2] == (wrong as u16).to_be_bytes() {
                continue;
            }
            let mut f = memory_file(&with_word(LTO1, at, wrong));
            let failures = f.failures();
            assert!(failures.iter().all(|e| e.contains("Start address is") || e.contains("Page length is more")), "{entry} {wrong}: {failures:?}");
            if wrong == 0 || wrong == 0xFFFF {
                assert!(failures.iter().any(|e| e.contains("Start address is")), "{entry} {wrong}");
            }
            assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES), "entry {entry} at {wrong}");
            if at != last_entry + 2 {
                assert_eq!(f.place("rest"), (3840, 256));
            }
        }
    }
}

/// The protected page table's last entry can point anywhere: at itself, at
/// the pages above it, past the end. The unprotected table is found where the
/// protected pages end.
#[test]
fn a_wrong_address_for_the_unprotected_table() {
    for wrong in [0, 36, 64, 128, 3000, 0xFFFF] {
        let mut f = memory_file(&with_word(LTO1, 36 + 4 * 5 + 2, wrong));
        let failures = f.failures();
        assert!(failures.iter().all(|e| e.contains("Start address is")), "{failures:?}");
        assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES), "{wrong}");
    }
}

/// Two entries for one page: no page is read twice.
#[test]
fn two_entries_with_the_same_address() {
    let memory = with_word(&with_word(LTO1, 192 + 4 * 6, 0x0108), 192 + 4 * 6 + 2, 2016);
    let mut f = memory_file(&memory);
    let pages = f.pages("unprotected");
    assert_eq!(pages, owned(ECMA_PAGES));
    let failures = f.failures();
    assert!(failures.iter().any(|e| e.contains("different page id")), "{failures:?}");
}

/// A page table whose last entry is damaged ends 4 bytes, the length of its
/// CRC, before its first page.
#[test]
fn a_page_table_with_no_end() {
    let mut f = memory_file(&with_word(LTO1, 192 + 4 * 14, 0x0FFE));
    assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES));
    assert_eq!(f.node("unprotected.entries").child_count, 15);
    assert_eq!(f.place("unprotected.crc"), (252, 4));
}

#[test]
fn a_memory_with_no_page_table_is_blocks() {
    let mut f = Dump::of(&vec![0; SAVED * 32]).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO cartridge");
    assert_eq!(f.node("blocks").child_count, 254);
    assert!(f.node("blocks.0").name.ends_with("block 1"), "{}", f.node("blocks.0").name);
    assert!(!f.has("rest"));

    // Random bytes, and lengths that are no number of blocks.
    let noise: Vec<u8> = (0..5000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    for len in [0, 1, 31, 32, 33, 63, 64, 100, 4095, 5000] {
        let mut f = memory_file(&noise[..len]);
        let failures = f.failures();
        assert!(failures.iter().all(|e| e.contains("XOR")), "{len}: {failures:?}");
        assert_eq!(f.node("").size_bits as usize / 8, len);
    }
}

/// A memory cut at any length still reads.
#[test]
fn a_memory_that_ends_early() {
    for len in (0..300).chain((300..4096).step_by(61)) {
        assert_eq!(memory_file(&LTO1[..len]).failures(), NONE, "{len} bytes");
    }
}

#[test]
fn a_block_string_of_the_wrong_length_is_marked() {
    let mut dump = Dump::of(&saved(LTO1));
    dump.0.insert(4, "00".repeat(31));
    let mut f = dump.open();
    let failures = f.failures();
    assert!(failures.len() == 1 && failures[0].contains("A block should be 32 bytes (64 hex digits)"), "{failures:?}");
}

/// The memory alone and the memory in a dump are read by the same layout.
#[test]
fn the_memory_alone_reads_as_it_does_in_a_dump() {
    let mut alone = memory_file(LTO1);
    let mut f = Dump::of(LTO1).open();
    assert_eq!(alone.pages("protected"), f.pages("protected"));
    assert_eq!(alone.pages("unprotected"), f.pages("unprotected"));
    for name in ["chip.serial_number", "protected.pages.0.tape_length", "unprotected.pages.4.thread_count"] {
        assert_eq!(alone.int(name), f.int(name), "{name}");
    }
}

/// An `lto` dump has no `Card`, so nothing in it repeats bytes of the memory.
#[test]
fn nothing_in_the_dump_repeats_the_memory() {
    let mut f = Dump::of(&saved(LTO1)).open();
    for name in ["chip.serial_number", "protected.pages.0.cartridge_serial_number", "unprotected.pages.4.thread_count"] {
        let p = f.path(name);
        assert!(f.ev.copies(&f.d, &p).unwrap().is_empty(), "{name}");
    }
}
