// What the decoded pane shows for the field at the cursor
// (`decodedchoice.ts`), over small trees shaped like the sample files.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import type { CodecKind, TemplateNode } from "../src/doc.ts";
import { CHOICE_WAIT, chooseDecoded, choiceKey, textEncodingOf, type ChoiceSource } from "../src/decodedchoice.ts";
import { CODEPAGES_A, CODEPAGES_B, UNICODE_ENCODINGS } from "../src/encodings.ts";

type Spec = { name: string; kids?: Spec[]; over?: Partial<TemplateNode>; wait?: boolean; records?: boolean };

function source(root: Spec, picture = false): ChoiceSource {
  const at = (path: readonly number[]): Spec | null => {
    let s: Spec | undefined = root;
    for (const i of path) s = s?.kids?.[i];
    return s ?? null;
  };
  const node = (path: readonly number[], s: Spec): TemplateNode =>
    ({ path: [...path], name: s.name, space: 0, decoded: false, codec_kind: null, list: false, contents: false, child_count: s.kids?.length ?? 0, refused: null, ...s.over }) as TemplateNode;
  return {
    picture,
    templateNode: (path) => {
      const s = at(path);
      if (s === null) return { status: "error", message: "no such field" };
      return s.wait ? { status: "pending" } : { status: "ok", node: node(path, s) };
    },
    templateChildren: (path) => {
      const s = at(path);
      return { status: "ok", node: (s?.kids ?? []).map((k, i) => node([...path, i], k)) };
    },
    isRecordList: (n) => at(n.path)?.records === true,
  } as ChoiceSource;
}

const run = (name: string, kids: Spec[] = [], kind: CodecKind = "compression", space = 0): Spec => ({ name, kids, over: { decoded: true, codec_kind: kind, space } });

/** notes.zip: records, each a body of header fields and one deflate run. */
const ZIP: Spec = {
  name: "file",
  kids: [
    {
      name: "records",
      over: { list: true },
      kids: [
        { name: "[0] readme.txt", kids: [{ name: "signature" }, { name: "body", over: { contents: true }, kids: [{ name: "name" }, run("data", [{ name: "blocks", kids: [{ name: "block" }] }])] }] },
        { name: "[2] directory", kids: [{ name: "signature" }, { name: "body", over: { contents: true }, kids: [{ name: "name" }] }] },
      ],
    },
  ],
};

test("a cursor inside a compressed run shows that run", () => {
  const got = chooseDecoded(source(ZIP), [0, 0, 1, 1, 0, 0]);
  assert.equal(choiceKey(got as never), "stream:0.0.1.1");
});

test("a cursor in the header of a ZIP entry shows the entry's one run", () => {
  assert.equal(choiceKey(chooseDecoded(source(ZIP), [0, 0, 1, 0]) as never), "stream:0.0.1.1");
  assert.equal(choiceKey(chooseDecoded(source(ZIP), [0, 0, 0]) as never), "stream:0.0.1.1");
});

test("every field of one entry has the same key, so nothing is built again", () => {
  const keys = [[0, 0, 0], [0, 0, 1, 0], [0, 0, 1, 1], [0, 0, 1, 1, 0, 0]].map((p) => choiceKey(chooseDecoded(source(ZIP), p) as never));
  assert.deepEqual([...new Set(keys)], ["stream:0.0.1.1"]);
});

test("a directory entry has no run, and a guessed table of records is not shown", () => {
  assert.equal(chooseDecoded(source(ZIP), [0, 1, 1, 0]), null);
});

test("a structure with two runs shows neither", () => {
  const two: Spec = { name: "file", kids: [{ name: "pair", kids: [{ name: "head" }, run("a"), run("b")] }] };
  assert.equal(chooseDecoded(source(two), [0, 0]), null);
  assert.equal(choiceKey(chooseDecoded(source(two), [0, 2]) as never), "stream:0.2");
});

test("a record list a format names is a table, from any field inside it", () => {
  const sqlite: Spec = { name: "file", kids: [{ name: "header" }, { name: "page1", kids: [{ name: "cells", records: true, over: { list: true }, kids: [{ name: "[0]", kids: [{ name: "payload" }] }] }] }] };
  assert.equal(choiceKey(chooseDecoded(source(sqlite), [1, 0, 0, 0]) as never), "table:1.0");
  assert.equal(choiceKey(chooseDecoded(source(sqlite), [1, 0]) as never), "table:1.0");
  assert.equal(chooseDecoded(source(sqlite), [0]), null);
});

/** tiny.png: chunks, and the joined image data, whose fields are in other
 *  spaces. A zTXt chunk holds a run of its own. */
const PNG: Spec = {
  name: "file",
  kids: [
    { name: "signature" },
    { name: "chunks", over: { list: true }, kids: [{ name: "IHDR", kids: [{ name: "width" }] }, { name: "IDAT", kids: [{ name: "image_data" }] }, { name: "zTXt", kids: [{ name: "keyword" }, run("text")] }] },
    { name: "image", kids: [{ name: "image", over: { space: 1 }, kids: [run("compressed", [], "compression", 1)] }] },
  ],
};

