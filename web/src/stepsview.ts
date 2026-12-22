// The Steps section of the At cursor panel: how the field's value comes out of
// its bytes, one conversion to a row. What the steps are is `valuesteps.ts`'s;
// this draws them.
//
// A step that already had a drawing keeps it, moved here from where it was: the
// bit ruler, the bit-order ribbon and the varint figure (`viz/`), the rows that
// take a deflate code apart, the formula, and the checksum with its result.
// Each is shown here or in its old place, never both.

import { formulaCode } from "./bitextract.ts";
import type { DecodedCode, Origin, Relation } from "./doc.ts";
import { address, tagged as el } from "./dom.ts";
import { formatAddress } from "./format.ts";
import { DECODED, DECODED_INSIDE, DECODED_PLUS_TITLE, PROPERTIES, STEPS } from "./strings.ts";
import type { CodeAt, ValueStep } from "./valuesteps.ts";

/** What the panel hands over for the steps it draws itself. */
export type StepParts = {
  /** The figures that draw a step, in place of the text it would have. */
  readonly bits: readonly HTMLElement[];
  readonly gather: readonly HTMLElement[];
  /** The checksum: what it covers and the result, or the button that runs it. */
  readonly check: Node | null;
  /** One field a formula reads, as a row that leads to it. */
  readonly readRow: (o: Origin) => HTMLElement;
  /** The formula as the template writes it, when the reader asked for that. */
  readonly storedFormula: (r: Relation) => HTMLElement | null;
  /** Changes when those two rows would be drawn another way. */
  readonly key: string;
};

export class StepsView {
  readonly el: HTMLElement;
  private readonly list = document.createElement("ol");
  /** The checksum's row. Its contents are replaced on every draw, since an edit
   *  anywhere in the bytes it covers changes the result. */
  private readonly checkRow = el("li", "insp-step insp-step-check");
  private readonly figureRows = new WeakMap<HTMLElement, HTMLElement>();
  private key = "";

  constructor(heading: HTMLElement) {
    this.el = el("div", "insp-steps");
    this.el.hidden = true;
    this.list.className = "insp-steps-list";
    this.el.append(heading, this.list);
  }

  show(steps: readonly ValueStep[], parts: StepParts): void {
    this.el.hidden = steps.length === 0;
    this.checkRow.replaceChildren(...(parts.check === null ? [] : [parts.check]));
    const key = `${parts.key}|${JSON.stringify(steps, (_k, v: unknown) => (typeof v === "bigint" ? v.toString() : v))}`;
    const figures = [...parts.bits, ...parts.gather];
    // The panel is drawn again on every cursor move and every chunk of the file
    // that arrives, and mostly says the same thing. The rows are left alone then.
    if (key === this.key && figures.every((f) => this.list.contains(f))) return;
    this.key = key;
    settle(this.list, steps.flatMap((s) => this.rows(s, parts)));
  }

  private rows(s: ValueStep, parts: StepParts): HTMLElement[] {
    switch (s.kind) {
      case "bytes":
        // The varint figure has the bytes written over their bits.
        return parts.gather.length > 0 ? [] : [row(STEPS.bytes(s.from, s.bytes.length), s.bytes.map((b) => b.toString(16).padStart(2, "0")).join(" "))];
      case "bits": {
        const figures = parts.bits.map((f) => this.figureRow(f));
        const digits = figures.length > 0 || s.rows === null ? null : digitCells(s.rows);
        if (!s.addressed) return [...(digits === null ? [] : [row(STEPS.bits, digits)]), ...figures];
        return [row(STEPS.bits, formulaCode(s.offsetBits, s.widthBits, s.lsbFirst), ...(digits === null ? [] : [digits])), ...figures];
      }
      case "gather":
        if (parts.gather.length > 0) return [row(STEPS.valueBits, ""), ...parts.gather.map((f) => this.figureRow(f))];
        // An enum's bits are written out, highest first: its list of values is
        // tall already, and a figure as well would move what is under it twice as
        // far as the cursor goes along a SQLite record's column types.
        return s.gather === null ? [] : [row(STEPS.valueBits, s.gather.joined.map((g) => s.roles.groups[g]?.bits ?? "").join(" "))];
      case "number":
        return [row(STEPS.number, s.text)];
      case "signed":
        return [row(s.how === "zigzag" ? STEPS.zigzag : STEPS.signed, s.text)];
      case "value":
        return [row(STEPS.value, s.text)];
      case "named":
        return [row(STEPS.meaning, s.name)];
      case "expr": {
        const r = s.relation;
        const stored = parts.storedFormula(r);
        return [
          ...(s.reads.length === 0 ? [] : [row(STEPS.reads, ...s.reads.map(parts.readRow))]),
          row(PROPERTIES.row.formula, r.written, ...(stored === null ? [] : [stored])),
          ...(r.substituted === r.written ? [] : [row(STEPS.substituted, r.substituted)]),
          row(STEPS.result, r.result),
        ];
      }
      case "code":
        return codeRows(s);
      case "check":
        return [this.checkRow];
    }
  }

