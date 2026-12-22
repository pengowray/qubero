// Bytes of a tab that cannot be made, as the views that draw or read bytes
// treat them: marked where bytes are drawn, refused where a value is read.

import { test } from "node:test";
import assert from "node:assert/strict";
import { byteHex, masked, reaches, rowSizeText, settled, shownValue, stretchAt, unreadKinds, unreadText, unreadTitle, unreadableError } from "../src/unreadable.ts";
import { hexMarked } from "../src/hexcell.ts";
import { STRINGSVIEW, TEXTVIEW } from "../src/strings.ts";

const bad = { at: 100, len: 50, why: "blocks[2].compressed unpacks to 49 bytes, not the 50 the file says" };

test("a stretch reaches the bytes it overlaps and no others", () => {
  assert.equal(reaches(bad, 99, 1), false);
  assert.equal(reaches(bad, 99, 2), true);
  assert.equal(reaches(bad, 149, 1), true);
  assert.equal(reaches(bad, 150, 10), false);
  assert.equal(reaches(bad, 120, 0), false);
  assert.equal(reaches(null, 0, 1000), false);
  assert.equal(reaches(undefined, 0, 1000), false);
});

test("the text view finds the stretch under a character, wide ones included", () => {
  const other = { at: 300, len: 10, why: "another part" };
  assert.equal(stretchAt([bad, other], 98, 2), undefined);
  assert.equal(stretchAt([bad, other], 99, 2)?.why, bad.why);
  assert.equal(stretchAt([bad, other], 305, 1)?.why, "another part");
  assert.equal(stretchAt([], 120, 1), undefined);
});

test("the byte dump writes no byte of a stretch as the zero the read gave", () => {
  const bytes = new Uint8Array([0x41, 0x42, 0, 0, 0x43]);
  // Bytes 98 to 102, of which 100 and 101 cannot be made.
  assert.equal(hexMarked(bytes, 98, { at: 100, len: 2 }), "41 42 ?? ?? 43");
  assert.equal(hexMarked(bytes, 98, null), "41 42 00 00 43");
  assert.deepEqual([...masked(bytes, 98, { at: 100, len: 2 }, 0x20)], [0x41, 0x42, 0x20, 0x20, 0x43]);
  assert.equal(masked(bytes, 98, null, 0x20), bytes);
});

test("the report writes each byte as its digits, ?? where it cannot be made, and ·· while it loads", () => {
  const bytes = new Uint8Array([0x41, 0, 0x42]);
  const lost = { bytes, complete: false, unreadable: { at: 11, len: 1, why: bad.why } };
  assert.deepEqual([10, 11, 12].map((at) => byteHex(lost, 10, at)), ["41", "??", "42"]);
  assert.deepEqual([10, 11].map((at) => byteHex({ bytes, complete: false }, 10, at)), ["··", "··"]);
  assert.equal(byteHex({ bytes, complete: true, unreadable: null }, 10, 12), "42");
  // A read short only for bytes that cannot be made waits for nothing.
  assert.equal(settled(lost), true);
  assert.equal(settled({ complete: false }), false);
});

test("the report writes ?? over every stretch a read covers, each with its own reason", () => {
  // Two blocks missing from a dump on one screenful, for different reasons.
  const bytes = new Uint8Array(6);
  const first = { at: 11, len: 1, why: "missing from the file" };
  const second = { at: 13, len: 2, why: "couldn't decode json.blocks.5 (odd number of hex digits: 31)" };
  const read = { bytes, complete: false, unreadable: first, unreadables: [first, second] };
  assert.deepEqual([10, 11, 12, 13, 14, 15].map((at) => byteHex(read, 10, at)), ["00", "??", "00", "??", "??", "00"]);
  assert.equal(stretchAt(read.unreadables, 14, 1)?.why, second.why);
});

test("a read whose bytes cannot be made is opened as an error naming the part", () => {
  assert.equal(unreadableError({ unreadable: null }), null);
  assert.equal(unreadableError({}), null);
  assert.equal(unreadableError({ unreadable: bad })?.message, `Couldn't open these bytes: some are unreadable (${bad.why}).`);
});

test("the strings view and the text view say what they did with the bytes", () => {
  assert.equal(STRINGSVIEW.statusUnreadable(65_281, bad.why), `63.8 KiB unreadable, not scanned: ${bad.why}`);
  assert.equal(TEXTVIEW.lineUnreadable("packed"), "unpacking failed");
  assert.equal(TEXTVIEW.lineUnreadable("missing"), "missing bytes");
  assert.equal(TEXTVIEW.lineUnreadable("unknown"), "unknown bytes");
  assert.equal(TEXTVIEW.copyUnreadable(bad.why), `Couldn't copy: the selection includes unreadable bytes (${bad.why}).`);
});

test("a line of text has one mark for each kind of reason, with that kind's reasons", () => {
  const missing = { at: 0, len: 16, why: "missing from the file", state: "missing" } as const;
  const short = { at: 20, len: 4, why: "missing from the file: json.blocks.1 gives 12 of the 16 bytes", state: "missing" } as const;
  const unknown = { at: 30, len: 6, why: "unknown: the file has \"-\" in place of hex digits", state: "unknown" } as const;
  assert.deepEqual(unreadKinds([missing, unknown, { ...missing, at: 40 }, short]), [
    { state: "missing", why: `${missing.why}\n${short.why}` },
    { state: "unknown", why: unknown.why },
  ]);
  assert.deepEqual(unreadKinds([bad]), [{ state: "packed", why: bad.why }]);
  assert.deepEqual(unreadKinds([]), []);
});

test("a field with no value says how many of its bytes cannot be read", () => {
  const node = (bits: number, of: number, state: "unknown" | "missing") => ({ value: "", unread: { bits, of, state, why: "because" } });
  assert.equal(shownValue(node(48, 48, "unknown")), "6 bytes unknown");
  assert.equal(shownValue(node(8, 128, "missing")), "1 of 16 bytes missing");
  assert.equal(shownValue(node(0, 0, "missing")), "depends on missing bytes");
  assert.equal(unreadTitle(node(48, 48, "unknown")), "6 bytes unknown\nbecause");
  // A folded JSON string has both, and an ordinary field has its value.
  assert.equal(shownValue({ ...node(8, 128, "unknown"), value: "?? 01" }), "?? 01");
  assert.equal(shownValue({ value: "7" }), "7");
  assert.equal(unreadText({}), null);
});

test("a structure with an unknown length in it has the most it can be as its size", () => {
  const unread = { bits: 8, of: 40, state: "missing", why: "because" } as const;
  assert.equal(rowSizeText({ size_bits: 40, composite: true, unread }), "up to 5 bytes");
  assert.equal(rowSizeText({ size_bits: 40, composite: false, unread }), "5 bytes");
  assert.equal(rowSizeText({ size_bits: 40, composite: true }), "5 bytes");
});
