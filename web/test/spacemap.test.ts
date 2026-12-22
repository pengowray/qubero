// The map between stored bits of the file and bytes of an unpacked stream
// (`spacemap.ts`), against step tables written out by hand.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { MapStep } from "../src/doc.ts";
import { countsLowBitFirst, decodedByte, fileBit, storedStart, streamsAlong, toDecoded as down, toStored as up, RUN_LIMIT, STEP_LIMIT, type DecodedRange, type FileRange, type SpaceLevel } from "../src/spacemap.ts";

type Row = { in: [number, number]; out: [number, number]; kind: MapStep["kind"]; at?: number; inFile?: boolean };

/** A space whose steps are these rows, in output order. `mapIn` answers for
 *  bits of the file, as the core does, and only when the run is in the file. */
function level(rows: readonly Row[], length?: number): SpaceLevel & { asked: number } {
  const steps: MapStep[] = rows.map((r) => ({
    in_start: r.in[0], in_end: r.in[1], out_start: r.out[0], out_end: r.out[1], kind: r.kind, run_offset_bits: r.at ?? 0, in_file: r.inFile ?? true,
  }));
  const self = {
    asked: 0,
    lengthBytes: length ?? Math.max(...steps.map((s) => s.out_end)),
    mapOutAny(byte: number): MapStep | null {
      self.asked++;
      return steps.find((s) => byte >= s.out_start && byte < s.out_end) ?? null;
    },
    mapIn(bit: number): MapStep | null {
      return steps.find((s) => s.in_file !== false && bit >= s.run_offset_bits + s.in_start && bit < s.run_offset_bits + s.in_end) ?? null;
    },
  };
  return self;
}

const toStored = (levels: readonly SpaceLevel[], ranges: readonly DecodedRange[], lowBitFirst = false): FileRange[] => up({ levels, lowBitFirst }, ranges);
const toDecoded = (levels: readonly SpaceLevel[], ranges: readonly FileRange[], lowBitFirst = false): DecodedRange[] => down({ levels, lowBitFirst }, ranges);

const dec = (start: number, end: number): DecodedRange => ({ start: decodedByte(start), end: decodedByte(end) });
const file = (startBit: number, endBit: number): FileRange => ({ startBit: fileBit(startBit), endBit: fileBit(endBit) });
const plain = (list: readonly FileRange[]): number[][] => list.map((r) => [r.startBit, r.endBit]);
const bytes = (list: readonly DecodedRange[]): number[][] => list.map((r) => [r.start, r.end]);

/** A deflate run at bit 320 of the file: a header, three literals, and a
 *  match that copies four bytes. */
const DEFLATE: Row[] = [
  { in: [0, 3], out: [0, 0], kind: "header", at: 320 },
  { in: [3, 11], out: [0, 1], kind: "literal", at: 320 },
  { in: [11, 18], out: [1, 2], kind: "literal", at: 320 },
  { in: [18, 27], out: [2, 3], kind: "literal", at: 320 },
  { in: [27, 40], out: [3, 7], kind: "match", at: 320 },
  { in: [40, 47], out: [7, 7], kind: "end-of-block", at: 320 },
];

test("a literal maps to its own code, and its code to it", () => {
  const chain = [level(DEFLATE, 7)];
  assert.deepEqual(plain(toStored(chain, [dec(1, 2)])), [[331, 338]]);
  assert.deepEqual(bytes(toDecoded(chain, [file(333, 334)])), [[1, 2]]);
});

test("one code gives several bytes, and any of them leads back to the whole code", () => {
  const chain = [level(DEFLATE, 7)];
  assert.deepEqual(bytes(toDecoded(chain, [file(350, 351)])), [[3, 7]]);
  assert.deepEqual(plain(toStored(chain, [dec(5, 6)])), [[347, 360]]);
});

test("several bytes come from several codes, as one stretch when the codes touch", () => {
  const chain = [level(DEFLATE, 7)];
  assert.deepEqual(plain(toStored(chain, [dec(0, 3)])), [[323, 347]]);
  assert.deepEqual(bytes(toDecoded(chain, [file(325, 345)])), [[0, 3]]);
});

test("bits that wrote nothing map to nothing", () => {
  const chain = [level(DEFLATE, 7)];
  assert.deepEqual(toDecoded(chain, [file(320, 321)]), []);
  assert.deepEqual(toDecoded(chain, [file(361, 362)]), []);
  assert.deepEqual(toDecoded(chain, [file(0, 8)]), []);
  assert.deepEqual(toDecoded(chain, [file(9000, 9008)]), []);
});

test("a selection that starts in the header takes the bytes from the first code on", () => {
  const chain = [level(DEFLATE, 7)];
  assert.deepEqual(bytes(toDecoded(chain, [file(320, 340)])), [[0, 3]]);
});

test("a stored run maps bit for bit", () => {
  const chain = [level([{ in: [0, 80], out: [0, 10], kind: "stored", at: 1000 }])];
  assert.deepEqual(plain(toStored(chain, [dec(2, 4)])), [[1016, 1032]]);
  assert.deepEqual(bytes(toDecoded(chain, [file(1016, 1032)])), [[2, 4]]);
  assert.deepEqual(bytes(toDecoded(chain, [file(1020, 1021)])), [[2, 3]]);
});

