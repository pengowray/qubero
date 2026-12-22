// The buttons the annotation column is made of, and how a block of them is
// filled.
//
// What each one says is decided in `chipplan.ts`; this is only the writing of
// it. Every chip here is reused rather than rebuilt: a redraw usually wants
// the very chips that are already there, and on a touch screen a finger may be
// resting on one, which the browser reads as the touch being cancelled if the
// element leaves the document, stopping the drag that is scrolling the view.
//
// `.ts` rather than the `.js` the rest of `src` writes: the tests run these
// files under `node --test`, which strips the types but does not rewrite a
// `.js` specifier back to the file it came from.
import { fieldClass } from "./fieldstyle.ts";
import { chipDetail, type ChipMeasure } from "./chipfit.ts";
import { chipLabel, continuedDetail, piecedLine, type Chip, type ChipBlock, type ChipText } from "./chipplan.ts";
import { planSegments } from "./linepieces.ts";
import { fillSegments, segmentPick, setLeadText } from "./segments.ts";
import type { Span } from "./doc.ts";
import { setText } from "./hexcell.ts";
import { formatOffset } from "./format.ts";
import { PROBLEMS } from "./strings.ts";

/** How many entries one screenful of the annotation column may hold. */
export const SPAN_LIMIT = 600;

/** The table of values at the end of a block, if the row has one. */
export function valsOf(el: HTMLElement): HTMLElement | null {
  const last = el.lastElementChild;
  return last instanceof HTMLElement && last.classList.contains("hv-vals") ? last : null;
}

/** The chips of a block, which is everything in it but that table. */
export function chipsOf(el: HTMLElement): ChipEl[] {
  return [...el.children].filter((c): c is ChipEl => c.classList.contains("hv-chip"));
}

/** A chip element, with the path of the field it stands for kept on it, so one
 *  click handler serves the button for as long as the button lives. `_runEnd`
 *  is the last bit of the run a folded chip stands for, so that pressing
 *  `elements 2 values` marks both of them and not only the first. `_from` and
 *  `_to` are the bits the chip is drawn beside, which is where a press puts
 *  the cursor: see `chipCursorBit`. */
export type ChipEl = HTMLButtonElement & {
  _path?: readonly number[] | undefined;
  _runEnd?: number | undefined;
  _from?: number | undefined;
  _to?: number | undefined;
  /** True for a chip whose press goes to what it names, bringing it on
   *  screen, rather than picking a field beside the chip: the label that says
   *  which offset placed a value. */
  _go?: boolean | undefined;
};

/** What pressing a chip hands on: the field, the bits the chip stands for, and
 *  the end of the run when it folded one. */
export type ChipPick = (path: readonly number[], bits: { readonly from: number; readonly to: number }, throughBit?: number, go?: boolean) => void;

/**
 * An empty chip, ready to be filled.
 *
 * The click handler is attached once and reads the field off the element, so
 * that filling a chip again does not mean making one again. Keeping the same
 * button matters beyond the cost: on a touch screen a finger may be resting
 * on it, and taking the element out from under a finger is read as the touch
 * being cancelled, which stops the drag that is scrolling the view.
 */
export function newChip(onPick: ChipPick): ChipEl {
  const el = document.createElement("button") as ChipEl;
  el.type = "button";
  el.className = "hv-chip";
  const nameEl = document.createElement("b");
  const v = document.createElement("span");
  v.className = "hv-chip-val";
  el.append(nameEl, v);
  el.addEventListener("click", (e) => {
    e.stopPropagation();
    // A segment of a record drawn a field at a time picks its own field.
    const seg = segmentPick(e.target);
    if (seg !== null && el._path !== undefined) {
      onPick(seg.path, { from: seg.from, to: seg.to });
      return;
    }
    const path = el._path;
    if (path !== undefined) onPick(path, { from: el._from ?? 0, to: el._to ?? 0 }, el._runEnd, el._go === true);
  });
  return el;
}

/** A chip that is not a field: the count of what did not fit, or a note about
 *  the column itself. */
