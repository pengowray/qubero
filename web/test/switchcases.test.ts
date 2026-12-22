// Which lines a switch's box draws, and what its case list holds: the rules
// both Diagram modes share, on boxes shaped the way the core sends them.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { DiagramBox, DiagramRow, SwitchInfo } from "../src/doc.ts";
import { arrangeRows, caseLineParts, caseLines, keysText, openFor, tableRows, type RowCounts } from "../src/switchcases.ts";

function row(name: string, type_text: string, over: Partial<DiagramRow> = {}): DiagramRow {
  return { name, type_text, size_text: "", pos_text: "", list: false, kind: "composite", ...over };
}

/** A switch of `n` cases and a default, drawn the way `info` says. */
function sw(n: number, info: Partial<SwitchInfo>): DiagramBox {
  const rows = [...Array(n).keys()].map((k) => row(String(k), `T${k}`));
  rows.push(row("_", "bytes"));
  const full: SwitchInfo = { form: "focus", tag: "kind", full_title: "", groups: [], inline: [], unnamed: [], ...info };
  return { name: "switch on kind", path: "x", key: "switch\u0000k", kind: "switch", rows, switch: full };
}

const none: RowCounts = () => null;
const opts = { counts: none, onlyFound: false, added: new Set<number>() };

test("a big switch draws its inline cases, the default as other, and counts the rest", () => {
  const box = sw(20, { inline: [2, 5, 20] });
  const counts: RowCounts = (r) => (r === 2 || r === 9 || r === 11 ? 4 : 0);
  const lines = caseLines(box, { ...opts, counts });
  assert.deepEqual(
    lines.map((l) => l.kind),
    ["case", "case", "other", "more"],
  );
  assert.deepEqual(lines[3], { kind: "more", rows: [], hidden: 18, found: 2 });
});

test("hiding types not found drops cases the file does not have", () => {
  const box = sw(20, { inline: [2, 5, 20] });
  const counts: RowCounts = (r) => (r === 2 ? 4 : 0);
  const lines = caseLines(box, { ...opts, counts, onlyFound: true });
  assert.deepEqual(
    lines.map((l) => (l.kind === "case" ? l.key : l.kind)),
    ["2"],
    "no link: every case the file has is drawn",
  );
});

test("with types not found hidden, the link counts only the hidden cases the file has", () => {
  // The first eight drawn before a count, as the core does for a switch it
  // was not told about; the file has rows 3 and 12 and 15.
  const box = sw(20, { inline: [0, 1, 2, 3, 4, 5, 6, 7, 20] });
  const counts: RowCounts = (r) => (r === 3 || r === 12 || r === 15 ? 1 : 0);
  const lines = caseLines(box, { ...opts, counts, onlyFound: true });
  assert.deepEqual(lines.at(-1), { kind: "more", rows: [], hidden: 2, found: 0 });
  assert.deepEqual(caseLines(box, { ...opts, counts }).at(-1), { kind: "more", rows: [], hidden: 12, found: 2 });
});

test("a grouped switch is a line per group, and a group of one is its case", () => {
  const box = sw(10, {
    form: "groups",
    inline: [...Array(11).keys()],
    groups: [
      { rows: [0, 1, 2, 3, 4, 5, 6, 7, 8], keys: ["0 to 8"], value: "Message" },
      { rows: [9], keys: ["9"], value: "T9" },
    ],
  });
  const lines = caseLines(box, opts);
  assert.deepEqual(
    lines.map((l) => [l.kind, l.rows.length]),
    [
      ["group", 9],
      ["case", 1],
      ["other", 1],
    ],
  );
});

test("a small switch is every case, whatever the core said was inline", () => {
  const box = sw(3, { form: "whole", inline: [] });
  assert.equal(caseLines(box, opts).length, 4);
});

test("a long key list names three and counts the rest", () => {
  const more = (n: number): string => `and ${n} more`;
  assert.equal(keysText(["a", "b", "c", "d"], more), "a, b, c, d");
  assert.equal(keysText(["a", "b", "c", "d", "e"], more), "a, b, c and 2 more");
});

