// The template tree as a flat list of things to draw, in the order the bytes
// are in the file.
//
// The listing is one view at two zoom levels: collapsed it reads as the
// file's structure, opened it reads as one line per field. Both are the same
// list, so this produces items rather than rows: a heading, a field, a run of
// bytes nothing claimed. What each one looks like is `listingreport`'s
// business; nothing here writes a word the reader sees.
//
// Only what is open is walked. A collapsed structure is one item however many
// fields it has, and a list too long to draw stops at a page and says how many
// are left, so the item count follows what the reader has opened rather than
// how big the file is.

import type { TemplateNode, TemplateReply, Unpacking, UnreadState } from "./doc.ts";
import { isElementName } from "./elementname.ts";
import { listedUnder } from "./foldedfields.ts";
import { densityOf, type Density } from "./headingdensity.ts";

/** Children of one list drawn before the reader asks for more. */
export const PAGE = 200;
/** A list of this many or fewer composites can have its elements as sections
 *  of their own: three SQLite pages are three parts of the file, and a hundred
 *  thousand tensors are one. */
export const SECTION_LIST_MAX = 64;
/** How much of the file a list has to cover before its elements count as
 *  divisions of it. Three SQLite pages are two thirds of the database and are
 *  what the file is made of; a GGUF's thirty-three metadata entries are one
 *  per cent of it and are one part of a header, however many of them there
 *  are. */
export const SECTION_SHARE = 0.25;
/** Rows a table shows without being asked. A table read as a table is the
 *  point of rule 7, and a reader who has to know to open it will not find it;
 *  a table of a hundred thousand rows is a different problem, and waits. */
export const RECORD_OPEN_MAX = 200;
/** How long a list can be before its elements arrive closed. Four program
 *  headers and ten sections are the file, and a reader opening it wants them
 *  open; a hundred thousand tensors are a list, and open they would be half a
 *  million rows of the same five fields. Everything else arrives open: a
 *  structure the reader has to click to see is a structure they will not
 *  see. */
export const LIST_OPEN_MAX = 64;
/** Items the listing can hold before a structure stops arriving open. What is
 *  open is walked on every chunk that lands, so a list's length is not the only
 *  way to be too big: a tree is short lists nested deep. An HDF5 chunk index
 *  is nodes of thirty-six entries, each pointing at the next node down, and
 *  opening all of it is 350,000 rows read from all over a 480 MiB file. That
 *  is more than the chunk cache holds, so the walk never finishes: each chunk
 *  that lands evicts one it needs. Past this many items, a structure arrives
 *  closed. One the reader opens still opens. */
export const OPEN_BUDGET = 50_000;
/** Chunks of the file the walk can read nodes from before a structure stops
 *  arriving open. The item count alone misses a walk that cannot finish: a
 *  Breakthrough Listen HDF5 file's chunk index is 3,500 entries, fewer items
 *  than `OPEN_BUDGET`, but each entry points into a different 64 KiB chunk of
 *  the file, and `Doc` keeps 512 chunks. Every chunk that landed started a
 *  walk that dropped another chunk it needed, so the walk never finished and
 *  the page was busy for minutes. A quarter of the cache leaves room for what
 *  the last structure opened inside the budget reads, which is at most a page
 *  of rows, and for the hex view. */
export const CHUNK_BUDGET = 128;
/** Bytes a gap or an opaque field can hold before its value column cannot
 *  show them, which is when the bytes arrive as a scrolling dump under the
 *  row instead of behind a control. Sixteen is a line of the dump and the
 *  preview the value column keeps. */
export const DUMP_MIN_BYTES = 16;

export type TreeSource = {
  node(path: readonly number[]): TemplateReply<TemplateNode>;
  children(path: readonly number[], from: number, to: number): TemplateReply<TemplateNode[]>;
};

/** Which elements of a long list are drawn. A window rather than a count,
 *  because the reader can arrive at element 19,974 by clicking its bytes, and
 *  drawing the 19,973 before it to reach it is the thing this avoids. */
export type Window = { readonly from: number; readonly to: number };

/** What the reader has opened. Keys are `pathKey` strings so that the state
 *  survives a re-flatten, which happens on every scroll and every chunk. */
export type ListingState = {
  /** Structures the reader opened that arrive closed: the elements of a long
   *  list. Everything else arrives open and is not in here. */
  readonly open: ReadonlySet<string>;
  /** What the reader shut: a fold key of a structure that arrives open, or
   *  the bytes key of a dump that arrives showing. Wins over `open` and over
   *  every default, so a thing shut stays shut through every re-flatten. */
  readonly closed: ReadonlySet<string>;
  /** Which stretch of a long list is drawn, for the lists that have been
   *  moved off their first page. */
  readonly shown: ReadonlyMap<string, Window>;
  /** Items showing their bytes, by the key of the item the strip belongs to. */
  readonly bytes: ReadonlySet<string>;
};

export const emptyState: ListingState = { open: new Set(), closed: new Set(), shown: new Map(), bytes: new Set() };

/** The children of a list that are drawn, and where in it they start.
 *  `waitsTo` is set when the core gave only the children before the first
 *  one that waits: the window asked for runs to there, and the rest of it is
 *  a placeholder after `nodes` until they arrive. */
export type Slice = {
  readonly from: number;
  readonly nodes: readonly TemplateNode[];
  readonly waitsTo?: number;
  /** Set when `nodes` ends at a child that cannot be placed because a length
   *  or a type is in bytes that cannot be read: why they cannot. */
  readonly endsAt?: Unplaced;
};

/** Why fields cannot be placed: the reason the bytes that place them cannot
 *  be read, in words and as a kind. */
export type Unplaced = { readonly why: string; readonly state: UnreadState };

type Common = {
  readonly key: string;
  /** Which top-level division of the file this sits in. */
  readonly section: number;
  /** Steps of structure below its section heading. */
  readonly depth: number;
  readonly offsetBits: number;
  readonly sizeBits: number;
};

