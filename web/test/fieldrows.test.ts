// Which row draws each byte of a structure shown as one row per field: that
// every byte is on a field's row or on an address row and not on both, where
// the rows are cut into blocks, and what is left out when that cannot be done.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { Item } from "../src/flatten.ts";
import { planFields, type FieldPlan } from "../src/fieldrows.ts";

type Opts = { open?: boolean; space?: number; depth?: number; bits?: [number, number] };

/** A row of the listing over `size` bytes at `at`. `bits` gives its extent in
 *  bits instead. */
const row = (name: string, at: number, size: number, o: Opts = {}): Item =>
  ({
    kind: "row",
    key: `r:${name}`,
    section: 0,
    depth: o.depth ?? 2,
    offsetBits: o.bits?.[0] ?? at * 8,
    sizeBits: o.bits?.[1] ?? size * 8,
    path: [],
    node: { space: o.space ?? 0, name },
    open: o.open ?? false,
    shownChildren: null,
    reads: null,
    via: null,
  }) as unknown as Item;

const gap = (at: number, size: number, depth = 2): Item => ({ kind: "gap", key: `gap:@${at}`, section: 0, depth, offsetBits: at * 8, sizeBits: size * 8, path: [], unmapped: false });

/** How many times each byte of the structure is drawn: on the rows of fields,
 *  and on address rows. */
function drawn(plan: FieldPlan): { rows: number[]; address: boolean[] } {
  const { from, to } = plan.zone;
  const rows = new Array<number>(to - from).fill(0);
  const address = new Array<boolean>(to - from).fill(true);
  for (const r of plan.rows) if (r.shown !== null) for (let b = r.shown.from; b < r.shown.to; b++) rows[b - from] = (rows[b - from] as number) + 1;
  for (const l of plan.listed) for (let b = l.from; b < l.to; b++) address[b - from] = false;
  return { rows, address };
}

/** Every byte is drawn once, but for the ones the plan says are left out. */
function once(plan: FieldPlan): void {
  const { rows, address } = drawn(plan);
  const left = new Set<number>();
  for (const u of plan.undrawn(plan.zone.to)) for (let b = u.from; b < u.to; b++) left.add(b);
  for (let i = 0; i < rows.length; i++) {
    const byte = plan.zone.from + i;
    const count = (rows[i] as number) + (address[i] === true ? 1 : 0);
    assert.equal(count, left.has(byte) ? 0 : 1, `byte ${byte} is drawn ${count} times`);
    assert.equal(plan.draws(byte), !left.has(byte), `draws(${byte})`);
    if (rows[i] === 1 && address[i] !== true) assert.ok(plan.rowAt(byte * 8) >= 0, `the row of byte ${byte}`);
  }
  // The blocks are every row, in order, and each is in front of its bytes.
  let next = 0;
  for (const b of plan.blocks) {
    assert.equal(b.from, next);
    assert.ok(b.at >= plan.zone.from && b.at <= plan.zone.to);
    next = b.to;
  }
  assert.equal(next, plan.rows.length);
  for (const [i] of plan.rows.entries()) {
    const b = plan.blocks[plan.blockOf(i)];
    assert.ok(b !== undefined && i >= b.from && i < b.to, `the block of row ${i}`);
  }
}

test("fields that fit on a row are one block and take every address row", () => {
  const plan = planFields([row("a", 100, 4), row("b", 104, 2), row("c", 106, 16), row("d", 122, 1)], { from: 100, to: 123 }, 16);
  assert.deepEqual(plan.blocks, [{ at: 100, from: 0, to: 4 }]);
  assert.deepEqual(plan.listed, [{ from: 100, to: 123 }]);
  assert.deepEqual(plan.rows.map((r) => r.shown), [{ from: 100, to: 104 }, { from: 104, to: 106 }, { from: 106, to: 122 }, { from: 122, to: 123 }]);
  assert.deepEqual([plan.rowAt(100 * 8), plan.rowAt(105 * 8), plan.rowAt(121 * 8 + 7), plan.rowAt(122 * 8)], [0, 1, 2, 3]);
  assert.deepEqual(plan.undrawn(123), []);
  once(plan);
});

test("a field longer than a row keeps its address rows, and the rows go on after them", () => {
  const plan = planFields([row("head", 0, 8), row("data", 8, 1000), row("crc", 1008, 4), row("end", 1012, 2)], { from: 0, to: 1014 }, 16);
  assert.deepEqual(plan.blocks, [{ at: 0, from: 0, to: 2 }, { at: 1008, from: 2, to: 4 }]);
  assert.deepEqual(plan.listed, [{ from: 0, to: 8 }, { from: 1008, to: 1014 }]);
  assert.deepEqual(plan.rows[1]?.below, { from: 8, to: 1008 });
  assert.equal(plan.rows[1]?.shown, null);
  assert.equal(plan.rowAt(500 * 8), -1);
  assert.equal(plan.draws(500), true);
  assert.deepEqual([plan.blockOf(0), plan.blockOf(1), plan.blockOf(2), plan.blockOf(3)], [0, 0, 1, 1]);
  assert.deepEqual([plan.rowBeside(0, 1), plan.rowBeside(2, -1), plan.rowBeside(2, 1), plan.rowBeside(3, 1)], [-1, -1, 3, -1]);
  once(plan);
});

