// A record read on one line, drawn a field at a time: which records get
// segments, what each segment says and selects, how wide the whole is, and
// the layout a run of them takes.

import { test } from "node:test";
import assert from "node:assert/strict";

import { CHAR } from "./runcells.ts";
import { drawnPieces, piecesText, planSegments, segmentAt, type LinePiece } from "../src/linepieces.ts";
import { cellLabel, chooseLayout, textWidth, type Cell, type RunCells } from "../src/valuelayout.ts";
import { planRowValues, uniformWidth } from "../src/valuetable.ts";
import { chipLabel, chipText, piecedLine, type Chip } from "../src/chipplan.ts";
import type { Span } from "../src/doc.ts";

/** `SHORT_BINUNICODE numpy` at byte `at`, as the core sends it. */
function pickleOp(index: number, at: number): Cell {
  const bit = at * 8;
  const piece = (path: number[], off: number, size: number, kind: string, name: string, type: string, text: string, value: string): LinePiece => ({
    path,
    offset_bits: bit + off,
    size_bits: size,
    kind,
    name,
    type,
    text,
    sep: " ",
    value,
    here: true,
  });
  return {
    index,
    offset_bits: bit,
    size_bits: 7 * 8,
    text: "SHORT_BINUNICODE numpy",
    label: "SHORT_BINUNICODE numpy",
    kind: "composite",
    contiguous: true,
    repeat: false,
    problems_within: [0, 0],
    pieces: [
      piece([index, 0], 0, 8, "enum", "code", "Opcode", "SHORT_BINUNICODE", "SHORT_BINUNICODE"),
      piece([index, 1, 0], 8, 8, "uint", "length", "u8", "length 5", "5"),
      piece([index, 1, 1], 16, 40, "str", "text", "utf-8", "numpy", "numpy"),
    ],
  };
}

/** MEMOIZE, one byte, no pieces. */
function memoize(index: number, at: number): Cell {
  return {
    index,
    offset_bits: at * 8,
    size_bits: 8,
    text: "MEMOIZE",
    label: "MEMOIZE",
    kind: "composite",
    contiguous: true,
    repeat: false,
    problems_within: [0, 0],
  };
}

function opsRun(cells: Cell[], pieced: boolean): RunCells {
  return { path: [], name: "ops", type: "Op", symbol: false, unit: "opcode", widest: "", pieced, cells };
}

test("pieces: two or more are drawn apart, one or none are not", () => {
  const op = pickleOp(51, 0xe5);
  assert.equal(drawnPieces(op).length, 3);
  assert.deepEqual(drawnPieces(memoize(52, 0xec)), []);
  const one = { ...op, pieces: op.pieces?.slice(0, 1) };
  assert.deepEqual(drawnPieces(one), []);
});

test("pieces: the cell is measured from the segments, with a space between", () => {
  const op = pickleOp(51, 0xe5);
  assert.equal(piecesText(drawnPieces(op)), "SHORT_BINUNICODE length 5 numpy");
  assert.equal(cellLabel(op), "SHORT_BINUNICODE length 5 numpy");
  assert.equal(textWidth(op, CHAR), "SHORT_BINUNICODE length 5 numpy".length * 7);
  assert.equal(cellLabel(memoize(52, 0xec)), "MEMOIZE");
});

test("pieces: a line the format declares keeps its dots between the segments", () => {
  const op = pickleOp(1, 0);
  const pieces = (op.pieces ?? []).map((p, i) => (i === 0 ? p : { ...p, sep: " · " }));
  assert.equal(piecesText(pieces), "SHORT_BINUNICODE · length 5 · numpy");
  assert.deepEqual(
    planSegments(pieces, "ops[1]").map((s) => s.sep),
    ["", " · ", " · "],
  );
});

test("segments: each selects its own field, says which in its tooltip, and the opcode is semi-bold", () => {
  const segs = planSegments(drawnPieces(pickleOp(51, 0xe5)), "ops[51]");
  assert.deepEqual(
    segs.map((s) => [s.text, s.path, s.from, s.to]),
    [
      ["SHORT_BINUNICODE", "51,0", 0xe5 * 8, 0xe6 * 8],
      ["length 5", "51,1,0", 0xe6 * 8, 0xe7 * 8],
      ["numpy", "51,1,1", 0xe7 * 8, 0xec * 8],
    ],
  );
  assert.equal(segs[1]?.title, "ops[51] length · u8 · 5");
  assert.match(segs[0]?.cls ?? "", /hv-seg-name/);
  assert.match(segs[0]?.cls ?? "", /field-category/);
  assert.match(segs[1]?.cls ?? "", /field-number/);
  assert.match(segs[2]?.cls ?? "", /field-text/);
  assert.equal(segmentAt(segs, 0xe7 * 8 + 3), 2);
  assert.equal(segmentAt(segs, 0xec * 8), -1);
});

