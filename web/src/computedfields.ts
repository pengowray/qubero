// The headings of the hex view, made from the listing's, and what a part with
// no bytes of its own shows under its heading.
//
// The hex view says what a field holds beside the field's bytes. A value the
// template works out, such as the card number decoded from a T55x7's data
// blocks, has no bytes, so a part made of such values had a heading there and
// nothing under it. Its values are drawn as chips under the heading instead,
// and a part with none to show has no heading.
//
// Only parts of no bytes are treated this way. A computed field among fields
// with bytes, of which many formats have hundreds, stays in the listing and
// the inspector.

import { chipLayout, chipWidth, type ChipMeasure } from "./chipfit.ts";
import { chipText, type Chip, type ChipText } from "./chipplan.ts";
import type { Span, TemplateNode } from "./doc.ts";
import { isElementName } from "./elementname.ts";
import type { FieldPlan } from "./fieldrows.ts";
import type { TreeSource } from "./flatten.ts";
import type { OutlineHeading } from "./outline.ts";

/** The chips under a heading. `beyond` is how many values there are past
 *  those, or null when the part is too long to have counted them. */
export type Computed = { readonly chips: readonly Chip[]; readonly beyond: number | null };

/** A heading the hex view draws. `computed` is the chips under it, absent for
 *  a part with bytes of its own. `laid` is how those chips are laid out at the
 *  width of the view, which the view works out: see `layComputed`. */
export type HexHeading = OutlineHeading & {
  readonly computed?: Computed;
  readonly laid?: ComputedLayout;
  /** The rows drawn under the heading, for a structure shown as one row per
   *  field. The view works them out: see `hexfields.ts`. */
  readonly fields?: HeadingFields;
  /** True for a place in a structure that has rows under it and no heading
   *  line: where the rows go on after a field that kept its address rows. */
  readonly bare?: boolean;
};

/** A run of a structure's field rows, drawn in one block: which of the rows of
 *  `plan` they are, and how tall the block is. */
export type HeadingFields = {
  readonly plan: FieldPlan;
  readonly block: number;
  readonly px: number;
  /** How tall one row is. */
  readonly rowPx: number;
  /** Changes whenever the rows are read again, so a block drawn from the rows
   *  as they were is drawn again. */
  readonly stamp: number;
};

/** A run of the chips under a heading that starts on a line of its own: the
 *  part's own values, or one structure's behind the chip that names it. The
 *  last run drawn also has the chips after `shown`, which are counted. */
export type ComputedRun = { readonly entries: readonly Chip[]; readonly texts: readonly ChipText[]; readonly shown: number };

/** The runs that are drawn, and how many lines they take between them. */
export type ComputedLayout = { readonly runs: readonly ComputedRun[]; readonly lines: number };

/** The heading with its chips laid out in lines `width` pixels wide, at most
 *  `maxLines` of them. The lines are counted before anything is drawn, since
 *  how tall a heading is has to be known for rows that are not on screen. */
export function layComputed(h: HexHeading, width: number, maxLines: number, measure: ChipMeasure): HexHeading {
  if (h.computed === undefined || h.computed.chips.length === 0) return h;
  const { chips, beyond } = h.computed;
  const texts = chips.map((c) => chipText(c));
  const widths = texts.map((t, i) => chipWidth(t.name, t.detail, measure) + ((chips[i] as Chip).span.problems_within[0] > 0 || chips[i]?.span.problem !== undefined ? MARK_WIDTH : 0));
  const starts = chips.flatMap((c, i) => (i === 0 || c.lead === "entry" ? [i] : []));
  // The chip for the values past the ones given goes after the last of them.
  const restWidth = beyond === 0 ? [] : [beyond === null ? UNCOUNTED_WIDTH : COUNT_WIDTH];
  const runs: ComputedRun[] = [];
  let lines = 0;
  for (const [n, from] of starts.entries()) {
    const left = maxLines - lines;
    const to = starts[n + 1] ?? chips.length;
    const last = to === chips.length;
    let run = chipLayout(last ? [...widths.slice(from), ...restWidth] : widths.slice(from, to), width, left);
    // With no line left for the next run, this one keeps room for the count
    // of what is in it, which a chip too wide for any line asks for.
    if (!last && run.lines === left) run = chipLayout([...widths.slice(from, to), Infinity], width, left);
    const shown = Math.min(run.shown, to - from);
    lines += run.lines;
    const cut = shown < to - from || lines >= maxLines;
    const end = cut ? chips.length : to;
    runs.push({ entries: chips.slice(from, end), texts: texts.slice(from, end), shown });
    if (cut) break;
  }
  return { ...h, laid: { runs, lines } };
}

