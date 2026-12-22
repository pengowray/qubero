/**
 * The four trees the treemap can draw, built from what the document knows.
 *
 * Each mode is one answer to "divide the file by what": by the structure the
 * template found, by the kind of field, by the value of each byte, or by the
 * value of each bit. The widget itself knows none of this; it takes a tree of
 * values with colours already chosen. What is here is the four ways of getting
 * one, and the honesty that has to go with them.
 *
 * The honesty is the awkward part. Two of these modes read the whole file and
 * a file can be a gigabyte, so a tree is asked for while the reading is part
 * way through. Leaving out what has not been read yet would be the easy thing
 * and the wrong one: the areas would still add up to the whole box, so a map
 * of the first five per cent of a file would fill the panel and look like the
 * file. So what has not been read is a box of its own, drawn empty, and it
 * shrinks as the reading gets on.
 *
 * The colours are the other shared thing. Structure and Field type both paint
 * by `fieldClass`, so a box is the same colour in both and the same colour the
 * hex view gives those bytes; Byte value paints by the classes the rail's map
 * above it already has a legend for. Four pictures of one file that agreed
 * about nothing would be four pictures nobody could hold together.
 */

import type { Doc, KindTotal, KindTotals, TemplateNode } from "./doc.ts";
import { byteClassColor, fieldClass, UNMAPPED_COLOR } from "./fieldstyle.ts";
import { byteText, formatBytes, formatOffset, percentText } from "./format.ts";
import { childWord, codecWords, countText, GAP_LABEL, KIND_LABEL, NO_TEMPLATE_HINT, REPORT, TREEMAP, UNREAD } from "./strings.ts";
import type { TreeNode } from "./treemap.ts";

/** Which key the file's bytes are divided by. `order` is the one mode that
 *  is not a treemap: the template's tree in file order, one row per depth,
 *  drawn by `viz/icicle.ts`. It is here so the panel's picker, trail and
 *  corner button serve it as they serve the other five, and it sits next to
 *  Structure because it is the same tree with position kept. */
export type TreemapMode = "structure" | "order" | "classes" | "kinds" | "bytes" | "bits";

export const TREEMAP_MODES: readonly TreemapMode[] = ["structure", "order", "classes", "kinds", "bytes", "bits"];

/** The modes drawn from the template, which a file without one cannot draw
 *  and which read the template rather than scan the bytes. */
export function readsTemplate(mode: TreemapMode): boolean {
  return mode === "structure" || mode === "order" || mode === "kinds";
}

/** How the caller says what a box is worth: bits everywhere except the byte
 *  histogram, whose numbers are counts of a value rather than sizes of a run.
 *  The distinction is only in the wording, since a treemap divides by share. */
export type Unit = "bits" | "count";

/** A box the caller can point at, with what it took to say so. */
export type TreemapTree = {
  readonly root: TreeNode;
  readonly unit: Unit;
  /** Null when everything the mode covers has been read. Otherwise the line to
   *  put under the map while it is still being read. */
  readonly progress: string | null;
  /** Shown instead of the map: no template, or a reading that failed. */
  readonly none: string | null;
  /** Lay the children out in the order given rather than largest first. */
  readonly ordered?: boolean;
  /** Set when the picture is of one field and some of what is drawn is in a
   *  stream unpacked or joined from the file. */
  readonly field?: RootField;
  /** True when every reply the picture needed was there, so that it stays the
   *  same until the document changes. */
  readonly settled?: boolean;
  /** True when building it again would find more fields, with nothing else to
   *  say so: the core looks for placed fields a part of the file at a time. */
  readonly again?: boolean;
  /** Streams directly inside what is drawn that have no box in it. */
  readonly streams?: readonly LeftOut[];
};

/** What the line above an opened field says about it. The boxes can come to
 *  more than the field does: a zlib field of 8 KiB opens into the 128 KiB it
 *  unpacks to. */
export type RootField = {
  readonly sizeBits: number;
  /** True for a field whose bytes are in a stream, which are not a share of
   *  the file and have no address in it. */
  readonly inStream: boolean;
  /** The size of the stream it unpacks to, as `TREEMAP.streamSize` says it. */
  readonly unpacks: string | null;
};

/** A stream the map leaves out, since its bytes are not bytes of the file.
 *  `path` is where a map of the stream is rooted. */
export type LeftOut = { readonly name: string; readonly path: readonly number[]; readonly sizeBits: number };

/** The smallest box worth drawing on its own, in square pixels. Under about
 *  four pixels each way there is nothing to point at, nothing to label and
 *  nothing to tell apart from its neighbour, so the rest go in one box that
 *  says how many they were. */
export const POOL_UNDER = 20;

// ---- structure ----

/**
 * The template's parts and what is inside them.
 *
 * Built from the template rather than from the outline the rail already
 * holds, which was the first thing tried and was wrong: the outline lists
 * *some* of a part's sub-parts, so a frame's children summed to a fraction of
 * the frame. A treemap lays children out to fill their parent whatever they
 * add up to, so the boxes came out several times too big and nothing said so.
 * Every set of boxes here tiles its parent, and where the children are more
 * than are worth reading, the rest is a box of its own.
 *
 * How deep it reads is decided by how big the boxes come out, not by a fixed
 * number of levels. Three levels everywhere was both too few and too many: a
 * file whose whole content hangs off one 99% child spent all three levels
 * getting to it and showed nothing, while a flat file read two levels that
 * were never going to be drawn. Reading follows the area, so the big side of
 * a lopsided file is read until the boxes are too small to see and the small
 * side is not read at all.
 */
export function structureTree(from: Doc, at: StructureAt, pixels: number): TreemapTree {
  const { doc, waits } = watched(from);
  const tree = treeOf(doc, at, pixels);
  return { ...tree, settled: !waits.reply && !waits.gaps, again: waits.gaps };
}

/** `doc` as the functions here read it, with a note of what it could not say
 *  yet: a reply still to come, or a gap found before the core had looked
 *  through the whole file for placed fields. */
function watched(doc: Doc): { doc: Reads; waits: { reply: boolean; gaps: boolean } } {
  const waits = { reply: false, gaps: false };
  const note = <R extends { readonly status: string }>(r: R): R => {
    if (r.status !== "ok" && r.status !== "error") waits.reply = true;
    return r;
  };
  return {
    waits,
    doc: {
      template: doc.template,
      space: doc.space,
      lengthBits: doc.lengthBits,
      templateNode: (path) => note(doc.templateNode(path)),
      templateChildren: (path, start, end) => note(doc.templateChildren(path, start, end)),
      fieldAt: (start, end) => {
        const at = doc.fieldAt(start, end);
        note(at.reply);
        if (at.walk === "going" && at.reply.status === "ok" && at.reply.node[0]?.gap !== false) waits.gaps = true;
        return at;
      },
    },
  };
}

