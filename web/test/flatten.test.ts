// The flattener on trees shaped like the files it has to survive: a SQLite
// database, which is where the mockup's rules came from, and a GGUF, which is
// where they have to stay cheap.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { TemplateNode, TemplateReply, Unpacking } from "../src/doc.ts";
import { emptyState, flatten, isComputed, pathKey, refold, rowPath, sectionBreaks } from "../src/flatten.ts";
import type { FlatOptions, Item, ListingState, TreeSource } from "../src/flatten.ts";
import { percentText } from "../src/format.ts";
import { pendingText } from "../src/pendingtext.ts";
import { REPORT } from "../src/strings.ts";

type Spec = {
  name: string;
  bytes: number;
  /** Where it starts, when that is not straight after the field before it. */
  at?: number;
  kids?: Spec[];
  /** How many children it claims to have, when the fixture writes fewer. */
  count?: number;
  consumed_by?: number;
  machinery?: boolean;
  /** True when the field is only its parent's contents, as `StructDef::contents`
   *  says of a ZIP entry's `body`. */
  contents?: boolean;
  /** True when the node's own bytes include punctuation its children do not
   *  account for, as a JSON object's braces are. */
  framed?: boolean;
  /** The type name, where the rules turn on it: `computed` for a value the
   *  template works out rather than reads. */
  type?: string;
  /** What kind of leaf, where the rules turn on it: `bytes` for an opaque run. */
  kind?: TemplateNode["kind"];
  /** The template's word that this structure is one row, not a part of the file. */
  inline?: boolean;
  /** The core's word that the children are a list's elements. */
  list?: boolean;
  /** The template's word that the listing shows this field shut at first. */
  arrives_shut?: boolean;
};

type Fixture = { node: TemplateNode; kids: Fixture[] };

function build(spec: Spec, path: number[], start: number): Fixture {
  const at = spec.at ?? start;
  const kids: Fixture[] = [];
  let cursor = at;
  for (const [i, k] of (spec.kids ?? []).entries()) {
    const built = build(k, [...path, i], cursor);
    cursor = (built.node.offset_bits + built.node.size_bits) / 8;
    kids.push(built);
  }
  const composite = spec.kids !== undefined;
  const node: TemplateNode = {
    path,
    name: spec.name,
    type: spec.type ?? (composite ? "struct" : "u8"),
    offset_bits: at * 8,
    size_bits: spec.bytes * 8,
    value: "",
    edit_text: "",
    kind: composite ? "composite" : (spec.kind ?? "uint"),
    problems_within: [0, 0],
    child_count: spec.count ?? kids.length,
    composite,
    list: spec.list ?? false,
    inline: spec.inline ?? false,
    editable: false,
    space: 0,
    refused: null,
    decoded: false,
    space_root: false,
    joined: false,
    lsb_first: false,
    absent: false,
    value_bytes: spec.bytes,
    value_offset_bits: at * 8,
    read_at: null,
    read_as: null,
    consumed_by: spec.consumed_by ?? null,
    locates: false,
    machinery: spec.machinery ?? null,
    ...(spec.arrives_shut === undefined ? {} : { arrives_shut: spec.arrives_shut }),
    contents: spec.contents ?? false,
    framed: spec.framed ?? false,
    line: null,
    line_declared: false,
  };
  return { node, kids };
}

/** A source over a fixture. `absent` names paths whose children are not read
 *  yet, so the pending path can be exercised without a document. */
function source(root: Fixture, absent: ReadonlySet<string> = new Set()): TreeSource {
  const find = (path: readonly number[]): Fixture | null => {
    let at: Fixture | undefined = root;
    for (const i of path) at = at?.kids[i];
    return at ?? null;
  };
  return {
    node(path): TemplateReply<TemplateNode> {
      const f = find(path);
      return f === null ? { status: "error", message: "no such path" } : { status: "ok", node: f.node };
    },
    children(path, from, to): TemplateReply<TemplateNode[]> {
      if (absent.has(pathKey(path))) return { status: "pending", reachedBytes: 64 };
      const f = find(path);
      if (f === null) return { status: "error", message: "no such path" };
      // A fixture may claim more children than it writes: a list of a quarter
      // of a million is described, not built.
      return { status: "ok", node: f.kids.slice(from, to).map((k) => k.node) };
    },
  };
}

function run(spec: Spec, state: ListingState = emptyState, absent?: ReadonlySet<string>, opts?: FlatOptions) {
  const root = build(spec, [], 0);
  return flatten(source(root, absent), state, opts);
}

function shape(items: readonly Item[]): string[] {
  return items.map((i) => {
    const name = i.kind === "heading" ? (i.node?.name ?? "(run)") : i.kind === "row" ? i.node.name : "";
    const at = (i.offsetBits / 8).toString(16);
    return `${i.section} ${i.kind}${name === "" ? "" : ` ${name}`} @${at}+${i.sizeBits / 8}`;
  });
}

// A SQLite database as the template declares it: a flat structure whose first
// fields are the header and whose last are the pages. Trimmed to the fields
// the rules turn on; the offsets are the real ones.
const PAGE_HEADER: Spec[] = [
  { name: "page_type", bytes: 1, machinery: true },
  { name: "first_freeblock", bytes: 2, machinery: true },
  { name: "cell_count", bytes: 2, consumed_by: 5 },
  { name: "cell_content_start", bytes: 2, machinery: true },
  { name: "fragmented_free_bytes", bytes: 1, machinery: true },
  { name: "cell_pointers", bytes: 6, consumed_by: 6, kids: [{ name: "[0]", bytes: 2 }, { name: "[1]", bytes: 2 }, { name: "[2]", bytes: 2 }] },
];

const page = (at: number, cellsAt: number): Spec => ({
  name: "TableLeaf",
  bytes: 4096,
  at,
  kids: [
    ...PAGE_HEADER,
    {
      name: "cells",
      bytes: 336,
      at: cellsAt,
      kids: [
        { name: "[0]", bytes: 22 },
        { name: "[1]", bytes: 294 },
        { name: "[2]", bytes: 20 },
      ],
    },
  ],
});

const SQLITE: Spec = {
  name: "file",
  bytes: 12288,
  kids: [
    { name: "magic", bytes: 16 },
    { name: "page_size", bytes: 2, consumed_by: 4 },
    { name: "page_count", bytes: 4 },
    { name: "reserved", bytes: 78 },
    { name: "page1", bytes: 3996, at: 100, kids: [...PAGE_HEADER, { name: "cells", bytes: 200, at: 3896, kids: [{ name: "[0]", bytes: 200 }] }] },
    { name: "pages", bytes: 8192, at: 4096, kids: [page(4096, 7856), page(8192, 12000)] },
  ],
};

test("the file divides into its top-level parts", () => {
  const { items } = run(SQLITE);
  const headings = items.filter((i) => i.kind === "heading" && i.level === 0);
  assert.deepEqual(
    headings.map((h) => (h.kind === "heading" ? (h.node?.name ?? "(run)") : "")),
    ["(run)", "page1", "TableLeaf", "TableLeaf"],
  );
  // The header has no field of its own to name it and still runs 0 to 100.
  const header = headings[0];
  assert.equal(header?.kind === "heading" && header.node, null);
  assert.equal(header?.offsetBits, 0);
  assert.equal(header?.sizeBits, 100 * 8);
});

test("a header field that sizes something elsewhere stays a row", () => {
  const { items } = run(SQLITE);
  const names = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.ok(names.includes("page_size"), `page_size folded away: ${names.join(", ")}`);
  assert.ok(names.includes("magic"));
});

test("a page header is rows, each saying what reads it", () => {
  const { items } = run(SQLITE);
  const rows = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? [i.node.name, i.reads?.name ?? null] : []));
  // Every field of the page header, in place and in order, and the two of
  // them that something reads say what: a chain, not one lump.
  assert.deepEqual(rows.slice(4, 10), [
    ["page_type", null],
    ["first_freeblock", null],
    ["cell_count", "cell_pointers"],
    ["cell_content_start", null],
    ["fragmented_free_bytes", null],
    ["cell_pointers", "cells"],
  ]);
  // `page_size` sizes pages that are nowhere near it, and says so from the
  // header: a link works at any distance, where hiding it behind the field it
  // places only worked when the two were side by side.
  assert.deepEqual(rows[1], ["page_size", "page1"]);
});

test("the template's word beats what the shapes say, either way", () => {
  const both: Spec = {
    name: "file",
    bytes: 40,
    kids: [
      { name: "page", bytes: 40, kids: [
        // Reads as machinery and is the point: a field the reader came for.
        { name: "width", bytes: 2, consumed_by: 3, machinery: false },
        // Reads as nothing in particular and is plumbing all the same.
        { name: "reserved", bytes: 2, machinery: true },
        { name: "height", bytes: 2, consumed_by: 3 },
        { name: "rows", bytes: 34, kids: [{ name: "r", bytes: 34 }] },
      ] },
    ],
  };
  // `rows` arrives open like everything else; shut, so its one field does
  // not join the page's.
  const items = run(both, { ...emptyState, closed: new Set(["0.3"]) }).items;
  const rows = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? [i.node.name, i.reads?.name ?? null] : []));
  assert.deepEqual(rows, [
    ["width", "rows"],
    ["reserved", null],
    ["height", "rows"],
  ]);
});

test("a field that is only its parent's contents spends no level on itself", () => {
  // A ZIP entry: a signature that picks the record type, and a `body` holding
  // the record. Reading "body" as a heading of its own says nothing.
  const zip: Spec = {
    name: "file",
    bytes: 40,
    kids: [
      { name: "entry", bytes: 40, kids: [
        { name: "signature", bytes: 4, consumed_by: 1 },
        { name: "body", bytes: 36, contents: true, kids: [
          { name: "name_len", bytes: 2, consumed_by: 1 },
          { name: "name", bytes: 34 },
        ] },
      ] },
    ],
  };
  const items = run(zip).items;
  assert.deepEqual(
    items.map((i) => `${i.kind}:${i.kind === "heading" ? (i.node?.name ?? "(run)") : i.kind === "row" ? i.node.name : ""}`),
    // The signature places the body and the length prefix measures the name,
    // and each is alone where it stands. One field is not worth a fold, so
    // both stay where they are and take the dimming instead. What the test is
    // for is the depth: `body` spends no level on itself, so its length sits
    // beside the signature rather than a step in from it.
    ["heading:entry", "row:signature", "row:name_len", "row:name"],
  );
});

