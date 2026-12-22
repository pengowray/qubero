// The steps from a field's bytes to its value (`valuesteps.ts`). The bytes and
// the numbers they should come to are from the sample files, worked out by a
// separate decoder: Python's struct and zlib, and a varint read by hand.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { BitRoles, DecodedStep, EnumInfo, FieldCheck, Origin, Relation, TemplateNode } from "../src/doc.ts";
import { valueSteps, type StepSource, type ValueStep } from "../src/valuesteps.ts";

const ok = <T>(node: T) => ({ status: "ok" as const, node });

function field(over: Partial<TemplateNode>): TemplateNode {
  return {
    path: [0, 1], name: "field", type: "u8", offset_bits: 0, size_bits: 8, value: "0", edit_text: "0", kind: "uint",
    problems_within: [0, 0], child_count: 0, composite: false, list: false, editable: true, inline: false, value_bytes: 1,
    value_offset_bits: 0, read_at: null, read_as: null, consumed_by: null, locates: false, machinery: null, contents: false,
    framed: false, space: 0, refused: null, decoded: false, joined: false, lsb_first: false, ...over,
  } as TemplateNode;
}

type Said = {
  /** The document's own bytes, from address `at`. */
  readonly bytes?: readonly number[];
  readonly at?: number;
  readonly complete?: boolean;
  readonly roles?: BitRoles;
  readonly info?: EnumInfo;
  readonly relations?: readonly Relation[];
  readonly origins?: readonly Origin[];
  readonly check?: Partial<FieldCheck>;
  /** Nodes above the field, and the bytes the core gives for a path. */
  readonly nodes?: readonly TemplateNode[];
  readonly byPath?: Readonly<Record<string, readonly number[]>>;
  /** The tab's own space, and whether it is a stream joined from several runs. */
  readonly space?: number;
  readonly joined?: boolean;
};

function source(n: TemplateNode, said: Said): StepSource {
  const at = said.at ?? 0;
  return {
    space: said.space ?? 0,
    joined: said.joined ?? false,
    read: (from: number, count: number) => ({ bytes: Uint8Array.from((said.bytes ?? []).slice(from - at, from - at + count)), complete: said.complete ?? true }),
    spans: () => ok(said.roles === undefined ? [] : [{ offset_bits: n.offset_bits, size_bits: n.size_bits, bits: said.roles }]),
    fieldBytes: (path: readonly number[], limit: number) => ok({ bytes: (said.byPath?.[path.join("/")] ?? []).slice(0, limit), truncated: false }),
    templateNode: (path: readonly number[]) => {
      const up = said.nodes?.find((x) => x.path.join("/") === path.join("/"));
      return up === undefined ? { status: "error", message: "no such node" } : ok(up);
    },
    typeInfo: () => ok(said.info ?? { kind: "plain" }),
    relations: () => ok(said.relations ?? []),
    origins: () => ok(said.origins ?? []),
    checkOf: () => ok(said.check ?? null),
  } as unknown as StepSource;
}

const steps = (n: TemplateNode, said: Said, code: Parameters<typeof valueSteps>[2] = null): ValueStep[] => valueSteps(source(n, said), n, code);
const kinds = (list: readonly ValueStep[]): string[] => list.map((s) => s.kind);
/** What each step that is one piece of text says. */
const texts = (list: readonly ValueStep[]): string[] => list.flatMap((s) => ("text" in s ? [s.text] : s.kind === "named" ? [s.name] : []));
/** The digits a bits step marks as the field's, and the ones it does not. */
const marked = (list: readonly ValueStep[]): string => {
  const bits = list.find((s) => s.kind === "bits");
  return bits?.kind !== "bits" ? "" : (bits.rows ?? []).map((r) => r.map((b) => (b.used ? b.digit : ".")).join("")).join(" ");
};

const enumInfo = (over: Partial<EnumInfo>): EnumInfo => ({ kind: "enum", name: "E", cases: [], current: 0, named: "", hex: false, ...over });