export type Item = Common &
  (
    | {
        /** A division of the file. `level` 0 is a top-level one, 1 a named
         *  part inside it; anything deeper is rows. */
        readonly kind: "heading";
        readonly level: 0 | 1;
        readonly path: readonly number[];
        /** Absent for a heading over a run of sibling fields, which is a
         *  division of the file with no field of its own to name it. */
        readonly node: TemplateNode | null;
        /** What the heading says. The field's own name, except that an
         *  element of a list carries the list's name too: a part of the file
         *  called `[1]` says nothing from across the room, and `pages[1]`
         *  says which list it is one of. Empty when there is no node. */
        readonly title: string;
        /** The children it covers, when it covers a run of them. */
        readonly from: number;
        readonly to: number;
        readonly open: boolean;
        /** What this part was reached through, when it was reached rather
         *  than contained. See `hop`. */
        readonly via: string | null;
      }
    | {
        readonly kind: "row";
        readonly path: readonly number[];
        readonly node: TemplateNode;
        /** True while this row's children are listed below it. */
        readonly open: boolean;
        /** How many children the listing actually draws, when that is fewer
         *  than the structure has because some of them are hidden. Null for
         *  every row that shows what the core counted, which is every row
         *  while nothing is hidden and every row whose children are not all
         *  in hand: counting what is drawn means having read it. */
        readonly shownChildren: number | null;
        /** The sibling that reads this field for a length, a count, a type
         *  or a position, when there is one and it is drawn. The row says so:
         *  a field exists because something uses it, and that is the answer
         *  to what a length prefix is for. */
        readonly reads: { readonly name: string; readonly path: readonly number[] } | null;
        /** The type of the field that pointed here, when this row stands for
         *  a pointer and its target at once: `at → ObjectHeader`. Null for
         *  every row that is where it was declared, which is nearly all of
         *  them. See `hop`. */
        readonly via: string | null;
      }
    | {
        /** Bytes no row of the listing covers. `unmapped` says which kind:
         *  inside a structure it is the format leaving space, and between or
         *  after the file's own parts it is the template not reaching them.
         *  Both rows read "unmapped"; the difference is in where they sit and
         *  in what the rail and the hex view make of them, which is what the
         *  flag is for. */
        readonly kind: "gap";
        readonly path: readonly number[];
        readonly unmapped: boolean;
        /** Set when no row covers these bytes because the fields in them are
         *  placed by bytes that cannot be read. */
        readonly unplaced?: Unplaced;
      }
    | {
        /** A structure the format stores as a table of rows. */
        readonly kind: "record";
        readonly path: readonly number[];
        readonly node: TemplateNode;
        readonly count: number;
      }
    | {
        /** One end of a list that is only partly drawn: the elements before
         *  the drawn ones, or the ones after them. Its own extent is the
         *  bytes of the elements it stands for, so the two of them and the
         *  drawn rows between them account for the whole list. */
        readonly kind: "more";
        readonly side: "earlier" | "later";
        readonly path: readonly number[];
        /** The window it is an end of, so a click can move that end. */
        readonly from: number;
        readonly to: number;
        readonly remaining: number;
      }
    | {
        /** The bytes behind an item, shown under it. Its own extent is what
         *  the strip covers, which is not always the whole of the item: a
         *  four-kilobyte page opens on its header, not on four kilobytes. */
        readonly kind: "bytes";
        readonly path: readonly number[];
        /** The item the strip belongs to, so closing it finds its own key. */
        readonly owner: string;
        readonly name: string;
        /** True for a stretch with no fields worth a strip of chips: a gap,
         *  or one opaque field. Its bytes are drawn as a scrolling dump, all
         *  of them, sixteen a line. */
        readonly dump: boolean;
      }
    | {
        /** The bytes behind this stretch have not been read yet. */
        readonly kind: "pending";
        readonly path: readonly number[];
        readonly reachedBytes: number;
        /** True when what it waits on is more work rather than bytes of
         *  the file. */
        readonly working: boolean;
        /** How far the pass the children of `path` wait on had got when they
         *  were asked for: the stream under this stretch, and not another
         *  one being unpacked at the same time. Null when they wait on
         *  something else. */
        readonly unpacking: Unpacking | null;
      }
    | {
        /** What the file is a picture of, ahead of how it is written: the
         *  decoded image at the top of an image file. Not a part of the file,
         *  so it covers no bytes, sits in no section, and is neither in the
         *  outline nor on the file map. */
        readonly kind: "card";
        readonly card: CardKind;
        readonly path: readonly number[];
      }
    | {
        /** The one switch a template offers over how its own rows are drawn,
         *  at the top of the listing. Not a part of the file, so like the
         *  content card it covers no bytes, sits in no section, and is
         *  neither in the outline nor on the file map. `switch` names which
         *  one it is; the words for it are the drawing's business, the way
         *  everything else in this file leaves the wording alone. */
        readonly kind: "switch";
        readonly switch: string;
        readonly on: boolean;
        readonly path: readonly number[];
      }
    | {
        /** A structure the format keeps in a shape that is not the shape it
         *  means: a JPEG quantisation table written along the diagonals, a
         *  Huffman table whose codes are written nowhere. Drawn as a card
         *  instead of as its fields, the way a `record` is drawn as a table.
         *  Not a heading, so like the content card it is out of the outline
         *  and off the file map; unlike it, it does cover the bytes of the
         *  structure it stands for. */
        readonly kind: "formatcard";
        /** Which card the format's reader asked for. Opaque here: nothing in
         *  this file knows one from another. */
        readonly card: string;
        readonly path: readonly number[];
        readonly node: TemplateNode;
      }
  );

/** The kinds of content a file can open with. Only pictures so far. */
export type CardKind = "image";

export type FlatOptions = {
  /** Whether a structure is drawn as a table of records rather than field by
   *  field. Format-specific, and settled by the caller: see the handover's
   *  open question about where that belongs. */
  readonly isRecord?: (node: TemplateNode) => boolean;
  /** Whether a structure is drawn as a card of its own rather than field by
   *  field, and which card. Format-specific, and settled by the caller for
   *  the same reason `isRecord` is. A node with a card is always opened: a
   *  card the reader has to find is a card nobody sees. */
  readonly formatCard?: (node: TemplateNode) => string | null;
  /** How much structure a run of siblings is worth drawing, for a view that
   *  wants to override what the shapes say. Format-specific, and settled by
   *  the caller for the same reason `isRecord` is: changing how a format is
   *  drawn should not mean changing what its template says the bytes are.
   *  Absent, or returning null, leaves it to `headingdensity`. */
  readonly density?: (parent: TemplateNode, kids: readonly TemplateNode[]) => Density | null;
  /** Whether a structure's row already says everything that is in it, so that
   *  it arrives shut: a pickled dict's entry whose row reads `True`. Asked
   *  with the fields under it, and only once those are in hand. */
  readonly saysItself?: (node: TemplateNode, kids: readonly TemplateNode[]) => boolean;
  readonly page?: number;
  readonly sectionListMax?: number;
  /** What the file opens with, before its first part: the picture an image
   *  file is of. Null or absent for a file that is only its bytes. */
  readonly card?: CardKind | null;
  /** Whether the rows the template itself calls machinery are left out. A
   *  familiar pickle writes one opcode byte between every two values, and a
   *  dict entry of a key and a value reads as five rows with them; this is
   *  the reader having asked for the two. Only the template's own word
   *  counts, not the reading `isMachinery` infers from `consumed_by`: that
   *  one is a guess about what a field is for, and hiding rows on a guess
   *  would hide the fields the reader came for. */
  readonly hideMachinery?: boolean;
  /** The switch to offer at the top of the listing, keyed by whatever the
   *  drawing looks its words up under. Null or absent for a template with
   *  nothing to switch. */
  readonly listingSwitch?: { readonly key: string; readonly on: boolean } | null;
  /** How long the file is, in bits, when the root structure does not say.
   *  An HDF5 root is ninety-six bytes and reaches the rest of the file by
   *  address, so the root's own size is not the file's; the bytes past it
   *  are still the file's and are still a row. */
  readonly fileBits?: number;
  /** `OPEN_BUDGET`, for a test that wants a small one. */
  readonly openBudget?: number;
  /** How big a chunk of the file is, when the file is fetched in chunks and
   *  only some of them are held. Absent for bytes that are all in memory,
   *  such as an unpacked stream. */
  readonly chunkBytes?: number | undefined;
  /** `CHUNK_BUDGET`, for a test that wants a small one. */
  readonly chunkBudget?: number;
};

export type Flattened = {
  readonly items: readonly Item[];
  /** True while any part of the list is waiting on bytes. Ask again once the
   *  chunks the source wanted have arrived. */
  readonly pending: boolean;
  readonly reachedBytes: number;
  /** How many chunks of the file the walk read nodes from. Zero without
   *  `chunkBytes`. */
  readonly chunks: number;
};

export function pathKey(path: readonly number[]): string {
  return path.join(".");
}

/** The bit one past the last this node covers. */
function endBits(n: TemplateNode): number {
  return n.offset_bits + n.size_bits;
}

/** Children in the order their bytes are, which is not the order they are
 *  declared in once a format places them by offset. A stable sort keeps
 *  fields of no size beside the field they were declared next to. */
function inFileOrder(nodes: readonly TemplateNode[]): TemplateNode[] {
  return nodes.map((n, i) => ({ n, i })).sort((a, b) => a.n.offset_bits - b.n.offset_bits || a.i - b.i).map((x) => x.n);
}

/** True when a list's elements are parts of the file in their own right,
 *  rather than a run of values inside one part. `how` is what the shapes (or
 *  the view) make of the elements: a run drawn as rows is not divisions of the
 *  file however much of it they cover. */
function elementsAreSections(node: TemplateNode, kids: readonly TemplateNode[], max: number, fileBits: number, how: Density): boolean {
  if (!node.composite || kids.length === 0 || kids.length > max) return false;
  if (!kids.every((k) => k.composite)) return false;
  if (how === "rows") return false;
  return fileBits > 0 && node.size_bits >= fileBits * SECTION_SHARE;
}

