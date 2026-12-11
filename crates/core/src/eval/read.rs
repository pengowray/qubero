//! Turning bytes into values: how far a field runs, and what it says.

use super::*;

/// How far into a scanned field the value starts: any byte in `skip`, and a
/// comment running from one byte to another when the format has them. Kept in
/// one place because two callers need the same answer, one measuring the field
/// and one saying where inside it the value sits, and an answer that differed
/// between them would put the value in the wrong place.
///
/// The one place they can still differ is a comment longer than the 4096 bytes
/// an editable field is read up to: the measuring reads on, the placing stops,
/// and the value lands short. Nothing writes a comment that long.
#[derive(Default, Clone, Copy)]
pub(super) struct Skipping {
    in_comment: bool,
}

impl Skipping {
    /// Whether this byte is still part of the run before the value. The byte
    /// that ends a comment belongs to it, and what follows may be more
    /// separators, so this keeps its state between calls and across the blocks
    /// a long field is read in.
    fn steps_over(&mut self, b: u8, skip: &[u8], comment: Option<(u8, u8)>) -> bool {
        if self.in_comment {
            if comment.is_some_and(|(_, end)| b == end) {
                self.in_comment = false;
            }
            return true;
        }
        if comment.is_some_and(|(start, _)| b == start) {
            self.in_comment = true;
            return true;
        }
        skip.contains(&b)
    }
}

/// The number a zigzagged one holds: the bottom bit is the sign and the bits
/// above it are the magnitude, so the values run 0, -1, 1, -2, 2. See
/// [`crate::template::Ty::Zigzag`].
///
/// Written the arithmetic way rather than with a shift and an exclusive or,
/// because the value arrives as a `u128` and the magnitude of the most
/// negative 64-bit number does not fit back into an `i128` the other way
/// round. It does this way: the halves are subtracted, not negated.
pub(super) fn unzigzag(v: u128) -> i128 {
    let half = (v >> 1) as i128;
    if v & 1 == 1 { -half - 1 } else { half }
}

/// `size` bits of `buf` from bit `start`, written out as noughts and ones in
/// the order they were read.
///
/// Apart from the reading so that the one thing that can silently be wrong can
/// be checked against a buffer written by hand. `lsb_first` is the decoder's
/// convention: with it, bit `i` is `buf[i / 8] >> (i % 8)`, the bottom of a
/// byte first, which is deflate's; without it, the top of a byte first, which
/// is Qubero's own and LHA's. The two give different strings over the same
/// bits, and both look like Huffman codes.
fn code_string(buf: &[u8], start: usize, size: usize, lsb_first: bool) -> String {
    let mut out = String::with_capacity(size);
    for k in 0..size {
        let i = start + k;
        let bit = if lsb_first { buf[i / 8] >> (i % 8) } else { buf[i / 8] >> (7 - i % 8) };
        out.push(if bit & 1 == 1 { '1' } else { '0' });
    }
    out
}

/// Index of `term` in `hay`, aligned to whole units of its length.
pub(super) fn find_unit(hay: &[u8], term: &[u8]) -> Option<usize> {
    let unit = term.len();
    (0..hay.len().saturating_sub(unit - 1)).step_by(unit).find(|i| hay[*i..*i + unit] == *term)
}

impl Evaluator {
    pub(super) fn read<S: Source>(&self, doc: &Document<S>, r: &Resolved, at: u64, n: u64) -> R<Vec<u8>> {
        if at.checked_add(n).is_none_or(|end| end > r.limit) {
            return fail("field extends beyond its parent");
        }
        if r.lsb {
            return self.read_low_bit_first(doc, r.space, at, n);
        }
        self.read_in(doc, r.space, at, n)
    }

    /// The bits of a number read low bit first, laid out for the decoder of
    /// its type: see [`crate::decode::gather_lsb`]. `at` counts each byte's
    /// bits from the bottom, so the bytes read are the ones the count touches.
    #[cold]
    #[inline(never)]
    fn read_low_bit_first<S: Source>(&self, doc: &Document<S>, space: u32, at: u64, n: u64) -> R<Vec<u8>> {
        let skip = at % 8;
        let raw = self.read_in(doc, space, at - skip, (skip + n).div_ceil(8) * 8)?;
        Ok(gather_lsb(&raw, skip as u32, n as u32))
    }

    /// Bytes of whichever space `space` names, with no node to bound them.
    ///
    /// Every read in the evaluator ends up here, which is what keeps the file
    /// and a decoded stream from leaking into one another: a peek, a scan for
    /// a terminator and a field's own bytes all ask the same question, and one
    /// of them going straight to the document would read the file at an offset
    /// that means something else entirely.
    ///
    /// A decoded stream held whole is in memory, so it never answers
    /// `Pending`. One read through an index reads its compressed run as it
    /// goes, and answers `Pending` with the chunks of the file that run is
    /// missing: see [`read_indexed`]. A stitched one is read from
    /// its parts, and a stored part in the file may: see
    /// [`Evaluator::read_stitched`].
    pub(super) fn read_in<S: Source>(&self, doc: &Document<S>, space: u32, at: u64, n: u64) -> R<Vec<u8>> {
        if let Some(stitch) = self.spaces.stitch(space) {
            return self.read_stitched(doc, stitch, at, n);
        }
        if let Some(index) = self.spaces.lazy(space) {
            return read_indexed(index, at, n);
        }
        let mut buf = vec![0u8; bytes_for(n)];
        if space != 0 {
            let Some(src) = self.spaces.buf(space) else { return fail("this stream is no longer open") };
            if at + n > src.len() as u64 * 8 {
                return fail("field extends beyond the end of the decoded stream");
            }
            if !self.spaces.unknown_in(space).is_empty() {
                self.known(space, at, n)?;
            }
            crate::bits::copy_bits(src, at, &mut buf, 0, n);
            return Ok(buf);
        }
        let missing = doc.read_bits(at, n, &mut buf);
        if missing.is_empty() {
            if doc.may_be_unreadable() {
                return read_or_unreadable(doc, at, n, buf);
            }
            return Ok(buf);
        }
        // A read longer than the file's source keeps can never find all its
        // chunks there at once: every chunk fed for it pushes out one it
        // needs, and asking again would ask for those for ever.
        let needed = (at + n).div_ceil(8) - at / 8;
        match doc.resident_limit() {
            Some(limit) if needed > limit => too_much_at_once(needed, limit),
            _ => Err(EvalError::Pending(missing)),
        }
    }

