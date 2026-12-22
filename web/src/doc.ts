// Document facade: owns the wasm Editor and streams chunks in from a File/Blob.
// Nothing here ever reads the whole file; only the chunks the view asks for.

import init, { Editor, dump_scan, dump_bytes, glyph_column, hdf5_heap_names, hdf5_other_files, text_encode, trace_kinds } from "./pkg/qubero_wasm.js";
import { byteDigits, formatBytes, formatOffset } from "./format.ts";
import { Runs } from "./editmap.ts";
import type { GlyphSet } from "./hexcell.ts";
import type { ArchiveSums } from "./sumjob.ts";
import type { KindLine } from "./templateindex.ts";
import type { Hardening, Profile, ReportStep } from "./report/coredata.ts";
export { ADDRESS_MARK, byteText, formatBytes, formatLimit, formatOffset, offsetDigits, percentText } from "./format.ts";
import { JOINED, UNPACKED } from "./strings.ts";
import { extensionOf, loadSignatures, matchFormats, type SigMatch } from "./signatures.ts";
import { fieldAt, type FieldAt } from "./fieldat.ts";
import { HDF5_FRONT_BYTES } from "./folderzip.ts";
import type { Hdf5OtherFiles } from "./lonefile.ts";
import { waitToOpen, type OpenStep } from "./openwait.ts";
import { askUntilLoaded, ChunkWait, readInPieces, roundLimit, stretches, type Asked } from "./chunkwait.ts";

/** What the signature database made of a file, and where its lists came from. */
export type SigVerdict = {
  readonly matches: readonly SigMatch[];
  readonly fetched: string;
  /** The file's own extension, lowercase without the dot, or "" for none. */
  readonly extension: string;
};

export const CHUNK_SIZE = 64 * 1024;
/** Chunks to fetch past one the template asked for and did not have. Placing
 * fields runs forward through a file, so the chunk after the missing one is
 * nearly always the next one wanted. They are read in one go: asking the file
 * for 64 KiB at a time costs a round trip each time, and reading a file's
 * worth of metadata that way is hundreds of them. */
const READ_AHEAD = 48;
const CHUNK_CAPACITY = 512; // 32 MiB resident at most
/** The most chunks one read of the file takes in: 16 MiB, as much of the
 *  file as one span of a stream reads, at most. Neighbouring missing chunks
 *  are read together up to this. */
const STRETCH_CHUNKS = 256;
/** The most chunks one round of a wait loads: half the store, so that a
 *  round cannot push out what the round before it loaded. */
const ROUND_CHUNKS = CHUNK_CAPACITY / 2;
/** How much of the file the editor keeps in memory at once: what the core's
 *  chunk store holds, from the same two numbers the store is made with. A
 *  stream that has to be read from the file in one piece and takes up more
 *  than this is refused as `too-much-at-once`, and so is a zstd frame or an
 *  xz block over 16 MiB compressed, half of this. The hover on that refusal
 *  (`DECODED_REFUSED_TITLE`) says this number. */
export const RESIDENT_BYTES = CHUNK_SIZE * CHUNK_CAPACITY;

// What the file(1) rules get to look at. Their offsets count from the start of
// the file, so this is always the head and never a window from elsewhere. Rules
// that search rather than test a fixed offset stop where it stops: the widest
// in the database reaches 16 KiB, and a handful measure from the end of the
// file, which nothing here can answer.
const IDENTIFY_WINDOW = 64 * 1024;

/** The OME-NGFF keys that distinguish an OME-Zarr metadata JSON document from
 * an ordinary Zarr store record. */
function isOmeZarrMetadata(name: string, bytes: Uint8Array): boolean {
  const leaf = name.replace(/\\/g, "/").split("/").pop()?.toLowerCase();
  if (leaf !== ".zattrs" && leaf !== "zarr.json") return false;
  const text = new TextDecoder().decode(bytes);
  return /"(?:multiscales|ome)"\s*:/.test(text);
}

/** Formats with nothing in the bytes to recognise them by, where the file name
 * is the only evidence there is. A `.c16` capture is raw samples from the first
 * byte: no header, no magic number, nothing but the extension to go on. A
 * `.ppma` does open with `P3` and is usually recognised by that; the mapping is
 * here for one written without the newline the check expects. A `.mat` from
 * before MATLAB 5 has no header either, and while the sniffer does recognise
 * one by the five integers it opens with, a file those integers do not fit
 * still opens as what it is called. */
const BY_EXTENSION: Record<string, string> = { c16: "c16", ppma: "pnm", mat: "mat" };

function templateByExtension(name: string): string | null {
  const ext = name.toLowerCase().split(".").pop() ?? "";
  return BY_EXTENSION[ext] ?? null;
}

type MagicModule = typeof import("./pkg-magic/qubero_magic.js");
let magic: Promise<MagicModule> | null = null;

/** The rule database, fetched the first time a file needs it and kept after. */
function loadMagic(): Promise<MagicModule> {
  magic ??= import("./pkg-magic/qubero_magic.js")
    .then(async (m) => {
      await m.default();
      return m;
    })
    .catch((e: unknown) => {
      // A failed fetch is forgotten rather than remembered, so opening the next
      // file tries again instead of inheriting one bad moment offline.
      magic = null;
      throw e;
    });
  return magic;
}

/**
 * Fetch the rule database before a file asks for it, so the wait lands on an
 * idle browser rather than on someone watching. Called once a file is open and
 * the page has settled.
 *
 * It costs a megabyte to someone who only ever opens formats the editor has a
 * template for, which is why it waits for idle and stops on a connection that
 * would rather not: Save Data on, or anything the browser rates below 4G.
 * Those cases still identify on demand, and say they are doing it.
 */
export function prefetchMagic(): void {
  if (magic !== null) return;
  const link = (navigator as Navigator & { connection?: NetworkInformation }).connection;
  if (link?.saveData === true) return;
  if (link?.effectiveType !== undefined && link.effectiveType !== "4g") return;
  const start = (): void => {
    // Nothing waits on this. A failure clears itself in `loadMagic`, so the
    // first file that needs the rules asks for them again.
    void loadMagic().catch(() => {});
  };
  // Safari only got requestIdleCallback in 16.4, so this checks rather than
  // assumes. The timeout stops a busy page putting it off forever.
  const idle: unknown = window.requestIdleCallback;
  if (typeof idle === "function") window.requestIdleCallback(start, { timeout: 5000 });
  else window.setTimeout(start, 2000);
}

/** Rule bundles already fetched, so a second file of the same kind is free. */
const ruleCache = new Map<string, Promise<string | null>>();

/** One bundle of signature rules, or null when it cannot be had. */
function fetchRules(name: string): Promise<string | null> {
  let p = ruleCache.get(name);
  if (p === undefined) {
    p = fetch(`diesig/${name}`)
      .then((r) => (r.ok ? r.text() : null))
      .catch(() => null);
    ruleCache.set(name, p);
  }
  return p;
}

/** The parts of the Network Information API we use; Safari has none of it. */
type NetworkInformation = { saveData?: boolean; effectiveType?: string };

/** The subset of Blob we need; lets tests and dev tooling supply synthetic files. */
export type ByteSource = {
  readonly size: number;
  readonly name: string;
  slice(start: number, end: number): { arrayBuffer(): Promise<ArrayBuffer> } | Blob;
};

/** One line of a `.ksy` conversion report: where in the `.ksy` it is, the text
 *  written there, and what became of it. `path` is the YAML path the Kaitai
 *  compiler would name in an error, e.g. `/types/chunk/seq/2/size`. */
export type KsyLine = {
  readonly path: string;
  readonly source: string;
  readonly message: string;
};

/** What converting a `.ksy` had to say.
 *
 *  `fields` is one line per field, in the order the `.ksy` writes them.
 *  `gaps` is everything the template IR could not express: the field was left
 *  as bytes, or the instance dropped, rather than approximated. `notes` is
 *  everything expressed exactly but not the way the `.ksy` wrote it, such as a
 *  string compared as its bytes read as one big-endian number.
 *
 *  A conversion with gaps still produced a template, and reading the file with
 *  it is still right about everything the gaps do not cover. */
export type KsyReport = {
  /** The format's own id, `meta/id`: the name the template goes by once it is
   *  in use, in place of a built-in's name. */
  readonly name: string;
  readonly fields: readonly KsyLine[];
  readonly gaps: readonly KsyLine[];
  readonly notes: readonly KsyLine[];
};

/** What converting an ImHex pattern had to say.
 *
 *  The same three lists a `.ksy` conversion gives, with `path` written as
 *  `line:column` in the pattern rather than as a YAML path, plus `missing`:
 *  the include files the pattern asks for that Qubero has not got. The ImHex
 *  include tree is GPL-2.0 and is not shipped, so a pattern that needs one of
 *  those files needs the reader to hand it over. */
export type HexpatReport = {
  /** The name the template goes by once it is in use. */
  readonly name: string;
  readonly fields: readonly KsyLine[];
  readonly gaps: readonly KsyLine[];
  readonly notes: readonly KsyLine[];
  readonly missing?: readonly string[];
};

/** One entry in the Template menu. `name` is what `setTemplate` takes; a
 *  bundled Kaitai format's name starts `ksy:`. `title` is that format's own
 *  `meta/title`, empty for the third of them that carry none and for every
 *  built-in, which are shown by the names `templateLabel` spells out. */
export type TemplateChoice = {
  readonly name: string;
  readonly title: string;
  readonly source: "builtin" | "kaitai" | "hexpat";
  /** A bundled Kaitai format's `meta/file-extension`; empty for a built-in. */
  readonly ext: readonly string[];
  /** The bytes a bundled Kaitai format pins, as offset and hex. */
  readonly magic: readonly (readonly [number, string])[];
};

/** A field picked in one of the structure views: which node, and the bits
 *  it covers. Every view that lists fields hands one out and the rest of
 *  the app follows it, so it belongs beside the tree the views read rather
 *  than in whichever of them happens to be showing. */
export type FieldPick = { readonly path: readonly number[]; readonly startBit: number; readonly endBit: number };

/** What is wrong with one value, in the words the core built. `invalid` is the
 *  format ruling the value out: a signature that is not the one the template
 *  requires, a checksum that does not match. `undefined` is Qubero having no
 *  name for the value, which the format may well allow: an enum value with no
 *  case, flag bits nobody named, a NaN in a field that never said its values
 *  are finite. Only `invalid` is marked in red. */
export type Problem = {
  readonly tier: "invalid" | "undefined";
  readonly text: string;
};

/** Wrong values found under a node so far: invalid, then undefined. Counted
 *  over the children the core has already read and never by reading more, so a
 *  collapsed run's count is a count so far and the row that draws it says so. */
export type ProblemCount = readonly [invalid: number, undefined: number];

export type TemplateNode = {
  readonly path: readonly number[];
  readonly name: string;
  readonly type: string;
  readonly offset_bits: number;
  readonly size_bits: number;
  readonly value: string;
  /** What the in-place editor starts with; differs from `value` for enums. */
  readonly edit_text: string;
  /** `unset` is a number holding the value its format writes for a slot
   *  nobody filled in; `value` is the format's word for it ("undefined" in
   *  HDF5) or "unset", and `edit_text` is still the number underneath it. */
  readonly kind: "uint" | "int" | "float" | "bytes" | "unread" | "str" | "insn" | "magic" | "enum" | "flags" | "unset" | "composite";
  /** What is wrong with this value, when something is. Absent for nearly every
   *  field, which holds what its format allows. */
  readonly problem?: Problem;
  /** Wrong values found under this node so far. */
  readonly problems_within: ProblemCount;
  /** Set when the format writes this value twice and the two differ: which
   *  field has the other one, and what it is. Not a problem with the value. */
  readonly copy_differs?: string;
  readonly child_count: number;
  /** What one child is called, for counting them. Absent when they are items. */
  readonly unit?: string;
  readonly composite: boolean;
  /** For a JSON string of hex digits read as a structure, that structure's
   *  path. The string's children are the structure's fields, whose paths are
   *  under this one rather than directly under the string's, and the decoded
   *  run they were read from is one step above it: see `foldedStream` in
   *  `foldedfields.ts`. Absent for every other node. */
  readonly fields_at?: readonly number[];
  /** True when the children are a list's elements: an array or a repeat, or
   *  a list whose elements are placed by offsets, by a chain of links or by a
   *  descriptor each. The type column writes those `X[]`, `offsets → X`,
   *  `chain → X` and `descriptors → X`, so ask this rather than the type. */
  readonly list: boolean;
  /** True when `writeNode` accepts typed text for this field. */
  readonly editable: boolean;
  /** True when the template says this structure is one row rather than one row
   * per field: a value with parts, not a part of the file. */
  readonly inline: boolean;
  /** Bytes the value occupies: short of the field's size when text is padded
   * or terminated, since neither belongs to the value. */
  readonly value_bytes: number;
  /** Where the value starts, past a byte-order mark if the field has one. */
  readonly value_offset_bits: number;
  /** Where the bytes were read, for a field written in one place and read in
   *  another: an offset in a header and the record at the far end of it. Null
   *  for a field that is where it is written, which is nearly every field. */
  readonly read_at: number | null;
  /** How the encoding was settled, or that the bytes do not fit it. */
  readonly read_as: string | null;
  /** Which sibling this field settles the length, count, type or position of,
   * as an index among the parent's children. Null for a field no sibling
   * reads, which is most of them. This is the fact the listing folds a
   * structure's machinery on; whether to fold is the view's decision, since
   * a field and the field it places can end up in different sections. */
  readonly consumed_by: number | null;
  /** True when a sibling uses this field's value as a position in the file,
   *  so the value is written in the base addresses are. */
  readonly locates: boolean;
  /** What the template says over the top of that: true for machinery, false
   * for payload, null when it has no opinion. */
  readonly machinery: boolean | null;
  /** True when the template says this field is a second reading of bytes
   *  another field describes, which is the field the hex view names them by.
   *  Absent when it is not. */
  readonly aside?: boolean;
  /** True when the template says the listing shows this field shut when it
   *  first draws it, as a MIFARE Classic trailer's access bit nibbles are.
   *  Absent from a core built before the flag. */
  readonly arrives_shut?: boolean;
  /** Which of this structure's fields, by index, the template says to offer
   *  to open wherever the cursor is: a joined stream that takes up no bytes
   *  of the file, such as a Proxmark3 dump's `memory`. Only the root's are
   *  looked at. Absent from a core built before the flag. */
  readonly open_anywhere?: readonly number[];
  /** True when this field is only its parent's contents. A ZIP entry is a
   * signature and a `body`; giving `body` a heading of its own spends a level
   * of structure on the word "body". */
  readonly contents: boolean;
  /** True when the node's own bytes include punctuation its children do not
   *  account for: the braces of a JSON object, the brackets of an array. Its
   *  children tile what is between them, and what is left over is the node's
   *  own syntax rather than bytes nothing describes. */
  readonly framed: boolean;
  /** Which address space `offset_bits` counts in. 0 is the file. Anything
   *  else is the bytes a compressed stream came to, and the offset is counted
   *  from the front of those rather than from the front of the file. */
  readonly space: number;
  /** For a compressed run that would not open, why not, as one of the
   *  core's refusal tags (`REFUSAL_TAGS` in `refusaltags.ts`, the keys of
   *  `DECODED_REFUSED`): `too-large-copy`, `too-much-at-once`, `failed` and
   *  the rest. Kept a string, since a `src/pkg` built from another core may
   *  send a tag this build does not know: `isRefusalTag` narrows it, and
   *  `refusedText` gives its words. Null for every other field. */
  readonly refused: string | null;
  /** True for a compressed run. One that opened can be opened as a document of
   *  its own; one that did not says why in `refused` instead. */
  readonly decoded: boolean;
  /** For a decoded run, what its codec does to the bytes. Null for every other
   *  field. Optional so that a node made by hand in a test needs no value. */
  readonly codec_kind?: CodecKind | null;
  /** For a node a decoder's trace laid down under a stream's `blocks` row,
   *  what sort of node it is apart from the values in its name:
   *  `deflate.block`, `deflate.literal`, `jpegscan.dc`. A codec name, a dot,
   *  and a noun. Absent for every node a template declared, and for the nodes
   *  of a codec that does not name them yet. Not `kind`, which says how the
   *  value reads. */
  readonly trace_kind?: string;
  /** True for the one node a stream holds, whose parent is the stream. There is
   *  one per space and it is always drawn, which the stream itself need not be,
   *  so this is where the listing offers Open unpacked. */
  readonly space_root: boolean;
  /** True for a field read inside a stream joined from several runs elsewhere
   *  in the file: a PDB stream's pages, a BAM's BGZF blocks. Its offset counts
   *  from the front of the joined stream, which is no document of its own and
   *  cannot be opened as one; `partOf` says which run a field starts in. */
  readonly joined: boolean;
  /** True when `offset_bits` and `size_bits` count each byte's bits from the
   *  bottom: a number read low bit first, or a node holding them that starts or
   *  ends partway through a byte. `fieldBits` in `hexcell.ts` turns such a
   *  range into the runs the hex view draws. */
  readonly lsb_first: boolean;
  /** True when the file did not write this field at all: the condition on an
   *  optional one came to nothing. Not the same as a size of zero, which a
   *  field the file did write can also have. */
  readonly absent: boolean;
  /** What the format's own description says this field is, where the template
   *  carries it: the field's own prose, or failing that the prose on the
   *  structure it is. Absent for a field nobody wrote prose for, which is most
   *  of them. The inspector shows it under the type line and the listing on hover. */
  readonly doc?: string;
  /** What a structure of a few fields reads as on one line, which is the same
   *  reading the annotation column puts beside the bytes: a length and the
   *  string it sizes read as the string, and an offset and the value it places
   *  read as `@0x9e4 · 2003:07:19 13:30:49`. Null for a field that reads as
   *  its own value, for a list, whose elements are a table rather than a line,
   *  and for a structure of more fields than a line can hold. */
  readonly line: string | null;
  /** True when the format says which fields `line` is made of. For any other
   *  structure `line` is all of its fields in order. */
  readonly line_declared: boolean;
  /** True when the template says this field's elements are rows of a table:
   *  the samples of a WAV, the records of a dBase file. `tableShape` says how
   *  many elements make a row and what the columns are called. */
  readonly table?: boolean;
  /** The colour this structure says it is, as CSS writes one: `#dccd80`, or
   *  `#dccd8080` with an alpha. Absent for everything that is not a colour.
   *  Its `line` is the same text, so a view with only words to spend says it
   *  too. */
  readonly colour?: string;
  /** For a field holding a whole file (a ZIP or tar entry's data, what a gzip
   *  unpacks to), what that file is called and where the name was read.
   *  Absent for every other field. */
  readonly held?: HeldName;
  /** Which of the field's bits cannot be read, for a field with no value
   *  because of them: `value` and `edit_text` are empty, and `kind` is
   *  `bytes`, or `composite` for a structure or list whose own length is not
   *  known, whose size here is what is left of the structure it is in. A JSON
   *  string folded into one row has it too, and its `value` is the bytes its
   *  digits give, with `??` for the others. Absent for every other field. */
  readonly unread?: UnreadBits;
};

/** What a field holding a whole file says that file is called. */
export type HeldName = {
  /** The name, without the directories an archive filed it under. */
  readonly name: string;
  readonly from: HeldNameFrom;
};

/** Where a held name came from: a field of the file, named as the template
 *  text names it (`members[0].name`), or the outer file's own name with
 *  `suffix` replaced by `with` (`.gz` by nothing). */
export type HeldNameFrom =
  | { readonly kind: "field"; readonly field: string }
  | { readonly kind: "file"; readonly suffix: string; readonly with: string };

/** A field the shape names as describing the table, shown above it with a link
 *  to where it is stored: the sample rate, the channel count. The same label,
 *  path and value the panel at the cursor shows, since both come from the
 *  origins of the expressions the shape was written with. */
export type TableFact = {
  /** The name the format gives the field (`TBIN`), or its path where the
   *  template gave none (`body.sample_rate`). */
  readonly label: string;
  readonly path: readonly number[];
  readonly value: string;
  /** The unit the value is in, as a UCUM code (`s`, `MHz`), or "". */
  readonly unit: string;
  /** What the value means, where the template says so for this value: `2
   *  pols, each real and imaginary` for a GUPPI `NPOL` of 4. Empty or absent
   *  otherwise; absent from a core built before notes. */
  readonly note?: string;
};

/**
 * How the template says a list reads as a table: what one row is, what the
 * columns are, and what describes them.
 *
 * Every part of it can be missing. A shape whose `columns` or `rate` is an
 * expression the file does not answer comes back with that part null rather
 * than with a guess, and the view drops the column it would have drawn.
 */
export type TableShape = {
  /** Elements to one row. Null when one element is one row. */
  readonly columns: number | null;
  /** The columns' names, used when there are exactly as many as a row has. */
  readonly names: readonly string[];
  /** UCUM codes beside those names, `""` where a column has no unit. */
  readonly units: readonly string[];
  /** What to call a column the names do not cover: `channel 0`, `channel 1`. */
  readonly column_word: string | null;
  /** What each of `names` means, for the column's hover, or empty. */
  readonly titles: readonly string[];
  /** The groups the columns come in: with two IFs, every channel of the
   *  first and then every channel of the second. Null for one run. `names`
   *  is what each group is called when the file says (`AA`, `BB`, `CR`, `CI`
   *  from a PSRFITS `POL_TYPE`), or empty when the groups are numbered. */
  readonly groups: { readonly count: number; readonly word: string; readonly spelled: string; readonly names: readonly string[] } | null;
  /** What one row is: a sample, a record. */
  readonly row_word: string | null;
  /** Rows a second, when the rows are spaced in time. Gives the time column. */
  readonly rate: number | null;
  readonly facts: readonly TableFact[];
  /** Where a row's cells are, for a table whose rows are nodes rather than a
   *  run of values. Null for every table a template declares. */
  readonly cells: TableCells | null;
};

/** Where a table's cells are, for a table whose rows are nodes rather than a
 *  run of values. The core names the columns either way. */
export type TableCells =
  | {
      /** Named nodes inside named rows: a pickled list of records, whose keys
       *  are written in the file beside its values. */
      readonly kind: "named";
      /** The type a node under the field has to be to be a row. */
      readonly row: string;
      /** The type a node inside a row has to be to be a cell, named by its
       *  column. */
      readonly cell: string;
      /** The field inside a cell holding what it is worth, or null when the
       *  cell is the value. */
      readonly value: string | null;
    }
  | {
      /** Cells the core works out, which is a pandas frame: its values are in
       *  blocks written the other way up from the frame, a categorical column
       *  is codes into another array, and a counted index is nowhere in the
       *  file at all. `pickleCells` reads a window of rows. */
      readonly kind: "computed";
      readonly rows: number;
    };

/** One cell of a computed table. `kind` is `"absent"` with no text for a cell
 *  the file has no value for: a NaN, a `None`, or a categorical code of -1.
 *
 *  `at` is where this cell's own bytes are. A row of one of these tables is
 *  not a run of the file, so the address belongs to the cell: a frame's row is
 *  one value out of each of several blocks, and at protocol 2 two of them can
 *  be in two different spaces. */
export type FrameCell = {
  readonly text: string;
  readonly kind: string;
  readonly at: CellAt;
  /** True for an entry a masked array's mask hides. The other nothing: the
   *  number is in the file at the address this cell carries, and the array
   *  says not to count it. */
  readonly masked: boolean;
};

