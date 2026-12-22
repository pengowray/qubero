// A table's columns come from whatever the file happened to say, so the parts
// that name them and count them are the parts worth pinning down: a column
// named wrong puts one field's values under another field's heading, and a
// time column with too few decimals prints the same instant for forty-four
// thousand rows.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { TableShape, TemplateNode } from "../src/doc.ts";
import {
  canTurn,
  cellOf,
  columnNameOf,
  FIT_MAX,
  FIT_MIN,
  fitCell,
  fitOf,
  flatFields,
  flatNames,
  indexOnly,
  indexWidth,
  plainIndexes,
  rowCount,
  rowNameOf,
  rowRange,
  shapeColumns,
  spanOf,
  startsTurned,
  ACROSS_MAX,
  canDrawAcross,
  timeWidth,
  TURN_MAX,
  turnsByDefault,
  uniformColumns,
} from "../src/tableplan.ts";
import { PROBLEMS } from "../src/strings.ts";
import { columnTimeText, timeColumn } from "../src/timetext.ts";

/** A node as the core sends one, with the few fields this file reads set and
 *  the rest at something harmless. */
function node(o: Partial<TemplateNode> & { name: string }): TemplateNode {
  return {
    path: [],
    type: "u8",
    offset_bits: 0,
    size_bits: 8,
    value: "",
    edit_text: "",
    kind: "uint",
    problems_within: [0, 0],
    child_count: 0,
    composite: false,
    list: false,
    editable: false,
    inline: false,
    value_bytes: 1,
    value_offset_bits: 0,
    read_at: null,
    read_as: null,
    consumed_by: null,
    locates: false,
    machinery: null,
    contents: false,
    framed: false,
    space: 0,
    refused: null,
    decoded: false,
    space_root: false,
    joined: false,
    lsb_first: false,
    absent: false,
    line: null,
    line_declared: false,
    ...o,
  };
}

function shape(o: Partial<TableShape> = {}): TableShape {
  return { columns: null, names: [], units: [], column_word: null, titles: [], groups: null, row_word: null, rate: null, facts: [], cells: null, ...o };
}

test("elements are grouped into rows by the column count", () => {
  assert.deepEqual(rowRange(0, 2, 10), { from: 0, to: 2 });
  assert.deepEqual(rowRange(3, 2, 10), { from: 6, to: 8 });
  assert.equal(rowCount(10, 2), 5);
  assert.equal(rowCount(10, 1), 10);
});

test("a list that does not divide evenly ends in a short row rather than past its end", () => {
  assert.equal(rowCount(7, 2), 4);
  assert.deepEqual(rowRange(3, 2, 7), { from: 6, to: 7 });
});

test("names are used when there are as many of them as columns", () => {
  const s = shape({ names: ["left", "right"], units: ["", ""], column_word: "channel" });
  assert.deepEqual(shapeColumns(s, 2), [
    { name: "left", unit: "" },
    { name: "right", unit: "" },
  ]);
});

test("names that do not fit the row are dropped for numbers", () => {
  // Two names and six channels means the file disagrees with the template.
  // Numbering says nothing untrue; `left` over channel 2 would.
  const s = shape({ names: ["left", "right"], column_word: "channel" });
  assert.deepEqual(
    shapeColumns(s, 3).map((c) => c.name),
    ["channel 0", "channel 1", "channel 2"],
  );
});

test("columns in groups are named by their group, with the group written out on hover", () => {
  // A filterbank with two IFs of three channels: IF 0's channels, then IF 1's.
  // Both are numbered from 0, as the table's title numbers its lists.
  const s = shape({ column_word: "channel", groups: { count: 2, word: "IF", spelled: "Intermediate frequency (IF)", names: [] } });
  const columns = shapeColumns(s, 6);
  assert.deepEqual(columns.map((c) => c.name), ["IF 0 channel 0", "IF 0 channel 1", "IF 0 channel 2", "IF 1 channel 0", "IF 1 channel 1", "IF 1 channel 2"]);
  assert.equal(columns[4]?.title, "Intermediate frequency (IF) [1] (of 2), channel [1] (of 3)");
  // In the header and the hover, as in the title, a count has its thousands
  // separators and an index does not: 45,056 channels to an IF.
  const wide = shapeColumns(shape({ column_word: "channel", groups: { count: 4, word: "IF", spelled: "Intermediate frequency (IF)", names: [] } }), 180_224);
  assert.equal(wide[1]?.title, `Intermediate frequency (IF) [0] (of 4), channel [1] (of ${(45_056).toLocaleString()})`);
  assert.equal(wide[45_056 + 12_345]?.name, "IF 1 channel 12345");
  assert.equal(wide[45_056 + 12_345]?.title, `Intermediate frequency (IF) [1] (of 4), channel [12345] (of ${(45_056).toLocaleString()})`);
  // One group, or groups that do not divide the row, and the columns are
  // channels alone.
  const one = shape({ column_word: "channel", groups: { count: 1, word: "pol", spelled: "Polarisation", names: [] } });
  assert.deepEqual(shapeColumns(one, 2).map((c) => c.name), ["channel 0", "channel 1"]);
  assert.deepEqual(shapeColumns(s, 5).map((c) => c.name)[4], "channel 4");
  assert.equal(shapeColumns(s, 1_001)[1_000]?.name, "channel 1000");
});

