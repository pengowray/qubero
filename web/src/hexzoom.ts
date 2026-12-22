// Which level each structure of the hex view is drawn at, and what that does to
// the rows.
//
// A structure here is a stretch of the file with a heading in the hex view:
// a top-level part, or a named part inside one. Each is at one of three levels.
// At Bytes its rows are drawn as they always were. At Summary its bytes take
// no rows, and the heading line is all there is of it. At Fields it is drawn as
// one row per field, each with the field's bytes, and only a field too long
// for one row keeps address rows: see `fieldrows.ts`.
//
// Structures are placed by the bytes they cover and never by their path or by
// their section. The central directory of a ZIP holds a second reading of each
// local header, and its heading stands inside the entry the header belongs to,
// so by path it is in one part and on screen it is in another.
//
// Nothing here touches the document or knows what is on screen. The view asks
// for the stretches that take no address rows once per change of level,
// `planRows` in `rowpieces.ts` says what they leave of the rows, and
// `rowheights.ts` keeps the answer.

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
  /** The part a structure inside one is in. Null for a part, and for a
   *  structure that is in none. */
  readonly part: Zone | null;
};

/** A stretch of bytes, `[from, to)`. */
export type Stretch = { readonly from: number; readonly to: number };

/**
 * A stretch of bytes that takes no address rows, and the structure it is in.
 *
 * The bytes of a structure at Summary are not drawn at all. Those of one at
 * Fields are drawn on the rows of its fields, and `listed` is true. `past` is
 * the first byte after the stretch that has an address row, on the far side of
 * any other such stretches that follow it with nothing between.
 */
export type Shut = { readonly from: number; readonly to: number; readonly zone: Zone; past: number; readonly listed: boolean };

/** The three levels, from the least shown to the most. */
export type Level = 0 | 1 | 2;
export const SUMMARY = 0;
export const BYTES = 1;
export const FIELDS = 2;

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
    const part = stop !== undefined && stop.from <= from ? stop : null;
    if (to > from) out.push({ head, level, from, to, id: idOf(from) * 2 + level, part });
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
    return this.inner.filter((z) => z.part === part);
  }

  /** Whether a part has structures inside it. */
  hasInside(part: Zone): boolean {
    let lo = 0;
    let hi = this.inner.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((this.inner[mid] as Zone).from < part.from) lo = mid + 1;
      else hi = mid;
    }
    const z = this.inner[lo];
    return z !== undefined && z.from < part.to;
  }

  /**
   * The stretches that take no address rows, in order and not overlapping.
   *
   * A structure at Summary is one stretch. `listed` gives the stretches of a
   * structure at Fields, in order: its bytes without those of the fields that
   * keep address rows. A structure inside a part at Summary adds nothing: the
   * part's stretch covers it.
   */
  shut(isShut: (z: Zone) => boolean, listed: (z: Zone) => readonly Stretch[] | null = () => null): Shut[] {
    const out: Shut[] = [];
    const add = (z: Zone): void => {
      if (isShut(z)) return void out.push({ from: z.from, to: z.to, zone: z, past: z.to, listed: false });
      for (const l of listed(z) ?? []) if (l.to > l.from) out.push({ from: l.from, to: l.to, zone: z, past: l.to, listed: true });
    };
    for (const z of this.parts) add(z);
    const count = out.length;
    const parts = out.filter((s) => !s.listed);
    let k = 0;
    for (const z of this.inner) {
      while (k < parts.length && (parts[k] as Shut).to <= z.from) k++;
      if ((parts[k]?.from ?? Infinity) <= z.from) continue;
      add(z);
    }
    if (out.length !== count) out.sort((a, b) => a.from - b.from);
    for (let i = out.length - 2; i >= 0; i--) {
      const next = out[i + 1] as Shut;
      if (next.from === (out[i] as Shut).to) (out[i] as Shut).past = next.past;
    }
    return out;
  }
}