export function fillPlain(el: ChipEl, cls: string, text: string, title: string): void {
  const className = `hv-chip hv-chip-gap ${cls}`.trim();
  if (el.className !== className) el.className = className;
  setText(el.firstElementChild as HTMLElement, text);
  clearValue(el);
  if (el.title !== title) el.title = title;
  el._path = undefined;
  el._runEnd = undefined;
  el._from = undefined;
  el._to = undefined;
  el.disabled = true;
  el.removeAttribute("aria-label");
}

/**
 * One entry in the annotation column, coloured to match its bytes.
 *
 * `extra` marks a chip drawn above the bytes it names: it shows that the field
 * runs on through them, and only what the chip shows changes — the title and
 * the aria-label already say it in words.
 *
 * `isTable` is asked of a run whether the list it belongs to reads as rows
 * under columns. It comes in as a function rather than as a fact on the span
 * because the answer needs the file, and this module is loaded by the tests
 * under `node --test`, which have neither the file nor a DOM.
 */
export function fillChip(
  el: ChipEl,
  c: Chip,
  text: ChipText,
  extra = false,
  isTable?: (path: readonly number[]) => boolean,
  originNote?: (path: readonly number[]) => string | null,
): void {
  const s = c.span;
  if (c.lead !== undefined) {
    fillLead(el, c, text, originNote);
    return;
  }
  const { name, detail } = text;
  let cls = "hv-chip";
  if (s.gap) cls += " hv-chip-gap";
  else cls += ` ${fieldClass(s.kind)}`;
  if (c.carried) cls += " hv-chip-carried";
  // A file inside the file. The listing has always offered to open one; the
  // annotation column could not say there was one, so a reader running down
  // the bytes went straight past it. The mark is a corner glyph the stylesheet
  // draws, rather than a third element in the chip: this function writes the
  // name and the value by `firstElementChild` and `lastElementChild`, and
  // anything appended here would be written over on the next redraw.
  if (s.opens) cls += " hv-chip-opens";
  // One element of a run drawn after the chip that folded it: no name, and
  // tucked against the chip before it so the run reads as one strip.
  if (c.element === true) cls += " hv-chip-el";
  // A value its format rules out, or one Qubero has no name for. The fill
  // stays what it is: a chip's colour is what kind of field it is, and a red
  // chip would spend that to say something the underline and the glyph say
  // without taking anything away. Both marks are the stylesheet's, drawn on
  // the chip itself, because this function writes the chip's two children by
  // position and anything appended here is written over on the next redraw.
  if (s.problem !== undefined) cls += s.problem.tier === "invalid" ? " hv-chip-invalid" : " hv-chip-undefined";
  else if (s.copy_differs !== undefined) cls += " hv-chip-undefined";
  // A JSON string read as a structure: its fields have no chips of their own.
  // The braces of an object around it are text as well, with no value.
  const inside = s.problem === undefined && s.kind === "str" && s.value !== "" ? wrongInside(s) : null;
  if (inside !== null) cls += inside.cls;
  // A structure that is a colour: the stylesheet draws its square in front of
  // the value, in the colour this variable carries, for the same reason the
  // two marks above are the stylesheet's.
  if (s.colour !== undefined) cls += " hv-chip-colour";
  // A structure read on one row, drawn a field at a time. With no name in
  // front, the empty name is taken out of the row so its gap goes with it,
  // which is what `chipWidth` measures.
  const pieces = extra ? null : piecedLine(c);
  if (pieces !== null) cls += name === "" ? " hv-chip-pieced hv-chip-bare" : " hv-chip-pieced";
  // A field whose length, count, type or position another field decided. The
  // mark is a corner the stylesheet paints as a background, so it takes no
  // room: a chip that grew when the answer arrived would move its row. The
  // answer is asked of the page for the same reason `isTable` is, and is null
  // until the page has worked it out (`HexView.learnOrigins`).
  const origin = s.gap || c.carried ? null : (originNote?.(s.path) ?? null);
  if (origin !== null) cls += " hv-chip-derived";
  if (el.className !== cls) el.className = cls;
  if (s.colour !== undefined) el.style.setProperty("--chip-colour", s.colour);
  else el.style.removeProperty("--chip-colour");
  setText(el.firstElementChild as HTMLElement, name);
  const shown = extra ? continuedDetail(detail) : detail;
  const path = [...s.trail, s.name].join(" ");
  const value = el.lastElementChild as HTMLElement;
  if (pieces !== null) {
    setLeadText(value, "");
    fillSegments(value, planSegments(pieces, path));
  } else {
    setLeadText(value, shown);
    if (value.childElementCount > 0) fillSegments(value, []);
  }
  // What the field is, for the tooltips that name it. Nothing for a structure
  // the template wrote to hold one value in several fields: the name on such a
  // structure is the template's own and names nothing a reader of the format
  // could look up.
  const typed = s.inline ? "" : ` · ${s.type}`;
  let title: string;
  let label: string | null = null;
  if (c.run.length > 0) {
    // The first few, by number and value, so the reader can see what kind
    // of thing the run is without opening it.
    const first = c.run.slice(0, 6).map((e) => `${e.name} ${chipDetail(e)}`);
    if (c.run.length > first.length) first.push("…");
    title = `${s.trail.join(" ")} · ${s.type} · ${detail}: ${first.join(", ")}`;
  } else if (s.gap) {
    // A run that stopped short leaves what it could not read as a gap, and
    // says why: the value the core puts on such a gap is the reason.
    const inside = path.trim() === "" ? "" : ` Inside: ${path}`;
    title = `${s.value === "" ? `No field covers these ${detail}.` : `Could not be read: ${s.value}.`}${inside}`;
  } else if (c.carried) {
    // The arrow says "this began further up", which a screen reader cannot
    // see and a first-time reader should not have to work out.
    title = `Starts above the visible rows: ${path}, ${detail}\nAlt+↑ goes to its start.`;
    label = `starts above: ${name}, ${detail}`;
  } else if (c.element === true) {
    // The chip shows its value and nothing else, so which element it is has to
    // be said in words: on screen that is its place in the row, which a reader
    // going through the column one button at a time never sees.
    title = `${path}${typed}`;
    label = `${s.name} ${detail}`;
  } else {
    title = `${path}${typed}`;
  }
  // The separators between segments are drawn by the stylesheet, which a
  // screen reader does not read: the words go on the chip.
  if (pieces !== null && label === null) label = name === "" ? detail : `${name} ${detail}`;
  // Said in words as well as drawn: a glyph in a corner is a thing to work
  // out, and this is the one chip whose second gesture does something a reader
  // has no way of guessing.
  if (s.opens) title = `${title}\n${OPENS}`;
  // What is wrong with the value, on its own line: the mark on the chip only
  // says look here, and this is the hover that says what at.
  if (s.problem !== undefined) title = `${title}\n${s.problem.text}`;
  if (s.copy_differs !== undefined) title = `${title}\n${s.copy_differs}`;
  // Why the bytes the chip counts cannot be read, a line for each reason.
  if (s.unread !== undefined) title = `${title}\n${s.unread.why}`;
  if (inside !== null) {
    title = `${title}\n${inside.words}`;
    label = `${label ?? `${name} ${detail}`}, ${inside.words}`;
  }
  // Which fields decided this one, a line each: the words for the corner mark.
  if (origin !== null) title = `${title}\n${origin}`;
  if (el.title !== title) el.title = title;
  if (label === null) el.removeAttribute("aria-label");
  else el.setAttribute("aria-label", label);
  el._path = s.gap ? undefined : s.path;
  // The whole run, when this chip folded one. `expandRuns`'s note says the run
  // is one pick; it was one pick of the first element until this, so pressing
  // `elements 2 values` marked one of the two and the reader was told the
  // chip's count was wrong. The elements of a run are consecutive siblings
  // with nothing between them -- a gap is not foldable, so a gap ends a run --
  // so the first one's start and the last one's end are the run's extent and
  // nothing else falls inside it.
  const last = c.run[c.run.length - 1];
  el._runEnd = last === undefined ? undefined : last.offset_bits + last.size_bits;
  el._from = s.offset_bits;
  el._to = el._runEnd ?? s.offset_bits + s.size_bits;
  el._go = undefined;
  // Read back by the view's own listener rather than by a handler per chip:
  // there are six hundred of these on screen and they are reused across
  // redraws, so what a chip offers has to live on the element.
  if (s.opens) el.dataset["opens"] = s.path.join(".");
  else delete el.dataset["opens"];
  // A run of elements the file keeps as a table. The chip stands for the run,
  // so the list it opens is the run's own list: the chip that folded a run is
  // drawn on the first element, and one the core folded is the list itself.
  const list = c.run.length > 0 ? s.path.slice(0, -1) : s.path;
  const run = !s.gap && (c.run.length > 0 || s.count > 1);
  if (run && isTable?.(list) === true) {
    el.dataset["table"] = list.join(".");
    if (el.title !== `${title}\n${OPENS_TABLE}`) el.title = `${title}\n${OPENS_TABLE}`;
  } else delete el.dataset["table"];
  el.disabled = s.gap;
}