/** What of the document the structure tree reads. */
type Reads = Pick<Doc, "template" | "space" | "lengthBits" | "templateNode" | "templateChildren" | "fieldAt">;

function treeOf(doc: Reads, at: StructureAt, pixels: number): TreemapTree {
  if (doc.template === null) return nothing(NO_TEMPLATE_HINT);
  const path = at?.path ?? [];
  const root = doc.templateNode(path);
  if (root.status === "error") return nothing(root.message);
  // No parts yet is not no parts: the listing walks the template as the bytes
  // arrive, and the picture fills in behind it.
  if (root.status !== "ok") return nothing(REPORT.reading);
  const area = Math.max(pixels, 1);
  const span = at?.span ?? null;
  const n = root.node;
  const node = span === null ? nodeTree(doc, n, path, 0, area) : runTree(doc, n, path, span, area);
  const kids = n.composite && n.child_count > 0 ? childrenDrawn(doc, n, path, span) : null;
  // No boxes for something that has parts: either the parts are still being
  // read, or they would not read, and the line under the map says which. The
  // same children the picture is drawn from are asked about, since the first
  // can have arrived when the rest have not.
  if (node.children === undefined && kids !== null) {
    if (kids.status === "error") return nothing(kids.message);
    if (kids.status !== "ok") return nothing(REPORT.reading);
  }
  const inStream = n.space !== 0;
  // In file order, not largest first. A structure's children are a sequence,
  // and laying them out in it is what makes this picture the same picture as
  // the map above it and the rows in the hex view: the header is at the top
  // left because it is at the front of the file, and a reader who opens a box
  // can see where in its parent it came from. The one box that is not in file
  // order is the pooled remainder, which is drawn faded and last because it
  // is not one place in the file at all.
  return {
    root: whole(doc, node, at, area),
    unit: "bits",
    progress: null,
    none: null,
    ordered: true,
    ...(at === null ? {} : { field: { sizeBits: span?.sizeBits ?? n.size_bits, inStream, unpacks: span === null ? unpacksTo(n, kids?.status === "ok" ? kids.node : []) : null } }),
    streams: span === null && kids !== null ? leftOut(doc, n, kids.status === "ok" ? kids.node : kids.status === "error" ? (kids.ready ?? []) : []) : [],
  };
}

/** The reply a picture of `path`, or of one run of its children, is drawn
 *  from. */
function childrenDrawn(doc: Reads, n: TemplateNode, path: readonly number[], span: Span | null): ReturnType<Reads["templateChildren"]> {
  const from = span?.from ?? 0;
  return doc.templateChildren(path, from, Math.min(span?.to ?? n.child_count, from + CHILDREN_MAX));
}

/** The line for the stream that `n` unpacks to, or null when it has none
 *  among `kids`. Every codec gives one stream; what a decoder's trace laid
 *  down beside it is in the packed bytes. */
function unpacksTo(n: TemplateNode, kids: readonly TemplateNode[]): string | null {
  const stream = kids.find((k) => k.space !== n.space && k.size_bits > 0);
  return stream === undefined || !n.decoded ? null : TREEMAP.streamSize(codecWords(n.codec_kind).out, formatBytes(Math.ceil(stream.size_bits / 8)));
}

/**
 * The streams directly under the root of the picture that it has no box for.
 *
 * In a map of the file, or of a stream in a tab of its own, what is unpacked
 * from those bytes is left out so that the boxes come to the whole (see
 * `insideOf`). A field inside is opened to see its stream, and the root has
 * nothing to open. A joined stream takes no bytes where it is declared, as a
 * tag dump's `memory` does, so its field has no box at any depth.
 */
function leftOut(doc: Reads, n: TemplateNode, kids: readonly TemplateNode[]): LeftOut[] {
  const out: LeftOut[] = [];
  const drawn = new Set(insideOf(kids, n, 0));
  let asks = JOINED_ASKS;
  for (const k of kids) {
    if (k.space !== n.space) {
      if (!drawn.has(k) && k.size_bits > 0) out.push({ name: nodeLabel(k), path: k.path, sizeBits: k.size_bits });
    } else if (k.size_bits === 0 && k.composite && k.child_count > 0 && asks-- > 0) {
      const inner = doc.templateChildren(k.path, 0, 1);
      const stream = inner.status === "ok" ? inner.node[0] : undefined;
      if (stream !== undefined && stream.space !== k.space && stream.size_bits > 0) out.push({ name: nodeLabel(k), path: stream.path, sizeBits: stream.size_bits });
    }
  }
  return out;
}

/** How many fields of no bytes are looked into for a joined stream. The
 *  formats that declare one have a handful at the top. */
const JOINED_ASKS = 40;

/**
 * The map's root made to be the file, whatever the template covers.
 *
 * A template that describes seven bytes of a file describes seven bytes, and a
 * treemap fills its box with whatever its children come to: a 375 MiB archive
 * nothing but the signature was read from drew one box called `signature`
 * across the whole panel. The picture said the file was its own magic number.
 *
 * So at the top the boxes are the template's root and, where the template
 * stops short, everything after it. The same rule every other mode follows and
 * the one this mode was missing: the areas are of the file, so a box's share
 * is its share of the file and no reading can inflate itself by having read
 * almost nothing.
 *
 * Only at the top. Inside an opened box the picture is that box, which is what
 * the trail and the caption above it say it is.
 */
function whole(doc: Reads, node: TreeNode, at: StructureAt, area: number): TreeNode {
  // `at` and not the path: a reader who opens the template's own box is rooted
  // at the same empty path the file is, and testing the path would wrap it
  // again and leave them where they started.
  if (at !== null) return node;
  const bits = doc.lengthBits;
  const after = (node.range?.offsetBits ?? 0) + node.value;
  if (bits <= after) return node;
  const beyond = stretch(doc, null, [], after, bits, 1, spanAsks(area), (b) => (area * b) / bits);
  return { key: "file", name: TREEMAP.root, value: bits, color: UNMAPPED_COLOR, children: [{ ...node, key: "template" }, ...beyond.boxes, ...beyond.merged] };
}

/** How many questions are asked about the bytes the children of one node leave
 *  over, from the pixels it has. Each is one read of the field at an address,
 *  which the core answers from an index. The count is per node, so that the
 *  many small fields of the first part of a file do not leave the parts after
 *  it without an answer. */
