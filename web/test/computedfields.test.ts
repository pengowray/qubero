// What the hex view draws for a part of the file with no bytes: a T55x7's
// `emulation`, whose card number is worked out from data blocks that other
// fields describe, and an empty one, which gets no heading.

import { test } from "node:test";
import assert from "node:assert/strict";

import { computedKey, computedUnder, hexHeadings, layComputed } from "../src/computedfields.ts";
import type { TemplateNode } from "../src/doc.ts";
import type { TreeSource } from "../src/flatten.ts";
import type { OutlineHeading } from "../src/outline.ts";

type Spec = Partial<TemplateNode> & { name: string; kids?: Spec[] };

/** A leaf with no bytes, as a computed field is. */
const says = (name: string, value: string, more: Partial<TemplateNode> = {}): Spec => ({ name, value, kind: "uint", type: "computed", ...more });
const stored = (name: string, bytes: number): Spec => ({ name, value: "0", kind: "uint", type: "u8", size_bits: bytes * 8 });

function source(root: Spec): TreeSource {
  const nodes = new Map<string, { node: TemplateNode; kids: TemplateNode[] }>();
  const build = (s: Spec, path: number[]): TemplateNode => {
    const { kids, ...own } = s;
    const n = {
      path, type: "struct", value: "", kind: kids === undefined ? "uint" : "composite", offset_bits: 0, size_bits: 0, composite: kids !== undefined,
      child_count: kids?.length ?? 0, list: false, space: 0, absent: false, read_at: null, locates: false, lsb_first: false, problems_within: [0, 0], ...own,
    } as unknown as TemplateNode;
    nodes.set(path.join("."), { node: n, kids: (kids ?? []).map((k, i) => build(k, [...path, i])) });
    return n;
  };
  build(root, []);
  return {
    node: (path) => {
      const at = nodes.get(path.join("."));
      return at === undefined ? { status: "error", message: "no such field" } : { status: "ok", node: at.node };
    },
    children: (path, from, to) => ({ status: "ok", node: (nodes.get(path.join("."))?.kids ?? []).slice(from, to) }),
  };
}

const frame = (name: string, id: string): Spec => ({
  name, size_bits: 64, kids: [says("id", id), stored("header", 2), { name: "rows", size_bits: 48, arrives_shut: true, kids: [says("bit", "1")] }],
});
const emulation = (...frames: Spec[]): Spec => ({
  name: "emulation",
  kids: [
    says("emulates", "EM4100 (1)", { kind: "enum" }),
    { name: "credential", type: "at", aside: true, kids: [{ name: "credential", list: true, size_bits: 64 * frames.length, kids: frames }] },
  ],
});
const heading = (path: number[], name: string, sizeBits: number, level: 0 | 1 = 0, offsetBits = 0): OutlineHeading => ({ key: `h:${path.join(".")}`, section: path[0] ?? 0, level, path, name, offsetBits, sizeBits, color: "#000" });
const drawn = (src: TreeSource, part: number[]): string[] => {
  const n = src.node(part);
  assert.equal(n.status, "ok");
  return n.status === "ok" ? computedUnder(src, n.node).chips.map((c) => (c.lead === "entry" ? `${c.span.name}:` : `${c.span.name} ${c.span.value}`)) : [];
};

test("the values of a part with no bytes are named after the structure they are in", () => {
  const src = source({ name: "memory", kids: [emulation(frame("[0]", "0xc07"))] });
  assert.deepEqual(drawn(src, [0]), ["emulates EM4100 (1)", "credential:", "id 0xc07"]);
});

test("each of several elements is numbered", () => {
  const src = source({ name: "memory", kids: [emulation(frame("[0]", "0xc07"), frame("[1]", "0xc08"))] });
  assert.deepEqual(drawn(src, [0]), ["emulates EM4100 (1)", "credential[0]:", "id 0xc07", "credential[1]:", "id 0xc08"]);
});

test("absent fields, empty values and structures with bytes of their own are left out", () => {
  const part: Spec = {
    name: "card",
    kids: [says("counter", "3"), says("note", "", { kind: "str" }), { name: "fdx_b", absent: true }, { name: "block", size_bits: 32, kids: [says("sum", "9")] }],
  };
  assert.deepEqual(drawn(source({ name: "memory", kids: [part] }), [0]), ["counter 3"]);
});

test("a list of plain numbers is left to the listing", () => {
  const pages: Spec = { name: "free_pages", list: true, kids: [says("[0]", "10"), says("[1]", "11")] };
  assert.deepEqual(drawn(source({ name: "db", kids: [pages] }), [0]), []);
});

test("a list of more than a few structures is left to the listing", () => {
  const index = (n: number): Spec => ({ name: "index", list: true, kids: Array.from({ length: n }, (_, i) => ({ name: `[${i}]`, kids: [says("key", String(i))] })) });
  assert.equal(drawn(source({ name: "file", kids: [index(4)] }), [0]).length, 8);
  assert.deepEqual(drawn(source({ name: "file", kids: [index(5)] }), [0]), []);
});