/** The mark and the words for a chip over a structure with wrong values in it.
 *  Null when none of those read so far is wrong. */
function wrongInside(s: Span): { readonly cls: string; readonly words: string } | null {
  const [invalid, unrecognised] = s.problems_within;
  if (invalid + unrecognised === 0) return null;
  return { cls: invalid > 0 ? " hv-chip-invalid" : " hv-chip-undefined", words: PROBLEMS.inside(invalid, unrecognised) };
}

/** Empty a chip's value, keeping any segment elements it has (hidden). */
function clearValue(el: ChipEl): void {
  const value = el.lastElementChild as HTMLElement;
  setLeadText(value, "");
  if (value.childElementCount > 0) fillSegments(value, []);
}

/**
 * A chip that names something in front of the field it is about: the list
 * element the field starts (`[1] orientation`), or what holds the offset that
 * placed it (`← [0] image description`). Pressing it selects that element, or
 * goes to that offset.
 */
function fillLead(el: ChipEl, c: Chip, text: ChipText, originNote?: (path: readonly number[]) => string | null): void {
  const s = c.span;
  // The chip that starts a list element says what placed that element, the
  // way a field's chip does: a section's label is where a reader looks to
  // find out which header put the section there.
  const origin = c.lead === "from" ? null : (originNote?.(s.path) ?? null);
  const inside = c.lead === "from" ? null : wrongInside(s);
  const cls = c.lead === "from" ? "hv-chip hv-chip-lead hv-chip-from" : `hv-chip hv-chip-lead${origin === null ? "" : " hv-chip-derived"}${inside?.cls ?? ""}`;
  if (el.className !== cls) el.className = cls;
  el.style.removeProperty("--chip-colour");
  setText(el.firstElementChild as HTMLElement, text.name);
  clearValue(el);
  const at = formatOffset(s.offset_bits);
  const title =
    c.lead === "from"
      ? `The offset at ${at}, in ${s.name}, points here. Click to go to it.`
      : `${s.name}${s.size_bits === 0 ? "" : `: ${chipDetail({ ...s, kind: "bytes" })} from ${at}`}. Click to select it.${inside === null ? "" : `\n${inside.words}`}${origin === null ? "" : `\n${origin}`}`;
  if (el.title !== title) el.title = title;
  el.setAttribute("aria-label", c.lead === "from" ? `Pointed to from ${s.name}` : `Start of ${s.name}${inside === null ? "" : `, ${inside.words}`}`);
  el._path = s.path;
  el._runEnd = undefined;
  el._from = s.offset_bits;
  el._to = s.offset_bits + s.size_bits;
  el._go = c.lead === "from";
  delete el.dataset["opens"];
  delete el.dataset["table"];
  el.disabled = false;
}