const spanAsks = (area: number): number => Math.min(120, Math.max(24, Math.floor(area / 3000)));

/** Boxes for a stretch of the file, and the ones that stand for several
 *  places in it, which go after everything else. */
type Stretch = { readonly boxes: TreeNode[]; readonly merged: TreeNode[]; readonly own: boolean };

/**
 * The bytes `from..to`, which the children of `n` do not cover, as boxes.
 *
 * A field can be declared in one place and have its bytes in another: an
 * Arrow file's schema is declared in a field of no bytes whose contents are
 * at an offset read from the file. Such a field is drawn where its bytes are.
 * The core keeps an index of them for the hex view, and `spans` reads it, so
 * one question here gives the field at an address or how far the bytes with
 * no field run. `n` is null for the bytes after the template's root.
 *
 * Nothing is said to be unmapped without an answer. The index is of the file,
 * so inside a stream, once the questions run out, and where the core has not
 * looked through the whole file for placed fields, the bytes are one box that
 * says they may have fields.
 */
function stretch(doc: Reads, n: TemplateNode | null, own: readonly TemplateNode[], from: number, to: number, depth: number, asks: number, areaOf: (bits: number) => number): Stretch {
  let left = asks;
  const boxes: TreeNode[] = [];
  // Small stretches of one sort are one box at the end. Drawn one by one the
  // padding between the records of a list is too small to see, and together
  // it can be a tenth of them.
  const small = { gap: 0, syntax: 0, rest: 0, unread: 0 };
  const put = (sort: keyof typeof small, at: number, bits: number): void => {
    if (areaOf(bits) < POOL_UNDER) small[sort] += bits;
    else boxes.push(leftover(sort, bits, n === null, at));
  };
  const holes = gapsBetween(own, from, to);
  const asking = doc.space === 0 && (n === null || n.space === 0);
  const above = new Map<string, TemplateNode | null>();
  let mine = own.length === 0 && n !== null && holes.length > 0;
  // The middle of the longest stretch is asked about first, so that the
  // answers there are questions for go to the boxes that come out largest. A
  // file that starts with hundreds of small records would otherwise have
  // nothing to say of the data after them.
  const open = [...holes];
  while (open.length > 0) {
    let longest = 0;
    for (let i = 1; i < open.length; i++) if (lengthOf(open[i]!) > lengthOf(open[longest]!)) longest = i;
    const [hole] = open.splice(longest, 1) as [Hole];
    const at = hole.from + Math.floor(lengthOf(hole) / 16) * 8;
    const asked = asking && left-- > 0 ? doc.fieldAt(at, hole.to) : null;
    const r = asked?.reply ?? null;
    const s = r?.status === "ok" ? r.node[0] : undefined;
    const answered = s !== undefined && s.offset_bits <= at && s.offset_bits + s.size_bits > at;
    if (!answered) {
      mine = false;
      put(r !== null && r.status !== "ok" && r.status !== "error" ? "unread" : "rest", hole.from, lengthOf(hole));
      continue;
    }
    const field = s.gap ? null : placedAt(doc, s.path, at, hole, n, above);
    const start = Math.max(hole.from, (field ?? s).offset_bits);
    const stop = Math.min(hole.to, (field ?? s).offset_bits + (field ?? s).size_bits);
    if (start > hole.from) open.push({ from: hole.from, to: start });
    if (stop < hole.to) open.push({ from: stop, to: hole.to });
    if (field === null) {
      // The field's own brackets and commas, or bytes of a field that reaches
      // out of this stretch.
      const self = !s.gap && n !== null && s.path.length <= n.path.length;
      if (!self) mine = false;
      put(s.gap ? (asked?.walk === "whole" ? "gap" : "rest") : self && n.framed ? "syntax" : "rest", start, stop - start);
      continue;
    }
    mine = false;
    const name = placedName(doc, field);
    const box = nodeTree(doc, field, field.path, depth, areaOf(stop - start));
    boxes.push({ ...box, key: `at ${field.path.join(".")}`, ...(name === null ? {} : { name }), value: stop - start });
  }
  boxes.sort(byPlace);
  const merged: TreeNode[] = [];
  for (const sort of ["gap", "syntax", "unread", "rest"] as const) if (small[sort] > 0) merged.push(leftover(sort, small[sort], n === null, null));
  return { boxes, merged, own: mine };
}

const byPlace = (a: TreeNode, b: TreeNode): number => (a.range?.offsetBits ?? 0) - (b.range?.offsetBits ?? 0);

/** The outermost field holding the field at `path` that lies in `hole` and
 *  covers the bit `at`. Null when there is none, as for bytes of a field that
 *  starts before the hole. */
function placedAt(doc: Reads, path: readonly number[], at: number, hole: Hole, n: TemplateNode | null, seen: Map<string, TemplateNode | null>): TemplateNode | null {
  // What holds `n` holds the whole stretch too, so it is not in it.
  const under = n !== null && sameStart(path, n.path) ? n.path.length : 0;
  for (let len = under + 1; len <= path.length; len++) {
    const p = path.slice(0, len);
    const key = p.join(".");
    let k = seen.get(key);
    if (k === undefined) {
      const r = doc.templateNode(p);
      k = r.status === "ok" ? r.node : null;
      seen.set(key, k);
    }
    if (k === null || k.space !== 0) return null;
    const end = k.offset_bits + k.size_bits;
    if (k.offset_bits <= at && at < end && k.offset_bits >= hole.from && end <= hole.to && !(n !== null && sameStart(n.path, p))) return k;
  }
  return null;
}

/** Whether `p` is `path` or a field `path` is in. */
const sameStart = (path: readonly number[], p: readonly number[]): boolean => p.length <= path.length && p.every((i, d) => path[d] === i);

/** An element drawn away from its list is named after the list too: `batches
 *  [0]`. Null for a field that has a name of its own. */
function placedName(doc: Reads, n: TemplateNode): string | null {
  if (!n.name.startsWith("[") || n.path.length < 2) return null;
  const up = doc.templateNode(n.path.slice(0, -1));
  return up.status === "ok" && !up.node.name.startsWith("[") ? `${up.node.name} ${nodeLabel(n)}` : null;
}

type Hole = { readonly from: number; readonly to: number };
const lengthOf = (h: Hole): number => h.to - h.from;

/** The parts of `from..to` that none of `nodes` covers, in order. */
function gapsBetween(nodes: readonly TemplateNode[], from: number, to: number): Hole[] {
  const out: Hole[] = [];
  let at = from;
  for (const k of [...nodes].sort((a, b) => a.offset_bits - b.offset_bits)) {
    if (k.size_bits <= 0) continue;
    if (k.offset_bits > at) out.push({ from: at, to: Math.min(to, k.offset_bits) });
    at = Math.max(at, k.offset_bits + k.size_bits);
    if (at >= to) return out;
  }
  if (at < to) out.push({ from: at, to });
  return out;
}

