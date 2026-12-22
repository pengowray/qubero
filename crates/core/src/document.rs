//! A document: original source + piece table + add buffer + undo history.

use crate::piece::{AddBuffer, Piece, PieceTable, Src};
use crate::save::{save_plan, Run};
use crate::source::{Missing, Source};

pub struct Document<S: Source> {
    source: S,
    table: PieceTable,
    add: AddBuffer,
    undo: Vec<PieceTable>,
    redo: Vec<PieceTable>,
    /// While a batch is open, edits fold into one undo step.
    batching: bool,
    /// True until the batch's first edit, which is where its snapshot goes:
    /// opening a batch and changing nothing must not leave an undo step
    /// behind.
    batch_pending: bool,
}

impl<S: Source> Document<S> {
    pub fn new(source: S) -> Self {
        let table = PieceTable::new(source.len_bytes() * 8);
        Self { source, table, add: AddBuffer::default(), undo: vec![], redo: vec![], batching: false, batch_pending: false }
    }

    pub fn source(&self) -> &S {
        &self.source
    }
    pub fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }

    pub fn len_bits(&self) -> u64 {
        self.table.len_bits()
    }
    pub fn len_bytes(&self) -> u64 {
        self.table.len_bits().div_ceil(8)
    }
    pub fn piece_count(&self) -> usize {
        self.table.piece_count()
    }
    pub fn is_modified(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn snapshot(&mut self) {
        if self.batching && !self.batch_pending {
            // Already inside this batch: still a new edit, so redo is stale.
            self.redo.clear();
            return;
        }
        self.batch_pending = false;
        self.undo.push(self.table.clone());
        self.redo.clear();
    }

    /// Start folding edits into one undo step. Replacing every match is one
    /// thing the user did, and undoing it should be one thing too.
    pub fn begin_batch(&mut self) {
        if !self.batching {
            self.batching = true;
            self.batch_pending = true;
        }
    }

    /// Stop folding. A batch that changed nothing leaves no undo step.
    pub fn end_batch(&mut self) {
        self.batching = false;
        self.batch_pending = false;
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(t) => {
                self.redo.push(std::mem::replace(&mut self.table, t));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(t) => {
                self.undo.push(std::mem::replace(&mut self.table, t));
                true
            }
            None => false,
        }
    }

    pub fn insert_bits(&mut self, at: u64, data: &[u8], n: u64) {
        if n == 0 {
            return;
        }
        self.snapshot();
        self.fill_last_byte(at);
        let off = self.add.push_bits(data, n);
        self.table.insert(at, Piece { src: Src::Add, bit_off: off, bit_len: n });
    }

    /// Add zero bits up to `at`, when `at` is the end of a last byte that some
    /// of the bits are missing from. `len_bytes` counts that byte as a whole
    /// one, so a write at the end of the document can start after its last bit.
    fn fill_last_byte(&mut self, at: u64) {
        let len = self.table.len_bits();
        if at > len && at == len.next_multiple_of(8) {
            let off = self.add.push_bits(&[0], at - len);
            self.table.insert(len, Piece { src: Src::Add, bit_off: off, bit_len: at - len });
        }
    }

    /// Delete `n` bits at `at`, or as many as there are before the end. When
    /// the document's length is not a whole number of bytes, `len_bytes` rounds
    /// it up, so deleting its last byte asks for more bits than it has.
    pub fn delete_bits(&mut self, at: u64, n: u64) {
        let n = n.min(self.table.len_bits().saturating_sub(at));
        if n == 0 {
            return;
        }
        self.snapshot();
        self.table.delete(at, n);
    }

    /// Replace `n` bits at `at` with the first `n` bits of `data`. One undo step.
    /// Overwriting past the end extends the document.
    pub fn overwrite_bits(&mut self, at: u64, data: &[u8], n: u64) {
        self.overwrite_bits_inner(at, data, n, false);
    }

    /// Like `overwrite_bits`, but folds into the previous undo step (used when a
    /// single user action, such as typing the second hex digit of a byte, lands
    /// as two writes).
    pub fn amend_overwrite_bits(&mut self, at: u64, data: &[u8], n: u64) {
        self.overwrite_bits_inner(at, data, n, self.can_undo());
    }

    fn overwrite_bits_inner(&mut self, at: u64, data: &[u8], n: u64, amend: bool) {
        if n == 0 {
            return;
        }
        if amend {
            // Still a new edit from the user's point of view: redo history is stale.
            self.redo.clear();
        } else {
            self.snapshot();
        }
        self.fill_last_byte(at);
        let off = self.add.push_bits(data, n);
        let existing = n.min(self.table.len_bits().saturating_sub(at));
        self.table.delete(at, existing);
        self.table.insert(at, Piece { src: Src::Add, bit_off: off, bit_len: n });
    }

    /// Replace `old` bits at `at` with `n` bits of `data`, of any length: what
    /// follows moves. One undo step, even though it is a delete and an insert,
    /// because it is one thing the reader did.
    ///
    /// An overwrite is the same thing where the two lengths agree, and is
    /// cheaper and kinder to the memo, so it is what happens then.
    pub fn replace_bits(&mut self, at: u64, data: &[u8], n: u64, old: u64) {
        if n == old {
            self.overwrite_bits(at, data, n);
            return;
        }
        // A batch already open is the caller's, and closing it here would end
        // an undo step somebody else is still filling.
        let outer = self.batching;
        if !outer {
            self.begin_batch();
        }
        self.delete_bits(at, old);
        self.insert_bits(at, data, n);
        if !outer {
            self.end_batch();
        }
    }

    pub fn insert_bytes(&mut self, at_byte: u64, data: &[u8]) {
        self.insert_bits(at_byte * 8, data, data.len() as u64 * 8);
    }
    pub fn delete_bytes(&mut self, at_byte: u64, n: u64) {
        self.delete_bits(at_byte * 8, n * 8);
    }
    pub fn overwrite_bytes(&mut self, at_byte: u64, data: &[u8]) {
        self.overwrite_bits(at_byte * 8, data, data.len() as u64 * 8);
    }
    pub fn amend_overwrite_bytes(&mut self, at_byte: u64, data: &[u8]) {
        self.amend_overwrite_bits(at_byte * 8, data, data.len() as u64 * 8);
    }

    pub fn add_bytes(&self) -> &[u8] {
        self.add.bytes()
    }

    pub fn save_plan(&self) -> Vec<Run> {
        save_plan(&self.table)
    }

    /// The byte of the source where the `n_bits` of the document from bit
    /// `at_bits` start, when no edit touched them: they lie inside one piece
    /// of the original, and start on a byte of it. None when an edit inside
    /// them changed or added bits, or a bit-level insert before them moved
    /// them off a byte of the source.
    ///
    /// What lets something that reads a stretch later, with no document to
    /// hand, read it from the source instead of keeping a copy: see
    /// [`Source::share`].
    pub fn source_offset_of(&self, at_bits: u64, n_bits: u64) -> Option<u64> {
        let bit = self.table.orig_bit_of(at_bits, n_bits)?;
        (bit % 8 == 0).then_some(bit / 8)
    }

    pub fn read_bits(&self, at: u64, n: u64, out: &mut [u8]) -> Vec<Missing> {
        self.table.read_bits(&self.source, &self.add, at, n, out)
    }

    /// Whether a read here can give zeroes for bytes its source could not
    /// make: see [`Source::unreadable`].
    pub fn may_be_unreadable(&self) -> bool {
        self.source.may_be_unreadable()
    }

    /// The first stretch of document bits `at..at + n` that read as zeroes
    /// because the source could not make them, as bits of the document, and
    /// why. See [`Source::unreadable`].
    pub fn unreadable_bits(&self, at: u64, n: u64) -> Option<(std::ops::Range<u64>, String)> {
        if !self.source.may_be_unreadable() {
            return None;
        }
        self.table.unreadable_bits(&self.source, at, n)
    }

    /// Read bytes; the region past the end of the document is zero-filled.
    pub fn read_bytes(&self, at_byte: u64, out: &mut [u8]) -> Vec<Missing> {
        out.fill(0);
        let n = (out.len() as u64 * 8).min(self.len_bits().saturating_sub(at_byte * 8));
        if n == 0 {
            return vec![];
        }
        self.table.read_bits(&self.source, &self.add, at_byte * 8, n, out)
    }
}

