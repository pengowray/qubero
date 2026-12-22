// The records of a long archive, read a block at a time around what is drawn.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { HexHeading } from "../src/computedfields.ts";
import type { TemplateNode } from "../src/doc.ts";
import { BLOCK, KEPT_BLOCKS, RecordHeads, type RecordSource } from "../src/recordheads.ts";

/** An archive of `n` records of `size` bytes from byte 100 on, and a count of
 *  what was asked of it. */
function archive(n: number, size: number): { doc: RecordSource; asked: number[]; missing: Set<number> } {
  const asked: number[] = [];
  const missing = new Set<number>();
  const node = (path: number[], over: Partial<TemplateNode>): TemplateNode => ({ path, name: `[${path.at(-1)}] f`, list: false, composite: true, space: 0, child_count: 2, ...over }) as TemplateNode;
  return {
    asked,
    missing,
    doc: {
      isZip: true,
      template: "zip",
      templateNode: () => ({ status: "ok", node: node([0], { list: true, type: "ZipRecord[]", child_count: n, offset_bits: 800, size_bits: n * size * 8 }) }),
      templateChildren: (path, from, to) => {
        asked.push(from);
        if (missing.has(from)) return { status: "pending", reachedBytes: 0 };
        return { status: "ok", node: Array.from({ length: to - from }, (_, k) => node([...path, from + k], { offset_bits: (100 + (from + k) * size) * 8, size_bits: size * 8, composite: from + k !== n - 1 })) };
      },
      locate: (bit) => ({ status: "ok", node: [0, Math.floor((bit / 8 - 100) / size), 1] }),
    },
  };
}

const head = (path: number[], level: 0 | 1, from: number, size: number): HexHeading => ({ key: `h:${path.join(".")}`, section: 0, level, path, name: "", offsetBits: from * 8, sizeBits: size * 8, color: "c" });
const listed = (n: number, size: number): HexHeading[] => [head([0], 0, 100, n * size), head([0, 0], 1, 100, size), head([0, 1], 1, 100 + size, size), head([1], 0, 100 + n * size, 9)];

test("only the blocks that reach into the bytes asked for are read, and once", () => {
  const { doc, asked } = archive(5000, 50);
  const r = new RecordHeads(doc);
  r.adopt(listed(5000, 50), false);
  assert.equal(r.active, true);
  const from = 100 + 1000 * 50;
  assert.equal(r.need(from, from + 100 * 50), true);
  const blocks = asked.length;
  assert.deepEqual(asked, Array.from({ length: blocks }, (_, i) => (Math.floor(1000 / BLOCK) + i) * BLOCK));
  assert.ok(blocks <= Math.ceil(100 / BLOCK) + 1);
  assert.equal(r.need(from, from + 100 * 50), false);
  assert.equal(asked.length, blocks);
});

test("they stand in for the ones the listing named, among its other headings in order", () => {
  const { doc } = archive(5000, 50);
  const r = new RecordHeads(doc);
  const own = listed(5000, 50);
  r.adopt(own, false);
  r.need(0, 400);
  r.need(100 + 4990 * 50, Infinity);
  const all = r.merged(own);
  assert.ok(all.every((h, i) => i === 0 || (all[i - 1] as HexHeading).offsetBits <= h.offsetBits));
  assert.deepEqual([all[0]?.key, all[1]?.key, all.at(-1)?.key], ["h:0", "h:0.0", "h:1"]);
  assert.equal(all.filter((h) => h.key === "h:0.1").length, 1);
  assert.equal(all.some((h) => h.key === "h:0.4999"), false, "one with no fields has no heading");
});

test("records whose bytes have not come are asked for again", () => {
  const { doc, missing } = archive(5000, 50);
  const r = new RecordHeads(doc);
  r.adopt(listed(5000, 50), false);
  missing.add(0);
  assert.equal(r.need(100, 200), false);
  missing.clear();
  assert.equal(r.need(100, 200), true);
});

test("the ones furthest from the view go first, and an edit lets go of all", () => {
  const { doc } = archive(20000, 50);
  const r = new RecordHeads(doc);
  r.adopt(listed(20000, 50), false);
  r.need(0, Infinity);
  assert.ok(r.size > KEPT_BLOCKS * BLOCK);
  r.trim(100 + 10000 * 50);
  assert.equal(r.size, KEPT_BLOCKS * BLOCK);
  assert.equal(r.need(100 + 9000 * 50, 100 + 11000 * 50), false, "what is near is still here");
  r.adopt(listed(20000, 50), false);
  assert.equal(r.size, KEPT_BLOCKS * BLOCK, "the same list is not read again");
  r.adopt(listed(20000, 50), true);
  assert.equal(r.size, 0);
});

test("a list the listing names in full, and a file that is no archive, are left alone", () => {
  const { doc } = archive(2, 50);
  const own = listed(2, 50);
  const r = new RecordHeads(doc);
  r.adopt(own, false);
  assert.equal(r.active, false);
  assert.equal(r.merged(own), own);
  const other = new RecordHeads({ ...archive(5000, 50).doc, isZip: false, template: "png" });
  other.adopt(listed(5000, 50), false);
  assert.equal(other.active, false);
});
