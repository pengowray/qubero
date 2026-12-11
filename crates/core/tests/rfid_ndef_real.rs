//! NDEF messages in every Proxmark3 dump that can hold one: the `ndef`
//! FileType, Ultralight and NTAG, ISO 15693, and MIFARE Classic, where the
//! MIFARE Application Directory (MAD) says which sectors hold the message.
//!
//! The dumps are made here, from the NDEF record layout, NXP AN10787 and
//! AN1305, except the two hotel cards with a MAD, which are in the sample
//! collection under `rfid/`. Point `QUBERO_SAMPLES` at it, or keep it beside
//! the repository as `qubero-samples`. With neither, the test of those two
//! says so and passes.

use qubero_core::document::Document;
use qubero_core::eval::{EvalError, Evaluator, NodeInfo, Tab, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

type Opened = (Evaluator, Document<MemSource>);

const MEMORY: &[usize] = &[1, 0];

/// What a node whose bytes are not in the file says when it is read.
const HOLE: &str = "missing from the file";

/// A JSON dump of this FileType, with `memory` cut into blocks of `size` bytes
/// and the blocks in `missing` left out.
fn dump(file_type: &str, card: &str, size: usize, memory: &[u8], missing: &[usize]) -> Opened {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
    let blocks: Vec<_> = memory.chunks(size).enumerate().filter(|(i, _)| !missing.contains(i)).map(|(i, b)| format!("\"{i}\": \"{}\"", hex(b))).collect();
    let json = format!("{{\"Created\": \"proxmark3\", \"FileType\": \"{file_type}\", \"Card\": {{{card}}}, \"blocks\": {{{}}}}}", blocks.join(", "));
    let bytes = json.into_bytes();
    let template = formats::sniff_named(&bytes[..bytes.len().min(formats::SNIFF_WINDOW)], bytes.len() as u64, "made.json").expect("a dump");
    (Evaluator::new(formats::template(template).unwrap()), Document::new(MemSource(bytes)))
}

/// `memory` read by a memory template, with no dump around it.
fn bare(template: &str, memory: &[u8]) -> Opened {
    (Evaluator::new(formats::template(template).unwrap()), Document::new(MemSource(memory.to_vec())))
}

/// One NDEF record. Its payload length is one byte, or four with `long`.
fn record(tnf: u8, ty: &str, payload: &[u8], first: bool, last: bool, long: bool) -> Vec<u8> {
    let mut r = vec![u8::from(first) << 7 | u8::from(last) << 6 | u8::from(!long) << 4 | tnf, ty.len() as u8];
    match long {
        true => r.extend((payload.len() as u32).to_be_bytes()),
        false => r.push(u8::try_from(payload.len()).unwrap()),
    }
    r.extend(ty.as_bytes());
    r.extend(payload);
    r
}

/// A message of these records: type name format, type, payload.
fn message(records: &[(u8, &str, &[u8])]) -> Vec<u8> {
    let n = records.len();
    records.iter().enumerate().flat_map(|(i, &(tnf, ty, p))| record(tnf, ty, p, i == 0, i + 1 == n, p.len() > 255)).collect()
}

const URI: (u8, &str, &[u8]) = (1, "U", b"\x04example.com/a/long/enough/path/to/cross/a/sector");
const TEXT: (u8, &str, &[u8]) = (1, "T", b"\x02enA title that is long enough to run on");

/// An NDEF Message TLV, with a 3-byte length when it needs one, then the
/// Terminator TLV.
fn tlv(message: &[u8]) -> Vec<u8> {
    let mut t = vec![0x03];
    match message.len() {
        n if n < 255 => t.push(n as u8),
        n => t.extend([0xFF, (n >> 8) as u8, n as u8]),
    }
    t.extend(message);
    t.push(0xFE);
    t
}

/// The node a path of names reaches from `from`. A number steps to that
/// element of a list.
fn reach(ev: &mut Evaluator, d: &Document<MemSource>, from: &[usize], path: &str) -> Vec<usize> {
    let mut p = from.to_vec();
    for name in path.split('.') {
        p = match name.parse::<usize>() {
            Ok(i) => [p, vec![i]].concat(),
            Err(_) => ev.child_named(d, &p, name).unwrap().unwrap_or_else(|| panic!("no {name} under {p:?}, for {path}")),
        };
    }
    p
}

fn node(ev: &mut Evaluator, d: &Document<MemSource>, from: &[usize], path: &str) -> NodeInfo {
    let p = reach(ev, d, from, path);
    ev.node(d, &p).unwrap_or_else(|e| panic!("{path}: {e:?}"))
}

/// Why a node does not read.
fn refusal(ev: &mut Evaluator, d: &Document<MemSource>, from: &[usize], path: &str) -> String {
    let p = reach(ev, d, from, path);
    match ev.node(d, &p) {
        Err(EvalError::Failed(why)) => why,
        other => panic!("{path}: {other:?}"),
    }
}

/// A text, or an enum's name, at a path.
fn text(ev: &mut Evaluator, d: &Document<MemSource>, from: &[usize], path: &str) -> String {
    match node(ev, d, from, path).value {
        Value::Str(s) | Value::Enum { name: Some(s), .. } => s,
        other => panic!("{path}: {other:?}"),
    }
}

/// Every node under `path` that is not in a hole, read: how many, with the
/// ones that fail and the ones that are marked.
fn read_all(ev: &mut Evaluator, d: &Document<MemSource>, path: &[usize]) -> usize {
    let n = match ev.node(d, path) {
        Ok(n) => n,
        Err(EvalError::Failed(why)) if why.contains(HOLE) => return 0,
        Err(e) => panic!("{path:?} does not read: {e:?}"),
    };
    assert!(n.problem.is_none(), "{path:?} ({}) is marked: {:?}", n.name, n.problem);
    1 + (0..n.child_count as usize).map(|i| read_all(ev, d, &[path, &[i]].concat())).sum::<usize>()
}

/// The URI record then the text record, as every family reads them.
fn has_both(ev: &mut Evaluator, d: &Document<MemSource>, message: &[usize]) {
    assert_eq!(node(ev, d, message, "0").child_count, 13);
    assert_eq!(text(ev, d, message, "0.payload.prefix"), "https://");
    assert_eq!(text(ev, d, message, "0.payload.uri"), "example.com/a/long/enough/path/to/cross/a/sector");
    assert_eq!(text(ev, d, message, "1.payload.language"), "en");
    assert_eq!(text(ev, d, message, "1.payload.text"), "A title that is long enough to run on");
}

// The `ndef` FileType.

/// A dump of a Type 4 tag holds the message with no TLV around it, and the
/// memory template reads the same bytes the same way.
#[test]
fn an_ndef_dump_is_a_message() {
    let memory = message(&[URI, TEXT]);
    assert_ne!(memory.len() % 16, 0, "the last block is short");
    for (opened, root) in [(dump("ndef", "", 16, &memory, &[]), MEMORY), (bare("rfid-ndef-memory", &memory), &[])] {
        let (mut ev, d) = opened;
        read_all(&mut ev, &d, &[]);
        let p = reach(&mut ev, &d, root, "message");
        assert_eq!(ev.node(&d, &p).unwrap().child_count, 2);
        has_both(&mut ev, &d, &p);
        assert!(node(&mut ev, &d, root, "tlvs").absent && node(&mut ev, &d, root, "rest").absent);
    }
}

/// A dump of a Classic or Ultralight tag holds its TLV blocks, which can
/// start with a Lock Control TLV or with NULL TLVs.
#[test]
fn an_ndef_dump_can_hold_tlv_blocks() {
    for before in [&[][..], &[0x01, 0x03, 0xA0, 0x0C, 0x34], &[0, 0, 0]] {
        let memory = [before, &tlv(&message(&[URI, TEXT]))].concat();
        let (mut ev, d) = dump("ndef", "", 16, &memory, &[]);
        read_all(&mut ev, &d, &[]);
        assert!(node(&mut ev, &d, MEMORY, "message").absent);
        let at = usize::from(!before.is_empty());
        let p = reach(&mut ev, &d, MEMORY, &format!("tlvs.{at}.value"));
        has_both(&mut ev, &d, &p);
        assert_eq!(text(&mut ev, &d, MEMORY, &format!("tlvs.{}.type", at + 1)), "Terminator");
    }
}

/// A missing block takes the records in it, and the records before it read.
/// So does a message cut short, and one with no bytes at all.
#[test]
fn a_damaged_ndef_dump_reads_what_it_has() {
    let memory = message(&[URI, TEXT]);
    let (mut ev, d) = dump("ndef", "", 16, &memory, &[4]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(text(&mut ev, &d, MEMORY, "message.0.payload.prefix"), "https://");
    let (mut ev, d) = dump("ndef", "", 16, &memory, &[0]);
    read_all(&mut ev, &d, &[]);
    assert!(refusal(&mut ev, &d, MEMORY, "message").contains(HOLE));

    for len in 0..memory.len() {
        let (mut ev, d) = dump("ndef", "", 16, &memory[..len], &[]);
        read_all(&mut ev, &d, &[]);
        let (mut ev, d) = bare("rfid-ndef-memory", &memory[..len]);
        read_all(&mut ev, &d, &[]);
    }
    // Bytes after the record marked as the last are kept apart.
    let (mut ev, d) = bare("rfid-ndef-memory", &[&memory[..], b"left over"].concat());
    assert_eq!(node(&mut ev, &d, &[], "rest").size_bits / 8, 9);
}

/// A long record says its payload length in 4 bytes. One far larger than the
/// message is cut to it.
#[test]
fn a_long_record_and_one_that_lies() {
    let uri = [&[4u8][..], "a".repeat(300).as_bytes()].concat();
    let (mut ev, d) = dump("ndef", "", 16, &message(&[(1, "U", &uri), TEXT]), &[]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, MEMORY, "message.0.payload.uri").size_bits / 8, 300);
    assert_eq!(text(&mut ev, &d, MEMORY, "message.1.payload.language"), "en");

    // The same message as a Classic or Ultralight tag holds it, with a 3-byte
    // TLV length.
    let (mut ev, d) = dump("ndef", "", 16, &tlv(&message(&[(1, "U", &uri), TEXT])), &[]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, MEMORY, "tlvs.0.value.0.payload.uri").size_bits / 8, 300);
    assert_eq!(text(&mut ev, &d, MEMORY, "tlvs.1.type"), "Terminator");

    let lies = [&[0xC1, 1, 0xFF, 0xFF, 0xFF, 0xFF, b'U', 4][..], b"short"].concat();
    let (mut ev, d) = dump("ndef", "", 16, &lies, &[]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(text(&mut ev, &d, MEMORY, "message.0.payload.uri"), "short");
}

/// A Smart Poster is a message of its own, with three record types that mean
/// something only there, and an Android application record is a package name.
#[test]
fn a_smart_poster_and_an_application_record() {
    let poster = message(&[URI, TEXT, (1, "act", &[1]), (1, "s", &[0, 1, 0, 0]), (1, "t", b"image/png"), (1, "Sp", &message(&[URI]))]);
    let memory = message(&[(1, "Sp", &poster), (4, "android.com:pkg", b"org.example.app"), (1, "act", &[1])]);
    let (mut ev, d) = dump("ndef", "", 16, &memory, &[]);
    read_all(&mut ev, &d, &[]);
    let p = reach(&mut ev, &d, MEMORY, "message.0.payload");
    assert_eq!(ev.node(&d, &p).unwrap().child_count, 6);
    has_both(&mut ev, &d, &p);
    assert_eq!(text(&mut ev, &d, &p, "2.payload.action"), "save for later");
    assert_eq!(node(&mut ev, &d, &p, "3.payload.size").value.as_int(), Some(0x10000));
    assert_eq!(text(&mut ev, &d, &p, "4.payload.media_type"), "image/png");
    // A poster in a poster, and an action outside one, are bytes.
    assert!(matches!(node(&mut ev, &d, &p, "5.payload").value, Value::Bytes { .. }));
    assert!(matches!(node(&mut ev, &d, MEMORY, "message.2.payload").value, Value::Bytes { .. }));
    assert_eq!(text(&mut ev, &d, MEMORY, "message.1.payload.package"), "org.example.app");

    // Payloads longer than their type: the bytes after the value are in `rest`.
    let long = message(&[(1, "Sp", &message(&[(1, "act", &[1, 7, 8]), (1, "s", &[0, 1, 0, 0, 9])]))]);
    let (mut ev, d) = dump("ndef", "", 16, &long, &[]);
    read_all(&mut ev, &d, &[]);
    let p = reach(&mut ev, &d, MEMORY, "message.0.payload");
    assert_eq!(text(&mut ev, &d, &p, "0.payload.action"), "save for later");
    assert_eq!(node(&mut ev, &d, &p, "0.payload.rest").size_bits / 8, 2);
    assert_eq!(node(&mut ev, &d, &p, "1.payload.size").value.as_int(), Some(0x10000));
    assert_eq!(node(&mut ev, &d, &p, "1.payload.rest").size_bits / 8, 1);

    // Payloads too short for their type.
    let empty = message(&[(1, "Sp", &message(&[(1, "act", &[]), (1, "s", &[1, 2]), (1, "t", &[])])), (1, "Sp", &[]), (4, "android.com:pkg", &[])]);
    let (mut ev, d) = dump("ndef", "", 16, &empty, &[]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, MEMORY, "message").child_count, 3);
    assert!(node(&mut ev, &d, MEMORY, "message.0.payload.0.payload.rest").absent);
    assert_eq!(node(&mut ev, &d, MEMORY, "message.0.payload.1.payload.rest").size_bits / 8, 2);
}

