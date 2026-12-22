// What a structure shown as its heading line alone does to the rows: which of
// them lose their height, what is left of the ones it shares with something
// else, and that the ledger still finds a row at a pixel.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { HexHeading } from "../src/computedfields.ts";
import { piecesHeight, planRows, rowPieces, type HeadingSizes } from "../src/rowpieces.ts";
import { inOffsetOrder, Levels, Notches, shownHeadings, shutAt, Zones, type Shut } from "../src/hexzoom.ts";
import { RowHeights } from "../src/rowheights.ts";

const SIZES: HeadingSizes = { heading: [36, 26], headingFirst: [26, 20], chipLine: 22 };
const BASE = 24;

const head = (key: string, level: 0 | 1, from: number, size: number): HexHeading => ({
  key,
  section: 0,
  level,
  path: [Number(key.replace(/\D/g, "")) || 0],
  name: key,
  offsetBits: from * 8,
  sizeBits: size * 8,
  color: "",
});

type Built = { h: RowHeights; shut: Shut[]; heads: readonly HexHeading[]; rows: number };

/** The ledger of a file with some structures closed. */
function build(headings: readonly HexHeading[], fileBytes: number, closed: readonly string[], bpr = 16, condensed = false): Built {
  const sections = inOffsetOrder(headings);
  const zones = new Zones(sections, fileBytes);
  const shut = zones.shut((z) => closed.includes(z.head.key));
  const heads = shownHeadings(sections, shut);
  const rows = Math.max(1, Math.ceil((fileBytes + 1) / bpr));
  const plan = planRows(heads, shut, bpr, rows, condensed, SIZES, BASE);
  const h = new RowHeights();
  h.setBase(BASE);
  h.setRows(rows);
  h.setHidden(plan.hidden);
  h.setStructural(plan.extras);
  return { h, shut, heads, rows };
}

/** What a row should come to, worked out from its bytes one at a time. */
function heightByHand(b: Built, row: number, bpr: number, condensed: boolean): number {
  const on = b.heads.filter((x) => Math.floor(x.offsetBits / 8 / bpr) === row);
  return piecesHeight(rowPieces(on, row * bpr, bpr, condensed, SIZES, BASE, b.shut), BASE);
}

/** Every promise the ledger makes, checked row by row and pixel by pixel. */
function check(b: Built, bpr = 16, condensed = false): void {
  const { h, rows } = b;
  let y = 0;
  let shown = 0;
  for (let r = 0; r < rows; r++) {
    assert.equal(h.heightBefore(r), y, `row ${r} starts where the rows before it end`);
    assert.equal(h.shownBefore(r), shown, `rows with a height before row ${r}`);
    const px = h.heightOf(r);
    assert.ok(px >= 0, `row ${r} has a negative height`);
    assert.equal(h.isHidden(r), px === 0, `row ${r} hidden`);
    if (px > 0) {
      assert.equal(h.rowAtShown(shown), r);
      assert.equal(h.nextShown(r), r);
      assert.deepEqual(h.rowAtY(y), { row: r, offsetPx: 0 });
      assert.deepEqual(h.rowAtY(y + px - 1), { row: r, offsetPx: px - 1 });
      shown++;
    }
    const known = heightByHand(b, r, bpr, condensed);
    if (h.hasMeasured(r) && known > 0) assert.ok(px >= known, `row ${r} is shorter than its pieces`);
    else assert.equal(px, known, `row ${r}`);
    y += px;
  }
  assert.equal(h.totalHeight(), y);
}

test("a structure of whole rows leaves its heading line and nothing else", () => {
  const b = build([head("a", 0, 0, 64), head("b", 0, 64, 160), head("c", 0, 224, 64)], 288, ["b"]);
  assert.equal(b.h.heightOf(4), 36);
  for (let r = 5; r < 14; r++) assert.equal(b.h.heightOf(r), 0);
  assert.equal(b.h.heightOf(14), 36 + BASE);
  assert.equal(b.h.nextShown(5), 14);
  check(b);
});

