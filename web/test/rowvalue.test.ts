// A row says what the field's chip says.

import { test } from "node:test";
import assert from "node:assert/strict";

import { chipDetail } from "../src/chipfit.ts";
import { chipText } from "../src/chipplan.ts";
import type { Doc, Span, TemplateNode } from "../src/doc.ts";
import { rowValue } from "../src/rowvalue.ts";

const node = (over: Partial<TemplateNode>): TemplateNode => ({ path: [1], name: "f", type: "u32 le", offset_bits: 0, size_bits: 32, value: "", edit_text: "", kind: "uint", composite: false, list: false, line: null, line_declared: false, refused: null, child_count: 0, space: 0, ...over }) as TemplateNode;
const span = (over: Partial<Span>): Span => ({ path: [1], name: "f", trail: [], type: "u32 le", offset_bits: 0, size_bits: 32, value: "", kind: "uint", gap: false, count: 0, unit: null, line: null, ...over }) as Span;
const wait = { status: "working", reachedBytes: 0 } as const;

type Source = Pick<Doc, "space" | "spans" | "locate" | "templateNode">;
const doc = (over: Partial<{ [K in keyof Source]: unknown }> = {}): Source =>
  ({ space: 0, spans: () => assert.fail("spans asked for"), locate: () => assert.fail("locate asked for"), templateNode: () => assert.fail("node asked for"), ...over }) as Source;
const text = (d: Source, n: TemplateNode): string => rowValue(d, n).text;

const named = node({ path: [0, 0], kind: "enum", value: "local file (0x4034b50)" });
const second = node({ path: [2, 19, 0], kind: "magic", value: '"PK\\x03\\x04"' });
const reads = (by: TemplateNode) => doc({ locate: () => ({ status: "ok", node: by.path }), templateNode: () => ({ status: "ok", node: by }) });

test("a signature read a second time has the value of the field its bytes are named by", () => {
  assert.equal(text(reads(named), second), "local file (0x4034b50)");
  assert.equal(chipDetail(span({ kind: "enum", value: named.value })), "local file (0x4034b50)");
});

test("a signature keeps its own value when no other field names the same bytes", () => {
  assert.equal(text(reads(second), second), second.value);
  assert.equal(text(reads({ ...named, size_bits: 16 }), second), second.value);
  assert.equal(text(reads({ ...named, kind: "uint", value: "67324752" }), second), second.value);
  assert.equal(text(doc(), { ...second, problem: { tier: "invalid", text: "wrong" } } as TemplateNode), second.value);
  // The offset counts bytes of an unpacked stream, not of the file.
  assert.equal(text(doc(), { ...second, space: 2 }), second.value);
});

const call = node({ kind: "composite", composite: true, value: "3", child_count: 3, line: "call_indirect 0 1", type: "Instr" });

test("a structure that reads on one line says that line, as its chip does", () => {
  const s = span({ line: "call_indirect (type 0) (table 1)", kind: "composite", value: "3" });
  assert.equal(text(doc({ spans: () => ({ status: "ok", node: [s] }) }), call), s.line);
  assert.equal(chipText({ span: s, carried: false, run: [] }).detail, s.line);
  const scaled = { ...s, line: "35400", worth: { name: null, value: "0.708" } };
  assert.equal(text(doc({ spans: () => ({ status: "ok", node: [scaled] }) }), call), "35400 → 0.708");
});

test("a structure whose fields have a chip each says how many it has", () => {
  assert.equal(text(doc({ spans: () => ({ status: "ok", node: [span({ path: [1, 0] })] }) }), call), "3 fields");
  assert.equal(text(doc(), { ...call, line: null }), "3 fields");
});

test("a structure has the line its format declares, whatever its fields have on their chips", () => {
  const chunk = { ...call, line: "unit deg \u00b7 Position in right ascension.", line_declared: true };
  const chips = doc({ spans: () => ({ status: "ok", node: [span({ path: [1, 3] })] }) });
  assert.equal(text(chips, chunk), chunk.line);
  assert.deepEqual(rowValue(doc({ spans: () => wait }), chunk), { text: chunk.line, waits: true });
  // In an unpacked stream, where the hex view's chips are not asked about.
  assert.equal(text(doc(), { ...chunk, space: 2 }), chunk.line);
  // A column its writer said nothing about.
  assert.equal(text(chips, { ...chunk, line: null }), "3 fields");
  assert.equal(text(chips, { ...chunk, line: "" }), "3 fields");
});

test("a declared line leaves out the label the row already has", () => {
  const chips = doc({ spans: () => ({ status: "ok", node: [] }) });
  const track = { ...call, name: "[1] MTrk", line: "MTrk \u00b7 18 events", line_declared: true };
  assert.equal(text(chips, track), "18 events");
  assert.equal(text(chips, { ...track, name: "[1] MTr" }), track.line);
  assert.equal(text(chips, { ...track, name: "MTrk" }), track.line);
  assert.equal(text(chips, { ...track, line: "MTrk" }), "MTrk");
});

test("a row says when the answer is still on its way", () => {
  assert.deepEqual(rowValue(doc({ spans: () => wait }), call), { text: "3 fields", waits: true });
  assert.deepEqual(rowValue(doc({ locate: () => wait }), second), { text: second.value, waits: true });
});

test("a chip drops the raw value of a name when both do not fit", () => {
  assert.equal(chipDetail(span({ kind: "enum", value: "central directory file (0x2014b50)" })), "central directory file");
  assert.equal(chipDetail(span({ kind: "enum", value: "Vertical soundings (other than satellite) (2)" })), "Vertical soundings (other than s…");
  assert.equal(chipDetail(span({ kind: "str", value: "a name of forty characters or so (12345)" })), "a name of forty characters or so…");
});

test("a chip of one compressed stream gives its size, and one of several says how many", () => {
  assert.equal(chipDetail(span({ kind: "composite", value: "2", count: 1, size_bits: 240 })), "30 bytes");
  assert.equal(chipDetail(span({ kind: "composite", value: "2", count: 1, unit: "code" })), "1 code");
  assert.equal(chipDetail(span({ kind: "composite", value: "2", count: 2 })), "2 values");
});
