//! Proxmark3 ST25TB and SRx dumps, read with the `proxmark-st25tb` template.
//!
//! One real sample, `hf-14b-D0021F673CB26556-dump.json` in the sample
//! collection under `rfid/`: a 128-block card, `14b v2`. Point
//! `QUBERO_SAMPLES` at the collection, or keep it beside the repository as
//! `qubero-samples`; with neither, the sample test says so and passes. The
//! other cases are dumps made by hand in each test, from the writer facts in
//! `docs/rfid-proxmark-json.md`: there are no samples of a 16-block card, of
//! the old `14b` raw form, or of a size that is not an SRx card's.

use std::path::PathBuf;

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

const SAMPLE: &str = "hf-14b-D0021F673CB26556-dump.json";
const MEMORY: usize = 1;

fn rfid_dir() -> Option<PathBuf> {
    let dir = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir());
    if dir.is_none() {
        eprintln!("{}", qubero_samples::missing_dir("rfid"));
    }
    dir
}

fn sniffed(bytes: &[u8], name: &str) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
    formats::sniff_named(head, bytes.len() as u64, name)
}

/// `bytes` opened with the template they are recognised as, which has to be
/// `proxmark-st25tb`.
fn open_bytes(bytes: Vec<u8>, name: &str) -> (Evaluator, Document<MemSource>) {
    assert_eq!(sniffed(&bytes, name), Some("proxmark-st25tb"), "{name}");
    (Evaluator::new(formats::template("proxmark-st25tb").unwrap()), Document::new(MemSource(bytes)))
}

fn open_sample() -> Option<(Evaluator, Document<MemSource>)> {
    let bytes = std::fs::read(rfid_dir()?.join(SAMPLE)).unwrap();
    Some(open_bytes(bytes, SAMPLE))
}

/// A `14b v2` dump of the given blocks, keyed by their numbers.
fn made(blocks: &[(usize, &str)]) -> (Evaluator, Document<MemSource>) {
    let members: Vec<String> = blocks.iter().map(|(n, hex)| format!("\"{n}\": \"{hex}\"")).collect();
    let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"14b v2\", \"blocks\": {{{}}}}}", members.join(", "));
    open_bytes(json.into_bytes(), "made.json")
}

/// A `14b v2` dump of `count` blocks numbered from 0, block `n` holding `n`
/// as a little-endian word, then the system block when `system` is given.
fn made_card(count: usize, system: Option<&str>) -> (Evaluator, Document<MemSource>) {
    let words: Vec<String> = (0..count).map(|n| format!("{:02X}000000", n)).collect();
    let mut blocks: Vec<(usize, &str)> = words.iter().enumerate().map(|(n, w)| (n, w.as_str())).collect();
    if let Some(s) = system {
        blocks.push((count, s));
    }
    made(&blocks)
}

/// The node a path of names reaches, from the memory's layout. A number
/// steps to that element of a list.
fn named(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Vec<usize> {
    let mut p = vec![MEMORY, 0];
    for name in names {
        if let Ok(i) = name.parse::<usize>() {
            p.push(i);
            continue;
        }
        p = ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}"));
    }
    p
}

/// Whether the field `name` of the memory's layout is there.
fn present(ev: &mut Evaluator, d: &Document<MemSource>, name: &str) -> bool {
    match ev.child_named(d, &[MEMORY, 0], name).unwrap() {
        Some(p) => !ev.node(d, &p).map(|n| n.absent).unwrap_or(false),
        None => false,
    }
}

