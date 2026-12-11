// The words of the inspector's checksum rows. See CHECKED in web/src/strings.ts.

import { test } from "node:test";
import assert from "node:assert/strict";

import { CHECKED } from "../src/strings.ts";

test("the checksum row names what was summed when something says what it is", () => {
  assert.equal(CHECKED.of("CRC-32", "the stored data", "252 B"), "CRC-32 of the stored data · 252 B");
  assert.equal(CHECKED.of("CRC-32", "the stored data", null), "CRC-32 of the stored data");
  assert.equal(CHECKED.of("CRC-8", null, "31 B"), "CRC-8 · 31 B");
  assert.equal(CHECKED.of("CRC-8", null, null), "CRC-8");
});

test("a run in the document a tab came from names the document", () => {
  assert.equal(CHECKED.inDocument(CHECKED.range("0x10", "0x1f", "16 B"), "card.json"), "0x10 to 0x1f · 16 B in card.json");
});