test("a structure that starts and ends part-way along a row leaves the bytes beside it", () => {
  const b = build([head("a", 0, 0, 20), head("b", 0, 20, 100), head("c", 0, 120, 40)], 160, ["b"]);
  // Bytes 16 to 19 keep their line, under it the heading of `b`.
  assert.equal(b.h.heightOf(1), BASE + 36);
  assert.equal(b.h.heightOf(2), 0);
  // Bytes 120 on, under the heading of `c`. What was before them is gone.
  assert.equal(b.h.heightOf(7), 36 + BASE);
  check(b);
});

test("a structure inside one row takes its bytes out of the row", () => {
  const b = build([head("a", 0, 0, 5), head("b", 0, 5, 4), head("c", 0, 9, 23)], 32, ["b"]);
  assert.equal(b.h.heightOf(0), 26 + BASE + 36 + 36 + BASE);
  check(b);
});

test("bytes after a closed structure that no heading names stay on screen", () => {
  const b = build([head("a", 0, 0, 200), head("a1", 1, 32, 40)], 200, ["a1"]);
  assert.equal(b.h.heightOf(2), 26);
  assert.equal(b.h.heightOf(3), 0);
  assert.equal(b.h.heightOf(4), BASE);
  assert.deepEqual(rowPieces([], 64, 16, false, SIZES, BASE, b.shut).open, [false, true]);
  check(b);
});

test("two closed structures side by side, meeting inside a row", () => {
  const b = build([head("a", 0, 0, 40), head("b", 0, 40, 40), head("c", 0, 80, 40)], 120, ["a", "b"]);
  assert.equal(b.h.heightOf(0), 26);
  assert.equal(b.h.heightOf(1), 0);
  assert.equal(b.h.heightOf(2), 36);
  check(b);
});

test("a structure inside a closed one adds nothing, and is still closed when the outer one opens", () => {
  const hs = [head("a", 0, 0, 160), head("a1", 1, 16, 32), head("a2", 1, 48, 112), head("b", 0, 160, 16)];
  const both = build(hs, 176, ["a", "a2"]);
  assert.equal(both.shut.length, 1);
  assert.deepEqual(both.heads.map((x) => x.key), ["a", "b"]);
  check(both);
  const inner = build(hs, 176, ["a2"]);
  assert.deepEqual(inner.shut.map((s) => [s.from, s.to]), [[48, 160]]);
  check(inner);
});

test("the first bytes of a file closed leave row 0 with its headings", () => {
  const b = build([head("a", 0, 0, 64), head("a1", 1, 0, 32), head("b", 0, 64, 64)], 128, ["a"]);
  assert.equal(b.h.heightOf(0), 26);
  assert.deepEqual(b.h.rowAtY(0), { row: 0, offsetPx: 0 });
  check(b);
  // The small heading of a part at offset 0 is shorter than a line of bytes.
  const one = build([head("a1", 1, 0, 32)], 128, ["a1"]);
  assert.equal(one.h.heightOf(0), 20);
  check(one);
});

test("the last bytes of a file closed take the place after them too", () => {
  for (const size of [128, 131]) {
    const b = build([head("a", 0, 0, 64), head("b", 0, 64, size - 64)], size, ["b"]);
    assert.equal(b.h.lastShown(), 4);
    assert.equal(b.h.totalHeight(), 26 + 4 * BASE + 36);
    assert.ok(shutAt(b.shut, size) !== null);
    assert.deepEqual(b.h.rowAtY(1e9), { row: 4, offsetPx: 36 });
    check(b);
  }
});

test("a whole file closed is its headings", () => {
  const b = build([head("a", 0, 0, 40), head("b", 0, 40, 40), head("c", 0, 80, 40)], 120, ["a", "b", "c"]);
  assert.equal(b.h.totalHeight(), 26 + 36 + 36);
  check(b);
});

test("a condensed reading cuts a row at the edge of a closed structure and nowhere else", () => {
  const hs = [head("a", 0, 0, 20), head("b", 0, 20, 100), head("c", 0, 120, 40)];
  const open = build(hs, 160, [], 16, true);
  assert.equal(open.h.heightOf(1), 36 + BASE);
  check(open, 16, true);
  const b = build(hs, 160, ["b"], 16, true);
  assert.equal(b.h.heightOf(1), BASE + 36);
  check(b, 16, true);
});

