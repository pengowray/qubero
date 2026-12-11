// What the inspector offers to open from a run of bytes (`openplan.ts`): a
// ZIP entry's data packed with a method nothing here unpacks is described
// and not opened, and any other run of bytes opens as it is.

import { test } from "node:test";
import assert from "node:assert/strict";

import { openPlan } from "../src/openplan.ts";
import type { Doc, TemplateNode } from "../src/doc.ts";

/** A bytes field with only what a plan reads. */
function bytesNode(name: string, path: readonly number[], extra: Partial<TemplateNode> = {}): TemplateNode {
  return {
    name,
    path,
    kind: "bytes",
    composite: false,
    offset_bits: 64 * 8,
    size_bits: 16 * 8,
    space: 0,
    value: "",
    edit_text: "",
    ...extra,
  } as unknown as TemplateNode;
}

/** A number field, as `numberField` reads one. */
function numberNode(name: string, value: number): TemplateNode {
  return { name, kind: "enum", composite: false, value: `method ${value} (${value})`, edit_text: "" } as unknown as TemplateNode;
}

/** A ZIP document whose field at `parent` has `children`. */
function zipDoc(parent: string, children: readonly TemplateNode[]): Doc {
  return {
    name: "bundle.zip",
    isZip: true,
    templateChildren: (path: readonly number[]) =>
      path.join(".") === parent ? { status: "ok", node: children } : { status: "ok", node: [] },
    fieldText: () => ({ status: "ok", node: { text: "", truncated: false } }),
  } as unknown as Doc;
}

test("a ZIP entry's data packed with a method nothing here unpacks is described, not opened", () => {
  const data = bytesNode("data", [0, 0, 1, 14], { held: { name: "a.bin", from: { kind: "field", field: "name" } } });
  const doc = zipDoc("0.0.1", [numberNode("compression", 99), data]);
  const plan = openPlan(doc, [0, 0, 1, 14], data);
  assert.equal(plan?.name, "a.bin");
  assert.equal(plan?.load, null);
  assert.match(plan?.detail ?? "", /can't decompress/);
});

test("an extra field's data in a ZIP opens as it is", () => {
  // `records[0].body.extra[0].data`: beside it are the extra field's id and
  // size, and no `compression`.
  const data = bytesNode("data", [0, 0, 1, 13, 0, 2]);
  const doc = zipDoc("0.0.1.13.0", [bytesNode("id", [0, 0, 1, 13, 0, 0]), bytesNode("size", [0, 0, 1, 13, 0, 1]), data]);
  const plan = openPlan(doc, [0, 0, 1, 13, 0, 2], data);
  assert.equal(plan?.name, "data");
  assert.notEqual(plan?.load, null);
  assert.doesNotMatch(plan?.detail ?? "", /decompress/);
});

test("a field with bytes that cannot be read is not offered", () => {
  const doc = zipDoc("", []);
  const key = bytesNode("key_a", [0], { unread: { bits: 8, of: 128, state: "unknown", why: "" } });
  assert.equal(openPlan(doc, [0], key), null);
  assert.notEqual(openPlan(doc, [0], bytesNode("key_a", [0])), null);
});