/**
 * Where a parent's children divide into top-level parts of the file. The
 * answer is the child indices that begin a new one; a run of fields between
 * two of them is one part with no field of its own.
 *
 * The rule that matched the mockups: a structure's plain fields run together,
 * and each composite child among them is a part of its own. A SQLite file is
 * its hundred-byte header and then its pages, and the template declares all
 * of that as one flat structure.
 */
export function sectionBreaks(kids: readonly TemplateNode[]): number[] {
  const breaks: number[] = [];
  let inLeafRun = false;
  // Fields with no bytes, which is what a computed value is, are not a part
  // of the file: a heading saying `Fields, 0 bytes` names nothing. They go
  // with the leaf run that follows them, or, when a structure follows, with
  // whatever part they are already in.
  let weightless: number | null = null;
  kids.forEach((k, i) => {
    if (k.composite) {
      breaks.push(i);
      inLeafRun = false;
      weightless = null;
    } else if (k.size_bits === 0) {
      if (!inLeafRun && weightless === null) weightless = i;
    } else if (!inLeafRun) {
      breaks.push(weightless ?? i);
      inLeafRun = true;
      weightless = null;
    }
  });
  if (breaks.length === 0 && kids.length > 0) breaks.push(0);
  return breaks;
}

/** Whether two siblings are in the same top-level part of the file. Machinery
 *  is only machinery in the reading where the field it places is beside it:
 *  SQLite's `page_size` sizes pages that are not in the header it is written
 *  in, and calling it plumbing there would be calling the file's own shape
 *  plumbing. */
function sameSection(breaks: readonly number[], a: number, b: number): boolean {
  const lo = Math.min(a, b);
  const hi = Math.max(a, b);
  return !breaks.some((i) => i > lo && i <= hi);
}

/** Whether a field's value is worked out by the template rather than read from
 *  bytes of its own. The type column says `computed` for a whole number,
 *  `computed text` for a word found elsewhere and `computed real` for a number
 *  with a fraction, and all three are the same kind of row. */
export function isComputed(node: TemplateNode): boolean {
  return node.type === "computed" || node.type.startsWith("computed ");
}

/** Whether a field is this structure's machinery. What it places is the
 *  template's own answer; whether that counts as this structure's plumbing
 *  is this view's, and depends on where the two of them land. */
function isMachinery(node: TemplateNode, index: number, breaks: readonly number[]): boolean {
  // A computed value has no bytes, so it cannot be the bytes that place other
  // bytes, which is the whole of what this asks. What it is instead is the
  // template working something out in the open: ZIP's `data_size` is the
  // answer to whether the size in the header or the one in the ZIP64 extra
  // field is the real one.
  if (isComputed(node)) return false;
  if (node.machinery !== null) return node.machinery;
  return node.consumed_by !== null && sameSection(breaks, index, node.consumed_by);
}

/** Whether this child is a row the reader has asked not to see. Only a leaf,
 *  and only where the template itself said so: a structure called machinery
 *  still holds fields, and dropping it would drop them with it. Its bytes are
 *  still the parent's to account for — see `rows`, which advances the cursor
 *  past a hidden child before it skips it, so nothing is drawn as a gap where
 *  a row used to be. */
function isHidden(w: Walk, node: TemplateNode): boolean {
  return w.opts.hideMachinery === true && node.machinery === true && !node.composite;
}

class Walk {
  readonly items: Item[] = [];
  pending = false;
  reachedBytes = 0;
  readonly page: number;
  readonly sectionListMax: number;
  readonly openBudget: number;
  readonly chunkBudget: number;
  /** The chunks of the file that the nodes read so far are in, when the file
   *  is fetched in chunks. */
  readonly chunks = new Set<number>();
  /** Items ahead of this walk in the list, when it walks one fold of a list
   *  already made. The budget counts from the top of the list, so a fold
   *  walked again opens what the whole walk would have. */
  before = 0;
  section = -1;
  /** The whole file, for deciding what counts as a division of it. */
  fileBits = 0;

  readonly src: TreeSource;
  readonly state: ListingState;
  readonly opts: FlatOptions;

  constructor(src: TreeSource, state: ListingState, opts: FlatOptions) {
    this.src = src;
    this.state = state;
    this.opts = opts;
    this.page = opts.page ?? PAGE;
    this.sectionListMax = opts.sectionListMax ?? SECTION_LIST_MAX;
    this.openBudget = opts.openBudget ?? OPEN_BUDGET;
    this.chunkBudget = opts.chunkBudget ?? CHUNK_BUDGET;
  }

  /** Whether a fold is open: what the reader did, or failing that what the
   *  fold does on arrival. Shut by the reader beats everything. */
  isOpen(key: string, arrivesOpen: boolean): boolean {
    if (this.state.closed.has(key)) return false;
    if (this.state.open.has(key)) return true;
    return arrivesOpen && this.before + this.items.length < this.openBudget && this.chunks.size < this.chunkBudget;
  }

  /** Note which chunks of the file `nodes` are in. Only the file's own nodes
   *  count: an unpacked stream is all in memory. */
  private count(nodes: readonly TemplateNode[]): void {
    const size = this.opts.chunkBytes;
    if (size === undefined) return;
    for (const n of nodes) if (n.space === 0) this.chunks.add(Math.floor(n.offset_bits / 8 / size));
  }

  /** The strip under an item, when its bytes are showing: because the reader
   *  asked, or because they arrive showing and the reader has not shut them.
   *  `over` is the stretch it covers, which the caller works out: an item and
   *  the bytes worth opening it on are not always the same. */
  strip(
    owner: string,
    path: readonly number[],
    name: string,
    over: { readonly start: number; readonly end: number },
    depth: number,
    how: { readonly arrivesShowing?: boolean; readonly dump?: boolean } = {},
  ): void {
    if (this.state.closed.has(owner)) return;
    if (!(how.arrivesShowing ?? false) && !this.state.bytes.has(owner)) return;
    this.push({
      kind: "bytes",
      key: `bytes:${owner}`,
      section: this.section,
      depth,
      offsetBits: over.start,
      sizeBits: Math.max(0, over.end - over.start),
      path,
      owner,
      name,
      dump: how.dump ?? false,
    });
  }

  /** Which children of `path` are drawn: the reader's window on it, or the
   *  first page when they have not moved one. */
  window(path: readonly number[], count: number): Window {
    const win = this.state.shown.get(pathKey(path));
    if (count <= 0) return { from: 0, to: 0 };
    const from = Math.min(Math.max(0, win?.from ?? 0), count - 1);
    return { from, to: Math.min(count, Math.max(from + 1, win?.to ?? this.page)) };
  }

  /** Children of `path` the reader has asked to see. Returns null, having
   *  noted that the walk waits, when none of them is there yet; and when the
   *  core is still working on the rest and gave the first few, those, with
   *  `waitsTo` set. Either way the caller puts a pending item where the rest
   *  go. A slice waiting on bytes of the file comes whole or not at all. */
  kids(path: readonly number[], count: number): Slice | null {
    const { from, to } = this.window(path, count);
    const reply = this.src.children(path, from, to);
    if (reply.status === "ok") {
      this.count(reply.node);
      return { from, nodes: reply.node };
    }
    if (reply.status === "error") {
      if (reply.ready === undefined) return { from, nodes: [] };
      this.count(reply.ready);
      return { from, nodes: reply.ready, endsAt: { why: reply.message, state: reply.state ?? "packed" } };
    }
    this.pending = true;
    this.reachedBytes = Math.max(this.reachedBytes, reply.reachedBytes);
    // Waiting on bytes is waiting on at least one chunk the walk has not
    // counted yet, since the nodes it is in have not come back. Counted as
    // one, under a number no real chunk has.
    if (this.opts.chunkBytes !== undefined) this.chunks.add(-1 - this.waits++);
    // A pass reading its run a window at a time answers "pending" between
    // windows with the same `ready` and `unpacking` as a "working" reply.
    this.waitedOn.set(pathKey(path), { working: reply.status === "working", unpacking: reply.unpacking ?? null });
    const ready = reply.ready ?? [];
    if (ready.length === 0) return null;
    this.count(ready);
    return { from, nodes: ready, waitsTo: to };
  }

