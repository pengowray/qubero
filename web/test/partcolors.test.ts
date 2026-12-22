// The colour of each part of a file: by section, and in an archive by the
// archived file the bytes belong to.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { TemplateNode } from "../src/doc.ts";
import { sectionColor, UNMAPPED_COLOR } from "../src/fieldstyle.ts";
import { PartColors, partColorsFor, type ColoredPart } from "../src/partcolors.ts";

type Record = { readonly type: string; readonly file?: number };
const SIZE = 100;
const bit = (record: number): number => record * SIZE * 8;

/** A ZIP of `files` files, each with a data descriptor when `streamed` says so,
 *  then their directory entries and the record that ends the archive. */
function zip(files: number, streamed = false) {
  const records: Record[] = [];
  const at: number[] = [];
  for (let i = 0; i < files; i++) {
    at.push(records.length);
    records.push({ type: "LocalFile" });
    if (streamed) records.push({ type: "DataDescriptor", file: i });
  }
  const directory = records.length;
  for (let i = 0; i < files; i++) records.push({ type: "CentralDirectoryFile", file: i });
  records.push({ type: "EndOfCentralDirectory" });
  const asked = { children: 0, waiting: false };
  const node = (path: readonly number[], over: Partial<TemplateNode>): TemplateNode => ({ path, name: "", type: "", list: false, composite: true, space: 0, child_count: 2, offset_bits: 0, size_bits: SIZE * 8, read_at: null, value: "", ...over }) as TemplateNode;
  const wait = { status: "pending", reachedBytes: 0 } as const;
  const start = (file: number): number => bit(at[file] as number);
  const doc = {
    isZip: true,
    template: "zip",
    templateNode: (path: readonly number[]) => {
      if (asked.waiting) return wait;
      if (path.length === 1) return { status: "ok", node: node(path, { list: true, type: "ZipRecord[]", child_count: records.length }) } as const;
      return { status: "ok", node: node(path, { type: "ZipRecord", offset_bits: bit(path[1] ?? 0) }) } as const;
    },
    templateChildren: (path: readonly number[]) => {
      asked.children++;
      if (asked.waiting) return wait;
      const r = records[path[1] as number] as Record;
      const ok = (...n: TemplateNode[]) => ({ status: "ok", node: n }) as const;
      if (path.length === 2) return ok(node([...path, 0], { name: "signature" }), node([...path, 1], { name: "body", type: r.type }));
      if (r.type === "CentralDirectoryFile") return ok(node([...path, 19], { name: "local_header", aside: true, read_at: start(r.file as number) }));
      if (r.type === "DataDescriptor") return ok(node([...path, 0], { name: "crc32" }));
      return ok(node([...path, 5], { name: "directory_size" }), node([...path, 6], { name: "directory_offset", value: String(directory * SIZE) }));
    },
    locate: (b: number) => ({ status: "ok", node: [0, Math.floor(b / 8 / SIZE)] }) as const,
    checkOf: (path: readonly number[]) => ({ status: "ok", node: { unpacked_from: [((at[(records[path[1] as number] as Record).file as number] as number) * SIZE) + 40, 60] } }) as const,
  };
  const part = (i: number, level: 0 | 1 = 0): ColoredPart => ({ key: `h:0.${i}`, section: level === 0 ? i : 0, level, path: [0, i], color: sectionColor(level === 0 ? i : 0) });
  return { doc: doc as unknown as ConstructorParameters<typeof PartColors>[0], records, asked, part };
}

test("a ZIP's record, descriptor and directory entry for one file have one colour", () => {
  const { doc, part, records } = zip(3, true);
  const colors = new PartColors(doc);
  const of = records.map((_, i) => colors.of(part(i)));
  for (let f = 0; f < 3; f++) assert.deepEqual([of[f * 2 + 1], of[6 + f]], [of[f * 2], of[f * 2]]);
  assert.equal(new Set(of.slice(0, 6)).size, 3);
  assert.equal(of.at(-1), UNMAPPED_COLOR);
});

test("a view that has a record's path and no heading gets the same colour", () => {
  const { doc, part, records } = zip(3, true);
  const colors = new PartColors(doc);
  colors.learn(records.map((_, i) => part(i)));
  const other = new PartColors(doc);
  for (const [i] of records.entries()) assert.equal(colors.ofPath([0, i]), other.of(part(i)));
  assert.equal(colors.ofPath([0]), UNMAPPED_COLOR);
  assert.equal(colors.isList([0]), true);
});

test("every view of a document shares its colours", () => {
  const { doc } = zip(1);
  assert.equal(partColorsFor(doc), partColorsFor(doc));
});

test("colours are worked out only for the records asked about", () => {
  const { doc, part, asked } = zip(5000);
  const colors = new PartColors(doc);
  for (let i = 0; i < 200; i++) colors.of(part(i, 1));
  assert.ok(asked.children < 220, `${asked.children} reads for 200 records`);
});

test("a colour still on its way is the one from before, and the rest are not asked for", () => {
  const { doc, part, asked } = zip(3);
  const colors = new PartColors(doc);
  colors.learn([part(0)]);
  const was = colors.of(part(3));
  colors.forget();
  asked.waiting = true;
  colors.begin();
  assert.equal(colors.of(part(3)), was);
  assert.equal(colors.waiting, true);
  const reads = asked.children;
  colors.of(part(4));
  assert.equal(asked.children, reads);
  asked.waiting = false;
  colors.begin();
  assert.equal(colors.of(part(3)), was);
  assert.equal(colors.waiting, false);
});

test("in a file that is no archive a part has the colour of its section", () => {
  const { doc } = zip(3);
  const colors = new PartColors({ ...doc, isZip: false, template: "png" } as typeof doc);
  for (let i = 0; i < 9; i++) assert.equal(colors.of({ key: `h:${i}`, section: i, level: 0, path: [i], color: sectionColor(i) }), sectionColor(i));
  assert.equal(colors.of({ key: "h:1.2", section: 1, level: 1, path: [1, 2], color: "" }), null);
  assert.equal(colors.ofPath([3]), null);
  assert.equal(colors.waiting, false);
});
