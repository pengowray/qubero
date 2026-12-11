// Value inspector: interprets the bytes under the cursor as common primitive
// types and writes edits back. Every row is a small two-way lens: decode bytes
// to text, parse text to bytes.
//
// The cursor is a bit position, so these readings start wherever it is: put the
// cursor three bits into a byte and the rows show what a u16 there would say.

import { formatAddress, formatBytes, formatLimit, formatOffset, RESIDENT_BYTES } from "./doc.ts";
import type { Unplaced } from "./flatten.ts";
import { addressStyleKey, positionValue } from "./format.ts";
import { fieldStart } from "./hexcell.ts";
import { bitCells, byteRuns } from "./codebits.ts";
import { address, problemGlyph, tagged as el } from "./dom.ts";
import { collapseIcon, copyIcon, editIcon, expandIcon } from "./icons.ts";
import type { BitRange } from "./hexview.ts";
import { docPlaces } from "./tableplace.ts";
import type { CodecKind, DecodedCode, DecodedStep, Doc, EnumInfo, FieldCheck, FieldCopy, FieldGraph, MapStep, Origin, Relation, Shape, TemplateNode, TemplateReply } from "./doc.ts";
import { EnumEditor } from "./enumeditor.ts";
import { LENSES, type Lens } from "./lenses.ts";
import { tablePlan } from "./tableplan.ts";
import { ARCHIVE_SUMS, bitSizeText, CHECKED, childWord, childrenHead, countText, DECODED, INSIDE, JOINED, PROPERTIES, REPORT, ROLE_GROUP, DECODED_INSIDE, DECODED_PLUS_TITLE, refusedText, refusedTitle, STORED_PATHS, TIME, timeNoteText, UNPACKED, UNREAD, unpackedOriginRow, TABLE } from "./strings.ts";
import { stepBits } from "./unpackedlink.ts";
import { startsInGroup, streamOffer, tabGroups, type PartGroup } from "./joinedpart.ts";
import { withinGroup } from "./within.ts";
import { spinner } from "./spinner.ts";
import type { ArchiveSumSlot } from "./sumjob.ts";
import { anyStored, clauseStored, readShown, storedLine, templateLine, writeShown, type StoredLine } from "./storedpath.ts";
import { copyRow, streamOf } from "./copyrow.ts";
import { trailItems, type TrailPlace } from "./trail.ts";
import { crumbBar } from "./filemap.ts";
import { instantDigits } from "./instant.ts";
import { CHILD_PAGE, insideValue, LINE_CHARS, PREVIEW_ITEMS, type Inside } from "./composite.ts";
import { folds, shownBeforeFold } from "./fold.ts";
import { fieldClass } from "./fieldstyle.ts";
import { drawnPath, foldedStream } from "./foldedfields.ts";
import { nodeSwatch, paint } from "./colour.ts";
import { withPictures } from "./textview.ts";
import { typePanel } from "./typepanel.ts";
import { inspectorSectionsFor } from "./viz/inspectorsections.ts";
import { hideTip } from "./viz/tip.ts";
import { openPlan, type OpenPlan } from "./openplan.ts";
import { extraction } from "./bitextract.ts";
import {
  CODEPAGE_A_DEFAULT,
  CODEPAGE_A_KEY,
  CODEPAGE_B_DEFAULT,
  CODEPAGE_B_KEY,
  CODEPAGES_A,
  CODEPAGES_B,
  LITERAL_LANG_DEFAULT,
  LITERAL_LANG_KEY,
  LITERAL_LANG_NAMES,
  LITERAL_LANGS,
} from "./encodings.ts";
import { rememberChoice, storedChoice } from "./stored.ts";
import { reaches, rowSizeText, unreadText } from "./unreadable.ts";
import { openAnywhere } from "./openanywhere.ts";

const AUTO_CHECK_BYTES = 1024 * 1024;

type IntegrityPlan = {
  readonly label: string;
  readonly bytes: number;
  /** What the number is a checksum of. See [`Covered`]. */
  readonly covers: Covered;
  /**
   * Take the sum. `size` is the Checksum row's size after taking it, which
   * can differ from `covers.size` above: taking the sum over one member of an
   * xz stream opens that stream, and the true count that was missing before
   * is sitting in the core's cache the moment this returns. Re-read rather
   * than carried over, so a check that could not say the count before it ran
   * says it once it has.
   */
  check(): Promise<{ actual: string; expected: string; size: string | null }>;
};

/**
 * Which bytes a checksum is over.
 *
 * The panel used to say a check passed and never say what had passed. "Valid"
 * over an archive entry could mean the compressed bytes, the file they unpack
 * to, or the header in front of them, and those are three different claims: a
 * reader checking whether a file is intact is asking about one of them and had
 * no way to tell which they had been told.
 *
 * `at` is the run of the file the sum was taken over, when it was taken over
 * the file at all, so it can be shown as an address and gone to. When the sum
 * is over bytes that are not in the file, `from` is the run they came out of,
 * which is what a reader can actually look at.
 */
type Covered = {
  /** What was summed, in words: the bytes themselves, or what they unpack to.
   *  Null when nothing says what they are, and the row below has only where. */
  readonly what: string | null;
  /** Which bytes the addresses below are in. See `FieldCheck.place`. */
  readonly place: FieldCheck["place"];
  /** The bytes summed, formatted, for the Checksum row: `252 B`. Null when the
   *  core cannot say the true count without decoding a stream this asked
   *  without running one, which is what `covered_exact` being false means. A
   *  view must not fall back to `bytes` there: that number is the packed
   *  length, not what the sum runs over, and printing it under this label
   *  would be printing the wrong bytes' count. */
  readonly size: string | null;
  /** The run of the file summed, in bytes, or null when what was summed is
   *  not a run of the file. */
  readonly at: { readonly at: number; readonly bytes: number } | null;
  /** The run of the file those bytes were produced from, for a sum over
   *  something unpacked, and what its codec does. Null when the sum is over
   *  the file itself. */
  readonly from: { readonly at: number; readonly bytes: number; readonly kind: CodecKind | null } | null;
  /** The check field's own bytes inside the covered run, and the byte they
   *  were summed as, for a format that seals a record the checksum is part
   *  of. Null for every check that sums the bytes as they are, which is all
   *  but tar's here. */
  readonly own: { readonly at: number; readonly bytes: number; readonly byte: number } | null;
};

/** A checksum over a run of the file or of a stream, which most of them are.
 *  Always a real count: such a run is never a stand-in. */
function overRun(what: string | null, place: FieldCheck["place"], at: number, bytes: number, own: Covered["own"] = null): Covered {
  return { what, place, size: formatBytes(bytes), at: { at, bytes }, from: null, own };
}

/** A checksum over what a run of the file or of a stream unpacks to. `size` is null unless
 *  `exact` says the core knows the true count without having had to decode
 *  anything to answer. */
function overUnpacked(what: string, place: FieldCheck["place"], at: number, bytes: number, exact: boolean, kind: CodecKind | null): Covered {
  return { what, place, size: exact ? formatBytes(bytes) : null, at: null, from: { at, bytes, kind }, own: null };
}

/** What each algorithm is called on screen. The core answers in the short form
 *  a view can switch on; a reader wants the name the format's own
 *  documentation uses. */
const ALGORITHM: Readonly<Record<string, string>> = {
  crc32: "CRC-32",
  crc16: "CRC-16",
  crc8: "CRC-8",
  /** LHA's header check: every byte added up, kept to eight bits. Shares its
   *  name with `sum` below; see there. */
  sum8: "Checksum",
  /** Every byte added up and not truncated, which is what a tar header holds
   *  in six octal digits. The same word as `sum8`, on purpose: tar's own
   *  documentation calls the field a checksum and so does LHA's, and a file
   *  has one template, so the two never appear together. On screen they do not
   *  collide either: LHA's field is `header_checksum`, so `checkLabel` prints
   *  `Checksum header_checksum` there and a bare `Checksum` for tar. What
   *  tells the arithmetic apart is the verdict's width, `0x1f` against
   *  `0x0014e5`, which the core prints to each algorithm's own digits. `Sum`
   *  and `Byte sum` lost: neither contains `checksum`, so beside tar's field
   *  name they came out as `Sum checksum`, a longer label saying less. */
  sum: "Checksum",
  sha1: "SHA-1",
  adler32: "Adler-32",
  /** What an xz block is sealed with unless the encoder was told otherwise,
   *  and what an encoder told otherwise uses instead. Both are here because
   *  the core now answers with them and an algorithm this map has never heard
   *  of falls through as its own short form: `crc64 check` where the format's
   *  own documentation says CRC-64. */
  crc64: "CRC-64",
  /** The check bytes of LTO cartridge memory. ECMA-319 calls them a CRC and
   *  gives the arithmetic of a Reed-Solomon code, so the name has both words. */
  "reed-solomon": "Reed-Solomon CRC",
  sha256: "SHA-256",
};

/**
 * What to call the check: the algorithm, and the format's own name for the
 * field where that says anything the algorithm does not.
 *
 * Two checks in one file have to be told apart by what they are of rather than
 * by which was read first, and a name like `head_crc` does that. A field
 * called `crc32` does not: beside "CRC-32" it is the same word twice, which is
 * a longer label that says less.
 */
function checkLabel(algorithm: string, field: string): string {
  const name = ALGORITHM[algorithm] ?? algorithm;
  const bare = (s: string): string => s.toLowerCase().replace(/[^a-z0-9]/g, "");
  return bare(name).includes(bare(field)) ? name : `${name} ${field}`;
}

/**
 * What a sum over bytes of the file is a sum of, in words, or null where the
 * shape of the file does not say: a PNG chunk, a FLAC frame, a card's
 * application directory. Only the data of an archive's entry can be called the
 * entry's stored data.
 *
 * The core says where the bytes are; only the reader's own vocabulary says
 * what they are, and it depends on where the field sits. A check on a field at
 * the top of the file covers what came before it; one inside a record covers
 * that record. Both are true of every format that has them, which is why this
 * is read off the shape of the path rather than off the format's name.
 */
function coveredWhat(path: readonly number[], n: TemplateNode, sealsItself: boolean, storedData: boolean): string | null {
  if (path.length <= 1) return CHECKED.upTo;
  // A sum whose own bytes are among the ones it covers is sealing the record
  // it is part of, not that record's contents. Tar is the one format here that
  // does it, and 512 bytes described as `this entry's stored data` would be
  // false twice over: none of the data is in them, and all of the header is.
  //
  // `this header` holds for tar and would not hold for an Ogg page or a PE
  // image, neither of which has a check declared yet. When one does, the noun
  // is the template's to say rather than this function's to guess.
  if (sealsItself) return CHECKED.header;
  if (n.name.includes("head")) return CHECKED.header;
  return storedData ? CHECKED.file : null;
}

/**
 * One code of a compressed block, taken apart: the step it was, where the
 * bytes it wrote landed, and which stream it belongs to.
 *
 * The stream's path is kept with it because the answers point back into the
 * file through it: the table row that set a code's width is a child of the
 * stream's block, and `[...stream, 1, block, entry_child]` is the way there.
 * Child 1 of a stream is always its blocks; child 0 is what came out.
 */
type CodeAt = {
  readonly step: DecodedStep;
  /** Which bytes of the unpacked stream the step wrote, or null where the map
   *  could not say. The end mark wrote none. */
  readonly out: MapStep | null;
  readonly stream: readonly number[];
};

/** Structure reads the template's field; the other two read raw bytes. */
type Mode = "structure" | "le" | "be";

export class Inspector {
  readonly el: HTMLElement;
  private mode: Mode = "structure";
  /** Absolute bit position of the cursor. */
  private offset = 0;
  private readonly inputs = new Map<Lens, HTMLInputElement>();
  private readonly status: HTMLElement;
  private readonly seg: HTMLElement;
  private readonly table: HTMLElement;
  private readonly struct: HTMLElement;
  private readonly crumbs: HTMLElement;
  private readonly field: HTMLInputElement;
  /** What the field shows and what editing it starts from. They differ for an
   *  offset shown as `0x40`, whose editor still starts from `64`. */
  private fieldText = { shown: "", edit: "" };
  /** Long values (bytes, text) are edited here instead, wrapped over lines. */
  private readonly area: HTMLTextAreaElement;
  /** A code's bits are shown here instead of in the box, because they have a
   *  structure the box cannot draw: which byte each bit was packed into, and
   *  where a match's length code hands over to its distance code. Editing one
   *  is refused anyway, so nothing is lost by not being an input. */
  private readonly bits: HTMLElement;
  /** The two rows inside it: the labels over the code's parts, and the digits.
   *  Kept apart so the labels can be left out of a selection and out of the
   *  copy that follows it. */
  private readonly bitLabels: HTMLElement;
  private readonly bitRow: HTMLElement;
  /** The code the box was last built for: its offset, its digits and where its
   *  two parts meet. See `fillBits`. */
  private bitsFor = "";
  private readonly note: HTMLElement;
  /** The type and size of what the box is showing, under the box: the reader's
   *  first question about a value is what it is. */
  private readonly shape: HTMLElement;
  /** What the format's own description says the field is, under the type and size. */
  /** What is wrong with the value, directly under it and above the format's
   *  own words about the field: the reader is looking at the value, and this
   *  is the sentence about the value they are looking at. */
  private readonly problemLine: HTMLElement;
  private readonly docLine: HTMLElement;
  /** What a structure holds, listed under it. */
  private readonly kids: HTMLElement;
  /** What one code of a compressed block stands for, under the bits it is. */
  private readonly decoded: HTMLElement;
  /** The last answer to that, and the field it was asked about. Asked once per
   *  field rather than once per draw: the panel is drawn again every time a
   *  chunk of the file lands, which during a scroll is continually, and taking
   *  a step apart means rebuilding its block's Huffman tables. A null answer
   *  is asked again, because that is also what a step whose compressed bytes
   *  have not arrived yet answers, and the arrival is what redraws the panel. */
  private code: CodeAt | null = null;
  private codeFor = "";
  private readonly detail: HTMLElement;
  /** Shift-and-mask for a value that does not start on a byte boundary. */
  private readonly formula: HTMLElement;
  private readonly fieldRow: HTMLElement;
  /** The colour a structure says it is, as a block wide enough to see, under
   *  the box that spells it. Hidden for everything that is not a colour. */
  private readonly colourBlock: HTMLElement;
  private readonly types: HTMLElement;
  /** The editor for an enum field, in place of the box. */
  private readonly enumEd: EnumEditor;
  /** The sections diagram pieces register (`viz/inspectorsections.ts`), and
   *  what each last drew, by section id, with the field and width it was
   *  drawn for. Kept so a render that changes nothing about the field (a
   *  chunk landing, the cursor moving inside the field) leaves a figure
   *  alone, zoom and all, rather than building it again under the pointer. */
  private readonly vizHost: HTMLElement;
  private vizDrawn = new Map<string, { readonly key: string; readonly el: HTMLElement }>();
  /** Human-readable dates and checks derived from format fields. */
  private readonly semantics: HTMLElement;
  /** The background sums this panel is listening to, and what it last showed
   *  of them, so a sum arriving re-renders only when it changes that. */
  private sumsHeard: { readonly job: object; readonly stop: () => void } | null = null;
  private sumShown: { readonly index: number; readonly key: string } | null = null;
  /** Which other fields settled this one's length, count, type or place. */
  private readonly origins: HTMLElement;
  /** Offer to open this field's bytes as a document in a tab of its own. */
  private readonly openAs: HTMLElement;
  /** What the hex view has selected, in file order. More than one run is
   *  allowed because a value a format does not keep in one piece is more than
   *  one run of bits. Empty when nothing is selected. */
  private selection: readonly BitRange[] = [];
  private readonly selectionEl: HTMLElement;
  private readonly selWhere: HTMLElement;
  private readonly selTable: HTMLElement;
  private readonly selLength: HTMLElement;
  private readonly selStatus: HTMLElement;
  /** The selection read as text, every way it can be. */
  private readonly selText: HTMLElement;
  /** What the text view is reading the file in, so the likeliest reading of a
   *  selection is the one at the top. Empty when it settled for itself. */
  textEncoding = "";
  /** Which single-byte page each of the two slots is reading high bytes as.
   *  Nothing in a file says which page it is in, so this is the reader's own
   *  choice and is kept between visits. */
  private pageA = storedChoice(CODEPAGE_A_KEY, CODEPAGES_A, CODEPAGE_A_DEFAULT);
  private pageB = storedChoice(CODEPAGE_B_KEY, CODEPAGES_B, CODEPAGE_B_DEFAULT);
  /** Which language the string literal row is written in. */
  private literalLang = storedChoice(LITERAL_LANG_KEY, LITERAL_LANGS, LITERAL_LANG_DEFAULT);
  /** Which of the choosers to put the keyboard back on after a re-render, so
   *  changing one with the keyboard does not lose it. */
  private refocus: string | null = null;
  private readonly selRows = new Map<SelKind, SelRow>();
  /** Which reading of the selection is open for typing into. Only one is, so
   *  the rest go on showing what the file says while it is being changed. */
  private editing: SelKind | null = null;
  /** Path of the field the structure panel is showing, if any. */
  private at: readonly number[] | null = null;
  /** A field picked by name stays shown until the cursor moves off it. */
  private pinned: readonly number[] | null = null;
  /** Deep parser-only paths start compact. The omitted middle can be expanded
   * in place when somebody does need to inspect the underlying wrappers. */
  private crumbsExpanded = false;
  /** How many of a structure's children the list has been asked to show.
   *  Grows a page at a time and starts over on a different field, so opening
   *  one long list does not make the next one long. */
  private childCap = CHILD_PAGE;
  private childCapFor = "";
  /** Which property rows are unfolded, and which field they belong to, as its
   *  path written the way `data-path` writes it. Kept on the panel rather than
   *  in the DOM so that re-reading the same field does not fold them up again,
   *  and cleared by moving to another field, whose properties are other
   *  questions and start folded. */
  private openProps = new Set<string>();
  private openPropsFor: string | null = null;
  /** A row unfolded from the keyboard, whose head went with the rest of the
   *  section when it was rebuilt. Focus goes back to the row that replaced it. */
  private focusProp: string | null = null;
  /** Whether the reader asked to see each name's path as the file stores it,
   *  remembered across files. And whether anything the properties list is
   *  building names a field stored another way, which is when the switch is
   *  offered. See `storedpath.ts`. */
  private storedShown = readShown(localStore());
  private storedSeen = false;
  /** The dependency row the pointer is resting on, so it can be unmarked when
   *  the pointer moves off it or the section is rebuilt underneath it. */
  private hoverRow: HTMLElement | null = null;

  /** Asked for when a breadcrumb is clicked, so the views can follow. */
  onPick: (path: readonly number[]) => void = () => {};
  /** Asked for when the reader follows a value to where the file has it again,
   *  in another tab: the JSON's from the memory, or the memory's from the JSON. */
  onFollowCopy: (copy: FieldCopy) => void = () => {};
  /** Asked for when the reader follows an offset, so the views can follow. */
  onGoTo: (bitOffset: number, ranges?: readonly BitRange[]) => void = () => {};
  /** The reader is pointing at a row naming another field, or has moved off it.
   *  Null means nothing is being pointed at. */
  onHoverField: (path: readonly number[] | null) => void = () => {};
  /** The panel was moved to an offset (`pinned` null) or to one field. Told
   *  whichever reading is showing, for the sidebar's other tab to follow. */
  onFollow: (bitOffset: number, pinned: readonly number[] | null) => void = () => {};
  /** Asked for when the reader opens a field's bytes as their own document. */
  onOpenTab: (bytes: Uint8Array, name: string, origin: string) => void = () => {};
  /** A compressed run was asked for as a document of its own. */
  onOpenUnpacked: (path: readonly number[]) => void = () => {};
  /** Open a list as a table of its own. */
  onOpenTable: (path: readonly number[]) => void = () => {};

