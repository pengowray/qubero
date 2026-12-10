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
- Unfolded runs keep the chips they had. Where the chip column already drew a
  record as one chip with its one-line reading (a wasm instruction such as
  `local.get 0`), that chip now draws segments inside it (`piecedLine` in
  `chipplan.ts`). Where it drew one chip per field (the pickle `PROTO` op at
  the start of the file: `code` and `operand`), nothing changed.
- A click on a segment selects its own field. Hover goes through the same
  `restOn` path as chips, so it lights bytes only when Dependencies is on, as
  chips do.
- Accessibility: a chip is a `<button>` and stays the one focusable element;
  a value cell is a `<span>` and was not focusable before either. Both get an
  `aria-label` holding the whole line, since the separators are drawn by CSS.
  The segments are mouse and touch targets only. Keyboard users reach each
  field through the hex cursor and the inspector, as before.
- Known limit: segments are smaller than a 24 px target. Value cells are
  15 px tall, and a one-character operand such as `3` is 14 px wide, with the
  next segment right beside it. A cell's width is planned from its text in
  characters (`piecesText`), so padding a segment in CSS would overflow the
  plan, and a taller cell changes hex row heights, which the scroll rules
  guard. Making them bigger means planning the padding as part of the width,
  and measuring touch scrolling again.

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
- Writes go through the inspector's normal write. Ctrl+Z and Ctrl+Shift+Z
  (or Ctrl+Y) undo and redo from the inspector's buttons and list rows too,
  which hold focus after a pick; a text box with text in it keeps them for
  its own text.
- The note for a value the format does not define ("4660 is not a defined
  value.") sits under the Other number row, so the rows above it never move
  when it comes and goes.
- A refused Other number keeps the drop-down open, with the number still in
  the box and the reason under it.
- Focus leaving the drop-down (Tab past Apply, or a click on another
  control) closes it without writing.
- A redraw of the inspector while the drop-down is open does not scroll its
  list: the list scrolls to the active row on opening and on arrow keys
  only. Opening scrolls the inspector just far enough to show the list, and
  never past the button, which says the current value.
- A non-editable field (for example a deflate `btype` read from a trace) shows
  the list with every row `aria-disabled` and no Other number row.

## Measured

`web/tools/touchscroll.mjs` and `web/tools/wheelcost.mjs` take `--template` so
the plain pickle template can be measured. On
`pickle/proto4-sklearn-pipeline.pickle` with `--template pickle`, 2026-12-11:

- Touch drag (390 x 844, 900 px): 0 jumpy steps, 0 stalls, mean deviation
  0 px, before and after.
- 30 wheel notches (1280 x 800, `--notches 30 --delta 40 --gap 0`), one run
  each, main then branch:

  | | main | branch |
  |---|---|---|
  | down: draw ms | 213 | 364 |
  | down: worst frame | 33 ms | 67 ms |
  | down: frames over 32 ms | 1 | 4 |
  | down: nodes added | 78 | 312 |
  | down: mutations per 1000 px | 1,345 | 3,370 |
  | up: draw ms | 183 | 338 |
  | up: worst frame | 17 ms | 33 ms |
  | up: nodes added | 30 | 49 |
  | up: mutations per 1000 px | 1,227 | 2,571 |

  The branch costs more per draw on this file. Each folded op now has up to
  three segment elements where it had one text node, and the flow layout puts
  more ops on each row (18 file rows scrolled in the same 900 px of touch
  drag against 14), so the two runs do not draw the same content. Nodes added
  falls from 312 going down to 49 coming back up, so the segment pool fills
  once and is then reused. An idle redraw writes nothing on either. Timing
  is noisy on this machine (see the wheel-cost memory note): compare
  mutation counts across runs, not single worst frames.
- wasm sample `wasm/wabt-imports-data-names.wasm`: mutation counts equal on
  main and branch.