/// A document is a source of bytes like any other, and reading it this way
/// reads what it says now rather than what the file on disk says. That is the
/// difference that matters to anything reading over the top of it: the text
/// view showing a line, or a template placed on the bytes an edit produced.
///
/// A document whose length is not a whole number of bytes reads its last byte
/// with the bits it does not have set to zero, which is what `read_bytes`
/// already does at the end of the file.
impl<S: Source> Source for Document<S> {
    fn len_bytes(&self) -> u64 {
        Document::len_bytes(self)
    }

    fn read_bytes(&self, offset: u64, out: &mut [u8]) -> Vec<Missing> {
        Document::read_bytes(self, offset, out)
    }

    fn resident_limit(&self) -> Option<u64> {
        self.source.resident_limit()
    }

    /// The chunks of the source under the bytes the document reads there
    /// now, through the edits.
    fn missing(&self, offset: u64, len: u64) -> Vec<Missing> {
        let n = len.saturating_mul(8).min(self.len_bits().saturating_sub(offset.saturating_mul(8)));
        self.table.missing_bits(&self.source, offset * 8, n)
    }

    fn may_be_unreadable(&self) -> bool {
        Document::may_be_unreadable(self)
    }

    /// What the source says of the bytes the document reads there now, as
    /// bytes of the document.
    fn unreadable(&self, offset: u64, len: u64) -> Option<crate::source::Unreadable> {
        let n = len.saturating_mul(8).min(self.len_bits().saturating_sub(offset.saturating_mul(8)));
        let (bits, why) = self.unreadable_bits(offset * 8, n)?;
        Some(crate::source::Unreadable { at: bits.start / 8, len: bits.end.div_ceil(8) - bits.start / 8, why })
    }

