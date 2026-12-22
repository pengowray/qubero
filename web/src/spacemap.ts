// Which stored bits of the file made which bytes of an unpacked stream, and
// the other way round, for the decoded pane (`decodedpane.ts`).
//
// A byte offset in an unpacked stream and a bit offset in the file are both
// plain numbers, and using one where the other was meant puts the cursor, or
// an edit, on a byte the reader is not looking at. So each has a type of its
// own here, and this module is the only place that makes one from the other.
// Everything the pane's views report is a `DecodedByte`; the hex view of the
// file is only ever given `FileBit` ranges that `toStored` returned.
//
// Both directions return lists of ranges. One stored code can give several
// bytes, one decoded item can come from several codes, and a stream joined
// from several runs is stored in several places.
//
// A stream can be inside another: a PNG's pixels are the unfiltered rows of
// the inflated data of the joined IDAT chunks. A `SpaceChain` lists the spaces
// from the one whose run is in the file to the one being shown, and the map
// goes through each.

import type { MapStep } from "./doc.ts";
import { fieldBits, fieldStart } from "./hexcell.ts";

declare const fileBitBrand: unique symbol;
declare const decodedByteBrand: unique symbol;

/** A bit offset in the file itself, with the high bit of each byte first:
 *  how the hex view, its cursor and `Doc.locate` count. A deflate code's own
 *  bits are counted from the low bit of each byte, and are turned round here
 *  before they are given out as these. */
export type FileBit = number & { readonly [fileBitBrand]: true };
/** A byte offset in the unpacked stream the decoded pane shows. */
export type DecodedByte = number & { readonly [decodedByteBrand]: true };

/** Mark a number as a bit of the file. Only for a number that is one: an
 *  offset the file's own hex view or template reported. */
export const fileBit = (n: number): FileBit => n as FileBit;
/** Mark a number as a byte of the unpacked stream. Only for a number one of
 *  the pane's own views reported. */
export const decodedByte = (n: number): DecodedByte => n as DecodedByte;

export type FileRange = { readonly startBit: FileBit; readonly endBit: FileBit };
export type DecodedRange = { readonly start: DecodedByte; readonly end: DecodedByte };

/** One space, as much of it as the map asks: `Doc` over that space. */
export type SpaceLevel = {
  readonly lengthBytes: number;
  /** True for a codec that gives its input out as it is, such as a stored ZIP
   *  entry's. The core reports the whole of such a run as one block. A block of
   *  any other codec that gives as many bytes as it read is no copy: a cipher
   *  or a byte swap does that too. */
  readonly copies?: boolean;
  /** The step that wrote this byte of the space. Its bits count from
   *  `run_offset_bits` in the space the run is in. */
  mapOutAny(byte: number): MapStep | null;
  /** The step that read this bit of the file. Only the first level of a
   *  chain is asked, since the core answers for a run in the file only. */
  mapIn(bit: number): MapStep | null;
};

export type SpaceChain = {
  /** The spaces between the file and the one shown: the first has its run in
   *  the file, each later one has its run in the one before, and the last is
   *  the space the decoded ranges count in. */
  readonly levels: readonly SpaceLevel[];
  /** Whether the codec that reads the file's bits takes the low bit of each
   *  byte first, as deflate and LZW do, so its steps count that way too. See
   *  `countsLowBitFirst`. */
  readonly lowBitFirst: boolean;
};

type Bits = { readonly start: number; readonly end: number };

/** The most steps `toStored` reads for one range one by one. Past it the rest
 *  of each run is taken as one stretch, with the headers of its blocks. */
export const STEP_LIMIT = 2048;
/** The most runs of the file it looks for in the rest of a range, each of
 *  which takes some twenty questions to find the end of. */
export const RUN_LIMIT = 512;

/** A step whose output is its input moved along, byte for byte, so a part of
 *  its output came from the same part of its input: a stored run, and a PNG
 *  row, whose every filtered byte gives the unfiltered byte in its place. */
function positional(level: SpaceLevel, step: MapStep): boolean {
  const inPlace = step.kind === "stored" || step.kind === "filtered" || (step.kind === "block" && level.copies === true);
  return inPlace && step.in_end - step.in_start === (step.out_end - step.out_start) * 8;
}

const inStart = (s: MapStep): number => s.run_offset_bits + s.in_start;
const inEnd = (s: MapStep): number => s.run_offset_bits + s.in_end;

/** Sorted, with ranges that touch or overlap made one. */
function merged(list: readonly Bits[]): Bits[] {
  const sorted = list.filter((r) => r.end > r.start).sort((a, b) => a.start - b.start);
  const out: Bits[] = [];
  for (const r of sorted) {
    const last = out[out.length - 1];
    if (last !== undefined && r.start <= last.end) out[out.length - 1] = { start: last.start, end: Math.max(last.end, r.end) };
    else out.push(r);
  }
  return out;
}