test("a stream joined from two runs gives two ranges of the file", () => {
  const chain = [
    level([
      { in: [0, 32], out: [0, 4], kind: "stored", at: 800 },
      { in: [0, 32], out: [4, 8], kind: "stored", at: 2400 },
    ]),
  ];
  assert.deepEqual(plain(toStored(chain, [dec(2, 6)])), [[816, 832], [2400, 2416]]);
  assert.deepEqual(bytes(toDecoded(chain, [file(2408, 2416)])), [[5, 6]]);
});

/** A PNG as the core lays it out: the IDAT data joined (stored, at bit 600),
 *  inflated (one literal a byte, 4 bits each, from bit 16 of the joined
 *  data), and unfiltered (rows of 4 bytes behind a filter byte). */
const PNG = (): SpaceLevel[] => {
  const joined = level([{ in: [0, 400], out: [0, 50], kind: "stored", at: 600 }]);
  const inflated = level(
    Array.from({ length: 10 }, (_, i) => ({ in: [16 + i * 4, 20 + i * 4] as [number, number], out: [i, i + 1] as [number, number], kind: "literal" as const, inFile: false })),
  );
  const rows = level([
    { in: [8, 40], out: [0, 4], kind: "filtered", inFile: false },
    { in: [48, 80], out: [4, 8], kind: "filtered", inFile: false },
  ]);
  return [joined, inflated, rows];
};

test("a pixel maps through three spaces to its codes in the file", () => {
  // Byte 5 of the pixels is byte 1 of row 1, which is byte 7 of the inflated
  // data (5 for row 0, a filter byte, then 1), written by the code at bits 44
  // to 48 of the joined data, which is at bit 600 of the file.
  assert.deepEqual(plain(toStored(PNG(), [dec(5, 6)])), [[644, 648]]);
  assert.deepEqual(bytes(toDecoded(PNG(), [file(644, 645)])), [[5, 6]]);
});

test("a pixel across a row end comes from two stretches, with the filter byte left out", () => {
  // Bytes 3 and 4: inflated bytes 4 and 6, with the filter byte 5 between.
  assert.deepEqual(plain(toStored(PNG(), [dec(3, 5)])), [[632, 636], [640, 644]]);
});

test("the code of a filter byte maps to no pixel", () => {
  assert.deepEqual(toDecoded(PNG(), [file(616, 620)]), []);
  assert.deepEqual(toDecoded(PNG(), [file(636, 640)]), []);
});

test("bits of an inner space are never handed on as bits of the file", () => {
  const [, inflated, rows] = PNG();
  assert.deepEqual(toStored([inflated!, rows!], [dec(5, 6)]), []);
});

test("a long range is read from its two ends, not step by step", () => {
  const n = STEP_LIMIT * 4;
  const big = level(Array.from({ length: n }, (_, i) => ({ in: [i * 5, i * 5 + 5] as [number, number], out: [i, i + 1] as [number, number], kind: "literal" as const })));
  assert.deepEqual(plain(toStored([big], [dec(0, n)])), [[0, n * 5]]);
  assert.ok(big.asked < STEP_LIMIT + 8, `asked ${big.asked} times`);
});

test("a long range over several runs leaves out what is between them", () => {
  // Three runs of codes, each behind a header of 96 bits that is no code.
  const each = STEP_LIMIT * 2;
  const rows: Row[] = [0, 1, 2].flatMap((r) => Array.from({ length: each }, (_, i) => ({ in: [i * 5, i * 5 + 5] as [number, number], out: [r * each + i, r * each + i + 1] as [number, number], kind: "literal" as const, at: 96 + r * (each * 5 + 96) })));
  const big = level(rows);
  const runs = [0, 1, 2].map((r) => [96 + r * (each * 5 + 96), 96 + r * (each * 5 + 96) + each * 5]);
  assert.deepEqual(plain(toStored([big], [dec(0, each * 3)])), runs);
  assert.ok(big.asked < STEP_LIMIT + 100, `asked ${big.asked} times`);
  // From the middle of one to the middle of another.
  assert.deepEqual(plain(toStored([big], [dec(10, each * 2 + 7)])), [[96 + 50, runs[0]![1]!], runs[1], [runs[2]![0]!, runs[2]![0]! + 35]]);
});

test("a range over very many runs is still answered at once", () => {
  const n = STEP_LIMIT + RUN_LIMIT * 3;
  const big = level(Array.from({ length: n }, (_, r) => ({ in: [0, 8] as [number, number], out: [r, r + 1] as [number, number], kind: "stored" as const, at: r * 20 })));
  const got = plain(toStored([big], [dec(0, n)]));
  assert.deepEqual([got[0], got.at(-1)![1]], [[0, 8], (n - 1) * 20 + 8]);
  assert.ok(big.asked < STEP_LIMIT + RUN_LIMIT * 20, `asked ${big.asked} times`);
});

