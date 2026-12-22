import test from "node:test";
import assert from "node:assert/strict";
import { loneFile, missingFrom, type Hdf5OtherFiles } from "../src/lonefile.ts";
import { DATASET_MEMBER, HDF5_ELSEWHERE } from "../src/strings.ts";

const none = { datasets: 0, files: [] };
const never = (): Promise<Hdf5OtherFiles> => Promise.reject(new Error("the file was read"));
const has = (found: Partial<Hdf5OtherFiles>) => (): Promise<Hdf5OtherFiles> => Promise.resolve({ external: none, virtual: none, ...found });

test("a file with everything it needs has no row, and only an HDF5 file is read to tell", async () => {
  assert.equal(await loneFile("a.png", "png", never), null);
  assert.equal(await loneFile("a.bin", null, never), null);
  assert.equal(await loneFile("a.h5", "hdf5", has({})), null);
});

test("a LOFAR .raw file and one file of a BP5 dataset say what they need", async () => {
  const raw = await loneFile("L1_SAP000_bf.raw", null, never);
  assert.match(raw!.facts[0]!, /L1_SAP000_bf\.h5/);
  assert.deepEqual(raw!.open!.needs, [["L1_SAP000_bf.raw"], ["L1_SAP000_bf.h5"]]);
  const md = await loneFile("md.0", "adiosbp5md", never);
  assert.equal(md!.heading, DATASET_MEMBER.heading);
  assert.deepEqual(md!.open!.needs, [["md.0"]]);
});

test("external files are asked for by name, without their folders", async () => {
  const lone = await loneFile("scan.h5", "hdf5", has({ external: { datasets: 1, files: ["raw/a.dat", "b.dat"] } }));
  assert.deepEqual(lone!.facts, ["1 dataset has its values in 2 external files: raw/a.dat and b.dat."]);
  assert.deepEqual(lone!.open!.needs, [["scan.h5"], ["a.dat", "b.dat"]]);
});

test("a virtual dataset has no button, since its folder does not open as one file", async () => {
  const found = { datasets: 1, files: ["part-0.h5"] };
  const lone = await loneFile("v.h5", "hdf5", has({ virtual: found }));
  assert.equal(lone!.open, null);
  const both = await loneFile("v.h5", "hdf5", has({ virtual: found, external: { datasets: 1, files: ["a.raw"] } }));
  assert.deepEqual(both!.facts, [
    "Qubero can't assemble the virtual dataset from its source file, part-0.h5.",
    "1 dataset has its values in the external file a.raw.",
  ]);
  assert.notEqual(both!.open, null);
});

test("the counts and names of a row over an HDF5 file", () => {
  const { external, virtual } = HDF5_ELSEWHERE;
  const parts = (n: number): string[] => Array.from({ length: n }, (_, i) => `part-${i}.h5`);
  assert.equal(external(3, parts(5)), "3 datasets have their values in 5 external files: part-0.h5, part-1.h5 and 3 more.");
  assert.equal(virtual(2, parts(3)), "Qubero can't assemble the 2 virtual datasets from their 3 source files: part-0.h5, part-1.h5 and part-2.h5.");
  assert.equal(virtual(1, parts(1200)), "Qubero can't assemble the virtual dataset from its 1,200 source files: part-0.h5, part-1.h5 and 1,198 more.");
  assert.equal(virtual(1, ["part-%b.h5"]), "Qubero can't assemble the virtual dataset from its source files: part-%b.h5.");
});

test("a picked folder without a file it needs is told which files to look for", () => {
  const files = [{ path: "run/scan.h5" }, { path: "run/raw/b.dat" }];
  assert.equal(missingFrom(files, [["scan.h5"], ["a.dat", "b.dat"]]), undefined);
  assert.equal(missingFrom(files, [["scan.h5"], ["a.dat"]]), "a.dat");
  assert.equal(
    DATASET_MEMBER.wrongFolder("run", "scan.h5", HDF5_ELSEWHERE.pick(2)),
    'File not found in the folder "run": scan.h5. Pick the folder that has both the .h5 file and its external files.',
  );
});