test("two lengths for two fields are two rows", () => {
  // A ZIP entry: one length for the name, another for the extra field. They
  // stay where they are, each next to what it measures.
  const two: Spec = {
    name: "file",
    bytes: 30,
    kids: [
      { name: "entry", bytes: 30, kids: [
        { name: "name_len", bytes: 2, consumed_by: 2 },
        { name: "extra_len", bytes: 2, consumed_by: 3 },
        { name: "name", bytes: 13 },
        { name: "extra", bytes: 13 },
      ] },
    ],
  };
  const rows = run(two).items.filter((i) => i.kind === "row");
  assert.deepEqual(rows.map((i) => (i.kind === "row" ? [i.node.name, i.reads?.name ?? null] : [])), [
    ["name_len", "name"],
    ["extra_len", "extra"],
    ["name", null],
    ["extra", null],
  ]);
});

test("asking for a part's bytes opens on its machinery, not on all of it", () => {
  const page = run(SQLITE).items.find((i) => i.kind === "heading" && i.level === 0 && i.offsetBits === 4096 * 8);
  assert.ok(page?.kind === "heading");
  const strip = run(SQLITE, { ...emptyState, bytes: new Set([page.key]) }).items.find((i) => i.kind === "bytes" && i.owner === page.key);
  assert.ok(strip?.kind === "bytes");
  // The strip runs from the page's start to where its cells begin, which is
  // less than the page. This fixture declares the cells at the back of the
  // page, so that is 3,760 bytes of it; the real file declares them right
  // after the header and covering the free space, where the same rule gives
  // the fourteen bytes the mockup opens on.
  assert.equal(strip.offsetBits, page.offsetBits);
  assert.ok(strip.sizeBits < page.sizeBits);
  assert.equal(strip.sizeBits / 8, 7856 - 4096);
  assert.equal(strip.owner, page.key);
});

test("a part whose machinery is followed by plain fields opens on the whole part", () => {
  // An ISO 9660 volume descriptor: one byte of type, then the magic string
  // and the rest of the fields. Nothing here is bulk, so there is nothing to
  // leave out, and a strip of the type byte alone would be a strip of nothing.
  const descriptor: Spec = {
    name: "file",
    bytes: 2048,
    kids: [
      {
        name: "primary",
        bytes: 2048,
        kids: [
          { name: "type", bytes: 1, machinery: true },
          { name: "identifier", bytes: 5 },
          { name: "version", bytes: 1 },
          { name: "volume_space_size", bytes: 8, kids: [{ name: "le", bytes: 4 }, { name: "be", bytes: 4 }] },
          { name: "unused", bytes: 2033 },
        ],
      },
    ],
  };
  const part = run(descriptor).items.find((i) => i.kind === "heading" && i.node?.name === "primary");
  assert.ok(part?.kind === "heading");
  const strip = run(descriptor, { ...emptyState, bytes: new Set([part.key]) }).items.find((i) => i.kind === "bytes");
  assert.ok(strip?.kind === "bytes");
  assert.equal(strip.offsetBits, part.offsetBits);
  assert.equal(strip.sizeBits, part.sizeBits);
});

test("a row's bytes are its own", () => {
  const rows = run(SQLITE).items;
  const row = rows.find((i) => i.kind === "row" && i.node.name === "page_size");
  assert.ok(row?.kind === "row");
  const openRow = run(SQLITE, { ...emptyState, bytes: new Set([row.key]) }).items.find((i) => i.kind === "bytes");
  assert.equal(openRow?.sizeBits, 16);
});

test("a strip sits directly under the item it belongs to", () => {
  const rows = run(SQLITE).items;
  const row = rows.find((i) => i.kind === "row" && i.node.name === "page_size");
  assert.ok(row !== undefined);
  const items = run(SQLITE, { ...emptyState, bytes: new Set([row.key]) }).items;
  const at = items.findIndex((i) => i.key === row.key);
  assert.equal(items[at + 1]?.kind, "bytes");
  // And no field opens a strip of chips nobody asked for. A gap's dump is
  // the one thing that arrives showing, and that is a dump, not a strip.
  assert.equal(run(SQLITE).items.some((i) => i.kind === "bytes" && !i.dump), false);
});

test("bytes no field covers are an item of their own", () => {
  const { items } = run(SQLITE);
  const gaps = items.filter((i) => i.kind === "gap");
  assert.equal(gaps.length, 3);
  const inPage2 = gaps[1];
  // Page 2 runs 0x1000 to 0x1fff: fourteen bytes of header, then free space
  // until the cells at 0x1eb0.
  assert.equal(inPage2?.offsetBits, (4096 + 14) * 8);
  assert.equal(inPage2?.sizeBits, (7856 - 4110) * 8);
});

test("free space at a structure's own edges is accounted for", () => {
  // What a b-tree page does: pointers at the front, cells at the back, and
  // the free space they grow into between them belongs to neither.
  const spaced: Spec = {
    name: "file",
    bytes: 100,
    kids: [
      { name: "page", bytes: 100, kids: [{ name: "cell", bytes: 10, at: 40 }] },
    ],
  };
  const gaps = run(spaced, { ...emptyState, open: new Set(["0"]) }).items.filter((i) => i.kind === "gap");
  assert.deepEqual(
    gaps.map((g) => [g.offsetBits / 8, g.sizeBits / 8]),
    [
      [0, 40],
      [50, 50],
    ],
  );
});

test("a framed structure's own punctuation is not a gap", () => {
  // What a JSON object does: its members tile everything between the braces,
  // and the braces themselves are the object's, not bytes nothing covers.
  const object: Spec = {
    name: "file",
    bytes: 100,
    framed: true,
    kids: [
      { name: "a", bytes: 49, at: 1 },
      { name: "b", bytes: 49 },
    ],
  };
  const gaps = run(object, { ...emptyState, open: new Set(["0"]) }).items.filter((i) => i.kind === "gap");
  assert.deepEqual(gaps, []);
});

test("the rows of a page are a part of it, not another indent", () => {
  const { items } = run(SQLITE);
  const subs = items.filter((i) => i.kind === "heading" && i.level === 1);
  assert.equal(subs.length, 3);
  assert.deepEqual(subs.map((s) => s.depth), [1, 1, 1]);
});

test("a part arrives open, and shutting it takes its rows away", () => {
  const open = run(SQLITE);
  const closed = run(SQLITE, { ...emptyState, closed: new Set(["4.6"]) });
  assert.ok(open.items.length > closed.items.length);
  const names = open.items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.ok(names.includes("[0]"));
  // Its one cell is gone; other lists' `[0]`s are their own.
  assert.equal(open.items.some((i) => i.kind === "row" && pathKey(i.path) === "4.6.0"), true);
  assert.equal(closed.items.some((i) => i.kind === "row" && pathKey(i.path) === "4.6.0"), false);
  // Shut beats opened: the reader's last word on a fold is the one that counts.
  const both = run(SQLITE, { ...emptyState, open: new Set(["4.6"]), closed: new Set(["4.6"]) });
  assert.equal(both.items.length, closed.items.length);
});

test("the elements of a long list arrive closed, and one of a short one open", () => {
  const element = (n: number): Spec => ({ name: `[${n}]`, bytes: 4, kids: [{ name: "a", bytes: 2 }, { name: "b", bytes: 2 }] });
  const many = (count: number): Spec => ({
    name: "file",
    bytes: 4 * count,
    kids: [{ name: "list", bytes: 4 * count, kids: Array.from({ length: count }, (_, n) => element(n)) }],
  });
  const short = run(many(4)).items;
  assert.equal(short.filter((i) => i.kind === "row" && i.node.name === "a").length, 4);
  const long = run(many(65)).items;
  assert.equal(long.filter((i) => i.kind === "row" && i.node.name === "a").length, 0);
  // Each element is still there to be seen. As a row rather than a heading:
  // four bytes is a value with parts, not a part of the file. See
  // `headingdensity`.
  assert.equal(long.filter((i) => i.kind === "row" && /^\[\d+\]$/.test(i.node.name)).length, 65);
  assert.equal(long.filter((i) => i.kind === "row" && /^\[\d+\]$/.test(i.node.name) && i.open).length, 0);
  // Asked for, one of them opens.
  const one = run(many(65), { ...emptyState, open: new Set(["0.7"]) }).items;
  assert.equal(one.filter((i) => i.kind === "row" && i.node.name === "a").length, 1);
});

test("the blocks of a dump, keyed by number, arrive closed like the elements of a list", () => {
  const block = (n: number): Spec => ({ name: String(n), bytes: 4, kids: [{ name: "a", bytes: 2 }, { name: "b", bytes: 2 }] });
  const blocks = (count: number): Spec => ({
    name: "file",
    bytes: 4 * count,
    kids: [{ name: "blocks", bytes: 4 * count, kids: Array.from({ length: count }, (_, n) => block(n)) }],
  });
  assert.equal(run(blocks(4)).items.filter((i) => i.kind === "row" && i.node.name === "a").length, 4);
  const long = run(blocks(65)).items;
  assert.equal(long.filter((i) => i.kind === "row" && i.node.name === "a").length, 0);
  assert.equal(long.filter((i) => i.kind === "row" && /^\d+$/.test(i.node.name)).length, 65);
});