  /** The row a figure is in, made once, so that a figure kept from the last
   *  field is not taken out of the page and put back under the pointer. */
  private figureRow(figure: HTMLElement): HTMLElement {
    const had = this.figureRows.get(figure);
    if (had !== undefined) return had;
    const li = el("li", "insp-step insp-step-figure");
    li.append(figure);
    this.figureRows.set(figure, li);
    return li;
  }
}

/** Make `host` hold exactly `want`, without detaching a child that stays. */
function settle(host: HTMLElement, want: readonly HTMLElement[]): void {
  const keep = new Set<Element>(want);
  for (const c of [...host.children]) if (!keep.has(c)) c.remove();
  want.forEach((e, i) => {
    if (host.children[i] !== e) host.insertBefore(e, host.children[i] ?? null);
  });
}

/** One step: what it is, and what it comes to, with anything more under it. */
function row(label: string, ...value: (Node | string)[]): HTMLElement {
  const li = el("li", "insp-step");
  const v = el("div", "insp-step-value");
  v.append(...value);
  li.append(el("span", "insp-step-label", label), v);
  return li;
}

/** The digits of each byte the field touches, high bit first, with the field's
 *  own standing out. For bits no figure draws: those of a field in a stream,
 *  and of a real number wider than the bit ruler takes. */
function digitCells(rows: readonly (readonly { readonly digit: 0 | 1; readonly used: boolean }[])[]): HTMLElement {
  const box = el("span", "insp-step-digits");
  rows.forEach((bits, i) => {
    const byte = el("span", "insp-step-byte");
    for (let k = 0; k < bits.length; ) {
      const used = bits[k]?.used === true;
      let end = k;
      while (end < bits.length && bits[end]?.used === used) end++;
      byte.append(el(used ? "mark" : "span", used ? "insp-step-used" : "insp-step-unused", bits.slice(k, end).map((b) => b.digit).join("")));
      k = end;
    }
    if (i > 0) box.append(" ");
    box.append(byte);
  });
  return box;
}

/**
 * What one code of a compressed block stands for: the symbol the block's table
 * has for these bits, then what that symbol means, then where the bytes went.
 *
 * The widths are the working: a match is a length code, its extra bits, a
 * distance code and its extra bits, and the four of them add up to the Length
 * row above. A reader who adds them has checked the whole account of the step.
 */
