// What a row of the hex view is put together from: the headings that fall on
// it, where along the row each one cuts it, which of the pieces draw their
// bytes, and how tall that is. Kept apart from `hexheadings.ts`, which writes
// the headings, so that it can be tested without a document.
import type { HexHeading } from "./computedfields.ts";
import { headingByte, shutAt, shutWithin, type Shut } from "./hexzoom.ts";
import type { RowRun, StructuralExtra } from "./rowheights.ts";

/** The space above and below the chips under a heading: what the padding of
 *  `.hv-computed` in the stylesheet comes to. */
const COMPUTED_PAD = 2;

/** How tall the chips under a heading come to: nothing for a part with bytes
 *  of its own. See `computedfields.ts`. */
export function computedHeight(h: HexHeading, chipLine: number): number {
  return h.laid === undefined ? 0 : h.laid.lines * chipLine + COMPUTED_PAD;
}

/** What the stylesheet says a heading line is tall, by the heading's level:
 *  one pair for a heading with space above it and one for the heading that
 *  has nothing above it to be spaced away from. */
export type HeadingSizes = {
  readonly heading: readonly [number, number];
  readonly headingFirst: readonly [number, number];
  /** A line of the chips under the heading of a part with no bytes. */
  readonly chipLine: number;
};

/**
 * How tall a heading line is.
 *
 * Every heading has space above it, so that a part of the file is divided
 * from the one before rather than butted up against it: every heading but the
 * one for the part that starts at the front of the file, which has nothing
 * above it. Keyed on where the part is in the file, never on where the row
 * happens to fall on screen, since a row's height must not depend on whether
 * it is the top one. `fallback` is a row's own height, for a level the
 * stylesheet says nothing about.
 *
 * A structure drawn as one row per field has those rows under its heading, and
 * they count here. Where its rows go on after a field that kept its address
 * rows there is no heading line, only the rows.
 */
export function headingHeight(h: HexHeading, sizes: HeadingSizes, fallback: number): number {
  const rows = h.fields?.px ?? 0;
  if (h.bare === true) return rows;
  const pair = h.offsetBits === 0 ? sizes.headingFirst : sizes.heading;
  return (pair[h.level] ?? pair[1] ?? fallback) + computedHeight(h, sizes.chipLine) + rows;
}

/** How far down a heading its field rows start. */
export function fieldsTop(h: HexHeading, sizes: HeadingSizes, fallback: number): number {
  return headingHeight(h, sizes, fallback) - (h.fields?.px ?? 0);
}

/**
 * The headings that fall on each row on screen. The sections are sorted by
 * offset and a file of a hundred thousand pages has a heading for each, so
 * the first one on screen is found by bisection and the rest read off in
 * order.
 */
export function headingsByRow(
  sections: readonly HexHeading[],
  start: number,
  windowBytes: number,
  bpr: number,
): HexHeading[][] {
  const byRow: HexHeading[][] = [];
  const fromBit = start * 8;
  const toBit = (start + windowBytes) * 8;
  let lo = 0;
  let hi = sections.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((sections[mid] as HexHeading).offsetBits < fromBit) lo = mid + 1;
    else hi = mid;
  }
  for (let i = lo; i < sections.length; i++) {
    const h = sections[i] as HexHeading;
    if (h.offsetBits >= toBit) break;
    const row = Math.floor((Math.floor(h.offsetBits / 8) - start) / bpr);
    (byRow[row] ??= []).push(h);
  }
  return byRow;
}

/**
 * How one row on screen is put together: where a heading cuts it, what stands
 * over each of the pieces that makes, and how tall that is.
 *
 * The three lists run in step, one entry per piece. Everything that has to
 * know the shape of a row reads it from here rather than working it out
 * again: which lines the row is drawn in, how tall it will come out, and how
 * far a scroll has to travel to take a piece off the top of the screen.
 */
export type RowPieces = {
  /** The byte the row starts at. */
  readonly rowStart: number;
  /** The pieces the row is drawn in, as the position each starts at. Always
   *  begins with 0, and is just `[0]` on a row nothing cuts. */
  readonly segs: readonly number[];
  /** The headings drawn over each piece. Empty for a piece nothing starts
   *  at, which is every piece of most rows. */
  readonly heads: readonly (readonly HexHeading[])[];
  /** How tall each of those blocks of headings comes to. */
  readonly headHeights: readonly number[];
  /** Whether each piece draws its bytes. False for a piece of a structure
   *  shown as its heading line alone, which has no line of cells. */
  readonly open: readonly boolean[];
};

/** How tall a row is before its chips: its headings, and a line for each piece
 *  that draws its bytes. */
export function piecesHeight(at: RowPieces, rowHeight: number): number {
  let px = 0;
  for (let j = 0; j < at.segs.length; j++) px += (at.headHeights[j] as number) + (at.open[j] === true ? rowHeight : 0);
  return px;
}

/**
 * Work out that shape.
 *
 * A part that starts part-way along a row cuts it there, so the heading sits
 * between the bytes before it and the bytes after. Condensed readings keep
 * every heading above the row: they are the readings that trade room for
 * rows.
 *
 * The edge of a closed structure cuts the row too, whatever the reading, so
 * that every piece is wholly drawn or wholly left out. In a condensed reading
 * a heading then stands over the last such cut before it.
 */
