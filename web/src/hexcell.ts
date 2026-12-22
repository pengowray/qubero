// What one cell of the grid shows: the characters in it and every mark on it.
//
// A redraw touches six hundred cells and usually changes two of them, so what
// a cell wants is gathered here as strings and the caller writes them back
// only where they differ. A class written back unchanged still costs the
// browser the styling of that cell.
//
// `.ts` rather than the `.js` the rest of `src` writes: the tests run this
// file under `node --test`, which strips the types but does not rewrite a
// `.js` specifier back to the file it came from.
import { fieldClass } from "./fieldstyle.ts";

/**
 * Write a cell's characters, unless they are already the ones it shows.
 *
 * Scrolling changes every one of them and a cursor key changes none, and the
 * browser charges for a write either way, which is what the comparison is for.
 *
 * The write goes through the text node rather than through `textContent`.
 * Assigning `textContent` throws the old text node away and builds a new one,
 * so a scroll that rewrites every cell of every row was adding hundreds of
 * nodes a draw and mutating none. Setting `nodeValue` on the node already
 * there changes the characters in place.
 *
 * Only where the cell holds exactly one text node, which is what a cell is.
 * Anything else, an empty cell or one somebody put an element inside, falls
 * back to `textContent`, whose job is to make the cell hold one text node
 * again. The read is the same story: `textContent` on an element walks its
 * descendants to build a string, and `nodeValue` is the string.
 */
export function setText(el: HTMLElement, text: string): void {
  const first = el.firstChild;
  if (first !== null && first === el.lastChild && first.nodeType === 3) {
    if (first.nodeValue !== text) first.nodeValue = text;
    return;
  }
  if (el.textContent !== text) el.textContent = text;
}

/** The part of one byte a run covers, as bit positions 0 to 8 counting from the
 *  top of the byte. */
export type Run = { from: number; to: number };

/** A run of bits, `[startBit, endBit)`. */
export type Bits = { readonly startBit: number; readonly endBit: number };

/**
 * The bits a field covers, as runs numbered from the top of each byte, which
 * is how the hex view numbers them.
 *
 * Most fields are one run already. A field whose offset counts each byte's
 * bits from the bottom (a node with `lsb_first`) is turned round byte by byte.
 * It fills its first byte from the lowest bit still free upwards, and carries
 * on from the lowest bit of the next byte. Drawn high bit first, as the hex
 * view draws a byte, it covers the high bits of the byte it starts in and the
 * low bits of the byte it ends in, with any whole bytes between them as one
 * run.
 */
export function fieldBits(offsetBits: number, sizeBits: number, lsbFirst: boolean): Bits[] {
  const end = offsetBits + sizeBits;
  if (!lsbFirst || sizeBits === 0 || (offsetBits % 8 === 0 && sizeBits % 8 === 0)) return [{ startBit: offsetBits, endBit: end }];
  const out: { startBit: number; endBit: number }[] = [];
  for (let at = offsetBits; at < end; ) {
    const byte = Math.floor(at / 8);
    const low = at % 8;
    const high = Math.min(8, low + (end - at));
    const run = { startBit: byte * 8 + (8 - high), endBit: byte * 8 + (8 - low) };
    const last = out[out.length - 1];
    if (last !== undefined && last.endBit === run.startBit) last.endBit = run.endBit;
    else out.push(run);
    at = byte * 8 + high;
  }
  return out;
}

/** The same bit counted from the other end of its byte. Not `bit ^ 7`, which
 *  JavaScript works out in 32 bits: a bit past 256 MB would come out wrong. */
export function mirrorBit(bit: number): number {
  return bit + 7 - 2 * (bit % 8);
}

/** Where a cursor put on a field lands: its first bit in the order the field
 *  is read, which for one counted from the bottom of each byte is the lowest
 *  of its bits in the byte it starts in. */
export function fieldStart(offsetBits: number, lsbFirst: boolean): number {
  return lsbFirst ? mirrorBit(offsetBits) : offsetBits;
}

