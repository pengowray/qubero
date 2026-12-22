//! The elements of a folded run, one line of text each, for the value table
//! beside the bytes.
//!
//! `spans` folds a long run into one entry: `body 72,000 values`. That entry
//! says what the run is and says nothing about any element of it, so the rows
//! the run covers show no numbers at all. This answers the other half of the
//! question: given the run and the bits on screen, what are the elements over
//! those bits, and what does each one read as.
//!
//! One call per screenful, like `spans`, and the same three shapes of run it
//! has to cope with: elements a fixed width apart, elements whose width is
//! only known by reading them, and the symbols a decoder's trace laid down
//! over a block. None of the three may cost anything per element outside the
//! window, since the run is scrolled through and the window is a screenful.

use super::*;
use crate::template::LinePart;

/// One element of a run, as the value table draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// Index of the element in its run: the last path step.
    pub index: u64,
    pub offset_bits: u64,
    pub size_bits: u64,
    /// What the listing would say on a shared row (`brief`), or the symbol's
    /// name for a traced block (`literal 'a'`, `match 3 back 12`, `end of
    /// block`), so the two views agree.
    pub text: String,
    /// What the cell itself shows, which is shorter than `text` wherever the
    /// two words in front of a value are worth saying once in a tooltip and
    /// not on every cell of a screenful: a deflate literal is the byte, so a
    /// row of cells reads as the text the block produces, and a match is its
    /// two numbers. The same as `text` for everything else.
    pub label: String,
    /// "uint" | "int" | "float" | "bytes" | "str" | "enum" | "flags" |
    /// "composite" | "symbol" | "scale"
    pub kind: &'static str,
    /// True when this record reads exactly as the record before it in the run,
    /// so the table draws its cell without the text. A capture that is nine
    /// tenths idle packets is nine tenths one sentence written again, and the
    /// few records that say something else are what the reader is scrolling
    /// for. The text stays on the cell for its tooltip, and for the width the
    /// table is laid out to.
    ///
    /// Never true of a record that is only numbers, whose repetition is the
    /// shape of the data and not a sentence to look past. See
    /// `Evaluator::numbers_only`.
    pub repeat: bool,
    /// What is wrong with this element's value, when something is. The node's
    /// own: a table of values is a view like any other and says the same words
    /// about the same bytes. See `NodeInfo::problem`.
    pub problem: Option<Problem>,
    /// Wrong values found under this element so far. See
    /// `NodeInfo::problems_within`.
    pub problems_within: (u32, u32),
    /// False when the element's bits are not one contiguous run: a `q5_0`
    /// weight is four bits of `qs` and a fifth a dozen bytes away, so no run
    /// of bits on the row is the weight, and the view lays those out uniformly
    /// rather than against the bytes.
    pub contiguous: bool,
    /// The fields a record's one-line reading is made of, in the order the
    /// line says them, so the table can draw each one apart and let a reader
    /// select it. Empty for an element that is not a record read on one
    /// line. A record whose line names only one of its fields has one piece,
    /// and is drawn as one cell like any other. See [`LinePiece`].
    pub pieces: Vec<LinePiece>,
    /// Which of the element's bytes cannot be read, for an element with no
    /// value because of them. See `NodeInfo::unread`.
    pub unread: Option<SpanUnread>,
}

/// One field of a record read on one line, for a view that draws the fields
/// apart: a pickle `SHORT_BINUNICODE` reads as three of these, the opcode,
/// `length 5` and `numpy`.
#[derive(Debug, Clone, PartialEq)]
pub struct LinePiece {
    /// The field's own path, from the root.
    pub path: Vec<usize>,
    pub offset_bits: u64,
    pub size_bits: u64,
    /// What family of value the field holds, in the words of [`Cell::kind`],
    /// which is what the views colour by.
    pub kind: &'static str,
    /// The field's name and type, for a tooltip that says which field it is.
    pub name: String,
    pub type_name: String,
    /// What the line says for this field: `length 5`.
    pub text: String,
    /// What the line puts between this field and the one before it: a space,
    /// or ` · ` between the parts of a line the format declares. Not drawn
    /// before the first piece.
    pub sep: &'static str,
    /// The reading without the field name a line puts before a number: `5`.
    pub value: String,
    /// False for a field whose bits are not among the record's own: a value
    /// a pointer placed somewhere else, or one worked out from other fields.
    /// A view draws its text and has no bytes to select for it.
    pub here: bool,
}

impl LinePiece {
    pub(super) fn of(info: &NodeInfo, kind: &'static str, text: String, value: String) -> LinePiece {
        LinePiece {
            path: info.path.clone(),
            offset_bits: info.offset_bits,
            size_bits: info.size_bits,
            kind,
            name: info.name.clone(),
            type_name: info.type_name.clone(),
            text,
            sep: " ",
            value,
            here: true,
        }
    }
}

/// The pieces of a record whose bits are `offset..offset + size`, made ready
/// for a view: each one marked for whether its bits are among the record's,
/// and none at all unless at least two of them are. A line with one field to
/// select is the record itself, and a view draws it as it always has.
pub(super) fn settle_pieces(mut pieces: Vec<LinePiece>, offset: u64, size: u64) -> Vec<LinePiece> {
    let end = offset + size;
    for p in &mut pieces {
        p.here = p.size_bits > 0 && p.offset_bits >= offset && p.offset_bits + p.size_bits <= end;
    }
    let mut held: Vec<(u64, u64)> = pieces.iter().filter(|p| p.here).map(|p| (p.offset_bits, p.size_bits)).collect();
    held.sort_unstable();
    // Two pieces over the same bits would make one of them impossible to
    // reach by its bytes, and a record drawn that way says less than the one
    // cell did.
    let overlaps = held.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0);
    if held.len() < 2 || overlaps {
        pieces.clear();
    }
    pieces
}

/// A reading put into the words a format gave for it.
///
/// `word` is a pattern rather than a prefix: a restart interval is `240 MCUs`
/// and a sequence count is `seq 4903`, and a format that can only put its word
/// in front cannot say the first one. A pattern with no `{}` goes in front.
/// Shared by a record's line and [`crate::template::Expr::Words`], so a number
/// reads the same in both.
pub(super) fn in_words(word: &str, reading: String) -> String {
    match word.split_once("{}") {
        None if word.is_empty() => reading,
        None => format!("{word} {reading}"),
        // A number with a unit after it is a quantity: its digits are
        // grouped, and the unit is singular for one of them, so the pattern
        // `{} channels` reads `1 channel`.
        Some((before, after)) => match reading.parse::<u64>() {
            Ok(n) if !after.is_empty() => {
                let after = if n == 1 { singular_unit(after) } else { after.to_string() };
                format!("{before}{}{after}", super::listing::grouped(n))
            }
            _ => format!("{before}{reading}{after}"),
        },
    }
}

/// A unit after a count of one, made singular: ` bytes of data` becomes
/// ` byte of data`, and ` leaf pages` becomes ` leaf page`. The noun is the
/// last word before the first `of`, `in`, `per` or `to`, or the last word
/// where there is none of those. Only a plural of four letters or more is
/// changed, so a unit such as `fps`, `ms` or `µs` is left alone.
fn singular_unit(after: &str) -> String {
    let words: Vec<&str> = after.split(' ').collect();
    let stop = words.iter().position(|w| matches!(*w, "of" | "in" | "per" | "to")).unwrap_or(words.len());
    let Some(noun) = words[..stop].iter().rposition(|w| !w.is_empty()) else { return after.to_string() };
    let word = words[noun];
    let plural = word.len() >= 4 && word.bytes().all(|b| b.is_ascii_alphabetic()) && word.ends_with('s') && !word.ends_with("ss");
    if !plural {
        return after.to_string();
    }
    let mut out = words;
    let one = &word[..word.len() - 1];
    out[noun] = one;
    out.join(" ")
}

/// What family of value this is, in the words the view has layout rules for.
/// Numbers are right-aligned in their cell and everything else is not, so the
/// three kinds that are not in the table's vocabulary -- a signature, bytes
/// that have not arrived, a slot nobody filled in -- read as text, which is
/// what their `brief` is.
pub(super) fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::UInt(_) => "uint",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Bytes { .. } => "bytes",
        Value::Str(_) => "str",
        Value::Enum { .. } => "enum",
        Value::Flags { .. } => "flags",
        Value::Composite { .. } => "composite",
        Value::Magic { .. } | Value::Unread { .. } | Value::Unset { .. } => "str",
    }
}

/// A weight as the value panel writes one: four significant digits, which is
/// more than a scale stored as a half float can justify, and the exponent form
/// for the numbers at either end, so that a very small one does not read as
/// zero and a very large one is not a wall of digits.
///
/// The same rule as `quantpanel.ts`'s `num`, down to how JavaScript writes an
/// exponent, so that the panel and the table say the same thing about the same
/// weight.
fn num(x: f64) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let size = x.abs();
    if size >= 1e5 || size < 1e-4 {
        let s = format!("{x:.2e}");
        return match s.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => s,
        };
    }
    // `Number(x.toPrecision(4))`: rounded to four digits, then written as
    // shortly as the number it rounded to allows.
    match format!("{x:.3e}").parse::<f64>() {
        Ok(v) => v.to_string(),
        Err(_) => x.to_string(),
    }
}

