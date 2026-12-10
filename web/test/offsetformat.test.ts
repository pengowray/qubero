// How offsets are written in each style: hex plain, hex with underscores, hex
// with colons, and decimal (`format.ts`).

import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addressStyleKey,
  columnLabel,
  formatAddress,
  formatOffset,
  gutterText,
  gutterWidth,
  memoryAddressText,
  onAddressStyleChange,
  otherBaseDigits,
  positionValue,
  setAddressBase,
  setHexDigitStyle,
  type AddressBase,
  type HexDigitStyle,
} from "../src/format.ts";
/** A range as the listing writes one (`rangeText` in `listingdraw.ts`, which
 *  needs the wasm to load): first byte to last byte. */
const rangeText = (offsetBits: number, sizeBits: number, space: number): string =>
  `${formatAddress(offsetBits, space)} – ${formatAddress(offsetBits + sizeBits - 8, space)}`;

/** Run `f` in one style and put the default back after. */
function inStyle(base: AddressBase, style: HexDigitStyle, f: () => void): void {
  try {
    setAddressBase(base);
    setHexDigitStyle(style);
    f();
  } finally {
    setAddressBase("hex");
    setHexDigitStyle("plain");
  }
}

const B = (byte: number): number => byte * 8;

test("plain hex is today's form", () => {
  inStyle("hex", "plain", () => {
    assert.equal(formatOffset(0), "@0x0");
    assert.equal(formatOffset(B(0x2000)), "@0x2000");
    assert.equal(formatOffset(B(0xe0707)), "@0xe0707");
    assert.equal(formatOffset(B(0x14000a002)), "@0x14000a002");
    assert.equal(formatAddress(B(0x1c), 1), "@+0x1c");
    assert.equal(formatOffset(B(105) + 7), "@0x69+7b");
  });
});

test("underscores split hex longer than four digits into groups of four", () => {
  inStyle("hex", "underscore", () => {
    assert.equal(formatOffset(0), "@0x0");
    assert.equal(formatOffset(B(0x2000)), "@0x2000");
    assert.equal(formatOffset(B(0xe0707)), "@0xe_0707");
    assert.equal(formatOffset(B(0x14000a002)), "@0x1_4000_a002");
    assert.equal(formatAddress(B(0x14000a002), 1), "@+0x1_4000_a002");
    assert.equal(formatOffset(B(0xe0707) + 3), "@0xe_0707+3b");
  });
});

test("colons split hex into groups of four and write it in capitals", () => {
  inStyle("hex", "colon", () => {
    assert.equal(formatOffset(0), "@0x0");
    assert.equal(formatOffset(B(0x2000)), "@0x2000");
    assert.equal(formatOffset(B(0x1f)), "@0x1F");
    assert.equal(formatOffset(B(0xe0707)), "@0xE:0707");
    assert.equal(formatOffset(B(0x14000a002)), "@0x1:4000:A002");
    assert.equal(formatAddress(B(0x1c), 2), "@+0x1C");
    assert.equal(formatOffset(B(105) + 7), "@0x69+7b");
  });
});

test("decimal has en-US commas, and a bit inside a byte is the byte then the bit", () => {
  inStyle("dec", "colon", () => {
    assert.equal(formatOffset(0), "@0");
    assert.equal(formatOffset(B(0x2000)), "@8,192");
    assert.equal(formatOffset(B(0xe0707)), "@919,303");
    assert.equal(formatOffset(B(0x14000a002)), "@5,368,750,082");
    assert.equal(formatAddress(B(0x1c), 1), "@+28");
    assert.equal(formatOffset(B(105) + 7), "@105+7b");
  });
});

test("a range writes both ends in the chosen style", () => {
  inStyle("hex", "underscore", () => assert.equal(rangeText(B(0xe0700), B(16), 0), "@0xe_0700 – @0xe_070f"));
  inStyle("hex", "colon", () => assert.equal(rangeText(B(0xe0700), B(16), 0), "@0xE:0700 – @0xE:070F"));
  inStyle("dec", "plain", () => assert.equal(rangeText(B(8192), B(16), 0), "@8,192 – @8,207"));
});

test("the status bar's second number is the other base", () => {
  inStyle("hex", "plain", () => {
    assert.equal(otherBaseDigits(B(0x2000)), "8,192");
    assert.equal(otherBaseDigits(B(105) + 7), "105+7b");
  });
  inStyle("dec", "underscore", () => {
    assert.equal(otherBaseDigits(B(0x2000)), "0x2000");
    assert.equal(otherBaseDigits(B(0x14000a002)), "0x1_4000_a002");
  });
});

test("the gutter pads hex to whole groups and right-aligns decimal", () => {
  inStyle("hex", "plain", () => {
    assert.equal(gutterWidth(0x2000), 8);
    assert.equal(gutterText(0x2000, 8), "00002000");
    assert.equal(gutterWidth(0x14000a002), 9);
    assert.equal(gutterText(0x10, 9), "000000010");
  });
  inStyle("hex", "underscore", () => {
    assert.equal(gutterWidth(0x2000), 9);
    assert.equal(gutterText(0xe0700, 9), "000e_0700");
    assert.equal(gutterWidth(0x14000a002), 14);
    assert.equal(gutterText(0x14000a000, 14), "0001_4000_a000");
  });
  inStyle("hex", "colon", () => assert.equal(gutterText(0xe0700, gutterWidth(0xe0707)), "000E:0700"));
  inStyle("dec", "plain", () => {
    assert.equal(gutterWidth(919303), 7);
    assert.equal(gutterText(16, 7), "     16");
    assert.equal(gutterText(8192, 7), "  8,192");
  });
});

test("the column header is 00..0f in hex and 0..15 in decimal", () => {
  inStyle("hex", "plain", () => assert.deepEqual([0, 10, 15].map(columnLabel), ["00", "0a", "0f"]));
  inStyle("hex", "colon", () => assert.deepEqual([0, 10, 15].map(columnLabel), ["00", "0A", "0F"]));
  inStyle("dec", "plain", () => assert.deepEqual([0, 10, 15].map(columnLabel), [" 0", "10", "15"]));
});

test("memory addresses, field values and the cache key", () => {
  inStyle("dec", "colon", () => {
    // A virtual address is not a place in the file and stays plain hex.
    assert.equal(memoryAddressText(0x400130), "0x400130");
    assert.equal(addressStyleKey(), "dec");
  });
  inStyle("hex", "colon", () => {
    // A field's value that is an offset is grouped like the address it names.
    assert.equal(positionValue({ locates: true, kind: "uint", edit_text: String(0x14000a002) }), "0x1:4000:A002");
    assert.equal(positionValue({ locates: true, kind: "uint", edit_text: "64" }), "0x40");
    assert.equal(addressStyleKey(), "hex-colon");
  });
});

test("an offset value in the underscore style", () => {
  inStyle("hex", "underscore", () => {
    assert.equal(positionValue({ locates: true, kind: "uint", edit_text: String(0xe0707) }), "0xe_0707");
  });
});

test("views hear about every change of style, once", () => {
  let heard = 0;
  const stop = onAddressStyleChange(() => heard++);
  try {
    setAddressBase("dec");
    setAddressBase("dec");
    setHexDigitStyle("underscore");
    setAddressBase("hex");
  } finally {
    stop();
    setAddressBase("hex");
    setHexDigitStyle("plain");
  }
  assert.equal(heard, 3);
});
