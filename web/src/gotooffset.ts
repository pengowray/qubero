// Reading what is typed into the go-to box as a byte offset.
//
// Apart from `main.ts` so the tests can reach it. It reads back everything the
// screen writes as an address: `@0x40`, `@0x4000_a002`, `@0x1:4000:A002` and
// `@8,192`.

import { formatOffset, type AddressBase } from "./format.ts";
import { SETTINGS } from "./strings.ts";

export type GotoResult = { readonly ok: true; readonly byte: number } | { readonly ok: false; readonly message: string };

/** Hex digits, plain or split by `_` or `:` into groups of four from the
 *  right, the way the screen writes them. A short group after a separator is
 *  refused rather than read as fewer digits than were meant. */
const HEX_DIGITS = /^(?:[0-9a-f]+|[0-9a-f]{1,4}(?:[_:][0-9a-f]{4})+)$/i;
/** Decimal digits, plain or with commas every three digits. */
const DEC_DIGITS = /^(?:\d+|\d{1,3}(?:,\d{3})+)$/;

/**
 * The byte `text` names, read in `base` unless it starts with `0x`, which
 * always means hex. A leading `@` is dropped, since an address copied off the
 * screen starts with one. A file of `length` bytes has offsets 0 to
 * `length - 1`; an empty file has only offset 0.
 */
export function parseGotoOffset(text: string, base: AddressBase, length: number): GotoResult {
  const typed = text.trim();
  const t = typed.replace(/^@/, "");
  const prefixed = /^0x/i.test(t);
  let byte: number;
  if (prefixed || base === "hex") {
    const digits = prefixed ? t.slice(2) : t;
    if (!HEX_DIGITS.test(digits)) return { ok: false, message: SETTINGS.gotoNotHex(typed) };
    byte = Number.parseInt(digits.replace(/[_:]/g, ""), 16);
  } else {
    if (!DEC_DIGITS.test(t)) return { ok: false, message: SETTINGS.gotoNotDecimal(typed, HEX_DIGITS.test(t) ? t : null) };
    byte = Number.parseInt(t.replace(/,/g, ""), 10);
  }
  if (byte > 0 && byte >= length) return { ok: false, message: SETTINGS.gotoPastEnd(formatOffset(byte * 8), length) };
  return { ok: true, byte };
}
