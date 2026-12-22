// What a structure shown as its heading line alone does to the rows: which of
// them lose their height, what is left of the ones it shares with something
// else, and that the ledger still finds a row at a pixel.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { HexHeading } from "../src/computedfields.ts";
import { piecesHeight, planRows, rowPieces, type HeadingSizes } from "../src/rowpieces.ts";
import { BYTES, FIELDS, inOffsetOrder, Levels, Notches, shownHeadings, shutAt, SUMMARY, Zones, type Shut, type Zone } from "../src/hexzoom.ts";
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

/** The ledger of a file with one structure drawn as rows of fields: `blocks`
 *  is where each block of rows is and how tall, and `listed` the stretches of
 *  the structure with no address rows. */
function buildListed(headings: readonly HexHeading[], fileBytes: number, key: string, blocks: readonly { at: number; px: number }[], listed: readonly { from: number; to: number }[], bpr = 16, condensed = false): Built {
  const sections = inOffsetOrder(headings);
  const zones = new Zones(sections, fileBytes);
  const shut = zones.shut(
    () => false,
    (z) => (z.head.key === key ? listed : null),
  );
  const fields = (block: number, px: number): NonNullable<HexHeading["fields"]> => ({ plan: null as never, block, px, rowPx: 22, stamp: 1 });
  const heads: HexHeading[] = [];
  for (const h of shownHeadings(sections, shut)) {
    if (h.key !== key) heads.push(h);
    else for (const [i, b] of blocks.entries()) heads.push(i === 0 ? { ...h, fields: fields(0, b.px) } : { ...h, key: `${key}#${i}`, bare: true, offsetBits: b.at * 8, sizeBits: 0, fields: fields(i, b.px) });
  }
  heads.sort((a, b) => a.offsetBits - b.offsetBits);
  const rows = Math.max(1, Math.ceil((fileBytes + 1) / bpr));
  const plan = planRows(heads, shut, bpr, rows, condensed, SIZES, BASE);
  const h = new RowHeights();
  h.setBase(BASE);
  h.setRows(rows);
  h.setHidden(plan.hidden);
  h.setStructural(plan.extras);
  return { h, shut, heads, rows };
}

test("a structure drawn as rows of fields is its heading and the rows, and takes no address rows", () => {
  const heads = [head("a", 0, 0, 64), head("b", 0, 64, 160), head("c", 0, 224, 64)];
  const b = buildListed(heads, 288, "b", [{ at: 64, px: 10 * 22 }], [{ from: 64, to: 224 }]);
  assert.equal(b.h.heightOf(4), 36 + 220);
  for (let r = 5; r < 14; r++) assert.equal(b.h.heightOf(r), 0);
  assert.equal(b.h.heightOf(14), 36 + BASE);
  check(b);
});

test("a long field in a structure drawn as rows keeps its address rows between two blocks of rows", () => {
  const heads = [head("a", 0, 0, 64), head("b", 0, 64, 1000), head("c", 0, 1064, 64)];
  // Three rows, then the bytes 70 to 1000 on address rows, then two rows.
  const b = buildListed(heads, 1128, "b", [{ at: 64, px: 66 }, { at: 1000, px: 44 }], [{ from: 64, to: 70 }, { from: 1000, to: 1064 }]);
  // The row the structure starts on: its heading, its first rows, and the
  // line of the bytes from 70 on.
  assert.equal(b.h.heightOf(4), 36 + 66 + BASE);
  assert.equal(b.h.heightOf(5), BASE);
  // The row byte 1000 is on: the bytes before it, then the rows that go on
  // there, and no line for the bytes after, which are on those rows.
  assert.equal(b.h.heightOf(62), BASE + 44);
  for (let r = 63; r < 66; r++) assert.equal(b.h.heightOf(r), 0);
  assert.equal(b.h.heightOf(66), BASE + 36);
  check(b);
  check(buildListed(heads, 1128, "b", [{ at: 64, px: 66 }, { at: 1000, px: 44 }], [{ from: 64, to: 70 }, { from: 1000, to: 1064 }], 8), 8);
  check(buildListed(heads, 1128, "b", [{ at: 64, px: 66 }, { at: 1000, px: 44 }], [{ from: 64, to: 70 }, { from: 1000, to: 1064 }], 16, true), 16, true);
  // Rows that go on at the byte the next structure starts at.
  check(buildListed(heads, 1128, "b", [{ at: 64, px: 22 }, { at: 1064, px: 22 }], [{ from: 64, to: 70 }]));
  // The last structure of the file, whose last bytes are on rows.
  check(buildListed(heads, 1128, "c", [{ at: 1064, px: 88 }], [{ from: 1064, to: Infinity }]));
  check(buildListed(heads, 1128, "c", [{ at: 1064, px: 22 }, { at: 1128, px: 22 }], [{ from: 1064, to: 1070 }]));
});

