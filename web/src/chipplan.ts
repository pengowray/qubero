// What the annotation column says for the rows on screen, worked out before
// anything is drawn.
//
// A redraw usually wants the very chips that are already there, and building
// them again costs a button apiece; worse, it destroys the element a finger may
// be resting on, which the browser reads as the touch being taken away and
// cancels the drag that is scrolling the view. So the plan is settled here, as
// values, and the view writes it into the elements it already has. The keys
// below say when even that is not needed.
//
// Nothing in this file touches the document, which is what lets it be tested
// without one.

// `.ts` rather than the `.js` the rest of `src` writes: the tests run this
// file under `node --test`, which strips the types but does not rewrite a
// `.js` specifier back to the file it came from.
import type { Span } from "./doc.ts";
import { isElementName } from "./elementname.ts";
import { GAP_LABEL } from "./strings.ts";
import { chipDetail, chipLayout, chipWidth, runDetail, withWorth, type ChipMeasure } from "./chipfit.ts";
import { drawnPieces, piecesText, type LinePiece } from "./linepieces.ts";

/** A span named on a row, whether it started above the view, and the elements
 *  of its list it stands for when a run of them is drawn as one chip: empty
 *  for a chip that is one field. */
export type Chip = {
  span: Span;
  carried: boolean;
  run: Span[];
  /** True for one element drawn after the chip that folded its run. It says
   *  only what it reads as: the chip before it has already named the list, and
   *  which element this is, is its place in the row. */
  element?: boolean;
  /** A chip that names something rather than a field of its own, drawn in
   *  front of the field it is about: `entry` is the list element that field
   *  starts, so a TIFF entry's four chips are headed `[1] orientation`;
   *  `from` is what holds the offset that placed the field. Its span stands
   *  for the element or the offset, which is what a press selects. */
  lead?: "entry" | "from";
  /** The bit the chip is placed by in its row, where that is not its span's
   *  own: a `from` chip's span is somewhere else in the file. */
  at?: number;
};

/** The bit a chip is placed by within its row. */
export function chipBit(c: Chip): number {
  return c.at ?? c.span.offset_bits;
}

/** A span standing for an element or a pointer, for a lead chip. */
function leadSpan(of: Span, name: string, path: readonly number[], offsetBits: number, sizeBits: number): Span {
  // What the field itself says is not what its element or its pointer says,
  // so none of it is carried over.
  const { problem: _p, element: _e, placed_by: _b, colour: _c, unread: _u, copy_differs: _d, ...rest } = of;
  return {
    ...rest,
    path: [...path],
    name,
    offset_bits: offsetBits,
    size_bits: sizeBits,
    kind: "composite",
    value: "",
    problems_within: [0, 0],
    count: 0,
    line: null,
    gap: false,
    opens: false,
    bits: null,
    sample: [],
    parts: [],
  };
}

/** The lead chips a span gets in front of it, in order: what placed it, then
 *  the list element it starts. Only for a span starting on screen, and never
 *  for an element the view already heads, such as a PNG chunk. */
export function leadsOf(s: Span, isHeading: (path: readonly number[]) => boolean): Chip[] {
  if (s.gap) return [];
  const out: Chip[] = [];
  const by = s.placed_by;
  if (by !== undefined) {
    out.push({ span: leadSpan(s, by.label, by.path, by.offset_bits, by.size_bits), carried: false, run: [], lead: "from", at: s.offset_bits });
  }
  const e = s.element;
  if (e !== undefined && e.offset_bits === s.offset_bits && !isHeading(e.path)) {
    out.push({ span: leadSpan(s, e.label, e.path, e.offset_bits, e.size_bits), carried: false, run: [], lead: "entry" });
  }
  return out;
}

/** Whether the bytes of a span are in every other element of its list, the
 *  ones the view shades so that one element's end is visible on the bytes. */
export function banded(s: Span, isHeading: (path: readonly number[]) => boolean): boolean {
  const e = s.element;
  return !s.gap && e !== undefined && e.index % 2 === 1 && !isHeading(e.path);
}

/** What a chip says: the name in bold and the value after it. */
export type ChipText = { readonly name: string; readonly detail: string };

/** The chips one block of the column holds, and how many of them fit. What is
 *  past `shown` is counted rather than drawn. */
export type ChipBlock = { entries: Chip[]; texts: ChipText[]; shown: number };