impl Evaluator {
    /// The elements of the folded run at `path` whose bits overlap
    /// `from_bit..to_bit`, in file order, at most `max`.
    ///
    /// `path` is the run a `Span` with `count > 0` names (its `path`), or a
    /// traced block. Anything else, and anything with no elements over the
    /// window, answers with nothing rather than with an error: this is called
    /// once a frame for whatever the column happens to be showing.
    pub fn run_cells<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        from_bit: u64,
        to_bit: u64,
        max: usize,
    ) -> R<Vec<Cell>> {
        if max == 0 || to_bit <= from_bit {
            return Ok(Vec::new());
        }
        // Resolving the run first is what propagates `Pending` for a run whose
        // bytes have not arrived, and for a traced block it is what opens the
        // stream, so the trace is there to read below.
        let run = self.node(doc, path)?;
        let ty = self.memo[path].ty.clone();
        let from = from_bit.max(run.offset_bits);
        let to = to_bit.min(run.offset_bits + run.size_bits);
        if to <= from {
            return Ok(Vec::new());
        }
        match &ty {
            Ty::Traced { part: TracedPart::Unit(j) } => self.unit_cells(*j, path, from, to, max),
            Ty::Traced { part: TracedPart::Block(i) } => self.block_cells(*i, path, from, to, max),
            // A stream is one entry with a count of the fields inside it, and
            // those are not elements of a run: the blocks below it are.
            Ty::Decoded { .. } => Ok(Vec::new()),
            _ => self.element_cells(doc, path, &run, &ty, from, to, max),
        }
    }

    /// The symbols of one block of a decoder's trace. Nothing is placed: the
    /// trace already says where every step read from, so the first one over the
    /// window is found by halving and the rest are read off in order.
    fn block_cells(&mut self, block: u32, path: &[usize], from: u64, to: u64, max: usize) -> R<Vec<Cell>> {
        let Some((base, trace, block)) = self.block_trace(path, block)? else { return Ok(Vec::new()) };
        let trace = &*trace;
        // A JPEG MCU holds 8×8 blocks rather than codes, and each of those is
        // a run of its own.
        if !trace.units().is_empty() {
            return Ok(Vec::new());
        }
        let Some(view) = super::traced::BlockView::of(trace, block) else { return Ok(Vec::new()) };
        // A stored block codes nothing; its one step is the bytes copied
        // through, which the block's own entry already says the size of. A
        // PNG scanline is the same: one filtered row, and no codes.
        if matches!(view.block.kind, crate::codec::BlockKind::Stored | crate::codec::BlockKind::Scanline) || view.symbols.is_empty() {
            return Ok(Vec::new());
        }
        // The trace counts bits from the front of the run and the view counts
        // them from the front of the file.
        let want = from.saturating_sub(base);
        let first = match trace.index_in(want) {
            Some(k) => (k as u32).max(view.symbols.start),
            None => view.symbols.start,
        };
        let mut out = Vec::new();
        for k in first..view.symbols.end {
            if out.len() >= max {
                break;
            }
            let Some(step) = trace.step(k as usize) else { break };
            let (at, size) = (base + step.in_bits.start, step.in_bits.end - step.in_bits.start);
            if at >= to {
                break;
            }
            if size == 0 || at + size <= from {
                continue;
            }
            out.push(Cell {
                index: (k - view.symbols.start) as u64,
                offset_bits: at,
                size_bits: size,
                text: super::traced::symbol_name(&step),
                label: super::traced::symbol_label(&step),
                kind: "symbol",
                repeat: false,
                contiguous: true,
                problem: None,
                problems_within: (0, 0),
                pieces: Vec::new(),
                unread: None,
            });
        }
        Ok(out)
    }

    /// The codes of one 8×8 block of a JPEG scan, read off the trace the way
    /// a deflate block's are.
    fn unit_cells(&mut self, unit: u32, path: &[usize], from: u64, to: u64, max: usize) -> R<Vec<Cell>> {
        let Some((base, trace)) = self.trace_for(path) else { return Ok(Vec::new()) };
        let Some(u) = trace.units().get(unit as usize) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for k in u.steps.clone() {
            if out.len() >= max {
                break;
            }
            let Some(step) = trace.step(k as usize) else { break };
            let (at, size) = (base + step.in_bits.start, step.in_bits.end - step.in_bits.start);
            if at >= to {
                break;
            }
            if size == 0 || at + size <= from {
                continue;
            }
            out.push(Cell {
                index: (k - u.steps.start) as u64,
                offset_bits: at,
                size_bits: size,
                text: super::traced::symbol_name(&step),
                label: super::traced::symbol_label(&step),
                kind: "symbol",
                repeat: false,
                contiguous: true,
                problem: None,
                problems_within: (0, 0),
                pieces: Vec::new(),
                unread: None,
            });
        }
        Ok(out)
    }

    /// The elements of an array or a repeat over the window.
    ///
    /// Two ways in. Elements a fixed width apart are indexed by division, so a
    /// window in the middle of seventy thousand samples places the thousand it
    /// covers and not one more. Elements whose width is read is a walk, started
    /// from the nearest element the evaluator already knows the start of --
    /// which after the first frame is the previous frame's last element, so
    /// scrolling forward costs a walk of the window rather than of the run.
    fn element_cells<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        run: &NodeInfo,
        ty: &Ty,
        from: u64,
        to: u64,
        max: usize,
    ) -> R<Vec<Cell>> {
        if !matches!(ty, Ty::Array { .. } | Ty::Repeat { .. }) {
            return Ok(Vec::new());
        }
        // A repeat that ends on what it reads cannot say how many elements it
        // has without being walked to the end, and the window is not that
        // question: the walk below stops at the window instead. `u64::MAX`
        // stands for "as many as there turn out to be".
        let n = self.count_unless_walk(doc, path)?.unwrap_or(u64::MAX);
        if n == 0 {
            return Ok(Vec::new());
        }
        let mut start = 0usize;
        match self.stride(doc, path, ty)? {
            // A width of zero: every element is at the same bit and none of
            // them covers the window. Saying nothing beats spinning.
            Some(0) => return Ok(Vec::new()),
            Some(each) => {
                let i = (from - run.offset_bits) / each;
                if i >= n {
                    return Ok(Vec::new());
                }
                start = i as usize;
            }
            None => {
                let (j, _) = self.nearest_start_before(path, from);
                if (j as u64) < n {
                    start = j;
                }
            }
        }
        let mut out = Vec::new();
        let mut missing: Vec<Missing> = Vec::new();
        let mut p = path.to_vec();
        let mut i = start as u64;
        while i < n && out.len() < max {
            p.push(i as usize);
            // An element in a hole is a cell that says so, and the ones after
            // it are still read.
            let got = self.row(doc, &p);
            p.pop();
            let info = match got {
                Ok(info) => info,
                // The bytes are on their way. Every element after this one
                // needs them too, so ask for them once and stop here rather
                // than walking on over nothing.
                Err(EvalError::Pending(m)) => {
                    missing.extend(m);
                    break;
                }
                Err(e) if e.interrupted() => return Err(e),
                // The bytes after the last whole element of a run do not
                // parse, which is where a run of records ends. Counting it
                // would have stopped here too.
                Err(_) => break,
            };
            if info.offset_bits >= to {
                break;
            }
            // An element covering nothing would leave the window unreachable.
            if info.size_bits == 0 {
                break;
            }
            if info.offset_bits + info.size_bits > from {
                let room = max - out.len();
                match self.quant_cells(doc, &p, i, from, to, room) {
                    // A block whose weights this crate can take apart is its
                    // numbers, not one entry saying how many bytes it is.
                    Ok(Some(cells)) => out.extend(cells),
                    Ok(None) => out.push(self.cell(doc, &p, i, &info)?),
                    Err(EvalError::Pending(m)) => {
                        missing.extend(m);
                        break;
                    }
                    Err(e) if e.interrupted() => return Err(e),
                    // The bytes are there but will not read as a block: the
                    // last one of a tensor cut short by the end of the file.
                    // Saying where it is beats saying nothing about it.
                    Err(_) => out.push(self.cell(doc, &p, i, &info)?),
                }
            }
            i += 1;
        }
        if !missing.is_empty() {
            missing.sort_by_key(|m| m.chunk);
            missing.dedup();
            return Err(EvalError::Pending(missing));
        }
        self.mark_repeats(doc, path, &mut out)?;
        Ok(out)
    }

    /// Mark the records that read exactly as the record before them.
    ///
    /// Records only. A run of numbers is a table whose cells are the data, and
    /// a decoder's literals are the text the block unpacks to; blanking the
    /// repeats in either would take away the very thing the table is for. A
    /// record's cell is a sentence about the record, and the same sentence
    /// written down a screenful is what the reader has to look past.
    ///
    /// A record that is itself a row of numbers is left alone for the first of
    /// those reasons rather than marked for the second. See [`Self::numbers_only`].
    ///
    /// The comparison is against the element before it in the file, not the
    /// first one on screen, so that a stretch of identical records reads the
    /// same wherever the window happens to begin. That costs one element more
    /// than the window holds. Where that one will not read -- its bytes have
    /// not arrived, or it is the element the run stopped on -- the cell keeps
    /// its text, which is the harmless way to be wrong about it.
    fn mark_repeats<S: Source>(&mut self, doc: &Document<S>, path: &[usize], out: &mut [Cell]) -> R<()> {
        let mut prev: Option<String> = None;
        let mut p = path.to_vec();
        let first = out.first().filter(|c| c.kind == "composite" && c.index > 0).map(|c| c.index);
        if let Some(i) = first {
            p.push(i as usize - 1);
            let before = self.row(doc, &p);
            p.pop();
            if let Ok(info) = before {
                if info.composite {
                    if let Ok(cell) = self.cell(doc, path, i - 1, &info) {
                        prev = Some(cell.text);
                    }
                }
            }
        }
        for c in out.iter_mut() {
            if c.kind != "composite" {
                prev = None;
                continue;
            }
            p.push(c.index as usize);
            let numbers = self.numbers_only(doc, &p)?;
            p.pop();
            c.repeat = !numbers && prev.as_deref() == Some(c.text.as_str());
            prev = Some(c.text.clone());
        }
        Ok(())
    }

    /// Whether a record reads as a row of numbers rather than as a sentence
    /// about itself.
    ///
    /// The ditto is for records that say something. A structure the format
    /// declared inline and gave no reading of does not: it is a table row
    /// wearing a name. A Melco stitch is two signed bytes called `dx` and
    /// `dy`, and twelve identical ones are not one message written twelve
    /// times, they are a straight line thirty millimetres long. This is
    /// [`Self::mark_repeats`]'s own exemption for a run of numbers, reaching
    /// the numbers a format wrote down as a record.
    ///
    /// All three tests are needed. `inline` is the format saying this belongs
    /// on one row; a `reads_as` is the format saying that row is a sentence,
    /// and an `.exp` command reading `jump 16 -16` is one, so two of those in
    /// a row still earn a ditto. What is left is judged by its values, since a
    /// field holding bytes or a name or a flag is something to read even where
    /// the fields beside it are numbers.
    ///
    /// Every node this asks for was read by [`Self::cell`] a moment ago, so
    /// the whole of it is memo lookups.
    fn numbers_only<S: Source>(&mut self, doc: &Document<S>, path: &[usize]) -> R<bool> {
        if !matches!(self.memo[path].ty.base(), Ty::Struct(s) if s.inline && s.line.is_empty()) {
            return Ok(false);
        }
        let n = self.node(doc, path)?.child_count;
        if n == 0 {
            return Ok(false);
        }
        let mut p = path.to_vec();
        for i in 0..n as usize {
            p.push(i);
            let number = matches!(kind_of(&self.row(doc, &p)?.value), "uint" | "int" | "float");
            p.pop();
            if !number {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// One packed block as the weights inside it, or `None` for an element
    /// that is not one of those.
    ///
    /// A tensor's run is blocks, and a block is bytes: eighteen of them for a
    /// `q4_0`, holding a scale and thirty-two numbers in an order the bytes do
    /// not show. One cell per block would put `Q4_0` beside every eighteen
    /// bytes of a gigabyte of weights and say nothing the reader wanted. So a
    /// block is not one cell but the cells of what it holds: the scale where
    /// the scale is, and every weight over the bits it is stored in.
    ///
    /// The order is the order of the bytes rather than the order of the
    /// tensor's row, which are not the same order: weight 16 of a `q4_0` is
    /// the top half of the byte weight 0 is the bottom half of, so it comes
    /// first. That is what the reader is looking at.
    fn quant_cells<S: Source>(
        &mut self,
        doc: &Document<S>,
        run: &[usize],
        i: u64,
        from: u64,
        to: u64,
        max: usize,
    ) -> R<Option<Vec<Cell>>> {
        let mut p = run.to_vec();
        p.push(i as usize);
        let Some((_, block, at)) = self.quant_block(doc, &p)? else { return Ok(None) };
        let mut cells = Vec::new();
        // The scale as the listing writes it, read off the block's own field
        // rather than printed from the unpacked number: `d` is a half float,
        // and the whole of what a half float stands for is nineteen digits of
        // decimal nobody asked for.
        for name in std::iter::once("d").chain(block.second.map(|o| o.name)) {
            let Some(cp) = self.child_named(doc, &p, name)? else { continue };
            let info = self.node(doc, &cp)?;
            let reading = super::listing::brief(&info.value);
            cells.push(Cell {
                index: i,
                offset_bits: info.offset_bits,
                size_bits: info.size_bits,
                text: format!("{name} \u{b7} {reading}"),
                label: reading,
                kind: "scale",
                repeat: false,
                contiguous: true,
                problem: None,
                problems_within: (0, 0),
                pieces: Vec::new(),
                unread: None,
            });
        }
        for (j, w) in block.weights.iter().enumerate() {
            cells.push(Cell {
                index: i,
                offset_bits: at + u64::from(w.bits.bit),
                size_bits: u64::from(w.bits.width),
                text: format!("weight {j} \u{b7} stored {} \u{b7} value {}", w.q, num(w.value)),
                label: w.q.to_string(),
                kind: "int",
                repeat: false,
                contiguous: w.high.is_none(),
                problem: None,
                problems_within: (0, 0),
                pieces: Vec::new(),
                unread: None,
            });
        }
        // A K type keeps its scale after its weights, so nothing may assume
        // the scales come first.
        cells.sort_by_key(|c| c.offset_bits);
        cells.retain(|c| c.offset_bits < to && c.offset_bits + c.size_bits > from);
        cells.truncate(max);
        Ok(Some(cells))
    }

    /// A record as the line the format says it reads as. See
    /// [`crate::template::LinePart`], which is where the choosing is done.
    ///
    /// A part that is itself a structure reads as *its* line, so a JPEG
    /// segment can name its body and get what the body says rather than how
    /// many bytes it is. A part that is a list counts its elements. A part
    /// that is raw bytes reads as how many there are: the bytes themselves are
    /// already in the column this sits beside, and a preview of the first few
    /// of them says less at this width than the length does.
    ///
    /// With `pieces`, each part that makes it onto the line is also written
    /// down as a [`LinePiece`] of the field it names.
    ///
    /// A part that shows another field's value ([`LinePart::shows`]) takes its
    /// words from that field, and its piece is still the field it names, with
    /// that field's own value.
    pub(super) fn record_line<S: Source>(
        &mut self,
        doc: &Document<S>,
        path: &[usize],
        line: &[LinePart],
        mut pieces: Option<&mut Vec<LinePiece>>,
    ) -> R<String> {
        let mut parts: Vec<String> = Vec::new();
        for part in line {
            // A field the shapes left out of this record is not an error: one
            // template can describe several shapes of the same structure. A
            // record an encoding writes as tagged members names its fields by
            // their tags instead, and a member not written is left out the
            // same way.
            // A part may be a path down from a field, `fields.0.id`: the first
            // name is looked up the way a lone name is, and the rest go inside
            // it.
            let mut steps = part.field.split('.');
            let first = steps.next().unwrap_or_default();
            let mut cp = match self.child_named(doc, path, first)? {
                Some(cp) => cp,
                None => match self.member_called(doc, path, first)? {
                    Some(cp) => cp,
                    None => continue,
                },
            };
            let rest: Vec<String> = steps.map(str::to_string).collect();
            if !rest.is_empty() && !self.descend(doc, &mut cp, &rest)? {
                continue;
            }
            let info = self.node(doc, &cp)?;
            let shown = match &part.shows {
                Some(name) => self.shown_instead(doc, path, name)?,
                None => None,
            };
            let reading = if info.composite {
                // Through whatever the field is wrapped in: a JPEG segment's
                // body is a switch inside a sized structure, and the reading
                // wanted is the one at the bottom of that.
                self.record_reading(doc, &cp)?
            } else {
                match &info.value {
                    Value::Bytes { .. } | Value::Unread { .. } => super::listing::byte_text(info.size_bits / 8),
                    v => super::listing::brief(v),
                }
            };
            let words = shown.unwrap_or_else(|| reading.clone());
            if words.is_empty() || words == *part.quiet {
                continue;
            }
            let said = in_words(&part.word, words);
            if let Some(pieces) = pieces.as_deref_mut() {
                let kind = if info.composite { "composite" } else { kind_of(&info.value) };
                let mut piece = LinePiece::of(&info, kind, said.clone(), reading);
                // The parts of this line are joined with a dot. Its first part
                // follows whatever came before the line with a space.
                if !parts.is_empty() {
                    piece.sep = " \u{b7} ";
                }
                pieces.push(piece);
            }
            parts.push(said);
        }
        Ok(parts.join(" \u{b7} "))
    }

    /// The value of the field `name` of the record at `path`, for a line part
    /// that shows it in place of its own. In a function of its own because a
    /// record's line can hold another record's, and a `NodeInfo` in each of
    /// those frames uses up the stack.
    #[cold]
    #[inline(never)]
    fn shown_instead<S: Source>(&mut self, doc: &Document<S>, path: &[usize], name: &str) -> R<Option<String>> {
        let Some(at) = self.child_named(doc, path, name)? else { return Ok(None) };
        Ok(Some(super::listing::brief(&self.node(doc, &at)?.value)))
    }

    /// A field the line leaves out because it measures another, as a piece:
    /// its name and its number, `length 5`. Nothing for a field that is not a
    /// number of some bits, which is not a length to show.
    pub(super) fn measurer_piece<S: Source>(&mut self, doc: &Document<S>, path: &[usize], pieces: &mut Vec<LinePiece>) -> R<()> {
        let info = self.node(doc, path)?;
        if info.composite || info.size_bits == 0 {
            return Ok(());
        }
        let value = super::listing::brief(&info.value);
        if value.is_empty() {
            return Ok(());
        }
        pieces.push(LinePiece::of(&info, kind_of(&info.value), format!("{} {value}", info.name), value));
        Ok(())
    }

    /// One element, as its one line of text.
    ///
    /// A leaf reads as its value does on a shared row. A record reads as its
    /// one-line reading when the format says it has one, and as its name
    /// otherwise: a tensor row saying `x_embedder.bias` is what the listing
    /// shows for it, and the alternative is `[81]`.
    ///
    /// An element with no value because its bytes are in a hole has no text. A
    /// record whose line names a field in a hole reads as its name.
    fn cell<S: Source>(&mut self, doc: &Document<S>, run: &[usize], i: u64, info: &NodeInfo) -> R<Cell> {
        let mut pieces: Vec<LinePiece> = Vec::new();
        let text = match self.cell_text(doc, run, i, info, &mut pieces) {
            Err(e) if Self::ends_at_a_hole(&e) => {
                pieces.clear();
                info.name.clone()
            }
            got => got?,
        };
        Ok(Cell {
            index: i,
            offset_bits: info.offset_bits,
            size_bits: info.size_bits,
            // Only a symbol has anything shorter to say in a cell than it says
            // in a tooltip; a number reads the same in both.
            label: text.clone(),
            text,
            kind: kind_of(&info.value),
            repeat: false,
            contiguous: true,
            problem: info.problem.clone(),
            problems_within: info.problems_within,
            pieces: settle_pieces(pieces, info.offset_bits, info.size_bits),
            unread: info.unread.clone(),
        })
    }

    fn cell_text<S: Source>(&mut self, doc: &Document<S>, run: &[usize], i: u64, info: &NodeInfo, pieces: &mut Vec<LinePiece>) -> R<String> {
        if info.unread.is_some() && !info.composite {
            return Ok(String::new());
        }
        let mut p = run.to_vec();
        p.push(i as usize);
        let (line, contents) = match self.memo[&p].ty.base() {
            Ty::Struct(s) => (s.line.clone(), s.contents.clone()),
            _ => (Vec::new(), None),
        };
        let named_by = match self.memo[&p].ty.base() {
            Ty::Struct(s) => s.named_by.clone(),
            _ => None,
        };
        Ok(if info.composite {
            let inline = matches!(self.memo[&p].ty.base(), Ty::Struct(s) if s.inline);
            // The index is what the path already says; the name a record
            // carries is what the reader cannot see from where the cell is. A
            // record with no name but its index keeps the index, since an
            // empty cell says less than `[81]` does.
            let index = format!("[{i}]");
            let named = info.name.strip_prefix(&index).unwrap_or(&info.name).trim();
            let name = if named.is_empty() { info.name.clone() } else { named.to_string() };
            let said = if !line.is_empty() {
                self.record_line(doc, &p, &line, Some(&mut *pieces))?
            } else if inline {
                let mut parts = Vec::new();
                self.one_line(doc, &p, &mut parts, Some(&mut *pieces))?;
                parts.join(" ")
            } else if let Some(cp) = match &contents {
                Some(field) => self.child_named(doc, &p, field)?,
                None => None,
            } {
                // The field the record is named by is the first piece: the
                // name in front of the line is that field's reading.
                if let Some(by) = &named_by {
                    if let Some(bp) = self.child_named(doc, &p, by)? {
                        let by_info = self.node(doc, &bp)?;
                        pieces.push(LinePiece::of(&by_info, kind_of(&by_info.value), name.clone(), super::listing::brief(&by_info.value)));
                    }
                }
                // A record that says one of its fields is what it holds reads
                // as its name and that field: a pickle opcode and its operand
                // are `SHORT_BINUNICODE float`. With the name alone, the text
                // an instruction pushes was nowhere in the column.
                let mut parts = Vec::new();
                self.one_line(doc, &cp, &mut parts, Some(&mut *pieces))?;
                let held = parts.join(" ");
                if held.is_empty() { String::new() } else { format!("{name} {held}") }
            } else {
                String::new()
            };
            // A line that came out empty is a record whose every part was the
            // reading that says nothing: a JPEG quantisation table at the
            // ordinary precision. Its name is still worth the cell.
            if said.is_empty() { name } else { said }
        } else {
            super::listing::brief(&info.value)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemSource;
    use crate::template::{Endian::*, Expr as E, Ty as T};

    fn doc(bytes: Vec<u8>) -> Document<MemSource> {
        Document::new(MemSource(bytes))
    }

    #[test]
    fn a_unit_after_one_is_singular_in_its_noun() {
        assert_eq!(singular_unit(" bytes of data"), " byte of data");
        assert_eq!(singular_unit(" leaf pages"), " leaf page");
        assert_eq!(singular_unit(" bytes in the file"), " byte in the file");
        assert_eq!(singular_unit(" MCUs"), " MCU");
        assert_eq!(singular_unit(" \u{b5}s per quarter note"), " \u{b5}s per quarter note");
        assert_eq!(singular_unit("-bit"), "-bit");
        assert_eq!(singular_unit(" Hz"), " Hz");
        assert_eq!(singular_unit(" fps"), " fps");
    }

    fn chunk_bytes(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(body);
        if body.len() % 2 == 1 {
            v.push(0);
        }
        v
    }

    /// A WAVE file of 16-bit mono samples, built the way `formats::wav`'s own
    /// tests build one: a `fmt ` chunk saying how wide a sample is, and a
    /// `data` chunk of that many of them. `[3, 2, 2, 0]` is the run of
    /// samples, inside the `Samples` wrapper its table shape hangs on.
    const SAMPLES: &[usize] = &[3, 2, 2, 0];

    fn wav_of(samples: &[i16]) -> Document<MemSource> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
        fmt.extend_from_slice(&1u16.to_le_bytes()); // one channel
        fmt.extend_from_slice(&44_100u32.to_le_bytes());
        fmt.extend_from_slice(&88_200u32.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        let body: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut inner = chunk_bytes(b"fmt ", &fmt);
        inner.extend_from_slice(&chunk_bytes(b"fact", &1234u32.to_le_bytes()));
        inner.extend_from_slice(&chunk_bytes(b"data", &body));
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&((inner.len() + 4) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(&inner);
        doc(out)
    }

    fn wav_eval() -> Evaluator {
        Evaluator::new(crate::formats::builtin("wav").expect("the wav template"))
    }

    /// Seventy-two thousand samples: the case the value table is for, where a
    /// run is far longer than any screenful of it.
    fn long_wav() -> (Document<MemSource>, Evaluator) {
        let samples: Vec<i16> = (0..72_000i32).map(|i| (i % 3001 - 1500) as i16).collect();
        (wav_of(&samples), wav_eval())
    }

    /// A stream of space packets, the case a table of records is for: one
    /// packet carrying something, then filler, then another that carries
    /// something.
    fn packets() -> (Document<MemSource>, Evaluator) {
        fn packet(apid: u16, seq: u16, data: &[u8]) -> Vec<u8> {
            let mut v = apid.to_be_bytes().to_vec();
            v.extend_from_slice(&(0xc000 | seq).to_be_bytes());
            v.extend_from_slice(&((data.len() - 1) as u16).to_be_bytes());
            v.extend_from_slice(data);
            v
        }
        let mut bytes = packet(0xb3, 4903, &[7; 231]);
        for _ in 0..3 {
            bytes.extend_from_slice(&packet(0x7ff, 0, &[0; 8]));
        }
        bytes.extend_from_slice(&packet(0x12, 7, &[1; 8]));
        (doc(bytes), Evaluator::new(crate::formats::builtin("spp").expect("the spp template")))
    }

    /// A record that is nothing but numbers keeps its numbers. A Melco stitch
    /// is a `dx` and a `dy` and no reading of its own, so a run of identical
    /// ones is a straight line and not one sentence written three times. The
    /// commands in the same run do have a reading, and two alike still ditto.
    #[test]
    fn a_record_that_is_only_numbers_is_never_a_repeat() {
        // Three stitches the same length, two identical jumps, one more stitch.
        let bytes = vec![0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x80, 0x04, 0x01, 0x01, 0x80, 0x04, 0x01, 0x01, 0x05, 0x05];
        let d = doc(bytes);
        let mut e = Evaluator::new(crate::formats::builtin("exp").expect("the exp template"));
        let cells = e.run_cells(&d, &[0], 0, u64::MAX, 100).unwrap();
        let said: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(said, ["5 5", "5 5", "5 5", "jump \u{b7} 1 \u{b7} 1", "jump \u{b7} 1 \u{b7} 1", "5 5"]);
        assert_eq!(cells.iter().map(|c| c.repeat).collect::<Vec<_>>(), [false, false, false, false, true, false]);
    }

    /// A part of a line that shows another field's value takes its words from
    /// that field, and is still over the bits of the field it names.
    #[test]
    fn a_line_part_can_show_the_value_worked_out_from_its_field() {
        use crate::template::{Endian::Little, Expr as E, Template, Ty as T, Until};
        let record = T::structure(
            "Record",
            vec![("units", T::u8()), ("code", T::UInt { bits: 8, endian: Little }), ("bytes", T::computed(E::field("units").mul(E::lit(8))))],
        )
        .reads_as(&[("units", "{} bytes", "0"), ("code", "code", "")])
        .line_shows("units", "bytes");
        let d = doc(vec![3, 7, 0, 9]);
        let mut e = Evaluator::new(Template::new("t", T::structure("Root", vec![("records", T::repeat(record, Until::End))])));
        let cells = e.run_cells(&d, &[0], 0, u64::MAX, 10).unwrap();
        // The reading left off is compared with what the line would show.
        assert_eq!(cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["24 bytes \u{b7} code 7", "code 9"]);
        let first = &cells[0].pieces[0];
        assert_eq!((first.name.as_str(), first.text.as_str(), first.value.as_str()), ("units", "24 bytes", "3"));
        assert_eq!((first.offset_bits, first.size_bits, first.here), (0, 8, true));
    }

    /// A record reads as the line its format declares: what tells one from the
    /// next, and not the name they share.
    #[test]
    fn a_record_reads_as_the_line_its_format_declares() {
        let (d, mut e) = packets();
        let cells = e.run_cells(&d, &[0], 0, u64::MAX, 100).unwrap();
        let said: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            said,
            [
                "0xb3 (unrecognised) \u{b7} seq 4903 \u{b7} 231 bytes",
                "idle packet \u{b7} seq 0 \u{b7} 8 bytes",
                "idle packet \u{b7} seq 0 \u{b7} 8 bytes",
                "idle packet \u{b7} seq 0 \u{b7} 8 bytes",
                "0x12 (unrecognised) \u{b7} seq 7 \u{b7} 8 bytes",
            ]
        );
    }

    /// The filler is marked as repeating rather than said again, and what it
    /// repeats is the packet before it in the file: a window that opens partway
    /// through a stretch of filler says the same about it as one that opened
    /// before the stretch began.
    #[test]
    fn a_record_that_reads_as_the_one_before_it_is_marked_a_repeat() {
        let (d, mut e) = packets();
        let cells = e.run_cells(&d, &[0], 0, u64::MAX, 100).unwrap();
        assert_eq!(cells.iter().map(|c| c.repeat).collect::<Vec<_>>(), [false, false, true, true, false]);
        // The third idle packet, with the two before it off the top of the
        // window. It is still a repeat, and its text is still what it says.
        let third = 237 + 14 * 2;
        let cells = e.run_cells(&d, &[0], third * 8, u64::MAX, 100).unwrap();
        assert_eq!(cells[0].index, 3);
        assert!(cells[0].repeat, "the window's first packet lost its repeat: {:?}", cells[0]);
        assert_eq!(cells[0].text, "idle packet \u{b7} seq 0 \u{b7} 8 bytes");
        // The first record of a run has nothing before it to repeat.
        let cells = e.run_cells(&d, &[0], 0, 8, 100).unwrap();
        assert!(!cells[0].repeat);
    }

    /// A run of numbers is a table whose cells are the data, so nothing in it
    /// is ever dropped for reading as the number before it.
    #[test]
    fn a_run_of_numbers_repeats_its_numbers() {
        let (d, mut e) = (wav_of(&[7, 7, 7, 7]), wav_eval());
        let run = e.node(&d, SAMPLES).unwrap();
        let cells = e.run_cells(&d, SAMPLES, run.offset_bits, run.offset_bits + run.size_bits, 100).unwrap();
        assert!(cells.iter().all(|c| !c.repeat && c.label == "7"), "{cells:?}");
    }

    /// A window in the middle of a long run answers with the elements over it
    /// and no others, numbered as they are in the run.
    #[test]
    fn a_window_in_the_middle_of_a_run_is_the_elements_over_it() {
        let (d, mut e) = long_wav();
        let run = e.node(&d, SAMPLES).unwrap();
        assert_eq!(run.child_count, 72_000);
        let from = run.offset_bits + 36_000 * 16;
        let cells = e.run_cells(&d, SAMPLES, from, from + 1_000 * 16, 4_000).unwrap();
        assert_eq!(cells.len(), 1_000);
        assert_eq!(cells[0].index, 36_000);
        assert_eq!(cells[0].offset_bits, from);
        assert_eq!(cells[0].size_bits, 16);
        assert_eq!(cells.last().unwrap().index, 36_999);
        assert_eq!(cells[0].kind, "int");
        assert!(cells.iter().all(|c| c.contiguous));
        // The text is the same reading the listing gives the field.
        assert_eq!(cells[0].text, (36_000i32 % 3001 - 1500).to_string());
        // A number has nothing shorter to say in a cell than in a tooltip.
        assert!(cells.iter().all(|c| c.label == c.text));
    }

    /// The window is clamped to the run at both ends: a screen that starts
    /// before the run begins starts at its first element, and one that runs
    /// past the end stops at its last.
    #[test]
    fn a_window_over_the_edges_of_a_run_stops_at_them() {
        let (d, mut e) = long_wav();
        let run = e.node(&d, SAMPLES).unwrap();
        let end = run.offset_bits + run.size_bits;
        let head = e.run_cells(&d, SAMPLES, 0, run.offset_bits + 4 * 16, 100).unwrap();
        assert_eq!(head.len(), 4);
        assert_eq!(head[0].index, 0);
        assert_eq!(head[0].offset_bits, run.offset_bits);
        let tail = e.run_cells(&d, SAMPLES, end - 3 * 16, end + 8_000, 100).unwrap();
        assert_eq!(tail.len(), 3);
        assert_eq!(tail.last().unwrap().index, 71_999);
        assert_eq!(tail.last().unwrap().offset_bits + tail.last().unwrap().size_bits, end);
        // Wholly past the run, and wholly before it: nothing, not an error.
        assert!(e.run_cells(&d, SAMPLES, end, end + 8_000, 100).unwrap().is_empty());
        assert!(e.run_cells(&d, SAMPLES, 0, 8, 100).unwrap().is_empty());
    }

    /// `max` cuts the answer short at the front of the window rather than
    /// sampling it.
    #[test]
    fn max_cuts_the_answer_short_at_the_front() {
        let (d, mut e) = long_wav();
        let run = e.node(&d, SAMPLES).unwrap();
        let from = run.offset_bits + 100 * 16;
        let cells = e.run_cells(&d, SAMPLES, from, from + 500 * 16, 7).unwrap();
        assert_eq!(cells.len(), 7);
        assert_eq!(cells[0].index, 100);
        assert_eq!(cells[6].index, 106);
    }

    /// Reaching an element in the middle of a fixed-width run is arithmetic,
    /// not a walk: the run is placed by `stride`, so asking for the element at
    /// bit 36,000 x 16 puts a handful of nodes in memory rather than 36,000.
    #[test]
    fn an_element_of_a_fixed_width_run_costs_a_constant() {
        let (d, mut e) = long_wav();
        e.node(&d, SAMPLES).unwrap();
        let before = e.memo.len();
        e.node(&d, &[3, 2, 2, 0, 36_000]).unwrap();
        let grew = e.memo.len() - before;
        assert!(grew < 8, "{grew} nodes placed to reach element 36,000 of a fixed-width run");
    }

    /// And so is a screenful of them: a thousand cells cost a thousand nodes
    /// and not thirty-seven thousand.
    #[test]
    fn a_screenful_of_a_fixed_width_run_places_only_the_screenful() {
        let (d, mut e) = long_wav();
        let run = e.node(&d, SAMPLES).unwrap();
        let before = e.memo.len();
        let from = run.offset_bits + 36_000 * 16;
        let cells = e.run_cells(&d, SAMPLES, from, from + 1_000 * 16, 4_000).unwrap();
        let grew = e.memo.len() - before;
        assert_eq!(cells.len(), 1_000);
        assert!(grew < 1_100, "{grew} nodes placed for a window of 1,000 elements");
    }

    /// Roughly how long a screenful costs, cold and then warm. Not an
    /// assertion about a machine's speed; the bound is that neither call is
    /// the length of the run.
    #[test]
    fn a_screenful_of_a_long_run_is_quick() {
        let (d, mut e) = long_wav();
        let run = e.node(&d, SAMPLES).unwrap();
        let from = run.offset_bits + 36_000 * 16;
        let cold = std::time::Instant::now();
        e.run_cells(&d, SAMPLES, from, from + 1_000 * 16, 4_000).unwrap();
        let cold = cold.elapsed();
        let warm = std::time::Instant::now();
        e.run_cells(&d, SAMPLES, from, from + 1_000 * 16, 4_000).unwrap();
        let warm = warm.elapsed();
        eprintln!("run_cells over 1,000 of 72,000 samples: cold {cold:?}, warm {warm:?}");
        assert!(cold.as_millis() < 500, "a screenful took {cold:?}");
    }

    /// Elements whose width is only known by reading them: a run of leb128
    /// numbers, where nothing but the walk says where element 20,000 starts.
    fn varint_run() -> (Document<MemSource>, Evaluator) {
        fn leb(mut v: u64, out: &mut Vec<u8>) {
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                out.push(if v == 0 { b } else { b | 0x80 });
                if v == 0 {
                    break;
                }
            }
        }
        let n = 30_000u64;
        let mut bytes = Vec::new();
        leb(n, &mut bytes);
        // Values that need one, two and three bytes in turn, so no stride
        // could ever place them.
        for i in 0..n {
            let v = match i % 3 {
                0 => i % 100,
                1 => 200 + i % 1000,
                _ => 40_000 + i % 1000,
            };
            leb(v, &mut bytes);
        }
        let t = Template::new(
            "t",
            T::structure("Root", vec![("n", T::leb_u()), ("xs", T::array(T::leb_u(), E::field("n")))]),
        );
        (doc(bytes), Evaluator::new(t))
    }

    #[test]
    fn a_run_of_variable_width_elements_is_walked_to_the_window() {
        let (d, mut e) = varint_run();
        let run = e.node(&d, &[1]).unwrap();
        assert_eq!(run.child_count, 30_000);
        // Where element 20,000 is, asked the ordinary way, so the window can
        // be checked against it.
        let at = e.node(&d, &[1, 20_000]).unwrap();
        let cells = e.run_cells(&d, &[1], at.offset_bits, at.offset_bits + 40 * 8, 4_000).unwrap();
        assert_eq!(cells[0].index, 20_000);
        assert_eq!(cells[0].offset_bits, at.offset_bits);
        assert_eq!(cells[0].text, super::listing::brief(&at.value));
        // In order, with no gaps: each starts where the one before it ended.
        for w in cells.windows(2) {
            assert_eq!(w[1].index, w[0].index + 1);
            assert_eq!(w[1].offset_bits, w[0].offset_bits + w[0].size_bits);
        }
        // Nothing runs past the window's far edge.
        let last = cells.last().unwrap();
        assert!(last.offset_bits < at.offset_bits + 40 * 8);
        assert!(cells.iter().any(|c| c.size_bits == 24), "no three-byte element in {} cells", cells.len());
    }

    /// A window further on does not walk the run again from the start: the
    /// walk carries on from where the last one stopped.
    #[test]
    fn a_second_window_of_a_walked_run_carries_on_from_the_first() {
        let (d, mut e) = varint_run();
        let at = e.node(&d, &[1, 20_000]).unwrap();
        e.run_cells(&d, &[1], at.offset_bits, at.offset_bits + 200 * 8, 4_000).unwrap();
        let settled = e.memo.len();
        let next = e.node(&d, &[1, 20_100]).unwrap();
        let cells = e.run_cells(&d, &[1], next.offset_bits, next.offset_bits + 200 * 8, 4_000).unwrap();
        assert_eq!(cells[0].index, 20_100);
        let grew = e.memo.len().saturating_sub(settled);
        assert!(grew < 400, "{grew} nodes placed for the next window of a walked run");
    }

    /// One cell per record, reading as the record's name, since these say
    /// nothing on one line of their own.
    #[test]
    fn a_run_of_records_is_one_cell_each() {
        let t = Template::new(
            "t",
            T::structure(
                "Root",
                vec![(
                    "rows",
                    T::array(T::structure("Row", vec![("a", T::u8()), ("b", T::u16(Big))]), E::lit(64)),
                )],
            ),
        );
        let d = doc((0..64u8).flat_map(|i| [i, 0, i]).collect());
        let mut e = Evaluator::new(t);
        let run = e.node(&d, &[0]).unwrap();
        assert_eq!(run.child_count, 64);
        let from = run.offset_bits + 10 * 24;
        let cells = e.run_cells(&d, &[0], from, from + 5 * 24, 100).unwrap();
        assert_eq!(cells.len(), 5);
        assert_eq!(cells[0].index, 10);
        assert_eq!(cells[0].size_bits, 24, "a record is one cell, not one per field");
        assert_eq!(cells[0].kind, "composite");
        assert_eq!(cells[0].text, "[10]");
    }

    /// A record that names the field it holds reads as its name and that
    /// field, so the text a pickle instruction pushes is beside the opcode.
    #[test]
    fn a_record_with_contents_reads_as_its_name_and_what_it_holds() {
        // PROTO 4, then `float` pushed and filed, a one-byte integer, and STOP.
        let d = doc(b"\x80\x04\x8c\x05float\x94K\x07.".to_vec());
        let mut e = Evaluator::new(crate::formats::pickle::pickle());
        let run = e.node(&d, &[]).unwrap();
        let cells = e.run_cells(&d, &[], 0, run.size_bits, 100).unwrap();
        let said: Vec<&str> = cells.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(said, ["PROTO 4", "SHORT_BINUNICODE float", "MEMOIZE", "BININT1 7", "STOP"]);
    }

    /// A pickle instruction is three fields a reader can select one at a
    /// time: the opcode, the length it leaves off its line, and the text.
    #[test]
    fn a_pickle_instruction_cell_has_a_piece_per_field() {
        let d = doc(b"\x80\x04\x8c\x05numpy\x94.".to_vec());
        let mut e = Evaluator::new(crate::formats::pickle::pickle());
        let run = e.node(&d, &[]).unwrap();
        let cells = e.run_cells(&d, &[], 0, run.size_bits, 100).unwrap();
        let op = &cells[1];
        assert_eq!(op.text, "SHORT_BINUNICODE numpy", "the line itself is unchanged");
        let got: Vec<(Vec<usize>, u64, u64, &str, &str, &str, bool)> = op
            .pieces
            .iter()
            .map(|p| (p.path.clone(), p.offset_bits, p.size_bits, p.kind, p.text.as_str(), p.value.as_str(), p.here))
            .collect();
        assert_eq!(
            got,
            [
                (vec![1, 0], 16, 8, "enum", "SHORT_BINUNICODE", "SHORT_BINUNICODE", true),
                (vec![1, 1, 0], 24, 8, "uint", "length 5", "5", true),
                (vec![1, 1, 1], 32, 40, "str", "numpy", "numpy", true),
            ]
        );
        assert_eq!((op.pieces[1].name.as_str(), op.pieces[1].type_name.as_str()), ("length", "u8"));
        // An instruction with nothing after its opcode is one field, and is
        // drawn as one cell as it always was.
        assert!(cells[2].pieces.is_empty(), "MEMOIZE: {:?}", cells[2].pieces);
        // An opcode is written in hex, the way pickletools and every hex dump
        // of the format write it.
        assert!(matches!(e.node(&d, &[1, 0]).unwrap().value, Value::Enum { raw: 0x8c, hex: true, .. }));
    }

    /// A record whose format declares its line has a piece per part of that
    /// line, in the line's order, over the bits of the field each part reads.
    #[test]
    fn a_declared_line_has_a_piece_per_part() {
        let (d, mut e) = packets();
        let cells = e.run_cells(&d, &[0], 0, u64::MAX, 100).unwrap();
        let first = &cells[0];
        let texts: Vec<&str> = first.pieces.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["0xb3 (unrecognised)", "seq 4903", "231 bytes"]);
        assert!(first.pieces.iter().all(|p| p.here));
        assert!(first.pieces.iter().all(|p| p.offset_bits >= first.offset_bits && p.offset_bits + p.size_bits <= first.offset_bits + first.size_bits));
        // The apid is the low eleven bits of the first two bytes.
        assert_eq!((first.pieces[0].offset_bits, first.pieces[0].size_bits), (5, 11));
        assert_eq!(first.pieces[1].value, "4903");
        // Joined as the line is: a dot between the parts.
        assert_eq!(first.pieces.iter().skip(1).map(|p| p.sep).collect::<Vec<_>>(), [" \u{b7} ", " \u{b7} "]);
    }

    /// A structure drawn on one row of the annotation column, in a list too
    /// short to fold, carries a piece per field on its span: the chip draws
    /// each one apart.
    #[test]
    fn a_one_row_span_has_a_piece_per_field() {
        let t = Template::new(
            "t",
            T::structure(
                "Root",
                vec![("rows", T::array(T::inline_structure("Row", vec![("a", T::u8()), ("b", T::u16(Big))]), E::lit(3)))],
            ),
        );
        let d = doc(vec![1, 0, 2, 3, 0, 4, 5, 0, 6]);
        let mut e = Evaluator::new(t);
        let spans = e.spans(&d, 0, 9 * 8, 100).unwrap();
        let row = spans.iter().find(|s| s.path == [0, 1]).expect("the second row as one span");
        assert_eq!(row.line.as_deref(), Some("3 4"));
        let got: Vec<(Vec<usize>, u64, u64, &str, &str)> =
            row.pieces.iter().map(|p| (p.path.clone(), p.offset_bits, p.size_bits, p.kind, p.text.as_str())).collect();
        assert_eq!(got, [(vec![0, 1, 0], 24, 8, "uint", "3"), (vec![0, 1, 1], 32, 16, "uint", "4")]);
        assert!(row.pieces.iter().all(|p| p.here && p.sep == " "));
    }

    /// A record the format says reads on one row reads that way in a cell too,
    /// so the value table and the listing say the same thing about it.
    #[test]
    fn a_record_that_reads_on_one_row_reads_that_way_in_a_cell() {
        let t = Template::new(
            "t",
            T::structure(
                "Root",
                vec![(
                    "rows",
                    T::array(T::inline_structure("Row", vec![("a", T::u8()), ("b", T::u8())]), E::lit(64)),
                )],
            ),
        );
        let d = doc((0..64u8).flat_map(|i| [i, i + 1]).collect());
        let mut e = Evaluator::new(t);
        let run = e.node(&d, &[0]).unwrap();
        let from = run.offset_bits + 10 * 16;
        let cells = e.run_cells(&d, &[0], from, from + 16, 100).unwrap();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].text, "10 11");
    }

    /// Bytes that have not arrived come back as `Pending` with the chunks to
    /// fetch, the way `children` does, rather than as an empty table that
    /// would read as a run of no elements.
    #[test]
    fn a_window_over_bytes_that_have_not_arrived_asks_for_them() {
        use crate::source::ChunkStore;
        let t = Template::new(
            "t",
            T::structure("Root", vec![("n", T::u8()), ("xs", T::array(T::u16(Big), E::field("n")))]),
        );
        let mut d = Document::new(ChunkStore::new(65, 8, 16));
        let mut e = Evaluator::new(t);
        // The count is in the first chunk, so the run is there to be asked
        // about; the elements the window wants are in one that is not.
        d.source_mut().insert(0, vec![32, 0, 1, 0, 2, 0, 3, 0].into_boxed_slice());
        let run = e.node(&d, &[1]).unwrap();
        assert_eq!(run.child_count, 32);
        let from = run.offset_bits + 20 * 16;
        match e.run_cells(&d, &[1], from, from + 4 * 16, 100) {
            Err(EvalError::Pending(missing)) => assert!(!missing.is_empty()),
            other => panic!("a window over missing bytes answered {other:?}"),
        }
    }

    /// The symbols of a deflate block, read off the trace rather than placed:
    /// each is the bits the decoder read for it, named as the listing names it.
    fn zlib_of(content: &[u8]) -> (Document<MemSource>, Evaluator) {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(content, 6);
        (doc(packed), Evaluator::new(crate::formats::builtin("zlib").unwrap()))
    }

    #[test]
    fn the_symbols_of_a_traced_block_are_cells() {
        let (d, mut e) = zlib_of(b"abcabcabcabcabcabcabcabcabcabc");
        let block = e.node(&d, &[6, 1, 0]).unwrap();
        let cells = e
            .run_cells(&d, &[6, 1, 0], block.offset_bits, block.offset_bits + block.size_bits, 10_000)
            .unwrap();
        assert!(!cells.is_empty());
        assert!(cells.iter().all(|c| c.kind == "symbol"));
        assert_eq!(cells[0].index, 0);
        assert_eq!(cells[0].text, "literal 'a'");
        assert_eq!(cells.last().unwrap().text, "end of block");
        assert!(cells.iter().any(|c| c.text.starts_with("match ")), "no match among the symbols");
        // What the cell shows is shorter than what the tooltip says: a literal
        // is the byte itself, so a row of them reads as the text the block
        // produces, and a match is its two numbers with an arrow back to where
        // the bytes come from.
        assert_eq!(cells[0].label, "a");
        assert_eq!(cells.last().unwrap().label, "end of block");
        let m = cells.iter().find(|c| c.text.starts_with("match ")).expect("a match");
        let numbers = m.text.strip_prefix("match ").unwrap().split(" back ").collect::<Vec<_>>();
        let want = if numbers[1] == "1" { format!("\u{d7}{}", numbers[0]) } else { numbers.join("\u{2190}") };
        assert_eq!(m.label, want);
        // The symbols follow one another with nothing in between, and the
        // first starts after the block's header rather than at the block.
        assert!(cells[0].offset_bits > block.offset_bits);
        for w in cells.windows(2) {
            assert_eq!(w[1].index, w[0].index + 1);
            assert_eq!(w[1].offset_bits, w[0].offset_bits + w[0].size_bits);
        }
        // The count agrees with what the block's own entry claims.
        let spans = e.spans(&d, block.offset_bits, block.offset_bits + block.size_bits, 100).unwrap();
        let entry = spans.iter().find(|s| s.name.contains("block")).expect("a block entry");
        assert_eq!(entry.count, cells.len() as u64);
    }

    /// A window over part of a block is the symbols over that part, numbered
    /// where they are in the block.
    #[test]
    fn a_window_over_part_of_a_block_is_the_symbols_over_it() {
        let (d, mut e) = zlib_of(&"the shape of the shape of the shape. ".repeat(400).into_bytes());
        let block = e.node(&d, &[6, 1, 0]).unwrap();
        let whole = e
            .run_cells(&d, &[6, 1, 0], block.offset_bits, block.offset_bits + block.size_bits, 100_000)
            .unwrap();
        assert!(whole.len() > 40, "only {} symbols", whole.len());
        let mid = whole[whole.len() / 2].clone();
        let window = e.run_cells(&d, &[6, 1, 0], mid.offset_bits, mid.offset_bits + 200, 10_000).unwrap();
        assert_eq!(window[0], mid);
        for w in window.windows(2) {
            assert_eq!(w[1].index, w[0].index + 1);
        }
        assert!(window.last().unwrap().offset_bits < mid.offset_bits + 200);
    }

    // ----- packed quantised blocks -----

    /// A GGUF file of one tensor of `ty`, holding `weights` numbers, with
    /// `payload` as its bytes. The same file `gguf`'s own tests build for
    /// `a_quantised_tensor_reads_as_the_blocks_its_type_packs`, with the count
    /// left open: a K type packs 256 weights to a block, so the sixty-four a
    /// fixed count would give are no block at all.
    fn gguf_tensor(ty: u32, weights: u64, payload: &[u8]) -> Document<MemSource> {
        let name = b"blk.0.ffn_up.weight";
        let mut b = b"GGUF".to_vec();
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&1u64.to_le_bytes()); // tensors
        b.extend_from_slice(&0u64.to_le_bytes()); // metadata entries
        b.extend_from_slice(&(name.len() as u64).to_le_bytes());
        b.extend_from_slice(name);
        b.extend_from_slice(&1u32.to_le_bytes()); // one dimension
        b.extend_from_slice(&weights.to_le_bytes());
        b.extend_from_slice(&ty.to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes()); // at the start of the data
        b.resize(b.len().div_ceil(32) * 32, 0);
        b.extend_from_slice(payload);
        doc(b)
    }

    /// The half-precision bits of 1.0, so that a weight's value is the stored
    /// integer and the arithmetic is checkable by eye.
    const ONE: [u8; 2] = [0x00, 0x3C];

    fn gguf() -> Evaluator {
        Evaluator::new(crate::formats::builtin("gguf").expect("the gguf template"))
    }

    /// The tensor's run of blocks, which is what the value table is asked
    /// about.
    const BLOCKS: &[usize] = &[6, 0];

    /// Two `q4_0` blocks: a scale and thirty-two nibbles apiece.
    fn q4_0_pair() -> (Document<MemSource>, Evaluator) {
        let mut payload = Vec::new();
        for block in 0..2u8 {
            payload.extend_from_slice(&ONE);
            // Block 0: every byte 0x9A, so the low nibble is 10 and the high
            // one 9, which are 2 and 1 once the bias of eight comes off.
            // Block 1: 0x10, which is -8 and -7.
            payload.extend(std::iter::repeat_n(if block == 0 { 0x9A } else { 0x10 }, 16));
        }
        (gguf_tensor(2, 64, &payload), gguf())
    }

    /// A tensor of packed weights reads as the weights, not as one entry per
    /// block, and they come in the order of the bytes: the scale, then the
    /// high half of the first `qs` byte, then its low half.
    #[test]
    fn a_quantised_run_is_the_weights_the_blocks_hold() {
        let (d, mut e) = q4_0_pair();
        let run = e.node(&d, BLOCKS).unwrap();
        assert_eq!(run.child_count, 2, "two blocks");
        let at = run.offset_bits;
        let cells = e.run_cells(&d, BLOCKS, at, at + run.size_bits, 10_000).unwrap();
        // A scale and thirty-two weights from each block.
        assert_eq!(cells.len(), 2 * 33);
        // The scale, as the listing writes the half float and not as the
        // nineteen digits the number expands to.
        assert_eq!(cells[0].kind, "scale");
        assert_eq!((cells[0].offset_bits, cells[0].size_bits), (at, 16));
        assert_eq!(cells[0].label, "1");
        assert_eq!(cells[0].text, "d \u{b7} 1");
        // Weight 16 is the top half of the byte weight 0 is the bottom half
        // of, so the reader meets it first.
        assert_eq!((cells[1].offset_bits, cells[1].size_bits), (at + 16, 4));
        assert_eq!(cells[1].kind, "int");
        assert_eq!(cells[1].label, "1");
        assert_eq!(cells[1].text, "weight 16 \u{b7} stored 1 \u{b7} value 1");
        assert_eq!(cells[2].offset_bits, at + 20);
        assert_eq!(cells[2].text, "weight 0 \u{b7} stored 2 \u{b7} value 2");
        assert_eq!(cells[3].text, "weight 17 \u{b7} stored 1 \u{b7} value 1");
        // Every cell belongs to the block it is in, since that is all a click
        // can select, and the whole run is in the order of the bytes.
        assert!(cells[..33].iter().all(|c| c.index == 0));
        assert!(cells[33..].iter().all(|c| c.index == 1));
        for w in cells.windows(2) {
            assert!(w[1].offset_bits >= w[0].offset_bits + w[0].size_bits, "{:?} then {:?}", w[0], w[1]);
        }
        // A nibble is four bits in a row, so the table can lay it against the
        // byte it is half of.
        assert!(cells.iter().all(|c| c.contiguous));
        // The second block's numbers are its own.
        assert_eq!(cells[34].text, "weight 16 \u{b7} stored -7 \u{b7} value -7");
        assert_eq!(cells[35].text, "weight 0 \u{b7} stored -8 \u{b7} value -8");
    }

    /// A window over the second block is the second block's cells: nothing of
    /// the block before it, and the first weight is the one the window starts
    /// on rather than the first of the tensor.
    #[test]
    fn a_window_over_one_block_is_that_blocks_weights() {
        let (d, mut e) = q4_0_pair();
        let second = e.node(&d, &[6, 0, 1]).unwrap();
        let cells = e.run_cells(&d, BLOCKS, second.offset_bits, second.offset_bits + second.size_bits, 10_000).unwrap();
        assert_eq!(cells.len(), 33);
        assert!(cells.iter().all(|c| c.index == 1));
        assert_eq!(cells[0].offset_bits, second.offset_bits);
        // Half a block: the cells over those bits and no others.
        let half = second.offset_bits + 9 * 8;
        let part = e.run_cells(&d, BLOCKS, half, half + 2 * 8, 10_000).unwrap();
        assert_eq!(part.len(), 4, "two bytes of nibbles");
        assert!(part.iter().all(|c| c.offset_bits >= half && c.offset_bits < half + 2 * 8));
        assert_eq!(part[0].text, "weight 23 \u{b7} stored -7 \u{b7} value -7");
    }

    /// `max` counts cells, not blocks: a screenful of a tensor is thousands of
    /// weights, and the answer stops where it is asked to.
    #[test]
    fn max_counts_the_weights_and_not_the_blocks() {
        let (d, mut e) = q4_0_pair();
        let run = e.node(&d, BLOCKS).unwrap();
        let cells = e.run_cells(&d, BLOCKS, run.offset_bits, run.offset_bits + run.size_bits, 5).unwrap();
        assert_eq!(cells.len(), 5);
        assert_eq!(cells[0].kind, "scale");
    }

    /// A `q5_0` weight keeps its fifth bit in `qh`, bytes away from the four
    /// in `qs`, so no run of bits on the row is the weight. The cell says so,
    /// and the view lays those out uniformly rather than against the bytes.
    #[test]
    fn a_five_bit_weight_is_not_one_run_of_bits() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&ONE); // d
        payload.extend_from_slice(&1u32.to_le_bytes()); // qh: weight 0's fifth bit
        payload.extend(std::iter::repeat_n(0x21u8, 16)); // low 1, high 2
        let d = gguf_tensor(6, 32, &payload);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let cells = e.run_cells(&d, BLOCKS, run.offset_bits, run.offset_bits + run.size_bits, 10_000).unwrap();
        assert_eq!(cells.len(), 33);
        // The scale is where it is written and is one run; no weight is.
        assert_eq!(cells[0].kind, "scale");
        assert!(cells[0].contiguous);
        assert!(cells[1..].iter().all(|c| !c.contiguous), "a five-bit weight claimed to be one run");
        // The weights start after `qh`, at the first byte of `qs`.
        assert_eq!(cells[1].offset_bits, run.offset_bits + 6 * 8);
        // Weight 16 is the high nibble, 2, and nothing in `qh` is set for it.
        assert_eq!(cells[1].text, "weight 16 \u{b7} stored -14 \u{b7} value -14");
        // Weight 0 is the low nibble, 1, with the fifth bit set above it: 17,
        // which is 1 once the bias of sixteen comes off.
        assert_eq!(cells[2].text, "weight 0 \u{b7} stored 1 \u{b7} value 1");
    }

    /// Eight-bit weights are a byte each, so a `q8_0` block is thirty-two
    /// cells of eight bits, one under every byte after the scale.
    #[test]
    fn a_q8_0_block_is_a_cell_a_byte() {
        let mut payload = ONE.to_vec();
        payload.extend((0..32u8).map(|i| i.wrapping_sub(4)));
        let d = gguf_tensor(8, 32, &payload);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let at = run.offset_bits;
        let cells = e.run_cells(&d, BLOCKS, at, at + run.size_bits, 10_000).unwrap();
        assert_eq!(cells.len(), 33);
        let weights = &cells[1..];
        assert_eq!(weights.len(), 32);
        assert!(weights.iter().all(|c| c.size_bits == 8 && c.contiguous && c.kind == "int"));
        for (j, c) in weights.iter().enumerate() {
            assert_eq!(c.offset_bits, at + (2 + j as u64) * 8);
        }
        // Read signed rather than biased, which is what the eight-bit types do.
        assert_eq!(weights[0].text, "weight 0 \u{b7} stored -4 \u{b7} value -4");
        assert_eq!(weights[0].label, "-4");
        assert_eq!(weights[31].text, "weight 31 \u{b7} stored 27 \u{b7} value 27");
    }

    /// A block whose weights come out of a table only ggml has stays one cell:
    /// the editor can say how big it is and will not invent what is inside it.
    #[test]
    fn a_block_this_crate_cannot_unpack_is_still_one_cell() {
        // IQ2_XXS: 256 weights in 66 bytes.
        let d = gguf_tensor(16, 256, &[0x5A; 66]);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let cells = e.run_cells(&d, BLOCKS, run.offset_bits, run.offset_bits + run.size_bits, 10_000).unwrap();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].kind, "composite");
        assert_eq!((cells[0].offset_bits, cells[0].size_bits), (run.offset_bits, 66 * 8));
    }

    /// A K type's scale is written after its weights, so the cells are in the
    /// order of the bytes and not scale-first, and the six-bit group scales in
    /// between get no cells of their own this round.
    #[test]
    fn a_k_types_scale_is_a_cell_where_the_scale_is() {
        // Q2_K: scales[16], qs[64], d, dmin.
        let d = gguf_tensor(10, 256, &[0x11; 84]);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let at = run.offset_bits;
        let cells = e.run_cells(&d, BLOCKS, at, at + run.size_bits, 10_000).unwrap();
        assert_eq!(cells.len(), 256 + 2, "256 weights, a scale and a minimum");
        // The sixteen bytes of group scales are nobody's cell; the weights
        // start at `qs`.
        assert_eq!(cells[0].offset_bits, at + 16 * 8);
        assert_eq!(cells[0].size_bits, 2);
        let scales: Vec<&Cell> = cells.iter().filter(|c| c.kind == "scale").collect();
        assert_eq!(scales.len(), 2);
        assert_eq!(scales[0].offset_bits, at + 80 * 8);
        assert!(scales[0].text.starts_with("d \u{b7} "));
        assert!(scales[1].text.starts_with("dmin \u{b7} "));
        // And they are last, because that is where they are written.
        assert_eq!(cells[cells.len() - 2].kind, "scale");
        assert_eq!(cells[cells.len() - 1].kind, "scale");
    }

    /// A `q4_1` pairs its scale with a minimum, and the cell names which is
    /// which so the two are not read as two scales.
    #[test]
    fn a_scale_cell_says_which_scale_it_is() {
        let mut payload = ONE.to_vec();
        payload.extend_from_slice(&ONE); // m
        payload.extend(std::iter::repeat_n(0x30u8, 16));
        let d = gguf_tensor(3, 32, &payload);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let cells = e.run_cells(&d, BLOCKS, run.offset_bits, run.offset_bits + run.size_bits, 10_000).unwrap();
        assert_eq!(cells[0].text, "d \u{b7} 1");
        assert_eq!(cells[1].text, "m \u{b7} 1");
        // Nothing is taken off a `q4_1` nibble, and the minimum is added.
        assert_eq!(cells[2].text, "weight 16 \u{b7} stored 3 \u{b7} value 4");
        assert_eq!(cells[3].text, "weight 0 \u{b7} stored 0 \u{b7} value 1");
    }

    /// A scale off a real model, rather than the 1.0 the other tests use so
    /// that their arithmetic is checkable. The cell says what the listing says
    /// about the same field, which for a half float is the few digits it takes
    /// to tell it from its neighbours and not the nineteen the number expands
    /// to. How short that is stays `brief`'s business, since the chip and the
    /// cell have to agree.
    #[test]
    fn a_scale_cell_reads_as_the_listing_reads_the_field() {
        let mut payload = vec![0x35, 0x1C]; // f16 0.00411
        payload.extend(std::iter::repeat_n(0x9Au8, 16));
        let d = gguf_tensor(2, 32, &payload);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        let cells = e.run_cells(&d, BLOCKS, run.offset_bits, run.offset_bits + run.size_bits, 10_000).unwrap();
        let scale = e.node(&d, &[6, 0, 0, 0]).unwrap();
        assert_eq!(cells[0].label, super::listing::brief(&scale.value));
        assert_eq!(cells[0].label, "0.00411");
        assert_eq!(cells[0].text, "d \u{b7} 0.00411");
        // A weight's value is cut to four digits, which is as much as a scale
        // stored in sixteen bits can justify. It is the scale times the stored
        // integer worked out in full and then shortened, which the value panel
        // does the same way, so the two agree with one another rather than
        // with the shortest decimal the scale itself reads as.
        assert_eq!(cells[1].text, "weight 16 \u{b7} stored 1 \u{b7} value 0.004108");
        assert_eq!(cells[2].text, "weight 0 \u{b7} stored 2 \u{b7} value 0.008217");
    }

    /// Four significant digits, the way the value panel writes a weight, so
    /// the panel and the table say the same thing about the same number.
    #[test]
    fn a_weights_value_is_four_significant_digits() {
        assert_eq!(num(0.0), "0");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(2.0), "2");
        assert_eq!(num(-0.012345678), "-0.01235");
        assert_eq!(num(0.004110336303710938), "0.00411");
        assert_eq!(num(123456.0), "1.23e+5");
        assert_eq!(num(0.0000123), "1.23e-5");
    }

    /// A tensor big enough to scroll through, asked for one screenful of it.
    /// The bound is that a window costs the window and not the tensor.
    #[test]
    fn a_screenful_of_a_quantised_tensor_is_quick() {
        // Sixty-four `q4_k` blocks: 144 bytes and 256 weights each.
        let d = gguf_tensor(12, 256 * 64, &vec![0x5Au8; 144 * 64]);
        let mut e = gguf();
        let run = e.node(&d, BLOCKS).unwrap();
        assert_eq!(run.child_count, 64);
        // A screenful of hex at sixteen bytes a row: thirty-two rows, which is
        // three and a half blocks and something over nine hundred weights.
        let from = run.offset_bits + 30 * 144 * 8;
        let cold = std::time::Instant::now();
        let cells = e.run_cells(&d, BLOCKS, from, from + 512 * 8, 4_000).unwrap();
        let cold = cold.elapsed();
        let warm = std::time::Instant::now();
        e.run_cells(&d, BLOCKS, from, from + 512 * 8, 4_000).unwrap();
        let warm = warm.elapsed();
        eprintln!("run_cells over {} weights of a q4_k tensor: cold {cold:?}, warm {warm:?}", cells.len());
        assert!(cells.len() > 900, "only {} cells over 512 bytes of q4_k", cells.len());
        assert!(cold.as_millis() < 500, "a screenful took {cold:?}");
    }
}
