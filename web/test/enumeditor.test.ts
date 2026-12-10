// The inspector's enum editor, the parts that need no page: how the value
// reads, what the filter keeps, and what the Other number box writes.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ENUM_OPEN_MAX, casesKey, enumNote, enumNumber, enumValueText, filterCases, otherNumber } from "../src/enumeditor.ts";
import type { EnumInfo } from "../src/doc.ts";

const OPCODES: EnumInfo = {
  kind: "enum",
  name: "Opcode",
  cases: [
    { value: 0x28, name: "MARK" },
    { value: 0x4b, name: "BININT1" },
    { value: 0x8c, name: "SHORT_BINUNICODE" },
    { value: 0x94, name: "MEMOIZE" },
  ],
  current: 0x8c,
  named: "",
  hex: true,
};

const ELF_TYPE: EnumInfo = {
  kind: "enum",
  name: "ObjectType",
  cases: [
    { value: 0, name: "none" },
    { value: 2, name: "executable" },
    { value: 3, name: "shared object" },
  ],
  current: 2,
  named: "",
  hex: false,
};

test("the value reads as its name and then its number, in the enum's own base", () => {
  assert.equal(enumValueText(OPCODES), "SHORT_BINUNICODE 0x8c");
  assert.equal(enumValueText(ELF_TYPE), "executable 2");
  assert.equal(enumNote(OPCODES), null);
});

test("a value the format does not define reads as its number, with today's message", () => {
  assert.equal(enumValueText({ ...ELF_TYPE, current: 65024 }), "65024");
  assert.equal(enumNote({ ...ELF_TYPE, current: 65024 }), "65024 is not a defined value.");
  assert.equal(enumNote({ ...OPCODES, current: 0xfa }), "0xfa is not a defined value.");
  // Named by a counted run rather than by the list.
  const counted = { ...ELF_TYPE, current: 70, named: "processor-specific 6" };
  assert.equal(enumValueText(counted), "processor-specific 6 70");
  assert.equal(enumNote(counted), "70 is processor-specific 6.");
});

test("a negative number in a hex enum is written in decimal", () => {
  assert.equal(enumNumber(-1, true), "-1");
  assert.equal(enumNumber(255, true), "0xff");
});

test("the filter finds a name by any part of it, and a number in either base", () => {
  const names = (q: string): string[] => filterCases(OPCODES.cases, q).map((c) => c.name);
  assert.deepEqual(names(""), ["MARK", "BININT1", "SHORT_BINUNICODE", "MEMOIZE"]);
  assert.deepEqual(names("bin"), ["BININT1", "SHORT_BINUNICODE"]);
  assert.deepEqual(names("0x8c"), ["SHORT_BINUNICODE"]);
  assert.deepEqual(names("8c"), ["SHORT_BINUNICODE"]);
  assert.deepEqual(names("140"), ["SHORT_BINUNICODE"]);
  assert.deepEqual(names("zzz"), []);
});

test("Other number writes decimal, turning a 0x number into it", () => {
  assert.equal(otherNumber(" 0x1234 "), "4660");
  assert.equal(otherNumber("250"), "250");
  assert.equal(otherNumber("-0x10"), "-16");
  assert.equal(otherNumber(""), null);
  // Anything else goes through as typed, and the write says what is wrong.
  assert.equal(otherNumber("abc"), "abc");
});

test("a list of twelve values sits open; thirteen open from a button", () => {
  assert.equal(ENUM_OPEN_MAX, 12);
});

test("the cases key is the same for an equal list in a new array, and differs when a case does", () => {
  assert.equal(casesKey(OPCODES.cases.map((c) => ({ ...c }))), casesKey(OPCODES.cases));
  assert.notEqual(casesKey(OPCODES.cases.slice(1)), casesKey(OPCODES.cases));
  assert.notEqual(casesKey(OPCODES.cases.map((c) => (c.value === 0x8c ? { ...c, name: "X" } : c))), casesKey(OPCODES.cases));
});