/// Where a field is, in bytes from the start of the memory, and how long.
fn at(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> (u64, u64) {
    let p = named(ev, d, names);
    let n = ev.node(d, &p).unwrap();
    (n.offset_bits / 8, n.size_bits / 8)
}

fn value(ev: &mut Evaluator, d: &Document<MemSource>, names: &[&str]) -> Value {
    let p = named(ev, d, names);
    ev.node(d, &p).unwrap().value
}

fn count(ev: &mut Evaluator, d: &Document<MemSource>, name: &str) -> u64 {
    let p = named(ev, d, &[name]);
    ev.node(d, &p).unwrap().child_count
}

fn tag(ev: &mut Evaluator, d: &Document<MemSource>) -> Option<String> {
    if !present(ev, d, "tag") {
        return None;
    }
    match value(ev, d, &["tag"]) {
        Value::Enum { name, .. } => name,
        other => panic!("tag is {other:?}"),
    }
}

/// Every node under `path`, read, with each constraint asked. A node that
/// does not read is a failure unless it lies in a hole, whose reason is in
/// `holes`.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize], holes: &[String], failures: &mut Vec<String>) {
    let in_hole = |e: &EvalError| matches!(e, EvalError::Failed(why) if holes.iter().any(|h| why.contains(h.as_str())));
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(e) if in_hole(&e) => return,
        Err(e) => return failures.push(format!("{path:?} does not read: {e:?}")),
    };
    match ev.valid_of(d, path) {
        Ok(Some(v)) if !v.ok => failures.push(format!("{path:?} ({}) does not hold: {v:?}", n.name)),
        Err(e) if in_hole(&e) => {}
        Err(e) => failures.push(format!("{path:?} ({}) cannot be checked: {e:?}", n.name)),
        _ => {}
    }
    for i in 0..n.child_count as usize {
        let mut child = path.to_vec();
        child.push(i);
        read_all(ev, d, &child, holes, failures);
    }
}

fn reads_cleanly(ev: &mut Evaluator, d: &Document<MemSource>, what: &str) -> Vec<String> {
    let holes: Vec<String> = match ev.joined_facts(d, &[MEMORY]).unwrap() {
        Some(f) => f.holes.iter().map(|h| h.why.clone()).collect(),
        None => Vec::new(),
    };
    let mut failures = Vec::new();
    read_all(ev, d, &[], &holes, &mut failures);
    assert!(failures.is_empty(), "{what}:\n{}", failures.join("\n"));
    // Nothing is marked as a wrong value: a dump of another size is not a
    // damaged one.
    if holes.is_empty() {
        assert_eq!(ev.node(d, &[]).unwrap().problems_within, (0, 0), "{what}");
    }
    holes
}

/// The sample: 129 entries, blocks 0 to 127 and the system block under
/// "128", joined into 516 bytes with no holes. The system block is the last
/// 4 bytes, straight after block 127.
#[test]
fn the_sample_is_a_128_block_card_with_its_system_block_last() {
    let Some((mut ev, d)) = open_sample() else { return };
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().expect("a joined stream");
    assert_eq!(facts.slot, Some(4));
    assert!(facts.holes.is_empty() && facts.notes.is_empty(), "{facts:?}");
    reads_cleanly(&mut ev, &d, SAMPLE);
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 516);
    assert_eq!(tag(&mut ev, &d).as_deref(), Some("SRIX4K or ST25TB04K"));
    assert_eq!(count(&mut ev, &d, "resettable_otp"), 5);
    assert_eq!(count(&mut ev, &d, "lockable_eeprom"), 9);
    assert_eq!(count(&mut ev, &d, "eeprom"), 112);
    assert!(!present(&mut ev, &d, "rest"));
    assert_eq!(at(&mut ev, &d, &["counter_5"]), (20, 4));
    assert_eq!(at(&mut ev, &d, &["lockable_eeprom", "0"]), (28, 4));
    assert_eq!(at(&mut ev, &d, &["eeprom", "0"]), (64, 4));
    assert_eq!(at(&mut ev, &d, &["eeprom", "111"]), (508, 4));
    assert_eq!(at(&mut ev, &d, &["system"]), (512, 4));
}

/// The bytes of the sample checked against the data sheet: a block is a
/// little-endian word, so block 5's "FEFFFFFF" is 0xFFFFFFFE, the counter's
/// value on a new card, and block 6's is 0xFFFFFFFF. The system block's
/// "FFFFFFFE" puts 0xFE in OTP_Lock_Reg, byte 3: bit 24 is clear, so blocks 7 and 8
/// are locked, and they are the two blocks of 7 to 15 that hold data.
#[test]
fn the_sample_counters_and_lock_bits_read_as_the_data_sheet_says() {
    let Some((mut ev, d)) = open_sample() else { return };
    assert_eq!(value(&mut ev, &d, &["counter_5"]).as_int(), Some(0xFFFF_FFFE));
    assert_eq!(value(&mut ev, &d, &["counter_6"]).as_int(), Some(0xFFFF_FFFF));
    for i in ["0", "4"] {
        assert_eq!(value(&mut ev, &d, &["resettable_otp", i]), Value::Enum { raw: 0xFFFF_FFFF, name: Some("0xffffffff".into()), hex: true });
    }
    let lock = |ev: &mut Evaluator, bit: &str| match value(ev, &d, &["system", "otp_lock_reg", bit]) {
        Value::Enum { name: Some(n), .. } => n,
        other => panic!("{bit} is {other:?}"),
    };
    assert_eq!(lock(&mut ev, "blocks_7_and_8"), "locked");
    for bit in ["block_9", "block_12", "block_15"] {
        assert_eq!(lock(&mut ev, bit), "writable");
    }
    assert_eq!(at(&mut ev, &d, &["system", "otp_lock_reg"]), (515, 1));
    match value(&mut ev, &d, &["lockable_eeprom", "0"]) {
        Value::Bytes { preview, .. } => assert_eq!(&preview[..4], &[0x64, 0x95, 0x43, 0x19]),
        other => panic!("block 7 is {other:?}"),
    }
}

