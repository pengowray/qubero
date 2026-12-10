// Joined streams the template offers to open wherever the cursor is. A
// Proxmark3 dump's `memory` is joined from the JSON's blocks and takes up no
// bytes of the file, so the cursor never lands on it and the offer on its
// own field would never show. The template names such fields on the root
// (`StructDef::open_anywhere`), and only those are offered: asking every
// root field whether it is such a stream would walk every part of every
// stitched stream in a file the size of a BAM.

import type { TemplateNode, TemplateReply } from "./doc.ts";

type Nodes = { templateNode(path: readonly number[]): TemplateReply<TemplateNode> };

/** The root's fields the template offers to open wherever the cursor is,
 *  with their names. Empty for nearly every file, after one look at the
 *  root. */
export function openAnywhere(doc: Nodes): { path: number[]; name: string }[] {
  const root = doc.templateNode([]);
  if (root.status !== "ok") return [];
  const out: { path: number[]; name: string }[] = [];
  for (const i of root.node.open_anywhere ?? []) {
    const n = doc.templateNode([i]);
    if (n.status === "ok") out.push({ path: [i], name: n.node.name });
  }
  return out;
}

/** Whether the field at `path` is one the template offers to open wherever
 *  the cursor is. Only a field of the root can be. */
export function opensAnywhere(doc: Nodes, path: readonly number[]): boolean {
  if (path.length !== 1) return false;
  const root = doc.templateNode([]);
  return root.status === "ok" && (root.node.open_anywhere ?? []).includes(path[0]!);
}
