//! ST25TB and SRx dumps, through ISO 14443-B: FileTypes `14b` (one `raw`
//! string) and `14b v2` (4-byte blocks, the last entry the system block
//! 0xFF).
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::St25tb)
}

pub(super) fn memory_template(name: &str) -> Template {
    proxmark::stub_memory_template(name, Family::St25tb)
}