/** Where a computed cell's bytes are, or why it has none. */
export type CellAt =
  | {
      /** A run of the address space `space`, counted the way every other
       *  address in it is. 0 is the tab's own bytes, which is what the hex
       *  view shows. */
      readonly kind: "bytes";
      readonly space: number;
      readonly offset_bits: number;
      readonly size_bits: number;
    }
  /** Counted from a start and a step rather than written down, which is a
   *  `RangeIndex` label. */
  | { readonly kind: "counted" }
  /** Nowhere this reading can point at. */
  | { readonly kind: "nowhere" };

/** The bit range a successful `writeNode` replaced. */
/** One entry of the annotation column: a field, a run of them, or a stretch
 *  the template does not describe. */
export type Span = {
  readonly path: number[];
  readonly name: string;
  /** What it sits inside, outermost first. */
  readonly trail: string[];
  readonly type: string;
  readonly offset_bits: number;
  readonly size_bits: number;
  /** Whether the two numbers above count each byte's bits from the bottom, as
   *  `TemplateNode.lsb_first` does. */
  readonly lsb_first: boolean;
  readonly value: string;
  readonly kind: string;
  readonly gap: boolean;
  /** Fields this entry stands for, when a large run is shown as one. */
  readonly count: number;
  /** What one of those is called, singular, when the format has a word for it:
   *  a deflate block holds symbols. Null when they read as values. */
  readonly unit: string | null;
  /** A structure that reads on one row, already joined: an instruction rather
   *  than its opcode and its immediate. Null for a field that reads as its own
   *  value. */
  readonly line: string | null;
  /** The first few values of a run shown as one entry. */
  readonly sample: string[];
  /** First element extents of a collapsed run, then its remaining extent. */
  readonly parts: readonly { readonly size_bits: number; readonly label: string; readonly rest: boolean }[];
  /** How a variable-length number's bits divide into framing and value. Null
   *  for a field that reads as whole bytes, which is most of them. Which bits
   *  are which is decode knowledge and comes from the core; only the words
   *  beside the split are the view's. */
  readonly bits: BitRoles | null;
  /** These bytes are a document of their own: a compressed run that unpacked,
   *  or the contents of one. What the annotation column marks so a reader
   *  running down the bytes can see there is a file in front of them. */
  readonly opens: boolean;
  /** What sort of node a decoder's trace laid down this is. See
   *  `TemplateNode.trace_kind`. */
  readonly trace_kind?: string;
  /** The template wrote this structure to hold one value in several fields, so
   *  the name it gave the structure is its own bookkeeping: `Elsewhere` is not
   *  a word the TIFF specification uses, and nothing shows it to a reader. */
  readonly inline: boolean;
  /** The colour this structure says it is. See `TemplateNode.colour`. */
  readonly colour?: string;
  /** See `TemplateNode.locates`. */
  readonly locates?: boolean;
  /** What is wrong with this field's value, when something is. The node's own:
   *  a chip that cannot say a signature is wrong is a view the reader has to
   *  leave to find out. */
  readonly problem?: Problem;
  /** Wrong values found under this span so far. */
  readonly problems_within: ProblemCount;
  /** Set when the format writes this value twice and the two differ: which
   *  field has the other one, and what it is. Not a problem with the value. */
  readonly copy_differs?: string;
  /** The list element whose own bytes hold this field: a TIFF entry, say.
   *  Absent for a field in no list, or one a pointer placed away from it. */
  readonly element?: SpanElement;
  /** What holds the offset that placed this field, on the first field of
   *  what was placed. Absent for everything else. */
  readonly placed_by?: SpanPointer;
  /** What the template works out from this field alone: `red_x` is stored as
   *  35400 and worth 0.708. `name` is null where the worked-out field is only
   *  called `worth`. Absent for nearly every field. */
  readonly worth?: { readonly name: string | null; readonly value: string };
  /** The fields a structure read on one row is made of, so the chip can draw
   *  each one apart and let a reader select it. Absent for everything else,
   *  and for a row that names only one of its fields. */
  readonly pieces?: readonly LinePiece[];
  /** Which of the field's bits cannot be read: how many, the kind of reason,
   *  and the reasons in words, one to a line. Absent where all can. The field
   *  has no value then, and is not a gap: what the bytes are for is known. */
  readonly unread?: UnreadBits;
};

/** How many of a field's bits cannot be read, and why. `of` is how many were
 *  looked at: the field's own, which for a JSON string folded into one row
 *  are those its digits stand for. No bits for a value worked out from bytes
 *  that cannot be read. */
export type UnreadBits = { readonly bits: number; readonly of: number; readonly state: UnreadState; readonly why: string };

/** Why bytes cannot be read, as a kind. `unknown`: the file has `-` for them.
 *  `missing`: the file does not have them. `undecoded`: the hex they are in
 *  would not decode. `packed`: the run they are in would not unpack. `mixed`:
 *  more than one of these. */
export type UnreadState = "unknown" | "missing" | "undecoded" | "packed" | "mixed";

/** One field of a record read on one line: a pickle `SHORT_BINUNICODE` is the
 *  opcode, `length 5` and `numpy`. From the core, never rebuilt here. */
export type LinePiece = {
  /** The field's own path, from the root. */
  readonly path: number[];
  readonly offset_bits: number;
  readonly size_bits: number;
  /** In the words of `Cell.kind`, which is what the views colour by. */
  readonly kind: string;
  readonly name: string;
  readonly type: string;
  /** What the line says for the field: `length 5`. */
  readonly text: string;
  /** What the line puts between this field and the one before it: a space,
   *  or ` · ` between the parts of a line the format declares. */
  readonly sep: string;
  /** The reading alone: `5`. */
  readonly value: string;
  /** False when the field's bits are not among the record's: a value placed
   *  elsewhere by a pointer. It is drawn, and has no bytes to select. */
  readonly here: boolean;
};

/** See `Span.element`. */
export type SpanElement = {
  /** As the listing names it: `[1] orientation`. */
  readonly label: string;
  readonly path: number[];
  /** Its place in its list, from 0. */
  readonly index: number;
  readonly offset_bits: number;
  readonly size_bits: number;
};

/** See `Span.placed_by`. */
export type SpanPointer = {
  /** The list element the offset is in, or what holds it. */
  readonly label: string;
  readonly path: number[];
  readonly offset_bits: number;
  readonly size_bits: number;
};

/** One element of a folded run, for the value table beside the bytes. A span
 *  with a count stands for a whole run; these are the elements of it that a
 *  stretch of rows actually covers. */
export type Cell = {
  /** Where the element sits in its run: the last step of its path. */
  readonly index: number;
  readonly offset_bits: number;
  readonly size_bits: number;
  /** What the listing would say about it on a shared row, or the symbol's name
   *  for a block of a decoder's trace. Never reformatted here. */
  readonly text: string;
  /** What the cell itself shows, where that is shorter than what the tooltip
   *  says: a deflate literal is the byte it decodes to, so a row of them reads
   *  as the text coming out of the block, and a match is its two numbers. The
   *  same as `text` for everything else. */
  readonly label: string;
  /** `"uint" | "int" | "float" | "bytes" | "str" | "enum" | "flags" |
   *  "composite" | "symbol" | "scale"` */
  readonly kind: string;
  /** False when the element's bits are not one run, which is what sends the
   *  table to its uniform layout: a `q5_0` weight is four bits of `qs` and a
   *  fifth bytes away in `qh`. */
  readonly contiguous: boolean;
  /** True when this record reads exactly as the record before it in the run,
   *  so the cell is drawn without its text: a capture that is nine tenths idle
   *  packets is nine tenths one sentence written again, and the records that
   *  say something else are what the reader is scrolling for. `text` is still
   *  what it says, for the tooltip and for the width the table is laid out
   *  to. */
  readonly repeat: boolean;
  /** What is wrong with this element's value, when something is. */
  readonly problem?: Problem;
  /** Wrong values found under this element so far. */
  readonly problems_within: ProblemCount;
  /** The fields a record's one-line reading is made of, so the cell can draw
   *  each one apart and let a reader select it. Absent for everything that is
   *  not such a record, and for a record that names only one field. */
  readonly pieces?: readonly LinePiece[];
  /** Which of the element's bits cannot be read, for one with no value
   *  because of them, whose `text` is empty. */
  readonly unread?: UnreadBits;
};

/** What a decoder does with one run of bits: `more` and `stop` are the
 *  continuation bit either way round, `width` is EBML spending leading zeros
 *  on how wide the number is, and `payload` is the number itself. */
export type BitRole = "more" | "stop" | "width" | "payload";

/** One variable-length number's bits, in the order they are stored. `rule` is
 *  the key the view has wording for; the core carries no wording. */
export type BitRoles = {
  readonly rule: string;
  readonly groups: readonly { readonly bits: string; readonly role: BitRole }[];
};

/** What the byte-class scan behind the overview has found so far. */
export type OverviewState = {
  /** True once every bucket is classified; until then ask again. */
  readonly done: boolean;
  /** Bytes one bucket stands for. A power of two, and 1 for a small file. */
  readonly bucket_bytes: number;
  readonly total_buckets: number;
  /** One digit per finished bucket, in file order: 0 zeros, 1 one repeated
   *  byte, 2 text, 3 data, 4 high entropy. */
  readonly classes: string;
  readonly zero_bytes: number;
  readonly text_bytes: number;
  /** How far the scan has read, in bytes. */
  readonly read_bytes: number;
  /** How many of each byte value have been read, value 0 first, 256 entries.
   *  The whole spread rather than the commonest few: what a reader wants from
   *  it is the shape, and the shape is in the tail. */
  readonly histogram: readonly number[];
};

/** The same scan over one block, with what the block's bytes turned out to be
 *  as a whole rather than what each of its buckets did. */
export type FocusState = OverviewState & {
  /** The block, in bytes. */
  readonly start: number;
  readonly end: number;
  /** Entropy over the block, and the most a block this long could reach. */
  readonly entropy: number;
  readonly entropy_max: number;
  readonly distinct: number;
  /** The values that appear most, commonest first. `histogram` sorted and cut
   *  short, for a view that wants only the peaks. */
  readonly common: readonly { readonly value: number; readonly count: number }[];
};

/** One kind of field, of one type, and what the file spends on it. */
export type KindTotal = {
  /** The same word `TemplateNode.kind` carries, worked out from the type
   *  rather than from a value: `unread` and `unset` are facts about bytes
   *  rather than about types and never appear here. */
  readonly kind: string;
  /** The type as the type column writes it: `u16 le`, `cstr`, `ZipRecord`. */
  readonly type: string;
  readonly bits: number;
  readonly count: number;
};

/** Where the file's bits have gone, as far as the walk has got. */
export type KindTotals = {
  /** True once the whole file is accounted for; until then ask again. */
  readonly done: boolean;
  /** How far into the file the walk has reached. What is past this is in none
   *  of the numbers below, so bits still to do is the file's length less
   *  this. */
  readonly reached_bits: number;
  /** Bits some field covers, which is the sum of `totals`. */
  readonly covered_bits: number;
  /** Bits inside the reached region that no field covers: the slack at the end
   *  of a structure, padding between records, the tail of a file whose
   *  template describes only its header. */
  readonly unmapped_bits: number;
  /** Biggest first. A composite is here only for the bits its children leave
   *  over that its own syntax accounts for, so a structure's bytes are never
   *  counted twice. */
  readonly totals: readonly KindTotal[];
};

/** How the text in the search bar is read. */
/** How the file reads as text: what encoding, whether that was a guess, and
 *  how many bytes of byte-order mark sit in front of the first line. */
export type TextReading = {
  readonly encoding: string;
  readonly mark: number;
  readonly guessed: boolean;
  /** Bytes one character takes at least, which is what an offset in the text
   *  is a multiple of. */
  readonly unit: number;
};

/** One line of the file. `escapes` is flat pairs of character index and
 *  length: the escape sequences are left in the text rather than removed, so
 *  the view decides whether to show them, dim them or act on them. */
export type TextLine = {
  readonly at: number;
  readonly len: number;
  readonly ending: string;
  readonly text: string;
  readonly escapes: readonly number[];
  readonly lossy: boolean;
  /** Stretches of the line's bytes that cannot be made, cut to the line, in
   *  bytes of the document. They read as zeroes. Absent when there are none.
   *  See `Unreadable`. */
  readonly unreadable?: readonly Unreadable[];
};

export type TextWindow = {
  readonly lines: readonly TextLine[];
  readonly missing: readonly number[];
  readonly next: number;
};

export type TextBack = {
  readonly start: number;
  readonly back: number;
  readonly missing: readonly number[];
};

/** Which readings the string scan looks for. The names cross the boundary, so
 *  they are what the core answers to. */
export type StringEncoding = "ascii" | "utf16le" | "utf16be";

/** What the scan is asked to look for. */
export type StringScanOpts = {
  readonly minChars: number;
  readonly encodings: readonly StringEncoding[];
};

/** A number in front of a string that comes to its length. `bytes` is what it
 *  was read from, so the reading can be checked against the file rather than
 *  taken on trust. */
export type StringPrefix = {
  readonly kind: string;
  readonly at: number;
  readonly bytes: readonly number[];
  readonly value: number;
  readonly counts: string;
  readonly with_terminator: boolean;
  /** True when the number is no wider than one character of the string and
   *  nothing else vouches for it, which makes it the run's own boundary read
   *  a second time rather than a fact about the file. */
  readonly weak: boolean;
};

/** One string found in a file that is not a text file. */
export type StringHit = {
  readonly at: number;
  readonly len: number;
  readonly enc: string;
  readonly chars: number;
  readonly units: number;
  readonly text: string;
  /** True when a UTF-16 surrogate went unpartnered, which is WTF-16. Such a
   *  character reads as U+FFFD in `text`. */
  readonly lone_surrogates: boolean;
  /** Bytes of zero after the text: none, one, or two after a wide string. */
  readonly terminator: number;
  /** True when the run was cut at the limit and carries on in the next hit. */
  readonly cut: boolean;
  /** Every reading of the bytes in front that comes to this string's length.
   *  More than one is usually the same number written at several widths. */
  readonly prefix: readonly StringPrefix[];
  /** The run the string lies inside, where the template reads it as numbers
   *  or instructions, or as a packed stream. Null for any other string, and
   *  for every string of a file with no template. */
  readonly inside: StringInside | null;
};

/** Which of a template's readings a string lies inside, of the readings that
 *  printable bytes turn up in by chance. */
export type StringInsideKind = "numbers" | "code" | "packed";

/** What a codec does to the bytes it is given, as the core names it (see
 *  `qubero_core::codec::CodecKind`). Compression makes them smaller; an
 *  encoding writes them in another form, usually text; scrambling replaces
 *  each byte with another and keeps the length; stored bytes are the bytes as
 *  they are; a filter is PNG's row filtering; steganography keeps bytes in the
 *  low bits of pixels. */
export type CodecKind = "compression" | "encoding" | "scrambling" | "stored" | "filter" | "steganography";

/** One codec family's kinds of trace node, as the core's `trace_kinds` export
 *  answers with (an array of these). `family` is the word every kind starts
 *  with: `deflate` for `deflate.literal`. See `qubero_core::codec::tracekind`. */
export interface TraceKindFamily {
  readonly family: string;
  /** In the order a reader meets them. */
  readonly kinds: readonly TraceKindShape[];
}

/** What a node of one `TemplateNode.trace_kind` is. */
export interface TraceKindShape {
  readonly kind: string;
  /** One line for a programmer. */
  readonly about: string;
  /** Every way a node of this kind can read; never empty. A deflate literal
   *  has two: a code of fixed width in a fixed-Huffman block, and one its
   *  block's own table sized in a dynamic block. */
  readonly forms: readonly TraceKindForm[];
  /** For a row over other nodes, the kinds its children can be. Empty for
   *  every other kind; a record's fields are not kinds. */
  readonly children: readonly string[];
}

export interface TraceKindForm {
  readonly reads: TraceKindReads;
  /** How the node's width was settled: by the format, by a code-length table
   *  in the file, by its own bits, measured by the decoder, or no width. */
  readonly sized: "fixed" | "table" | "encoded" | "trace" | "nothing";
}

/** What a node reads as, in the IR's terms. `name` is what the type column
 *  says. A JPEG code that lies across a stuffed 00 byte adds
 *  `, plus a stuffed 00 byte` to its code's name. */
export type TraceKindReads =
  | { readonly type: "traced"; readonly name: string }
  | { readonly type: "computed" }
  | { readonly type: "enum"; readonly name: string; readonly cases: readonly TraceKindCase[] }
  | { readonly type: "codebits"; readonly name: string }
  | {
      readonly type: "struct";
      readonly name: string;
      /** The value the record's first field, `kind`, holds. */
      readonly kind: TraceKindCase;
      readonly fields: readonly { readonly name: string; readonly type: string }[];
    }
  | { readonly type: "bytes" };

export interface TraceKindCase {
  readonly value: number;
  readonly name: string;
}

export type StringInside = {
  readonly kind: StringInsideKind;
  /** The run, or the stream: what opens a packed one in a tab of its own. */
  readonly path: readonly number[];
  /** The run's name, as the listing gives it: `samples`, `[2] .text`. */
  readonly name: string;
  /** One element's type, such as `i16 le` or `x86-64`, or the codec's name. */
  readonly what: string;
  /** For a packed stream, what its codec does. Null for numbers and code. */
  readonly codec_kind?: CodecKind | null;
  /** The run's first byte and length in bytes. */
  readonly at: number;
  readonly len: number;
};

export type StringScan = {
  readonly hits: readonly StringHit[];
  readonly missing: readonly number[];
  readonly next: number;
  /** Stretches of the bytes scanned that cannot be made. No string is found
   *  in them, nor one that runs into them. See `Unreadable`. */
  readonly unreadable?: readonly Unreadable[];
  /** True when the template ran out of time before it could place the first
   *  string, so nothing came back. Ask again. */
  readonly busy?: boolean;
};

/** Where the lines in a stretch of the file start, and how they ended. The
 *  starts arrive as a typed array because there can be a great many of them. */
export type TextIndex = {
  readonly starts: Float64Array;
  /** Where the line after the last one starts: where the next call carries on
   *  from. The scan stops at a line start, never inside a line. */
  readonly next: number;
  readonly lf: number;
  readonly cr: number;
  readonly crlf: number;
};

/** The most text this will read as a dump in one go. A dump is four times the
 *  size of what it describes, so this is a file of a few megabytes. */
export const DUMP_LIMIT = 64 * 1024 * 1024;

/** What a text file turned out to be a dump of. */
export type DumpScan = {
  readonly tool: string;
  readonly tier: string;
  readonly from: number;
  readonly to: number;
  readonly covered: number;
  readonly address_base: string;
  readonly address_digits: number;
  readonly bytes_per_line: number;
  readonly group: number;
  readonly upper: boolean;
  readonly reversed_groups: boolean;
  readonly characters: string;
  readonly assumed: readonly string[];
  readonly extents: readonly number[];
  readonly holes: readonly number[];
  readonly names: readonly string[];
  readonly stated_length: number;
  readonly commands: readonly string[];
  readonly skipped_lines: number;
  readonly conflicts: readonly { at: number; wrote: string; digits: number }[];
};

/** One reading of a run of bytes, and the encodings that agree on it. */
export type Reading = { readonly encodings: readonly string[]; readonly text: string };

/** Every way a selection reads as text. `refused` names the encodings the
 *  bytes do not fit, which is worth saying and not worth showing. */
export type SelectionText = {
  readonly readings: readonly Reading[];
  readonly refused: readonly string[];
  readonly read: number;
  readonly all: boolean;
  /** Why the selection is not read as text, when some of its bytes cannot be
   *  made: `readings` and `refused` are then empty. See `Unreadable`. */
  readonly unreadable?: string;
};

/** Typed text turned back into bytes, or the character that stopped it. */
export type TextEncoded = { readonly bytes: readonly number[]; readonly refused: string };

export type NeedleKind = "hex" | "text" | "regex";

/** Everything a search needs to know, which is everything the bar holds. */
export type Query = {
  readonly kind: NeedleKind;
  readonly text: string;
  /** Text only: match letters in either case. */
  readonly fold: boolean;
  readonly backward: boolean;
};

/** What one window of a search found. Offsets are bytes. */
export type SearchStep =
  | { readonly step: "found"; readonly at: number; readonly len: number }
  | { readonly step: "more"; readonly resume: number }
  | { readonly step: "end" };

/** What one other field decided about this one. `points` is the other way
 *  round: this field holds an offset, and that is where it points. */
export type Origin = {
  readonly role: "length" | "count" | "type" | "position" | "value" | "name" | "width" | "condition" | "points";
  /** The field as the reader would name it: `len`, or `tensors[3].offset`, or
   *  `meta_data.data_page_offset` in a Parquet footer. */
  readonly label: string;
  /** The same field named by every step the file stores on the way to it,
   *  `fields[id = 3].value.fields[7].value`, where an encoding's own lists and
   *  entries make that differ from `label`. Null otherwise. */
  readonly stored: string | null;
  /** Where it is, so the reader can go there. Empty for a `points` entry. */
  readonly path: number[];
  /** What it says, in brief. Empty when it could not be read. */
  readonly value: string;
  /** For `points`: the bit this field's value points at. */
  readonly target_bits: number | null;
};

/**
 * A field that holds the same bytes as the one asked about, because the format
 * writes them twice, and how the two compare. A Proxmark3 dump has a card's SAK
 * in `Card.SAK` and in block 0 of its memory.
 *
 * Nothing is wrong where they differ, and neither of the two decided the other,
 * so these are not `Origin`s and draw no arrow.
 */
export type FieldCopy = {
  readonly state: "same" | "differs" | "differs_as_usual" | "not_compared";
  /** For `not_compared`: why, usually naming the field that could not be read.
   *  For `differs_as_usual`, which has no mark: that the difference is usual. */
  readonly why?: string;
  /** `Card.SAK`, or `sectors[0].manufacturer.sak`. */
  readonly name: string;
  /** Which bytes of the JSON value these are, when not all: `byte 4 of 4`. */
  readonly part?: string;
  /** Whether this is the JSON's value rather than the memory's. */
  readonly in_json: boolean;
  /** Empty for a field outside this tab, which has `in_file` instead. */
  readonly path: number[];
  /** The bits of the file it is written in: the start, and the end. */
  readonly in_file?: readonly [number, number];
  /** Its bytes, written as the field asked about writes its own value:
   *  `0x0004`, or `04 00` beside a run of bytes. Empty when it has none. */
  readonly value: string;
  /** The bytes it was compared with, when the field asked about does not show
   *  just those: a part of a JSON value, or a structure. */
  readonly compared?: string;
};

/**
 * What a field checks, when it is a checksum rather than a number the format
 * uses for something.
 *
 * The core answers this from the template, so a view never has to recognise a
 * format to know that a field is a sum or what it covers. Nothing is read to
 * answer it: `over` and `unpacked_from` are where the bytes are, not the bytes,
 * and taking the sum is `runCheck`.
 *
 * Exactly one of `over` and `unpacked_from` is set. `over` is the run summed.
 * `unpacked_from` is the compressed run whose *contents* are summed, for a sum
 * over bytes that are nowhere in the file: a ZIP entry's CRC-32 is of the file,
 * not of the deflate stream, and the stream is the nearest thing there is to
 * point at. `place` says which bytes either one is an address in, and only a
 * null `place` is an address a reader can be sent to in this tab.
 */
