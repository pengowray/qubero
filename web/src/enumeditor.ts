// The inspector's editor for a field whose type is an enum.
//
// An enum's value is one of a list the format defines, so it is picked from
// that list rather than typed: the value reads as its name and its number
// (`SHORT_BINUNICODE 0x8c`), and the list is the editor. A short list sits
// open under the value; a long one opens from a button, with a filter. Either
// way the last row takes a number the format does not define, which Qubero
// writes like any other.
//
// The element is built once and kept: the inspector draws itself again on
// every cursor move and after every write, and a list the reader has opened
// and typed a filter into must not be thrown away by that.
//
// `.ts` on the imports for the reason `chipplan.ts` gives: the pure part of
// this file is tested under `node --test`.
import type { EnumInfo } from "./doc.ts";
import { ENUMS } from "./strings.ts";

/** Lists of up to this many values sit open under the value; longer ones open
 *  from a button. Twelve rows of 24 px is about the height of the rest of the
 *  field's panel. */
export const ENUM_OPEN_MAX = 12;

type Case = EnumInfo["cases"][number];

/** A number the way the format writes it: hex for an enum declared in hex. */
export function enumNumber(v: number, hex: boolean): string {
  return hex && v >= 0 ? `0x${v.toString(16)}` : String(v);
}

/** The value as the editor shows it: its name and then its number. */
export function enumValueText(info: EnumInfo): string {
  const known = info.cases.find((c) => c.value === info.current);
  const name = known?.name ?? (info.named === "" ? null : info.named);
  return ENUMS.value(name, enumNumber(info.current, info.hex));
}

/** The line under the value when it is not one of the defined values, or null
 *  when it is. */
export function enumNote(info: EnumInfo): string | null {
  if (info.cases.some((c) => c.value === info.current)) return null;
  const n = enumNumber(info.current, info.hex);
  return info.named === "" ? ENUMS.notDefined(n) : ENUMS.namedOutside(n, info.named);
}

/** The cases a filter keeps: a name containing it, ignoring case, or a number
 *  that starts with it in either base. `0x8`, `8c` and `140` all find
 *  `SHORT_BINUNICODE 0x8c`. */
export function filterCases(cases: readonly Case[], query: string): Case[] {
  const q = query.trim().toLowerCase();
  if (q === "") return [...cases];
  const hexDigits = q.startsWith("0x") ? q.slice(2) : q;
  return cases.filter((c) => {
    if (c.name.toLowerCase().includes(q)) return true;
    if (String(c.value).startsWith(q)) return true;
    return c.value >= 0 && hexDigits !== "" && c.value.toString(16).startsWith(hexDigits) && /^[0-9a-f]+$/.test(hexDigits);
  });
}

/** What the Other number box hands to the write: decimal digits, with a `0x`
 *  number turned into them. Null for an empty box. Anything else goes through
 *  as typed, and the write says what is wrong with it. */
export function otherNumber(text: string): string | null {
  const t = text.trim();
  if (t === "") return null;
  if (/^-?0x[0-9a-f]+$/i.test(t)) {
    const neg = t.startsWith("-");
    const v = BigInt(neg ? t.slice(1) : t);
    return (neg ? -v : v).toString();
  }
  return t;
}

/** The cases as one string, to tell whether a redraw brings a different list.
 *  The inspector asks for the type again on every draw and gets a new array
 *  each time, so the arrays themselves are never the same. */
export function casesKey(cases: readonly Case[]): string {
  return cases.map((c) => `${c.value}:${c.name}`).join("\n");
}

/** Write a value: the field's path and the number as decimal text. Returns
 *  null when it was written, or the message saying why it was not. */
export type EnumApply = (path: readonly number[], text: string) => string | null;

/** Keys a box in the editor lets go on up the page: Escape, which closes the
 *  drop-down, and undo and redo. */
function passesOn(e: KeyboardEvent): boolean {
  if (e.key === "Escape") return true;
  const k = e.key.toLowerCase();
  return (e.ctrlKey || e.metaKey) && (k === "z" || k === "y");
}

let nextId = 0;

export class EnumEditor {
  readonly el: HTMLElement;
  private readonly valueLine: HTMLElement;
  private readonly note: HTMLElement;
  private readonly head: HTMLElement;
  /** The open list, for twelve values or fewer. */
  private readonly list: HTMLElement;
  /** The drop-down, for more. */
  private readonly drop: HTMLElement;
  private readonly button: HTMLButtonElement;
  private readonly buttonText: HTMLElement;
  private readonly popup: HTMLElement;
  private readonly filter: HTMLInputElement;
  private readonly options: HTMLElement;
  private readonly empty: HTMLElement;
  /** The Other number row, moved between the open list and the popup. */
  private readonly other: HTMLElement;
  private readonly otherInput: HTMLInputElement;
  /** Why the last Other number was not written, under its row. */
  private readonly otherError: HTMLElement;
  private readonly id = `enum-${nextId++}`;