  /** Replies that were pending, for `kids` to number them. */
  private waits = 0;

  /** What the children of each path `kids` was told to wait for wait on, by
   *  `pathKey`, for the pending item put where they go. */
  private readonly waitedOn = new Map<string, { readonly working: boolean; readonly unpacking: Unpacking | null }>();

  push(item: Item): void {
    this.items.push(item);
  }

  /** The pending item for the children of `path` that have not arrived,
   *  over the stretch `over` they will take up. */
  waiting(path: readonly number[], depth: number, over: { readonly offset_bits: number; readonly size_bits: number }): void {
    const on = this.waitedOn.get(pathKey(path));
    this.push({
      kind: "pending",
      key: `wait:${pathKey(path)}`,
      section: this.section,
      depth,
      offsetBits: over.offset_bits,
      sizeBits: over.size_bits,
      path,
      reachedBytes: this.reachedBytes,
      working: on?.working ?? false,
      unpacking: on?.unpacking ?? null,
    });
  }
}

/**
 * The file as a list of items, top to bottom.
 *
 * `pending` says the answer is incomplete rather than wrong: the parts that
 * could be read are in the list and the rest is marked where it belongs, so
 * a file being streamed draws as far as it has got and fills in behind.
 */
export function flatten(src: TreeSource, state: ListingState, opts: FlatOptions = {}): Flattened {
  const w = new Walk(src, state, opts);
  const root = src.node([]);
  if (root.status === "error") return { items: [], pending: false, reachedBytes: 0, chunks: 0 };
  if (root.status !== "ok") return { items: [], pending: true, reachedBytes: root.reachedBytes, chunks: 0 };
  w.fileBits = Math.max(root.node.size_bits, opts.fileBits ?? 0);
  // Above the content card rather than below it: a card is four hundred pixels
  // of picture, and a control under one is a control off the first screenful.
  // Like the card, it is not a part of the file and takes no section number.
  const sw = opts.listingSwitch ?? null;
  if (sw !== null) w.push({ kind: "switch", key: `switch:${sw.key}`, section: -1, depth: 0, offsetBits: 0, sizeBits: 0, switch: sw.key, on: sw.on, path: [] });
  // The content comes before the structure. It is not a part of the file, so
  // it takes no section number: the first heading below it is still part 0.
  const card = opts.card ?? null;
  if (card !== null) w.push({ kind: "card", key: `card:${card}`, section: -1, depth: 0, offsetBits: 0, sizeBits: 0, card, path: [] });
  const kids = w.kids([], root.node.child_count);
  if (kids === null) {
    w.waiting([], 0, root.node);
    return { items: w.items, pending: true, reachedBytes: w.reachedBytes, chunks: w.chunks.size };
  }
  sections(w, [], root.node, kids.nodes, kids.from, null, kids.waitsTo !== undefined, kids.endsAt);
  return { items: w.items, pending: w.pending, reachedBytes: w.reachedBytes, chunks: w.chunks.size };
}

/** A part of the file as the outline names it: the key of its heading, the
 *  path of the structure it is, or of the structure it is a run of fields in,
 *  and its level. */
export type PartRef = { readonly key: string; readonly path: readonly number[]; readonly level: 0 | 1 };

/**
 * The items under one heading of the listing, walked on their own.
 *
 * For the hex view, which draws a structure as its fields in place of its
 * bytes. They come from the same `body` and `rows` the listing's own walk
 * uses, so a field is the same row in both. The heading itself is left out.
 *
 * `before` is how many items the caller has already made for other parts,
 * which counts against the budget for structures that arrive open.
 */
export function partItems(src: TreeSource, state: ListingState, opts: FlatOptions, part: PartRef, before = 0): Flattened {
  const w = new Walk(src, state, opts);
  w.before = before;
  w.fileBits = opts.fileBits ?? 0;
  const done = (): Flattened => ({ items: w.items, pending: w.pending, reachedBytes: w.reachedBytes, chunks: w.chunks.size });
  const reply = src.node(part.path);
  if (reply.status === "error") return done();
  if (reply.status !== "ok") return { items: [], pending: true, reachedBytes: reply.reachedBytes, chunks: 0 };
  const node = reply.node;
  const inner = w.kids(part.path, node.child_count);
  // A heading over a run of fields has the run in its key: see `runHeading`.
  const run = /\[(\d+)-(\d+)\]$/.exec(part.key);
  if (run !== null) {
    if (inner === null) w.waiting(part.path, 1, node);
    else rows(w, part.path, inner.nodes.slice(Number(run[1]), Number(run[2])), inner.from + Number(run[1]), 1, null, inner.nodes.length, inner.nodes, inner.from);
    return done();
  }
  if (inner === null) w.waiting(part.path, part.level + 1, node);
  else body(w, part.path, node, inner, part.level + 1);
  return done();
}

/** A stretch of the list to replace, and what to put there. `from` to `to` is
 *  the run the item and everything under it occupied; `items` is that run as it
 *  is now. */
export type Refold = {
  readonly items: readonly Item[];
  readonly from: number;
  readonly to: number;
  readonly pending: boolean;
  readonly reachedBytes: number;
};

/**
 * One item's fold, walked again on its own.
 *
 * Opening a structure changes what is under that structure and nothing else:
 * the parts of the file, their numbering, the rows above it and the rows after
 * it are all what they were. So the whole tree does not have to be walked to
 * find that out. `state` is the state as it is now, `at` the index of the item
 * whose fold moved, and the answer is the run of the list to replace.
 *
 * It walks the item itself as well as its contents, since the item says
 * whether it is open and whether its bytes are showing, and it goes through the
 * same `child` and `heading` the first walk used: two ways of producing the
 * same rows would be two things to keep in step. That is why the same call
 * answers a byte strip opening as well as a fold — a strip is part of what an
 * item stands over, so the run to replace is the same run either way.
 *
 * Null for an item with nothing of its own to walk, which the caller answers by
 * walking the whole tree.
 */
export function refold(src: TreeSource, state: ListingState, opts: FlatOptions, items: readonly Item[], at: number): Refold | null {
  const item = items[at];
  if (item === undefined) return null;
  const w = new Walk(src, state, opts);
  w.section = item.section;
  w.before = at;
  // Whether the item arrives open turns on how long the list it is in is,
  // which is its parent's to say. One read, on a click.
  const total = (): number => {
    const parent = src.node(
      listedUnder(item.path, (p) => {
        const r = src.node(p);
        return r.status === "ok" ? r.node : null;
      }),
    );
    return parent.status === "ok" ? parent.node.child_count : 0;
  };
  // An item that stands for a pointer and its target already holds the target,
  // so walking it again hops nothing and the pointer's type would be lost. It
  // comes back in instead: what the item said the first time is what it says
  // after a click on its fold.
  if (item.kind === "row") {
    child(w, item.node, item.depth, total(), item.reads, "headings", item.via);
  } else if (item.kind === "heading" && item.node !== null && item.level === 1) {
    // A heading at this level is what `child` makes of a composite nothing
    // reads, so that is what to hand back to it.
    child(w, item.node, item.depth, total(), null, "headings", item.via);
  } else if (item.kind === "heading" && item.node !== null) {
    // A top-level part, which `sections` made by reading its children and
    // handing them to `heading`. Reading them again is the same question with
    // the same answer, since nothing above this item moved.
    const inner = w.kids(item.path, item.node.child_count);
    heading(w, item.path, item.node, item.level, item.from, item.to, inner, item.title, true, item.via);
  } else return null;
  // What the item stood over: its own byte strip, which sits at its depth, and
  // then everything indented under it. The first item at its depth or above is
  // the next sibling, or the end of the part.
  let to = at + 1;
  const strip = items[to];
  if (strip?.kind === "bytes" && strip.owner === item.key) to += 1;
  while (to < items.length && (items[to]?.depth ?? 0) > item.depth) to += 1;
  return { items: w.items, from: at, to, pending: w.pending, reachedBytes: w.reachedBytes };
}

/** What a part is called on its heading. An element of a list is named `[n]`
 *  by the template, which is its place and not its name; the list's name in
 *  front of it is what a reader can find it by again. */
