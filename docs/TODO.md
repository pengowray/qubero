# TODO

Notes from Pengo, kept here so they are not lost between sessions. Newest
section first. A ticked item is done; the rest are open.

## 2026-09-26

- [ ] Report view drawn twice: once, two `.reportview` elements were on screen, one under the other, each a whole report of `xlsx/excel16-formulas.xlsx`. The steps were: open `zip/streamed-data-descriptors.zip` with `?url=`, click Report, open the xlsx with `?url=` in the same tab, click Report straight away. Did not happen again in three tries.

## 2026-09-18

Refactoring, for when no other agent is editing `crates/core/src/formats/`:

- [ ] Move the 268 callers of `T::structure_named(name, by, contents, fields)` to `T::structure(name, fields).named_by(by).contents(contents)`. Two positional strings, either of which may be empty, do not say which is which at the call site; the builders do, and `named_by` now takes a path and `|` alternatives, which reads badly as a bare second argument. Mechanical, but it touches 100+ files, so it conflicts with anything else in flight. Then drop `structure_named`.
- [ ] Naming candidates: `cargo run -p qubero-core --example naming_survey` lists 161 structures that hold a `name`/`id`/`tag`/`type` field and do not say it names them. 61 are a root's signature (skip); most of the rest sit under a parent that already carries the name. Worth a pass per format when that format is next open.
- [x] RTF `\'e9` rows read `[5] 233`; now `[5] e9`. A record named by a number written as hex or octal digits is named by the digits as the file writes them (2026-11-26).

## 2026-09-17

Text (done this day):

