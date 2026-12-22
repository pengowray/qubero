// Which structures of the hex view are drawn as their heading line alone, and
// what that does to the rows.
//
// A structure here is a stretch of the file with a heading in the hex view:
// a top-level part, or a named part inside one. Each is at one of two levels.
// At Bytes its rows are drawn as they always were. At Summary its bytes take
// no rows, and the heading line is all there is of it.
//
// Structures are placed by the bytes they cover and never by their path or by
// their section. The central directory of a ZIP holds a second reading of each
// local header, and its heading stands inside the entry the header belongs to,
// so by path it is in one part and on screen it is in another.
//
// Nothing here touches the document or knows what is on screen. The view asks
// for the closed stretches once per change of level, `planRows` in
// `rowpieces.ts` says what they leave of the rows, and `rowheights.ts` keeps
// the answer.

import type { HexHeading } from "./computedfields.ts";
import type { ByteId } from "./editmap.ts";

/** A stretch of the file under one heading. `to` is the byte after its last
 *  one, and Infinity for a structure that runs to the end of the file, so that
 *  the place after the last byte belongs to it as well. */
export type Zone = {
  readonly head: HexHeading;
  readonly level: 0 | 1;
  readonly from: number;
  readonly to: number;
  /** What the structure is known by when an edit has moved it: its first byte
   *  and its level. No two structures of a level start at one byte. Written
   *  again when that byte is typed over. */
  id: number;
};

/** A stretch of bytes that takes no rows, and the structure it is. `past` is
 *  the first byte after it that has a row, on the far side of any other closed
 *  stretches that follow it with nothing between. */
export type Shut = { readonly from: number; readonly to: number; readonly zone: Zone; past: number };

/** The byte a heading stands in front of. */
export const headingByte = (h: HexHeading): number => Math.floor(h.offsetBits / 8);

/**
 * The headings in order of offset.
 *
 * The listing gives them in the order of its own rows, which is not the order
 * of the bytes where a template reads something twice: a ZIP's directory comes
 * after its entries and heads a second reading of each entry's header. A list
 * already in order is handed back as it is.
 */
export function inOffsetOrder(headings: readonly HexHeading[]): readonly HexHeading[] {
  const sorted = headings.every((h, i) => i === 0 || (headings[i - 1] as HexHeading).offsetBits <= h.offsetBits);
  // `sort` is stable, so headings at one place and level keep their order.
  return sorted ? headings : [...headings].sort((a, b) => a.offsetBits - b.offsetBits || a.level - b.level);
}

/** The structures of one level, each cut off where the next one starts. A
 *  structure left with no bytes is dropped. */
function zonesOf(headings: readonly HexHeading[], level: 0 | 1, fileBytes: number, stops: readonly Zone[], idOf: (byte: number) => ByteId): Zone[] {
  const heads = headings.filter((h) => h.level === level && h.sizeBits > 0);
  const out: Zone[] = [];
  let s = 0;
  for (const [i, head] of heads.entries()) {
    const from = headingByte(head);
    let to = Math.ceil((head.offsetBits + head.sizeBits) / 8);
    if (to >= fileBytes) to = Infinity;
    const next = heads[i + 1];
    if (next !== undefined) to = Math.min(to, headingByte(next));
    // A structure inside a part ends where the part does, and one that is in
    // no part ends where the next part starts.
    while (s < stops.length && (stops[s] as Zone).to <= from) s++;
    const stop = stops[s];
    if (stop !== undefined) to = Math.min(to, stop.from <= from ? stop.to : stop.from);
    if (to > from) out.push({ head, level, from, to, id: idOf(from) * 2 + level });
  }
  return out;
}

/** The last zone starting at or before a byte, if it reaches the byte. */
function zoneAt(zones: readonly Zone[], byte: number): Zone | null {
  let lo = 0;
  let hi = zones.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((zones[mid] as Zone).from <= byte) lo = mid + 1;
    else hi = mid;
  }
  const z = zones[lo - 1];
  return z !== undefined && byte < z.to ? z : null;
}

/** Every structure of the file, by the bytes it covers. */
export class Zones {
  /** The top-level parts, in order and not overlapping. */
  readonly parts: readonly Zone[];
  /** The structures inside them, likewise. */
  readonly inner: readonly Zone[];

  /** `headings` in order of offset. `idOf` says what a byte is known by, which
   *  is its address until the file is edited. */
  constructor(headings: readonly HexHeading[], fileBytes: number, idOf: (byte: number) => ByteId = (byte) => byte) {
    this.parts = zonesOf(headings, 0, fileBytes, [], idOf);
    this.inner = zonesOf(headings, 1, fileBytes, this.parts, idOf);
  }