test("the third level is Fields: in from Bytes for the innermost structure, and out is the same steps back", () => {
  const z = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32), head("b", 0, 160, 16)], 176);
  const l = new Levels();
  l.can = () => true;
  const at = z.chainAt(20);
  const [inner, part] = at as [Zone, Zone];
  const levels = (): number[] => [l.of(inner), l.of(part)];
  const seen = [levels()];
  for (const way of [1, 1, 1, -1, -1, -1, -1]) {
    assert.equal(way > 0 ? l.out(at) : l.in(at), seen.length !== 3 && seen.length !== 7, `step ${seen.length}`);
    seen.push(levels());
  }
  assert.deepEqual(seen, [
    [BYTES, BYTES],
    [SUMMARY, BYTES],
    [SUMMARY, SUMMARY],
    [SUMMARY, SUMMARY],
    [SUMMARY, BYTES],
    [BYTES, BYTES],
    [FIELDS, BYTES],
    [FIELDS, BYTES],
  ]);
  assert.equal(l.isListed(inner), true);
  // Three out from Fields and three in end where they began.
  for (let i = 0; i < 3; i++) l.out(at);
  assert.deepEqual(levels(), [SUMMARY, SUMMARY]);
  for (let i = 0; i < 3; i++) l.in(at);
  assert.deepEqual(levels(), [FIELDS, BYTES]);
  // A part with nothing inside it at the place goes to Fields itself.
  const alone = z.chainAt(170);
  assert.equal(l.in(alone), true);
  assert.equal(l.of(alone[0] as Zone), FIELDS);
  l.clear();
  assert.equal(l.any, false);
});

test("a structure with no fields to list skips Fields", () => {
  const z = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32)], 160);
  const l = new Levels();
  const [inner] = z.chainAt(20) as [Zone, Zone];
  assert.equal(l.in(z.chainAt(20)), false);
  assert.equal(l.any, false);
  // Set to Fields before its rows were known to come to none.
  l.can = () => true;
  assert.equal(l.list(inner), true);
  l.can = () => false;
  assert.deepEqual([l.of(inner), l.isListed(inner)], [BYTES, false]);
  assert.equal(l.out(z.chainAt(20)), true);
  assert.equal(l.of(inner), SUMMARY);
});

test("the button on a heading switches between Bytes and Fields, and the triangle hides either", () => {
  const z = new Zones([head("a", 0, 0, 160)], 160);
  const l = new Levels();
  l.can = () => true;
  const a = z.parts[0] as Zone;
  assert.equal(l.list(a), true);
  assert.equal(l.of(a), FIELDS);
  assert.equal(l.flip(a), true);
  assert.equal(l.of(a), SUMMARY);
  assert.equal(l.flip(a), true);
  assert.equal(l.of(a), BYTES);
  l.list(a);
  l.list(a);
  assert.deepEqual([l.of(a), l.any], [BYTES, false]);
  // From Summary the button goes straight to Fields.
  l.flip(a);
  l.list(a);
  assert.equal(l.of(a), FIELDS);
});

test("a structure at Fields shows its address rows while the cursor is on a byte no row draws", () => {
  const z = new Zones([head("a", 0, 0, 160), head("b", 0, 160, 16)], 176);
  const l = new Levels();
  l.can = () => true;
  const a = z.parts[0] as Zone;
  l.list(a);
  assert.equal(l.visit(z.chainAt(20), () => false), false);
  assert.equal(l.isListed(a), true);
  assert.equal(l.visit(z.chainAt(21), () => true), true);
  assert.deepEqual([l.of(a), l.drawn(a), l.isListed(a)], [FIELDS, BYTES, false]);
  assert.equal(l.visit(z.chainAt(22), () => false), true);
  assert.equal(l.isListed(a), true);
  l.visit(z.chainAt(21), () => true);
  assert.equal(l.visit(z.chainAt(170), () => true), true);
  assert.equal(l.isListed(a), true);
});

test("a structure keeps its level when an edit gives it another first byte", () => {
  const before = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32)], 160);
  const l = new Levels();
  l.can = () => true;
  const was = before.inner[0] as Zone;
  l.list(was);
  assert.equal(l.keeps(was), true);
  // Its first byte was typed over, so it is known by another byte now.
  l.renamed(was, 9000 * 2 + 1);
  const after = new Zones([head("a", 0, 0, 160), head("a1", 1, 16, 32)], 160, (byte) => (byte === 16 ? 9000 : byte));
  assert.equal(l.of(after.inner[0] as Zone), FIELDS);
  assert.equal(l.of(after.parts[0] as Zone), BYTES);
});