test("a part with values gets a line, and the headings its line covers go", () => {
  const src = source({ name: "memory", kids: [emulation(frame("[0]", "0xc07")), stored("block", 4)] });
  const out = hexHeadings(src, [heading([0], "emulation", 0), heading([0, 1, 0], "credential", 128, 1, 32), heading([1], "block", 32)]);
  assert.deepEqual(out.map((h) => [h.name, h.computed?.chips.length]), [["emulation", 3], ["block", undefined]]);
});

test("a part with no bytes and no values has no heading", () => {
  const src = source({ name: "memory", kids: [{ name: "nfc", absent: true }, { name: "empty", kids: [] }, stored("blocks", 4)] });
  const out = hexHeadings(src, [heading([0], "nfc", 0), heading([1], "empty", 0), heading([2], "blocks", 32)]);
  assert.deepEqual(out.map((h) => h.name), ["blocks"]);
});

test("a part with no bytes keeps its heading over a part inside it that has some", () => {
  const src = source({ name: "file", kids: [{ name: "tables", kids: [{ name: "names", type: "at", kids: [{ name: "names", size_bits: 80, offset_bits: 640, kids: [stored("a", 1)] }] }] }] });
  const out = hexHeadings(src, [heading([0], "tables", 0), heading([0, 0, 0], "names", 80, 1, 640)]);
  assert.deepEqual(out.map((h) => [h.name, h.computed]), [["tables", undefined], ["names", undefined]]);
});

test("parts with bytes are drawn as the listing has them", () => {
  const src = source({ name: "file", kids: [{ name: "header", size_bits: 64, kids: [says("total", "8"), stored("a", 8)] }] });
  const given = [heading([0], "header", 64)];
  assert.deepEqual(hexHeadings(src, given), given);
});

test("another value is another key", () => {
  const key = (id: string): string => computedKey(hexHeadings(source({ name: "memory", kids: [emulation(frame("[0]", id))] }), [heading([0], "emulation", 0)]));
  assert.equal(key("0xc07"), key("0xc07"));
  assert.notEqual(key("0xc07"), key("0xc08"));
});

test("the chips take the lines they need at the width of the view, and no more than allowed", () => {
  const src = source({ name: "memory", kids: [emulation(frame("[0]", "0xc07"), frame("[1]", "0xc08"))] });
  const [h] = hexHeadings(src, [heading([0], "emulation", 0)]);
  assert.ok(h !== undefined);
  const measure = { name: (t: string) => t.length * 7, value: (t: string) => t.length * 7 };
  const at = (width: number, max: number): (number | undefined)[] => {
    const { laid } = layComputed(h, width, max, measure);
    return [laid?.runs.reduce((n, r) => n + r.shown, 0), laid?.lines];
  };
  // `emulates`, then each credential on a line of its own.
  assert.deepEqual(at(1000, Infinity), [5, 3]);
  assert.deepEqual(at(150, Infinity), [5, 5]);
  assert.deepEqual(at(1000, 2), [3, 2]);
  assert.deepEqual(at(200, 1), [1, 1]);
  // The last line drawn counts what is on the lines that were not.
  const last = layComputed(h, 1000, 2, measure).laid?.runs.at(-1);
  assert.deepEqual([last?.shown, last?.entries.length], [2, 4]);
  const plain = heading([1], "block", 32);
  assert.equal(layComputed(plain, 1000, Infinity, measure), plain);
});

test("values past the most a heading shows are counted, and a part too long to read says so", () => {
  const src = (n: number, kids = 0): TreeSource => source({ name: "m", kids: [{ name: "part", kids: [...Array.from({ length: n }, (_, i) => says(`v${i}`, "1")), ...(kids === 0 ? [] : [{ name: "more", kids: Array.from({ length: kids }, (_, i) => says(`w${i}`, "1")) }])] }] });
  const of = (s: TreeSource): [number, number | null] => {
    const [h] = hexHeadings(s, [heading([0], "part", 0)]);
    return [h?.computed?.chips.length ?? 0, h?.computed === undefined ? 0 : h.computed.beyond];
  };
  assert.deepEqual(of(src(32)), [32, 0]);
  assert.deepEqual(of(src(40)), [32, 8]);
  assert.deepEqual(of(src(40, 2)), [32, 10]);
  assert.deepEqual(of(src(10, 300)), [33, null]);
});

test("the chip naming a structure counts the wrong values in all of it", () => {
  const root = source({ name: "memory", kids: [emulation(frame("[0]", "0xc07"))] });
  // As the core does: the count arrives once the rows have been read.
  let read = false;
  const src: TreeSource = {
    children: (path, from, to) => {
      if (path.join(".") === "0.1.0.0.2") read = true;
      return root.children(path, from, to);
    },
    node: (path) => {
      const r = root.node(path);
      return r.status === "ok" && path.join(".") === "0.1.0.0" ? { status: "ok", node: { ...r.node, problems_within: [read ? 1 : 0, 0] } } : r;
    },
  };
  const part = src.node([0]);
  assert.equal(part.status, "ok");
  if (part.status !== "ok") return;
  assert.deepEqual(computedUnder(src, part.node).chips.filter((c) => c.lead === "entry").map((c) => c.span.problems_within), [[1, 0]]);
});