test("segments: a field placed elsewhere is drawn and selects nothing", () => {
  const op = pickleOp(1, 0);
  const pieces = (op.pieces ?? []).map((p, i) => (i === 2 ? { ...p, here: false } : p));
  const segs = planSegments(pieces, "ops[1]");
  assert.equal(segs[2]?.path, null);
  assert.equal(segmentAt(segs, 20), -1);
});

test("layout: a run that has drawn segments flows rather than taking equal cells", () => {
  const cells = [pickleOp(0, 0), memoize(1, 7), memoize(2, 8)];
  const o = { bpr: 16, noteWidth: 400, hexPitch: 22, measure: CHAR };
  assert.equal(chooseLayout(opsRun(cells, false), o), "uniform");
  assert.equal(chooseLayout(opsRun(cells, true), o), "flow");
  // A window of one-field records keeps the layout the run already has.
  assert.equal(chooseLayout(opsRun([memoize(1, 7), memoize(2, 8)], true), o), "flow");
});

test("layout: flow puts several short instructions on one line, each as wide as it reads", () => {
  const runs = [opsRun([memoize(0, 0), pickleOp(1, 1), memoize(2, 8)], true)];
  const plan = planRowValues({
    runs,
    rowStart: 0,
    bpr: 16,
    layout: "flow",
    measure: CHAR,
    cellWidth: uniformWidth(runs, CHAR),
    noteWidth: 400,
    maxLines: Infinity,
    valLine: 18,
  });
  assert.equal(plan.lines, 1);
  assert.deepEqual(
    plan.cells.map((c) => [c.text, c.segments.length]),
    [
      ["MEMOIZE", 0],
      ["SHORT_BINUNICODE length 5 numpy", 3],
      ["MEMOIZE", 0],
    ],
  );
  assert.equal(plan.cells[1]?.width, Math.ceil("SHORT_BINUNICODE length 5 numpy".length * 7 + 5));
  assert.equal(plan.cells[1]?.segments[0]?.title, "ops[1] code · Opcode · SHORT_BINUNICODE");
});

test("layout: a ditto has no segments", () => {
  const op = { ...pickleOp(1, 1), repeat: true };
  const runs = [opsRun([op], true)];
  const plan = planRowValues({ runs, rowStart: 0, bpr: 16, layout: "flow", measure: CHAR, cellWidth: 10, noteWidth: 400, maxLines: Infinity, valLine: 18 });
  assert.equal(plan.cells[0]?.segments.length, 0);
});

/** A wasm instruction chip: `local.get 0` over two bytes. */
function insnSpan(name: string): Span {
  const piece = (path: number[], off: number, kind: string, text: string): LinePiece => ({
    path,
    offset_bits: off,
    size_bits: 8,
    kind,
    name: "x",
    type: "u8",
    text,
    sep: " ",
    value: text,
    here: true,
  });
  return {
    path: [3, 0, 5],
    name,
    trail: ["code", "body"],
    type: "Insn",
    offset_bits: 0,
    size_bits: 16,
    lsb_first: false,
    value: "",
    kind: "composite",
    gap: false,
    count: 0,
    unit: null,
    line: "local.get 0",
    sample: [],
    parts: [],
    bits: null,
    opens: false,
    inline: true,
    problems_within: [0, 0],
    pieces: [piece([3, 0, 5, 0], 0, "enum", "local.get"), piece([3, 0, 5, 1], 8, "uint", "0")],
  };
}

function chip(span: Span, carried = false): Chip {
  return { span, run: [], carried };
}

test("chips: a row of a list is its segments alone, a named one keeps its name", () => {
  assert.deepEqual(chipText(chip(insnSpan("[5]"))), { name: "", detail: "local.get 0" });
  assert.equal(chipLabel(chip(insnSpan("[5]"))), "local.get 0");
  assert.deepEqual(chipText(chip(insnSpan("entry"))), { name: "entry", detail: "local.get 0" });
  // A chip carried in from above says where it began, as one piece of text.
  assert.equal(piecedLine(chip(insnSpan("[5]"), true)), null);
  assert.deepEqual(chipText(chip(insnSpan("[5]"), true)), { name: "local.get 0", detail: "" });
});