/** Whether a span is an element of a list that reads as one of many, so that
 *  a run of its siblings on one row can be one chip. Text is not: each string
 *  is worth reading. Nor is a structure that reads on one line, for the same
 *  reason, or a run the core has already folded, or an element with bytes
 *  that cannot be read, which its own chip says. */
export function foldable(s: Span): boolean {
  return !s.gap && s.unread === undefined && s.count === 0 && s.line === null && s.kind !== "str" && isElementName(s.name);
}

/** Whether two spans are elements of the same list, read the same way. */
export function sameList(a: Span, b: Span): boolean {
  return a.type === b.type && a.trail.length === b.trail.length && a.trail.every((t, i) => t === b.trail[i]);
}

/** The list an element belongs to, by name. */
export function listName(s: Span): string {
  return s.trail[s.trail.length - 1] ?? s.name;
}

/** The name as it is actually drawn. A chip for a field that began above the
 *  view is marked with an arrow by `.hv-chip-carried`, which is a CSS
 *  `::before` and so invisible to measuring the name's own text. Without it
 *  every carried chip is measured a character and a half short. */
export function carriedName(name: string, c: Chip | undefined): string {
  return c?.carried === true ? `↑ ${name}` : name;
}

/** What a chip says when it is drawn above the bytes it names, after its own
 *  value: the field started further up and runs on through this row. */
export function continuedDetail(detail: string): string {
  return detail === "" ? "continued" : `${detail} · continued`;
}

/** The record the top of the screen is in the middle of: which element of the
 *  run it is, and what it reads as. */
export type Reading = { readonly path: string; readonly index: number; readonly text: string };

/**
 * What the strip pinned over the rows says about a run the reader has scrolled
 * into the middle of.
 *
 * A run of records draws a ditto for every record that reads as the one before
 * it, so a screenful taken from the middle of sixteen thousand idle packets is
 * a column of dittos with nothing above it saying what they are dittos of. The
 * strip is what says it, and it says which record as well as what the record
 * reads as: every cell's tooltip names its element `packets[8411]`, so the
 * strip naming it the same way costs nothing to learn.
 */
export function pinnedText(t: ChipText, c: Chip, reading: Reading | null): ChipText {
  if (reading === null || reading.path !== c.span.path.join(",") || reading.text === "") return t;
  return { name: `${t.name}[${reading.index}]`, detail: `${reading.text} · ${t.detail}` };
}

/** What a chip says. A run of list elements is named for the list and says
 *  how many. An element drawn after its run's chip says only its value: `[3]`
 *  names nothing the row does not already show, and the chip before it has
 *  named the list.
 *
 *  A structure that reads on one line keeps its own name in front of that
 *  line, the way every other chip does, and only an element gives the name up:
 *  `[47]` is a number in a repeat and says nothing, so the line is worth the
 *  whole chip. A named one is not, and dropping the name left a TIFF entry's
 *  date sitting over four bytes with nothing saying which field it was. */
export function chipText(c: Chip): ChipText {
  const s = c.span;
  if (c.lead === "entry") return { name: s.name, detail: "" };
  if (c.lead === "from") return { name: `← ${s.name}`, detail: "" };
  if (c.run.length > 0) return { name: listName(s), detail: runDetail(c.run.length) };
  if (c.element === true) return { name: "", detail: chipDetail(s) };
  if (s.gap) return { name: GAP_LABEL, detail: chipDetail(s) };
  if (s.line !== null) {
    // Drawn a field at a time, in the value's font, so the name goes where it
    // is not an element's number.
    const pieces = piecedLine(c);
    if (pieces !== null) return { name: isElementName(s.name) ? "" : s.name, detail: piecesText(pieces) };
    return isElementName(s.name) ? { name: withWorth(s.line, s), detail: "" } : { name: s.name, detail: withWorth(s.line, s) };
  }
  return { name: s.name, detail: chipDetail(s) };
}

/** What a chip is called where it has to be named in words rather than drawn:
 *  the tooltip of the `+N` that counts what did not fit. An element chip shows
 *  no name, so it is listed by its number. */
export function chipLabel(c: Chip): string {
  if (c.element === true) return c.span.name;
  const t = chipText(c);
  return t.name === "" ? t.detail : t.name;
}

/** The fields a chip draws as segments, or null for a chip drawn as its name
 *  and value. Only a chip over its own bytes: one carried in from above says
 *  where it began instead, and a value with a worked-out number after it keeps
 *  the two together. */
