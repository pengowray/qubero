//! What a field holding a whole file calls that file. See
//! [`crate::template::Field::holds`].
//!
//! The name is what lets a stream be recognised by its extension when its
//! bytes do not say what it is: a Rubin alert inside `<id>.avro.gz` starts
//! with a zero and a schema number, which is no signature, and is an alert
//! only because something calls it `.avro`. It is also what a tab over the
//! stream is called.

use std::sync::Arc;

use super::*;
use crate::template::HeldName;

/// What a stream holding a whole file calls that file, and where the name
/// came from. See [`Evaluator::held_name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The name, without the directories an archive filed it under.
    pub text: String,
    pub source: HeldSource,
}

/// Where a [`Held`] name came from, so that a reader can be told: a name the
/// file wrote down is a fact about the file, and one made from the outer
/// file's name is a guess about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldSource {
    /// Read out of the file. `label` is the field it was read from as the
    /// template's text writes it: `members[0].name`, or `name` for a field
    /// beside the stream.
    Field { label: String },
    /// The name of the document being read, with `suffix` at its end replaced
    /// by `with`: `x.avro.gz` with `.gz` replaced by nothing.
    DocName { suffix: String, with: String },
}

impl Evaluator {
    /// Say what the document being read is called, for the streams inside it
    /// that take their name from it. See
    /// [`crate::template::HeldName::outer_minus`].
    ///
    /// Throws away everything worked out so far, since a stream may open as a
    /// different format under another name, and a stream already open was
    /// opened as what it was called before.
    pub fn set_doc_name(&mut self, name: Option<&str>) {
        self.doc_name = name.map(Arc::from);
        self.invalidate();
    }

    /// What the document being read is called, when the caller said.
    pub fn doc_name(&self) -> Option<&str> {
        self.doc_name.as_deref()
    }

    /// What the file the stream at `path` holds is called, when its template
    /// says where to find out and the answer is not empty. Nothing for a field
    /// whose template says nothing about it, which is nearly all of them.
    ///
    /// Read from the file first, when the declaration's guard allows (see
    /// [`crate::template::HeldName::when`]), and then made from the
    /// document's own name, for a stream that is the whole document's
    /// contents: a gzip that kept no name holds whatever the `.gz` was called
    /// without the `.gz`.
    ///
    /// Bytes still on their way, and a go that ran out, are handed back to be
    /// asked again rather than taken for a name that is not there: a stream
    /// opened as nameless bytes stays open as that.
    #[cold]
    #[inline(never)]
    pub fn held_name<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<Option<Held>> {
        self.resolve(doc, path)?;
        let Some((field, held)) = self.held_decl(path) else { return Ok(None) };
        let here = self.memo.get(field).map(|r| (r.offset, r.limit));
        // A guard that cannot be worked out counts as zero: the name is then
        // made from the document's name, as it is when `from` cannot be read.
        let read_from = match &held.when {
            None => true,
            Some(when) => match self.eval_expr_at(doc, field, when, here) {
                Ok(v) => v != 0,
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => false,
            },
        };
        if let Some(from) = held.from.as_ref().filter(|_| read_from) {
            match self.text_at(doc, field, from, here) {
                Ok(text) => {
                    if let Some(text) = leaf_name(&text) {
                        let label = crate::template_text::expr(from);
                        return Ok(Some(Held { text, source: HeldSource::Field { label } }));
                    }
                }
                Err(e) if e.interrupted() => return Err(e),
                Err(_) => {}
            }
        }
        // The document's name is about the document, so only a field of the
        // structure the document is read as stands for what it holds.
        if field.len() != 1 {
            return Ok(None);
        }
        let Some(name) = self.doc_name.as_deref() else { return Ok(None) };
        Ok(without_suffix(name, &held.outer_minus))
    }

    /// The field whose declaration says what the stream at `path` holds, and
    /// what it says. A property of the parent's declaration, the way
    /// [`crate::template::Field::name_from`] is.
    ///
    /// A stream that a field points to rather than is, as `decoded` in a
    /// bzip2 file is, has the pointer for its parent, and the declaration is
    /// on the field that holds the pointer.
    pub(super) fn held_decl<'p>(&self, path: &'p [usize]) -> Option<(&'p [usize], Arc<HeldName>)> {
        let mut field = path;
        loop {
            let (&idx, parent) = field.split_last()?;
            match &self.memo.get(parent)?.ty {
                Ty::Struct(s) => return Some((field, s.fields.get(idx)?.holds.clone()?)),
                Ty::At { .. } => field = parent,
                _ => return None,
            }
        }
    }
}

/// The last part of a path an archive filed something under, which is what it
/// is called: `alerts/2025/x.avro` is `x.avro`. Nothing when that part is
/// empty, as it is for a directory's entry.
fn leaf_name(text: &str) -> Option<String> {
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let leaf = text.rsplit(['/', '\\']).next()?.trim();
    (!leaf.is_empty()).then(|| leaf.to_string())
}

/// `name` with the first of `suffixes` it ends with replaced, compared without
/// regard to case. Nothing when it ends with none of them, or is only the
/// suffix: a file called `.gz` says nothing about what it held.
fn without_suffix(name: &str, suffixes: &[(Arc<str>, Arc<str>)]) -> Option<Held> {
    let name = leaf_name(name)?;
    suffixes.iter().find_map(|(suffix, with)| {
        let cut = name.len().checked_sub(suffix.len()).filter(|&cut| cut > 0)?;
        let tail = name.get(cut..)?;
        if !tail.eq_ignore_ascii_case(suffix) {
            return None;
        }
        Some(Held {
            text: format!("{}{with}", &name[..cut]),
            source: HeldSource::DocName { suffix: tail.to_string(), with: with.to_string() },
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(pairs: &[(&str, &str)]) -> Vec<(Arc<str>, Arc<str>)> {
        pairs.iter().map(|&(s, w)| (Arc::from(s), Arc::from(w))).collect()
    }

    #[test]
    fn a_suffix_is_taken_off_whatever_its_case() {
        let t = table(&[(".gz", ""), (".tgz", ".tar")]);
        assert_eq!(without_suffix("x.avro.gz", &t).unwrap().text, "x.avro");
        assert_eq!(without_suffix("X.AVRO.GZ", &t).unwrap().text, "X.AVRO");
        let tar = without_suffix("site.TGZ", &t).unwrap();
        assert_eq!(tar.text, "site.tar");
        assert_eq!(tar.source, HeldSource::DocName { suffix: ".TGZ".into(), with: ".tar".into() });
        assert_eq!(without_suffix("x.avro", &t), None);
        assert_eq!(without_suffix(".gz", &t), None, "a name that is only the suffix names nothing");
    }

    #[test]
    fn a_name_keeps_only_what_follows_its_last_separator() {
        assert_eq!(leaf_name("alerts/2025/x.avro").as_deref(), Some("x.avro"));
        assert_eq!(leaf_name("C:\\data\\x.tga\0\0").as_deref(), Some("x.tga"));
        assert_eq!(leaf_name("dir/"), None);
        assert_eq!(leaf_name("\0\0\0"), None);
    }
}
