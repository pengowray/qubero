//! NDEF messages read from any tag: FileType `ndef`. The memory is the
//! message, not the tag's memory.
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::Ndef)
}

pub(super) fn memory_template(name: &str) -> Template {
    proxmark::stub_memory_template(name, Family::Ndef)
}