    /// Fails when one of the bytes a read of `n` bits at bit `at` of `space`
    /// reaches is in a hole, with why.
    #[cold]
    #[inline(never)]
    fn known(&self, space: u32, at: u64, n: u64) -> R<()> {
        match self.spaces.hole_in(space, at / 8, (at + n).div_ceil(8) - at / 8) {
            Some(hole) if n > 0 => Err(EvalError::Failed(hole.why)),
            _ => Ok(()),
        }
    }

    /// How many bytes of the file a read of `n` bits at bit `at` of `space`
    /// needs at once. For the file, the bytes the read covers. For a space
    /// read through an index, the bytes the read covers too: each span it
    /// reaches is decoded from compressed bytes of the file read as it goes,
    /// and kept in a cache that holds only so many. For a stitched space, the
    /// bytes of the file its stored parts give the read, which
    /// [`Self::read_stitched`] reads one after another in the same call.
    /// Nothing for a space whose bytes are in memory, and nothing for a
    /// packed part, which is unpacked by a read of its own and kept once it
    /// is. What decides whether a whole run is read a window at a time:
    /// see [`Self::gathers`].
    pub(super) fn file_bytes_at_once(&self, space: u32, at: u64, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        if space == 0 || self.spaces.lazy(space).is_some() {
            return (at + n).div_ceil(8) - at / 8;
        }
        let Some(stitch) = self.spaces.stitch(space) else { return 0 };
        let (first, last) = (at / 8, (at + n).div_ceil(8));
        let mut total = 0;
        let from = stitch.parts.partition_point(|p| p.start + p.len <= first);
        for part in stitch.parts[from..].iter().take_while(|p| p.start < last) {
            if let super::space::PartSource::Stored { space, at_bits } = part.source {
                let start = first.max(part.start) - part.start;
                let end = last.min(part.start + part.len) - part.start;
                total += self.file_bytes_at_once(space, at_bits + start * 8, end.saturating_sub(start) * 8);
            }
        }
        total
    }

    /// Where the value sits inside a text field, and how the bytes read.
    ///
    /// A byte-order mark belongs to the field but not to the value, and the
    /// padding or terminator ends it. Everything is measured in whole code
    /// units, so UTF-16LE text does not stop at the first zero byte of "H".
    pub(super) fn str_span<S: Source>(&self, doc: &Document<S>, r: &Resolved, size: u64) -> R<Option<StrSpan>> {
        // Digits are text as far as measuring goes: what a scanned field
        // stepped over is not part of the number either.
        let (len, enc) = match &r.ty {
            Ty::Str { len, enc } => (len, enc.clone()),
            Ty::TextInt { len, .. } => (len, Encoding::Ascii),
            _ => return Ok(None),
        };
        let enc = &enc;
        let n = size / 8;
        let cap = n.min(crate::encode::EDIT_LIMIT_BYTES);
        let bytes = if cap == 0 { Vec::new() } else { self.read(doc, r, r.offset, cap * 8)? };
        let (settled, bom, note) = text::settle(enc, &bytes);
        let bom = (bom as u64).min(cap);
        let body = &bytes[bom as usize..];
        let unit = settled.unit();
        let rest = cap - bom;
        // `skipped` is what sits before the value and is not part of it: the
        // separators a scanned field stepped over, on top of any byte-order
        // mark.
        let mut skipped = 0u64;
        // Only the first 4 KB is read, which is all anything shows or edits.
        // A field longer than that still says how long its value is: a
        // 50 KB ASDF tree is 50 KB, not 4 KB.
        let more = n > cap;
        let (text_len, dirty) = match len {
            StrLen::Fixed(_) if more => (n - bom, false),
            StrLen::Fixed(_) => (rest, false),
            // The field is the separators, the value and the byte that ends
            // it. The sizing pass measured all three when the field measured
            // itself; inside a window of fixed width the field is the window,
            // and the value still ends at the first ending byte, not one short
            // of the window: a tar checksum is six digits, a zero and a space
            // in eight bytes.
            StrLen::Scan { skip, ends, comment } => {
                let mut over = Skipping::default();
                skipped = body.iter().take_while(|b| over.steps_over(**b, skip, *comment)).count() as u64;
                let after = &body[(skipped as usize).min(body.len())..];
                let value = match after.iter().position(|b| ends.contains(b)) {
                    Some(i) => i as u64,
                    None => rest.saturating_sub(skipped).saturating_sub(1),
                };
                (value, true)
            }
            StrLen::Padded { pad, .. } => {
                let term = text::unit_bytes(settled, *pad);
                match find_unit(body, &term) {
                    None => (rest, false),
                    Some(i) => {
                        let tail = &body[i..];
                        // Anything in the padding that is not padding would be
                        // lost by writing back only what is shown.
                        let dirty = !tail.chunks(unit).all(|u| u == term);
                        (i as u64, dirty)
                    }
                }
            }
            StrLen::Terminated { end, .. } => {
                let term = text::unit_bytes(settled, *end);
                match find_unit(body, &term) {
                    Some(i) => (i as u64, false),
                    // Past what was read. The sizing pass ended the field at
                    // its terminator or at the end of its room, so the last
                    // unit says which.
                    None if more => {
                        let u = term.len() as u64;
                        let last = self.read(doc, r, r.offset + (n - u) * 8, u * 8)?;
                        (if last == term { n - bom - u } else { n - bom }, true)
                    }
                    // No terminator to write back, so this one is read-only.
                    None => (rest, true),
                }
            }
        };
        Ok(Some(StrSpan { start: bom + skipped, len: text_len, settled, dirty, note }))
    }

