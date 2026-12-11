//! FM11RF08S nonce captures: FileTypes `fm11rf08s_nonces` and
//! `fm11rf08s_nonces_with_data`. The client writes them from `CmdHF14AMfISEN`
//! and `HFMFSENRecover` for `fm11rf08s_recovery.py`, which reads them as
//! plain JSON; the client itself never loads them back.
//!
//! Three maps, each keyed by sector number, 0 to 15 and then 32, the card's
//! advanced verification sector. Each sector has one entry for key A (`a`)
//! and one for key B (`b`):
//!
//! - `nt`: the tag nonce, 4 bytes, from an authentication with the card's
//!   backdoor key. The client receives the first 2 bytes and rebuilds the
//!   other 2 from the card's PRNG.
//! - `nt_enc`: 4 bytes, the encrypted nonce the card sent in answer to a
//!   nested authentication for that sector and key, as received.
//! - `par_err`: 2 bytes written as four hex digits, one for each byte of
//!   `nt_enc`, each 0 or 1.
//!
//! Checked against `MifareAcquireStaticEncryptedNonces` in armsrc
//! `mifarecmd.c`, the nonce collection in `cmdhfmf.c` and the
//! `jsfFM11RF08SNonces` case of `prepareJSON` in `fileutils.c`, at commit
//! a40cdad2 of RfidResearchGroup/proxmark3.
//!
//! The `with_data` form adds `blocks` 0 to 63, 16 bytes each: a MIFARE
//! Classic 1K memory, read with the Classic layout from `mfc.rs`. That memory
//! on its own is read by `rfid-mfc-memory`, so this family has no memory
//! template of its own.

use super::{mad, mfc, proxmark};
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T, Valid};

pub(super) fn template(name: &str) -> Template {
    let schema = JsonSchema::object(
        Some("Proxmark3 FM11RF08S nonces"),
        vec![
            ("nt", by_sector("nt", nonce("nt"))),
            ("nt_enc", by_sector("nt_enc", nonce("nt_enc"))),
            ("par_err", by_sector("par_err", parity_errors())),
            ("blocks", JsonSchema::table("blocks", proxmark::hex_block())),
        ],
    );
    // Only the `with_data` FileType has blocks; the other leaves `memory`
    // absent, which the web asks before offering to open it.
    let memory = T::matches(
        E::within(&["json", "FileType"]),
        vec![("fm11rf08s_nonces_with_data", proxmark::joined_blocks(16, mfc::memory(false)))],
        proxmark::no_memory(),
    );
    mad::with_types(proxmark::template(name, schema, memory))
}

/// A map keyed by sector number, each entry holding `value` for key A and
/// key B. The key `32` is the advanced verification sector, outside the 16
/// sectors of the memory.
fn by_sector(map: &str, value: JsonSchema) -> JsonSchema {
    let keys = |type_name: &str| JsonSchema::object(Some(type_name), vec![("a", value.clone()), ("b", value.clone())]);
    JsonSchema {
        type_name: Some(map.to_string()),
        members: vec![("32".to_string(), std::sync::Arc::new(keys("advanced verification sector")))],
        rest: Some(std::sync::Arc::new(keys("sector"))),
        reading: None,
        comments: false,
    }
}

/// A 4-byte nonce, read as one number in hex, the way the recovery script
/// passes it on: `DC253E99` reads as 0xDC253E99.
fn nonce(type_name: &str) -> JsonSchema {
    proxmark::hex_sized(type_name, 4, T::hex_number(T::u32(Big)), &format!("{type_name} should be 4 bytes (8 hex digits)"))
}

/// The four parity error digits. The firmware sets digit N when the parity
/// bit received after byte N of `nt_enc` differs from the odd parity of that
/// byte, byte 0 being the first one received; `prepareJSON` writes digit 0
/// first.
fn parity_errors() -> JsonSchema {
    let digit = || T::UInt { bits: 4, endian: Big };
    let fields = ["nt_enc_byte_0", "nt_enc_byte_1", "nt_enc_byte_2", "nt_enc_byte_3"];
    let mut ty = T::structure("ParityErrors", fields.iter().map(|f| (*f, digit())).collect());
    for (i, f) in fields.iter().enumerate() {
        ty = ty
            .field_valid(f, Valid::Expr { expr: E::This.less_than(E::lit(2)), msg: Some("Parity error digit should be 0 or 1".into()) })
            .field_doc(f, &format!("1 when the parity bit the card sent after byte {i} of nt_enc is not the odd parity of that byte, 0 when it is. Byte 0 is the first two hex digits of nt_enc."));
    }
    proxmark::hex_sized("par_err", 2, ty, "par_err should be 2 bytes (4 hex digits)")
}