test("groups the file names are called by those names, with the number kept on hover", () => {
  // A PSRFITS file with POL_TYPE = 'AABBCRCI': four products of three channels.
  const groups = { count: 4, word: "pol", spelled: "Polarisation", names: ["AA", "BB", "CR", "CI"] };
  const columns = shapeColumns(shape({ column_word: "channel", groups }), 12);
  assert.deepEqual(columns.slice(5, 8).map((c) => c.name), ["BB channel 2", "CR channel 0", "CR channel 1"]);
  assert.equal(columns[7]?.title, "Polarisation product CR [2] (of 4), channel [1] (of 3)");
  // Names that are not one for each group are not used.
  const short = shapeColumns(shape({ column_word: "channel", groups: { ...groups, names: ["AA", "BB"] } }), 12);
  assert.equal(short[7]?.name, "pol 2 channel 1");
});

test("named columns carry what their shorthand means for the hover", () => {
  const s = shape({ names: ["pol 0 real", "pol 0 imaginary"], titles: ["Polarisation [0] (of 2), real part", "Polarisation [0] (of 2), imaginary part"] });
  assert.equal(shapeColumns(s, 2)[1]?.title, "Polarisation [0] (of 2), imaginary part");
});

test("a shape with no word for a column still names its columns", () => {
  assert.deepEqual(
    shapeColumns(shape(), 2).map((c) => c.name),
    ["column 0", "column 1"],
  );
});

test("units ride along with the names, and only when they fit", () => {
  assert.deepEqual(shapeColumns(shape({ names: ["f"], units: ["Hz"] }), 1), [{ name: "f", unit: "Hz" }]);
  assert.deepEqual(shapeColumns(shape({ names: ["f"], units: ["Hz", "dB"] }), 1), [{ name: "f", unit: "" }]);
});

test("an element named by the file keeps the name and drops the index", () => {
  assert.equal(columnNameOf("[0] NAME"), "NAME");
  assert.equal(columnNameOf("[12] BIRTH DATE"), "BIRTH DATE");
  // Nothing but an index is still what the column has to be called.
  assert.equal(columnNameOf("[3]"), "[3]");
  assert.equal(columnNameOf("deleted"), "deleted");
});

test("a nested list is expanded one level into the row", () => {
  const values = node({ name: "values", list: true, composite: true, child_count: 2 });
  const record = [node({ name: "deleted" }), values];
  const inner = [node({ name: "[0] NAME" }), node({ name: "[1] AGE" })];
  const flat = flatFields(record, (child) => (child === values ? inner : null));
  assert.deepEqual(flatNames(flat ?? []), ["deleted", "NAME", "AGE"]);
});

test("a nested list still being read makes the whole row wait", () => {
  const values = node({ name: "values", list: true, composite: true, child_count: 2 });
  assert.equal(flatFields([values], () => null), null);
});

test("an empty nested list is a cell rather than nothing", () => {
  const values = node({ name: "values", list: true, composite: true, child_count: 0 });
  const flat = flatFields([node({ name: "deleted" }), values], () => null);
  assert.deepEqual(flatNames(flat ?? []), ["deleted", "values"]);
});

test("the same names in the same order are a table", () => {
  assert.deepEqual(uniformColumns([["a", "b"], ["a", "b"]]), ["a", "b"]);
});

test("elements that disagree are not a table", () => {
  assert.equal(uniformColumns([["a", "b"], ["a", "c"]]), null);
  assert.equal(uniformColumns([["a", "b"], ["a", "b", "c"]]), null);
});

