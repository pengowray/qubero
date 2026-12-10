/**
 * Which lines a switch's box draws, in both of the Diagram view's modes.
 *
 * The core says how a switch is drawn (`SwitchInfo.form`) and which of its
 * cases are drawn on rows of their own; this turns that into the lines of a
 * box: one per case or per group of cases, the default as `other`, and a link
 * to the case list when cases are left out. The arrows mode draws the lines as
 * table rows and the strips mode as lines inside a field's box, so the two
 * modes always list the same cases.
 *
 * No DOM here, so the rules can be tested without a page.
 */
import type { DiagramBox, DiagramOpen, TemplateDiagram } from "./doc.ts";
import { DIAGRAM } from "./strings.ts";

/** One line of a switch's box. `rows` are the box's rows the line stands for,
 *  which is where an arrow about any of them leaves from. */
export type CaseLine =
  /** One case: its key, and the type it picks. */
  | { kind: "case"; rows: [number]; key: string; keyNum: string; type: string; same: boolean; added: boolean }
  /** Several cases reading the same type, or setting the same number. */
  | { kind: "group"; rows: number[]; keys: string[]; nums: string[]; type: string }
  /** The default. */
  | { kind: "other"; rows: [number]; type: string }
  /** The cases not drawn, counted: `found` of them are in the open file. */
  | { kind: "more"; rows: []; hidden: number; found: number };

/** How many of each row of a box the open file holds; null before a count. */
export type RowCounts = (row: number) => number | null;

export type LineOptions = {
  counts: RowCounts;
  /** "Hide types not found in this file" is ticked and a count is in. */
  onlyFound: boolean;
  /** Cases the reader added from the case list. */
  added: ReadonlySet<number>;
};

/** The lines of a switch box. Empty for a box that is not a switch. */
export function caseLines(box: DiagramBox, opts: LineOptions): CaseLine[] {
  if (box.kind !== "switch") return [];
  const n = box.rows.length - 1;
  const sw = box.switch;
  const kept = (rows: readonly number[]): boolean => {
    if (!opts.onlyFound) return true;
    return rows.some((r) => (opts.counts(r) ?? 1) > 0);
  };
  const out: CaseLine[] = [];
  const caseLine = (r: number): CaseLine | null => {
    const row = box.rows[r];
    if (row === undefined) return null;
    return {
      kind: "case",
      rows: [r],
      key: row.name,
      keyNum: row.key_num ?? "",
      type: row.type_text,
      same: row.same === true,
      added: opts.added.has(r),
    };
  };
  if (sw !== undefined && (sw.form === "lookup" || sw.form === "groups")) {
    for (const g of sw.groups) {
      if (!kept(g.rows)) continue;
      const only = g.rows.length === 1 ? g.rows[0] : undefined;
      const one = only === undefined ? null : caseLine(only);
      if (one !== null) out.push(one);
      else out.push({ kind: "group", rows: [...g.rows], keys: [...g.keys], nums: [...(g.nums ?? [])], type: g.value });
    }
  } else {
    const inline = sw === undefined || sw.form === "whole" ? [...box.rows.keys()] : sw.inline;
    for (const r of inline) {
      if (r >= n || !kept([r])) continue;
      const one = caseLine(r);
      if (one !== null) out.push(one);
    }
  }
  const dflt = box.rows[n];
  if (dflt !== undefined && kept([n])) out.push({ kind: "other", rows: [n], type: dflt.type_text });
  if (sw?.form === "focus") {
    // With types not found hidden, the list behind the link holds only the
    // cases the file has, so the link counts only those.
    const shown = new Set(sw.inline);
    let hidden = 0;
    let found = 0;
    for (let r = 0; r < n; r++) {
      if (shown.has(r)) continue;
      const has = (opts.counts(r) ?? 0) > 0;
      if (has) found++;
      if (has || !opts.onlyFound) hidden++;
    }
    if (hidden > 0) out.push({ kind: "more", rows: [], hidden, found: opts.onlyFound ? 0 : found });
  }
  return out;
}

/** How many keys a group's line names before it counts the rest. */
export const KEYS_SHOWN = 3;

/** A group's keys as its line writes them: the first few, then how many more. */
export function keysText(keys: readonly string[], more: (n: number) => string): string {
  if (keys.length <= KEYS_SHOWN + 1) return keys.join(", ");
  return `${keys.slice(0, KEYS_SHOWN).join(", ")} ${more(keys.length - KEYS_SHOWN)}`;
}

/** Whether a census row key is a switch box's. The core keys switch boxes
 *  `switch` then a NUL, and structures `struct` then a NUL. */
export function isSwitchKey(key: string): boolean {
  return key.startsWith("switch\u0000");
}

/**
 * What to tell the core about the big switches: the cases the open file
 * holds, and the ones the reader added. `rows` is null before a count, and
 * every switch then draws its first cases. `done` says the count finished, so
 * a switch the file never reached draws only its default; after a count that
 * stopped at its limit such a switch may just not have been reached yet, and
 * draws its first cases.
 */
export function openFor(
  rows: readonly { key: string; row: number; count: number }[] | null,
  added: ReadonlyMap<string, ReadonlySet<number>>,
  done: boolean,
): DiagramOpen {
  const found: Record<string, [number, number][]> = {};
  for (const r of rows ?? []) {
    if (r.count <= 0 || !isSwitchKey(r.key)) continue;
    (found[r.key] ??= []).push([r.row, r.count]);
  }
  for (const list of Object.values(found)) list.sort((a, b) => a[0] - b[0]);
  const add: Record<string, number[]> = {};
  for (const [key, set] of added) if (set.size > 0) add[key] = [...set].sort((a, b) => a - b);
  return done ? { found, added: add, counted: true } : { found, added: add };
}