/** A box for bytes that are not drawn as a field: no field covers them, they
 *  are the characters around the fields of a JSON object, they are still
 *  being read, or nobody has looked. `at` is where they start, for a box that
 *  is one place in the file. */
function leftover(sort: "gap" | "syntax" | "rest" | "unread", bits: number, ofFile: boolean, at: number | null): TreeNode {
  const said = {
    gap: { name: GAP_LABEL, detail: UNMAPPED_DETAIL, colorClass: "tm-unmapped" },
    syntax: { name: TREEMAP.syntax, detail: TREEMAP.syntaxDetail, colorClass: "tm-nokind" },
    rest: { name: ofFile ? TREEMAP.restOfFile : TREEMAP.restOfField, detail: TREEMAP.restDetail, colorClass: "tm-nokind" },
    unread: { name: TREEMAP.unwalked, detail: undefined, colorClass: "tm-unwalked" },
  }[sort];
  return {
    key: at === null ? sort : `${sort} ${at}`,
    name: said.name,
    value: bits,
    color: UNMAPPED_COLOR,
    colorClass: said.colorClass,
    ...(said.detail === undefined ? {} : { detail: said.detail }),
    ...(at === null ? {} : { range: { offsetBits: at, sizeBits: bits } }),
  };
}

/** Where the picture is rooted: a node of the template, and, where the reader
 *  has opened one run of a long array, which elements of it. */
export type StructureAt = { readonly path: readonly number[]; readonly span?: Span | null } | null;

/** A stretch of one node's children, by index. `to` is past the end. */
export type Span = { readonly from: number; readonly to: number; readonly offsetBits: number; readonly sizeBits: number };

/**
 * One node and the levels under it, as deep as is worth reading.
 *
 * `area` is how many pixels this node is expected to get. The widget prunes by
 * the same estimate, so reading a child that will come out under a few pixels
 * is work nobody sees, and stopping at it is what lets the levels that will be
 * seen be read instead.
 */
function nodeTree(doc: Reads, n: TemplateNode, path: readonly number[], depth: number, area: number): TreeNode {
  const inside = n.composite && n.child_count > 0;
  const self: TreeNode = {
    key: path.length === 0 ? "file" : String(path[path.length - 1]),
    name: path.length === 0 ? TREEMAP.root : nodeLabel(n),
    value: n.size_bits,
    color: UNMAPPED_COLOR,
    colorClass: fieldClass(n.kind),
    ...(n.type === "" ? {} : { detail: n.type }),
    ...placeOf(n, n.offset_bits, n.size_bits),
    path,
    // Worth opening whenever there is anything under it, whether or not this
    // reading drew it: opening is how a reader gets past what the pixels can
    // hold, and a box that refused to open would be the picture saying there
    // is nothing more when there is.
    openable: inside,
  };
  if (!inside || depth >= MAX_READ_DEPTH || area < READ_AREA) return self;
  // More elements than there are pixels to draw them in. Reading four hundred
  // of a quarter of a million and pooling the rest would hand back one box the
  // size of the parent, which is the parent with a second name on it. The run
  // is divided by index instead, and each division can be opened for the next
  // division down, so the way to one instruction of a program is nine presses
  // rather than a scroll nobody can make.
  const runs = runsOf(doc, n, path, depth, area);
  if (runs !== null) return { ...self, children: runs };
  const kids = readyChildren(doc, path, 0, Math.min(n.child_count, CHILDREN_MAX));
  if (kids === null) return self;
  const own = insideOf(kids.nodes, n, depth);
  const total = bitsOf(own);
  // Nothing here but a stream, whose bytes are drawn when this is opened.
  const said = own.length === kids.nodes.length ? null : unpacksTo(n, kids.nodes);
  const shut: TreeNode = said === null ? self : { ...self, detail: n.type === "" ? said : `${n.type}\n${said}` };
  if (own.length === 0 && kids.nodes.length > 0) return shut;
  const whole = Math.max(total, n.size_bits);
  const areaOf = (bits: number): number => (whole === 0 ? 0 : (area * Math.max(0, bits)) / whole);
  const drawn = own.map((k) => nodeTree(doc, k, k.path, depth + 1, areaOf(k.size_bits)));
  // With an unpacked stream among them, the shares are of everything drawn.
  if (own.some((k) => k.space !== n.space)) return { ...shut, value: total, children: drawn };
  // What the children do not account for, so that the boxes inside a frame add
  // up to the frame.
  const children = filled(doc, n, own, drawn, n.offset_bits, n.offset_bits + n.size_bits, n.child_count - kids.nodes.length, kids.rest, depth, spanAsks(area), areaOf);
  return children === null || children.length === 0 ? shut : { ...shut, children };
}

/** Where a box is, for a press to go to. A place in a stream is no place in
 *  this document, so there is nothing there for one. */
function placeOf(n: TemplateNode, offsetBits: number, sizeBits: number): Pick<TreeNode, "range"> | Pick<TreeNode, "inStream"> {
  return n.space === 0 ? { range: { offsetBits, sizeBits } } : { inStream: true };
}

/**
 * The boxes for the children of `n` in `from..to`, with one for every stretch
 * between them: `own` are the children, and `drawn` a box for each. Null when
 * every byte is `n`'s own and none is a child's.
 *
 * `over` is how many children past the cap were not read, and `unread` what to
 * say of the bytes after a child whose place depends on bytes that cannot be
 * read. The stretch is theirs in both cases.
 */
function filled(
  doc: Reads,
  n: TemplateNode,
  own: readonly TemplateNode[],
  drawn: readonly TreeNode[],
  from: number,
  to: number,
  over: number,
  unread: string | null,
  depth: number,
  asks: number,
  areaOf: (bits: number) => number,
): TreeNode[] | null {
  const rest = to - from - drawn.reduce((sum, k) => sum + k.value, 0);
  if (rest <= 0) return [...drawn];
  if (unread !== null) return [...drawn, { key: "rest", name: GAP_LABEL, value: rest, color: UNMAPPED_COLOR, colorClass: "tm-unmapped", detail: unread }];
  if (over > 0) {
    // The part's own children, faded.
    return [...drawn, { key: "rest", name: TREEMAP.pooled(over), value: rest, color: UNMAPPED_COLOR, colorClass: "tm-pooled", detail: TREEMAP.pooledTitle(over, childWord(n), "", "") }];
  }
  const between = stretch(doc, n, own, from, to, depth + 1, asks, areaOf);
  if (between.own && drawn.length === 0) return null;
  // Children that overlap leave more between them than they come short by, so
  // the boxes would come to more than the part.
  const more = between.boxes.reduce((sum, k) => sum + k.value, 0) + between.merged.reduce((sum, k) => sum + k.value, 0);
  if (more > rest) return [...drawn, leftover("rest", rest, false, null)];
  const placed = [...drawn, ...between.boxes].sort(byPlace);
  return [...(between.boxes.length > 0 ? placed : drawn), ...between.merged];
}

