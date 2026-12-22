// The arrows of the Diagram view and their labels, as they are drawn, and the
// ones picked out because the pointer is on them or on a row they join.
//
// Where the arrows go is worked out in `diagramlayout.ts` and `arrowpaths.ts`.

import { arrowsNear, hopped, placeWords, type Box, type Pt, type Seg } from "./arrowpaths.ts";
import { landings, type Route } from "./diagramlayout.ts";
import { svgEl as svg } from "./dom.ts";
import { roleLabel, roleWords } from "./strings.ts";

/** What an arrow stands for, in the word the relations panel uses and then the
 *  expression the template holds. The word alone leaves the reader asking
 *  "which length"; the expression alone leaves them asking what it decided. */
export function arrowsText(routes: readonly Route[]): string {
  const said = routes.map(({ e }) => (e.label === "" ? roleLabel(e.role) : `${roleLabel(e.role)}: ${e.label}`));
  return [...new Set(said)].join("\n");
}

type Label = { readonly text: SVGTextElement; readonly routes: readonly Route[] };

/** An arrowhead `size` units long, whatever the width of its line. */
function arrowhead(id: string, size: number, cls: string): SVGMarkerElement {
  const marker = svg("marker", {
    id,
    viewBox: "0 0 10 10",
    refX: "9",
    refY: "5",
    markerUnits: "userSpaceOnUse",
    markerWidth: String(size),
    markerHeight: String(size),
    orient: "auto-start-reverse",
  });
  marker.append(svg("path", { d: "M 0 0 L 10 5 L 0 10 z", class: cls }));
  return marker;
}

export class ArrowDrawing {
  private routes: readonly Route[] = [];
  private paths = new Map<Route, SVGPathElement>();
  private labels: Label[] = [];
  /** Copies of the arrows picked out, over the rest. */
  private readonly over: SVGGElement = svg("g", { class: "dv-lit" });
  private lit: readonly Route[] = [];
  private readonly layer: SVGSVGElement;

  constructor(layer: SVGSVGElement) {
    this.layer = layer;
  }

  clear(): void {
    this.light([]);
    this.routes = [];
    this.paths.clear();
    this.labels = [];
    this.layer.replaceChildren();
  }

  /**
   * Draw the routed arrows, stepping one over another where they cross.
   *
   * A crossing drawn as two lines meeting is a crossing that reads as a join,
   * and on a diagram whose whole subject is what joins to what that is the one
   * mistake worth going out of the way to avoid. So the horizontal line hops:
   * a small arc over the vertical one, the way a circuit diagram has done it
   * since before any of this.
   */
  draw(routes: readonly Route[], boxes: readonly Box[]): void {
    this.clear();
    this.routes = routes;
    const defs = svg("defs", {});
    defs.append(arrowhead("dv-arrow", 6, "dv-arrowhead"), arrowhead("dv-arrow-type", 8.4, "dv-arrowhead"));
    defs.append(arrowhead("dv-arrow-lit", 8, "dv-arrowhead is-lit"), arrowhead("dv-arrow-lit-type", 8.4, "dv-arrowhead is-lit-type"));
    const all = svg("g", { class: "dv-arrows" });
    this.layer.append(defs, all, this.over);

    // Every vertical piece of every arrow, so a horizontal one can find what it
    // has to step over.
    const verticals: Seg[] = [];
    for (const [i, r] of routes.entries()) {
      for (let k = 1; k < r.pts.length; k++) {
        const a = r.pts[k - 1];
        const b = r.pts[k];
        if (a === undefined || b === undefined) continue;
        if (Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) > 0.5) {
          verticals.push({ owner: i, x1: a.x, y1: Math.min(a.y, b.y), x2: b.x, y2: Math.max(a.y, b.y) });
        }
      }
    }
    for (const [i, r] of routes.entries()) {
      const group = svg("g", { class: `dv-edge dv-role-${r.e.role}` });
      const path = svg("path", { d: hopped(r.pts, verticals, i), "marker-end": `url(#dv-arrow${spine(r) ? "-type" : ""})` });
      group.append(path);
      all.append(group);
      this.paths.set(r, path);
    }

    // One label for each row that arrows end on. They go in once they are all on
    // the page and can be measured rather than guessed at.
    const made = landings(routes).map((l) => {
      const text = svg("text", { x: "0", y: "0", class: "dv-edge-label" });
      const title = svg("title", {});
      title.textContent = arrowsText(l.routes);
      text.append(roleWords(l.routes.map((r) => r.e.role)), title);
      all.append(text);
      return { ...l, text };
    });
    const sized = made.map(({ text, from, to }) => {
      const b = text.getBBox();
      return { from, to, w: b.width, h: b.height, drop: b.y + b.height };
    });
    for (const [i, at] of placeWords(sized, boxes).entries()) {
      const l = made[i];
      if (l === undefined) continue;
      if (at === null) {
        l.text.remove();
        continue;
      }
      l.text.setAttribute("x", String(at.x));
      l.text.setAttribute("y", String(at.y));
      this.labels.push(l);
    }
  }

  /** The arrows a label is for. */
  under(label: Element): readonly Route[] {
    return this.labels.find((l) => l.text === label)?.routes ?? [];
  }

  /** The arrows at a point of the drawing: every one of them, where several
   *  share a line. */
  near(at: Pt, reach: number): readonly Route[] {
    return arrowsNear(this.routes, at, reach).flatMap((i) => this.routes[i] ?? []);
  }

  /**
   * Pick these arrows out and fade the rest. With none, nothing is faded.
   *
   * They are copies drawn over the others, which are faded as one group: only
   * what is picked out has to be drawn again, and a picked-out arrow is never
   * under a faded one where the two share a line.
   *
   * Says whether that changed anything.
   */
  light(routes: readonly Route[]): boolean {
    if (routes.length === this.lit.length && routes.every((r, i) => r === this.lit[i])) return false;
    this.lit = routes;
    this.layer.classList.toggle("is-tracing", routes.length > 0);
    const wanted = new Set(routes);
    const copies: SVGElement[] = [];
    // The heads go over the labels, whose outline would cover half of one.
    const heads: SVGElement[] = [];
    for (const r of routes) {
      const d = this.paths.get(r)?.getAttribute("d");
      if (d == null) continue;
      const type = spine(r) ? "-type" : "";
      copies.push(svg("path", { d, class: `dv-lit-line${type}` }));
      const end = r.pts[r.pts.length - 1];
      if (end === undefined) continue;
      heads.push(svg("path", { d: `M ${end.x - 1} ${end.y} H ${end.x}`, class: `dv-lit-line${type}`, "marker-end": `url(#dv-arrow-lit${type})` }));
    }
    for (const l of this.labels) {
      const here = l.routes.filter((r) => wanted.has(r));
      // The label on the row can be for arrows that are not picked out. The copy
      // says only the words for the ones that are, so the label has to go.
      l.text.classList.toggle("is-covered", here.length > 0);
      if (here.length === 0) continue;
      const text = svg("text", { x: l.text.getAttribute("x") ?? "0", y: l.text.getAttribute("y") ?? "0", class: "dv-lit-label" });
      text.textContent = roleWords(here.map((r) => r.e.role));
      copies.push(text);
    }
    this.over.replaceChildren(...copies, ...heads);
    return true;
  }
}

/** Whether an arrow says what a field is read as, which is drawn heavier. */
function spine(r: Route): boolean {
  return r.e.role === "type" || r.e.role === "case";
}