    /// Where a field's value sits, whether the bytes fit the encoding, and how
    /// the encoding was decided. Everything a node needs beyond its value.
    #[allow(clippy::type_complexity)]
    pub(super) fn reading<S: Source>(&self, doc: &Document<S>, r: &Resolved, size: u64) -> R<((u64, u64), bool, Option<String>)> {
        let Some(span) = self.str_span(doc, r, size)? else { return Ok(((r.offset, size / 8), false, None)) };
        let shown = span.len.min(crate::encode::EDIT_LIMIT_BYTES);
        let bytes = self.read(doc, r, r.offset + span.start * 8, shown * 8)?;
        let (_, lossy) = text::decode_settled(span.settled, &bytes);
        let note = if lossy {
            Some(format!(
                "Not valid {}; the bad bytes show as \u{fffd}. Edit it in the hex view.",
                span.settled.name()
            ))
        } else {
            span.note
        };
        Ok(((r.offset + span.start * 8, span.len), lossy, note))
    }

    /// A padded text field shows only what is before its first pad byte. If the
    /// rest is not all padding, writing back what is shown would drop bytes the
    /// reader never saw, so such a field is not editable here.
    pub(super) fn padding_is_clean<S: Source>(&self, doc: &Document<S>, r: &Resolved, size: u64) -> R<bool> {
        if size > crate::encode::EDIT_LIMIT_BYTES * 8 {
            return Ok(true); // too long to edit anyway
        }
        Ok(!self.str_span(doc, r, size)?.map(|s| s.dirty).unwrap_or(false))
    }

    /// How a text field reads before its length is known: the encoding the
    /// scanner should step in, and the bytes any byte-order mark takes.
    pub(super) fn str_head<S: Source>(&self, doc: &Document<S>, r: &Resolved, enc: &Encoding) -> R<(Settled, u64)> {
        let want = 4u64.min((r.limit - r.offset) / 8);
        let head = if want == 0 { Vec::new() } else { self.read(doc, r, r.offset, want * 8)? };
        let (settled, bom, _) = text::settle(enc, &head);
        Ok((settled, bom as u64))
    }

    /// Scan for the terminator, whole code units at a time, and return the
    /// bytes of text and the bytes of the whole field. Read in blocks: a long
    /// string should not be one call per unit.
    pub(super) fn read_terminated<S: Source>(&self, doc: &Document<S>, r: &Resolved, term: &[u8], bom: u64) -> R<(u64, u64)> {
        const BLOCK: u64 = 256;
        /// A file with no terminator in it must fail rather than walk to the end.
        const CAP: u64 = 64 * 1024;
        let unit = term.len() as u64;
        let start = r.offset + bom * 8;
        let stop = r.limit.min(start + CAP * 8);
        let mut at = start;
        let mut text_bytes = 0u64;
        while at < stop {
            let mut n = BLOCK.min((stop - at) / 8);
            n -= n % unit;
            if n == 0 {
                break;
            }
            let block = self.read(doc, r, at, n * 8)?;
            for i in (0..block.len()).step_by(unit as usize) {
                if block[i..i + unit as usize] == *term {
                    let len = text_bytes + i as u64;
                    return Ok((len, bom + len + unit));
                }
            }
            text_bytes += n;
            at += n * 8;
        }
        fail(format!("no 0x{:02x} terminator within {} bytes", term[0], (stop - start) / 8))
    }

    /// A field that steps over a run of separators and then reads up to the
    /// next one. Answers how much of it is the value and how long the whole
    /// field is, the terminator included.
    ///
    /// A run of separators with nothing after it is a value of no bytes, which
    /// is what a header with two spaces between its numbers writes and what
    /// the field before it has already stepped over. Running out of container
    /// without meeting a separator is an error, the same answer a terminated
    /// field gives: the number is not finished, so there is no number.
    pub(super) fn read_scan<S: Source>(
        &self,
        doc: &Document<S>,
        r: &Resolved,
        skip: &[u8],
        ends: &[u8],
        comment: Option<(u8, u8)>,
    ) -> R<(u64, u64)> {
        const BLOCK: u64 = 256;
        /// A field with no separator in it must fail rather than walk to the end.
        const CAP: u64 = 64 * 1024;
        let stop = r.limit.min(r.offset + CAP * 8);
        let mut at = r.offset;
        let (mut skipped, mut seen) = (0u64, 0u64);
        let mut skipping = true;
        let mut over = Skipping::default();
        while at < stop {
            let n = BLOCK.min((stop - at) / 8);
            if n == 0 {
                break;
            }
            let block = self.read(doc, r, at, n * 8)?;
            for (i, b) in block.iter().enumerate() {
                if skipping && over.steps_over(*b, skip, comment) {
                    skipped += 1;
                    continue;
                }
                skipping = false;
                if ends.contains(b) {
                    let len = seen + i as u64 - skipped;
                    return Ok((len, skipped + len + 1));
                }
            }
            seen += n;
            at += n * 8;
        }
        fail(format!("no separator within {} bytes", (stop - r.offset) / 8))
    }