/**
 * Children `from..to` of the node at `path`, as many as can be given now, or
 * null when none can.
 *
 * Where a length or a type is in bytes a dump does not have, the children
 * after it cannot be placed. The ones before it are drawn, and `rest` is what
 * there is to say about the bytes after them, as the listing says it.
 */
function readyChildren(doc: Reads, path: readonly number[], from: number, to: number): { nodes: readonly TemplateNode[]; rest: string | null } | null {
  const r = doc.templateChildren(path, from, to);
  if (r.status === "ok") return { nodes: r.node, rest: null };
  if (r.status !== "error" || r.ready === undefined) return null;
  return { nodes: r.ready, rest: `${UNREAD.layout(r.state ?? "packed")}\n${r.message}` };
}

/**
 * Which of the children of `n` to draw inside its box.
 *
 * What a compressed run unpacks to is listed under it and is in a stream of
 * its own. Its bytes are not bytes of the file: 96 bytes unpacked from 57,
 * drawn beside the 57, made a file of 83 bytes add up to 179. So in the map of
 * the file the stream is drawn only where it stands for the run byte for byte,
 * as a firmware image stored through a substitution table does. Once the
 * reader has opened the run, everything listed under it is drawn.
 */
function insideOf(kids: readonly TemplateNode[], n: TemplateNode, depth: number): readonly TemplateNode[] {
  if (depth === 0 && n.path.length > 0) return kids;
  const own = kids.filter((k) => k.space === n.space);
  return bitsOf(own) > 0 || bitsOf(kids) !== n.size_bits ? own : kids;
}

const bitsOf = (nodes: readonly TemplateNode[]): number => nodes.reduce((sum, k) => sum + Math.max(0, k.size_bits), 0);

/**
 * One node's children as a handful of index ranges, or null when they are few
 * enough to draw as themselves.
 *
 * Every range's size is the bytes between where its first element starts and
 * where the next range's first element starts, so the ranges tile the parent
 * exactly and no arithmetic over a quarter of a million elements is needed:
 * one read per boundary, a dozen or so reads in all.
 *
 * That only holds while the elements are laid out in order and end to end,
 * which an array is and a table of offsets into the file is not. The sampled
 * boundaries are checked for it, and a set of children that fails the check is
 * left to the ordinary path, where the ones that do not fit are pooled and
 * said to be pooled.
 */
function runsOf(doc: Reads, n: TemplateNode, path: readonly number[], depth: number, area: number): TreeNode[] | null {
  const count = n.child_count;
  if (count <= RUNS_MIN || area / count >= POOL_UNDER) return null;
  const runs = Math.max(2, Math.min(RUNS_MAX, Math.floor(area / RUN_AREA)));
  if (runs >= count) return null;
  const edge = (i: number): number | null => {
    if (i >= count) return n.offset_bits + n.size_bits;
    const k = doc.templateChildren(path, i, i + 1);
    return k.status === "ok" ? (k.node[0]?.offset_bits ?? null) : null;
  };
  const bounds: number[] = [];
  for (let r = 0; r <= runs; r++) {
    const at = edge(Math.floor((r * count) / runs));
    // A boundary that could not be read, or one that steps backwards, means
    // these children are not a run laid out in order.
    if (at === null) return null;
    const last = bounds[bounds.length - 1];
    if (last !== undefined && at < last) return null;
    bounds.push(at);
  }
  const first = bounds[0] ?? n.offset_bits;
  const out: TreeNode[] = [];
  // Whatever sits between the front of the parent and its first element. A
  // table's header, usually, and always someone's bytes.
  if (first > n.offset_bits) {
    const head = stretch(doc, n, [], n.offset_bits, first, depth + 1, spanAsks(area), (bits) => (area * bits) / Math.max(1, n.size_bits));
    out.push(...head.boxes, ...head.merged);
  }
  for (let r = 0; r < runs; r++) {
    const from = Math.floor((r * count) / runs);
    const to = Math.floor(((r + 1) * count) / runs);
    const start = bounds[r] ?? 0;
    const end = bounds[r + 1] ?? start;
    if (to <= from || end <= start) continue;
    out.push({
      key: `${from}-${to}`,
      name: TREEMAP.runName(from, to - 1),
      value: end - start,
      color: UNMAPPED_COLOR,
      colorClass: fieldClass(n.kind),
      detail: TREEMAP.runDetail(to - from, childWord(n)),
      ...placeOf(n, start, end - start),
      path,
      span: { from, to, offsetBits: start, sizeBits: end - start },
      openable: true,
    });
  }
  return out.length === 0 ? null : out;
}

/**
 * One opened index range, with its own elements inside it.
 *
 * The same node the range came out of, cut down to the elements the reader
 * pressed on. Opening again divides that range in turn, so the way from an
 * array of a quarter of a million elements to any one of them is a handful of
 * presses and every step of it is a picture of what is there.
 */
