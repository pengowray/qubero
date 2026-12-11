// Section 4: what is wrong with the file, in the order of what it says about
// the file.
//
// Only what the core reports, in its own words (see
// docs/DESIGN-wrong-values.md and "The extent audit" in
// docs/DESIGN-report-view.md): values the format rules out and checksums that
// fail, compressed streams that would not unpack, lengths that do not match
// the parts they size, text inside what the template reads as numbers (see
// "Readings that disagree"), and bytes no field describes. Values Qubero has
// no name for come last and quietly, as one line that opens into the list: an
// undefined value is a gap in the template, not a fact about the file, and a
// file whose only findings are those gets no heading at all.
//
// Each finding links to its bytes. A wrong value shows what the file holds
// beside what the format expects, and a length that does not match shows the
// stated and the actual end side by side, drawn at one scale.

import { problemGlyph } from "../dom.ts";
import { checkGap } from "../gapcheck.ts";
import type { Doc, Unreadable } from "../doc.ts";
import { formatBytes, formatOffset } from "../format.ts";
import { openAnywhere } from "../openanywhere.ts";
import type { ExtentAudit, ExtentCheck, NumbersWithText, TextInNumbers } from "./coredata.ts";
import type { ReportData } from "./data.ts";
import { extentFigure } from "./extentfigure.ts";
import { signatureOnly } from "./identity.ts";
import { byteRef } from "./refs.ts";
import { WAIT, type ReportCtx, type Rendered, type Section, type Target } from "./section.ts";
import { bitsText, RV, sentenceCase } from "./text.ts";
import { UNPACKED } from "../strings.ts";
import { unreadTotals, type UnreadTotal } from "../unreadable.ts";
import { walkProblems, walkTemplate } from "./walk.ts";

/** Rows listed before the rest are counted. */
const SHOWN = 50;
/** Places one finding row names before it counts the rest. */
const PLACES = 8;
/** Characters of a run of text the core sends, and bytes of a long list it
 *  scans: its first and last 512 KiB. See `crates/core/src/eval/textnum.rs`. */
const PREVIEW_CHARS = 48;
const ENDS = 1024 * 1024;

export type FindingKind = "invalid" | "unread" | "refused" | "extent" | "textnum" | "gap" | "zeros" | "undefined";

export type Finding = {
  readonly kind: FindingKind;
  readonly target: Target;
  /** The field's name, or null for bytes no field covers. */
  readonly name: string | null;
  /** What is wrong, in the core's words or the report's. */
  readonly text: string;
  /** What the file holds there, for a value beside what it should be. */
  readonly value: string | null;
  readonly bits: number;
  /** For a length that does not match its part: the core's numbers. */
  readonly extent?: ExtentCheck;
  /** For a list of numbers with text inside it: the list and the text, and
   *  the shortest text counted. */
  readonly textNum?: { readonly run: NumbersWithText; readonly minChars: number };
  /** Set for bytes of a stream that is not open here, which have no address
   *  to link to. */
  readonly stream?: boolean;
  /** Within a kind, lower first. */
  readonly rank: number;
};

export type Findings = {
  readonly items: readonly Finding[];
  readonly counts: Readonly<Record<FindingKind, number>>;
  /** True when there are more wrong values than were collected. */
  readonly more: boolean;
  /** False until every stage of the core's walk has finished: the extent
   *  audit, and the text inside lists of numbers. */
  readonly complete: boolean;
  /** The reader's reason, when the file would not read at all. */
  readonly rootFailed: string | null;
  /** Bytes of what the template reads as numbers, and how many of them were
   *  scanned for text. Null until known. */
  readonly textScan: { readonly scanned: number; readonly numeric: number } | null;
  /** The bytes of a joined stream that cannot be read, such as a block a
   *  tag's dump does not have, added up for each kind of reason. */
  readonly unread: readonly UnreadTotal[];
};