test("a structure of gigabytes costs one run of rows, and its edges are found", () => {
  const gig = 1024 ** 3;
  const b = build([head("a", 0, 0, 1000), head("b", 0, 1000, 4 * gig), head("c", 0, 4 * gig + 1000, 1000)], 4 * gig + 2000, ["b"]);
  const row = Math.floor(1000 / 16);
  const after = Math.floor((4 * gig + 1000) / 16);
  assert.equal(b.h.nextShown(row + 1), after);
  assert.equal(b.h.shownBefore(after), row + 1);
  const y = b.h.heightBefore(after);
  assert.equal(y, 26 + row * BASE + BASE + 36);
  assert.deepEqual(b.h.rowAtY(y + 3), { row: after, offsetPx: 3 });
});

test("headings out of offset order are put in order, and a second reading of bytes lands in the part it is over", () => {
  // The headings of a ZIP of one file: the directory's reading of the header.
  const hs = [head("e0", 0, 0, 133), head("e1", 1, 40, 93), head("d0", 0, 133, 56), head("d1", 1, 0, 40)];
  const sorted = inOffsetOrder(hs);
  assert.deepEqual(sorted.map((h) => h.key), ["e0", "d1", "e1", "d0"]);
  const z = new Zones(sorted, 189);
  assert.deepEqual(z.chainAt(5).map((x) => x.head.key), ["d1", "e0"]);
  // Already in order, so the list is not touched, whatever the levels at a tie.
  const inOrder = [head("x1", 1, 0, 4), head("x0", 0, 0, 9)];
  assert.equal(inOffsetOrder(inOrder), inOrder);
});

test("structures that overlap are cut where the next one starts", () => {
  const z = new Zones([head("a", 0, 0, 100), head("a1", 1, 80, 60), head("b", 0, 60, 100)].sort((p, q) => p.offsetBits - q.offsetBits), 200);
  assert.deepEqual(z.parts.map((p) => [p.from, p.to]), [[0, 60], [60, 160]]);
  assert.deepEqual(z.inner.map((p) => [p.from, p.to]), [[80, 140]]);
});

test("a measured row counts again when it is shown again", () => {
  const hs = [head("a", 0, 0, 64), head("b", 0, 64, 160), head("c", 0, 224, 64)];
  const open = build(hs, 288, []);
  open.h.measure(6, 90);
  const total = open.h.totalHeight();
  const shut = build(hs, 288, ["b"]);
  open.h.setHidden([{ from: 5, to: 14 }]);
  assert.equal(open.h.heightOf(6), 0);
  open.h.measure(6, 200);
  open.h.setHidden([]);
  assert.equal(open.h.heightOf(6), 90);
  assert.equal(open.h.totalHeight(), total);
  assert.equal(shut.h.heightOf(6), 0);
});

test("at random, heights never fall and a row found at a pixel agrees with adding them up", () => {
  let seed = 4242;
  const rand = (n: number): number => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed % n;
  };
  for (let round = 0; round < 400; round++) {
    const bpr = rand(2) === 0 ? 8 : 16;
    const condensed = rand(3) === 0;
    const size = 1 + rand(600);
    const hs: HexHeading[] = [];
    let n = 0;
    for (let at = rand(2) * rand(30); at < size; ) {
      const len = 1 + rand(120);
      hs.push(head(`p${n++}`, 0, at, Math.min(len, size - at)));
      // Structures inside it, sometimes past its end and sometimes repeated.
      for (let k = at + rand(20); k < at + len && rand(3) > 0; k += 1 + rand(40)) hs.push(head(`q${n++}`, 1, Math.min(k, size - 1), 1 + rand(60)));
      at += len + (rand(3) === 0 ? rand(40) : 0);
    }
    hs.sort((a, b) => a.offsetBits - b.offsetBits || a.level - b.level);
    const closed = hs.filter(() => rand(2) === 0).map((h) => h.key);
    const b = build(hs, size, closed, bpr, condensed);
    for (let i = 0; i < b.rows; i++) if (rand(4) === 0) b.h.measure(i, rand(150));
    check(b, bpr, condensed);
    for (let i = 1; i < b.shut.length; i++) assert.ok((b.shut[i - 1] as Shut).to <= (b.shut[i] as Shut).from, "closed stretches overlap");
    // Every closed stretch has its heading on screen.
    for (const s of b.shut) assert.ok(b.heads.includes(s.zone.head));
  }
});