/** One row of the case list. */
export type TableRow = {
  /** The box rows this stands for; empty for an enum value no case names. */
  rows: number[];
  /** What the switch reads to take it: a key, or several. */
  tag: string;
  /** The tag as a number, when `tag` is the enum's name for it. */
  tagNum: string;
  /** What it picks. */
  type: string;
  /** Takes the default: the default row itself, or an enum value no case
   *  names. */
  isDefault: boolean;
  /** How many the open file holds, or null when not known: before a count,
   *  and for an enum value no case names, since the count of the default is
   *  not split by value. */
  count: number | null;
  /** Template order, for sorting back. */
  order: number;
};

export type TableGrouping = "tag" | "type";

/**
 * The rows of the case list: one per case and one per enum value no case
 * names, or one per type the cases pick.
 */
export function tableRows(box: DiagramBox, counts: RowCounts, per: TableGrouping, keysMore: (n: number) => string): TableRow[] {
  const n = box.rows.length - 1;
  const byTag: TableRow[] = box.rows.map((r, i) => ({
    rows: [i],
    tag: r.name,
    tagNum: r.key_num ?? "",
    type: r.type_text,
    isDefault: i === n,
    count: counts(i),
    order: i,
  }));
  const unnamed: TableRow[] = (box.switch?.unnamed ?? []).map(([name, num], k) => ({
    rows: [],
    tag: name,
    tagNum: num,
    type: box.rows[n]?.type_text ?? "",
    isDefault: true,
    count: null,
    order: n + 1 + k,
  }));
  if (per === "tag") return [...byTag.slice(0, n), ...unnamed, ...byTag.slice(n)];
  // By the type each case reads, as the core numbers them: two types that
  // share a name are two rows, as they are two boxes.
  const ids = box.switch?.type_ids;
  const groups = new Map<string, TableRow[]>();
  for (const r of byTag.slice(0, n)) {
    const id = ids?.[r.order];
    const k = id === undefined ? `t:${r.type}` : `i:${id}`;
    const list = groups.get(k);
    if (list === undefined) groups.set(k, [r]);
    else list.push(r);
  }
  const out: TableRow[] = [];
  for (const list of groups.values()) {
    const type = list[0]?.type ?? "";
    const known = list.map((r) => r.count).filter((c): c is number => c !== null);
    out.push({
      rows: list.flatMap((r) => r.rows),
      tag: keysText(
        list.map((r) => r.tag),
        keysMore,
      ),
      tagNum: "",
      type,
      isDefault: false,
      count: known.length === 0 ? null : known.reduce((a, b) => a + b, 0),
      order: list[0]?.order ?? 0,
    });
  }
  const last = byTag[n];
  if (last !== undefined) out.push(last);
  return out;
}

export type TableSort = { by: "tag" | "type" | "count"; down: boolean };

/** The case list filtered and sorted. The default row stays last unless the
 *  list is sorted by count. */
export function arrangeRows(rows: readonly TableRow[], filter: string, sort: TableSort): TableRow[] {
  const q = filter.trim().toLowerCase();
  const hit = (r: TableRow): boolean =>
    q === "" || r.tag.toLowerCase().includes(q) || r.tagNum.toLowerCase().includes(q) || r.type.toLowerCase().includes(q);
  const out = rows.filter(hit);
  const sign = sort.down ? -1 : 1;
  out.sort((a, b) => {
    if (sort.by === "count") {
      // Rows with no count of their own go last either way.
      if ((a.count === null) !== (b.count === null)) return a.count === null ? 1 : -1;
      const d = (a.count ?? 0) - (b.count ?? 0);
      if (d !== 0) return sign * d;
      return a.order - b.order;
    }
    if (a.isDefault !== b.isDefault && a.rows.length > 0 && b.rows.length > 0) return a.isDefault ? 1 : -1;
    if (sort.by === "type") {
      const d = a.type.localeCompare(b.type, undefined, { numeric: true });
      if (d !== 0) return sign * d;
    }
    return sign * (a.order - b.order);
  });
  return out;
}

/** The switch box with this key in a diagram, if it is drawn. */
export function switchByKey(d: TemplateDiagram, key: string): DiagramBox | undefined {
  return d.types.find((b) => b.key === key && b.kind === "switch");
}

/** One line of a switch's case list as the strips mode writes it inside a
 *  field's box, in two parts: the keys, and what they pick (`→ Message`,
 *  `= 4`), empty when the key says it. Two parts so the strip can cut a long
 *  key list short and still show what it picks. */
export function caseLineParts(line: Exclude<CaseLine, { kind: "more" }>): { key: string; to: string } {
  const to = (type: string): string => (type.startsWith("= ") ? type : `→ ${type}`);
  switch (line.kind) {
    case "case":
      return line.same ? { key: line.key, to: "" } : { key: line.keyNum === "" ? line.key : `${line.key} ${line.keyNum}`, to: to(line.type) };
    case "group":
      return { key: keysText(line.keys, DIAGRAM.andMore), to: to(line.type) };
    case "other":
      return { key: DIAGRAM.otherCase, to: to(line.type) };
    default: {
      const never: never = line;
      return never;
    }
  }
}

/** `caseLineParts` as one line of text. */
export function caseLineText(line: Exclude<CaseLine, { kind: "more" }>): string {
  const { key, to } = caseLineParts(line);
  return to === "" ? key : `${key} ${to}`;
}

