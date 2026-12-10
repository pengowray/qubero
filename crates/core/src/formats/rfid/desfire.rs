//! MIFARE DESFire card images and key files: FileTypes `mfdes`, `mfdes v1`
//! and `mfdes v2`. None has one memory, so the template has no `memory`
//! field.
//!
//! - `mfdes v1` is a card image. `Card` holds the answers to select and to
//!   GetVersion. `Applications` is keyed by the 3-byte AID in hex, with
//!   `000000` for the card level. Each application has its key settings, its
//!   keys under `Keys` by key number, and its files under `Files` by file
//!   number in hex. A data file's contents are one hex string, `Data`, which
//!   reads as a decoded stream of its own; a record file's are `Records`, one
//!   hex string per record, unless they did not split into whole records, when
//!   the writer falls back to `Data`. A value file has no contents string: its
//!   `Value` and limits are JSON integers.
//! - `mfdes v2` is a key file: `Applications`, keyed by AID, then by the
//!   algorithm (`DES`, `2TDEA`, `3TDEA`, `AES`), then by key number.
//! - `mfdes` is the old key file: tables `DES`, `3DES`, `AES` and `K3KDES` at
//!   the top, by key number.
//!
//! No member name means one thing in one FileType and another in a second, so
//! one schema with every member serves all three.
//!
//! What this cannot do yet: a reading cannot see the JSON members beside its
//! string, so `Data` is bytes whatever the file's `Type`, and a v1 `Key` is
//! checked against the three key lengths rather than against its
//! application's `KeyType`.

use super::proxmark::{self, hex_bytes, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T, Valid};

pub(super) fn template(name: &str) -> Template {
    proxmark::template_without_memory(name, schema())
}

/// The JSON object of all three FileTypes.
fn schema() -> JsonSchema {
    let card = proxmark::card(
        T::hex_number(T::u8()),
        vec![
            ("VersionHW", hex_sized("hardware version", 7, version("HardwareVersion"), "VersionHW should be 7 bytes (14 hex digits)")),
            ("VersionSW", hex_sized("software version", 7, version("SoftwareVersion"), "VersionSW should be 7 bytes (14 hex digits)")),
            ("VersionProd", hex_sized("production data", 14, production(), "VersionProd should be 14 bytes (28 hex digits)")),
            ("Signature", hex_bytes("signature")),
        ],
    );
    let mut members = vec![("Card", card), ("Applications", JsonSchema::table("applications", application()))];
    // The old key file keeps its keys at the top, by algorithm.
    members.extend(algorithm_tables(&[("DES", 8), ("3DES", 16), ("AES", 16), ("K3KDES", 24)]));
    JsonSchema::object(Some("Proxmark3 dump"), members)
}