  constructor(private readonly doc: Doc) {
    this.el = document.createElement("section");
    this.el.className = "inspector";
    this.el.setAttribute("aria-label", "Value at cursor");
    // Undo and redo from the inspector's buttons and lists, which hold focus
    // after a value is picked from them. A box with text in it keeps Ctrl+Z
    // for its own text.
    this.el.addEventListener("keydown", (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const k = e.key.toLowerCase();
      const redo = k === "y" || (k === "z" && e.shiftKey);
      if (k !== "z" && !redo) return;
      const t = e.target;
      const typing = (t instanceof HTMLInputElement && t.type !== "checkbox" && t.type !== "radio") || t instanceof HTMLTextAreaElement || (t instanceof HTMLElement && t.isContentEditable);
      if (typing && !(t instanceof HTMLInputElement && t.value === "")) return;
      e.preventDefault();
      if (redo) this.doc.redo();
      else this.doc.undo();
    });

    const head = document.createElement("div");
    head.className = "insp-head";
    const seg = document.createElement("div");
    seg.className = "seg";
    seg.setAttribute("role", "radiogroup");
    seg.setAttribute("aria-label", "Interpret the bytes at the cursor as");
    this.seg = seg;
    for (const [value, label] of [["structure", "Field"], ["le", "Little-endian"], ["be", "Big-endian"]] as const) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = label;
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", String(value === this.mode));
      b.addEventListener("click", () => {
        this.mode = value;
        for (const c of seg.children) c.setAttribute("aria-checked", String(c === b));
        this.render();
      });
      seg.append(b);
    }
    head.append(seg);