test("a field the template says arrives shut does, and machinery it does not name arrives as before", () => {
  const FILE: Spec = {
    name: "file",
    bytes: 8,
    kids: [
      {
        name: "access_bits",
        bytes: 4,
        kids: [
          { name: "data_0", bytes: 1 },
          { name: "nibbles", bytes: 3, machinery: true, arrives_shut: true, kids: [{ name: "c1", bytes: 1 }, { name: "c2", bytes: 2 }] },
        ],
      },
      // A deflate stream's trace: the blocks are machinery for the contents.
      { name: "stream", bytes: 4, kids: [{ name: "blocks", bytes: 4, machinery: true, kids: [{ name: "b0", bytes: 2 }, { name: "b1", bytes: 2 }] }] },
    ],
  };
  const rows = (items: readonly Item[]) => items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  const shown = rows(run(FILE).items);
  assert.ok(shown.includes("nibbles") && !shown.includes("c1"), shown.join(" "));
  assert.ok(shown.includes("blocks") && shown.includes("b0"), shown.join(" "));
  // Opened by the reader, the nibbles show.
  assert.ok(rows(run(FILE, { ...emptyState, open: new Set(["0.1"]) }).items).includes("c1"));
});

test("a path into a JSON string read as one value reveals the string's row", () => {
  // `"ATQA": "0400"` is one row with no children; the hex view's cursor lands
  // on the decoded run under it and the value in that.
  const FILE: Spec = { name: "file", bytes: 8, kids: [{ name: "Card", bytes: 8, kids: [{ name: "UID", bytes: 4 }, { name: "ATQA", bytes: 4 }] }] };
  const root = build(FILE, [], 0);
  // The fixture has nothing under ATQA, as the core's folded row has none.
  assert.deepEqual(rowPath(source(root), [0, 1, 0, 0]), [0, 1]);
  assert.deepEqual(rowPath(source(root), [0, 1]), [0, 1]);
  assert.deepEqual(rowPath(source(root), [0]), [0]);
});

test("past the budget a structure arrives closed, and one the reader opens still opens", () => {
  // A tree of short lists nested deep, as an HDF5 chunk index is: no list is
  // long enough to arrive closed, and opened whole it is every node there is.
  const node = (depth: number, name: string): Spec =>
    depth === 0 ? { name, bytes: 2 } : { name, bytes: 2 ** depth * 2, kids: [node(depth - 1, "left"), node(depth - 1, "right")] };
  const tree: Spec = { name: "file", bytes: 2 ** 8 * 2, kids: [node(8, "root")] };
  const all = run(tree).items;
  const some = run(tree, emptyState, undefined, { openBudget: 40 }).items;
  assert.ok(all.length > 500);
  assert.ok(some.length < 80, `${some.length} items`);
  // The last thing opened is still inside the budget, and what comes after it
  // is closed rather than missing: every level has its row.
  const shut = some.filter((i) => i.kind === "row" && i.node.composite && !i.open);
  assert.ok(shut.length > 0);
  // Opened by the reader, one of them opens past the budget.
  const key = pathKey(shut[shut.length - 1]!.path);
  const opened = run(tree, { ...emptyState, open: new Set([key]) }, undefined, { openBudget: 40 }).items;
  assert.equal(opened.find((i) => i.kind === "row" && pathKey(i.path) === key && i.open) !== undefined, true);
});

test("a gap longer than a row can show arrives with its dump, a shorter one does not", () => {
  const holes: Spec = {
    name: "file",
    bytes: 100,
    kids: [
      { name: "a", bytes: 4 },
      { name: "b", bytes: 4, at: 20 },
      { name: "c", bytes: 4, at: 60 },
    ],
  };
  const items = run(holes).items;
  const dumps = items.filter((i) => i.kind === "bytes");
  // 4..20 is sixteen bytes and fits on its row; 24..60 and 64..100 do not.
  assert.deepEqual(dumps.map((d) => [d.offsetBits / 8, d.sizeBits / 8, d.kind === "bytes" && d.dump]), [[24, 36, true], [64, 36, true]]);
  // Each sits under its own gap.
  for (const d of dumps) {
    const at = items.indexOf(d);
    assert.equal(items[at - 1]?.kind, "gap");
    assert.equal(items[at - 1]?.offsetBits, d.offsetBits);
  }
  // Shut, it stays shut; and the short gap's bytes can still be asked for.
  const shut = run(holes, { ...emptyState, closed: new Set(["gap:@192"]) }).items;
  assert.equal(shut.filter((i) => i.kind === "bytes").length, 1);
  const asked = run(holes, { ...emptyState, bytes: new Set(["gap:@32"]) }).items;
  assert.equal(asked.filter((i) => i.kind === "bytes").length, 3);
});

test("an opaque field longer than its preview arrives as a dump, a number does not", () => {
  const blobs: Spec = {
    name: "file",
    bytes: 200,
    kids: [
      { name: "count", bytes: 4 },
      { name: "short", bytes: 16, kind: "bytes" },
      { name: "payload", bytes: 180, kind: "bytes" },
    ],
  };
  const items = run(blobs).items;
  const dumps = items.filter((i) => i.kind === "bytes");
  assert.deepEqual(dumps.map((d) => [d.name, d.sizeBits / 8, d.kind === "bytes" && d.dump]), [["payload", 180, true]]);
  const at = items.indexOf(dumps[0] as Item);
  const under = items[at - 1];
  assert.equal(under?.kind === "row" ? under.node.name : null, "payload");
  // Shut by the reader, it stays shut.
  assert.equal(run(blobs, { ...emptyState, closed: new Set(["r:2"]) }).items.some((i) => i.kind === "bytes"), false);
});

test("children are listed where their bytes are, not where they are declared", () => {
  const scattered: Spec = {
    name: "file",
    bytes: 300,
    kids: [
      { name: "directory", bytes: 100, at: 200 },
      { name: "body", bytes: 200, at: 0 },
    ],
  };
  assert.deepEqual(shape(run(scattered).items).filter((s) => s.includes("row")), ["0 row body @0+200", "0 row directory @c8+100"]);
});

// GGUF: a handful of header fields and then lists long enough that walking
// them all is the whole problem.
const GGUF: Spec = {
  name: "file",
  bytes: 4_000_000,
  kids: [
    { name: "magic", bytes: 4 },
    { name: "version", bytes: 4 },
    { name: "tensor_count", bytes: 8, consumed_by: 4 },
    { name: "metadata_kv_count", bytes: 8, consumed_by: 5 },
    { name: "tensors", bytes: 40_000, at: 24, count: 389, kids: Array.from({ length: 389 }, (_, i) => ({ name: `t${i}`, bytes: 100, kids: [{ name: "n", bytes: 100 }] })) },
    { name: "metadata", bytes: 60_000, at: 40_024, count: 250_000, kids: Array.from({ length: 400 }, (_, i) => ({ name: `k${i}`, bytes: 150 })) },
  ],
};

test("a long list stops at a page and says how much is left", () => {
  const { items } = run(GGUF);
  const more = items.filter((i) => i.kind === "more");
  assert.deepEqual(
    more.map((m) => (m.kind === "more" ? [m.side, m.from, m.to, m.remaining] : [])),
    [
      ["later", 0, 200, 189],
      ["later", 0, 200, 249_800],
    ],
  );
  // 389 tensors and a quarter of a million metadata entries, and the list
  // stays in the hundreds.
  assert.ok(items.length < 900, `${items.length} items`);
});

test("a window partway into a list draws that stretch and both its ends", () => {
  const state: ListingState = { ...emptyState, shown: new Map([["4", { from: 200, to: 389 }]]) };
  const { items } = run(GGUF, state);
  const rows = items.filter((i) => i.kind === "heading" && i.level === 1);
  assert.equal(rows.length, 189);
  assert.equal(rows[0]?.kind === "heading" ? rows[0].node?.name : "", "t200");
  const more = items.filter((i) => i.kind === "more" && pathKey(i.path) === "4");
  assert.deepEqual(
    more.map((m) => (m.kind === "more" ? [m.side, m.remaining] : [])),
    [["earlier", 200]],
  );
});

test("the elements a window leaves out are not a gap in the file", () => {
  const state: ListingState = { ...emptyState, shown: new Map([["4", { from: 100, to: 200 }]]) };
  const { items } = run(GGUF, state);
  // The two ends stand for 100 tensors before and 189 after, and their bytes
  // are the ones those tensors cover. Nothing in the list is unaccounted for.
  const ends = items.filter((i) => i.kind === "more" && pathKey(i.path) === "4");
  assert.deepEqual(
    ends.map((m) => (m.kind === "more" ? [m.side, m.offsetBits / 8, m.sizeBits / 8] : [])),
    [
      ["earlier", 24, 100 * 100],
      ["later", 24 + 200 * 100, 40_000 - 200 * 100],
    ],
  );
  assert.deepEqual(items.filter((i) => i.kind === "gap" && pathKey(i.path) === "4"), []);
});

test("a list too long to be parts of the file is one part", () => {
  const { items } = run(GGUF);
  const headings = items.filter((i) => i.kind === "heading" && i.level === 0);
  assert.deepEqual(
    headings.map((h) => (h.kind === "heading" ? (h.node?.name ?? "(run)") : "")),
    ["(run)", "tensors", "metadata"],
  );
});

test("a short list of small things is one part, not one part each", () => {
  // A GGUF's metadata: a handful of entries, all structures, and one per cent
  // of the file. Three SQLite pages are two thirds of theirs and do divide it.
  const meta: Spec = {
    name: "file",
    bytes: 100_000,
    kids: [
      { name: "magic", bytes: 4 },
      { name: "metadata", bytes: 1_000, kids: [{ name: "kv0", bytes: 300, kids: [{ name: "k", bytes: 300 }] }, { name: "kv1", bytes: 700, kids: [{ name: "k", bytes: 700 }] }] },
      { name: "weights", bytes: 98_996, kids: [{ name: "w", bytes: 98_996 }] },
    ],
  };
  const headings = run(meta).items.filter((i) => i.kind === "heading" && i.level === 0);
  assert.deepEqual(
    headings.map((h) => (h.kind === "heading" ? (h.node?.name ?? "(run)") : "")),
    ["(run)", "metadata", "weights"],
  );
});