export type FieldCheck = {
  /** What to call it. `crc16` covers two different sixteen-bit sums; which
   *  polynomial a format chose is not something an interface can act on. */
  readonly algorithm: "crc32" | "crc16" | "sum8" | "sum" | "sha1" | "adler32";
  /** Which bytes `over`, `unpacked_from` and `blanked` are addresses in. Null
   *  for this tab's own. `outside` for the document this tab's stream is in,
   *  which for a 7z header unpacked in a tab is the archive. `around`
   *  for a stream between that document and this tab: this tab's stream is in
   *  it. `joined` and `unpacked` for a stream inside this tab. */
  readonly place: "outside" | "around" | "joined" | "unpacked" | null;
  /** `[offset, length]` in bytes, when the summed bytes are a run of the file
   *  or of a stream. */
  readonly over: readonly [number, number] | null;
  /** `[offset, length]` in bytes of the compressed run, when they are not. */
  readonly unpacked_from: readonly [number, number] | null;
  /** What the codec of that run does, so the run can be called compressed,
   *  scrambled or encoded. Null when the sum is over the file. */
  readonly unpacked_kind?: CodecKind | null;
  /** How many bytes the sum is over, so a view can decide whether to run the
   *  check unasked. Real when `covered_exact` is true; otherwise a stand-in,
   *  which a view must not print as the covered count. See `covered_exact`. */
  readonly covered_bytes: number;
  /** Whether `covered_bytes` is really how many bytes the sum covers. False
   *  only where nothing but a decoder knows the true count and none has run
   *  yet: an unpacked run with no declared length, such as a 7z stream whose
   *  own header carries none, or one member of a run (`unpacked_member`)
   *  before its stream has been opened for some other reason. Once it has,
   *  asking again finds the true count waiting and this turns true. */
  readonly covered_exact: boolean;
  /** Whether the sum is over one member's share of an unpacked run — an xz
   *  block's own check — rather than the whole of what the run unpacks to.
   *  False for every other check, including a whole ZIP entry's CRC-32. */
  readonly unpacked_member: boolean;
  /** Whether `over` is data a container keeps as it is: a ZIP entry of
   *  method 0. */
  readonly stored_data: boolean;
  /** `[offset, length, byte]`: the check field's own bytes, and what they are
   *  read as while the sum runs, for a format that seals a record the checksum
   *  sits inside. A tar header is summed with its checksum read as spaces, so
   *  a reader adding up those 512 bytes as they stand would get another
   *  number; the panel has to say so or the arithmetic looks wrong. Null for
   *  every check that sums the bytes as they are. */
  readonly blanked: readonly [number, number, number] | null;
};

/**
 * The moment a field means, once the epoch the template declares has been
 * applied to the number in it.
 *
 * The core answers this, so a view never has to recognise a format to know that
 * four bytes are a date or which epoch they count from. It used to be about
 * eight cases written out in the inspector, keyed on the template's name and
 * the field's; every other timestamp in every other format showed as an
 * integer.
 *
 * The stored number is not in here. It stays on the value row above, which is
 * the point: this is what the number means, not a replacement for it.
 */
export type FieldTime = {
  /** `at` is a moment. `leap` is a moment inside a leap second, second 60 of
   *  a minute, which a CDF_TIME_TT2000 can hold and a Unix count cannot.
   *  `unset` is the value this format writes when it has no time to record,
   *  which gzip's `mtime` of 0 is: not the first second of 1970. `impossible`
   *  is a number that names no moment at all, either a year outside 1 to 9999
   *  or a packed date that is not a date. */
  readonly state: "at" | "leap" | "unset" | "impossible";
  /** Seconds from 1970-01-01T00:00:00Z, negative before it. Only for `at` and
   *  `leap`; for `leap` it is second 59 of the minute, and the moment is the
   *  second after it. */
  readonly unix_seconds: number | null;
  /** The sub-second part in nanoseconds, 0 to 999,999,999 and never negative,
   *  so the pair reads as one number whichever side of 1970 it falls. Only for
   *  `at` and `leap`. */
  readonly nanos: number | null;
  /** What has to be shown beside a moment that is right as far as it goes, or
   *  null. Only a count on a clock with leap seconds has one: past the last
   *  day the table of leap seconds vouches for, or before 1972, when UTC had
   *  none and the conversion is the NASA CDF library's. */
  readonly note: "past_leap_second_table" | "before_leap_seconds" | null;
  /** The first day the leap-second table does not vouch for, as seconds from
   *  1970-01-01T00:00:00Z. Only with `past_leap_second_table`. */
  readonly leap_table_expires: number | null;
  /** For `local` and `unknown` the seconds above are the digits the file wrote
   *  laid on the UTC line. Print them as they are and say which this was: a
   *  ZIP's MS-DOS time records no zone, and shifting it into the reader's own
   *  would be inventing one. */
  readonly zone: "utc" | "local" | "unknown";
  /** The smallest step the field can express, in nanoseconds, which is how many
   *  decimal places of a second are worth printing: 1e9 for a field counting
   *  seconds, 1e3 for a journal's microseconds, 100 for a FILETIME. Showing
   *  `.000000` on a field that counts seconds invents precision. */
  readonly step_nanos: number;
};

/**
 * What came of taking a checksum. Both forms are printed to the algorithm's own
 * width, so they compare as strings and line up on screen: `0x2cab616f` for a
 * CRC-32, `0x1f` for a sum-8, forty characters for a SHA-1.
 *
 * There is no third state here. A check that cannot be made never comes back as
 * a mismatch: bytes still arriving are `pending`, and a run too large or a
 * stream that will not unpack is an error carrying the reason.
 */
export type Verdict = {
  readonly computed: string;
  readonly stored: string;
  readonly ok: boolean;
};

/**
 * One relationship behind a field's shape, written out. `origins` says which
 * fields decided a length; this says what was done with them, so a reader can
 * check the number instead of taking it.
 *
 * The core writes both forms. Nothing here parses or rearranges them: the UI
 * never infers a relationship of its own.
 */
export type Relation = {
  readonly role: "length" | "count" | "type" | "value" | "name" | "width" | "position" | "condition";
  /** The expression as the template writes it: `header_size - sizeof(header_size)`,
   *  with a field reached through an encoding's own steps named as `label` names it. */
  readonly written: string;
  /** The expression exactly as the template writes it, where that differs from
   *  `written`. Null otherwise. */
  readonly template: string | null;
  /** The same with every field's value in its place: `4 - 1`. */
  readonly substituted: string;
  /** What it comes to. */
  readonly result: string;
};

/**
 * How a field came to be where it is, and how long it turned out to be: one
 * word for each question, answered for every field.
 *
 * `origins` answers with fields, and only for the fields another field decided
 * something about, which is a small minority. This answers for all of them, so
 * a panel can say why a plain `u32` is where it is instead of showing an empty
 * list. Which *field* settled it, where one did, is still `origins`.
 *
 * `unknown` means the core does not recognise the shape. It is a real answer
 * and the view says nothing at all for it: a reason invented to fill the line
 * would read exactly like a reason the file gave.
 */
/**
 * The run a field of a joined stream starts in: a PDB page, or a BGZF block's
 * compressed run. See `Doc.partOf`.
 */
export type JoinedPart = {
  /** Which run, from 0 in the order the stream goes, and how many there are. */
  readonly index: number;
  readonly parts: number;
  /** The run as a field to go to, and as a reader names it: `pages[12]`,
   *  `blocks[3].compressed`. */
  readonly path: readonly number[];
  readonly label: string;
  /** The run named by every step the file stores on the way to it, where that
   *  differs from `label`. Null otherwise. See `Origin.stored`. */
  readonly stored: string | null;
  /** The field's first byte inside what the run gives, and how much that is. */
  readonly in_part: number;
  readonly part_len: number;
  /** Where the run starts, in bits of the space it is in: 0 is the file. */
  readonly run_offset_bits: number;
  readonly run_space: number;
  /** True when the run was unpacked to give its bytes. */
  readonly packed: boolean;
  /** What the run's codec does, for a packed run whose codec is known, so
   *  that a hex string's bytes read as decoded and a BGZF block's as
   *  unpacked. Null for a stored run. */
  readonly codec_kind: CodecKind | null;
  /** For a BGZF block, the byte's virtual offset in halves: where the block
   *  starts in the file, and the byte in what it unpacks to. */
  readonly block_offset: number | null;
  readonly in_block: number | null;
};

export type Shape = {
  /** `root` the whole file; `first` the first field of what holds it; `follows`
   *  after the field before it; `element` one element of a run; `pointer` a
   *  table of offsets placed it; `chain` the element before it named it;
   *  `gathered` a descriptor the template walked to, somewhere else in the
   *  file, placed it; `address` an address the file gave; `trace` where a
   *  decoder had got to; `stream` the front of what a compressed run unpacked
   *  to; `stitched` the front of a stream joined from several runs;
   *  `overlap` one of several readings of the same bytes, as a field of a
   *  union is. */
  readonly placed:
    | "root"
    | "first"
    | "follows"
    | "element"
    | "pointer"
    | "chain"
    | "gathered"
    | "address"
    | "trace"
    | "stream"
    | "stitched"
    | "overlap"
    | "unknown";
  /** `type` the type's own width, which the type's name already carries and
   *  which the panel therefore says nothing about; `fixed` a length the format
   *  fixes that the type does not carry, such as 116 bytes of `ascii[]`;
   *  `expression` worked out from the file;
   *  `terminated` ends at a terminator; `remaining` fills what is left of its
   *  container; `children` as long as the fields inside it; `scattered` a list
   *  whose elements are wherever its offsets point; `count` as many elements
   *  as a count says; `encoded` its own bytes say where it ends; `trace` as
   *  much as the decoder read; `table` a code-length table in this file gave
   *  the width; `nothing` no bytes of its own. */
  readonly sized:
    | "type"
    | "fixed"
    | "expression"
    | "terminated"
    | "remaining"
    | "children"
    | "scattered"
    | "count"
    | "encoded"
    | "trace"
    | "table"
    | "nothing"
    | "unknown";
};

/** One field of a subtree, as much of it as an arrow needs. No value: what a
 *  field says is the expensive half of reading it, and nothing a graph draws
 *  shows it. */
export type GraphNode = {
  readonly path: number[];
  readonly name: string;
  /** The resolved type said coarsely, to group or colour by: `u8`, `u16`,
   *  `i32`, `uint`, `varint`, `f16`, `bf16`, `f32`, `f64`, `f80`, `f8`,
   *  `fixed`, `digits`, `magic`, `bytes`, `str`, `enum`, `flags`, `computed`,
   *  `insn`, `json`, `struct`, `array`, `repeat`, `pointers`, `chain`, `at`,
   *  `stream`, `trace`, `switch`, `named`. The core decides these; nothing
   *  here should read a type name and work out its own. */
  readonly kind: string;
  readonly offset_bits: number;
  readonly size_bits: number;
  /** Index into the node list, or -1 for the node the graph was asked for. */
  readonly parent: number;
  readonly child_count: number;
  /** True when this node has children the walk stopped short of. */
  readonly truncated: boolean;
};

/** One field deciding something about another. The arrow runs the way a reader
 *  follows it: from the field that decided to the field it decided about. */
export type GraphEdge = {
  /** Index into the node list: the field that decided. */
  readonly from: number;
  /** Index into the node list: the field it decided about. */
  readonly to: number;
  readonly role: "length" | "count" | "type" | "position" | "value" | "name" | "width" | "condition" | "points";
};

/**
 * A subtree of fields and what they decide about each other. `origins` answers
 * for one field at a time, which is what a panel showing one row needs; this
 * answers for all of them at once, which is what a picture of the format needs.
 *
 * Every edge joins two nodes of this list. One whose far end fell outside the
 * subtree or past the cap is dropped rather than left hanging.
 */
export type FieldGraph = {
  readonly nodes: GraphNode[];
  readonly edges: GraphEdge[];
  /** How many nodes under the one asked about were left out, as far as is
   *  known. A run whose count would take a walk of the whole file to settle
   *  contributes what the walk reached, so this is a floor rather than a
   *  total. */
  readonly omitted: number;
};

/** What a diagram box stands for: a structure and its fields, a block of
 *  worked-out fields, or a choice and its cases. */
export type DiagramBoxKind = "seq" | "instances" | "switch";

/** One row of a diagram box: one field of a type, or one case of a switch. */
export type DiagramRow = {
  readonly name: string;
  /** The type as the listing's type column writes it. */
  readonly type_text: string;
  /** How long the field runs (`4 bytes`), or the expression that decides it
   *  (`len bytes`). Empty when only reading a file settles it. */
  readonly size_text: string;
  /** Where it starts inside its own type (`0x4`), or the address it reads its
   *  contents at. Empty when the template fixes neither. */
  readonly pos_text: string;
  /** True when the field holds a list of elements, whichever way `type_text`
   *  writes it. Read past a size, a name, a condition and an address, and not
   *  into a compressed stream, whose row is the stream. */
  readonly list: boolean;
  /** The word the listing gives a field of this type, so the same field is the
   *  same colour in both. Pass it to `fieldClass`. */
  readonly kind: string;
  /** For a case whose key the tag's enum names, the key as a number in the
   *  enum's base (`0x68`); `name` is then the enum's name (`BINGET`). Empty
   *  otherwise. Absent from hand-made fixtures. */
  readonly key_num?: string;
  /** True for a case whose key reads the same as the type it picks
   *  (`'IHDR'` reads an `IHDR`), which a view writes once. */
  readonly same?: boolean;
};

/** Cases of a switch drawn as one row: the ones that read the same type, or
 *  set the same number. */
export type CaseGroup = {
  /** The cases, as rows of the box, in template order. */
  readonly rows: number[];
  /** Their keys as the row writes them, runs of three or more as a range
   *  (`'10CH' to '99CH'`). */
  readonly keys: string[];
  /** In step with `keys`: the number beside each key that is an enum's name
   *  (`0x80 to 0x8f` for a range), else empty. Absent from older fixtures. */
  readonly nums?: string[];
  /** What they read: a type's name, or `= 10 to 99` for a lookup. */
  readonly value: string;
};

/**
 * How a switch box draws its cases.
 *
 * - `whole`: every case on a row of its own (8 rows or fewer).
 * - `lookup`: every case sets a number; one row per value, in `groups`.
 * - `groups`: many cases read one type; one row per type, in `groups`.
 * - `focus`: the cases in `inline` are drawn, the rest are in the case list.
 */
export type SwitchForm = "whole" | "lookup" | "groups" | "focus";

export type SwitchInfo = {
  readonly form: SwitchForm;
  /** What the switch reads, written out (`code`). */
  readonly tag: string;
  /** The whole title when the box's name is a shortened one, else empty. */
  readonly full_title: string;
  readonly groups: CaseGroup[];
  /** The rows drawn on rows of their own, in template order, the default
   *  last. */
  readonly inline: number[];
  /** Values of the tag's enum that no case names, as `[name, number]`: they
   *  take the default. */
  readonly unnamed: [string, string][];
  /** Per row, the default included: a number shared by the rows that read
   *  exactly the same type. Two types with one name and different fields
   *  have different numbers. Absent from older fixtures. */
  readonly type_ids?: number[];
};

/** One type of the format, and its fields. */
export type DiagramBox = {
  /** What the type is called: the structure's own name in the template
   *  (`IHDR`, `Chunk`), or what a switch reads (`switch on class`). */
  readonly name: string;
  /** Where the walk first reached it (`png.chunks.data.'IHDR'`). A type read in
   *  nine places has one box and this is the first of the nine ways to it. */
  readonly path: string;
  /** What tells this type from every other. `diagramCensus` counts the open
   *  file's nodes by the same key, so a count found there belongs to this box
   *  and to no other. */
  readonly key: string;
  readonly kind: DiagramBoxKind;
  /** The type this one was written inside, for a box the template gave no name
   *  of its own (`Header.entry`). Absent for a named type. */
  readonly parent?: string;
  readonly rows: DiagramRow[];
  /** How a switch box draws its cases. Absent for every other box, and from
   *  hand-made fixtures, which draw every case. */
  readonly switch?: SwitchInfo;
};

/** One connection, drawn the way a reader follows it: from the row that
 *  decides to the row it decides about. */
export type DiagramEdge = {
  /** Box index and row index: where the edge leaves. */
  readonly from: readonly [number, number];
  /** Box index where it lands. */
  readonly to: number;
  /** Row index in that box. Absent for an edge to the box as a whole, which is
   *  what naming a type is. */
  readonly to_row?: number;
  readonly role: "length" | "count" | "type" | "position" | "value" | "name" | "width" | "condition" | "case";
  /** The expression the edge stands for, as the template writes it. Empty for a
   *  declaration rather than an expression. */
  readonly label: string;
};

/**
 * The format as boxes and arrows, read off the template rather than off a file.
 *
 * `graph` answers about one file: these are the fields it turned out to have.
 * This answers about the format: these are the types it declares. Nothing in it
 * depends on a file being open.
 */
/**
 * Which cases of the big switches `templateDiagram` draws, by switch box key:
 * the cases the open file holds, as `[row, count]`, and the ones the reader
 * added. A switch not listed draws its first few cases.
 */
export type DiagramOpen = {
  readonly found?: Record<string, [number, number][]>;
  readonly added?: Record<string, number[]>;
  /** The count has stopped, so a switch missing from `found` was not reached
   *  and draws only its default. */
  readonly counted?: boolean;
};

export type TemplateDiagram = {
  readonly types: DiagramBox[];
  readonly edges: DiagramEdge[];
  /** Named types of the template with no box here: the ones nothing reachable
   *  from the root refers to, the ones that are not structures, and the ones
   *  past the core's box cap. */
  readonly omitted: number;
};

/** How many of one diagram box the open file holds, and where the first is. */
export type BoxCount = {
  /** Matches `DiagramBox.key`. */
  readonly key: string;
  readonly count: number;
  /** Child indices from the root of the reading `space` names. */
  readonly first_path: number[];
  /** 0 is the file; anything else is an unpacked stream, whose offsets are not
   *  the file's. */
  readonly space: number;
};

/** The same for one row of one box: one field, over every node of that type. */
export type RowCount = {
  readonly key: string;
  readonly row: number;
  readonly count: number;
  readonly first_path: number[];
  readonly space: number;
};

/**
 * What the open file holds, against what the format can hold.
 *
 * `templateDiagram` draws the format, which is the same picture for every file
 * it opens. This says which of those boxes this particular file has and how
 * many, so a box the file has none of can be drawn quietly and one it has
 * twelve of can say so.
 */
export type DiagramCensus = {
  readonly boxes: BoxCount[];
  readonly rows: RowCount[];
  /** How many nodes the count has looked at so far. */
  readonly walked: number;
  /** Where the count has got to. See `CensusState`. */
  readonly state: CensusState;
};

/**
 * Where a count of the file has got to, and so what the caller does next.
 *
 * `done` is the only state whose counts are totals; in every other each count
 * is a floor, and a view showing one has to say so. `working` ran out of this
 * go and wants asking again straight away. `waiting` needs bytes that are on
 * their way, and the change their arrival makes is what asks again. `capped`
 * counted as many fields as it was allowed and asks again only with a higher
 * limit.
 */
export type CensusState = "done" | "working" | "waiting" | "capped";

/** One node of an HDF5 B-tree, of either version. */
export type TreeNode = {
  /** Where the node is in the template. Empty where the template does not
   *  place a node at the address the walk read it from, which no well-formed
   *  file does: such a box goes to its bytes and is not opened in the Listing,
   *  because there is no field there to open. */
  readonly path: readonly number[];
  /** Index into the node list, or -1 for the root. Every node but the root
   *  comes after its parent in the list. */
  readonly parent: number;
  /** `index` for a `TREE` node at any level or a version 2 `BTIN`, `links` for
   *  the symbol table node a version 1 group tree hangs below its bottom row,
   *  `leaf` for a version 2 `BTLF`. Only a version 1 group tree has `links`
   *  nodes: every other silhouette here stops at a row that points at things
   *  which are not nodes. */
  readonly kind: "index" | "links" | "leaf";
  /** The four bytes written at `address`: `TREE`, `SNOD`, `BTIN` or `BTLF`. */
  readonly sign: string;
  /** Where the node starts in the file, in bytes. */
  readonly address: number;
  readonly size_bits: number;
  /** What the file wrote as this node's level, for a version 1 index node.
   *  Zero for a link table, which sits below the levels rather than on one. A
   *  version 2 node writes no level, so this is the header's depth less the
   *  rows walked to reach it: level 0 is the bottom row in both versions. */
  readonly level: number;
  /** Rows below the root of this tree, counted by the walk. */
  readonly depth: number;
  /** The file's own `entries_used`, `symbol_count`, or version 2 record count,
   *  with no denominator: the bound HDF5 puts on these is not settled here, and
   *  a fraction whose bottom half was guessed is worse than a count. A version
   *  2 internal node points at one more child than it holds records, because a
   *  record sits between every two children. */
  readonly entries: number;
  /** The ends of the node's key range, or empty where the walk could not
   *  settle both, and empty throughout a version 2 group tree, whose records
   *  hold the hash of a name rather than the name. Link names for a version 1
   *  group tree; for a chunk tree of either version, the comma-separated
   *  numbers of a chunk's offset inside the dataset. */
  readonly first_key: string;
  readonly last_key: string;
  /** True when children of this node were not reached, so its count stands and
   *  its range does not. */
  readonly truncated: boolean;
  /** Where the node's first entry starts, in bits from the node's own address,
   *  and how many bits one entry takes. Every kind of node here writes its
   *  entries at a fixed stride, so the two numbers place all `entries` of them
   *  without a list: entry `i` is at `address * 8 + first_entry_bits + i *
   *  entry_bits`. Both zero where the walk could not settle the stride, which
   *  is the one case a view must not divide the node up. */
  readonly first_entry_bits: number;
  readonly entry_bits: number;
};

/**
 * One HDF5 B-tree, walked into the shape it has in the file.
 *
 * Which tree is decided by the core from the path handed in: the tree the
 * cursor is inside, else the tree the object header it is inside names, else
 * the root group's, else the first tree under the root group.
 */
export type Tree = {
  /** `group` for a tree indexing a group's links, `chunk` for one indexing a
   *  dataset's chunks, `other` for a version 2 tree indexing neither. */
  readonly job: "group" | "chunk" | "other";
  /** 1 or 2: which of the two structures this is. The silhouettes differ, so
   *  the captions do. */
  readonly version: number;
  /** The record type byte a version 2 header writes, and the name the HDF5
   *  specification gives it. Zero and empty for a version 1 tree. */
  readonly record_type: number;
  readonly record_type_name: string;
  /** How far the walk got with the records: `read` where what a record holds is
   *  known, `unread` where the specification names the type and the core does
   *  not read it, `unknown` where no version of the specification names it. The
   *  shape is drawn for all three, because it depends only on the record size;
   *  a shape drawn over records nobody read has to say so. */
  readonly records: "read" | "unread" | "unknown";
  /** How many records the tree holds in all, from the version 2 header's own
   *  field. Zero for a version 1 tree. Not the sum of the nodes' counts: a
   *  version 2 internal node holds records the leaves under it do not repeat,
   *  so summing the bottom row would print a total the file disagrees with, and
   *  this stands when the walk was capped. */
  readonly records_total: number;
  readonly nodes: readonly TreeNode[];
  /** Children that exist and were not walked, as far as the walk knows. */
  readonly omitted: number;
  /** How many numbers one chunk key holds. Zero for a group tree and for a tree
   *  whose records were not read. */
  readonly coords: number;
  /** True where the last of those numbers is the always-zero offset within an
   *  element, which a version 1 chunk key ends with and a version 2 record does
   *  not. Without it a reader counting the numbers in `950, 950, 0` gets a rank
   *  one too high. */
  readonly coords_pad: boolean;
};

/** What a type permits, beyond what this file's bytes happen to say. */
/** One row of a cross-reference stream, already decoded. `offset` is a real
 *  place in the file for an in-use row and -1 for every other kind. */
/** One object inside an object stream. Its offset is inside the decompressed
 *  bytes, so there is nowhere in the file to go to. */
export type ObjStmObject = {
  readonly number: number;
  /** How long the object is in the decompressed bytes. */
  readonly len: number;
  /** The object as written, cut at the limit the core keeps. */
  readonly text: string;
  readonly cut: boolean;
};