function runTree(doc: Reads, n: TemplateNode, path: readonly number[], span: Span, area: number): TreeNode {
  const self: TreeNode = {
    key: `${span.from}-${span.to}`,
    name: TREEMAP.runName(span.from, span.to - 1),
    value: span.sizeBits,
    color: UNMAPPED_COLOR,
    colorClass: fieldClass(n.kind),
    detail: TREEMAP.runDetail(span.to - span.from, childWord(n)),
    ...placeOf(n, span.offsetBits, span.sizeBits),
    path,
    openable: true,
  };
  const count = span.to - span.from;
  if (count <= 0) return self;
  // Still too many to draw one each, so it divides again.
  if (count > RUNS_MIN && area / count < POOL_UNDER) {
    const runs = Math.max(2, Math.min(RUNS_MAX, Math.floor(area / RUN_AREA)));
    const edge = (i: number): number | null => {
      if (i >= span.to) return span.offsetBits + span.sizeBits;
      const k = doc.templateChildren(path, i, i + 1);
      return k.status === "ok" ? (k.node[0]?.offset_bits ?? null) : null;
    };
    const kids: TreeNode[] = [];
    let ok = true;
    let at = edge(span.from) ?? span.offsetBits;
    for (let r = 0; r < runs && ok; r++) {
      const from = span.from + Math.floor((r * count) / runs);
      const to = span.from + Math.floor(((r + 1) * count) / runs);
      const end = edge(to);
      if (end === null || end < at || to <= from) {
        ok = false;
        break;
      }
      if (end > at) {
        kids.push({
          key: `${from}-${to}`,
          name: TREEMAP.runName(from, to - 1),
          value: end - at,
          color: UNMAPPED_COLOR,
          colorClass: fieldClass(n.kind),
          detail: TREEMAP.runDetail(to - from, childWord(n)),
          ...placeOf(n, at, end - at),
          path,
          span: { from, to, offsetBits: at, sizeBits: end - at },
          openable: true,
        });
      }
      at = end;
    }
    if (ok && kids.length > 0) return { ...self, children: kids };
  }
  const kids = readyChildren(doc, path, span.from, Math.min(span.to, span.from + CHILDREN_MAX));
  if (kids === null) return self;
  const own = insideOf(kids.nodes, n, 0);
  const areaOf = (bits: number): number => (span.sizeBits === 0 ? 0 : (area * Math.max(0, bits)) / span.sizeBits);
  const drawn = own.map((k) => nodeTree(doc, k, k.path, 1, areaOf(k.size_bits)));
  const children = filled(doc, n, own, drawn, span.offsetBits, span.offsetBits + span.sizeBits, count - kids.nodes.length, kids.rest, 0, spanAsks(area), areaOf);
  return children === null || children.length === 0 ? self : { ...self, children };
}

/** Below this many children there is nothing to gain by dividing them into
 *  ranges: a dozen boxes named after their contents beat a dozen named after
 *  their indexes. */
const RUNS_MIN = 24;
/** At most this many ranges at one level. More than this and the names stop
 *  fitting, and a reader counting past two dozen boxes is not reading a
 *  picture. */
const RUNS_MAX = 24;
/** Pixels one range should get, so a reader can point at it and read what it
 *  says. */
const RUN_AREA = 900;

/**
 * What a box is called.
 *
 * A template that names its parts is left alone. What needs help is the part
 * whose name is its index: an ELF's sections are `[0]` to `[9]`, and ten boxes
 * numbered nought to nine tell a reader nothing they could not have guessed.
 * The type says what the bytes are, so it goes on the end, without the empty
 * brackets that only mean "there are several of these".
 */
function nodeLabel(n: TemplateNode): string {
  if (!/^\[\d+\]$/.test(n.name) || n.type === "") return n.name;
  const type = n.type.replace(/\[\]$/, "");
  return type === "" ? n.name : `${n.name} ${type}`;
}

/** How many levels are read before a reader has to open a box. Reading stops
 *  at the area long before this on any real file; the cap is for a template
 *  that nests without getting smaller. */
const MAX_READ_DEPTH = 8;

/** How many pixels a node has to be expected to get before its children are
 *  read. A little under the widget's own nesting threshold, so reading never
 *  stops one level short of what would have been drawn. */
const READ_AREA = 600;

/** How many children of one node are read for a picture of it. Past this the
 *  boxes are under a pixel anyway, and what is left over is one box saying how
 *  many were not drawn. */
const CHILDREN_MAX = 400;

// ---- byte classes ----

/**
 * What the map above this one is coloured by, as amounts instead of places.
 *
 * The rail's map says where the zeros and the compressed middle are; it cannot
 * say how much of the file they are, because a cell is a cell whether it holds
 * a per cent or a thousandth. This is the other half of that map, in the same
 * five colours with the same legend over it, and it is the answer for a file
 * no template covers: a tail of padding and a compressed body show up whether
 * or not anything describes them.
 *
 * Inside each class are its runs, in file order and biggest first, so the
 * question after "a third of this file is high entropy" has an answer in the
 * picture: which third, and in how many pieces.
 */
export function classesTree(classes: string, bucketBytes: number, fileBytes: number, scanned: number): TreemapTree {
  const runs = new Map<number, { from: number; len: number }[]>();
  for (let i = 0; i < classes.length; i++) {
    const cls = Number(classes[i]);
    const list = runs.get(cls) ?? [];
    const last = list[list.length - 1];
    if (last !== undefined && last.from + last.len === i) last.len += 1;
    else list.push({ from: i, len: 1 });
    runs.set(cls, list);
  }
  const kids: TreeNode[] = [];
  for (const [cls, list] of [...runs].sort((a, b) => a[0] - b[0])) {
    const cells = list.reduce((n, r) => n + r.len, 0);
    const label = TREEMAP.classLabel[cls] ?? TREEMAP.classLabel[3] ?? "Data";
    const color = byteClassColor(cls);
    const bytesOf = (from: number, len: number): number => Math.min(fileBytes - from * bucketBytes, len * bucketBytes);
    kids.push({
      key: String(cls),
      name: label,
      value: cells * bucketBytes,
      color,
      detail: TREEMAP.classDetail(list.length),
      children: list.map((r) => ({
        key: String(r.from),
        name: formatOffset(r.from * bucketBytes * 8),
        value: bytesOf(r.from, r.len),
        color,
        detail: label,
        range: { offsetBits: r.from * bucketBytes * 8, sizeBits: bytesOf(r.from, r.len) * 8 },
      })),
    });
  }
  const left = Math.max(0, fileBytes - classes.length * bucketBytes);
  if (left > 0 && scanned < fileBytes) {
    kids.push({ key: "unscanned", name: TREEMAP.unscanned, value: left, color: UNMAPPED_COLOR, colorClass: "tm-unwalked" });
  }
  return {
    root: { key: "file", name: TREEMAP.root, value: Math.max(fileBytes, 1), color: UNMAPPED_COLOR, children: kids },
    unit: "count",
    progress: scanned >= fileBytes ? null : SCANNING(share(scanned, fileBytes)),
    none: null,
  };
}

// ---- field kinds ----

/**
 * Every field the walk has reached, grouped by kind and then by type.
 *
 * The core totals by (kind, type) and never counts a structure's bits twice:
 * a composite is in the totals only for what its own syntax accounts for over
 * and above its children, so the braces of a JSON object are there and the
 * object is not.
 *
 * Two boxes here are not kinds of field at all. `unmapped` is bytes inside the
 * walked region that no field covers, which is a real answer and often a large
 * one. `not read yet` is the rest of the file, and it is drawn so that the map
 * keeps meaning the whole file: leave it out and a walk that has reached five
 * per cent fills the panel and looks like the finished picture.
 */
