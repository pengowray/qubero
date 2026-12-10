//! T5577 and T5555 dumps: FileTypes `t55x7` and `t5555`.
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::T55xx)
}

pub(super) fn memory_template(name: &str) -> Template {
    proxmark::stub_memory_template(name, Family::T55xx)
}