/** One column of a row that was put back together from the pages it spilled
 *  onto. `at` counts in the joined row, not in the file: a column can cross a
 *  page break, so there is no single file offset for it. */
export type SqliteColumn = {
  /** What SQLite calls the type: `i32`, `text, 8189 bytes`, `null`. */
  readonly type: string;
  readonly value: string;
  readonly value_kind: string;
  readonly at: number;
  readonly len: number;
};

/** One filter undone on the way back to a chunk's elements. */
export type ChunkStep = {
  readonly filter: string;
  readonly in_bytes: number;
  readonly out_bytes: number;
  /** True when this chunk's own mask said the filter was not applied to it. */
  readonly skipped: boolean;
};

/** One step of reading a Parquet page: the codec, a list of levels, or the
 *  encoding its values are in. */
export type PageStep = {
  readonly what: string;
  readonly in_bytes: number;
  /** Zero for a step that produced values rather than bytes; its note says
   *  how many. */
  readonly out_bytes: number;
  readonly note: string;
  /** True when the page never went through this step: a DATA_PAGE_V2 whose
   *  is_compressed is false still names its column's codec. */
  readonly skipped: boolean;
};

/** One object of an HDF5 file, as the contents list reads it. */
export type ContentObject = {
  readonly path: readonly number[];
  /** The path it goes by inside the file: `/obs/n_genes`. */
  readonly name: string;
  readonly group: boolean;
  /** What the file calls it, where it says: `dataframe`, `csr_matrix`. */
  readonly encoding: string;
  readonly shape: readonly number[];
  /** What one element is. */
  readonly element: string;
  /** Which of the four ways its bytes are kept: "contiguous", "compact",
   *  "chunked", "external" (in other files), or nothing at all for a group. */
  readonly storage: string;
  /** How many bytes, where they are in one run. */
  readonly bytes: number;
  /** The chunk it is kept in, where it is kept in chunks. */
  readonly chunk_dims: readonly number[];
  /** The filters its chunks were written through, in that order. */
  readonly filters: readonly string[];
  /** How many files its values are in, where its storage is "external", and
   *  the names of the first 16. */
  readonly external_count: number;
  readonly external_files: readonly string[];
  /** Where its object header is. */
  readonly address: number;
};

/** What an HDF5 file holds, and what kind of file it is. */
export type Contents = {
  readonly objects: readonly ContentObject[];
  readonly total: number;
  /** Whether it is an AnnData object, and what the root group calls itself. */
  readonly anndata: boolean;
  readonly encoding: string;
  readonly rows: number;
  readonly columns: number;
};

/** One member of a C++ class, as a ROOT file's own description of that class
 *  gives it. A base class is a member of the list too, marked as one. */
export type RootMember = {
  readonly name: string;
  /** The C++ type as the file spells it: `double`, `TObjArray`. */
  readonly type_name: string;
  /** ROOT's type code, which says how the member is written. */
  readonly code: number;
  readonly size: number;
  /** The dimensions of a fixed array, empty for a single value. */
  readonly dims: readonly number[];
  readonly base: boolean;
  readonly comment: string;
};

export type RootClass = {
  readonly name: string;
  readonly version: number;
  readonly checksum: number;
  readonly members: readonly RootMember[];
};

/** One basket: a record the directory never lists, reached only through a
 *  branch's fBasketSeek. No field places it, so a row for one has bytes to go
 *  to and nothing to open. */
export type RootBasket = {
  readonly address: number;
  readonly bytes: number;
  readonly first_entry: number;
  readonly entries: number;
};

export type RootLeaf = {
  readonly name: string;
  readonly class: string;
  readonly len: number;
  readonly width: number;
  readonly unsigned: boolean;
  /** The leaf that counts this one, empty where the count is fixed. */
  readonly counted_by: string;
};

export type RootBranch = {
  readonly name: string;
  readonly title: string;
  readonly class: string;
  readonly depth: number;
  readonly entries: number;
  readonly total_bytes: number;
  readonly zip_bytes: number;
  readonly basket_total: number;
  /** One value's width in bytes and how many an entry holds, both zero where
   *  the values are not read. */
  readonly width: number;
  readonly per_entry: number;
  readonly floating: boolean;
  readonly unsigned: boolean;
  /** Why the values are not read, empty where they are. */
  readonly unread: string;
  readonly leaves: readonly RootLeaf[];
  readonly baskets: readonly RootBasket[];
};

export type RootTree = {
  readonly path: readonly number[];
  readonly name: string;
  readonly title: string;
  readonly entries: number;
  readonly address: number;
  readonly branches: readonly RootBranch[];
  readonly branch_total: number;
  readonly trouble: string;
};

export type RootContents = {
  readonly classes: readonly RootClass[];
  readonly schema_path: readonly number[];
  readonly trees: readonly RootTree[];
  readonly tree_total: number;
  readonly trouble: string;
};

export type ElfContents = {
  readonly sections: readonly {
    readonly path: readonly number[];
    readonly name: string;
    readonly kind: number;
    readonly address: number;
    readonly offset: number;
    readonly size: number;
  }[];
  readonly symbols: readonly {
    readonly path: readonly number[];
    readonly source_bits: number;
    readonly name: string;
    readonly kind: number;
    readonly section: number;
    readonly value: number;
    readonly size: number;
  }[];
  readonly symbol_total: number;
};

export type IsoVolume = {
  readonly descriptor_path: readonly number[];
  readonly volume: string;
  readonly joliet: boolean;
  readonly block_size: number;
  readonly blocks: number;
  readonly root_extent: number;
  readonly root_size: number;
  readonly root_source_bits: number;
};

export type IsoDirectory = {
  readonly entries: readonly {
    readonly name: string;
    readonly directory: boolean;
    readonly extent: number;
    readonly size: number;
    readonly source_bits: number;
    readonly extents: number;
    readonly multi_extent: boolean;
  }[];
  readonly total: number;
};

export type XrefRow = {
  readonly object: number;
  readonly kind: string;
  /** The type number the row held: 0, 1, 2, or whatever an undefined type
   *  wrote. `kind` is the same word for every undefined one. */
  readonly type_raw: number;
  readonly offset: number;
  readonly second: number;
  readonly third: number;
};

/** What a type knows beyond its value, one shape per panel. `kind` says which,
 *  and each shape carries only its own panel's fields, so a panel that is
 *  handed a `ChunkInfo` cannot read a tile's. */
export type TypeInfo =
  | MagicInfo
  | EnumInfo
  | FlagsInfo
  | FloatInfo
  | FixedInfo
  | QuantInfo
  | XrefInfo
  | ObjStmInfo
  | SqliteRowInfo
  | ChunkInfo
  | VectorInfo
  | GribInfo
  | PageInfo
  | SamplesInfo
  | TileInfo
  | BufrInfo
  | { readonly kind: "plain" };

/** What the format requires, and what is there. */
export type MagicInfo = {
  readonly kind: "magic";
  readonly expected: readonly number[];
  readonly actual: readonly number[];
};

export type EnumInfo = {
  readonly kind: "enum";
  /** The type's own name. */
  readonly name: string;
  /** Every value it names, and the one in the file. */
  readonly cases: readonly { readonly value: number; readonly name: string }[];
  readonly current: number;
  /** What the value in the file is called, where the name comes from a
   *  counted run of values rather than from `cases`. Empty when it has none. */
  readonly named: string;
  readonly hex: boolean;
};

export type FlagsInfo = {
  readonly kind: "flags";
  readonly name: string;
  readonly current: number;
  /** One entry per bit of the field, from bit 0 up. */
  readonly bits: readonly { readonly bit: number; readonly name: string | null; readonly set: boolean }[];
};

/** Which layout a float is, how wide, and its bits in value order in hex. */
export type FloatInfo = {
  readonly kind: "float";
  readonly format: string;
  readonly width: number;
  readonly pattern: string;
};

/** A fixed-point number: how wide, how many of the low bits are below the
 *  binary point, whether it is two's complement, and its bits in hex. */
export type FixedInfo = {
  readonly kind: "fixed";
  readonly bits: number;
  readonly frac: number;
  readonly signed: boolean;
  readonly pattern: string;
};

export type QuantInfo = {
  readonly kind: "quant";
  /** The block layout, and how many bits one weight is worth. */
  readonly name: string;
  readonly width: number;
  /** The block's shared scale, and what it pairs with it, named as the file
   *  names it. `second_name` is empty where the layout has no second. */
  readonly scale: number;
  readonly second_name: string;
  readonly second: number;
  /** Whether that second number is taken away rather than added, and whether
   *  it is multiplied by the group's own minimum first. */
  readonly second_subtract: boolean;
  readonly second_per_group: boolean;
  /** Where the block starts, so a weight's bits can be found from the offset
   *  it carries. */
  readonly block_bits: number;
  /** The scale the block keeps for each run of weights, where it keeps them,
   *  and how many weights one run covers. Empty for a block with one scale
   *  for all of them. */
  readonly groups: readonly QuantGroup[];
  readonly group_weights: number;
  /** Taken off the packed value to get the stored one, and whether that value
   *  is read signed instead of biased. */
  readonly bias: number;
  readonly signed: boolean;
  /** Every weight the block stands for, in the order the tensor reads them,
   *  and which one the cursor is inside (-1 for none). */
  readonly weights: readonly QuantWeight[];
  readonly at: number;
};

export type XrefInfo = {
  readonly kind: "xref";
  /** The widths from `/W`, and the PNG predictor where there was one (-1
   *  where there was not). */
  readonly widths: readonly number[];
  readonly predictor: number;
  /** How many bytes the rows are in the file, and how many once decompressed. */
  readonly packed: number;
  readonly decoded: number;
  /** How many rows of each kind, over the whole table rather than over the
   *  ones listed. */
  readonly free: number;
  readonly in_file: number;
  readonly in_stream: number;
  readonly unknown: number;
  /** The rows, and how many there are altogether. */
  readonly rows: readonly XrefRow[];
  readonly total: number;
  /** Why there are no rows, where there are none. Empty otherwise. */
  readonly problem: string;
};

export type ObjStmInfo = {
  readonly kind: "objstm";
  /** How many bytes the objects are in the file, and how many once
   *  decompressed. */
  readonly packed: number;
  readonly decoded: number;
  /** The object stream this one continues, or -1 where it continues none. */
  readonly extends: number;
  /** The objects, and how many there are altogether. */
  readonly objects: readonly ObjStmObject[];
  readonly total: number;
  /** Why the stream would not open. Empty otherwise. */
  readonly problem: string;
};

export type SqliteRowInfo = {
  readonly kind: "sqliterow";
  /** How many bytes the row claims, how many were found, and how many of them
   *  stayed on the row's own page. A whole row has the first two equal. */
  readonly declared: number;
  readonly found: number;
  readonly on_page: number;
  /** The pages the rest of it is on, in chain order, and how many there are
   *  when that is more than the few listed. */
  readonly pages: readonly number[];
  readonly chain: number;
  /** The columns, and how many there are altogether. */
  readonly columns: readonly SqliteColumn[];
  readonly total_columns: number;
  readonly problem: string;
};

export type ChunkInfo = {
  readonly kind: "chunk";
  /** How many bytes it is in the file, and how many its elements came to once
   *  the filters were undone. */
  readonly packed: number;
  readonly decoded: number;
  /** Each filter, in the order it was undone. */
  readonly steps: readonly ChunkStep[];
  /** What one element is called, the first few of them, and how many there
   *  are altogether. */
  readonly element_type: string;
  readonly values: readonly string[];
  readonly total: number;
  readonly problem: string;
};

export type VectorInfo = {
  readonly kind: "vector";
  /** A GWF vector's `compress` field as written: the scheme in the low byte,
   *  and 256 added where a little-endian machine packed the words, which
   *  `little_endian` says again. */
  readonly compress: number;
  readonly little_endian: boolean;
  /** How many values `nData` says the vector holds. */
  readonly declared: number;
  /** How many bytes the packed run is in the file, and how many the values
   *  came to once unpacked. */
  readonly packed: number;
  readonly decoded: number;
  /** Each step, in the order it was done: `gzip`, `zero suppression`,
   *  `differencing`, `interleave`. */
  readonly steps: readonly VectorStep[];
  /** What one value is called, the first few, and how many came out. */
  readonly element_type: string;
  readonly values: readonly string[];
  readonly total: number;
  readonly problem: string;
};

export type GribInfo = {
  readonly kind: "grib";
  /** The data representation template, 0, 2 or 3, and for 3 whether the
   *  spatial differencing is first or second order. */
  readonly template: number;
  readonly spatial_order: number;
  /** R as the core writes it, and E and D: a value is (R + X × 2^E) / 10^D. */
  readonly reference: string;
  readonly binary_scale: number;
  readonly decimal_scale: number;
  /** The overall minimum of the differences, null without differencing. */
  readonly minimum: number | null;
  /** How many values section 5 says there are, and the bytes of section 7's
   *  data in the file. */
  readonly declared: number;
  readonly packed: number;
  /** Every step, in the order it was done. */
  readonly steps: readonly GribStep[];
  /** The first values, as the core writes them, and how many came out. */
  readonly values: readonly string[];
  readonly total: number;
  /** The value the cursor is on, null where it is not on one. */
  readonly at: GribValue | null;
  readonly problem: string;
};

/** One step of working out a GRIB message's values. `count` is how many
 *  numbers it was done to, which `what` already says. */
export type GribStep = {
  readonly label: string;
  readonly what: string;
  readonly count: number;
};

/** The GRIB value under the cursor. */
export type GribValue = {
  /** Where it is in the message's run of values, from 0. */
  readonly index: number;
  /** Which field it is: `values[index]`, `groups[group].values[position]`,
   *  or `first_values[index]`. */
  readonly place: "values" | "group" | "first";
  readonly group: number;
  readonly position: number;
  /** The number the field holds, for a group's value: only part of `packed`. */
  readonly written: number;
  /** What it is worth, and the whole packed integer X it came from. */
  readonly value: string;
  readonly packed: number;
};

/** One step of unpacking a GWF vector. */
export type VectorStep = {
  readonly what: string;
  readonly in_bytes: number;
  readonly out_bytes: number;
};

export type PageInfo = {
  readonly kind: "page";
  /** The column the page is a part of, by its path in the schema, and the unit
   *  and description the file gives it. Each is "" where the file has none. */
  readonly column: string;
  readonly unit: string;
  readonly description: string;
  /** The dimensions of the arrays in the column, `(3, 3)`, where each row is an
   *  array of two or more and the file gives them. "" otherwise. */
  readonly shape: string;
  /** How many bytes its payload is in the file, and how many its values came
   *  to once the codec was undone. */
  readonly packed: number;
  readonly decoded: number;
  /** Every step, in the order it was done. */
  readonly steps: readonly PageStep[];
  /** What one value is called, the first few of them, and how many there are
   *  altogether. `values` is empty where `rows` has them. */
  readonly element_type: string;
  readonly values: readonly string[];
  readonly total: number;
  /** The first rows, each as a list that can take several lines, for a column
   *  whose rows are lists, how many rows the page has entries of, and whether
   *  the first of them began in an earlier page. */
  readonly rows: readonly string[];
  readonly row_total: number;
  readonly row_continues: boolean;
  /** The first indices into the dictionary page, where the page holds those
   *  and the values are what they stand for. */
  readonly indices: readonly string[];
  readonly problem: string;
};

export type SamplesInfo = {
  readonly kind: "samples";
  /** A miniSEED record's encoding by name and number, and whether its data
   *  was laid out big-endian. */
  readonly encoding: string;
  readonly encoding_number: number;
  readonly big_endian: boolean;
  /** How many the header gives, and the bytes of data they come from. */
  readonly declared: number;
  readonly bytes: number;
  /** Whether the record is Steim, and the steps if it is. The constants are
   *  null otherwise; the first difference is null for a record with no
   *  samples. */
  readonly steim: boolean;
  readonly x0: number | null;
  readonly xn: number | null;
  readonly first_difference: number | null;
  /** What each frame held and gave (the first few hundred frames), how many
   *  frames were walked, and how many the data has room for. */
  readonly frames: readonly MseedFrame[];
  readonly frames_walked: number;
  readonly frames_in_record: number;
  /** The rule a gain-ranged encoding is decoded by, or empty. */
  readonly rule: string;
  /** The first few, the last, and how many were decoded. */
  readonly values: readonly string[];
  readonly last: string;
  readonly total: number;
  /** Whether the last sample equals the reverse integration constant, or null
   *  where there is no check to make. */
  readonly check: boolean | null;
  readonly problem: string;
};

export type TileInfo = {
  readonly kind: "tile";
  /** Which tile of a FITS compressed image, counted from 0 as its row is, and
   *  how many the image has. Zero tiles is an image whose header would not
   *  read, and nothing else is set. Null is more tiles than a 64-bit count
   *  holds: the header is invalid, the problem says so, and the tile is still
   *  described. */
  readonly index: number;
  readonly count: number | null;
  /** Where it starts, from 0 along each axis with axis 1 first; how many
   *  pixels along each; and the image's shape. */
  readonly start: readonly number[];
  readonly shape: readonly number[];
  readonly image_shape: readonly number[];
  /** ZCMPTYPE, and the column its bytes came from: COMPRESSED_DATA,
   *  GZIP_COMPRESSED_DATA, UNCOMPRESSED_DATA, or empty. */
  readonly algorithm: string;
  readonly column: string;
  /** Bytes in the heap, and bytes once decompressed. */
  readonly packed: number;
  readonly decoded: number;
  /** Every step, in the order it was done. */
  readonly steps: readonly PageStep[];
  /** The first pixels, how many were decoded, how many the tile has (null for
   *  more than a 64-bit count holds, from an invalid header), and what one
   *  pixel is. */
  readonly values: readonly string[];
  readonly total: number;
  readonly pixels: number | null;
  readonly element_type: string;
  readonly problem: string;
};

/** A BUFR message's section 4 read through the tables. */
export type BufrInfo = {
  readonly kind: "bufr";
  readonly edition: number;
  /** The tables version section 1 names, and the one that was used. */
  readonly master_table_version: number;
  readonly tables_version: number;
  readonly subsets: number;
  readonly compressed: boolean;
  readonly steps: readonly string[];
  /** Section 3's descriptors expanded through Table D, how deep each is, and
   *  how many there are altogether. */
  readonly descriptors: readonly BufrDescriptor[];
  readonly descriptors_total: number;
  /** Which subset the values are, counted from 0; where in that subset's
   *  values the list starts; and how many values the subset has. */
  readonly subset: number;
  readonly values: readonly BufrValue[];
  readonly values_start: number;
  readonly values_total: number;
  /** The value under the cursor, or null where the cursor is on none. */
  readonly cursor: BufrCursor | null;
  /** Why the reading stopped, where it did. Empty otherwise. */
  readonly problem: string;
};

export type BufrDescriptor = {
  readonly code: number;
  readonly depth: number;
  readonly name: string;
};

export type BufrValue = {
  readonly code: number;
  readonly role: "element" | "count" | "quality" | "associated" | "reference" | "local" | "characters" | "marker";
  readonly name: string;
  readonly text: string;
  readonly unit: string;
  readonly missing: boolean;
  /** The element an associated field, a marker, quality information or a new
   *  reference value is about, as its descriptor and name. Empty otherwise. */
  readonly about: string;
};

export type BufrCursor = {
  /** Its place in the listed values, or -1 where it is not among them. */
  readonly index: number;
  readonly value: BufrValue;
  /** Where its bits start, counted from section 4's first bit, and how wide
   *  the value is. */
  readonly bit: number;
  readonly width: number;
  readonly scale: number;
  readonly reference: number;
  readonly numeric: boolean;
  /** This subset's packed number, or null for text or a missing value. */
  readonly packed: number | null;
  /** A compressed value's smallest packed number and difference width. */
  readonly base: number | null;
  readonly increment_width: number | null;
  /** Every subset's value, the first few dozen; an empty string is missing. */
  readonly across: readonly string[];
};

/** One Steim frame: the differences its codes name, and how many samples they
 *  made. Frame 0's count includes the skipped first difference, which stands
 *  for sample 0, so the counts add up to sample numbers. */
export type MseedFrame = {
  readonly held: number;
  readonly used: number;
};

/** One run of weights inside a block that share a scale of their own. */
export type QuantGroup = {
  /** The scale as stored, after whatever bias the type takes off it. */
  readonly scale: number;
  /** The minimum taken off every weight in the run, or null where the type has
   *  none. */
  readonly min: number | null;
};

/** One weight of a block of packed weights. */
export type QuantWeight = {
  /** The stored integer, after whatever bias the layout takes off it. */
  readonly q: number;
  /** That integer through the block's scale: the number the model reads. */
  readonly value: number;
  /** The run holding its low bits, and the rest of the packed value where the
   *  layout keeps that somewhere else in the block. */
  readonly bits: QuantPart;
  readonly high: QuantPart | null;
};

/** One run of bits that makes up part of a packed weight. */
export type QuantPart = {
  /** The block field these bits are in, as the file names it: `qs`, `qh`. */
  readonly field: string;
  /** Where they are, counted in bits from the start of the block. */
  readonly bit: number;
  readonly width: number;
  /** Where they sit in the packed value: 0 for the low part. */
  readonly shift: number;
};

/** What one rule, or the editor itself, concluded about what produced a file. */
export type ToolMatch = {
  /** The database's own word: `packer`, `compiler`, `protector`. */
  readonly category: string;
  readonly name: string;
  readonly version: string | null;
  /** Free text written by the rule's author, shown as written. */
  readonly options: string | null;
  /** The signature file that answered, or `OWN_SOURCE` for the editor's own. */
  readonly source: string;
};

/**
 * What `source` says for an answer the editor worked out itself rather than
 * took from the signature database. Kept in step with `dosbasic::SOURCE` in
 * the core, so the dialog credits each answer to whatever actually found it.
 */
export const OWN_SOURCE = "qubero";

/**
 * The largest a .COM can be. It is loaded whole into one 64 KiB segment below
 * the stack, so anything bigger is not one, whatever its name says.
 */
const COM_LIMIT = 65280;

/**
 * How much of a DOS executable the signature rules get to look at.
 *
 * More than the 64 KiB an unknown format is identified from, because what says
 * which BASIC runtime one of these needs is at the end of the program rather
 * than the start, and so is the entry point of anything but a small one. A DOS
 * program cannot be much larger than this and still be one, and 1 MiB is 16
 * chunks against a cache of 512.
 */
const DOS_WINDOW = 1024 * 1024;

/** How much of the end of a file the patterns measured from there see. */
const SIGNATURE_TAIL = 4096;

export type WrittenRange = { readonly offset_bits: number; readonly size_bits: number };

/** What the file(1) rules made of a file the editor has no template for. */
export type Identification = {
  /** The rule's own sentence, values and all: `PNG image data, 1280 x 720`. */
  readonly message: string;
  /** Media type, or "" where the rule carries none. */
  readonly mime: string;
  /** Extensions the rule lists, alphabetical. */
  readonly ext: readonly string[];
  /** The matching rule's strength; higher beat it to the answer. */
  readonly strength: number;
  /** The rule file it came from. */
  readonly source: string;
};

/**
 * What to call a template built from a rule.
 *
 * One extension is the best name there is: `gif` says more than the `images`
 * rule file it came from. Several are no use, because the rules hand them over
 * as an unordered set, so "the first" is whichever way they fell: a Windows
 * executable would be called `com` as readily as `exe`. In that case the rule
 * file's own name is at least stable and is what the dialog says beside it.
 */
function signatureName(id: Identification): string {
  if (id.ext.length === 1) return id.ext[0] ?? id.source;
  if (id.source !== "") return id.source;
  return (id.mime.split("/").pop() ?? "").replace(/^x-/, "");
}

