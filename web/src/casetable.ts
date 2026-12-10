/**
 * The case list of one big switch, docked at the right of the Diagram board.
 *
 * A switch with more cases than its box draws lists the rest here: every
 * case, with its key, the type it picks and how many the open file holds,
 * plus the enum values no case names, which take the default. Clicking a case
 * adds it to the box, so its type is drawn too; clicking an added one takes
 * it out again. The filter and the sort are the reader's way through 400
 * cases; "One row per case type" folds the cases that pick the same type into
 * one row.
 */
import "./toggleseg.css";
import type { DiagramBox } from "./doc.ts";
import { DIAGRAM } from "./strings.ts";
import { rememberChoice, storedNumber } from "./stored.ts";
import { arrangeRows, tableRows, type RowCounts, type TableGrouping, type TableSort } from "./switchcases.ts";

const WIDTH_KEY = "qubero.diagram.caseListWidth";
const MIN_WIDTH = 260;
const DEFAULT_WIDTH = 380;

/** What the panel is showing, handed over each time the drawing changes. */
export type CaseTableState = {
  box: DiagramBox;
  counts: RowCounts;
  /** Whether a count is in, so "In this file" says something. */
  counted: boolean;
  /** Rows drawn in the box: found, first in template order, or added. */
  inline: ReadonlySet<number>;
  /** Rows the reader added. */
  added: ReadonlySet<number>;
  /** "Hide types not found in this file" is on and the count is in: list
   *  only the cases the file holds. */
  onlyFound: boolean;
};

export class CaseTable {
  readonly el: HTMLElement;
  private readonly title: HTMLElement;
  private readonly facts: HTMLElement;
  private readonly filterBox: HTMLInputElement;
  private readonly perBtns: HTMLButtonElement[] = [];
  private readonly body: HTMLTableSectionElement;
  private readonly heads: HTMLButtonElement[] = [];
  private readonly empty: HTMLElement;
  private state: CaseTableState | null = null;
  private per: TableGrouping = "tag";
  private sort: TableSort = { by: "tag", down: false };
  /** The switch box key the panel is open on, or null when closed. */
  key: string | null = null;

  onToggle: (key: string, row: number, add: boolean) => void = () => {};
  onClose: () => void = () => {};

  constructor() {
    this.el = document.createElement("aside");
    this.el.className = "dv-cases";
    this.el.hidden = true;
    this.el.setAttribute("aria-label", DIAGRAM.caseList.label);
    this.el.style.width = `${Math.max(MIN_WIDTH, storedNumber(WIDTH_KEY, DEFAULT_WIDTH))}px`;

    // Dragged to make the panel wider or narrower. Remembered, since a
    // reader who wants it wide wants it wide next time.
    const grip = document.createElement("div");
    grip.className = "dv-cases-grip";
    grip.title = DIAGRAM.caseList.resize;
    grip.addEventListener("pointerdown", (ev) => {
      ev.preventDefault();
      grip.setPointerCapture(ev.pointerId);
      const startX = ev.clientX;
      const startW = this.el.getBoundingClientRect().width;
      const move = (e: PointerEvent): void => {
        const max = Math.max(MIN_WIDTH, (this.el.parentElement?.getBoundingClientRect().width ?? 1200) - 160);
        const w = Math.min(max, Math.max(MIN_WIDTH, startW + (startX - e.clientX)));
        this.el.style.width = `${Math.round(w)}px`;
      };
      const up = (): void => {
        grip.removeEventListener("pointermove", move);
        grip.removeEventListener("pointerup", up);
        rememberChoice(WIDTH_KEY, String(Math.round(this.el.getBoundingClientRect().width)));
      };
      grip.addEventListener("pointermove", move);
      grip.addEventListener("pointerup", up);
    });

    const head = document.createElement("div");
    head.className = "dv-cases-head";
    this.title = document.createElement("h2");
    this.title.className = "dv-cases-title";
    const close = document.createElement("button");
    close.type = "button";
    close.className = "dv-cases-close";
    close.textContent = "×";
    close.title = DIAGRAM.caseList.close;
    close.setAttribute("aria-label", DIAGRAM.caseList.close);
    close.addEventListener("click", () => this.onClose());
    head.append(this.title, close);

    this.facts = document.createElement("div");
    this.facts.className = "dv-cases-facts";

    const tools = document.createElement("div");
    tools.className = "dv-cases-tools";
    this.filterBox = document.createElement("input");
    this.filterBox.type = "search";
    this.filterBox.placeholder = DIAGRAM.caseList.filter;
    this.filterBox.setAttribute("aria-label", DIAGRAM.caseList.filter);
    this.filterBox.addEventListener("input", () => this.render());
    const perLabel = document.createElement("span");
    perLabel.className = "dv-cases-per";
    perLabel.textContent = DIAGRAM.caseList.perLabel;
    const seg = document.createElement("span");
    seg.className = "toggle-seg";
    for (const [value, text] of [
      ["tag", DIAGRAM.caseList.perTag],
      ["type", DIAGRAM.caseList.perType],
    ] as const) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = text;
      b.dataset["per"] = value;
      b.addEventListener("click", () => {
        this.per = value;
        this.render();
      });
      this.perBtns.push(b);
      seg.append(b);
    }
    tools.append(this.filterBox, perLabel, seg);