// notes.zip, 0x8: 08 00.
test("an enum goes from its bytes to its number to what the format calls it", () => {
  const n = field({ kind: "enum", type: "CompressionMethod", offset_bits: 64, size_bits: 16, value: "deflate (8)" });
  const list = steps(n, { at: 8, bytes: [0x08, 0x00], info: enumInfo({ current: 8, cases: [{ value: 0, name: "stored" }, { value: 8, name: "deflate" }] }) });
  assert.deepEqual(list, [{ kind: "bytes", bytes: [8, 0], from: "file" }, { kind: "number", text: "8" }, { kind: "named", name: "deflate" }]);
});

// notes.zip, 0x0: 50 4b 03 04, which the template declares in hex.
test("an enum declared in hex has its number in hex", () => {
  const n = field({ kind: "enum", size_bits: 32, value: "local file (0x4034b50)" });
  const list = steps(n, { bytes: [0x50, 0x4b, 3, 4], info: enumInfo({ current: 0x04034b50, hex: true, cases: [{ value: 0x04034b50, name: "local file" }] }) });
  assert.deepEqual(texts(list), ["0x4034b50", "local file"]);
});

test("an enum value the format does not define has nothing after its number, so no steps", () => {
  assert.deepEqual(steps(field({ kind: "enum", value: "77" }), { bytes: [77], info: enumInfo({ current: 77 }) }), []);
});

test("an enum worked out with no bytes and no formula has no steps", () => {
  const n = field({ kind: "enum", size_bits: 0, value: "note on (9)" });
  assert.deepEqual(steps(n, { info: enumInfo({ current: 9, cases: [{ value: 9, name: "note on" }] }) }), []);
});

test("a plain number, text and a structure have no steps", () => {
  assert.deepEqual(steps(field({}), { bytes: [20] }), []);
  // The byte order is only in the type's name, so it is not a step.
  assert.deepEqual(steps(field({ type: "u32 le", size_bits: 32, value: "93" }), { bytes: [93, 0, 0, 0] }), []);
  assert.deepEqual(steps(field({ kind: "str", type: "utf8[]", size_bits: 80, value: "readme.txt" }), { bytes: [] }), []);
  assert.deepEqual(steps(field({ kind: "composite", composite: true }), {}), []);
});

const HIGH_BIT = (groups: BitRoles["groups"]): BitRoles => ({ rule: "high_bit", groups });

// notes.sqlite, 0x1ec4: 82 23.
test("a varint goes from its value bits to the number", () => {
  const n = field({ kind: "int", type: "varint", offset_bits: 0x1ec4 * 8, size_bits: 16, value: "291" });
  const list = steps(n, {
    at: 0x1ec4, bytes: [0x82, 0x23],
    roles: HIGH_BIT([{ bits: "1", role: "more" }, { bits: "0000010", role: "payload" }, { bits: "0", role: "stop" }, { bits: "0100011", role: "payload" }]),
  });
  assert.deepEqual(kinds(list), ["bytes", "gather", "number"]);
  assert.deepEqual(texts(list), ["291"]);
});

// notes.sqlite, 0x1eca: 84 3d. The value text starts with a name, so the join
// is checked against the enum's own number.
test("a SQLite serial type goes from its value bits to the number to its meaning", () => {
  const n = field({ kind: "enum", type: "SerialType", offset_bits: 0x1eca * 8, size_bits: 16, value: "text, 280 bytes (573)" });
  const list = steps(n, {
    at: 0x1eca, bytes: [0x84, 0x3d], info: enumInfo({ current: 573, named: "text, 280 bytes" }),
    roles: HIGH_BIT([{ bits: "1", role: "more" }, { bits: "0000100", role: "payload" }, { bits: "0", role: "stop" }, { bits: "0111101", role: "payload" }]),
  });
  assert.deepEqual(kinds(list), ["bytes", "gather", "number", "named"]);
  assert.deepEqual(texts(list), ["573", "text, 280 bytes"]);
});