/**
 * What the core said to one question. A "working" answer to
 * `templateChildren` may carry `ready`: the children before the first one
 * that waits, which a listing can draw above a placeholder for the rest. It
 * is never a whole answer, so it is never under "ok". It is children
 * whatever `T` is, so that a reply that is not "ok" can be handed on as the
 * reply to another question.
 */
export type TemplateReply<T> =
  | { readonly status: "ok"; readonly node: T }
  /** Waiting on chunks of the file, which are already being read. From
   * `templateChildren`, when what waits is a pass reading its run a window at
   * a time, `ready` and `unpacking` are as for "working". */
  | { readonly status: "pending"; readonly reachedBytes: number; readonly ready?: readonly TemplateNode[]; readonly unpacking?: Unpacking }
  /** Still being worked out. `reachedBytes` is how far into the file the
   * reading has got. Asking again carries on from there. `unpacking`, from
   * `templateChildren`, is how far the pass the rest of the answer waits on
   * has got, when it waits on one. */
  | { readonly status: "working"; readonly reachedBytes: number; readonly ready?: readonly TemplateNode[]; readonly unpacking?: Unpacking }
  /** From `templateChildren`, `ready` is the children before one that cannot
   * be placed because a length or a type is in bytes a dump does not have,
   * and `state` says what kind of reason `message` is. */
  | { readonly status: "error"; readonly message: string; readonly ready?: readonly TemplateNode[]; readonly state?: UnreadState };

/**
 * One thing a decoder did: which bits of the compressed run it read, which
 * bytes of the unpacked stream that came to, and what it was doing.
 *
 * The same shape answers both directions. `mapOut` asks what made a byte of the
 * output; `mapIn` asks what a bit of the input was read as. Either range may be
 * empty: a header field produces no output, and a short match reads no input of
 * its own past the code that named it.
 */
export type MapStep = {
  readonly in_start: number;
  readonly in_end: number;
  readonly out_start: number;
  readonly out_end: number;
  readonly kind:
    | "literal"
    | "match"
    | "stored"
    | "pixel"
    | "block"
    | "header"
    | "table"
    | "end-of-block"
    | "opaque"
    | "filtered"
    | "dc"
    | "ac"
    | "zrl"
    | "eob"
    | "base64"
    | "hex"
    | "hex-unknown"
    | "ignored"
    | "missing";
  /** Which named field, for a header or a table step. */
  readonly field?: string;
  /** What that field said, or the byte a literal or a hex digit pair is; a
   *  JPEG DC difference or AC coefficient. */
  readonly value?: number;
  /** A match's length; a table repeat's count; a code length; a JPEG code's
   *  zigzag position. */
  readonly len?: number;
  /** A match's distance. */
  readonly dist?: number;
  /** Where in the file the run the step was read from starts: the run the
   *  stream was unpacked from, or the run of the step's part for a stream
   *  joined from several. `in_start` and `in_end` count from there. */
  readonly run_offset_bits: number;
  /** False when the run is inside another stream rather than in the file, so
   *  `run_offset_bits` counts in that stream: a PNG's zlib stream inside the
   *  IDAT chunks' joined data. Only `mapOutAny` returns such a step. */
  readonly in_file?: boolean;
};

/**
 * Where a JPEG scan's bits went, read off its trace in one pass. The blocks
 * are parallel arrays in coding order, since a photograph has hundreds of
 * thousands of them. Bit positions count in the space the scan is read in.
 * See `Editor.jpeg_scan`.
 */
export type JpegScan = {
  readonly run_offset_bits: number;
  readonly run_bits: number;
  readonly width: number;
  readonly height: number;
  readonly mcus_across: number;
  readonly mcus_down: number;
  /** MCUs between restart markers; 0 is none. */
  readonly restart_interval: number;
  readonly channels: readonly JpegChannel[];
  /** The channels the scan carries, by place in `channels`, in coding order. */
  readonly scan: readonly number[];
  /** Bits per MCU, in coding order, with an interval's padding and restart
   *  marker counted in the MCU before them. */
  readonly mcu_bits: readonly number[];
  readonly block_channel: readonly number[];
  readonly block_x: readonly number[];
  readonly block_y: readonly number[];
  readonly block_bits: readonly number[];
  /** Codes per block; 0 for a block past the trace's limit on steps. */
  readonly block_codes: readonly number[];
  readonly totals: {
    readonly dc_code: number;
    readonly dc_value: number;
    readonly ac_code: number;
    readonly ac_value: number;
    readonly eob: number;
    readonly zrl: number;
    readonly padding: number;
    readonly stuffed: number;
    readonly markers: number;
    readonly unnamed: number;
  };
  readonly coarse: boolean;
  /** How many steps a trace names before it stops naming them. */
  readonly step_limit: number;
};

export type JpegChannel = {
  /** The colour model's letter: Y, Cb, Cr, C, M, K, R, G, B, or
   *  `component <id>`. */
  readonly name: string;
  readonly id: number;
  readonly h: number;
  readonly v: number;
  readonly blocks_across: number;
  readonly blocks_down: number;
  readonly quant_id: number;
  /** The 64 quantization steps in rows, or null when no segment before the
   *  scan defined the table. */
  readonly quant: readonly number[] | null;
};

/** One JPEG block in full. See `Editor.jpeg_block`. */
export type JpegBlock = {
  readonly index: number;
  readonly mcu: number;
  readonly channel: number;
  readonly x: number;
  readonly y: number;
  /** The block's node and its MCU's, in the listing. */
  readonly path: readonly number[];
  readonly mcu_path: readonly number[];
  readonly codes: readonly JpegCode[];
  /** The 64 coefficients, in rows. */
  readonly coefficients: readonly number[];
};

export type JpegCode = {
  readonly kind: "dc" | "ac" | "zrl" | "eob" | "opaque";
  readonly start_bit: number;
  readonly end_bit: number;
  readonly code_bits: number;
  readonly value_bits: number;
  /** The code and value bits, without a stuffed zero byte inside them. */
  readonly bits: string;
  readonly stuffed: boolean;
  readonly run: number;
  /** Zigzag position: the coefficient's for an AC, the first zero's for a
   *  ZRL or an EOB. */
  readonly k: number;
  /** The AC coefficient, or the DC difference. */
  readonly value: number;
  /** The DC coefficient the difference came to. */
  readonly dc: number;
};

/**
 * One Huffman-coded number of a deflate step: which symbol the code stood for,
 * how wide the code was, the bits that followed it outright, and what the two
 * came to.
 *
 * None of this is in the trace, which keeps a decoded length and distance and
 * throws the rest away. It is worked out again from the block's tables, one
 * step at a time and only when asked. See `Editor.decode_step`.
 */
export type DecodedCode = {
  /** Which symbol of the alphabet the code decoded to: 77 for a literal `M`,
   *  256 for the end of a block, 257 and up for a length. */
  readonly symbol: number;
  readonly code_bits: number;
  /** How many bits followed the code outright, and what they said. Both zero
   *  for a literal, for the end mark, and for the many lengths and distances
   *  a symbol names on its own. */
  readonly extra_bits: number;
  readonly extra: number;
  /** What the symbol and its extra bits came to: the byte, the length, or the
   *  distance. Zero for the end mark, which stands for no number. */
  readonly value: number;
  /** Which step of the block's head set this code's width, as an index into
   *  the trace. Absent for a fixed-Huffman block, whose two tables are in RFC
   *  1951 rather than in the file, so there is nowhere honest to point. */
  readonly entry?: number;
  /** The same step counted from the front of its block, which is where the row
   *  sits among the block's children and so what a path needs. */
  readonly entry_child?: number;
};

/** How far the core has got unpacking a deflate, zlib, gzip, zstd or xz stream
 *  large enough to take more than one go. The compressed run is read once from front
 *  to back, so `read_bits` of `run_bits` is the share done; `unpacked_bytes`
 *  is what it has come to so far. The total is not known until the end. An
 *  xz stream past 64 MiB unpacked is laid out from its index and its block
 *  headers instead, and `read_bits` is where the furthest block header read
 *  starts; one that fits is copied a piece at a time, and `read_bits` is how
 *  much is copied. For xz `unpacked_bytes` stays 0. */
export type Unpacking = {
  readonly run_space: number;
  readonly run_offset_bits: number;
  readonly read_bits: number;
  readonly run_bits: number;
  readonly unpacked_bytes: number;
};

/** One step of a deflate stream taken apart: the one or two codes that carried
 *  it, and every bit they cost. */
export type DecodedStep = {
  readonly kind: "literal" | "end-of-block" | "match";
  /** Which block of the stream, as an index among the stream's blocks. */
  readonly block: number;
  readonly block_kind: "fixed" | "dynamic";
  /** The literal/length code, which every step begins with. */
  readonly symbol: DecodedCode;
  /** The distance code that followed the length. Absent for a literal and for
   *  the end mark, which read no second code. */
  readonly distance?: DecodedCode;
  /** The four widths added up, which is the step's own width. Given rather
   *  than left to be summed, so a panel can show the arithmetic and its answer
   *  without doing the arithmetic itself. */
  readonly bits: number;
};

export type ExtentEstimate = {
  readonly path: readonly number[];
  readonly measured_items: number;
  readonly total_items: number;
  readonly measured_bits: number;
  readonly estimated_bits: number;
};

type RawReply<T> =
  | { status: "ok"; node: T; wanted?: number[] }
  | { status: "pending"; chunks: number[]; reached_bytes: number; ready?: TemplateNode[]; wanted?: number[]; unpacking?: Unpacking }
  | { status: "working"; reached_bytes: number; ready?: TemplateNode[]; wanted?: number[]; unpacking?: Unpacking }
  | { status: "error"; message: string; ready?: TemplateNode[]; state?: UnreadState };

export class ReadFailure extends Error {
  constructor(
    readonly offset: number,
    readonly length: number,
    cause: unknown,
  ) {
    super(describeReadFailure(offset, length, cause), { cause });
    this.name = "ReadFailure";
  }
}

function describeReadFailure(offset: number, length: number, cause: unknown): string {
  const where = `${formatBytes(length)} at offset ${formatOffset(offset * 8)}`;
  const reason =
    cause instanceof DOMException && cause.name === "NotReadableError"
      ? "The file has changed or moved since it was opened."
      : cause instanceof Error
        ? cause.message
        : "The file may have changed or moved since it was opened.";
  return `Could not read ${where} from the original file. ${reason}`;
}

// `formatAddress` lives in format.ts, beside the `formatOffset` it is the
// wider form of, so the halves of the table view that must stay free of the
// wasm this module loads can write an address too. Re-exported here because
// this is where every caller has always asked for it.
export { formatAddress } from "./format.ts";

/**
 * The shift-and-mask that reads `width` bits starting at `bitOffset` and leaves
 * them right-aligned in a plain number.
 *
 * Bits are counted the way the rest of the editor counts them: bit 0 of a byte
 * is its top bit, so a field three bits into a byte starts under the mask
 * `0x1f`. The first term is masked because the bits above it belong to whatever
 * came before; the last is shifted down by whatever the field leaves behind in
 * its final byte. `b[n]` is the byte at address `n`.
 */
export function bitFormula(bitOffset: number, width: number): string {
  const first = Math.floor(bitOffset / 8);
  const skip = bitOffset % 8;
  const bytes = Math.ceil((skip + width) / 8);
  const trailing = bytes * 8 - (skip + width);
  const terms: string[] = [];
  for (let i = 0; i < bytes; i++) {
    const shift = 8 * (bytes - 1 - i) - trailing;
    let term = `b[${byteDigits(first + i)}]`;
    if (i === 0 && skip !== 0) {
      const mask = ` & 0x${(0xff >> skip).toString(16).padStart(2, "0")}`;
      // Brackets only where something else would bind tighter than the mask.
      term = bytes === 1 && shift === 0 ? term + mask : `(${term}${mask})`;
    }
    if (shift > 0) term = `${term} << ${shift}`;
    else if (shift < 0) term = `${term} >> ${-shift}`;
    terms.push(term);
  }
  return terms.join(" | ");
}

/**
 * The same for a number read low bit first, whose `bitOffset` counts each
 * byte's bits from the bottom: its first bits are the high end of the first
 * byte, shifted down, and each byte after it goes above the last. The final
 * term is masked where the field ends partway through its byte.
 */
export function bitFormulaLow(bitOffset: number, width: number): string {
  const first = Math.floor(bitOffset / 8);
  const skip = bitOffset % 8;
  const bytes = Math.ceil((skip + width) / 8);
  const used = (skip + width) % 8;
  const terms: string[] = [];
  for (let i = 0; i < bytes; i++) {
    let term = `b[${byteDigits(first + i)}]`;
    const shift = i === 0 ? -skip : 8 * i - skip;
    // The last byte keeps only the bits the field reaches. Where the field
    // starts and ends in one byte, the mask applies after the shift.
    if (i === bytes - 1 && used !== 0) {
      if (i === 0) {
        const mask = `0x${((1 << width) - 1).toString(16)}`;
        terms.push(skip > 0 ? `(${term} >> ${skip}) & ${mask}` : `${term} & ${mask}`);
        break;
      }
      term = `(${term} & 0x${((1 << used) - 1).toString(16).padStart(2, "0")})`;
    }
    if (shift > 0) term = `${term} << ${shift}`;
    else if (shift < 0) term = `${term} >> ${-shift}`;
    terms.push(term);
  }
  return terms.join(" | ");
}

/**
 * How much of the file something covers, written the way an address is: whole
 * bytes, then whatever bits are left over. `12`, or `0+4b` for a nibble.
 */
export function formatLength(bits: number): string {
  const bytes = Math.floor(bits / 8);
  const rem = bits % 8;
  return rem === 0 ? String(bytes) : `${bytes}+${rem}b`;
}

/** In-memory bytes as a `ByteSource`, for documents that come out of another
 *  one rather than off a disk: a decompressed zip entry, a run of bytes opened
 *  on its own. */
export function bytesSource(bytes: Uint8Array, name: string): ByteSource {
  return {
    size: bytes.length,
    name,
    slice(start, end) {
      return { arrayBuffer: () => Promise.resolve(bytes.slice(start, end).buffer as ArrayBuffer) };
    },
  };
}

export type ReadResult = {
  readonly bytes: Uint8Array;
  /** True when every byte came from loaded data and could be read. False
   *  means a reload will follow, unless `unreadable` names bytes that will
   *  never read. */
  readonly complete: boolean;
  /** The first stretch of bytes the read gave zeroes for because they cannot
   *  be made, or null or absent when there is none. */
  readonly unreadable?: Unreadable | null;
  /** Every such stretch the read covers, in order, the first of which is
   *  `unreadable`, for a view that draws them all: a screenful of a dump can
   *  have two blocks missing for different reasons. Absent where the reader
   *  did not ask for them all. */
  readonly unreadables?: readonly Unreadable[];
};

/**
 * Bytes of a tab that read as zeroes because they cannot be made, and why.
 * Only a tab over a stream joined from several runs, too large to hold whole,
 * has any. It opens without unpacking its parts, each as long as the file says
 * it is, and the first read of a part checks it: a part that will not unpack,
 * or unpacks to another length, reads as zeroes from then on, and these are
 * its bytes. `at` and `len` cover the whole part, which may reach past the
 * read. `why` is what the listing says of the part: `blocks[50].compressed
 * unpacks to 2098 bytes, not the 2099 the file says`.
 */
export type Unreadable = { readonly at: number; readonly len: number; readonly why: string; readonly state?: UnreadState };

/**
 * What placing the parts of a joined stream by a number each carries found,
 * as a Proxmark3 dump places each block of a tag's memory by its key. Absent
 * for a stream joined end to end.
 */
export type JoinedFacts = {
  /** The bytes every part was given, when they all had the same: 16 for a
   *  MIFARE Classic block. An offset divided by it is the block number. */
  readonly slot: number | null;
  /** The stretches no part gave, in order, with why. */
  readonly holes: readonly Unreadable[];
  /** The runs found wrong, each by its path in the file's tab. */
  readonly notes: readonly PartNote[];
};

/** One run a joined stream placed by number found wrong. `cut`: longer than
 *  its slot, and only the slot's worth is in the stream. `short`: shorter
 *  than its slot with a part after it, so the rest of the slot is a hole.
 *  `repeated`: an earlier run claimed the same bytes. `unplaced`: its key is
 *  not a number. `undecoded`: it would not decode, and its slot is a hole. */
export type PartNote = {
  readonly path: readonly number[];
  readonly kind: "cut" | "short" | "repeated" | "unplaced" | "undecoded";
  readonly len?: number;
  readonly slot?: number;
};

/**
 * The editor's own code could not be fetched.
 *
 * Told apart from every other reason a file will not open because there is
 * something to be done about this one: the page may have outlived the files it
 * names, and asking for it again would find the new ones. See `staleassets`.
 */
export class EditorMissing extends Error {
  constructor(cause: unknown) {
    super("the editor could not be loaded", { cause });
    this.name = "EditorMissing";
  }
}

/** Every family's kinds, by full kind name. The tables are fixed in the
 *  core, so they are parsed once, on first use. If the export fails the
 *  answer is an empty table, not kept, and a caller shows a kind without its
 *  description. */
let traceKinds: Map<string, TraceKindShape> | null = null;
function traceKindTable(): Map<string, TraceKindShape> {
  if (traceKinds !== null) return traceKinds;
  const table = new Map<string, TraceKindShape>();
  try {
    for (const f of JSON.parse(trace_kinds("")) as TraceKindFamily[]) for (const k of f.kinds) table.set(k.kind, k);
  } catch {
    return table;
  }
  traceKinds = table;
  return table;
}

let wasmReady: Promise<unknown> | null = null;
function ensureWasm(): Promise<unknown> {
  // A failure is forgotten rather than remembered, the same way `loadMagic`
  // forgets one: a rejected promise kept here would be handed to every file
  // opened afterwards, so one bad moment would last as long as the tab and
  // trying again could never work. The same reasoning, and the same two lines.
  wasmReady ??= init().catch((e: unknown) => {
    wasmReady = null;
    throw new EditorMissing(e);
  });
  return wasmReady;
}

/** The names an HDF5 file can have external files under, without their
 *  folders. `front` is the file's first bytes. The links of some groups are
 *  among the names. Can be asked before any file is open. */
export async function hdf5HeapNames(front: Uint8Array): Promise<string[]> {
  await ensureWasm();
  return hdf5_heap_names(front).split("\0");
}

/** Sets already fetched, by the name they were asked for. @see glyphColumn */
const glyphSets = new Map<string, GlyphSet>();

/**
 * The characters the hex view's text column writes under one named set, or
 * null for a name the core does not know.
 *
 * The whole table of 256 comes over at once and is kept: the column is
 * redrawn a few hundred cells at a time, and a call per cell would charge
 * every frame for a choice the reader made once. Only callable once a file is
 * open, which is also the only time there is a column to draw.
 */
export function glyphColumn(name: string): GlyphSet | null {
  const had = glyphSets.get(name);
  if (had !== undefined) return had;
  // Split by code point rather than by UTF-16 unit: every page the app offers
  // stays inside the BMP today, and a set that did not would otherwise arrive
  // as halves of characters.
  const chars = [...glyph_column(name)];
  if (chars.length !== 256) return null;
  // The core writes U+FFFD for a byte the set has no character for. Here that
  // becomes an empty entry, so a cell asks "is there a character" rather than
  // comparing against one, and so no set can ever draw a replacement
  // character as if it meant something.
  const table = chars.map((c) => (c === "\ufffd" ? "" : c));
  glyphSets.set(name, table);
  return table;
}

/** How many edits have been made through each editor, which every document over
 *  one file shares. See `Doc.catchUp`. */
const edits = new WeakMap<object, number>();

export class Doc {
  /** Chunks of the file being read, each with the read that feeds it in. */
  private readonly inflight = new Map<number, Promise<void>>();
  private readonly listeners = new Set<() => void>();
  /** How many of the edits made to the file this document has been told of. */
  private editsSeen = 0;
  /** A go at unfinished work is already queued. */
  private workScheduled = false;
  /** Where a miss would land if the file were being read front to back:
   *  just past the last one, or past the run read ahead of it. */
  private nextMiss = -1;

  private constructor(
    private readonly editor: Editor,
    private readonly blob: ByteSource,
    readonly name: string,
    /** Which address space this document is. 0 is the file; anything else is
     *  a compressed run that was unpacked and opened in its own right. */
    readonly space = 0,
    /** For a space, the `Decoded` node it was unpacked from, or the node that
     *  joined it from several runs, as a path of the document it was opened
     *  from. */
    readonly origin: readonly number[] = [],
    /** True for a space joined from several runs rather than unpacked from
     *  one. */
    readonly joined = false,
    /** True when every one of those runs is stored as it sits in the file, so
     *  a field of the stream can be edited in the file's own tab. */
    private readonly storedRuns = false,
  ) {}

  static async open(file: ByteSource): Promise<Doc> {
    await ensureWasm();
    const editor = new Editor(file.size, CHUNK_SIZE, CHUNK_CAPACITY);
    // Before any template: a stream inside the file that keeps no name of
    // its own is called the file's name less its `.gz`, and recognised by it.
    editor.set_name(file.name);
    return new Doc(editor, file, file.name);
  }

  /** True for the file, false for an unpacked stream. */
  get isFile(): boolean {
    return this.space === 0;
  }

  /** Which of this HDF5 file's datasets have their values in other files. None
   *  of them for any other file. A dataset described past the first
   *  `HDF5_FRONT_BYTES` is missed. */
  async otherFiles(): Promise<Hdf5OtherFiles> {
    const front = await this.blob.slice(0, Math.min(HDF5_FRONT_BYTES, this.blob.size)).arrayBuffer();
    return JSON.parse(hdf5_other_files(new Uint8Array(front))) as Hdf5OtherFiles;
  }

  /** `RESIDENT_BYTES`, for code that has a document and does not import this
   *  module: the report's sections, which tests load without the core. */
  get residentBytes(): number {
    return RESIDENT_BYTES;
  }

  /** Said when a change was asked for and refused. */
  onRefuseEdit: (why: string) => void = () => {};

  /**
   * For an archive built from a folder too large to sum before it opened, where
   * its CRC-32 fields are and the sums being taken for them. The fields hold
   * nought in this document, the inspector says so, and Save as writes the
   * sums. Null for every other document.
   */
  archiveSums: ArchiveSums | null = null;

  /**
   * Whether this document refuses to be changed, saying so once if it does.
   *
   * Every way of changing bytes goes through here rather than through a guard
   * in each view, because there are a dozen of those and one of them being
   * missed would write the change into the file the stream came out of: a
   * space's offsets are its own, and byte 4 of an unpacked stream is not byte 4
   * of anything else.
   *
   * A view asks first as well, before a key that would edit moves its cursor
   * or its line index for a change that is not going to be made.
   */
  refusesEdit(): boolean {
    if (this.space === 0) return false;
    this.onRefuseEdit(this.readOnlyText());
    return true;
  }

  /** What an edit in this space is told. A joined stream of runs stored as
   *  they sit in the file can be edited there; anything unpacked cannot be
   *  edited anywhere. */
  private readOnlyText(): string {
    return this.joined && this.storedRuns ? JOINED.readOnly(this.name) : UNPACKED.readOnly;
  }