/** The stretch with no address rows that a byte is in, or null. */
export function shutAt(shut: readonly Shut[], byte: number): Shut | null {
  const s = shut[firstEndingAfter(shut, byte)];
  return s !== undefined && s.from <= byte ? s : null;
}

/** The index of the first such stretch that ends after a byte. */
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

/** The stretches with no address rows that reach into `[from, to)`. */
export function shutWithin(shut: readonly Shut[], from: number, to: number): readonly Shut[] {
  let i = firstEndingAfter(shut, from);
  if (((shut[i] as Shut | undefined)?.from ?? Infinity) >= to) return NONE;
  const out: Shut[] = [];
  for (; i < shut.length && (shut[i] as Shut).from < to; i++) out.push(shut[i] as Shut);
  return out;
}

/** The headings that are drawn: all but the ones inside a stretch with no
 *  address rows. The heading of the stretch's structure stays, and so does any
 *  heading before it in the list or no deeper than it that starts at the same
 *  byte. */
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
 * The reader sets a structure to Summary, Bytes or Fields, and that stays. A
 * structure can also be told its level by the part it is in, or by the file:
 * the lane of a part sets every structure inside the part at once, including
 * the records of an archive that have not been read yet, so what is kept for
 * them is one level for the part and not a level for each.
 *
 * A structure is drawn at Bytes while the cursor is on a byte of it that its
 * own level does not draw: any byte of a structure at Summary, and a byte that
 * no field row of a structure at Fields shows. That lasts from when the cursor
 * arrives until it leaves, or until the reader sets the level again.
 *
 * `chain` in what follows is the structures at one place, the innermost first,
 * as `Zones.chainAt` gives them.
 */
export class Levels {
  /** The levels the reader set structure by structure, by what each is known
   *  by: the parts, and the structures inside them. */
  private readonly own: readonly [Map<number, Level>, Map<number, Level>] = [new Map(), new Map()];
  /** The level of the structures inside a part that have none of their own, by
   *  what the part is known by. */
  private readonly inside = new Map<number, Level>();
  /** The level of every other part, and of every other structure inside one. */
  private rest: [Level, Level] = [BYTES, BYTES];
  /** The structures drawn at Bytes because the cursor is in them. */
  private visited: ReadonlySet<number> = new Set();
  /** What a structure was known by first, for one whose first byte has been
   *  typed over since. */
  private readonly first = new Map<number, number>();

  /** Whether a structure has fields to list. A structure set to Fields that
   *  has none is at Bytes. Given by the view, which can read the template. */
  can: (z: Zone) => boolean = () => false;

  /** Whether any structure is set to anything but Bytes. */
  get any(): boolean {
    return this.own[0].size > 0 || this.own[1].size > 0 || this.inside.size > 0 || this.rest[0] !== BYTES || this.rest[1] !== BYTES;
  }

  private idOf(z: Zone): number {
    return this.first.get(z.id) ?? z.id;
  }

  /** The level a structure has when it has none of its own. */
  private inherited(z: Zone): Level {
    const part = z.part === null ? undefined : this.inside.get(this.idOf(z.part));
    return part ?? this.rest[z.level];
  }

  /** The level a structure is set to. */
  private stored(z: Zone): Level {
    return this.own[z.level].get(this.idOf(z)) ?? this.inherited(z);
  }

  /** The level a structure is at: the one it is set to, or Bytes for one set
   *  to Fields that has no fields to list. */
  of(z: Zone): Level {
    const level = this.stored(z);
    return level === FIELDS && !this.can(z) ? BYTES : level;
  }

  /** The level a structure is drawn at, which is Bytes while it is open for
   *  the cursor. */
  drawn(z: Zone): Level {
    return this.visited.has(this.idOf(z)) ? BYTES : this.of(z);
  }

  /** Whether a structure is drawn as its heading line alone. */
  isShut(z: Zone): boolean {
    return this.drawn(z) === SUMMARY;
  }