/// A 16-block card: the system block under "16" is the last 4 bytes, at
/// 64, and there is no user area after block 15. Blocks 0 to 4 are named
/// by number, since they are resettable OTP on some 16-block cards and
/// EEPROM on others.
#[test]
fn a_16_block_card_has_its_system_block_after_block_15() {
    let (mut ev, d) = made_card(16, Some("0000FE80"));
    reads_cleanly(&mut ev, &d, "16 blocks");
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 68);
    assert_eq!(tag(&mut ev, &d).as_deref(), Some("SRI512, SRT512 or ST25TB512"));
    assert_eq!(count(&mut ev, &d, "blocks_0_to_4"), 5);
    assert!(!present(&mut ev, &d, "resettable_otp"));
    assert_eq!(count(&mut ev, &d, "lockable_eeprom"), 9);
    assert!(!present(&mut ev, &d, "eeprom"));
    assert_eq!(at(&mut ev, &d, &["system"]), (64, 4));
    assert_eq!(value(&mut ev, &d, &["counter_6"]).as_int(), Some(6));
}

/// The 16-block cards' OTP lock register is 16 bits, bit 16 + n locking
/// block n, as in the ST25TB512-AC and -AT data sheets. 0xFE in byte 2
/// clears bit 16 only, and 0x80 in byte 3 leaves only bit 31 set: blocks 0
/// and 8 to 14 locked.
#[test]
fn a_16_block_card_locks_each_block_with_its_own_bit() {
    let (mut ev, d) = made_card(16, Some("0000FE80"));
    assert_eq!(at(&mut ev, &d, &["system", "otp_lock_reg"]), (66, 2));
    assert_eq!(count(&mut ev, &d, "system"), 2);
    let p = named(&mut ev, &d, &["system", "otp_lock_reg"]);
    assert_eq!(ev.node(&d, &p).unwrap().child_count, 16);
    for (bit, want) in [("block_0", 0), ("block_1", 1), ("block_7", 1), ("block_8", 0), ("block_14", 0), ("block_15", 1)] {
        assert_eq!(value(&mut ev, &d, &["system", "otp_lock_reg", bit]).as_int(), Some(want), "{bit}");
    }
}

/// The old `14b` form: the whole memory in one `raw` string, read the same
/// way. Whether that string held the system block is not known, so both
/// are read with the card's map: with it and without.
#[test]
fn an_old_raw_dump_reads_with_or_without_its_system_block() {
    for (bytes, system) in [(68usize, true), (64, false), (516, true), (512, false)] {
        let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"14b\", \"raw\": \"{}\"}}", "FF".repeat(bytes));
        let (mut ev, d) = open_bytes(json.into_bytes(), "old.json");
        reads_cleanly(&mut ev, &d, "raw");
        assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, bytes as u64);
        assert_eq!(present(&mut ev, &d, "system"), system, "{bytes} bytes");
        assert_eq!(count(&mut ev, &d, "lockable_eeprom"), 9);
        assert!(!present(&mut ev, &d, "rest"), "{bytes} bytes");
        assert_eq!(present(&mut ev, &d, "eeprom"), bytes > 68, "{bytes} bytes");
    }
}

