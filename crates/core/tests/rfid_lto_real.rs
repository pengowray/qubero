//! LTO cartridge memory, read with the `proxmark-lto` and `rfid-lto-memory`
//! templates.
//!
//! No real dump was at hand. The five memories in `fixtures/rfid/lto` are
//! made by the script beside them, with made-up serial numbers, names and
//! counts, and real CRCs. `lto1.bin` has the page addresses of the example in
//! ECMA-319, tables D.24 to D.26. Expected values are worked out by hand from
//! the standard.

use std::collections::BTreeMap;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;
use qubero_core::template::Template;

type Doc = Document<MemSource>;

const LTO1: &[u8] = include_bytes!("fixtures/rfid/lto/lto1.bin");
const LTO2: &[u8] = include_bytes!("fixtures/rfid/lto/lto2.bin");
const LTO4: &[u8] = include_bytes!("fixtures/rfid/lto/lto4.bin");
const LTO5: &[u8] = include_bytes!("fixtures/rfid/lto/lto5.bin");
const LTO6: &[u8] = include_bytes!("fixtures/rfid/lto/lto6.bin");

/// Blocks the Proxmark3 client always saves.
const SAVED: usize = 255;

/// Blocks the Proxmark3 client reads from a chip of this type.
fn blocks_read(chip_type: u8) -> usize {
    match chip_type {
        1 => 101,
        2 => 95,
        _ => 255,
    }
}

/// What the Proxmark3 client saves for a chip with these bytes: 255 blocks,
/// with zeros in those that it does not read from a chip of the type in byte 7.
fn saved(memory: &[u8]) -> Vec<u8> {
    let mut out = memory[..memory.len().min(blocks_read(memory[7]) * 32)].to_vec();
    out.resize(SAVED * 32, 0);
    out
}

thread_local! {
    // Building a template takes longer than reading a dump with it, and the
    // tests read hundreds of dumps.
    static DUMP: Template = formats::template("proxmark-lto").unwrap();
    static MEMORY: Template = formats::template("rfid-lto-memory").unwrap();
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
        File { ev: Evaluator::new(DUMP.with(Template::clone)), d: Document::new(MemSource(bytes)), memory: vec![1, 0] }
    }
}

/// `memory` with two bytes at `at` changed.
fn with_word(memory: &[u8], at: usize, word: u16) -> Vec<u8> {
    let mut out = memory.to_vec();
    out[at..at + 2].copy_from_slice(&word.to_be_bytes());
    out
}

/// `memory` with the CRC at `at` made right for the bytes from `from` up to it.
fn sealed(mut memory: Vec<u8>, from: usize, at: usize) -> Vec<u8> {
    let crc = qubero_core::checksum::reed_solomon_lto(&memory[from..at]);
    memory[at..at + 4].copy_from_slice(&crc.to_be_bytes());
    memory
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

    /// Why a field cannot be read.
    fn unread(&mut self, names: &str) -> String {
        let p = self.path(names);
        let n = self.ev.row(&self.d, &p).unwrap();
        n.unread.unwrap_or_else(|| panic!("{names} is {:?}", n.value)).why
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
                let p = self.path(&format!("{list}.{i}"));
                let n = self.ev.row(&self.d, &p).unwrap();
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
    File { ev: Evaluator::new(MEMORY.with(Template::clone)), d: Document::new(MemSource(memory.to_vec())), memory: vec![] }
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
    // The client reads no further than byte 3,232, so the last page is
    // missing, and so is the end of the one before it.
    assert_eq!(f.unread("unprotected.pages.11.bytes"), "missing from the file");
    assert_eq!(f.unread("unprotected.pages.10.crc"), "missing from the file");
    // The memory is as long as the chip, not as the 8,160 bytes of the dump.
    assert_eq!(f.place(""), (0, 4096));
    assert_eq!(f.unread("rest"), "missing from the file");
}

#[test]
fn the_chip_and_its_write_inhibit_bytes() {
    let mut f = memory_file(LTO1);
    assert_eq!(f.int("chip.serial_number"), 0x1234_5678);
    // 78 ^ 56 ^ 34 ^ 12.
    assert_eq!(f.int("chip.check_byte"), 0x08);
    assert_eq!(f.int("chip.size_kb"), 4);
    assert_eq!(f.text("chip.type"), "4 KB");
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
    assert_eq!(f.text("protected.pages.1.servowriter_manufacturer"), "EXAMPLE SERVO WRITER 7");
    assert_eq!(f.place("protected.pages.1.servowriter_manufacturer"), (132, 22));
    assert_eq!(f.place("protected.pages.1.padding"), (154, 26));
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
    assert!((f.real(&page(5, "gigabytes_written_at_most")) - 40.3884).abs() < 1e-9);
    assert!((f.real(&page(5, "gigabytes_read_at_most")) - 20.1942).abs() < 1e-9);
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
    assert!((f.real("unprotected.pages.5.gigabytes_written_at_most") - 40.3884).abs() < 1e-9);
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
    assert!(!whole.has(&page("gigabytes_written_at_most")));
    assert_eq!(whole.place("unprotected.pages.9"), (8928, 64));
    assert_eq!(whole.place("rest"), (8992, 16384 - 8992));

    let mut f = Dump::of(&saved(LTO6)).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.text("tag"), "LTO-6 cartridge");
    assert_eq!(f.node("unprotected.pages").child_count, 9);
    assert_eq!(f.place("unprotected.pages.8"), (5920, 8160 - 5920));
    assert!(!f.has("rest"));
}