  private info: EnumInfo | null = null;
  private casesKey = "";
  private path: readonly number[] = [];
  private editable = false;
  /** The cases the filter keeps, in the popup, and which of them the arrow
   *  keys are on. */
  private shown: Case[] = [];
  private active = -1;
  private readonly onOutside = (e: PointerEvent): void => {
    if (e.target instanceof Node && !this.drop.contains(e.target)) this.close(false);
  };

  private readonly apply: EnumApply;

  constructor(apply: EnumApply) {
    this.apply = apply;
    this.el = document.createElement("div");
    this.el.className = "enum-ed";
    this.el.hidden = true;

    this.valueLine = document.createElement("div");
    this.valueLine.className = "enum-value";
    this.note = document.createElement("p");
    this.note.className = "insp-type-note";
    this.note.hidden = true;
    this.head = document.createElement("div");
    this.head.className = "insp-type-head enum-head";
    this.list = document.createElement("div");
    this.list.className = "enum-list";
    this.list.setAttribute("role", "group");
    this.list.id = `${this.id}-list`;
    this.head.id = `${this.id}-head`;
    this.list.setAttribute("aria-labelledby", this.head.id);
    this.list.addEventListener("click", (e) => this.onRowClick(e));

    this.drop = document.createElement("div");
    this.drop.className = "enum-drop";
    this.button = document.createElement("button");
    this.button.type = "button";
    this.button.className = "enum-button";
    this.button.setAttribute("aria-haspopup", "listbox");
    this.button.setAttribute("aria-expanded", "false");
    this.buttonText = document.createElement("span");
    this.buttonText.className = "enum-button-text";
    const caret = document.createElement("span");
    caret.className = "enum-caret";
    caret.setAttribute("aria-hidden", "true");
    caret.textContent = "▾";
    this.button.append(this.buttonText, caret);
    this.button.addEventListener("click", () => (this.popup.hidden ? this.open() : this.close(true)));
    this.button.addEventListener("keydown", (e) => {
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && this.popup.hidden) {
        e.preventDefault();
        this.open();
      }
    });