    const table = document.createElement("table");
    table.className = "insp-table";
    for (const lens of LENSES) {
      const tr = document.createElement("tr");
      const th = document.createElement("th");
      th.scope = "row";
      th.textContent = lens.label;
      const td = document.createElement("td");
      const input = document.createElement("input");
      input.type = "text";
      input.spellcheck = false;
      input.autocomplete = "off";
      input.setAttribute("aria-label", lens.label);
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") this.commit(lens, input);
        if (e.key === "Escape") {
          input.dataset["dirty"] = "0";
          this.render();
        }
      });
      input.addEventListener("blur", () => {
        if (input.dataset["dirty"] === "1") this.commit(lens, input);
      });
      input.addEventListener("input", () => {
        input.dataset["dirty"] = "1";
        input.classList.remove("invalid");
      });
      td.append(input);
      tr.append(th, td);
      table.append(tr);
      this.inputs.set(lens, input);
    }

    this.table = table;

    // Structure panel: where the cursor is in the template, and that field's value.
    this.struct = document.createElement("div");
    this.struct.className = "insp-struct";
    this.crumbs = document.createElement("div");
    this.crumbs.className = "insp-crumbs";
    this.crumbs.addEventListener("click", (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement)) return;
      if (t.dataset["expand"] !== undefined) {
        this.crumbsExpanded = true;
        this.render();
        return;
      }
      const p = t.dataset["path"];
      if (p !== undefined) this.onPick(p === "" ? [] : p.split("/").map(Number));
    });
    this.field = document.createElement("input");
    this.field.type = "text";
    this.field.spellcheck = false;
    this.field.autocomplete = "off";
    this.field.className = "insp-field";
    this.field.addEventListener("keydown", (e) => {
      if (e.key === "Enter") this.commitField();
      if (e.key === "Escape") {
        this.field.dataset["dirty"] = "0";
        this.clearError();
      }
    });
    this.field.addEventListener("focus", () => {
      if (this.field.dataset["dirty"] !== "1" && this.field.value === this.fieldText.shown) this.field.value = this.fieldText.edit;
    });
    this.field.addEventListener("blur", () => {
      if (this.field.dataset["dirty"] === "1") this.commitField();
      else if (this.field.value === this.fieldText.edit) this.field.value = this.fieldText.shown;
    });
    this.field.addEventListener("input", () => {
      this.field.dataset["dirty"] = "1";
      this.field.classList.remove("invalid");
    });
    this.area = document.createElement("textarea");
    this.area.className = "insp-area";
    this.area.spellcheck = false;
    this.area.rows = 3;
    this.area.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        this.commitField();
      }
      if (e.key === "Escape") {
        this.area.dataset["dirty"] = "0";
        this.clearError();
      }
      e.stopPropagation();
    });
    this.area.addEventListener("blur", () => {
      if (this.area.dataset["dirty"] === "1") this.commitField();
    });
    this.area.addEventListener("input", () => {
      this.area.dataset["dirty"] = "1";
      this.area.classList.remove("invalid");
    });

    // A code's bits, in place of the box. Two rows in one bordered ground so
    // that a label sits over the part of the string it names: the labels are
    // marked as decoration for a screen reader and refuse the selection, so a
    // drag across the digits copies the digits and nothing else.
    this.bitLabels = document.createElement("div");
    this.bitLabels.className = "insp-codebits-labels";
    this.bitLabels.setAttribute("aria-hidden", "true");
    this.bitRow = document.createElement("div");
    this.bitRow.className = "insp-codebits-row";
    this.bits = document.createElement("div");
    this.bits.className = "insp-codebits";
    // Named the way the box it stands in for is named, since it answers the
    // same question. A group rather than nothing, so the name is announced on
    // the way in: without a role an `aria-label` on a plain div says nothing.
    this.bits.setAttribute("role", "group");
    this.bits.hidden = true;
    this.bits.append(this.bitLabels, this.bitRow);

    this.note = document.createElement("div");
    this.note.className = "insp-note";
    this.detail = document.createElement("div");
    this.detail.className = "insp-detail";
    this.fieldRow = document.createElement("div");
    this.fieldRow.className = "insp-fieldrow";
    this.colourBlock = el("div", "insp-colour");
    this.colourBlock.hidden = true;
    this.colourBlock.setAttribute("aria-hidden", "true");
    // What the type permits, under the editor: the values an enum names, the
    // bytes a magic field wanted, the meaning of each bit of a flags field.
    // Absent for a type whose value already says everything.
    this.types = document.createElement("div");
    this.types.className = "insp-type";
    this.types.hidden = true;
    // The enum editor shows a refused write itself, beside the number that
    // was typed, so the status line stays empty for it.
    this.enumEd = new EnumEditor((p, text) => {
      const ok = this.applyValue(p, text);
      if (ok) return null;
      const message = this.status.textContent;
      this.status.textContent = "";
      return message;
    });
    this.semantics = document.createElement("div");
    this.semantics.className = "insp-semantics";
    this.semantics.hidden = true;
    this.origins = document.createElement("div");
    this.origins.className = "insp-origins";
    this.origins.hidden = true;
    this.origins.addEventListener("click", (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement)) return;
      const to = t.dataset["bit"];
      if (to !== undefined) return this.onGoTo(Number(to));
      // The row carries the path, not only the name inside it, so the value
      // beside the name and the space after it lead to the same field.
      const row = t.closest<HTMLElement>("[data-path]");
      const p = row?.dataset["path"];
      if (p !== undefined) this.onPick(pathOf(p));
    });
    // Pointing at a row that names another field says so, so the views can
    // mark that field while the pointer rests here: the two ends of one
    // connection, lit at the same time. A row that names no field of its own,
    // and the space between rows, are pointing at nothing.
    this.origins.addEventListener("mouseover", (e) => {
      const t = e.target;
      this.markHover(t instanceof HTMLElement ? t.closest<HTMLElement>("[data-path]") : null);
    });
    this.origins.addEventListener("mouseleave", () => this.markHover(null));
    this.openAs = document.createElement("div");
    this.openAs.className = "insp-openas";
    this.openAs.hidden = true;
    this.shape = document.createElement("div");
    this.shape.className = "insp-detail insp-shape";
    this.shape.hidden = true;
    this.problemLine = document.createElement("div");
    this.problemLine.className = "insp-problem";
    this.problemLine.hidden = true;
    this.docLine = document.createElement("div");
    this.docLine.className = "insp-doc";
    this.docLine.hidden = true;
    // A structure's children, which are the value it does not have one of.
    // The rows behave as the origin rows do: a click goes to the child, and
    // pointing at one lights it in the views while the pointer rests here.
    this.kids = document.createElement("div");
    this.kids.className = "insp-kids";
    this.kids.hidden = true;
    this.kids.addEventListener("click", (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement)) return;
      if (t.dataset["more"] !== undefined) {
        this.childCap += CHILD_PAGE;
        this.render();
        return;
      }
      const p = t.closest<HTMLElement>("[data-path]")?.dataset["path"];
      if (p !== undefined) this.onPick(pathOf(p));
    });
    this.kids.addEventListener("mouseover", (e) => {
      const t = e.target;
      this.markHover(t instanceof HTMLElement ? t.closest<HTMLElement>("[data-path]") : null);
    });
    this.kids.addEventListener("mouseleave", () => this.markHover(null));
    // The reading of a code, whose clauses lead to the table rows that set the
    // two widths. The rows behave as the origin rows do: a click goes to the
    // row, and pointing at one lights it in the views while the pointer rests
    // here.
    this.decoded = document.createElement("div");
    this.decoded.className = "insp-decoded";
    this.decoded.hidden = true;
    this.decoded.addEventListener("click", (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement)) return;
      const p = t.closest<HTMLElement>("[data-path]")?.dataset["path"];
      if (p !== undefined) this.onPick(pathOf(p));
    });
    this.decoded.addEventListener("mouseover", (e) => {
      const t = e.target;
      this.markHover(t instanceof HTMLElement ? t.closest<HTMLElement>("[data-path]") : null);
    });
    this.decoded.addEventListener("mouseleave", () => this.markHover(null));
    // The diagram pieces' sections go last, after everything the panel says
    // in words: they are pictures of the same field, for a reader who has
    // read the value and wants to see how it sits.
    this.vizHost = el("div", "insp-viz-sections");
    this.vizHost.hidden = true;
    this.fieldRow.append(subhead("Value"), this.field, this.enumEd.el, this.colourBlock, this.area, this.bits, this.shape, this.problemLine, this.docLine, this.note, this.kids, this.decoded, this.semantics, this.openAs, this.origins, this.types, this.vizHost);
    this.struct.append(this.crumbs, this.fieldRow);

    // How to lift an unaligned run of bits out of the bytes around it. Only
    // shown when the cursor is not on a byte boundary, where reading the value
    // out of a file takes more than an index.
    this.formula = document.createElement("div");
    this.formula.className = "insp-formula";
    this.formula.hidden = true;

    this.status = document.createElement("div");
    this.status.className = "insp-status";
    this.status.setAttribute("role", "status");

    // What is selected, above the readings at the cursor and outside the three
    // tabs, because a selection is its own question and the answer to it does
    // not depend on which reading is showing.
    this.selectionEl = document.createElement("div");
    this.selectionEl.className = "insp-selection";
    this.selectionEl.hidden = true;
    this.selWhere = document.createElement("div");
    this.selWhere.className = "insp-detail";
    this.selTable = document.createElement("table");
    this.selTable.className = "insp-table insp-seltable";
    this.selLength = document.createElement("td");
    const lengthRow = document.createElement("tr");
    const lengthHead = document.createElement("th");
    lengthHead.scope = "row";
    lengthHead.textContent = SEL_LENGTH;
    lengthRow.append(lengthHead, this.selLength);
    this.selTable.append(lengthRow);
    for (const row of SEL_ROWS) this.buildSelRow(row.kind, row.label);
    this.selStatus = document.createElement("div");
    this.selStatus.className = "insp-selstatus";
    this.selStatus.setAttribute("role", "status");
    this.selText = document.createElement("div");
    this.selText.className = "insp-seltext";
    this.selectionEl.append(subhead(SEL_TITLE), this.selWhere, this.selTable, this.selText, this.selStatus);

    // The address sits above every tab: the field reading and the two raw
    // readings all start at the same place, and that place is the first thing
    // to check.
    this.el.append(head, this.selectionEl, this.detail, this.struct, table, this.formula, this.status);
    doc.onChange(() => this.render());
  }

  /** `bitOffset` is absolute, counting from the top bit of byte 0. */
  setOffset(bitOffset: number): void {
    this.offset = bitOffset;
    this.pinned = null;
    this.render();
    this.onFollow(bitOffset, null);
  }

  /** What the hex view has selected. Several runs read as one number, in the
   *  order they are given, which is how a value split across a block is put
   *  back together. */
  setSelection(ranges: readonly BitRange[]): void {
    this.selection = ranges.filter((r) => r.endBit > r.startBit);
    this.renderSelection();
  }

  /** Pick which reading is shown. Used once at startup for a file with no
   * template, where the field reading would be empty. */
  setMode(mode: Mode): void {
    this.mode = mode;
    for (const c of this.seg.children) {
      c.setAttribute("aria-checked", String(c instanceof HTMLElement && c.textContent === modeLabel(mode)));
    }
    this.render();
  }

  /** Show this field rather than the innermost one at the cursor. */
  setPath(path: readonly number[]): void {
    this.pinned = path;
    this.render();
    this.onFollow(this.offset, path);
  }

  /** Drop a rejection message and put the stored value back. */
  private clearError(): void {
    this.status.textContent = "";
    this.field.classList.remove("invalid");
    this.area.classList.remove("invalid");
    this.render();
  }

  private commitField(): void {
    const widget: HTMLInputElement | HTMLTextAreaElement = this.area.hidden ? this.field : this.area;
    widget.dataset["dirty"] = "0";
    if (this.at === null) return;
    const r = this.doc.writeNode(this.at, widget.value);
    if (r.status === "error") {
      widget.classList.add("invalid");
      this.status.textContent = r.message;
      return;
    }
    if (r.status === "pending" || r.status === "working") {
      this.status.textContent = "Loading this part of the file…";
      return;
    }
    this.status.textContent = "";
  }

  private commit(lens: Lens, input: HTMLInputElement): void {
    input.dataset["dirty"] = "0";
    const bytes = lens.encode(input.value, this.mode === "le");
    if (bytes === null) {
      input.classList.add("invalid");
      this.status.textContent = `Not a valid ${lens.label} value.`;
      return;
    }
    this.doc.overwriteBits(this.offset, bytes, bytes.length * 8);
    this.status.textContent = "";
  }

  /**
   * One reading of the selection: the number on a single line, cut short
   * rather than wrapped, with a way to take it whole and a way to change it.
   * Both only appear under the pointer or the keyboard, because five rows of
   * buttons would bury the numbers they belong to.
   */
  private buildSelRow(kind: SelKind, label: string): void {
    const tr = document.createElement("tr");
    tr.hidden = true;
    const th = document.createElement("th");
    th.scope = "row";
    th.textContent = label;
    const td = document.createElement("td");
    const wrap = document.createElement("div");
    wrap.className = "insp-valrow";
    const text = document.createElement("span");
    text.className = "insp-val";
    const input = document.createElement("input");
    input.type = "text";
    input.spellcheck = false;
    input.autocomplete = "off";
    input.className = "insp-val-edit";
    input.hidden = true;
    input.setAttribute("aria-label", label);
    const acts = document.createElement("div");
    acts.className = "insp-acts";
    const copy = actionButton(copyIcon(), copyLabel(label));
    const edit = actionButton(editIcon(), editLabel(label));
    acts.append(copy, edit);
    wrap.append(text, input, acts);
    td.append(wrap);
    tr.append(th, td);
    this.selTable.append(tr);

    copy.addEventListener("click", () => void this.copyValue(text.textContent ?? ""));
    edit.addEventListener("click", () => this.startEdit(kind));
    // Double-clicking the number is the other way in, for readers who reach
    // for that before they notice the button.
    text.addEventListener("dblclick", () => this.startEdit(kind));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") this.commitSel(kind);
      if (e.key === "Escape") this.cancelEdit();
    });
    input.addEventListener("blur", () => {
      if (this.editing === kind) this.commitSel(kind);
    });
    input.addEventListener("input", () => {
      input.classList.remove("invalid");
      this.selStatus.textContent = "";
    });
    this.selRows.set(kind, { tr, text, input, edit });
  }

  private startEdit(kind: SelKind): void {
    const row = this.selRows.get(kind);
    if (row === undefined || row.tr.hidden) return;
    this.editing = kind;
    this.selStatus.textContent = "";
    this.renderSelection();
    row.input.focus();
    row.input.select();
  }

  private cancelEdit(): void {
    this.editing = null;
    this.selStatus.textContent = "";
    this.renderSelection();
  }

  /** Write the typed number back over the selected bits. */
  private commitSel(kind: SelKind): void {
    const row = this.selRows.get(kind);
    const ranges = this.selection;
    if (row === undefined || ranges.length === 0) return;
    const bits = ranges.reduce((n, r) => n + (r.endBit - r.startBit), 0);
    const parsed = parseSel(kind, row.input.value, bits);
    if (!parsed.ok) {
      row.input.classList.add("invalid");
      this.selStatus.textContent = parsed.why;
      return;
    }
    // The whole selection is one value, so writing it is one undo step even
    // where it is spread over several runs.
    this.editing = null;
    this.doc.beginBatch();
    writeRanges(this.doc, ranges, parsed.value, reversed(kind));
    this.doc.endBatch();
    this.selStatus.textContent = "";
  }

  private async copyValue(text: string): Promise<void> {
    if (text === "") return;
    try {
      await navigator.clipboard.writeText(text);
      this.selStatus.textContent = COPIED;
    } catch {
      this.selStatus.textContent = COPY_FAILED;
    }
  }

  /** The selection as a number, when there is one and it is short enough to
   *  be one. */
  private renderSelection(): void {
    const ranges = this.selection;
    this.selectionEl.hidden = ranges.length === 0;
    if (ranges.length === 0) {
      this.editing = null;
      return;
    }
    const bits = ranges.reduce((n, r) => n + (r.endBit - r.startBit), 0);
    this.selWhere.textContent = ranges
      .map((r) => `${formatOffset(r.startBit)} to ${formatOffset(r.endBit)}`)
      .join(", ");
    this.selLength.textContent = lengthText(bits);
    // Past the limit the number rows are simply absent. Nothing selects a
    // thousand bytes meaning to read them as one integer, so there is nothing
    // to explain.
    const v = bits <= SELECTION_LIMIT_BITS ? readBits(this.doc, ranges) : null;
    // A read that came back short for bytes that cannot be made is not still
    // loading: the status says why, and no number is shown.
    const lost = bits <= SELECTION_LIMIT_BITS && v === null ? unreadableWhy(this.doc, ranges) : null;
    const loading = bits <= SELECTION_LIMIT_BITS && v === null && lost === null;
    this.selStatus.textContent = lost !== null ? SEL_TEXT_UNREADABLE(lost) : loading ? LOADING : this.selStatus.textContent;
    // Reversing bytes only means anything when the selection is made of whole
    // bytes lying together, which is the only case a format would have stored
    // the other way round.
    const one = ranges[0];
    const whole = ranges.length === 1 && one !== undefined && one.startBit % 8 === 0 && bits % 8 === 0 && bits > 8;
    const le = whole && one !== undefined && v !== null ? readBits(this.doc, [one], true) : null;
    for (const [kind, row] of this.selRows) {
      const raw = reversed(kind) ? le : v;
      const show = raw !== null && (!reversed(kind) || whole);
      row.tr.hidden = !show;
      if (!show) continue;
      const value = formatSel(kind, raw, bits);
      row.text.textContent = value;
      row.text.title = value;
      const open = this.editing === kind;
      row.text.hidden = open;
      row.input.hidden = !open;
      row.edit.hidden = open;
      // Only overwrite the box while it is not being typed into.
      if (open && document.activeElement !== row.input) row.input.value = value;
      if (!open) row.input.classList.remove("invalid");
    }
    // Whole bytes lying together, which is what characters are made of. Not
    // the `whole` above: that also wants more than one byte, because reversing
    // the bytes of a single one says nothing. One byte is a character.
    const readable = ranges.length === 1 && one !== undefined && one.startBit % 8 === 0 && bits % 8 === 0 && bits >= 8;
    this.renderSelectionText(ranges, bits, readable);
  }

  /**
   * The selection read as text. Only for a run of whole bytes lying together:
   * a selection made over the bits is not characters, which is the same reason
   * the byte-reversed number rows only appear for whole bytes.
   *
   * One row per encoding, always in the same order, so a reading is found in
   * the same place from one selection to the next. The two code-page rows are
   * chosen by the reader: the chooser is the row's label, and what the page
   * makes of the bytes sits beside it, so a change is seen where it was made.
   * A row that agrees with the UTF-8 one is drawn quieter, so the one that
   * differs is the one that stands out.
   */
  private renderSelectionText(ranges: readonly BitRange[], bits: number, readable: boolean): void {
    const one = ranges[0];
    // A render that draws no choosers has none to put the keyboard back on,
    // and a note left standing would take focus off whatever is next.
    if (!readable || one === undefined || bits === 0) {
      this.refocus = null;
      this.selText.hidden = true;
      this.selText.replaceChildren();
      return;
    }
    const atByte = one.startBit / 8;
    const nBytes = bits / 8;
    const got = this.doc.selectionText(atByte, nBytes, this.textEncoding, this.pageA, this.pageB);
    // Some of the bytes cannot be made, so no reading of them is shown. A
    // selection short enough to be read as a number has the reason in its
    // status line already, which is said once; a longer one has it here,
    // under the heading the readings would have.
    if (got?.unreadable !== undefined) {
      this.refocus = null;
      if (bits <= SELECTION_LIMIT_BITS) {
        this.selText.hidden = true;
        this.selText.replaceChildren();
        return;
      }
      const note = document.createElement("div");
      note.className = "insp-reading-miss";
      note.textContent = SEL_TEXT_UNREADABLE(got.unreadable);
      this.selText.replaceChildren(subhead(SEL_TEXT_TITLE), note);
      this.selText.hidden = false;
      return;
    }
    if (got === null || (got.readings.length === 0 && got.refused.length === 0)) {
      this.refocus = null;
      this.selText.hidden = true;
      return;
    }
    const by = new Map<string, string>();
    for (const r of got.readings) for (const enc of r.encodings) by.set(enc, r.text);
    const utf8 = by.get("UTF-8") ?? null;
    const ascii = by.has("ASCII");
    const rows: Node[] = [
      this.readingRow(ascii ? SEL_TEXT_UTF8_ASCII : "UTF-8", "UTF-8", by.get("UTF-8"), null),
      this.readingRow("UTF-16 LE", "UTF-16 LE", by.get("UTF-16 LE"), utf8),
      this.readingRow("UTF-16 BE", "UTF-16 BE", by.get("UTF-16 BE"), utf8),
      this.readingRow(this.pagePicker("a"), this.pageA, by.get(this.pageA), utf8),
      this.readingRow(this.pagePicker("b"), this.pageB, by.get(this.pageB), utf8),
      this.literalRow(atByte, nBytes),
    ];
    const parts: Node[] = [subhead(SEL_TEXT_TITLE), ...rows];
    if (!got.all) {
      const cut = document.createElement("div");
      cut.className = "insp-reading-miss";
      cut.textContent = SEL_TEXT_PARTIAL(got.read);
      parts.push(cut);
    }
    this.selText.replaceChildren(...parts);
    this.selText.hidden = false;
    // Changing a chooser rebuilds these rows and throws the old one away, so
    // the keyboard is put back on the new one in its place.
    if (this.refocus !== null) {
      const back = this.selText.querySelector<HTMLSelectElement>(`select[data-slot="${this.refocus}"]`);
      this.refocus = null;
      back?.focus();
    }
  }

  /**
   * One encoding's row. `label` is what names the row: plain text, or the
   * chooser for a code-page row. `text` undefined means the bytes are not
   * valid in this encoding, which is said in the reading's place rather than
   * by leaving the row out: a missing row reads as a forgotten one.
   * `same` is the UTF-8 reading, for quietening a row that only repeats it.
   */
  private readingRow(label: string | HTMLElement, name: string, text: string | undefined, same: string | null): HTMLElement {
    const row = document.createElement("div");
    row.className = "insp-reading";
    const who = document.createElement("span");
    who.className = "insp-reading-enc";
    who.append(label);
    row.append(who);
    if (text === undefined) {
      const miss = document.createElement("span");
      miss.className = "insp-reading-miss";
      miss.textContent = SEL_TEXT_NOT_VALID;
      row.append(miss);
      return row;
    }
    if (same !== null && text === same) row.classList.add("is-same");
    this.readingCell(row, text, withPictures(text), copyLabel(name), expandLabel(name), collapseLabel(name));
    return row;
  }

  /** The text of a row, with its copy and expand buttons. `shown` is the text
   *  as drawn; `text` is what gets copied. */
  private readingCell(row: HTMLElement, text: string, shown: string, copyTip: string, expandTip: string, collapseTip: string): void {
    const cell = document.createElement("span");
    cell.className = "insp-reading-text";
    // Control characters as their pictures, the way the text view shows
    // them: a selected line feed drawn as a line feed is a row that looks
    // empty, and empty is what "these bytes say nothing" would look like.
    cell.textContent = shown;
    cell.title = text;
    const acts = document.createElement("div");
    acts.className = "insp-acts";
    const copy = actionButton(copyIcon(), copyTip);
    const expand = actionButton(expandIcon(), expandTip);
    acts.append(copy, expand);
    row.append(cell, acts);
    copy.addEventListener("click", () => void this.copyValue(text));
    expand.addEventListener("click", () => {
      const open = row.classList.toggle("is-open");
      expand.replaceChildren(open ? collapseIcon() : expandIcon());
      const label = open ? collapseTip : expandTip;
      expand.title = label;
      expand.setAttribute("aria-label", label);
    });
    // A reading that already fits has nothing to expand into.
    row.addEventListener("pointerenter", () => {
      expand.hidden = !row.classList.contains("is-open") && cell.scrollWidth <= cell.clientWidth;
    });
  }

  /** The chooser that is one code-page row's label. Which page a run of high
   *  bytes is read as is the reader's own decision, so it is made on the row
   *  that shows the answer. */
  private pagePicker(slot: "a" | "b"): HTMLSelectElement {
    const pages = slot === "a" ? CODEPAGES_A : CODEPAGES_B;
    const pick = picker(pages, slot === "a" ? this.pageA : this.pageB, SEL_TEXT_PAGE_LABEL, slot);
    pick.addEventListener("change", () => {
      if (slot === "a") this.pageA = pick.value;
      else this.pageB = pick.value;
      rememberChoice(slot === "a" ? CODEPAGE_A_KEY : CODEPAGE_B_KEY, pick.value);
      this.refocus = slot;
      this.renderSelection();
    });
    return pick;
  }

  /** The selection as a string literal, in whichever language is wanted: what
   *  to paste into a parser being written against the file. */
  private literalRow(atByte: number, nBytes: number): HTMLElement {
    const row = document.createElement("div");
    row.className = "insp-reading insp-reading-literal";
    const who = document.createElement("span");
    who.className = "insp-reading-enc";
    const pick = picker(LITERAL_LANGS, this.literalLang, SEL_TEXT_LANG_LABEL, "lang", LITERAL_LANG_NAMES);
    pick.addEventListener("change", () => {
      this.literalLang = pick.value;
      rememberChoice(LITERAL_LANG_KEY, pick.value);
      this.refocus = "lang";
      this.renderSelection();
    });
    who.append(pick);
    row.append(who);
    const lit = this.doc.selectionLiteral(atByte, nBytes, this.literalLang) ?? "";
    this.readingCell(row, lit, lit, SEL_TEXT_LITERAL_COPY, SEL_TEXT_LITERAL_EXPAND, SEL_TEXT_LITERAL_COLLAPSE);
    return row;
  }

  render(): void {
    this.renderSelection();
    const structure = this.mode === "structure";
    this.struct.hidden = !structure;
    this.table.hidden = structure;
    if (structure) return this.renderStructure();

    // The raw readings all start at the cursor, so the address is the cursor's
    // own and the width the formula explains is one byte of the run.
    this.detail.hidden = false;
    const here = document.createElement("span");
    here.className = "addr";
    here.textContent = formatOffset(this.offset);
    this.detail.replaceChildren(here);
    this.showFormula(this.offset, 8, true);

    const { bytes, complete, unreadable } = this.doc.readBits(this.offset, 64);
    const avail = Math.max(0, Math.floor((this.doc.lengthBits - this.offset) / 8));
    const view = new DataView(bytes.buffer);
    for (const [lens, input] of this.inputs) {
      if (input.dataset["dirty"] === "1" && document.activeElement === input) continue;
      const fits = lens.size <= avail;
      input.disabled = !fits;
      input.classList.remove("invalid");
      // Bytes that cannot be made read as zeroes, which no value is read from.
      // Only the boxes whose bytes reach them say so.
      const lost = reaches(unreadable, this.offset / 8, lens.size);
      input.title = lost && unreadable != null ? unreadable.why : "";
      if (!fits) {
        input.value = "";
        input.placeholder = avail === 0 ? "end of file" : `needs ${lens.size} bytes, ${avail} left`;
      } else if (lost) {
        input.value = "";
        input.placeholder = UNREADABLE_VALUE;
      } else if (!complete && unreadable == null) {
        input.value = "";
        input.placeholder = "loading";
      } else {
        input.placeholder = "";
        input.value = lens.decode(view, this.mode === "le");
      }
    }
  }

  /** Where the cursor is in the template, and what that field holds. */
  private renderStructure(): void {
    if (this.doc.template === null) {
      this.at = null;
      // The Fields table below says where to pick one; saying it twice is noise.
      this.crumbs.textContent = "No template selected.";
      this.hideField();
      this.status.textContent = "";
      return;
    }
    const found = this.pinned === null ? this.doc.locate(this.offset) : ({ status: "ok", node: this.pinned } as const);
    if (found.status !== "ok") {
      this.at = null;
      this.crumbs.textContent =
        found.status === "pending" || found.status === "working"
          ? "Loading this part of the file…"
          : "No field at this offset.";
      this.hideField();
      return;
    }
    // The cursor on the digits of a JSON string read as a structure is in the
    // decoded run. The string is the one drawn, and the one to edit.
    const path: readonly number[] = drawnPath(found.node, (p) => {
      const r = this.doc.templateNode(p);
      return r.status === "ok" ? r.node : null;
    });
    const node = this.doc.templateNode(path);
    if (node.status !== "ok") {
      this.at = null;
      this.crumbs.textContent =
        node.status === "pending" || node.status === "working" ? "Loading this part of the file…" : node.message;
      this.hideField();
      return;
    }
    this.at = path;
    const n = node.node;
    this.crumbs.replaceChildren(...this.trail(path));
    this.fieldRow.hidden = false;
    this.detail.hidden = false;
    const at = document.createElement("span");
    at.className = "addr";
    at.append(...address(formatAddress(fieldStart(n.offset_bits, n.lsb_first), n.space), plusTitle(n)));
    // A field read out of a compressed stream is at an address of that
    // stream, not of the file, and the two look the same written down. The
    // trail above already says which stream; this says which space the number
    // belongs to, beside the number.
    // The type and the size used to be here too. They moved under the box,
    // beside the value they describe: a reader who wants to know what they
    // are looking at looks at the value first and the line under it next.
    const inside = n.space === 0 ? "" : ` ${n.joined ? JOINED.inside : DECODED_INSIDE}`;
    this.detail.replaceChildren(at, inside);
    const named = typeText(n);
    this.shape.textContent = named === "" ? rowSizeText(n) : `${named} · ${rowSizeText(n)}`;
    this.shape.hidden = false;
    this.showProblem(n);
    this.docLine.textContent = n.doc ?? "";
    this.docLine.hidden = n.doc === undefined;
    // The formula reads bytes of the file by address. There is no address of
    // the file for these bytes, so there is no formula to write.
    if (n.space === 0) this.showFormula(n.offset_bits, n.size_bits, false, n.lsb_first);
    else {
      this.formula.hidden = true;
      this.formula.replaceChildren();
    }
    // A compressed run nothing could open says so where its value would be.
    if (n.refused !== null) {
      const why = el("span", "", refusedText(n.refused));
      const limit = refusedTitle(n.refused, formatLimit(RESIDENT_BYTES));
      if (limit !== undefined) why.title = limit;
      this.detail.append(" · ", why);
    }
    // Whether this field is one of a compressed block's codes decides three
    // things below, so it is settled once here: what the box holds, whether
    // there is a reading to show under it, and how the Length row is worded.
    const isCode = this.isCode(path, n);
    const code = isCode ? this.codeAt(path, n) : null;
    this.fillValue(path, n, isCode, code);
    this.fillDecoded(code);
    this.fillProperties(path, n, code);
    this.fillTypes(path, n);
    this.fillSemantics(path, n);
    this.fillOpenAs(path, n);
    this.fillVizSections(path, n);
  }

  /**
   * The registered diagram sections that apply to this field, after the
   * panel's own. A section is asked to draw again only when the field, its
   * value or the panel's width changes, or when it last answered null because
   * its bytes were still on the way.
   */
  private fillVizSections(path: readonly number[], n: TemplateNode): void {
    const sections = inspectorSectionsFor(this.doc, n);
    if (sections.length === 0 && this.vizDrawn.size === 0) {
      this.vizHost.hidden = true;
      return;
    }
    // In steps of eight pixels, so a panel being dragged wider redraws its
    // figures a few times rather than on every pixel.
    const width = Math.max(0, Math.floor(this.fieldRow.clientWidth / 8) * 8);
    const fieldKey = `${path.join("/")}|${n.offset_bits}|${n.size_bits}|${n.value}`;
    const next = new Map<string, { readonly key: string; readonly el: HTMLElement }>();
    const shown: HTMLElement[] = [];
    for (const section of sections) {
      // The base addresses are written in is in the key: the figures write
      // offsets, and changing it in Settings has to draw them again.
      const key = `${this.doc.template ?? ""}|${width}|${addressStyleKey()}|${section.key?.(this.doc, n, path) ?? fieldKey}`;
      const prev = this.vizDrawn.get(section.id);
      if (prev !== undefined && prev.key === key) {
        next.set(section.id, prev);
        shown.push(prev.el);
        continue;
      }
      const drawn = section.draw({ doc: this.doc, node: n, path, width });
      if (drawn === null) continue;
      drawn.classList.add("insp-viz");
      drawn.dataset["section"] = section.id;
      next.set(section.id, { key, el: drawn });
      shown.push(drawn);
    }
    // A figure being replaced may hold the keyboard focus (its arrow keys
    // moved the cursor, which is what redrew it) or have a hover card up for
    // the pointer resting on it. The focus goes to the same section's new
    // figure, so the next key press reaches it; the card goes, since what it
    // described is gone and the old figure will never hear the pointer leave.
    let refocus: HTMLElement | null = null;
    for (const [id, prev] of this.vizDrawn) {
      const now = next.get(id);
      if (now?.el === prev.el) continue;
      if (prev.el.contains(document.activeElement)) refocus = now?.el ?? null;
      if (prev.el.matches(":hover")) hideTip();
    }
    this.vizDrawn = next;
    const same = shown.length === this.vizHost.children.length && shown.every((e, i) => this.vizHost.children[i] === e);
    if (!same) this.vizHost.replaceChildren(...shown);
    this.vizHost.hidden = shown.length === 0;
    if (refocus !== null && refocus.tabIndex >= 0) refocus.focus({ preventScroll: true });
  }

  /**
   * Whether the field is one code of a compressed block's payload.
   *
   * Read off what the run holding it calls its children rather than off the
   * field's type name: the run is `codes` and one of them is a `code`, which
   * is the same word the listing counts them in and the same word the heading
   * over them uses. A step that is not one code is a structure with fields in
   * it, which is why the composite ones are refused here: a stored block's
   * payload and an LZW token are steps of a run of codes and are not codes.
   */
  private isCode(path: readonly number[], n: TemplateNode): boolean {
    if (n.composite || path.length === 0) return false;
    const up = this.doc.templateNode(path.slice(0, -1));
    return up.status === "ok" && up.node.unit === "code";
  }

  /**
   * That code taken apart, with the answer kept until the cursor moves.
   *
   * Nothing of this is in the trace, which keeps a decoded literal or a length
   * and a distance and throws away which symbols carried them, how wide their
   * codes were and how many extra bits followed each. So the block's tables
   * are rebuilt and the step's bits read again, which is worth doing for the
   * one step under the cursor and is why it is asked here, on the field the
   * cursor landed on, and nowhere in a draw of the listing or the rows.
   *
   * A code sits at the stream's offset plus the bit its step began at, so the
   * node's own offset and the stream's are both handed over: the one minus the
   * other is the number the trace counts in, and the node's offset is the bit
   * of the file that asks which bytes the code wrote.
   */
  private codeAt(path: readonly number[], n: TemplateNode): CodeAt | null {
    const key = path.join("/");
    if (key === this.codeFor && this.code !== null) return this.code;
    if (key !== this.codeFor) {
      this.codeFor = key;
      this.code = null;
    }
    const stream = this.streamAbove(path);
    if (stream === null) return null;
    const found = this.doc.decodedCode(stream.path, stream.offset_bits, n.offset_bits);
    this.code = found === null ? null : { step: found.step, out: found.out, stream: stream.path };
    return this.code;
  }

  /** The compressed run the field was read out of, and where it starts, for a
   *  field the decoder laid down. Null for a field of the file itself. */
  private streamAbove(path: readonly number[]): { readonly path: readonly number[]; readonly offset_bits: number } | null {
    for (let i = path.length - 1; i >= 1; i--) {
      const at = path.slice(0, i);
      const node = this.doc.templateNode(at);
      if (node.status === "ok" && node.node.decoded) return { path: at, offset_bits: node.node.offset_bits };
    }
    return null;
  }

  /**
   * A field whose bytes are a whole embedded file, or any plain run of bytes,
   * can be opened as a document in a tab of its own. A run stored compressed
   * is decompressed on the way, which is the point: those bytes exist nowhere
   * in this file, so a tab is the only place to read them.
   */
  private fillOpenAs(path: readonly number[], n: TemplateNode): void {
    const parts: Node[] = [];
    // A compressed run that opened can be read in its own right, in a tab that
    // stays connected to the bytes it came from, and so can a stream joined
    // from several runs, with the words the listing offers each with. A run
    // that would not open has no button; the line saying why is already beside
    // the address above. A joined stream is offered whatever its length, and
    // one too large to open says so when the button is pressed.
    const first = n.composite && n.child_count > 0 ? this.doc.templateNode([...path, 0]) : null;
    const offer = streamOffer(path, n, first?.status === "ok" ? first.node : null);
    if (offer !== null) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "insp-check-button";
      const run = foldedStream(n) === null ? null : this.doc.templateNode(offer.open);
      button.textContent = offer.joined ? JOINED.open : UNPACKED.open(run?.status === "ok" ? run.node.codec_kind : n.codec_kind);
      button.title = UNPACKED.openTitle(n.name);
      button.addEventListener("click", () => this.onOpenUnpacked(offer.open));
      parts.push(button);
    }
    // A stream joined from parts of the file that takes up no bytes of the
    // file itself, such as a Proxmark3 dump's `memory`, is a field the cursor
    // can never land on, so its own button would never show. The template
    // says to offer it here instead, wherever the cursor is in the file.
    for (const s of openAnywhere(this.doc)) {
      if (offer !== null && offer.open.join(".") === s.path.join(".")) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "insp-check-button";
      button.textContent = JOINED.openNamed(s.name);
      button.title = UNPACKED.openTitle(s.name);
      button.addEventListener("click", () => this.onOpenUnpacked(s.path));
      parts.push(button);
    }
    // A list of records, or a run of samples, read as rows. Offered on the
    // list itself and on anything inside it: a reader whose cursor is on one
    // field of one record is looking at a table, and having to find the row
    // above it first is a step that answers nothing.
    const table = this.tableAbove(path);
    if (table !== null) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "insp-check-button";
      button.textContent = TABLE.open(table.rowWord);
      button.title = TABLE.tabTooltip(table.rowWord, table.name, this.doc.name, docPlaces(this.doc, table.path));
      const at = table.path;
      button.addEventListener("click", () => this.onOpenTable(at));
      parts.push(button);
    }
    const plan = openPlan(this.doc, path, n);
    if (plan !== null) {
      const detail = document.createElement("div");
      detail.className = "insp-detail";
      detail.textContent = plan.detail;
      parts.push(subhead("Open as a file"), detail);
      if (plan.load !== null) parts.push(this.openButton(plan));
    }
    if (parts.length === 0) {
      this.openAs.hidden = true;
      this.openAs.replaceChildren();
      return;
    }
    this.openAs.replaceChildren(...parts);
    this.openAs.hidden = false;
  }

  /** The field at the cursor read as a table, or the nearest thing above it
   *  that reads as one. Null when nothing on the way to the root does. */
  private tableAbove(path: readonly number[]): { readonly path: readonly number[]; readonly name: string; readonly rowWord: string } | null {
    for (let i = path.length; i >= 0; i--) {
      const at = path.slice(0, i);
      const node = this.doc.templateNode(at);
      if (node.status !== "ok") continue;
      const plan = tablePlan(this.doc, node.node);
      if (plan !== null) return { path: at, name: node.node.name, rowWord: plan.rowWord };
    }
    return null;
  }

  private openButton(plan: OpenPlan): HTMLElement {
    const load = plan.load;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "insp-check-button";
    button.textContent = `Open ${plan.name}`;
    button.addEventListener("click", () => {
      if (load === null) return;
      button.disabled = true;
      this.status.textContent = "Loading…";
      load()
        .then((bytes) => {
          this.status.textContent = "";
          this.onOpenTab(bytes, plan.name, plan.origin);
        })
        .catch((cause: unknown) => {
          this.status.textContent = cause instanceof Error ? cause.message : "Couldn't open these bytes.";
        })
        .finally(() => {
          button.disabled = false;
        });
    });
    return button;
  }

  /**
   * What the code at the cursor stands for: the section between the bits it is
   * and the properties of the field it is.
   *
   * The two levels are kept apart on purpose. Above this the value is the
   * code's own bits, which are in the file; here is what this block's tables
   * say those bits mean, which is not. The widths are the working: a match is
   * a length code, its extra bits, a distance code and its extra bits, and the
   * four of them add up to the Length row below. A reader who adds them has
   * checked the whole account of the step.
   */
  private fillDecoded(code: CodeAt | null): void {
    if (code === null) {
      this.decoded.hidden = true;
      this.decoded.replaceChildren();
      return;
    }
    const rows = document.createElement("dl");
    rows.className = "insp-facts insp-decoded-rows";
    const add = (label: string, value: string | (Node | string)[], ...under: Node[]): void => {
      const dt = document.createElement("dt");
      dt.textContent = label;
      const dd = document.createElement("dd");
      dd.append(...(typeof value === "string" ? [value] : value), ...under);
      rows.append(dt, dd);
    };
    const step = code.step;
    const dist = step.distance;
    if (step.kind === "match" && dist !== undefined) {
      const len = step.symbol.value;
      // The idiom, and the overlap, said outright: both are the format working
      // as intended and both read as a mistake to anybody meeting them for the
      // first time. A copy that starts one byte back is a run of one byte
      // repeated; one whose source is shorter than its length is reading bytes
      // the same step is still writing.
      const note =
        dist.value === 1 ? DECODED.repeated(len) : dist.value < len ? DECODED.overlap(dist.value) : null;
      add(DECODED.copiesLabel, DECODED.copies(len, dist.value), ...(note === null ? [] : [this.codeClause(note, null)]));
      add(DECODED.lengthLabel, DECODED.codeSymbol(step.symbol.symbol), ...this.widthLines(code, step.symbol, DECODED.lengthSum, false));
      add(DECODED.distanceLabel, DECODED.codeSymbol(dist.symbol), ...this.widthLines(code, dist, DECODED.distanceSum, true));
    } else if (step.kind === "end-of-block") {
      add(DECODED.endLabel, DECODED.endWrites);
      add(DECODED.symbolLabel, DECODED.symbolNumber(step.symbol.symbol));
    } else {
      add(DECODED.literalLabel, DECODED.literalByte(step.symbol.value));
      add(DECODED.symbolLabel, DECODED.symbolNumber(step.symbol.symbol));
    }
    // Where the bytes went, in the unpacked stream's own addresses. Left off
    // where the step wrote nothing, which is the end mark: an address and a
    // count of no bytes would put it somewhere it never was.
    const out = code.out;
    if (out !== null && out.out_end > out.out_start) {
      const bytes = out.out_end - out.out_start;
      const at = DECODED.wrote(
        formatAddress(out.out_start * 8, 1),
        bytes === 1 ? null : formatAddress((out.out_end - 1) * 8, 1),
      );
      add(DECODED.writtenLabel, address(at, DECODED_PLUS_TITLE), this.codeClause(DECODED_INSIDE, null));
    }
    this.decoded.replaceChildren(subhead(DECODED.title), rows);
    this.decoded.hidden = false;
  }

  /**
   * The lines under one of a match's two code rows: how wide the code was,
   * and, where extra bits followed it, what they came to.
   *
   * The width is the way to the table row that set it. In a fixed block the
   * same words with nowhere to go: RFC 1951 set those widths and there is
   * nothing in the file to point at. That is where the second line comes in.
   * Everywhere else on this panel a clause a reader wants to check is a button
   * to the bits that settled it, and a clause that is not one is a dead end
   * they will click at anyway; so the fixed block answers the question in
   * words instead, in italic and with no hover, which is how a reader can see
   * it is not a link and not something read out of this file.
   *
   * The arithmetic is a further line rather than a tail on the first, and never
   * a link. The two sums answer different rows, the widths adding to Length
   * two sections down and this to Copies at the top, so a reader checking one
   * of them should not have to pick it out of a sentence holding both. It is
   * left off entirely where there were no extra bits: the width line has
   * already said so, and `length 5 + 0 = 5` is a sum with nothing in it.
   */
  private widthLines(
    code: CodeAt,
    part: DecodedCode,
    sum: (base: number, extra: number, total: number) => string,
    distance: boolean,
  ): HTMLElement[] {
    const lines = [this.codeClause(DECODED.codeBits(part.code_bits, part.extra_bits), this.entryPath(code, part))];
    if (code.step.block_kind === "fixed") {
      const rfc = this.codeClause(DECODED.rfcFixed(DECODED.fixedRange(part.symbol, distance)), null);
      rfc.classList.add("insp-decoded-rfc");
      lines.push(rfc);
    }
    if (part.extra_bits !== 0) lines.push(this.codeClause(sum(part.value - part.extra, part.extra, part.value), null));
    return lines;
  }

  /** The second line under a Decoded row: quieter than the fact above it, and
   *  a button where it leads somewhere, so the keyboard can reach the row it
   *  names as well as the pointer. */
  private codeClause(text: string, to: readonly number[] | null): HTMLElement {
    const line = document.createElement(to === null ? "div" : "button");
    line.className = "insp-decoded-how";
    if (line instanceof HTMLButtonElement) line.type = "button";
    if (to !== null) line.dataset["path"] = to.join("/");
    line.textContent = text;
    return line;
  }

  /** Which row of the block's tables set a code's width, as a path. Child 1 of
   *  a stream is its blocks, and the row sits among the block's own children
   *  at the index the query gives. Null for a fixed block, whose two tables
   *  are in RFC 1951 rather than in the file. */
  private entryPath(code: CodeAt, part: DecodedCode): readonly number[] | null {
    if (part.entry_child === undefined) return null;
    return [...code.stream, 1, code.step.block, part.entry_child];
  }

  /** Date lenses keep the stored integer visible above. Large integrity
   * ranges wait for an explicit click instead of making field selection read
   * the whole file. */
  private fillSemantics(path: readonly number[], n: TemplateNode): void {
    const date = this.dateText(path);
    const plan = this.integrityPlan(path, n);
    const placeholder = this.archiveSumAt(n);
    if (date === null && plan === null && placeholder === null) {
      this.semantics.hidden = true;
      this.semantics.replaceChildren();
      return;
    }
    const parts: Node[] = [];
    if (date !== null) {
      const value = document.createElement("div");
      value.className = "insp-semantic-value";
      value.append(subhead("Date & time"), date.text);
      parts.push(value);
      if (date.note !== null) {
        const note = document.createElement("div");
        note.className = "insp-note";
        note.textContent = date.note;
        parts.push(note);
      }
    }
    if (plan !== null) {
      // A sum whose field holds a placeholder is not checked: against the
      // nought in the field every file would read as damaged.
      parts.push(this.integrityWidget(plan, placeholder === null ? null : this.archiveSumState(placeholder, plan)));
    } else if (placeholder !== null) {
      parts.push(this.archiveSumState(placeholder, null));
    }
    this.semantics.replaceChildren(...parts);
    this.semantics.hidden = false;
  }

  /**
   * Whether the field is a CRC-32 field of an archive built from a folder too
   * large to sum before it opened, which holds nought until the sum is written
   * in, and where it is. Only a field of the file itself, still where the
   * archive was built with it, still nought, and not one a reader has typed
   * over: a field holding any other number is checked like any other, so a
   * wrong one still reads as a mismatch.
   */
  private archiveSumAt(n: TemplateNode): { readonly slot: ArchiveSumSlot; readonly at: number } | null {
    const sums = this.doc.archiveSums;
    this.sumShown = null;
    if (sums === null || n.space !== 0 || n.size_bits !== 32 || n.offset_bits % 8 !== 0) return null;
    const at = n.offset_bits / 8;
    const from = this.doc.sourceByteOf(at);
    const slot = from === null ? null : sums.slotAt(from);
    if (slot === null || this.doc.read(at, 4).bytes.some((b) => b !== 0)) return null;
    const job = sums.job;
    if (this.sumsHeard?.job !== job) {
      this.sumsHeard?.stop();
      // Reads come in every few megabytes; the panel changes only when the job
      // starts, fails or finishes a file.
      const stop = job.onChange(() => {
        if (this.sumShown !== null && this.sumShown.key !== this.sumKey(this.sumShown.index)) this.render();
      });
      this.sumsHeard = { job, stop };
    }
    this.sumShown = { index: slot.index, key: this.sumKey(slot.index) };
    return { slot, at };
  }

  /** What the panel shows of entry `index`'s background sum. */
  private sumKey(index: number): string {
    const job = this.doc.archiveSums?.job;
    return job === undefined ? "" : `${index} ${job.started} ${job.sum(index)} ${job.error?.message}`;
  }

  /**
   * What a placeholder CRC-32 field is waiting on, in the Integrity section's
   * result slot or, for the central directory's copy, under the value. The
   * sum is of the file as it was on disk, so once those bytes are edited it
   * is no longer theirs and is not offered; with an Integrity section the
   * sum of the bytes as they are now can be taken instead.
   */
  private archiveSumState(where: { readonly slot: ArchiveSumSlot; readonly at: number }, plan: IntegrityPlan | null): HTMLElement {
    const job = (this.doc.archiveSums as NonNullable<Doc["archiveSums"]>).job;
    const { slot, at } = where;
    const box = document.createElement("div");
    box.className = "insp-check-result insp-sum-state";
    const line = (className: string, ...children: (Node | string)[]): HTMLElement => {
      const d = document.createElement("div");
      d.className = className;
      d.append(...children);
      return d;
    };
    const button = (text: string, act: () => void): HTMLButtonElement => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "insp-check-button";
      b.textContent = text;
      b.addEventListener("click", act);
      return b;
    };
    const hex = (crc: number): string => `0x${crc.toString(16).padStart(8, "0")}`;
    const known = (crc: number): void => {
      const update = button(ARCHIVE_SUMS.updateTo(hex(crc)), () => {
        const bytes = new Uint8Array(4);
        new DataView(bytes.buffer).setUint32(0, crc, true);
        this.doc.replaceAt(at, 4, bytes);
      });
      box.replaceChildren(line("", ARCHIVE_SUMS.placeholder), update);
    };
    const failed = (message: string): void => box.replaceChildren(line("bad", CHECKED.notChecked(message)));
    const waiting = (): void => box.replaceChildren(line("", spinner(), ARCHIVE_SUMS.calculating));
    if (!this.doc.sourceRangeIntact(slot.data.at, slot.data.bytes)) {
      const flag = line("bad", ARCHIVE_SUMS.outdated);
      if (plan === null) {
        box.replaceChildren(flag);
        return box;
      }
      const recalculate = button(ARCHIVE_SUMS.calculateNow, () => {
        waiting();
        plan.check().then(
          ({ actual }) => {
            const crc = /^0x[0-9a-f]{1,8}$/i.test(actual) ? Number.parseInt(actual, 16) : Number.NaN;
            if (Number.isNaN(crc)) failed(actual);
            else known(crc);
          },
          (cause: unknown) => failed(cause instanceof Error ? cause.message : CHECKED.unknownFailure),
        );
      });
      box.replaceChildren(flag, recalculate);
      return box;
    }
    if (slot.crc !== null) known(slot.crc);
    else if (job.error !== null) failed(job.error.message);
    else if (job.started) waiting();
    else box.replaceChildren(line("", ARCHIVE_SUMS.onSave), button(ARCHIVE_SUMS.calculateNow, () => job.start()));
    return box;
  }

  /**
   * What moment the field at `path` means, if it means one.
   *
   * Asked of the core, which reads the epoch off the template. It used to be
   * eight cases written out here, keyed on the template's name and the field's:
   * `template === "gzip" && name === "mtime"`. That meant the core knew a
   * file's structure and not which of its numbers were times, every new format
   * needed a case added to a panel, and every timestamp in every other format
   * showed as a bare integer. Three hundred and fifty time sites across the
   * templates are declared now, and this asks one question.
   *
   * The stored number is untouched and stays on the value row above. This is an
   * addition to it, never a replacement: a reader who wanted the seconds since
   * the epoch still has them.
   */
  private dateText(path: readonly number[]): { text: string; note: string | null } | null {
    const reply = this.doc.timeOf(path);
    if (reply.status !== "ok" || reply.node === null) return null;
    const time = reply.node;
    if (time.state === "unset") return { text: TIME.unset, note: null };
    if (time.state === "impossible" || time.unix_seconds === null) return { text: TIME.impossible, note: null };
    const leap = time.state === "leap";
    const text = TIME.at(instantDigits(time.unix_seconds, time.nanos ?? 0, time.step_nanos, leap), time.zone);
    return { text, note: timeNoteText(time) };
  }

  /**
   * What the field at `path` checks, if it checks anything.
   *
   * Asked of the core, which reads it off the template. It used to be seven
   * cases written out here, keyed on the template's name and the field's:
   * `template === "png" && name === "crc"`. That meant the core knew a file's
   * structure and not what verified it, every new format needed a case added
   * to a panel, and nothing but this panel could ever say a check had failed.
   * Twenty-one checks across ten formats are declared in the templates now,
   * and this asks one question.
   */
  private integrityPlan(path: readonly number[], n: TemplateNode): IntegrityPlan | null {
    const reply = this.doc.checkOf(path);
    if (reply.status !== "ok" || reply.node === null) return null;
    const check = reply.node;
    const over = check.over ?? check.unpacked_from;
    if (over === null) return null;
    const label = checkLabel(check.algorithm, n.name);
    return {
      label,
      bytes: check.covered_bytes,
      covers:
        check.over === null
          ? overUnpacked(
              check.unpacked_member ? CHECKED.unpackedMember : CHECKED.unpacked(check.unpacked_kind),
              check.place,
              over[0],
              over[1],
              check.covered_exact,
              check.unpacked_kind ?? null,
            )
          : overRun(
              coveredWhat(path, n, check.blanked !== null, check.stored_data),
              check.place,
              over[0],
              over[1],
              check.blanked === null
                ? null
                : { at: check.blanked[0], bytes: check.blanked[1], byte: check.blanked[2] },
            ),
      check: async () => {
        // Loaded here rather than in the core: the core answers "pending"
        // for a run whose bytes have not arrived, and what a reader wants is
        // for them to arrive. A run of the file that fits in the chunk store
        // is loaded in one go first. A longer one is read by the core a
        // window at a time, loading each window's chunks as it asks for them.
        // So is any run on a tab: there `over` counts bytes of the stream,
        // so its length says nothing about how much of the file is under it,
        // and loading it first would read it through the stream before the
        // check reads it again, for chunks the check asks for itself.
        // The same goes for a run in a stream inside the file, where `over[0]`
        // is an address in that stream.
        if (this.doc.isFile && check.place === null && over[1] <= RESIDENT_BYTES) await this.doc.ensureRange(over[0], over[1]);
        const verdict = await this.doc.runCheckLoaded(path);
        if (verdict.status === "error") throw new Error(verdict.message);
        if (verdict.status !== "ok" || verdict.node === null) throw new Error(CHECKED.missingBytes);
        // Taking the sum over one member of an xz stream just opened that
        // stream, and the count this asked for before could not give is
        // sitting in the core's cache now. Ask once more so the row can show
        // it instead of nothing.
        const after = this.doc.checkOf(path);
        const size = after.status === "ok" && after.node !== null && after.node.covered_exact
          ? formatBytes(after.node.covered_bytes)
          : null;
        return { actual: verdict.node.computed, expected: verdict.node.stored, size };
      },
    };
  }


  /** The Integrity section. `instead` is what the result slot says in place of
   *  running the check, for a sum whose field does not hold it yet. */
  private integrityWidget(plan: IntegrityPlan, instead: HTMLElement | null = null): HTMLElement {
    const box = document.createElement("div");
    box.className = "insp-integrity";
    const result = document.createElement("div");
    result.className = "insp-check-result";
    const { element: covered, setSize } = this.coveredRows(plan);
    if (instead !== null) {
      box.append(subhead("Integrity"), covered, instead);
      return box;
    }
    const run = async (): Promise<void> => {
      result.className = "insp-check-result";
      result.textContent = "Checking…";
      try {
        const { actual, expected, size } = await plan.check();
        const ok = actual === expected;
        result.classList.add(ok ? "ok" : "bad");
        result.textContent = ok ? `Valid · ${actual}` : `Mismatch · calculated ${actual}, stored ${expected}`;
        // The stand-in was true only until the sum was taken: taking it just
        // opened the stream this check draws from, and the true count `size`
        // carries is what the Checksum row above should have shown all along.
        setSize(size);
      } catch (cause) {
        result.classList.add("bad");
        // Prefixed, whatever went wrong. What lands here is any thrown
        // message, including a browser's own decompression error, and in the
        // slot under "Integrity" a bare sentence about loading or about a
        // stream reads as a finding about the file rather than as a check that
        // did not happen.
        result.textContent = CHECKED.notChecked(cause instanceof Error ? cause.message : CHECKED.unknownFailure);
      }
    };
    box.append(subhead("Integrity"), covered);
    if (plan.bytes <= AUTO_CHECK_BYTES) {
      box.append(result);
      void run();
    } else {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "insp-check-button";
      button.textContent = CHECKED.run(plan.label);
      button.addEventListener("click", () => void run());
      box.append(button, result);
    }
    return box;
  }

  /**
   * What the check is of, and where those bytes are.
   *
   * The section said a check passed and never said what had passed. Over an
   * archive entry "Valid" could mean the stored bytes, the file they unpack to
   * or the header in front of them, and a reader asking whether their file is
   * intact was being answered about one of the three without being told which.
   *
   * The ranges are buttons: a checksum a reader cannot go and look at is a
   * verdict they have to take on trust, and going there is one press
   * everywhere else in this panel.
   *
   * `setSize` on the return value replaces the Checksum row's own size after
   * the check has run, for the one case where running it learns a count that
   * asking beforehand could not: see [`IntegrityPlan.check`].
   */
  private coveredRows(plan: IntegrityPlan): { element: HTMLElement; setSize: (size: string | null) => void } {
    const rows = document.createElement("dl");
    rows.className = "insp-facts insp-covers";
    const add = (label: string, value: Node | string): void => {
      const dt = document.createElement("dt");
      dt.textContent = label;
      const dd = document.createElement("dd");
      dd.append(value);
      rows.append(dt, dd);
    };
    const sum = document.createElement("dd");
    const setSize = (size: string | null): void => {
      sum.textContent = CHECKED.of(plan.label, plan.covers.what, size);
    };
    setSize(plan.covers.size);
    const sumLabel = document.createElement("dt");
    sumLabel.textContent = CHECKED.sumLabel;
    rows.append(sumLabel, sum);
    const run = plan.covers.at ?? plan.covers.from;
    const place = plan.covers.place;
    // An address in a stream inside this tab has the `+` every such address
    // has. One in the document the tab came out of is an ordinary address.
    const addressOf = (byte: number): string => formatAddress(byte * 8, place === "joined" || place === "unpacked" ? 1 : 0);
    const rowLabel = plan.covers.at === null ? CHECKED.fromLabel(plan.covers.from?.kind) : CHECKED.overLabel;
    if (run !== null && place !== null) {
      // Text and not a button: this tab has no such address to go to.
      const range = CHECKED.range(addressOf(run.at), addressOf(run.at + run.bytes - 1), formatBytes(run.bytes));
      add(rowLabel, place === "outside" ? CHECKED.inDocument(range, this.doc.name) : `${range} ${place === "joined" ? JOINED.inside : DECODED_INSIDE}`);
    } else if (run !== null) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "insp-goto";
      // The last byte's address, not the bit before the end: `formatOffset` of
      // one bit short of the boundary reads `@0x39+7b`, which is a bit position
      // and not an address a reader can go to.
      b.textContent = CHECKED.range(formatOffset(run.at * 8), formatOffset((run.at + run.bytes - 1) * 8), formatBytes(run.bytes));
      b.addEventListener("click", () => this.onGoTo(run.at * 8, [{ startBit: run.at * 8, endBit: (run.at + run.bytes) * 8 }]));
      // The bytes summed, or the bytes those were made from: two different
      // claims, so two different words rather than one row that is sometimes
      // one and sometimes the other.
      add(rowLabel, b);
    }
    // Plain text, not a button like the row above. The bytes it names are the
    // field the cursor is already on, so there is nowhere to go; worse, going
    // there is what the `Covers` button does, and pressing it moves the cursor
    // off this field and takes the whole block away with it.
    const own = plan.covers.own;
    if (own !== null) {
      add(
        CHECKED.ownLabel,
        CHECKED.own(
          addressOf(own.at),
          addressOf(own.at + own.bytes - 1),
          formatBytes(own.bytes),
          own.byte,
        ),
      );
    }
    return { element: rows, setSize };
  }

  /**
   * The shift-and-mask that lifts the value at the cursor out of the bytes it
   * straddles. Shown for a value that does not start and end on a byte
   * boundary, where "the byte at this address" is not the whole answer.
   *
   * `perByte` is for the raw readings, which run for as many bytes as the type
   * takes: one byte is worked, and the rest follow it.
   */
  private showFormula(bitOffset: number, widthBits: number, perByte: boolean, lsbFirst = false): void {
    const unaligned = bitOffset % 8 !== 0;
    const partial = widthBits % 8 !== 0;
    // Wider than a machine word: a term per byte would run off the panel, and
    // the per-byte shift says the same thing in one line.
    const wide = widthBits > 64;
    if (widthBits === 0 || (!unaligned && !partial) || (wide && !unaligned)) {
      this.formula.hidden = true;
      this.formula.replaceChildren();
      return;
    }
    const width = perByte || wide ? 8 : widthBits;
    const parts: Node[] = [subhead("Bit extraction"), extraction(bitOffset, width, undefined, lsbFirst)];
    // Where the reading runs on past one byte, the expression is for the first
    // of them and the rest follow it. Where it is a whole field, its value is
    // already in the editor above and needs no second telling.
    if (perByte || wide) {
      const note = document.createElement("div");
      note.className = "insp-formula-note";
      note.textContent = "The first byte at the cursor. Step both indexes up for each byte after it.";
      parts.push(note);
    }
    this.formula.replaceChildren(...parts);
    this.formula.hidden = false;
  }

  /** What is wrong with this field's value, when something is: the glyph the
   *  other views mark with, and the core's own words, so that the panel and
   *  the row the reader came from say the same thing. The tier decides the
   *  colour and nothing else. */
  private showProblem(n: TemplateNode): void {
    const problem = n.problem;
    this.problemLine.hidden = problem === undefined;
    if (problem === undefined) {
      this.problemLine.replaceChildren();
      return;
    }
    const invalid = problem.tier === "invalid";
    this.problemLine.className = `insp-problem ${invalid ? "is-invalid" : "is-undefined"}`;
    const glyph = problemGlyph(invalid);
    const text = document.createElement("span");
    text.textContent = problem.text;
    this.problemLine.replaceChildren(glyph, text);
  }

  /** Nothing to show about a field: no template, no field, or not read yet. */
  private hideField(): void {
    // The dependency rows go out of sight with the rest, and the pointer cannot
    // leave a row it can no longer see, so anything marked is unmarked here.
    this.markHover(null);
    this.fieldRow.hidden = true;
    this.detail.hidden = true;
    this.shape.hidden = true;
    this.problemLine.hidden = true;
    this.docLine.hidden = true;
    this.kids.hidden = true;
    this.kids.replaceChildren();
    this.formula.hidden = true;
  }

  /**
   * What is true of the field at the cursor, one question to a row.
   *
   * The section used to be arranged the other way about: a heading per *other*
   * field, saying what that field had settled here. That answers a question a
   * reader only has once they know one was asked, and it had nothing at all to
   * say about the fields nobody decided anything about, which is most of a
   * file. What a reader asks first is plainer and is always the same handful of
   * things: where is this, how long is it, why is it this type, what points at
   * it. So each row is one of those questions, the answer is on the row, and
   * the field that settled it is the working behind the answer rather than the
   * heading over it.
   *
   * Every row folds. Its own line carries the fact and one short clause saying
   * how the fact was arrived at, which is what a reader passing through wants;
   * the fields named and the arithmetic over them are one click below. The
   * structures above the field fold away together at the end, because 128 bytes
   * of packed weights are 128 bytes because of a record three levels up, and
   * that record is worth reaching and is still not the field the reader is
   * standing on.
   */
  private fillProperties(path: readonly number[], n: TemplateNode, code: CodeAt | null): void {
    // The rows are about to be thrown away, so whatever the pointer was
    // resting on is no longer there to point at. Say so before it goes.
    this.markHover(null);
    const key = path.join("/");
    // Unfolding is about one field's questions, so it is forgotten as soon as
    // the panel is about another field.
    if (this.openPropsFor !== key) {
      this.openPropsFor = key;
      this.openProps.clear();
    }
    this.storedSeen = false;
    const rows = this.properties(path, n, "", false, code);
    const above = this.aboveBlocks(path);
    const copies = this.copyBlock(path);
    if (rows.length === 0 && above.length === 0 && copies.length === 0) {
      this.origins.hidden = true;
      this.origins.replaceChildren();
      return;
    }
    const all: Node[] = [this.storedSeen ? this.propertiesHead() : subhead(PROPERTIES.title)];
    for (const p of rows) all.push(this.propertyEl(p));
    all.push(...copies);
    if (above.length > 0) {
      const open = this.openProps.has(ABOVE_KEY);
      all.push(this.disclosure(ABOVE_KEY, open, PROPERTIES.enclosing(above.length)));
      if (open) for (const block of above) all.push(...block);
    }
    this.origins.replaceChildren(...all);
    this.origins.hidden = false;
    // The head that was clicked went with the rest of the section. Focus lands
    // on the one that replaced it, so unfolding a row from the keyboard does
    // not put the reader back at the top of the panel.
    if (this.focusProp !== null) {
      this.origins.querySelector<HTMLElement>(`[data-prop="${this.focusProp}"]`)?.focus();
      this.focusProp = null;
    }
  }

  /**
   * The section's heading with the switch for paths as stored at its end,
   * for a panel that names a field the file stores another way.
   *
   * One switch for the whole section, remembered across files, rather than a
   * fold on each row: a reader checking a Thrift reader wants every stored
   * path at once and wants them again on the next field, and a second fold
   * inside a row's working is a fold nobody finds. The switch is not offered
   * where it would change nothing, which is nearly every file.
   */
  private propertiesHead(): HTMLElement {
    const row = document.createElement("div");
    row.className = "insp-subhead-row";
    const b = document.createElement("button");
    b.type = "button";
    b.className = "insp-stored-toggle";
    b.textContent = STORED_PATHS.toggle;
    b.title = STORED_PATHS.title;
    b.setAttribute("aria-pressed", String(this.storedShown));
    b.dataset["prop"] = STORED_TOGGLE_KEY;
    b.addEventListener("click", () => {
      this.storedShown = !this.storedShown;
      writeShown(localStore(), this.storedShown);
      this.focusProp = STORED_TOGGLE_KEY;
      this.render();
    });
    row.append(subhead(PROPERTIES.title), b);
    return row;
  }

  /**
   * The questions worth asking about one field, in the order a reader asks
   * them: where it is, how much of it there is, what it is, and only then what
   * it has to do with other fields.
   *
   * `terse` is for the structures above the field, where a row is worth
   * printing only if another field settled it: that a record's own length is
   * fixed by its type is a fact about the record, and the reader is looking at
   * something inside it.
   *
   * `code` is the step behind the field when the field is one of a compressed
   * block's codes, and only ever for the field at the cursor: the structures
   * above it are the run, the block and the stream, and none of those is a
   * code.
   */
  private properties(path: readonly number[], n: TemplateNode, prefix: string, terse: boolean, code: CodeAt | null): Property[] {
    const from = new Map<OriginRole, Origin[]>();
    const jumps: Origin[] = [];
    // The stream these bytes were unpacked out of, which the core reports as an
    // origin of the field's value. It is not one of the fields a value was
    // worked out from: it is where the bytes came from at all, so it belongs
    // under Position with the rest of the answer to "why is it here". What
    // tells the two apart is that a stream is above the field and a field read
    // by an expression never is.
    const stream: Origin[] = [];
    const reply = this.doc.origins(path);
    // Two accounts of the same window name the same field twice: the length of
    // the sized window around a run of bytes, and the length of the bytes
    // inside it. One fact, so one row. An origin with no field of its own has
    // no identity to compare and is always kept.
    const seen = new Set<string>();
    if (reply.status === "ok") {
      for (const o of reply.node) {
        if (o.role === "points") {
          if (o.target_bits !== null) jumps.push(o);
          continue;
        }
        const at = `${o.role} ${o.path.join("/")}`;
        if (o.path.length > 0) {
          if (seen.has(at)) continue;
          seen.add(at);
        }
        if (o.role === "value" && encloses(o.path, path)) stream.push(o);
        else push(from, o.role, o);
      }
    }
    const how = new Map<OriginRole, Relation[]>();
    const said = this.doc.relations(path);
    if (said.status === "ok") for (const r of said.node) push(how, r.role, r);
    if (anyStored(reply.status === "ok" ? reply.node : [], said.status === "ok" ? said.node : [])) this.storedSeen = true;
    const shape = this.doc.shape(path);
    const said_ = (roles: readonly OriginRole[]): boolean =>
      roles.some((r) => (from.get(r)?.length ?? 0) + (how.get(r)?.length ?? 0) > 0);
    const out: Property[] = [];
    // Where it is, and how long. Both are answered for every field, since both
    // have an answer for every field; the rest of the rows appear only when
    // there is something to put on them.
    if (!terse || said_(["position"])) {
      const value = formatAddress(fieldStart(n.offset_bits, n.lsb_first), n.space);
      const clause = this.placedHow(path, shape, from);
      const detail = this.working(["position"], from, how, value, clause);
      if (!terse) detail.push(...this.insideRows(path, n), ...this.unpackedRows(path, stream), ...this.joinedRows(path, n));
      // A field read somewhere else is in two places: the offset is written
      // here, and the bytes are there. The row above answers where it is
      // written, which is where the cursor is, so the address it does not have
      // room for is the other one.
      const at = n.read_at;
      const also = at === null ? undefined : { text: PROPERTIES.readAt(formatAddress(at, n.space)), at: formatAddress(at, n.space), bit: at };
      // A link to the field's first byte. In a field hundreds of rows long the
      // cursor is usually somewhere in the middle of it, and this is where its
      // start is written. Only for an address of the file: the hex view
      // numbers no other space.
      const start = n.space === 0 ? fieldStart(n.offset_bits, n.lsb_first) : null;
      out.push({
        key: `${prefix}position`,
        label: PROPERTIES.row.position,
        value,
        bit: start,
        how: clause,
        also,
        detail,
        plus: plusTitle(n),
        tip: PROPERTIES.goToStart,
      });
    }
    if (!terse || said_(["length", "width"])) {
      const value = rowSizeText(n);
      const clause = n.unread !== undefined && n.composite ? { text: UNREAD.workedOut(n.unread.state), path: null, stored: null } : this.sizedHow(path, n, shape, from, code);
      out.push({
        key: `${prefix}length`,
        label: PROPERTIES.row.length,
        value,
        bit: null,
        how: clause,
        detail: this.working(["length", "width"], from, how, value, clause),
      });
    }
    // The type, only where the file rather than the template settled it: the
    // line under the value already says what the type is, and a row repeating
    // it to say the template said so is a row that never varies.
    //
    // A guard belongs on this row too. In a panel about one field, "which of
    // these is this" covers both the switch that picked the shape and the flag
    // that said there is a row here at all; the core keeps them apart because
    // the diagram draws them as different arrows. See `Role::Condition`.
    if (said_(["type", "condition"])) {
      const decided = [...(from.get("type") ?? []), ...(from.get("condition") ?? [])];
      const one = only(decided);
      // The value beside the field is the half a reader checks: `from
      // compression` alone sends them to the field to find out which case this
      // was. Two fields and there is no value to show, only a count.
      const clause = one === null ? this.fromHow(decided) : { text: PROPERTIES.typeFrom(one.label, one.value), path: one.path, stored: one.stored };
      // A structure the template wrote to hold one value in several fields has
      // no name to put here: `Elsewhere` is the template's bookkeeping and not
      // a word the format uses. The clause under the row still says which
      // field settled the shape, which is what the row is for.
      const named = typeText(n);
      out.push({
        key: `${prefix}type`,
        label: PROPERTIES.row.type,
        value: named,
        bit: null,
        how: clause,
        detail: this.working(["type", "condition"], from, how, named, clause),
      });
    }
    if (said_(["count"])) {
      const value = countText(n.child_count, childWord(n));
      const clause = this.fromHow(from.get("count"));
      out.push({
        key: `${prefix}count`,
        label: PROPERTIES.row.count,
        value,
        bit: null,
        how: clause,
        detail: this.working(["count"], from, how, value, clause),
      });
    }
    // A field of no bytes whose value other fields come to. The editor above
    // shows what it says; the fact here is the expression it was worked out
    // by, which needs no clause under it: it names its own fields.
    if (said_(["value"])) {
      const one = only(from.get("value"));
      const sum = only(how.get("value"));
      const value = sum !== null ? sum.written : one === null ? "" : one.label;
      out.push({
        key: `${prefix}computed`,
        label: PROPERTIES.row.formula,
        value,
        bit: null,
        how: null,
        detail: this.working(["value"], from, how, value, null),
      });
    }
    // Where the name on the row came from, when the file rather than the
    // template spells it.
    if (said_(["name"])) {
      const one = only(from.get("name"));
      const value = one === null ? "" : one.value;
      const clause = this.fromHow(from.get("name"));
      out.push({
        key: `${prefix}name`,
        label: PROPERTIES.row.name,
        value,
        bit: null,
        how: clause,
        detail: this.working(["name"], from, how, value, clause),
      });
    }
    if (terse) return out;
    // Where this field's own value points, when it holds an offset. One row
    // each: a field that is two pointers is rare, and folding them together
    // would need a heading saying which is which.
    for (const [i, o] of jumps.entries()) {
      out.push({
        key: `${prefix}points:${i}`,
        label: PROPERTIES.row.pointsTo,
        value: formatOffset(o.target_bits ?? 0),
        bit: o.target_bits,
        // Which field is read there, and what it says. An address alone is
        // somewhere to go; the reader who wanted to know what is there had to
        // go there to find out.
        how: { text: PROPERTIES.pointsTo.target(o.label, o.value), path: null, stored: null },
        detail: [],
      });
    }
    const read = this.readByRow(path, prefix);
    if (read !== null) out.push(read);
    return out;
  }

  /** The clause shared by every row a single field settles: which field, or
   *  how many when it took more than one. */
  private fromHow(named: readonly Origin[] | undefined): How | null {
    const one = only(named);
    if (one !== null) return { text: PROPERTIES.sized.expression({ field: one.label }), path: one.path, stored: one.stored };
    const count = named?.length ?? 0;
    return count > 1 ? { text: PROPERTIES.sized.expression({ fields: count }), path: null, stored: null } : null;
  }

  /**
   * The working behind one property: the fields it names, and the arithmetic
   * done over them.
   *
   * The fields and the sentence they appear in belong together. The rows name
   * which fields settled this much of the field's shape; the expression under
   * them says what was done with those fields, so the number can be checked
   * rather than taken. A role heading appears only where one property covers
   * two of them, which is Length over a run of packed numbers: how long the run
   * is and how wide one value in it is are different questions with the same
   * unit.
   */
  private working(
    roles: readonly OriginRole[],
    from: Map<OriginRole, Origin[]>,
    how: Map<OriginRole, Relation[]>,
    value: string,
    clause: How | null,
  ): Node[] {
    const filled = roles.filter((r) => (from.get(r)?.length ?? 0) + (how.get(r)?.length ?? 0) > 0);
    // Nothing behind a row that would only say the row again. One field, no
    // arithmetic, the clause already naming it and already showing what it
    // holds: the triangle would promise something and deliver the line above
    // it. The clause leads to the field itself, so nothing is lost with it.
    const one = filled.length === 1 ? only(from.get(filled[0] as OriginRole)) : null;
    if (
      one !== null &&
      (how.get(filled[0] as OriginRole)?.length ?? 0) === 0 &&
      clause !== null &&
      clause.path !== null &&
      clause.path.join("/") === one.path.join("/") &&
      (one.value === "" || value === one.value || value.startsWith(`${one.value} `) || clause.text.endsWith(`= ${one.value}`))
    ) {
      return [];
    }
    const out: Node[] = [];
    for (const role of filled) {
      if (filled.length > 1) out.push(roleHead(ROLE_GROUP[role] ?? role));
      for (const o of from.get(role) ?? []) out.push(originRow(o, this.storedShown));
      for (const r of how.get(role) ?? []) out.push(relationRow(r, this.storedShown));
    }
    return out;
  }

  /**
   * How the field's start was settled, in one clause.
   *
   * Read off the core's word for it rather than worked out here: the panel has
   * no way of telling a field that follows the one before it from one an
   * address put in the same place, and a clause guessed in this position would
   * read exactly like a fact the file gave. Where the core says it does not
   * know, this says nothing.
   */
  private placedHow(path: readonly number[], shape: TemplateReply<Shape>, from: Map<OriginRole, Origin[]>): How | null {
    if (shape.status !== "ok") return null;
    const placed = shape.node.placed;
    const named = from.get("position") ?? [];
    // A gathered element's first position is the descriptor that placed it,
    // and the fields after it are what the offset was read from. The clause
    // names the descriptor, so it takes the first rather than asking for one.
    const one = placed === "gathered" ? (named[0] ?? null) : only(named);
    const up = path.slice(0, -1);
    const upNode = this.doc.templateNode(up);
    const upInfo = upNode.status === "ok" ? upNode.node : null;
    // What the thing above calls the things in it, which is the word the
    // reader uses for this field: `field` in a header, `code` in a run of
    // them. The same word the Length row's `total length of its fields` and
    // the heading over the children are built from.
    const child = upInfo === null ? null : childWord(upInfo);
    // A run named for what it holds says nothing the child word has not
    // already said: a block's codes sit in `codes`, and `first code of codes`
    // is the same word twice. What a first code is first of is the block
    // round that run, so the clause names the thing above it instead. The test
    // is whether the run's name is what a heading over its children would say.
    const holder =
      placed === "first" && upInfo !== null && up.length > 0 && childrenHead(upInfo).toLowerCase() === upInfo.name.toLowerCase()
        ? up.slice(0, -1)
        : up;
    const parent = this.nameOf(holder);
    const idx = path[path.length - 1] ?? 0;
    // The field before it, by name: "after the previous field" is a fact the
    // reader can already see in the listing, and the name is what lets them
    // go to it.
    const prev = placed === "follows" && idx > 0 ? [...up, idx - 1] : null;
    const before = prev === null ? null : this.nameOf(prev);
    const field = placed === "follows" ? before : one === null ? null : one.label;
    const text = PROPERTIES.placed[placed]({
      ...(field !== null ? { field } : named.length > 1 ? { fields: named.length } : {}),
      ...(parent !== null ? { parent } : {}),
      ...(child !== null ? { child } : {}),
      ...(placed === "element" ? { index: idx } : {}),
    });
    if (text === "") return null;
    // Where the clause leads: the field it names, or the structure it is a
    // part of when it names one of those instead.
    const to =
      placed === "follows"
        ? (before === null ? null : prev)
        : placed === "first" || placed === "element" || placed === "stream"
          ? (parent === null ? null : holder)
          : (one?.path ?? null);
    return { text, path: to, stored: one !== null && field === one.label ? one.stored : null };
  }

  /**
   * How the field's length was settled, in one clause. Read off the core's
   * word for it, for the reason `placedHow` is.
   *
   * Two of those words need what the step behind a code says, and neither can
   * be answered from the shape alone. `table` names the row of this block's
   * own table that gave the code its width, which is a fact about one symbol
   * and is only known once the step has been taken apart. `encoded` is the
   * word a match shares with a varint, and a match is the one field where that
   * clause cannot be used: see `PROPERTIES.sizedMatch`.
   */
  private sizedHow(
    path: readonly number[],
    n: TemplateNode,
    shape: TemplateReply<Shape>,
    from: Map<OriginRole, Origin[]>,
    code: CodeAt | null,
  ): How | null {
    if (shape.status !== "ok") return null;
    const sized = shape.node.sized;
    if (code !== null && code.step.kind === "match") return { text: PROPERTIES.sizedMatch(), path: null, stored: null };
    // A literal or an end mark in a fixed block, where `fixed by the format`
    // is true and is as far as it goes. The block has no code-length table to
    // send the reader to, so this row says which run of RFC 1951's fixed code
    // the symbol falls in, in the same words the Decoded section uses under
    // the same fact for a match. `sized.fixed` stays for every other field
    // that is a fixed width because of what it is.
    if (code !== null && sized === "fixed" && code.step.block_kind === "fixed") {
      return { text: DECODED.rfcFixed(DECODED.fixedRange(code.step.symbol.symbol, false)), path: null, stored: null };
    }
    if (sized === "table" && code !== null) {
      // The row's own name, as the listing writes it: `code length for symbol
      // 77`. Read off the row rather than spelled out here, so the clause and
      // the row it leads to cannot come to say different things about the same
      // table entry.
      const at = this.entryPath(code, code.step.symbol);
      const field = at === null ? null : this.nameOf(at);
      if (field !== null && at !== null) return { text: PROPERTIES.sized.table({ field }), path: at, stored: null };
    }
    // A count is settled by the counting field; every other length by the
    // fields the size expression reads. Named only where there is one of
    // them: two fields and an expression over them is a formula, and half a
    // formula on the row would read as the whole of it.
    const named = sized === "count" ? (from.get("count") ?? []) : [...(from.get("length") ?? []), ...(from.get("width") ?? [])];
    const one = only(named);
    const up = path.slice(0, -1);
    const parent = this.nameOf(up);
    const text = PROPERTIES.sized[sized]({
      ...(one !== null ? { field: one.label } : named.length > 1 ? { fields: named.length } : {}),
      ...(parent !== null ? { parent } : {}),
      child: childWord(n),
    });
    if (text === "") return null;
    const to = one?.path ?? (sized === "remaining" && parent !== null ? up : null);
    return { text, path: to, stored: one !== null && text.includes(one.label) ? one.stored : null };
  }

  /** Where the field sits inside the structures around it. See `withinGroup`. */
  private insideRows(path: readonly number[], n: TemplateNode): Node[] {
    const group = withinGroup(path, n, (at) => {
      const a = this.doc.templateNode(at);
      return a.status === "ok" ? a.node : null;
    });
    return group === null ? [] : groupRows(group, this.storedShown);
  }

  /**
   * Where the bytes came from, for a field that was read out of a compressed
   * run rather than out of the file.
   *
   * Two halves of one answer: which run it was unpacked from, which is a field
   * of this document with a place to go and look at, and, for a stream opened
   * as a document of its own, which step of the decoder produced the byte under
   * the cursor and which bits of the compressed run that step read. The second
   * is the same sentence as the status bar, deliberately: it is the same fact,
   * and a reader who has seen it below should recognise it here.
   */
  private unpackedRows(path: readonly number[], stream: readonly Origin[]): Node[] {
    const n = this.doc.templateNode(path);
    // A tab of a stream joined from several runs was not unpacked from one,
    // and some of its runs were never packed at all. What it has instead is
    // the run the byte is kept in. A field of a stream packed inside the tab
    // is not one of the tab's own bytes, and keeps the heading below.
    if (this.doc.joined && n.status === "ok" && n.node.space === 0) return this.joinedTabRows(n.node);
    const rows: Node[] = stream.map((o) => originRow(o, this.storedShown));
    if (!this.doc.isFile && n.status === "ok") {
      const step = this.stepLine(Math.floor(n.node.offset_bits / 8));
      if (step !== null) {
        const row = document.createElement("div");
        row.className = "insp-origin";
        const what = document.createElement("span");
        what.textContent = step;
        row.append(what);
        rows.push(row);
      }
    }
    return rows.length === 0 ? [] : [roleHead(UNPACKED.originHead), ...rows];
  }

  /** The decoder's line for byte `byte` of this tab, as the status bar says it
   *  without its `from`. */
  private stepLine(byte: number): string | null {
    const step = this.doc.mapOut(byte);
    if (step === null) return null;
    const { start, end } = stepBits(step);
    return unpackedOriginRow(this.doc.name, start, end, step.kind, step.len, step.dist, step.field);
  }

  /**
   * Where a byte of a joined stream opened as a tab is kept: the byte under
   * the cursor, or the field's first byte when the panel is pinned to a field
   * the cursor is not in. See `tabGroups`.
   *
   * The byte and not the field, unlike `joinedRows`: a tab over a stream of
   * plain bytes is one field, and that field starts in the first run wherever
   * the cursor is. The decoder's line is for the same byte, so it is the line
   * the status bar shows beside it.
   */
  private joinedTabRows(n: TemplateNode): Node[] {
    const inside = this.offset >= n.offset_bits && this.offset < n.offset_bits + n.size_bits;
    const byte = Math.floor((inside ? this.offset : n.offset_bits) / 8);
    const part = this.doc.partAt(byte);
    if (part === null) return [];
    if (part.stored !== null) this.storedSeen = true;
    return tabGroups(part, this.doc.name, inside, part.packed ? this.stepLine(byte) : null).flatMap((g) => groupRows(g, this.storedShown));
  }

  /**
   * Where the bytes are kept, for a field read inside a stream joined from
   * several runs: the run its first byte is in, as an offset inside what that
   * run gives, which is a field of this document with a place to go and look
   * at.
   *
   * Two more rows where they have an answer. A run stored as it sits in the
   * file says where the byte is in the file, which for a PDB page is the first
   * thing a reader wants. A BGZF block gives the virtual offset a BAI or a CSI
   * would name the byte by, in the halves the index's own rows are called.
   */
  private joinedRows(path: readonly number[], n: TemplateNode): Node[] {
    if (!n.joined) return [];
    const part = this.doc.partOf(path);
    if (part === null) return [];
    if (part.stored !== null) this.storedSeen = true;
    return groupRows(startsInGroup(part), this.storedShown);
  }

  /**
   * What the structures above the field settled about it, nearest first, each
   * headed by the field it is about.
   *
   * A reader who did not ask about that field has to be told whose length this
   * is, so the heading is the field's name and leads to it.
   */
  private aboveBlocks(path: readonly number[]): Node[][] {
    const out: Node[][] = [];
    for (let i = path.length - 1; i >= 0; i--) {
      const at = path.slice(0, i);
      const node = this.doc.templateNode(at);
      if (node.status !== "ok") continue;
      const rows = this.properties(at, node.node, `${at.join("/")}:`, true, null);
      if (rows.length === 0) continue;
      out.push([this.stepHead(at), ...rows.map((p) => this.propertyEl(p))]);
    }
    return out;
  }

  /**
   * One property as it is drawn: the label and the answer on one line, the
   * clause saying how it was settled under it, and the working folded away
   * below that.
   *
   * The head is a button only where there is something behind it, so a row that
   * folds and a row that does not are told apart before the triangle is read.
   * The clause is outside the head rather than in it, because it leads to the
   * field it names and a link inside a button is neither valid nor operable.
   */
  private propertyEl(p: Property): HTMLElement {
    const box = document.createElement("div");
    box.className = "insp-prop";
    const open = this.openProps.has(p.key);
    const foldable = p.detail.length > 0;
    const head = document.createElement(foldable ? "button" : "div");
    head.className = "insp-prop-head";
    const mark = document.createElement("span");
    mark.className = "insp-prop-mark";
    mark.setAttribute("aria-hidden", "true");
    mark.textContent = foldable ? (open ? "▾" : "▸") : "";
    const label = document.createElement("span");
    label.className = "insp-prop-name";
    label.textContent = p.label;
    head.append(mark, label, this.propertyValue(p));
    if (head instanceof HTMLButtonElement) {
      head.type = "button";
      head.setAttribute("aria-expanded", String(open));
      head.dataset["prop"] = p.key;
      head.addEventListener("click", () => {
        if (open) this.openProps.delete(p.key);
        else this.openProps.add(p.key);
        this.focusProp = p.key;
        this.render();
      });
    }
    box.append(head);
    if (p.how !== null) {
      // The clause names a field the reader can go to and light up, so the
      // whole line carries the path the way an origin row does, and is a
      // button where it names one: with the working folded away, and folded
      // away for good where it would only repeat the row, this line is the
      // only way to that field, and a line only a mouse can reach is no way
      // at all.
      const named = p.how.path !== null;
      const how = document.createElement(named ? "button" : "div");
      how.className = "insp-prop-how";
      if (how instanceof HTMLButtonElement) how.type = "button";
      if (p.how.path !== null) how.dataset["path"] = p.how.path.join("/");
      how.textContent = p.how.text;
      // Inside the clause, so it points and goes where the clause does.
      const stored = storedLine(clauseStored(p.how, foldable), this.storedShown);
      if (stored !== null) how.append(storedEl(stored));
      box.append(how);
    }
    if (p.also !== undefined) box.append(alsoEl(p.also));
    if (foldable && open) {
      const detail = document.createElement("div");
      detail.className = "insp-prop-detail";
      detail.append(...p.detail);
      box.append(detail);
    }
    return box;
  }

  /**
   * The rows of `copyRows` for this field, or for the nearest structure around
   * it that the file has twice, under that structure's name: the cursor lands
   * on one bit field of a trailer's access bits, and the JSON has all three
   * bytes. Not folded away with the other facts about the structures above,
   * since the mark in the hex view is on a field inside one.
   */
  private copyBlock(path: readonly number[]): Node[] {
    for (let k = path.length; k > 0; k--) {
      const at = path.slice(0, k);
      const rows = this.copyRows(at);
      if (rows.length > 0) return k === path.length ? rows : [this.stepHead(at), ...rows];
    }
    return [];
  }

  /**
   * A row for each other place the file has this field's bytes: what is there,
   * whether it is the same, and the field's name, which leads to it. See
   * `copyRow`.
   *
   * The value is shown when the two are the same as well. A reader on a UID
   * wants to know it is the one the JSON has, and the digits are the answer.
   */
  private copyRows(path: readonly number[]): Node[] {
    const reply = this.doc.copies(path);
    if (reply.status !== "ok") return [];
    return reply.node.map((c) => {
      const node = (at: readonly number[]): TemplateNode | null => {
        const n = this.doc.templateNode(at);
        return n.status === "ok" ? n.node : null;
      };
      const stream = c.in_json ? null : streamOf(c.path, (at) => node(at)?.space ?? null);
      const elsewhere = c.in_file !== undefined ? this.doc.name : stream === null ? null : (node(stream)?.name ?? null);
      const r = copyRow(c, elsewhere);
      const value = el("span", "insp-prop-value", r.value);
      const result = el("span", "insp-copy-result", r.value === "" ? r.result : ` · ${r.result}`);
      if (r.differs) value.prepend(problemGlyph(false));
      value.append(result);
      const head = el("div", "insp-prop-head");
      head.append(el("span", "insp-prop-mark"), el("span", "insp-prop-name", r.label), value);
      const link = document.createElement("button");
      link.type = "button";
      link.className = "insp-link";
      link.textContent = r.link;
      link.title = r.tip;
      // A field of this tab is marked while the pointer is on its name and gone
      // to by a click, as every other line here that names one.
      if (elsewhere === null && c.path.length > 0) link.dataset["path"] = c.path.join("/");
      else link.addEventListener("click", () => this.onFollowCopy(c));
      const box = el("div", "insp-prop insp-copy");
      const under = el("div", "insp-prop-how");
      under.append(link, r.after);
      box.append(head, under);
      if (r.why !== null) box.append(el("div", "insp-prop-how", r.why));
      return box;
    });
  }

  /** The answer itself. An answer that is a place in the file is a link to
   *  that place; every other answer is a word. */
  private propertyValue(p: Property): HTMLElement {
    const value = document.createElement(p.bit === null ? "span" : "button");
    value.className = p.bit === null ? "insp-prop-value" : "insp-prop-value insp-link addr";
    if (value instanceof HTMLButtonElement) {
      value.type = "button";
      value.dataset["bit"] = String(p.bit);
      if (p.tip !== undefined) value.title = p.tip;
    }
    // The `+` on a stream address carries what it counts from, the same as the
    // address line at the top of the panel. Read off the text rather than
    // passed down: a Property is a label and a fact, and the one fact that has
    // a mark on it is the one that starts with the mark.
    value.append(...address(p.value, p.plus ?? DECODED_PLUS_TITLE));
    return value;
  }

  /**
   * A control that folds a block away, and the count of what is behind it.
   *
   * The same words open or shut. A disclosure whose label changes asks the
   * reader to read it twice to find out which way it is; the triangle beside it
   * already says that.
   */
  private disclosure(key: string, open: boolean, text: string): HTMLElement {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "insp-link insp-origin-more";
    b.setAttribute("aria-expanded", String(open));
    b.dataset["prop"] = key;
    const mark = document.createElement("span");
    mark.className = "insp-origin-mark";
    mark.textContent = open ? "▾" : "▸";
    mark.setAttribute("aria-hidden", "true");
    b.append(mark, text);
    b.addEventListener("click", () => {
      if (open) this.openProps.delete(key);
      else this.openProps.add(key);
      this.focusProp = key;
      this.render();
    });
    return b;
  }

  /**
   * What a field is called, for a clause that names it. Null when it cannot be
   * read, which is when the clause has to be worded without it.
   *
   * An element of a run is called `[3]`, which names nothing on its own. The
   * run it belongs to is what a reader knows it by, and is what the breadcrumb
   * and every origin label already call it, so the name is built back up to
   * `tensors[3]` the same way.
   */
  private nameOf(path: readonly number[]): string | null {
    const node = this.doc.templateNode(path);
    if (node.status !== "ok") return null;
    let name = node.node.name;
    for (let i = path.length - 1; i >= 1 && name.startsWith("["); i--) {
      const up = this.doc.templateNode(path.slice(0, i));
      if (up.status !== "ok") break;
      name = up.node.name + name;
    }
    return name;
  }

  /**
   * The other direction: which fields read this one.
   *
   * The core answers "what decided this field" one field at a time and has no
   * call for the reverse, so the reverse is read off the graph of a subtree
   * holding this field and turned round.
   *
   * Which subtree is the whole question. Only the file gives a complete
   * answer: an expression can reach a field by a path from anywhere
   * (`header.record[2].format`), so a field inside one structure can be read
   * by a field in another. The file is tried first for that reason, with the
   * enclosing structure as the fallback where the file is too big to walk. In
   * the fallback the list is what that structure knows, which is most of the
   * answer and not all of it.
   *
   * Rows stay flat, with the role word on each. Grouped under a heading the
   * word would flip its referent: `Length` above means what decided this
   * field's length, and here it would mean the other field's.
   */
  private readByRow(path: readonly number[], prefix: string): Property | null {
    // Nothing reads the whole file, and the row would be a heading over an
    // answer that cannot be anything else.
    if (path.length === 0) return null;
    const found = this.reverseGraph(path);
    // The file did not come back whole, so there is no answer to give and the
    // row is left off. Nothing here says the search was declined, and nothing
    // offers what one enclosing structure knew instead: a list of dependents
    // that is some of them costs the same walk to read and cannot be told
    // apart from all of them once it is on screen, so it is worth less than
    // no row.
    if (found === null) return null;
    const { graph, self } = found;
    const rows: Node[] = [];
    const named: { readonly name: string; readonly role: string }[] = [];
    const seen = new Set<string>();
    for (const e of graph.edges) {
      // A `points` edge is the pointer this field holds, and the Points to row
      // has already shown where it goes. Here the same fact would read the
      // other way round, as the far end reading this field.
      if (e.from !== self || e.to === self || e.role === "points") continue;
      const to = graph.nodes[e.to];
      if (to === undefined) continue;
      const at = `${e.role} ${to.path.join("/")}`;
      if (seen.has(at)) continue;
      seen.add(at);
      named.push({ name: to.name, role: e.role });
      rows.push(usedRow(e.role, to.name, to.path));
    }
    // Most fields are read by nothing, so the row was on nearly every field
    // saying so, and a row that is almost always the same answer is a row a
    // reader stops seeing. It is left off once the search has finished and
    // found none.
    //
    // Machinery is the one field it stays on. The template marks a field as
    // machinery when it is there to describe other fields, and machinery
    // nothing reads is worth knowing about: a length that settles no length
    // is either something this reader has not found yet or something the
    // template has wrong. That is the one place where "none" is a finding
    // rather than the norm.
    if (rows.length === 0 && !this.isMachinery(path)) return null;
    // One reader fits on the row, so it goes there rather than behind the
    // triangle: `1 field` is a row that exists to make the reader open it.
    const one = named.length === 1 ? (named[0] as { name: string; role: string }) : null;
    return {
      key: `${prefix}readby`,
      label: PROPERTIES.row.readBy,
      value: one === null ? PROPERTIES.readBy.found(rows.length) : PROPERTIES.readBy.one(one.name, one.role),
      bit: null,
      how: null,
      detail: rows,
    };
  }

  /** Whether the template calls this field machinery: a field that is there to
   *  describe other fields rather than to hold any of the file's content. */
  private isMachinery(path: readonly number[]): boolean {
    const n = this.doc.templateNode(path);
    return n.status === "ok" && n.node.machinery === true;
  }

  /**
   * A graph of the whole file that was walked to the end, and where the field
   * is in it. Null when the file could not be walked whole.
   *
   * Only the file gives a complete answer: an expression can reach a field by
   * a path from anywhere (`header.record[2].format`), so a field inside one
   * structure can be read by a field in another. Walking the enclosing
   * structure instead was tried and dropped. It costs the same walk, and what
   * comes back is most of the answer with no way to tell it from all of it
   * once it is a list of names on screen. A reader about to edit a length
   * field is worse off believing a short list than seeing no list.
   *
   * A walk that hit the cap is thrown away for the same reason: what it holds
   * is whichever fields it reached first, and a sample nothing on screen
   * labels as a sample reads as the answer.
   */
  private reverseGraph(path: readonly number[]): { graph: FieldGraph; self: number } | null {
    const key = path.join("/");
    // A file of more fields than the cap cannot come back whole, so it is not
    // asked at all: the walk would be paid for and thrown away, on every move
    // of the cursor.
    const node = this.doc.templateNode([]);
    if (node.status === "ok" && node.node.child_count > USED_BY_LIMIT) return null;
    const reply = this.doc.graph([], USED_BY_LIMIT);
    if (reply.status !== "ok" || reply.node.omitted > 0) return null;
    const self = reply.node.nodes.findIndex((n) => n.path.join("/") === key);
    return self >= 0 ? { graph: reply.node, self } : null;
  }

  /** The field a block of properties is about, when it is not the field at the
   *  cursor, as a link to it. */
  private stepHead(at: readonly number[]): HTMLElement {
    const node = this.doc.templateNode(at);
    const b = document.createElement("button");
    b.type = "button";
    b.className = "insp-link insp-origin-group";
    b.dataset["path"] = at.join("/");
    b.textContent = node.status === "ok" ? node.node.name : "…";
    return b;
  }

  /**
   * Mark the row the pointer is resting on, and say which field it names so the
   * views can mark that field too. Only a row that names a field can be marked:
   * null unmarks whatever was marked and says nothing is being pointed at.
   */
  private markHover(row: HTMLElement | null): void {
    const on = row !== null && (this.origins.contains(row) || this.kids.contains(row) || this.decoded.contains(row)) ? row : null;
    if (on === this.hoverRow) return;
    this.hoverRow?.classList.remove("is-hover");
    this.hoverRow = on;
    if (on === null) {
      this.onHoverField(null);
      return;
    }
    on.classList.add("is-hover");
    const p = on.dataset["path"];
    this.onHoverField(p === undefined ? null : pathOf(p));
  }

  /** The section below the editor. See `insp-type`. */
  private fillTypes(path: readonly number[], n: TemplateNode): void {
    const reply = this.doc.typeInfo(path, this.offset);
    // An enum's list is its editor, drawn under the value by `fillValue`.
    if (reply.status !== "ok" || reply.node.kind === "plain" || reply.node.kind === "enum") {
      this.types.hidden = true;
      this.types.replaceChildren();
      return;
    }
    this.types.replaceChildren(
      typePanel(
        reply.node,
        path,
        n,
        (p, text) => this.applyValue(p, text),
        (bit, ranges) => this.onGoTo(bit, ranges),
        () => this.render(),
      ),
    );
    this.types.hidden = false;
  }

  /** Write a value chosen from the type section rather than typed. True when
   *  it was written. */
  private applyValue(path: readonly number[], text: string): boolean {
    const r = this.doc.writeNode(path, text);
    if (r.status === "error") this.status.textContent = r.message;
    else this.status.textContent = "";
    return r.status === "ok";
  }

  /**
   * What goes in the box, and what goes under it.
   *
   * A structure has no value of its own, so the box used to say how many
   * children it had. For the two shapes that are one value written as several
   * fields, a length beside its string and a short row of numbers, the box
   * shows that value instead, read-only: what it is showing belongs to a child
   * with an editor of its own, which is a row in the list underneath.
   */
  private fillValue(path: readonly number[], n: TemplateNode, isCode: boolean, code: CodeAt | null): void {
    const key = path.join("/");
    if (key !== this.childCapFor) {
      this.childCapFor = key;
      this.childCap = CHILD_PAGE;
    }
    // All of them when the rest would be a button over a row or three.
    const want = shownBeforeFold(n.child_count, this.childCap);
    const reply = n.composite && want > 0 ? this.doc.templateChildren(path, 0, want) : null;
    // Fields after one whose length or type is in bytes that cannot be read have no
    // rows, and the ones before it do.
    const cut = reply?.status === "error" && reply.ready !== undefined ? { why: reply.message, state: reply.state ?? "packed" } : null;
    const kids = reply?.status === "ok" ? reply.node : reply?.status === "error" ? (reply.ready ?? null) : null;
    const inside = kids === null ? null : insideValue(n, kids);
    const shown = inside?.kind === "payload" ? inside.node : n;
    // A code reads as a string and is not one: its value is the noughts and
    // ones the decoder read, worked out from the bits rather than decoded out
    // of them as text, and the wide box asks the core for text the field does
    // not have. It is a dozen characters at most in any case, so it goes in
    // the line the node's own value already fills.
    const lost = !n.composite && n.value === "" && n.unread !== undefined;
    const long = !lost && !shown.composite && (shown.kind === "bytes" || shown.kind === "str") && !isCode;
    // Three ways to show a value and one of them at a time: the wrapped box
    // for a long one, the drawn bit string for a code, and the input for
    // everything else. A code leaves the input because the string has a
    // structure an input cannot draw, and it can afford to: editing a code is
    // refused, so the input was never going to take typing for one.
    // An enum is picked from the values its format defines rather than typed:
    // the value as its name and number, and the list under it.
    const enumInfo = !long && !isCode && !n.composite && n.kind === "enum" ? this.enumInfo(path) : null;
    this.area.hidden = !long;
    this.bits.hidden = !isCode;
    this.field.hidden = long || isCode || enumInfo !== null;
    if (enumInfo !== null) {
      this.enumEd.show(enumInfo, path, n.editable);
      // The note under the box belongs to the box's own editors.
      this.note.textContent = "";
      this.note.hidden = true;
      this.colourBlock.hidden = true;
    } else this.enumEd.hide();
    if (long) this.fillArea(shown, n, inside);
    else if (isCode) this.fillBits(n, code);
    else if (enumInfo === null) this.fillField(n, inside);
    this.fillKids(n, kids, reply?.status === "pending" || reply?.status === "working", cut);
  }

  /** What the type section knows about an enum field: every value it defines
   *  and the one in the file. Null for anything else, or while it is loading. */
  private enumInfo(path: readonly number[]): EnumInfo | null {
    const reply = this.doc.typeInfo(path, this.offset);
    return reply.status === "ok" && reply.node.kind === "enum" ? reply.node : null;
  }

  /** A structure's children, listed. Each row leads to the child, which is
   *  where it can be read whole and edited. */
  private fillKids(n: TemplateNode, kids: readonly TemplateNode[] | null, waiting: boolean, cut: Unplaced | null): void {
    if (!n.composite || n.child_count === 0) {
      this.kids.hidden = true;
      this.kids.replaceChildren();
      return;
    }
    // Children that would not read are not an empty list; the error is on the
    // status line, and a heading over nothing would say the structure is empty.
    if (kids === null && !waiting) {
      this.kids.hidden = true;
      this.kids.replaceChildren();
      return;
    }
    const noun = childWord(n);
    const parts: Node[] = [subhead(childrenHead(n))];
    if (kids === null) {
      const row = el("div", "insp-kid insp-kid-waiting");
      row.append(el("span", "insp-kid-value", REPORT.paneWaiting));
      parts.push(row);
    } else {
      for (const kid of kids) parts.push(kidRow(kid, this.kidValue(kid)));
      const rest = n.child_count - kids.length;
      if (cut !== null) {
        const row = el("div", "insp-kid insp-kid-waiting");
        row.append(el("span", "insp-kid-value", UNREAD.layout(cut.state)));
        row.title = cut.why;
        parts.push(row);
      } else if (rest > 0) parts.push(moreButton(rest, noun));
    }
    this.kids.replaceChildren(...parts);
    this.kids.hidden = false;
  }

  /**
   * What a child's row says it holds. A structure of its own holds a count,
   * except where that structure is one value written as several fields, which
   * is the same question the box above asks and the same answer: the row for a
   * tensor's `name` says the name, not that a name is two fields.
   *
   * Only a short structure is looked into. A row that stood for a page of a
   * database would send the reader's twelve rows after twelve pages.
   */
  private kidValue(kid: TemplateNode): { readonly text: string; readonly count: boolean } {
    if (!kid.composite) return kid.value === "" && kid.unread !== undefined ? { text: unreadText(kid) ?? "", count: true } : { text: kid.value, count: false };
    if (kid.child_count > 0 && kid.child_count <= PREVIEW_ITEMS) {
      const reply = this.doc.templateChildren(kid.path, 0, kid.child_count);
      const inside = reply.status === "ok" ? insideValue(kid, reply.node) : null;
      if (inside?.kind === "row") return { text: inside.text, count: false };
      if (inside?.kind === "payload") return { text: inside.node.value, count: false };
    }
    // What the annotation column would say over these bytes, which is a
    // reading and not a count: `2 fields` is what the panel says when it has
    // nothing better, and a structure of an offset and the value it places
    // has something better. The count comes back for a structure with no
    // reading, and for one whose reading is too long to sit in the column.
    const line = kid.line ?? "";
    if (line !== "" && line.length <= LINE_CHARS) return { text: line, count: false };
    return { text: countText(kid.child_count, childWord(kid)), count: true };
  }

  /**
   * A code's bits, drawn rather than typed into a box.
   *
   * Two boundaries run through the same string and they are told apart by
   * being drawn in two different ways. Which stored byte a bit came out of is
   * a change of fill, alternating on the byte's own address so that one byte
   * keeps one tint in every code that touches it. Where a match's length code
   * gives way to its distance code is a gap with a label over it, because that
   * is the boundary the reader is being told about and because whitespace
   * already means "byte boundary" everywhere else in this app: a gap between
   * bytes here would read backwards.
   *
   * The gap is padding on the cell after it and not a space in the string, so
   * that a drag across the digits copies the digits. It is padding on the cell
   * rather than a margin between two groups for a second reason: a cell's fill
   * runs under its own padding, so where the two codes meet inside one byte,
   * which they do constantly, that byte reads as one band with a gap in it
   * instead of as two bands.
   *
   * There is no third boundary between a code and its extra bits. Deflate
   * packs a Huffman code most significant bit first and its extra bits least
   * significant bit first, so in this string an extra-bit run is the value's
   * binary backwards; a boundary there would invite a digit-by-digit check the
   * layout could not honour. The `codeBits` subline in the Decoded section
   * states that split as numbers, which is a form that can be honoured.
   */
  private fillBits(n: TemplateNode, code: CodeAt | null): void {
    const text = n.edit_text;
    const step = code?.step;
    const dist = step?.distance;
    // Where the length code and its extra bits end. Only drawn when the four
    // widths account for every character of the string: a boundary in the
    // wrong place is worse than no boundary, and the two answers come from
    // separate readings of the same bits.
    const head = step === undefined ? 0 : step.symbol.code_bits + step.symbol.extra_bits;
    const whole = step === undefined || dist === undefined ? -1 : head + dist.code_bits + dist.extra_bits;
    const split = whole === text.length ? head : null;
    // Built again only when one of the three things it is built from has
    // changed. The panel is drawn again every time a chunk of the file lands,
    // which during a scroll is continually, and the label row asks the layout
    // where the second track begins: a question that costs a reflow in the
    // middle of a draw. These three settle the box completely, so an unchanged
    // key means an unchanged box and there is nothing to do. The lines below
    // the key are cheap and are written every time, since the box may have
    // been hidden and another kind of value shown in the meantime.
    const key = `${n.offset_bits}/${text}/${split ?? -1}`;
    if (key !== this.bitsFor) {
      this.bitsFor = key;
      const cells = bitCells(n.offset_bits, text, split);
      this.bitRow.replaceChildren(
        ...cells.map((c) => el("span", `insp-codebit${c.byte % 2 === 0 ? "" : " is-odd"}${c.gap ? " is-gap" : ""}`, c.text)),
      );
      this.bitLabels.hidden = split === null;
      if (split === null) {
        this.bitLabels.classList.remove("is-stacked");
        this.bitLabels.replaceChildren();
      } else this.bitLabelRow(text, split);
    }
    this.bits.setAttribute("aria-label", `${n.name}, ${n.type}`);
    // The bytes those bits came out of, named in order. The addresses are
    // written in the space the field is in, the same as the address at the top
    // of the panel, so a `+` here means what it means there.
    this.note.textContent = DECODED.bitsFrom(
      byteRuns(n.offset_bits, text.length).map((r) => ({ bits: r.bits, at: formatAddress(r.byte * 8, n.space) })),
    );
    this.note.title = DECODED.bitsFromTitle;
    this.note.hidden = text.length === 0;
  }

  /**
   * The two labels over a match's two codes, each starting where its own
   * digits start.
   *
   * The tracks are held open by a copy of the digits themselves, hidden but
   * still taking their width, so a label sits over its part exactly and goes
   * on doing so at any font size without anything being measured. The label
   * itself is taken out of the flow, so a label wider than the part it names
   * spills over what is beside it instead of pushing the digits apart or
   * breaking across two lines in the middle of a word.
   *
   * Spilling only works while there is something to spill over, so the one
   * measurement left is whether the first label would reach the second. Where
   * it would, the two go on lines of their own, both still above the string.
   * `Length code` and `Distance code` are the Decoded section's own row labels
   * word for word, so that the label over the bits and the row a few lines
   * down are visibly the same fact and not two namings of it.
   */
  private bitLabelRow(text: string, split: number): void {
    const parts: [string, string][] = [
      [DECODED.lengthLabel, text.slice(0, split)],
      [DECODED.distanceLabel, text.slice(split)],
    ];
    const tracks = parts.map(([label, digits], i) => {
      const track = el("span", `insp-codebits-track${i === 0 ? "" : " is-gap"}`);
      track.append(el("span", "insp-codebit-ghost", digits), el("span", "insp-codebits-label", label));
      return track;
    });
    // Laid out flat first and asked afterwards whether that worked, because
    // the answer is where the second track begins and only the layout knows
    // that. The class is cleared before the question is asked, so a stacked
    // answer left over from the last code cannot make the next one fit.
    this.bitLabels.classList.remove("is-stacked");
    this.bitLabels.replaceChildren(...tracks);
    const [one, two] = tracks;
    if (one === undefined || two === undefined) return;
    const label = one.lastElementChild;
    if (label instanceof HTMLElement && label.offsetWidth > two.offsetLeft - one.offsetLeft) {
      this.bitLabels.classList.add("is-stacked");
    }
  }

  private fillField(n: TemplateNode, inside: Inside | null): void {
    const row = inside?.kind === "row" ? inside.text : null;
    this.note.textContent = "";
    this.note.title = "";
    this.note.hidden = true;
    if (this.field.dataset["dirty"] === "1" && document.activeElement === this.field) return;
    // Read-only rather than disabled: a value shown here is still a value to
    // select and copy, which a disabled input in most browsers is not.
    this.field.readOnly = !n.editable || row !== null;
    this.field.classList.remove("invalid");
    // An offset is shown in the base addresses are, and edited from the
    // decimal digits the editor always starts from.
    // A JSON string read as something holds its reading and is still text
    // to edit, so a composite the core can write is shown as its value.
    const scalar = !n.composite || n.editable;
    const edit = row ?? (scalar ? n.edit_text : "");
    const shown = row ?? (scalar ? (positionValue(n) ?? n.edit_text) : "");
    this.fieldText = { shown, edit };
    this.field.value = document.activeElement === this.field ? edit : shown;
    this.field.placeholder = !scalar && row === null ? structText(n) : "";
    // A field whose bytes cannot be read: how many in the box, why under it.
    const lost = n.composite ? null : unreadText(n);
    if (n.unread !== undefined && lost !== null) {
      if (shown === "") this.field.placeholder = lost;
      this.note.textContent = shown === "" ? n.unread.why : lost;
      this.note.hidden = false;
    }
    this.field.setAttribute("aria-label", ariaLabel(n));
    this.colourBlock.hidden = n.colour === undefined;
    if (n.colour !== undefined) paint(this.colourBlock, n.colour);
  }

  /**
   * The whole value, wrapped over as many lines as it takes: hex pairs for a
   * byte field, the text itself for a text field. Read from the document rather
   * than from the node, whose value is a preview once a field gets long.
   */
  private fillArea(n: TemplateNode, owner: TemplateNode, inside: Inside | null): void {
    // `n` is the field at the cursor, except where the cursor is on a length
    // and its string together, when it is the string and `owner` is the pair.
    const borrowed = inside?.kind === "payload";
    // The tooltip belongs to whatever last wrote the note, so it is dropped
    // here with the note itself: a note about this field carrying the last
    // field's explanation is worse than no note.
    this.note.title = "";
    if (this.area.dataset["dirty"] === "1" && document.activeElement === this.area) return;
    this.area.classList.remove("invalid");
    this.area.setAttribute("aria-label", ariaLabel({ ...n, name: owner.name }));
    this.area.placeholder = "";
    const shown = n.kind === "str" ? this.readText(n) : this.readHex(n);
    if (shown === null) {
      this.area.value = "";
      this.area.placeholder = "Loading this part of the file…";
      this.area.disabled = true;
      this.note.hidden = true;
      return;
    }
    let note = shown.note ?? (borrowed ? null : unreadText(n)) ?? "";
    if (shown.truncated) {
      note = `Showing the first ${SHOW_LIMIT.toLocaleString()} bytes of ${n.value_bytes.toLocaleString()}. Too long to edit here; use the hex view.`;
    }
    const editable = n.editable && !shown.truncated && !borrowed;
    this.area.value = shown.text;
    this.area.disabled = false;
    this.area.readOnly = !editable;
    this.area.rows = Math.max(2, Math.min(12, Math.ceil(shown.text.length / 30)));
    // Enter puts a newline into the value, so the way to apply has to be said.
    // A note about the field, such as what a string of hex digits reads as,
    // comes first.
    if (editable) note = note === "" ? "Ctrl+Enter to apply" : `${note.replace(/\.?$/, ".")} Ctrl+Enter to apply`;
    this.note.textContent = note;
    this.note.hidden = note === "";
  }

  /** Text comes decoded from the core, which knows the field's encoding. */
  private readText(n: TemplateNode): { text: string; truncated: boolean; note: string | null } | null {
    const r = this.doc.fieldText(n.path);
    if (r.status === "pending" || r.status === "working") return null;
    if (r.status === "error") return { text: "", truncated: false, note: r.message };
    return { text: r.node.text, truncated: r.node.truncated, note: n.read_as };
  }

  /** A byte field is its own value: hex pairs, wrapped.
   *
   *  Asked for by path rather than read out of the file at the node's offset:
   *  a field inside a decoded stream is at an offset of that stream, and the
   *  file at the same offset is some other field's bytes. */
  private readHex(n: TemplateNode): { text: string; truncated: boolean; note: string | null } | null {
    const r = this.doc.fieldBytes(n.path, Math.min(n.value_bytes, SHOW_LIMIT));
    if (r.status === "pending" || r.status === "working") return null;
    if (r.status === "error") return { text: "", truncated: false, note: r.message };
    return { text: hexText(Uint8Array.from(r.node.bytes)), truncated: r.node.truncated, note: null };
  }

  /** The trail as crumbs. Which steps fold into one is `trailItems`'s; how
   *  many are shown before the middle is hidden is this panel's. */
  private trail(path: readonly number[]): HTMLElement[] {
    const items = trailItems(path, (p) => {
      const r = this.doc.templateNode(p);
      return r.status === "ok" ? r.node : null;
    });
    const MAX_CRUMBS = 7;
    if (this.crumbsExpanded || items.length <= MAX_CRUMBS) {
      return items.map((item) => this.crumb(item.label, item.path, item.here, item.place));
    }
    const head = items.slice(0, 2);
    const tail = items.slice(-3);
    const hidden = items.slice(2, -3);
    const more = document.createElement("button");
    more.type = "button";
    more.className = "insp-crumb insp-crumb-more";
    more.dataset["expand"] = "";
    more.textContent = `… ${hidden.length} internal levels`;
    more.title = hidden.map((item) => item.label).join(" › ");
    return [
      ...head.map((item) => this.crumb(item.label, item.path, item.here, item.place)),
      more,
      ...tail.map((item) => this.crumb(item.label, item.path, item.here, item.place)),
    ];
  }

  private crumb(label: string, path: readonly number[], here: boolean, place?: TrailPlace | null): HTMLElement {
    const b = document.createElement("button");
    b.type = "button";
    b.className = here ? "insp-crumb insp-crumb-here" : "insp-crumb";
    b.dataset["path"] = path.join("/");
    b.textContent = label;
    // Where this crumb's field is in the crumb before it (`filemap.ts`).
    return place === undefined || place === null ? b : crumbBar(b, label, place);
  }
}