    pub(super) fn read_leb<S: Source>(&self, doc: &Document<S>, r: &Resolved) -> R<(u128, u64)> {
        let mut value: u128 = 0;
        let mut shift = 0;
        for i in 0..10u64 {
            let b = self.read(doc, r, r.offset + i * 8, 8)?[0];
            value |= ((b & 0x7f) as u128) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                if let Ty::Leb128 { signed: true } = r.ty.base() {
                    if b & 0x40 != 0 {
                        let v = value as i128 - (1i128 << shift);
                        return Ok((v as u128, i + 1));
                    }
                }
                return Ok((value, i + 1));
            }
        }
        fail("LEB128 longer than 10 bytes")
    }

    /// The instruction at the front of this field, decoded. Reads as much as
    /// the machine's longest instruction, or as much as the field's container
    /// has left, whichever is less: an instruction at the end of a section is
    /// still an instruction, and reading past the section would be reading
    /// somebody else's bytes.
    pub(super) fn read_insn<S: Source>(&self, doc: &Document<S>, r: &Resolved, isa: crate::code::Isa) -> R<crate::code::Insn> {
        let room = insn_room(r, isa);
        if room == 0 {
            return fail("no room for an instruction");
        }
        let bytes = self.read(doc, r, r.offset, room)?;
        let mut insn = crate::code::decode(isa, &bytes);
        // Whatever the decoder says, an instruction covers bytes this field
        // has: a truncated one at the end of a section is as long as what is
        // left of it.
        insn.len = insn.len.clamp(1, (room / 8) as usize);
        Ok(insn)
    }

    /// How many bytes the instruction at `r` takes: the length `read_insn`
    /// gives, without the text. Placing the next instruction needs only this
    /// length, and `code::length` finds it without writing out the text.
    #[inline(never)]
    pub(super) fn read_insn_len<S: Source>(&self, doc: &Document<S>, r: &Resolved, isa: crate::code::Isa) -> R<u64> {
        let room = insn_room(r, isa);
        if room == 0 {
            return fail("no room for an instruction");
        }
        let bytes = self.read(doc, r, r.offset, room)?;
        Ok(crate::code::length(isa, &bytes).clamp(1, (room / 8) as usize) as u64)
    }

    /// A variable-length quantity: the high bit says another byte follows, and
    /// the seven bits below it are the next group down. Four bytes is the most
    /// a Standard MIDI File is allowed to use.
    pub(super) fn read_vlq<S: Source>(&self, doc: &Document<S>, r: &Resolved) -> R<(u128, u64)> {
        let mut value: u128 = 0;
        for i in 0..4u64 {
            let b = self.read(doc, r, r.offset + i * 8, 8)?[0];
            value = (value << 7) | (b & 0x7f) as u128;
            if b & 0x80 == 0 {
                return Ok((value, i + 1));
            }
        }
        fail("variable-length number longer than 4 bytes")
    }

    /// EBML VINT: the first set bit selects a width from one to eight bytes.
    /// It is framing for an element ID and part of that ID, while a data-size
    /// field removes it before the number is used.
    pub(super) fn read_ebml_vint<S: Source>(&self, doc: &Document<S>, r: &Resolved, strip_marker: bool) -> R<(u128, u64)> {
        let first = self.read(doc, r, r.offset, 8)?[0];
        if first == 0 {
            return fail("EBML variable-size integer has no marker bit");
        }
        let width = u64::from(first.leading_zeros() + 1);
        let bytes = self.read(doc, r, r.offset, width * 8)?;
        Ok((ebml_vint_value(&bytes, strip_marker), width))
    }

    /// SQLite's varint: seven bits per byte, most significant group first, and
    /// a ninth byte that contributes all eight of its bits. The result is
    /// 64-bit two's complement, so a negative row id reads as one.
    pub(super) fn read_sqlite_varint<S: Source>(&self, doc: &Document<S>, r: &Resolved) -> R<(i128, u64)> {
        let mut value: u64 = 0;
        for i in 0..8u64 {
            let b = self.read(doc, r, r.offset + i * 8, 8)?[0];
            value = (value << 7) | (b & 0x7f) as u64;
            if b & 0x80 == 0 {
                return Ok((value as i64 as i128, i + 1));
            }
        }
        let last = self.read(doc, r, r.offset + 64, 8)?[0];
        value = (value << 8) | last as u64;
        Ok((value as i64 as i128, 9))
    }

    /// 7z's NUMBER, and how many bytes it took. The first byte's top bits are
    /// a unary count of the bytes after it; those are the bottom of the value,
    /// low byte first; what is left of the first byte sits above them. See
    /// [`Ty::SevenZipNumber`].
    pub(super) fn read_sevenzip_number<S: Source>(&self, doc: &Document<S>, r: &Resolved) -> R<(i128, u64)> {
        let first = self.read(doc, r, r.offset, 8)?[0];
        let mut value: u64 = 0;
        let mut mask: u8 = 0x80;
        for i in 0..8u64 {
            if first & mask == 0 {
                // The bits below the count are the top of the number, above
                // every byte that was read after the first.
                value |= ((first & (mask - 1)) as u64) << (8 * i);
                return Ok((value as i128, i + 1));
            }
            let b = self.read(doc, r, r.offset + (i + 1) * 8, 8)?[0];
            value |= (b as u64) << (8 * i);
            mask >>= 1;
        }
        // A first byte of all ones keeps none of the value: the eight bytes
        // after it are the whole of it.
        Ok((value as i128, 9))
    }

    /// The bits of one entropy-coded symbol, written out as noughts and ones
    /// in the order the decoder read them. See [`Ty::CodeBits`].
    ///
    /// The order is the whole point, and it is not the order a Qubero integer
    /// would come out in. Deflate takes the low bit of a byte first, so bit
    /// `i` of the run is `byte[i / 8] >> (i % 8) & 1`, and the first bit read
    /// is the *top* bit of the Huffman code. Emitted in reading order, the
    /// string is therefore the code exactly as RFC 1951's tables write it:
    /// symbol 256 in a fixed block is `0000000`, and a reader can put the
    /// string next to the RFC and see the same characters. Read as an integer
    /// from the same bits it would be a different number, because Qubero
    /// addresses bits from the top of a byte down, and a nine-bit code is
    /// spread over two bytes.
    ///
    /// Which way round to count is the trace's to say: LHA's codes are
    /// Huffman codes too and its reader takes the high bit of a byte first.
    /// See [`crate::codec::Trace::lsb_first`].
    ///
    /// The bytes are fetched whole and byte-aligned rather than through the
    /// usual shifted read, because a shifted read has already put the bits in
    /// Qubero's order and the reordering cannot be undone afterwards. That
    /// means going round [`Evaluator::read`]'s bound: a `SizedBits` node's
    /// limit is its own last bit, and the byte holding that bit runs past it.
    ///
    /// `r.offset % 8` doubles as the decoder's own index into the first byte.
    /// That holds because a packed run starts on a byte boundary, which is
    /// what makes a step's byte extent the same in both conventions; if it
    /// ever stopped holding, every highlight over a trace would already be
    /// wrong.
    fn read_code_bits<S: Source>(&self, doc: &Document<S>, r: &Resolved, size: u64, lsb_first: bool) -> R<String> {
        // A step that read no input of its own: a match whose length code
        // said everything. No bits, and no byte to fetch for them.
        if size == 0 {
            return Ok(String::new());
        }
        let start = (r.offset % 8) as usize;
        let bytes = bytes_for(start as u64 + size) as u64;
        let buf = self.read_in(doc, r.space, r.offset - start as u64, bytes * 8)?;
        Ok(code_string(&buf, start, size as usize, lsb_first))
    }

    /// A code's bits as the decoder took them, in the order it read them.
    ///
    /// A JPEG code that straddles a stuffed zero covers it, and the zero is
    /// not one of its bits: the decoder read past it. So the bytes the trace
    /// says were read past come out of the string. See
    /// [`crate::codec::Trace::stuffed`].
    #[cold]
    #[inline(never)]
    fn code_bits_value<S: Source>(&self, doc: &Document<S>, at: &[usize], r: &Resolved, size: u64) -> R<Value> {
        let (lsb_first, skipped) = match self.blocks_for(at) {
            Some((base, b)) => {
                let from = r.offset.saturating_sub(base);
                let inside = b.whole().map_or(&[][..], |t| t.stuffed());
                let lo = inside.partition_point(|&b| b < from);
                let hi = inside.partition_point(|&b| b < from + size);
                (b.lsb_first(), inside[lo..hi].iter().map(|&b| (b - from) as usize).collect::<Vec<_>>())
            }
            None => (false, Vec::new()),
        };
        let mut bits = self.read_code_bits(doc, r, size, lsb_first)?;
        for &at in skipped.iter().rev() {
            bits.replace_range(at..(at + 8).min(bits.len()), "");
        }
        Ok(Value::Str(bits))
    }

    pub(super) fn primitive_value<S: Source>(&mut self, doc: &Document<S>, at: &[usize], r: &Resolved, ty: &Ty, size: u64) -> R<Value> {
        Ok(match ty {
            // A value inside JSON was read when its text was parsed.
            Ty::Json(..) => self.json_value(doc, at)?,
            Ty::UInt { bits, endian } => Value::UInt(read_uint(&self.read(doc, r, r.offset, size)?, *bits, *endian)),
            Ty::Int { bits, endian } => Value::Int(read_int(&self.read(doc, r, r.offset, size)?, *bits, *endian)),
            Ty::SignMagnitude { bits, endian } => {
                Value::Int(read_sign_magnitude(&self.read(doc, r, r.offset, size)?, *bits, *endian))
            }
            // As wide as it turned out to be, which is the size already worked
            // out for it. Nothing re-reads the width here.
            Ty::UIntExpr { endian, .. } => {
                Value::UInt(read_uint(&self.read(doc, r, r.offset, size)?, size as u32, *endian))
            }
            // The number, and whether it is the one that means nothing was
            // filled in.
            Ty::Nullable { inner, unset, name } => {
                let v = self.primitive_value(doc, at, r, inner, size)?;
                if unset.matches(&v) { Value::Unset { value: Box::new(v), name: name.clone() } } else { v }
            }
            Ty::Fixed { bits, frac, endian, signed } => {
                let buf = self.read(doc, r, r.offset, size)?;
                let raw = if *signed { read_int(&buf, *bits, *endian) as f64 } else { read_uint(&buf, *bits, *endian) as f64 };
                Value::Float(raw / (1u64 << frac) as f64)
            }
            Ty::F16(e) => Value::Float(narrow_f16(read_uint(&self.read(doc, r, r.offset, 16)?, 16, *e) as u16)),
            Ty::BF16(e) => Value::Float(narrow_bf16(read_uint(&self.read(doc, r, r.offset, 16)?, 16, *e) as u16)),
            Ty::F8 { e4m3 } => Value::Float(f8_to_f64(self.read(doc, r, r.offset, 8)?[0], *e4m3)),
            Ty::F32(e) => Value::Float(narrow_f32(f32::from_bits(read_uint(&self.read(doc, r, r.offset, 32)?, 32, *e) as u32))),
            Ty::F64(e) => Value::Float(f64::from_bits(read_uint(&self.read(doc, r, r.offset, 64)?, 64, *e) as u64)),
            Ty::F80(e) => Value::Float(f80_to_f64(read_uint(&self.read(doc, r, r.offset, 80)?, 80, *e))),
            Ty::IbmF32(e) => Value::Float(ibm32_to_f64(read_uint(&self.read(doc, r, r.offset, 32)?, 32, *e) as u32)),
            Ty::Leb128 { signed } => {
                let (v, _) = self.read_leb(doc, r)?;
                if *signed { Value::Int(v as i128) } else { Value::UInt(v) }
            }
            // The groups are read unsigned (`read_leb` only sign-extends for a
            // `Leb128` that says it is signed), and the sign comes off the
            // bottom bit here.
            Ty::Zigzag => Value::Int(unzigzag(self.read_leb(doc, r)?.0)),
            Ty::Vlq => Value::UInt(self.read_vlq(doc, r)?.0),
            Ty::Insn { isa } => Value::Str(self.read_insn(doc, r, *isa)?.text),
            Ty::EbmlVint { strip_marker } => Value::UInt(self.read_ebml_vint(doc, r, *strip_marker)?.0),
            Ty::Computed(e) => {
                if let Some(&Computed::Int(v)) = self.memo.get(at).and_then(|m| m.computed.as_ref()) {
                    return Ok(Value::Int(v));
                }
                let v = self.eval_expr_at(doc, at, e, Some((r.offset, r.limit)))?;
                if let Some(m) = self.memo.get_mut(at) {
                    m.computed = Some(Computed::Int(v));
                }
                Value::Int(v)
            }
            // The same, worked out as reals from the top. Kept in the same
            // slot, for the same reason: an element that asks the one before
            // it for its worth would otherwise be as deep as the list is long.
            Ty::ComputedReal(e) => {
                if let Some(&Computed::Real(v)) = self.memo.get(at).and_then(|m| m.computed.as_ref()) {
                    return Ok(Value::Float(v));
                }
                let v = self.eval_real_at(doc, at, e, Some((r.offset, r.limit)))?;
                if let Some(m) = self.memo.get_mut(at) {
                    m.computed = Some(Computed::Real(v));
                }
                Value::Float(v)
            }
            // Text found elsewhere in the file, kept in the same slot for the
            // same reason. A run of records each taking its text from the
            // record before is otherwise the whole run read again for every
            // record, even in order: a TDMS file of three thousand segments
            // ran for minutes, and past `DEEPEST_QUESTION` records it is
            // refused. Shared, so a node holding it clones as cheaply as one
            // holding a number; dropped with the node, so an edit forgets it
            // exactly when it forgets the number.
            Ty::ComputedText(e) => {
                if let Some(Computed::Text(v)) = self.memo.get(at).and_then(|m| m.computed.as_ref()) {
                    return Ok(Value::Str(v.to_string()));
                }
                let v = self.text_at(doc, at, &e.clone(), Some((r.offset, r.limit)))?;
                if let Some(m) = self.memo.get_mut(at) {
                    m.computed = Some(Computed::Text(v.as_str().into()));
                }
                Value::Str(v)
            }
            // The bits themselves, in the order the decoder read them. Which
            // order that is belongs to the trace, so it is asked here rather
            // than written into the type: a node is placed once and a template
            // never declares one of these.
            // A JPEG code that straddles a stuffed zero covers it, and the
            // zero is not one of its bits: the decoder read past it. So the
            // bytes the trace says were read past come out of the string, and
            // what is left is the code and its value bits as the decoder took
            // them. See `codec::Trace::stuffed`.
            // In a function of its own: this frame is on the path the nesting
            // limit was measured against, and has no room for the buffers.
            Ty::CodeBits { .. } => return self.code_bits_value(doc, at, r, size),
            Ty::SqliteVarint => Value::Int(self.read_sqlite_varint(doc, r)?.0),
            // Unsigned: every number 7z writes is a count, a size or an
            // offset, and the format has no negative ones.
            Ty::SevenZipNumber => Value::UInt(self.read_sevenzip_number(doc, r)?.0 as u128),
            Ty::Magic(want) => {
                let bytes = self.read(doc, r, r.offset, size)?;
                Value::Magic { ok: bytes == *want, bytes, expected: want.clone() }
            }
            Ty::Bytes(_) => {
                let len = size / 8;
                match self.read(doc, r, r.offset, len.min(16) * 8) {
                    Ok(preview) => Value::Bytes { len, preview },
                    // A run of bytes too long to mean anything as a number is
                    // only ever shown, never read from. Where it is and how
                    // long it is are known already, so the row is worth having
                    // now, with the first few bytes filled in when they come.
                    // Short fields stay strict: a switch may be keying on them.
                    Err(EvalError::Pending(m)) if len > 15 => {
                        self.want(m);
                        Value::Unread { len }
                    }
                    Err(e) => return Err(e),
                }
            }
            // Measuring the text goes by the field's own type, and a field
            // whose type wraps text in something else, an enum say, has none
            // to measure. That is the template's mistake, and it is reported
            // as one rather than taken as impossible.
            Ty::Str { .. } => {
                let Some(span) = self.str_span(doc, r, size)? else { return not_text(r, "text") };
                let shown = span.len.min(256);
                let bytes = self.read(doc, r, r.offset + span.start * 8, shown * 8)?;
                let (mut text, _) = text::decode_settled(span.settled, &bytes);
                if span.len > shown {
                    text.push('\u{2026}');
                }
                Value::Str(text)
            }
            Ty::TextInt { radix, .. } => {
                let Some(span) = self.str_span(doc, r, size)? else { return not_text(r, "digits") };
                // A number nobody could read is not a number: 64 digits is
                // past anything an i128 holds, so what is past that is only
                // ever an error either way.
                let bytes = self.read(doc, r, r.offset + span.start * 8, span.len.min(64) * 8)?;
                let text = String::from_utf8_lossy(&bytes).into_owned();
                match i128::from_str_radix(&text, *radix) {
                    Ok(v) => Value::Int(v),
                    Err(_) => return fail(format!("{text:?} is not a number")),
                }
            }
            Ty::Enum { inner, def } => {
                let raw = match self.primitive_value(doc, at, r, inner, size)? {
                    Value::UInt(v) => i128::try_from(v).unwrap_or(i128::MAX),
                    Value::Int(v) => v,
                    _ => return fail("an enum must sit on an integer"),
                };
                // A number that is only shown in hex is named by its own
                // digits, as many as its bits make, so nothing reads it as a
                // value the enum does not list. See `Ty::hex_number`.
                let name = match def.name_of(raw) {
                    None if def.names_nothing() && def.hex && raw >= 0 => Some(hex_spelling(raw, size)),
                    named => named,
                };
                Value::Enum { raw, name, hex: def.hex }
            }
            Ty::Flags { inner, def } => {
                let raw = match self.primitive_value(doc, at, r, inner, size)? {
                    Value::UInt(v) => v,
                    Value::Int(v) => v as u128,
                    _ => return fail("flags must sit on an integer"),
                };
                let mut set: Vec<String> = Vec::new();
                let mut unnamed = 0u32;
                for bit in 0..size.min(128) as u32 {
                    if raw >> bit & 1 == 0 {
                        continue;
                    }
                    match def.label(bit) {
                        Some(n) => set.push(n.to_string()),
                        None => unnamed += 1,
                    }
                }
                Value::Flags { raw, set, unnamed }
            }
            _ => unreachable!("composite handled by caller"),
        })
    }
}