const KIND_ORDER: Readonly<Record<FindingKind, number>> = { invalid: 0, unread: 1, refused: 2, extent: 3, textnum: 4, gap: 5, zeros: 6, undefined: 7 };

/** Which extent verdicts say the most about the file. */
const VERDICT_RANK: Readonly<Record<string, number>> = { "past-file": 0, "past-parent": 1, unreadable: 2, stretched: 3, short: 4 };

type Base = Omit<Findings, "complete" | "rootFailed" | "textScan">;

/** Every finding so far, sorted, or `WAIT` while the walks still need bytes.
 *  The lengths and the text inside numbers are added once every stage of the
 *  core's walk is over, and `complete` says whether it is. */
export function findingsOf(doc: Doc, data: ReportData): Findings | typeof WAIT {
  const base = data.memo("findings-base", () => collect(doc, data));
  if (base === WAIT) return WAIT;
  const core = data.core();
  const audit = core?.audit ?? null;
  const final = core === null || core.failed !== null || (audit?.done === true && core.dirs?.done === true);
  if (!final) return { ...base, complete: false, rootFailed: null, textScan: null };
  return data.memo("findings", () => withAudit(doc, base, audit, core?.textNum ?? null));
}

function collect(doc: Doc, data: ReportData): Base | typeof WAIT {
  const counts: Record<FindingKind, number> = { invalid: 0, unread: 0, refused: 0, extent: 0, textnum: 0, gap: 0, zeros: 0, undefined: 0 };
  if (doc.template === null) return { items: [], counts, more: false, unread: [] };
  const problems = walkProblems(doc);
  if (problems === WAIT) return WAIT;
  const walk = data.memo("walk", () => walkTemplate(doc));
  if (walk === WAIT) return WAIT;
  const parts = data.parts();
  if (parts === WAIT) return WAIT;
  const items: Finding[] = [];
  const unread = unreadBytes(doc, items);
  if (unread === WAIT) return WAIT;
  counts.unread = items.length;
  for (const n of problems.nodes) {
    const p = n.problem;
    if (p === undefined) continue;
    items.push({
      kind: p.tier,
      target: { path: n.path, startBit: n.offset_bits, endBit: n.offset_bits + n.size_bits },
      name: n.name,
      text: p.text,
      value: n.value === "" ? null : n.value,
      bits: n.size_bits,
      rank: 0,
    });
  }
  counts.invalid = problems.invalid;
  counts.undefined = problems.undefined;
  for (const s of walk.streams) {
    if (s.refused === null) continue;
    items.push({
      kind: "refused",
      target: { path: s.path, startBit: s.offset_bits, endBit: s.offset_bits + s.size_bits },
      name: s.name,
      text: RV.refused(s.refused),
      value: null,
      bits: s.size_bits,
      rank: 0,
    });
    counts.refused++;
  }
  // A template built from a file(1) rule describes the signature and claims
  // nothing about the rest, so the rest is not a finding.
  const gapsCount = !signatureOnly(doc);
  for (const g of parts?.groups ?? []) {
    if (!g.gap || g.unexamined || !gapsCount) continue;
    for (const u of g.units) {
      const verdict = checkGap(doc, u.offsetBits, u.sizeBits);
      if (verdict === "unread") return WAIT;
      const bytes = u.sizeBits / 8;
      const kind: FindingKind = verdict === "zeros" ? "zeros" : "gap";
      items.push({
        kind,
        target: { startBit: u.offsetBits, endBit: u.offsetBits + u.sizeBits },
        name: null,
        text: verdict === "zeros" ? RV.gapZeros(bytes) : verdict === "something" ? RV.gapNonzero(bytes) : RV.gapUnchecked(bytes),
        value: null,
        bits: u.sizeBits,
        rank: 0,
      });
      counts[kind]++;
    }
  }
  items.sort(byWeight);
  return { items, counts, more: problems.more, unread };
}