/** Room for the mark in front of a chip with a wrong value (`.hv-chip-invalid`
 *  in the stylesheet), and for the two chips that can end the last run. */
const MARK_WIDTH = 16;
const COUNT_WIDTH = 44;
const UNCOUNTED_WIDTH = 110;

/** Most fields shown for one part, and most nodes read to find them. */
const MAX_FIELDS = 32;
const MAX_READ = 256;
const MAX_DEPTH = 6;
/** Most elements of a list shown. Each takes a line of its own, and a longer
 *  list, such as an HDF4 file's index, is a table to read in the listing. */
const MAX_ELEMENTS = 4;

const node = (src: TreeSource, path: readonly number[]): TemplateNode | null => {
  const r = src.node(path);
  return r.status === "ok" ? r.node : null;
};

/** A chip for a node, which is what `fillChip` and the chip widths are given
 *  for a span of the file. */
function chipOf(n: TemplateNode, name: string, trail: readonly string[], lead: boolean, within: TemplateNode["problems_within"] = n.problems_within): Chip {
  const span: Span = {
    path: [...n.path],
    name,
    trail: [...trail],
    type: n.type,
    offset_bits: n.offset_bits,
    size_bits: n.size_bits,
    lsb_first: n.lsb_first,
    value: lead ? "" : n.value,
    ...(lead || n.unread === undefined ? {} : { unread: n.unread }),
    kind: n.kind,
    gap: false,
    count: 0,
    unit: null,
    line: null,
    sample: [],
    parts: [],
    bits: null,
    opens: false,
    inline: false,
    locates: n.locates,
    ...(n.problem === undefined ? {} : { problem: n.problem }),
    problems_within: within,
  };
  return lead ? { span, carried: false, run: [], lead: "entry" } : { span, carried: false, run: [] };
}

/**
 * The values worked out under `part`, in the order the template declares
 * them, each run of them headed by the structure it is in when that is not the
 * part itself: `emulates`, then `credential`, `id`, `card_number`.
 *
 * A structure with bytes is passed over, since its fields are beside those
 * bytes, unless the template says it is a second reading of bytes another
 * field describes: the hex view names them by the other field, so what is
 * worked out from the second reading is shown nowhere else.
 *
 * The numbers of a list of numbers, such as a SQLite file's free pages, are
 * left to the listing: each is a number with no name, and there can be
 * hundreds. So is a list of more than a few structures.
 *
 * Nothing under the heading shows a structure's stored fields, so the chip
 * that names it counts the wrong values among all of them.
 */
export function computedUnder(src: TreeSource, part: TemplateNode): Computed {
  const out: Chip[] = [];
  let read = 0;
  let found = 0;
  // Values past `MAX_FIELDS`, and whether the walk stopped before the end.
  let beyond = 0;
  let stopped = false;
  const walk = (of: TemplateNode, name: string | null, trail: readonly string[], aside: boolean, depth: number): void => {
    if (of.list && of.child_count > MAX_ELEMENTS) return;
    if (depth > MAX_DEPTH || read >= MAX_READ) {
      stopped = true;
      return;
    }
    const want = Math.min(of.child_count, MAX_READ - read);
    const reply = src.children(of.path, 0, want);
    if (reply.status !== "ok") return;
    read += reply.node.length;
    if (want < of.child_count && !reply.node.every((k) => !k.composite && isElementName(k.name))) stopped = true;
    const inner = name === null ? trail : [...trail, name];
    const deeper: (() => void)[] = [];
    let headed = name === null;
    for (const k of reply.node) {
      if (k.absent || k.space !== part.space || k.arrives_shut === true) continue;
      if (!k.composite) {
        if (k.size_bits !== 0 || k.value === "" || k.read_at !== null || isElementName(k.name)) continue;
        if (found >= MAX_FIELDS) {
          beyond += 1;
          continue;
        }
        if (!headed) out.push(chipOf(of, name ?? of.name, trail, true, wrongIn(src, of)));
        headed = true;
        found += 1;
        out.push(chipOf(k, k.name, inner, false));
        continue;
      }
      const second = aside || k.aside === true;
      if (k.child_count === 0 || (k.size_bits !== 0 && !second)) continue;
      // An element is called by its list, and by its number where there is
      // more than one. A list and what points at it have one name.
      const called = !isElementName(k.name) ? k.name : of.child_count > 1 ? `${name ?? of.name}${k.name}` : (name ?? of.name);
      const at = name === called || isElementName(k.name) ? trail : inner;
      deeper.push(() => walk(k, called, at, second, depth + 1));
    }
    // After the structure's own values, so each run of chips is one
    // structure's.
    for (const go of deeper) go();
  };
  walk(part, null, [part.name], false, 0);
  return { chips: out, beyond: stopped ? null : beyond };
}

