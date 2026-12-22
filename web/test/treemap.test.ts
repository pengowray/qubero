import assert from "node:assert/strict";
import test from "node:test";

import type { Doc, TemplateNode, TemplateReply } from "../src/doc.ts";
import { fieldAt } from "../src/fieldat.ts";
import { pruned, type Pool, type TreeNode } from "../src/treemap.ts";
import { boxTitle, structureTree } from "../src/treemapdata.ts";
import { gapWords, isEmpty } from "../src/viz/iciclelayout.ts";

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
    space: 0,
    lengthBits: bytes * 8,
    templateNode: () => ({ status: "ok", node: root }),
    templateChildren: () => kids,
    spans: (from: number, to: number) => ({ status: "ok", node: [{ gap: true, path: [], offset_bits: 0, size_bits: to }] }),
    placedWalk: () => "whole",
    fieldAt(from: number, to: number) { return fieldAt(this as unknown as Doc, from, to); },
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
  const drawn = (doc: Doc) => structureTree(doc, null, 220 * 168).root.children?.map((k) => [k.name, k.value / 8, k.children?.map((c) => c.name)]);
  assert.deepEqual(drawn(blocks), [["blocks", 100, undefined]]);

  // A run with nothing but the stream under it is one box in the file, unless
  // the stream has a byte for each of its own.
  const run = { ...field(0, "run", 0, 100), composite: true, child_count: 1 };
  const within = (bytes: number, beside: readonly TemplateNode[] = []): Doc => {
    const doc = docOf(100, 1, { status: "ok", node: [run] });
    const stream = { ...field(0, "unpacked", 0, bytes), path: [0, 0], space: 1 };
    return { ...doc, templateNode: (p: number[]) => (p.length === 0 ? doc.templateNode([]) : { status: "ok", node: run }), templateChildren: (p: number[]) => ({ status: "ok", node: p.length === 0 ? [run] : [stream, ...beside] }) } as unknown as Doc;
  };
  assert.deepEqual(drawn(within(960)), [["run", 100, undefined]]);
  assert.deepEqual(drawn(within(100)), [["run", 100, ["unpacked"]]]);
  // Opened, the run is what it unpacks to, and the line above it gives its
  // own size.
  const t = structureTree(within(960), { path: [0] }, 220 * 168);
  const opened = t.root;
  assert.deepEqual([t.field?.sizeBits, t.field?.inStream], [800, false]);
  assert.deepEqual([opened.value / 8, opened.children?.map((k) => [k.name, k.value / 8])], [960, [["unpacked", 960]]]);
  // The blocks of the packed run are beside it there.
  const both = structureTree(within(960, [{ ...field(1, "blocks", 0, 100), path: [0, 1] }]), { path: [0] }, 220 * 168).root;
  assert.deepEqual([both.value / 8, both.children?.map((k) => [k.name, k.value / 8])], [1060, [["unpacked", 960], ["blocks", 100]]]);
  // A place in the stream is no place in the file for a press to go to.
  assert.equal(opened.children?.[0]?.range, undefined);
});

/** A document of `nodes`, each by its path. A path ending in a name that is a
 *  list of fields is asked for by `templateChildren`. */
function treeDoc(bytes: number, nodes: readonly TemplateNode[], more: Partial<Doc> = {}): Doc {
  const under = (p: readonly number[]): TemplateNode[] => nodes.filter((n) => n.path.length === p.length + 1 && p.every((i, d) => n.path[d] === i));
  const all = nodes.map((n) => ({ ...n, child_count: under(n.path).length, composite: under(n.path).length > 0 }));
  const at = (p: readonly number[]): TemplateNode | undefined => all.find((n) => n.path.join() === p.join());
  const size = (n: TemplateNode): number => n.offset_bits + n.size_bits;
  return {
    template: "t",
    space: 0,
    lengthBits: bytes * 8,
    templateNode: (p: number[]) => ({ status: "ok", node: at(p) }),
    templateChildren: (p: number[], from: number, to: number) => ({ status: "ok", node: under(p).slice(from, to).map((n) => at(n.path)) }),
    // The deepest field at `from`, or the whole of the gap it is in, as the
    // core's index answers it.
    spans: (from: number, to: number) => {
      const here = all.filter((n) => n.space === 0 && n.offset_bits <= from && from < size(n)).sort((a, b) => b.path.length - a.path.length)[0];
      const deep = here !== undefined && (here.path.length > 0 && !here.composite);
      const leaves = all.filter((n) => n.space === 0 && !n.composite && n.size_bits > 0);
      const next = Math.min(to, ...leaves.filter((n) => n.offset_bits > from).map((n) => n.offset_bits));
      const last = Math.max(0, ...leaves.filter((n) => size(n) <= from).map(size));
      return { status: "ok", node: [deep ? { gap: false, path: here.path, offset_bits: here.offset_bits, size_bits: here.size_bits } : { gap: true, path: [], offset_bits: last, size_bits: next - last }] };
    },
    placedWalk: () => "whole",
    fieldAt(from: number, to: number) { return fieldAt(this as unknown as Doc, from, to); },
    ...more,
  } as unknown as Doc;
}
const at = (path: readonly number[], name: string, from: number, bytes: number, space = 0): TemplateNode => ({ ...field(0, name, from, bytes), path, space }) as TemplateNode;
const PX = 1000 * 600;
const inner = (n: TreeNode | undefined): (string | number)[][] => (n?.children ?? []).filter((k) => k.value > 0).map((k) => [k.name, k.value / 8, (k.range?.offsetBits ?? -8) / 8]);