  get empty(): boolean {
    return this.parts.length === 0 && this.inner.length === 0;
  }

  partAt(byte: number): Zone | null {
    return zoneAt(this.parts, byte);
  }

  innerAt(byte: number): Zone | null {
    return zoneAt(this.inner, byte);
  }

  /** The structure a heading names, or null for one that has no bytes of its
   *  own to hide. */
  of(h: HexHeading): Zone | null {
    const z = h.level === 0 ? this.partAt(headingByte(h)) : this.innerAt(headingByte(h));
    return z !== null && z.head.key === h.key ? z : null;
  }

  /** The structures a byte is in, the innermost first. */
  chainAt(byte: number): Zone[] {
    return [this.innerAt(byte), this.partAt(byte)].filter((z): z is Zone => z !== null);
  }

  /** The structures inside a part. */
  insideOf(part: Zone): Zone[] {
    return this.inner.filter((z) => z.from >= part.from && z.from < part.to);
  }

  /** The stretches that take no rows, in order and not overlapping. A
   *  structure inside a part that is itself closed adds nothing: the part's
   *  stretch covers it. */
  shut(isShut: (z: Zone) => boolean): Shut[] {
    const out: Shut[] = [];
    for (const z of this.parts) if (isShut(z)) out.push({ from: z.from, to: z.to, zone: z, past: z.to });
    const parts = [...out];
    let k = 0;
    for (const z of this.inner) {
      while (k < parts.length && (parts[k] as Shut).to <= z.from) k++;
      if ((parts[k]?.from ?? Infinity) <= z.from) continue;
      if (isShut(z)) out.push({ from: z.from, to: z.to, zone: z, past: z.to });
    }
    if (out.length !== parts.length) out.sort((a, b) => a.from - b.from);
    for (let i = out.length - 2; i >= 0; i--) {
      const next = out[i + 1] as Shut;
      if (next.from === (out[i] as Shut).to) (out[i] as Shut).past = next.past;
    }
    return out;
  }
}

/** The closed stretch a byte is in, or null. */
export function shutAt(shut: readonly Shut[], byte: number): Shut | null {
  const s = shut[firstEndingAfter(shut, byte)];
  return s !== undefined && s.from <= byte ? s : null;
}