/// How many bits of an instruction's bytes are read to decode it: as many as
/// the longest instruction the machine has, or what is left of the field, in
/// whole bytes.
fn insn_room(r: &Resolved, isa: crate::code::Isa) -> u64 {
    (r.limit.saturating_sub(r.offset)).min(isa.longest() as u64 * 8) / 8 * 8
}

/// The number in a whole EBML VINT, big-endian, with or without its marker
/// bit. `bytes` is exactly as many bytes as the marker selects, so the marker
/// is the first byte's top set bit. At width eight the marker is the whole
/// first byte, so stripping it leaves nothing there; the shift is done in
/// u16 because `0xff_u8 >> 8` overflows.
fn ebml_vint_value(bytes: &[u8], strip_marker: bool) -> u128 {
    let width = bytes[0].leading_zeros() + 1;
    let mut value = if strip_marker {
        u128::from(bytes[0]) & (0xff_u16 >> width) as u128
    } else {
        u128::from(bytes[0])
    };
    for &b in &bytes[1..] {
        value = (value << 8) | u128::from(b);
    }
    value
}

/// `buf`, the `n` bits a read of `doc` from bit `at` gave with no chunk
/// missing, or the failure of that read where some of those bits are zeroes
/// for bytes the document's source could not make: a part of a joined stream
/// that will not unpack, or unpacks to another length than the file says,
/// read by the reading of the stream's own tab. Said as a read of the part
/// in the listing says it. Out of line and cold, for the same reason as
/// [`too_much_at_once`].
#[cold]
#[inline(never)]
fn read_or_unreadable<S: Source>(doc: &Document<S>, at: u64, n: u64, buf: Vec<u8>) -> R<Vec<u8>> {
    match doc.unreadable_bits(at, n) {
        Some((_, why)) => fail(why),
        None => Ok(buf),
    }
}

