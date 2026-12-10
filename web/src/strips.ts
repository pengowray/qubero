/**
 * The format as strips, the way a specification draws one.
 *
 * The JPEG standard's figure B.2 is the model: a type is a row of boxes, its
 * fields left to right in the order the file writes them, and a field that
 * holds another type has that type's own row drawn under it and joined to it.
 * Nothing about it is a graph. It is a picture of a file read from the front,
 * which is what a reader opening one actually does, and it says in one glance
 * the thing the arrows say only after you have followed them: what comes after
 * what.
 *
 * This works out the plan — which strips, in what order, at what depth, and
 * what joins to what. It measures nothing and draws nothing: the widths of the
 * boxes are their text's, so only the page can say what they are, and
 * `diagramview.ts` lays them out once it has. Keeping the two apart is what
 * lets this be read and tested on its own.
 */
import type { DiagramBox, TemplateDiagram } from "./doc.ts";
import { folds } from "./fold.ts";
import { caseLines, keysText, type CaseLine } from "./switchcases.ts";
import { DIAGRAM } from "./strings.ts";

/** How many strips the plan may hold. A format whose types run past this is a
 *  picture nobody can read anyway, and the drawing says what it left out. */
const STRIP_CAP = 240;

/** What one box in a strip stands for. */
export type ItemKind =
  /** One field, drawn as itself. */
  | "field"
  /** The first of a run: the same field, with how many there are under it. */
  | "first"
  /** The dotted band between the first of a run and the last. */
  | "band"
  /** The last of a run, which the file has however many of the count says. */
  | "last"
  /** What a fold hides, counted. */
  | "more"
  /** A switch's cases not drawn, counted, and the link to the case list. */
  | "cases";

/** One box of one strip. */
export type Item = {
  kind: ItemKind;
  /** Which row of the strip's type this is, or -1 for a band or a fold. */
  row: number;
  /** The word on the first line. */
  name: string;
  /** What it is, small, under the name. Empty where there is nothing to say. */
  note: string;
  /** The size column's words, smaller again. */
  size: string;
  /** The listing's word for the field's kind, for its colour. */
  fieldKind: string;
  /** True for a field that may not be there at all: drawn with a dashed
   *  outline, with what decides it as its note. */
  optional: boolean;
  /** True for a field read at an address rather than where it is declared:
   *  marked, and joined to what it points at. */
  placed: boolean;
  /** For a field whose type is a choice, the choice's lines drawn inside the
   *  box: the same lines the choice's own box has in the other mode. */
  cases: CaseLine[];
  /** The switch box `cases` are of, or the switch a `"cases"` item counts the
   *  cases of. -1 for every other item. */
  caseBox: number;
  /**
   * The strips this box opens onto, by index into `strips`.
   *
   * More than one for a choice: each case is a type of its own and gets a strip
   * of its own, the way any other composite does. `reference` is true where the
   * strip is drawn somewhere else and this is only a mention of it: one dashed
   * line to its title rather than a funnel, because two copies of one type are
   * two things as far as the eye is concerned and the format has one.
   */
  links: { strip: number; reference: boolean }[];
};

/** One type, as a row of boxes. */
export type Strip = {
  /** Which box of the diagram this is. */
  box: number;
  /** How far down the tree: the root is 0, what it opens onto is 1. */
  depth: number;
  /** What it is called, and how it was reached. */
  name: string;
  path: string;
  /** The diagram's key for it, which is what the census counts by. */
  key: string;
  /**
   * The other types this strip also stands for: cases of the same choice
   * whose fields are the same as this type's, with nothing below them. NumPy's
   * dtype choice has 26 of them, every datetime64 and timedelta64 unit, each
   * one field of an i64, and 26 copies of one box is a picture of nothing.
   * Empty for nearly every strip.
   */
  alike: { box: number; key: string; name: string }[];
  items: Item[];
  /** The strip and box this one hangs under, for the funnel. Null for the
   *  root. */
  from: { strip: number; item: number } | null;
};

export type Plan = {
  strips: Strip[];
  /** Types the plan leaves out, past the cap. */
  omitted: number;
};

/**
 * Where a row's type edge goes, and where a switch's cases go.
 *
 * `type` is keyed by box and row. A switch's rows are its cases, and each
 * case's edge says what that case reads, which is the same question a type
 * edge answers for a field, so the cases go in `type` too. That is what lets
 * a switch drawn as a strip of its own open onto its cases. It only is one
 * where nothing could fold it into a field's box: as the root, which HDF5's
 * is, choosing on the signature.
 */