/** What a chip marked as holding a file says on the end of its tooltip. Kept
 *  here rather than in `strings.ts` because this module is loaded by the tests
 *  under `node --test`, which will not follow a `.js` specifier from a `.ts`
 *  file. */
const OPENS = "Double-click to open these bytes as a document of their own";

/** And what a chip standing for a run of records says. Same gesture, same
 *  place in the tooltip, and here for the same reason as `OPENS`. */
const OPENS_TABLE = "Double-click to view as table";

/** The chip that stands for what is not drawn: its text and its tooltip, given
 *  how many there are and the names of the first few. `beyond` is how many
 *  there are past the entries the block was given. */
export type RestChip = { readonly beyond: number; readonly say: (left: number, named: string) => { readonly text: string; readonly title: string } };

const STARTS_ON_ROW: RestChip = {
  beyond: 0,
  say: (left, named) => ({ text: `+${left}`, title: `${left} more ${left === 1 ? "field starts" : "fields start"} on this row: ${named}` }),
};

/**
 * Put the chips a block wants into it, reusing the elements already there and
 * only adding or dropping one when the count changes.
 *
 * `tail` adds the note that the column has stopped listing fields, which
 * belongs to the last block on the last row rather than to any one field.
 * `restChip` is what the count of what did not fit says.
 */