export function kindsTree(totals: KindTotals, fileBits: number): TreemapTree {
  const byKind = new Map<string, KindTotal[]>();
  for (const t of totals.totals) {
    // A computed field is the template working something out in the open. It
    // occupies no bytes, so it would be a box of no width.
    if (t.bits <= 0) continue;
    const group = KIND_LABEL[t.kind] ?? t.kind;
    const have = byKind.get(group);
    if (have === undefined) byKind.set(group, [t]);
    else have.push(t);
  }
  const kids: TreeNode[] = [];
  for (const [label, entries] of byKind) {
    const bits = entries.reduce((n, t) => n + t.bits, 0);
    const kind = entries[0]?.kind ?? "bytes";
    const fields = entries.reduce((n, t) => n + t.count, 0);
    kids.push({
      key: label,
      name: label,
      value: bits,
      color: UNMAPPED_COLOR,
      colorClass: fieldClass(kind),
      detail: countText(fields, "field"),
      children: entries.map((t) => ({
        key: t.type,
        name: t.type,
        value: t.bits,
        color: UNMAPPED_COLOR,
        colorClass: fieldClass(t.kind),
        detail: countText(t.count, "field"),
      })),
    });
  }
  // Boxes could all be read as "not shown as itself", so each is drawn its own
  // way: a kind is solid, bytes nothing claims are hatched, and bytes nobody
  // has looked at yet are an empty outline.
  if (totals.unmapped_bits > 0) {
    kids.push({ key: "unmapped", name: GAP_LABEL, value: totals.unmapped_bits, color: UNMAPPED_COLOR, colorClass: "tm-unmapped", detail: UNMAPPED_DETAIL });
  }
  // Bytes the walk says it reached and then reported no kind for. On a file
  // whose totals add up this is nothing. Where it is not nothing it has to be
  // drawn, because a treemap fills its parent with whatever its children come
  // to: leave four hundred kilobytes out of a megabyte and the boxes that are
  // left stretch over it, and the biggest kind reads as almost the whole file
  // while its own tooltip says fifty-eight per cent. The box is what keeps the
  // areas and the numbers saying the same thing.
  const counted = kids.reduce((n, k) => n + k.value, 0);
  const short = Math.max(0, Math.min(totals.reached_bits, fileBits) - counted);
  if (short > 0) kids.push({ key: "unclassified", name: NO_KIND, value: short, color: UNMAPPED_COLOR, colorClass: "tm-nokind", detail: NO_KIND_DETAIL });
  const left = Math.max(0, fileBits - totals.reached_bits);
  if (left > 0) kids.push({ key: "unwalked", name: TREEMAP.unwalked, value: left, color: UNMAPPED_COLOR, colorClass: "tm-unwalked" });
  // How far along the walk is, counted by what it has put a name to rather
  // than by how far it claims to have reached. `reached_bits` saturates long
  // before the walk finishes, so a progress line drawn from it read "100%" and
  // sat there, which is what a hung scan looks like.
  const along = counted;
  return {
    root: { key: "file", name: TREEMAP.root, value: fileBits, color: UNMAPPED_COLOR, children: kids },
    unit: "bits",
    progress: totals.done ? null : TREEMAP.reading(shareOf(along, fileBits)),
    none: null,
  };
}

const UNMAPPED_DETAIL = "no field covers these bytes";
/** Bytes inside the walked region that the walk reported no kind for. Its own
 *  wording rather than `unmapped`, which means the opposite: those bytes are
 *  known not to belong to a field, and these belong to one that did not say
 *  what it was. */
const NO_KIND = "type not reported";
const NO_KIND_DETAIL = "read by the template, but not counted under any field type";

// ---- byte values ----

/**
 * The 256 byte values, in order, 0x00 at the top left.
 *
 * In order, because a byte value is a position on a scale a reader already
 * knows, and a picture sorted by count would be sorted by the one thing the
 * areas already say. The layout that keeps the order is the binary one; the
 * squarified tiling used everywhere else would scatter the sequence.
 *
 * The four groups are drawn only when they are worth drawing. Each has a share
 * of the 256 values it would get if every value were equally common, and while
 * every group is near that share the grouping says nothing at all: the file is
 * uniform, which is what compressed and encrypted data looks like, and four
 * labelled frames would dress that up as structure. When one group is well off
 * its expected share the split is the finding, and then it is drawn.
 */
export function bytesTree(histogram: readonly number[], scanned: number, total: number): TreemapTree {
  const read = histogram.reduce((n, c) => n + c, 0);
  const left = Math.max(0, total - read);
  const groups = TREEMAP.byteGroups.map((g) => {
    let sum = 0;
    const values: TreeNode[] = [];
    for (let v = g.from; v <= g.to; v++) {
      const count = histogram[v] ?? 0;
      if (count === 0) continue;
      sum += count;
      values.push({
        key: String(v),
        name: byteText(v),
        value: count,
        color: BYTE_GROUP_COLOR[g.label] ?? UNMAPPED_COLOR,
        detail: TREEMAP.byteDetail(count, g.title),
      });
    }
    return { g, sum, values };
  });
  const grouped = worthGrouping(groups.map((x) => ({ share: read === 0 ? 0 : x.sum / read, expected: (x.g.to - x.g.from + 1) / 256 })));
  const kids: TreeNode[] = [];
  for (const { g, sum, values } of groups) {
    const color = BYTE_GROUP_COLOR[g.label] ?? UNMAPPED_COLOR;
    // A group of one value is that value. `00` is the whole of its group, and
    // a frame round it would put the group's name over the value's own and
    // spend a border saying nothing.
    if (!grouped || values.length === 1) {
      kids.push(...values);
      continue;
    }
    const node: TreeNode = { key: g.label, name: g.label, value: sum, color, detail: g.title };
    kids.push(values.length === 0 ? node : { ...node, children: values });
  }
  // The tail the scan has not reached, drawn empty and last. Every mode's
  // picture is the whole file, so every share on it is a share of the file and
  // the wording never has to say which: a map that stopped at what had been
  // read would put 0x00 at nine per cent of a tenth of the file and call it
  // nine per cent.
  if (left > 0) kids.push({ key: "unscanned", name: TREEMAP.unscanned, value: left, color: UNMAPPED_COLOR, colorClass: "tm-unwalked" });
  return {
    root: { key: "file", name: TREEMAP.root, value: Math.max(read + left, 1), color: UNMAPPED_COLOR, children: kids },
    unit: "count",
    progress: scanned >= total ? null : SCANNING(share(scanned, total)),
    none: null,
    ordered: true,
  };
}