test("the cases sent to the core are the switch rows the file has, and the added ones", () => {
  const open = openFor(
    [
      { key: "switch\u0000a", row: 3, count: 2 },
      { key: "switch\u0000a", row: 1, count: 5 },
      { key: "switch\u0000a", row: 4, count: 0 },
      { key: "struct\u0000b", row: 0, count: 9 },
    ],
    new Map([["switch\u0000a", new Set([7, 6])]]),
    true,
  );
  assert.deepEqual(open, {
    found: {
      "switch\u0000a": [
        [1, 5],
        [3, 2],
      ],
    },
    added: { "switch\u0000a": [6, 7] },
    counted: true,
  });
  assert.equal(openFor(null, new Map(), false).counted, undefined, "before a count nothing is said to be counted");
  assert.equal(openFor([], new Map(), false).counted, undefined, "nor after one that stopped at its limit");
});

test("the case list has a row per enum value no case names, before the default", () => {
  const box = sw(2, { unnamed: [["MARK", "0x28"]] });
  const rows = tableRows(box, () => 0, "tag", (n) => `and ${n} more`);
  assert.deepEqual(
    rows.map((r) => [r.tag, r.isDefault, r.count]),
    [
      ["0", false, 0],
      ["1", false, 0],
      ["MARK", true, null],
      ["_", true, 0],
    ],
  );
});

test("one row per case type adds up the counts of its cases", () => {
  const box = sw(3, {});
  const shared = { ...box, rows: box.rows.map((r, i) => (i < 3 ? { ...r, type_text: i < 2 ? "Message" : "Meta" } : r)) };
  const rows = tableRows(shared, (r) => r + 1, "type", (n) => `and ${n} more`);
  assert.deepEqual(
    rows.map((r) => [r.tag, r.type, r.count]),
    [
      ["0, 1", "Message", 3],
      ["2", "Meta", 3],
      ["_", "bytes", 4],
    ],
  );
});

test("one row per case type keeps apart types that share a name", () => {
  const box = sw(4, { type_ids: [0, 0, 1, 1, 2] });
  const same = { ...box, rows: box.rows.map((r, i) => (i < 4 ? { ...r, type_text: "Value" } : r)) };
  const rows = tableRows(same, () => 1, "type", (n) => `and ${n} more`);
  assert.deepEqual(
    rows.map((r) => [r.tag, r.type]),
    [
      ["0, 1", "Value"],
      ["2, 3", "Value"],
      ["_", "bytes"],
    ],
  );
});

test("rows with no count go last whichever way the counts are sorted", () => {
  const box = sw(2, { unnamed: [["MARK", "0x28"]] });
  const rows = tableRows(box, (r) => [3, 0, 7][r] ?? 0, "tag", (n) => `and ${n} more`);
  for (const down of [true, false]) {
    assert.equal(arrangeRows(rows, "", { by: "count", down }).at(-1)?.tag, "MARK");
  }
});

test("a strips line keeps what the keys pick apart from the keys", () => {
  assert.deepEqual(caseLineParts({ kind: "group", rows: [0, 1], keys: ["'M.K.'", "'M!K!'", "'M&K!'", "'FLT4'"], nums: [], type: "= 4" }), {
    key: "'M.K.', 'M!K!', 'M&K!', 'FLT4'",
    to: "= 4",
  });
  assert.deepEqual(caseLineParts({ kind: "case", rows: [0], key: "'IHDR'", keyNum: "", type: "IHDR", same: true, added: false }), {
    key: "'IHDR'",
    to: "",
  });
});

test("the case list filters on key or type, and sorts by count most first", () => {
  const box = sw(4, {});
  const counts: RowCounts = (r) => [5, 0, 9, 1, 2][r] ?? 0;
  const rows = tableRows(box, counts, "tag", (n) => `and ${n} more`);
  assert.deepEqual(
    arrangeRows(rows, "t2", { by: "tag", down: false }).map((r) => r.tag),
    ["2"],
  );
  assert.deepEqual(
    arrangeRows(rows, "", { by: "count", down: true }).map((r) => r.tag),
    ["2", "0", "_", "3", "1"],
  );
  // Sorted by key, the default stays last whichever way.
  assert.deepEqual(
    arrangeRows(rows, "", { by: "tag", down: true }).map((r) => r.tag),
    ["3", "2", "1", "0", "_"],
  );
});