test("signed and zigzag varints have the sign as a step after the number", () => {
  const roles = (bits: string): BitRoles => HIGH_BIT([{ bits: "0", role: "stop" }, { bits, role: "payload" }]);
  const zigzag = steps(field({ kind: "int", type: "zigzag", value: "-3" }), { bytes: [5], roles: roles("0000101") });
  assert.deepEqual(zigzag.slice(2), [{ kind: "number", text: "5" }, { kind: "signed", how: "zigzag", text: "-3" }]);
  const signed = steps(field({ kind: "int", type: "sleb128", value: "-1" }), { bytes: [0x7f], roles: roles("1111111") });
  assert.deepEqual(signed.slice(2), [{ kind: "number", text: "127" }, { kind: "signed", how: "signed", text: "-1" }]);
});

test("a varint whose bits do not make its value shows them with no number", () => {
  const roles = HIGH_BIT([{ bits: "0", role: "stop" }, { bits: "0000101", role: "payload" }]);
  const list = steps(field({ kind: "int", type: "varint", value: "99" }), { bytes: [5], roles });
  assert.deepEqual(kinds(list), ["bytes", "gather"]);
  // A type that is not a varint by name is taken as a plain number instead.
  assert.deepEqual(steps(field({ kind: "uint", type: "Alias", value: "99" }), { bytes: [5], roles }), []);
});

// notes.zip, 0x28: 25, whose bits from the low end are 1, 10, 00100.
test("a field packed from the low end of a byte takes those bits, then its number", () => {
  const btype = field({ kind: "enum", offset_bits: 0x28 * 8 + 1, size_bits: 2, lsb_first: true, value: "dynamic Huffman (2)" });
  const list = steps(btype, { at: 0x28, bytes: [0x25], info: enumInfo({ current: 2, cases: [{ value: 2, name: "dynamic Huffman" }] }) });
  assert.deepEqual(kinds(list), ["bytes", "bits", "number", "named"]);
  assert.equal(marked(list), ".....10.");
  assert.deepEqual(texts(list), ["2", "dynamic Huffman"]);
});

// HLIT is stored 257 short, and nothing the core answers says so. Its bits are
// 4, which is not called its number.
test("a number the decoder worked out goes from its bits to its value", () => {
  const hlit = field({ kind: "int", type: "computed", offset_bits: 0x28 * 8 + 3, size_bits: 5, lsb_first: true, value: "261" });
  const list = steps(hlit, { at: 0x28, bytes: [0x25] });
  assert.equal(marked(list), "00100...");
  assert.deepEqual(list.slice(2), [{ kind: "value", text: "261" }]);
});

test("a signed field smaller than a byte has its sign as a step, and a real number only its value", () => {
  const signed = steps(field({ kind: "int", type: "i4", size_bits: 4, value: "-3" }), { bytes: [0xd0] });
  assert.deepEqual(signed.slice(2), [{ kind: "number", text: "13" }, { kind: "signed", how: "signed", text: "-3" }]);
  const real = steps(field({ kind: "float", type: "f16 be", offset_bits: 4, size_bits: 16, value: "1.5" }), { bytes: [0x03, 0xe0, 0x00] });
  assert.deepEqual(real.slice(2), [{ kind: "value", text: "1.5" }]);
});

test("a field across two bytes takes its bits from both, high bit first", () => {
  const n = field({ type: "u12 be", offset_bits: 4, size_bits: 12, value: "2748" });
  const list = steps(n, { bytes: [0x1a, 0xbc] });
  assert.equal(marked(list), "....1010 10111100");
  assert.deepEqual(texts(list), ["2748"]);
});

