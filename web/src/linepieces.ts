// The fields of a record read on one line, drawn as segments of one cell or
// chip: a pickle `SHORT_BINUNICODE` is the opcode, `length 5` and `numpy`,
// each its own click target over its own bytes.
//
// The core says which fields a line is made of (`LinePiece`); this file works
// out what each segment says and how wide the whole is, without a document,
// so the row heights planned before a draw match what the draw puts there.
// `segments.ts` writes the plan into elements.
//
// `.ts` on the imports for the reason `chipplan.ts` gives.
import type { LinePiece } from "./doc.ts";
import { fieldClass } from "./fieldstyle.ts";
import { VALUES } from "./strings.ts";

export type { LinePiece };

const NONE: readonly LinePiece[] = [];

/** The pieces to draw apart: all of them when there are two or more, and
 *  none otherwise. A record with one field to select is drawn as one cell, as
 *  it always was. */
export function drawnPieces(x: { readonly pieces?: readonly LinePiece[] | undefined }): readonly LinePiece[] {
  const p = x.pieces;
  return p !== undefined && p.length >= 2 ? p : NONE;
}

/** What the segments say together, each after the separator the line puts
 *  before it. Segments draw their separator in front of their text
 *  (`.hv-seg::before` in style.css), so this string is also what their width
 *  is measured from. */
export function piecesText(pieces: readonly LinePiece[]): string {
  return pieces.map((p, i) => (i === 0 ? p.text : p.sep + p.text)).join("");
}

/** One segment, as drawn. */
export type Segment = {
  readonly text: string;
  /** Drawn before the text, and part of the segment: "" for the first. */
  readonly sep: string;
  readonly cls: string;
  readonly title: string;
  /** The field's path joined with commas, or null for a field whose bits are
   *  not among the record's: it is drawn and selects nothing of its own. */
  readonly path: string | null;
  /** The field's bits, absolute, which is what a press puts the cursor on and
   *  what hovering lights. */
  readonly from: number;
  readonly to: number;
};

/** The segments for a record's pieces. `record` names the record in the
 *  tooltip the way the cell's own tooltip does: `ops[51]`. */
export function planSegments(pieces: readonly LinePiece[], record: string): Segment[] {
  return pieces.map((p, i) => ({
    text: p.text,
    sep: i === 0 ? "" : p.sep,
    // A named value, the opcode of an instruction, is what the line is about:
    // semi-bold, in the colour of its kind like every other segment.
    cls: `hv-seg ${fieldClass(p.kind)}${p.kind === "enum" ? " hv-seg-name" : ""}`,
    title: VALUES.segment(record, p.name, p.type, p.value),
    path: p.here ? p.path.join(",") : null,
    from: p.offset_bits,
    to: p.offset_bits + p.size_bits,
  }));
}

/** The segment the cursor is in, by index, or -1. */
export function segmentAt(segs: readonly Segment[], bit: number): number {
  return segs.findIndex((s) => s.path !== null && bit >= s.from && bit < s.to);
}
