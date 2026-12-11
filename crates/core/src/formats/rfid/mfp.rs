//! MIFARE Plus key files: FileTypes `mfp` and `mfpkeys`. No memory.
//!
//! The Proxmark3 client writes one when `hf mfp chk` finds keys, or when
//! `hf mf autopwn` finds AES keys. It holds the card's answers to select, in `Card`, and the AES sector keys that were
//! found, in `SectorKeys`, by sector number: a 16-byte key A, key B, or both.
//! Nothing else is in the file. The client tries sector keys only, so the card
//! master key and the card's other keys are never there.
//!
//! # Where the facts come from
//!
//! - The members and their bytes: the Proxmark3 client's writer (`fileutils.c`,
//!   `jsfMfPlusKeys`) and the command that fills its buffer (`cmdhfmfp.c`),
//!   read for format facts at `master` on 2026-12-11 and at v4.16191. `UID` is
//!   always written as 7 bytes, so a 4-byte UID has three zero bytes after it.
//!   `ATQA` is written high byte first here and in the old `mfdes` key file,
//!   the other way round from every other FileType.
//! - That `hf mf autopwn` writes the file too: `cmdhfmf.c`, `master`, same day.
//! - `mfp` is what v4.16191 wrote. It put each sector number through the
//!   function that turns a MIFARE Classic block number into a sector number,
//!   so the keys of sectors 0 to 3 all went to `SectorKeys."0"`, those of
//!   sectors 4 to 7 to `"1"`, and so on. The key in the file is that of the
//!   highest-numbered of the four sectors that had a key found. The file does
//!   not say which of the four that is.
//! - The key numbers: 0x4000 + 2 * sector for key A and one more for key B,
//!   0x4000 to 0x403F for sectors 0 to 31 and 0x4040 to 0x404F for sectors 32
//!   to 39. From the key table in section 4 of Jinmuyu's *MIFARE Plus Card
//!   Operation Guide*, and the number the client authenticates with. The same
//!   table gives the keys that are not in the file: 0x9000 card master key,
//!   0x9001 card configuration key, 0x9002 and 0x9003 level 2 and level 3
//!   switch keys, 0x9004 SL1 card authentication key.
//! - The names "AES sector key", "key A" and "key B": NXP, *MF1P(H)x1y1 MIFARE
//!   Plus EV1 Security Target Lite*, Rev. 1.3 (27 September 2016), the table
//!   of objects and attributes.
//!
//! Not checked: the key numbers against an NXP data sheet, since the public
//! ones are short data sheets without the key table, and any of this against a
//! file from a real card.

use std::sync::Arc;

use super::proxmark::{hex_bytes, hex_sized};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T};

pub(super) fn template(name: &str) -> Template {
    // Not `proxmark::card`, which reads the ATQA low byte first.
    let card = || JsonSchema::object(
        Some("Card"),
        vec![
            ("UID", hex_sized("UID", 7, T::bytes(E::lit(7)), "UID should be 7 bytes (14 hex digits)")),
            ("SAK", hex_sized("SAK", 1, sak(), "SAK should be 1 byte (2 hex digits)")),
            ("ATQA", hex_sized("ATQA", 2, T::hex_number(T::u16(Big)), "ATQA should be 2 bytes (4 hex digits)")),
            ("ATS", hex_bytes("ATS")),
        ],
    );
    let json = |keys: fn(i128) -> T| {
        let pair = JsonSchema::object(Some("sector keys"), vec![("KeyA", sector_key("KeyA", keys(0))), ("KeyB", sector_key("KeyB", keys(1)))]);
        let members = vec![("Card", card()), ("SectorKeys", JsonSchema::table("SectorKeys", pair))];
        T::json_as(JsonSchema::object(Some("Proxmark3 dump"), members).with_comments())
    };
    // A string's reading cannot look at another member of the JSON around it,
    // so which FileType this is has to be settled before the JSON is read.
    let is_old = E::to_bytes(b"\"mfp\"").less_than(E::Remaining);
    Template::new(name, T::structure("ProxmarkDump", vec![("json", T::switch(is_old, vec![(1, json(old_key))], json(numbered_key)))]))
}

/// What MIFARE Plus cards answer a select with: NXP AN10833, Rev. 3.9, table 4.
/// A card can be set up to answer with another SAK.
const SAKS: &[(i128, &str)] = &[
    (0x08, "MIFARE Plus 2K or SE, security level 1"),
    (0x18, "MIFARE Plus 4K, security level 1"),
    (0x10, "MIFARE Plus 2K, security level 2"),
    (0x11, "MIFARE Plus 4K, security level 2"),
    (0x20, "MIFARE Plus, security level 3"),
];

/// The SAK, where one that is not in the table is named as such and not
/// marked as wrong.
fn sak() -> T {
    let mut named = T::enum_ranged("PlusSak", T::u8(), SAKS, &[(0, 1, "not a usual SAK of MIFARE Plus")]);
    if let T::Enum { def, .. } = &mut named {
        Arc::make_mut(def).hex = true;
    }
    named
}

/// Sectors of a 4K card, the largest: the key numbers end with sector 39's.
const SECTORS: i128 = 40;

/// The key number `number`, named by the sector and the key it is for.
fn key_number(number: E) -> T {
    let names: Vec<(i128, String)> = (0..2 * SECTORS).map(|n| (0x4000 + n, format!("sector {} key {}", n / 2, if n % 2 == 0 { "A" } else { "B" }))).collect();
    let names: Vec<(i128, &str)> = names.iter().map(|(n, name)| (*n, name.as_str())).collect();
    T::enumeration_hex("AesSectorKeyNumber", T::computed(number), &names)
}

fn sector_key(member: &str, key: T) -> JsonSchema {
    hex_sized("AES sector key", 16, key, &format!("{member} should be 16 bytes (32 hex digits)"))
}

/// The sector number that a key is under in `SectorKeys`. The key's
/// reading is inside the member `KeyA` or `KeyB`, which is inside the member
/// named for the sector.
fn sector() -> E {
    E::JsonKey(1)
}

/// A key of FileType `mfpkeys`, with the number a reader uses to authenticate
/// with it. `a_or_b` is 0 for key A and 1 for key B.
fn numbered_key(a_or_b: i128) -> T {
    T::structure(
        "AesSectorKey",
        vec![("key", T::bytes(E::lit(16))), ("key_number", T::when(sector().less_than(E::lit(SECTORS)), key_number(E::lit(0x4000 + a_or_b).add(sector().mul(E::lit(2))))))],
    )
    .field_doc("key", "AES sector key, 128 bits.")
    .field_doc("key_number", "The number of this key in the card's authentication commands: 0x4000 + 2 x sector for key A, and 1 more for key B. The number is worked out from the sector number. It is not stored in the file.")
}

/// A key of FileType `mfp`, which is for one of four sectors. Whether it is
/// key A or key B is known, and its member says so.
fn old_key(_a_or_b: i128) -> T {
    T::structure(
        "AesSectorKey",
        vec![("key", T::bytes(E::lit(16))), ("first_sector", T::computed(sector().mul(E::lit(4)))), ("last_sector", T::computed(sector().mul(E::lit(4)).add(E::lit(3))))],
    )
    .field_doc("key", "AES sector key, 128 bits, for one of the four sectors from first_sector to last_sector. Proxmark3 versions that wrote FileType mfp saved the keys of four sectors under one sector number, so the file has only the key of the highest-numbered sector that a key was found for.")
    .field_doc("first_sector", "The first of the four sectors that this key may be for.")
    .field_doc("last_sector", "The last of the four sectors that this key may be for.")
}