function titleOf(node: TemplateNode, list: string | null): string {
  return list !== null && /^\[\d+\]$/.test(node.name) ? `${list}${node.name}` : node.name;
}

/** The top-level parts of the file, and what is in each. `list` is the name
 *  of the list these are the elements of, when they are. `waits` says the
 *  parts after `kids` have not arrived: a pending item stands for them after
 *  the last one, over the rest of the parent. `unplaced` is what a slice that ends
 *  at a field that cannot be placed says: see `Slice.endsAt`. */
function sections(w: Walk, path: readonly number[], parent: TemplateNode, kids: readonly TemplateNode[], base = 0, list: string | null = null, waits = false, unplaced?: Unplaced): void {
  const breaks = sectionBreaks(kids);
  // What each part of the file actually covers, worked out before any of them
  // is drawn. Template order is not file order: a PDF declares the offset of
  // its cross-reference table before the table itself — so a running cursor
  // through the declarations answers the wrong question, and a field that
  // points elsewhere answers it at the pointer rather than at the target.
  type Part = {
    readonly from: number;
    readonly to: number;
    /** The one composite this part is, once a pointer has been followed to
     *  what it points at. Null for a part made of a run of plain fields. */
    readonly node: TemplateNode | null;
    readonly via: string | null;
    readonly inner: Slice | null;
    readonly extent: Span | null;
  };
  const parts: Part[] = [];
  breaks.forEach((from, b) => {
    const to = breaks[b + 1] ?? kids.length;
    const first = kids[from];
    if (first === undefined) return;
    // Fields of no bytes after a structure join its part (see
    // `sectionBreaks`), and they do not make it a run of plain fields: a
    // JPEG's segments followed by an empty `trailer` are still the segments,
    // not a part headed "Trailer". The empty fields are drawn after it.
    const alone = kids.slice(from + 1, to).every((k) => !k.composite && k.size_bits === 0);
    if (alone && first.composite) {
      // A part of the file that is one pointer is the part it points at. Only
      // when what it points at is a structure: a heading is a division of the
      // file with rows under it, and a pointer to a single string has none to
      // put there, so that one keeps the pointer's own row.
      const h = hop(w, first);
      const node = h.node.composite ? h.node : first;
      const via = h.node.composite ? h.via : null;
      const inner = w.kids(node.path, node.child_count);
      const covers = pointee(w, node.path, node, inner);
      parts.push({ from, to, node, via, inner, extent: extentOf([covers]) });
      return;
    }
    parts.push({ from, to, node: null, via: null, inner: null, extent: extentOf(kids.slice(from, to)) });
  });
  // Rule 1 is about the file, not only about the insides of a structure. The
  // parts of a 450 MiB HDF5 file that its template describes are its first
  // ninety-six bytes; everything after that is reached through addresses
  // rather than by lying next to them, and a listing that simply stops at
  // 0x60 has lost four hundred and fifty megabytes without a word.
  //
  // The root's end is the file's end, whatever the root structure says its
  // own size is; anything inside the root ends where it ends.
  const end = path.length === 0 ? Math.max(endBits(parent), w.fileBits) : endBits(parent);
  // A framed structure keeps its own punctuation: the braces of a JSON object
  // and the whitespace inside them are the object, and its members account for
  // everything between them. So the stretch the parts have to cover runs from
  // the first of them to the last, and not from brace to brace.
  const spans = parts.map((p) => p.extent).filter((e): e is Span => e !== null);
  const framed = parent.framed && spans.length > 0;
  const from = framed ? Math.min(...spans.map((s) => s.start)) : parent.offset_bits;
  // While parts are still to come, no stretch of the parent is known to be a
  // hole: a part placed by an offset may land before, between or after the
  // ones that arrived. The pending item after the last part stands for them.
  const to = framed || waits ? Math.max(from, ...spans.map((s) => s.end)) : end;
  const holes = waits ? [] : uncovered(from, to, parts.map((p) => p.extent));
  // Every hole starts either where the parent does or where some part ends,
  // so each one has a place in the list without the parts being reordered.
  const drawnHoles = new Set<number>();
  const at = (bit: number): void => {
    for (const hole of holes) {
      if (hole.start !== bit || drawnHoles.has(hole.start)) continue;
      drawnHoles.add(hole.start);
      gap(w, path, hole.start, hole.end, 0, true, hole.end === to ? unplaced : undefined);
    }
  };
  at(parent.offset_bits);
  for (const part of parts) {
    w.section += 1;
    const only = part.node;
    if (only !== null) {
      // A list of a handful of structures is a handful of parts of the file,
      // not one part holding a list: three SQLite pages read as three. Only a
      // list drawn whole can be, since a part of the file that is only some of
      // a list is not a part of the file.
      const how = part.inner === null ? "headings" : (w.opts.density?.(only, part.inner.nodes) ?? densityOf(part.inner.nodes));
      if (part.inner !== null && part.inner.from === 0 && part.inner.nodes.length === only.child_count && elementsAreSections(only, part.inner.nodes, w.sectionListMax, w.fileBits, how)) {
        w.section -= 1;
        sections(w, only.path, only, part.inner.nodes, part.inner.from, only.name, false, part.inner.endsAt);
      } else {
        heading(w, only.path, only, 0, part.from, part.to, part.inner, titleOf(only, list), true, part.via);
      }
      if (part.to - part.from > 1) rows(w, path, kids.slice(part.from + 1, part.to), base + part.from + 1, 1, null, kids.length, kids, base);
    } else {
      runHeading(w, path, kids, part.from, part.to, base);
    }
    if (part.extent !== null) at(part.extent.end);
  }
  if (waits) w.waiting(path, 0, { offset_bits: to, size_bits: Math.max(0, end - to) });
}

/** A stretch of bits. */
type Span = { readonly start: number; readonly end: number };

/** What a run of siblings covers between them. Fields of no bytes contribute
 *  nothing: a computed value is not a stretch of the file. */
function extentOf(nodes: readonly TemplateNode[]): Span | null {
  const real = nodes.filter((n) => n.size_bits > 0);
  if (real.length === 0) return null;
  return { start: Math.min(...real.map((n) => n.offset_bits)), end: Math.max(...real.map(endBits)) };
}

/** The stretches of `start` to `end` that none of `spans` covers, in order. */
function uncovered(start: number, end: number, spans: readonly (Span | null)[]): Span[] {
  const sorted = spans.filter((s): s is Span => s !== null).sort((a, b) => a.start - b.start);
  const holes: Span[] = [];
  let cursor = start;
  for (const span of sorted) {
    if (span.start > cursor) holes.push({ start: cursor, end: Math.min(span.start, end) });
    cursor = Math.max(cursor, span.end);
    if (cursor >= end) break;
  }
  if (cursor < end) holes.push({ start: cursor, end });
  return holes.filter((h) => h.end > h.start);
}

/** What a heading covers. A field that points elsewhere costs nothing where
 *  it is declared, so its node is empty and sits at the pointer; a heading
 *  saying `directory, 0 bytes` there is not where the directory is. The one
 *  thing it points at is. */
function pointee(w: Walk, path: readonly number[], node: TemplateNode, inner: Slice | null): TemplateNode {
  if (node.size_bits !== 0 || !node.composite || node.child_count !== 1) return node;
  const only = (inner ?? w.kids(path, 1))?.nodes[0];
  return only !== undefined && only.size_bits > 0 ? only : node;
}

/** A node the listing drew in place of the field that pointed at it, and the
 *  type of the field that did the pointing. */
export type Hop = { readonly node: TemplateNode; readonly via: string | null };