export function piecedLine(c: Chip): readonly LinePiece[] | null {
  const s = c.span;
  if (c.carried === true || c.lead !== undefined || c.element === true || c.run.length > 0 || s.line === null || s.worth !== undefined) return null;
  const pieces = drawnPieces(s);
  return pieces.length > 0 ? pieces : null;
}

/**
 * The chips of a row, with the elements of every folded run drawn after the
 * chip that folded them.
 *
 * `cell_pointers 3 values` says how many and not one of them, and the reader
 * who wants the third has nothing to click: the run is one chip, so the whole
 * run is one pick. The elements go back after it, each its own chip over its
 * own bytes, and the chip that folded them stays in front to name the list and
 * say how many there are.
 *
 * The order is the bytes' order, so the chips read the way the row does. What
 * does not fit is counted by `chipLayout` the same as any other chip: a run of
 * sixty-four bytes is sixty-four chips, and the column caps them by line
 * rather than by run.
 */
export function expandRuns(chips: readonly Chip[]): Chip[] {
  const out: Chip[] = [];
  for (const c of chips) {
    out.push(c);
    for (const s of c.run) out.push({ span: s, carried: false, run: [], element: true });
  }
  return out;
}

/** Where the spans on screen land: which one covers each byte, and which are
 *  named on each row. */
export type Placement = {
  /** The span covering each byte of the window, by index into `spans`, or -1. */
  readonly byteSpan: Int32Array;
  /** 1 for a span whose bytes the view shades, by index into `spans`. See
   *  `banded`. */
  readonly band: Uint8Array;
  /** The chips named on each row on screen. */
  readonly byRow: Chip[][];
};

/**
 * Which span covers each byte, and which are named on each row. A field is
 * named on the row it starts on; one that started above the view is named on
 * the first row, so nothing on screen is left unexplained.
 */
export function placeChips(
  spans: readonly Span[],
  start: number,
  windowBytes: number,
  bpr: number,
  rows: number,
  isHeading: (path: readonly number[]) => boolean = () => false,
): Placement {
  const byteSpan = new Int32Array(windowBytes).fill(-1);
  const band = new Uint8Array(spans.length);
  const byRow: Chip[][] = Array.from({ length: rows }, () => []);
  for (const [i, s] of spans.entries()) {
    if (banded(s, isHeading)) band[i] = 1;
    const from = Math.floor(s.offset_bits / 8);
    const to = Math.ceil((s.offset_bits + s.size_bits) / 8);
    for (let b = Math.max(from, start); b < Math.min(to, start + windowBytes); b++) {
      byteSpan[b - start] = i;
    }
    const row = from < start ? 0 : Math.floor((from - start) / bpr);
    if (row >= 0 && row < rows && to > start) {
      const chips = byRow[row] as Chip[];
      const prev = chips[chips.length - 1];
      // Elements of one list, one after another on the row, are one chip
      // saying how many: `[0]`, `[1]`, `[2]` say less than `cell_pointers
      // 3 values`. A chip carried from above the view stays its own, since
      // its arrow is about where it started.
      const carried = from < start;
      const leads = carried ? [] : leadsOf(s, isHeading);
      if (leads.length === 0 && prev !== undefined && prev.lead === undefined && !prev.carried && !carried && foldable(s) && foldable(prev.span) && sameList(prev.span, s)) {
        if (prev.run.length === 0) prev.run.push(prev.span);
        prev.run.push(s);
      } else {
        chips.push(...leads, { span: s, carried, run: [] });
      }
    }
  }
  return { byteSpan, band, byRow };
}

/**
 * Which piece of a cut row each chip belongs to. A cut row's chips go beside
 * the bytes they name. A run of list elements folded into one chip goes with
 * the first of them, since that is the byte the chip's arrow points at.
 */
export function bucketChips(chips: readonly Chip[], segs: readonly number[], rowStart: number): Chip[][] {
  const buckets: Chip[][] = segs.map(() => []);
  for (const c of chips) {
    let j = 0;
    if (!c.carried) {
      const at = Math.floor(chipBit(c) / 8) - rowStart;
      while (j + 1 < segs.length && (segs[j + 1] as number) <= at) j++;
    }
    (buckets[j] as Chip[]).push(c);
  }
  return buckets;
}