/** Whether a field holds the bit at the cursor, which counts from the top of
 *  each byte. The field's own numbers may count from the bottom, and
 *  `lsbFirst` is asked only where that makes a difference: at most a few
 *  fields on a screen are in the cursor's byte and not all of it. */
export function holdsBit(startBit: number, endBit: number, cursorBit: number, lsbFirst: () => boolean): boolean {
  const within = (bit: number): boolean => bit >= startBit && bit < endBit;
  const top = within(cursorBit);
  const bottom = within(mirrorBit(cursorBit));
  return top === bottom ? top : lsbFirst() ? bottom : top;
}

/** Whether the runs together cover every bit from `from` to `to`. */
export function covers(runs: readonly Run[], from: number, to: number): boolean {
  let at = from;
  for (const r of runs) {
    if (r.from > at) return false;
    at = Math.max(at, r.to);
  }
  return at >= to;
}

/**
 * Which bits of byte `off` the highlight covers, as [from, to) runs within
 * 0..8, in order and not touching. Empty where the byte is not covered.
 *
 * A run of no bits is kept rather than dropped: a field of no length still
 * has a place, and marking the byte it sits in front of would say it covers
 * that byte, which it does not.
 */
export function highlightBits(highlight: readonly Bits[], off: number): Run[] {
  const out: Run[] = [];
  for (const h of highlight) {
    const from = Math.max(h.startBit, off * 8) - off * 8;
    const to = Math.min(h.endBit, off * 8 + 8) - off * 8;
    if (to < from || from > 8 || to < 0) continue;
    // An empty run belongs to the byte it starts in, and to that byte only,
    // so the one past the end of a previous byte is not counted twice.
    if (to === from && (from === 8 || h.endBit !== h.startBit)) continue;
    out.push({ from, to });
  }
  if (out.length < 2) return out;
  out.sort((a, b) => a.from - b.from || a.to - b.to);
  const merged: Run[] = [];
  for (const r of out) {
    const last = merged[merged.length - 1];
    // Two empty runs at the same place are one mark, not two.
    if (last !== undefined && r.from <= last.to) last.to = Math.max(last.to, r.to);
    else merged.push(r);
  }
  return merged;
}

/**
 * The part of byte `off` the selection covers, as one [from, to) run within
 * 0..8, or null.
 *
 * Asked per byte on screen, so a selection of a whole four gigabyte file
 * costs what a selection of one row costs.
 */
export function selectionBits(sel: Bits, off: number): Run | null {
  const from = Math.max(sel.startBit, off * 8) - off * 8;
  const to = Math.min(sel.endBit, off * 8 + 8) - off * 8;
  return to > from && from < 8 && to > 0 ? { from, to } : null;
}

/** Mark part of a byte in hex mode: a bar under the bits the field covers,
 *  one length of bar per run, or a tick where a run has no bits. The gradient
 *  the caller paints the cell with, or "" for no mark. */
export function markBits(runs: readonly Run[]): string {
  // The cell is 3ch wide: half a character of padding, two digits, half again.
  const pad = 100 / 6;
  const step = (100 - 2 * pad) / 8;
  const stops: string[] = [];
  let at = 0;
  for (const r of runs) {
    // A run of no bits still shows, as a mark a fraction of a bit wide, so
    // that a field of no length is visible where it sits.
    const from = pad + r.from * step;
    const to = pad + Math.max(r.to, r.from + 0.15) * step;
    stops.push(`transparent ${at}%`, `transparent ${from}%`, `var(--accent) ${from}%`, `var(--accent) ${to}%`);
    at = to;
  }
  if (stops.length === 0) return "";
  stops.push(`transparent ${at}%`, "transparent 100%");
  return `linear-gradient(to right, ${stops.join(", ")})`;
}

/** The span covering a byte, as much of it as a cell shows. Null where no
 *  field covers the byte, and for a gap, which is not tinted. */
/** The field a cell is in: what kind of field, whether it starts here, and
 *  whether it is in a shaded list element (see `banded` in `chipplan.ts`).
 *  `band` is optional so that a caller with no elements need not say. */
export type CellSpan = { readonly kind: string; readonly startsHere: boolean; readonly band?: boolean };