/** The bytes that cannot be read of a stream joined from parts of the file,
 *  added up, with a finding in `items` for each stretch. In a report on the
 *  file, the streams are the ones it offers to open, such as a dump's
 *  `memory`, with a finding for each reason: their bytes are at no address of
 *  the file. */
function unreadBytes(doc: Doc, items: Finding[]): UnreadTotal[] | typeof WAIT {
  // A part that will not unpack starts with the field's name, as it is.
  const reason = (h: Unreadable): string => ((h.state ?? "packed") === "packed" ? h.why : sentenceCase(h.why));
  const found = (target: Target, name: string | null, text: string, bytes: number, stream: boolean): void => {
    items.push({ kind: "unread", target, name, text, value: null, bits: bytes * 8, rank: 0, ...(stream ? { stream } : {}) });
  };
  const here = doc.holes();
  for (const h of here) found({ startBit: h.at * 8, endBit: (h.at + h.len) * 8 }, null, reason(h), h.len, false);
  const totals = unreadTotals(here, doc.lengthBytes);
  for (const s of openAnywhere(doc)) {
    const r = doc.holesOf(s.path);
    if (r.status === "pending" || r.status === "working") return WAIT;
    if (r.status !== "ok" || r.node === null) continue;
    totals.push(...unreadTotals(r.node.holes, r.node.len, s.name));
    const bytes = new Map<string, number>();
    for (const h of r.node.holes) bytes.set(reason(h), (bytes.get(reason(h)) ?? 0) + h.len);
    for (const [text, n] of bytes) found({ path: s.path, startBit: 0, endBit: 0 }, s.name, text, n, true);
  }
  return totals;
}

/** Most telling first: by kind, then within a kind, then the larger. */
function byWeight(a: Finding, b: Finding): number {
  return KIND_ORDER[a.kind] - KIND_ORDER[b.kind] || a.rank - b.rank || b.bits - a.bits || a.target.startBit - b.target.startBit;
}

function withAudit(doc: Doc, base: Base, audit: ExtentAudit | null, textNum: TextInNumbers | null): Findings {
  const items = [...base.items];
  const counts = { ...base.counts };
  for (const c of audit?.checks ?? []) {
    if (c.verdict === "fits") continue;
    items.push(extentFinding(doc, c));
    counts.extent++;
  }
  // A template built from a file(1) rule claims nothing past its signature,
  // as for the gaps.
  const text = textNum !== null && !signatureOnly(doc) ? textNum : null;
  for (const r of text?.runs ?? []) {
    const f = textNumFinding(r, text?.min_chars ?? 0);
    if (f === null) continue;
    items.push(f);
    counts.textnum++;
  }
  items.sort(byWeight);
  const textScan = text === null ? null : { scanned: text.scanned_bytes, numeric: text.numeric_bytes };
  return { items, counts, more: base.more, unread: base.unread, complete: true, rootFailed: audit?.root_failed ?? null, textScan };
}

/** A list of numbers with text inside it, as a finding that points at its
 *  first run of text. Within the kind, the most text first. */
function textNumFinding(r: NumbersWithText, minChars: number): Finding | null {
  const first = r.first[0];
  if (first === undefined) return null;
  return {
    kind: "textnum",
    target: { startBit: first.offset_bits, endBit: first.offset_bits + first.size_bits },
    name: r.name,
    text: RV.textNumReason(r.texts, r.text_bytes, r.what),
    value: null,
    bits: r.text_bytes * 8,
    textNum: { run: r, minChars },
    rank: 0,
  };
}

/** A length that does not match its part, as a finding. */
function extentFinding(doc: Doc, c: ExtentCheck): Finding {
  const read = c.role === "length" ? c.read : null;
  const size = read ?? (c.role === "length" ? c.stated : null);
  let end = c.offset_bits + Math.max(8, size ?? 0);
  if (c.role === "count") {
    const n = doc.templateNode(c.part_path);
    if (n.status === "ok") end = n.node.offset_bits + Math.max(8, n.node.size_bits);
  }
  return {
    kind: "extent",
    target: { path: c.part_path, startBit: c.offset_bits, endBit: end },
    name: c.part_name,
    text: RV.extentVerdict(c),
    value: null,
    bits: Math.max(0, end - c.offset_bits),
    extent: c,
    rank: VERDICT_RANK[c.verdict] ?? 9,
  };
}

