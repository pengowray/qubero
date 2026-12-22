// Reading a value that does not sit on byte boundaries: where its bits are, and
// the shift-and-mask that lifts them out. Both the value panel's own section
// and a weight inside a quantised block show this, so it is written once here.

import { bitFormula, bitFormulaLow, formatLength, formatOffset } from "./doc.ts";
import { fieldStart } from "./hexcell.ts";
import { BYTE_NOTE } from "./strings.ts";

/** Where a run of bits starts and how far it runs, both in the editor's own
 *  notation: `@0x27ba64d3, len: 0+4b`. */
export function whereLine(bit: number, width: number): HTMLElement {
  const e = document.createElement("div");
  e.className = "insp-formula-where";
  const at = document.createElement("span");
  at.className = "addr";
  at.textContent = formatOffset(bit);
  e.append(at, `, len: ${formatLength(width)}`);
  return e;
}

/** The expression alone: `b[0x28] >> 3`. */
export function formulaCode(bit: number, width: number, lsbFirst: boolean): HTMLElement {
  const code = document.createElement("code");
  code.className = "insp-formula-code";
  code.textContent = lsbFirst ? bitFormulaLow(bit, width) : bitFormula(bit, width);
  code.title = BYTE_NOTE;
  return code;
}

/** The place and the expression together, in that order: what is being read
 *  before how to read it. `label` names the field the bits are in, for a value
 *  made of runs from more than one. */
export function extraction(bit: number, width: number, label?: string, lsbFirst = false): DocumentFragment {
  const frag = document.createDocumentFragment();
  const where = whereLine(fieldStart(bit, lsbFirst), width);
  if (label !== undefined) where.prepend(labelOf(label));
  frag.append(where, formulaCode(bit, width, lsbFirst));
  return frag;
}

function labelOf(text: string): HTMLElement {
  const e = document.createElement("span");
  e.className = "insp-formula-field";
  e.textContent = text;
  return e;
}