/** What one row's chips come to. */
export type RowChipPlan = {
  /** One block per piece of the row. */
  readonly blocks: ChipBlock[];
  /** The carried chips for the strip pinned over the rows, on the top row
   *  only; null on every other row, which carries nothing. */
  readonly pinned: ChipBlock | null;
  /** What the chips add to the row's height, over and above its lines of
   *  cells and the headings on it. */
  readonly extraHeight: number;
  /** How tall each block's chips are on their own, in pixels. The row's own
   *  height is not taken off here: a block that also holds a table of values
   *  is taller than its chips, and only the caller knows by how much. */
  readonly chipHeights: number[];
  /** The first byte of the row still on screen: on the top row, the first one
   *  the edge has not scrolled away, and on every other row its first byte.
   *  What a press on a carried chip puts the cursor on. */
  readonly firstByte: number;
};

export type RowChipOpts = {
  readonly chips: readonly Chip[];
  /** Where the row is cut, as positions in it. Always starts with 0. */
  readonly segs: readonly number[];
  readonly rowStart: number;
  /** True for the top row, the only one that can carry a chip in from above. */
  readonly top: boolean;
  readonly noteWidth: number;
  readonly maxLines: number;
  readonly measure: ChipMeasure;
  /** True when the chips are drawn under the bytes rather than beside them. */
  readonly below: boolean;
  readonly rowHeight: number;
  readonly chipLine: number;
  /** How far the top row is scrolled up past the top edge. Zero on every
   *  other row, and on a top row sitting square against the edge. */
  readonly topPx?: number;
  /** How tall the headings above each piece of the row are. A heading is
   *  drawn over the piece it cuts the row before, so it is part of what a
   *  scroll has to travel to take that piece off the screen. */
  readonly headHeights?: readonly number[];
  /** How tall the table of a folded run's values is. It hangs under the
   *  chips of one piece of the row, so it too holds that piece on screen. */
  readonly valsHeight?: number;
  /** Which piece that is, from `valsPiece`. The first with bytes if absent. */
  readonly valsAt?: number;
  /** Whether each piece draws its bytes. A piece that does not has no chips
   *  and no height. Absent when they all do. */
  readonly open?: readonly boolean[];
  /** The record at the top of the screen, for the strip pinned over the rows.
   *  Null on every row but the top one, and for a run whose elements are not
   *  records: a number on the strip would be one of the thousands already on
   *  the screen and would say nothing the table has not said. */
  readonly reading?: Reading | null;
};

/**
 * The first byte of the row that is still on screen.
 *
 * A heading cuts a row into pieces drawn one under another, so scrolling the
 * top row up past the edge takes its pieces away one at a time: the bytes
 * before the cut go first, and the bytes after it are what is left at the top
 * of the screen.
 *
 * The bytes are the top `rowHeight` of their piece, whether the chips are
 * beside them or under them, and it is the bytes this answers about: a piece
 * whose chips are still showing under the edge has none of its bytes left.
 * `pieces` is how tall each piece comes to in all, `heads` what stands above
 * each, both in the order they are drawn.
 */
export function firstVisibleByte(
  rowStart: number,
  segs: readonly number[],
  heads: readonly number[],
  pieces: readonly number[],
  rowHeight: number,
  topPx: number,
  open?: readonly boolean[],
): number {
  let y = 0;
  for (let j = 0; j < segs.length; j++) {
    y += heads[j] ?? 0;
    if (open?.[j] === false) continue;
    if (y + rowHeight > topPx) return rowStart + (segs[j] as number);
    y += pieces[j] ?? rowHeight;
  }
  return rowStart + (segs[segs.length - 1] ?? 0);
}

/** The byte one past the last a span covers. */
const spanEnd = (s: Span): number => Math.ceil((s.offset_bits + s.size_bits) / 8);

/** Lay out one row's chips: which block each goes in, how many of each block
 *  fit, and what the lot adds to the row's height. */
