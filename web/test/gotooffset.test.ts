// Reading the go-to box in hex and in decimal (`gotooffset.ts`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { parseGotoOffset } from "../src/gotooffset.ts";
import { setAddressBase, setHexDigitStyle } from "../src/format.ts";

const SIZE = 0x200000000;

const at = (text: string, base: "hex" | "dec", size = SIZE): number => {
  const r = parseGotoOffset(text, base, size);
  assert.ok(r.ok, `${text} in ${base}: ${r.ok ? "" : r.message}`);
  return r.byte;
};
const error = (text: string, base: "hex" | "dec", size = SIZE): string => {
  const r = parseGotoOffset(text, base, size);
  assert.ok(!r.ok, `${text} in ${base} was read as ${r.ok ? r.byte : ""}`);
  return r.message;
};

test("with hex chosen, plain digits are hex", () => {
  assert.equal(at("2000", "hex"), 0x2000);
  assert.equal(at("0x2000", "hex"), 0x2000);
  assert.equal(at("  @0x40 ", "hex"), 0x40);
  // What the grouped styles put on screen reads back.
  assert.equal(at("4000_a002", "hex"), 0x4000a002);
  assert.equal(at("@0x1_4000_a002", "hex"), 0x14000a002);
  assert.equal(at("0xE:0707", "hex"), 0xe0707);
  assert.equal(at("1:4000:A002", "hex"), 0x14000a002);
});

test("with decimal chosen, plain digits are decimal and 0x is still hex", () => {
  assert.equal(at("8192", "dec"), 8192);
  assert.equal(at("8,192", "dec"), 8192);
  assert.equal(at("@5,368,750,082", "dec"), 0x14000a002);
  assert.equal(at("0x2000", "dec"), 0x2000);
  assert.equal(at("0xe_0707", "dec"), 0xe0707);
  assert.equal(at("0", "dec", 0), 0);
});

test("what cannot be read says why", () => {
  assert.equal(error("zz", "hex"), "Not a hex offset: zz");
  assert.equal(error("40::00", "hex"), "Not a hex offset: 40::00");
  assert.equal(error("_40", "hex"), "Not a hex offset: _40");
  assert.equal(error("0xg", "dec"), "Not a hex offset: 0xg");
  assert.equal(error("1f", "dec"), "Not a decimal offset: 1f. For hex, type 0x1f");
  assert.equal(error("8,19,2", "dec"), "Not a decimal offset: 8,19,2");
  assert.equal(error("-3", "dec"), "Not a decimal offset: -3");
  // A group after a separator is four digits, as the screen writes it.
  assert.equal(error("E:707", "hex"), "Not a hex offset: E:707");
  assert.equal(error("1:2:3", "hex"), "Not a hex offset: 1:2:3");
  assert.equal(error("1:00000:2", "hex"), "Not a hex offset: 1:00000:2");
  assert.equal(error("12345_6789", "hex"), "Not a hex offset: 12345_6789");
});

test("an offset past the end says where it is and how long the file is", () => {
  try {
    setAddressBase("hex");
    assert.equal(error("2000", "hex", 8192), "Past the end of the file: @0x2000. The file is 8,192 bytes.");
    assert.equal(at("1fff", "hex", 8192), 0x1fff);
    setHexDigitStyle("colon");
    assert.equal(error("0xe0707", "hex", 8192), "Past the end of the file: @0xE:0707. The file is 8,192 bytes.");
    setAddressBase("dec");
    assert.equal(error("8,192", "dec", 8192), "Past the end of the file: @8,192. The file is 8,192 bytes.");
    assert.equal(error("5", "dec", 1), "Past the end of the file: @5. The file is 1 byte.");
  } finally {
    setAddressBase("hex");
    setHexDigitStyle("plain");
  }
});