/**
 * What one item stands for, where a field reads its contents somewhere else.
 *
 * A field declared with `Ty::At` costs no bytes where it stands and reads its
 * contents at an address taken from the file. The core gives it exactly one
 * child: the thing at that address, which keeps the field's own name (see
 * `place_child` in `eval/mod.rs`) and carries the real type. So the tree holds
 * two nodes saying the same thing one level apart: `object` of type
 * `at → ObjectHeader` with `object` of type `ObjectHeader` inside it. Drawing
 * both spends a level of indent and a row on a repeat. HDF5 reaches
 * everything by address, so that doubled every hop: two messages sat seven
 * levels deep, and a b-tree of depth three cost six levels before a key.
 *
 * Worse than the length, the indent says something false. Everywhere else in
 * the listing a step in means "these bytes are inside those bytes", and here
 * it means "reached from", with nothing to say so: the target is usually
 * nowhere near the pointer.
 *
 * Both go away by drawing the pair as one item. The item is the child, which
 * is where the bytes are, and which is the path a hex click and `locate` land
 * on; what it wears is the pointing field's type, `at → ObjectHeader`, which
 * the core already writes and which says both what the thing is and that it
 * was reached rather than contained. The arrow lands only on the rows that
 * hop, so the formats where the indent means exactly what it says are left
 * alone.
 *
 * The shape is what tells one of these apart, since a type name is all the
 * view has to go on: no bytes of its own, one child, and that child carrying
 * its name. `Ty::PointerList` and `Ty::Chain` place their children by address
 * the same way, but call them `[0]`, `[1]`, …, so a list that happens to hold
 * one element does not match and keeps its element row, which is right: `[0]`
 * is a name the wrapper does not say. `Ty::Decoded` does pass its
 * name to its one child, but a compressed run covers the bytes it occupies,
 * so it fails the first test.
 *
 * Pointers nest, and so does this: `at → at → X` is what the outer field's
 * type already reads, so the walk down keeps the first type it saw and stops
 * at the first node that is not another pointer.
 *
 * Nothing is collapsed away where the pointer did not arrive: a null address,
 * a ring, or an offset past the end leaves the child unreadable, and then the
 * pointing field is the only node there is and stands as its own row. Bytes
 * that have not been read yet leave it alone the same way, and the re-walk
 * when they land collapses it then.
 */
function hop(w: Walk, node: TemplateNode, inner: Slice | null = null): Hop {
  let at = node;
  let via: string | null = null;
  let kids = inner;
  // Far past any real nesting: the core refuses a thousand, and a file that
  // manages a hundred here is one this loop should leave rather than follow.
  for (let step = 0; step < 64; step++) {
    if (at.size_bits !== 0 || !at.composite || at.child_count !== 1) break;
    const only = (kids ?? w.kids(at.path, 1))?.nodes[0];
    if (only === undefined || only.name !== at.name) break;
    via ??= at.type;
    at = only;
    kids = null;
  }
  return { node: at, via };
}

/**
 * Where the item standing for the field at `path` actually is.
 *
 * Everything that sends the listing to a field names it by its path: a link
 * from the field that reads it, a click in the hex view, the outline. A
 * pointing field has no row of its own once its target has taken its place,
 * so a path naming one has to be followed the same way the walk followed it,
 * or the listing is asked for a row that is not there.
 */
/** `path`, or the first node on the way down to it that has no children to
 *  open. A JSON string read as one value, such as a dump's `"ATQA": "0400"`,
 *  is one row with no children, though the cursor in the hex view lands on
 *  the decoded bytes under it: the row is the one to take the reader to. So
 *  is the row of a string read as a structure, for the decoded run and the
 *  structure: only the structure's fields have rows under it. */
export function rowPath(src: TreeSource, path: readonly number[]): readonly number[] {
  for (let n = 1; n < path.length; n++) {
    const at = src.node(path.slice(0, n));
    if (at.status !== "ok") continue;
    if (!at.node.composite && at.node.child_count === 0) return path.slice(0, n);
    if (at.node.fields_at !== undefined && path.length <= at.node.fields_at.length) return path.slice(0, n);
  }
  return path;
}

export function hopPath(src: TreeSource, path: readonly number[]): readonly number[] {
  const w = new Walk(src, emptyState, {});
  const at = src.node(path);
  return at.status === "ok" ? hop(w, at.node).node.path : path;
}

/** One part of the file with a field of its own to name it. */
function heading(
  w: Walk,
  path: readonly number[],
  node: TemplateNode,
  level: 0 | 1,
  from: number,
  to: number,
  inner: Slice | null,
  title: string = node.name,
  wanted = true,
  via: string | null = null,
): void {
  const key = pathKey(path);
  const open = level === 0 || wanted;
  const covers = pointee(w, path, node, inner);
  w.push({
    kind: "heading",
    key: `h:${key}`,
    section: w.section,
    depth: level,
    offsetBits: covers.offset_bits,
    sizeBits: covers.size_bits,
    level,
    path,
    node,
    title,
    from,
    to,
    open,
    via,
  });
  // What the strip covers must not depend on whether the reader has opened
  // the heading: the same bytes button gave two different stretches before and
  // after a click. So when the strip is up, the children are read for it
  // whether or not they are being listed.
  const stripKey = `h:${key}`;
  const seen = inner ?? (w.state.bytes.has(stripKey) ? w.kids(path, node.child_count) : null);
  w.strip(stripKey, path, node?.name ?? "", frontOf(covers, seen), level + 1);
  if (!open) return;
  if (inner === null) {
    w.waiting(path, level + 1, node);
    return;
  }
  body(w, path, node, inner, level + 1);
}

/** What a heading opens on. A four-kilobyte page is not four kilobytes of hex:
 *  what a reader wants from it is the machinery at its front, which is where
 *  its first payload field begins. A part with no machinery opens on itself,
 *  and so does a list whose drawn elements do not include its first: the front
 *  of what is drawn is the middle of the part. */
function frontOf(node: TemplateNode, kids: Slice | null): { readonly start: number; readonly end: number } {
  const start = node.offset_bits;
  const whole = { start, end: start + node.size_bits };
  if (kids === null || kids.from > 0) return whole;
  const order = inFileOrder(kids.nodes);
  const first = order.find((k, i) => !isMachinery(k, i, []));
  if (first === undefined || first.offset_bits <= start) return whole;
  // Only a bulk structure is worth leaving out: the page's cells, which have
  // rows of their own to be read in. A plain field after the machinery is
  // part of what the reader asked to see, and the strip already cuts a long
  // one short by itself. A descriptor whose one byte of machinery is followed
  // by its magic string opens on the descriptor, not on the byte.
  if (!first.composite || first.child_count === 0) return whole;
  // And only when there is a front to look at. A list whose elements sit at
  // the back of a page has three and a half thousand bytes of free space
  // before its first element, and opening on that shows a strip with nothing
  // in it; a front of one field is not a front but a field, and the strip
  // would be that field's column and nothing else.
  if (order.filter((k) => k.offset_bits >= start && k.offset_bits < first.offset_bits).length < 2) return whole;
  return { start, end: first.offset_bits };
}

/** A part of the file made of a run of a structure's plain fields, which has
 *  no field of its own to name it: a file header declared inline with what it
 *  describes. */
function runHeading(
  w: Walk,
  path: readonly number[],
  kids: readonly TemplateNode[],
  from: number,
  to: number,
  base: number,
): void {
  const run = kids.slice(from, to);
  const first = run[0];
  const last = run[run.length - 1];
  if (first === undefined || last === undefined) return;
  w.push({
    kind: "heading",
    key: `h:${pathKey(path)}[${from}-${to}]`,
    section: w.section,
    depth: 0,
    offsetBits: first.offset_bits,
    sizeBits: endBits(last) - first.offset_bits,
    level: 0,
    path,
    node: null,
    title: "",
    from,
    to,
    open: true,
    via: null,
  });
  // The run's own edges are where the parts either side of it begin, so there
  // is nothing unaccounted for at them.
  // The run is a slice of a slice, so what reads one of its fields may be a
  // sibling outside it: SQLite's `page_size` is written in the header and read
  // by a page. The whole of the parent's children go along for that lookup.
  rows(w, path, run, base + from, 1, null, kids.length, kids, base);
}

