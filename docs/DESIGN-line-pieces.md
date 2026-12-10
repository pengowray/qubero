# Records read on one line, drawn a field at a time

Owner-approved design, built 2026-12-10/11. Two parts: segments in the hex
view's field column, and an enum editor in the inspector.

## The problem

A pickle op is a structure of `code` (an enum) and `operand`. In a folded run
(more than `COLLAPSE_COMPLEX_RUN` ops), `run_cells` made one cell per op, e.g.
`SHORT_BINUNICODE numpy` over all 7 bytes, and a click selected `code` only.
The operand's `length` and `text` could not be selected on their own. The
inspector showed the 1-byte opcode in a text box, so it looked like a string.

## Core: `LinePiece`

`crates/core/src/eval/cells.rs` defines `LinePiece`: one field of a record's
one-line reading, with its path, `offset_bits`, `size_bits`, `kind` (the field
kind the views colour by), `name`, `type_name`, `text` (`length 5`), `value`
(`5`), `sep` (the separator the line puts before it) and `here` (false when its
bits are not among the record's own, such as a value a pointer placed
elsewhere).

- `Cell::pieces` (from `run_cells`) and `Span::pieces` (from the `one_row`
  reading in `eval/listing.rs`) carry them.
- They are pushed by `one_line_walk` and `record_line` at the point where the
  line's text is already built, so no field is read twice.
- A field that measures another (a length prefix) is a piece too, though the
  plain line leaves it out: its bytes are still the record's.
- `settle_pieces` marks `here` and drops the list unless at least two pieces
  are selectable. A record with one piece is drawn exactly as before.
- Every format's one-line records get pieces, not only pickle: wasm
  instructions (`local.get` + `0`) are the other tested case.
- The wasm DTO (`crates/wasm/src/dto/node.rs`, `dto/spans.rs`) and
  `web/src/doc.ts` carry them through.

The pickle opcode enum is declared `enumeration_hex`, so it reads `0x8c`.

## Web: segments

- `web/src/linepieces.ts` plans segments (pure, tested in
  `web/test/linepieces.test.ts`): text, separator, class, tooltip
  (`ops[51] length · u8 · 5`), path and bits. An enum piece is semi-bold.
- `web/src/segments.ts` writes them. Segment `<span class="hv-seg">` elements
  are pooled per host and hidden when not needed, never removed, because of
  the hex view scroll rules (no detaching under a touch).
- Folded runs of pieced cells use the `flow` layout (cells as wide as their
  text, wrapped in byte order) once any cell of the run is pieced
  (`RunCells.pieced`, which never goes back, like `widest`).
- Short, unfolded records keep one chip per record, drawn with segments inside
  it (`piecedLine` in `chipplan.ts`).
- A click on a segment selects its own field. Hover goes through the same
  `restOn` path as chips, so it lights bytes only when Dependencies is on, as
  chips do.
- Accessibility: the cell or chip stays the one focusable element, with an
  `aria-label` holding the whole line. The segments are mouse and touch
  targets. Keyboard users reach the fields through the hex cursor and the
  inspector, as before.

## Inspector: enum editor

`web/src/enumeditor.ts`, used from `inspector.ts` for any non-composite field
of kind `enum` (not flags).

- The value reads as name then number, in the enum's own base.
- Up to `ENUM_OPEN_MAX` (12) defined values: the open list under the value is
  the editor; rows are buttons, 24 px high, with the current one ticked.
- More than 12: a drop-down button opens a list box with a filter that
  matches names, decimal and hex prefixes. Arrow keys, Home, End and Enter in
  the filter; Escape or a click outside closes without writing.
- Both forms end with an "Other number" row for values the format does not
  define.
- Writes go through the inspector's normal write, so Ctrl+Z undoes them.
- A non-editable field (for example a deflate `btype` read from a trace) shows
  the list with every row `aria-disabled` and no Other number row.

## Measured

`web/tools/touchscroll.mjs` and `web/tools/wheelcost.mjs` take `--template` so
the plain pickle template can be measured. On
`pickle/proto4-sklearn-pipeline.pickle` with `--template pickle`, 2026-12-11:

- Touch drag: 0 jumpy steps, 0 stalls, before and after.
- 30 wheel notches down: DOM mutations per 1000 px 1,345 on main, 3,370 on
  the branch (more elements per row: three segments where there was one text).
  An idle redraw writes nothing on either.
- wasm sample: unchanged.