function targets(d: TemplateDiagram): Map<string, number> {
  const type = new Map<string, number>();
  for (const e of d.edges) {
    if (e.to_row !== undefined || d.types[e.to] === undefined) continue;
    if (e.role === "type" || e.role === "case") type.set(`${e.from[0]}:${e.from[1]}`, e.to);
  }
  return type;
}

/** What decides whether an optional field is there, as the template writes it. */
function conditions(d: TemplateDiagram): Map<string, string> {
  const out = new Map<string, string>();
  for (const e of d.edges) {
    if (e.role !== "condition" || e.to_row === undefined) continue;
    out.set(`${e.to}:${e.to_row}`, e.label);
  }
  return out;
}

/**
 * The plan: which types get a strip, in what order, and what joins to what.
 *
 * Breadth-first from the root, so a strip's depth is how far from the front of
 * the file it is and the rows fill up in the order a reader meets them. A type
 * reached twice is drawn once, under its first use; the second use gets a line
 * to it rather than a copy of it, because two copies of one type are two
 * things as far as the eye is concerned and the format has one.
 */
export function plan(
  d: TemplateDiagram,
  rowCap: number,
  shown: (box: number) => boolean,
  lines: (box: number) => CaseLine[] = (box) => everyCase(d, box),
): Plan {
  const type = targets(d);
  const cond = conditions(d);
  const strips: Strip[] = [];
  const at = new Map<number, number>();
  let omitted = 0;

  const open = (box: number, depth: number, from: { strip: number; item: number } | null): number | null => {
    const b = d.types[box];
    if (b === undefined || !shown(box)) return null;
    if (strips.length >= STRIP_CAP) {
      omitted++;
      return null;
    }
    const here = strips.length;
    at.set(box, here);
    strips.push({ box, depth, name: b.name, path: b.path, key: b.key, alike: [], items: [], from });
    return here;
  };
  // A type with nothing below it: no field of it, and no case if it is a
  // choice, leads to another type.
  const leaf = (box: number): boolean => (d.types[box]?.rows ?? []).every((_, row) => !type.has(`${box}:${row}`));

  const root = open(0, 0, null);
  if (root === null) return { strips, omitted };

  for (let i = 0; i < strips.length; i++) {
    const strip = strips[i];
    if (strip === undefined) continue;
    const b = d.types[strip.box];
    if (b === undefined) continue;
    strip.items = b.kind === "switch" ? switchItems(lines(strip.box), strip.box) : items(b, strip.box, rowCap, cond);
    // What each box opens onto, once the strip itself is settled: a child is
    // queued behind every strip already waiting, which is what makes the rows
    // fill in the order a reader meets them.
    for (const [k, item] of strip.items.entries()) {
      if (item.row < 0 || item.kind === "last") continue;
      const to = type.get(`${strip.box}:${item.row}`);
      if (to === undefined) continue;
      // A choice is not a type of its own on the page: it is one box saying
      // what it reads, with its cases listed inside it, and each case's own
      // type drawn below like any other composite. Drawing the choice as a
      // strip as well would put a row of nothing but case labels between a
      // field and what it actually holds.
      //
      // A case that picks another switch opens that switch as a strip of its
      // own, listing its own cases, rather than joining the two lists' keys.
      const target = d.types[to];
      let outs = [to];
      if (target?.kind === "switch" && b.kind !== "switch") {
        item.cases = lines(to);
        item.caseBox = to;
        item.note = target.name;
        outs = item.cases.flatMap((c) => {
          const first = c.rows[0];
          const out = first === undefined ? undefined : type.get(`${to}:${first}`);
          return out === undefined ? [] : [out];
        });
      }
      const link = (to: number, reference: boolean): void => {
        if (!item.links.some((l) => l.strip === to)) item.links.push({ strip: to, reference });
      };
      // Cases with the same fields and nothing below them share the strip of
      // the first of them. Only among the cases of one choice: two such types
      // reached from different fields are two different things in the file.
      const sameAs = new Map<number, number>();
      if (outs.length > 1) {
        const firstOf = new Map<string, number>();
        for (const box of outs) {
          if (!shown(box) || at.has(box) || !leaf(box)) continue;
          const shape = shapeOf(d.types[box]);
          const first = firstOf.get(shape);
          if (first === undefined) firstOf.set(shape, box);
          else if (first !== box) sameAs.set(box, first);
        }
      }
      for (const box of outs) {
        if (!shown(box)) continue;
        const already = at.get(box);
        // A case that shares an earlier case's strip finds it here, and is
        // already joined to it by that case's link.
        if (already !== undefined) {
          link(already, true);
          continue;
        }
        const made = open(box, strip.depth + 1, { strip: i, item: k });
        if (made === null) continue;
        link(made, false);
        for (const [other, first] of sameAs) {
          const b = d.types[other];
          if (first !== box || b === undefined) continue;
          at.set(other, made);
          strips[made]?.alike.push({ box: other, key: b.key, name: b.name });
        }
      }
    }
  }
  return { strips, omitted };
}

