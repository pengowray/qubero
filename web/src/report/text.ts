// Every string the report view shows, in one place.
//
// Headings are generated and each states a fact with its number, never a fixed
// name for the section: "Where the 5,770 bytes go", not "Overview". The core
// hands over facts and this file writes the words, as `time.rs` and
// `problem.rs` have it for the rest of the app.

import type { CodecKind } from "../doc.ts";
import { formatBytes, percentText } from "../format.ts";
import { codecWords, DECODED_REFUSED, unknownRefusal, type CodecWords } from "../strings.ts";
import { isRefusalTag } from "../refusaltags.ts";
import type { UnreadTotal } from "../unreadable.ts";
import type { ExtentCheck } from "./coredata.ts";
import { durationText } from "../timetext.ts";

/** `1 byte`, `5,770 bytes`. */
export function bytesText(n: number): string {
  return n === 1 ? "1 byte" : `${n.toLocaleString()} bytes`;
}

/** A size in bits, in bytes where it is whole bytes. */
export function bitsText(bits: number): string {
  if (bits % 8 === 0) return bytesText(bits / 8);
  return bits === 1 ? "1 bit" : `${bits.toLocaleString()} bits`;
}

/** A file's size as a reader says it: the exact count for a small file, the
 *  rounded size first for a large one, with the count after it. */
export function fileSizeText(n: number): string {
  return n < 10 * 1024 ? bytesText(n) : `${formatBytes(n)} (${bytesText(n)})`;
}

/** `48% of the file`. */
export function shareOfFile(part: number, whole: number): string {
  return `${percentText(part, whole)} of the file`;
}

/** A count and its noun, with the noun's plural. */
export function counted(n: number, noun: string): string {
  return `${n.toLocaleString()} ${n === 1 ? noun : pluralOf(noun)}`;
}

/** `1 run of text`, `12 runs of text`. */
function runsOfText(n: number): string {
  return `${n.toLocaleString()} ${n === 1 ? "run" : "runs"} of text`;
}

/** The verb that agrees with a count: `1 entry points`, `4 entries point`. */
export function agree(n: number, one: string, many: string): string {
  return n === 1 ? one : many;
}

export function pluralOf(noun: string): string {
  if (/[^aeiou]y$/.test(noun)) return `${noun.slice(0, -1)}ies`;
  if (/(s|x|z|ch|sh)$/.test(noun)) return `${noun}es`;
  return `${noun}s`;
}

/** Items joined with commas and a final "and", serial comma included. */
export function listText(items: readonly string[]): string {
  if (items.length <= 1) return items[0] ?? "";
  if (items.length === 2) return `${items[0]} and ${items[1]}`;
  return `${items.slice(0, -1).join(", ")}, and ${items[items.length - 1]}`;
}

/** What the upright lines on the extent figure mark. */
function extentMarks(parent: boolean, file: boolean): string {
  if (parent && file) return "The lines mark the end of its parent and the end of the file.";
  if (parent) return "The line marks the end of its parent.";
  if (file) return "The line marks the end of the file.";
  return "";
}