export type CellInput = {
  /** The byte this cell stands for, and the length of the file. */
  readonly off: number;
  readonly len: number;
  readonly binary: boolean;
  /** False while the bytes are still on their way. */
  readonly complete: boolean;
  /** True for a byte that cannot be made: a part of a joined stream that
   *  will not unpack, which the read gave a zero for. Absent is false. */
  readonly unreadable?: boolean;
  /** The byte itself, when it has arrived. */
  readonly byte: number;
  readonly span: CellSpan | null;
  /** The bits of this byte the active field covers. */
  readonly hl: readonly Run[];
  /** The bits of it the user's selection covers. */
  readonly sel: Run | null;
  /** The stretch another tab is looking at, or null. */
  readonly link: Bits | null;
  readonly cursor: number;
  /** The characters the text column writes, the reader's choice of set. */
  readonly glyphs: GlyphSet;
  readonly pane: "hex" | "ascii";
  readonly nibble: 0 | 1;
  readonly insertMode: boolean;
};

export type CellDraw = {
  /** The classes the bytes cell wants. */
  readonly hex: string;
  /** The classes the text cell wants. */
  readonly ascii: string;
  /** What the bytes cell says, or null where the bits inside it say it: in
   *  binary the eight bits are written one at a time. */
  readonly hexText: string | null;
  readonly asciiText: string;
  /** The gradient marking part of a byte, or "" for no mark. */
  readonly bits: string;
};

/**
 * The characters the text column writes, one per byte value, with "" for a
 * byte the set has no character for. 256 entries.
 *
 * A table rather than a rule: which characters a column shows is the reader's
 * choice now, and the choices live in the core, where the code pages already
 * are. The core hands over one table per choice and this is what a cell looks
 * a byte up in. @see glyphColumn in doc.ts
 */
export type GlyphSet = readonly string[];

/** What a bytes cell writes for a byte that cannot be read, in hex and in
 *  binary. Hex digits are never `?`, so it cannot be taken for a value. */
export const UNREADABLE_HEX = "??";
export const UNREADABLE_BITS = "????????";

/**
 * `bytes`, read from byte `at`, as hex digits joined by spaces, with each byte
 * inside `unreadable` written as `??` rather than as the zero the read gave
 * for it. For the views that write a run of bytes as text: the listing's byte
 * strips and the report's byte dump.
 */
export function hexMarked(bytes: Uint8Array, at: number, unreadable: { readonly at: number; readonly len: number } | null | undefined): string {
  const out: string[] = [];
  bytes.forEach((b, i) => {
    const lost = unreadable != null && at + i >= unreadable.at && at + i < unreadable.at + unreadable.len;
    out.push(lost ? UNREADABLE_HEX : HEX[b] ?? "");
  });
  return out.join(" ");
}

/** What a cell writes for a byte its set has no character for. A full stop
 *  raised off the baseline, so a row of them does not read as sentences. */
export const STAND_IN = "·";

/** The set every file starts in: the printable ASCII ninety-five and nothing
 *  else, which is the column every hex dump has had since the first one.
 *
 *  Built here rather than fetched, because this file is the one the tests run
 *  under `node --test` and it cannot reach the wasm. It is also what the view
 *  draws with until a chosen set has arrived. */
export const ASCII_GLYPHS: GlyphSet = Array.from({ length: 256 }, (_, b) =>
  b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : "",
);

/** What the column shows for a byte: its character, or the stand-in. */
export function glyphOf(glyphs: GlyphSet, b: number): string {
  const g = glyphs[b] ?? "";
  return g === "" ? STAND_IN : g;
}

/** Every byte as two hex digits, so a cell's text is a lookup rather than a
 *  `toString` and a pad. Also the column numbers over the grid, which are the
 *  same two digits. */
export const HEX = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, "0"));

/** What a cell shows and every mark on it, from the byte it stands for and
 *  what the view is doing. Nothing here touches the document. */