/** A heading over one part of the panel, so the mode buttons above are not
 *  mistaken for one. */
/** How much of a selection is read as a number. A thousand bytes is already
 *  well past anything a format stores as one, and the whole point of a limit
 *  is that selecting half a file does not lock the page up computing a number
 *  nobody wanted. */
const SELECTION_LIMIT_BYTES = 1024;
const SELECTION_LIMIT_BITS = SELECTION_LIMIT_BYTES * 8;

const SEL_TITLE = "Selection";
const SEL_TEXT_TITLE = "As text";
const SEL_TEXT_PARTIAL = (n: number): string => `First ${n.toLocaleString()} bytes`;
/** In place of the readings when some of the selected bytes cannot be made.
 *  `why` names the part: `blocks[2].compressed unpacks to 65280 bytes, not
 *  the 65281 the file says`. */
const SEL_TEXT_UNREADABLE = (why: string): string => `Selection includes unreadable bytes: ${why}`;
/** In a value's box, and in the selection's status, when its bytes cannot be
 *  made. The reason is on hover over the box. */
const UNREADABLE_VALUE = "unreadable bytes";
/** The UTF-8 row when the bytes are all ASCII too: one fact, said once. */
const SEL_TEXT_UTF8_ASCII = "UTF-8 · ASCII";
/** In the reading's place when the bytes do not fit the row's encoding. The
 *  row stays, so every encoding is found where it always is. */