/** The heading's parts: each kind of finding about the file, with its count.
 *  Values without a name are not among them: see the file comment. */
export function findingCounts(f: Findings): string[] {
  const out: string[] = [];
  if (f.counts.invalid > 0) out.push(RV.findingInvalid(f.counts.invalid));
  out.push(...RV.findingUnread(f.unread));
  if (f.counts.refused > 0) out.push(RV.findingRefused(f.counts.refused));
  if (f.counts.extent > 0) out.push(RV.findingExtent(f.counts.extent));
  if (f.counts.textnum > 0) out.push(RV.findingTextNum(f.counts.textnum));
  const gaps = f.counts.gap + f.counts.zeros;
  if (gaps > 0) out.push(RV.findingGap(gaps));
  return out;
}

export const findingsSection: Section = {
  id: "findings",
  render(ctx: ReportCtx): Rendered {
    const first = findingsOf(ctx.doc, ctx.data);
    if (first === WAIT) return WAIT;
    const sec = document.createElement("section");
    sec.className = "rv-section rv-findings";
    sec.id = "rv-findings";
    const draw = (f: Findings): void => sec.replaceChildren(...findingsBody(ctx, f));
    draw(first);
    // The lengths come from the core's walk, which may still be going: the
    // section is drawn again once it is over.
    if (!first.complete) {
      ctx.live(() => {
        const f = findingsOf(ctx.doc, ctx.data);
        if (f === WAIT || !f.complete) return false;
        draw(f);
        return true;
      });
    }
    return sec;
  },
};

function findingsBody(ctx: ReportCtx, f: Findings): Node[] {
  const out: Node[] = [];
  const parts = findingCounts(f);
  if (f.rootFailed !== null) {
    const p = document.createElement("p");
    p.className = "rv-find-root";
    p.textContent = RV.rootFailed(f.rootFailed);
    out.push(p);
  }
  if (parts.length > 0) {
    const h = document.createElement("h2");
    h.textContent = RV.findingsHeading(parts);
    out.push(h);
    const list = document.createElement("ol");
    list.className = "rv-findlist";
    const rows = alike(f.items.filter((i) => i.kind !== "undefined"));
    for (const row of rows.slice(0, SHOWN)) list.append(findingRow(ctx, row));
    out.push(list);
    const listed = rows.slice(0, SHOWN).reduce((n, r) => n + r.length, 0);
    const total = f.counts.invalid + f.counts.unread + f.counts.refused + f.counts.extent + f.counts.textnum + f.counts.gap + f.counts.zeros;
    if (total > listed) {
      const more = document.createElement("p");
      more.className = "rv-note";
      more.textContent = RV.moreFindings(total - listed);
      out.push(more);
    }
    // Not every number was scanned for text, so a list with none found may
    // still hold some past what was scanned. Said under a list of findings
    // only: on its own it would be a note about nothing found.
    const scan = f.textScan;
    if (scan !== null && scan.scanned < scan.numeric) {
      const p = document.createElement("p");
      p.className = "rv-note";
      p.textContent = RV.textNumFile(formatBytes(scan.scanned), formatBytes(scan.numeric));
      out.push(p);
    }
  }
  // The values the template has no name for: one quiet line that opens into
  // the list.
  if (f.counts.undefined > 0) {
    const d = document.createElement("details");
    d.className = "rv-quiet";
    const s = document.createElement("summary");
    s.textContent = RV.undefinedLine(f.counts.undefined);
    d.append(s);
    const list = document.createElement("ol");
    list.className = "rv-findlist";
    for (const row of alike(f.items.filter((i) => i.kind === "undefined")).slice(0, SHOWN)) list.append(findingRow(ctx, row));
    d.append(list);
    out.push(d);
  }
  return out;
}