/** What a type's strip looks like, as a key: two types with the same key draw
 *  the same row of boxes, whatever they are called. */
function shapeOf(b: DiagramBox | undefined): string {
  if (b === undefined) return "";
  return JSON.stringify([b.kind, b.rows.map((r) => [r.name, r.type_text, r.size_text, r.pos_text, r.list, r.kind])]);
}

/** Every case of a switch, as a box with no count draws them. */
function everyCase(d: TemplateDiagram, box: number): CaseLine[] {
  const b = d.types[box];
  return b === undefined ? [] : caseLines(b, { counts: () => null, onlyFound: false, added: new Set() });
}

/** A switch drawn as a strip of its own: a box per line of its case list. */
function switchItems(lines: readonly CaseLine[], box: number): Item[] {
  return lines.map((c): Item => {
    const base = { optional: false, placed: false, cases: [], links: [], fieldKind: "", size: "", caseBox: -1 };
    switch (c.kind) {
      case "case":
        return { ...base, kind: "field", row: c.rows[0], name: c.key, note: c.same ? "" : c.type };
      case "group":
        return { ...base, kind: "field", row: c.rows[0] ?? -1, name: keysText(c.keys, DIAGRAM.andMore), note: c.type };
      case "other":
        return { ...base, kind: "field", row: c.rows[0], name: DIAGRAM.otherCase, note: c.type };
      case "more":
        return { ...base, kind: "cases", row: -1, name: String(c.hidden), note: String(c.found), caseBox: box };
      default: {
        const never: never = c;
        return never;
      }
    }
  });
}

/** One type's boxes, in the order the file writes them. */
function items(b: DiagramBox, box: number, rowCap: number, cond: Map<string, string>): Item[] {
  const out: Item[] = [];
  const push = (row: number, kind: ItemKind, name: string, note: string, size: string, fieldKind: string): Item => {
    const item: Item = {
      kind,
      row,
      name,
      note,
      size,
      fieldKind,
      optional: false,
      placed: false,
      cases: [],
      caseBox: -1,
      links: [],
    };
    out.push(item);
    return item;
  };
  // A long type is folded the way the other mode folds it: the first rows, a
  // box saying how many are hidden, and the last, so the end of the type is
  // still on the page. A strip that ran off the side would be worse than one
  // that says it did.
  const many = folds(b.rows.length, rowCap);
  const upto = many ? rowCap - 1 : b.rows.length;
  const draw = (i: number): void => {
    const r = b.rows[i];
    if (r === undefined) return;
    // A run: the first of it, a dotted band, and the last. The count or the
    // condition it stops at goes under the first, which is where a reader
    // looking for "how many" looks. A size of `until …` or `to the end` is
    // only ever a repeat's, which is a list, so `list` says all of it.
    const run = r.list;
    // What makes a field optional is that something decides whether it is
    // there, and what says so is the condition edge: a type named in the
    // template prints as its name, so the type column cannot be relied on to
    // start with the word.
    const optional = cond.has(`${box}:${i}`) || r.type_text.startsWith("optional ");
    const placed = r.pos_text !== "" && !r.pos_text.startsWith("0x");
    const what = optional ? r.type_text.slice("optional ".length) : r.type_text;
    const first = push(i, run ? "first" : "field", r.name, what, run ? r.size_text : "", r.kind);
    first.optional = optional;
    first.placed = placed;
    if (optional) first.size = cond.get(`${box}:${i}`) ?? "";
    if (run) {
      push(-1, "band", "", "", "", r.kind);
      const last = push(i, "last", r.name, "", "", r.kind);
      last.optional = optional;
    }
  };
  for (let i = 0; i < upto; i++) draw(i);
  if (many) {
    push(-1, "more", String(b.rows.length - rowCap), "", "", "note");
    draw(b.rows.length - 1);
  }
  return out;
}
