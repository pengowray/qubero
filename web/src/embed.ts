/**
 * The page as a viewer inside another app's iframe: `/?embed`.
 *
 * The host page gives the bytes; nothing here opens a file of its own. So with
 * `?embed` in the query the start screen is never shown, the Open and Save as
 * buttons and the drop overlay are hidden (`embed.css`), and a dropped file is
 * ignored rather than replacing what the host showed.
 *
 * The host waits for `{ type: "qubero-ready" }` from the frame, then calls
 * `frame.contentWindow.qubero.openBytes(bytes, { name, template })`. The frame
 * has to be on the host's own origin: the ready message goes only there, and
 * `qubero` is reached through the frame's window.
 */
import "./embed.css";
import { Doc, bytesSource } from "./doc.ts";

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
      show(doc);
    },
  };
  if (window.parent !== window) window.parent.postMessage({ type: "qubero-ready" }, location.origin);
}
