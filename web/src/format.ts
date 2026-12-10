// Numbers as a reader reads them: an address, and a size.
//
// Their own module because the copy in `strings.ts` needs them and `doc.ts`
// needs the copy, and a cycle between the two is a cycle nobody wants to think
// about at load time. They depend on nothing, which is what makes them the
// half to move.

/**
 * The mark that says a number is a place in a file and not a value.
 *
 * `0x` alone said both. A treemap box called `0xa60` sat beside boxes called
 * `Zeros` and `Data`, and `Written at +0x1c` sat two rows under a literal
 * byte of `0x4d`, with nothing but the reader's memory to tell the two apart.
 *
 * `@` over the other conventions because the others assert a base. `$A60` and
 * `A60h` both mean hex and would have to be unpicked the day addresses can be
 * shown in decimal; `@` says only "a place", which stays true in any base.
 * `[0x..]` was out because this app already writes array indices that way, so
 * `records[0]` and an address would have looked like the same kind of thing.
 * Colour was tried and pulled: it shouted, and an address is not an alarm.
 *
 * It goes in front of everything, the `+` of a stream address included, so
 * every address on screen starts with the same character and the eye can
 * stop reading after one.
 */
export const ADDRESS_MARK = "@";

/**
 * An address with nothing in front of it, for the callers that put the mark
 * back themselves because something else has to go between.
 *
 * Sub-byte offsets carry the bit as `+3b`, since a field that starts inside a
 * byte has no plain address.
 */
export function offsetDigits(bits: number): string {
  return offsetDigitsIn(bits, addressBase);
}

function offsetDigitsIn(bits: number, base: AddressBase): string {
  const byte = Math.floor(bits / 8);
  const rem = bits % 8;
  return `${byteDigitsIn(byte, base)}${rem === 0 ? "" : `+${rem}b`}`;
}

/** The base addresses are written in, and field values that are offsets with
 *  them. The reader picks it in Settings, with the switch beside the go-to
 *  box, or with the second number in the status bar; `main.ts` sets it at
 *  start. */
export type AddressBase = "hex" | "dec";

/**
 * How a hex address longer than four digits is split up: `0x4000a002`,
 * `0x4000_a002` or `0x4000:A002`. Groups of four from the right. The colon
 * style is written in capitals. Only addresses are grouped; byte values,
 * field values, masks and sizes are written as before.
 */
export type HexDigitStyle = "plain" | "underscore" | "colon";

let addressBase: AddressBase = "hex";
let hexStyle: HexDigitStyle = "plain";
const styleListeners = new Set<() => void>();

const notifyStyle = (): void => {
  for (const f of [...styleListeners]) f();
};

export function setAddressBase(base: AddressBase): void {
  if (base === addressBase) return;
  addressBase = base;
  notifyStyle();
}

export function getAddressBase(): AddressBase {
  return addressBase;
}

export function setHexDigitStyle(style: HexDigitStyle): void {
  if (style === hexStyle) return;
  hexStyle = style;
  notifyStyle();
}

export function getHexDigitStyle(): HexDigitStyle {
  return hexStyle;
}

/** Calls `f` whenever the base or the hex digit style changes, so a view can
 *  write its addresses again. Returns a function that stops the calls. */
export function onAddressStyleChange(f: () => void): () => void {
  styleListeners.add(f);
  return () => {
    styleListeners.delete(f);
  };
}

/** A key that changes whenever addresses would be written differently, for
 *  caches of text that holds addresses. */
export function addressStyleKey(): string {
  return addressBase === "dec" ? "dec" : `hex-${hexStyle}`;
}

/** Hex digits split into groups of four from the right: `4000_a002`. Four
 *  digits or fewer are not split. The colon style is in capitals. */
export function groupHexDigits(digits: string, style: HexDigitStyle = hexStyle): string {
  if (style === "plain") return digits;
  const d = style === "colon" ? digits.toUpperCase() : digits;
  if (d.length <= 4) return d;
  const groups: string[] = [];
  for (let end = d.length; end > 0; end -= 4) groups.unshift(d.slice(Math.max(0, end - 4), end));
  return groups.join(style === "colon" ? ":" : "_");
}

/** A whole number with en-US thousands separators: `8,192`. Pinned to en-US
 *  so that the go-to box reads back what the screen shows. */
export function decimalDigits(n: number | bigint): string {
  return n.toLocaleString("en-US");
}

/** A whole-byte position in the chosen base: `0x1f`, `0x4000_a002`, `31` or
 *  `8,192`. */
export function byteDigits(byte: number | bigint): string {
  return byteDigitsIn(byte, addressBase);
}

function byteDigitsIn(byte: number | bigint, base: AddressBase): string {
  return base === "hex" ? `0x${groupHexDigits(byte.toString(16))}` : decimalDigits(byte);
}

/** The same position in the base that is not chosen, without the mark: the
 *  `8,192` the status bar writes after `@0x2000`. Hex is grouped in the
 *  chosen hex style. */
export function otherBaseDigits(bits: number): string {
  return offsetDigitsIn(bits, addressBase === "hex" ? "dec" : "hex");
}

/**
 * The hex view's address column, which has no mark and no `0x`. Hex is
 * padded with zeros to at least eight digits, and to whole groups of four
 * where the digits are grouped. Decimal is padded with spaces on the left,
 * since `00000064` reads as a hex address, and has commas.
 *
 * `gutterWidth` is how many characters every row's address takes in a file
 * of `len` bytes.
 */
export function gutterWidth(len: number): number {
  if (addressBase === "dec") return decimalDigits(Math.max(0, len)).length;
  const digits = Math.max(8, Math.max(0, len).toString(16).length);
  if (hexStyle === "plain") return digits;
  const groups = Math.ceil(digits / 4);
  return groups * 4 + groups - 1;
}