/** The last step before byte `end` that is in the same run as `from`. */
function lastOfRun(level: SpaceLevel, from: MapStep, end: number): MapStep {
  const inRun = (byte: number): MapStep | null => {
    const s = level.mapOutAny(byte);
    return s !== null && s.run_offset_bits === from.run_offset_bits && s.in_start >= from.in_start ? s : null;
  };
  // Most often there is one run and the range ends in it.
  let last = inRun(end - 1);
  if (last !== null) return last;
  last = from;
  // One run is often short beside the range, so the end is looked for in
  // strides that double, and then by halving between the last two.
  let lo = from.out_end - 1;
  let hi = end - 1;
  for (let stride = 1024; lo + stride < hi; stride *= 2) {
    const s = inRun(lo + stride);
    if (s === null) {
      hi = lo + stride;
      break;
    }
    last = s;
    lo = s.out_end - 1;
  }
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    const s = inRun(mid);
    if (s === null) hi = mid;
    else {
      last = s;
      lo = Math.max(mid, s.out_end - 1);
    }
  }
  return last;
}

/** The bits of the space a level's run is in that wrote bits `from` to `to`
 *  of the level's own bytes. */
function up(level: SpaceLevel, from: number, to: number, out: Bits[], seen: { foreign: boolean }): void {
  const first = Math.floor(from / 8);
  const end = Math.min(level.lengthBytes, Math.ceil(to / 8));
  const part = (step: MapStep): Bits | null => {
    if (step.in_file === false) seen.foreign = true;
    if (step.in_end <= step.in_start) return null;
    if (!positional(level, step)) return { start: inStart(step), end: inEnd(step) };
    const a = Math.max(from, step.out_start * 8) - step.out_start * 8;
    const b = Math.min(to, step.out_end * 8) - step.out_start * 8;
    return b > a ? { start: inStart(step) + a, end: inStart(step) + b } : null;
  };
  let byte = first;
  let steps = 0;
  while (byte < end) {
    const step = level.mapOutAny(byte);
    if (step === null) {
      byte++;
      continue;
    }
    if (++steps > STEP_LIMIT) {
      // Too long to read step by step. The codes of one run are in the order
      // of the bytes they wrote, so the stretch from here to the run's last
      // code holds the rest of them. What is between two runs is no code: the
      // header of the next chunk, or any other part of the file.
      const last = steps > STEP_LIMIT + RUN_LIMIT ? level.mapOutAny(end - 1) : lastOfRun(level, step, end);
      const a = part(step);
      const b = last === null ? null : part(last);
      if (a !== null && b !== null && b.end > a.start) out.push({ start: a.start, end: b.end });
      if (last === null) return;
      byte = Math.max(byte + 1, last.out_end);
      continue;
    }
    const got = part(step);
    if (got !== null) out.push(got);
    byte = Math.max(byte + 1, step.out_end);
  }
}

/** The bits of the file that made these bytes, as the codec counts them. */
function codeBits({ levels }: SpaceChain, ranges: readonly DecodedRange[]): Bits[] {
  let bits: Bits[] = merged(ranges.map((r) => ({ start: r.start * 8, end: r.end * 8 })));
  if (levels.length === 0) return [];
  for (let i = levels.length - 1; i >= 0; i--) {
    const level = levels[i];
    if (level === undefined) return [];
    const next: Bits[] = [];
    const seen = { foreign: false };
    for (const r of bits) up(level, r.start, r.end, next, seen);
    // The first level's run has to be in the file, or these are bits of some
    // other space and must not be handed on as the file's.
    if (i === 0 && seen.foreign) return [];
    bits = merged(next);
  }
  return bits;
}

/**
 * The bits of the file that made these bytes of the shown space. Empty when
 * the map does not reach: a codec that keeps no trace, or bytes still loading.
 */
export function toStored(chain: SpaceChain, ranges: readonly DecodedRange[]): FileRange[] {
  return codeBits(chain, ranges)
    .flatMap((r) => fieldBits(r.start, r.end - r.start, chain.lowBitFirst))
    .map((r) => ({ startBit: fileBit(r.startBit), endBit: fileBit(r.endBit) }));
}

/** Where the file's cursor goes for these bytes: the first bit the codec read
 *  for them, which for a code read from the low bit is not the first bit of
 *  its range. A run of whole bytes starts at the front of its first byte. */
export function storedStart(chain: SpaceChain, ranges: readonly DecodedRange[]): FileBit | null {
  const first = codeBits(chain, ranges)[0];
  if (first === undefined) return null;
  const whole = first.start % 8 === 0 && first.end % 8 === 0;
  return fileBit(fieldStart(first.start, chain.lowBitFirst && !whole));
}

/** The first byte of the level whose step ends after input bit `bit`, found
 *  by halving: a stream's codes are in the order of the bytes they wrote.
 *  Null where a byte has no step. */
function firstEndingAfter(level: SpaceLevel, bit: number): MapStep | null {
  let lo = 0;
  let hi = level.lengthBytes - 1;
  let found: MapStep | null = null;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const step = level.mapOutAny(mid);
    if (step === null) return null;
    if (inEnd(step) > bit) {
      found = step;
      hi = Math.min(mid, step.out_start) - 1;
    } else lo = Math.max(mid, step.out_end - 1) + 1;
  }
  return found;
}