test("one column is a list, and one element is not enough to see a pattern in", () => {
  assert.equal(uniformColumns([["a"], ["a"]]), null);
  assert.equal(uniformColumns([["a", "b"]]), null);
  assert.equal(uniformColumns([]), null);
});

test("a cell says the value, and a field of fields says how many", () => {
  assert.deepEqual(cellOf(node({ name: "age", value: "37" })), { text: "37", kind: "uint" });
  assert.deepEqual(
    cellOf(node({ name: "values", composite: true, list: true, child_count: 4, kind: "composite" })),
    { text: "4 items", kind: "composite" },
  );
});

test("a cell carries what is wrong with its value, so the table can mark it", () => {
  const bad = cellOf(node({ name: "sample", value: "NaN", kind: "float", problem: { tier: "undefined", text: "Not a number (quiet NaN)" } }));
  assert.deepEqual(bad, { text: "NaN", kind: "float", problem: { tier: "undefined", text: "Not a number (quiet NaN)" } });
  // A field with nothing wrong carries no key at all, which is what the rest
  // of the view tests for.
  assert.equal("problem" in cellOf(node({ name: "age", value: "37" })), false);
});

test("a column heading counts both tiers, and says so far while rows are unread", () => {
  assert.equal(PROBLEMS.column(2, 0, false), "\u00b7 2 invalid");
  assert.equal(PROBLEMS.column(0, 5, false), "\u00b7 5 unrecognised");
  assert.equal(PROBLEMS.column(2, 5, false), "\u00b7 2 invalid, 5 unrecognised");
  assert.equal(PROBLEMS.column(2, 0, true), "\u00b7 2 invalid so far");
  // Nothing wrong is nothing on the heading, not a zero.
  assert.equal(PROBLEMS.column(0, 0, true), "");
  assert.equal(PROBLEMS.column(1234, 0, false), "\u00b7 1,234 invalid");
});

test("a column starts as wide as its heading and only ever widens, up to the cap", () => {
  let fit = fitOf("f");
  assert.equal(fit.width, FIT_MIN);
  fit = fitCell(fit, { text: "12345678", kind: "int" });
  assert.equal(fit.width, 8);
  // A shorter value leaves the column where it is: a settled table does not
  // shift under a scroll.
  assert.equal(fitCell(fit, { text: "1", kind: "int" }).width, 8);
  assert.equal(fitCell(fit, { text: "x".repeat(200), kind: "str" }).width, FIT_MAX);
  assert.equal(fitOf("a heading longer than any cap allows for a column").width, FIT_MAX);
});

test("the side a column sits on is decided by its first value and kept", () => {
  const blank = fitOf("v");
  assert.equal(blank.numeric, null);
  const numbers = fitCell(blank, { text: "-3708", kind: "int" });
  assert.equal(numbers.numeric, true);
  assert.equal(fitCell(numbers, { text: "abc", kind: "str" }).numeric, true);
  const text = fitCell(blank, { text: "NAME", kind: "str" });
  assert.equal(text.numeric, false);
  assert.equal(fitCell(text, { text: "7", kind: "uint" }).numeric, false);
  // Nothing changed, so the same fit comes back and the caller can tell.
  assert.equal(fitCell(numbers, { text: "1", kind: "int" }), numbers);
  assert.equal(fitCell(blank, undefined), blank);
});

test("the row number and time columns are as wide as their last row", () => {
  assert.equal(indexWidth(400), 3);
  assert.equal(indexWidth(26_000_000), "25,999,999".length);
  assert.equal(indexWidth(0), 3);
  // The heading is the floor: at 8 kHz the last of 400 rows is `49.88` ms.
  assert.equal(timeWidth(400, 8000), "time (ms)".length);
  assert.equal(timeWidth(26_000_000, 44100), columnTimeText(25_999_999, timeColumn(26_000_000, 44100)).length);
});

// ----- which way round a table is drawn -----

/** `n` columns called by their places, as a list of lists has them. */
function places(n: number): { name: string; unit: string }[] {
  return Array.from({ length: n }, (_, i) => ({ name: `[${i}]`, unit: "" }));
}

test("a row is named by what follows its index", () => {
  assert.equal(rowNameOf("[0] /'Measured Data'/'Phase sweep'"), "/'Measured Data'/'Phase sweep'");
  assert.equal(rowNameOf("[12]"), undefined);
  assert.equal(rowNameOf("samples"), undefined);
});