  /** Whether a structure is drawn as one row per field. */
  isListed(z: Zone): boolean {
    return this.drawn(z) === FIELDS;
  }

  /** Whether a structure is set to Summary, open for the cursor or not. */
  isSummary(z: Zone): boolean {
    return this.stored(z) === SUMMARY;
  }

  /** Whether anything is kept under what a structure is known by. */
  keeps(z: Zone): boolean {
    const id = this.idOf(z);
    return this.own[z.level].has(id) || (z.level === 0 && this.inside.has(id));
  }

  /** A structure has got another first byte, and is known by that from now on
   *  as well. Undoing what changed it brings the first one back. */
  renamed(from: Zone, id: number): void {
    const was = this.idOf(from);
    if (was !== id) this.first.set(id, was);
  }

  /**
   * The cursor is now in these structures and in no others. `undrawn` says
   * whether the cursor's byte is one that the rows of a structure at Fields do
   * not show. True when that changes what is drawn.
   */
  visit(chain: readonly Zone[], undrawn: (z: Zone) => boolean = () => false): boolean {
    if (!this.any) return false;
    const open = (z: Zone): boolean => {
      const level = this.of(z);
      return level === SUMMARY || (level === FIELDS && undrawn(z));
    };
    const now = new Set(chain.filter(open).map((z) => this.idOf(z)));
    if (now.size === this.visited.size && [...now].every((k) => this.visited.has(k))) return false;
    this.visited = now;
    return true;
  }

  /** Set structures to a level, one by one. True when that changes what is
   *  drawn, as in the rest of these. */
  private set(zones: readonly Zone[], level: Level): boolean {
    let changed = false;
    const visited = new Set(this.visited);
    for (const z of zones) {
      const was = this.drawn(z);
      const id = this.idOf(z);
      if (this.inherited(z) === level) this.own[z.level].delete(id);
      else this.own[z.level].set(id, level);
      visited.delete(id);
      this.visited = visited;
      if (this.drawn(z) !== was) changed = true;
    }
    this.visited = visited;
    return changed;
  }

  /** One level out: the innermost structure at Fields goes to Bytes, and with
   *  none there the innermost one still showing its bytes goes to Summary. */
  out(chain: readonly Zone[]): boolean {
    const listed = chain.find((z) => this.of(z) === FIELDS);
    if (listed !== undefined) return this.set([listed], BYTES);
    const shut = chain.reduce((n, z, i) => (this.isShut(z) ? i : n), -1);
    const z = chain[shut + 1];
    return z !== undefined && this.set([z], SUMMARY);
  }

  /** One level in, which is `out` the other way round: the outermost structure
   *  at Summary shows its bytes, and with none there the innermost structure
   *  goes from Bytes to Fields. */
  in(chain: readonly Zone[]): boolean {
    const z = [...chain].reverse().find((s) => this.isShut(s));
    if (z !== undefined) return this.set([z], BYTES);
    // One at Summary that is open for the cursor stays open.
    const open = chain.filter((s) => this.isSummary(s));
    if (open.length > 0) return this.set(open, BYTES);
    const inner = chain[0];
    return inner !== undefined && this.of(inner) === BYTES && this.can(inner) && this.set([inner], FIELDS);
  }

  /** The triangle on a heading: a structure at Summary shows its bytes, and
   *  any other goes to Summary. */
  flip(z: Zone): boolean {
    return this.set([z], this.isShut(z) ? BYTES : SUMMARY);
  }

  /** The other control on a heading: between Bytes and Fields. A structure at
   *  Summary goes to Fields as well. */
  list(z: Zone): boolean {
    return this.set([z], this.of(z) === FIELDS ? BYTES : FIELDS);
  }

  /** Several structures to Summary at once. */
  outAll(outer: readonly Zone[]): boolean {
    return this.set(outer, SUMMARY);
  }
  /** `outer` to Bytes, and `inner` as well once every one of `outer` is. */
  inAll(outer: readonly Zone[], inner: readonly Zone[]): boolean {
    return this.set(outer, BYTES) || this.set(inner, BYTES);
  }