/// A length byte of 0xFF is followed by 2 bytes of length. With 1 byte left
/// after it, that byte is `cut_length`, and the TLVs before it read.
#[test]
fn a_tlv_whose_long_length_is_cut_short() {
    for before in [&[][..], &[0, 0], &tlv(&message(&[URI]))[..URI.2.len() + 6]] {
        let memory = [before, &[0x03, 0xFF, 0x01]].concat();
        for (opened, root) in [(dump("ndef", "", 16, &memory, &[]), MEMORY), (bare("rfid-ndef-memory", &memory), &[])] {
            let (mut ev, d) = opened;
            read_all(&mut ev, &d, &[]);
            let tlvs = reach(&mut ev, &d, root, "tlvs");
            let n = ev.node(&d, &tlvs).unwrap();
            assert_eq!((n.size_bits / 8, n.child_count), (memory.len() as u64, 1 + u64::from(!before.is_empty())), "{before:?}");
            let last = [&tlvs[..], &[n.child_count as usize - 1]].concat();
            assert_eq!(node(&mut ev, &d, &last, "cut_length").size_bits / 8, 1);
            assert!(node(&mut ev, &d, &last, "long_length").absent && node(&mut ev, &d, &last, "value").absent);
            assert!(node(&mut ev, &d, root, "rest").absent);
        }
    }
    // The last TLV of a Classic card's NDEF sectors, and of an ISO 15693 tag.
    let area = [&[0xFD, 43][..], &[7; 43], &[0x03, 0xFF, 0x01]].concat();
    let (mut ev, d) = bare("rfid-mfc-memory", &classic(16, &[1], &area));
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, &[], "ndef.0.tlvs.1.cut_length").size_bits / 8, 1);
    assert!(node(&mut ev, &d, &[], "ndef.0.after_terminator").absent);
}