    const scroll = document.createElement("div");
    scroll.className = "dv-cases-scroll";
    const table = document.createElement("table");
    table.className = "dv-cases-table";
    const thead = document.createElement("thead");
    const hr = document.createElement("tr");
    for (const [by, text] of [
      ["tag", DIAGRAM.caseList.colTag],
      ["type", DIAGRAM.caseList.colCase],
      ["count", DIAGRAM.caseList.colCount],
    ] as const) {
      const th = document.createElement("th");
      th.scope = "col";
      if (by === "count") th.className = "is-num";
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = text;
      b.dataset["by"] = by;
      b.title = DIAGRAM.caseList.sortTitle;
      b.addEventListener("click", () => {
        // A count reads best most first; words read best A to Z.
        this.sort = this.sort.by === by ? { by, down: !this.sort.down } : { by, down: by === "count" };
        this.render();
      });
      this.heads.push(b);
      th.append(b);
      hr.append(th);
    }
    thead.append(hr);
    this.body = document.createElement("tbody");
    table.append(thead, this.body);
    this.empty = document.createElement("div");
    this.empty.className = "dv-cases-empty";
    this.empty.hidden = true;
    scroll.append(table, this.empty);

    this.el.append(grip, head, this.facts, tools, scroll);
    this.el.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape") {
        ev.stopPropagation();
        this.onClose();
      }
    });
  }

  /** Open on a switch, or bring it up to date with the drawing. A different
   *  switch starts with an empty filter and template order. */
  show(state: CaseTableState): void {
    if (this.key !== state.box.key) {
      this.filterBox.value = "";
      this.sort = { by: "tag", down: false };
      this.per = "tag";
    }
    this.key = state.box.key;
    this.state = state;
    this.el.hidden = false;
    this.render();
  }

  hide(): void {
    this.key = null;
    this.state = null;
    this.el.hidden = true;
  }

  private render(): void {
    const st = this.state;
    if (st === null) return;
    const { box } = st;
    this.title.textContent = box.name;
    this.title.title = box.switch?.full_title || box.name;
    const n = box.rows.length - 1;
    let found = 0;
    for (let r = 0; r < n; r++) if ((st.counts(r) ?? 0) > 0) found++;
    this.facts.textContent = DIAGRAM.caseList.facts(n, st.counted ? found : null, box.switch?.unnamed.length ?? 0);
    for (const b of this.perBtns) b.setAttribute("aria-pressed", String(b.dataset["per"] === this.per));
    for (const b of this.heads) {
      const on = b.dataset["by"] === this.sort.by;
      b.closest("th")?.setAttribute("aria-sort", on ? (this.sort.down ? "descending" : "ascending") : "none");
      b.classList.toggle("is-sorted", on);
      b.dataset["dir"] = on ? (this.sort.down ? "▼" : "▲") : "";
    }
    const all = tableRows(box, st.counts, this.per, DIAGRAM.andMore);
    const listed = st.onlyFound ? all.filter((r) => r.count !== null && r.count > 0) : all;
    const rows = arrangeRows(listed, this.filterBox.value, this.sort);
    this.body.replaceChildren();
    for (const r of rows) {
      const tr = document.createElement("tr");
      const one = r.rows.length === 1 ? r.rows[0] : undefined;
      const inline = r.rows.some((x) => st.inline.has(x));
      const added = one !== undefined && st.added.has(one);
      tr.classList.toggle("is-shown", inline);
      tr.classList.toggle("is-default", r.isDefault);
      const tag = document.createElement("td");
      tag.className = "dv-cases-tag";
      tag.textContent = r.rows.length === 1 && r.isDefault ? DIAGRAM.otherCase : r.tag;
      if (r.tagNum !== "") {
        const num = document.createElement("span");
        num.className = "dv-keynum";
        num.textContent = r.tagNum;
        tag.append(" ", num);
      }
      const type = document.createElement("td");
      type.className = "dv-cases-type";
      if (r.rows.length === 0) {
        // An enum value no case names: it takes the default.
        const mark = document.createElement("span");
        mark.className = "dv-cases-dflt";
        mark.textContent = DIAGRAM.caseList.takesDefault;
        type.append(mark, " ", r.type);
      } else {
        type.textContent = r.type;
      }
      const count = document.createElement("td");
      count.className = "dv-cases-count is-num";
      count.textContent = r.count === null ? "" : r.count.toLocaleString();
      if (r.count === 0) tr.classList.add("is-unused");
      tr.append(tag, type, count);
      // Only a single case can be added or taken out: the default and a found
      // case are always drawn, and a row per type stands for many cases.
      const canAdd = one !== undefined && !r.isDefault && !inline && this.per === "tag";
      if (canAdd || added) {
        tr.classList.add("is-action");
        tr.tabIndex = 0;
        tr.title = added ? DIAGRAM.caseList.removeTitle : DIAGRAM.caseList.addTitle;
        const act = (): void => {
          if (one !== undefined && this.key !== null) this.onToggle(this.key, one, !added);
        };
        tr.addEventListener("click", act);
        tr.addEventListener("keydown", (ev) => {
          if (ev.key === "Enter" || ev.key === " ") {
            ev.preventDefault();
            act();
          }
        });
      } else if (inline) {
        tr.title = DIAGRAM.caseList.shownTitle;
      }
      this.body.append(tr);
    }
    const q = this.filterBox.value.trim();
    this.empty.hidden = rows.length > 0;
    this.empty.textContent = q === "" ? "" : DIAGRAM.caseList.noMatch(q);
  }
}