export function gutterText(rowStart: number, width: number): string {
  if (addressBase === "dec") return decimalDigits(rowStart).padStart(width, " ");
  if (hexStyle === "plain") return rowStart.toString(16).padStart(width, "0");
  const groups = Math.ceil((width + 1) / 5);
  return groupHexDigits(rowStart.toString(16).padStart(groups * 4, "0"));
}

/** The label over the `i`th byte of a row, two characters wide: `0f`, or
 *  `0F` in the colon style, in hex; ` 9` or `15` in decimal. Decimal past 99,
 *  and hex past ff, are three digits over a two-character column, so those columns get no
 *  label rather than a misaligned one. */
export function columnLabel(i: number): string {
  if (addressBase === "dec") return i < 100 ? String(i).padStart(2, " ") : "  ";
  if (i > 0xff) return "  ";
  const h = i.toString(16).padStart(2, "0");
  return hexStyle === "colon" ? h.toUpperCase() : h;
}

/**
 * The value of a field the template uses as a position, written the way
 * addresses are: `0x40`, or `0x1:4000:A002` in the colon style, where addresses are hex. Null where the plain value
 * should stand: the field is not a position, not a whole number of zero or
 * more, or addresses are decimal, which is how the value is written anyway.
 * A signed offset is a position too: a CDF writes its offsets as `Int64`, and
 * the -1 that means "nowhere" stays decimal. `value` is the text the field
 * is shown as, where the caller has it apart from `edit_text`.
 *
 * Worked out from `edit_text`, the decimal digits the editor starts from, so
 * a 64-bit offset keeps every digit.
 */
export function positionValue(node: { readonly locates?: boolean; readonly kind: string; readonly edit_text: string; readonly value?: string }): string | null {
  if (addressBase !== "hex" || !node.locates) return null;
  // An enum is a number with names for some of its values: an HDF5 address
  // names only the value that means "undefined". A value with a name keeps
  // the name, so only one that is shown as its bare digits is rewritten.
  // The core writes a value that has no name as `75668 (unrecognised)`.
  const named = node.kind === "enum" && node.value !== undefined && node.value !== node.edit_text && node.value !== `${node.edit_text} (unrecognised)`;
  if ((node.kind !== "uint" && node.kind !== "int" && node.kind !== "enum") || named) return null;
  const digits = node.edit_text;
  if (!/^\d+$/.test(digits)) return null;
  return `0x${groupHexDigits(BigInt(digits).toString(16))}`;
}

/**
 * An address, marked: `@0x40`, or `@0x69+7b` where it falls inside a byte.
 *
 * Lowercase hex, as the gutter writes it, except in the colon style, which is
 * in capitals. In decimal: `@8,192`, and `@105+7b` inside a byte. The gutter
 * itself is the one place that leaves the mark off: a column of nothing but addresses, in the spot
 * every hex editor puts them, says what it is by being there.
 */
export function formatOffset(bits: number): string {
  return `${ADDRESS_MARK}${offsetDigits(bits)}`;
}

/**
 * An address, in whatever space it belongs to. A field of the file gets the
 * plain address; one inside a decoded stream gets a `+` as well, because
 * `0x1c` of a stream and `0x1c` of the file are different bytes and a reader
 * comparing the listing against the hex view has to be able to tell.
 *
 * The mark stays in front of the `+`: `@+0x1c`, not `+@0x1c`. Every address
 * on screen begins with the same character, and what the address is counted
 * from is the next question, not the first one.
 */
export function formatAddress(bits: number, space: number): string {
  return space === 0 ? formatOffset(bits) : `${ADDRESS_MARK}+${offsetDigits(bits)}`;
}

/** A memory address, such as a virtual address, an entry point or a symbol
 *  value: always plain lowercase hex, with no `@`, since it is not a place in
 *  the file and the offset settings do not apply to it. */
export function memoryAddressText(a: number | bigint): string {
  return typeof a === "bigint" ? `0x${a.toString(16)}` : `0x${Math.max(0, Math.round(a)).toString(16)}`;
}

/** A size, in the units a reader would say it in. */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let x = n / 1024;
  let i = 0;
  while (x >= 1024 && i < units.length - 1) {
    x /= 1024;
    i++;
  }
  return `${x < 10 ? x.toFixed(2) : x < 100 ? x.toFixed(1) : Math.round(x)} ${units[i]}`;
}

/** A limit, which is usually a whole number of the largest unit it reaches
 *  and is then written without decimals: `32 MiB`, where `formatBytes`
 *  writes `32.0 MiB`. Any other size is written as `formatBytes` writes
 *  it. */
export function formatLimit(n: number): string {
  const units: readonly (readonly [string, number])[] = [["GiB", 2 ** 30], ["MiB", 2 ** 20], ["KiB", 2 ** 10]];
  const unit = units.find(([, size]) => n >= size);
  return unit !== undefined && n % unit[1] === 0 ? `${n / unit[1]} ${unit[0]}` : formatBytes(n);
}

/** A share of the whole: `48%`, or `<1%` rather than a zero that reads as
 *  nothing at all. Here rather than in the panel that first wanted it, since
 *  the treemap asks the same question about the same numbers. */
export function percentText(part: number, whole: number): string {
  if (whole === 0) return "0%";
  const p = (part / whole) * 100;
  if (p > 0 && p < 1) return "<1%";
  if (p < 100 && p > 99) return ">99%";
  return `${Math.round(p)}%`;
}

/** A byte as the hex gutter writes it, with its character where it has one. */
export function byteText(v: number): string {
  const hex = `0x${v.toString(16).padStart(2, "0")}`;
  return v >= 0x20 && v < 0x7f ? `${hex} ${String.fromCharCode(v)}` : hex;
}