/** The index of the first closed stretch that ends after a byte. */
function firstEndingAfter(shut: readonly Shut[], byte: number): number {
  let lo = 0;
  let hi = shut.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((shut[mid] as Shut).to <= byte) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

const NONE: readonly Shut[] = [];

/** The closed stretches that reach into `[from, to)`. */
export function shutWithin(shut: readonly Shut[], from: number, to: number): readonly Shut[] {
  let i = firstEndingAfter(shut, from);
  if (((shut[i] as Shut | undefined)?.from ?? Infinity) >= to) return NONE;
  const out: Shut[] = [];
  for (; i < shut.length && (shut[i] as Shut).from < to; i++) out.push(shut[i] as Shut);
  return out;
}

/** The headings that are drawn: all but the ones inside a closed stretch. The
 *  stretch's own heading stays, and so does any heading before it in the list
 *  or no deeper than it that starts at the same byte. */
export function shownHeadings(headings: readonly HexHeading[], shut: readonly Shut[]): readonly HexHeading[] {
  if (shut.length === 0) return headings;
  const out: HexHeading[] = [];
  let k = 0;
  // Whether the stretch's own heading has gone past, which is what tells a
  // heading over it from one inside it where both start at one byte.
  let past = false;
  for (const h of headings) {
    const at = headingByte(h);
    while (k < shut.length && (shut[k] as Shut).to <= at) {
      k++;
      past = false;
    }
    const s = shut[k];
    if (s === undefined || at < s.from) out.push(h);
    else if (h === s.zone.head) {
      past = true;
      out.push(h);
    } else if (at === s.from && (!past || h.level <= s.zone.level)) out.push(h);
  }
  return out;
}

/**
 * The level each structure is at.
 *
 * Two things decide it. The reader sets a structure to Summary or to Bytes,
 * and that stays. A structure at Summary is also drawn with its bytes while
 * the cursor is in it, from when the cursor arrives there until it leaves or
 * until the reader sets the structure to Summary again.
 *
 * `chain` in what follows is the structures at one place, the innermost first,
 * as `Zones.chainAt` gives them.
 */
export class Levels {
  /** The structures set to Summary, by what each is known by. */
  private readonly summary = new Set<number>();
  /** The ones of those drawn with their bytes because the cursor is in them. */
  private visited: ReadonlySet<number> = new Set();
  /** What a structure was known by first, for one whose first byte has been
   *  typed over since. */
  private readonly first = new Map<number, number>();

  /** Whether any structure is set to Summary. */
  get any(): boolean {
    return this.summary.size > 0;
  }

  private idOf(z: Zone): number {
    return this.first.get(z.id) ?? z.id;
  }

  /** Whether a structure is drawn as its heading line alone. */
  isShut(z: Zone): boolean {
    const id = this.idOf(z);
    return this.summary.has(id) && !this.visited.has(id);
  }

  /** Whether a structure is set to Summary, open for the cursor or not. */
  isSummary(z: Zone): boolean {
    return this.summary.has(this.idOf(z));
  }

  /** A structure has got another first byte, and is known by that from now on
   *  as well. Undoing what changed it brings the first one back. */
  renamed(from: Zone, id: number): void {
    const was = this.idOf(from);
    if (was !== id) this.first.set(id, was);
  }

  /** The cursor is now in these structures and in no others. True when that
   *  changes what is drawn. */
  visit(chain: readonly Zone[]): boolean {
    if (this.summary.size === 0) return false;
    const now = new Set(chain.map((z) => this.idOf(z)).filter((k) => this.summary.has(k)));
    if (now.size === this.visited.size && [...now].every((k) => this.visited.has(k))) return false;
    this.visited = now;
    return true;
  }

  private set(zones: readonly Zone[], summary: boolean): boolean {
    let changed = false;
    const visited = new Set(this.visited);
    for (const z of zones) {
      const was = this.isShut(z);
      const id = this.idOf(z);
      if (summary) {
        this.summary.add(id);
        visited.delete(id);
      } else this.summary.delete(id);
      if (was !== summary) changed = true;
    }
    this.visited = visited;
    return changed;
  }

  /** One level out: the innermost structure still showing its bytes goes to
   *  Summary. True when that changes what is drawn, as in the rest of these. */
  out(chain: readonly Zone[]): boolean {
    const shut = chain.reduce((n, z, i) => (this.isShut(z) ? i : n), -1);
    const z = chain[shut + 1];
    return z !== undefined && this.set([z], true);
  }

  /** One level in: the outermost structure at Summary shows its bytes. */
  in(chain: readonly Zone[]): boolean {
    const z = [...chain].reverse().find((s) => this.isShut(s));
    // With none at Summary, one that is open for the cursor stays open.
    return this.set(z === undefined ? chain : [z], false);
  }

  /** One structure to its other level. */
  flip(z: Zone): boolean {
    return this.set([z], !this.isShut(z));
  }

  /** The same as `in` and `out` for several structures at once: `outer`, and on the way in
   *  `inner` as well once every one of `outer` is at Bytes. */
  outAll(outer: readonly Zone[]): boolean {
    return this.set(outer, true);
  }
  inAll(outer: readonly Zone[], inner: readonly Zone[]): boolean {
    return this.set(outer, false) || this.set(inner, false);
  }

  /** Every structure back to Bytes. */
  clear(): void {
    this.summary.clear();
    this.first.clear();
    this.visited = new Set();
  }
}

/** The travel of a wheel or a trackpad that is worth one level, in pixels. */
export const NOTCH_PX = 100;

/** A single report of at least this much, coming after a pause, is a notch of a
 *  wheel. Browsers give one as anything from 53 to 120 pixels. */
const WHEEL_PX = 50;
const PAUSE_MS = 25;
/** After this long without a report, travel short of a level is forgotten. */
const FORGET_MS = 400;

/**
 * Wheel reports turned into levels: 1 for one level out, -1 for one level in,
 * 0 for neither.
 *
 * A notch of a mouse wheel is one report and one level, whatever size the
 * browser gives it. A trackpad sends many small ones, which are added up.
 */
export class Notches {
  private px = 0;
  private last = -Infinity;

  turn(px: number, at: number): number {
    const gap = at - this.last;
    this.last = at;
    if (px === 0) return 0;
    if (Math.abs(px) >= WHEEL_PX && gap > PAUSE_MS) {
      this.px = 0;
      return Math.sign(px);
    }
    if (gap > FORGET_MS || Math.sign(px) !== Math.sign(this.px)) this.px = 0;
    this.px += px;
    if (Math.abs(this.px) < NOTCH_PX) return 0;
    const way = Math.sign(this.px);
    this.px = 0;
    return way;
  }
}
