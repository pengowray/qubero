import assert from "node:assert/strict";
import test from "node:test";

import type { Doc, TemplateNode, TemplateReply } from "../src/doc.ts";
import { pruned, type Pool, type TreeNode } from "../src/treemap.ts";
import { structureTree } from "../src/treemapdata.ts";

const POOL: Pool = { under: 20, name: (n) => `${n} others`, detail: () => "" };
const box = (key: string, value: number, children?: readonly TreeNode[]): TreeNode => ({ key, name: key, value, color: "", ...(children === undefined ? {} : { children }) });
const names = (n: TreeNode): string[] => (n.children ?? []).map((k) => k.name);

test("parts of no bytes do not make the one part that has bytes look too small to draw", () => {
  // A tag dump: the JSON is the whole file, and the tag's memory, joined from
  // it, takes no bytes of its own.
  const json = box("json", 546, [box("Card", 127), box("blocks", 356), box("comments", 63)]);
  const drawn = pruned(box("file", 546, [json, box("memory", 0)]), 220 * 168, 0, POOL);
  assert.deepEqual(names(drawn), ["json"]);
  assert.deepEqual(names(drawn.children?.[0] as TreeNode), ["Card", "blocks", "comments"]);
});

test("parts too small to draw are counted without the ones of no bytes", () => {
  const drawn = pruned(box("file", 100_000, [box("body", 99_980), box("a", 10), box("b", 10), box("worked out", 0)]), 220 * 168, 0, POOL);
  assert.deepEqual(names(drawn), ["body", "2 others"]);
});

test("a picture whose parts are all too small to draw says how many there are", () => {
  const tiny = Array.from({ length: 10_000 }, (_, i) => box(String(i), 1));
  assert.deepEqual(names(pruned(box("file", 10_000, tiny), 220 * 168, 0, POOL)), ["10000 others"]);
  // A box in the picture is drawn solid, and opens.
  const inner = pruned(box("file", 10_100, [box("list", 10_000, tiny), box("after", 100)]), 220 * 168, 0, POOL);
  assert.deepEqual([names(inner), inner.children?.[0]?.children], [["list", "after"], undefined]);
});

/** A document whose root has `n` children, answered with `kids`. */
function docOf(bytes: number, n: number, kids: TemplateReply<TemplateNode[]>): Doc {
  const root = { path: [], space: 0, name: "file", type: "File", kind: "struct", offset_bits: 0, size_bits: bytes * 8, composite: true, child_count: n };
  return {
    template: "t",
    lengthBits: bytes * 8,
    templateNode: () => ({ status: "ok", node: root }),
    templateChildren: () => kids,
  } as unknown as Doc;
}
const field = (i: number, name: string, at: number, bytes: number): TemplateNode =>
  ({ path: [i], space: 0, name, type: "bytes", kind: "bytes", offset_bits: at * 8, size_bits: bytes * 8, composite: false, child_count: 0 }) as unknown as TemplateNode;

test("fields before one whose place depends on unknown bytes are drawn, and the rest says why", () => {
  const doc = docOf(100, 3, { status: "error", message: "marked unknown in the file", state: "unknown", ready: [field(0, "head", 0, 40)] });
  const t = structureTree(doc, null, 220 * 168);
  assert.equal(t.none, null);
  assert.deepEqual(t.root.children?.map((k) => [k.name, k.value / 8]), [["head", 40], ["unmapped", 60]]);
  assert.equal(t.root.children?.[1]?.detail, "layout depends on unknown bytes\nmarked unknown in the file");
});

test("a file whose parts would not read, or are still being read, says so in place of a map", () => {
  assert.equal(structureTree(docOf(100, 3, { status: "error", message: "unexpected end" }), null, 220 * 168).none, "unexpected end");
  assert.match(structureTree(docOf(100, 3, { status: "pending", reachedBytes: 0 }), null, 220 * 168).none ?? "", /…/);
});

test("what a compressed run unpacks to is not drawn as bytes of the file", () => {
  const unpacked = { ...field(0, "unpacked", 0, 960), space: 1 };
  const blocks = docOf(100, 2, { status: "ok", node: [unpacked, field(1, "blocks", 0, 100)] });
  assert.deepEqual(structureTree(blocks, null, 220 * 168).root.children?.map((k) => [k.name, k.value / 8]), [["blocks", 100]]);
  // With nothing else under it, the run is one box of its own.
  const only = structureTree(docOf(100, 1, { status: "ok", node: [unpacked] }), null, 220 * 168);
  assert.deepEqual([only.none, only.root.children, only.root.value / 8], [null, undefined, 100]);
});