test("a run of small structures is rows, not a heading each", () => {
  // A pickle frame: two hundred opcodes of a byte or two, with a couple of
  // longer strings among them. A band naming one byte says less than the row
  // it displaces, and the strings must not buy bands for the opcodes.
  const op = (n: number, bytes: number): Spec => ({
    name: `[${n}]`,
    bytes,
    kids: [{ name: "code", bytes: 1 }, { name: "operand", bytes: bytes - 1 }],
  });
  const ops = Array.from({ length: 40 }, (_, n) => op(n, n % 10 === 0 ? 24 : 2));
  const frame: Spec = { name: "file", bytes: 300, kids: [{ name: "frame", bytes: 300, kids: ops }] };
  const items = run(frame).items;
  assert.equal(items.filter((i) => i.kind === "heading" && i.level === 1).length, 0);
  assert.equal(items.filter((i) => i.kind === "row" && /^\[\d+\]$/.test(i.node.name)).length, 40);
});

test("a run of structures worth a heading still gets one each", () => {
  // Three pages of a database, which are what the file is made of.
  const page = (n: number): Spec => ({
    name: `[${n}]`,
    bytes: 4096,
    kids: [{ name: "type", bytes: 1 }, { name: "cells", bytes: 4095 }],
  });
  const db: Spec = {
    name: "file",
    bytes: 12_291,
    kids: [{ name: "header", bytes: 3 }, { name: "pages", bytes: 12_288, kids: [page(0), page(1), page(2)] }],
  };
  // Three parts of the file, which is what `elementsAreSections` promotes a
  // short list of big structures to.
  // Three parts of the file, which is what a short list of big structures is
  // promoted to: each page is a section of its own rather than a row.
  const items = run(db).items;
  assert.equal(items.filter((i) => i.kind === "heading" && /^\[\d+\]$/.test(i.node?.name ?? "")).length, 3);
});

test("a structure that points elsewhere is measured by what it points at", () => {
  // An ELF's program headers: a field of no bytes where it is declared, whose
  // segments are a hundred and twenty-eight bytes somewhere else. Counting
  // the nought would call the run small and take its headings away.
  const file: Spec = {
    name: "file",
    bytes: 1024,
    kids: [
      { name: "magic", bytes: 4 },
      { name: "program_headers", bytes: 0, at: 4, kids: [{ name: "segments", bytes: 128, at: 128, kids: [{ name: "[0]", bytes: 128, at: 128 }] }] },
      { name: "section_headers", bytes: 0, at: 4, kids: [{ name: "sections", bytes: 320, at: 256, kids: [{ name: "[0]", bytes: 320, at: 256 }] }] },
    ],
  };
  const headings = run(file).items.filter((i) => i.kind === "heading");
  assert.ok(headings.some((h) => h.kind === "heading" && h.node?.name === "program_headers"), JSON.stringify(shape(run(file).items)));
});

test("a template that says a structure is one row is believed", () => {
  // Big enough for a band by the shapes; the template says otherwise, and the
  // template knows what it declared.
  const entry = (n: number): Spec => ({
    name: `[${n}]`,
    bytes: 64,
    inline: true,
    kids: [{ name: "a", bytes: 32 }, { name: "b", bytes: 32 }],
  });
  const file: Spec = { name: "file", bytes: 192, kids: [{ name: "list", bytes: 192, kids: [entry(0), entry(1), entry(2)] }] };
  assert.equal(run(file).items.filter((i) => i.kind === "heading" && i.level === 1).length, 0);
});

test("a view may overrule what the shapes say, either way", () => {
  const op = (n: number): Spec => ({ name: `[${n}]`, bytes: 2, kids: [{ name: "code", bytes: 1 }, { name: "operand", bytes: 1 }] });
  const file: Spec = { name: "file", bytes: 20, kids: [{ name: "ops", bytes: 20, kids: Array.from({ length: 10 }, (_, n) => op(n)) }] };
  // The shapes say rows; a view that knows better asks for headings.
  const forced = run(file, emptyState, new Set(), { density: () => "headings" }).items;
  assert.equal(forced.filter((i) => i.kind === "heading" && /^\[\d+\]$/.test(i.node?.name ?? "")).length, 10);
  // Answering null leaves the shapes to it.
  const left = run(file, emptyState, new Set(), { density: () => null }).items;
  assert.equal(left.filter((i) => i.kind === "heading" && /^\[\d+\]$/.test(i.node?.name ?? "")).length, 0);
});

test("bytes that have not been read yet are marked, not guessed", () => {
  const { items, pending, reachedBytes } = run(GGUF, emptyState, new Set(["4"]));
  assert.equal(pending, true);
  assert.equal(reachedBytes, 64);
  assert.equal(items.filter((i) => i.kind === "pending").length, 1);
  // The parts that could be read are still there.
  assert.ok(items.some((i) => i.kind === "heading" && i.node?.name === "metadata"));
});

test("a run of plain fields is one part and each composite its own", () => {
  const leaf = (name: string): TemplateNode => build({ name, bytes: 1 }, [], 0).node;
  const comp = (name: string): TemplateNode => build({ name, bytes: 1, kids: [{ name: "x", bytes: 1 }] }, [], 0).node;
  assert.deepEqual(sectionBreaks([leaf("a"), leaf("b"), comp("c"), leaf("d"), comp("e")]), [0, 2, 3, 4]);
  assert.deepEqual(sectionBreaks([]), []);
  // Computed values weigh nothing: they open no part of their own, and go
  // with the leaf run after them or stay in the part before them.
  const none = (name: string): TemplateNode => build({ name, bytes: 0 }, [], 0).node;
  assert.deepEqual(sectionBreaks([leaf("a"), comp("c"), none("x"), none("y"), leaf("d")]), [0, 1, 2]);
  assert.deepEqual(sectionBreaks([leaf("a"), comp("c"), none("x"), comp("e")]), [0, 1, 3]);
  assert.deepEqual(sectionBreaks([none("x"), none("y")]), [0]);
});

// A ZIP entry's tail, where the template stops reading and starts working
// things out: two computed sizes that answer the ZIP64 question, and the data
// one of them measures.
const ZIP_TAIL: Spec = {
  name: "file",
  bytes: 140,
  kids: [
    { name: "name_length", bytes: 2, consumed_by: 2 },
    { name: "extra_length", bytes: 2, consumed_by: 3 },
    { name: "name", bytes: 10 },
    { name: "extra", bytes: 0 },
    { name: "data_size", bytes: 0, type: "computed", consumed_by: 6 },
    { name: "unpacked_size", bytes: 0, type: "computed" },
    { name: "data", bytes: 126 },
  ],
};

test("a value the template works out is never folded away", () => {
  const { items } = run(ZIP_TAIL);
  const names = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.ok(names.includes("data_size"), names.join(", "));
  assert.ok(names.includes("unpacked_size"), names.join(", "));
  // A computed value says what reads it like any other field.
  const links = items.filter((i) => i.kind === "row" && i.reads !== null).map((i) => (i.kind === "row" ? [i.node.name, i.reads?.name] : []));
  assert.deepEqual(links, [
    ["name_length", "name"],
    ["extra_length", "extra"],
    ["data_size", "data"],
  ]);
});

test("a real or a word the template works out is a computed row too", () => {
  const retyped = (k: Spec): Spec => (k.name === "data_size" ? { ...k, type: "computed real" } : k.name === "unpacked_size" ? { ...k, type: "computed text" } : k);
  const tail: Spec = { ...ZIP_TAIL, kids: (ZIP_TAIL.kids ?? []).map(retyped) };
  const { items } = run(tail);
  const names = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.ok(names.includes("data_size"), names.join(", "));
  assert.ok(names.includes("unpacked_size"), names.join(", "));
  const rows = items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node : null));
  assert.deepEqual(rows.filter((n) => n !== null && isComputed(n)).map((n) => n?.name), ["data_size", "unpacked_size"]);
});

test("a field that places another says what reads it", () => {
  const one: Spec = {
    name: "file",
    bytes: 20,
    kids: [
      { name: "count", bytes: 2, consumed_by: 1 },
      { name: "items", bytes: 18 },
    ],
  };
  const { items } = run(one);
  const count = items.find((i) => i.kind === "row" && i.node.name === "count");
  assert.equal(count?.kind === "row" ? count.reads?.name : null, "items");
  const rest = items.find((i) => i.kind === "row" && i.node.name === "items");
  assert.equal(rest?.kind === "row" ? rest.reads : null, null);
});

test("bytes past the last part of the file are not lost", () => {
  // An HDF5 file: the template describes ninety-six bytes and reaches the rest
  // through addresses. The listing has to say so rather than stopping.
  const h5: Spec = {
    name: "file",
    bytes: 471_863_054,
    kids: [
      { name: "signature", bytes: 8 },
      { name: "superblock", bytes: 88, kids: [{ name: "offset_size", bytes: 1 }] },
    ],
  };
  const { items } = run(h5);
  const gaps = items.filter((i) => i.kind === "gap");
  assert.deepEqual(
    gaps.map((g) => (g.kind === "gap" ? [g.offsetBits / 8, g.sizeBits / 8, g.unmapped] : [])),
    [
      // Free space the template left inside the superblock, and then the rest
      // of the file, which is a different claim and says so.
      [9, 87, false],
      [96, 471_862_958, true],
    ],
  );
});

test("a part that points somewhere else is measured where it points", () => {
  // A PDF's `xref_offset` is nine bytes into the file and its one child is the
  // cross-reference table four kilobytes away. The heading belongs at the
  // table; the bytes between the header and the table are unmapped, and they
  // are unmapped once, at the top level, not inside every pointer.
  const pointed: Spec = {
    name: "file",
    bytes: 0x2000,
    kids: [
      { name: "header", bytes: 9 },
      { name: "xref_offset", bytes: 0, kids: [{ name: "xref", bytes: 8, at: 0x1000 }] },
    ],
  };
  const { items } = run(pointed);
  const heading = items.find((i) => i.kind === "heading" && i.node?.name === "xref_offset");
  assert.equal(heading?.offsetBits, 0x1000 * 8);
  assert.equal(heading?.sizeBits, 8 * 8);
  // Nothing inside it: the pointer's own offset is not an edge to measure its
  // target against.
  assert.deepEqual(items.filter((i) => i.kind === "gap" && pathKey(i.path) === "1"), []);
  const gaps = items.filter((i) => i.kind === "gap");
  assert.deepEqual(
    gaps.map((g) => (g.kind === "gap" ? [g.offsetBits / 8, g.sizeBits / 8, g.unmapped] : [])),
    [
      [9, 0x1000 - 9, true],
      [0x1008, 0x2000 - 0x1008, true],
    ],
  );
  // And each one sits after the part whose bytes end where it starts.
  const order = items.filter((i) => i.kind === "heading" || i.kind === "gap").map((i) => i.kind);
  assert.deepEqual(order, ["heading", "gap", "heading", "gap"]);
});