export function fillNote(
  el: HTMLElement,
  b: ChipBlock | null,
  continued: boolean,
  tail: boolean,
  onPick: ChipPick,
  isTable?: (path: readonly number[]) => boolean,
  originNote?: (path: readonly number[]) => string | null,
  restChip: RestChip = STARTS_ON_ROW,
): void {
  const n = b === null ? 0 : b.shown;
  const rest = b !== null && b.entries.length - b.shown + restChip.beyond > 0;
  const want = n + (rest ? 1 : 0) + (tail ? 1 : 0);
  // The table of a folded run's values is the last thing in the block and is
  // not a chip: it is written by `valuecells.ts` and only counted here, so
  // that a chip added or hidden does not land on top of it.
  const vals = valsOf(el);
  const chips = el.childElementCount - (vals === null ? 0 : 1);
  for (let i = chips; i < want; i++) el.insertBefore(newChip(onPick), vals);
  // Spare chips are hidden rather than taken away. A row that scrolls into
  // one with fewer fields would otherwise drop the element a finger is
  // resting on, and a touch whose element leaves the document is one the
  // browser calls off, which stops the drag that is scrolling the view.
  for (let i = 0; i < Math.max(chips, want); i++) {
    const c = el.children[i] as HTMLElement;
    if (c.hidden !== i >= want) c.hidden = i >= want;
  }
  // A block with nothing showing takes no room, the same as one with no
  // children. Only above and below the bytes: the column beside them holds
  // its width whether or not this row has a field.
  el.classList.toggle("hv-empty", want === 0 && (vals === null || vals.classList.contains("hv-empty")));
  for (let i = 0; i < n && b !== null; i++) {
    fillChip(el.children[i] as ChipEl, b.entries[i] as Chip, b.texts[i] as ChipText, continued, isTable, originNote);
  }
  let at = n;
  if (rest && b !== null) {
    const left = b.entries.slice(b.shown);
    const named = left.slice(0, 8).map((c) => chipLabel(c));
    const all = left.length + restChip.beyond;
    if (named.length > 0 && all > named.length) named.push("…");
    const said = restChip.say(all, named.join(", "));
    fillPlain(el.children[at] as ChipEl, "hv-chip-rest", said.text, said.title);
    at++;
  }
  if (tail) {
    fillPlain(
      el.children[at] as ChipEl,
      "",
      "more fields below",
      `The field column shows up to ${SPAN_LIMIT} fields at a time. Scroll down to see the rest.`,
    );
  }
}

/**
 * How wide the chips' own text is drawn, read off a chip that has been. A
 * chip's name is bold sans and its value mono, so counting characters at
 * one width was wrong for both, and wrong by enough to predict three lines
 * where the browser drew four.
 *
 * Null until a chip exists to read a font from; the caller keeps the
 * character count until then and draws once more when this arrives.
 */
export function readChipFonts(root: HTMLElement): ChipMeasure | null {
  const nameEl = root.querySelector(".hv-chip > b") as HTMLElement | null;
  if (nameEl === null) return null;
  const valEl = root.querySelector(".hv-chip-val") as HTMLElement | null;
  const ctx = document.createElement("canvas").getContext("2d");
  if (ctx === null) return null;
  // Built from the longhands: what `font` computes to is not something every
  // browser will hand back whole.
  const font = (el: HTMLElement): string => {
    const s = getComputedStyle(el);
    return `${s.fontStyle} ${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
  };
  const nameFont = font(nameEl);
  const valFont = valEl === null ? nameFont : font(valEl);
  const width = (f: string, s: string): number => {
    ctx.font = f;
    return ctx.measureText(s).width;
  };
  return { name: (s) => width(nameFont, s), value: (s) => width(valFont, s) };
}