/// A record's flags are machinery, and its type and payload are not.
#[test]
fn a_records_flags_are_machinery() {
    let (mut ev, d) = bare("rfid-ndef-memory", &message(&[URI]));
    for flag in ["mb", "me", "cf", "sr", "il"] {
        assert_eq!(node(&mut ev, &d, &[], &format!("message.0.{flag}")).machinery, Some(true), "{flag}");
    }
    assert_eq!(node(&mut ev, &d, &[], "message.0.type").machinery, Some(false));
    // The lengths and the type name format settle how the type and payload
    // are read, so a view can fold them behind those.
    for name in ["type_length", "payload_length", "tnf"] {
        assert!(node(&mut ev, &d, &[], &format!("message.0.{name}")).consumed_by.is_some(), "{name}");
    }
    let payload = node(&mut ev, &d, &[], "message.0.payload");
    assert!(payload.consumed_by.is_none() && payload.machinery.is_none());
}

// Ultralight and NTAG, and ISO 15693.

/// An NTAG216's memory with these TLV blocks from page 4 on.
fn ntag216(area: &[u8]) -> Vec<u8> {
    let mut m = vec![0x04, 0x11, 0x22, 0xBF, 0x33, 0x44, 0x55, 0x66, 0x44, 0x48, 0, 0, 0xE1, 0x10, 0x6D, 0];
    m.extend(area);
    m.resize(231 * 4, 0);
    m
}

