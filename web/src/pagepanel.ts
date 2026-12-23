// A page of a Parquet column chunk, read the whole way. What the hex view shows
// under a page is packed bytes, and the values are nowhere in the file as they
// stand, so this is the reading laid out: the codec, each list of levels, the
// encoding, and the values at the end of it. The order of the steps is real
// information: a DATA_PAGE_V2 keeps its levels in front of the packed part and
// reads them before the codec, and a v1 page reads them after. Nothing here
// can be clicked through to, because none of these values are in the file.
//
// A page that points into the column chunk's dictionary page has the first
// indices and then what they stand for. A column whose rows are lists has its
// first rows in place of its first values.

import type { PageStep, PageInfo } from "./doc.ts";
import { countText } from "./strings.ts";
import { bytesChange, firstRows, firstValues, line, problemLine, stepList, valuesRow, type StepRow } from "./steplist.ts";

/** How many values came out, for the note beside the heading. */
export function pageNote(info: PageInfo): string {
  if (info.total === 0) return "";
  return countText(info.total, "value");
}

/**
 * What one step did. A step that produced bytes says how many went in and how
 * many came out; one that produced values says how many in its note.
 * BYTE_STREAM_SPLIT does both, putting bytes back together and then reading
 * them, so both are shown.
 */
function stepText(step: PageStep): string {
  if (step.skipped) return "not applied to this page (is_compressed = false)";
  const parts: string[] = [];
  if (step.out_bytes > 0) parts.push(bytesChange(step.in_bytes, step.out_bytes));
  if (step.note !== "") parts.push(step.note);
  return parts.length > 0 ? parts.join(", ") : `${step.in_bytes.toLocaleString()} bytes`;
}

/**
 * What the file says the column is: its name, the unit and description a
 * writer such as pyarrow or astropy keeps in the footer, and the dimensions of
 * the array in each row where Rubin's Butler gives them. A row for each one the
 * file has.
 */
export function columnRows(info: PageInfo): StepRow[] {
  const rows: StepRow[] = [
    { label: "Name", text: info.column },
    { label: "Unit", text: info.unit },
    { label: "Shape", text: info.shape },
    { label: "Description", text: info.description },
  ];
  return rows.filter((r) => r.text !== "");
}

/** What the core calls the values of a page that only points into the
 *  dictionary page, where it could not look them up. */
const DICTIONARY_INDEX = "dictionary index";

/** The heading over the indices a page stores in place of its values. "Indices
 *  of the first 32 values" could also mean the first 32 the dictionary has. */
function indicesHead(info: PageInfo, shown: number): string {
  return shown < info.total ? `First ${shown.toLocaleString()} dictionary indices in this page` : "Dictionary indices in this page";
}

/**
 * The heading over the first values or rows. Indices into the dictionary page
 * are not the column's values, and a heading saying "as dictionary index" would read as
 * a type. The unit is in the rows about the column and not here: the heading is
 * in capitals, and `nJy` in capitals is not a unit.
 */
export function valuesHead(info: PageInfo): string {
  const indices = info.element_type === DICTIONARY_INDEX;
  if (info.rows.length > 0) {
    if (indices) return "First rows, as dictionary indices";
    // "First rows" alone could be the rows of one matrix, since each is one.
    const size = info.shape.replace(/[()\s]/g, "").split(",").filter((n) => n !== "").join(" \u00d7 ");
    return `First rows (${size === "" ? "lists" : `${size} arrays`} of ${info.element_type})`;
  }
  return indices ? indicesHead(info, info.values.length) : `First values, as ${info.element_type}`;
}

/**
 * The line under the first rows: how many of how many, and that the first list
 * is the rest of one that began in the page before. "" when neither needs
 * saying.
 */
export function rowsNote(info: PageInfo): string {
  const parts: string[] = [];
  if (info.rows.length < info.row_total) {
    parts.push(`Showing the first ${info.rows.length.toLocaleString()} of ${info.row_total.toLocaleString()} rows in this page.`);
  }
  if (info.row_continues) parts.push("The first row continues from an earlier page.");
  return parts.join(" ");
}

/**
 * The whole panel: the column, the sizes, the steps in the order they were
 * done, and the first values.
 *
 * A page that would not read still gets a panel: the steps done before the
 * one that stopped it are how a reader tells an unusual file from a gap in
 * this program.
 */
export function pageBody(info: PageInfo): DocumentFragment {
  const frag = document.createDocumentFragment();
  frag.append(stepList("Column", columnRows(info), "is-facts"));

  const packed = `${info.packed.toLocaleString()} bytes in the file`;
  const unpacked =
    info.decoded > 0 && info.decoded !== info.packed
      ? `, ${info.decoded.toLocaleString()} bytes unpacked`
      : "";
  frag.append(line("insp-qcount", packed + unpacked));

  const rows = info.steps.map((s) => ({ label: s.what, text: stepText(s) }));
  // Stacked, since `repetition levels` and `RLE_DICTIONARY` are wider than the
  // column labels otherwise get, and were drawn over the text beside them.
  frag.append(stepList("Steps, in the order they were done", rows, "is-stacked"));

  if (info.problem !== "") {
    frag.append(problemLine(info.problem));
    return frag;
  }

  frag.append(valuesRow(indicesHead(info, info.indices.length), info.indices));
  if (info.rows.length > 0) {
    frag.append(firstRows(valuesHead(info), info.rows, rowsNote(info)));
    return frag;
  }
  // The heading over indices says how many there are of.
  if (info.element_type === DICTIONARY_INDEX) frag.append(valuesRow(valuesHead(info), info.values));
  else frag.append(firstValues(valuesHead(info), info.values, info.total, "values"));
  return frag;
}