// tiny.png's zlib header, 78 9c, which is bytes 0 and 1 of the joined image
// data. The core gives no bytes for a field smaller than a byte.
test("a small field of a stream reads its byte from the structure around it", () => {
  const image = field({ path: [2, 0], kind: "composite", composite: true, space: 1, joined: true, offset_bits: 0, size_bits: 664 });
  const fcheck = field({ path: [2, 0, 4], space: 1, joined: true, offset_bits: 11, size_bits: 5, value: "28" });
  const list = steps(fcheck, { nodes: [image], byPath: { "2/0": [0x78, 0x9c, 0x63] } });
  assert.deepEqual(list[0], { kind: "bytes", bytes: [0x9c], from: "joined" });
  assert.equal(marked(list), "...11100");
  assert.deepEqual(texts(list), ["28"]);
  const bits = list[1];
  assert.equal(bits?.kind === "bits" && bits.addressed, false);
});

test("a stream's own tab does not call its bytes stored", () => {
  const n = field({ kind: "enum", value: "none (0)" });
  const info = enumInfo({ cases: [{ value: 0, name: "none" }] });
  assert.deepEqual(steps(n, { bytes: [0], space: 2, info })[0], { kind: "bytes", bytes: [0], from: "unpacked" });
  assert.deepEqual(steps(n, { bytes: [0], space: 1, joined: true, info })[0], { kind: "bytes", bytes: [0], from: "joined" });
});

test("bytes still on their way leave out what depends on them", () => {
  const n = field({ offset_bits: 3, size_bits: 5, value: "5" });
  const list = steps(n, { bytes: [], complete: false });
  assert.deepEqual(kinds(list), ["bits"]);
});

// notes.sqlite, page_bytes.
test("a computed value has the fields it reads, once each, and its formula", () => {
  const relation: Relation = { role: "value", written: "page_size == 1 ? 65536 : page_size", template: null, substituted: "4096 == 1 ? 65536 : 4096", result: "4096" };
  const origin = (path: number[], role: Origin["role"] = "value"): Origin => ({ role, label: "page_size", stored: null, path, value: "4096", target_bits: null });
  const n = field({ path: [2], kind: "int", type: "computed", size_bits: 0, value: "4096" });
  const list = steps(n, { relations: [relation, { ...relation, role: "length" }], origins: [origin([1]), origin([1]), origin([3], "length"), origin([])] });
  assert.equal(list.length, 1);
  const only = list[0];
  assert.deepEqual(only?.kind === "expr" && only.reads.map((o) => o.path), [[1]]);
  assert.equal(only?.kind === "expr" && only.relation, relation);
});

// notes.zip, 0x75: f9 97 are a match of 6 bytes, 18 back.
test("a deflate code goes from its bits to what the block's table says they are", () => {
  const step = { kind: "match", block: 0, block_kind: "dynamic", bits: 11 } as unknown as DecodedStep;
  const n = field({ kind: "str", type: "length and distance codes", offset_bits: 0x75 * 8 + 4, size_bits: 11, lsb_first: true, value: "11111110100" });
  const list = steps(n, { at: 0x75, bytes: [0xf9, 0x97] }, { at: { step, out: null, stream: [0] } });
  assert.deepEqual(kinds(list), ["bytes", "bits", "code"]);
  assert.equal(marked(list), "1111.... .0010111");
  // Its block still being read: the bits are known, and nothing past them.
  assert.deepEqual(kinds(steps(n, { at: 0x75, bytes: [0xf9, 0x97] }, { at: null })), ["bytes", "bits"]);
});

test("a checksum ends in the check, and one written as text has only that", () => {
  const check: Partial<FieldCheck> = { algorithm: "crc32", over: null, unpacked_from: [40, 93] };
  const crc = field({ type: "u32 le", offset_bits: 14 * 8, size_bits: 32, value: "874411241" });
  assert.deepEqual(kinds(steps(crc, { at: 14, bytes: [0xe9, 0x74, 0x1e, 0x34], check })), ["bytes", "check"]);
  assert.deepEqual(kinds(steps(field({ kind: "str", size_bits: 64 }), { check })), ["check"]);
  assert.deepEqual(kinds(steps(field({ kind: "composite", composite: true }), { check })), ["check"]);
  assert.deepEqual(steps(crc, { at: 14, bytes: [0xe9, 0x74, 0x1e, 0x34], check: { over: null, unpacked_from: null } }), []);
});