export const RV = {
  /** The main view's button, beside Hex, Listing, Text, Strings, and Diagram. */
  button: "Report",
  buttonTitle: "A report on this file: what it holds, where its bytes go, and what is wrong with it",
  regionLabel: "Report on this file",

  // ----- 1. the title line -----
  /** What identified the file, after its size and format on the title line. */
  identifiedByTemplate: (label: string): string => `Identified by the ${label} template`,
  identifiedByKaitai: (label: string): string => `Read with the Kaitai Struct description ${label}`,
  identifiedByImhex: (label: string): string => `Read with the ImHex pattern ${label}`,
  identifiedByRule: "Identified by a file(1) rule",
  identifiedBySignature: "Identified by its signature bytes",
  notIdentified: "Format not identified",
  /** The link to the format's article, for a reader who wants more than the
   *  sentences under the title. */
  wikipediaTitle: (article: string): string => `Wikipedia: ${article}`,

  // ----- 2. what the format is -----
  /** Shown when the core has no sentences for the format but the file(1)
   *  rules described the file. */
  fileRuleSays: "The file(1) rules describe it as:",

  // ----- 3. the facts table -----
  factSize: "Size",
  factParts: "Parts",
  factPicture: "Picture",
  factFindings: "Findings",
  factDescribed: "Described by the template",
  pictureSize: (w: number, h: number): string => `${w.toLocaleString()} × ${h.toLocaleString()} pixels`,
  /** After the parts named in the facts table, the parts past the ones named. */
  partsMore: (n: number): string => `and ${counted(n, "other part")}`,
  noFindings: "None found",
  described: (covered: number, total: number, done: boolean): string =>
    `${bytesText(covered)} of ${bytesText(total)} (${percentText(covered, total)})${done ? "" : " so far"}`,

  // ----- 4. findings -----
  findingsHeading: (parts: readonly string[]): string => sentenceCase(listText(parts)),
  findingInvalid: (n: number): string => counted(n, "invalid value"),
  /** Bytes of a stream joined from parts of the file that cannot be read, one
   *  for each stream. With one kind of reason, it says the reason: `20 of 256
   *  bytes marked unknown in the file`. With several, the rows under the
   *  heading give the reasons and this gives the total: `112 of 256 bytes
   *  unreadable`. In a report on the file, it names the stream too. */
  findingUnread: (totals: readonly UnreadTotal[]): string[] => {
    // By path, since two streams can have one name.
    const streams = new Map<string | null, UnreadTotal[]>();
    for (const u of totals) {
      const key = u.stream === null ? null : u.stream.path.join(".");
      streams.set(key, [...(streams.get(key) ?? []), u]);
    }
    return [...streams.values()].map((kinds) => {
      const bytes = kinds.reduce((n, u) => n + u.bytes, 0);
      const [first, second] = kinds as [UnreadTotal, UnreadTotal?];
      const which =
        second !== undefined
          ? "unreadable"
          : { missing: "missing from the file", unknown: "marked unknown in the file", undecoded: "that would not decode", packed: "that would not unpack", mixed: "that cannot be read" }[first.state];
      return `${bytes.toLocaleString()} of ${bytesText(first.of)}${first.stream === null ? "" : ` in ${first.stream.name}`} ${which}`;
    });
  },
  findingUndefined: (n: number): string => counted(n, "undefined value"),
  findingRefused: (n: number): string => counted(n, "stream that did not unpack"),
  findingGap: (n: number): string => counted(n, "unmapped range"),
  findingExtent: (n: number): string =>
    n === 1 ? "1 length that does not match its part" : `${n.toLocaleString()} lengths that do not match their parts`,
  findingTextNum: (n: number): string =>
    n === 1 ? "1 list of numbers that contains text" : `${n.toLocaleString()} lists of numbers that contain text`,
  /** The quiet line the values without a name open from. */
  undefinedLine: (n: number): string => (n === 1 ? "1 value the template has no name for" : `${n.toLocaleString()} values the template has no name for`),
  rootFailed: (why: string): string => `The file would not read: ${why}`,
  /** What is wrong with a length, after the part's name and address. */
  extentVerdict: (c: ExtentCheck): string => {
    const len = c.role === "length";
    const stated = c.stated ?? 0;
    const read = c.read ?? 0;
    switch (c.verdict) {
      case "past-file":
        return len
          ? `Its length field says it ends ${bitsText(Math.max(0, c.offset_bits + stated - c.space_bits))} past the end of the file`
          : `Its count asks for ${counted(stated, "element")}, and ${read.toLocaleString()} ${agree(read, "fits", "fit")} before the end of the file`;
      case "past-parent":
        return len
          ? `Its length field says it ends ${bitsText(Math.max(0, stated - c.room_bits))} past the end of its parent`
          : `Its count asks for ${counted(stated, "element")}, and ${read.toLocaleString()} ${agree(read, "fits", "fit")} in its parent`;
      case "stretched":
        return len
          ? `It runs ${bitsText(Math.max(0, read - stated))} past the length its length field gives`
          : `It holds ${counted(read, "element")}, more than the ${stated.toLocaleString()} its count gives`;
      case "short":
        if (!len) return `Its count says ${counted(stated, "element")}, and ${read.toLocaleString()} ${agree(read, "was", "were")} read`;
        return c.content_bits === null
          ? "Its fields stop before the length its length field gives"
          : `Its fields stop ${bitsText(Math.max(0, stated - c.content_bits))} before the length its length field gives`;
      case "unreadable":
        return c.why === "" ? "It would not read" : `It would not read: ${c.why}`;
      default:
        return c.verdict;
    }
  },
  extentLengthField: "Length field",
  extentStated: "Stated length",
  extentRead: "Actual length",
  extentContent: "Its fields reach",
  extentRoom: "Room in its parent",
  extentStatedCount: "Stated count",
  extentReadCount: "Elements read",
  extentUnknown: "not worked out",
  elements: (n: number): string => counted(n, "element"),
  at: "at",
  extentAdjusted: "The template adds bytes the length field leaves out, so the field's own value is not the part's length.",
  extentParentEnds: "End of its parent",
  extentFileEnds: "End of the file",
  extentFigureLabel: "Where the length field says the part ends, and where it does end",
  extentCaption: (start: string, parent: boolean, file: boolean): string => `The part starts at ${start}. ${extentMarks(parent, file)}`.trim(),
  extentCaptionCut: (start: string, parent: boolean, file: boolean): string =>
    `Only the ends are drawn, at one scale. The part starts further left, at ${start}. ${extentMarks(parent, file)}`.trim(),
  gapNonzero: (bytes: number): string => `${bytesText(bytes)} that no field describes`,
  gapZeros: (bytes: number): string => `${bytesText(bytes)} of zeros that no field describes`,
  gapUnchecked: (bytes: number): string => `${bytesText(bytes)} that no field describes, not checked for zeros`,
  /** A finding's text for a stream left as bytes, by the core's refusal tag.
   *  A stream too large says which size and which limit, in the words the
   *  listing shows (`DECODED_REFUSED`): the size beside it on the finding is
   *  its size in the file, and a reader can meet two limits for each size in
   *  one report. `too-much-at-once` is a stream with a part that a read
   *  takes from the file whole and that is more than the editor keeps in
   *  memory at once, such as a zstd frame or an xz block over 16 MiB
   *  compressed. A tag this build does not know says "Did not unpack". */
  refused: (why: string): string => {
    if (!isRefusalTag(why)) return "Did not unpack";
    switch (why) {
      case "too-large-copy":
      case "too-large-output":
      case "too-large-lazy":
      case "too-large-input":
      case "too-large-zstd-frame":
      case "too-large-xz-block":
      case "too-many-xz-blocks":
        return sentenceCase(DECODED_REFUSED[why]);
      case "too-large-zstd-window":
        return "Did not unpack: zstd window over 128 MiB";
      case "too-much-at-once":
        return "Too large for the editor to keep in memory at once, so it was not unpacked";
      case "unaligned":
        return "Does not start on a byte boundary, so it was not unpacked";
      case "failed":
      case "settings":
      case "progressive":
      case "arithmetic":
      case "lossless":
      case "hierarchical":
      case "12-bit":
        return "Did not unpack";
      case "not-hex":
      case "odd-hex-digits":
        return sentenceCase(DECODED_REFUSED[why]);
      default:
        return unknownRefusal(why);
    }
  },
  stored: "Stored",

  // Text inside a list of numbers. "List of numbers" throughout, for what
  // the template reads as a run of values of one type.
  /** After the field's name and the link to its first run of text. `what` is
   *  the element type as the strings view writes it, `i16 le`. */
  textNumReason: (texts: number, bytes: number, what: string): string =>
    `${runsOfText(texts)}, ${bytesText(bytes)}${texts === 1 ? "" : " in total"}, in a list the template reads as ${what} numbers`,
  textNumWhy: (minChars: number): string =>
    `The template may be reading the wrong bytes as numbers here: text of ${minChars} characters or more rarely occurs by chance in a list of numbers.`,
  /** Above the runs of text listed under the row. */
  textNumFirst: (shown: number, total: number): string =>
    shown < total ? `First ${shown} of ${runsOfText(total)}` : sentenceCase(runsOfText(total)),
  /** Each run's length, after its text. */
  textNumRunSize: (bytes: number): string => `(${bytesText(bytes)})`,
  /** The bold name over a run of text's bytes in the hover. */
  textNumRunLabel: "Run of text",
  /** A list longer than 1 MiB is scanned at its two ends. */
  textNumEnds: (half: string, whole: string): string => `Scanned for text: the first ${half} and the last ${half} of this list's ${whole}.`,
  textNumPart: (scanned: number, whole: number): string =>
    `Scanned for text: ${bytesText(scanned)} of this list's ${bytesText(whole)}. The report scans at most 4 MiB of numbers per file.`,
  /** Under the findings, when not every number in the file was scanned. */
  textNumFile: (scanned: string, whole: string): string => `Scanned for text: ${scanned} of the ${whole} the template reads as numbers.`,
  /** One finding in several places: `in 22 places: @0x6, @0x399, …`. */
  inPlaces: (n: number): string => `in ${n.toLocaleString()} places`,
  andMore: (n: number): string => `and ${n.toLocaleString()} more`,
  moreFindings: (n: number): string => `${counted(n, "more finding")} not listed`,

  // ----- 5. the content -----
  pictureHeading: (w: number, h: number): string => `The picture: ${w.toLocaleString()} × ${h.toLocaleString()} pixels`,
  pictureHeadingWait: "The picture, still decoding",
  pictureFailedHeading: "The picture",
  pictureFailed: "Your browser could not decode this picture.",
  pictureTooLarge: (size: string): string => `Not decoded here: the file is ${size}, more than the report decodes on its own.`,
  tableHeading: (count: number, rowWord: string, rate: number | null): string => {
    const base = counted(count, rowWord);
    if (rate === null || rate <= 0) return sentenceCase(base);
    const seconds = count / rate;
    return sentenceCase(`${base} at ${rate.toLocaleString()} a second, ${durationText(seconds)}`);
  },
  firstRows: (shown: number, total: number, word: string): string =>
    `The first ${shown.toLocaleString()} of ${counted(total, word)}.`,
  openTable: "Open as a table",
  textHeading: (name: string, bytes: number): string => `The text of ${name}: ${bytesText(bytes)}`,
  textCut: (shown: number, total: number): string => `The first ${shown.toLocaleString()} of ${total.toLocaleString()} characters.`,
  /** For text longer than was read, whose length in characters is not known.
   *  The heading above already gives its length in bytes. */
  textCutUnknownTotal: (shown: number): string => `The first ${shown.toLocaleString()} characters.`,
  plainTextHeading: (bytes: number): string => `The file as text: ${bytesText(bytes)}`,
  /** A container's entries, from its outline's own title and count. */
  outlineHeading: (title: string, summary: string): string => `${title}: ${summary}`,
  zipHeading: (n: number, unpacked: number, packed: number): string =>
    `${sentenceCase(counted(n, "file"))} in the archive: ${bytesText(unpacked)}, stored in ${bytesText(packed)}`,
  zipHeadingFirst: (n: number): string => `The first ${counted(n, "file")} in the archive`,
  zipMore: "The archive holds more files than these. The rail's Logical tab lists all of them.",
  moreEntries: (n: number): string => `${counted(n, "more entry")} not listed. The rail's Logical tab lists all of them.`,
  entryName: "Name",
  entrySize: "Size",
  entryPacked: "In the archive",
  entryMethod: "Method",
  entryRatio: "Ratio",
  entryWhat: "What it is",
  plainTextCut: (shown: number): string => `The first ${shown.toLocaleString()} characters of the file, read as UTF-8. The Text view shows the whole file.`,

  // ----- 6. where the bytes go -----
  bytesHeading: (n: number): string => `Where the ${n.toLocaleString()} bytes go`,
  mapCaptionLead: "The whole file in file order.",
  mapCaption:
    "The top row shows the parts, the middle row the fields, and the strip marks each byte as zero, text, or other. Past about 14 pixels a byte, the strip shows each byte in hex.",
  mapHint: "Scroll over the map to zoom, drag to pan, and double-click to reset. Hover for the part, the field, and the byte.",
  mapRange: (from: string, to: string): string => `Showing ${from} to ${to}`,
  /** In the fields row, when the window holds more fields than it can draw. */
  mapZoomForFields: "Too many fields to draw at this size. Zoom in to see them.",
  /** A stretch no field covers, as the listing names it. */
  gapName: "unmapped",
  /** A stretch holding more parts than the report lists, which it did not
   *  look into. */
  unexaminedName: "not examined",
  unexaminedBody: "The report stopped looking for parts here. The Listing view shows the fields in these bytes.",
  /** An element named like an element of another list, with its list. */
  inList: (name: string, list: string): string => `${name} (${list})`,
  /** Elements known only by their place in a list of several types, named by
   *  their type and the list: `overflow in pages`. The ledger's form. */
  kindInList: (kind: string, list: string): string => `${kind} in ${list}`,
  mapByte: (at: string, hex: string, cls: string): string => `Byte at ${at}: ${hex}, ${cls}`,
  classZero: "zero",
  classText: "text",
  classOther: "other",
  classRepeat: "one repeated byte",
  classDense: "high entropy",
  classUnread: "not read yet",
  byteStripLabel: "Byte strip:",
  ledgerPart: "Part",
  ledgerStart: "Starts at",
  ledgerBytes: "Bytes",
  ledgerShare: "Share of file",
  ledgerWhat: "What it is",
  /** Brackets round the share, since a part's name can have a comma of its
   *  own: `sos, start of scan`. */
  ledgerCaptionLead: (largest: string, share: string): string => `Largest part: ${largest} (${share} of the file).`,
  ledgerCaption: "Each row is a part of the file, in file order. Hover a row to light its bytes in the map, and click it to zoom the map to them.",
  ledgerRowTitle: "Click to zoom the map to this part",
  ledgerUnlisted: (n: number): string => `${counted(n, "more part")} after these ${n === 1 ? "was" : "were"} not listed.`,
  ledgerGapLabel: "Bytes no field describes",
  ledgerPaddingLabel: "Padding",
  /** Before a structure's name, for its plain fields taken together. */
  fieldsOf: "Fields of ",
  /** Between a group and the part it is in: `local file in records`. */
  inPart: "in",
  largestLead: "Largest: ",
  ofTheFile: "of the file",
  coreLedgerCaption:
    "Each row is a part of the file, or one kind of element in a list, in the order its first bytes come. Hover a row to mark its first bytes on the map, and click it to zoom the map there.",
  ledgerSoFar: (at: string): string => `Counted so far, up to ${at}. The rest is still being read.`,
  /** Under the byte counts of a file no template reads. */
  classLedgerCaption: (readTo: string, done: boolean): string =>
    done ? "Every byte of the file, by what kind of byte it is." : `Counted so far, up to ${readTo}. The rest is still being read.`,

  // ----- 8. the parts -----
  /** Between the two addresses of a part's range, both of them links. */
  rangeTo: " to ",
  colIndex: "#",
  colName: "Name",
  colAt: "At",
  colSize: "Size",
  colReads: "Reads as",
  colBytes: "First bytes",
  colField: "Field",
  colValue: "Value",
  /** A compressed stream in the value column, beside its size in the file:
   *  `jpeg scan, unpacks to 115,200 bytes`, `tascam byte table, unscrambles to
   *  4 bytes`, `cfb-workbook, extracts to 12,288 bytes`. */
  unpacksTo: (codec: string, size: string, w: CodecWords): string => `${codec}, ${w.verbs} to ${size}`,
  moreRows: (n: number, word: string): string => `${counted(n, word)} more`,
  /** Neighbouring fields of one name, as one row. */
  runOf: (name: string, n: number): string => `${name} × ${n.toLocaleString()}`,
  showInListing: "Show in the listing",
  /** Under a JPEG scan's card, with the heading of the section that decodes
   *  it as a link in place of `heading`. */
  scanDecodedBelow: (heading: string): string => `The decoded scan is below, under “${heading}”.`,
  allZero: (n: number): string => (n === 1 ? "The byte is zero." : `All ${bytesText(n)} are zero.`),
  classesOf: (text: number, zero: number, other: number, total: number): string =>
    `${percentText(text, total)} text, ${percentText(zero, total)} zero, and ${percentText(other, total)} other bytes, over the first ${bytesText(total)}.`,
  gapBody: "No field of the template describes these bytes.",

  // ----- 9. decoded streams -----
  // The words follow what the codec does: `2 compressed streams` that unpack,
  // `2 scrambled streams` that unscramble. `w` is null where the streams are
  // of more than one kind, and then they are `streams` that unpack, the
  // app's word for what any codec gives back.
  //
  // A heading gives one size where the size after decoding is not known, and
  // where it is the same as the size in the file for a kind whose streams
  // keep their size (`CodecWords.sizeOnce`): a scrambled stream always does,
  // and a stored one does unless it is gathered from sectors, as an OLE
  // file's Workbook stream is. One size over more than one stream is their
  // total, and says so: `2 scrambled streams: 25,493,504 bytes in all`. A
  // stream's own heading names its codec either way, so two scramblers in
  // one file can be told apart: `checksum_copy: 4 bytes, scrambled with
  // tascam byte table`, `data: 29 bytes, stored`.
  streamsHeading: (n: number, packed: number, unpacked: number | null, w: CodecWords | null): string => {
    const streams = sentenceCase(counted(n, w === null ? "stream" : `${w.stream} stream`));
    if (unpacked === null || (unpacked === packed && w?.sizeOnce === true)) return `${streams}: ${bytesText(packed)}${n > 1 ? " in all" : ""}`;
    return `${streams}: ${bytesText(packed)} ${agree(packed, w?.verbs ?? "unpacks", w?.verb ?? "unpack")} to ${bytesText(unpacked)}`;
  },
  streamHeading: (name: string, packed: number, codec: string, unpacked: number | null, w: CodecWords): string =>
    w.sizeOnce && (unpacked === null || unpacked === packed)
      ? `${name}: ${bytesText(packed)}, ${w.with === null ? codec : `${w.with.toLowerCase()} ${codec}`}`
      : unpacked === null
        ? `${name}: ${bytesText(packed)} of ${codec}`
        : `${name}: ${bytesText(packed)} of ${codec} ${agree(packed, w.verbs, w.verb)} to ${bytesText(unpacked)}`,
  streamName: "Stream",
  streamPacked: "In the file",
  /** Over the column of what each stream came to: `Unpacked`, or
   *  `Unscrambled` where every stream is scrambled, or `Extracted` where
   *  every stream is stored. */
  streamUnpacked: (w: CodecWords | null): string => sentenceCase(w?.out ?? "unpacked"),
  /** Over the ratio column, whose cells say `3.8×`: unpacked over packed. */
  streamRatio: "Ratio",
  streamRowTitle: "Click to draw this stream below",
  /** In the ratio column, for a stream whose size after decoding the report
   *  does not know: it did not decode the stream to draw it, and the template
   *  had not decoded it either. A stream the template decoded has its ratio
   *  shown whether or not the report draws it. `not drawn` lost: a ratio is
   *  a number, and an empty cell said nothing about why it was empty. */
  streamNotMeasured: "not measured",
  ratio: (r: number): string => `${r.toFixed(r < 10 ? 1 : 0)}×`,
  stageCompressed: "In the file",
  stageUnpacked: (w: CodecWords): string => sentenceCase(w.out),
  /** Under the two bars, which are drawn only when the two sizes differ:
   *  `The unpacked data is 3.8 times the size of the compressed data.`, and a
   *  percentage for data that came out smaller, where `0.3 times` would be
   *  read twice: `The extracted data is 27% of the size of the stored data.`
   *  for an OLE file's Workbook stream. */
  stagesCaption: (packed: number, unpacked: number, w: CodecWords): string => {
    const lead = "Each bar is drawn to scale.";
    if (packed === 0) return lead;
    const ratio = unpacked / packed;
    if (ratio < 1) return `${lead} The ${w.outData} is ${percentText(unpacked, packed)} of the size of the ${w.data}.`;
    return `${lead} The ${w.outData} is ${ratio.toFixed(ratio < 10 ? 1 : 0)} times the size of the ${w.data}.`;
  },
  ribbonTop: (bits: number): string => `Codes in the stream, ${counted(bits, "bit")}`,
  ribbonBottom: (bytes: number): string => `Bytes they produce, ${bytesText(bytes)}`,
  /** Codes `from` (counted from 0) up to `to` of a stream. */
  ribbonCaptionLead: (from: number, to: number): string =>
    from === 0
      ? `The first ${counted(to, "code")} of the stream, joined to the bytes each one writes.`
      : `Codes ${(from + 1).toLocaleString()} to ${to.toLocaleString()} of the stream, joined to the bytes each one writes.`,
  /** After the lead, one sentence for each kind of code the figure draws,
   *  in this order, then `ribbonHover`. A kind of code with no sentence here
   *  (a deflate block header, a zstd frame) is grey in the figure and named
   *  when its band is hovered. A copy is a length and a distance, two codes
   *  in deflate, and a stored run (a deflate stored block's bytes, an LZ4
   *  literal run) is no code at all, so neither sentence counts codes. Each
   *  side of the figure is drawn across the whole width in its own units,
   *  bits on top and bytes below, so a literal's or a stored run's band
   *  changes width with the two scales and its sentence says nothing about
   *  the band. A copy's band widens far more than that, and the band of
   *  input that writes nothing narrows to a point, so those two sentences
   *  say what the band does. */
  ribbonKinds: {
    literal: "A literal is one code for one byte.",
    match: "A copy repeats earlier bytes, so its band widens toward the output bytes.",
    stored: "A stored run is copied to the output as it is.",
    base64: "A base64 group is 4 characters that stand for 3 bytes. The last group of a stream can stand for 1 or 2 bytes.",
    hex: "A hex digit pair is 2 characters that stand for 1 byte.",
    // Base64 reads past spaces, tabs and line breaks, and writes nothing for
    // them.
    ignored: "Whitespace produces no bytes, so its band narrows to a point.",
  } as Readonly<Record<string, string>>,
  /** In place of `ribbonKinds.ignored` for a quoted-printable stream, whose
   *  line breaks are kept: what it writes nothing for is a soft line break
   *  and the spaces and tabs before the end of a line. */
  ribbonIgnoredQp: "A soft line break (an = sign at the end of a line) and spaces or tabs at the end of a line produce no bytes, so their bands narrow to a point.",
  ribbonHover: "Hover a band for its bits and bytes.",
  /** The note in place of a stream's figures, for a stream the report did
   *  not draw, before the button that opens it in a tab. The report decodes
   *  streams on its own up to three limits, all of them on the streams'
   *  sizes in the file, and says which one this stream passed. */
  streamNotDrawnNote: (why: "size" | "count" | "total", limits: { readonly size: string; readonly count: number; readonly total: string }): string => {
    const open = "Open this stream in a tab to read it.";
    switch (why) {
      case "size":
        return `This stream takes up more than ${limits.size} of the file, so this stream is not drawn. ${open}`;
      case "count":
        return `The report draws at most ${limits.count.toLocaleString()} streams, so this stream is not drawn. ${open}`;
      case "total":
        return `The report draws at most ${limits.total} of streams in all, counting the space each stream takes up in the file, so this stream is not drawn. ${open}`;
    }
  },
  /** The note in place of a stream's figures, for a stream that would not
   *  decode, with the reason the core gave (`refused`, keyed as
   *  `DECODED_REFUSED` is). A refusal of `failed` carries no message from
   *  the decoder, so the note says only that the decoder returned an error.
   *  "Open" is kept for opening a tab, so the stream is said with the verb
   *  for its codec: `could not unscramble this stream`. No button follows:
   *  opening the stream in a tab would fail the same way. */
  streamFailedNote: (w: CodecWords, codec: string, refused: string | null): string => {
    const why = refused === "failed" ? `the ${codec} decoder returned an error` : refused !== null && isRefusalTag(refused) ? DECODED_REFUSED[refused] : undefined;
    return why === undefined ? `The report could not ${w.read} this stream.` : `The report could not ${w.read} this stream: ${why}.`;
  },
  moreStreams: (n: number): string => `${counted(n, "more stream")} not shown.`,
  /** For a file whose only streams are joined ones. */
  joinsHeading: (n: number): string => sentenceCase(counted(n, "joined stream")),
  /** After a joined stream's name. */
  joinLine: (size: string): string => `: ${size} of data joined from one or more parts of the file and read as one stream.`,
  moreJoins: (n: number): string => `${counted(n, "more joined stream")} not shown.`,
  stepLiteral: (byte: string): string => `Literal ${byte}`,
  stepMatch: (len: number, dist: number): string => `Copy ${bytesText(len)} from ${dist.toLocaleString()} back`,
  stepOther: (kind: string): string => kind,
  stepBits: (from: number, to: number): string => `Bits ${from.toLocaleString()} to ${(to - 1).toLocaleString()} of the stream`,
  stepBytes: (from: number, to: number): string =>
    to - from === 1 ? `Byte ${from.toLocaleString()} of the output` : `Bytes ${from.toLocaleString()} to ${(to - 1).toLocaleString()} of the output`,

  // ----- 7. what each directory points to -----
  directoriesHeading: (n: number): string =>
    n === 1 ? "1 list points to other parts of the file" : `${n.toLocaleString()} lists point to other parts of the file`,
  /** Between the list's name and the structure it is a field of, and before
   *  that structure's name, the kind of element it is where that says more:
   *  `cell_pointers in table interior page 2`. */
  dirIn: " in ",
  dirKind: (kind: string): string => `${kind} `,
  /** After the list's name, and where it is. */
  directorySummary: (placing: number, elements: number, targets: number): string =>
    placing < elements
      ? `: ${placing.toLocaleString()} of its ${counted(elements, "entry")} ${agree(placing, "points", "point")} to ${counted(targets, "place")} in the file`
      : `: ${counted(elements, "entry")} ${agree(elements, "points", "point")} to ${counted(targets, "place")} in the file`,
  dirTop: (name: string): string => `${name}, in stored order`,
  dirBottom: (size: string): string => `The file, ${size}, in file order`,
  dirInOrder: "The places come in the same order as the entries.",
  dirOutOfOrder: "The places do not come in the order of the entries.",
  dirCaption: "Each entry along the top is joined to the place it points to along the bottom. Hover a band for its numbers, and click one to put the cursor on the place.",
  dirFirstEntries: (shown: number, total: number): string => `The first ${shown.toLocaleString()} of ${total.toLocaleString()} entries are drawn.`,
  dirEntryAt: (at: string, size: string): string => `Entry at ${at}, ${size}`,
  dirPointsTo: (name: string, at: string, size: string): string => `Points to ${name} at ${at}, ${size}`,
  dirVia: (via: string): string =>
    via === "address" ? "By an offset in the entry" : via === "offsets" ? "By a list of offsets beside the list" : via === "descriptors" ? "By a descriptor" : via,
  moreDirectories: (n: number): string => `${counted(n, "more list")} not shown.`,
  dirUnexamined: (n: number): string => `${counted(n, "more place")} past the limit ${n === 1 ? "was" : "were"} not looked at.`,

  // ----- 10. the format profile -----
  profileHeading: (used: number, declared: number): string =>
    `This file uses ${used.toLocaleString()} of the ${counted(declared, "kind")} of value declared in the template`,
  profileHeadingFile: (used: number): string => `This file holds ${counted(used, "kind")} of value`,
  /** Some kinds are built from the file's own description of its data, or
   *  come from a decoder, so the template does not declare them. */
  profileHeadingUndeclared: (used: number, declared: number, undeclared: number): string =>
    `This file uses ${counted(used + undeclared, "kind")} of value: ${used.toLocaleString()} of the ${counted(declared, "kind")} declared in the template, and ${counted(undeclared, "kind")} not declared in the template`,
  notDeclared: "not declared",
  profileKind: "Kind",
  profileFields: "Fields in this file",
  profileBytes: "Bytes",
  profileDeclared: "Declared in the template",
  notInFile: "none",
  /** After a codec's row in the format profile: `2 streams, unscrambled to
   *  25,493,504 bytes in all`. `decoded` of the codec's `all` streams were
   *  decoded when the profile was taken: those the template had decoded, and
   *  those small enough for the profile to decode on its own (`survey.rs`).
   *  Where that is not all of them, the row says how many it measured: `3
   *  streams, 2 of them unpacked to 1,024 bytes in all`. The size is said
   *  even where it matches the Bytes column, since it is what says the
   *  streams were decoded. */
  unpackedTo: (decoded: number, all: number, size: string, kind: CodecKind | null): string => {
    const w = codecWords(kind);
    const inAll = decoded > 1 ? " in all" : "";
    if (decoded < all) return `${counted(all, "stream")}, ${decoded.toLocaleString()} of them ${w.out} to ${size}${inAll}`;
    return `${counted(all, "stream")}, ${w.out} to ${size}${inAll}`;
  },
  profileCaption:
    "A field counts once in each group it belongs to: a named value is also the number under it. The last column counts the template's declarations, which is what the format allows.",
  /** Under the table, for the rows folded away: what the template declares
   *  and this file does not use, by the table's two halves. */
  profileUnused: (values: number, others: number): string => {
    const parts: string[] = [];
    if (values > 0) parts.push(counted(values, "kind") + " of value");
    if (others > 0) parts.push(`${counted(others, "way")} to find a field or set its length`);
    return `The template also declares ${listText(parts)} that this file does not use.`;
  },
  profileShowUnused: "Show them",
  profileHideUnused: "Hide them",
  profileCaptionFile: "A field counts once in each group it belongs to: a named value is also the number under it.",
  choicesHeading: (n: number): string => `${sentenceCase(counted(n, "field"))} that could take more forms than this file uses`,
  choiceField: "Field",
  choiceAllows: "Forms the template allows",
  choiceUses: "Forms this file uses",
  choiceFields: "Times in this file",

  // ----- after 9: a PNG's scanlines -----
  /** `60 scanlines in seven passes, 36 of them filtered with Paeth`. A picture
   *  with more scanlines than the report read says only how many it has. */
  pngScanlinesHeading: (n: number, interlaced: boolean, filter: string, count: number, complete: boolean): string => {
    const lines = `${sentenceCase(counted(n, "scanline"))}${interlaced ? " in seven passes" : ""}`;
    if (!complete || count === 0) return lines;
    // "filtered with None" reads as a contradiction; filter 0 stores the row as it is.
    if (filter === "None") return count === n ? `${lines}, none of them filtered` : `${lines}, ${count.toLocaleString()} of them unfiltered`;
    return count === n ? `${lines}, all filtered with ${filter}` : `${lines}, ${count.toLocaleString()} of them filtered with ${filter}`;
  },
  pngFilterIntro:
    "Each scanline starts with a filter byte. The filter says how the row's bytes were predicted from the bytes to their left and above them, and each byte is stored as its difference from that prediction.",
  /** The filters used and on how many scanlines, most used first. `of` is how
   *  many scanlines were read when that is fewer than the picture has. */
  pngFilterCounts: (used: readonly (readonly [string, number])[], of: number | null): string => {
    const first = used[0];
    if (first === undefined) return "";
    if (used.length === 1) return of === null ? `Every scanline uses ${first[0]}.` : `The first ${of.toLocaleString()} scanlines all use ${first[0]}.`;
    const parts = used.map(([name, n], i) => (i === 0 ? `${name} on ${counted(n, "scanline")}` : `${name} on ${n.toLocaleString()}`));
    return `${of === null ? "This picture uses" : `The first ${of.toLocaleString()} scanlines use`} ${listText(parts)}.`;
  },
  pngAdam7Intro:
    "Adam7 stores the picture as seven smaller pictures, one after another. Pass 1 holds the top-left pixel of every 8 by 8 tile, each later pass fills in pixels between those already stored, and pass 7 holds every second row, starting from the second row of the picture. Each pass is filtered on its own, so the first scanline of each pass has no row above it.",
  pngTileLabel: "Which pass stores each pixel of an 8 by 8 tile",
  /** The pass table's columns, and whether each holds numbers. */
  pngPassColumns: [
    ["Pass", false],
    ["Size", false],
    ["Pixels", true],
    ["Scanlines", true],
    ["Bytes per scanline", true],
  ] as readonly (readonly [string, boolean])[],
  pngPassSize: (cols: number, rows: number): string => `${cols.toLocaleString()} × ${rows.toLocaleString()}`,
  pngPassEmpty: "no pixels",
  pngPassesLead: (width: number, height: number): string => `The seven passes of this ${width.toLocaleString()} × ${height.toLocaleString()} picture.`,
  pngPassesCaption: "The tile shows which pass stores each pixel of an 8 by 8 block of the picture. A scanline's bytes include its filter byte.",
  pngLegendItem: (filter: string, n: number): string => `${filter}, ${n.toLocaleString()}`,
  pngPassLabel: (pass: number): string => `Pass ${pass}`,
  pngLineTitle: (pass: number | null, row: number, filter: string): string =>
    pass === null ? `Row ${row.toLocaleString()}, filtered with ${filter}` : `Pass ${pass}, row ${row.toLocaleString()}, filtered with ${filter}`,
  pngLinePictureRow: (row: number): string => `Row ${row.toLocaleString()} of the picture`,
  pngLineBytes: (n: number): string => `${bytesText(n)}, filter byte included`,
  pngStripLead: "The filter of each scanline, in the order they are stored.",
  pngStripCaption: "Each mark is one scanline, lettered by its filter. Hover a mark for its row and size, and click it to show it in the listing.",
  pngStripCut: (shown: number, total: number): string => `Only the first ${shown.toLocaleString()} of ${counted(total, "scanline")} are shown.`,
  pngScanlinesUnread: "The scanlines could not be read",
  /** Why the IDAT data did not inflate, by the core's refusal tag. The zlib
   *  stream is joined from the IDAT chunks, so its compressed bytes are read
   *  into memory whole and it is `too-large-copy` past 64 MiB of them, and
   *  `too-large-lazy` when it inflates to more than 1 GiB. A stream that
   *  inflates to between 64 MiB and 1 GiB is inflated a piece at a time. It
   *  is `too-much-at-once` when the IDAT chunks it is joined from take up
   *  more of the file than the editor keeps in memory, `resident`
   *  (`Doc.residentBytes`, as `formatLimit` writes it). The other
   *  refusals of a size are limits a zlib stream never meets; they, and a
   *  tag this build does not know, say what a damaged stream says. */
  pngNotInflated: (why: string, resident: string): string => {
    const damaged = "The image data did not inflate: the zlib stream is damaged or cut short.";
    if (!isRefusalTag(why)) return damaged;
    const tooLarge = (size: string): string => `The zlib stream takes up over ${size} in the file, and this view does not inflate a stream that large.`;
    switch (why) {
      case "too-large-copy":
        return tooLarge("64 MiB");
      case "too-large-input":
        return tooLarge("512 MiB");
      case "too-large-lazy":
        return "The zlib stream inflates to over 1 GiB, and this view stops inflating at 1 GiB.";
      case "too-much-at-once":
        return `The zlib stream takes up over ${resident} in the file, and the editor keeps at most ${resident} of the file in memory at once, so this view cannot inflate the stream.`;
      case "too-large-output":
      case "too-large-zstd-frame":
      case "too-large-xz-block":
      case "too-many-xz-blocks":
      case "too-large-zstd-window":
      case "failed":
      case "settings":
      case "unaligned":
      case "progressive":
      case "arithmetic":
      case "lossless":
      case "hierarchical":
      case "12-bit":
      case "not-hex":
      case "odd-hex-digits":
        return damaged;
      default:
        return unknownRefusal(why);
    }
  },
  /** Why the inflated bytes were not unfiltered, by the core's refusal tag.
   *  `too-large-copy` is inflated bytes past 64 MiB, which are read into
   *  memory whole to be unfiltered, and `too-large-output` a picture the
   *  image header says is larger than 64 MiB unfiltered, whatever the
   *  inflated bytes come to. The rest, and a tag this build does not know,
   *  say the bytes do not fit the header. */
  pngNotUnfiltered: (why: string): string => {
    const misfit =
      "The inflated bytes do not fit the image header: there are more or fewer of them than its size and bit depth need, or a filter byte is not one of the five filters.";
    if (!isRefusalTag(why)) return misfit;
    switch (why) {
      case "settings":
        return "The image header gives a bit depth and colour type that the PNG specification does not allow together, so the scanlines were not unfiltered.";
      case "too-large-copy":
        return "The image data inflated to over 64 MiB, and this view does not unfilter scanlines from data that large.";
      case "too-large-output":
        return "The unfiltered picture would be larger than 64 MiB, which is more than this view unpacks.";
      case "too-large-lazy":
      case "too-large-input":
      case "too-large-zstd-frame":
      case "too-large-xz-block":
      case "too-many-xz-blocks":
      case "too-large-zstd-window":
      case "too-much-at-once":
      case "failed":
      case "unaligned":
      case "progressive":
      case "arithmetic":
      case "lossless":
      case "hierarchical":
      case "12-bit":
      case "not-hex":
      case "odd-hex-digits":
        return misfit;
      default:
        return unknownRefusal(why);
    }
  },

  // ----- 11. terms -----
  termsHeading: (n: number): string => `What the template says about ${counted(n, "field")}`,

  // ----- 12. every byte -----
  everyHeading: (n: number): string => `All ${n.toLocaleString()} bytes, part by part`,
  everyCaption: "Every part and every field one level inside it, in file order, with its share of the file.",
  everyCut: (n: number): string => `${counted(n, "more row")} not shown. The listing has every field.`,
  coreEveryCaption: "Every byte of the file, part by part in the order its first bytes come, and under each part what its bytes are where that is more than content.",
  /** What a share of a part's bytes is, by the role the core gives it. */
  role: (role: string, aligns: readonly number[]): string => {
    switch (role) {
      case "content":
        return "Content";
      case "machinery":
        return "Lengths, counts, IDs, and offsets";
      case "padding":
        return aligns.length === 0 ? "Padding" : `Padding to a multiple of ${listText(aligns.map(String))} bytes`;
      case "framing":
        return "Brackets and separators";
      case "gap":
        return "Bytes no field describes";
      default:
        return role;
    }
  },
  /** How much of a gap or of padding is zero: `12 bytes zero, 3 other`. */
  zeroSplit: (zeroBits: number, otherBits: number, unscannedBits: number): string => {
    const parts: string[] = [];
    if (zeroBits > 0) parts.push(`${bitsText(zeroBits)} zero`);
    if (otherBits > 0) parts.push(`${bitsText(otherBits)} not zero`);
    if (unscannedBits > 0) parts.push(`${bitsText(unscannedBits)} not read`);
    return listText(parts);
  },

  // ----- byte references and the map's hover -----
  tipRange: (from: string, to: string, size: string): string => `${from} to ${to}, ${size}`,
  tipAt: (at: string, size: string): string => `${at}, ${size}`,
  tipLoading: "The bytes are still being read.",
  tipClick: "Click to put the cursor here. Double-click to go to the hex view.",

};

/** A long reading cut to `max` characters, at a space where there is one. */
export function clip(text: string, max: number): string {
  if (text.length <= max) return text;
  const cut = text.slice(0, max);
  const space = cut.lastIndexOf(" ");
  return `${space > max * 0.6 ? cut.slice(0, space) : cut}…`;
}

/** A string with its first letter capitalised. */
export function sentenceCase(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