const SEL_TEXT_NOT_VALID = "Not valid";
const SEL_TEXT_PAGE_LABEL = "Codepage for this row";
const SEL_TEXT_LANG_LABEL = "Language for the string literal";
const SEL_TEXT_LITERAL_COPY = "Copy the string literal";
const SEL_TEXT_LITERAL_EXPAND = "Show the whole string literal";
const SEL_TEXT_LITERAL_COLLAPSE = "Show the string literal on one line";
const SEL_LENGTH = "Length";
const LOADING = "Loading…";
/**
 * The faces of the row buttons are icons rather than words.
 *
 * Four small buttons sat at the end of every reading spelling out `Copy`,
 * `Edit`, `Expand`, `Collapse`, which is four words of chrome beside the one
 * thing the row exists to show. What each one does is still written out in
 * full: `actionButton` puts the whole sentence on both `title` and
 * `aria-label`, so the hover and the screen reader are unchanged and only the
 * face is shorter.
 *
 * They were Unicode characters for a while, and Unicode was the wrong shelf to
 * take them off. `U+29C9`, `U+270F` and the `U+2922`/`U+2921` pair are a
 * mathematical operator, a dingbat and two arrows: drawn by different people
 * for different purposes, at whatever weight each font's designer thought
 * right, and redrawn again on the next platform. Beside one another they never
 * matched, which is what a reader sees before they see any meaning.
 *
 * The shapes now come from Lucide, one set drawn on one grid at one stroke
 * width. See `icons.ts` for which file each came from and for why the expand
 * pair is a fold and not a chevron.
 */
