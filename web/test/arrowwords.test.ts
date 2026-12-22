// Where the word beside each arrow goes: near the arrow's end, clear of the
// boxes, which are drawn over it, and clear of the other words.

import { test } from "node:test";
import assert from "node:assert/strict";

import { placeWords, type Box, type Word } from "../src/arrowpaths.ts";

/** A word 30 wide and 10 high, on an arrow whose last run is level and ends on
 *  the left edge of a box at x = 200. */
const word = (from: number, y: number, to = 200): Word => ({ from: { x: from, y }, to: { x: to, y }, w: 30, h: 10, drop: 2 });
const BOX: Box = { x: 200, y: 0, w: 100, h: 300 };

const rect = (w: Word, at: { x: number; y: number }) => ({ x: at.x - w.w / 2, y: at.y + w.drop - w.h, w: w.w, h: w.h });
const meet = (a: Box, b: Box): boolean => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

test("on a long run the word is over the middle of it", () => {
  const [at] = placeWords([word(100, 150)], [BOX]);
  assert.deepEqual(at, { x: 150, y: 147 });
});

test("on a run shorter than the word, the word ends before the box", () => {
  const w = word(185, 150);
  const [at] = placeWords([w], [BOX]);
  assert(at);
  assert(!meet(rect(w, at), BOX));
  assert.equal(at.y, 147, "still beside its own arrow");
  assert(at.x + 15 > 190, "and no further from the box than it has to be");
});

test("two words in the same place are put one above the other", () => {
  const words = [word(100, 150), word(100, 150)];
  const [a, b] = placeWords(words, [BOX]);
  assert(a && b);
  assert(!meet(rect(word(100, 150), a), rect(word(100, 150), b)));
});

test("a word moved up does not go behind another box", () => {
  const above: Box = { x: 100, y: 100, w: 90, h: 38 };
  const w = word(100, 150);
  const places = placeWords([w, w], [BOX, above]);
  for (const at of places) if (at !== null) assert(!meet(rect(w, at), above));
  assert(places[0]);
});

test("a word with no room anywhere near is left out", () => {
  const w = word(185, 150);
  const [at] = placeWords([w], [BOX, { x: 0, y: 0, w: 199, h: 300 }]);
  assert.equal(at, null);
});