test("the lane of a part steps the structures inside it, then the part, and back", () => {
  const heads = [head("files", 0, 0, 400), head("f0", 1, 0, 100), head("f1", 1, 100, 100), head("f2", 1, 200, 200), head("end", 0, 400, 20)];
  const z = new Zones(heads, 420);
  const l = new Levels();
  l.can = (x) => x.level === 1;
  const part = z.parts[0] as Zone;
  const inner = z.insideOf(part);
  const now = (): string => [part, ...inner].map((x) => "SBF"[l.of(x)]).join("");
  const step = (way: number): boolean => l.step(way, part, [part], inner, true);
  const seen = [now()];
  for (const way of [1, 1, 1, -1, -1, -1, -1, 1, 1, 1]) {
    step(way);
    seen.push(now());
  }
  assert.deepEqual(seen, ["BBBB", "BSSS", "SSSS", "SSSS", "BSSS", "BBBB", "BFFF", "BFFF", "BBBB", "BSSS", "SSSS"]);
  // A record read later is at the level the lane gave the ones known then.
  l.step(-1, part, [part], inner, true);
  const more = new Zones([...heads.slice(0, 4), head("f3", 1, 380, 20), heads[4] as (typeof heads)[number]], 420);
  const late = more.inner[3] as Zone;
  assert.equal(late.head.key, "f3");
  assert.equal(l.of(late), SUMMARY);
  l.step(-1, more.parts[0] as Zone, [more.parts[0] as Zone], more.insideOf(more.parts[0] as Zone).slice(0, 3), true);
  assert.equal(l.of(late), BYTES);
  l.step(-1, more.parts[0] as Zone, [more.parts[0] as Zone], more.insideOf(more.parts[0] as Zone).slice(0, 3), true);
  assert.equal(l.of(late), FIELDS);
  // The structure of another part is not touched.
  assert.equal(l.of(more.parts[1] as Zone), BYTES);
});

test("one structure set by hand keeps its level through a step of the lane it is in", () => {
  const z = new Zones([head("files", 0, 0, 300), head("f0", 1, 0, 100), head("f1", 1, 100, 100), head("f2", 1, 200, 100)], 300);
  const l = new Levels();
  l.can = (x) => x.level === 1;
  const part = z.parts[0] as Zone;
  const inner = z.insideOf(part);
  const now = (): string => [part, ...inner].map((x) => "SBF"[l.of(x)]).join("");
  l.list(inner[1] as Zone);
  assert.equal(now(), "BBFB");
  // Out: the one at Fields goes to Bytes first.
  l.step(1, part, [part], inner, false);
  assert.equal(now(), "BBBB");
  l.outAll([inner[0] as Zone]);
  // In: the one at Summary shows its bytes before any goes to Fields.
  l.step(-1, part, [part], inner, false);
  assert.equal(now(), "BBBB");
  assert.equal(l.any, false);
});

test("the lane of the whole file steps every structure inside a part, then every part", () => {
  const z = new Zones([head("a", 0, 0, 200), head("a1", 1, 0, 100), head("a2", 1, 100, 100), head("b", 0, 200, 100), head("c", 0, 300, 100), head("c1", 1, 300, 50)], 400);
  const l = new Levels();
  l.can = (x) => x.level === 1 || !z.hasInside(x);
  const all = [...z.parts, ...z.inner];
  const now = (): string => all.map((x) => "SBF"[l.of(x)]).join("");
  const step = (way: number): boolean => l.step(way, null, z.parts, z.inner, false);
  const seen = [now()];
  for (const way of [1, 1, 1, -1, -1, -1, -1, 1]) {
    step(way);
    seen.push(now());
  }
  // The parts a, b and c, then a1, a2 and c1. Only b has no structures inside
  // it, so only b of the parts goes to Fields.
  assert.deepEqual(seen, ["BBBBBB", "BBBSSS", "SSSSSS", "SSSSSS", "BBBSSS", "BBBBBB", "BFBFFF", "BFBFFF", "BBBBBB"]);
  assert.equal(l.any, false);
});

test("the stretches of a structure at Fields that have no address rows", () => {
  const z = new Zones([head("a", 0, 0, 64), head("b", 0, 64, 160), head("c", 0, 224, 64)], 288);
  const b = z.parts[1] as Zone;
  const shut = z.shut(
    (x) => x.head.key === "c",
    (x) => (x === b ? [{ from: 64, to: 72 }, { from: 200, to: 224 }] : null),
  );
  assert.deepEqual(shut.map((s) => [s.zone.head.key, s.from, s.to, s.past, s.listed]), [["b", 64, 72, 72, true], ["b", 200, 224, Infinity, true], ["c", 224, Infinity, Infinity, false]]);
  assert.equal(shutAt(shut, 100), null);
  // The structure's own heading stays, and the ones after it.
  assert.deepEqual(shownHeadings(inOffsetOrder([head("a", 0, 0, 64), head("b", 0, 64, 160), head("c", 0, 224, 64)]), shut).map((h) => h.key), ["a", "b", "c"]);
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