    fn unreadable_reads(&self) -> u64 {
        self.source.unreadable_reads()
    }

    /// What the source says, in the source's own offsets: a joined stream's
    /// tab is never edited, so those are the document's too.
    fn last_unreadable(&self) -> Option<crate::source::Unreadable> {
        self.source.last_unreadable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemSource;

    fn all(d: &Document<MemSource>) -> Vec<u8> {
        let mut out = vec![0; d.len_bytes() as usize];
        d.read_bytes(0, &mut out);
        out
    }

    #[test]
    fn overwrite_then_undo_redo() {
        let mut d = Document::new(MemSource(b"abcdef".to_vec()));
        d.overwrite_bytes(2, b"XY");
        assert_eq!(all(&d), b"abXYef");
        assert!(d.undo());
        assert_eq!(all(&d), b"abcdef");
        assert!(d.redo());
        assert_eq!(all(&d), b"abXYef");
    }

    /// Three bytes with one bit deleted are 23 bits, which count as 3 bytes.
    fn one_bit_short() -> Document<MemSource> {
        let mut d = Document::new(MemSource(vec![0xff; 3]));
        d.delete_bits(0, 1);
        assert_eq!((d.len_bits(), d.len_bytes()), (23, 3));
        d
    }

    #[test]
    fn deleting_a_last_byte_with_missing_bits_deletes_the_bits_it_has() {
        let mut d = one_bit_short();
        d.delete_bytes(2, 1);
        assert_eq!(all(&d), [0xff, 0xff]);
        assert!(d.undo());
        assert_eq!(d.len_bits(), 23);
        d.delete_bytes(0, 3);
        assert_eq!(d.len_bits(), 0);
    }

    #[test]
    fn deleting_past_the_end_changes_nothing() {
        let mut d = Document::new(MemSource(b"ab".to_vec()));
        d.delete_bytes(2, 1);
        assert_eq!(all(&d), b"ab");
        assert!(!d.can_undo());
    }

    #[test]
    fn writing_after_a_last_byte_with_missing_bits_fills_it_with_zeros() {
        for overwrite in [true, false] {
            let mut d = one_bit_short();
            if overwrite {
                d.overwrite_bytes(3, b"X");
            } else {
                d.insert_bytes(3, b"X");
            }
            assert_eq!(all(&d), [0xff, 0xff, 0xfe, b'X']);
            assert!(d.undo());
            assert_eq!(d.len_bits(), 23);
        }
    }

    #[test]
    fn amend_folds_into_previous_undo_step() {
        let mut d = Document::new(MemSource(b"abcd".to_vec()));
        d.overwrite_bytes(1, b"X");
        d.amend_overwrite_bytes(1, b"Y");
        assert_eq!(all(&d), b"aYcd");
        assert!(d.undo());
        assert_eq!(all(&d), b"abcd");
        assert!(!d.can_undo());
        // An amend after an undo must invalidate redo like any other edit.
        d.overwrite_bytes(0, b"Q");
        d.undo();
        assert!(d.can_redo());
        d.overwrite_bytes(3, b"Z");
        d.amend_overwrite_bytes(3, b"W");
        assert!(!d.can_redo());
        assert_eq!(all(&d), b"abcW");
    }

    /// Where a stretch of the document is in the source: the same place in a
    /// document no edit touched, moved by an insert or delete before it, and
    /// nowhere once an edit is inside it, once it crosses from one piece of
    /// the original into another, or once a bit-level insert before it moves
    /// it off a byte of the source.
    #[test]
    fn a_stretch_no_edit_touched_says_where_it_is_in_the_source() {
        let mut d = Document::new(MemSource((0..64u8).collect()));
        assert_eq!(d.source_offset_of(10 * 8, 20 * 8), Some(10));
        assert_eq!(d.source_offset_of(0, 64 * 8), Some(0));
        assert_eq!(d.source_offset_of(60 * 8, 5 * 8), None, "past the end");
        // Not on a byte of the source.
        assert_eq!(d.source_offset_of(10 * 8 + 3, 8), None);

        // Three bytes inserted before the stretch move it on by three.
        d.insert_bytes(2, b"abc");
        assert_eq!(d.source_offset_of(13 * 8, 20 * 8), Some(10));
        // A deleted byte before it moves it back by one.
        d.delete_bytes(0, 1);
        assert_eq!(d.source_offset_of(12 * 8, 20 * 8), Some(10));
        // The inserted bytes are in no piece of the original.
        assert_eq!(d.source_offset_of(8, 3 * 8), None);
        // An overwrite inside the stretch, and the stretch crossing the edit.
        d.overwrite_bytes(20, b"Z");
        assert_eq!(d.source_offset_of(12 * 8, 20 * 8), None);
        assert_eq!(d.source_offset_of(12 * 8, 8 * 8), Some(10), "the stretch before the overwrite");
        assert_eq!(d.source_offset_of(21 * 8, 4 * 8), Some(19), "the stretch after it");

        // Three bits inserted before the stretch: it still lies in one
        // piece, but a stretch on a byte of the document is now three bits
        // short of a byte of the source.
        let mut d = Document::new(MemSource((0..64u8).collect()));
        d.insert_bits(8, &[0xa0], 3);
        assert_eq!(d.source_offset_of(10 * 8, 20 * 8), None);
        assert_eq!(d.source_offset_of(10 * 8 + 3, 20 * 8), Some(10));
        // And five bits more make a byte again.
        d.insert_bits(8, &[0x1f], 5);
        assert_eq!(d.source_offset_of(11 * 8, 20 * 8), Some(10));
    }

    #[test]
    fn read_past_end_is_zero_filled() {
        let d = Document::new(MemSource(b"ab".to_vec()));
        let mut out = [0xFFu8; 4];
        d.read_bytes(1, &mut out);
        assert_eq!(out, [b'b', 0, 0, 0]);
    }

    #[test]
    fn random_edits_match_vec_model() {
        let mut model: Vec<u8> = (0..64u8).collect();
        let mut d = Document::new(MemSource(model.clone()));
        let mut seed = 12345u64;
        let mut rnd = |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m
        };
        for _ in 0..500 {
            let len = model.len() as u64;
            match rnd(3) {
                0 => {
                    let at = rnd(len + 1);
                    let v = rnd(256) as u8;
                    model.insert(at as usize, v);
                    d.insert_bytes(at, &[v]);
                }
                1 if len > 0 => {
                    let at = rnd(len);
                    model.remove(at as usize);
                    d.delete_bytes(at, 1);
                }
                _ if len > 0 => {
                    let at = rnd(len);
                    let v = rnd(256) as u8;
                    model[at as usize] = v;
                    d.overwrite_bytes(at, &[v]);
                }
                _ => {}
            }
            assert_eq!(all(&d), model);
        }
    }