/// A message of 255 bytes or more has a TLV length of 3 bytes, 0xFF first.
#[test]
fn an_ntag_reads_a_long_message() {
    let uri = [&[4u8][..], "a".repeat(400).as_bytes()].concat();
    let m = message(&[(1, "U", &uri), TEXT]);
    let (mut ev, d) = bare("rfid-mfu-memory", &ntag216(&tlv(&m)));
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, &[], "user_memory.tlvs.0.long_length").value.as_int(), Some(m.len() as i128));
    assert_eq!(node(&mut ev, &d, &[], "user_memory.tlvs.0.value.0.payload.uri").size_bits / 8, 400);
    assert_eq!(text(&mut ev, &d, &[], "user_memory.tlvs.0.value.1.payload.language"), "en");
    assert_eq!(text(&mut ev, &d, &[], "user_memory.tlvs.1.type"), "Terminator");
}

const CARD_15: &str = r#""uid": "88776655440104E0", "bytesperpage": "04", "pagescount": "4000""#;

/// An ISO 15693 tag of 512 bytes with a capability container and this data
/// area.
fn type_5(area: &[u8]) -> Vec<u8> {
    let mut m = vec![0xE1, 0x40, 0x3F, 0x01];
    m.extend(area);
    m.resize(512, 0);
    m
}

#[test]
fn an_iso_15693_tag_reads_its_message() {
    let short = tlv(&message(&[URI, TEXT]));
    let long = tlv(&message(&[URI, TEXT, (2, "text/plain", &[b'x'; 300])]));
    for area in [&short, &long] {
        let memory = type_5(area);
        for (opened, root) in [(dump("15693 v5", CARD_15, 4, &memory, &[]), MEMORY), (bare("rfid-iso15693-memory", &memory), &[][..])] {
            let (mut ev, d) = opened;
            read_all(&mut ev, &d, &[]);
            let p = reach(&mut ev, &d, root, "nfc.0.data_area.tlvs.0.value");
            has_both(&mut ev, &d, &p);
            assert_eq!(text(&mut ev, &d, root, "nfc.0.data_area.tlvs.1.type"), "Terminator");
            assert_eq!(node(&mut ev, &d, root, "nfc.0.data_area.after_terminator").size_bits / 8, 504 - area.len() as u64);
            assert_eq!(node(&mut ev, &d, root, "blocks").child_count, 128);
        }
    }
}

/// Type 5 tags have no Lock Control TLV, so a block of type 1 is marked and
/// its value stays bytes. A message longer than its area is cut to it.
#[test]
fn an_iso_15693_tag_with_odd_tlvs_still_reads() {
    let area = [&[0x01, 0x03, 0xA0, 0x0C, 0x34, 0xFD, 0x02, 9, 9][..], &tlv(&message(&[TEXT]))].concat();
    let (mut ev, d) = bare("rfid-iso15693-memory", &type_5(&area));
    let tlvs = reach(&mut ev, &d, &[], "nfc.0.data_area.tlvs");
    assert!(node(&mut ev, &d, &tlvs, "0.type").problem.is_some());
    assert!(matches!(node(&mut ev, &d, &tlvs, "0.value").value, Value::Bytes { .. }));
    assert_eq!(text(&mut ev, &d, &tlvs, "1.type"), "Proprietary");
    assert_eq!(text(&mut ev, &d, &tlvs, "2.value.0.payload.language"), "en");

    let mut lies = tlv(&message(&[URI]));
    lies.splice(1..2, [0xFF, 0xFF, 0xF0]);
    let (mut ev, d) = bare("rfid-iso15693-memory", &type_5(&lies));
    read_all(&mut ev, &d, &[]);
    assert_eq!(node(&mut ev, &d, &[], "nfc.0.data_area.tlvs.0.value").child_count, 1);
}

/// A block missing from the middle of the message: the first record reads,
/// and so do the blocks after it.
#[test]
fn a_missing_iso_15693_block_leaves_the_rest() {
    let (mut ev, d) = dump("15693 v5", CARD_15, 4, &type_5(&tlv(&message(&[URI, TEXT]))), &[20]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(text(&mut ev, &d, MEMORY, "nfc.0.data_area.tlvs.0.value.0.payload.prefix"), "https://");
    assert_eq!(node(&mut ev, &d, MEMORY, "blocks.21").offset_bits / 8, 84);
}

// MIFARE Classic.

/// CRC-8 of a MAD, for a directory as a card would hold it.
fn mad_crc(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0xC7, |crc, b| (0..8).fold(crc ^ b, |c, _| if c & 0x80 != 0 { c << 1 ^ 0x1D } else { c << 1 }))
}

fn sector_start(s: usize) -> usize {
    if s < 32 { s * 64 } else { 2048 + (s - 32) * 256 }
}

fn data_bytes(s: usize) -> usize {
    if s < 32 { 48 } else { 240 }
}

/// A Classic card of `sectors` sectors whose MAD gives the `ndef` sectors AID
/// 0xE103, with `area` written through their data blocks in order.
fn classic(sectors: usize, ndef: &[usize], area: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; sector_start(sectors)];
    m[..16].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x44, 0x08, 0x04, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let version = if sectors > 16 { 2 } else { 1 };
    for s in 0..sectors {
        let trailer = sector_start(s) + data_bytes(s);
        let gpb = if s == 0 { 0xC0 | version } else if s == 16 { 0 } else { 0x40 };
        m[trailer..trailer + 16].copy_from_slice(&[0xD3, 0xF7, 0xD3, 0xF7, 0xD3, 0xF7, 0x7F, 0x07, 0x88, gpb, 255, 255, 255, 255, 255, 255]);
    }
    for &s in ndef {
        let at = if s < 16 { 16 + s * 2 } else { 1024 + (s - 16) * 2 };
        m[at..at + 2].copy_from_slice(&[0x03, 0xE1]);
    }
    m[16] = mad_crc(&m[17..48]);
    if sectors > 16 {
        m[1024] = mad_crc(&m[1025..1072]);
    }
    let mut left = area;
    for &s in ndef {
        let n = left.len().min(data_bytes(s));
        m[sector_start(s)..sector_start(s) + n].copy_from_slice(&left[..n]);
        left = &left[n..];
    }
    assert!(left.is_empty(), "{} bytes too many for the sectors", left.len());
    m
}

