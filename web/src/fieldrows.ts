// A structure of the hex view drawn as one row per field: which row draws each
// of its bytes.
//
// The rows are the listing's items for the structure. A row shows the bytes of
// its field when they fit on it. A field with more bytes than a row of the
// view holds keeps address rows, which come straight after its own row. So do
// bytes of the structure that no item covers, when there is more than a row of
// them: they stay where they are in the file, between the rows of the fields
// either side. The rows of a structure therefore come in blocks with address
// rows between them, and every byte is drawn once: on a field's row or on an
// address row.
//
// That is not always possible. Two bit fields share a byte, which both rows
// show. A second reading of bytes that a row already shows is drawn again.
// A long field whose bytes come before those of an earlier field cannot have
// its address rows where its row is, and shows no bytes. A few bytes that no
// item covers, such as the braces of a JSON object, are on no row. `undrawn`
// lists what is left out, and the view shows the structure's address rows
// while the cursor is on such a byte.
//
// Nothing here touches the document or the page.

import type { Item } from "./flatten.ts";
import type { Stretch } from "./hexzoom.ts";

/** How tall one line of a row is, which is what a row of the listing is
 *  (`HEIGHT.row` in `listingreport.ts` and `--rp-row` in the stylesheet). */
export const FIELD_LINE_PX = 22;

/** The kinds of item that are rows here. A strip of bytes under an item is
 *  not: a row has its bytes on it. */
export type FieldItem = Extract<Item, { kind: "row" | "gap" | "more" | "pending" }>;

/** One row of a structure at Fields. */
export type FieldRow = {
  readonly item: FieldItem;
  /** How far the name steps in: 0 for a field of the structure itself. */
  readonly level: number;
  /** The bytes drawn on the row. */
  readonly shown: Stretch | null;
  /** The bytes drawn as address rows after the row. */
  readonly below: Stretch | null;
  /** Whether the item has bytes in the structure that are drawn nowhere. */
  readonly cut: boolean;
  /** A byte of the structure that the row stands at, for a pointer on a part
   *  of the row that is no byte. */
  readonly at: number;
  /** Whether the item's offset counts bytes of the file. The contents of a
   *  compressed run are counted from the start of the unpacked run, so their
   *  offsets are never used as places in the file: `at` is the first stored
   *  byte of the run they were unpacked from. */
  readonly file: boolean;
};

/** A run of rows, `[from, to)`, drawn in front of the byte `at`. It can be
 *  empty: a structure that starts with bytes no item covers has no rows
 *  between its heading and their address rows. */
export type FieldBlock = { readonly at: number; readonly from: number; readonly to: number };

/** Bytes of the structure that keep their address rows, and the row they come
 *  after: -1 for bytes in front of the first row. */
export type FieldCut = Stretch & { readonly after: number };

/** The most bytes a row can show, whatever the view's row is. */
const SHOWN_MAX = 64;

export class FieldPlan {
  readonly rows: readonly FieldRow[];
  /** The rows in the blocks they are drawn in. The first is drawn under the
   *  structure's heading, and each of the rest after the address rows that
   *  follow the block before. */
  readonly blocks: readonly FieldBlock[];
  /** The stretches of the structure that have no address rows, in order. */
  readonly listed: readonly Stretch[];
  /** The rows that show bytes, in order of the first byte each shows. */
  private readonly byByte: readonly number[];
  /** The bytes of the structure, and how many bytes a row of the view held
   *  when the rows were worked out. */
  readonly zone: Stretch;
  readonly bpr: number;

  /** `cuts` in the order of the rows they come after, which is also the order
   *  of their bytes. */
  constructor(rows: readonly FieldRow[], cuts: readonly FieldCut[], zone: Stretch, bpr: number) {
    this.rows = rows;
    this.zone = zone;
    this.bpr = bpr;
    const blocks: FieldBlock[] = [];
    const listed: Stretch[] = [];
    let start = 0;
    let at = zone.from;
    for (const cut of cuts) {
      const end = cut.after + 1;
      if (cut.from > at) listed.push({ from: at, to: cut.from });
      // Two stretches with no row between them are one run of address rows.
      if (blocks.length === 0 || end > start || cut.from > at) blocks.push({ at, from: start, to: end });
      start = end;
      at = cut.to;
    }
    if (start < rows.length || blocks.length === 0) blocks.push({ at, from: start, to: rows.length });
    if (zone.to > at) listed.push({ from: at, to: zone.to });
    this.blocks = blocks;
    this.listed = listed;
    this.byByte = rows.flatMap((r, i) => (r.shown === null ? [] : [i])).sort((a, b) => (rows[a] as Shown).shown.from - (rows[b] as Shown).shown.from || a - b);
  }

