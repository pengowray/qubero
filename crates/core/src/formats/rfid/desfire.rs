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
//!   the top, by key number. Its `ATQA` is written high byte first, and that of
//!   `mfdes v1` and `mfdes v2` low byte first (`fileutils.c` and
//!   `cmdhfmfdes.c` of the Proxmark3 client, v4.16191 and `master` on
//!   2026-12-11).
//!
//! No other member name means one thing in one FileType and another in a
//! second, so one schema with every member serves all three, but for the byte
//! order of `ATQA`.
//!
//! What this cannot do yet: a reading cannot see the JSON members beside its
//! string, so `Data` is bytes whatever the file's `Type`, and a v1 `Key` is
//! checked against the three key lengths rather than against its
//! application's `KeyType`.

use super::proxmark::{hex_bytes, hex_sized};
use crate::template::{Endian, Endian::Big, Endian::Little, Expr as E, JsonSchema, Template, Ty as T, Valid};

pub(super) fn template(name: &str) -> Template {
    let json = |atqa: Endian| T::json_as(schema(atqa).with_comments());
    // A string's reading cannot look at another member of the JSON around it,
    // so which FileType this is has to be settled before the JSON is read. The
    // quotes keep `mfdes v1` and `mfdes v2` out.
    let is_old = E::to_bytes(b"\"mfdes\"").less_than(E::Remaining);
    Template::new(name, T::structure("ProxmarkDump", vec![("json", T::switch(is_old, vec![(1, json(Big))], json(Little)))]))
}

/// The JSON object of all three FileTypes, with the two bytes of the ATQA in
/// the order `atqa`.
fn schema(atqa: Endian) -> JsonSchema {
    // Not `proxmark::card`, which always reads the ATQA low byte first.
    let card = JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", hex_bytes("UID")),
            ("ATQA", hex_sized("ATQA", 2, T::hex_number(T::u16(atqa)), "ATQA should be 2 bytes (4 hex digits)")),
            ("SAK", hex_sized("SAK", 1, T::hex_number(T::u8()), "SAK should be 1 byte (2 hex digits)")),
            ("ATS", hex_bytes("ATS")),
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
            ("LimitedCredit", hex_sized("value file options", 1, value_file_options(), "LimitedCredit should be 1 byte (2 hex digits)")),
            ("Data", hex_bytes("file data")),
            ("Records", JsonSchema::table("records", hex_bytes("record"))),
        ],
    )
}

/// A value file's option byte, which the dump calls `LimitedCredit`.
fn value_file_options() -> T {
    T::flags("ValueFileOptions", T::u8(), &[(0, "limited credit"), (1, "free GetValue")])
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
    T::structure("KeySettings", vec![("change_key_access", key_nibble("ChangeKeyAccess", "the key being changed", "keys frozen except the master key")), ("flags", flags)])
        .field_doc("change_key_access", "The key needed to change the application's other keys. 0xE: each key is changed with that same key. 0xF: no key can be changed except the application master key, and that one only when master key changeable is set. Not used at the card level (AID 000000).")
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
            ("key_settings_3_present", T::UInt { bits: 1, endian: Big }),
            ("key_count", T::UInt { bits: 4, endian: Big }),
        ],
    )
    .field_doc("iso_file_ids", "Set when the application was created to use 2-byte ISO file IDs. In the GetKeySettings answer that the dump stores, this bit can be clear even when the files have ISO file IDs.")
    .field_doc("key_settings_3_present", "Set when the application was created with a third key settings byte (EV2 and later).")
}

/// A GetVersion answer for the hardware or the software: seven bytes. The
/// major version names a generation only together with the type: 0x22 is
/// DESFire EV2 XL on a DESFire chip and MIFARE Plus EV2 on a MIFARE Plus.
fn version(name: &str) -> T {
    const VENDORS: &[(i128, &str)] = &[(0x04, "NXP")];
    const TYPES: &[(i128, &str)] = &[
        (0x01, "DESFire"),
        (0x02, "MIFARE Plus"),
        (0x04, "NTAG"),
        (0x08, "DESFire Light"),
        (0x81, "DESFire on a microcontroller"),
        (0x83, "DESFire on a microcontroller"),
        (0x91, "DESFire applet on a Java card"),
        (0xA1, "DESFire HCE (MIFARE 2GO)"),
    ];
    const DESFIRE: &[(i128, &str)] = &[(0x00, "MF3ICD40"), (0x01, "EV1"), (0x12, "EV2"), (0x22, "EV2 XL"), (0x33, "EV3")];
    const MICROCONTROLLER: &[(i128, &str)] = &[(0x42, "EV2"), (0x43, "EV3")];
    let hex = || T::hex_number(T::u8());
    let major = T::switch(
        E::field("type"),
        vec![(0x01, T::enumeration_hex("DesfireGeneration", T::u8(), DESFIRE)), (0x81, T::enumeration_hex("DesfireGeneration", T::u8(), MICROCONTROLLER))],
        hex(),
    );
    // No DESFire answers with storage_size 0x80 or more, and a shift of 64
    // or more fails to evaluate, so such a byte has no storage_bytes.
    let storage_bytes = T::when(E::field("storage_size").less_than(E::lit(0x80)), T::computed(E::lit(1).shl(E::field("storage_size").shr(E::lit(1)))));
    T::structure(
        name,
        vec![
            ("vendor", T::enumeration_hex("Vendor", T::u8(), VENDORS)),
            ("type", T::enumeration_hex("ProductType", T::u8(), TYPES)),
            ("subtype", hex()),
            ("major_version", major),
            ("minor_version", hex()),
            ("storage_size", hex()),
            ("storage_bytes", storage_bytes),
            ("protocol", hex()),
        ],
    )
    .field_doc("storage_bytes", "The storage size in bytes: 2 to the power of storage_size's top seven bits. When storage_size's lowest bit is set, the storage is larger than this and smaller than twice this.")
}

/// The third GetVersion answer: the UID, the batch, and when the card was
/// made. On EV2 and later a 5-bit FabKey number sits across the last half
/// byte of the batch and the top bit of the week byte. The reading cannot see
/// the generation in VersionHW, so the batch stays 5 bytes and the week's top
/// bit is its own field, which is 0 on EV1, where the week is BCD.
fn production() -> T {
    T::structure(
        "ProductionData",
        vec![
            ("uid", T::bytes(E::lit(7))),
            ("batch", T::bytes(E::lit(5))),
            ("fab_key_bit", T::UInt { bits: 1, endian: Big }),
            ("production_week", T::hex_number(T::UInt { bits: 7, endian: Big })),
            ("production_year", T::hex_number(T::u8())),
        ],
    )
    .field_doc("batch", "On EV1, all 5 bytes are the batch number. On EV2 and later, the batch number is the first 36 bits, and the last 4 bits are the top 4 bits of the 5-bit FabKey number.")
    .field_doc("fab_key_bit", "On EV2 and later, the lowest bit of the FabKey number. Always 0 on EV1.")
    .field_doc("production_week", "Calendar week the card was made, in BCD: 0x27 is week 27.")
    .field_doc("production_year", "Year the card was made, in BCD: 0x17 is 2017.")
}
