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

/** A stretch of the file under one heading. `to` is the byte after its last
 *  one, and Infinity for a structure that runs to the end of the file, so that
 *  the place after the last byte belongs to it as well. */
export type Zone = {
  readonly head: HexHeading;
  readonly level: 0 | 1;
  readonly from: number;
  readonly to: number;
};

/** A stretch of bytes that takes no rows, and the structure it is. */
export type Shut = { readonly from: number; readonly to: number; readonly zone: Zone };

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
function zonesOf(headings: readonly HexHeading[], level: 0 | 1, fileBytes: number, stops: readonly Zone[]): Zone[] {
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
    if (to > from) out.push({ head, level, from, to });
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

  /** `headings` in order of offset. */
  constructor(headings: readonly HexHeading[], fileBytes: number) {
    this.parts = zonesOf(headings, 0, fileBytes, []);
    this.inner = zonesOf(headings, 1, fileBytes, this.parts);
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
    for (const z of this.parts) if (isShut(z)) out.push({ from: z.from, to: z.to, zone: z });
    const parts = [...out];
    let k = 0;
    for (const z of this.inner) {
      while (k < parts.length && (parts[k] as Shut).to <= z.from) k++;
      if ((parts[k]?.from ?? Infinity) <= z.from) continue;
      if (isShut(z)) out.push({ from: z.from, to: z.to, zone: z });
    }
    return out.length === parts.length ? out : out.sort((a, b) => a.from - b.from);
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
