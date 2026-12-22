// Moving apart the arrows ELK drew on top of each other. The numbers in the
// first test are the ones ELK gave for the Frame box of the WAV diagram, where
// 21 arrows from one field to another field of the same box came back on one
// line.

import { test } from "node:test";
import assert from "node:assert/strict";

import { arrowsNear, separate, type Box, type Path, type Pt } from "../src/arrowpaths.ts";

const at = (...pts: [number, number][]): Path => ({ pts: pts.map(([x, y]) => ({ x, y })) });

type Piece = { owner: number; across: boolean; at: number; lo: number; hi: number };

function pieces(routes: readonly Path[]): Piece[] {
  return routes.flatMap((r, owner) =>
    r.pts.slice(1).map((b, i) => {
      const a = r.pts[i] as Pt;
      const across = Math.abs(a.y - b.y) < 0.5;
      return across
        ? { owner, across, at: a.y, lo: Math.min(a.x, b.x), hi: Math.max(a.x, b.x) }
        : { owner, across, at: a.x, lo: Math.min(a.y, b.y), hi: Math.max(a.y, b.y) };
    }),
  );
}

/** The smallest gap between two arrows running side by side for more than
 *  `run` units. Infinity when no two do. */
function closest(routes: readonly Path[], run = 14): number {
  const all = pieces(routes);
  let least = Infinity;
  for (const [i, a] of all.entries()) {
    for (const b of all.slice(i + 1)) {
      if (a.owner === b.owner || a.across !== b.across) continue;
      if (Math.min(a.hi, b.hi) - Math.max(a.lo, b.lo) <= run) continue;
      least = Math.min(least, Math.abs(a.at - b.at));
    }
  }
  return least;
}

/** Every piece is still level or upright. */
function assertSquare(routes: readonly Path[]): void {
  for (const r of routes) {
    for (const [i, b] of r.pts.slice(1).entries()) {
      const a = r.pts[i] as Pt;
      assert.ok(a.x === b.x || a.y === b.y, `a slanted piece: ${JSON.stringify([a, b])}`);
    }
  }
}

/** The arrow still sets off to the right and arrives going right. */
function assertEnds(routes: readonly Path[]): void {
  for (const [i, r] of routes.entries()) {
    const [first, second] = r.pts as [Pt, Pt];
    const [before, last] = r.pts.slice(-2) as [Pt, Pt];
    assert.ok(second.x > first.x, `arrow ${i} sets off backwards: ${JSON.stringify([first, second])}`);
    assert.ok(last.x > before.x, `arrow ${i} arrives backwards: ${JSON.stringify([before, last])}`);
  }
}

const FRAME: Box = { x: 3803, y: 3704.5, w: 510.5, h: 420 };

/** Arrows out of the right of Frame, over the top and back in at the left, all
 *  on the same line. */
function loops(n: number): Path[] {
  return Array.from({ length: n }, (_, i) => {
    const from = 3737 + i * 6;
    const to = 3745 + i * 17;
    return at([4314.5, from], [4324.5, from], [4324.5, 3694.5], [3793, 3694.5], [3793, to], [3803, to]);
  });
}

test("21 arrows on one line each get a line of their own", () => {
  const routes = loops(21);
  separate(routes, [FRAME]);
  assertSquare(routes);
  const gap = closest(routes);
  assert.ok(gap >= 4, `two arrows run ${gap} apart`);
});

test("moving an arrow does not turn its first or last piece round", () => {
  const routes = loops(21);
  const ends = routes.map((r) => [r.pts[0], r.pts[r.pts.length - 1]].map((p) => ({ ...(p as Pt) })));
  separate(routes, [FRAME]);
  assertEnds(routes);
  assert.deepEqual(routes.map((r) => [r.pts[0], r.pts[r.pts.length - 1]]), ends, "an end left its row");
});

test("an arrow is not moved onto another line ELK had already drawn", () => {
  // Two on y 100, and one of the places the second could move to is taken.
  const routes = [
    at([0, 10], [20, 10], [20, 100], [300, 100], [300, 40], [320, 40]),
    at([0, 20], [30, 20], [30, 100], [310, 100], [310, 50], [320, 50]),
    at([0, 30], [40, 30], [40, 104], [290, 104], [290, 60], [320, 60]),
  ];
  separate(routes, []);
  const gap = closest(routes);
  assert.ok(gap >= 4, `two arrows run ${gap} apart`);
});

