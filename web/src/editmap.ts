// Which byte of the document is which after an edit.
//
// The document is made of runs: stretches of the file it was opened from, and
// stretches of what has been typed or pasted since. An edit cuts runs and puts
// others between them, and never uses a stretch twice, so a byte can be told by
// the run it came from wherever edits have moved it. Undoing an edit brings
// back the same runs, and a byte that was deleted is the same byte again.
//
// The hex view uses this to keep a structure closed when an edit moves it. The
// place of a structure in the template's tree is no good for that: the third
// entry of a list is the second one once the first is deleted.

import type { HexHeading } from "./computedfields.ts";

/** A run from the original file, one of what was added, and one that starts or
 *  ends inside a byte, of which nothing more is known. */
const LOOSE = 2;

/** What a byte is known by. The same number for the same byte before and after
 *  an edit elsewhere, and for no other byte. */
export type ByteId = number;

/** A stretch of bytes that is in the document both before and after an edit. */
type Kept = { readonly from: number; readonly to: number; readonly len: number };

/** The runs a document is made of at one moment. */
export class Runs {
  private readonly flat: ArrayLike<number>;

  /** `flat` is four numbers a run, as the core gives a plan for saving: the
   *  kind, where it is in the document, where it came from, and its length. */
  constructor(flat: ArrayLike<number>) {
    this.flat = flat;
  }

  static whole(bytes: number): Runs {
    return new Runs([0, 0, 0, bytes]);
  }

  get count(): number {
    return this.flat.length / 4;
  }
  kind(i: number): number {
    return this.flat[i * 4] as number;
  }
  at(i: number): number {
    return this.flat[i * 4 + 1] as number;
  }
  source(i: number): number {
    return this.flat[i * 4 + 2] as number;
  }
  size(i: number): number {
    return this.flat[i * 4 + 3] as number;
  }
  get bytes(): number {
    const n = this.count;
    return n === 0 ? 0 : this.at(n - 1) + this.size(n - 1);
  }

  /** Whether another set of runs is the same one. */
  same(other: Runs): boolean {
    if (this.flat.length !== other.flat.length) return false;
    for (let i = 0; i < this.flat.length; i++) if (this.flat[i] !== other.flat[i]) return false;
    return true;
  }

  idOf(byte: number): ByteId {
    let lo = 0;
    let hi = this.count;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.at(mid) <= byte) lo = mid + 1;
      else hi = mid;
    }
    const i = lo - 1;
    // By its address, as a number that no byte of the other kinds has.
    if (i < 0 || this.kind(i) === LOOSE) return byte + 0.25;
    const from = this.source(i) + byte - this.at(i);
    return this.kind(i) === 0 ? from : -1 - from;
  }
}

/** The stretches that two sets of runs have in common, in the order they have
 *  before. */
function keptBetween(before: Runs, after: Runs): Kept[] {
  const order: number[] = [];
  for (let i = 0; i < after.count; i++) if (after.kind(i) !== LOOSE) order.push(i);
  order.sort((a, b) => after.kind(a) - after.kind(b) || after.source(a) - after.source(b));
  const out: Kept[] = [];
  for (let i = 0; i < before.count; i++) {
    const kind = before.kind(i);
    if (kind === LOOSE) continue;
    const from = before.source(i);
    const end = from + before.size(i);
    // The first run after the edit that ends past where this one starts.
    let lo = 0;
    let hi = order.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      const j = order[mid] as number;
      if (after.kind(j) < kind || (after.kind(j) === kind && after.source(j) + after.size(j) <= from)) lo = mid + 1;
      else hi = mid;
    }
    for (; lo < order.length; lo++) {
      const j = order[lo] as number;
      if (after.kind(j) !== kind || after.source(j) >= end) break;
      const s = Math.max(from, after.source(j));
      const e = Math.min(end, after.source(j) + after.size(j));
      if (e > s) out.push({ from: before.at(i) + s - from, to: after.at(j) + s - after.source(j), len: e - s });
    }
  }
  return out;
}

/** Where the bytes of a document went. */
export class EditMap {
  private readonly kept: readonly Kept[];
  /** Whether every byte is at the address it had, whatever is in it now. */
  readonly still: boolean;
  private readonly sameSize: boolean;
  private readonly grown: number;
  /** Whether a run after the edit starts or ends inside a byte. */
  private readonly loose: boolean;
  private readonly bytes: number;

  constructor(before: Runs, after: Runs) {
    this.bytes = after.bytes;
    this.grown = after.bytes - before.bytes;
    this.sameSize = this.grown === 0;
    this.kept = keptBetween(before, after);
    let loose = false;
    for (let i = 0; i < after.count; i++) loose ||= after.kind(i) === LOOSE;
    for (let i = 0; i < before.count; i++) loose ||= before.kind(i) === LOOSE;
    this.loose = loose;
    this.still = this.sameSize && !loose && this.kept.every((k) => k.from === k.to);
  }

  private keptAfter(byte: number): number {
    let lo = 0;
    let hi = this.kept.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      const k = this.kept[mid] as Kept;
      if (k.from + k.len <= byte) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /** Where a byte is now, or null when it was deleted. A byte typed over is
   *  where it was. */
  at(byte: number): number | null {
    const k = this.kept[this.keptAfter(byte)];
    if (k !== undefined && k.from <= byte) return byte + k.to - k.from;
    if (this.sameSize) return byte;
    // Past bits put in or taken out, every byte is made of parts of two.
    return this.loose ? Math.max(0, Math.min(this.bytes, byte + this.grown)) : null;
  }

  /** Where the end of a stretch that stopped in front of `byte` is now: in
   *  front of the first byte from there on that is still in the document. */
  end(byte: number): number {
    const own = this.at(byte);
    if (own !== null) return own;
    const k = this.kept[this.keptAfter(byte)];
    return k === undefined ? this.bytes : k.to;
  }
}

/**
 * The headings of the parts of a document, moved to where an edit put them.
 *
 * What stands in until the edited file has been read again. A part whose first
 * byte is gone has no heading, and one that lost bytes or gained some is
 * shorter or longer.
 */
export function movedHeadings(headings: readonly HexHeading[], map: EditMap): readonly HexHeading[] {
  if (map.still) return headings;
  const out: HexHeading[] = [];
  for (const h of headings) {
    const from = Math.floor(h.offsetBits / 8);
    const to = h.sizeBits === 0 ? map.end(from) : map.at(from);
    if (to === null) continue;
    const offsetBits = to * 8 + (h.offsetBits % 8);
    const last = h.offsetBits + h.sizeBits;
    const end = map.end(Math.ceil(last / 8)) * 8 - (Math.ceil(last / 8) * 8 - last);
    const sizeBits = h.sizeBits === 0 ? 0 : Math.max(8, end - offsetBits);
    out.push(offsetBits === h.offsetBits && sizeBits === h.sizeBits ? h : { ...h, offsetBits, sizeBits });
  }
  return out;
}