test("an opened field keeps its own size, and a field in a stream has no share of the file", () => {
  // A zlib field of 80 bytes that unpacks to 1,000, with a stream in that.
  const doc = treeDoc(100, [at([], "f", 0, 100), at([0], "head", 0, 20), { ...at([1], "data", 20, 80), decoded: true, codec_kind: "compression" }, at([1, 0], "rows", 0, 1000, 1), at([1, 0, 0], "pixels", 0, 4000, 2), at([1, 0, 1], "a", 0, 400, 1), at([1, 0, 2], "b", 400, 600, 1), at([1, 1], "blocks", 20, 80)]);
  const field1 = structureTree(doc, { path: [1] }, PX).field;
  assert.deepEqual(field1, { sizeBits: 640, inStream: false, unpacks: "Unpacked size: 1000 B" });
  const t = structureTree(doc, { path: [1, 0] }, PX);
  assert.deepEqual([t.field?.sizeBits, t.field?.inStream, t.root.range], [8000, true, undefined]);
  assert.equal(t.root.children?.every((k) => k.range === undefined && k.inStream === true), true);
  // The box in the file says there is a stream in it.
  const shut = structureTree(doc, null, PX).root.children?.[1];
  assert.match(boxTitle(shut as TreeNode, 0.8, "bits", null), /^data · 80 B · 80% of file · @0x14\nbytes\nUnpacked size: 1000 B\nDouble-click to open$/);
});

test("runs of a long list in a stream have no address in the file", () => {
  const codes = Array.from({ length: 5000 }, (_, i) => at([0, 0, i], `[${i}]`, i, 1, 1));
  const doc = treeDoc(100, [at([], "f", 0, 100), at([0], "data", 0, 100), at([0, 0], "codes", 0, 5000, 1), ...codes]);
  const t = structureTree(doc, { path: [0, 0] }, 220 * 168);
  const run = t.root.children?.[1];
  assert.deepEqual([run?.span !== undefined, run?.range, run?.inStream], [true, undefined, true]);
  const opened = structureTree(doc, { path: [0, 0], span: run!.span! }, 220 * 168);
  assert.deepEqual([opened.root.range, opened.field?.inStream, opened.field?.sizeBits], [undefined, true, run!.value]);
});

test("a stream directly under the root is named under the map", () => {
  // The tab of an unpacked stream, which holds another, and a joined stream
  // that takes no bytes where it is declared.
  const doc = treeDoc(100, [at([], "f", 0, 100), at([0], "data", 0, 25, 2), at([1], "blocks", 0, 100), at([2], "memory", 100, 0), at([2, 0], "contents", 0, 48, 3)]);
  const t = structureTree(doc, null, PX);
  assert.deepEqual(inner(t.root), [["blocks", 100, 0]]);
  assert.deepEqual(t.streams, [{ name: "data", path: [0], sizeBits: 200 }, { name: "memory", path: [2, 0], sizeBits: 384 }]);
  assert.deepEqual(structureTree(doc, { path: [0] }, PX).streams, []);
});

test("fields placed away from where they are declared are drawn at their bytes", () => {
  const nodes = [at([], "f", 0, 8), at([0], "magic", 0, 8), at([1], "schema", 8, 0), at([1, 0], "schema", 60, 30), at([2], "batches", 8, 0), at([2, 0], "[0]", 10, 40)];
  const t = structureTree(treeDoc(100, nodes), null, PX);
  assert.deepEqual(inner(t.root), [["File", 8, 0], ["unmapped", 2, 8], ["batches [0] bytes", 40, 10], ["unmapped", 10, 50], ["schema", 30, 60], ["unmapped", 10, 90]]);
  assert.deepEqual(t.root.children?.[4]?.path, [1, 0]);
  // Where fields inside an opened one are placed in the bytes it leaves.
  const held = [at([], "f", 0, 100), at([0], "buffer", 0, 100), at([0, 0], "root", 0, 4), at([0, 1], "table", 4, 0), at([0, 1, 0], "table", 20, 80)];
  assert.deepEqual(inner(structureTree(treeDoc(100, held), { path: [0] }, PX).root), [["root", 4, 0], ["unmapped", 16, 4], ["table", 80, 20]]);
});