test("a long field at the front and one at the end", () => {
  const first = planFields([row("data", 50, 100), row("n", 150, 2)], { from: 50, to: 152 }, 16);
  assert.deepEqual(first.blocks, [{ at: 50, from: 0, to: 1 }, { at: 150, from: 1, to: 2 }]);
  assert.deepEqual(first.listed, [{ from: 150, to: 152 }]);
  once(first);
  const last = planFields([row("n", 50, 2), row("data", 52, 100)], { from: 50, to: 152 }, 16);
  assert.deepEqual(last.blocks, [{ at: 50, from: 0, to: 2 }]);
  assert.deepEqual(last.listed, [{ from: 50, to: 52 }]);
  once(last);
});

test("two bit fields that share a byte are both drawn with it, and the bit says which row", () => {
  const plan = planFields([row("hi", 0, 0, { bits: [80, 3] }), row("lo", 0, 0, { bits: [83, 5] }), row("next", 11, 1)], { from: 10, to: 12 }, 16);
  assert.deepEqual(plan.rows.map((r) => r.shown), [{ from: 10, to: 11 }, { from: 10, to: 11 }, { from: 11, to: 12 }]);
  assert.deepEqual([plan.rowAt(80), plan.rowAt(82), plan.rowAt(83), plan.rowAt(87), plan.rowAt(88)], [0, 0, 1, 1, 2]);
  assert.deepEqual(plan.undrawn(12), []);
});

test("fields declared out of file order are each on their own row", () => {
  const plan = planFields([row("b", 8, 4), row("a", 0, 8), row("c", 12, 4)], { from: 0, to: 16 }, 16);
  assert.deepEqual([plan.rowAt(0), plan.rowAt(9 * 8), plan.rowAt(13 * 8)], [1, 0, 2]);
  assert.deepEqual(plan.listed, [{ from: 0, to: 16 }]);
  once(plan);
});

test("an open structure leaves its bytes to the rows under it", () => {
  const plan = planFields([row("s", 0, 6, { open: true }), row("x", 0, 2, { depth: 3 }), row("y", 2, 4, { depth: 3 }), row("z", 6, 2)], { from: 0, to: 8 }, 16);
  assert.deepEqual(plan.rows.map((r) => [r.level, r.shown?.from ?? null]), [[0, null], [1, 0], [1, 2], [0, 6]]);
  once(plan);
  // The contents of a compressed run are counted from the start of the run
  // and are not bytes of the file, so the run's own row has its bytes.
  const packed = planFields([row("run", 0, 6, { open: true }), row("x", 0, 200, { depth: 3, space: 1 }), gap(200, 50, 3), row("z", 6, 2)], { from: 0, to: 8 }, 16);
  assert.deepEqual(packed.rows.map((r) => r.shown), [{ from: 0, to: 6 }, null, null, { from: 6, to: 8 }]);
  once(packed);
});

test("a row of unpacked contents says it is not in the file, and names the first stored byte of its run", () => {
  // `x` is at byte 100 of what `run` unpacks to. Byte 100 of the file is
  // another byte altogether, and here it is not in the structure at all.
  const plan = planFields([row("a", 0, 2), row("run", 2, 4, { open: true }), row("x", 100, 20, { depth: 3, space: 1 }), gap(120, 50, 3), row("z", 6, 2)], { from: 0, to: 8 }, 16);
  const by = (name: string) => plan.rows.find((r) => r.item.key === name);
  assert.deepEqual([by("r:a")?.file, by("r:a")?.at], [true, 0]);
  assert.deepEqual([by("r:x")?.file, by("r:x")?.at, by("r:x")?.shown], [false, 2, null]);
  assert.deepEqual([by("gap:@120")?.file, by("gap:@120")?.at], [false, 2]);
  assert.deepEqual([by("r:z")?.file, by("r:z")?.at], [true, 6]);
});