/** How many wrong values are in the structure `of`, and how many Qubero has
 *  no name for. The core counts one when it reads the value, so everything
 *  under the structure is read first, up to `MAX_READ` nodes. */
function wrongIn(src: TreeSource, of: TemplateNode): TemplateNode["problems_within"] {
  let read = 0;
  const visit = (n: TemplateNode): void => {
    if (!n.composite || n.child_count === 0 || read >= MAX_READ) return;
    const reply = src.children(n.path, 0, Math.min(n.child_count, MAX_READ - read));
    if (reply.status !== "ok") return;
    read += reply.node.length;
    for (const k of reply.node) visit(k);
  };
  visit(of);
  return (node(src, of.path) ?? of).problems_within;
}

function isUnder(path: readonly number[], above: readonly number[]): boolean {
  return path.length > above.length && above.every((n, i) => n === path[i]);
}

/** Whether a structure between `above` and `path`, or the one at `path`, is a
 *  second reading of bytes another field describes. */
function readTwice(src: TreeSource, path: readonly number[], above: readonly number[]): boolean {
  for (let n = above.length + 1; n <= path.length; n++) if (node(src, path.slice(0, n))?.aside === true) return true;
  return false;
}

/**
 * The listing's headings as the hex view draws them.
 *
 * A part of no bytes keeps its heading when it has values to put under it or a
 * part with bytes inside it, and loses it otherwise. A heading inside such a
 * part goes when it has no bytes either, or is over a second reading of bytes:
 * its values are under the part's heading.
 */
export function hexHeadings(src: TreeSource, headings: readonly OutlineHeading[]): HexHeading[] {
  const out: HexHeading[] = [];
  for (let i = 0; i < headings.length; i++) {
    const h = headings[i] as OutlineHeading;
    const part = h.sizeBits === 0 && h.path.length > 0 ? node(src, h.path) : null;
    if (part === null) {
      out.push(h);
      continue;
    }
    const computed = computedUnder(src, part);
    const inside: OutlineHeading[] = [];
    while (i + 1 < headings.length && isUnder((headings[i + 1] as OutlineHeading).path, h.path)) {
      i += 1;
      const under = headings[i] as OutlineHeading;
      if (under.sizeBits > 0 && !readTwice(src, under.path, h.path)) inside.push(under);
    }
    if (computed.chips.length > 0) out.push({ ...h, computed });
    else if (inside.length > 0) out.push(h);
    out.push(...inside);
  }
  return out;
}

/** What a list of headings draws, as a string two lists can be compared by.
 *  The listing's headings are compared by the rail; this is for the values,
 *  which change when the bytes they are worked out from do. */
export function computedKey(headings: readonly HexHeading[]): string {
  return headings
    .filter((h) => h.sizeBits === 0)
    .map((h) => `${h.key}\n${(h.computed?.chips ?? []).map((c) => `${c.span.path.join(".")} ${c.span.name} ${c.span.value} ${c.span.problem?.text ?? ""} ${c.span.problems_within.join(" ")}`).join("\n")}\n${String(h.computed?.beyond)}`)
    .join("\n\n");
}