/// A dump ends where the client stops reading: byte 3,040 of a type 2 chip,
/// 3,232 of a type 1 chip. Both are 32 bytes into a usage information page
/// here, just before its thread count, and no zero after them is a value.
#[test]
fn what_the_client_did_not_read_is_missing() {
    let mut type_1 = LTO5[..4096].to_vec();
    (type_1[5], type_1[7]) = (4, 1);
    for (memory, cut, unread) in [(LTO5.to_vec(), 3, 4), (type_1, 5, 6)] {
        let mut f = Dump::of(&saved(&memory)).open();
        assert_eq!(f.failures(), NONE);
        assert_eq!(f.text("tag"), "LTO-5 cartridge");
        assert_eq!(f.place("").1, memory.len() as u64);
        let names: Vec<_> = f.pages("unprotected").into_iter().skip(3).map(|(name, ..)| name).collect();
        assert_eq!(names, ["usage information 0", "usage information 1", "usage information 2", "usage information 3"]);
        let page = |i: usize, name: &str| format!("unprotected.pages.{i}.{name}");
        assert_eq!(f.text(&page(cut, "drive_id")), "DR0000000000006");
        for name in ["thread_count", "data_sets_written", "data_sets_read", "write_retries", "unrecovered_read_errors"] {
            assert_eq!(f.unread(&page(cut, name)), "missing from the file", "{name}");
        }
        // A page with nothing read has its name from the page table.
        assert_eq!(f.unread(&page(unread, "bytes")), "missing from the file");
        // The memory on its own has no such limit.
        let mut whole = memory_file(&memory);
        assert_eq!(whole.failures(), NONE);
        assert_eq!(whole.int(&page(6, "thread_count")), 4);
        assert_eq!(whole.int(&page(6, "data_sets_written")), 80_000);
    }
    // A memory that really has zeros there reads as zeros.
    let mut zeros = LTO5.to_vec();
    zeros[3040..].fill(0);
    assert_eq!(memory_file(&zeros).int("unprotected.pages.3.data_sets_written"), 0);
}

/// Blocks past the client's limit that have more than zeros in them were read
/// by something, so they are shown.
#[test]
fn blocks_past_the_limit_with_data_are_shown() {
    let mut f = Dump::of(&LTO5[..SAVED * 32]).open();
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.int("unprotected.pages.6.thread_count"), 4);
}

/// Drives set flag 50 on cartridges that are not faulty, so it has a name and
/// no error mark.
#[test]
fn tape_alert_flag_50_has_a_name() {
    let mut memory = LTO1.to_vec();
    memory[1988..1996].copy_from_slice(&(1u64 << (64 - 50)).to_be_bytes());
    let mut f = memory_file(&sealed(memory, 1984, 2012));
    assert_eq!(f.failures(), NONE);
    let alerts = f.node("unprotected.pages.4.tape_alert_flags").value;
    assert!(format!("{alerts:?}").contains("lost media statistics"), "{alerts:?}");
}

/// Blocks 95 to 100 of a type 1 chip were read, so their zeros are zeros.
#[test]
fn zeros_that_the_client_read_are_zeros() {
    let mut memory = LTO1.to_vec();
    memory[3040..3232].fill(0);
    let mut f = Dump::of(&saved(&memory)).open();
    assert_eq!(f.failures(), NONE);
    let holes = f.ev.joined_facts(&f.d, &[1]).unwrap().unwrap().holes;
    assert_eq!(holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(3232, 4096 - 3232)]);
}

