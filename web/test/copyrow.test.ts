// The inspector's row for a value the file has twice.

import { test } from "node:test";
import assert from "node:assert/strict";
import { copyRow, streamOf } from "../src/copyrow.ts";
import type { FieldCopy } from "../src/doc.ts";

const sak: FieldCopy = { state: "differs", name: "Card.SAK", in_json: true, path: [], in_file: [800, 816], value: "0x09" };

test("a copy that differs gives the other value and the result", () => {
  assert.deepEqual(copyRow(sak, "dump.json"), {
    label: "In the JSON",
    value: "0x09",
    result: "differs",
    differs: true,
    link: "Card.SAK",
    after: "",
    tip: "Go to Card.SAK in the dump.json tab",
    why: null,
  });
});

test("a copy in part of a longer value says which bytes", () => {
  const r = copyRow({ ...sak, state: "same", name: "SectorKeys.3.AccessConditions", part: "byte 4 of 4", value: "69" }, null);
  assert.deepEqual([r.link, r.result, r.differs, r.tip], ["SectorKeys.3.AccessConditions, byte 4 of 4", "same", false, "Go to SectorKeys.3.AccessConditions"]);
});

test("from the JSON, the bytes of the value are said beside the result", () => {
  const piece: FieldCopy = { state: "differs", name: "sectors[3].trailer.user_byte", part: "byte 4 of 4", in_json: false, path: [1, 0], value: "69", compared: "70" };
  const r = copyRow(piece, "memory");
  assert.deepEqual([r.value, r.result, r.link], ["69", "differs: decoded byte 4 of this string is 70", "sectors[3].trailer.user_byte"]);
  assert.equal(copyRow({ ...piece, state: "same" }, "memory").result, "same as decoded byte 4 of this string");
  const three = { ...piece, part: "bytes 1 to 3 of 4", value: "ff 07 80", compared: "ff 07 81" };
  assert.equal(copyRow(three, "memory").result, "differs: decoded bytes 1 to 3 of this string are ff 07 81");
});

test("the reason two were not compared is said once", () => {
  // About the field the link is to: one line, starting with the link.
  const empty = copyRow({ ...sak, state: "not_compared", name: "Card.UID", value: "", why: "Card.UID is empty" }, null);
  assert.deepEqual([empty.value, empty.result, empty.link, empty.after, empty.why], ["", "not compared", "Card.UID", " is empty", null]);
  // About the field the reader is on: a line of its own.
  const hole = copyRow({ ...sak, state: "not_compared", name: "SectorKeys.0.KeyA", value: "a0 a1", why: "key_a is missing from the file" }, null);
  assert.deepEqual([hole.value, hole.link, hole.why], ["a0 a1", "SectorKeys.0.KeyA", "key_a is missing from the file"]);
  // And from the JSON's side, where the link is to the memory.
  const back = copyRow({ ...sak, state: "not_compared", in_json: false, name: "sectors[0].manufacturer.uid", value: "01", why: "Card.UID is empty" }, "memory");
  assert.deepEqual([back.label, back.link, back.why], ["In tag memory", "sectors[0].manufacturer.uid", "Card.UID is empty"]);
});

test("a usual difference is said, with the reason, and has no mark", () => {
  const why = "Many NXP cards store the SAK in memory with 0x80 added, and answer readers without it.";
  const r = copyRow({ ...sak, state: "differs_as_usual", why }, null);
  assert.deepEqual([r.value, r.result, r.differs, r.link, r.after, r.why], ["0x09", "usual difference", false, "Card.SAK", "", why]);
  // Never joined to the link, whatever it starts with.
  assert.equal(copyRow({ ...sak, state: "differs_as_usual", why: "Card.SAK is" }, null).after, "");
});

test("a structure that differs gives its own bytes as well", () => {
  const bits: FieldCopy = { ...sak, name: "SectorKeys.1.AccessConditions", part: "bytes 1 to 3 of 4", value: "ff 07 81", compared: "ff 07 80" };
  assert.equal(copyRow(bits, null).result, "differs from ff 07 80 here");
  assert.equal(copyRow({ ...bits, state: "same" }, null).result, "same");
});

test("the stream a field is in is found from its path", () => {
  const space = (at: readonly number[]): number | null => (at[0] === 1 && at.length > 1 ? 3 : 0);
  assert.deepEqual(streamOf([1, 0, 1, 0, 2], space), [1]);
  assert.equal(streamOf([0, 2, 1], space), null);
  assert.equal(streamOf([1, 0], () => null), null);
});