/// The failure of a read of the file that needs more of it at once than the
/// file's source keeps: `needed` bytes against a `limit`. Out of line and
/// cold, so that the `format!` adds nothing to the frame of `read_in`, which
/// every read goes through.
#[cold]
#[inline(never)]
fn too_much_at_once<T>(needed: u64, limit: u64) -> R<T> {
    fail(format!("Can't load {} of the file at once: the editor keeps at most {} in memory", size_text(needed), size_text(limit)))
}

/// `n` bits from bit `at` of a stream read through its index. A chunk of the
/// file the index's run is missing is `Pending`, as for a read of the file
/// itself, and never a failure: the run will read once the chunk is loaded.
/// Out of line, so that what this reads adds nothing to the stack frame of
/// `read_in`, which every read deep inside an evaluation goes through.
#[cold]
#[inline(never)]
pub(super) fn read_indexed(index: &crate::codec::lazy::Seekable, at: u64, n: u64) -> R<Vec<u8>> {
    if at + n > index.len() * 8 {
        return fail("field extends beyond the end of the decoded stream");
    }
    let first = at / 8;
    let mut bytes = vec![0u8; ((at + n).div_ceil(8) - first) as usize];
    match index.read(first, &mut bytes) {
        Ok(()) => {}
        Err(crate::codec::lazy::ReadError::Missing(missing)) => return pending_unless_too_much(index, bytes.len() as u64, missing),
        Err(crate::codec::lazy::ReadError::Refused(_)) => return fail("unpacking failed"),
    }
    let mut buf = vec![0u8; bytes_for(n)];
    crate::bits::copy_bits(&bytes, at % 8, &mut buf, 0, n);
    Ok(buf)
}

