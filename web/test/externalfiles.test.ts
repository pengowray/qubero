// What the contents list says of an HDF5 dataset whose values are in other files.

import { test } from "node:test";
import assert from "node:assert/strict";

import { externalFilesText, FOLDER } from "../src/strings.ts";

test("external files are named as far as the column has room", () => {
  assert.equal(externalFilesText(1, ["L63876_SAP000_B000_S0_P000_bf.raw"]), "external file: L63876_SAP000_B000_S0_P000_bf.raw");
  assert.equal(externalFilesText(2, ["a-first.dat", "b-second.dat"]), "2 external files: a-first.dat, b-second.dat");
  assert.equal(externalFilesText(1200, ["a.raw", "b.raw", "c.raw"]), "1,200 external files: a.raw, b.raw, …");
  assert.equal(externalFilesText(2, ["L63876_SAP000_B000_S0_P000_bf.raw", "L63876_SAP000_B000_S1_P000_bf.raw"]), "2 external files: L63876_SAP000_B000_S0_P000_bf.raw, …");
});

test("a folder of HDF5 files and their external files says so as it opens", () => {
  assert.equal(FOLDER.openedDataset("lofar", FOLDER.kinds.hdf5, "4 files", "343 KB", []), "Opened lofar as an HDF5 file with external files: 4 files, 343 KB.");
});