test("a picture file shows its picture wherever nothing nearer applies", () => {
  for (const p of [[0], [1, 0, 0], [1, 1, 0], []]) assert.deepEqual(chooseDecoded(source(PNG, true), p), { kind: "picture" });
  assert.equal(chooseDecoded(source(PNG, false), [1, 0, 0]), null);
});

test("a compressed text chunk of a picture shows its text, not the picture", () => {
  assert.equal(choiceKey(chooseDecoded(source(PNG, true), [1, 2, 0]) as never), "stream:1.2.1");
});

test("a PNG row filter and a JPEG scan are not runs of their own", () => {
  const scan: Spec = { name: "file", kids: [run("scan", [], "filter"), { name: "x", over: { decoded: true, codec_kind: null } }] };
  assert.deepEqual(chooseDecoded(source(scan, true), [0]), { kind: "picture" });
  assert.deepEqual(chooseDecoded(source(scan, true), [1]), { kind: "picture" });
  // As the core describes a JPEG's scan: compression, by its type.
  const entropy = run("entropy");
  const jpeg: Spec = { name: "file", kids: [{ name: "header" }, { ...entropy, over: { ...entropy.over, type: "jpeg scan" } }] };
  for (const p of [[0], [1], []]) assert.deepEqual(chooseDecoded(source(jpeg, true), p), { kind: "picture" });
});

test("a field of an unpacked stream is not where the file's cursor is", () => {
  const inner: Spec = { name: "file", kids: [{ name: "image", kids: [{ name: "zlib", over: { space: 1 }, kids: [run("compressed", [], "compression", 1)] }] }] };
  assert.equal(chooseDecoded(source(inner), [0, 0, 0]), null);
});

test("a field still being read gives no answer yet", () => {
  const waiting: Spec = { name: "file", kids: [{ name: "member", wait: true, kids: [{ name: "x" }] }] };
  assert.equal(chooseDecoded(source(waiting), [0, 0]), CHOICE_WAIT);
});

const utf8 = (s: string): Uint8Array => new TextEncoder().encode(s);

test("text is valid UTF-8 without control characters", () => {
  assert.equal(textEncodingOf(utf8("name,bits\nfirst,8\r\n\tsecond,16\n"), true), "UTF-8");
  assert.equal(textEncodingOf(utf8("日本語 and é"), true), "UTF-8");
  assert.equal(textEncodingOf(Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), true), null);
  assert.equal(textEncodingOf(utf8("a\u0000b"), true), null);
  assert.equal(textEncodingOf(new Uint8Array(0), true), null);
});

test("a character cut off by the sample's end is not held against the text", () => {
  const cut = utf8("abc日").subarray(0, 5);
  assert.equal(textEncodingOf(cut, false), "UTF-8");
  assert.equal(textEncodingOf(cut, true), null);
});

test("UTF-16 is taken only behind a byte order mark", () => {
  assert.equal(textEncodingOf(Uint8Array.from([0xff, 0xfe, 0x61, 0x00]), true), "UTF-16 LE");
  assert.equal(textEncodingOf(Uint8Array.from([0xfe, 0xff, 0x00, 0x61]), true), "UTF-16 BE");
  assert.equal(textEncodingOf(Uint8Array.from([0x61, 0x00, 0x62, 0x00]), true), null);
});

test("every encoding name the page sends to the core is one the core knows", () => {
  const rust = readFileSync(new URL("../../crates/core/src/text.rs", import.meta.url), "utf8");
  // The names are what `name` answers for an encoding and for a code page.
  const bodies = [...rust.matchAll(/pub fn name\(self\) -> &'static str \{([\s\S]*?)\n    \}/g)].map((m) => m[1] ?? "");
  const known = new Set(bodies.flatMap((b) => [...b.matchAll(/(?:CodePage|Settled)::[^=]*=> "([^"]+)",/g)].map((m) => m[1])));
  assert.ok(known.size > 10, "the names are found in text.rs");
  const answers = [[0xff, 0xfe, 0x61, 0x00], [0xfe, 0xff, 0x00, 0x61], [0x61]].map((b) => textEncodingOf(Uint8Array.from(b), true));
  for (const name of [...answers, ...UNICODE_ENCODINGS, ...CODEPAGES_A, ...CODEPAGES_B]) assert.ok(name !== null && known.has(name), `${name} is not a name of the core's`);
});

test("a file whose one unpacked stream is in a list of its own shows it from anywhere in the file", () => {
  // bzip2, xz and zstd: the blocks, and beside them what they unpack to.
  const packed: Spec = { name: "file", kids: [{ name: "magic" }, { name: "body", kids: [{ name: "compressed" }] }, { name: "decoded", kids: [run("decoded")] }] };
  assert.equal(choiceKey(chooseDecoded(source(packed), [1, 0]) as never), "stream:2.0");
  assert.equal(choiceKey(chooseDecoded(source(packed), [0]) as never), "stream:2.0");
  const two: Spec = { name: "file", kids: [{ name: "magic" }, { name: "decoded", kids: [run("a"), run("b")] }] };
  assert.equal(chooseDecoded(source(two), [0]), null);
  const later: Spec = { name: "file", kids: [{ name: "magic" }, { name: "decoded", kids: [{ name: "a", wait: true }] }] };
  assert.equal(chooseDecoded(source(later), [0]), CHOICE_WAIT);
});
