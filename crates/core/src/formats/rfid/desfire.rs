//! DESFire card images and key files: FileTypes `mfdes`, `mfdes v1` and
//! `mfdes v2`. None has one memory.
//!
//! A stub: the dump reads with the generic JSON and its memory as blocks of
//! the family's size, until this family's own template is written here. See
//! the list of what a family file provides in `mod.rs`.

use super::{proxmark, Family};
use crate::template::Template;

pub(super) fn template(name: &str) -> Template {
    proxmark::stub_template(name, Family::Desfire)
}