test("a run its codec gives out unchanged maps byte for byte, and no other block does", () => {
  const rows: Row[] = [{ in: [0, 80], out: [0, 10], kind: "block", at: 1000 }];
  const copy = { ...level(rows), copies: true };
  assert.deepEqual(plain(toStored([copy], [dec(2, 4)])), [[1016, 1032]]);
  assert.deepEqual(bytes(toDecoded([copy], [file(1016, 1032)])), [[2, 4]]);
  // As many bytes out as in, but by a codec that may have changed or moved
  // every one: the whole block is all that is known.
  assert.deepEqual(plain(toStored([level(rows)], [dec(2, 4)])), [[1000, 1080]]);
  assert.deepEqual(bytes(toDecoded([level(rows)], [file(1016, 1032)])), [[0, 10]]);
  // Nor is a block that came out longer or shorter a copy.
  const longer = { ...level([{ in: [0, 80], out: [0, 12], kind: "block", at: 1000 }]), copies: true };
  assert.deepEqual(plain(toStored([longer], [dec(2, 4)])), [[1000, 1080]]);
});

test("finding the step of an inner bit asks a few times, not once a byte", () => {
  const n = 100_000;
  const inner = level([{ in: [0, n * 8], out: [0, n], kind: "stored", inFile: false }]);
  const outer = level([{ in: [0, n * 8], out: [0, n], kind: "stored", at: 64 }]);
  assert.deepEqual(bytes(toDecoded([outer, inner], [file(64 + 8 * 777, 64 + 8 * 778)])), [[777, 778]]);
  assert.ok(inner.asked < 40, `asked ${inner.asked} times`);
});

test("the streams on the way to a field are the fields where the space changes", () => {
  const spaces: Record<string, number> = { "": 0, "2": 0, "2.0": 1, "2.0.6": 1, "2.0.6.0": 2, "2.0.6.0.0": 2, "2.0.6.0.0.0": 3, "2.0.6.0.0.0.0": 3 };
  const doc = { spaceOf: (p: readonly number[]) => spaces[p.join(".")] ?? null };
  assert.deepEqual(streamsAlong(doc, [2, 0, 6, 0, 0, 0, 0]), [[2], [2, 0, 6], [2, 0, 6, 0, 0]]);
  assert.deepEqual(streamsAlong(doc, [2]), []);
  assert.equal(streamsAlong(doc, [2, 0, 6, 0, 0, 0, 0, 9]), null);
});

test("a code read from the low bit of each byte is given as the bits the hex view draws", () => {
  const chain = [level(DEFLATE, 7)];
  // Bits 11 to 17 of the run: the five high bits of byte 41 and the two low
  // bits of byte 42, which the hex view draws at 328 to 333 and 342 to 344.
  assert.deepEqual(plain(toStored(chain, [dec(1, 2)], true)), [[328, 333], [342, 344]]);
  assert.equal(storedStart({ levels: chain, lowBitFirst: true }, [dec(1, 2)]), 332);
  assert.equal(storedStart({ levels: chain, lowBitFirst: false }, [dec(1, 2)]), 331);
  for (const bit of [328, 332, 342, 343]) assert.deepEqual(bytes(toDecoded(chain, [file(bit, bit + 1)], true)), [[1, 2]], `bit ${bit}`);
  for (const bit of [333, 335]) assert.deepEqual(bytes(toDecoded(chain, [file(bit, bit + 1)], true)), [[0, 1]], `bit ${bit}`);
  assert.deepEqual(bytes(toDecoded(chain, [file(341, 342)], true)), [[2, 3]]);
  // Whole bytes are the same bits either way.
  assert.deepEqual(toDecoded(chain, [file(328, 336)], true), toDecoded(chain, [file(328, 336)]));
});

test("a run of whole bytes is not turned round", () => {
  const chain = [level([{ in: [0, 80], out: [0, 10], kind: "stored", at: 1000 * 8 }])];
  assert.deepEqual(plain(toStored(chain, [dec(2, 4)], true)), [[8016, 8032]]);
  assert.equal(storedStart({ levels: chain, lowBitFirst: true }, [dec(2, 4)]), 8016);
});

test("the outermost stream with codes says which bit is read first", () => {
  const fields: Record<string, { trace_kind?: string; lsb_first: boolean }> = { "2.0.6": { trace_kind: "deflate.blocks", lsb_first: true }, "2.0.6.0.0": { trace_kind: "png.scanlines", lsb_first: false }, "2": { lsb_first: false } };
  const doc = { lastField: (at: readonly number[]) => fields[at.join(".")] ?? null };
  assert.equal(countsLowBitFirst(doc, [[2], [2, 0, 6], [2, 0, 6, 0, 0]]), true);
  assert.equal(countsLowBitFirst(doc, [[2, 0, 6, 0, 0]]), false);
  assert.equal(countsLowBitFirst(doc, [[2]]), false);
  // Still being read is not the same as no.
  assert.equal(countsLowBitFirst({ lastField: () => "wait" }, [[2]]), null);
});