/** Findings that say the same thing about the same field, one row each: a
 *  ZIP's 22 `flags` fields with the same unnamed bits are one finding in 22
 *  places, not 22 findings. A length that does not match is always a row of
 *  its own, since its numbers are its own. */
function alike(items: readonly Finding[]): Finding[][] {
  const rows: Finding[][] = [];
  const byKey = new Map<string, Finding[]>();
  for (const f of items) {
    const key =
      f.extent !== undefined
        ? `extent@${f.target.startBit}:${f.extent.length_path.join("/")}`
        : f.textNum !== undefined
          ? `textnum@${f.textNum.run.offset_bits}`
          : `${f.kind}\u0000${f.name ?? ""}\u0000${f.text}\u0000${f.value ?? ""}`;
    let row = byKey.get(key);
    if (row === undefined) {
      row = [];
      byKey.set(key, row);
      rows.push(row);
    }
    row.push(f);
  }
  return rows;
}

function findingRow(ctx: ReportCtx, same: readonly Finding[]): HTMLElement {
  const f = same[0] as Finding;
  const li = document.createElement("li");
  li.className = `rv-find rv-find-${f.kind}`;
  // The glyph every view marks a wrong value with, loud only where the file
  // itself breaks the format.
  const loud = f.kind === "invalid" || f.kind === "refused" || f.kind === "extent";
  li.append(problemGlyph(loud));
  const what = document.createElement("span");
  what.className = "rv-find-what";
  if (f.name !== null) {
    const code = document.createElement("code");
    code.textContent = f.name;
    if (f.stream && f.target.path !== undefined) what.append(openLink(ctx, f.target.path, f.name, code));
    else what.append(code);
    if (!f.stream) what.append(" ");
  }
  if (f.stream) {
    what.append(`, ${bitsText(f.bits)}`);
  } else if (same.length === 1) {
    // A list of numbers links to its first run of text, and its reason says
    // how much text there is.
    const label = f.textNum !== undefined ? RV.textNumRunLabel : (f.name ?? undefined);
    what.append(byteRef(f.target, label, formatOffset(f.target.startBit)));
    if (f.extent === undefined && f.textNum === undefined) what.append(`, ${bitsText(f.bits)}`);
  } else {
    what.append(`${RV.inPlaces(same.length)}: `);
    same.slice(0, PLACES).forEach((s, i) => {
      if (i > 0) what.append(", ");
      what.append(byteRef(s.target, s.name ?? undefined, formatOffset(s.target.startBit)));
    });
    if (same.length > PLACES) what.append(`, ${RV.andMore(same.length - PLACES)}`);
  }
  li.append(what);
  const why = document.createElement("span");
  why.className = "rv-find-why";
  why.textContent = f.text;
  li.append(why);
  // What the file holds, beside what the format expects: only where the
  // format rules the value out. An unnamed value already says itself in the
  // reason, `2 unnamed bits set`.
  if (f.value !== null && f.kind === "invalid") {
    const v = document.createElement("span");
    v.className = "rv-find-value";
    const label = document.createElement("span");
    label.className = "rv-muted";
    label.textContent = `${RV.stored}: `;
    const code = document.createElement("code");
    code.textContent = f.value;
    v.append(label, code);
    li.append(v);
  }
  if (f.extent !== undefined) li.append(extentDetail(ctx.doc, f.extent));
  if (f.textNum !== undefined) li.append(textNumDetail(f.textNum.run, f.textNum.minChars));
  return li;
}

/** A stream's name as a link that opens the stream in a tab of its own. Its
 *  bytes are at no one address of the file, so there is none to link to. */
function openLink(ctx: ReportCtx, path: readonly number[], name: string, label: HTMLElement): HTMLElement {
  const a = document.createElement("a");
  a.href = "#";
  a.className = "rv-jump";
  a.title = UNPACKED.openTitle(name);
  a.append(label);
  a.addEventListener("click", (e) => {
    e.preventDefault();
    ctx.host.openUnpacked(path);
  });
  return a;
}

