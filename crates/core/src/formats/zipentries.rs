//! The entries of a ZIP archive, for a [`SchemaBuilder`](crate::template::SchemaBuilder)
//! that places what an entry holds.
//!
//! A folder opened in Qubero is a ZIP of its files, and a template for a folder
//! has the archive's records first and then the files it reads, at the bytes the
//! records say they are at. Which entry is which file is written in the archive,
//! so the builder of those files walks the records with [`entries`].

use crate::eval::{Descriptions, R};

/// A local file record's signature.
const LOCAL: i128 = 0x0403_4b50;

/// One entry of the archive, as far as placing it needs.
pub(crate) struct Entry {
    /// The folder part of the entry's name, with forward slashes and no slash
    /// at the end, and the part after it.
    pub(crate) dir: String,
    pub(crate) leaf: String,
    pub(crate) method: i128,
    pub(crate) flags: i128,
    /// Where the entry's data starts in the archive, and how many bytes of the
    /// archive it takes.
    pub(crate) at: i128,
    pub(crate) len: i128,
    /// What the header says the file unpacks to: nought for an entry whose
    /// writer did not know yet and wrote the sizes after the data.
    pub(crate) unpacked: i128,
    pub(crate) record: Vec<usize>,
}

impl Entry {
    /// Which record of the archive this is.
    pub(crate) fn index(&self) -> usize {
        self.record.last().copied().unwrap_or(0)
    }

    pub(crate) fn stored(&self) -> bool {
        self.method == 0
    }

    pub(crate) fn encrypted(&self) -> bool {
        self.flags & 1 != 0
    }
}

/// Every local file record among the records the schema node's table walks to,
/// in the archive's order.
pub(crate) fn entries(table: &mut dyn Descriptions) -> R<Vec<Entry>> {
    let records = table.records()?;
    entries_of(table, records)
}

/// Every local file record among `records`, for a schema node whose table
/// walks to something else.
pub(crate) fn entries_of(table: &mut dyn Descriptions, records: Vec<Vec<usize>>) -> R<Vec<Entry>> {
    let mut out = Vec::new();
    for record in records {
        let Some(signature) = table.find(&record, &["signature"])? else { continue };
        if table.int(&signature)? != Some(LOCAL) {
            continue;
        }
        let Some(body) = table.find(&record, &["body"])? else { continue };
        let (Some(name), Some(method), Some(flags), Some(size), Some(unpacked), Some(extra)) = (
            table.find(&body, &["name"])?,
            table.find(&body, &["compression"])?,
            table.find(&body, &["flags"])?,
            table.find(&body, &["data_size"])?,
            table.find(&body, &["unpacked_size"])?,
            table.find(&body, &["extra"])?,
        ) else {
            continue;
        };
        let name = table.text(&name)?.replace('\\', "/");
        let method = table.int(&method)?.unwrap_or(-1);
        let flags = table.int(&flags)?.unwrap_or(0);
        let len = table.int(&size)?.unwrap_or(0);
        let unpacked = table.int(&unpacked)?.unwrap_or(0);
        let extra = table.node(&extra)?;
        if extra.space != 0 {
            continue;
        }
        let at = ((extra.offset_bits + extra.size_bits) / 8) as i128;
        let (dir, leaf) = match name.rfind('/') {
            Some(i) => (name[..i].to_string(), name[i + 1..].to_string()),
            None => (String::new(), name),
        };
        out.push(Entry { dir, leaf, method, flags, at, len, unpacked, record });
    }
    Ok(out)
}