/** The last byte of the level whose step starts before input bit `bit`. */
function lastStartingBefore(level: SpaceLevel, bit: number): MapStep | null {
  let lo = 0;
  let hi = level.lengthBytes - 1;
  let found: MapStep | null = null;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const step = level.mapOutAny(mid);
    if (step === null) return null;
    if (inStart(step) < bit) {
      found = step;
      lo = Math.max(mid, step.out_end - 1) + 1;
    } else hi = Math.min(mid, step.out_start) - 1;
  }
  return found;
}

/** The bits of a level's own bytes that input bits `from` to `to` wrote.
 *  `outer` is true for the level whose run is in the file. */
function down(level: SpaceLevel, from: number, to: number, outer: boolean): Bits | null {
  if (to <= from || level.lengthBytes === 0) return null;
  // The core answers for a bit of the file directly, which also holds for a
  // stream joined from runs that are not in file order. A step that wrote
  // nothing (a header, a code table) is no answer: the next step that did is
  // looked for instead.
  const asked = outer ? level.mapIn(from) : null;
  const first = asked !== null && asked.out_end > asked.out_start ? asked : firstEndingAfter(level, from);
  if (first === null || inStart(first) >= to) return null;
  const askedLast = outer && to - from > 1 ? level.mapIn(to - 1) : to - from <= 1 ? first : null;
  const last = askedLast !== null && askedLast.out_end > askedLast.out_start ? askedLast : lastStartingBefore(level, to);
  if (last === null) return null;
  const start = positional(level, first) ? first.out_start * 8 + Math.max(0, from - inStart(first)) : first.out_start * 8;
  const end = positional(level, last) ? last.out_start * 8 + Math.min(to, inEnd(last)) - inStart(last) : last.out_end * 8;
  return end > start ? { start, end } : null;
}

/**
 * The bytes of the shown space that these bits of the file made. Empty when
 * the bits are outside the stream's run, wrote nothing (a header, a code
 * table), or the map does not reach.
 */
export function toDecoded({ levels, lowBitFirst }: SpaceChain, ranges: readonly FileRange[]): DecodedRange[] {
  // Turning a byte's bits round is its own reverse, so the same function that
  // gives the hex view a code's bits gives the codec the hex view's.
  let bits: Bits[] = merged(ranges.flatMap((r) => fieldBits(r.startBit, r.endBit - r.startBit, lowBitFirst)).map((r) => ({ start: r.startBit, end: r.endBit })));
  for (let i = 0; i < levels.length; i++) {
    const level = levels[i];
    if (level === undefined) return [];
    const next: Bits[] = [];
    for (const r of bits) {
      const got = down(level, r.start, r.end, i === 0);
      if (got !== null) next.push(got);
    }
    bits = merged(next);
  }
  return merged(bits.map((r) => ({ start: Math.floor(r.start / 8), end: Math.ceil(r.end / 8) }))).map((r) => ({
    start: decodedByte(r.start),
    end: decodedByte(r.end),
  }));
}

/** What `streamsAlong` asks of a document. */
export type PathSpaces = {
  /** The space the field at `path` counts its offset in, or null when the
   *  field cannot be read yet. */
  spaceOf(path: readonly number[]): number | null;
};

/**
 * The streams between the file and the field at `path`, outermost first: the
 * paths of the fields that each open a new space on the way down. Null while
 * a field on the way cannot be read.
 */
export function streamsAlong(doc: PathSpaces, path: readonly number[]): number[][] | null {
  const out: number[][] = [];
  let space = doc.spaceOf([]);
  if (space === null) return null;
  for (let k = 1; k <= path.length; k++) {
    const next = doc.spaceOf(path.slice(0, k));
    if (next === null) return null;
    if (next !== space) out.push(path.slice(0, k - 1));
    space = next;
  }
  return out;
}

/** What `countsLowBitFirst` asks of a document. */
export type RunFields = {
  /** The last field inside the field at `path`, null when it has none, or
   *  `"wait"` while it cannot be read. */
  lastField(path: readonly number[]): { readonly trace_kind?: string; readonly lsb_first: boolean } | null | "wait";
};

/**
 * Whether the codes of these streams, outermost first, are read from the low
 * bit of each byte. The core says so on the `blocks` field that a stream with
 * a trace has last. A stream joined from runs of whole bytes has none, and
 * the one inside it decides. Null while that field is still being read, which
 * is not the same as no: a deflate code's bits would be marked the wrong way
 * round.
 */
export function countsLowBitFirst(doc: RunFields, streams: readonly (readonly number[])[]): boolean | null {
  for (const at of streams) {
    const blocks = doc.lastField(at);
    if (blocks === "wait") return null;
    if (blocks?.trace_kind !== undefined) return blocks.lsb_first;
  }
  return false;
}

export function sameFileRanges(a: readonly FileRange[], b: readonly FileRange[]): boolean {
  return a.length === b.length && a.every((r, i) => r.startBit === b[i]?.startBit && r.endBit === b[i]?.endBit);
}

export function sameDecodedRanges(a: readonly DecodedRange[], b: readonly DecodedRange[]): boolean {
  return a.length === b.length && a.every((r, i) => r.start === b[i]?.start && r.end === b[i]?.end);
}
