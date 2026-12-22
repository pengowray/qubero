// The content card: what an image file is a picture of, at the top of its
// listing, before the parts of the file that encode it.
//
// The first step of reading a file for its content rather than its bytes: the
// browser decodes the whole file and the card shows the result, in the pixel
// grid (`viz/pixelgrid.ts`), which zooms and pans. Where the core has traced
// how the pixels were made, which is a baseline JPEG's scan and a PNG's
// scanlines, the grid draws that over the picture and a click on a pixel
// selects the bytes that made it. Any other picture is the browser's decode
// and nothing more, and its pixels lead nowhere.
//
// The decode is asynchronous and the card's element is not: the listing tears
// its rows down and builds them again on every scroll, so the state of the
// decode, the trace drawn over it, and the reader's zoom and overlay choices
// live here, once per document, and the element is drawn from them.

import { formatBytes } from "./doc.ts";
import type { Doc } from "./doc.ts";
import type { CardKind, Item } from "./flatten.ts";
import { tagged as el } from "./dom.ts";
import { REPORT } from "./strings.ts";
import { WAIT } from "./report/section.ts";
import { drawPixelGrid, gridArea, gridState, readLayers, stripWidth, type Layers, type PixelGrid, type PixelGridState } from "./viz/pixelgrid.ts";
import type { PickRoute } from "./viz/pick.ts";
import { viewSize } from "./viz/pixelgridmath.ts";

/** The most the card will hand the browser to decode. Past this the picture
 *  is not worth the memory it costs while the reader is looking at bytes. */
export const IMAGE_LIMIT_BYTES = 64 * 1024 * 1024;

/** Templates whose file the browser can draw as a picture, and what to tell
 *  it the bytes are. Only formats the browser decodes natively: a TIFF or a
 *  PSD has a template and no card. A PICO-8 or Picotron cartridge is a PNG
 *  with a program hidden in its pixels, and the picture is the label on the
 *  cartridge, so it is drawn as one. */
const IMAGE_TEMPLATES: ReadonlyMap<string, string> = new Map([
  ["png", "image/png"],
  ["p8png", "image/png"],
  ["p64png", "image/png"],
  ["jpeg", "image/jpeg"],
  ["gif", "image/gif"],
  ["bmp", "image/bmp"],
  ["webp", "image/webp"],
]);

/** What a file with this template opens with, or null for one that is only
 *  its bytes. */
export function cardKind(template: string | null): CardKind | null {
  return template !== null && IMAGE_TEMPLATES.has(template) ? "image" : null;
}

/** Where the decode has got to. */
export type ImageState =
  | { readonly status: "loading" }
  | { readonly status: "decoding" }
  | {
      readonly status: "ready";
      readonly url: string;
      readonly width: number;
      readonly height: number;
      /** The decoded picture, for drawing on a canvas. */
      readonly image: HTMLImageElement;
    }
  /** `load`: the bytes did not all load from the file. `decode`: they did,
   *  and the browser could not make a picture of them. */
  | { readonly status: "failed"; readonly why: "load" | "decode" }
  /** Some of the bytes cannot be made: a part of a joined stream that will
   *  not unpack. `reason` names the part. */
  | { readonly status: "failed"; readonly why: "unreadable"; readonly reason: string }
  | { readonly status: "too-large"; readonly bytes: number };

/** How long an edited file waits before its picture is decoded again. A
 *  typed edit is several changes in a row, and each decode is the whole file. */
const REDECODE_MS = 300;
/** How often the card asks again for the trace to draw over the picture
 *  while its bytes or its decode are on the way. Asking is what carries a
 *  large inflate on, a go at a time. */
const LAYERS_RETRY_MS = 150;

class ImageCard {
  state: ImageState = { status: "loading" };
  /** The identification sentence, once the rules have answered. */
  identity: string | null = null;
  /** The overlay, channel and zoom the reader chose, kept across redraws. */
  readonly grid: PixelGridState = gridState();
  /** What the pixel grid draws over the picture, once it has been read. */
  layers: Layers | null = null;
  private layersAsked = false;
  /** Counts the decodes, so that asking again for the trace of an edit's
   *  old bytes stops once a new decode has begun. */
  private layersFor = 0;
  /** The grids of this card that have been drawn, while any is on the page.
   *  Asking again stops when none is, and starts again when one is drawn. */
  private readonly frames = new Set<HTMLElement>();
  private layersPaused = false;
  private readonly listeners = new Set<(what: CardChange) => void>();
  private started = false;
  /** The edit the picture was decoded from, so a later one is noticed. */
  private decodedAt = -1;
  private redecode = 0;
  private released = false;

  constructor(private readonly doc: Doc) {}