/** A list of numbers with text inside it: why that matters, the first runs
 *  of text, and how much of the list was scanned. */
function textNumDetail(r: NumbersWithText, minChars: number): HTMLElement {
  const box = document.createElement("div");
  box.className = "rv-extent rv-textnum";
  const why = document.createElement("p");
  why.className = "rv-note";
  why.textContent = RV.textNumWhy(minChars);
  box.append(why);
  const head = document.createElement("div");
  head.className = "rv-muted";
  head.textContent = RV.textNumFirst(r.first.length, r.texts);
  box.append(head);
  const list = document.createElement("ul");
  list.className = "rv-textnum-runs";
  for (const t of r.first) {
    const li = document.createElement("li");
    const target = { startBit: t.offset_bits, endBit: t.offset_bits + t.size_bits };
    const q = document.createElement("q");
    const bytes = t.size_bits / 8;
    const cut = [...t.text].length >= PREVIEW_CHARS && bytes > PREVIEW_CHARS;
    q.textContent = cut ? `${t.text}\u2026` : t.text;
    const size = document.createElement("span");
    size.className = "rv-muted";
    size.textContent = RV.textNumRunSize(bytes);
    li.append(byteRef(target, RV.textNumRunLabel), " ", q, " ", size);
    list.append(li);
  }
  box.append(list);
  const size = r.size_bits / 8;
  if (r.scanned_bytes < size) {
    const p = document.createElement("p");
    p.className = "rv-note";
    p.textContent = r.scanned_bytes === ENDS && size > ENDS ? RV.textNumEnds(formatBytes(ENDS / 2), formatBytes(size)) : RV.textNumPart(r.scanned_bytes, size);
    box.append(p);
  }
  return box;
}

/** A length that does not match its part: the numbers side by side, and the
 *  two ends drawn at one scale. */
function extentDetail(doc: Doc, c: ExtentCheck): HTMLElement {
  const box = document.createElement("div");
  box.className = "rv-extent";
  const dl = document.createElement("dl");
  dl.className = "rv-extent-facts";
  const fact = (label: string, value: Node | string): void => {
    const dt = document.createElement("dt");
    dt.textContent = label;
    const dd = document.createElement("dd");
    dd.append(value);
    dl.append(dt, dd);
  };
  if (c.length_path.length > 0 || c.length_name !== "") {
    const v = document.createElement("span");
    const code = document.createElement("code");
    code.textContent = c.length_name;
    v.append(code);
    if (c.length_value !== null) v.append(` = ${c.length_value.toLocaleString()}`);
    const n = c.length_path.length > 0 ? doc.templateNode(c.length_path) : null;
    if (n !== null && n.status === "ok") {
      v.append(` ${RV.at} `, byteRef({ path: c.length_path, startBit: n.node.offset_bits, endBit: n.node.offset_bits + n.node.size_bits }, c.length_name));
    }
    fact(RV.extentLengthField, v);
  }
  const amount = (n: number | null): string => (n === null ? RV.extentUnknown : c.role === "count" ? RV.elements(n) : bitsText(n));
  fact(c.role === "count" ? RV.extentStatedCount : RV.extentStated, amount(c.stated));
  fact(c.role === "count" ? RV.extentReadCount : RV.extentRead, amount(c.read));
  if (c.role === "length") {
    if (c.content_bits !== null) fact(RV.extentContent, bitsText(c.content_bits));
    fact(RV.extentRoom, bitsText(c.room_bits));
  }
  box.append(dl);
  if (c.adjusted) {
    const p = document.createElement("p");
    p.className = "rv-note";
    p.textContent = RV.extentAdjusted;
    box.append(p);
  }
  if (c.role === "length") {
    const fig = extentFigure(c);
    if (fig !== null) box.append(fig);
  }
  return box;
}
