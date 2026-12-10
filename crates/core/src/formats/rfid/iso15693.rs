//! ISO 15693 dumps: FileTypes `15693` (one `raw` string), `15693 v2` and `v3`
//! (4- and 8-byte blocks), `15693 v4` and `v5` (block size in
//! `Card.bytesperpage`).
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::Iso15693)
}

pub(super) fn memory_template(name: &str) -> Template {
    proxmark::stub_memory_template(name, Family::Iso15693)
}
