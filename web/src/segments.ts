// Writing a record's segments into a value cell or a chip.
//
// What each segment says is planned in `linepieces.ts`; this only writes it.
// Like the cells and chips around them, segment elements are reused and never
// taken out of the document: a finger resting on one while the view scrolls
// would otherwise lose its touch (see `hexrows.ts`). A host that has no
// segments this draw keeps its spare ones hidden, and shows its text in a text
// node in front of them.
import { holdsBit, setText } from "./hexcell.ts";
import type { Segment } from "./linepieces.ts";

/** Write a host's own text into the text node in front of its segments,
 *  leaving the segment elements where they are. */
export function setLeadText(el: HTMLElement, text: string): void {
  const first = el.firstChild;
  if (first !== null && first.nodeType === Node.TEXT_NODE) {
    if (first.nodeValue !== text) first.nodeValue = text;
    return;
  }
  if (first === null && el.childElementCount === 0) {
    setText(el, text);
    return;
  }
  el.insertBefore(document.createTextNode(text), first);
}

/** Fill a host's segments from the plan, making more where it needs them and
 *  hiding the ones it has left over. Every element child of a host is a
 *  segment. */
export function fillSegments(host: HTMLElement, segs: readonly Segment[]): void {
  while (host.childElementCount < segs.length) {
    const s = document.createElement("span");
    s.className = "hv-seg";
    host.append(s);
  }
  for (let i = 0; i < host.childElementCount; i++) {
    const el = host.children[i] as HTMLElement;
    const seg = segs[i];
    if (seg === undefined) {
      if (!el.hidden) el.hidden = true;
      continue;
    }
    if (el.hidden) el.hidden = false;
    if (el.className !== seg.cls) el.className = seg.cls;
    setText(el, seg.text);
    if (el.dataset["sep"] !== seg.sep) el.dataset["sep"] = seg.sep;
    if (el.title !== seg.title) el.title = seg.title;
    if (seg.path === null) {
      delete el.dataset["path"];
      delete el.dataset["from"];
      delete el.dataset["to"];
    } else {
      if (el.dataset["path"] !== seg.path) el.dataset["path"] = seg.path;
      const from = String(seg.from);
      const to = String(seg.to);
      if (el.dataset["from"] !== from) el.dataset["from"] = from;
      if (el.dataset["to"] !== to) el.dataset["to"] = to;
    }
  }
}

/** The field a segment under the pointer or a press stands for: its path and
 *  bits. Null for anything that is not a segment with bytes of its own. */
export function segmentPick(target: EventTarget | null): { path: number[]; from: number; to: number } | null {
  if (!(target instanceof Element)) return null;
  const seg = target.closest<HTMLElement>(".hv-seg");
  if (seg === null) return null;
  const path = seg.dataset["path"];
  const from = Number(seg.dataset["from"]);
  const to = Number(seg.dataset["to"]);
  if (path === undefined || !Number.isFinite(from) || !Number.isFinite(to)) return null;
  const steps = stepsOf(path);
  return steps === null ? null : { path: steps, from, to };
}

/** A path from the string an element carries it as, or null for one that is
 *  not a path. */
function stepsOf(path: string): number[] | null {
  const steps = path === "" ? [] : path.split(",").map(Number);
  return steps.some((s) => !Number.isFinite(s)) ? null : steps;
}

/** Whether the field at a path counts its bits from the bottom of each byte,
 *  as `TemplateNode.lsb_first` says. */
export type LowBitFirst = (path: readonly number[]) => boolean;

/** Mark the segment the cursor is in, and clear the others. */
export function markSegments(host: HTMLElement, segs: readonly Segment[], at: number, lowBitFirst: LowBitFirst): void {
  for (let i = 0; i < host.childElementCount; i++) {
    const el = host.children[i] as HTMLElement;
    const s = segs[i];
    const path = s?.path ?? null;
    const on = s !== undefined && path !== null && holdsBit(s.from, s.to, at, () => lowBitFirst(stepsOf(path) ?? []));
    if (el.classList.contains("hv-seg-at") !== on) el.classList.toggle("hv-seg-at", on);
  }
}
