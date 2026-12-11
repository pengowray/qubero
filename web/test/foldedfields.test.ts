// A JSON string of hex digits read as a structure is one row that opens onto
// the structure's fields, though the tree has a decoded run and the structure
// between the string and its fields. These are the questions a view with a
// path from the tree asks to find that row.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { Doc, TemplateNode, TemplateReply } from "../src/doc.ts";
import { emptyState, flatten, rowPath, type TreeSource } from "../src/flatten.ts";
import { drawnPath, foldedStream, listedUnder, treeChildren, treeCount } from "../src/foldedfields.ts";
import { streamOffer } from "../src/joinedpart.ts";
import { WAIT } from "../src/report/section.ts";
import { walkTemplate } from "../src/report/walk.ts";
import { trailItems } from "../src/trail.ts";

type Part = Partial<TemplateNode> & { name: string };

/** An EM4x05 dump's `Config`: the string at 0.1, the decoded run under it,
 *  the structure in the run, and one field. `UID` beside it reads as a
 *  number and has nothing under it. */
const PARTS: Record<string, Part> = {
  "": { name: "file", type: "Dump", composite: true, child_count: 1 },
  "0": { name: "Card", type: "Card", composite: true, child_count: 2, space: 0 },
  "0.0": { name: "UID", type: "hex", value: "0x81a1480d", child_count: 0 },
  "0.1": { name: "Config", type: "hex", value: "0001805F", composite: true, child_count: 15, fields_at: [0, 1, 0, 0] },
  "0.1.0": { name: "Config", type: "hex", composite: true, child_count: 1, decoded: true, codec_kind: "encoding" },
  "0.1.0.0": { name: "Config", type: "ConfigWord", composite: true, child_count: 15, space: 1, space_root: true },
  "0.1.0.0.13": { name: "encoder", type: "Encoder", value: "Manchester (1)", space: 1 },
};

const node = (path: readonly number[]): TemplateNode | null => {
  const part = PARTS[path.join(".")];
  if (part === undefined) return null;
  return { path, offset_bits: 0, size_bits: 32, composite: false, list: false, inline: false, child_count: 0, space: 0, refused: null, decoded: false, space_root: false, joined: false, ...part } as TemplateNode;
};
const src: TreeSource = {
  node: (path): TemplateReply<TemplateNode> => {
    const n = node(path);
    return n === null ? { status: "error", message: "no such field" } : { status: "ok", node: n };
  },
  children: () => ({ status: "error", message: "not asked for" }),
};

test("the decoded run and the structure are drawn as the string", () => {
  assert.deepEqual(drawnPath([0, 1], node), [0, 1]);
  assert.deepEqual(drawnPath([0, 1, 0], node), [0, 1]);
  assert.deepEqual(drawnPath([0, 1, 0, 0], node), [0, 1]);
  assert.deepEqual(drawnPath([0, 1, 0, 0, 13], node), [0, 1, 0, 0, 13]);
  assert.deepEqual(drawnPath([0, 0], node), [0, 0]);
  assert.deepEqual(drawnPath([], node), []);
});

test("a field of the structure is listed under the string", () => {
  assert.deepEqual(listedUnder([0, 1, 0, 0, 13], node), [0, 1]);
  assert.deepEqual(listedUnder([0, 1], node), [0]);
});

test("the listing is sent to the string for what is folded into it, and to a field for the field", () => {
  assert.deepEqual(rowPath(src, [0, 1, 0]), [0, 1]);
  assert.deepEqual(rowPath(src, [0, 1, 0, 0]), [0, 1]);
  assert.deepEqual(rowPath(src, [0, 1, 0, 0, 13]), [0, 1, 0, 0, 13]);
});

test("the string offers to open its decoded run", () => {
  const config = node([0, 1]) as TemplateNode;
  assert.deepEqual(foldedStream(config), [0, 1, 0]);
  assert.deepEqual(streamOffer([0, 1], config, null), { open: [0, 1, 0], joined: false });
  assert.equal(streamOffer([0, 0], node([0, 0]) as TemplateNode, null), null);
});

test("the trail names the string once on the way to a field", () => {
  const at = (path: number[]): [string, string, boolean][] => trailItems(path, node).map((i) => [i.label, i.path.join("."), i.here]);
  assert.deepEqual(at([0, 1, 0, 0, 13]), [
    ["file (Dump)", "", false],
    ["Card", "0", false],
    ["Config (hex)", "0.1", false],
    ["encoder", "0.1.0.0.13", true],
  ]);
  assert.deepEqual(at([0, 1, 0]).at(-1), ["Config (hex)", "0.1", true]);
  assert.deepEqual(at([0, 1]).at(-1), ["Config (hex)", "0.1", true]);
});