  /**
   * Unpack the compressed stream at `path` and open what comes out as a
   * document of its own, over the same editor. A stream already open comes
   * back as the document it already is rather than being unpacked again.
   *
   * `path` is a path of this document, which is the file's only when this is
   * the file: a stream inside a tab is opened from the tab, and the editor
   * works out where it is.
   *
   * A stream that would not open comes back as the core's word for why. For a
   * compressed run that word is already on the node, so the caller need not
   * say it again; a stream joined from several runs is found to be too long
   * only here. One held whole is also refused here for a part that will not
   * unpack. One read a part at a time opens without unpacking its parts, and
   * a part that will not unpack is found by the first read of its bytes: see
   * `ReadResult.unreadable`.
   *
   * A large deflate, zlib, gzip, zstd or xz stream is unpacked over several
   * calls, a go at a time, so that the page keeps drawing. Until it is done
   * this comes back as how far it has got, and the caller asks again. A call
   * that waits on chunks of the file comes back as those chunks, which are
   * already being read (see `fileChunks`), with how far the pass has got
   * when a pass reading its run a window at a time is what waits. Null when
   * there was no answer.
   */
  openSpace(
    path: readonly number[],
  ):
    | Doc
    | { readonly refused: string }
    | { readonly working: true; readonly unpacking: Unpacking | null }
    | { readonly pending: readonly number[]; readonly unpacking: Unpacking | null }
    | null {
    const raw = JSON.parse(this.editor.open_space(this.space, Uint32Array.from(path))) as RawReply<{
      space: number;
      template: string;
      refused?: string;
      joined: boolean;
      stored: boolean;
      held: HeldName | null;
      slot?: number;
      holes?: Unreadable[];
      notes?: PartNote[];
    }>;
    const r = this.settle(raw);
    if (raw.status === "pending") return { pending: raw.chunks, unpacking: this.unpacking() };
    if (r.status === "working") return { working: true, unpacking: this.unpacking() };
    if (r.status !== "ok") return null;
    if (r.node.space === 0) return r.node.refused === undefined ? null : { refused: r.node.refused };
    const opened = new Doc(this.editor, this.blob, this.name, r.node.space, [...path], r.node.joined, r.node.stored);
    // The template came with the space rather than being chosen for it, so it
    // is set here and never through `setTemplate`.
    opened.template = r.node.template === "" ? null : r.node.template;
    opened.streamName = r.node.held ?? null;
    const { slot, holes, notes } = r.node;
    if (slot !== undefined || holes !== undefined || notes !== undefined) {
      opened.joinedFacts = { slot: slot ?? null, holes: holes ?? [], notes: notes ?? [] };
    }
    return opened;
  }

  /**
   * One step of a compressed run taken apart, for the code at `bit` of this
   * document, inside the stream at `path`, whose run starts at `runAt`.
   *
   * Three questions of the editor, because they are three halves of one
   * answer and no caller wants to ask them separately. The stream is opened as
   * a space, which is what carries the trace and the number to ask by and
   * which is idempotent for one already open; the step is taken apart; and the
   * same bit is asked which bytes of the unpacked stream the step wrote, since
   * the taking-apart says what the codes were and not where their output
   * landed. The two count differently: taking the step apart counts in the
   * run, as the trace does, and which bytes it wrote is asked by the bit of
   * the file, as the file tab's cursor asks.
   *
   * Null for every step that is not a deflate symbol, and null while the
   * compressed bytes are still on their way: the reply says so, the chunks are
   * asked for, and the panel is drawn again when they land. Never called on a
   * scroll or a listing draw; rebuilding the block's tables is worth doing for
   * the one step under the cursor and not for the millions behind it.
   */
  decodedCode(
    path: readonly number[],
    runAt: number,
    bit: number,
  ): { readonly step: DecodedStep; readonly out: MapStep | null } | null {
    const opened = this.handleReply<{ space: number; template: string; refused?: string }>(
      this.editor.open_space(this.space, Uint32Array.from(path)),
    );
    if (opened.status !== "ok" || opened.node.space === 0) return null;
    const space = opened.node.space;
    const r = this.handleReply<DecodedStep | null>(this.editor.decode_step(space, bit - runAt));
    if (r.status !== "ok" || r.node === null) return null;
    const out = this.handleReply<MapStep | null>(this.editor.map_in(space, bit));
    return { step: r.node, out: out.status === "ok" ? out.node : null };
  }

  /** How far the core has got unpacking the large stream that the last call
   *  in this document's reading waits on, or null when that call did not
   *  wait on one. Asked right after a reply said "working", it is the stream
   *  that call waits on, and not another that a later call carried on: the
   *  unpacking is carried on by whichever call reaches a stream, a go at a
   *  time. */
  unpacking(): Unpacking | null {
    const r: RawReply<Unpacking | null> = JSON.parse(this.editor.unpacking(this.space));
    return r.status === "ok" ? r.node : null;
  }

  /** Where the byte at `byte` of this space came from, or null. */
  mapOut(byte: number): MapStep | null {
    const r = this.handleReply<MapStep | null>(this.editor.map_out(this.space, byte));
    return r.status === "ok" ? r.node : null;
  }

  /** `mapOut`, including a step whose run is inside another stream, which
   *  has `in_file` false. For drawing a stream's codes, not for marking their
   *  bits in the file. */
  mapOutAny(byte: number): MapStep | null {
    const r = this.handleReply<MapStep | null>(this.editor.map_out_any(this.space, byte));
    return r.status === "ok" ? r.node : null;
  }

  /** Which step read the bit at `bit` of the file, when that bit is in the
   *  compressed run this space was unpacked from, and so which of its bytes
   *  that bit produced. */
  mapIn(bit: number): MapStep | null {
    const r = this.handleReply<MapStep | null>(this.editor.map_in(this.space, bit));
    return r.status === "ok" ? r.node : null;
  }

  /** True when the template reading this space came from looking at the
   *  unpacked bytes rather than from what the stream declared. */
  get recognised(): boolean {
    return this.space !== 0 && this.editor.space_recognised(this.space);
  }