  /** The block a row is drawn in. */
  blockOf(row: number): number {
    let lo = 0;
    let hi = this.blocks.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((this.blocks[mid] as FieldBlock).to <= row) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /**
   * The row that shows the byte a bit is in, or -1 when none does.
   *
   * Where several rows show the byte, it is the one whose field holds the bit,
   * and the first of them when none or several do.
   */
  rowAt(bit: number): number {
    const byte = Math.floor(bit / 8);
    let lo = 0;
    let hi = this.byByte.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.shownOf(mid).from <= byte) lo = mid + 1;
      else hi = mid;
    }
    let found = -1;
    for (let i = lo - 1; i >= 0; i--) {
      const s = this.shownOf(i);
      if (s.from <= byte - SHOWN_MAX) break;
      if (byte >= s.to) continue;
      const row = this.byByte[i] as number;
      const item = (this.rows[row] as FieldRow).item;
      if (bit >= item.offsetBits && bit < item.offsetBits + item.sizeBits) return row;
      if (found < 0 || row < found) found = row;
    }
    return found;
  }

  private shownOf(i: number): Stretch {
    return (this.rows[this.byByte[i] as number] as Shown).shown;
  }

  /** Whether a byte is drawn: on a field's row, or on an address row. */
  draws(byte: number): boolean {
    if (byte < this.zone.from || byte >= this.zone.to) return true;
    return !this.isListed(byte) || this.rowAt(byte * 8) >= 0;
  }

  /** Whether a byte of the structure has no address row. */
  private isListed(byte: number): boolean {
    return this.listed.some((l) => byte >= l.from && byte < l.to);
  }

  /** The next row that shows bytes after a row, or before it, in the same
   *  block. -1 when the block has no more. */
  rowBeside(row: number, way: 1 | -1): number {
    const block = this.blocks[this.blockOf(row)] as FieldBlock;
    for (let i = row + way; i >= block.from && i < block.to; i += way) if ((this.rows[i] as FieldRow).shown !== null) return i;
    return -1;
  }

  /** The bytes of the structure that are drawn nowhere, up to `end`, which is
   *  the length of the file for a structure that runs to the end of it. */
  undrawn(end: number): Stretch[] {
    const out: Stretch[] = [];
    for (const l of this.listed) {
      let at = l.from;
      const to = Math.min(l.to, end);
      for (const i of this.byByte) {
        const s = (this.rows[i] as Shown).shown;
        if (s.to <= at) continue;
        if (s.from >= to) break;
        if (s.from > at) out.push({ from: at, to: s.from });
        at = Math.max(at, s.to);
      }
      if (at < to) out.push({ from: at, to });
    }
    return out;
  }
}

type Shown = FieldRow & { readonly shown: Stretch };

/** Whether an item is a row here. */
export function isFieldItem(item: Item): item is FieldItem {
  return item.kind === "row" || item.kind === "gap" || item.kind === "more" || item.kind === "pending";
}

/**
 * Which address space each item's bytes are counted in. Only the file's own
 * bytes, space 0, are bytes of the hex view.
 *
 * A row says which. A gap or the end of a partly drawn list is in the space of
 * the rows beside it, which for the contents of an unpacked stream is not the
 * space of the row they are under.
 */
function spacesOf(items: readonly FieldItem[]): number[] {
  const out: number[] = new Array(items.length).fill(-1);
  /** The items that are waiting to hear, by depth. */
  const waiting = new Map<number, number[]>();
  /** The space of the rows last seen at each depth. */
  const known = new Map<number, number>();
  for (const [i, item] of items.entries()) {
    for (const d of [...known.keys()]) if (d > item.depth) known.delete(d);
    for (const [d, list] of [...waiting]) {
      if (d <= item.depth) continue;
      for (const j of list) out[j] = 0;
      waiting.delete(d);
    }
    if (item.kind === "row") {
      out[i] = item.node.space;
      known.set(item.depth, item.node.space);
      for (const j of waiting.get(item.depth) ?? []) out[j] = item.node.space;
      waiting.delete(item.depth);
      continue;
    }
    const space = known.get(item.depth);
    if (space !== undefined) out[i] = space;
    else waiting.set(item.depth, [...(waiting.get(item.depth) ?? []), i]);
  }
  for (let i = 0; i < out.length; i++) if (out[i] === -1) out[i] = 0;
  return out;
}

/**
 * Work out which row draws each byte of a structure.
 *
 * `items` is what the listing has under the structure's heading. `zone` is the
 * bytes of the structure, cut at the end of the file, and `bpr` how many bytes
 * a row of the view holds, which is the most a field's row shows.
 *
 * When no item of the structure has bytes inside the structure, the plan has
 * no rows, and the view keeps showing the structure's address rows.
 *
 * When the first item is the structure itself, open, with every other item
 * under it, it gets no row: the heading the rows are under names it.
 */