export function planRowChips(o: RowChipOpts): RowChipPlan {
  const buckets = bucketChips(o.chips, o.segs, o.rowStart);
  // A field carried down from above the view is named by the strip
  // pinned over the top of the rows, not by the top row itself: a chip
  // under the top row would sit between the bytes it covers and the ones
  // after them, and a chip inside it would make that row taller than the
  // same row is anywhere else, so every row below it jumped a chip line
  // as the top row changed. Only the top row can carry anything, so this
  // is the one place a row's height would depend on where it fell.
  const carried = o.top ? (buckets[0] as Chip[]).filter((c) => c.carried) : [];
  if (o.top) buckets[0] = (buckets[0] as Chip[]).filter((c) => !c.carried);
  for (let j = 0; j < o.segs.length; j++) if (o.open?.[j] === false) buckets[j] = [];
  // The first piece with bytes, which takes the fields the strip has no room for.
  const host = o.open === undefined ? 0 : Math.max(0, o.open.indexOf(true));

  /** One block's chips, and how many lines of the column they take. */
  const layOut = (chips: Chip[]): { block: ChipBlock; lines: number } => {
    const entries = expandRuns(chips);
    const texts = entries.map((c) => chipText(c));
    const { shown, lines } = chipLayout(
      texts.map((t, i) => chipWidth(carriedName(t.name, entries[i]), t.detail, o.measure, entries[i]?.span.colour !== undefined)),
      o.noteWidth,
      o.maxLines,
    );
    return { block: { entries, texts, shown }, lines };
  };

  const blocks: ChipBlock[] = [];
  const chipHeights: number[] = [];
  for (let j = 0; j < o.segs.length; j++) {
    const { block, lines } = layOut(buckets[j] as Chip[]);
    chipHeights.push(lines * o.chipLine);
    blocks.push(block);
  }

  let pinned: ChipBlock | null = null;
  let first = o.rowStart;
  if (o.top) {
    // Which of the carried fields reach a byte that is actually on screen.
    // A row the reader has scrolled halfway up has lost the pieces above the
    // edge, and a field whose last byte was in one of them is not continuing
    // on to anything: saying so over bytes it does not cover reads as a field
    // starting where the next one does.
    first = firstVisibleByte(
      o.rowStart,
      o.segs,
      o.segs.map((_, j) => (o.headHeights ?? [])[j] ?? 0),
      chipHeights.map((h, j) => pieceHeight(o, h + (j === (o.valsAt ?? host) ? (o.valsHeight ?? 0) : 0))),
      o.rowHeight,
      o.topPx ?? 0,
      o.open,
    );
    const reaching = carried.filter((c) => spanEnd(c.span) > first);
    const texts = reaching.map((c) => pinnedText(chipText(c), c, o.reading ?? null));
    const { shown } = chipLayout(
      texts.map((t, i) => chipWidth(carriedName(t.name, reaching[i]), continuedDetail(t.detail), o.measure, reaching[i]?.span.colour !== undefined)),
      o.noteWidth,
      o.maxLines,
    );
    pinned = { entries: reaching, texts, shown };
    // More carried fields than a capped block can hold: the rest are
    // named below the bytes rather than dropped.
    if (shown < reaching.length) {
      const { block, lines } = layOut([...reaching.slice(shown), ...(buckets[host] as Chip[])]);
      blocks[host] = block;
      chipHeights[host] = lines * o.chipLine;
    }
  }

  // Beside the bytes the chips share their line's height with the cells, so
  // the line is the taller of the two. Below them the chips are their own
  // block and their lines add to it. The table of values is the caller's to
  // add: only it knows how tall the table came out.
  const extraHeight = chipHeights.reduce((n, h) => n + (o.below ? h : Math.max(0, h - o.rowHeight)), 0);
  return { blocks, pinned, extraHeight, chipHeights, firstByte: first };
}

/**
 * Where pressing a chip puts the cursor: on the bytes the chip is drawn beside,
 * which are not always the first bytes of the field it picks.
 *
 * `fromBit` and `toBit` are the stretch the chip stands for. Usually that is
 * the whole field and the chip sits on the row it starts on, so this is the
 * field's first bit, as it always was. Two chips sit somewhere else:
 *
 * - The rest of a structure after its last child, which the core answers as
 *   a span of its own under the structure's path. In a PNG the padding and
 *   checksum after the last deflate block are a chip named `data`, eight
 *   thousand bytes below where `data` starts.
 * - A chip carried in from above the view, in the strip pinned over the rows.
 *   Its field started off the top of the screen, and the bytes beside it are
 *   the first ones on screen, `firstShownBit`.
 *
 * The field's first bit was the wrong answer for both: the view scrolled up to
 * it, and the second click of a double click landed on some other chip.
 * A chip whose bytes are all above the edge keeps its own first bit.
 */
export function chipCursorBit(fromBit: number, toBit: number, firstShownBit: number): number {
  return fromBit < firstShownBit && toBit > firstShownBit ? firstShownBit : fromBit;
}

/** How tall one piece of a row is drawn, from what its block holds: beside
 *  the bytes the block shares the row's own line, below them it hangs under
 *  it. */
function pieceHeight(o: RowChipOpts, blockHeight: number): number {
  return o.below ? o.rowHeight + blockHeight : Math.max(o.rowHeight, blockHeight);
}

