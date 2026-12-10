//! FM11RF08S nonce captures: FileTypes `fm11rf08s_nonces` and
//! `fm11rf08s_nonces_with_data`, the second with a MIFARE Classic 1K memory,
//! which `rfid-mfc-memory` reads on its own.
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::Fm11rf08s)
}