// A pointer and what it points at, the way the core hands the pair over: the
// field costs no bytes where it stands, its type says it points, and its one
// child carries the field's own name and the real type. HDF5 is made of
// these, and the pair is drawn as one item. See `hop` in `flatten`.
const HOPS: Spec = {
  name: "file",
  bytes: 0x220,
  kids: [
    { name: "magic", bytes: 8 },
    {
      name: "object",
      bytes: 0,
      type: "at → ObjectHeader",
      kids: [
        {
          name: "object",
          bytes: 2,
          at: 0x100,
          type: "ObjectHeader",
          kids: [
            { name: "version", bytes: 1 },
            { name: "count", bytes: 1 },
            {
              name: "messages",
              bytes: 0,
              type: "at → Message[]",
              kids: [{ name: "messages", bytes: 0x20, at: 0x200, type: "Message[]", kids: [{ name: "[0]", bytes: 0x20 }] }],
            },
          ],
        },
      ],
    },
  ],
};

/** The items carrying a field of this name, in the order they are drawn. */
function named(items: readonly Item[], name: string): Item[] {
  return items.filter((i) => (i.kind === "row" || i.kind === "heading") && i.node?.name === name);
}

function viaOf(item: Item | undefined): string | null | undefined {
  return item !== undefined && (item.kind === "row" || item.kind === "heading") ? item.via : undefined;
}

test("a pointer and what it points at are one item, and it is at what it points at", () => {
  const items = run(HOPS).items;
  // Not two rows a level apart saying `object` twice.
  const object = named(items, "object");
  assert.equal(object.length, 1, JSON.stringify(shape(items)));
  assert.equal(object[0]?.offsetBits, 0x100 * 8);
  assert.equal(object[0]?.sizeBits, 2 * 8);
  // The path is the target's, since that is the node a click on the bytes
  // finds and the node the inspector has anything to say about.
  assert.deepEqual(object[0]?.path, [1, 0]);
  // And the pointing field's type is what says the bytes are elsewhere.
  assert.equal(viaOf(object[0]), "at → ObjectHeader");
});

test("a pointer inside what a pointer points at hops again", () => {
  const items = run(HOPS).items;
  const messages = named(items, "messages");
  assert.equal(messages.length, 1, JSON.stringify(shape(items)));
  assert.equal(messages[0]?.offsetBits, 0x200 * 8);
  assert.deepEqual(messages[0]?.path, [1, 0, 2, 0]);
  assert.equal(viaOf(messages[0]), "at → Message[]");
  // Two hops, and the deepest row is the element of the list at the far end
  // of the second one. Without the collapse it sits two levels lower.
  assert.equal(Math.max(...items.map((i) => i.depth)), 2);
});

test("a list that holds one element is not a pointer", () => {
  // The same shape from the outside: no bytes of its own and one child. What
  // tells them apart is the name, since a pointer hands its own name to the
  // one thing it points at and a list calls its elements `[0]`, `[1]`, … .
  const list: Spec = {
    name: "file",
    bytes: 0x100,
    kids: [
      { name: "head", bytes: 8 },
      { name: "entries", bytes: 0, type: "offsets → Entry", kids: [{ name: "[0]", bytes: 16, at: 0x40, type: "Entry", kids: [{ name: "a", bytes: 16 }] }] },
    ],
  };
  const items = run(list).items;
  assert.equal(named(items, "entries").length, 1, JSON.stringify(shape(items)));
  assert.equal(named(items, "[0]").length, 1, JSON.stringify(shape(items)));
  assert.equal(viaOf(named(items, "entries")[0]), null);
});

test("a pointer that leads nowhere keeps its own row", () => {
  // A null address, a ring, or an offset past the end: the core has a field
  // that points and nothing to hand back for it. There is one node there, so
  // there is one row, and it is the pointer where the pointer is.
  const dangling: Spec = {
    name: "file",
    bytes: 0x100,
    kids: [{ name: "magic", bytes: 8 }, { name: "object", bytes: 0, type: "at → ObjectHeader", count: 1, kids: [] }],
  };
  const items = run(dangling).items;
  const object = named(items, "object");
  assert.equal(object.length, 1, JSON.stringify(shape(items)));
  assert.equal(object[0]?.offsetBits, 8 * 8);
  assert.equal(object[0]?.sizeBits, 0);
  assert.equal(viaOf(object[0]), null);
});

test("a pointer whose bytes have not arrived is left alone until they do", () => {
  const waiting = run(HOPS, emptyState, new Set(["1"]));
  assert.ok(waiting.pending);
  const object = named(waiting.items, "object");
  assert.equal(object.length, 1);
  assert.equal(viaOf(object[0]), null);
  // And the walk after the bytes land is the collapsed one.
  assert.equal(viaOf(named(run(HOPS).items, "object")[0]), "at → ObjectHeader");
});

test("a hole between two parts of the file is a row of its own", () => {
  const split: Spec = {
    name: "file",
    bytes: 300,
    kids: [
      { name: "head", bytes: 100, kids: [{ name: "a", bytes: 100 }] },
      { name: "tail", bytes: 100, at: 200, kids: [{ name: "b", bytes: 100 }] },
    ],
  };
  const gaps = run(split).items.filter((i) => i.kind === "gap");
  assert.deepEqual(
    gaps.map((g) => (g.kind === "gap" ? [g.offsetBits / 8, g.sizeBits / 8] : [])),
    [[100, 100]],
  );
});

// Opening a fold is walking one item again, and has to give the same list as
// walking the whole file would. If these two ever part, the listing shows one
// thing after a click and another after the next scroll.

/** The state key a fold on this item turns on and off, as `listingreport`
 *  works it out. */
function foldKey(item: Item): string | null {
  if (item.kind === "heading") return item.node === null || item.level === 0 ? null : pathKey(item.path);
  if (item.kind === "row") return item.node.composite && item.node.child_count > 0 ? pathKey(item.path) : null;
  return null;
}

function ids(items: readonly Item[]): string[] {
  // `via` is in here because a walk of one item has to work out again what
  // the whole walk worked out: an item standing for a pointer and its target
  // holds the target, so a second walk of it has nothing left to hop and
  // would drop the mark without this.
  return items.map((i) => `${i.key} ${i.section}/${i.depth} @${i.offsetBits}+${i.sizeBits} ${viaOf(i) ?? ""}`);
}

/** Every fold in the list, opened one at a time and shut again, both ways
 *  round: the spliced list against the walked one. */
function foldsAgree(spec: Spec, start: ListingState = emptyState): number {
  const root = build(spec, [], 0);
  const src = source(root);
  let tried = 0;
  const base = flatten(src, start).items;
  for (const [at, item] of base.entries()) {
    const key = foldKey(item);
    if (key === null) continue;
    const want = !start.open.has(key);
    const open = new Set(start.open);
    if (want) open.add(key);
    else open.delete(key);
    const next: ListingState = { ...start, open };
    const cut = refold(src, next, {}, base, at);
    assert.ok(cut !== null, `no refold for ${item.key}`);
    const patched = [...base.slice(0, cut.from), ...cut.items, ...base.slice(cut.to)];
    assert.deepEqual(ids(patched), ids(flatten(src, next).items), `${want ? "opening" : "closing"} ${key}`);
    tried += 1;
  }
  return tried;
}

test("opening one fold gives the list a whole walk would", () => {
  assert.ok(foldsAgree(SQLITE) > 0);
  assert.ok(foldsAgree(GGUF) > 0);
  assert.ok(foldsAgree(ZIP_TAIL) >= 0);
  assert.ok(foldsAgree(HOPS) > 0);
});

test("closing one fold gives the list a whole walk would", () => {
  const open = new Set(["4.5", "5.0", "5.0.5", "5.1"]);
  assert.ok(foldsAgree(SQLITE, { ...emptyState, open }) > 0);
});

test("a fold walked again keeps the byte strips under it", () => {
  // The strip is part of what an item opens into, so it goes and comes back
  // with the rest of the run rather than being left standing on its own.
  const open = new Set(["4.5"]);
  const bytes = new Set(["r:4.5", "r:4.2"]);
  assert.ok(foldsAgree(SQLITE, { ...emptyState, open, bytes }) > 0);
});

/** Every item that can show its bytes, opened one at a time and shut again:
 *  the spliced list against the walked one. A strip belongs to the item whose
 *  key it is, so that item is the one walked again. */
function stripsAgree(spec: Spec, start: ListingState = emptyState): number {
  const root = build(spec, [], 0);
  const src = source(root);
  let tried = 0;
  const base = flatten(src, start).items;
  for (const [at, item] of base.entries()) {
    if (item.kind !== "row" && item.kind !== "heading") continue;
    if (item.node === null || item.sizeBits === 0) continue;
    const want = !start.bytes.has(item.key);
    const bytes = new Set(start.bytes);
    if (want) bytes.add(item.key);
    else bytes.delete(item.key);
    const next: ListingState = { ...start, bytes };
    const cut = refold(src, next, {}, base, at);
    if (cut === null) continue; // a run heading has no field of its own to walk
    const patched = [...base.slice(0, cut.from), ...cut.items, ...base.slice(cut.to)];
    assert.deepEqual(ids(patched), ids(flatten(src, next).items), `${want ? "opening" : "closing"} bytes of ${item.key}`);
    tried += 1;
  }
  return tried;
}

test("opening one byte strip gives the list a whole walk would", () => {
  assert.ok(stripsAgree(SQLITE) > 0);
  assert.ok(stripsAgree(GGUF) > 0);
  assert.ok(stripsAgree(ZIP_TAIL) >= 0);
});

