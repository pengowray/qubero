// What the contents list says of an HDF5 dataset whose values are in other files.

import { test } from "node:test";
import assert from "node:assert/strict";

import { DATASET_MEMBER, externalFilesText, FOLDER, HDF5_EXTERNAL } from "../src/strings.ts";

test("external files are named as far as the column has room", () => {
  assert.equal(externalFilesText(1, ["L63876_SAP000_B000_S0_P000_bf.raw"]), "external file: L63876_SAP000_B000_S0_P000_bf.raw");
  assert.equal(externalFilesText(2, ["a-first.dat", "b-second.dat"]), "2 external files: a-first.dat, b-second.dat");
  assert.equal(externalFilesText(1200, ["a.raw", "b.raw", "c.raw"]), "1,200 external files: a.raw, b.raw, …");
  assert.equal(externalFilesText(2, ["L63876_SAP000_B000_S0_P000_bf.raw", "L63876_SAP000_B000_S1_P000_bf.raw"]), "2 external files: L63876_SAP000_B000_S0_P000_bf.raw, …");
});

test("a folder of HDF5 files and their external files says so as it opens", () => {
  assert.equal(FOLDER.openedDataset("lofar", FOLDER.kinds.hdf5, "4 files", "343 KB", []), "Opened lofar as an HDF5 file with external files: 4 files, 343 KB.");
});

test("the row over an HDF5 file opened alone lists up to three external files", () => {
  const fact = (...files: string[]): string => HDF5_EXTERNAL.fact(files);
  assert.equal(HDF5_EXTERNAL.heading(1), "HDF5 file with an external file");
  assert.equal(fact("a.raw"), "The values of one or more datasets are stored in a.raw.");
  assert.equal(HDF5_EXTERNAL.heading(2), "HDF5 file with 2 external files");
  assert.equal(fact("a.raw", "b.raw"), "The values of one or more datasets are stored in a.raw and b.raw.");
  assert.equal(fact("a.raw", "b.raw", "c.raw"), "The values of one or more datasets are stored in a.raw, b.raw and c.raw.");
  assert.equal(fact("a.raw", "b.raw", "c.raw", "d.raw"), "The values of one or more datasets are stored in a.raw, b.raw and 2 more files.");
});

test("a picked folder without a file it needs is told which files to look for", () => {
  assert.equal(
    DATASET_MEMBER.wrongFolder("run", "scan.h5", HDF5_EXTERNAL.pick(2)),
    'File not found in the folder "run": scan.h5. Pick the folder that has both the .h5 file and its external files.',
  );
});
