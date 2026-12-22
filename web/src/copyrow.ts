/**
 * The inspector's row for a field whose bytes the file has twice: what the
 * other one holds, whether it is the same, and where a click on it goes. What
 * is drawn is worked out here and drawn by the inspector.
 */

import type { FieldCopy } from "./doc.ts";
import { PROPERTIES } from "./strings.ts";

/** One row: `In the JSON   0x09 · differs`, then `Card.SAK`, the link. */
export type CopyRow = {
  readonly label: string;
  /** As the field asked about writes its own value, or empty when there is
   *  nothing to show. */
  readonly value: string;
  readonly result: string;
  readonly differs: boolean;
  /** The link, under the value. */
  readonly link: string;
  /** What follows the link on its line and is not part of it: ` is empty`. */
  readonly after: string;
  readonly tip: string;
  /** Why the two were not compared, when the link does not say it already, or
   *  that the difference is a usual one. */
  readonly why: string | null;
};

/**
 * `tab` is the title of the tab the link leads to, or null when the field is in
 * the tab the reader is in.
 */
export function copyRow(c: FieldCopy, tab: string | null): CopyRow {
  // The core's reason starts with the name of the field that could not be
  // read. Where that is the field the link is to, one line says both.
  const why = c.why ?? null;
  const oneLine = why !== null && c.state === "not_compared" && c.in_json && why.startsWith(c.name);
  return {
    label: PROPERTIES.copy.label(c.in_json),
    value: c.value,
    result:
      !c.in_json && c.part !== undefined && (c.state === "same" || c.state === "differs")
        ? PROPERTIES.copy.resultOfPart(c.state, c.part, c.compared)
        : c.in_json && c.state === "differs" && c.compared !== undefined
          ? PROPERTIES.copy.differsFrom(c.compared)
          : PROPERTIES.copy.result[c.state],
    differs: c.state === "differs",
    link: oneLine ? c.name : PROPERTIES.copy.field(c.name, c.in_json ? c.part : undefined),
    after: oneLine ? why.slice(c.name.length) : "",
    tip: tab === null ? PROPERTIES.copy.goToHere(c.name) : PROPERTIES.copy.goTo(c.name, tab),
    why: oneLine ? null : why,
  };
}

/**
 * Where a field of a stream's contents is: the stream, as the path that opens
 * it as a tab. The field's path runs through it, and everything up to it is in
 * the file. Null for a field of the file. `spaceOf` gives the space the node at
 * a path is in, or null when it has not been read.
 */
export function streamOf(path: readonly number[], spaceOf: (at: readonly number[]) => number | null): number[] | null {
  for (let k = 1; k <= path.length; k++) {
    const space = spaceOf(path.slice(0, k));
    if (space === null) return null;
    if (space !== 0) return path.slice(0, k - 1);
  }
  return null;
}
