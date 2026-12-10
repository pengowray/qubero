// The step between axis ticks in hex and in decimal (`viz/axis.ts`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { tickStep } from "../src/viz/axis.ts";

test("in hex the step is a power of two", () => {
  assert.equal(tickStep(0x10000, 8, false), 0x2000);
  assert.equal(tickStep(100, 8, false), 16);
  assert.equal(tickStep(1, 8, false), 1);
});

test("in decimal the step is 1, 2 or 5 times a power of ten", () => {
  assert.equal(tickStep(65536, 8, true), 10000);
  assert.equal(tickStep(100, 8, true), 20);
  assert.equal(tickStep(919304, 6, true), 200000);
  assert.equal(tickStep(30, 8, true), 5);
  assert.equal(tickStep(1, 8, true), 1);
  assert.equal(tickStep(50, 0, true), 50);
});