  watch(fn: (what: CardChange) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private notify(what: CardChange = "state"): void {
    for (const fn of this.listeners) fn(what);
  }

  /** The picture on screen has its size now. An image element is nothing
   *  tall until its bytes are decoded for display, which happens after it
   *  is in the document, so a card measured on mounting is a card without
   *  its picture. */
  resized(): void {
    this.notify("size");
  }

  /** Read what the grid draws over the picture, asking again until it is
   *  there; the card is drawn again when it arrives. */
  private readLayers(gen = this.layersFor): void {
    if (gen !== this.layersFor) return;
    const got = readLayers(this.doc);
    if (got === WAIT) {
      for (const f of this.frames) if (!f.isConnected) this.frames.delete(f);
      if (this.frames.size === 0) this.layersPaused = true;
      else window.setTimeout(() => this.readLayers(gen), LAYERS_RETRY_MS);
      return;
    }
    this.layers = got;
    this.notify();
  }

  /** A grid of this card is on the page: go on asking for its trace if
   *  asking stopped while there was none. */
  shown(frame: HTMLElement): void {
    for (const f of this.frames) if (!f.isConnected) this.frames.delete(f);
    this.frames.add(frame);
    if (!this.layersPaused) return;
    this.layersPaused = false;
    this.readLayers();
  }

  /** Begin the decode, once. Drawing the card asks for this rather than the
   *  card's creation, so a listing that is hidden does not decode a picture
   *  nobody is looking at. */
  start(): void {
    if (this.started) return;
    this.started = true;
    void this.decode();
    this.doc.identify().then(
      (id) => {
        this.identity = id?.message ?? null;
        this.notify();
      },
      () => {},
    );
    // An edit changes the bytes, and the picture is of the bytes. Chunks of a
    // file still arriving change nothing the decode is not already waiting
    // for, and a template change is not an edit. The count of edits is what
    // is compared: the second digit typed into a byte leaves the piece count
    // as it was.
    this.doc.onChange(() => this.followEdits());
  }

  private async decode(): Promise<void> {
    const doc = this.doc;
    const len = doc.lengthBytes;
    if (len > IMAGE_LIMIT_BYTES) {
      this.set({ status: "too-large", bytes: len });
      return;
    }
    // Read in pieces, since a picture can be longer than the store keeps,
    // and so can the file under a tab's picture. Bytes that will not load,
    // because a chunk cannot be read or a piece needs more of the file at
    // once than the store keeps, leave the picture undecoded until an edit
    // asks for it again.
    const at = doc.editCount;
    const read = await doc.readLoaded(0, len).catch(() => null);
    if (read?.unreadable) {
      this.decodedAt = at;
      this.set({ status: "failed", why: "unreadable", reason: read.unreadable.why });
      return;
    }
    if (read === null || !read.complete) {
      this.decodedAt = at;
      this.set({ status: "failed", why: "load" });
      return;
    }
    // An edited picture stays up until the new one is ready.
    if (this.state.status !== "ready") this.set({ status: "decoding" });
    const type = IMAGE_TEMPLATES.get(doc.template ?? "") ?? "application/octet-stream";
    // `readLoaded` allocates a buffer of exactly this length, so the buffer is
    // the bytes; the cast is for a type that allows it to be shared, which
    // this one never is.
    const url = URL.createObjectURL(new Blob([read.bytes.buffer as ArrayBuffer], { type }));
    const img = new Image();
    img.src = url;
    try {
      await img.decode();
      this.decodedAt = at;
      this.set({ status: "ready", url, width: img.naturalWidth, height: img.naturalHeight, image: img });
      // An edit makes a new trace too: the old one is of the old bytes.
      if (this.layersAsked) this.layers = null;
      this.layersAsked = true;
      this.layersFor++;
      this.layersPaused = false;
      this.readLayers();
    } catch {
      URL.revokeObjectURL(url);
      this.decodedAt = at;
      this.set({ status: "failed", why: "decode" });
    }
    this.followEdits();
  }

  /** Decode again if there has been an edit since the bytes were read. */
  private followEdits(): void {
    if (this.decodedAt < 0 || this.doc.editCount === this.decodedAt) return;
    clearTimeout(this.redecode);
    this.redecode = window.setTimeout(() => void this.decode(), REDECODE_MS);
  }

  /** Whether what the card shows, a picture or why there is none, is of the
   *  bytes as they are now. */
  get isCurrent(): boolean {
    return this.state.status === "too-large" || this.decodedAt === this.doc.editCount;
  }

  release(): void {
    clearTimeout(this.redecode);
    this.released = true;
    this.listeners.clear();
    this.set({ status: "loading" });
  }

  private set(state: ImageState): void {
    if (this.state.status === "ready") URL.revokeObjectURL(this.state.url);
    if (this.released && state.status === "ready") {
      URL.revokeObjectURL(state.url);
      return;
    }
    this.state = state;
    this.notify();
  }
}

const cards = new WeakMap<Doc, ImageCard>();

/** Let go of the picture decoded for a document that is no longer shown
 *  anywhere: a stream the decoded pane opened for itself. */
export function releaseCard(doc: Doc): void {
  cards.get(doc)?.release();
  cards.delete(doc);
}

function imageCardFor(doc: Doc): ImageCard {
  let card = cards.get(doc);
  if (card === undefined) {
    card = new ImageCard(doc);
    cards.set(doc, card);
  }
  return card;
}

/** What a watcher is told. `state`: the card has something new to show (the
 *  decode finished, the identification arrived, the reader changed the
 *  picture's size) and is the listing's to draw again. `size`: the element
 *  already up has become the height it is going to be, and only needs
 *  measuring again. */
export type CardChange = "state" | "size";

export function watchCard(doc: Doc, fn: (what: CardChange) => void): () => void {
  return imageCardFor(doc).watch(fn);
}

/** Resolves once the card shows the document as it is now, which after an edit
 *  is when the picture has been decoded again. */
export function cardRead(doc: Doc): Promise<void> {
  const card = imageCardFor(doc);
  return new Promise((resolve) => {
    if (card.isCurrent) return resolve();
    const stop = card.watch(() => {
      if (!card.isCurrent) return;
      stop();
      resolve();
    });
  });
}

/** How far the picture of an image file has got, for a view that draws its
 *  own frame round it (the report's facts and its heading over the picture).
 *  Asking starts the decode, as drawing the card does. Null for a file that
 *  is not a picture the browser can draw. */
export function cardState(doc: Doc): ImageState | null {
  if (cardKind(doc.template) === null) return null;
  const card = imageCardFor(doc);
  card.start();
  return card.state;
}

/** The card as one element of the listing. `shown` says whether the listing
 *  is on screen, which is when the decode is worth starting. `route` takes the
 *  clicks on the picture in place of the document's own tab. */
export function drawCard(doc: Doc, item: Extract<Item, { kind: "card" }>, shown: boolean, route?: PickRoute): HTMLElement {
  const card = imageCardFor(doc);
  if (shown) card.start();
  const host = el("div", `rp-item rp-card rp-card-${item.card}`);
  const head = el("div", "rp-card-head");
  head.append(el("b", "rp-name", REPORT.imageCard));
  const s = card.state;
  if (s.status === "ready") head.append(el("span", "rp-size", REPORT.imagePixels(s.width, s.height)));
  host.append(head);
  const body = el("div", "rp-card-body");
  switch (s.status) {
    case "loading":
      body.append(el("p", "rp-card-note", REPORT.imageLoading));
      break;
    case "decoding":
      body.append(el("p", "rp-card-note", REPORT.imageDecoding));
      break;
    case "failed":
      body.append(
        el("p", "rp-card-note", s.why === "unreadable" ? REPORT.imageUnreadable(s.reason) : s.why === "load" ? REPORT.imageNotLoaded : REPORT.imageFailed),
      );
      break;
    case "too-large":
      body.append(el("p", "rp-card-note", REPORT.imageTooLarge(formatBytes(s.bytes), formatBytes(IMAGE_LIMIT_BYTES))));
      break;
    case "ready": {
      // The grid takes the card's width, which is known only once the card
      // is on the page; it is drawn then, and again if the width changes,
      // with the reader's zoom and overlay kept in the card.
      body.classList.add("is-grid");
      const frame = el("div", "rp-card-grid");
      let grid: PixelGrid | null = null;
      let drawnAt = 0;
      const draw = (width: number): void => {
        if (width <= 0) return;
        drawnAt = width;
        grid?.destroy();
        const area = gridArea(s.width, s.height, card.layers);
        const size = viewSize(area.w, area.h, width, stripWidth(card.layers));
        grid = drawPixelGrid(doc, { width: s.width, height: s.height, image: s.image, layers: card.layers }, { ...size, state: card.grid, ...(route === undefined ? {} : { route }) });
        frame.replaceChildren(grid.el);
        card.resized();
      };
      const watch = new ResizeObserver((entries) => {
        if (!frame.isConnected) {
          watch.disconnect();
          grid?.destroy();
          return;
        }
        card.shown(frame);
        const box = entries[0]?.contentRect;
        const w = Math.floor(box?.width ?? 0);
        if (w !== drawnAt) draw(w);
        // The legend under the grid changes with the overlay chosen, and
        // the card with it; the listing lays out what follows again.
        else card.resized();
      });
      watch.observe(frame);
      body.append(frame);
      break;
    }
  }
  if (card.identity !== null) body.append(el("p", "rp-card-id", card.identity));
  host.append(body);
  return host;
}