- [x] File type dialog, Source row: drop "which read the file".
- [x] File type dialog, other answers: "names a different format" → "disagrees with the answer above".
- [x] File type dialog, other answers: "disagrees with the answer above" → "differs from the template" / "differs from the file(1) rule", since four rows sat above it.
- [x] Core read failure: "runs past the end of its container" → "field extends beyond its parent" (and the file / stream variants).
- [x] ROOT (`uproot-Zmumu-lz4.root`) hex view: "codes not named one at a time" repeated per step → "compressed block", "unnamed codes", etc.
- [x] Diagram fold buttons: "Show fewer cases" / "Show fewer fields" → "Show less".
- [x] Diagram strips: truncated size or note lines show the full text on hover. (Was showing the box's count tooltip instead.)
- [x] Diagram count tooltip: "This file has 1 patterns" plural.

Open:

- [x] Field docs: `Ty::doc` on a non-struct type dropped the text silently (dbf.rs); now a debug assert, dbf uses `field_doc`, and the doc shows in the inspector under the type line and on hover of the listing name.
- [x] Padding fields sized by `PadTo` now carry a derived doc ("Alignment padding: pads text to a 4-byte boundary. 0 bytes here because text already ends on one."); fixed-size ones like ELF ident padding get a hand-written `field_doc`. Others (mat, tiff `Remaining` padding, wav `pad()`) still say nothing.
- [ ] Alignment: find formats where it matters; a toggle for whether alignment padding is shown, or a way to tag sections that use it (sometimes it is computed).
- [ ] Diagram, boxes and arrows (`busybox-mips`): lines leave right and enter left without crossing, but nobody can follow the tracks. Needs a different mechanism (hover highlighting a route, endpoint labels, or bundled stubs).
- [ ] Diagram, strips: synonyms. When there are several ways to say the same thing, sometimes use the longer form, sometimes the shorter. PNG: `Chunk[], until type 'IEND', ..., chunks last` vs `Chunk[], ..., chunk type 'IEND'`. "chunks" could cover the whole block containing `[chunk] [chunk] ... [chunk IEND]`; `chunks` and `Chunk[]` are redundant here. Boxes inside boxes, but not deeper than that.
- [x] Diagram, polymorphism: switch cases. PNG covers two chunk types so it is fine, but 10s or 100s (an opcode field with 1000 cases) needs a break-out shown separately. Work out heuristics across a few formats; how much common structure to repeat per subtype has no simple answer. The case list is redundant (`'IHDR' → IHDR`); just list them or leave it to the break-out. FITS image files have huge switches that are cut off with no way to see the rest. MOD files "switch on signature" lists '1CHN' to '99CN' as separate items each saying "computed", which means nothing. Done 2026-12-11: switches of 8 rows or fewer draw whole; lookups (MOD) group by value with key ranges; cases sharing a type are grouped; otherwise the cases found in this file show, then `other` and "N more cases", which opens a case list (filter, sort, add a case to the box). Enum names on keys, `'IHDR'` once, nested switches get their own box. Left: mat still hits the 300-box cap; some same-name groups (Arrow BufferRole, FITS `switch`) still read alike; npy keys show doubled quotes.
- [ ] Diagram: stylistic simplification when a structure is simple. MIDI-style illustration: `[Header Chunk id:'MThd' size body][Event Chunks: Event Chunk id:'MTrk' size body | ...]`. Could be heuristic or baked in; must not change the IR. Possibly a second, provably equivalent IR just for display.
- [ ] Diagram: large numbers of fields; the boxes-and-arrows view could get mixed in when there are many.
- [ ] Diagram: a way to see actual data without switching to hex view; maybe example data; optionally laid out as hex.
- [x] Diagram: always allow scroll-zoom out at least as far as "Fit" goes.
- [x] Diagram loading: the spinning Qubero logo and "Drawing the diagram…" while a new drawing is built (2026-10-08). The click no longer blocks, and HDF5 arrows mode is ready in about 2.4 s instead of 9 s: the redraw for the file's count joins the new drawing instead of starting a second one, and the rebuild for late fonts is skipped when the fonts were already loaded. A fold opening still rebuilds every box.
- [x] `chunk-indexes-large.h5`: Strips was almost empty because the HDF5 root is a choice on the signature, and a choice drawn as a strip opened onto nothing. Fixed for all 18 formats with a choice at the root (Mach-O, Parquet, SEG-Y, JPEG 2000, MATLAB, ...), 2026-10-08.
- [ ] `H-CAL_FAC_V03-729273600-5094000.gwf` (LIGO/Virgo frame): wild; diagrams will be a challenge. `(nFrame < 4294967295) * nFrame × 4 bytes` is surely necessary but far too verbose for display.
- [x] `channels-structured-v2.npy` strips view: the 26 datetime64 and timedelta64 dtype cases are one i64 each, and were drawn as 26 identical strips. Cases of one choice with the same fields and nothing below them now share one strip, titled "datetime64[Y] and 25 more types" (2026-10-08). The plain pickle template's 52 such types become 2 strips.
- [x] Diagram was a blank board with no message for a template with no types to draw (2026-10-08). Two causes: GRIB and BUFR are a list of chunks at the root, which the core's diagram did not look inside, so they drew nothing and now draw; and nine templates read the whole file as one value (JSON, glTF, VRM, OME-Zarr, Claude theme, both pickle readings, torch legacy, DOS .com), which now say "JSON has no fixed layout of fields to draw. This file's fields are in the Listing."
- [x] Hex view: jump to top of field / previous field / next field when fields are big (e.g. `system_area 32,768 bytes · continued`). Alt+↑ goes to the start of the field at the cursor, or to the previous field when already at a start; Alt+↓ goes to the next field; the inspector's Position address is a link to the field's start (2026-11-26). With Shift, the same keys step one level up: over a whole list from one of its elements, or from chunk to chunk from a field of a PNG chunk.
- [x] Addresses: option for hex (current default) or decimal; needs its own formatting options, e.g. `4000:A002` style. Settings has Offsets: Hex | Decimal and hex digits 4000a002 | 4000_a002 | 4000:A002; the go-to box has a 0x | Dec switch and the status bar's bracketed number swaps the base (2026-12-11).
- [x] Use red for incorrect items (design: DESIGN-wrong-values.md; all of it landed 2026-09-18: magic, enum, flags, floats, declared ranges, table view cells and column counts, WAV/AU/AIFF float samples declared finite, and checksums over a run of at most 64 KiB whose bytes are already here, which are taken without the reader asking. A bigger sum, or one over a stream, is still the inspector's to run): a magic number that does not match the loaded template (visible right after switching template, without clicking), bad checksums, undefined enum values, numbers out of range, unexpected NaN/Inf/-Inf, unusual NaN payloads.
- [x] `proto4-sklearn-pipeline.pickle` hex view: at 0xe5 the SHORT_BINUNICODE opcode is a chip but the length+string after it (`\x05numpy`) gets no chip, so it is not selectable. Many similar cases. (2026-09-18: the opcode's chip now reads `SHORT_BINUNICODE numpy`, so the text is in the column; the operand is still part of that chip and not selectable on its own.) Done 2026-12-11: each field of a one-line record is its own segment (opcode, `length 5`, text), each selects its own field. Left: segments are 15 px tall, under the 24 px target size.
- [x] `proto4-sklearn-pipeline.pickle` hex view: 1-byte opcodes are presented as an editable text string ("SHORT_BINUNICODE"), which makes them feel like strings. Wrong affordance. Design something better, do not patch it. Done 2026-12-11: enum fields read `SHORT_BINUNICODE 0x8c` and are picked from a list (up to 12 values) or a drop-down with a filter, with an Other number row. Left: at 375 px the drop-down is clipped by the short inspector pane.
- [ ] Saving a diff of edits. Binary diffs are not very standard. Not for a generated zip; there we would let them download a zip with the original files in a folder plus a diff file, or a revert file, or a python script to undo/redo, which becomes a general mechanism.