/// A size that is no SRx card's, as a Xerox tag or an ISO 14443-4B card
/// writes: plain blocks with no SRx areas named, a part block is `rest`,
/// and there is no system block. In `14b v2` that includes a card's blocks
/// with no system block after them.
#[test]
fn another_size_is_plain_blocks() {
    for blocks in [1, 6, 12, 20, 40, 16, 64, 128] {
        let (mut ev, d) = made_card(blocks, None);
        reads_cleanly(&mut ev, &d, &format!("{blocks} blocks"));
        assert_eq!(tag(&mut ev, &d), None, "{blocks} blocks");
        assert_eq!(count(&mut ev, &d, "blocks"), blocks as u64);
        for area in ["system", "resettable_otp", "blocks_0_to_4", "counter_5", "counter_6", "lockable_eeprom", "eeprom", "rest"] {
            assert!(!present(&mut ev, &d, area), "{area} in {blocks} blocks");
        }
    }
    // A last block of 2 bytes: rest.
    let (mut ev, d) = made(&[(0, "00000000"), (1, "1122")]);
    reads_cleanly(&mut ev, &d, "a short block");
    assert_eq!(at(&mut ev, &d, &["rest"]), (4, 2));
}

/// A 64-block card, an ST25TB02K, whose data sheet gives it the SRIX4K
/// map with blocks 16 to 63 as EEPROM: the system block under "64", at 256.
/// No dump of one has been seen.
#[test]
fn a_64_block_card_has_its_system_block_after_block_63() {
    let (mut ev, d) = made_card(64, Some("FFFFFFFF"));
    reads_cleanly(&mut ev, &d, "64 blocks");
    assert_eq!(tag(&mut ev, &d).as_deref(), Some("ST25TB02K"));
    assert_eq!(count(&mut ev, &d, "eeprom"), 48);
    assert_eq!(at(&mut ev, &d, &["system"]), (256, 4));
}

/// A dump with no blocks has an empty memory.
#[test]
fn a_dump_with_no_blocks_reads() {
    let (mut ev, d) = made(&[]);
    reads_cleanly(&mut ev, &d, "no blocks");
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits, 0);
    assert_eq!(count(&mut ev, &d, "blocks"), 0);
}

/// A block missing from the file is a hole, and the blocks after it stay
/// at their numbers' places, the system block included.
#[test]
fn a_missing_block_is_a_hole() {
    let words: Vec<String> = (0..129).map(|n| format!("{:02X}000000", n % 256)).collect();
    let blocks: Vec<(usize, &str)> = words.iter().enumerate().filter(|(n, _)| *n != 20).map(|(n, w)| (n, w.as_str())).collect();
    let (mut ev, d) = made(&blocks);
    let holes = reads_cleanly(&mut ev, &d, "block 20 missing");
    assert_eq!(holes.len(), 1);
    let facts = ev.joined_facts(&d, &[MEMORY]).unwrap().unwrap();
    assert_eq!(facts.holes.iter().map(|h| (h.at, h.len)).collect::<Vec<_>>(), [(80, 4)]);
    assert_eq!(at(&mut ev, &d, &["eeprom", "5"]), (84, 4));
    assert_eq!(at(&mut ev, &d, &["system"]), (512, 4));
}

/// A block number far past the last block makes a memory of many
/// megabytes. The blocks stop at 127, and the rest is one run of bytes.
#[test]
fn a_stray_block_number_stops_at_block_127() {
    let (mut ev, d) = made(&[(0, "00000000"), (10_000_000, "00000000")]);
    assert_eq!(ev.node(&d, &[MEMORY, 0]).unwrap().size_bits / 8, 40_000_004);
    assert_eq!(count(&mut ev, &d, "blocks"), 128);
    assert!(!present(&mut ev, &d, "system"));
    // The rest starts in a hole, so its own value does not read: its place
    // is asked of the blocks before it.
    assert!(ev.child_named(&d, &[MEMORY, 0], "rest").unwrap().is_some());
    let (blocks, len) = at(&mut ev, &d, &["blocks"]);
    assert_eq!(blocks + len, 512);
}

/// The memory template reads bare memory: the sample's 516 bytes, and a
/// size that is no card's.
#[test]
fn the_memory_template_reads_bare_bytes() {
    let template = || formats::template("rfid-st25tb-memory").unwrap();
    let mut bytes = vec![0xFF; 516];
    bytes[515] = 0xFE;
    let mut ev = Evaluator::new(template());
    let d = Document::new(MemSource(bytes));
    let system = ev.child_named(&d, &[], "system").unwrap().unwrap();
    assert_eq!(ev.node(&d, &system).unwrap().offset_bits / 8, 512);
    let mut ev = Evaluator::new(template());
    let d = Document::new(MemSource(vec![0; 10]));
    let rest = ev.child_named(&d, &[], "rest").unwrap().unwrap();
    assert_eq!(ev.node(&d, &rest).unwrap().size_bits / 8, 2);
}
