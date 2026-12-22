// The Parquet page panel's rows about the column, from what the core hands
// over: a row for each thing the file says, and none for what it does not.

import { test } from "node:test";
import assert from "node:assert/strict";

import type { PageInfo } from "../src/doc.ts";
import { columnRows, valuesHead } from "../src/pagepanel.ts";

/** The first page of `midpointMjdTai` in a Rubin DiaSource catalog. */
function info(over: Partial<PageInfo> = {}): PageInfo {
  return {
    kind: "page",
    column: "midpointMjdTai",
    unit: "d",
    description: "Effective mid-visit time for this diaSource.",
    packed: 331,
    decoded: 326,
    steps: [],
    element_type: "f64",
    values: ["60623.1"],
    total: 40,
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

test("the values are headed with their type and unit", () => {
  assert.equal(valuesHead(info()), "First values, as f64, unit d");
  assert.equal(valuesHead(info({ unit: "" })), "First values, as f64");
  // An index into the dictionary is not a value of the column, so it has no
  // unit.
  assert.equal(valuesHead(info({ element_type: "dictionary index" })), "First dictionary indices");
});