test("the structure's own row is left out when it is open, and its fields are the first level", () => {
  const items = [row("header", 0, 8, { open: true }), row("x", 0, 2, { depth: 3 }), row("s", 2, 4, { depth: 3, open: true }), row("y", 2, 4, { depth: 4 }), row("z", 6, 2, { depth: 3 })];
  const plan = planFields(items, { from: 0, to: 8 }, 16);
  assert.deepEqual(plan.rows.map((r) => [(r.item as { key: string }).key, r.level]), [["r:x", 0], ["r:s", 0], ["r:y", 1], ["r:z", 0]]);
  once(plan);
  // Shut, it is the one row there is, with its bytes.
  const shut = planFields([row("header", 0, 8)], { from: 0, to: 8 }, 16);
  assert.deepEqual(shut.rows.map((r) => r.shown), [{ from: 0, to: 8 }]);
  // Two items side by side under the heading both stay.
  const two = planFields([row("a", 0, 4, { open: true }), row("x", 0, 4, { depth: 3 }), row("b", 4, 4)], { from: 0, to: 8 }, 16);
  assert.equal(two.rows.length, 3);
});

test("more than a row of bytes that no item covers keep their address rows", () => {
  const plan = planFields([row("a", 0, 4), row("b", 100, 4), row("c", 110, 2)], { from: 0, to: 200 }, 16);
  assert.deepEqual(plan.blocks, [{ at: 0, from: 0, to: 1 }, { at: 100, from: 1, to: 3 }, { at: 200, from: 3, to: 3 }].slice(0, 2));
  assert.deepEqual(plan.listed, [{ from: 0, to: 4 }, { from: 100, to: 112 }]);
  // The six bytes between b and c are fewer than a row, and are on no row.
  assert.deepEqual(plan.undrawn(200), [{ from: 104, to: 110 }]);
  assert.equal(plan.draws(105), false);
  once(plan);
  const front = planFields([row("late", 64, 4)], { from: 0, to: 68 }, 16);
  assert.deepEqual(front.blocks, [{ at: 0, from: 0, to: 0 }, { at: 64, from: 0, to: 1 }]);
  assert.deepEqual(front.listed, [{ from: 64, to: 68 }]);
  once(front);
});

test("a long field whose bytes come before an earlier field's is on the address rows before that field", () => {
  const plan = planFields([row("b", 100, 4), row("a", 0, 100)], { from: 0, to: 104 }, 16);
  // Its bytes were more than a row with no field over them when `b` came.
  assert.deepEqual(plan.blocks, [{ at: 0, from: 0, to: 0 }, { at: 100, from: 0, to: 2 }]);
  assert.deepEqual(plan.listed, [{ from: 100, to: 104 }]);
  assert.deepEqual([plan.rows[1]?.shown, plan.rows[1]?.below, plan.rows[1]?.cut], [null, null, false]);
  once(plan);
});

test("a long field over bytes that a row already shows is cut, and draws none", () => {
  const plan = planFields([row("a", 0, 4), row("again", 2, 60), row("c", 62, 2)], { from: 0, to: 64 }, 16);
  assert.equal(plan.rows[1]?.cut, true);
  assert.deepEqual(plan.listed, [{ from: 0, to: 4 }, { from: 62, to: 64 }]);
  once(plan);
});

test("a gap and a short field after a long one, in a structure cut at the end of the file", () => {
  const plan = planFields([row("a", 10, 2), gap(12, 40), row("b", 52, 3), row("past", 60, 8)], { from: 10, to: 55 }, 8);
  assert.deepEqual(plan.rows.map((r) => r.item.key), ["r:a", "gap:@12", "r:b"]);
  assert.deepEqual(plan.blocks, [{ at: 10, from: 0, to: 2 }, { at: 52, from: 2, to: 3 }]);
  once(plan);
});

test("a structure none of whose items has bytes in it has no rows", () => {
  const plan = planFields([row("elsewhere", 500, 4), row("worked out", 0, 0)], { from: 0, to: 100 }, 16);
  assert.equal(plan.rows.length, 0);
  assert.deepEqual(planFields([], { from: 0, to: 100 }, 16).rows, []);
});

test("at random, every byte is drawn once", () => {
  let seed = 12345;
  const rand = (n: number): number => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed % n;
  };
  for (let round = 0; round < 300; round++) {
    const bpr = [4, 8, 16, 32][rand(4)] as number;
    const from = rand(50);
    const items: Item[] = [];
    let at = from;
    for (let i = 0, n = 1 + rand(30); i < n; i++) {
      // Now and then bytes that nothing covers, a few or many.
      if (rand(5) === 0) at += rand(3) === 0 ? bpr + 1 + rand(100) : 1 + rand(bpr);
      const size = rand(6) === 0 ? bpr + 1 + rand(300) : 1 + rand(bpr);
      items.push(rand(8) === 0 ? gap(at, size) : row(`f${i}`, at, size));
      at += size;
    }
    // Sometimes two of them the other way round.
    if (items.length > 2 && rand(3) === 0) {
      const i = rand(items.length - 1);
      [items[i], items[i + 1]] = [items[i + 1] as Item, items[i] as Item];
    }
    once(planFields(items, { from, to: at + rand(3) * rand(40) }, bpr));
  }
});