test("bytes are unmapped only when the index says no field covers them", () => {
  const nodes = [at([], "f", 0, 20), at([0], "head", 0, 20)];
  const named = (more: Partial<Doc>): (string | undefined)[] => {
    const rest = structureTree(treeDoc(100, nodes, more), null, PX).root.children?.at(-1);
    return [rest?.name, rest?.detail];
  };
  assert.deepEqual(named({}), ["unmapped", "no field covers these bytes"]);
  const may = "these bytes may have fields that the map does not show";
  assert.deepEqual(named({ space: 3 }), ["rest of file", may]);
  assert.deepEqual(named({ spans: () => ({ status: "error", message: "" }) } as unknown as Partial<Doc>), ["rest of file", may]);
  assert.deepEqual(named({ spans: () => ({ status: "pending", reachedBytes: 0 }) } as unknown as Partial<Doc>), ["not read yet", undefined]);
  assert.deepEqual(named({ placedWalk: () => "going" }), ["rest of file", may]);
  assert.deepEqual(named({ placedWalk: () => "stopped" }), ["rest of file", may]);
  // The braces of a JSON object are its own.
  const json = treeDoc(100, [at([], "f", 0, 100), { ...at([0], "json", 0, 100), framed: true }, at([0, 0], "a", 40, 60)], { spans: () => ({ status: "ok", node: [{ gap: false, path: [0], offset_bits: 0, size_bits: 320 }] }) } as unknown as Partial<Doc>);
  assert.deepEqual(inner(structureTree(json, { path: [0] }, PX).root), [["syntax", 40, 0], ["a", 60, 40]]);

  // In order draws the same bytes as a bar, with the same words.
  const doc = treeDoc(100, nodes);
  assert.deepEqual([isEmpty(doc, undefined, 160, 800), isEmpty(doc, undefined, 0, 800), isEmpty({ ...doc, space: 3 } as Doc, undefined, 160, 800)], [true, false, null]);
  assert.equal(isEmpty({ ...doc, placedWalk: () => "going" } as Doc, undefined, 160, 800), null);
  assert.deepEqual([true, false, null].map((e) => gapWords({}, e).name), ["unmapped", "rest of file", "rest of file"]);
});

test("the reply for every child decides what is said while there is no map", () => {
  const part = (status: object): Doc => {
    const doc = docOf(100, 3, { status: "ok", node: [field(0, "head", 0, 40)] });
    return { ...doc, templateChildren: (_: number[], from: number, to: number) => (to - from === 1 ? { status: "ok", node: [field(0, "head", 0, 40)] } : status) } as unknown as Doc;
  };
  assert.match(structureTree(part({ status: "pending", reachedBytes: 0 }), null, PX).none ?? "", /…/);
  assert.equal(structureTree(part({ status: "error", message: "unexpected end" }), null, PX).none, "unexpected end");
});

test("fields of no bytes do not hide the stream that stands for a run, or a run's own bytes", () => {
  const run = (bytes: number): Doc => treeDoc(100, [at([], "f", 0, 100), at([0], "run", 0, 100), at([0, 0], "count", 0, 0), at([0, 1], "image", 0, bytes, 1)]);
  assert.deepEqual(names(structureTree(run(100), null, PX).root.children?.[0] as TreeNode), ["count", "image"]);
  // No stream, and nothing with bytes: the run is said to have no field there.
  const bare = treeDoc(100, [at([], "f", 0, 100), at([0], "run", 0, 100), at([0, 0], "count", 0, 0)]);
  assert.deepEqual(names(structureTree(bare, null, PX).root.children?.[0] as TreeNode), ["count", "unmapped"]);
});

test("a tree is settled when every reply was there and the walk for placed fields is over", () => {
  const nodes = [at([], "f", 0, 20), at([0], "head", 0, 20)];
  const state = (more: object): unknown[] => {
    const t = structureTree(treeDoc(100, nodes, more as Partial<Doc>), null, PX);
    return [t.settled, t.again];
  };
  assert.deepEqual(state({}), [true, false]);
  assert.deepEqual(state({ placedWalk: () => "stopped" }), [true, false]);
  assert.deepEqual(state({ placedWalk: () => "going" }), [false, true]);
  assert.deepEqual(state({ spans: () => ({ status: "pending", reachedBytes: 0 }) }), [false, false]);
});

test("a gap found while the walk for placed fields ends is asked about again", () => {
  const gap = { status: "ok", node: [{ gap: true }] }, found = { status: "ok", node: [{ gap: false }] };
  let asked = 0;
  const doc = { placedWalk: () => (asked === 0 ? "going" : "whole"), spans: () => (asked++ === 0 ? gap : found) } as unknown as Doc;
  assert.deepEqual(fieldAt(doc, 0, 8), { reply: found, walk: "whole" });
  assert.equal(asked, 2);
});