test("closing one byte strip gives the list a whole walk would", () => {
  const open = new Set(["4.5", "5.0"]);
  const bytes = new Set(["r:4.5", "r:4.2", "h:5.0"]);
  assert.ok(stripsAgree(SQLITE, { ...emptyState, open, bytes }) > 0);
});

// The content card: what an image file is a picture of, ahead of its parts.
test("an image file opens with its picture, which is not a part of the file", () => {
  const root = build(SQLITE, [], 0);
  const src = source(root);
  const plain = flatten(src, emptyState).items;
  const { items } = flatten(src, emptyState, { card: "image" });
  const first = items[0];
  assert.equal(first?.kind, "card");
  assert.equal(first?.kind === "card" ? first.card : null, "image");
  assert.equal(first?.section, -1);
  assert.equal(first?.sizeBits, 0);
  // Everything else is as it was: the same items, the same section numbers.
  assert.deepEqual(shape(items.slice(1)), shape(plain));
  assert.equal(plain.some((i) => i.kind === "card"), false);
  assert.equal(flatten(src, emptyState, { card: null }).items.some((i) => i.kind === "card"), false);
  // Nothing of its own to walk: the caller walks the whole tree.
  assert.equal(refold(src, emptyState, { card: "image" }, items, 0), null);
});

test("a root smaller than its file still accounts for the whole file", () => {
  // An HDF5 root as the template really reports it: ninety-six bytes, with
  // the rest of the file reached by address. The file is what the listing
  // has to account for, not the root.
  const h5: Spec = {
    name: "file",
    bytes: 96,
    kids: [
      { name: "signature", bytes: 8 },
      { name: "superblock", bytes: 88, kids: [{ name: "offset_size", bytes: 1 }] },
    ],
  };
  const root = build(h5, [], 0);
  const { items } = flatten(source(root), emptyState, { fileBits: 113_705_336 * 8 });
  // The tail is the gap; its dump sits under it, being the last thing drawn.
  assert.equal(items[items.length - 1]?.kind, "bytes");
  const tail = items[items.length - 2];
  assert.equal(tail?.kind, "gap");
  assert.equal(tail?.kind === "gap" ? tail.unmapped : null, true);
  assert.equal(tail?.offsetBits, 96 * 8);
  assert.equal(tail?.sizeBits, (113_705_336 - 96) * 8);
  // Without the length, the root is all there is to go on.
  const bare = flatten(source(root), emptyState).items;
  assert.equal(bare.some((i) => i.kind === "gap" && i.unmapped && i.offsetBits === 96 * 8), false);
});

// ---- the rows a template calls machinery, left out ----
//
// A familiar pickle writes one opcode byte between every two values, and the
// template marks each of those rows `machinery`. Only that word counts here:
// every other template that marks machinery (SQLite's page header above,
// FITS, Arrow, PDB) means it as a note about what a field is for and is drawn
// exactly as it always was.

/** A pickled dictionary of one entry, as the familiar-form template declares
 *  it: the protocol byte, the opcodes that build the dict, the key and the
 *  value, and the opcode bytes written between them. The entries are small
 *  enough that `headingdensity` calls the run rows, which is what a pickle's
 *  opcodes are in the real thing too. */
const PICKLE: Spec = {
  name: "pickle",
  bytes: 18,
  kids: [
    { name: "proto", bytes: 2, machinery: true },
    {
      name: "dict",
      bytes: 15,
      kids: [
        { name: "empty_dict", bytes: 1, machinery: true },
        { name: "memoize", bytes: 1, machinery: true },
        { name: "mark", bytes: 1, machinery: true },
        {
          name: "entry",
          bytes: 11,
          kids: [
            { name: "short_binunicode", bytes: 2, machinery: true },
            { name: "key", bytes: 5 },
            { name: "memoize", bytes: 1, machinery: true },
            { name: "binint1", bytes: 1, machinery: true },
            { name: "value", bytes: 1 },
            { name: "memoize", bytes: 1, machinery: true },
          ],
        },
        { name: "setitems", bytes: 1, machinery: true },
      ],
    },
    { name: "stop", bytes: 1, machinery: true },
  ],
};

/** The entry row of a flattened `PICKLE`. */
function entryRow(items: readonly Item[]): Extract<Item, { kind: "row" }> | null {
  const found = items.find((i) => i.kind === "row" && i.node.name === "entry");
  return found?.kind === "row" ? found : null;
}

test("the opcode rows come out, and their bytes stay accounted for", () => {
  const src = source(build(PICKLE, [], 0));
  const shown = flatten(src, emptyState).items;
  const hidden = flatten(src, emptyState, { hideMachinery: true }).items;
  // Every row the template called machinery is gone, and the entry and the
  // two values in it are what the reader is left with.
  assert.equal(shown.filter((i) => i.kind === "row").length, 13);
  assert.deepEqual(
    hidden.flatMap((i) => (i.kind === "row" ? [i.node.name] : [])),
    ["entry", "key", "value"],
  );
  // Nothing became a gap where a row used to be: the walk's cursor passes a
  // hidden child's bytes before it skips it.
  assert.equal(shown.some((i) => i.kind === "gap"), false);
  assert.equal(hidden.some((i) => i.kind === "gap"), false);
  // And the parts of the file are the parts they were, over the same bytes:
  // hiding rows is not a claim about how the file divides.
  const parts = (items: readonly Item[]) => items.flatMap((i) => (i.kind === "heading" && i.level === 0 ? [`${i.offsetBits}+${i.sizeBits}`] : []));
  assert.deepEqual(parts(hidden), parts(shown));
});

test("a row whose opcodes are hidden counts the rows it draws", () => {
  const src = source(build(PICKLE, [], 0));
  // The entry's own six children, as the core counts them.
  assert.equal(entryRow(flatten(src, emptyState).items)?.shownChildren, null);
  assert.equal(entryRow(flatten(src, emptyState, { hideMachinery: true }).items)?.shownChildren, 2);
  // A closed row says the same: a row that reads "5 fields" and opens to show
  // two is the row disagreeing with itself.
  const shut = { ...emptyState, closed: new Set([pathKey([1, 3])]) };
  const closed = entryRow(flatten(src, shut, { hideMachinery: true }).items);
  assert.equal(closed?.open, false);
  assert.equal(closed?.shownChildren, 2);
  // A structure whose children have not been read keeps the core's count: a
  // number is not worth waiting on the file for.
  const unread = entryRow(flatten(source(build(PICKLE, [], 0), new Set([pathKey([1, 3])])), shut, { hideMachinery: true }).items);
  assert.equal(unread?.shownChildren, null);
  // Nor is a list too long to be drawn in one window ever counted: the whole
  // of it is never in hand, and a page of it would be a different wrong
  // number. `count` makes the fixture claim more children than it writes.
  const long = structuredClone(PICKLE);
  const entry = long.kids?.[1]?.kids?.[3];
  assert.equal(entry?.name, "entry");
  if (entry !== undefined) entry.count = 1000;
  assert.equal(entryRow(flatten(source(build(long, [], 0)), shut, { hideMachinery: true }).items)?.shownChildren, null);
});

test("nothing moves for a template that did not ask for its machinery hidden", () => {
  for (const spec of [SQLITE, GGUF, ZIP_TAIL]) {
    const plain = flatten(source(build(spec, [], 0)), emptyState).items;
    const off = flatten(source(build(spec, [], 0)), emptyState, { hideMachinery: false }).items;
    assert.deepEqual(shape(off), shape(plain));
  }
  // SQLite's page header is machinery too, and it is still every one of its
  // rows: only the template that asked for it loses any.
  const sqlite = flatten(source(build(SQLITE, [], 0)), emptyState).items;
  assert.ok(sqlite.some((i) => i.kind === "row" && i.node.name === "page_type"));
});

test("a structure whose fields are all opcodes is an open row with nothing under it", () => {
  const spec: Spec = {
    name: "pickle",
    bytes: 18,
    kids: [
      { name: "proto", bytes: 2, machinery: true },
      {
        name: "dict",
        bytes: 15,
        kids: [
          { name: "empty_dict", bytes: 1, machinery: true },
          { name: "frame", bytes: 14, kids: [{ name: "framing", bytes: 2, machinery: true }, { name: "length", bytes: 12, machinery: true }] },
        ],
      },
      { name: "stop", bytes: 1, machinery: true },
    ],
  };
  const items = flatten(source(build(spec, [], 0)), emptyState, { hideMachinery: true }).items;
  const frame = items.find((i) => i.kind === "row" && i.node.name === "frame");
  assert.equal(frame?.kind, "row");
  assert.equal(frame?.kind === "row" ? frame.open : null, true);
  assert.equal(frame?.kind === "row" ? frame.shownChildren : null, 0);
  // Its fourteen bytes are still its own, so nothing under it is unmapped and
  // nothing is drawn inside it.
  assert.equal(items.some((i) => i.kind === "gap"), false);
  assert.equal(items.filter((i) => i.depth > (frame?.depth ?? 0)).length, 0);
});

test("the listing's switch is the first item, and only when it is offered", () => {
  const src = source(build(PICKLE, [], 0));
  const plain = flatten(src, emptyState).items;
  const { items } = flatten(src, emptyState, { listingSwitch: { key: "picklefpf", on: false } });
  const first = items[0];
  assert.equal(first?.kind, "switch");
  assert.equal(first?.kind === "switch" ? first.switch : null, "picklefpf");
  assert.equal(first?.kind === "switch" ? first.on : null, false);
  // Not a part of the file: no section, no bytes, and nothing else moved.
  assert.equal(first?.section, -1);
  assert.equal(first?.sizeBits, 0);
  assert.deepEqual(shape(items.slice(1)), shape(plain));
  assert.equal(plain.some((i) => i.kind === "switch"), false);
  assert.equal(flatten(src, emptyState, { listingSwitch: null }).items.some((i) => i.kind === "switch"), false);
  // Nothing of its own to walk: the caller walks the whole tree.
  assert.equal(refold(src, emptyState, { listingSwitch: { key: "picklefpf", on: true } }, items, 0), null);
});