export function planFields(items: readonly Item[], zone: Stretch, bpr: number): FieldPlan {
  const kept = items.filter(isFieldItem);
  const spaces = spacesOf(kept);
  // An open structure is drawn by the rows under it, when any of them has
  // bytes of the file. The contents of a compressed run do not, and then the
  // run's own row has its bytes.
  const covered = new Set<number>();
  const open: number[] = [];
  for (const [i, item] of kept.entries()) {
    while (open.length > 0 && (kept[open.at(-1) as number] as FieldItem).depth >= item.depth) open.pop();
    if (spaces[i] === 0 && item.sizeBits > 0) for (const o of open) covered.add(o);
    if (item.kind === "row" && item.open) open.push(i);
  }
  // The items directly under the heading are the least deep.
  let base = kept.reduce((d, item) => Math.min(d, item.depth), Infinity);
  // The listing's row for the structure itself says what the heading over
  // these rows says already, so it is left out when it is open.
  const own = covered.has(0) && kept.every((item, i) => i === 0 || item.depth > (kept[0] as FieldItem).depth);
  if (own) base++;
  const rows: FieldRow[] = [];
  const cuts: FieldCut[] = [];
  /** The bytes shown on rows so far, as stretches in order that do not touch. */
  const claimed: Stretch[] = [];
  const isClaimed = (from: number, to: number): boolean => {
    let lo = 0;
    let hi = claimed.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((claimed[mid] as Stretch).to <= from) lo = mid + 1;
      else hi = mid;
    }
    const c = claimed[lo];
    return c !== undefined && c.from < to;
  };
  const claim = (from: number, to: number): void => {
    const last = claimed.at(-1);
    // Nearly always after everything so far.
    if (last === undefined || from > last.to) return void claimed.push({ from, to });
    let lo = 0;
    while (lo < claimed.length && (claimed[lo] as Stretch).to < from) lo++;
    let hi = lo;
    let a = from;
    let b = to;
    while (hi < claimed.length && (claimed[hi] as Stretch).from <= b) {
      a = Math.min(a, (claimed[hi] as Stretch).from);
      b = Math.max(b, (claimed[hi] as Stretch).to);
      hi++;
    }
    claimed.splice(lo, hi - lo, { from: a, to: b });
  };
  /** Whether bytes are wholly on address rows already. The stretches are in
   *  order, and the bytes asked about are nearly always after the last. */
  const onAddressRows = (from: number, to: number): boolean => {
    for (let i = cuts.length - 1; i >= 0; i--) {
      const c = cuts[i] as FieldCut;
      if (c.to <= from) return false;
      if (from >= c.from && to <= c.to) return true;
    }
    return false;
  };
  /** Where the bytes drawn so far end, going through the rows in order. Bytes
   *  between here and the next field are ones no item covers. */
  let frontier = zone.from;
  /** More than a row of bytes that no item covers keep their address rows. */
  const hole = (to: number): void => {
    if (to - frontier > bpr) cuts.push({ after: rows.length - 1, from: frontier, to });
  };
  let at = zone.from;
  /** The first byte of the last item that has bytes of the file. */
  let stored = zone.from;
  let any = false;
  for (const [i, item] of kept.entries()) {
    if (own && i === 0) continue;
    const level = item.depth - base;
    let shown: Stretch | null = null;
    let below: Stretch | null = null;
    let cut = false;
    if (!covered.has(i) && spaces[i] === 0 && item.sizeBits > 0) {
      const from = Math.max(zone.from, Math.floor(item.offsetBits / 8));
      const to = Math.min(zone.to, Math.ceil((item.offsetBits + item.sizeBits) / 8));
      // A field with no bytes in the structure is not one of its rows.
      if (to <= from) continue;
      any = true;
      if (onAddressRows(from, to)) shown = null;
      else if (to - from <= Math.min(bpr, SHOWN_MAX)) {
        if (from >= frontier) {
          hole(from);
          frontier = to;
        }
        shown = { from, to };
        claim(from, to);
      } else if (from >= frontier && !isClaimed(from, to)) {
        hole(from);
        below = { from, to };
        cuts.push({ after: rows.length, from, to });
        frontier = to;
      } else cut = true;
    }
    const file = spaces[i] === 0;
    if (shown !== null) at = shown.from;
    else if (below !== null) at = below.from;
    if (file && item.sizeBits > 0) stored = Math.max(zone.from, Math.min(Math.floor(item.offsetBits / 8), zone.to - 1));
    rows.push({ item, level, shown, below, cut, at: file ? at : stored, file });
    if (below !== null) at = Math.max(zone.from, Math.min(below.to, zone.to - 1));
  }
  if (!any) return new FieldPlan([], [], zone, bpr);
  hole(zone.to);
  return new FieldPlan(rows, cuts, zone, bpr);
}
