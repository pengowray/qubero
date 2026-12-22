// What the inspector says a checksum over bytes of the file covers. See
// web/src/coveredwhat.ts.

import { test } from "node:test";
import assert from "node:assert/strict";

import { coveredWhat } from "../src/coveredwhat.ts";

type Check = Parameters<typeof coveredWhat>[2];

function what(path: readonly number[], name: string, at: number, check: Partial<Check>): string | null {
  return coveredWhat(path, { name, offset_bits: at * 8 }, { over: null, place: null, blanked: null, stored_data: false, ...check });
}

test("a checksum at the top of the file covers everything before it only when it does", () => {
  const all = "everything before this checksum";
  assert.equal(what([4], "checksum", 900, { over: [0, 900] }), all, "a git index's SHA-1");
  assert.equal(what([3], "start_header_crc", 8, { over: [12, 20] }), null, "covers bytes after it");
  assert.equal(what([6], "next_header_crc", 28, { over: [132, 33] }), null, "covers bytes at the end of the file");
  assert.equal(what([4], "stream_flags_crc32", 8, { over: [6, 2] }), null, "covers the two bytes before it, not the magic");
  assert.equal(what([4], "crc", 900, { over: [0, 896] }), null, "stops short of the checksum");
  assert.equal(what([0], "crc", 900, { over: [0, 900], place: "outside" }), null, "covers bytes of another document");
});

test("a checksum in a record covers its header or its stored data", () => {
  assert.equal(what([0, 0, 10], "header_crc", 10, { over: [0, 10] }), "this header");
  assert.equal(what([0, 0, 7], "checksum", 148, { over: [0, 512], blanked: [148, 8, 32] }), "this header");
  assert.equal(what([0, 0, 7], "crc32", 14, { over: [40, 252], stored_data: true }), "this entry's stored data");
  assert.equal(what([1, 0, 3], "crc", 29, { over: [12, 17] }), null);
});
