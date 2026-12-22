// The Parquet page panel's rows about the column, from what the core hands
// over: a row for each thing the file says, and none for what it does not.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { PageInfo } from "../src/doc.ts";
import { columnRows, rowsNote, valuesHead } from "../src/pagepanel.ts";

/** The first page of `midpointMjdTai` in a Rubin DiaSource catalog. */
function info(over: Partial<PageInfo> = {}): PageInfo {
  return {
    kind: "page",
    column: "midpointMjdTai",
    unit: "d",
    description: "Effective mid-visit time for this diaSource.",
    shape: "",
    packed: 331,
    decoded: 326,
    steps: [],
    element_type: "f64",
    values: ["60623.1"],
    total: 40,
    rows: [],
    row_total: 0,
    row_continues: false,
    indices: [],
    problem: "",
    ...over,
  };
}

test("a column has a row for its name, unit and description", () => {
  assert.deepEqual(columnRows(info()), [
    { label: "Name", text: "midpointMjdTai" },
    { label: "Unit", text: "d" },
    { label: "Description", text: "Effective mid-visit time for this diaSource." },
  ]);
});

test("a column the file says nothing about has its name alone", () => {
  assert.deepEqual(columnRows(info({ unit: "", description: "" })), [{ label: "Name", text: "midpointMjdTai" }]);
  assert.deepEqual(columnRows(info({ column: "", unit: "", description: "" })), []);
});

test("the values are headed with their type", () => {
  // The heading is in capitals, which would change a unit such as nJy.
  assert.equal(valuesHead(info()), "First values, as f64");
  const indices = { element_type: "dictionary index", values: ["0", "1"] };
  assert.equal(valuesHead(info({ ...indices, total: 40 })), "Dictionary indices of the first 2 values");
  assert.equal(valuesHead(info({ ...indices, total: 2 })), "Dictionary indices of the values");
});

test("a column of arrays has a row for the shape of one", () => {
  assert.deepEqual(columnRows(info({ column: "cov", unit: "", shape: "(3, 3)", description: "Covariance." })), [
    { label: "Name", text: "cov" },
    { label: "Shape", text: "(3, 3)" },
    { label: "Description", text: "Covariance." },
  ]);
});

test("rows are headed as rows, with the type of the values in them", () => {
  const lists = { values: [], rows: ["[1, 2]", "[3, 4]"], row_total: 2 };
  assert.equal(valuesHead(info(lists)), "First rows, each a list of f64 values");
  assert.equal(valuesHead(info({ ...lists, shape: "(1, 2)" })), "First rows, each an array of f64 values");
  assert.equal(valuesHead(info({ ...lists, element_type: "dictionary index" })), "First rows, each a list of dictionary indices");
});

test("the note under the rows says how many there are when some are left out", () => {
  const lists = { values: [], rows: ["[1, 2]", "[3, 4]"] };
  assert.equal(rowsNote(info({ ...lists, row_total: 2 })), "");
  assert.equal(rowsNote(info({ ...lists, row_total: 4096 })), "Showing the first 2 of 4,096 rows in this page.");
  assert.equal(rowsNote(info({ ...lists, row_total: 2, row_continues: true })), "The first row starts in an earlier page.");
});
