// Which byte is which after an edit, checked against a document kept as a list
// of bytes that each have a number of their own.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { HexHeading } from "../src/computedfields.ts";
import { EditMap, movedHeadings, Runs } from "../src/editmap.ts";
import { Levels, Zones } from "../src/hexzoom.ts";

const head = (key: string, from: number, size: number): HexHeading => ({ key, section: 0, level: 0, path: [0], name: key, offsetBits: from * 8, sizeBits: size * 8, color: "" });

/** The runs of a document whose bytes are given as the source of each: the
 *  original's as they are, and what was added from -1 down. */
function runsOf(bytes: readonly number[]): Runs {
  const flat: number[] = [];
  let from = 0;
  for (let i = 1; i <= bytes.length; i++) {
    const a = bytes[i - 1] as number;
    const step = a < 0 ? -1 : 1;
    if (i < bytes.length && bytes[i] === a + step && (bytes[i] as number) < 0 === a < 0) continue;
    const first = bytes[from] as number;
    flat.push(first < 0 ? 1 : 0, from, first < 0 ? -1 - first : first, i - from);
    from = i;
  }
  return new Runs(flat);
}

test("a byte is followed through deletes, inserts and overwrites, and back again", () => {
  let seed = 11;
  const rnd = (n: number): number => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) >> 8) % n;
  for (let round = 0; round < 300; round++) {
    const start = Array.from({ length: 1 + rnd(60) }, (_, i) => i);
    let now = [...start];
    let added = 0;
    for (let k = rnd(6); k >= 0; k--) {
      const at = rnd(now.length + 1);
      const n = rnd(12);
      const put = Array.from({ length: rnd(3) === 0 ? 0 : rnd(8) }, () => -1 - added++);
      now = [...now.slice(0, at), ...put, ...now.slice(at + (rnd(2) === 0 ? n : 0))];
    }
    for (const [a, b] of [[start, now], [now, start]] as const) {
      const before = runsOf(a);
      const after = runsOf(b);
      const map = new EditMap(before, after);
      assert.equal(after.bytes, b.length);
      for (const [i, id] of a.entries()) {
        assert.equal(before.idOf(i), id);
        const to = b.indexOf(id);
        assert.equal(map.at(i), to >= 0 ? to : a.length === b.length ? i : null, `byte ${i}`);
      }
      if (a.length !== b.length) for (let i = 0; i <= a.length; i++) {
        const next = a.slice(i).find((id) => b.includes(id));
        assert.equal(map.end(i), next === undefined ? b.length : b.indexOf(next), `the end at ${i}`);
      }
      assert.equal(map.still, a.length === b.length && a.every((id, i) => !b.includes(id) || b[i] === id));
    }
  }
});

test("headings move with their bytes, and one whose first byte is gone is left out", () => {
  const was = [head("a", 0, 10), head("b", 10, 20), head("c", 30, 10)];
  const runs = Runs.whole(40);
  const at = (hs: readonly HexHeading[]) => hs.map((h) => [h.key, h.offsetBits / 8, h.sizeBits / 8]);
  assert.deepEqual(at(movedHeadings(was, new EditMap(runs, new Runs([0, 0, 10, 30])))), [["b", 0, 20], ["c", 20, 10]]);
  // Five bytes out of the middle of b, and three put in there.
  assert.deepEqual(at(movedHeadings(was, new EditMap(runs, new Runs([0, 0, 0, 15, 0, 15, 20, 20])))), [["a", 0, 10], ["b", 10, 15], ["c", 25, 10]]);
  assert.deepEqual(at(movedHeadings(was, new EditMap(runs, new Runs([0, 0, 0, 15, 1, 15, 0, 3, 0, 18, 15, 25])))), [["a", 0, 10], ["b", 10, 23], ["c", 33, 10]]);
  assert.equal(movedHeadings(was, new EditMap(runs, new Runs([0, 0, 0, 12, 1, 12, 0, 1, 0, 13, 13, 27]))), was, "typing over a byte moves nothing");
});

test("a run that starts inside a byte moves what is after it by the change in length", () => {
  const map = new EditMap(Runs.whole(40), new Runs([0, 0, 0, 10, 2, 10, 0, 31]));
  assert.deepEqual([map.at(5), map.at(20), map.still], [5, 21, false]);
});

test("a structure is the same one after an edit in front of it, and when its first byte is typed over", () => {
  const zones = (from: number, runs: Runs): Zones => new Zones([head("x", 0, from), head("y", from, 20)], from + 20, (b) => runs.idOf(b));
  const l = new Levels();
  const start = Runs.whole(30);
  const first = zones(10, start);
  l.outAll([first.parts[1] as (typeof first.parts)[number]]);
  const cut = new Runs([0, 0, 4, 26]);
  assert.deepEqual(zones(6, cut).shut((z) => l.isShut(z)).map((s) => [s.from, s.to]), [[6, Infinity]]);
  const typed = new Runs([0, 0, 0, 10, 1, 10, 0, 1, 0, 11, 11, 19]);
  assert.deepEqual(zones(10, typed).shut((z) => l.isShut(z)), []);
  l.renamed(first.parts[1] as (typeof first.parts)[number], typed.idOf(10) * 2);
  const over = zones(10, typed);
  assert.equal(over.shut((z) => l.isShut(z)).length, 1);
  assert.equal(zones(10, start).shut((z) => l.isShut(z)).length, 1, "and again once that is undone");
  l.inAll([over.parts[1] as (typeof over.parts)[number]], []);
  assert.equal(zones(10, start).shut((z) => l.isShut(z)).length, 0, "opened under one name it is open under both");
});

test("a closed stretch knows where the bytes after it and its closed neighbours start", () => {
  const z = new Zones([head("a", 0, 10), head("b", 10, 10), head("c", 20, 10), head("d", 30, 10), head("e", 40, 10)], 50);
  assert.deepEqual(z.shut((x) => x.head.key !== "c").map((s) => s.past), [20, 20, Infinity, Infinity]);
});
