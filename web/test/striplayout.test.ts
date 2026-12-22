// Where the strips go once the page has said how big they are, and the lines
// from a box to the strips it opens onto.

import { test } from "node:test";
import assert from "node:assert/strict";

import { joinsFrom, placeStrips, type StripLayout } from "../src/striplayout.ts";

type Hung = { depth: number; from: { strip: number; item: number } | null };
const root: Hung = { depth: 0, from: null };
const under = (strip: number, depth: number): Hung => ({ depth, from: { strip, item: 0 } });
const size = (w: number, h = 50) => ({ w, h });

/** Pairs of strips that share any of the same place. */
function overlaps(out: StripLayout, sizes: { w: number; h: number }[]): number {
  let n = 0;
  for (const [i, a] of out.at.entries()) {
    for (const [j, b] of out.at.entries()) {
      const p = sizes[i];
      const q = sizes[j];
      if (j <= i || p === undefined || q === undefined) continue;
      if (a.x < b.x + q.w && b.x < a.x + p.w && a.y < b.y + q.h && b.y < a.y + p.h) n++;
    }
  }
  return n;
}

test("a strip alone is in the corner, with room round it", () => {
  assert.deepEqual(placeStrips([root], [size(200)]).at, [{ x: 44, y: 44 }]);
});

test("a parent is centred over its children, and they are side by side in order", () => {
  const { at } = placeStrips([root, under(0, 1), under(0, 1)], [size(100), size(200), size(300)]);
  const [top, a, b] = at;
  assert(top && a && b);
  assert(a.x + 200 < b.x, "the first child is left of the second");
  assert.equal(top.x + 50, (a.x + b.x + 300) / 2, "the parent's middle is the children's middle");
});

test("strips at one depth start at one height, below the tallest of the row above", () => {
  const { at } = placeStrips([root, under(0, 1), under(0, 1), under(1, 2), under(2, 2)], [size(100), size(80, 40), size(80, 120), size(60), size(60)]);
  assert.equal(at[1]?.y, at[2]?.y);
  assert.equal(at[3]?.y, at[4]?.y);
  assert((at[3]?.y ?? 0) > (at[2]?.y ?? 0) + 120);
});

test("no two strips overlap, however wide the ones below are", () => {
  const strips = [root, under(0, 1), under(0, 1), under(0, 1), under(1, 2), under(1, 2), under(2, 2), under(3, 2), under(6, 3), under(6, 3)];
  const sizes = [900, 40, 300, 60, 500, 500, 20, 700, 250, 250].map((w) => size(w));
  const out = placeStrips(strips, sizes);
  assert.equal(overlaps(out, sizes), 0);
  for (const [i, p] of out.at.entries()) {
    assert(p.x >= 44 && p.x + (sizes[i]?.w ?? 0) <= out.w && p.y + 50 <= out.h, `strip ${i} is outside the drawing`);
  }
});

test("a strip whose parent was left out of the plan is still placed, beside the rest", () => {
  const sizes = [size(200), size(100)];
  const out = placeStrips([root, under(99, 1)], sizes);
  assert.equal(overlaps(out, sizes), 0);
  assert((out.at[1]?.x ?? 0) > 200);
});

const BOX = { x: 100, y: 0, w: 60, h: 40 };
const strip = (x: number) => ({ x, y: 120, w: 80, h: 50 });
const own = (n: number) => Array.from({ length: n }, (_, i) => ({ strip: i, reference: false }));

test("a box that opens onto one strip is joined to it corner to corner", () => {
  assert.deepEqual(joinsFrom(BOX, own(1), () => strip(200)), [{ reference: false, lines: ["M 100 40 L 200 120", "M 160 40 L 280 120"] }]);
});

test("a box that opens onto three or more has one rail over them and a tick into each", () => {
  const [join, ...more] = joinsFrom(BOX, own(4), (i) => strip(i * 100));
  assert.equal(more.length, 0);
  assert.equal(join?.lines.length, 3 + 4);
  const rail = join?.lines[2] ?? "";
  assert.match(rail, /^M 0 ([\d.]+) L 380 \1$/, "from the left of the first to the right of the last, level");
});

test("a strip drawn under another box gets one line to its title", () => {
  const joins = joinsFrom(BOX, [{ strip: 0, reference: true }, { strip: 1, reference: false }], (i) => strip(i * 300));
  assert.deepEqual(joins[0], { reference: true, lines: ["M 130 40 L 40 120"] });
  assert.equal(joins[1]?.reference, false);
});

test("a strip that is not drawn is not joined", () => {
  assert.deepEqual(joinsFrom(BOX, own(1), () => null), []);
});