test("no structure closed gives the rows they always had", () => {
  const hs = [head("a", 0, 0, 20), head("a1", 1, 7, 13), head("b", 0, 20, 100), head("c", 0, 120, 40)];
  for (const condensed of [false, true]) {
    const b = build(hs, 160, [], 16, condensed);
    assert.equal(b.h.hidesRows, false);
    check(b, 16, condensed);
  }
});

test("levels go out from the innermost structure and in from the outermost", () => {
  const z = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32), head("b", 0, 160, 16)], 176);
  const l = new Levels();
  const at = z.chainAt(20);
  const [inner, part] = at as [(typeof at)[number], (typeof at)[number]];
  assert.equal(l.in(at), false);
  assert.equal(l.out(at), true);
  assert.deepEqual([l.isShut(inner), l.isShut(part)], [true, false]);
  assert.equal(l.out(at), true);
  assert.deepEqual([l.isShut(inner), l.isShut(part)], [true, true]);
  assert.equal(l.out(at), false);
  assert.equal(l.in(at), true);
  assert.deepEqual([l.isShut(inner), l.isShut(part)], [true, false]);
  assert.equal(l.in(at), true);
  assert.equal(l.any, false);
});

test("a structure at Summary shows its bytes while the cursor is in it", () => {
  const z = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32), head("b", 0, 160, 16)], 176);
  const l = new Levels();
  l.outAll(z.parts);
  l.outAll(z.inner);
  assert.equal(z.shut((x) => l.isShut(x)).length, 2);
  assert.equal(l.visit(z.chainAt(20)), true);
  assert.deepEqual(z.shut((x) => l.isShut(x)).map((s) => s.zone.head.key), ["b"]);
  assert.equal(l.visit(z.chainAt(21)), false);
  // Set to Summary by hand, it closes with the cursor still in it.
  assert.equal(l.out(z.chainAt(21)), true);
  assert.deepEqual(z.shut((x) => l.isShut(x)).map((s) => s.zone.head.key), ["a1", "b"]);
  assert.equal(l.visit(z.chainAt(170)), true);
  assert.deepEqual(z.shut((x) => l.isShut(x)).map((s) => s.zone.head.key), ["a"]);
  // Zooming in on one open for the cursor leaves it open when the cursor goes.
  assert.equal(l.in(z.chainAt(170)), false);
  l.visit([]);
  assert.deepEqual(z.shut((x) => l.isShut(x)).map((s) => s.zone.head.key), ["a"]);
});

test("one notch of a wheel is one level, and small movements add up to one", () => {
  const n = new Notches();
  assert.deepEqual([n.turn(120, 0), n.turn(120, 200), n.turn(-53, 400)], [1, 1, -1]);
  // A free-spinning wheel, faster than the pause that tells notches apart.
  assert.deepEqual([n.turn(120, 1000), n.turn(120, 1010), n.turn(120, 1020)], [1, 1, 1]);
  const pad = new Notches();
  let levels = 0;
  for (let i = 0; i < 30; i++) levels += pad.turn(10, i * 16);
  assert.equal(levels, 3);
  // Turning back starts again, and so does a pause.
  assert.deepEqual([pad.turn(40, 1000), pad.turn(-40, 1016), pad.turn(40, 1032), pad.turn(40, 1048), pad.turn(40, 1064)], [0, 0, 0, 0, 1]);
  assert.deepEqual([pad.turn(49, 2000), pad.turn(49, 3000), pad.turn(49, 4000)], [0, 0, 0]);
});