export function rowPieces(
  heads: readonly HexHeading[],
  rowStart: number,
  bpr: number,
  condensed: boolean,
  sizes: HeadingSizes,
  rowHeight: number,
  shut: readonly Shut[] = [],
): RowPieces {
  const edges: number[] = [];
  for (const s of shutWithin(shut, rowStart, rowStart + bpr)) {
    if (s.from > rowStart) edges.push(s.from - rowStart);
    if (s.to < rowStart + bpr) edges.push(s.to - rowStart);
  }
  const at = new Map<number, HexHeading[]>();
  for (const h of heads) {
    const own = Math.min(bpr - 1, Math.max(0, Math.floor(h.offsetBits / 8) - rowStart));
    const pos = condensed ? edges.reduce((n, e) => (e <= own ? Math.max(n, e) : n), 0) : own;
    const had = at.get(pos);
    if (had === undefined) at.set(pos, [h]);
    else had.push(h);
  }
  const segs = [...new Set([0, ...edges, ...at.keys()])].sort((a, b) => a - b);
  const per = segs.map((pos) => at.get(pos) ?? []);
  return {
    rowStart,
    segs,
    heads: per,
    headHeights: per.map((hs) => hs.reduce((n, h) => n + headingHeight(h, sizes, rowHeight), 0)),
    open: segs.map((pos) => shut.length === 0 || shutAt(shut, rowStart + pos) === null),
  };
}

/** Rows on screen that also follow each other in the file: where on screen the
 *  first of them is, the byte it starts at, and how many there are. One run is
 *  the whole screen unless a structure on it is closed. */
export type ScreenRun = { readonly slot: number; readonly start: number; readonly rows: number };

/** The runs that the rows on screen come in, given their row numbers from the
 *  top of the screen down. */
export function screenRuns(rows: readonly number[], bpr: number): ScreenRun[] {
  const out: ScreenRun[] = [];
  let slot = 0;
  for (let i = 1; i <= rows.length; i++) {
    if (i < rows.length && rows[i] === (rows[i - 1] as number) + 1) continue;
    out.push({ slot, start: (rows[slot] as number) * bpr, rows: i - slot });
    slot = i;
  }
  return out;
}

/** What the rows come to, for `rowheights.ts`. */
export type RowPlan = { readonly hidden: RowRun[]; readonly extras: StructuralExtra[] };

/**
 * What the headings and the closed stretches do to the heights of the rows.
 *
 * `heads` is the headings that are drawn, in order of offset. A heading adds
 * its own height to the row it falls on, and one part-way along a row cuts the
 * row there, which is one more line of bytes. Condensed readings put every
 * heading above the row, so those cut nothing. The first and last rows of a
 * closed stretch may share bytes with what is beside it, and every row between
 * them has no height.
 *
 * A row here comes to what `piecesHeight` says of its `rowPieces`. The sum is
 * made without putting the pieces together, in one pass over the headings and
 * the stretches, because an archive can have fifty thousand of each and this
 * runs again for every byte that is inserted.
 */
export function planRows(
  heads: readonly HexHeading[],
  shut: readonly Shut[],
  bpr: number,
  rows: number,
  condensed: boolean,
  sizes: HeadingSizes,
  rowHeight: number,
): RowPlan {
  const extras: StructuralExtra[] = [];
  const hidden: RowRun[] = [];
  let h = 0;
  let s = 0;
  /** The places along the row that a piece drawn with its bytes starts at. */
  const starts: number[] = [];
  /** Take the headings of one row, and answer how tall they are together. */
  const headsOf = (row: number): number => {
    const from = row * bpr;
    let px = 0;
    for (; h < heads.length; h++) {
      const head = heads[h] as HexHeading;
      const byte = headingByte(head);
      if (byte >= from + bpr) break;
      px += headingHeight(head, sizes, rowHeight);
      if (!condensed && !starts.includes(byte - from)) starts.push(byte - from);
    }
    return px;
  };
  /** Take the rows with a heading before `row`, none of which a closed stretch
   *  starts or ends on. */
  const plainBefore = (row: number): void => {
    while (h < heads.length) {
      const r = Math.floor(headingByte(heads[h] as HexHeading) / bpr);
      if (r >= row) return;
      starts.length = 0;
      starts.push(0);
      const px = headsOf(r);
      extras.push({ row: r, extra: px + (starts.length - 1) * rowHeight });
    }
  };
  let done = -1;
  /** Take a row that a closed stretch starts or ends on. */
  const edge = (row: number): void => {
    if (row === done) return;
    done = row;
    plainBefore(row);
    const from = row * bpr;
    while (s < shut.length && (shut[s] as Shut).to <= from) s++;
    starts.length = 0;
    starts.push(0);
    for (let i = s; i < shut.length && (shut[i] as Shut).from < from + bpr; i++) {
      const to = (shut[i] as Shut).to - from;
      if (to < bpr && !starts.includes(to)) starts.push(to);
    }
    let px = headsOf(row);
    for (const at of starts) {
      let i = s;
      while (i < shut.length && (shut[i] as Shut).to <= from + at) i++;
      if (((shut[i] as Shut | undefined)?.from ?? Infinity) > from + at) px += rowHeight;
    }
    if (px === 0) hidden.push({ from: row, to: row + 1 });
    else extras.push({ row, extra: px - rowHeight });
  };
  for (const { from, to } of shut) {
    const first = Math.floor(from / bpr);
    const last = Math.min(rows - 1, to === Infinity ? rows - 1 : Math.floor((to - 1) / bpr));
    edge(first);
    if (last > first + 1) hidden.push({ from: first + 1, to: last });
    edge(last);
  }
  plainBefore(Infinity);
  return { hidden, extras };
}
