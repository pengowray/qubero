// How many bytes of the file each character of a line of UTF-8 takes, where
// some of the bytes are not UTF-8.
import { test } from "node:test";
import assert from "node:assert/strict";
import { utf8Widths } from "../src/utf8widths.ts";

const decode = (bytes: Uint8Array): string => new TextDecoder("utf-8", { ignoreBOM: true }).decode(bytes);

test("text that is UTF-8 has the widths of its characters", () => {
  assert.deepEqual(utf8Widths(new TextEncoder().encode("aé€\ufffd🙂\ufeff")), [1, 2, 3, 3, 4, 3]);
  assert.deepEqual(utf8Widths(new Uint8Array()), []);
});

test("bytes that are not UTF-8 are one to three to a character", () => {
  const cases: [number[], number[]][] = [
    [[0xff, 0xfe], [1, 1]],
    [[0x80, 0xbf, 0x41], [1, 1, 1]],
    // Characters cut short: the bytes that could have begun one go together.
    [[0xe2, 0x82, 0x41], [2, 1]],
    [[0xf0, 0x9f, 0x92, 0x41], [3, 1]],
    [[0xf0, 0x9f, 0x92], [3]],
    [[0xc3], [1]],
    // Longer than they need be, surrogates, and past the last code point.
    [[0xc0, 0xaf], [1, 1]],
    [[0xe0, 0x80, 0x80], [1, 1, 1]],
    [[0xed, 0xa0, 0x80], [1, 1, 1]],
    [[0xf0, 0x80, 0x80, 0x80], [1, 1, 1, 1]],
    [[0xf4, 0x90, 0x80, 0x80], [1, 1, 1, 1]],
    [[0xf5, 0x80], [1, 1]],
  ];
  for (const [bytes, widths] of cases) assert.deepEqual(utf8Widths(Uint8Array.from(bytes)), widths, bytes.map((b) => b.toString(16)).join(" "));
});

test("each character is what its own bytes read as", () => {
  // Bytes that start, carry on and spoil sequences, more often than chance.
  const pool = [0x41, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc2, 0xdf, 0xe0, 0xe2, 0xed, 0xef, 0xf0, 0xf1, 0xf4, 0xf5, 0xff, 0xbd];
  let seed = 7;
  const next = (n: number): number => (seed = (seed * 48271) % 2147483647) % n;
  for (let round = 0; round < 4000; round++) {
    const bytes = Uint8Array.from({ length: 1 + next(12) }, () => pool[next(pool.length)] ?? 0);
    const widths = utf8Widths(bytes);
    let at = 0;
    const cells = widths.map((w) => decode(bytes.subarray(at, (at += w))));
    assert.equal(at, bytes.length);
    assert.deepEqual(cells, [...decode(bytes)], [...bytes].map((b) => b.toString(16)).join(" "));
  }
});