/**
 * Whether the four byte groups are telling the reader anything.
 *
 * A group's expected share is how much of the file it would be if every value
 * turned up as often as every other: 0x80-0xFF is half the values, so half the
 * file. A file where all four land near their expected share has no interesting
 * split in it, and the honest picture of it is 256 boxes of much the same size.
 */
function worthGrouping(groups: readonly { share: number; expected: number }[]): boolean {
  return groups.some((g) => Math.abs(g.share - g.expected) >= GROUP_DEVIATION);
}

/** How far off its expected share one group has to be before the four groups
 *  are drawn. Eight points of the file is a difference a reader can see in the
 *  picture without being told; less than that is the noise every real file has
 *  and would put four frames round nothing. */
const GROUP_DEVIATION = 0.08;

/**
 * Byte values are names, not amounts, so a ramp across them would say 0xF0 is
 * more of something than 0x10. The groups take the colours the rail's own map
 * gives the same ideas, so the legend above the treemap reads for the treemap:
 * zeros, text, and the two shades of data.
 */
const BYTE_GROUP_COLOR: Readonly<Record<string, string>> = {
  "00": "#4a4f58",
  "01-1F": "#6f93e8",
  "20-7F": "#4f9e63",
  "80-FF": "#3f6fbf",
};

// ---- bits ----

/**
 * Set bits against clear ones, over everything scanned.
 *
 * Two boxes are one number, and a treemap of one number is a bar. It is drawn
 * with the same widget so nothing here is a special case, and the number is
 * written out under it, where a number belongs.
 */
export function bitsTree(histogram: readonly number[], scanned: number, total: number): TreemapTree {
  let set = 0;
  let bytes = 0;
  for (let v = 0; v < 256; v++) {
    const count = histogram[v] ?? 0;
    bytes += count;
    set += count * popcount(v);
  }
  const clear = bytes * 8 - set;
  const left = Math.max(0, total - scanned) * 8;
  return {
    root: {
      key: "file",
      name: TREEMAP.root,
      value: set + clear + left,
      color: UNMAPPED_COLOR,
      children: [
        { key: "1", name: TREEMAP.bits.set, value: set, color: SET_COLOR, colorClass: "tm-bit-set", detail: TREEMAP.bitsTitle("1", `${set.toLocaleString()} bits`, percentText(set, set + clear)) },
        { key: "0", name: TREEMAP.bits.clear, value: clear, color: CLEAR_COLOR, colorClass: "tm-bit-clear", detail: TREEMAP.bitsTitle("0", `${clear.toLocaleString()} bits`, percentText(clear, set + clear)) },
        ...(left > 0 ? [{ key: "unscanned", name: TREEMAP.unscanned, value: left, color: UNMAPPED_COLOR, colorClass: "tm-unwalked" }] : []),
      ],
    },
    unit: "count",
    progress: scanned >= total ? null : SCANNING(share(scanned, total)),
    none: null,
  };
}

/** Ink and paper, so the two boxes survive greyscale and colour blindness:
 *  the difference between them is lightness, which is the only channel two
 *  boxes of one number need. Kept here as well as in the stylesheet for a
 *  caller drawing without it. */
const SET_COLOR = "var(--fg)";
const CLEAR_COLOR = "var(--line)";

function popcount(v: number): number {
  let n = 0;
  for (let b = v; b !== 0; b >>= 1) n += b & 1;
  return n;
}

/** The line under a two-box map, since two boxes cannot be read as numbers. */
export function bitsLine(histogram: readonly number[]): string {
  let set = 0;
  let bytes = 0;
  for (let v = 0; v < 256; v++) {
    const count = histogram[v] ?? 0;
    bytes += count;
    set += count * popcount(v);
  }
  const whole = bytes * 8;
  return TREEMAP.bitsLine(percentText(set, whole), percentText(whole - set, whole));
}

// ---- shared ----

/**
 * The title on a box: what it is, how big, how much of the picture, and where.
 *
 * The share is of the whole box, which is what the eye reads off the picture,
 * and the wording names what that box is: the file until a reader opens
 * something, and whatever they opened after. It said "of file" either way and
 * was wrong from the moment anyone went in.
 *
 * Every mode's picture is the whole file even while its reading is part way
 * through, because what has not been read is drawn as a box of its own. So an
 * unopened share is a share of the file whatever the reading has got to, and
 * there is no second form of words for a half-read map.
 */
export function boxTitle(node: TreeNode, share: number, unit: Unit, inside: string | null): string {
  const size = unit === "bits" ? formatBytes(Math.ceil(node.value / 8)) : `${node.value.toLocaleString()} bytes`;
  const pct = percentText(share, 1);
  const of = inside === null ? TREEMAP.ofFile(pct) : TREEMAP.ofPart(pct, inside);
  const parts = [node.name, size, of];
  // Where the box sits, unless the box is already named after that. A run of
  // one byte class is named by the address it starts at, so appending the same
  // address again read as two facts and was one: `@0x0 · 539,648 bytes · 75%
  // of file · @0x0`. Compared as text rather than as a number, since what is
  // being avoided is the reader seeing the same characters twice.
  const at = node.range === undefined ? null : formatOffset(node.range.offsetBits);
  if (at !== null && at !== node.name) parts.push(at);
  const head = node.detail === undefined ? parts.join(" · ") : `${parts.join(" · ")}\n${node.detail}`;
  return node.openable === true ? `${head}\n${TREEMAP.openHint}` : head;
}

/** What the pooled box is called in a given mode: the format's own word for
 *  what the parent holds, where it has one. */
export function poolNoun(mode: TreemapMode, parent: TemplateNode | null): string {
  if (mode === "bytes") return TREEMAP.byteNoun;
  if (mode === "kinds") return "type";
  if (mode === "classes") return "run";
  return parent === null ? "part" : childWord(parent);
}

export { GAP_LABEL, KIND_LABEL, fieldClass };

/** The whole-file byte scan's own line, so the treemap and the map above it
 *  never report the same scan two different ways. */
const SCANNING = (percent: number): string => `Scanning the file… ${percent}%`;

function share(part: number, whole: number): number {
  return whole === 0 ? 0 : Math.round((part / whole) * 100);
}

const shareOf = share;

/** A sentence instead of a picture. A treemap of nothing is a blank box, and a
 *  blank box says the file is empty rather than that nothing is known yet. */
function nothing(none: string): TreemapTree {
  return { root: { key: "file", name: TREEMAP.root, value: 0, color: UNMAPPED_COLOR }, unit: "bits", progress: null, none };
}