/// With block 0 missing, or its chip type unread, nothing says where the
/// client stopped, and the lowest limit is used.
#[test]
fn an_unknown_chip_type_has_the_lowest_limit() {
    for dump in [Dump::of(&saved(LTO5)).without(0), Dump::of(&saved(LTO5)).unread(7, 1)] {
        let mut f = dump.open();
        assert_eq!(f.failures(), NONE);
        assert_eq!(f.text("unprotected.pages.3.drive_id"), "DR0000000000006");
        assert_eq!(f.unread("unprotected.pages.3.thread_count"), "missing from the file");
    }
}

/// The shape of the page tables on a real LTO-4 cartridge that was never
/// loaded. The pad entry of the second one is for 0 bytes.
#[test]
fn a_pad_entry_for_no_bytes_has_no_page() {
    for mut f in [memory_file(LTO4), Dump::of(&saved(LTO4)).open()] {
        assert_eq!(f.failures(), NONE);
        assert_eq!(f.text("tag"), "LTO-4 cartridge");
        assert_eq!(f.text("chip.type"), "8 KB");
        assert_eq!(f.pages("protected"), owned(&[("cartridge manufacturer's information", 64, 64), ("pad", 128, 64), ("pad", 192, 64)]));
        assert_eq!(f.node("unprotected.entries").child_count, 23);
        assert_eq!(f.place("unprotected.crc"), (348, 4));
        assert_eq!((f.int("unprotected.empty_pads.first_entry"), f.int("unprotected.empty_pads.count")), (0, 1));
        assert!(!f.has("protected.empty_pads"));
        assert_eq!(f.node("unprotected.pages").child_count, 0);
        let p = f.path("rest");
        let rest = f.ev.row(&f.d, &p).unwrap();
        assert_eq!((rest.offset_bits / 8, rest.size_bits / 8), (352, 8192 - 352));
    }
    // A page after such an entry is still found.
    let mut memory = LTO1.to_vec();
    for entry in (1..13).rev() {
        memory.copy_within(192 + 4 * entry..196 + 4 * entry, 196 + 4 * entry);
    }
    memory[196..200].copy_from_slice(&[0x0F, 0xFC, 0x01, 0x40]);
    let mut f = memory_file(&sealed(memory, 192, 252));
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES));
    assert_eq!((f.int("unprotected.empty_pads.first_entry"), f.int("unprotected.empty_pads.count")), (1, 1));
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
    let mut f = memory_file(&sealed(with_word(LTO1, 64 + 22, 3), 64, 124));
    assert_eq!(f.text("tag"), "LTO cartridge");
    assert_eq!(f.failures(), NONE);
    // LTO-3 has larger data sets: 100,000 of 1,616,940 bytes.
    let mut f = memory_file(&with_word(LTO1, 64 + 22, 4));
    assert!((f.real("unprotected.pages.5.gigabytes_written_at_most") - 161.694).abs() < 1e-9);
}