/** What is inside one heading. */
function body(
  w: Walk,
  path: readonly number[],
  node: TemplateNode,
  kids: Slice,
  depth: number,
): void {
  const card = w.opts.formatCard?.(node) ?? null;
  // A card and a record table are drawn from the whole structure, not from
  // the rows in hand, so one whose children are still to come waits whole,
  // as it did before the first of them could be drawn on their own.
  if (kids.waitsTo !== undefined && (card !== null || w.opts.isRecord?.(node) === true)) {
    w.waiting(path, depth, node);
    return;
  }
  if (card !== null) {
    w.push({
      kind: "formatcard",
      key: `fc:${pathKey(path)}`,
      section: w.section,
      depth,
      offsetBits: node.offset_bits,
      sizeBits: node.size_bits,
      path,
      node,
      card,
    });
    rowStrips(w, path, depth);
    return;
  }
  if (w.opts.isRecord?.(node) === true) {
    w.push({
      kind: "record",
      key: `rec:${pathKey(path)}`,
      section: w.section,
      depth,
      offsetBits: node.offset_bits,
      sizeBits: node.size_bits,
      path,
      node,
      count: node.child_count,
    });
    rowStrips(w, path, depth);
    return;
  }
  drawn(w, path, node, kids, depth);
}

/** The byte strips under a view that draws its own rows: a record table or a
 *  format card. Neither lists the fields it was built from, so nothing in
 *  them answers "how is that row written"; asking a row for its bytes puts
 *  its strip under the view, which is the way back to the fields. Only rows
 *  already asked for are looked up, so a table of a million costs nothing
 *  until one of them is. */
function rowStrips(w: Walk, path: readonly number[], depth: number): void {
  const prefix = `r:${pathKey(path)}.`;
  for (const key of w.state.bytes) {
    if (!key.startsWith(prefix)) continue;
    const rowPath = key.slice(prefix.length).split(".").map(Number);
    if (rowPath.some((n) => !Number.isInteger(n))) continue;
    const full = [...path, ...rowPath];
    const reply = w.src.node(full);
    if (reply.status !== "ok") continue;
    w.strip(key, full, reply.node.name, { start: reply.node.offset_bits, end: endBits(reply.node) }, depth + 1);
  }
}

/**
 * A structure's children, with the ends of a list that is only partly drawn
 * standing for the elements that are not.
 *
 * The rows either side own the bytes of what they stand for, so the window's
 * edges are not holes: without that, jumping to element 19,974 would put
 * nineteen thousand elements' worth of "unused space" above it.
 */
function drawn(w: Walk, path: readonly number[], node: TemplateNode, slice: Slice, depth: number): void {
  const before = slice.from;
  // The children after one that cannot be placed have no rows to ask for.
  const after = slice.endsAt !== undefined ? 0 : node.child_count - (slice.from + slice.nodes.length);
  const order = inFileOrder(slice.nodes);
  const first = order[0];
  const last = order[order.length - 1];
  // A compressed stream's contents are not bytes of the stream: they are
  // counted in a space of their own, and none of them accounts for any of the
  // run the stream occupies. Measuring them against the parent's extent would
  // find the whole run unaccounted for and draw a gap over it.
  const elsewhere = first !== undefined && first.space !== node.space;
  // A field of no bytes has no edges of its own to measure its children
  // against: a pointer costs nothing where it is declared and its target
  // lives somewhere else entirely. Measuring the target against the pointer
  // would find every byte between the two unaccounted for and draw a gap over
  // them, inside a heading that is nowhere near them. So the children are the
  // extent.
  const hollow = node.size_bits === 0 && order.length > 0;
  const start = (before > 0 || hollow) && first !== undefined ? first.offset_bits : node.offset_bits;
  const end = hollow ? Math.max(...order.map(endBits)) : after > 0 && last !== undefined ? endBits(last) : endBits(node);
  // Where the elements this window leaves out are. Unknown for a hollow node,
  // whose own extent says nothing about them, so those ends stand for no
  // bytes rather than for the wrong ones.
  const outer = hollow ? { start, end } : { start: node.offset_bits, end: endBits(node) };
  const to = slice.waitsTo ?? slice.from + slice.nodes.length;
  // Elements in a space of their own have no bytes here to stand for either:
  // a list read from a JSON string's hex digits is listed under the string.
  if (before > 0) {
    edge(w, "earlier", path, depth, before, slice.from, to, elsewhere ? { start: outer.start, end: outer.start } : { start: outer.start, end: start });
  }
  // A JSON object's braces are its own, and its members account for every
  // byte between them. Measuring the members against the object's edges would
  // draw an unmapped row over each brace, so the edges are nobody's here.
  const bounds = elsewhere || node.framed ? null : { start, end };
  // Whether the composites in this run are parts of the file or values with
  // parts. Asked once for the run, so a list is drawn one way the whole way
  // down rather than a band here and a row there.
  const how = w.opts.density?.(node, slice.nodes) ?? densityOf(slice.nodes);
  // Children placed by offsets need not be in the file in the order they are
  // read, so a child still to come may sit between two that are drawn. Until
  // they are all in, no stretch between them is known to be a gap.
  const waits = slice.waitsTo !== undefined;
  rows(w, path, slice.nodes, slice.from, depth, bounds, node.child_count, slice.nodes, slice.from, how, !waits, slice.endsAt);
  if (waits) {
    // The children still to come go after the ones drawn, over the rest of
    // the structure. How much of it they cover is not known until they
    // arrive, so nothing there is a gap yet, and the list's end is not
    // counted. Children in a space of their own say nothing about where the
    // rest are, so the pending item stands over the whole structure.
    w.waiting(path, depth, elsewhere ? node : { offset_bits: end, size_bits: Math.max(0, outer.end - end) });
  } else if (after > 0) {
    edge(w, "later", path, depth, after, slice.from, to, elsewhere ? { start: outer.end, end: outer.end } : { start: end, end: outer.end });
  }
}

/** A structure's children as items: a row or a heading each, in the order
 *  their bytes are, with a gap wherever nothing covers them.
 *
 *  `bounds` is the stretch the children have to account for between them,
 *  which is the parent's own. Free space in a b-tree page sits between the
 *  cell pointers at the front and the cells at the back, and both edges are
 *  the parent's rather than a child's: without the bounds, three and a half
 *  thousand bytes of a four-thousand-byte page go unmentioned. Null for a run
 *  of fields that is not a whole structure, where the edges belong to the
 *  parts either side. */
function rows(
  w: Walk,
  path: readonly number[],
  kids: readonly TemplateNode[],
  base: number,
  depth: number,
  bounds: { readonly start: number; readonly end: number } | null,
  total: number,
  siblings: readonly TemplateNode[] = kids,
  sibBase: number = base,
  how: Density = "headings",
  gaps = true,
  unplaced?: Unplaced,
): void {
  const order = inFileOrder(kids);
  let cursor = bounds?.start ?? order[0]?.offset_bits ?? 0;
  // Which space these are counted in. A run of siblings is all in one, so the
  // first of them settles it; a gap between two of them is real, and one
  // measured against an offset from another space is not.
  const space = order[0]?.space ?? 0;
  for (const kid of order) {
    if (gaps && kid.offset_bits > cursor && kid.space === space) gap(w, path, cursor, kid.offset_bits, depth);
    cursor = Math.max(cursor, endBits(kid));
    // A row the reader has hidden. The cursor has already passed its bytes, so
    // they stay accounted for and no gap opens where the row was.
    if (isHidden(w, kid)) continue;
    // A field that is only its parent's contents has no name worth a level of
    // structure: its children stand in its place, at its depth.
    if (!kid.contents || !kid.composite || kid.child_count === 0) {
      child(w, kid, depth, total, consumerOf(kid, siblings, sibBase), how);
      continue;
    }
    const inner = w.kids(kid.path, kid.child_count);
    if (inner === null) w.waiting(kid.path, depth, kid);
    else drawn(w, kid.path, kid, inner, depth);
  }
  if (gaps && bounds !== null && cursor < bounds.end) gap(w, path, cursor, bounds.end, depth, false, unplaced);
}

