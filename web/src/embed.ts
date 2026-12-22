/**
 * The page as a viewer inside another app's iframe: `/?embed`.
 *
 * The host page gives the bytes; nothing here opens a file of its own. So with
 * `?embed` in the query the start screen is never shown, the Open and Save as
 * buttons and the drop overlay are hidden (`embed.css`), and a dropped file is
 * ignored rather than replacing what the host showed.
 *
 * The host waits for `{ type: "qubero-ready" }` from the frame, then calls
 * `frame.contentWindow.qubero.openBytes(bytes, { name, template, templateLabel })`. The frame
 * has to be on the host's own origin: the ready message goes only there, and
 * `qubero` is reached through the frame's window.
 */
import "./embed.css";
import { Doc, bytesSource } from "./doc.ts";
import { el } from "./dom.ts";
import { EMBED } from "./strings.ts";

/** A built-in template by name (`proxmark-mfu`), a Kaitai Struct `.ksy`, or an
 *  ImHex pattern, with the other files each one imports. */
export type EmbedTemplate =
  | string
  | { readonly ksy: string; readonly imports?: Record<string, string> }
  | { readonly hexpat: string; readonly includes?: Record<string, string>; readonly name?: string };

export type OpenBytesOptions = {
  /** The tab's title and the name a template is sniffed by. */
  readonly name: string;
  /** Read the bytes with this instead of the template Qubero would pick. */
  readonly template?: EmbedTemplate;
  /** A shorter name for the template chip to show, such as "NTAG215 dump"
   *  for "Proxmark3 Ultralight or NTAG dump", so the chip stays on one line
   *  in a narrow frame. It applies to the template the file opened with,
   *  given or sniffed. If the user picks another template, the chip shows
   *  that template's own name, and the label again if they pick the first
   *  one back. The template's full name stays in the chip's tooltip and
   *  accessible name, and in the dialog the chip opens. Not shown when no
   *  template reads the file, nor for the template Qubero makes from a file
   *  type's signature bytes. */
  readonly templateLabel?: string;
};

export type QuberoEmbed = {
  /** Show these bytes as the only tab. Rejects when the template does not
   *  exist or does not convert, and then nothing on screen changes. */
  openBytes(bytes: Uint8Array, opts: OpenBytesOptions): Promise<void>;
};

declare global {
  interface Window {
    qubero?: QuberoEmbed;
  }
}

/** True when the page was asked for as `/?embed`. */
export const embedded = new URLSearchParams(location.search).has("embed");

// Set as the module is first read, which is before main.ts builds anything, so
// the plain page's controls are never drawn and then hidden.
if (embedded) document.documentElement.classList.add("embed");

/** The toolbar's controls, grouped by how often a phone user needs them. */
export type EmbedToolbarParts = {
  /** The view switch: the first row, on its own. */
  readonly views: HTMLElement;
  /** Second row: the template chip, then Undo and Redo while there is an edit. */
  readonly template: HTMLElement;
  readonly history: readonly HTMLElement[];
  /** Behind the More button: file name and size, file type, Go to offset,
   *  Dependencies, settings, and last, next to the Strings view's filter
   *  below, that view's settings while it shows. */
  readonly more: readonly HTMLElement[];
  /** The Text view's encoding and wrapping, and the Strings view's filter:
   *  what those views are used through, so never behind More. */
  readonly viewControls: readonly HTMLElement[];
  /** Where the page says what just happened. Never behind More. */
  readonly message: HTMLElement;
};

/** Whether More was left open, so the next file the host opens keeps it. */
let moreOpen = false;

/**
 * Lay the toolbar out for a frame about 400 px wide, in rows rather than one
 * row scrolled sideways. In one row the view switch alone took 363 of 400 px,
 * so the template chip, which says how the bytes are being read, was only
 * found by scrolling.
 *
 * 1. The view switch, its buttons sharing the width.
 * 2. The template chip (it and the gear open the same dialog), Undo and Redo,
 *    and More.
 * 3. While More is open: the rest, wrapped.
 * 4. The Text view's encoding and wrapping, or the Strings view's filter.
 * 5. A message, when there is one.
 *
 * The plain page is not touched: main.ts calls this only when embedded. The
 * elements move in the DOM, not with CSS `order`, so Tab goes through them in
 * the order they are shown.
 */
export function arrangeEmbedToolbar(parts: EmbedToolbarParts): void {
  const chevron = el("span", { className: "tb-more-chevron" });
  chevron.setAttribute("aria-hidden", "true");
  const toggle = el("button", { type: "button", className: "tb-more-toggle" }, EMBED.more, chevron);
  const moreRow = el("div", { className: "tb-row tb-more-row" }, ...parts.more);
  const apply = (): void => {
    moreRow.hidden = !moreOpen;
    toggle.setAttribute("aria-expanded", String(moreOpen));
    chevron.textContent = moreOpen ? "▴" : "▾";
  };
  toggle.addEventListener("click", () => {
    moreOpen = !moreOpen;
    apply();
  });
  apply();
  const mainRow = el("div", { className: "tb-row tb-main-row" }, parts.template, ...parts.history, toggle);
  const viewRow = el("div", { className: "tb-row tb-view-row" }, ...parts.viewControls);
  // Straight after the view switch, so what the plain page keeps at the end of
  // the toolbar (the hidden Open and Save as, the settings dialog) stays there.
  parts.views.after(mainRow, moreRow, viewRow, parts.message);
}

function applyTemplate(doc: Doc, template: EmbedTemplate): void {
  if (typeof template === "string") {
    if (!doc.setTemplate(template)) throw new Error(`Qubero has no template named "${template}"`);
  } else if ("ksy" in template) {
    doc.setKsyTemplate(template.ksy, template.imports);
  } else {
    doc.setHexpatTemplate(template.hexpat, template.includes, template.name);
  }
  // Tells the page not to replace it with the template it sniffs.
  doc.templateGiven = true;
}

/**
 * Install `window.qubero` and tell the host it can be called. `show` puts a
 * document on screen as the only tab: `mount` in main.ts.
 */
export function startEmbed(show: (doc: Doc) => void): void {
  // A file dropped on the frame would replace the host's bytes with something
  // the host knows nothing about. Stopped at the window, before the page's own
  // handlers on the document see it, and with the default prevented so the
  // browser does not navigate the frame to the file either.
  for (const type of ["dragenter", "dragover", "drop"] as const) {
    window.addEventListener(
      type,
      (e) => {
        e.preventDefault();
        e.stopPropagation();
      },
      true,
    );
  }
  window.qubero = {
    async openBytes(bytes, opts) {
      // A copy, so a host that reuses its buffer does not change the bytes
      // under the view: the document reads from it lazily, as it scrolls.
      // Made with this frame's constructor, since the host's array comes from
      // the parent page's.
      const doc = await Doc.open(bytesSource(new Uint8Array(bytes), opts.name));
      if (opts.template !== undefined) applyTemplate(doc, opts.template);
      const label = opts.templateLabel?.trim() ?? "";
      if (label !== "") doc.templateLabel = label;
      show(doc);
    },
  };
  if (window.parent !== window) window.parent.postMessage({ type: "qubero-ready" }, location.origin);
}