/// A missing block costs the fields that are in it, whichever block it is.
#[test]
fn any_one_block_can_be_missing() {
    let whole = owned(ECMA_PAGES);
    for block in 0..blocks_read(1) {
        let mut f = Dump::of(&saved(LTO1)).without(block).open();
        assert_eq!(f.failures(), NONE, "block {block}");
        if block == 1 {
            // Without the page table there is nothing to find the pages by.
            assert_eq!(f.text("tag"), "LTO cartridge");
            assert_eq!(f.node("blocks").child_count, 127);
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
    for at in (0..blocks_read(1) * 32).filter(|at| *at < 72 || (192..256).contains(at) || at % 97 == 0) {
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
            // With the table's CRC made right, so that a mark on a page's CRC
            // would be a wrong one.
            let mut f = memory_file(&sealed(with_word(LTO1, at, wrong), 192, 252));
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
        let mut f = memory_file(&sealed(with_word(LTO1, 36 + 4 * 5 + 2, wrong), 36, 60));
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

/// The same where the first entry is for a page with no header to compare it
/// with. Each end entry is unread, the way a dump has it.
#[test]
fn a_page_table_with_no_end_and_no_first_page() {
    // Pad, then defect, then empty in the first entry.
    for id in [0x0FFC, 0x0FFD, 0x0FFE] {
        let mut f = Dump::of(&saved(&with_word(LTO4, 256, id))).unread(256 + 4 * 22, 1).open();
        assert_eq!(f.failures(), NONE, "{id:X}");
        assert_eq!(f.node("unprotected.entries").child_count, 23, "{id:X}");
        assert_eq!(f.place("unprotected.crc"), (348, 4), "{id:X}");
        assert_eq!(f.node("unprotected.pages").child_count, 0, "{id:X}");
    }
    // A pad page of 64 bytes first, then the pages of `LTO1` 64 bytes on.
    for id in [0x0FFC, 0x0FFD] {
        let memory = with_word(&with_word(LTO1, 192, id), 192 + 4 * 14, 0);
        let mut f = memory_file(&memory);
        assert_eq!(f.node("unprotected.entries").child_count, 15, "{id:X}");
        assert_eq!(f.place("unprotected.crc"), (252, 4), "{id:X}");
        assert_eq!(f.place("unprotected.pages.0"), (256, 64), "{id:X}");
        assert_eq!(f.node("unprotected.pages").child_count, 12, "{id:X}");
    }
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

impl File {
    /// Every CRC under the memory that has a check: where it is, the bytes it
    /// covers, and the result.
    fn crcs(&mut self) -> Vec<(u64, (u64, u64), Result<bool, String>)> {
        let mut out = Vec::new();
        let mut todo = vec![self.memory.clone()];
        while let Some(at) = todo.pop() {
            let Ok(n) = self.ev.row(&self.d, &at) else { continue };
            if n.absent {
                continue;
            }
            if let Some(info) = self.ev.check_of(&self.d, &at).unwrap_or_else(|e| panic!("{} at {}: {e:?}", n.name, n.offset_bits / 8)) {
                assert_eq!((info.algorithm, info.space), ("reed-solomon", n.space));
                let result = match self.ev.run_check(&self.d, &at) {
                    Ok(v) => Ok(v.expect("a verdict").ok),
                    Err(EvalError::Failed(why)) => Err(why),
                    Err(e) => panic!("{e:?}"),
                };
                // The mark that is there before anybody asks for the result.
                assert_eq!(n.problem.is_some(), result == Ok(false), "{:?} {result:?}", n.problem);
                out.push((n.offset_bits / 8, info.over.unwrap(), result));
            }
            todo.extend((0..n.child_count as usize).rev().map(|i| [at.as_slice(), &[i]].concat()));
        }
        out
    }
}

const COVERED_MISSING: &str = "Can't check this: some of the bytes the checksum covers can't be read (missing from the file).";

/// Every page CRC and page table CRC of the made-up memories is checked and
/// right, in a memory and in a dump.
#[test]
fn the_crcs_are_checked() {
    let mut whole: Vec<(u64, u64)> = vec![(60, 36), (124, 64), (188, 128), (252, 192), (316, 256)];
    whole.extend((0..96).map(|i| (368 + 16 + 16 * i + 12, 368 + 16 + 16 * i)));
    whole.extend([(1980, 1920), (2012, 1984), (2076, 2016), (2140, 2080), (2204, 2144), (2268, 2208), (2652, 2272), (3708, 2656), (3836, 3712)]);
    let mut f = memory_file(LTO1);
    let crcs = f.crcs();
    assert!(crcs.iter().all(|(.., result)| *result == Ok(true)), "{crcs:?}");
    assert_eq!(crcs.iter().map(|&(at, (from, len), _)| { assert_eq!(from + len, at); (at, from) }).collect::<Vec<_>>(), whole);

    // The client reads 3,232 bytes of this memory.
    let mut f = Dump::of(&saved(LTO1)).open();
    for (at, _, result) in f.crcs() {
        assert_eq!(result, if at < 3232 { Ok(true) } else { Err(COVERED_MISSING.to_string()) }, "{at}");
    }

    // LTO-2: 2 page tables, 12 pages, and the directory's header and 64 wraps.
    for (memory, count) in [(LTO2, 79), (LTO4, 3), (LTO5, 5), (LTO6, 6)] {
        let crcs = memory_file(memory).crcs();
        assert!(crcs.iter().all(|(.., result)| *result == Ok(true)), "{crcs:?}");
        assert_eq!(crcs.len(), count);
        for (at, _, result) in Dump::of(&saved(memory)).open().crcs() {
            let read = at < blocks_read(memory[7]) as u64 * 32;
            assert_eq!(result, if read { Ok(true) } else { Err(COVERED_MISSING.to_string()) }, "{at}");
        }
    }
}

/// A byte changed anywhere that a CRC covers, or in the CRC, is marked.
#[test]
fn a_changed_byte_is_marked() {
    // Two bytes of each block, and all of the protected page table.
    for at in (36..3840).filter(|at| *at < 64 || at % 16 == at / 32 % 16) {
        // The tape write pass has no CRC, and nor do bytes 4 to 15 of the
        // tape directory.
        if (320..368).contains(&at) || (372..384).contains(&at) {
            continue;
        }
        let mut memory = LTO1.to_vec();
        memory[at] ^= 0x10;
        assert_ne!(memory_file(&memory).failures(), NONE, "byte {at}");
        if at < 2272 && at % 3 == 0 {
            assert_ne!(Dump::of(&saved(&memory)).open().failures(), NONE, "byte {at} in a dump");
        }
    }
    let mut memory = LTO1.to_vec();
    memory[1928] ^= 1;
    for mut f in [memory_file(&memory), Dump::of(&saved(&memory)).open()] {
        let wrong: Vec<_> = f.crcs().into_iter().filter(|c| c.2 == Ok(false)).map(|c| c.0).collect();
        assert_eq!(wrong, [1980]);
    }
}

/// The page version is in the first byte of a page. A page with another
/// version than the page table gives has a layout that may not be known.
#[test]
fn a_changed_page_version_is_marked() {
    let mut memory = LTO1.to_vec();
    memory[256] ^= 0x10;
    let failures = memory_file(&memory).failures();
    assert!(failures.len() == 1 && failures[0].contains("The page table has a different page version for this page"), "{failures:?}");
}

/// A CRC with a missing or unread byte has no mark, and says why it can't be
/// checked.
#[test]
fn a_crc_over_missing_bytes_is_not_checked() {
    // Block 60 is the first half of the EOD page, whose CRC is in block 61.
    for (dump, why) in [
        (Dump::of(&saved(LTO1)).without(60), COVERED_MISSING),
        (Dump::of(&saved(LTO1)).without(61), COVERED_MISSING),
        (Dump::of(&saved(LTO1)).unread(1925, 1), "Can't check this: some of the bytes the checksum covers can't be read (unknown: the file has \"-\" in place of hex digits)."),
        (Dump::of(&saved(LTO1)).unread(1981, 1), "Can't check this: the stored checksum can't be read (unknown: the file has \"-\" in place of hex digits)."),
    ] {
        let mut f = dump.open();
        assert_eq!(f.failures(), NONE);
        let eod = f.crcs().into_iter().find(|c| c.0 == 1980).unwrap();
        assert_eq!(eod.2, Err(why.to_string()));
    }
    // The same for every block: each CRC with a byte in it, or over a byte in
    // it, can't be checked, and the others are still right.
    for block in 2..101u64 {
        let mut f = Dump::of(&saved(LTO1)).without(block as usize).open();
        for (at, (from, len), result) in f.crcs() {
            let lost = |from: u64, to: u64| (from < block * 32 + 32 && to > block * 32) || to > 3232;
            if lost(at, at + 4) || lost(from, from + len) {
                assert!(matches!(&result, Err(why) if why.starts_with("Can't check this: ")), "block {block}, CRC at {at}: {result:?}");
            } else {
                assert_eq!(result, Ok(true), "block {block}, CRC at {at}");
            }
        }
    }
}

/// The client can save the memory on its own too, with zeros for what it did
/// not read and nothing to mark them. The page it stopped in has a CRC of 0,
/// which is no CRC.
#[test]
fn a_page_with_a_crc_of_zero_is_not_checked() {
    let mut type_1 = LTO5[..4096].to_vec();
    (type_1[5], type_1[7]) = (4, 1);
    for memory in [LTO1.to_vec(), LTO2.to_vec(), LTO5.to_vec(), type_1] {
        let mut f = memory_file(&saved(&memory));
        assert_eq!(f.failures(), NONE);
        assert!(f.crcs().iter().all(|c| c.2 == Ok(true)));
    }
    // A page that has nothing after its length.
    let mut memory = LTO1.to_vec();
    memory[2660..3712].fill(0);
    assert_eq!(memory_file(&memory).failures(), NONE);
}

/// In an unused LTO-4 memory the CRC of the unprotected page table does not
/// cover the pad entry that the table starts with. What it covers once the
/// table has pages is not known, so it is not checked there.
#[test]
fn the_crc_of_a_table_that_starts_with_an_empty_pad() {
    let table = |memory: &[u8], at: u64| memory_file(memory).crcs().into_iter().find(|c| c.0 == at);
    assert_eq!(table(LTO4, 348), Some((348, (260, 88), Ok(true))));
    let mut memory = LTO4.to_vec();
    memory[300] ^= 1;
    assert_eq!(table(&memory, 348), Some((348, (260, 88), Ok(false))));

    let mut memory = LTO1.to_vec();
    memory.copy_within(192..192 + 4 * 13, 196);
    memory[192..196].copy_from_slice(&[0x0F, 0xFC, 0x01, 0x00]);
    assert_eq!(table(&memory, 252), None);
    let mut f = memory_file(&memory);
    assert_eq!(f.failures(), NONE);
    assert_eq!(f.pages("unprotected"), owned(ECMA_PAGES));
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