/**
 * Whether the table of a folded run's values belongs before the row's chips
 * rather than after them.
 *
 * The table is drawn under the chips, which is right while the run reaches the
 * end of the row: the chips there name fields that start before it. A run that
 * stops part way along a row leaves the rest of the row to other fields, and
 * their chips were drawn above the run's own last values -- `bytes 52 bytes`
 * over the 62 and 63 of the run it follows, which is the column read
 * backwards.
 *
 * True only when every chip on the row starts at or after the last value's
 * end, so the answer is one of the two ends and never between two chips. The
 * table takes a line of its own at either end, so the row comes out the height
 * `chipLayout` counted for it; a table between two chips would break them onto
 * a line more than that, and a row taller than the ledger says is what the
 * top-row rule is about. A row with a chip on each side of the run keeps the
 * table last, which is out of order in the same small way and is the lesser of
 * the two.
 *
 * `valsEndBit` is null on a row with no table. A block with nothing showing
 * answers false: there is nothing for the table to be in front of.
 */
export function valsBeforeChips(first: ChipBlock | undefined, valsEndBit: number | null): boolean {
  if (valsEndBit === null || first === undefined || first.shown === 0) return false;
  for (let i = 0; i < first.shown; i++) {
    if (chipBit(first.entries[i] as Chip) < valsEndBit) return false;
  }
  return true;
}

/**
 * Which piece of a row cut by headings the table of values is drawn in: the
 * one holding the first element the table names on this row. In the row's
 * first piece, the summary of a file in an archive would be on the last line
 * of the file before it, above its own heading.
 *
 * The aligned table has a column for every byte of the row, so it stays in
 * the first piece with bytes, as does one that names nothing on this row.
 */
export function valsPiece(
  vals: { readonly layout: string; readonly cells: readonly { readonly text: string; readonly startBit: number }[] },
  segs: readonly number[],
  rowStart: number,
  open: readonly boolean[],
): number {
  const host = Math.max(0, open.indexOf(true));
  const named = vals.layout === "aligned" ? undefined : vals.cells.find((c) => c.text !== "");
  if (named === undefined) return host;
  const col = Math.floor(named.startBit / 8) - rowStart;
  const next = segs.findIndex((from) => from > col);
  const at = (next < 0 ? segs.length : next) - 1;
  return open[at] === true ? at : host;
}

/** Which field a chip is, for the keys below.
 *
 *  The keys say when a chip has to be written again, and they used to say it
 *  from what the chip *reads*: its name and its value. Two fields with the
 *  same name and the same value in different structures keyed the same, so an
 *  element recycled from one to the other kept the first one's tooltip and
 *  followed its path when pressed. The path is what a chip actually is, and
 *  putting it first leaves the name and the value after a run of digits and
 *  dots that no name starts with.
 *
 *  Where the span starts is part of it too: a structure's path names both the
 *  chip at its front and the chip for what is left after its last child, and
 *  a press on each puts the cursor on its own bytes. */
function fieldKey(c: Chip | undefined): string {
  return c === undefined ? "" : `${c.lead ?? ""}${c.span.path.join(".")}@${c.span.offset_bits}|`;
}

/** What a row's chips say, as one string, so they are written again only when
 *  they would say something else. */
export function rowNoteKey(blocks: readonly ChipBlock[], trailer: boolean): string {
  const block = (b: ChipBlock | null): string =>
    b === null
      ? ""
      : // The first field that did not fit is named in the key too: the
        // count of them can stay the same while the names the "+N" chip
        // lists in its tooltip change.
        `${b.shown}/${b.entries.length}/${b.texts[b.shown]?.name ?? ""}~` +
        b.texts
          .slice(0, b.shown)
          // The mark for an element of an opened-out run: it shows no name, so
          // a chip reused from a named one would otherwise say the same thing
          // here and keep the class it was drawn with.
          .map((t, i) => `${b.entries[i]?.carried === true ? "^" : ""}${b.entries[i]?.element === true ? "\u00b7" : ""}${fieldKey(b.entries[i])}${t.name}${t.detail}`)
          .join("");
  return `${trailer ? "+" : ""}${blocks.map(block).join("")}`;
}

/** The same, for the strip pinned over the top of the rows. Every chip in it
 *  is carried, so nothing marks which are. */
export function pinnedNoteKey(b: ChipBlock | null): string {
  return b === null
    ? ""
    : `${b.shown}/${b.entries.length}~` +
        b.texts
          .slice(0, b.shown)
          .map((t, i) => `${fieldKey(b.entries[i])}${t.name}${t.detail}`)
          .join("");
}