export function cellDraw(c: CellInput): CellDraw {
  const { off, len, binary, complete } = c;
  let hc = "";
  let ac = "";
  let bits = "";
  let text = binary ? "        " : "  ";
  let asciiText: string;
  if (off < len && c.unreadable === true) {
    // `??`, the way hex editors show a byte they could not read: never the
    // zero the read put there, which would say the byte is a zero. Not the
    // `··` of a byte on its way, since this one is not coming.
    asciiText = " ";
    hc += " hv-unreadable";
    if (!binary) text = UNREADABLE_HEX;
  } else if (off < len) {
    const b = c.byte;
    // A byte the set has no character for is marked as well as stood in for:
    // the stand-in is a character the set could itself contain, and a reader
    // has to be able to tell a full stop from the absence of one.
    const glyph = c.glyphs[b] ?? "";
    asciiText = complete ? (glyph === "" ? STAND_IN : glyph) : " ";
    if (complete && glyph === "") ac += " hv-np";
    // A zero byte, marked on the cell in both hex and binary so the style
    // sheet can let runs of them recede. Only where the byte is known: a cell
    // still being read draws `··` and is quiet already, for a different
    // reason.
    if (complete && b === 0) hc += " hv-zero";
    if (!binary) {
      text = complete ? HEX[b] ?? "" : "··";
      if (!complete) hc += " hv-pending";
    }
  } else {
    asciiText = " ";
    if (off === len) hc += " hv-end";
  }
  const hexText = !binary || off >= len ? text : null;

  if (c.span !== null) {
    hc += ` hv-tint ${fieldClass(c.span.kind)}`;
    if (c.span.startsHere) hc += " hv-field-start";
    if (c.span.band === true) {
      hc += " hv-band";
      ac += " hv-band";
    }
  }
  if (c.hl.length > 0) {
    // The text column cannot show part of a byte, so a partly covered
    // byte is marked more faintly there than a fully covered one, and a
    // run of no bits is not marked there at all: one character standing
    // for a whole byte cannot say "between two of these".
    const whole = covers(c.hl, 0, 8);
    const any = c.hl.some((r) => r.to > r.from);
    if (any) ac += whole ? " hv-hl" : " hv-hl-weak";
    if (!binary && off < len) {
      if (whole) hc += " hv-hl";
      else {
        bits = markBits(c.hl);
        if (bits !== "") hc += " hv-hlbits";
      }
    }
  }
  const sb = c.sel;
  if (sb !== null) {
    // A byte only partly selected is marked weakly in both columns: two
    // hex digits and one text character each stand for the whole byte,
    // and a full mark would say the whole byte is in.
    const whole = sb.from <= 0 && sb.to >= 8;
    if (!binary && off < len) hc += whole && c.pane === "hex" ? " hv-sel" : " hv-sel-weak";
    ac += whole && c.pane === "ascii" ? " hv-sel" : " hv-sel-weak";
  }
  const link = c.link;
  // The linked stretch is marked by the byte, not by the bit: it stands
  // for a place in another document, and half a byte of one is not a
  // finer answer, only a smaller one.
  if (link !== null && off * 8 < link.endBit && (off + 1) * 8 > link.startBit) {
    hc += " hv-linked";
    ac += " hv-linked";
    // The ends of the run get the ends of the outline, so a mark that
    // runs off a row still reads as one stretch rather than as a box per
    // byte.
    if (off * 8 <= link.startBit) {
      hc += " hv-linked-first";
      ac += " hv-linked-first";
    }
    if ((off + 1) * 8 >= link.endBit) {
      hc += " hv-linked-last";
      ac += " hv-linked-last";
    }
  }
  if (off === c.cursor) {
    // In binary the bits carry the cursor, except past the end of the
    // file where there are no bits to carry it.
    if (!binary || off >= len) {
      hc += c.pane === "hex" ? " hv-cur hv-focus" : " hv-cur hv-dim";
      if (!binary && c.pane === "hex" && c.nibble === 1) hc += " hv-nib1";
      if (c.insertMode) hc += " hv-ins";
    }
    ac += c.pane === "ascii" ? " hv-cur hv-focus" : " hv-cur hv-dim";
    if (c.insertMode) ac += " hv-ins";
  }
  return { hex: hc, ascii: ac, hexText, asciiText, bits };
}