test("an element of a list read from the string is numbered after the string", () => {
  const listed = (path: readonly number[]): TemplateNode | null => {
    const n = node(path);
    if (path.join(".") === "0.1.0.0") return { ...(n as TemplateNode), list: true };
    return n;
  };
  assert.deepEqual(trailItems([0, 1, 0, 0, 13], listed).map((i) => i.label).slice(-2), ["Config (hex)", "Config[13]"]);
});

test("the template panel reads the decoded run as the string's one child", () => {
  const doc = { templateNode: src.node, templateChildren: src.children as (path: readonly number[], from: number, to: number) => TemplateReply<TemplateNode[]> };
  assert.equal(treeCount(node([0, 1]) as TemplateNode), 1);
  assert.equal(treeCount(node([0, 1, 0, 0]) as TemplateNode), 15);
  const kids = treeChildren(doc, [0, 1], 0, 256);
  assert.deepEqual(kids.status === "ok" ? kids.node.map((k) => k.path) : null, [[0, 1, 0]]);
  assert.equal(treeChildren(doc, [0], 0, 256).status, "error", "any other node is asked for its own children");
});

/** A JSON string whose hex digits are `count` one-byte values, with another
 *  member after it, and the decoded run and list between it and the values. */
function longList(count: number): TreeSource {
  const base = { composite: false, list: false, inline: false, child_count: 0, space: 0, refused: null, decoded: false, space_root: false, joined: false, lsb_first: false, absent: false, read_at: null, read_as: null, consumed_by: null, locates: false, machinery: null, contents: false, framed: false, line: null, value: "", edit_text: "", kind: "uint", problems_within: [0, 0] };
  const make = (path: number[], name: string, at: number, bits: number, more: object = {}): TemplateNode => ({ ...base, path, name, type: "hex", offset_bits: at, size_bits: bits, value_bytes: bits / 8, value_offset_bits: at, ...more }) as unknown as TemplateNode;
  const string = count * 16;
  const nodes: Record<string, TemplateNode> = {
    "": make([], "Card", 0, string + 64, { composite: true, child_count: 2, kind: "composite", type: "Card" }),
    "0": make([0], "locks", 0, string, { composite: true, child_count: count, kind: "str", value: "00", unit: "item", fields_at: [0, 0, 0] }),
    "0.0": make([0, 0], "locks", 0, string, { composite: true, child_count: 1, decoded: true, codec_kind: "encoding" }),
    "1": make([1], "random", string, 64),
  };
  return {
    node: (path) => {
      const n = nodes[path.join(".")];
      return n === undefined ? { status: "error", message: "no such field" } : { status: "ok", node: n };
    },
    children: (path, from, to) => {
      if (path.join(".") === "0") return { status: "ok", node: Array.from({ length: to - from }, (_, i) => make([0, 0, 0, from + i], `[${from + i}]`, (from + i) * 8, 8, { space: 1 })) };
      return { status: "ok", node: path.length === 0 ? [nodes["0"], nodes["1"]].slice(from, to) as TemplateNode[] : [] };
    },
  };
}

test("a long list read from a string offers the elements before and after the ones drawn", () => {
  const edges = (shown: [string, { from: number; to: number }][] = []): unknown[] =>
    flatten(longList(600), { ...emptyState, open: new Set(["0"]), shown: new Map(shown) }).items
      .filter((i) => i.kind === "more" || i.kind === "gap")
      .map((i) => (i.kind === "more" ? [i.side, i.remaining, i.path.join("."), i.sizeBits] : i.kind));
  assert.deepEqual(edges(), [["later", 400, "0", 0]]);
  assert.deepEqual(edges([["0", { from: 300, to: 500 }]]), [["earlier", 300, "0", 0], ["later", 100, "0", 0]]);
  assert.deepEqual(edges([["0", { from: 400, to: 600 }]]), [["earlier", 400, "0", 0]]);
});

test("the report's walk collects the decoded run folded into a string", () => {
  const src = longList(3);
  const doc = { templateNode: src.node, templateChildren: src.children } as unknown as Doc;
  const walk = walkTemplate(doc);
  assert.ok(walk !== WAIT);
  assert.deepEqual(walk.streams.map((s) => s.path), [[0, 0]]);
  assert.equal(walk.partial, false);
});