    this.popup = document.createElement("div");
    this.popup.className = "enum-popup";
    this.popup.hidden = true;
    this.filter = document.createElement("input");
    this.filter.type = "text";
    this.filter.className = "enum-filter";
    this.filter.placeholder = ENUMS.filter;
    this.filter.setAttribute("aria-label", ENUMS.filter);
    this.filter.setAttribute("role", "combobox");
    this.filter.setAttribute("aria-autocomplete", "list");
    this.filter.setAttribute("aria-expanded", "true");
    this.filter.spellcheck = false;
    this.filter.autocomplete = "off";
    this.filter.addEventListener("input", () => {
      this.shown = filterCases(this.info?.cases ?? [], this.filter.value);
      this.active = this.shown.length > 0 ? 0 : -1;
      this.drawOptions();
    });
    this.filter.addEventListener("keydown", (e) => this.onFilterKey(e));
    this.options = document.createElement("div");
    this.options.className = "enum-list enum-options";
    this.options.setAttribute("role", "listbox");
    this.options.id = `${this.id}-options`;
    this.filter.setAttribute("aria-controls", this.options.id);
    this.options.addEventListener("click", (e) => this.onRowClick(e));
    this.empty = document.createElement("p");
    this.empty.className = "insp-type-note enum-empty";
    this.empty.hidden = true;
    this.popup.append(this.filter, this.options, this.empty);
    this.popup.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        this.close(true);
      }
    });
    // Focus that leaves the drop-down, by Tab or by a click on another
    // control, closes it without writing, as a click outside does. A blur to
    // nowhere (a click on the popup's own padding, or the window losing focus)
    // leaves it open.
    this.drop.addEventListener("focusout", (e) => {
      const to = e.relatedTarget;
      if (to instanceof Node && !this.drop.contains(to)) this.close(false);
    });
    this.drop.append(this.button, this.popup);

    this.other = document.createElement("div");
    this.other.className = "enum-other";
    const otherLabel = document.createElement("label");
    otherLabel.className = "enum-other-label";
    otherLabel.textContent = ENUMS.other;
    this.otherInput = document.createElement("input");
    this.otherInput.type = "text";
    this.otherInput.inputMode = "numeric";
    this.otherInput.className = "enum-other-input";
    this.otherInput.spellcheck = false;
    this.otherInput.autocomplete = "off";
    this.otherInput.id = `${this.id}-other`;
    otherLabel.htmlFor = this.otherInput.id;
    const otherApply = document.createElement("button");
    otherApply.type = "button";
    otherApply.className = "enum-other-apply";
    otherApply.textContent = ENUMS.apply;
    otherApply.addEventListener("click", () => this.applyOther());
    this.otherInput.addEventListener("input", () => this.showError(null));
    this.otherInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        this.applyOther();
      }
      // Keys typed into the box stay out of the page's shortcuts. Escape goes
      // on, so the drop-down this row sits in closes, and so do undo and redo,
      // which the inspector takes when the box is empty.
      if (!passesOn(e)) e.stopPropagation();
    });
    const otherRow = document.createElement("div");
    otherRow.className = "enum-other-row";
    otherRow.append(otherLabel, this.otherInput, otherApply);
    this.otherError = document.createElement("p");
    this.otherError.className = "insp-type-note enum-other-error";
    this.otherError.id = `${this.id}-other-error`;
    this.otherError.setAttribute("role", "alert");
    this.otherError.hidden = true;
    this.other.append(otherRow, this.otherError);

    // The note about an undefined value goes last, under the Other number
    // row: when it comes and goes, the rows above it stay where they are, so
    // a second click lands on the row it was aimed at.
    this.el.append(this.valueLine, this.drop, this.head, this.list, this.other, this.note);
  }

  /** Show a field's value and its list. Called on every draw of the
   *  inspector: the list is drawn again only when it would say something
   *  else, and an open drop-down stays open on the same field. */
  show(info: EnumInfo, path: readonly number[], editable: boolean): void {
    const samePath = this.info !== null && path.join(",") === this.path.join(",");
    if (!samePath) this.close(false);
    const key = casesKey(info.cases);
    const changed = !samePath || this.info?.current !== info.current || this.casesKey !== key || this.editable !== editable;
    if (!samePath) this.showError(null);
    this.info = info;
    this.casesKey = key;
    this.path = path;
    this.editable = editable;
    this.el.hidden = false;
    const text = enumValueText(info);
    const long = info.cases.length > ENUM_OPEN_MAX;
    const note = enumNote(info);
    this.note.hidden = note === null;
    this.note.textContent = note ?? "";
    // A short list is the editor, under the value; a long one opens from the
    // button, which says the value itself.
    this.valueLine.hidden = long;
    this.valueLine.textContent = text;
    this.drop.hidden = !long;
    this.buttonText.textContent = text;
    this.head.hidden = long;
    this.list.hidden = long;
    this.head.textContent = ENUMS.heading(info.cases.length);
    this.other.hidden = !editable;
    // In the popup for a long list, under the open list for a short one.
    const home = long ? this.popup : this.el;
    if (this.other.parentElement !== home) home.append(this.other);
    if (!changed) return;
    if (!long) this.drawRows(this.list, info.cases, -1);
    else if (!this.popup.hidden) {
      this.shown = filterCases(info.cases, this.filter.value);
      if (this.active >= this.shown.length) this.active = this.shown.length - 1;
      this.drawOptions(false);
    }
  }

  hide(): void {
    this.close(false);
    this.el.hidden = true;
    this.info = null;
  }

  private open(): void {
    if (this.info === null) return;
    this.popup.hidden = false;
    this.button.setAttribute("aria-expanded", "true");
    this.filter.value = "";
    this.shown = [...this.info.cases];
    this.active = this.shown.findIndex((c) => c.value === this.info?.current);
    this.drawOptions(true);
    this.filter.focus({ preventScroll: true });
    this.revealPopup();
    document.addEventListener("pointerdown", this.onOutside, true);
  }

  private close(refocus: boolean): void {
    if (this.popup.hidden) return;
    this.popup.hidden = true;
    this.button.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", this.onOutside, true);
    if (refocus) this.button.focus();
  }

  /** In a short inspector, a phone's, the list opens below the fold. Scroll
   *  the pane up to show it, but no further than the button: the button says
   *  the current value, and must stay in sight while picking another. */
  private revealPopup(): void {
    let pane = this.drop.parentElement;
    while (pane !== null && !(pane.scrollHeight > pane.clientHeight && /(auto|scroll)/.test(getComputedStyle(pane).overflowY))) pane = pane.parentElement;
    if (pane === null) return;
    const box = pane.getBoundingClientRect();
    const below = this.popup.getBoundingClientRect().bottom - box.bottom;
    const room = this.button.getBoundingClientRect().top - box.top;
    if (below > 0 && room > 0) pane.scrollTop += Math.min(below, room);
  }

  /** Draw the popup's rows. `scroll` brings the active row into view: on
   *  opening and on an arrow key, not on a redraw that came from elsewhere,
   *  which would undo the reader's own scrolling. */
  private drawOptions(scroll = true): void {
    this.drawRows(this.options, this.shown, this.active);
    const q = this.filter.value.trim();
    this.empty.hidden = this.shown.length > 0;
    this.empty.textContent = this.shown.length > 0 ? "" : ENUMS.noMatch(q);
    const at = this.options.children[this.active] as HTMLElement | undefined;
    if (at !== undefined) {
      this.filter.setAttribute("aria-activedescendant", at.id);
      // The list's own scroll only: `scrollIntoView` would scroll the
      // inspector too, and take the button out of sight.
      if (scroll) {
        const top = at.offsetTop - this.options.offsetTop;
        const list = this.options;
        if (top < list.scrollTop) list.scrollTop = top;
        else if (top + at.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = top + at.offsetHeight - list.clientHeight;
      }
    } else this.filter.removeAttribute("aria-activedescendant");
  }

  /** One row per case: the mark, the name and the number. The current value
   *  is marked with a tick as well as a tint.
   *
   *  The open list's rows are buttons, reached with Tab like any other. The
   *  drop-down's rows are options of a list box: focus stays in the filter,
   *  and the arrow keys move between rows. */
  private drawRows(host: HTMLElement, cases: readonly Case[], active: number): void {
    const info = this.info;
    if (info === null) return;
    const buttons = host === this.list;
    while (host.childElementCount > cases.length) host.lastElementChild?.remove();
    while (host.childElementCount < cases.length) {
      const row = document.createElement(buttons ? "button" : "div");
      row.className = "insp-case enum-row";
      if (row instanceof HTMLButtonElement) row.type = "button";
      else row.setAttribute("role", "option");
      const mark = document.createElement("span");
      mark.className = "insp-mark";
      mark.setAttribute("aria-hidden", "true");
      const name = document.createElement("span");
      name.className = "insp-case-name";
      const num = document.createElement("span");
      num.className = "insp-case-num";
      row.append(mark, name, num);
      host.append(row);
    }
    for (const [i, c] of cases.entries()) {
      const row = host.children[i] as HTMLElement;
      const here = c.value === info.current;
      row.id = `${host.id}-${i}`;
      row.dataset["value"] = String(c.value);
      row.classList.toggle("is-current", here);
      row.classList.toggle("is-active", i === active);
      row.classList.toggle("is-fixed", !this.editable);
      if (buttons) row.setAttribute("aria-current", String(here));
      else row.setAttribute("aria-selected", String(here));
      if (this.editable) row.removeAttribute("aria-disabled");
      else row.setAttribute("aria-disabled", "true");
      (row.children[0] as HTMLElement).textContent = here ? "✓" : "";
      (row.children[1] as HTMLElement).textContent = c.name;
      (row.children[2] as HTMLElement).textContent = enumNumber(c.value, info.hex);
    }
  }

  private onRowClick(e: MouseEvent): void {
    if (!(e.target instanceof Element)) return;
    const row = e.target.closest<HTMLElement>(".enum-row");
    const v = row?.dataset["value"];
    if (v === undefined) return;
    this.pick(Number(v));
  }

  private onFilterKey(e: KeyboardEvent): void {
    const n = this.shown.length;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (n === 0) return;
      const step = e.key === "ArrowDown" ? 1 : -1;
      this.active = this.active < 0 ? 0 : (this.active + step + n) % n;
      this.drawOptions();
    } else if (e.key === "Home" || e.key === "End") {
      if (n === 0) return;
      e.preventDefault();
      this.active = e.key === "Home" ? 0 : n - 1;
      this.drawOptions();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const c = this.shown[this.active];
      if (c !== undefined) this.pick(c.value);
    }
    // Keys typed into the filter stay out of the page's shortcuts, except
    // those `passesOn` lets through.
    if (!passesOn(e)) e.stopPropagation();
  }

  /** Write a defined value. A field that cannot be written shows its list
   *  and nothing happens on a press. */
  private pick(value: number): void {
    if (!this.editable) return;
    this.close(true);
    if (value === this.info?.current) return;
    this.showError(this.apply(this.path, String(value)));
  }

  /** Write the Other number. On success the box empties and a drop-down
   *  closes; when the write is refused, the popup stays open with the number
   *  still in the box and the reason under it, so it can be corrected. */
  private applyOther(): void {
    if (!this.editable) return;
    const v = otherNumber(this.otherInput.value);
    if (v === null) return;
    const error = this.apply(this.path, v);
    this.showError(error);
    if (error !== null) {
      this.otherInput.focus();
      return;
    }
    this.otherInput.value = "";
    this.close(true);
  }

  private showError(message: string | null): void {
    this.otherError.hidden = message === null;
    this.otherError.textContent = message ?? "";
    if (message === null) this.otherInput.removeAttribute("aria-describedby");
    else this.otherInput.setAttribute("aria-describedby", this.otherError.id);
  }
}