function gap(w: Walk, path: readonly number[], from: number, to: number, depth: number, unmapped = false, unplaced?: Unplaced): void {
  const key = `gap:${pathKey(path)}@${from}`;
  w.push({
    kind: "gap",
    key,
    section: w.section,
    depth,
    offsetBits: from,
    sizeBits: to - from,
    path,
    unmapped,
    ...(unplaced === undefined ? {} : { unplaced }),
  });
  // A gap the reader can look into. What is in bytes nothing describes is the
  // one question the row cannot answer for them, so a gap longer than the row
  // can show arrives with its bytes under it, as a dump that scrolls: only
  // the lines on screen are read, so it costs the same however long it is.
  // A shorter one shows its bytes on the row itself.
  const whole = isWholeBytes(from, to - from);
  w.strip(key, path, "", { start: from, end: to }, depth + 1, { arrivesShowing: whole && to - from > DUMP_MIN_BYTES * 8, dump: whole });
}

/** One child of a structure: a heading when it is a named part with something
 *  inside it, a row otherwise. Rule 2: depth past a sub-heading is rows, not
 *  more indentation. */
/** The sibling that reads this field, when it is one of the children in hand
 *  and is a row the reader can be sent to. A field that is only its parent's
 *  contents is spliced away and never drawn, so pointing at it would point at
 *  nothing. */
function consumerOf(node: TemplateNode, kids: readonly TemplateNode[], base: number): { readonly name: string; readonly path: readonly number[] } | null {
  if (node.consumed_by === null) return null;
  const owner = kids[node.consumed_by - base];
  if (owner === undefined || owner.contents) return null;
  return { name: owner.name, path: owner.path };
}

/** Whether a structure arrives open. Every one does except an element of a
 *  list longer than `LIST_OPEN_MAX`, where `total` is how long the list is:
 *  its element count, not the page of it that is drawn. A member of a JSON
 *  object keyed by number counts as an element: a dump's `blocks."12"` is
 *  block 12 of hundreds, though JSON calls it a named member. */
function arrivesOpen(node: TemplateNode, total: number): boolean {
  return !(total > LIST_OPEN_MAX && (isElementName(node.name) || isNumberKey(node.name)));
}

/** Whether a name is a JSON key that is a number written in decimal. */
function isNumberKey(name: string): boolean {
  return /^\d+$/.test(name);
}

/** Whether a field's bytes arrive as a dump under its row: only a field the
 *  row cannot show, which is an opaque one past the preview's length. A
 *  number, a string or a magic reads from its value; a run of bytes does
 *  not, and the value column keeps sixteen of it. */
function arrivesDumped(node: TemplateNode): boolean {
  // A dump of nothing but `??` says what the row says.
  if (node.unread !== undefined && node.unread.bits >= node.unread.of) return false;
  return (node.kind === "bytes" || node.kind === "unread") && node.space === 0 && isWholeBytes(node.offset_bits, node.size_bits) && node.size_bits > DUMP_MIN_BYTES * 8;
}

function isWholeBytes(offsetBits: number, sizeBits: number): boolean {
  return offsetBits % 8 === 0 && sizeBits % 8 === 0;
}

function child(w: Walk, declared: TemplateNode, depth: number, total: number, reads: { readonly name: string; readonly path: readonly number[] } | null = null, how: Density = "headings", was: string | null = null): void {
  // A field that reads its contents somewhere else is drawn as what it reads,
  // wearing the pointing field's type. `was` is that type coming back in on a
  // second walk of an item already hopped: see `refold`.
  const h = hop(w, declared);
  const node = h.node;
  const via = h.via ?? was;
  const key = pathKey(node.path);
  // A structure that places another field is not a division of the file, so it
  // stays a row: an array of cell pointers belongs beside the fields it was
  // written among, not as a heading over the page's contents. Nor is one in a
  // run the shapes call rows: see `headingdensity`.
  if (node.composite && node.child_count > 0 && depth === 1 && reads === null && how === "headings") {
    // A short table opens itself, since the table is what it is for.
    const open =
      w.isOpen(key, arrivesOpen(node, total)) ||
      (node.child_count <= RECORD_OPEN_MAX && w.opts.isRecord?.(node) === true) ||
      w.opts.formatCard?.(node) != null;
    // Null rather than an empty slice: "not read" and "read, and empty" are
    // different answers, and the strip's extent turns on which it is.
    heading(w, node.path, node, 1, 0, node.child_count, open ? w.kids(node.path, node.child_count) : null, node.name, open, via);
    return;
  }
  // A colour arrives shut as well: its row says `#dccd80`, and the three
  // samples under it are what anyone opening it wants to check, not read.
  // So does a field the template says arrives shut: a MIFARE Classic
  // trailer's access bits read as four conditions, and the six nibbles they
  // come from are one press away rather than six rows ahead of them.
  const shut = node.colour !== undefined || saidInFull(w, node) || node.arrives_shut === true;
  const open = node.composite && node.child_count > 0 && w.isOpen(key, arrivesOpen(node, total) && !shut);
  // The children are read before the row is pushed, so the row can say how
  // many of them it is about to draw rather than how many the structure has.
  // Only for a row that is open: reading a closed row's children to correct a
  // number would read the file for a number.
  const inner = open ? w.kids(node.path, node.child_count) : null;
  w.push({
    kind: "row",
    key: `r:${key}`,
    section: w.section,
    depth,
    offsetBits: node.offset_bits,
    sizeBits: node.size_bits,
    path: node.path,
    node,
    open,
    shownChildren: shownChildren(w, node, inner),
    reads,
    via,
  });
  const dump = !node.composite && arrivesDumped(node);
  w.strip(`r:${key}`, node.path, node.name, { start: node.offset_bits, end: endBits(node) }, depth, { arrivesShowing: dump, dump });
  if (!open) return;
  if (inner === null) {
    w.waiting(node.path, depth + 1, node);
    return;
  }
  drawn(w, node.path, node, inner, depth + 1);
}

/** How many of a structure's children the listing draws, when that is fewer
 *  than it has. Null unless every child is in hand: a list drawn a page at a
 *  time has only a page of them, and counting a page would be a smaller lie
 *  than the one it replaced. */
function shownChildren(w: Walk, node: TemplateNode, inner: Slice | null): number | null {
  if (w.opts.hideMachinery !== true || !node.composite || node.child_count === 0) return null;
  // The children the walk read, or, for a closed row, a look at them that the
  // list does not wait on. A row that says "5 fields" and opens to show two is
  // the row disagreeing with itself, which is the whole reason this number is
  // worked out here rather than taken from `child_count`.
  const slice = inner ?? peek(w, node);
  if (slice === null || slice.from !== 0 || slice.nodes.length !== node.child_count) return null;
  const shown = slice.nodes.filter((k) => !isHidden(w, k)).length;
  return shown === node.child_count ? null : shown;
}

/** Whether opening a row would show nothing its value does not. Children
 *  that have not arrived are not waited for: the row opens as any other does. */
function saidInFull(w: Walk, node: TemplateNode): boolean {
  if (w.opts.saysItself === undefined || !node.composite) return false;
  const inner = peek(w, node);
  return inner !== null && w.opts.saysItself(node, inner.nodes);
}

/** A structure's children, when they are there already. Unlike `Walk.kids`
 *  this never marks the list as waiting and never records a pending item: a
 *  count is not worth a second walk, so a structure whose bytes have not
 *  arrived keeps the count the core gave.
 *
 *  Only a structure short enough to be drawn in one window is asked at all. A
 *  quarter of a million elements are never all in hand, and reading them to
 *  correct a number would be reading the file for a number. */
function peek(w: Walk, node: TemplateNode): Slice | null {
  if (node.child_count > w.page) return null;
  const reply = w.src.children(node.path, 0, node.child_count);
  return reply.status === "ok" ? { from: 0, nodes: reply.node } : null;
}

/** One end of a list that is only partly drawn. */
function edge(
  w: Walk,
  side: "earlier" | "later",
  path: readonly number[],
  depth: number,
  remaining: number,
  from: number,
  to: number,
  over: { readonly start: number; readonly end: number },
): void {
  w.push({
    kind: "more",
    side,
    key: `more:${side}:${pathKey(path)}`,
    section: w.section,
    depth,
    offsetBits: over.start,
    sizeBits: Math.max(0, over.end - over.start),
    path,
    from,
    to,
    remaining,
  });
}
