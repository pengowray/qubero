// What a row says a field holds, in the listing and in a structure of the hex
// view shown as one row per field.
//
// The chip beside the bytes says the same of the field, except that a chip has
// less room. Two kinds of field need the document to be asked:
//
// A structure that reads on one line, such as a wasm instruction, has that line
// on its chip (`local.get 0`). The row has it too, where it would otherwise only
// count the fields. So does a structure whose format says which fields its line
// is made of, whether or not it has a chip: a Parquet column chunk has a chip
// for each of its pages, and its row has the column's unit and description.
//
// A signature can be read twice. Each directory entry of a ZIP reads its file's
// header again, where the signature is only the four bytes the template looks
// for. The record itself reads those bytes as `local file`, which is what the
// chip says, so the row says it as well.

import { withWorth } from "./chipfit.ts";
import { valueIsOwn } from "./composite.ts";
import type { Doc, TemplateNode } from "./doc.ts";
import { positionValue } from "./format.ts";
import { childWord, countText, refusedText } from "./strings.ts";
import { unreadText } from "./unreadable.ts";

type Source = Pick<Doc, "space" | "spans" | "locate" | "templateNode">;

/** The most fields asked for at the start of a structure to find its own. */
const SPANS = 4;

const samePath = (a: readonly number[], b: readonly number[]): boolean => a.length === b.length && a.every((n, i) => b[i] === n);

/** An answer of the document's that is still on its way. */
const WAIT = Symbol("wait");
type Answer = string | null | typeof WAIT;

/** What the chip of a structure says after its name, where it reads on one
 *  line. Null for any other structure. */
function lineOf(doc: Source, n: TemplateNode): Answer {
  if (n.line === null || n.line === "" || n.list || n.size_bits === 0 || n.space !== doc.space) return null;
  const r = doc.spans(n.offset_bits, n.offset_bits + n.size_bits, SPANS);
  if (r.status !== "ok") return r.status === "error" ? null : WAIT;
  const s = r.node.find((x) => samePath(x.path, n.path));
  return s === undefined || s.line === null || s.line === "" ? null : withWorth(s.line, s);
}

/** The line the format declares for a structure. Null where it declares none,
 *  and where the fields the line is made of are not in this file.
 *
 *  An element is often labelled with the field its line starts with. The label
 *  is on the row already, so the row of `[1] MTrk` says `18 events` and not
 *  `MTrk · 18 events`. */
function declaredLine(n: TemplateNode): string | null {
  if (!n.line_declared || n.line === null || n.line === "") return null;
  const label = n.name.slice(n.name.indexOf("] ") + 2);
  const said = `${label} \u00b7 `;
  return n.name.startsWith("[") && n.name.includes("] ") && n.line.startsWith(said) ? n.line.slice(said.length) : n.line;
}

/** The value another field has for the bytes of a signature, where the hex view
 *  names the bytes by that field and it has a word for the value. */
function namedElsewhere(doc: Source, n: TemplateNode): Answer {
  if (n.kind !== "magic" || n.problem !== undefined || n.space !== doc.space) return null;
  const at = doc.locate(n.offset_bits);
  if (at.status !== "ok") return at.status === "error" ? null : WAIT;
  if (samePath(at.node, n.path)) return null;
  const r = doc.templateNode(at.node);
  if (r.status !== "ok") return r.status === "error" ? null : WAIT;
  const by = r.node;
  return by.kind === "enum" && by.problem === undefined && by.offset_bits === n.offset_bits && by.size_bits === n.size_bits ? by.value : null;
}

/** What a row says, and whether it will say something else once an answer the
 *  document is still working on is in. */
export type RowValue = { readonly text: string; readonly waits: boolean };

/** `shown` is how many rows a structure has under it, where that is not every
 *  field it has. */
export function rowValue(doc: Source, n: TemplateNode, shown: number | null = null): RowValue {
  const say = (text: string): RowValue => ({ text, waits: false });
  const orElse = (a: Answer, text: string): RowValue => ({ text: a === WAIT || a === null ? text : a, waits: a === WAIT });
  if (n.refused !== null) return say(refusedText(n.refused));
  const lost = n.composite ? null : unreadText(n);
  if (lost !== null && n.value === "") return say(lost);
  if (n.colour !== undefined) return say(n.colour);
  if (n.composite && !valueIsOwn(n)) return orElse(lineOf(doc, n), declaredLine(n) ?? countText(shown ?? n.child_count, childWord(n)));
  return orElse(namedElsewhere(doc, n), positionValue(n) ?? n.value);
}
