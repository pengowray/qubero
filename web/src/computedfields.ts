// The headings of the hex view, made from the listing's, and what a part with
// no bytes of its own shows under its heading.
//
// The hex view says what a field holds beside the field's bytes. A value the
// template works out, such as the card number decoded from a T55x7's data
// blocks, has no bytes, so a part made of such values had a heading there and
// nothing under it. Its values are drawn as chips under the heading instead, and a part with none to show has no heading.
//
// Only parts of no bytes are treated this way. A computed field among fields
// with bytes, of which many formats have hundreds, stays in the listing and
// the inspector.

import { chipLayout, chipWidth, type ChipMeasure } from "./chipfit.ts";
import { chipText, type Chip, type ChipText } from "./chipplan.ts";
import type { Span, TemplateNode } from "./doc.ts";
import { isElementName } from "./elementname.ts";
import type { TreeSource } from "./flatten.ts";
import type { OutlineHeading } from "./outline.ts";

/** A heading the hex view draws. `computed` is the chips under it, absent for
 *  a part with bytes of its own. `laid` is how those chips are laid out at the
 *  width of the view, which the view works out: see `layComputed`. */
export type HexHeading = OutlineHeading & { readonly computed?: readonly Chip[]; readonly laid?: ComputedLayout };

/** What the chips under a heading say, how many of them are drawn, and on how
 *  many lines. */
export type ComputedLayout = { readonly texts: readonly ChipText[]; readonly shown: number; readonly lines: number };

/** The heading with its chips laid out in lines `width` pixels wide, at most
 *  `maxLines` of them. The lines are counted before anything is drawn, since
 *  how tall a heading is has to be known for rows that are not on screen. */
export function layComputed(h: HexHeading, width: number, maxLines: number, measure: ChipMeasure): HexHeading {
  if (h.computed === undefined || h.computed.length === 0) return h;
  const texts = h.computed.map((c) => chipText(c));
  const widths = texts.map((t) => chipWidth(t.name, t.detail, measure));
  return { ...h, laid: { texts, ...chipLayout(widths, width, maxLines) } };
}

/** Most fields shown for one part, and most nodes read to find them. */
const MAX_FIELDS = 32;
const MAX_READ = 256;
const MAX_DEPTH = 6;

const node = (src: TreeSource, path: readonly number[]): TemplateNode | null => {
  const r = src.node(path);
  return r.status === "ok" ? r.node : null;
};

/** A chip for a node, which is what `fillChip` and the chip widths are given
 *  for a span of the file. */
function chipOf(n: TemplateNode, name: string, trail: readonly string[], lead: boolean): Chip {
  const span: Span = {
    path: [...n.path],
    name,
    trail: [...trail],
    type: n.type,
    offset_bits: n.offset_bits,
    size_bits: n.size_bits,
    lsb_first: n.lsb_first,
    value: lead ? "" : n.value,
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
    problems_within: n.problems_within,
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
 * hundreds.
 */
export function computedUnder(src: TreeSource, part: TemplateNode): Chip[] {
  const out: Chip[] = [];
  let read = 0;
  let found = 0;
  const walk = (of: TemplateNode, name: string | null, trail: readonly string[], aside: boolean, depth: number): void => {
    if (depth > MAX_DEPTH || read >= MAX_READ) return;
    const want = Math.min(of.child_count, MAX_READ - read);
    const reply = src.children(of.path, 0, want);
    if (reply.status !== "ok") return;
    read += reply.node.length;
    const inner = name === null ? trail : [...trail, name];
    const deeper: (() => void)[] = [];
    let headed = name === null;
    for (const k of reply.node) {
      if (k.absent || k.space !== part.space || k.arrives_shut === true) continue;
      if (!k.composite) {
        if (k.size_bits !== 0 || k.value === "" || k.read_at !== null || isElementName(k.name) || found >= MAX_FIELDS) continue;
        if (!headed) out.push(chipOf(of, name ?? of.name, trail, true));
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
  return out;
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
    if (computed.length > 0) out.push({ ...h, computed });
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
    .map((h) => `${h.key}\n${(h.computed ?? []).map((c) => `${c.span.path.join(".")} ${c.span.name} ${c.span.value} ${c.span.problem?.text ?? ""}`).join("\n")}`)
    .join("\n\n");
}
