// A JSON string of hex digits read as a structure, such as the `Config` of a
// Proxmark3 dump, is three nodes with one name in the core's tree: the string,
// the decoded run over its digits, and the structure. Every view draws the
// string alone, and lists the structure's fields as its children. The core
// answers `templateNode` and `templateChildren` that way, with the structure's
// path in `fields_at`. The run and the structure still have paths, which the
// cursor, an origin or the stream's own tab may name, so a view that has one
// of those needs the string it is drawn as.

import type { TemplateNode, TemplateReply } from "./doc.ts";

type Folded = Pick<TemplateNode, "fields_at">;

/** The decoded run under a string drawn with its structure's fields, which is
 *  what opens as a tab. Null for every other node. */
export function foldedStream(n: Folded): readonly number[] | null {
  return n.fields_at === undefined ? null : n.fields_at.slice(0, -1);
}

/** How many steps of `path` the row of `n`, the node `depth` steps down it,
 *  stands for: `depth` itself for every node but a folded string, whose row
 *  also stands for the run and the structure below it. */
export function foldedDepth(n: Folded, depth: number, path: readonly number[]): number {
  return n.fields_at === undefined ? depth : Math.min(path.length, n.fields_at.length);
}

/** The path of the node a view draws for `path`: the string, for the run or
 *  the structure folded into one, and `path` itself for anything else. */
export function drawnPath(path: readonly number[], node: (path: readonly number[]) => Folded | null): readonly number[] {
  for (const up of [1, 2]) {
    const depth = path.length - up;
    if (depth < 1) break;
    const at = path.slice(0, depth);
    const n = node(at);
    if (n?.fields_at !== undefined && path.length <= n.fields_at.length) return at;
  }
  return path;
}

/** The path of the node `path` is listed under: the string, for a field of a
 *  structure folded into one, and the node one step up for anything else. */
export function listedUnder(path: readonly number[], node: (path: readonly number[]) => Folded | null): readonly number[] {
  return drawnPath(path.slice(0, -1), node);
}

/** How many children a node has in the core's tree, where child `i` of a node
 *  is at the node's path and then `i`. The template panel follows a path
 *  against the text of the template, which the decoded run and the structure
 *  are both steps of, so it reads the tree and not what views draw. */
export function treeCount(n: Folded & Pick<TemplateNode, "child_count">): number {
  return n.fields_at === undefined ? n.child_count : 1;
}

/** The children `treeCount` counts. A folded string has one, its run. */
export function treeChildren(
  doc: {
    templateNode(path: readonly number[]): TemplateReply<TemplateNode>;
    templateChildren(path: readonly number[], from: number, to: number): TemplateReply<TemplateNode[]>;
  },
  path: readonly number[],
  from: number,
  to: number,
): TemplateReply<TemplateNode[]> {
  const n = doc.templateNode(path);
  if (n.status !== "ok" || n.node.fields_at === undefined) return doc.templateChildren(path, from, to);
  if (from > 0 || to < 1) return { status: "ok", node: [] };
  const run = doc.templateNode([...path, 0]);
  return run.status === "ok" ? { status: "ok", node: [run.node] } : run;
}