const CLASSIC: &str = "\"UID\": \"11223344\"";

/// A message that starts in sector 1 and runs past its trailer into sector 2,
/// in a Classic dump, an FM11RF08S dump and the memory on its own.
#[test]
fn a_classic_message_crosses_a_trailer() {
    let area = tlv(&message(&[URI, TEXT]));
    assert!(area.len() > 48 && area.len() < 144);
    let memory = classic(16, &[1, 2, 3], &area);
    let nonces = dump("fm11rf08s_nonces_with_data", "", 16, &memory, &[]);
    for (opened, root) in [(dump("mfc v2", CLASSIC, 16, &memory, &[]), MEMORY), (nonces, MEMORY), (bare("rfid-mfc-memory", &memory), &[][..])] {
        let (mut ev, d) = opened;
        read_all(&mut ev, &d, &[]);
        assert_eq!(text(&mut ev, &d, root, "mad.0.sector_1"), "NFC Forum NDEF");
        assert_eq!(text(&mut ev, &d, root, "mad.0.sector_4"), "free");
        assert!(node(&mut ev, &d, root, "mad_sector_16").absent);
        assert_eq!(node(&mut ev, &d, root, "ndef.0").size_bits / 8, 3 * 48);
        let p = reach(&mut ev, &d, root, "ndef.0.tlvs.0.value");
        has_both(&mut ev, &d, &p);
        assert_eq!(node(&mut ev, &d, root, "ndef.0.after_terminator").size_bits / 8, 144 - area.len() as u64);
        // The sectors read as they do on any card.
        assert_eq!(node(&mut ev, &d, root, "sectors").child_count, 16);
        assert_eq!(node(&mut ev, &d, root, "sectors.2.trailer.key_a").offset_bits / 8, 0xB0);
    }
}

/// On a 4K card the message runs from sector 15 past the directory in
/// sector 16 to sector 17, and through a large sector's 15 data blocks.
#[test]
fn a_classic_4k_message_skips_sector_16() {
    let text_2 = [&b"\x02en"[..], &[b'x'; 400]].concat();
    let area = tlv(&message(&[URI, TEXT, (1, "T", &text_2)]));
    let memory = classic(40, &[15, 17, 31, 32, 33], &area);
    let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &memory, &[]);
    read_all(&mut ev, &d, &[]);
    assert_eq!(text(&mut ev, &d, MEMORY, "mad.0.sector_15"), "NFC Forum NDEF");
    assert_eq!(text(&mut ev, &d, MEMORY, "mad_sector_16.0.sector_17"), "NFC Forum NDEF");
    assert_eq!(text(&mut ev, &d, MEMORY, "mad_sector_16.0.sector_39"), "free");
    assert_eq!(node(&mut ev, &d, MEMORY, "ndef.0").size_bits / 8, 3 * 48 + 2 * 240);
    let p = reach(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value");
    has_both(&mut ev, &d, &p);
    let third = reach(&mut ev, &d, &p, "2.payload.text");
    assert_eq!(ev.node(&d, &third).unwrap().size_bits / 8, 400);
    // The joined text has no byte of a trailer in it.
    let ndef = reach(&mut ev, &d, MEMORY, "ndef");
    let id = ev.open_space(&d, 0, &ndef).unwrap().unwrap();
    assert_eq!(&ev.space(id).unwrap().held().unwrap()[..area.len()], &area[..]);
}

/// The joined NDEF data opens as a stream, and the memory's annotation
/// column reads over the whole card.
#[test]
fn classic_ndef_opens_as_a_stream() {
    let area = tlv(&message(&[URI, TEXT]));
    let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &classic(16, &[1, 2, 3], &area), &[]);
    let p = reach(&mut ev, &d, MEMORY, "ndef");
    let id = ev.open_space(&d, 0, &p).unwrap().expect("small enough to open");
    assert_eq!(&ev.space(id).unwrap().held().expect("held whole")[..area.len()], &area[..]);
    let memory = ev.open_space(&d, 0, &[1]).unwrap().unwrap();
    let root = ev.space(memory).unwrap().view().cloned().expect("a tab of a stream").root;
    let spans = Tab::new(&mut ev, &d, root).spans(0, 1024 * 8, 10_000).unwrap();
    assert!(spans.iter().any(|s| s.name == "key_a" && s.offset_bits == 0x130 * 8), "{spans:?}");
}

