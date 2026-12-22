// A file opened by itself that reads less than it would with the other files of
// its folder: what the row above the views says about it, and which files a
// folder has to have for opening it to show more.
//
// Three kinds of file are told apart here: one file of an ADIOS2 BP5 dataset by
// its template, the samples of a LOFAR observation by the file's name, and an
// HDF5 file by the files its datasets have their values in.

import { el } from "./dom.ts";
import { leafOf, lofarHeaderOf, readPicked, type Dropped, type FolderFile } from "./folderzip.ts";
import { DATASET_MEMBER, HDF5_ELSEWHERE, LOFAR_RAW } from "./strings.ts";

/** Datasets with their values in other files, and those files' names as the
 *  HDF5 file spells them, each once. */
export type OtherFiles = { readonly datasets: number; readonly files: readonly string[] };

/** The two ways a dataset can have its values in other files. A virtual
 *  dataset takes them from datasets of other HDF5 files, and is not read. */
export type Hdf5OtherFiles = { readonly external: OtherFiles; readonly virtual: OtherFiles };

/** What a folder has to have. */
export type FolderNeeds = {
  /** Lists of names without their folders. One name of each list is enough. */
  readonly needs: readonly (readonly string[])[];
  /** Which folder to pick, for a reader who picked one without them. */
  readonly pick: string;
};

export type LoneFile = {
  readonly heading: string;
  readonly facts: readonly string[];
  /** The button that opens the folder, where that shows more. */
  readonly open: (FolderNeeds & { readonly title: string }) | null;
};

/**
 * What to say over a file opened by itself, or null for a file with everything
 * it needs. `otherFiles` is asked only of an HDF5 file, since the answer is
 * read from the front of the file.
 */
export async function loneFile(name: string, template: string | null, otherFiles: () => Promise<Hdf5OtherFiles>): Promise<LoneFile | null> {
  const self = [leafOf(name)];
  const h5 = lofarHeaderOf(name);
  if (h5 !== null) {
    return { heading: LOFAR_RAW.heading, facts: [LOFAR_RAW.fact(h5)], open: { title: LOFAR_RAW.openTitle, pick: LOFAR_RAW.pick, needs: [self, [h5]] } };
  }
  if (template === null) return null;
  const fact = DATASET_MEMBER.facts[template];
  if (fact !== undefined) {
    return { heading: DATASET_MEMBER.heading, facts: [fact], open: { title: DATASET_MEMBER.openTitle, pick: DATASET_MEMBER.pick, needs: [self] } };
  }
  if (template !== "hdf5") return null;
  const { external, virtual } = await otherFiles();
  if (external.datasets === 0 && virtual.datasets === 0) return null;
  // The external files last, beside the button, which is for them.
  const facts: string[] = [];
  if (virtual.datasets > 0) facts.push(HDF5_ELSEWHERE.virtual(virtual.datasets, virtual.files));
  if (external.datasets > 0) facts.push(HDF5_ELSEWHERE.external(external.datasets, external.files));
  const count = external.files.length;
  const open = external.datasets === 0 ? null : { title: HDF5_ELSEWHERE.openTitle(count), pick: HDF5_ELSEWHERE.pick(count), needs: [self, external.files.map(leafOf)] };
  return { heading: HDF5_ELSEWHERE.heading, facts, open };
}

/** The first name `needs` asks for that no file of the folder has. */
export function missingFrom(files: readonly Pick<FolderFile, "path">[], needs: FolderNeeds["needs"]): string | undefined {
  const leaves = new Set(files.map((f) => leafOf(f.path)));
  return needs.find((names) => !names.some((name) => leaves.has(name)))?.[0];
}

/** What the row has in it, in order. */
export function loneFileRow(lone: LoneFile, onOpen: (needs: FolderNeeds) => void): HTMLElement[] {
  const facts = lone.facts.map((textContent) => el("span", { textContent }));
  const row: HTMLElement[] = [el("div", { className: "dumpbar-facts" }, el("strong", { textContent: lone.heading }), ...facts)];
  const { open } = lone;
  if (open !== null) {
    const button = el("button", { type: "button", className: "dumpbar-open", textContent: DATASET_MEMBER.open, title: open.title });
    button.addEventListener("click", () => onOpen(open));
    row.push(button);
  }
  return row;
}

/** Show the system's folder picker. `then` is not called when the reader closes
 *  it without picking, or picks a folder with no files. */
export function chooseFolder(then: (picked: Dropped) => void): void {
  const input = el("input", { type: "file" });
  input.setAttribute("webkitdirectory", "");
  input.addEventListener("change", () => {
    if (input.files !== null && input.files.length > 0) then(readPicked(input.files));
  });
  input.click();
}