/// The answer to a read of `needed` bytes of a stream read through `index`
/// that found chunks of the file `missing`: `Pending` with them, or, for a
/// read of more than the index keeps decoded at once
/// ([`Seekable::resident_limit`]), the failure a read of the file that can
/// never fit gets. Such a read decodes spans that push out the ones before
/// them, whose chunks the store has pushed out too, so it would ask for the
/// same chunks for ever. A read of a whole run is made a window at a time
/// instead (see `Evaluator::gathers`), so only a read that has to be made in
/// one call gets here with that much.
///
/// [`Seekable::resident_limit`]: crate::codec::lazy::Seekable::resident_limit
#[cold]
#[inline(never)]
pub(super) fn pending_unless_too_much<T>(index: &crate::codec::lazy::Seekable, needed: u64, missing: Vec<crate::source::Missing>) -> R<T> {
    match index.resident_limit() {
        Some(limit) if needed > limit => too_much_at_once(needed, limit),
        _ => Err(EvalError::Pending(missing)),
    }
}

/// A size in MiB, or in KiB under 1 MiB, to a tenth, with a tenth of nought
/// left off: `32 MiB`, `40.5 MiB`, `192 KiB`. Rounded up, so a read just past
/// a limit never reads as the limit itself.
fn size_text(bytes: u64) -> String {
    let (unit, name) = if bytes >= 1 << 20 { (1u64 << 20, "MiB") } else { (1 << 10, "KiB") };
    let tenths = (bytes * 10).div_ceil(unit);
    match tenths % 10 {
        0 => format!("{} {name}", tenths / 10),
        t => format!("{}.{t} {name}", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::{code_string, ebml_vint_value, size_text};

    #[test]
    fn a_size_is_written_to_a_tenth_and_rounded_up() {
        assert_eq!(size_text(32 << 20), "32 MiB");
        assert_eq!(size_text((40 << 20) + (1 << 19)), "40.5 MiB");
        assert_eq!(size_text((32 << 20) + 1), "32.1 MiB");
        assert_eq!(size_text(3 * 64 << 10), "192 KiB");
    }

    /// An eight-byte VINT's first byte is 0x01: the marker and nothing else.
    /// Stripping it must leave the remaining seven bytes, not overflow the
    /// mask shift as the u8 version did.
    #[test]
    fn an_eight_byte_ebml_vint_is_all_marker_in_its_first_byte() {
        let bytes = [0x01u8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x34];
        assert_eq!(ebml_vint_value(&bytes, true), 0x1234);
        assert_eq!(ebml_vint_value(&bytes, false), 0x0100_0000_0000_1234);
        // Every other width still works the same way.
        assert_eq!(ebml_vint_value(&[0x81], true), 1);
        assert_eq!(ebml_vint_value(&[0x81], false), 0x81);
        assert_eq!(ebml_vint_value(&[0x1a, 0x45, 0xdf, 0xa3], false), 0x1a45_dfa3);
        assert_eq!(ebml_vint_value(&[0x1a, 0x45, 0xdf, 0xa3], true), 0x0a45_dfa3);
    }

    /// The one thing about a code's value that can be wrong without looking
    /// wrong: read the other way round, the same bits are still a plausible
    /// Huffman code.
    ///
    /// Nine bits from bit 3 of `1011_0100 0000_1101`. Deflate takes the bottom
    /// of a byte first, so it reads bits 3, 4, 5, 6, 7 of the first byte and
    /// then bits 0 to 3 of the second. Qubero's own order walks each byte from
    /// the top down and gets a different string over exactly the same bits.
    #[test]
    fn a_code_reads_in_the_order_the_decoder_read_it() {
        let buf = [0b1011_0100u8, 0b0000_1101];
        assert_eq!(code_string(&buf, 3, 9, true), "011011011");
        assert_eq!(code_string(&buf, 3, 9, false), "101000000");
        // One whole byte, both ways: read from the bottom it is the byte
        // written backwards, which is the whole of the difference.
        assert_eq!(code_string(&buf, 0, 8, true), "00101101");
        assert_eq!(code_string(&buf, 0, 8, false), "10110100");
    }
}

/// The error for a field read as text or digits whose own type is not text.
/// Kept out of line: the value arms sit in a frame the deepest nesting a file
/// reaches is measured against, and a message built there widens it.
#[cold]
#[inline(never)]
fn not_text<T>(r: &Resolved, as_what: &str) -> R<T> {
    fail(format!("{} is not a text field, so it cannot be read as {as_what}", r.name.text()))
}

/// `raw` as `0x` and hex digits, two for each byte of a `bits`-bit field:
/// `0x0004` for a u16 holding 4. See [`crate::template::Ty::hex_number`].
pub(super) fn hex_spelling(raw: i128, bits: u64) -> String {
    let digits = (bits.div_ceil(8) * 2).max(2) as usize;
    format!("0x{raw:0digits$x}")
}