  /** Called whenever the document content changes or a pending chunk arrives. */
  onChange(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private notify(): void {
    for (const fn of this.listeners) fn();
  }

  /** An edit was made here. The other documents over the same file are told of
   *  it when their tab is next shown, through `catchUp`. */
  private edited(): void {
    this.editsSeen = (edits.get(this.editor) ?? 0) + 1;
    edits.set(this.editor, this.editsSeen);
    this.notify();
  }

  /** How many edits have been made to the file this is a tab of, in any of its
   *  tabs, undoing and redoing included. */
  get editCount(): number {
    return edits.get(this.editor) ?? 0;
  }

  /** Called when the tab over this document comes to the front. Reads again
   *  what is drawn when another tab has edited the file since: a stream's
   *  bytes are the file's, and so is the JSON its fields are compared with. */
  catchUp(): void {
    const made = edits.get(this.editor) ?? 0;
    if (made === this.editsSeen) return;
    this.editsSeen = made;
    this.notify();
  }

  get lengthBytes(): number {
    return this.editor.len_bytes(this.space);
  }
  get lengthBits(): number {
    return this.editor.len_bits(this.space);
  }
  get modified(): boolean {
    return this.editor.is_modified(this.space);
  }
  get canUndo(): boolean {
    return this.editor.can_undo(this.space);
  }
  get canRedo(): boolean {
    return this.editor.can_redo(this.space);
  }
  get pieceCount(): number {
    return this.editor.piece_count(this.space);
  }

  // ----- templates -----

  template: string | null = null;

  /** How many times this document has been given a template, the one it had
   *  and one of the same name included: a changed `.ksy` keeps its name and
   *  can name every field differently. What was read by the fields' paths is
   *  out of date once this has moved. */
  get templateCount(): number {
    return this.templates;
  }

  private templates = 0;

  /** The file is read by another template now. */
  private readBy(name: string | null): void {
    this.template = name;
    this.templates++;
    this.notify();
  }

  /** True when whoever opened the file chose its template before showing it
   *  (`embed.ts`), so the page keeps that one rather than the one it sniffs. */
  templateGiven = false;

  /** What the toolbar's template chip calls the template this file opened
   *  with, in place of the template's own name (`embed.ts`). Null to use the
   *  template's name. */
  templateLabel: string | null = null;

  /** For a stream's tab, what the file the stream holds is called, when the
   *  file or the outer file's name says, and where that came from. Null for
   *  the file, and for a stream nothing names. `name` stays the file's name,
   *  which the prompts about unsaved edits use. */
  streamName: HeldName | null = null;
  /** For a tab over a stream joined by number, what placing its parts found:
   *  see `JoinedFacts`. Null for every other document. */
  joinedFacts: JoinedFacts | null = null;

  /** Whether the file is a ZIP archive, under whichever name it was opened:
   * a Zarr store or a BP5 dataset in a ZIP is read by a template of its own, and its records
   * are an archive's records to the byte. Anything that works on entries has
   * to ask this rather than the template's name. */
  get isZip(): boolean {
    return this.template === "zip" || this.template === "zarrzip" || this.template === "adioszip" || this.template === "hdf5zip" || this.template === "torchzip";
  }

  /** Whether the file is a PNG, whatever else it also is. A PICO-8 cartridge
   *  and a Picotron one are both PNGs with a payload hidden in the low bits of
   *  the pixels, and they read under their own templates, so anything asking
   *  "is this a PNG" by name alone said no and skipped the chunk checksums a
   *  PNG carries either way. */
  get isPng(): boolean {
    return this.template === "png" || this.template === "p8png" || this.template === "p64png";
  }

  /** Whether the file is read as an HDF5 file, whole or inside another format,
   *  which is what the B-trees tab and the HDF5 contents are offered on. Not
   *  the template's name: `mat` reads a MATLAB 7.3 file, which is HDF5 behind
   *  a 512-byte header, and a level 5 file, which has no groups or trees at
   *  all. The core answers from the header and the bytes at the signature, so
   *  this is cheap to ask on every change. False while those bytes are still
   *  on their way; they are asked for, and the change they make asks again. */
  get holdsHdf5(): boolean {
    if (this.template === null) return false;
    const r = this.handleReply<boolean>(this.editor.holds_hdf5(this.space));
    return r.status === "ok" && r.node;
  }

  /** Best current projection for a variable-size array still being walked. */
  extentEstimate(): ExtentEstimate | null {
    const raw = this.editor.extent_estimate(this.space);
    if (raw === "") return null;
    try {
      return JSON.parse(raw) as ExtentEstimate;
    } catch {
      return null;
    }
  }

  /** Every template that can be picked: the built-ins, then the bundled
   *  Kaitai Struct formats. Read once, when the toolbar is built. */
  get templateChoices(): TemplateChoice[] {
    try {
      return JSON.parse(this.editor.template_names()) as TemplateChoice[];
    } catch {
      return [];
    }
  }

  /**
   * Install a template built from the rule that identified this file, for a
   * format no built-in covers. It describes the format's signature and nothing
   * else, so most of the file stays unannotated; that is the whole of what the
   * rule proves.
   *
   * Returns the name to show for it, or null when the rule pins no fixed bytes
   * to a fixed place, which is the case for a format found by searching.
   */
  async signatureTemplate(id: Identification): Promise<string | null> {
    if (id.source === "") return null;
    // The rule files are static assets, one per format family, a few KiB each.
    // Only the one the identification named is fetched.
    let rules: string;
    try {
      const res = await fetch(`magdir/${encodeURIComponent(id.source)}`);
      if (!res.ok) return null;
      rules = await res.text();
    } catch {
      return null;
    }
    const n = Math.min(IDENTIFY_WINDOW, this.lengthBytes);
    await this.ensureRange(0, n);
    const { bytes, complete } = this.read(0, n);
    if (!complete) return null;
    const name = signatureName(id);
    if (!this.editor.set_magic_template(name, rules, bytes)) return null;
    this.readBy(name);
    return name;
  }

  /** Built-in template name matching the file's first bytes, or null. */
  async sniffTemplate(): Promise<string | null> {
    // A space came with its template: it is what the stream's `Decoded` node
    // says is inside it. Sniffing would be asking the unpacked bytes to name a
    // format that has already been named.
    if (this.space !== 0) return null;
    // The sniffer says how much it wants: enough for a magic number, for the
    // format tag inside a WAVE's first chunk (the only thing that tells a W4V
    // from a WAV), for the PE header a Windows executable puts at an offset of
    // its own choosing, for an Anvil region's two 8 KiB tables, and for the
    // volume descriptor an ISO 9660 image writes 32 KiB in. Read less and the
    // deep formats come back unrecognised rather than wrong.
    const n = Math.min(this.editor.sniff_window(), this.lengthBytes);
    if (n === 0) return null;
    await this.ensureRange(0, n);
    // Bytes that cannot be made read as zeroes, which say nothing of what the
    // document is: only the bytes before them are looked at, as the core does
    // when it recognises a stream.
    const front = this.read(0, n);
    const head = front.unreadable ? front.bytes.subarray(0, Math.max(0, front.unreadable.at)) : front.bytes;
    // An OME-Zarr store is a directory, so its identifying record is JSON
    // metadata rather than a byte signature.
    if (isOmeZarrMetadata(this.name, head)) return "omezarr";
    // The name goes along for the one case the bytes cannot settle: two
    // bundled formats that open with the same magic, as `.shp` and `.shx` do.
    let name = this.editor.sniff_template(head, this.lengthBytes, this.name);
    // A ZIP's front names only the entries it starts, and a BP5 dataset or a
    // Zarr store zipped behind a large data file shows none of its own there.
    // Its central directory, at the end, names every entry.
    if (name === "zip") {
      const t = Math.min(this.editor.sniff_tail_window(), this.lengthBytes);
      const at = this.lengthBytes - t;
      await this.ensureRange(at, t);
      name = this.editor.sniff_template_ends(head, this.read(at, t).bytes, this.lengthBytes);
    }
    // A pickle longer than the window. Whether it matches a familiar form is a
    // question about every byte of it, which the window could not answer, and
    // a pickle holding an array is nearly always longer than the window.
    if (name === "pickle" && this.lengthBytes > n && this.lengthBytes <= this.editor.pickle_familiar_limit()) {
      await this.ensureRange(0, this.lengthBytes);
      const whole = this.read(0, this.lengthBytes);
      if (whole.complete && this.editor.pickle_is_familiar(whole.bytes)) name = "picklefpf";
    }
    // Only once the bytes have had their say: a file that announces what it is
    // is that, whatever it happens to be called.
    return name === "" ? templateByExtension(this.name) : name;
  }

  /**
   * What a BGZF file holds, told from the front of its first block: `bam`,
   * `csi`, `vcf`, `bed`, `fasta` or `text`, or "" when that cannot be told.
   *
   * Read from the head `sniffTemplate` fetched rather than from the template,
   * whose joined stream only knows what it holds once every block has been
   * reached, which for a large BAM is long after the toolbar wants a name.
   */
  bgzfContents(): string {
    if (this.space !== 0) return "";
    const n = Math.min(this.editor.sniff_window(), this.lengthBytes);
    if (n === 0) return "";
    const { bytes, complete } = this.read(0, n);
    return complete ? this.editor.bgzf_contents(bytes) : "";
  }

  /**
   * What a FITS file is for, from its primary header: `psrfits-search`,
   * `psrfits-fold`, `psrfits-cal` or `psrfits`, or "" for any other FITS
   * file. Read from the same head `bgzfContents` reads.
   */
  fitsContents(): string {
    if (this.space !== 0) return "";
    const n = Math.min(this.editor.sniff_window(), this.lengthBytes);
    if (n === 0) return "";
    const { bytes, complete } = this.read(0, n);
    return complete ? this.editor.fits_contents(bytes) : "";
  }

  /**
   * Ask the file(1) rule database what this file is, for the files no template
   * covers. The rules and the engine that runs them outweigh the rest of the
   * editor, so they live in their own wasm module that is fetched on the first
   * call and never at all for a file `sniffTemplate` already answered.
   *
   * The answer is a label, not a layout: it names the format without
   * describing a single field.
   */
  async identify(): Promise<Identification | null> {
    // The unpacked bytes were named by the stream that holds them.
    if (this.space !== 0) return null;
    const n = Math.min(IDENTIFY_WINDOW, this.lengthBytes);
    if (n === 0) return null;
    await this.ensureRange(0, n);
    const { bytes, complete } = this.read(0, n);
    // Rules read what they are given, so a short window would answer for a
    // different file. Nothing is better than a wrong name.
    if (!complete) throw new Error("identify: the head of the file did not arrive");
    const json = (await loadMagic()).identify(bytes);
    return json === "" ? null : (JSON.parse(json) as Identification);
  }

  setTemplate(name: string | null): boolean {
    // A space's template is the one its stream was declared with. There is no
    // menu for it, and `set_template` is the file's alone.
    if (this.space !== 0) return false;
    const ok = this.editor.set_template(name ?? "");
    this.readBy(ok ? name : null);
    return ok;
  }

  /**
   * The template in use, written out as text: every type, every field and the
   * expressions behind them. Empty when no template is selected.
   *
   * The file's own template, whichever space is open, for the reason
   * `setTemplate` only works on space 0: an unpacked stream is read by what its
   * `Decoded` node declared, not by anything a reader chose.
   */
  templateText(): string {
    return this.editor.template_text();
  }

  /** What one decoder kind is, by its full name (`deflate.literal`), from
   *  the core's tables of every family. Undefined for a kind the core does
   *  not list. */
  traceKind(kind: string): TraceKindShape | undefined {
    return traceKindTable().get(kind);
  }

  /** Which line of `templateText` each decoder kind is on. Empty when no
   *  template is selected or it decodes nothing whose nodes have kinds. */
  templateKindLines(): KindLine[] {
    try {
      return JSON.parse(this.editor.template_kind_lines()) as KindLine[];
    } catch {
      return [];
    }
  }

  /**
   * Read the file with a Kaitai Struct `.ksy`, converted to a template.
   *
   * `imports` maps an import name to the text of that `.ksy`, for a format
   * whose `meta/imports` names others. What comes back is the conversion
   * report, or an error naming the path in the `.ksy` that was wrong.
   *
   * A clean conversion is not the same as an empty report: a `.ksy` says
   * things the IR cannot, and each of those is a gap saying where it was, what
   * it said and why, with the field left as bytes rather than guessed at.
   */
  setKsyTemplate(text: string, imports: Record<string, string> = {}): KsyReport {
    if (this.space !== 0) throw new Error("a .ksy reads the file, not an unpacked stream");
    const reply = JSON.parse(this.editor.set_ksy_template(text, JSON.stringify(imports))) as
      | { status: "ok"; node: KsyReport }
      | { status: "error"; message: string };
    if (reply.status === "error") throw new Error(reply.message);
    // The format's own id, the way a built-in's name is its id. Everything
    // that asks whether a file is being read at all asks this, so a `.ksy`
    // template that left it null would read the file and then be told there
    // was no template: no fields in the hex grid, no field under the cursor.
    this.readBy(reply.node.name);
    return reply.node;
  }

  /**
   * Convert a `.ksy` and say what it became, without reading anything with it.
   *
   * The same report `setKsyTemplate` gives, plus the template it produced
   * written out as text, and the document left on whatever template it had.
   * This is what the converter panel calls as the text is edited; applying is
   * `setKsyTemplate`.
   */
  previewKsyTemplate(
    text: string,
    imports: Record<string, string> = {},
  ): { readonly status: "ok"; readonly report: KsyReport; readonly text: string } | { readonly status: "error"; readonly message: string } {
    const reply = JSON.parse(this.editor.preview_ksy_template(text, JSON.stringify(imports))) as
      | { status: "ok"; node: { report: KsyReport; text: string } }
      | { status: "error"; message: string };
    if (reply.status === "error") return { status: "error", message: reply.message };
    return { status: "ok", report: reply.node.report, text: reply.node.text };
  }

  /**
   * The report from the last `.ksy` read into this space, or null when the
   * template in use did not come from one.
   */
  /**
   * A bundled Kaitai format's `.ksy`, byte for byte, by its id: `png` for the
   * template named `ksy:png`. Empty for an id nothing is bundled under.
   *
   * The shipped file rather than anything rebuilt from the template, so what
   * the converter panel shows is what the conversion read.
   */
  bundledKsyText(id: string): string {
    return this.editor.bundled_ksy_text(id);
  }

  ksyReport(): KsyReport | null {
    const json = this.editor.ksy_report(this.space);
    return json === "" ? null : (JSON.parse(json) as KsyReport);
  }

  /**
   * Read the file with an ImHex pattern, converted to a template.
   *
   * `includes` maps an include path such as `std/mem.pat` to the text of that
   * file, for a pattern that needs one Qubero does not have; `name` is what the
   * template goes by afterwards. What comes back is the conversion report, or
   * an error carrying the line and column in the pattern and, where the
   * conversion stopped on a file it could not find, the paths still wanted.
   */
  setHexpatTemplate(text: string, includes: Record<string, string> = {}, name = ""): HexpatReport {
    if (this.space !== 0) throw new Error("an ImHex pattern reads the file, not an unpacked stream");
    const reply = JSON.parse(this.editor.set_hexpat_template(text, JSON.stringify(includes), name)) as
      | { status: "ok"; node: HexpatReport }
      | { status: "error"; message: string; missing?: readonly string[] };
    if (reply.status === "error") throw new Error(reply.message);
    this.readBy(reply.node.name);
    return reply.node;
  }

  /**
   * Convert an ImHex pattern and say what it became, without reading anything
   * with it. The document keeps the template it had.
   */
  previewHexpatTemplate(
    text: string,
    includes: Record<string, string> = {},
    name = "",
  ):
    | { readonly status: "ok"; readonly report: HexpatReport; readonly text: string }
    | { readonly status: "error"; readonly message: string; readonly missing: readonly string[] } {
    const reply = JSON.parse(this.editor.preview_hexpat_template(text, JSON.stringify(includes), name)) as
      | { status: "ok"; node: { report: HexpatReport; text: string } }
      | { status: "error"; message: string; missing?: readonly string[] };
    if (reply.status === "error") return { status: "error", message: reply.message, missing: reply.missing ?? [] };
    return { status: "ok", report: reply.node.report, text: reply.node.text };
  }

  /**
   * A bundled ImHex pattern, byte for byte, by its id: `vhd` for the template
   * named `hexpat:vhd`. Empty for an id nothing is bundled under.
   */
  bundledHexpatText(id: string): string {
    return this.editor.bundled_hexpat_text(id);
  }

  /** The report from the last ImHex pattern read into this space, or null when
   *  the template in use did not come from one. */
  hexpatReport(): HexpatReport | null {
    const json = this.editor.hexpat_report(this.space);
    return json === "" ? null : (JSON.parse(json) as HexpatReport);
  }

  private handleReply<T>(json: string): TemplateReply<T> {
    return this.settle(JSON.parse(json) as RawReply<T>);
  }

  /** `handleReply` for a reply already parsed, by a caller that needs a part
   *  of it the settled reply leaves out. */
  private settle<T>(r: RawReply<T>): TemplateReply<T> {
    if (r.status === "pending") {
      this.fetchChunks(r.chunks);
      // A contiguous run of missing chunks means something is being read
      // through from front to back, so the chunks after it are what comes
      // next: worth reading in one go. Scattered ones mean fields across the
      // file wanting a byte each, and reading around those would evict what
      // they asked for.
      //
      // One chunk is a run only when it carries on from the last miss. On its
      // own it is as likely a node of a tree whose nodes are all over the
      // file: an HDF5 chunk index read that way pulled forty-eight chunks in
      // after every node, the cache evicted the nodes to make room, and the
      // listing asked for them again for as long as the file was open.
      const first = r.chunks[0];
      const last = r.chunks[r.chunks.length - 1];
      if (first !== undefined && last !== undefined && r.chunks.every((c, i) => c === first + i)) {
        if (r.chunks.length > 1 || first === this.nextMiss) {
          this.fetchRun(last + 1, READ_AHEAD);
          this.nextMiss = last + 1 + READ_AHEAD;
        } else this.nextMiss = last + 1;
      }
      this.fetchChunks(r.wanted ?? []);
      return {
        status: "pending",
        reachedBytes: r.reached_bytes,
        ...(r.ready === undefined ? {} : { ready: r.ready }),
        ...(r.unpacking === undefined ? {} : { unpacking: r.unpacking }),
      };
    }
    if (r.status === "ok" && r.wanted !== undefined && r.wanted.length > 0) {
      // Answered without some previews, so the rows are here and their first
      // bytes are on their way. Asking again once they land fills them in.
      this.fetchChunks(r.wanted);
      return { status: "ok", node: r.node };
    }
    if (r.status === "working") {
      // Nothing is going to arrive to wake this up, the way a chunk does, so
      // it has to ask itself again. Yielding first lets the page draw what it
      // has and stay usable while the rest is worked out.
      this.scheduleMoreWork();
      this.fetchChunks(r.wanted ?? []);
      return {
        status: "working",
        reachedBytes: r.reached_bytes,
        ...(r.ready === undefined ? {} : { ready: r.ready }),
        ...(r.unpacking === undefined ? {} : { unpacking: r.unpacking }),
      };
    }
    return r;
  }

  /** Carry on with unfinished work after the page has had a chance to draw. */
  private scheduleMoreWork(): void {
    if (this.workScheduled) return;
    this.workScheduled = true;
    setTimeout(() => {
      this.workScheduled = false;
      this.notify();
    }, 0);
  }

  /**
   * What the file holds, in its own terms rather than the template's: the
   * objects of an HDF5 file, each with the path it goes by, what the file
   * calls it, its shape and where its bytes are. Empty for every other format.
   */
  contents(): TemplateReply<Contents> {
    return this.handleReply(this.editor.contents(this.space));
  }

  /** Named ELF sections and at most `symbolLimit` symbols. */
  elfContents(symbolLimit: number): TemplateReply<ElfContents> {
    return this.handleReply(this.editor.elf_contents(this.space, symbolLimit));
  }

  /**
   * What a ROOT file holds: the class descriptions out of its StreamerInfo
   * record, and every tree with its branches, leaves and baskets. Empty for
   * every other format.
   */
  rootContents(): TemplateReply<RootContents> {
    return this.handleReply(this.editor.root_contents(this.space));
  }

  isoVolume(): TemplateReply<IsoVolume> {
    return this.handleReply(this.editor.iso_volume(this.space));
  }

  isoDirectory(extent: number, size: number, blockSize: number, limit: number, joliet: boolean): TemplateReply<IsoDirectory> {
    return this.handleReply(this.editor.iso_directory(this.space, extent, size, blockSize, limit, joliet));
  }

  templateNode(path: readonly number[]): TemplateReply<TemplateNode> {
    return this.handleReply(this.editor.template_node(this.space, Uint32Array.from(path)));
  }

  templateChildren(path: readonly number[], from: number, to: number): TemplateReply<TemplateNode[]> {
    return this.handleReply(this.editor.template_children(this.space, Uint32Array.from(path), from, to));
  }

  /**
   * The table shape the template put on this field, with its expressions
   * worked out against the file. Null for a field that has none, which is
   * nearly every field.
   *
   * Asked through a cast that admits the call may not be there: the shape is
   * new, and a `src/pkg` built before it answers everything else this page
   * asks. Without it every node reads as having no shape, which is the same
   * answer the core gives for a field the template says nothing about, so the
   * page is a table view short of its first lens rather than broken.
   */
  tableShape(path: readonly number[]): TemplateReply<TableShape | null> {
    const call = (this.editor as { table_shape?: (space: number, path: Uint32Array) => string }).table_shape;
    if (call === undefined) return { status: "ok", node: null };
    return this.handleReply<TableShape | null>(call.call(this.editor, this.space, Uint32Array.from(path)));
  }

  /**
   * One go of the report's walk, answered with one of its four views: the
   * file's format profile, the byte ledger, the extent audit or the
   * directories. The four share the walk, so asking any carries all of them
   * on; `done` on the answer says when to stop. See "Report data from the
   * core" in docs/DESIGN-report-view.md.
   *
   * Null where the `src/pkg` in use was built before the report's calls, the
   * same allowance `tableShape` makes: the report then does without.
   */
  reportStep<T>(call: ReportStep): TemplateReply<T> | null {
    const fn = (this.editor as unknown as Record<string, unknown>)[call];
    if (typeof fn !== "function") return null;
    return this.handleReply<T>((fn as (space: number) => string).call(this.editor, this.space));
  }

  /** How the template reading this document writes its values and finds its
   *  parts, counted over its declarations. Null where the call is missing. */
  templateProfile(): TemplateReply<Profile> | null {
    const fn = (this.editor as unknown as Record<string, unknown>)["template_profile"];
    if (typeof fn !== "function") return null;
    return this.handleReply<Profile>((fn as (space: number) => string).call(this.editor, this.space));
  }

  /** The core's plain sentences about a format, as JSON, or null for a
   *  template with none and where the call is missing. */
  formatAbout(template: string): string | null {
    const fn = (this.editor as unknown as Record<string, unknown>)["format_about"];
    if (typeof fn !== "function") return null;
    const out = (fn as (t: string) => string).call(this.editor, template);
    return out === "" || out === "null" ? null : out;
  }

  /**
   * The rows `from` up to `to` of the pandas frame at `path`, each as one cell
   * a column.
   *
   * Asked through the same cast as `tableShape`, for the same reason: a
   * `src/pkg` built before the core could be asked answers nothing here, and
   * an empty answer is a table with no rows rather than a broken page.
   */
  pickleCells(path: readonly number[], from: number, to: number): TemplateReply<FrameCell[][]> {
    type Call = (space: number, path: Uint32Array, from: number, to: number) => string;
    const call = (this.editor as { pickle_cells?: Call }).pickle_cells;
    if (call === undefined) return { status: "ok", node: [] };
    return this.handleReply<FrameCell[][]>(call.call(this.editor, this.space, Uint32Array.from(path), from, to));
  }

  /**
   * The elements of the folded run at `path` whose bits fall between two
   * offsets, at most `max` of them. One call covers a screenful, the way
   * `spans` does: the run itself is one span saying how many elements it has,
   * and this is what those elements read as over the rows on screen.
   *
   * `path` is a span's own `path` when its `count` is above zero, or a block
   * of a decoded stream's trace.
   */
  /** Where the bits of the JPEG scan at `path` went: per MCU and per 8×8
   *  block, and by kind of code. Null for a field that is not a JPEG scan or
   *  one that did not decode. */
  jpegScan(path: readonly number[]): TemplateReply<JpegScan | null> {
    return this.handleReply<JpegScan | null>(this.editor.jpeg_scan(this.space, Uint32Array.from(path)));
  }

  /** Block `index` of the JPEG scan at `path`, in coding order: every code the
   *  decoder read for it and the 64 coefficients in rows. */
  jpegBlock(path: readonly number[], index: number): TemplateReply<JpegBlock | null> {
    return this.handleReply<JpegBlock | null>(this.editor.jpeg_block(this.space, Uint32Array.from(path), index));
  }

  /** What the program in this file was built to protect itself with: RELRO,
   *  a stack canary, NX, PIE and the rest, each with the bytes that say so.
   *  Null for a file that is not an ELF, PE or Mach-O program. */
  hardening(): TemplateReply<Hardening | null> {
    return this.handleReply<Hardening | null>(this.editor.hardening(this.space));
  }

  runCells(path: readonly number[], fromBit: number, toBit: number, max: number): TemplateReply<Cell[]> {
    return this.handleReply<Cell[]>(this.editor.run_cells(this.space, Uint32Array.from(path), fromBit, toBit, max));
  }

  /** The whole text of a text field, decoded in the field's own encoding. */
  fieldText(path: readonly number[]): TemplateReply<{ text: string; truncated: boolean }> {
    return this.handleReply(this.editor.field_text(this.space, Uint32Array.from(path)));
  }

  /**
   * A field's own bytes, up to `limit`, read where the field actually is.
   *
   * Not `readBits` at the node's offset: a field inside a decoded stream is at
   * an offset of that stream, and the file at the same offset is other bytes.
   */
  fieldBytes(path: readonly number[], limit: number): TemplateReply<{ bytes: number[]; truncated: boolean }> {
    return this.handleReply(this.editor.field_bytes(this.space, Uint32Array.from(path), limit));
  }

  /**
   * Every field between two bit offsets, in order. One call covers what is on
   * screen, so the annotation column costs one round trip per view rather than
   * one per field.
   */
  spans(fromBit: number, toBit: number, max: number): TemplateReply<Span[]> {
    return this.handleReply<Span[]>(this.editor.spans(this.space, fromBit, toBit, max));
  }

  /**
   * How much of the file `spans` has looked through for fields placed away
   * from where they are declared. While it is "going" each question looks
   * further, and "stopped" is a file with more fields than it looks through.
   * `fieldAt` is the way to ask whether a gap is certain.
   */
  placedWalk(): "going" | "whole" | "stopped" {
    return this.editor.placed_walk(this.space) as "going" | "whole" | "stopped";
  }

  /** The field or gap at `fromBit`; see `fieldAt`. */
  fieldAt(fromBit: number, toBit: number): FieldAt {
    return fieldAt(this, fromBit, toBit);
  }

  /**
   * One step of the byte-class scan behind the overview. The node carries
   * everything found so far, so a partial map can be drawn while the rest is
   * read; `done` says when to stop asking. An edit throws the scan away, and
   * the next step starts it over.
   */
  overviewStep(buckets: number): TemplateReply<OverviewState> {
    return this.handleReply<OverviewState>(this.editor.overview_step(this.space, buckets));
  }

  /**
   * One step of the scan over a single block of the file, divided into up to
   * `buckets` of its own. Asking about a different block starts a new scan.
   */
  overviewFocusStep(from: number, to: number, buckets: number): TemplateReply<FocusState> {
    return this.handleReply<FocusState>(this.editor.overview_focus_step(this.space, from, to, buckets));
  }

  /**
   * One step of the walk that totals the file's bits by field kind and type.
   * The node carries the totals so far, so a partial answer can be drawn while
   * the rest is worked out; `done` says when to stop asking. An edit throws the
   * walk away, and the next step starts it over.
   */
  kindTotalsStep(): TemplateReply<KindTotals> {
    return this.handleReply<KindTotals>(this.editor.kind_totals_step(this.space));
  }

  /** What is wrong with what the search bar holds, or "" when nothing is.
   *  `typing` suppresses the one complaint that is not a mistake yet: half a
   *  hex byte, which every valid needle passes through on the way in. */
  checkNeedle(kind: NeedleKind, text: string, typing: boolean): string {
    return this.editor.check_needle(kind, text, typing);
  }

  /**
   * One window of a search. The reply is the usual tri-state: a step, or
   * pending while the bytes it needs are fetched. The caller loops.
   */
  searchStep(needle: Query, from: number): TemplateReply<SearchStep> {
    return this.handleReply<SearchStep>(
      this.editor.search_step(this.space, needle.kind, needle.text, needle.fold, needle.backward, from),
    );
  }

  /** Put bytes where a match was found. */
  replaceAt(at: number, len: number, bytes: Uint8Array): void {
    if (this.refusesEdit()) return;
    this.editor.replace_at(at, len, bytes);
    this.edited();
  }

  /** Fold the edits that follow into one undo step. */
  beginBatch(): void {
    this.editor.begin_batch();
  }

  endBatch(): void {
    this.editor.end_batch();
  }

  /**
   * Which fields settled the shape of the one at `path`, and where this one
   * points if it holds an offset. Usually empty: most fields are placed and
   * sized by the template outright.
   */
  origins(path: readonly number[]): TemplateReply<Origin[]> {
    return this.handleReply<Origin[]>(this.editor.origins(this.space, Uint32Array.from(path)));
  }

  /**
   * The fields that hold the same bytes as the one at `path`, each with how the
   * two compare. Empty for nearly every field. Asked about a JSON value this
   * can read the whole of the memory it describes, so it is for the one field
   * a panel is about, not for a row of a list.
   */
  copies(path: readonly number[]): TemplateReply<FieldCopy[]> {
    return this.handleReply<FieldCopy[]>(this.editor.copies(this.space, Uint32Array.from(path)));
  }

  /**
   * Which run the field at `path` starts in, for a field inside a stream joined
   * from several runs. Null for every other field, and while the answer is
   * still on its way: the panel that asks has nothing to draw meanwhile.
   */
  partOf(path: readonly number[]): JoinedPart | null {
    const r = this.handleReply<JoinedPart | null>(this.editor.part_of(this.space, Uint32Array.from(path)));
    return r.status === "ok" ? r.node : null;
  }

  /**
   * The same for byte `byte` of this document, when it is a stream joined from
   * several runs and opened as a tab of its own. The run's path is a field of
   * the file, not of this tab. Null for every other document.
   */
  partAt(byte: number): JoinedPart | null {
    if (!this.joined) return null;
    const r = this.handleReply<JoinedPart | null>(this.editor.part_at(this.space, byte));
    return r.status === "ok" ? r.node : null;
  }

  /**
   * The same question asked of every field under `path` at once: the fields of
   * the subtree and the connections between them, ready to be laid out.
   *
   * `limit` caps the fields. The walk is breadth-first, so what a cap keeps is
   * the top of the format rather than one deep spine of it, and the answer says
   * how many fields it left out.
   */
  graph(path: readonly number[], limit: number): TemplateReply<FieldGraph> {
    return this.handleReply<FieldGraph>(this.editor.graph(this.space, Uint32Array.from(path), limit));
  }

  /**
   * The format as boxes and arrows: the types the template declares, the fields
   * of each, and which field decides what about which other.
   *
   * About the format, not about this file. Nothing is read, no field is
   * resolved, and the answer is the same for every file the same template
   * opens, so it never comes back pending.
   */
  templateDiagram(open: DiagramOpen = {}): TemplateReply<TemplateDiagram> {
    return this.handleReply<TemplateDiagram>(this.editor.template_diagram(this.space, JSON.stringify(open)));
  }

  /**
   * The open file's nodes counted against the diagram's boxes.
   *
   * Unlike `templateDiagram` this does read the file, so it answers pending
   * while bytes are on their way and the caller asks again once the document
   * says something changed.
   *
   * `limit` caps the nodes walked; the answer says whether it stopped short.
   */
  /** One go of the count of this file against the diagram's boxes, carried on
   *  from the last. `limit` is how many fields it may have counted in all. */
  diagramCensus(limit: number): TemplateReply<DiagramCensus> {
    return this.handleReply<DiagramCensus>(this.editor.diagram_census(this.space, limit));
  }

  /**
   * The HDF5 version 1 B-tree the field at `path` belongs to, walked.
   *
   * `path` is where the cursor is, which is usually not a node of a tree; the
   * core works out which tree that means. Null for a file with no such tree,
   * and for every format that is not HDF5.
   *
   * `limit` caps the nodes walked. A group holding a million links has a
   * quarter of a million link tables, and the reply says how many children it
   * left out rather than growing without end.
   */
  btree(path: readonly number[], limit: number): TemplateReply<Tree | null> {
    return this.handleReply<Tree | null>(this.editor.btree(this.space, Uint32Array.from(path), limit));
  }

  /**
   * The relationships behind the shape of the field at `path`, written out
   * with the numbers in them. Empty for a field the template placed and sized
   * outright, and for one whose expression the core has no notation for.
   */
  relations(path: readonly number[]): TemplateReply<Relation[]> {
    return this.handleReply<Relation[]>(this.editor.relations(this.space, Uint32Array.from(path)));
  }

  /**
   * How the field at `path` was placed, and how its length was settled.
   *
   * Answered for every field, which is what tells it from `origins`: a `u32` in
   * a header has no origins and is still where it is for a reason, and the
   * reason is that the field in front of it ended there.
   */
  shape(path: readonly number[]): TemplateReply<Shape> {
    return this.handleReply<Shape>(this.editor.shape(this.space, Uint32Array.from(path)));
  }

  /**
   * What the field at `path` checks, or null when it checks nothing.
   *
   * Cheap enough to ask of every field the cursor lands on: no byte of the run
   * it covers is read. `covered_bytes` is what to decide on before calling
   * `runCheck`, which does the reading.
   */
  checkOf(path: readonly number[]): TemplateReply<FieldCheck | null> {
    return this.handleReply<FieldCheck | null>(this.editor.check_of(this.space, Uint32Array.from(path)));
  }

  /**
   * The moment the field at `path` means, or null when it means none.
   *
   * Cheap enough to ask of every field the cursor lands on: the field's own
   * bytes are read, which the value row has already paid for, and nothing else
   * is. The stored number is not in the answer, because it is on the value row
   * already and this is an addition to it.
   */
  timeOf(path: readonly number[]): TemplateReply<FieldTime | null> {
    return this.handleReply<FieldTime | null>(this.editor.time_of(this.space, Uint32Array.from(path)));
  }

  /**
   * Take the checksum at `path` and compare it with what the file wrote. Null
   * when the field checks nothing.
   *
   * This reads the covered bytes, and unpacks the covered stream where the sum
   * is over what a run comes to rather than over the run, so it is asked for
   * rather than done on the way past. A run whose bytes have not arrived is
   * `pending` like any other read; a check that cannot be made at all is an
   * error with the reason in it.
   */
  runCheck(path: readonly number[]): TemplateReply<Verdict | null> {
    return this.handleReply<Verdict | null>(this.editor.run_check(this.space, Uint32Array.from(path)));
  }

  /**
   * `runCheck` asked until it answers: again after a "working" reply, and
   * once the chunks a "pending" one names have loaded. The core reads a run
   * longer than a window of the chunk store a window at a time, over several
   * asks. Gives up the way Open unpacked does (see `waitToOpen`), with a
   * "pending" answer, with two differences. Each answer carries how far a
   * pass it waits on has got, when it waits on one, as Open unpacked's do.
   * And the backstop is the file's `roundLimit` rather than `MAX_ROUNDS`: a
   * check over a long run, read a window at a time with no pass to report
   * progress, takes a round for each window, and a run of 512 MiB can be
   * more windows than that.
   */
  runCheckLoaded(path: readonly number[]): Promise<TemplateReply<Verdict | null>> {
    const ask = (): OpenStep<TemplateReply<Verdict | null>> => {
      const raw = JSON.parse(this.editor.run_check(this.space, Uint32Array.from(path))) as RawReply<Verdict | null>;
      const r = this.settle(raw);
      if (raw.status === "pending") return { kind: "pending", chunks: raw.chunks, unpacking: this.unpacking() };
      if (r.status === "working") return { kind: "working", unpacking: this.unpacking() };
      return { kind: "done", value: r };
    };
    return new Promise((resolve, reject) => {
      waitToOpen(
        ask(),
        ask,
        (chunks) => this.fileChunks(chunks),
        {
          live: () => true,
          working: () => {},
          loading: () => {},
          done: resolve,
          lost: () => resolve({ status: "pending", reachedBytes: 0 }),
          failed: reject,
        },
        { limit: this.roundLimit() },
      );
    });
  }

  /** What the type at `path` permits: enum values, magic bytes, flag bits. */
  /** `atBits` is where the cursor is; only a block of packed weights uses it,
   *  to say which weight the reader is standing on. */
  typeInfo(path: readonly number[], atBits = -1): TemplateReply<TypeInfo> {
    return this.handleReply<TypeInfo>(this.editor.type_info(this.space, Uint32Array.from(path), atBits));
  }

  /**
   * What tool produced this file, from the Detect It Easy signature rules.
   *
   * Which rules are worth fetching depends on what the file is, and both
   * bundles are only worth fetching for the files they describe. A DOS
   * executable is asked about at its entry point; a .COM has no header to say
   * it is one, so the format's own limit stands in: it is loaded whole into a
   * single 64 KiB segment, and anything larger is not one.
   */
  async detectTools(identified: boolean): Promise<ToolMatch[]> {
    const n = Math.min(IDENTIFY_WINDOW, this.lengthBytes);
    if (n === 0) return [];
    await this.ensureRange(0, n);
    const first = this.read(0, n);
    if (!first.complete) return [];
    let bytes = first.bytes;
    const bundles: string[] = [];
    const mz = bytes[0] === 0x4d && bytes[1] === 0x5a;
    if (mz) {
      // Both start MZ. Which rules apply is decided by whether there is a PE
      // header where the DOS header points, the same question the built-in
      // sniffer asks.
      const byteAt = (i: number): number => bytes[i] ?? 0;
      const at = byteAt(0x3c) + (byteAt(0x3d) << 8) + (byteAt(0x3e) << 16) + byteAt(0x3f) * 0x1000000;
      const pe = at + 4 <= bytes.length && byteAt(at) === 0x50 && byteAt(at + 1) === 0x45 && byteAt(at + 2) === 0 && byteAt(at + 3) === 0;
      bundles.push(pe ? "pe.sig" : "msdos.sig");
      // A DOS program is asked about further in than the 64 KiB an unknown
      // format is identified from. A Windows one is not: its rules read the
      // section table, which is in the header either way.
      const want = Math.min(DOS_WINDOW, this.lengthBytes);
      if (!pe && want > n) {
        await this.ensureRange(0, want);
        const wider = this.read(0, want);
        if (wider.complete) bytes = wider.bytes;
      }
    }
    // A .COM is bytes with no header at all, so nothing but its size and its
    // name suggest one. Asking for every unknown small file would be worse.
    if (!mz && this.lengthBytes <= COM_LIMIT && (!identified || this.name.toLowerCase().endsWith(".com"))) {
      bundles.push("com.sig");
    }
    const out: ToolMatch[] = [];
    for (const bundle of bundles) {
      const rules = await fetchRules(bundle);
      if (rules === null) continue;
      out.push(...(JSON.parse(this.editor.detect_tools(rules, bytes)) as ToolMatch[]));
    }
    return out;
  }

  /**
   * The formats in the signature database whose patterns this file matches,
   * best first, or null when the database could not be fetched. Only the file
   * itself: unpacked bytes were named by the stream
   * that holds them, and have no name of their own to check an extension
   * against.
   */
  async signatureMatches(): Promise<SigVerdict | null> {
    if (this.space !== 0) return null;
    const n = Math.min(IDENTIFY_WINDOW, this.lengthBytes);
    if (n === 0) return null;
    const signatures = await loadSignatures();
    if (signatures === null) return null;
    // The patterns measured from the end reach back at most a KiB and a bit.
    const tailLen = Math.min(SIGNATURE_TAIL, this.lengthBytes);
    const tailAt = this.lengthBytes - tailLen;
    await Promise.all([this.ensureRange(0, n), this.ensureRange(tailAt, tailLen)]);
    const head = this.read(0, n);
    const tail = this.read(tailAt, tailLen);
    if (!head.complete || !tail.complete) return null;
    const matches = matchFormats(signatures.index, { head: head.bytes, tail: tail.bytes, name: this.name });
    return { matches, fetched: signatures.fetched, extension: extensionOf(this.name) };
  }

  /** Path of the deepest template field covering `bitOffset`. */
  locate(bitOffset: number): TemplateReply<number[]> {
    return this.handleReply<number[]>(this.editor.locate(this.space, bitOffset));
  }

  /**
   * Write `text` into the field at `path`, encoded as that field's type. A
   * fixed-width field is written over in place, so nothing after it shifts;
   * a JSON value is as long as the text it holds, so a longer or shorter one
   * moves everything after it along, as one undo step.
   * A "pending" reply means the field's position could not be worked out yet;
   * the chunks are on their way and the caller should ask again.
   */
  writeNode(path: readonly number[], text: string): TemplateReply<WrittenRange> {
    if (this.refusesEdit()) return { status: "error", message: this.readOnlyText() };
    const r = this.handleReply<WrittenRange>(this.editor.write_node(this.space, Uint32Array.from(path), text));
    if (r.status === "ok") this.edited();
    return r;
  }

  /** Synchronous read. Missing chunks are zero and fetched in the background.
   *  Bytes that cannot be made are zero too, and named in `unreadable`. */
  read(at: number, len: number): ReadResult {
    const bytes = new Uint8Array(len);
    const missing = this.editor.read_bytes(this.space, at, bytes);
    this.fetchChunks(missing);
    const unreadables = missing.length === 0 ? this.unreadablesIn(at, len) : [];
    const unreadable = unreadables[0] ?? null;
    return { bytes, complete: missing.length === 0 && unreadable === null, unreadable, unreadables };
  }

  /** Synchronous read of `nBits` starting at any bit, packed MSB first. */
  readBits(atBit: number, nBits: number): ReadResult {
    const bytes = new Uint8Array(Math.ceil(nBits / 8));
    const missing = this.editor.read_bits(this.space, atBit, nBits, bytes);
    this.fetchChunks(missing);
    const first = Math.floor(atBit / 8);
    const unreadable = missing.length === 0 ? this.unreadableIn(first, Math.ceil((atBit + nBits) / 8) - first) : null;
    return { bytes, complete: missing.length === 0 && unreadable === null, unreadable };
  }

  /** The bytes of `[at, at + len)` that a read just gave zeroes for because
   *  they cannot be made. Asked only of a joined stream's tab, the one kind
   *  of document that can have any, and only after a read that found no
   *  chunk missing. */
  private unreadableIn(at: number, len: number): Unreadable | null {
    if (!this.joined || this.space === 0 || len <= 0) return null;
    const r = JSON.parse(this.editor.unreadable(this.space, at, len)) as RawReply<Unreadable | null>;
    return r.status === "ok" ? r.node : null;
  }

  /** Every stretch of a stream joined by number that no part gives, as it is
   *  now: `joinedFacts` has them as they were when the tab was opened, and an
   *  edit to the file can fill one in. None for any other document. */
  holes(): readonly Unreadable[] {
    return this.joinedFacts === null ? [] : this.unreadablesIn(0, this.lengthBytes);
  }

  /** The same for the joined stream at `path`, which is not open as a tab, and
   *  how many bytes it has. A null node for any other field. */
  holesOf(path: readonly number[]): TemplateReply<{ readonly len: number; readonly holes: readonly Unreadable[] } | null> {
    return this.handleReply(this.editor.stream_holes(this.space, Uint32Array.from(path)));
  }

  /** Every stretch of `[at, at + len)` that cannot be made, in order, each
   *  as the core gives it: a stretch may start before `at` or end after the
   *  range. Asked one stretch at a time from where the last one ended. */
  private unreadablesIn(at: number, len: number): readonly Unreadable[] {
    const found: Unreadable[] = [];
    const end = at + len;
    let from = at;
    while (from < end) {
      const u = this.unreadableIn(from, end - from);
      if (u === null) break;
      found.push(u);
      const next = u.at + u.len;
      if (next <= from) break;
      from = next;
    }
    return found;
  }

  /**
   * Read `count` chunks from `from` onwards in a single go, skipping any that
   * are already here or already on their way. One read of three megabytes
   * costs about what one read of sixty-four kilobytes costs, and the file is
   * being walked forwards, so this is most of what makes a large file open in
   * seconds rather than minutes.
   *
   * Always chunks of the file, and asked about by the file's number: see
   * `fetchChunks`.
   */
  private fetchRun(from: number, count: number): void {
    const total = Math.ceil(this.blob.size / CHUNK_SIZE);
    let start = from;
    while (start < from + count && start < total && (this.inflight.has(start) || this.editor.has_chunk(0, start))) {
      start += 1;
    }
    let end = start;
    while (end < from + count && end < total && !this.inflight.has(end) && !this.editor.has_chunk(0, end)) {
      end += 1;
    }
    if (end <= start) return;
    this.fetchStretch(start, end);
  }

  /**
   * Start reading `chunks` of the file, one read for each stretch of
   * neighbours among them, and skip any that are on their way already. A
   * span of a stream is up to 256 chunks of its run, and reading those one
   * by one was 256 reads and 256 redraws, each redraw copying the chunks
   * that had arrived so far.
   *
   * The store is not asked whether it has them: the core named them as
   * missing, and the redraw at the end of the read is what the view that
   * asked is waiting for. `fileChunks`, which waits on the reads itself,
   * leaves out the chunks the store has.
   *
   * A chunk is always the file's, whichever document asks. What a tab is
   * missing is chunks of the file under its stream, never bytes of the
   * stream itself, and a stream read by the template it declared is read in
   * the file's reading, which asks for bytes of the file: the fields outside
   * the stream that size it, and the runs a joined stream is kept in.
   * Reading ahead can run off the end, and a chunk past the end is not a
   * chunk: feeding an empty one would look like bytes that are all zero, so
   * `stretches` leaves it out.
   */
  private fetchChunks(chunks: Iterable<number>): void {
    const total = Math.ceil(this.blob.size / CHUNK_SIZE);
    const skip = (c: number): boolean => this.inflight.has(c);
    for (const [start, end] of stretches({ chunks, total, skip, most: STRETCH_CHUNKS })) this.fetchStretch(start, end);
  }

  /**
   * Read chunks `start` up to `end` of the file in one read, feed each one
   * in, and say so once, when they all have. Each chunk is marked as on its
   * way until then. A read that fails rejects with a `ReadFailure` naming
   * the whole stretch, which is the read that failed.
   */
  private fetchStretch(start: number, end: number): void {
    const at = start * CHUNK_SIZE;
    const stop = Math.min(end * CHUNK_SIZE, this.blob.size);
    const read = Promise.resolve(this.blob.slice(at, stop).arrayBuffer()).then(
      (buf) => {
        const bytes = new Uint8Array(buf);
        for (let c = start; c < end; c++) {
          const off = (c - start) * CHUNK_SIZE;
          if (off >= bytes.length) break;
          this.editor.feed_chunk(c, bytes.subarray(off, Math.min(off + CHUNK_SIZE, bytes.length)));
        }
      },
      (e: unknown) => {
        throw new ReadFailure(at, stop - at, e);
      },
    );
    for (let c = start; c < end; c++) this.inflight.set(c, read);
    void read.finally(() => {
      for (let c = start; c < end; c++) this.inflight.delete(c);
      this.notify();
    });
  }

  /**
   * Resolve once chunks `chunks` of the file are here, for a caller that asks
   * again then rather than on the next change. The chunks a pending reply
   * names are the file's whichever document asked, and `handleReply` has
   * already started reading them, so this waits on those reads and starts
   * only the ones that are not under way, a stretch of neighbours at a time
   * (`fetchChunks`). Rejects with a `ReadFailure` when one cannot be read.
   *
   * Resolving does not promise the chunks are still here when the caller
   * asks: the store keeps `CHUNK_CAPACITY` of them, and a stream that needs
   * more than that at once pushes out its own first chunks.
   */
  async fileChunks(chunks: readonly number[]): Promise<void> {
    const absent = chunks.filter((c) => !this.editor.has_chunk(0, c));
    this.fetchChunks(absent);
    // One read can carry many of them, so each read is waited on once.
    const reads = new Set<Promise<void>>();
    for (const c of absent) {
      const read = this.inflight.get(c);
      if (read !== undefined) reads.add(read);
    }
    await Promise.all(reads);
  }

  /**
   * What this file turned out to be a dump of, or null. Only asked of a file
   * small enough to read in one go: a dump is text, and text that is a dump of
   * anything worth opening is a few times the size of what it describes.
   */
  async dumpScan(): Promise<DumpScan | null> {
    if (this.lengthBytes === 0 || this.lengthBytes > DUMP_LIMIT) return null;
    await this.ensureRange(0, this.lengthBytes);
    const got = this.read(0, this.lengthBytes);
    if (!got.complete) return null;
    const text = dump_scan(got.bytes);
    return text === "" ? null : (JSON.parse(text) as DumpScan);
  }

  /** The bytes a dump describes, ready to open as a document of their own. */
  async dumpBytes(): Promise<Uint8Array> {
    await this.ensureRange(0, this.lengthBytes);
    const got = this.read(0, this.lengthBytes);
    return got.complete ? dump_bytes(got.bytes) : new Uint8Array();
  }

  /**
   * Typed text as the bytes it is in the file's encoding, or the character the
   * encoding has no room for. `chosen` is what the reader picked, `settled` is
   * what the file was read as when they picked nothing.
   */
  encodeText(chosen: string, settled: string, text: string): TextEncoded {
    return JSON.parse(text_encode(chosen, settled, text)) as TextEncoded;
  }

  /**
   * What a run of bytes says, read every way text can be read. Empty while the
   * bytes are still being fetched, in which case ask again once they are.
   */
  selectionText(atByte: number, len: number, first: string, pageA: string, pageB: string): SelectionText | null {
    const got = this.editor.selection_text(this.space, atByte, len, first, pageA, pageB);
    return got === "" ? null : (JSON.parse(got) as SelectionText);
  }

  /**
   * The same run of bytes written as a string literal in `lang`, or null while
   * the bytes are still being fetched. Cut to the same length the readings
   * are, so both are saying the same run.
   */
  selectionLiteral(atByte: number, len: number, lang: string): string | null {
    const got = this.editor.selection_literal(this.space, atByte, len, lang);
    return got === "" ? null : got;
  }

  /** How the file reads as text. Pass "" to let the file decide. */
  async textReading(encoding: string): Promise<TextReading> {
    await this.ensureRange(0, Math.min(64, this.lengthBytes));
    return JSON.parse(this.editor.text_reading(encoding)) as TextReading;
  }

  /**
   * Lines starting at `from`, which must be where a line starts. A window
   * needing chunks that are not here yet asks for them and tries again.
   *
   * The core stops at the first chunk it has not got, so a batch of lines
   * spanning a lot of file takes as many rounds as it takes: a screenful of
   * four-kilobyte lines is a megabyte, which is a round for every window of
   * it. What is not allowed is going round without getting anywhere, so a
   * round that asks again for a chunk loaded for this batch is where this
   * gives up rather than spins (`untilLoaded`).
   */
  async textWindow(encoding: string, from: number, want: number): Promise<TextWindow> {
    const got = await this.untilLoaded(() => {
      const w = JSON.parse(this.editor.text_window(this.space, encoding, from, want)) as TextWindow;
      return { value: w, missing: w.missing };
    });
    return got.complete ? got.value : { lines: [], missing: got.value.missing, next: from };
  }

  /**
   * Where every line in `[from, to)` starts, `from` included, which must be
   * where a line starts. The core caps how far one call scans, so `next` is
   * what the caller carries on from rather than `to`.
   */
  async textIndex(encoding: string, from: number, to: number): Promise<TextIndex> {
    const got = await this.untilLoaded(() => {
      const packed = this.editor.text_index(this.space, encoding, from, to);
      const count = packed[4] ?? 0;
      const missing = count === 0 ? [] : Array.from(packed.subarray(5, 5 + count));
      this.readAhead(missing);
      return { value: packed, missing };
    });
    if (!got.complete) return { starts: new Float64Array(), next: from, lf: 0, cr: 0, crlf: 0 };
    const packed = got.value;
    return {
      next: packed[0] ?? from,
      lf: packed[1] ?? 0,
      cr: packed[2] ?? 0,
      crlf: packed[3] ?? 0,
      starts: packed.subarray(5),
    };
  }

  /**
   * Where the line holding `at` starts, and `lines` line starts back from it.
   * The core reads back a line at a time and stops at the first chunk it has
   * not got, so going back over many lines can take a round for each window
   * of them. Gives up, with both at `at`, by the rule `textWindow` uses.
   */
  async textBack(encoding: string, at: number, lines: number): Promise<TextBack> {
    const got = await this.untilLoaded(() => {
      const b = JSON.parse(this.editor.text_back(this.space, encoding, at, lines)) as TextBack;
      return { value: b, missing: b.missing };
    });
    return got.complete ? got.value : { start: at, back: at, missing: [] };
  }

  /**
   * Strings found from `from` onwards, for a file with no template and no
   * encoding of its own. `from` is zero or whatever the last scan said to
   * carry on from, never an offset picked out of the air.
   *
   * The same retry loop as `textWindow`: the core stops at the first chunk it
   * has not got, and a round that asks again for a chunk loaded for this
   * scan gives up rather than spins. Giving up comes back as no hits and no
   * progress, which the strings view takes as the end of the scan, so a scan
   * that keeps loading chunks it has not loaded before is never stopped part
   * way by a count of rounds.
   */
  async stringsScan(from: number, want: number, opts: StringScanOpts): Promise<StringScan> {
    const encodings = opts.encodings.join(",");
    if (encodings === "") return { hits: [], missing: [], next: this.lengthBytes };
    const got = await this.untilLoaded(() => {
      const s = JSON.parse(this.editor.strings_scan(this.space, from, want, opts.minChars, encodings)) as StringScan;
      this.readAhead(s.missing);
      return { value: s, missing: s.missing };
    });
    return got.complete ? got.value : { hits: [], missing: got.value.missing, next: from };
  }

  /**
   * Resolve once every chunk covering [at, at+len) is loaded. On an unpacked
   * stream's tab, see `ensureTabRange`.
   */
  async ensureRange(at: number, len: number): Promise<void> {
    if (!this.isFile) return this.ensureTabRange(at, len);
    const first = Math.floor(at / CHUNK_SIZE);
    const last = Math.floor((at + len - 1) / CHUNK_SIZE);
    const waits: Promise<void>[] = [];
    for (let c = first; c <= last; c++) {
      if (!this.editor.has_chunk(this.space, c)) {
        waits.push(this.loadChunk(c).catch((e: unknown) => {
          throw new ReadFailure(c * CHUNK_SIZE, Math.min(CHUNK_SIZE, this.blob.size - c * CHUNK_SIZE), e);
        }));
      }
    }
    await Promise.all(waits);
  }

  /**
   * `ensureRange` on a tab. A tab's own store answers that it has every chunk,
   * and the bytes it is missing are chunks of the file under the stream. So
   * read the range, load the file chunks the read names, and read again, until
   * the read is complete. Stops by the rule in `untilLoaded` when a chunk
   * loaded here is asked for again: the range needs more of the file at once
   * than the store keeps, and the caller's own read comes back incomplete.
   * A caller that wants the bytes of a long range reads them with
   * `readLoaded` instead, which reads it in pieces.
   */
  private async ensureTabRange(at: number, len: number): Promise<void> {
    const bytes = new Uint8Array(len);
    await this.untilLoaded(() => ({ value: null, missing: Array.from(this.editor.read_bytes(this.space, at, bytes)) }));
  }

  /**
   * The bytes in `[at, at + len)` once their chunks of the file have loaded,
   * and whether they all did. `complete` is false when the wait gave up: a
   * piece needed more of the file at once than the store keeps. It is false
   * too when some of the bytes cannot be made, which `unreadable` names: a
   * part of a joined stream that will not unpack.
   *
   * Read a piece at a time (`readInPieces`, with pieces of `PIECE_BYTES`),
   * since a long range may never be in the store all at once: on a tab, a
   * range whose compressed input is longer than the store, and on the file,
   * a range longer than the store. Each piece is read, the chunks of the
   * file it names are loaded, and it is read again until it is complete.
   * Rejects with a `ReadFailure` when a chunk cannot be read.
   */
  readLoaded(at: number, len: number): Promise<ReadResult> {
    return readInPieces({
      at,
      len,
      read: (from, out) => Array.from(this.editor.read_bytes(this.space, from, out)),
      unreadable: (from, n) => this.unreadableIn(from, n),
      load: (chunks) => this.fileChunks(chunks),
      wait: this.chunkWait(),
    });
  }

  /**
   * Ask until the answer is missing no chunks of the file, loading the ones
   * each answer names, as the loops here that read and read again do.
   *
   * A round that asks again for a chunk this wait has loaded ends it: the
   * chunk was pushed out of the store before the core could use it. Every
   * other round loads chunks this wait has not loaded before, so a wait that
   * keeps moving goes on as long as it takes, up to as many rounds as the
   * file has chunks (`roundLimit`). One round loads at most half the store.
   */
  private untilLoaded<T>(ask: () => Asked<T>): Promise<{ readonly value: T; readonly complete: boolean }> {
    return askUntilLoaded({ ask, load: (chunks) => this.fileChunks(chunks), wait: this.chunkWait() });
  }

  /**
   * Start reading `READ_AHEAD` chunks of the file from the first chunk in
   * `missing`, for a scan that reads front to back and stops at the first
   * chunk it has not got. Without this, a scan of a large file loads one
   * 64 KiB chunk per round. The wait still loads only the chunks named, and
   * finds the ones after them already here or on their way.
   */
  private readAhead(missing: readonly number[]): void {
    const first = missing[0];
    if (first !== undefined) this.fetchRun(first, READ_AHEAD);
  }

  /** A new wait for chunks of the file, for `untilLoaded` and `readLoaded`. */
  private chunkWait(): ChunkWait {
    return new ChunkWait({ limit: this.roundLimit(), most: ROUND_CHUNKS });
  }

  /** The backstop for a wait over this file (see `roundLimit`). */
  roundLimit(): number {
    return roundLimit(this.blob.size, CHUNK_SIZE);
  }

  private loadChunk(chunk: number): Promise<void> {
    const start = chunk * CHUNK_SIZE;
    return Promise.resolve(this.blob.slice(start, Math.min(start + CHUNK_SIZE, this.blob.size)).arrayBuffer()).then(
      (buf) => {
        this.editor.feed_chunk(chunk, new Uint8Array(buf));
      },
    );
  }

  /** The runs this document is made of as it stands. See `editmap.ts`. What an
   *  unpacked stream holds is not edited, and is one run. */
  runs(): Runs {
    return this.isFile && this.modified ? new Runs(this.editor.save_plan()) : Runs.whole(this.lengthBytes);
  }

  /**
   * Where byte `at` of this document is in the source it was opened from, when
   * it is an unchanged byte of that source: the same number until an edit
   * inserts, deletes or overwrites, and after one, wherever the unchanged
   * stretch holding it came from. Null for a byte that was typed or pasted.
   */
  sourceByteOf(at: number): number | null {
    if (!this.modified) return at;
    const plan = this.editor.save_plan();
    for (let i = 0; i < plan.length; i += 4) {
      const [kind, docOff, srcOff, len] = [plan[i] ?? 0, plan[i + 1] ?? 0, plan[i + 2] ?? 0, plan[i + 3] ?? 0];
      if (at >= docOff && at < docOff + len) return kind === 0 ? srcOff + (at - docOff) : null;
    }
    return null;
  }

  /**
   * Whether bytes `from` to `from + len` of the source this document was
   * opened from are all still in it, unchanged: nothing typed over them, cut
   * out of them or pasted in their place. Bytes moved by an edit elsewhere
   * still count as unchanged.
   */
  sourceRangeIntact(from: number, len: number): boolean {
    if (!this.modified || len === 0) return true;
    const plan = this.editor.save_plan();
    let kept = 0;
    for (let i = 0; i < plan.length; i += 4) {
      const [kind, srcOff, pieceLen] = [plan[i] ?? 0, plan[i + 2] ?? 0, plan[i + 3] ?? 0];
      if (kind !== 0) continue;
      kept += Math.max(0, Math.min(from + len, srcOff + pieceLen) - Math.max(from, srcOff));
    }
    return kept === len;
  }

  /**
   * Build the saved file as a Blob of lazy parts. Unchanged stretches of the
   * original are referenced, not copied, so this works for any file size.
   *
   * `source` stands in for the file the document was opened from, byte for
   * byte at the same offsets: an archive built from a folder saves with the
   * CRC-32s it opened without.
   */
  async buildOutput(source: Pick<ByteSource, "slice"> = this.blob): Promise<Blob> {
    const plan = this.editor.save_plan();
    const add = this.editor.add_bytes();
    const parts: BlobPart[] = [];
    for (let i = 0; i < plan.length; i += 4) {
      const kind = plan[i] ?? 0;
      const docOff = plan[i + 1] ?? 0;
      const srcOff = plan[i + 2] ?? 0;
      const len = plan[i + 3] ?? 0;
      if (kind === 0) {
        const part = source.slice(srcOff, srcOff + len);
        if (part instanceof Blob) {
          parts.push(part); // lazy reference, nothing copied
        } else {
          // Non-Blob sources (dev synthetic files) must be read; keep pieces bounded.
          const STEP = 16 * 1024 * 1024;
          for (let o = 0; o < len; o += STEP) {
            parts.push(await source.slice(srcOff + o, srcOff + Math.min(len, o + STEP)).arrayBuffer());
          }
        }
      } else if (kind === 1) {
        parts.push(add.slice(srcOff, srcOff + len));
      } else {
        // Bit-unaligned stretch: read it through the piece table in chunks.
        const STEP = 4 * 1024 * 1024;
        for (let o = 0; o < len; o += STEP) {
          const n = Math.min(STEP, len - o);
          await this.ensureRange(docOff + o, n);
          let { bytes, complete } = this.read(docOff + o, n);
          if (!complete) {
            // Chunks were evicted between load and read; one retry covers it.
            await this.ensureRange(docOff + o, n);
            ({ bytes, complete } = this.read(docOff + o, n));
          }
          if (!complete) throw new ReadFailure(docOff + o, n, "Chunks were evicted before they could be used.");
          parts.push(new Uint8Array(bytes) as Uint8Array<ArrayBuffer>);
        }
      }
    }
    return new Blob(parts, { type: "application/octet-stream" });
  }

  overwrite(at: number, data: Uint8Array): void {
    if (this.refusesEdit()) return;
    this.editor.overwrite_bytes(at, data);
    this.edited();
  }
  /** Overwrite that joins the previous edit's undo step. */
  amendOverwrite(at: number, data: Uint8Array): void {
    if (this.refusesEdit()) return;
    this.editor.amend_overwrite_bytes(at, data);
    this.edited();
  }
  insert(at: number, data: Uint8Array): void {
    if (this.refusesEdit()) return;
    this.editor.insert_bytes(at, data);
    this.edited();
  }
  delete(at: number, n: number): void {
    if (this.refusesEdit()) return;
    this.editor.delete_bytes(at, n);
    this.edited();
  }
  overwriteBits(atBit: number, data: Uint8Array, n: number): void {
    if (this.refusesEdit()) return;
    this.editor.overwrite_bits(atBit, data, n);
    this.edited();
  }
  insertBits(atBit: number, data: Uint8Array, n: number): void {
    if (this.refusesEdit()) return;
    this.editor.insert_bits(atBit, data, n);
    this.edited();
  }
  deleteBits(atBit: number, n: number): void {
    if (this.refusesEdit()) return;
    this.editor.delete_bits(atBit, n);
    this.edited();
  }
  undo(): void {
    if (this.refusesEdit()) return;
    if (this.editor.undo()) this.edited();
  }
  redo(): void {
    if (this.refusesEdit()) return;
    if (this.editor.redo()) this.edited();
  }

  /**
   * The node this space was unpacked or joined from, as the editor keeps it:
   * a path in the reading that opened the stream, which is the file's or a
   * recognised stream's (a tar inside a gzip file has a reading of its own).
   * Empty for the file and for a space that is no longer open.
   *
   * Usually the same as `origin`, which is the path in the tab the stream was
   * opened from. The two differ for a stream opened from a tab that has no
   * reading of its own, one read by the template its stream declared: that
   * tab's paths start at its stream, and this path starts where the reading
   * starts. The lineage breadcrumb (`viz/lineage.ts`) walks this one.
   */
  spaceOrigin(): number[] {
    return this.space === 0 ? [] : Array.from(this.editor.space_origin(this.space));
  }
}