/// Tables of keys by key number, one per algorithm, each key as long as its
/// algorithm's keys are.
fn algorithm_tables(algorithms: &[(&'static str, i128)]) -> Vec<(&'static str, JsonSchema)> {
    algorithms
        .iter()
        .map(|&(algorithm, bytes)| {
            let article = if algorithm == "AES" { "An" } else { "A" };
            let wrong = format!("{article} {algorithm} key should be {bytes} bytes ({} hex digits)", bytes * 2);
            let key = JsonSchema::object(Some("key"), vec![("Key", hex_sized("key", bytes, T::bytes(E::lit(bytes)), &wrong))]);
            (algorithm, JsonSchema::table("keys", key))
        })
        .collect()
}

/// One application: the members of a card image, then the per-algorithm key
/// tables of a `mfdes v2` key file.
fn application() -> JsonSchema {
    let key = JsonSchema::object(Some("key"), vec![("Version", hex_sized("key version", 1, T::hex_number(T::u8()), "Version should be 1 byte (2 hex digits)")), ("Key", any_key())]);
    let mut members = vec![
        ("ISOFileID", iso_file_id()),
        ("DFName", hex_bytes("DF name")),
        ("KeySettings", hex_sized("key settings", 1, key_settings(), "KeySettings should be 1 byte (2 hex digits)")),
        ("NumKeysRaw", hex_sized("key type and count", 1, key_type_and_count(), "NumKeysRaw should be 1 byte (2 hex digits)")),
        ("Keys", JsonSchema::table("keys", key)),
        ("Files", JsonSchema::table("files", file())),
    ];
    members.extend(algorithm_tables(&[("DES", 8), ("2TDEA", 16), ("3TDEA", 24), ("AES", 16)]));
    JsonSchema::object(Some("application"), members)
}

/// A key in a card image. How long it should be depends on its application's
/// `KeyType`, which the reading cannot see, so any of the three key lengths
/// is taken.
fn any_key() -> JsonSchema {
    let wrong = T::structure("WrongKeySize", vec![("bytes", T::bytes(E::Remaining))])
        .field_valid("bytes", Valid::Expr { expr: E::lit(0), msg: Some("A key should be 8, 16 or 24 bytes (16, 32 or 48 hex digits)".into()) });
    let sized = |n: i128| (n, T::bytes(E::lit(n)));
    JsonSchema::hex("key", T::switch(E::SpaceSize, vec![sized(8), sized(16), sized(24)], wrong))
}

/// An ISO 7816 file identifier, written most significant byte first.
fn iso_file_id() -> JsonSchema {
    hex_sized("ISO file ID", 2, T::hex_number(T::u16(Big)), "ISOFileID should be 2 bytes (4 hex digits)")
}

/// One file of an application.
fn file() -> JsonSchema {
    let rights = || hex_sized("access rights", 2, access_rights(), "AccessRights should be 2 bytes (4 hex digits)");
    JsonSchema::object(
        Some("file"),
        vec![
            ("TypeRaw", hex_sized("file type", 1, T::enumeration_hex("DesfireFileType", T::u8(), FILE_TYPES), "TypeRaw should be 1 byte (2 hex digits)")),
            ("AccessRights", rights()),
            ("AdditionalAccessRights", JsonSchema::table("access rights", rights())),
            ("ISOFileID", iso_file_id()),
            ("LimitedCredit", hex_sized("limited credit", 1, T::hex_number(T::u8()), "LimitedCredit should be 1 byte (2 hex digits)")),
            ("Data", hex_bytes("file data")),
            ("Records", JsonSchema::table("records", hex_bytes("record"))),
        ],
    )
}

const FILE_TYPES: &[(i128, &str)] = &[
    (0x00, "standard data"),
    (0x01, "backup data"),
    (0x02, "value"),
    (0x03, "linear record"),
    (0x04, "cyclic record"),
    (0x05, "transaction MAC"),
];

/// A 4-bit field holding a key number, or 0xE and 0xF for the two settings
/// that are not a key.
fn key_nibble(name: &str, e: &'static str, f: &'static str) -> T {
    T::enum_ranged(name, T::UInt { bits: 4, endian: Big }, &[(0xE, e), (0xF, f)], &[(0, 1, "key {n}")])
}

/// Who may do what with a file: four key numbers, in the order the dump
/// prints them.
fn access_rights() -> T {
    let right = || key_nibble("AccessRight", "free access", "no access");
    T::structure("AccessRights", vec![("read", right()), ("write", right()), ("read_write", right()), ("change", right())])
        .field_doc("read", "The key that allows reading the file. 0xE allows it without a key; 0xF allows it to no one.")
        .field_doc("write", "The key that allows writing the file.")
        .field_doc("read_write", "The key that allows both reading and writing the file.")
        .field_doc("change", "The key that allows changing these access rights.")
}

/// The application's key settings byte, or the card master key's at AID
/// `000000`.
fn key_settings() -> T {
    let flags = T::flags(
        "KeySettingsFlags",
        T::UInt { bits: 4, endian: Big },
        &[(3, "configuration changeable"), (2, "create and delete without master key"), (1, "directory list without master key"), (0, "master key changeable")],
    );
    T::structure("KeySettings", vec![("change_key_access", key_nibble("ChangeKeyAccess", "the key being changed", "keys frozen")), ("flags", flags)])
        .field_doc("change_key_access", "The key needed to change the application's other keys. 0xE means each key changes itself; 0xF means the keys cannot be changed. Not used at the card level (AID 000000).")
}

/// The NumKeysRaw byte: the key type in the top two bits, the ISO file ID
/// bit, and the key count in the low four bits. The dump format's
/// description says five bits; the Proxmark3 client reads four, and an
/// application has at most 14 keys.
fn key_type_and_count() -> T {
    const KEY_TYPES: &[(i128, &str)] = &[(0, "DES or 2TDEA"), (1, "3TDEA"), (2, "AES")];
    T::structure(
        "KeyTypeAndCount",
        vec![
            ("key_type", T::enumeration("KeyType", T::UInt { bits: 2, endian: Big }, KEY_TYPES)),
            ("iso_file_ids", T::UInt { bits: 1, endian: Big }),
            ("bit_4", T::UInt { bits: 1, endian: Big }),
            ("key_count", T::UInt { bits: 4, endian: Big }),
        ],
    )
    .field_doc("iso_file_ids", "Meant to say that the application's files have ISO file IDs. Cards whose files have them have been seen with this bit clear.")
}

/// A GetVersion answer for the hardware or the software: seven bytes.
fn version(name: &str) -> T {
    const VENDORS: &[(i128, &str)] = &[(0x04, "NXP")];
    const MAJOR: &[(i128, &str)] = &[(0x00, "MF3ICD40"), (0x01, "EV1"), (0x12, "EV2"), (0x22, "EV2 XL"), (0x33, "EV3")];
    let hex = || T::hex_number(T::u8());
    T::structure(
        name,
        vec![
            ("vendor", T::enumeration_hex("Vendor", T::u8(), VENDORS)),
            ("type", hex()),
            ("subtype", hex()),
            ("major_version", T::enumeration_hex("DesfireGeneration", T::u8(), MAJOR)),
            ("minor_version", hex()),
            ("storage_size", hex()),
            ("storage_bytes", T::computed(E::lit(1).shl(E::field("storage_size").shr(E::lit(1))))),
            ("protocol", hex()),
        ],
    )
    .field_doc("storage_bytes", "The storage size in bytes: 2 to the power of storage_size's top seven bits. When storage_size's lowest bit is set, the storage is larger than this and smaller than twice this.")
}

/// The third GetVersion answer: the UID, the batch, and when the card was
/// made.
fn production() -> T {
    T::structure(
        "ProductionData",
        vec![("uid", T::bytes(E::lit(7))), ("batch", T::bytes(E::lit(5))), ("production_week", T::hex_number(T::u8())), ("production_year", T::hex_number(T::u8()))],
    )
    .field_doc("batch", "The batch number on an EV1. An EV3 has a 3-byte batch number here, then a 2-byte type ID.")
    .field_doc("production_week", "Calendar week the card was made, in BCD: 0x27 is week 27.")
    .field_doc("production_year", "Year the card was made, in BCD: 0x17 is 2017.")
}
