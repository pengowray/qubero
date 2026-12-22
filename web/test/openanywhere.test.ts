// Which joined streams are offered to open wherever the cursor is: only the
// root fields the template names, found without asking about anything inside
// them.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { TemplateNode, TemplateReply } from "../src/doc.ts";
import { openAnywhere, opensAnywhere } from "../src/openanywhere.ts";

/** A document whose nodes are `nodes` by path key, recording every path asked. */
function doc(nodes: Record<string, Partial<TemplateNode>>) {
  const asked: string[] = [];
  return {
    asked,
    templateNode(path: readonly number[]): TemplateReply<TemplateNode> {
      const key = path.join(".");
      asked.push(key);
      const n = nodes[key];
      return n === undefined ? { status: "error", message: "no such path" } : { status: "ok", node: n as TemplateNode };
    },
  };
}

test("a Proxmark3 dump offers its memory, by the root's word", () => {
  const d = doc({ "": { name: "ProxmarkDump", open_anywhere: [1] }, "0": { name: "json" }, "1": { name: "memory", size_bits: 0 } });
  assert.deepEqual(openAnywhere(d), [{ path: [1], name: "memory" }]);
  assert.equal(opensAnywhere(d, [1]), true);
  assert.equal(opensAnywhere(d, [0]), false);
  assert.equal(opensAnywhere(d, [1, 0]), false);
  assert.ok(!d.asked.includes("1.0"), "nothing inside the stream is asked about");
});

test("a root with a zero-byte joined stream the template does not name offers nothing", () => {
  // A PNG's scanlines, a gzip's decoded bytes: the shape that used to match.
  const d = doc({ "": { name: "file", composite: true, child_count: 2 }, "0": { name: "chunks" }, "1": { name: "image", size_bits: 0, composite: true, child_count: 1 } });
  assert.deepEqual(openAnywhere(d), []);
  assert.equal(opensAnywhere(d, [1]), false);
  assert.deepEqual(d.asked, ["", ""], "only the root is asked about");
});

test("a dump whose memory field is absent offers nothing", () => {
  // A FM11RF08S nonce capture without the card's data.
  const d = doc({ "": { name: "ProxmarkDump", open_anywhere: [1] }, "0": { name: "json" }, "1": { name: "memory", size_bits: 0, absent: true } });
  assert.deepEqual(openAnywhere(d), []);
});