function codeRows(code: CodeAt): HTMLElement[] {
  const step = code.step;
  const dist = step.distance;
  const out: HTMLElement[] = [];
  if (step.kind === "match" && dist !== undefined) {
    const len = step.symbol.value;
    // The idiom, and the overlap, said outright: both are the format working
    // as intended and both read as a mistake to anybody meeting them for the
    // first time. A copy that starts one byte back is a run of one byte
    // repeated; one whose source is shorter than its length is reading bytes
    // the same step is still writing.
    const note = dist.value === 1 ? DECODED.repeated(len) : dist.value < len ? DECODED.overlap(dist.value) : null;
    out.push(row(DECODED.lengthLabel, DECODED.codeSymbol(step.symbol.symbol), ...widthLines(code, step.symbol, DECODED.lengthSum, false)));
    out.push(row(DECODED.distanceLabel, DECODED.codeSymbol(dist.symbol), ...widthLines(code, dist, DECODED.distanceSum, true)));
    out.push(row(DECODED.copiesLabel, DECODED.copies(len, dist.value), ...(note === null ? [] : [codeClause(note, null)])));
  } else {
    out.push(row(DECODED.symbolLabel, DECODED.symbolNumber(step.symbol.symbol)));
    if (step.kind === "end-of-block") out.push(row(DECODED.endLabel, DECODED.endWrites));
    else out.push(row(DECODED.literalLabel, DECODED.literalByte(step.symbol.value)));
  }
  // Where the bytes went, in the unpacked stream's own addresses. Left off
  // where the step wrote nothing, which is the end mark: an address and a
  // count of no bytes would put it somewhere it never was.
  const to = code.out;
  if (to !== null && to.out_end > to.out_start) {
    const at = DECODED.wrote(formatAddress(to.out_start * 8, 1), to.out_end - to.out_start === 1 ? null : formatAddress((to.out_end - 1) * 8, 1));
    out.push(row(DECODED.writtenLabel, ...address(at, DECODED_PLUS_TITLE), codeClause(DECODED_INSIDE, null)));
  }
  return out;
}

/**
 * The lines under one of a match's two code rows: how wide the code was,
 * and, where extra bits followed it, what they came to.
 *
 * The width is the way to the table row that set it. In a fixed block the
 * same words with nowhere to go: RFC 1951 set those widths and there is
 * nothing in the file to point at. That is where the second line comes in.
 * Everywhere else on this panel a clause a reader wants to check is a button
 * to the bits that settled it, and a clause that is not one is a dead end
 * they will click at anyway; so the fixed block answers the question in
 * words instead, in italic and with no hover, which is how a reader can see
 * it is not a link and not something read out of this file.
 *
 * The arithmetic is a further line rather than a tail on the first, and never
 * a link. The two sums answer different rows, the widths adding to Length
 * and this to Copies below, so a reader checking one
 * of them should not have to pick it out of a sentence holding both. It is
 * left off entirely where there were no extra bits: the width line has
 * already said so, and `length 5 + 0 = 5` is a sum with nothing in it.
 */
function widthLines(
  code: CodeAt,
  part: DecodedCode,
  sum: (base: number, extra: number, total: number) => string,
  distance: boolean,
): HTMLElement[] {
  const lines = [codeClause(DECODED.codeBits(part.code_bits, part.extra_bits), entryPath(code, part))];
  if (code.step.block_kind === "fixed") {
    const rfc = codeClause(DECODED.rfcFixed(DECODED.fixedRange(part.symbol, distance)), null);
    rfc.classList.add("insp-decoded-rfc");
    lines.push(rfc);
  }
  if (part.extra_bits !== 0) lines.push(codeClause(sum(part.value - part.extra, part.extra, part.value), null));
  return lines;
}

/** The second line under a Decoded row: quieter than the fact above it, and
 *  a button where it leads somewhere, so the keyboard can reach the row it
 *  names as well as the pointer. */
function codeClause(text: string, to: readonly number[] | null): HTMLElement {
  const line = document.createElement(to === null ? "div" : "button");
  line.className = "insp-decoded-how";
  if (line instanceof HTMLButtonElement) line.type = "button";
  if (to !== null) line.dataset["path"] = to.join("/");
  line.textContent = text;
  return line;
}

/** Which row of the block's tables set a code's width, as a path. Child 1 of
 *  a stream is its blocks, and the row sits among the block's own children
 *  at the index the query gives. Null for a fixed block, whose two tables
 *  are in RFC 1951 rather than in the file. */
export function entryPath(code: CodeAt, part: DecodedCode): readonly number[] | null {
  if (part.entry_child === undefined) return null;
  return [...code.stream, 1, code.step.block, part.entry_child];
}