test("a row that says all that is in it arrives shut, and opens when asked", () => {
  const src = source(build(PICKLE, [], 0));
  const opts: FlatOptions = { hideMachinery: true, saysItself: (node, kids) => node.name === "entry" && kids.every((k) => !k.composite) };
  // Without the option the entry arrives open, on its key and its value.
  const open = flatten(src, emptyState, { hideMachinery: true }).items;
  assert.equal(entryRow(open)?.open, true);
  assert.ok(open.some((i) => i.kind === "row" && i.node.name === "value"));
  // With it the entry is one row, and the fields it was opened on are gone.
  const shutItems = flatten(src, emptyState, opts).items;
  const row = entryRow(shutItems);
  assert.equal(row?.open, false);
  assert.ok(!shutItems.some((i) => i.kind === "row" && i.node.name === "value"));
  // The reader's click still opens it: what arrives is a default, not a lock.
  const asked: ListingState = { ...emptyState, open: new Set([pathKey(row?.path ?? [])]) };
  assert.equal(entryRow(flatten(src, asked, opts).items)?.open, true);
  // The dict is a structure whose row says nothing, and the caller said so.
  assert.ok(shutItems.some((i) => i.kind === "row" && i.node.name === "entry"));
});

/**
 * A source that holds the file the way `Doc` does: in 64 KiB chunks, at most
 * `capacity` of them, the one read longest ago dropped first. As in the core,
 * a reply needs the chunks its plain values are in and answers pending until
 * they are held; the chunk a structure or a run of bytes starts in is only
 * wanted for its preview, and is fetched without holding the reply up.
 */
function cachedSource(root: Fixture, capacity: number) {
  const CHUNK = 64 * 1024;
  const held = new Map<number, number>();
  let clock = 0;
  const asked = new Set<number>();
  const fetched = new Map<number, number>();
  const inner = source(root);
  const src: TreeSource = {
    node: (path) => inner.node(path),
    children(path, from, to) {
      const reply = inner.children(path, from, to);
      if (reply.status !== "ok") return reply;
      let ready = true;
      for (const n of reply.node) {
        const c = Math.floor(n.offset_bits / 8 / CHUNK);
        if (held.has(c)) held.set(c, ++clock);
        else {
          asked.add(c);
          if (!n.composite && n.kind !== "bytes") ready = false;
        }
      }
      return ready ? reply : { status: "pending", reachedBytes: 0 };
    },
  };
  const land = (): void => {
    for (const c of asked) {
      fetched.set(c, (fetched.get(c) ?? 0) + 1);
      held.set(c, ++clock);
      while (held.size > capacity) {
        const oldest = [...held].reduce((a, b) => (b[1] < a[1] ? b : a))[0];
        held.delete(oldest);
      }
    }
    asked.clear();
  };
  // The root's own chunk is read before anything else.
  held.set(0, 0);
  return { src, land, fetched, asked };
}

test("a walk over a tree spread across the file settles inside the chunk cache", () => {
  // The chunk index of a Breakthrough Listen HDF5 file: 64 b-tree nodes, one
  // every 3 MB, each with 55 entries, and each entry pointing at a chunk of
  // data 56 KB long somewhere else in the file. No list is long enough to
  // arrive closed, and the items come to fewer than OPEN_BUDGET, so opened
  // whole the walk reads a node in 3,584 different chunks of the file. The
  // page holds 512, so each round of the walk dropped chunks it needed again,
  // and the hex view stayed busy for minutes.
  const NODE = 3_200_000;
  const DATA = 57_344;
  const entry = (n: number, e: number): Spec => ({
    name: `[${e}]`,
    bytes: 40,
    at: n * NODE + 64 + e * 40,
    kids: [
      { name: "size", bytes: 4 },
      { name: "filter_mask", bytes: 4 },
      { name: "chunk", bytes: DATA, at: n * NODE + 4096 + e * DATA, kids: [{ name: "bytes", bytes: DATA, kind: "bytes" }] },
    ],
  });
  const node = (n: number): Spec => ({
    name: `[${n}]`,
    bytes: 64 + 55 * 40,
    at: n * NODE,
    kids: [
      { name: "signature", bytes: 4 },
      { name: "entries", bytes: 55 * 40, at: n * NODE + 64, kids: Array.from({ length: 55 }, (_, e) => entry(n, e)) },
    ],
  });
  const tree: Spec = { name: "file", bytes: 64 * NODE, kids: [{ name: "index", bytes: 64 * NODE, kids: Array.from({ length: 64 }, (_, n) => node(n)) }] };
  const root = build(tree, [], 0);
  const { src, land, fetched, asked } = cachedSource(root, 512);
  let rounds = 0;
  let done = flatten(src, emptyState, { fileBits: 64 * NODE * 8, chunkBytes: 64 * 1024 });
  while ((done.pending || asked.size > 0) && rounds < 100) {
    land();
    rounds += 1;
    done = flatten(src, emptyState, { fileBits: 64 * NODE * 8, chunkBytes: 64 * 1024 });
  }
  assert.equal(done.pending, false, `still waiting on chunks after ${rounds} rounds`);
  const twice = [...fetched].filter(([, n]) => n > 1).length;
  assert.equal(twice, 0, `${twice} chunks fetched more than once`);
  // What arrived closed is still there to open: every node of the index has
  // its row, and one the reader opens shows its entries.
  const nodes = done.items.filter((i) => (i.kind === "row" || i.kind === "heading") && i.node !== null && /^\[\d+\]$/.test(i.node.name) && i.path.length === 2);
  assert.equal(nodes.length, 64);
});

/** A source whose children of some paths are still being worked out: the
 *  first `ready` of them are given, as the core gives a slice whose later
 *  children wait on a pass, with how far that pass has got. The reply is
 *  "working" unless `status` says "pending", as it is while a pass reading
 *  its run a window at a time waits for its next window's chunks. */
function workingSource(
  root: Fixture,
  waiting: ReadonlyMap<string, { readonly ready: number; readonly unpacking?: Unpacking; readonly status?: "working" | "pending" }>,
): TreeSource {
  const inner = source(root);
  return {
    node: (path) => inner.node(path),
    children(path, from, to) {
      const reply = inner.children(path, from, to);
      const wait = waiting.get(pathKey(path));
      if (wait === undefined || reply.status !== "ok") return reply;
      return {
        status: wait.status ?? "working",
        reachedBytes: 0,
        ready: reply.node.slice(0, wait.ready),
        ...(wait.unpacking === undefined ? {} : { unpacking: wait.unpacking }),
      };
    },
  };
}

/** How far a pass over the run at byte `at` has got, as a share of it. */
function progress(at: number, share: number): Unpacking {
  return { run_space: 0, run_offset_bits: at * 8, read_bits: share * 1000, run_bits: 1000, unpacked_bytes: 0 };
}

/** A gzip file of one member: a header of six fields, the stream, and the
 *  trailer after it. */
const GZIP: Spec = {
  name: "file",
  bytes: 1_010,
  kids: [
    {
      name: "members",
      bytes: 1_010,
      kids: [
        {
          name: "[0]",
          bytes: 1_010,
          kids: [
            { name: "magic", bytes: 2 },
            { name: "method", bytes: 1 },
            { name: "flg", bytes: 1 },
            { name: "mtime", bytes: 4 },
            { name: "extra_flags", bytes: 1 },
            { name: "os", bytes: 1 },
            { name: "compressed", bytes: 992, kind: "bytes" },
            { name: "crc32", bytes: 4 },
            { name: "original_size", bytes: 4 },
          ],
        },
      ],
    },
  ],
};

test("the fields before a stream that is still unpacking are drawn above it", () => {
  const root = build(GZIP, [], 0);
  const done = flatten(workingSource(root, new Map([[pathKey([0, 0]), { ready: 6, unpacking: progress(10, 0.4) }]])), emptyState);
  assert.equal(done.pending, true);
  const header = ["magic", "method", "flg", "mtime", "extra_flags", "os"];
  const rows = done.items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.deepEqual(rows, header, JSON.stringify(shape(done.items)));
  // One placeholder, after the header, over the rest of the member: the
  // stream and the trailer, which are not a gap, and not "more" of a list.
  const waits = done.items.filter((i) => i.kind === "pending");
  assert.equal(waits.length, 1, JSON.stringify(shape(done.items)));
  const wait = waits[0];
  assert.ok(wait !== undefined && wait.kind === "pending");
  assert.deepEqual([wait.offsetBits / 8, wait.sizeBits / 8], [10, 1_000]);
  assert.deepEqual(wait.path, [0, 0]);
  assert.equal(wait.working, true);
  assert.deepEqual(wait.unpacking, progress(10, 0.4));
  assert.equal(done.items.indexOf(wait), done.items.findIndex((i) => i.kind === "row" && i.node.name === "os") + 1);
  assert.ok(!done.items.some((i) => i.kind === "gap" || i.kind === "more"), JSON.stringify(shape(done.items)));
});

test("a stream whose pass waits for its next window keeps the fields above it, and says how far it has unpacked", () => {
  // A "pending" reply from a pass reading its run a window at a time carries
  // the header rows and the pass's progress, as a "working" one does.
  const root = build(GZIP, [], 0);
  const waiting = new Map([[pathKey([0, 0]), { ready: 6, unpacking: progress(10, 0.4), status: "pending" as const }]]);
  const done = flatten(workingSource(root, waiting), emptyState);
  assert.equal(done.pending, true);
  const rows = done.items.filter((i) => i.kind === "row").map((i) => (i.kind === "row" ? i.node.name : ""));
  assert.deepEqual(rows, ["magic", "method", "flg", "mtime", "extra_flags", "os"], JSON.stringify(shape(done.items)));
  const waits = done.items.filter((i) => i.kind === "pending");
  assert.equal(waits.length, 1, JSON.stringify(shape(done.items)));
  const wait = waits[0];
  assert.ok(wait !== undefined && wait.kind === "pending");
  assert.deepEqual([wait.offsetBits / 8, wait.sizeBits / 8], [10, 1_000]);
  assert.equal(wait.working, false);
  assert.deepEqual(wait.unpacking, progress(10, 0.4));
  assert.equal(done.items.indexOf(wait), done.items.findIndex((i) => i.kind === "row" && i.node.name === "os") + 1);
  // The placeholder gives the unpacking words, not the ones for bytes on
  // their way, so it does not switch words between windows.
  assert.equal(pendingText(wait), REPORT.unpacking(percentText(400, 1000)));
  assert.notEqual(pendingText(wait), REPORT.reading);
});