/// Blocks missing from the file: each takes only what is read from it.
#[test]
fn a_classic_dump_with_missing_blocks_reads_the_rest() {
    let memory = classic(40, &[14, 15, 17], &tlv(&message(&[URI, TEXT])));
    let open = |missing: &[usize]| {
        let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &memory, missing);
        read_all(&mut ev, &d, &[]);
        assert_eq!(node(&mut ev, &d, MEMORY, "sectors").child_count, 40, "{missing:?}");
        assert_eq!(text(&mut ev, &d, MEMORY, "tag"), "MIFARE Classic 4K", "{missing:?}");
        assert_eq!(node(&mut ev, &d, MEMORY, "sectors.5.trailer.key_a").offset_bits / 8, 0x170, "{missing:?}");
        (ev, d)
    };
    // Block 3 says whether there is a MAD, so without it none is shown.
    for missing in [&[3][..], &[0, 1, 2, 3]] {
        let (mut ev, d) = open(missing);
        for name in ["mad", "mad_sector_16", "ndef_may_be_incomplete", "ndef"] {
            assert!(node(&mut ev, &d, MEMORY, name).absent, "{missing:?} {name}");
        }
    }
    // The directory is in blocks 1, 2, 64, 65 and 66. Each missing one takes
    // the AIDs in it. Only block 1 or 65 can be missing without part of the
    // message maybe being in a sector whose AID is gone.
    for (missing, joined) in [(&[1][..], 3), (&[2], 0), (&[1, 2], 0), (&[64], 2), (&[65], 3), (&[64, 65, 66, 67], 2)] {
        let (mut ev, d) = open(missing);
        assert_eq!(text(&mut ev, &d, MEMORY, "ndef_may_be_incomplete"), "sector AIDs missing", "{missing:?}");
        let ndef = node(&mut ev, &d, MEMORY, "ndef");
        assert_eq!(ndef.absent, joined == 0, "{missing:?}");
        if joined > 0 {
            assert_eq!(node(&mut ev, &d, MEMORY, "ndef.0").size_bits / 8, joined * 48, "{missing:?}");
            assert_eq!(text(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value.0.payload.prefix"), "https://", "{missing:?}");
        }
    }
    let (mut ev, d) = open(&[1]);
    assert!(refusal(&mut ev, &d, MEMORY, "mad.0.sector_1").contains(HOLE));
    assert_eq!(text(&mut ev, &d, MEMORY, "mad.0.sector_14"), "NFC Forum NDEF");
    let p = reach(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value");
    has_both(&mut ev, &d, &p);
    let (mut ev, d) = open(&[2]);
    assert_eq!(text(&mut ev, &d, MEMORY, "mad.0.sector_1"), "free");
    assert!(refusal(&mut ev, &d, MEMORY, "mad.0.sector_14").contains(HOLE));
    let (mut ev, d) = open(&[]);
    assert!(node(&mut ev, &d, MEMORY, "ndef_may_be_incomplete").absent);
    // A block of the message: the first record starts before it.
    let (mut ev, d) = open(&[60]);
    assert_eq!(text(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value.0.payload.prefix"), "https://");
    assert_eq!(node(&mut ev, &d, MEMORY, "ndef.0").size_bits / 8, 144);
    // A trailer, and a sector with no NDEF: neither is part of the message.
    let (mut ev, d) = open(&[59, 12, 13, 14, 15]);
    let p = reach(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value");
    has_both(&mut ev, &d, &p);
}

/// NDEF sectors are contiguous, so when the AID of the sector after one of
/// them is missing, the message may go on there. No later sector is joined
/// straight to the part before the gap.
#[test]
fn a_classic_join_ends_at_a_sector_that_may_be_the_next_part() {
    let text_2 = [&b"\x02en"[..], &[b'x'; 500]].concat();
    let sectors: Vec<usize> = (5..=15).chain([17, 18]).collect();
    let memory = classic(40, &sectors, &tlv(&message(&[URI, TEXT, (1, "T", &text_2)])));
    for (missing, reason, joined) in [(&[][..], 0, 13), (&[2], 1, 3), (&[64], 1, 11), (&[64, 65, 66], 1, 11)] {
        let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &memory, missing);
        read_all(&mut ev, &d, &[]);
        let count = node(&mut ev, &d, MEMORY, "ndef_may_be_incomplete");
        assert_eq!(count.absent, reason == 0, "{missing:?}");
        if reason > 0 {
            assert_eq!(count.value.as_int(), Some(reason), "{missing:?}");
        }
        assert_eq!(node(&mut ev, &d, MEMORY, "ndef.0").size_bits / 8, joined * 48, "{missing:?}");
        let p = reach(&mut ev, &d, MEMORY, "ndef.0.tlvs.0.value");
        has_both(&mut ev, &d, &p);
    }
    // The same card, with a dump that ends before sector 16, or in sector 12.
    for (sectors, reason, joined) in [(16, 1, 11), (12, 3, 7)] {
        let (mut ev, d) = bare("rfid-mfc-memory", &memory[..sectors * 64]);
        assert_eq!(node(&mut ev, &d, &[], "ndef_may_be_incomplete").value.as_int(), Some(reason), "{sectors}");
        assert_eq!(node(&mut ev, &d, &[], "ndef.0").size_bits / 8, joined * 48, "{sectors}");
    }
}

/// The CRC of each part of the MAD is checked when the memory is the whole
/// file. A MAD with the wrong CRC reads the same, with the CRC marked.
#[test]
fn a_mad_crc_is_checked() {
    let good = classic(40, &[1, 2, 17], &tlv(&message(&[URI, TEXT])));
    for (at, part, other) in [(16, "mad", "mad_sector_16"), (1024, "mad_sector_16", "mad")] {
        let mut memory = good.clone();
        memory[at] ^= 0xFF;
        let (mut ev, d) = bare("rfid-mfc-memory", &memory);
        let crc = node(&mut ev, &d, &[], &format!("{part}.0.crc"));
        let problem = crc.problem.expect("marked");
        assert!(problem.text.contains(&format!("{:#04x}", good[at])), "{}", problem.text);
        assert!(node(&mut ev, &d, &[], &format!("{other}.0.crc")).problem.is_none());
        assert_eq!(text(&mut ev, &d, &[], "mad.0.sector_2"), "NFC Forum NDEF");
        assert_eq!(text(&mut ev, &d, &[], "mad_sector_16.0.sector_17"), "NFC Forum NDEF");
        let p = reach(&mut ev, &d, &[], "ndef.0.tlvs.0.value");
        has_both(&mut ev, &d, &p);
        let path = reach(&mut ev, &d, &[], &format!("{part}.0.crc"));
        let info = ev.check_of(&d, &path).unwrap().expect("a check");
        assert_eq!((info.algorithm, info.over), ("crc8", Some((at as u64 + 1, if at == 16 { 31 } else { 47 }))));
        assert!(!ev.run_check(&d, &path).unwrap().expect("a verdict").ok);
        let (mut ev, d) = bare("rfid-mfc-memory", &good);
        assert!(ev.run_check(&d, &path).unwrap().expect("a verdict").ok);
    }
}

/// In a dump the memory is a joined stream of blocks of hex digits. The CRC is
/// checked over the blocks the MAD is in, with the offsets in the stream.
#[test]
fn a_mad_crc_is_checked_in_a_dump() {
    let good = classic(40, &[1, 2, 17], &tlv(&message(&[URI, TEXT])));
    for (at, part, len) in [(16, "mad", 31), (1024, "mad_sector_16", 47)] {
        for wrong in [false, true] {
            let mut memory = good.clone();
            memory[at] ^= if wrong { 0xFF } else { 0 };
            let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &memory, &[]);
            let crc = reach(&mut ev, &d, MEMORY, &format!("{part}.0.crc"));
            let n = ev.node(&d, &crc).unwrap();
            assert_eq!(n.problem.map(|p| p.text), wrong.then(|| format!("Mismatch: computed {:#04x}", good[at])));
            let info = ev.check_of(&d, &crc).unwrap().expect("a check");
            assert_eq!((info.algorithm, info.over, info.space), ("crc8", Some((at as u64 + 1, len)), n.space));
            assert_eq!(ev.run_check(&d, &crc).unwrap().expect("a verdict").ok, !wrong);
            // The same in the memory's own tab, whose bytes the offsets count.
            let id = ev.open_space(&d, 0, &MEMORY[..1]).unwrap().expect("opens");
            assert_eq!(ev.tab_node(&d, id, &crc[MEMORY.len()..]).unwrap().problem.is_some(), wrong);
        }
    }
}

/// A MAD with a block missing from the dump has a checksum that cannot be
/// checked, and it says why.
#[test]
fn a_mad_crc_over_a_missing_block_is_not_checked() {
    let mut memory = classic(16, &[1], &tlv(&message(&[TEXT])));
    memory[16] ^= 0xFF;
    let (mut ev, d) = dump("mfc v2", CLASSIC, 16, &memory, &[2]);
    let crc = reach(&mut ev, &d, MEMORY, "mad.0.crc");
    assert!(ev.node(&d, &crc).unwrap().problem.is_none());
    let Err(EvalError::Failed(why)) = ev.run_check(&d, &crc) else { panic!("a verdict over a missing block") };
    assert_eq!(why, format!("Can't check this: some of the bytes the checksum covers can't be read ({HOLE})."));
}

/// The example MAD in NXP AN10787 rev. 7.5, Table 11.
#[test]
fn the_mad_in_nxps_note_reads() {
    let mut memory = classic(16, &[], &[]);
    memory[16..48].copy_from_slice(&[
        0x89, 0x01, 0x01, 0x08, 0x01, 0x08, 0x01, 0x08, 0, 0, 0, 0, 0, 0, 0x04, 0, //
        0x03, 0x10, 0x03, 0x10, 0x02, 0x10, 0x02, 0x10, 0, 0, 0, 0, 0, 0, 0x11, 0x30,
    ]);
    let (mut ev, d) = bare("rfid-mfc-memory", &memory);
    read_all(&mut ev, &d, &[]);
    let crc = reach(&mut ev, &d, &[], "mad.0.crc");
    assert!(ev.run_check(&d, &crc).unwrap().expect("a verdict").ok);
    assert_eq!(text(&mut ev, &d, &[], "mad.0.sector_3.cluster"), "airlines");
    assert_eq!(text(&mut ev, &d, &[], "mad.0.sector_7"), "card holder information");
    assert_eq!(text(&mut ev, &d, &[], "mad.0.sector_15.cluster"), "road tolls");
}

/// The info byte only points at the publisher's sector. A pointer that is not
/// allowed is marked, and a reserved bit that is set is shown. The directory
/// reads with either, and so does the NDEF data.
#[test]
fn an_odd_info_byte_leaves_the_mad() {
    let good = classic(40, &[1, 2, 17], &tlv(&message(&[URI, TEXT])));
    for (info, bad) in [(0x00, false), (0x11, false), (0x27, false), (0x41, false), (0xC1, false), (0x10, true), (0x28, true), (0xFF, true)] {
        let mut memory = good.clone();
        for at in [16, 1024] {
            let len = if at == 16 { 32 } else { 48 };
            memory[at + 1] = info;
            memory[at] = mad_crc(&memory[at + 1..at + len]);
        }
        let (mut ev, d) = bare("rfid-mfc-memory", &memory);
        for part in ["mad", "mad_sector_16"] {
            let publisher = node(&mut ev, &d, &[], &format!("{part}.0.publisher_sector"));
            assert_eq!(publisher.value.as_int(), Some(i128::from(info & 0x3F)));
            assert_eq!(publisher.problem.is_some(), bad, "{info:#x} {part}");
            assert_eq!(node(&mut ev, &d, &[], &format!("{part}.0.rfu")).value.as_int(), Some(i128::from(info >> 6)));
        }
        assert_eq!(node(&mut ev, &d, &[], "ndef.0").size_bits / 8, 144, "{info:#x}");
        let p = reach(&mut ev, &d, &[], "ndef.0.tlvs.0.value");
        has_both(&mut ev, &d, &p);
    }
}

/// A dump that stops before the last NDEF sector joins the ones it has, and
/// a TLV or record longer than the data is cut to it.
#[test]
fn a_classic_message_cut_short_still_reads() {
    let memory = classic(16, &[1, 2, 3], &tlv(&message(&[URI, TEXT])));
    // 2 sectors is the size of no card, which `tag` marks.
    let (mut ev, d) = bare("rfid-mfc-memory", &memory[..2 * 64]);
    let ndef = reach(&mut ev, &d, &[], "ndef");
    read_all(&mut ev, &d, &ndef);
    assert_eq!(node(&mut ev, &d, &[], "ndef.0").size_bits / 8, 48);
    assert_eq!(text(&mut ev, &d, &[], "ndef.0.tlvs.0.value.0.payload.prefix"), "https://");
    assert_eq!(node(&mut ev, &d, &[], "ndef_may_be_incomplete").value.as_int(), Some(2));

    for area in [&[0x03, 0xFF, 0xFF, 0xFF, 0xC1, 1, 0xFF, 0xFF, 0xFF, 0xFF, b'U', 4, b'a'][..], &[0xFF; 96], &[0; 96], &[0x03], &[0x03, 0xFF]] {
        let (mut ev, d) = bare("rfid-mfc-memory", &classic(16, &[1, 2], area));
        let ndef = reach(&mut ev, &d, &[], "ndef.0.tlvs");
        assert!(ev.node(&d, &ndef).unwrap().child_count > 0, "{area:?}");
        let sectors = reach(&mut ev, &d, &[], "sectors");
        assert!(read_all(&mut ev, &d, &sectors) > 16 * 10, "{area:?}");
    }
}

/// No MAD: a new card's general purpose byte, 0x69, or one that says there is
/// none, and a directory that is all 0x00 or all 0xFF. A memory too short for
/// a trailer has none either.
#[test]
fn a_classic_card_without_a_mad_has_none() {
    let good = classic(16, &[1, 2], &tlv(&message(&[URI])));
    let with = |at: usize, b: u8| {
        let mut m = good.clone();
        m[at] = b;
        m
    };
    let mut zeroes = good.clone();
    zeroes[16..48].fill(0);
    let mut ones = good.clone();
    ones[16..48].fill(0xFF);
    let cases = [("0x69", with(57, 0x69)), ("no MAD bit", with(57, 0x41)), ("version 3", with(57, 0xC3)), ("version 0", with(57, 0xC0)), ("reserved bits", with(57, 0xF1)), ("0x00", zeroes), ("0xFF", ones), ("short", good[..60].to_vec()), ("empty", vec![])];
    for (what, memory) in cases {
        let (mut ev, d) = bare("rfid-mfc-memory", &memory);
        for name in ["mad", "mad_sector_16", "ndef_may_be_incomplete", "ndef"] {
            assert!(node(&mut ev, &d, &[], name).absent, "{what}: {name}");
        }
        if memory.len() == 1024 {
            read_all(&mut ev, &d, &[]);
        }
    }
    // A version 2 card whose sector 16 was never written has the first part
    // alone, and its NDEF data.
    for fill in [0, 0xFF] {
        let mut memory = classic(40, &[1, 2], &tlv(&message(&[URI])));
        memory[1024..1072].fill(fill);
        let (mut ev, d) = bare("rfid-mfc-memory", &memory);
        read_all(&mut ev, &d, &[]);
        assert!(node(&mut ev, &d, &[], "mad_sector_16").absent, "{fill}");
        assert!(node(&mut ev, &d, &[], "ndef_may_be_incomplete").absent, "{fill}");
        assert_eq!(node(&mut ev, &d, &[], "ndef.0").size_bits / 8, 96, "{fill}");
    }
    let (mut ev, d) = bare("rfid-mfc-memory", &good);
    assert!(!node(&mut ev, &d, &[], "mad").absent && !node(&mut ev, &d, &[], "ndef").absent);
}

/// Two hotel cards with a MAD and no NDEF. The CRC at the front of the
/// directory is right for the bytes after it.
#[test]
fn the_hotel_cards_have_a_mad() {
    let Some(dir) = qubero_samples::roots().into_iter().map(|r| r.join("rfid")).find(|p| p.is_dir()) else {
        return eprintln!("{}", qubero_samples::missing_dir("rfid"));
    };
    for name in ["hotel-hf-mf-537366DA-dump.json", "hotel-hf-mf-93DB59CA-dump.json"] {
        let d = Document::new(MemSource(std::fs::read(dir.join(name)).unwrap()));
        let mut ev = Evaluator::new(formats::template("proxmark-mfc").unwrap());
        assert_eq!(node(&mut ev, &d, MEMORY, "mad.0.publisher_sector").value.as_int(), Some(1), "{name}");
        for sector in [1, 2] {
            let aid = node(&mut ev, &d, MEMORY, &format!("mad.0.sector_{sector}")).value;
            assert_eq!(aid.as_int(), Some(0x9051), "{name}");
            assert!(matches!(aid, Value::Enum { name: Some(ref n), .. } if n == "dormakaba hotel system"), "{name}");
        }
        assert_eq!(text(&mut ev, &d, MEMORY, "mad.0.sector_3"), "free", "{name}");
        assert!(node(&mut ev, &d, MEMORY, "ndef").absent, "{name}");
        let id = ev.open_space(&d, 0, &[1]).unwrap().unwrap();
        let memory = ev.space(id).unwrap().held().unwrap().to_vec();
        assert_eq!(memory[16], mad_crc(&memory[17..48]), "{name}");
    }
}