  /**
   * One step of the lane of a structure that has others inside it: a part, or
   * the whole file when `part` is null.
   *
   * Going out, the structures at Fields go to Bytes. With none there the ones
   * inside go to Summary, which in an archive is one line per file. With all
   * of those at Summary the structure itself goes there, or for the whole
   * file every part. Going in is the same steps the other way.
   *
   * `outer` is the part, or every part. `inner` is the structures inside that
   * are known, and `more` says there are others that have not been read. They
   * get the level the known ones are given.
   */
  step(way: number, part: Zone | null, outer: readonly Zone[], inner: readonly Zone[], more: boolean): boolean {
    const all = [...outer, ...inner];
    const before = all.map((z) => this.drawn(z));
    const partId = part === null ? null : this.idOf(part);
    /** The levels of the structures that have not been read. */
    const unread = (): Level[] => (!more ? [] : partId === null ? [this.rest[1], ...this.inside.values()] : [this.inside.get(partId) ?? this.rest[1]]);
    const wasUnread = unread().join();
    const insideAt = (level: Level): boolean => inner.some((z) => this.of(z) === level) || unread().includes(level);
    const outerAt = (level: Level): boolean => outer.some((z) => this.of(z) === level);
    /** Take the structures inside from one level to another, or all of them
     *  when `from` is null. What is kept for the part, or for the file, goes
     *  first, since that is the level of the ones that have none of their own. */
    const setInside = (from: Level | null, to: Level): void => {
      if (partId === null) {
        for (const [id, level] of [...this.inside]) {
          if (from === null) this.inside.delete(id);
          else if (level === from) this.inside.set(id, to);
        }
        if (from === null || this.rest[1] === from) this.rest = [this.rest[0], to];
      } else if (from === null || (this.inside.get(partId) ?? this.rest[1]) === from) {
        if (to === this.rest[1]) this.inside.delete(partId);
        else this.inside.set(partId, to);
      }
      for (const z of inner) {
        const id = this.idOf(z);
        const own = this.own[1].get(id);
        if (own === undefined || (from !== null && own !== from)) continue;
        if (from === null || this.inherited(z) === to) this.own[1].delete(id);
        else this.own[1].set(id, to);
      }
    };
    /** The same for the part, or for every part. */
    const setOuter = (from: Level | null, to: Level): void => {
      if (partId === null && (from === null || this.rest[0] === from)) this.rest = [to, this.rest[1]];
      for (const z of outer) {
        const id = this.idOf(z);
        if (from !== null && this.stored(z) !== from && this.own[0].get(id) !== from) continue;
        if (this.inherited(z) === to) this.own[0].delete(id);
        else this.own[0].set(id, to);
      }
    };
    if (way > 0) {
      if (insideAt(FIELDS) || outerAt(FIELDS)) {
        setInside(FIELDS, BYTES);
        setOuter(FIELDS, BYTES);
      } else if (!outer.every((z) => this.isSummary(z)) && insideAt(BYTES)) setInside(null, SUMMARY);
      else setOuter(null, SUMMARY);
    } else if (outerAt(SUMMARY)) setOuter(SUMMARY, BYTES);
    else if (insideAt(SUMMARY)) setInside(SUMMARY, BYTES);
    else {
      setInside(null, FIELDS);
      setOuter(null, FIELDS);
    }
    const ids = new Set(all.map((z) => this.idOf(z)));
    this.visited = new Set([...this.visited].filter((id) => !ids.has(id)));
    return all.some((z, i) => this.drawn(z) !== before[i]) || unread().join() !== wasUnread;
  }

  /** Every structure back to Bytes. */
  clear(): void {
    this.own[0].clear();
    this.own[1].clear();
    this.inside.clear();
    this.rest = [BYTES, BYTES];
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