const COPIED = "Copied.";
const COPY_FAILED = "Couldn't copy to the clipboard.";
const copyLabel = (row: string): string => `Copy the ${row.toLowerCase()} value`;
const expandLabel = (row: string): string => `Show the whole ${row} reading`;
const collapseLabel = (row: string): string => `Show the ${row} reading on one line`;
const editLabel = (row: string): string => `Edit the ${row.toLowerCase()} value`;

/** Which readings of the selection are offered, in the order they are shown.
 *  The two reversed ones are only for a selection of whole bytes lying
 *  together. */
type SelKind = "unsigned" | "signed" | "hex" | "unsignedLe" | "signedLe";
const SEL_ROWS: readonly { readonly kind: SelKind; readonly label: string }[] = [
  { kind: "unsigned", label: "Unsigned" },
  { kind: "signed", label: "Signed" },
  { kind: "hex", label: "Hex" },
  { kind: "unsignedLe", label: "Unsigned LE" },
  { kind: "signedLe", label: "Signed LE" },
];

/** The parts of one reading's row that anything outside it touches. */
type SelRow = {
  readonly tr: HTMLElement;
  readonly text: HTMLElement;
  readonly input: HTMLInputElement;
  readonly edit: HTMLButtonElement;
};

function reversed(kind: SelKind): boolean {
  return kind === "unsignedLe" || kind === "signedLe";
}