    #[test]
    fn random_bit_edits_match_bit_model() {
        // Model the document as a Vec<bool>.
        let orig: Vec<u8> = (0..32u8).map(|i| i.wrapping_mul(37)).collect();
        let mut model: Vec<bool> =
            orig.iter().flat_map(|b| (0..8).map(move |i| (b >> (7 - i)) & 1 == 1)).collect();
        let mut d = Document::new(MemSource(orig));
        let mut seed = 999u64;
        let mut rnd = |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m
        };
        for _ in 0..300 {
            let len = model.len() as u64;
            let n = rnd(13) + 1;
            let data: Vec<u8> = (0..2).map(|_| rnd(256) as u8).collect();
            let bits: Vec<bool> = (0..n).map(|i| (data[(i / 8) as usize] >> (7 - i % 8)) & 1 == 1).collect();
            match rnd(2) {
                0 => {
                    let at = rnd(len + 1);
                    model.splice(at as usize..at as usize, bits);
                    d.insert_bits(at, &data, n);
                }
                _ if len > n => {
                    let at = rnd(len - n);
                    model.drain(at as usize..(at + n) as usize);
                    d.delete_bits(at, n);
                }
                _ => {}
            }
            let mut out = vec![0u8; model.len().div_ceil(8)];
            d.read_bits(0, model.len() as u64, &mut out);
            let got: Vec<bool> = (0..model.len()).map(|i| (out[i / 8] >> (7 - i % 8)) & 1 == 1).collect();
            assert_eq!(got, model);
        }
    }
}