test("an arrow is not moved across a box it was drawn beside", () => {
  // Six arrows running just under a box that none of them belongs to.
  const box: Box = { x: 100, y: 0, w: 400, h: 90 };
  const routes = Array.from({ length: 6 }, (_, i) =>
    at([0, 200 + i * 10], [20 + i * 5, 200 + i * 10], [20 + i * 5, 95], [560 + i * 5, 95], [560 + i * 5, 200 + i * 10], [640, 200 + i * 10]),
  );
  separate(routes, [box]);
  assert.ok(closest(routes) >= 4, `two arrows run ${closest(routes)} apart`);
  for (const p of pieces(routes)) {
    if (p.across && p.lo < box.x + box.w && p.hi > box.x) {
      assert.ok(p.at >= box.y + box.h, `an arrow runs at y ${p.at}, through a box that ends at ${box.y + box.h}`);
    }
  }
});

test("a middle piece moves off the first piece of another arrow", () => {
  const routes = [
    // Leaves its row at y 50 and runs a long way before it turns.
    at([0, 50], [400, 50], [400, 120], [420, 120]),
    // Runs along y 50 in the middle, on its way somewhere else.
    at([0, 200], [100, 200], [100, 50], [300, 50], [300, 260], [420, 260]),
  ];
  separate(routes, []);
  assertSquare(routes);
  assert.deepEqual(routes[0], at([0, 50], [400, 50], [400, 120], [420, 120]));
  assert.ok(closest(routes) >= 4, `two arrows run ${closest(routes)} apart`);
});

test("arrows that share no line are left exactly where ELK put them", () => {
  const make = (): Path[] => [
    at([0, 10], [20, 10], [20, 100], [300, 100], [300, 40], [320, 40]),
    at([0, 20], [30, 20], [30, 110], [310, 110], [310, 50], [320, 50]),
    // On the same y as the first, but further along.
    at([400, 10], [420, 10], [420, 100], [700, 100], [700, 40], [720, 40]),
    at([0, 400], [50, 400]),
  ];
  const routes = make();
  separate(routes, []);
  assert.deepEqual(routes, make());
});

test("with no room to move, an arrow stays where ELK put it", () => {
  // Two uprights in a gap so narrow that either move turns an end round.
  const make = (): Path[] => [
    at([100, 10], [103, 10], [103, 80], [106, 80]),
    at([100, 30], [103, 30], [103, 90], [106, 90]),
  ];
  const routes = make();
  separate(routes, [{ x: 0, y: 0, w: 100, h: 100 }, { x: 106, y: 0, w: 100, h: 100 }]);
  assertSquare(routes);
  assertEnds(routes);
  assert.deepEqual(routes, make());
});

test("an arrow that leaves at the height another arrives at turns before it", () => {
  // From the LEGIC tag diagram. Four leave the row at y 687, one arrives at the
  // row at y 687 in the next column, and ELK turned all five at x 1736.5.
  const routes = [
    at([1586.5, 687], [1736.5, 687], [1736.5, 774], [1836.5, 774]),
    at([1586.5, 687], [1736.5, 687], [1736.5, 791.5], [1836.5, 791.5]),
    at([1586.5, 687], [1736.5, 687], [1736.5, 809], [1836.5, 809]),
    at([1586.5, 687], [1736.5, 687], [1736.5, 826.5], [1836.5, 826.5]),
    at([1586.5, 704.5], [1736.5, 704.5], [1736.5, 687], [1836.5, 687]),
  ];
  separate(routes, []);
  assertSquare(routes);
  assertEnds(routes);
  const arrives = routes[4]?.pts[2] as Pt;
  for (const r of routes.slice(0, 4)) {
    const leaves = r.pts[1] as Pt;
    assert.ok(leaves.x < arrives.x, `one turns at ${leaves.x}, past ${arrives.x} where the other comes in`);
  }
});

test("a point is on the nearest arrow, and on every arrow that shares the line there", () => {
  const routes = [at([0, 0], [50, 0], [50, 40], [100, 40]), at([0, 10], [60, 10], [60, 40], [100, 40]), at([0, 80], [100, 80])];
  assert.deepEqual(arrowsNear(routes, { x: 20, y: 3 }, 5), [0]);
  assert.deepEqual(arrowsNear(routes, { x: 20, y: 8 }, 5), [1]);
  assert.deepEqual(arrowsNear(routes, { x: 80, y: 42 }, 5), [0, 1]);
  assert.deepEqual(arrowsNear(routes, { x: 20, y: 60 }, 5), []);
  assert.deepEqual(arrowsNear(routes, { x: 103, y: 80 }, 5), [2]);
  assert.deepEqual(arrowsNear([], { x: 0, y: 0 }, 5), []);
});