/** A chooser dressed as the label it stands in for, so a row reads as a
 *  sentence rather than as a form. `slot` says which one it is, which is how
 *  the keyboard finds it again after the rows are rebuilt. */
function picker(options: readonly string[], value: string, label: string, slot: string, names?: Readonly<Record<string, string>>): HTMLSelectElement {
  const s = document.createElement("select");
  s.className = "insp-reading-pick";
  s.dataset["slot"] = slot;
  s.setAttribute("aria-label", label);
  s.title = label;
  for (const name of options) {
    const o = document.createElement("option");
    o.value = name;
    o.textContent = names?.[name] ?? name;
    s.append(o);
  }
  s.value = value;
  return s;
}

/** A small button that stays out of the way until it is wanted. The label is
 *  the whole sentence, on both the hover and the accessible name; the icon is
 *  `aria-hidden`, so the sentence is what is read out. */
function actionButton(face: SVGSVGElement, label: string): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "insp-act";
  b.append(face);
  b.title = label;
  b.setAttribute("aria-label", label);
  return b;
}

/** One reading of the bits, as text. `raw` is already byte-reversed for the
 *  readings that are. */
function formatSel(kind: SelKind, raw: bigint, bits: number): string {
  if (kind === "hex") return `0x${raw.toString(16).padStart(Math.ceil(bits / 4), "0")}`;
  if (kind === "signed" || kind === "signedLe") return signed(raw, bits).toString();
  return raw.toString();
}