test("a slice with none of its children ready waits as a whole, saying on what", () => {
  const root = build(GZIP, [], 0);
  const done = flatten(workingSource(root, new Map([[pathKey([0, 0]), { ready: 0, unpacking: progress(10, 0.1) }]])), emptyState);
  const waits = done.items.filter((i) => i.kind === "pending");
  assert.equal(waits.length, 1);
  const wait = waits[0];
  assert.ok(wait !== undefined && wait.kind === "pending");
  assert.deepEqual([wait.offsetBits / 8, wait.sizeBits / 8], [0, 1_010]);
  assert.deepEqual(wait.unpacking, progress(10, 0.1));
  assert.ok(!done.items.some((i) => i.kind === "row"));
});

test("each placeholder says how far its own stream has got", () => {
  // Two members, each waiting on its own stream: the second one's pass is
  // further on, and the first one's placeholder must not say so.
  const member = (n: number): Spec => ({
    name: `[${n}]`,
    bytes: 100,
    kids: [
      { name: "magic", bytes: 2 },
      { name: "compressed", bytes: 90, kind: "bytes" },
      { name: "crc32", bytes: 8 },
    ],
  });
  const two: Spec = { name: "file", bytes: 200, kids: [{ name: "members", bytes: 200, kids: [member(0), member(1)] }] };
  const root = build(two, [], 0);
  const waiting = new Map([
    [pathKey([0, 0]), { ready: 1, unpacking: progress(2, 0.2) }],
    [pathKey([0, 1]), { ready: 1, unpacking: progress(102, 0.9) }],
  ]);
  const waits = flatten(workingSource(root, waiting), emptyState).items.filter((i) => i.kind === "pending");
  assert.deepEqual(
    waits.map((i) => (i.kind === "pending" ? [i.path, i.offsetBits / 8, i.unpacking?.run_offset_bits] : [])),
    [
      [[0, 0], 2, 16],
      [[0, 1], 102, 816],
    ],
  );
});

test("parts of the file still to come are not bytes nothing describes", () => {
  // The root's own slice stops at its second child, which waits: what is
  // after the first part is waiting, not a hole in the file.
  const file: Spec = {
    name: "file",
    bytes: 300,
    kids: [
      { name: "head", bytes: 100, kids: [{ name: "a", bytes: 100 }] },
      { name: "body", bytes: 200, kids: [{ name: "b", bytes: 200 }] },
    ],
  };
  const root = build(file, [], 0);
  const done = flatten(workingSource(root, new Map([[pathKey([]), { ready: 1 }]])), emptyState, { fileBits: 300 * 8 });
  assert.ok(!done.items.some((i) => i.kind === "gap"), JSON.stringify(shape(done.items)));
  const wait = done.items[done.items.length - 1];
  assert.ok(wait?.kind === "pending", JSON.stringify(shape(done.items)));
  assert.deepEqual([wait.offsetBits / 8, wait.sizeBits / 8, wait.depth], [100, 200, 0]);
  assert.equal(wait.working, true);
  assert.equal(wait.unpacking, null);
  assert.ok(done.items.some((i) => i.kind === "heading" && i.node?.name === "head"));
});

test("no stretch is called a gap while a child that may land in it is still to come", () => {
  // A header, a table read from an offset at the far end, and then the
  // objects between them, which wait. Drawing the stretch between the header
  // and the table as bytes nothing describes would say something false.
  const file: Spec = {
    name: "file",
    bytes: 1_000,
    kids: [
      { name: "header", bytes: 10, kids: [{ name: "magic", bytes: 10 }] },
      { name: "table", bytes: 100, at: 900, kids: [{ name: "entry", bytes: 100 }] },
      { name: "objects", bytes: 890, at: 10, kids: [{ name: "first", bytes: 890 }] },
    ],
  };
  const root = build(file, [], 0);
  // At the root, and inside a structure whose children wait the same way.
  const atRoot = flatten(workingSource(root, new Map([[pathKey([]), { ready: 2 }]])), emptyState, { fileBits: 1_000 * 8 });
  assert.ok(!atRoot.items.some((i) => i.kind === "gap"), JSON.stringify(shape(atRoot.items)));
  const inside: Spec = { name: "outer", bytes: 1_000, kids: [file] };
  const nested = flatten(workingSource(build(inside, [], 0), new Map([[pathKey([0]), { ready: 2 }]])), emptyState, { fileBits: 1_000 * 8 });
  assert.ok(!nested.items.some((i) => i.kind === "gap"), JSON.stringify(shape(nested.items)));
  assert.equal(nested.items.filter((i) => i.kind === "pending").length, 1);
  // Once every child is in, the file is accounted for and has no gap either.
  assert.ok(!run(file, emptyState, new Set(), { fileBits: 1_000 * 8 }).items.some((i) => i.kind === "gap"));
});

test("a record table whose rows are still to come waits whole", () => {
  // A table is drawn from the whole structure, so the rows in hand are not
  // a table of their own.
  const table: Spec = {
    name: "file",
    bytes: 100,
    kids: [{ name: "rows", bytes: 100, kids: Array.from({ length: 10 }, (_, n) => ({ name: `[${n}]`, bytes: 10, kids: [{ name: "x", bytes: 10 }] })) }],
  };
  const root = build(table, [], 0);
  const opts: FlatOptions = { isRecord: (n) => n.name === "rows" };
  const waiting = flatten(workingSource(root, new Map([[pathKey([0]), { ready: 4 }]])), emptyState, opts);
  assert.ok(!waiting.items.some((i) => i.kind === "record"), JSON.stringify(shape(waiting.items)));
  const wait = waiting.items.find((i) => i.kind === "pending");
  assert.deepEqual(wait === undefined ? null : [wait.path, wait.offsetBits / 8, wait.sizeBits / 8], [[0], 0, 100]);
  assert.ok(flatten(source(root), emptyState, opts).items.some((i) => i.kind === "record"));
});

test("a list whose page stops at a child that waits counts no more after it", () => {
  // A long list drawn a page at a time, whose page stops partway: an edge
  // for the elements after the page would count the ones still on it.
  const list: Spec = {
    name: "file",
    bytes: 1_000,
    kids: [{ name: "items", bytes: 1_000, kids: Array.from({ length: 100 }, (_, n) => ({ name: `[${n}]`, bytes: 10 })) }],
  };
  const root = build(list, [], 0);
  const done = flatten(workingSource(root, new Map([[pathKey([0]), { ready: 30 }]])), emptyState, { page: 50 });
  assert.equal(done.items.filter((i) => i.kind === "row").length, 30, JSON.stringify(shape(done.items)));
  assert.ok(!done.items.some((i) => i.kind === "more" || i.kind === "gap"), JSON.stringify(shape(done.items)));
  const wait = done.items.find((i) => i.kind === "pending");
  assert.deepEqual(wait === undefined ? null : [wait.offsetBits / 8, wait.sizeBits / 8], [300, 700]);
});

/** `from`, where the structure at `path` answers with its first `n` children
 *  and that the next cannot be placed. */
function endsAtAHole(from: TreeSource, path: string, n: number, why: string): TreeSource {
  return {
    node: (p) => from.node(p),
    children(p, a, b): TemplateReply<TemplateNode[]> {
      const r = from.children(p, a, b);
      if (pathKey(p) !== path || r.status !== "ok") return r;
      return { status: "error", message: why, state: "missing", ready: r.node.slice(0, n) };
    },
  };
}

test("the fields before an unknown length are rows, and one row covers the rest", () => {
  const tlv: Spec = { name: "tlv", bytes: 20, kids: [{ name: "tag", bytes: 1 }, { name: "length", bytes: 1 }, { name: "value", bytes: 10 }, { name: "tail", bytes: 8 }] };
  const file = build({ name: "root", bytes: 40, kids: [{ name: "head", bytes: 4 }, tlv, { name: "after", bytes: 16 }] }, [], 0);
  const { items, pending } = flatten(endsAtAHole(source(file), "1", 2, "missing from the file"), emptyState);
  assert.equal(pending, false);
  const rows = items.flatMap((i) => (i.kind === "row" ? [i.node.name] : i.kind === "gap" ? [`gap ${i.offsetBits / 8}+${i.sizeBits / 8} ${i.unplaced?.why}, ${i.unplaced?.state}`] : i.kind === "more" ? ["more"] : []));
  assert.deepEqual(rows, ["head", "tag", "length", "gap 6+18 missing from the file, missing", "after"]);
});

test("the last row of a file whose own fields end at an unknown length says why", () => {
  const file = build({ name: "root", bytes: 40, kids: [{ name: "length", bytes: 4 }, { name: "body", bytes: 36 }] }, [], 0);
  const { items } = flatten(endsAtAHole(source(file), "", 1, "why"), emptyState);
  const gaps = items.filter((i) => i.kind === "gap");
  assert.deepEqual(gaps.map((g) => [g.offsetBits / 8, g.sizeBits / 8, g.unplaced?.why]), [[4, 36, "why"]]);
});

test("a field with none of its bytes has no dump, and one with some has", () => {
  const file = build({ name: "root", bytes: 100, kids: [{ name: "a", bytes: 50, kind: "bytes" }, { name: "b", bytes: 50, kind: "bytes" }] }, [], 0);
  const lose = (i: number, bytes: number): void => {
    const f = file.kids[i] as Fixture;
    f.node = { ...f.node, unread: { bits: bytes * 8, of: 400, state: "missing", why: "" } };
  };
  lose(0, 50);
  lose(1, 1);
  const dumps = flatten(source(file), emptyState).items.filter((i) => i.kind === "bytes");
  assert.deepEqual(dumps.map((d) => d.name), ["b"]);
});