test("a cell's span is where its field is stored", () => {
  assert.deepEqual(spanOf(node({ name: "[3]", path: [4, 3], offset_bits: 96, size_bits: 32 })), { offsetBits: 96, sizeBits: 32, path: [4, 3] });
});

test("columns are places only when every one of them is", () => {
  assert.equal(indexOnly(places(3)), true);
  assert.equal(indexOnly([...places(2), { name: "NAME", unit: "" }]), false);
  assert.equal(indexOnly([{ name: "[0]", unit: "V" }]), false);
  assert.equal(indexOnly([]), false);
});

test("columns that are only places are called by the number alone", () => {
  const plain = plainIndexes(places(3));
  assert.deepEqual(plain.columns.map((c) => c.name), ["0", "1", "2"]);
  assert.equal(plain.indexColumns, true);
});

test("the brackets stay where they still tell a place from a name", () => {
  const mixed = [...places(2), { name: "NAME", unit: "" }];
  const kept = plainIndexes(mixed);
  assert.deepEqual(kept.columns.map((c) => c.name), ["[0]", "[1]", "NAME"]);
  assert.equal(kept.indexColumns, false);
});

test("two channels of five hundred values arrive turned", () => {
  assert.equal(turnsByDefault({ count: 2, ...plainIndexes(places(500)) }), true);
});

test("a table stays the way the file has it unless all three hold", () => {
  // Named columns are different facts about one thing, and read across.
  const named = Array.from({ length: 500 }, (_, i) => ({ name: `field ${i}`, unit: "" }));
  assert.equal(turnsByDefault({ count: 2, ...plainIndexes(named) }), false);
  // A few columns fit across the tab as they are.
  assert.equal(turnsByDefault({ count: 2, ...plainIndexes(places(12)) }), false);
  // A matrix has no better way up.
  assert.equal(turnsByDefault({ count: 400, ...plainIndexes(places(500)) }), false);
  // Too many records to give a column each.
  assert.equal(turnsByDefault({ count: TURN_MAX + 1, ...plainIndexes(places(5000)) }), false);
});

test("a table too wide to draw across arrives turned whatever was chosen before", () => {
  // A filterbank of 45,056 channels and 4 IFs, 3 time samples long.
  const wide = { count: 3, indexColumns: false, columns: { length: 180_224 } };
  assert.equal(canDrawAcross(wide.columns.length), false);
  assert.equal(canDrawAcross(ACROSS_MAX), true);
  assert.equal(turnsByDefault(wide), true);
  assert.equal(startsTurned(wide, "0"), true);
  // Too long to turn as well: drawn across, the way it always was.
  assert.equal(startsTurned({ ...wide, count: TURN_MAX + 1 }, null), false);
});

test("only a table short enough can be turned", () => {
  assert.equal(canTurn(0), false);
  assert.equal(canTurn(TURN_MAX), true);
  assert.equal(canTurn(TURN_MAX + 1), false);
});

test("the reader's choice is kept for the tables that arrive turned and no others", () => {
  const strip = { count: 2, ...plainIndexes(places(500)) };
  const records = { count: 6, ...plainIndexes([{ name: "ITEM", unit: "" }, { name: "TOTAL", unit: "" }]) };
  assert.equal(startsTurned(strip, null), true);
  assert.equal(startsTurned(strip, "1"), true);
  assert.equal(startsTurned(strip, "0"), false);
  assert.equal(startsTurned(records, "1"), false);
  assert.equal(startsTurned(records, null), false);
});

test("a fact's note follows its value, and a fact without one is unchanged", async () => {
  const { factShown } = await import("../src/tablebar.ts");
  const npol = { label: "NPOL", path: [], value: "4", unit: "" };
  assert.equal(factShown({ ...npol, note: "2 pols, each real and imaginary" }), "4 (2 pols, each real and imaginary)");
  assert.equal(factShown({ ...npol, note: "" }), "4");
  assert.equal(factShown(npol), "4");
  assert.equal(factShown({ label: "TBIN", path: [], value: "6.4E-05", unit: "s", note: "" }), "64 µs");
});

test("a cell whose bytes cannot be read is ?? and not an invalid value", () => {
  const cell = cellOf(node({ name: "[3]", kind: "bytes", unread: { bits: 8, of: 8, state: "unknown", why: "because" } }));
  assert.deepEqual(cell, { text: "??", kind: "note", unread: "1 byte unknown\nbecause" });
});