/** Typed text back to the bits it stands for, or why it is not any. */
function parseSel(kind: SelKind, text: string, bits: number): { ok: true; value: bigint } | { ok: false; why: string } {
  const t = text.trim();
  const width = 1n << BigInt(bits);
  if (kind === "hex") {
    const digits = t.replace(/^0x/i, "").replace(/\s+/g, "");
    if (!/^[0-9a-f]+$/i.test(digits)) return { ok: false, why: NOT_HEX };
    const v = BigInt(`0x${digits}`);
    return v < width ? { ok: true, value: v } : { ok: false, why: tooBigHex(bits) };
  }
  const signedKind = kind === "signed" || kind === "signedLe";
  if (!new RegExp(signedKind ? "^[+-]?\\d+$" : "^\\+?\\d+$").test(t)) return { ok: false, why: NOT_A_NUMBER };
  const v = BigInt(t);
  if (signedKind) {
    const half = 1n << BigInt(bits - 1);
    if (v < -half || v >= half) return { ok: false, why: outOfRange(bits, (-half).toString(), (half - 1n).toString()) };
    // Two's complement is the bit pattern; a negative number is the one that
    // wraps to it.
    return { ok: true, value: v < 0n ? v + width : v };
  }
  if (v >= width) return { ok: false, why: outOfRange(bits, "0", (width - 1n).toString()) };
  return { ok: true, value: v };
}

const NOT_A_NUMBER = "Not a whole number.";
const NOT_HEX = "Not hexadecimal.";
const outOfRange = (bits: number, low: string, high: string): string =>
  `Out of range for ${lengthText(bits)}: ${low} to ${high}.`;
const tooBigHex = (bits: number): string => `More than ${lengthText(bits)}: at most ${Math.ceil(bits / 4)} hex digits.`;

/**
 * Write one number back over the runs it was read from, filling them from the
 * last backwards so each run keeps the bits that were its own.
 */
function writeRanges(doc: Doc, ranges: readonly BitRange[], value: bigint, reverseBytes: boolean): void {
  let rest = value;
  for (let i = ranges.length - 1; i >= 0; i--) {
    const r = ranges[i];
    if (r === undefined) continue;
    const len = r.endBit - r.startBit;
    const chunk = rest & ((1n << BigInt(len)) - 1n);
    rest >>= BigInt(len);
    const bytes = bitsToBytes(chunk, len);
    doc.overwriteBits(r.startBit, reverseBytes ? bytes.reverse() : bytes, len);
  }
}

/** A number as the bits of a field: packed from the top, so a run that does
 *  not fill its last byte leaves the padding at the bottom of it. */
function bitsToBytes(v: bigint, bits: number): Uint8Array {
  const n = Math.ceil(bits / 8);
  let x = v << BigInt(n * 8 - bits);
  const out = new Uint8Array(n);
  for (let i = n - 1; i >= 0; i--) {
    out[i] = Number(x & 0xffn);
    x >>= 8n;
  }
  return out;
}

/** `24 bytes`, or `3 bytes 4 bits` where the run does not fill whole bytes. */
function lengthText(bits: number): string {
  const bytes = Math.floor(bits / 8);
  const rest = bits % 8;
  const parts: string[] = [];
  if (bytes > 0) parts.push(`${bytes.toLocaleString()} ${bytes === 1 ? "byte" : "bytes"}`);
  if (rest > 0 || bytes === 0) parts.push(`${rest} ${rest === 1 ? "bit" : "bits"}`);
  return parts.join(" ");
}

/**
 * The selected bits as one number, in the order they are given and MSB first
 * inside each byte, which is how the rest of the editor counts bits. Null
 * while any of the bytes are still on their way.
 *
 * `reverseBytes` reads a single whole-byte run the other way round, for a
 * format that stored it little-endian.
 */
/** Why the bits of `ranges` cannot be read, when some of their bytes cannot
 *  be made: a part of a joined stream that will not unpack. Null when they
 *  read, or are still loading. */
function unreadableWhy(doc: Doc, ranges: readonly BitRange[]): string | null {
  for (const r of ranges) {
    const got = doc.readBits(r.startBit, r.endBit - r.startBit).unreadable;
    if (got != null) return got.why;
  }
  return null;
}

function readBits(doc: Doc, ranges: readonly BitRange[], reverseBytes = false): bigint | null {
  let out = 0n;
  for (const r of ranges) {
    const bits = r.endBit - r.startBit;
    const { bytes, complete } = doc.readBits(r.startBit, bits);
    if (!complete) return null;
    const ordered = reverseBytes ? Array.from(bytes).reverse() : bytes;
    let chunk = 0n;
    for (const b of ordered) chunk = (chunk << 8n) | BigInt(b);
    // `readBits` packs from the top, so a run that does not fill its last byte
    // leaves padding at the bottom of it.
    chunk >>= BigInt(bytes.length * 8 - bits);
    out = (out << BigInt(bits)) | chunk;
  }
  return out;
}

/** The same bits read as two's complement over their own width. */
function signed(v: bigint, bits: number): bigint {
  const top = 1n << BigInt(bits - 1);
  return (v & top) === 0n ? v : v - (1n << BigInt(bits));
}

/** A structure's own line in the box the value would have gone in: what it
 *  reads as, where a line says more than a count of its fields, and how many
 *  fields it has where it does not. */
function structText(n: TemplateNode): string {
  const line = n.line ?? "";
  return line !== "" && line.length <= LINE_CHARS ? line : countText(n.child_count, childWord(n));
}

/** How a screen reader is told which field this is. The type is dropped for a
 *  structure with no name a reader could look up, the same as on screen. */
function ariaLabel(n: TemplateNode): string {
  const named = typeText(n);
  return named === "" ? n.name : `${n.name}, ${named}`;
}

/**
 * What to call the shape of a field, where the panel names one.
 *
 * Empty for a structure the template wrote to hold one value in several
 * fields. The name on such a structure is the template's own bookkeeping:
 * `Elsewhere` is not a word the TIFF specification uses, nobody reading a
 * file can look it up, and the panel saying it where it usually says `u32 be`
 * offers it as if they could. The field's own name is above it and the
 * reading is beside it, which is the whole of what there is to say.
 */
function typeText(n: TemplateNode): string {
  return n.composite && n.inline ? "" : n.type;
}

/** How many bytes a child's row says it holds: the bytes it covers, or for a
 *  field read somewhere else, the bytes at the other end. The field itself is
 *  four bytes of address and none of value, and `0 bytes` beside a date reads
 *  as the date not being there. */
function kidSize(kid: TemplateNode): number {
  return kid.size_bits === 0 && kid.value_bytes > 0 ? kid.value_bytes * 8 : kid.size_bits;
}

/** One child of the structure at the cursor: what it is called, what it holds,
 *  and how long it is. A structure of its own holds a count, drawn as the box
 *  draws one so a count is never read as a value. */
function kidRow(kid: TemplateNode, holds: { readonly text: string; readonly count: boolean }): HTMLElement {
  const row = el("div", "insp-kid");
  row.dataset["path"] = kid.path.join("/");
  row.append(el("span", `insp-kid-name ${fieldClass(kid.kind)}`, kid.name));
  const value = el("span", `insp-kid-value${holds.count ? " insp-kid-count" : ""}`, holds.text);
  value.title = holds.text;
  const box = nodeSwatch(kid, holds.text);
  if (box !== null) value.prepend(box);
  row.append(value, el("span", "insp-kid-size", rowSizeText({ ...kid, size_bits: kidSize(kid) })));
  return row;
}

/** The rest of a list too long to draw at once. The glyph says the list is cut
 *  short and the number says by how much; the words for what a click delivers
 *  are on the button rather than in it, since a mark and a count read at a
 *  glance and a sentence in a 190px column does not. */
function moreButton(rest: number, noun: string): HTMLElement {
  const b = el("button", "insp-kid-more");
  b.type = "button";
  b.dataset["more"] = "";
  b.textContent = INSIDE.more(rest);
  // The next page shows everything when what would be left after it is too
  // little to fold, so that is when the button says it finishes the list.
  const said = folds(rest, CHILD_PAGE) ? INSIDE.moreTitle(CHILD_PAGE, rest, noun) : INSIDE.moreRest(rest, noun);
  b.title = said;
  b.setAttribute("aria-label", said);
  return b;
}

function subhead(text: string): HTMLElement {
  const h = document.createElement("div");
  h.className = "insp-subhead";
  h.textContent = text;
  return h;
}

/**
 * One question about the field at the cursor, answered on one line.
 *
 * `value` is the answer itself: an address, a size, a type name. `how` is the
 * clause under it saying how that answer was arrived at, and names a field
 * where one field settled it. `detail` is the working, which the row folds
 * away: an empty one is a row with nothing behind it and no triangle.
 */
type Property = {
  /** What the unfolded set remembers, so a row stays open across a redraw. */
  readonly key: string;
  readonly label: string;
  readonly value: string;
  /** For an answer that is a place in the file: the bit it leads to. */
  readonly bit: number | null;
  readonly how: How | null;
  /** A second clause under the row, for the one answer that has two halves:
   *  a field read somewhere else is written where the row says and read at
   *  this address, which is a place to go like the row's own answer. */
  readonly also?: { readonly text: string; readonly at: string; readonly bit: number } | undefined;
  readonly detail: Node[];
  /** What the `+` of an address answer counts from, where that is not an
   *  unpacked stream. */
  readonly plus?: string;
  /** The hover on an answer that is a link. */
  readonly tip?: string;
};

/**
 * A row's second clause, whose address is somewhere to go.
 *
 * The address inside the sentence is a link of its own rather than the whole
 * line being one: the line is a sentence about two places, and a reader who
 * clicks it means the one it names. Built by finding the address in the
 * sentence rather than by handing the clause its halves, so the wording stays
 * one string in `strings.ts` and cannot drift from what is linked.
 */
function alsoEl(also: { readonly text: string; readonly at: string; readonly bit: number }): HTMLElement {
  const line = document.createElement("div");
  line.className = "insp-prop-how";
  const link = document.createElement("button");
  link.type = "button";
  link.className = "insp-link addr";
  link.dataset["bit"] = String(also.bit);
  link.append(...address(also.at, DECODED_PLUS_TITLE));
  const cut = also.text.indexOf(also.at);
  line.append(also.text.slice(0, cut), link, also.text.slice(cut + also.at.length));
  return line;
}

/** What the `+` in front of a field's address counts from: the stream it was
 *  joined into, or the one it was unpacked out of. */
function plusTitle(n: TemplateNode): string {
  return n.joined ? JOINED.plusTitleStream : DECODED_PLUS_TITLE;
}

/** How an answer was arrived at, and the field it names, when it names one.
 *  `stored` is that field's path as the file stores it, where that differs
 *  from the name in `text`. See `storedpath.ts`. */
type How = { readonly text: string; readonly path: readonly number[] | null; readonly stored: string | null };

/** The one thing in a list, or nothing: a clause naming a field can only name
 *  one, and where two fields settled something the row says so without
 *  pretending either of them did it alone. */
function only<T>(list: readonly T[] | undefined): T | null {
  return list !== undefined && list.length === 1 ? (list[0] ?? null) : null;
}

/** Whether `above` is a field this one sits inside. What tells the stream a
 *  field was unpacked from apart from a field an expression read: an
 *  expression reads leaves, and never one of its own ancestors. */
function encloses(above: readonly number[], path: readonly number[]): boolean {
  return above.length < path.length && above.every((step, i) => step === path[i]);
}

/**
 * A heading and its rows, drawn: where a byte of a joined stream is kept,
 * `@+0x4d2 in pages[12]` and the rest, or where a field sits inside the
 * structures around it. A row naming a field the reader can go to carries the
 * field's path, so pointing at it marks the field and clicking goes there.
 */
function groupRows(group: PartGroup, shown: boolean): Node[] {
  const rows = group.lines.map((line) => {
    const row = document.createElement("div");
    row.className = "insp-origin";
    if (line.path !== null) row.dataset["path"] = line.path.join("/");
    if (line.title !== null) row.title = line.title;
    const what = document.createElement("span");
    if (line.place) what.className = "insp-origin-name";
    if (line.plus !== null) what.append(...address(line.text, line.plus));
    else what.textContent = line.text;
    row.append(what);
    const stored = storedLine(line.stored?.path ?? null, shown, line.stored?.subject ?? null);
    if (stored !== null) row.append(storedEl(stored));
    return row;
  });
  return [roleHead(group.head), ...rows];
}

/**
 * The muted line under a name that spells out how the file stores it, or under
 * a formula how the template writes it: `stored as fields[id = 3].value`. A
 * word and then the path, told apart by face as well as by the word, so the
 * path can be read as the one it is. See `storedpath.ts`.
 */
function storedEl(line: StoredLine): HTMLElement {
  const el = document.createElement("span");
  el.className = "insp-stored";
  const word = document.createElement("span");
  word.className = "insp-stored-word";
  word.textContent = `${line.word} `;
  const text = document.createElement("span");
  text.className = "insp-stored-text";
  text.textContent = line.text;
  el.append(word, text);
  return el;
}

/** The one block that is not a property of the field: what the structures
 *  above it settled. */
const ABOVE_KEY = "above";

/** What the switch for paths as stored is found by when focus goes back to it
 *  after the section is rebuilt. Not a row, and never in the unfolded set. */
const STORED_TOGGLE_KEY = "stored-paths";

/** The page's storage, or null where reaching for it throws, which some
 *  browsers do for a page whose site data is blocked. */
function localStore(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/** A count of four million reads as one. */
function grouped(value: string): string {
  return /^\d{5,}$/.test(value) ? BigInt(value).toLocaleString() : value;
}

/**
 * What one field decided about another. `points` is not here because it is the
 * other direction: this field holds an offset, and that is where it leads.
 *
 * `condition` is whether the field is there at all, which this panel shows on
 * the Type row: the two are one question about one field, and the core tells
 * them apart for the diagram's sake. `case` is only ever drawn, never shown
 * here, since a field that resolved has taken its case already.
 */
const ROLE_ORDER = ["position", "length", "width", "count", "type", "condition", "value", "name"] as const;
type OriginRole = (typeof ROLE_ORDER)[number];

/**
 * How many fields of a structure are searched for ones that read this field.
 *
 * A structure of more than this is a structure whose dependents are not worth
 * a wait: the panel is answering a question the reader asked by moving the
 * cursor, and it has to answer before they move it again.
 */
const USED_BY_LIMIT = 400;

/** One field that reads the field at the cursor: what it took from it, and
 *  what it is called. A phrase rather than a bare role word, because under
 *  this row a bare `Length` reads as this field's length and it is the other
 *  field's. */
function usedRow(role: string, name: string, path: readonly number[]): HTMLElement {
  const row = document.createElement("div");
  row.className = "insp-origin";
  row.dataset["path"] = path.join("/");
  const what = document.createElement("span");
  what.className = "insp-origin-role";
  what.textContent = PROPERTIES.readBy.what(role);
  const b = document.createElement("button");
  b.type = "button";
  b.className = "insp-link insp-origin-name";
  b.textContent = name;
  row.append(what, b);
  return row;
}

/** A `data-path` attribute read back. The empty string is the root of the
 *  template, which is a place like any other and not the absence of one. */
function pathOf(text: string): readonly number[] {
  return text === "" ? [] : text.split("/").map(Number);
}

/** Collect values under the key they belong to, in the order they arrived. */
function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const had = map.get(key);
  if (had === undefined) map.set(key, [value]);
  else had.push(value);
}

/** What the rows below it settled. Lighter than the section's own heading: it
 *  divides a list rather than opening one. */
function roleHead(text: string): HTMLElement {
  const h = document.createElement("div");
  h.className = "insp-role-head";
  h.textContent = text;
  return h;
}

/**
 * One field that decided something about the one at the cursor, and what that
 * field says: `len = 20`. Which of its shapes was decided is the heading above
 * the row, so the names line up down the group instead of starting after a
 * column of repeated words.
 *
 * The whole row carries the path, so pointing anywhere along it marks the field
 * it names and clicking anywhere along it goes there. An origin with no field
 * of its own carries none: there is nowhere to go, and an empty path would
 * read as the root of the file.
 */
function originRow(o: Origin, shown: boolean): HTMLElement {
  const row = document.createElement("div");
  row.className = "insp-origin";
  let name: HTMLElement;
  if (o.path.length === 0) {
    name = document.createElement("span");
    name.className = "insp-origin-name";
  } else {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "insp-link";
    row.dataset["path"] = o.path.join("/");
    name = b;
  }
  name.textContent = o.label;
  row.append(name);
  if (o.value !== "") {
    const v = document.createElement("span");
    v.className = "insp-origin-val";
    v.textContent = `= ${grouped(o.value)}`;
    row.append(v);
  }
  const stored = storedLine(o.stored, shown);
  if (stored !== null) row.append(storedEl(stored));
  return row;
}

/**
 * The relationship itself: the expression the template holds, and under it the
 * same expression with the numbers in it and what they come to. It sits under
 * the rows naming the fields it reads, so the sentence and its words are read
 * together.
 *
 * Both forms come from the core. The panel puts them one above the other so
 * the substitution reads as a substitution: same shape, same length, numbers
 * where the names were.
 */
function relationRow(r: Relation, shown: boolean): HTMLElement {
  const row = document.createElement("div");
  row.className = "insp-relation";
  const written = document.createElement("code");
  written.className = "insp-rel-written";
  written.textContent = r.written;
  const sums = document.createElement("code");
  sums.className = "insp-rel-sums";
  sums.textContent = `${r.substituted} = ${grouped(r.result)}`;
  row.append(written);
  // Directly under the line it spells another way, before the numbers.
  const template = templateLine(r.template, shown);
  if (template !== null) row.append(storedEl(template));
  row.append(sums);
  return row;
}

/** How much of a long field the panel reads; the core stops editing there too. */
const SHOW_LIMIT = 4096;

function hexText(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join(" ");
}

function modeLabel(mode: Mode): string {
  return mode === "structure" ? "Field" : mode === "le" ? "Little-endian" : "Big-endian";
}

