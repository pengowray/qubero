// Text that more than one view shows. Two views naming the same thing two ways
// is the reader's problem, not a detail of whichever file happens to draw it.

import { ADDRESS_MARK, byteDigits, formatBytes, formatOffset } from "./format.ts";
// Type only, and erased: `doc.ts` imports this file at run time, and the
// clause tables below are keyed by the words the core sends in `Shape`.
import type { CodecKind, FieldTime, Shape, StringInsideKind, UnreadState } from "./doc.ts";
import type { TablePlace } from "./tableplace.ts";
import { isRefusalTag, type RefusalTag } from "./refusaltags.ts";

/** What a stretch of bytes no field covers is called. `Unmapped` makes it
 * clear that the bytes still exist; only the selected template has no
 * definition for them. */
export const GAP_LABEL = "unmapped";

/** Exact on-disk extent of a field. Counts stay in bytes wherever possible:
 * a reader comparing adjacent rows usually wants the stored length, not a
 * rounded human-size approximation. */
export function bitSizeText(bits: number): string {
  if (bits % 8 === 0) {
    const bytes = bits / 8;
    return bytes === 1 ? "1 byte" : `${bytes.toLocaleString()} bytes`;
  }
  return bits === 1 ? "1 bit" : `${bits.toLocaleString()} bits`;
}

/** A field some or all of whose bytes cannot be read. */
export const UNREAD = {
  /** After the field's name on its chip, in place of a value: `key_a 6 bytes
   *  unknown`, or `[1] 1 of 16 bytes unknown` where the rest are known. */
  bytes: (bits: number, of: number, state: UnreadState): string => {
    const word = { unknown: "unknown", missing: "missing", undecoded: "not decoded", packed: "not unpacked", mixed: "unreadable" }[state];
    if (bits >= of) return `${bitSizeText(of)} ${word}`;
    if (bits % 8 === 0 && of % 8 === 0) return `${(bits / 8).toLocaleString()} of ${countText(of / 8, "byte")} ${word}`;
    return `${bitSizeText(bits)} of ${bitSizeText(of)} ${word}`;
  },
  /** In place of the value of a field that has no bytes of its own there: one
   *  the format works out from other fields. */
  workedOut: (state: UnreadState): string =>
    `depends on ${{ unknown: "unknown bytes", missing: "missing bytes", undecoded: "bytes not decoded", packed: "bytes not unpacked", mixed: "unreadable bytes" }[state]}`,
  /** On an `unmapped` row, over fields that cannot be placed because a
   *  length, a type or the choice between two layouts is in such bytes. The
   *  reason the bytes cannot be read is on hover. */
  layout: (state: UnreadState): string => `layout ${UNREAD.workedOut(state)}`,
  /** The size of a structure or list with such a length in it: the bytes left
   *  in what it is part of. */
  upTo: (size: string): string => `up to ${size}`,
} as const;

/**
 * The words for what a codec did to a run of the file, by what the codec does
 * (`CodecKind`). Real compression keeps the words the app has always used for
 * it: compressed bytes, which unpack. The other kinds say what was done
 * instead: Tascam's firmware image is scrambled and unscrambles, a base64
 * part is encoded and decodes, a PNG's rows are filtered and unfilter. Stored
 * bytes are not changed, and are extracted: a ZIP entry stored as it is, or
 * the Workbook stream of an OLE file gathered from its sectors.
 *
 * Where no one codec is at hand, "unpacked" stays the app's word for what any
 * codec gives back: an offset within the unpacked stream, the inspector's
 * `Unpacked from` heading, and a report heading over streams of several
 * kinds.
 */
export type CodecWords = {
  /** In front of "stream": `2 scrambled streams`. */
  readonly stream: string;
  /** The run in the file, as data: `reads as scrambled data`. */
  readonly data: string;
  /** The inspector's label on the address of the run a checksum's bytes
   *  came out of: `Scrambled bytes`. For steganography, `Carrier bytes`:
   *  the run is the pixels the data is hidden in, not the hidden data. */
  readonly bytes: string;
  /** How the report's landmark sentence about this kind of codec starts:
   *  `Scrambled with tascam byte table.`, `Data hidden with low bits argb.`
   *  Null for the kinds that sentence
   *  leaves out: stored bytes are not changed, and PNG's row filters are a
   *  step before deflate rather than a way the file is packed. */
  readonly with: string | null;
  /** What came out, as the label over it: the report's column and bar
   *  `Unscrambled`, and the format profile's `unscrambled to`. A participle
   *  for every kind, `extracted` for stored bytes, so the column reads the
   *  same whatever the kind. `contents` lost: in a report it also means the
   *  list of sections, and `Open contents` read as a link to that list. */
  readonly out: string;
  /** What came out, as data, for a sentence: `The unscrambled data is`,
   *  `open the unpacked data in a tab`. */
  readonly outData: string;
  /** The verb, for a plural subject and for a singular one: `24 bytes
   *  unscramble to`, `tascam byte table, unscrambles to`. */
  readonly verb: string;
  readonly verbs: string;
  /** What running the codec over the run is, as an infinitive: `could not
   *  unscramble this stream`. */
  readonly read: string;
  /** Whether a stream of this kind that comes out the same size as it is in
   *  the file has its size said once: `checksum_copy: 4 bytes, scrambled
   *  with tascam byte table`. True for scrambling, which never changes the
   *  length, and for stored bytes, which come out as they are unless they
   *  are gathered from sectors. A stream of another kind that happens to
   *  come out the same size says both sizes, or `1 compressed stream: 4,096
   *  bytes` would read as the compressed size with the unpacked one left
   *  out. */
  readonly sizeOnce: boolean;
  /** What a checksum over everything the run gives back is a checksum of:
   *  `CRC-32 of the unpacked data`. Not `the unpacked file`: the Adler-32
   *  of a PNG's image data is this too. */
  readonly summed: string;
  /** The button that opens what the run gives back as a tab: `Open
   *  unpacked`, `Open unscrambled`, and `Open extracted` for stored bytes. */
  readonly open: string;
  /** Between the field and the file in a tab's title: `image unscrambled
   *  from update.203`. A stored stream's tab is `data from archive.rar`. */
  readonly from: string;
};

const CODEC_WORDS: Readonly<Record<CodecKind, CodecWords>> = {
  compression: {
    stream: "compressed",
    data: "compressed data",
    bytes: "Compressed bytes",
    with: "Compressed with",
    out: "unpacked",
    outData: "unpacked data",
    verb: "unpack",
    verbs: "unpacks",
    read: "unpack",
    sizeOnce: false,
    summed: "the unpacked data",
    open: "Open unpacked",
    from: "unpacked from",
  },
  encoding: {
    stream: "encoded",
    data: "encoded data",
    bytes: "Encoded bytes",
    with: "Encoded with",
    out: "decoded",
    outData: "decoded data",
    verb: "decode",
    verbs: "decodes",
    read: "decode",
    sizeOnce: false,
    summed: "the decoded data",
    open: "Open decoded",
    from: "decoded from",
  },
  scrambling: {
    stream: "scrambled",
    data: "scrambled data",
    bytes: "Scrambled bytes",
    with: "Scrambled with",
    out: "unscrambled",
    outData: "unscrambled data",
    verb: "unscramble",
    verbs: "unscrambles",
    read: "unscramble",
    sizeOnce: true,
    summed: "the unscrambled data",
    open: "Open unscrambled",
    from: "unscrambled from",
  },
  stored: {
    stream: "stored",
    data: "stored data",
    bytes: "Stored bytes",
    with: null,
    out: "extracted",
    outData: "extracted data",
    verb: "extract",
    verbs: "extracts",
    read: "extract",
    sizeOnce: true,
    summed: "the stored data",
    open: "Open extracted",
    from: "from",
  },
  filter: {
    stream: "filtered",
    data: "filtered data",
    bytes: "Filtered bytes",
    with: null,
    out: "unfiltered",
    outData: "unfiltered data",
    verb: "unfilter",
    verbs: "unfilters",
    read: "unfilter",
    sizeOnce: false,
    summed: "the unfiltered data",
    open: "Open unfiltered",
    from: "unfiltered from",
  },
  steganography: {
    stream: "steganographic",
    data: "steganographic data",
    bytes: "Carrier bytes",
    with: "Data hidden with",
    out: "decoded",
    outData: "decoded data",
    verb: "decode",
    verbs: "decodes",
    read: "decode",
    sizeOnce: false,
    summed: "the decoded data",
    open: "Open decoded",
    from: "decoded from",
  },
};

/** The words for one kind of codec. A kind this build has not heard of, or a
 *  run the core sent no kind for, gets the words for compression, which is
 *  what every run was called before codecs had kinds. */
export function codecWords(kind: CodecKind | null | undefined): CodecWords {
  return (kind === null || kind === undefined ? undefined : CODEC_WORDS[kind]) ?? CODEC_WORDS.compression;
}

/** The kinds the landmark sentences name, in the order they are said. */
export const CODEC_KIND_ORDER: readonly CodecKind[] = ["compression", "encoding", "scrambling", "steganography", "stored", "filter"];

/** Whether a string the core sent is a codec kind this build knows. */
export function isCodecKind(s: string): s is CodecKind {
  return Object.hasOwn(CODEC_WORDS, s);
}

/** A compressed run that was opened, and the fields read inside it.
 *
 *  `DECODED_INSIDE` follows an address counted from the front of the unpacked
 *  stream rather than from the front of the file, and the refusals are the
 *  reasons a run was left as the bytes it is, keyed by what the core
 *  reports. */
export const DECODED_INSIDE = "in the unpacked stream";

/**
 * Why a compressed run was left as bytes, keyed by the core's refusal tag
 * (`TemplateNode.refused`), with a line for every tag in `REFUSAL_TAGS`, so
 * a tag the core adds fails `tsc` here until it has words. Look a tag from
 * the core up with `refusedText`, which takes any string.
 *
 * Every size says which size it is, packed or unpacked: a reader can meet
 * 64 MiB and 512 MiB packed, and 64 MiB and 1 GiB unpacked, in one file.
 * "Packed" is the size before unpacking, and not "compressed", since a
 * stored ZIP entry, a base64 run and a PNG's inflated scanlines are held to
 * 64 MiB as well. The hover, `DECODED_REFUSED_TITLE`, says which streams
 * have which limit. The core's `Refusal::message` has the same words.
 */
export const DECODED_REFUSED: Readonly<Record<RefusalTag, string>> = {
  /** A run whose bytes are read into memory whole, past 64 MiB
   *  (`CAP_BYTES` in the core): every codec but deflate, zlib, gzip, zstd
   *  and xz, whatever kind it is; an xz stream that comes to 64 MiB or less
   *  unpacked, or whose index is damaged, since it is decoded whole; and any
   *  run in a joined stream or in edited bytes. */
  "too-large-copy": "too large to unpack (over 64 MiB packed)",
  /** A run unpacked whole that comes to more than 64 MiB: every codec but
   *  deflate, zlib, gzip, zstd and xz, and an xz stream with a BCJ or delta
   *  filter. */
  "too-large-output": "too large to unpack (over 64 MiB unpacked)",
  /** A deflate, zlib, gzip, zstd or xz run, which is read a piece at a time
   *  and so may unpack to more than 64 MiB, up to this. */
  "too-large-lazy": "too large to unpack (over 1 GiB unpacked)",
  /** A deflate, zlib, gzip, zstd or xz run read a piece at a time whose
   *  compressed bytes are over 512 MiB (`Limits::input` in the core), the
   *  most such a run may take up. The limit is on the compressed size, not on
   *  what it unpacks to. Also said after a part's name, as "is …". */
  "too-large-input": "too large to unpack (over 512 MiB packed)",
  /** A zstd run, or an xz stream, read a piece at a time: each frame or
   *  block of it is unpacked whole, and one of them unpacks to more than
   *  64 MiB. A file of one frame or one block, which plain `zstd` and `xz`
   *  write, is refused this way once it is past 64 MiB. */
  "too-large-zstd-frame": "a zstd frame is too large to unpack (over 64 MiB unpacked)",
  "too-large-xz-block": "an xz block is too large to unpack (over 64 MiB unpacked)",
  /** An xz stream whose index lists more than 65,536 blocks
   *  (`Limits::block_marks` in the core), whatever it unpacks to: an index
   *  keeps an entry for every block. The count is the reason, not the size
   *  and not damage. `xz -T0` writes a block for every 24 MiB of output, so
   *  only a tiny `--block-size` or a hostile file gets here. */
  "too-many-xz-blocks": "too many xz blocks to unpack (over 65,536 blocks)",
  /** A zstd frame whose header asks for a window over 128 MiB, which
   *  `zstd --long=28` and higher may write. It is refused before any of it
   *  is unpacked, so nothing says how large it is, and the words name no
   *  size of the stream. */
  "too-large-zstd-window": "zstd with a window over 128 MiB, not unpacked",
  /** A run read from the file in one piece, which takes up more of it than
   *  the editor keeps in memory at once (`RESIDENT_BYTES` in `doc.ts`), so
   *  waiting for it would wait for ever. The limit is in the hover,
   *  `DECODED_REFUSED_TITLE`. */
  "too-much-at-once": "too large for the editor to keep in memory at once",
  failed: "unpacking failed",
  unaligned: "not on a byte boundary",
  /**
   * The file did not say how the run was packed, so nothing tried to unpack
   * it. Kept apart from `failed`, which says a decoder read these bytes and
   * would not have them: a reader told unpacking failed goes looking for
   * damage, and there is none to find here. What a 7z coder that packed
   * nothing, or one whose properties this cannot read, comes to.
   */
  settings: "the file doesn't say how this was packed",
  /** JPEG scans only a baseline decoder can't read, by what kind they are. */
  progressive: "progressive JPEG, not decoded",
  arithmetic: "arithmetic-coded JPEG, not decoded",
  lossless: "lossless JPEG, not decoded",
  hierarchical: "hierarchical JPEG, not decoded",
  "12-bit": "12-bit JPEG, not decoded",
  /** A run read as hex text, two digits to a byte. The mark on the string
   *  itself names the character and where it is. */
  "not-hex": "not hex: a character isn't a hex digit",
  "odd-hex-digits": "odd number of hex digits",
};

/** The same, for a run whose reason is one this build does not know. */
export const DECODED_REFUSED_OTHER = "not unpacked";

/** The words for a refusal tag the core sent, from `DECODED_REFUSED`, or
 *  `DECODED_REFUSED_OTHER` for a tag this build does not know. */
export function refusedText(refused: string): string {
  return isRefusalTag(refused) ? DECODED_REFUSED[refused] : DECODED_REFUSED_OTHER;
}

/** The `default` of a `switch` with a `case` for every refusal tag. `tsc`
 *  fails on the call while a tag has no `case`, since only then is
 *  `refused` something other than `never`. Each such `switch` checks the
 *  tag with `isRefusalTag` first, so this is never reached. */
export function unknownRefusal(refused: never): never {
  throw new Error(`no words for the refusal ${String(refused)}`);
}

/** The hover on both packed-size reasons, so that a reader who meets
 *  64 MiB on one stream and 512 MiB on another reads the same rule from
 *  either. A deflate stream inside an unpacked stream is held to 512 MiB as
 *  well, so edited bytes and joined streams are the only exceptions. */
const PACKED_LIMITS =
  "The editor unpacks streams of up to 64 MiB packed, which is their size before unpacking. The limit is 512 MiB for a deflate, zlib, gzip, zstd or xz stream that has no edited bytes and is not inside a joined stream.";
/** The same for both unpacked-size reasons, 64 MiB and 1 GiB. A deflate,
 *  zlib, gzip or zstd stream whose packed bytes are a copy, in edited bytes
 *  or inside a joined stream, is still unpacked a piece at a time from that
 *  copy, so it has no exceptions here. */
const UNPACKED_LIMITS =
  "The editor unpacks streams to at most 64 MiB. The limit is 1 GiB for a deflate, zlib, gzip or zstd stream, and for an xz stream without a BCJ or delta filter.";

/** The hover on a `DECODED_REFUSED` reason, for the reasons whose words leave
 *  out a limit the reader may want. `resident` is how much of the file the
 *  editor keeps in memory, as `formatLimit` writes it: `32 MiB`. */
export const DECODED_REFUSED_TITLE: Readonly<Partial<Record<RefusalTag, (resident: string) => string>>> = {
  "too-large-copy": (): string => PACKED_LIMITS,
  "too-large-input": (): string => PACKED_LIMITS,
  "too-large-output": (): string => UNPACKED_LIMITS,
  "too-large-lazy": (): string => UNPACKED_LIMITS,
  /** `can write`: zstd makes the window smaller for a small input, so not
   *  every file made with `--long=28` has one this large. */
  "too-large-zstd-window": (): string => "The editor unpacks zstd frames with a window of up to 128 MiB. zstd --long=28 and higher can write frames with a larger window.",
  "too-much-at-once": (resident: string): string => `The editor keeps at most ${resident} of the file in memory.`,
};

/** The hover for a refusal tag the core sent, if its reason has one. */
export function refusedTitle(refused: string, resident: string): string | undefined {
  return isRefusalTag(refused) ? DECODED_REFUSED_TITLE[refused]?.(resident) : undefined;
}

/**
 * What the `+` in front of a decoded field's address is counted from, carried
 * on the mark itself.
 *
 * The `+` is written in front of two different kinds of address here: one
 * counted from the front of an unpacked stream, and one counted from the front
 * of an enclosing structure (`PROPERTIES.withinPlusTitle`). Both reach the
 * inspector, and written down they are the same glyph. What they have in
 * common is that a number is being added to something, so the mark says what,
 * and the two are the same sentence: `Offset within X`.
 *
 * It said `, not a file address` as well, and no longer does. Naming the thing
 * the offset is counted from is the whole job, and a reader told the offset is
 * within the unpacked stream has already been told it is not within the file.
 * A clause ruling out the answer the first half has just replaced is a second
 * sentence to read to learn nothing.
 */
export const DECODED_PLUS_TITLE = "Offset within the unpacked stream";

/**
 * A compressed stream opened as a document of its own: the tab it becomes, the
 * button that opens it, and the line saying where a byte of it came from.
 *
 * `origin` is the same sentence in the status bar and in the inspector, because
 * it is the same fact: this byte was produced by that step, reading those bits
 * of the file. The step names read as the format's own words, not the
 * decoder's: `match, 5 bytes back 12` says a run of five bytes copied from
 * twelve back, and a reader who has never written an inflater can still tell
 * that nothing new was stored there.
 */
/**
 * The checksum step: what a checksum is of, and where those bytes are.
 *
 * The section used to say only whether a check passed. Over an archive entry
 * that is three different claims, since the sum could be over the stored
 * bytes, over the file they unpack to, or over the header in front of them,
 * and a reader asking whether their file is intact was answered about one of
 * them without being told which.
 */
export const CHECKED = {
  /**
   * The row naming the sum and what it is taken over. A noun, like `Position`
   * and `Length` further down: the row is a fact about the field, and the
   * field is the checksum. `Checks`, which this replaces, made the field the
   * one doing the checking, and on a line of its own it was a verb with no
   * subject. Git calls its trailing SHA-1 a checksum too, so the word holds
   * there.
   */
  sumLabel: "Checksum",
  /**
   * That row's fact: `ZIP CRC-32 of the unpacked data · 252 B`. `of` between
   * the sum and its subject rather than a dot, so the row says what the sum
   * is over instead of leaving the reader to guess the relation between two
   * phrases. The dot is kept for the size, as on the address row, so the two
   * rows' sizes sit in the same place and can be compared at a glance, which
   * for a compressed entry is the whole point: 252 B was summed, 178 B is
   * what is in the file.
   *
   * `size` is null when the core has no true count to give without decoding a
   * stream it must not decode just to answer this: an xz block whose stream
   * has not been opened yet, or a 7z stream whose own header carries no
   * length. What it has instead is the packed length, which is a different
   * run of bytes wearing the same units, and printing it here would be
   * printing that run's size under a claim about this one. Once the check
   * itself opens the stream the true count comes free, and the row is
   * updated rather than left wrong in the meantime.
   *
   * `what` is null for a sum over bytes nothing has a name for, such as a PNG
   * chunk's or a card's application directory's: `CRC-8 · 31 B`, with where
   * they are on the row below.
   */
  of: (label: string, what: string | null, size: string | null): string => {
    const sum = what === null ? label : `${label} of ${what}`;
    return size === null ? sum : `${sum} · ${size}`;
  },
  /**
   * Label on the address row when the summed bytes are bytes of the file.
   * The checksum is its subject, as it is for `Points to` and `Read by`, and
   * it is true before the check has run: a sum too big to take unasked
   * covers its bytes whether or not the button has been pressed, which is
   * where `Bytes checked` fell down. `Over` was a bare preposition on a line
   * of its own.
   */
  overLabel: "Covers",
  /**
   * Label on the address row when the sum is over something unpacked, so the
   * bytes at that address are not what was summed but what the summed bytes
   * came out of. Names those bytes for what they are, so the row is a true
   * fact on its own and a reader who reads only it cannot take the sum to be
   * over them; the row above says what it is over. `Unpacked from` lost: the
   * Properties list uses those words over a row about the field at the
   * cursor, and here they would have been about the file the field checks.
   * Named by what the codec did to them: `Compressed bytes` for a deflated
   * ZIP entry, `Scrambled bytes` for a Tascam firmware image.
   */
  fromLabel: (kind: CodecKind | null | undefined): string => codecWords(kind).bytes,
  range: (from: string, to: string, size: string): string => `${from} to ${to} · ${size}`,
  /** That range for bytes of the document a tab was unpacked from, for a
   *  checksum in the tab that covers them. Names the document as the decoder's
   *  line in the same tab does. */
  inDocument: (range: string, document: string): string => `${range} in ${document}`,
  /** That range for bytes that are not this tab's own, with where they are.
   *  `around` is a stream that the tab's own stream is inside: a PNG's joined
   *  image data, in a tab of the pixels unpacked from it. */
  inPlace: (range: string, place: "outside" | "around" | "joined" | "unpacked", document: string): string => {
    if (place === "outside") return CHECKED.inDocument(range, document);
    if (place === "around") return `${range} in the stream that contains this tab's stream`;
    return `${range} ${place === "joined" ? JOINED.inside : DECODED_INSIDE}`;
  },
  /**
   * Label on the row for the check field's own bytes, for a sum that runs over
   * a record the field sits inside. `Its` is the checksum, the subject of
   * `Covers` above it, so the column reads as one sentence: the checksum
   * covers this run, and its own bytes inside it are summed as spaces. That
   * relation is the one thing the address cannot say, and it is the whole
   * reason the bytes are read as something else: a writer cannot know the
   * number until it has added up the field that is going to hold it.
   *
   * `This field` lost: the panel is already about this field, so the label
   * said nothing the reader did not have. `Except` lost on arithmetic:
   * leaving eight bytes out and counting them as spaces give different
   * totals, and a reader who took the word at face value would get the wrong
   * one.
   */
  ownLabel: "Its own bytes",
  /**
   * That row's fact: `@0x94 to @0x9b · 8 B, summed as spaces (0x20)`. The
   * address first, in the same form as the `Covers` row, so the two sit in one
   * column and a reader can see that this run lies inside that one without
   * being told. The clause after the comma is the deviation, and the row only
   * exists when there is one.
   *
   * `summed as`, not `read as`: `Read by` is a label a few rows up in
   * Properties, in another sense of the word, and `summed` ties this row to
   * the Checksum row it belongs to. "Rather than as written" is left to `as`:
   * summing bytes as something is not summing them as themselves, and the
   * sentence that said so was longer than the row. A comma rather than a dot
   * before the clause, as in `calculated X, stored Y`: the dots separate
   * facts, and this is a clause about the fact in front of it.
   */
  own: (from: string, to: string, size: string, byte: number): string =>
    `${CHECKED.range(from, to, size)}, summed as ${CHECKED.summedAs(byte)}`,
  /**
   * The byte those bytes are read as, named. A space printed as hex with its
   * character after it shows a reader nothing they can see, so the two bytes
   * any format uses get a word: `spaces (0x20)`, `zeros (0x00)`. Plural, since
   * it is eight bytes and not one. The word first and the number after it: the
   * word is what a reader takes in, the number is what they add. Any other
   * byte prints as its hex, which no format writes today.
   */
  summedAs: (byte: number): string =>
    byte === 0x20 ? "spaces (0x20)" : byte === 0x00 ? "zeros (0x00)" : `0x${byte.toString(16).padStart(2, "0")}`,
  /** What is being summed, in words, after `of`. This and the four below name
   *  the thing; the exact bytes are the address row's to say. Here, PNG: the
   *  chunk's type and data, and not the length in front of them. */
  chunk: "this chunk's type and data",
  /** gzip's header CRC-16 and LHA's header checksum. `this` rather than
   *  `the`, since an LHA archive has a header per entry. */
  header: "this header",
  /** A stored archive entry: its data as it sits in the archive. `entry`
   *  rather than `the file`, which in a hex editor means the document being
   *  edited. Both users of this string, ZIP and LHA, are archives of entries. */
  file: "this entry's stored data",
  /** A deflated entry or a gzip stream: the sum is over what unpacks, and
   *  those bytes are nowhere in the file. `the file these bytes unpack to`
   *  lost: `these bytes` pointed at a row the reader had not reached. Named
   *  by what the codec did: a Tascam update's checksum is of `the
   *  unscrambled data`. */
  unpacked: (kind: CodecKind | null | undefined): string => codecWords(kind).summed,
  /** An xz block's own check, over what that one block unpacks to rather
   *  than the whole stream around it. `unpacked` above would say the wrong
   *  thing here: a stream holding several blocks unpacks to all of them
   *  together, and this sum is over one block's share of that, not the
   *  whole. `this block's`, not `the block's`: the check field the row
   *  belongs to sits inside exactly one, so there is no other block to
   *  confuse it with. */
  unpackedMember: "this block's unpacked bytes",
  /** Git index and pack index: the trailing SHA-1 over the whole file before
   *  it, in the words git's own format doc uses. */
  upTo: "everything before this checksum",
  /** A check that did not happen, which is neither a pass nor a failure and
   *  must not read as one: the slot it lands in is the slot that otherwise
   *  says Valid or Mismatch. The state first, then what went wrong. */
  notChecked: (why: string): string => `Not checked · ${why}`,
  missingBytes: "some bytes could not be loaded",
  unknownFailure: "the check could not be run",
  /** The button for a sum too big to take without being asked. The size it
   *  would read is on the row above it. */
  run: (label: string): string => `Check the ${label}`,
} as const;

/**
 * The Date & time row: what a timestamp field's number comes to, printed under
 * the number itself, which stays where it is.
 *
 * The row used to be eight cases written out in the panel, one per format, and
 * the words were whichever each case reached for: `(UTC)`, `(QuickTime epoch,
 * UTC)`, `(MS-DOS local time)`. The core now answers one question for any field
 * a template declares as a time, and the answer is one of three things: an
 * instant with a zone, the value this format writes when it has no time to
 * record, or a number that is not a date. The digits are built in code, to the
 * precision the field has; everything round them is here.
 */
export const TIME = {
  /**
   * The instant: `2023-08-05 11:22:47 UTC`. The zone follows the digits with a
   * space and nothing else, as `date -u` and every log line print one. The
   * parentheses it used to sit in made the zone an aside, and it is the
   * opposite of one: the same digits name a different moment in every zone the
   * reader might be in, and which is meant is the one thing the digits cannot
   * say. Each of the three phrases below is read in the same slot after the
   * same shape of digits, so a reader who has seen `UTC` there once reads the
   * other two as the same kind of fact.
   */
  at: (digits: string, zone: FieldTime["zone"]): string => `${digits} ${TIME.zone[zone]}`,
  zone: {
    /**
     * The format counts from a fixed instant, so the digits name one moment
     * everywhere: gzip, tar, PE, MP4 and a FILETIME. Bare, as every tool prints
     * it. The old QuickTime row said `(QuickTime epoch, UTC)`, and the epoch is
     * gone on purpose: once the count is turned into a date, where the count
     * started is how the number was read rather than what it says, and the type
     * row is where that belongs.
     */
    utc: "UTC",
    /**
     * Wall-clock digits from the machine that wrote the file, in whatever zone
     * that machine was in, which the file does not record: a ZIP's or a
     * cabinet's MS-DOS time, and the dates a classic Mac wrote. The digits are
     * shown as written and are never shifted, so what follows them has to say
     * two things without running long: whose clock, and that the zone is not
     * there to be had.
     *
     * `local time` is the term the ZIP specification and zipinfo use, and the
     * one a reader would look up. On its own it can also be read as the
     * reader's local time, converted for them, which is the one reading this
     * row must never allow. `zone not recorded` closes it: a zone the file does
     * not hold cannot have been converted from. It is also the fact a reader
     * who wants the real instant needs, since the zone is theirs to supply.
     *
     * `MS-DOS local time`, which this replaces, named one format's encoding on
     * a row that now covers two, and said nothing about the zone at all.
     */
    local: "local time, zone not recorded",
    /**
     * The format does not say whether the number is UTC or the writer's clock,
     * so this cannot either. Both possibilities named, and the reason in the
     * words `DECODED_REFUSED` uses for a file that does not say how a run was
     * packed. Not `zone unknown`, which reads as this app failing to work it
     * out; and not `zone not recorded`, which is the phrase above and would
     * make this case look like that one, where the reader at least knows a wall
     * clock was read. No built-in template gives this answer yet.
     */
    unknown: "UTC or local, the format doesn't say",
  } satisfies Record<FieldTime["zone"], string>,
  /**
   * The value stored is the one this format writes when it has no time to
   * record: gzip's `mtime` of 0, which means the compressor had none to put
   * there and not the first second of 1970. Only a format that declares its
   * none-value gets this row, since the same 0 in a tar is a real time, so the
   * row can say it outright. A fact about what the writer put in the file,
   * under a heading that already names what was not recorded, so it does not
   * repeat its subject.
   *
   * `Not specified (stored as 0)`, which this replaces, repeated the number
   * from the value row directly above it, which no clause in this panel does,
   * and left "specified" open by whom.
   */
  unset: "Not recorded",
  /**
   * The number does not name a moment. Two ways to get here, one line for both:
   * the instant falls outside years 1 to 9999, which is what a garbage 64-bit
   * tick count in a corrupt file comes to, or a packed MS-DOS field is not a
   * date at all: month 0, a thirteenth month, the thirtieth of February. Said
   * as a fact about the value and not as a check that failed. `Invalid Unix
   * timestamp` and `Invalid MS-DOS date/time`, which this replaces, led with
   * the encoding's name, read as the app refusing to decode one, and were two
   * strings for one fact. No format name, since the heading already says the
   * field is a date and the type row says how it is stored. "Valid" is left out
   * for the same reason: it is a validator's word, and the reader's takeaway
   * should be that these bytes do not hold a date, not that something rejected
   * them. The raw number stays in the value row above.
   */
  impossible: "Not a date",
  /**
   * Under a moment whose seconds read 60. The digits are right as they stand
   * and stay bare, but almost no other tool can print a 60th second (a JS Date
   * or a Python datetime cannot hold one), so a reader who meets `:60` here for
   * the first time is more likely to suspect the editor than to recognise a
   * leap second. Two words give them the term to look up. Only ever shown for
   * a moment that falls in one, which is about 27 seconds of history, so the
   * line costs nothing elsewhere. `Inside` ties it to this moment: bare
   * `Leap second` could be read as a fact about the type, since TT2000 is
   * described everywhere as counting leap seconds, and a reader would then
   * expect to see it under every TT2000 date.
   */
  leapSecond: "Inside a leap second",
  /** The quieter line under a moment that is right as far as it goes. Keyed by
   *  `FieldTime.note`. */
  note: {
    /**
     * Under a moment on or after the day the leap second list stops. The
     * digits were worked out as if no leap second is added after the last one
     * on the list, which is the only thing a conversion can do, so the line
     * does not say so; it states the fact the digits depend on. The date is
     * the day the list runs out, not 2016 when the last leap second was added,
     * because it is the day this line starts appearing, so a reader can see
     * why a 2020 date has no note and a 2028 date does. `not yet known` stays
     * true once the built-in list is older than the IERS's next decision; `not
     * yet announced` would not. Which way the digits are off if one is added
     * (the true UTC is earlier, by a second per leap second) needs a whole
     * sentence to say without `early` and `late` reading two ways, so it is
     * left out: a reader who knows what a leap second is knows the direction,
     * and one who does not has the term first on the line to look up. No verb
     * with an unstated subject (`Assumes no leap seconds after`), since the
     * panel already mixes facts about the writer (`Not recorded`) with facts
     * about the conversion and the subject would not resolve.
     */
    past_leap_second_table: (until: string): string => `Leap seconds after ${until} not yet known`,
    /**
     * Under a moment before 1972-01-01 UTC. Before then UTC had no leap seconds
     * and was kept near Earth rotation with stretched seconds and fractional
     * steps, and before 1960 it did not exist, so any UTC for these dates is a
     * convention. The one followed is the NASA CDF library's, with its offsets
     * from 1960 and none earlier: the line names it, since that is the fact a
     * reader who works with data from this era needs to reproduce the digits,
     * and it is a name they can search. `other tools may differ` is the whole
     * hedge. How much they differ is milliseconds for 1960 to 1971 and a
     * second or more before 1960, and one line cannot carry both honestly, so
     * a second string for pre-1960 was considered and dropped: the reader who
     * cares about the size already knows the era, and for them the convention
     * is the whole answer. `1972` is in the line for the same reason the list's
     * end date is in the one above: it is where this note starts. Not `leap
     * second table`, the CDF library's own name for its file, since a reader
     * who knows there were no leap seconds before 1972 would read that as a
     * mistake. Comma, not a semicolon, as `UTC or local, the format doesn't
     * say` is joined.
     */
    before_leap_seconds: "UTC before 1972 per NASA's CDF library, other tools may differ",
  } satisfies Record<NonNullable<FieldTime["note"]>, string | ((until: string) => string)>,
} as const;

/**
 * The quieter line under a moment, or null when it needs none. A note from the
 * core wins over the leap second's own line, though no moment has both: the
 * table's first leap second is after 1972 began and its last is long before it
 * runs out. The day the table runs out is printed as the date alone, since it
 * is a whole day and the line is about days.
 */
export function timeNoteText(time: FieldTime): string | null {
  if (time.note === "past_leap_second_table" && time.leap_table_expires !== null) {
    return TIME.note.past_leap_second_table(new Date(time.leap_table_expires * 1000).toISOString().slice(0, 10));
  }
  if (time.note === "before_leap_seconds") return TIME.note.before_leap_seconds;
  return time.state === "leap" ? TIME.leapSecond : null;
}

/**
 * A stream joined from several runs elsewhere in the file, and the fields read
 * inside it: a PDB stream kept in pages wherever the writer found room, a BAM
 * cut into BGZF blocks every 64 KB whether or not a record ended there.
 *
 * "Joined" is the one word for the operation everywhere it shows: the type
 * column's `joined → Bam`, the Position clause `start of joined stream`, and
 * the `+` of every address inside. It is not "unpacked" because a PDB page
 * was never packed. The runs themselves are named by the field each one is
 * (`pages[12]`, `blocks[3].compressed`), which is also the stream-order index,
 * so no "part N of M" is needed beside them.
 */
export const JOINED = {
  /** Heading over the rows saying which run a field's first byte is kept in.
   *  `Starts in` rather than `Stored in`, which is false for a BAM block, and
   *  true of a field that crosses into the next run as well. */
  startsIn: "Starts in",
  /**
   * The same heading in a tab of the joined stream's own, where the rows are
   * about the byte under the cursor rather than the field's first byte: a tab
   * over a stream of plain bytes is one field, which starts in the first run
   * wherever the cursor is. Names the byte by what picked it, so the rows are
   * not taken for the whole field, and `is at` reads on into every row under
   * it. Not `Unpacked from`, which is false for a PDB page and an HDF4 block
   * and only half true for a BGZF block, whose stream was joined.
   */
  underCursor: "Byte under the cursor is at",
  /**
   * The row itself: the field's first byte, as an offset inside what the run
   * gives, and the run. For a run that was unpacked, the offset is inside what
   * it unpacks to and not inside the compressed bytes, and the codec kind's
   * word for its output (`unpacked`, `decoded`) says so outside the name,
   * since it describes the output rather than the field. The same shape as
   * `PROPERTIES.withinAt`.
   */
  at: (at: string, run: string, packed: boolean, kind: CodecKind | null | undefined): string =>
    packed ? `${at} in ${codecWords(kind).out} ${run}` : `${at} in ${run}`,
  /** The same words on that offset's `+`. See `DECODED_PLUS_TITLE`. */
  plusTitle: (run: string, packed: boolean, kind: CodecKind | null | undefined): string =>
    packed ? `Offset within ${codecWords(kind).out} ${run}` : `Offset within ${run}`,
  /** For a run stored as it sits in the file, where the byte is in the file,
   *  which is the question a reader of a PDB has first. */
  inFile: (at: string): string => `${at} in the file`,
  /** The same in a tab of the joined stream's own, which is a document and
   *  not the file, so `the file` there could be read as the tab. Named as the
   *  decoder's line under it names the file. */
  inNamedFile: (at: string, file: string): string => `${at} in ${file}`,
  /**
   * A BGZF block's byte as a BAI or a CSI stores it: the number, and its two
   * halves under the names the BAI's own rows give them, so the three can be
   * matched by eye against an index. No `@` or `+` inside: these are numbers
   * an index holds, not addresses to go to.
   */
  virtualLabel: "Virtual offset",
  virtual: (voffset: string, blockOffset: string, inBlock: string): string =>
    `${voffset} · block_offset ${blockOffset} · in_block ${inBlock}`,
  virtualTitle: (blockAt: string): string =>
    `voffset = block_offset << 16 | in_block, as the BAI stores it. block_offset is where the BGZF block starts in the file (${blockAt}); in_block counts from the start of what that block unpacks to.`,
  /** On the `+` of any address inside a joined stream, and after the address
   *  at the top of the panel. See `DECODED_PLUS_TITLE` and `DECODED_INSIDE`. */
  plusTitleStream: "Offset within the joined stream",
  inside: "in the joined stream",
  /** On the listing row and in the inspector for a joined stream short enough
   *  to hold whole, where `UNPACKED.open` sits for a compressed run. The noun
   *  the addresses inside already use; a PDB page and an HDF4 block were never
   *  packed. The hover is `UNPACKED.openTitle`, which is true of both. */
  open: "Open joined stream",
  /** For a joined stream the template offers to open wherever the cursor
   *  is, such as a Proxmark3 dump's `memory`: `Open memory`. In the
   *  inspector, wherever the cursor is in the file, and on the stream's
   *  heading in the listing. The hover is `UNPACKED.openTitle`. */
  openNamed: (field: string): string => `Open ${field}`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because the stream's parts take up more than 64 MiB of the file
   * (`too-large-copy`): the tab keeps a copy of every part that it cannot
   * read from the file, packed or not.
   * The stream still reads a part at a time where it is declared, so this is
   * not a reason on its node the way `DECODED_REFUSED` is. `tab` is the title
   * the tab would have had, as in `failed`.
   */
  tooLarge: (tab: string): string => `Couldn't open ${tab}: its parts take up over 64 MiB in the file.`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because the stream is over 64 MiB and has a hole, or a part cut
   * to its slot (`too-large-output`). A stream that large is read a part at
   * a time, and that read can't yet leave gaps or cut a part short. Usually
   * a block number far past the rest, such as a stray key in an RFID dump.
   */
  tooLargeWithGaps: (tab: string): string => `Couldn't open ${tab}: it's over 64 MiB, and a stream that large can't have missing or cut parts yet.`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because one compressed part unpacks to more than 1 GiB
   * (`too-large-lazy`), the limit for a compressed stream read a piece at a
   * time. `unpacks to` says the 1 GiB is unpacked size, not size in the file,
   * which is what `tooLarge` above is about. The core does not say which
   * part; a read of that part in the listing names it.
   */
  partTooLarge: (tab: string): string => `Couldn't open ${tab}: one of its parts unpacks to over 1 GiB.`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because one compressed part is over 512 MiB compressed
   * (`too-large-input`), the most a compressed stream read a piece at a time
   * may take up. The limit is on that one part, not on the parts together,
   * and on its compressed size. The core does not say which part.
   */
  partTooLargeInput: (tab: string): string => `Couldn't open ${tab}: one of its parts is over 512 MiB compressed.`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because one compressed part has a zstd frame, or an xz block,
   * that unpacks to more than 64 MiB (`too-large-zstd-frame`,
   * `too-large-xz-block`): each frame or block is unpacked whole. The core
   * does not say which part; a read of that part in the listing names it.
   */
  partZstdFrameTooLarge: (tab: string): string => `Couldn't open ${tab}: one of its parts has a zstd frame that unpacks to over 64 MiB.`,
  partXzBlockTooLarge: (tab: string): string => `Couldn't open ${tab}: one of its parts has an xz block that unpacks to over 64 MiB.`,
  /** The same, when one part is an xz stream whose index lists more than
   *  65,536 blocks (`too-many-xz-blocks`). */
  partXzTooManyBlocks: (tab: string): string => `Couldn't open ${tab}: one of its parts has over 65,536 xz blocks.`,
  /**
   * In the status bar, when Open joined stream was pressed and the core
   * refused because one compressed part needs more of the file at once than
   * the editor keeps in memory (`too-much-at-once`): a zstd frame or an xz
   * block over 16 MiB compressed, which a read of it takes from the file
   * whole. The words are the ones a compressed field refused that way shows
   * (`DECODED_REFUSED`). The core does not say which part.
   */
  partTooMuchAtOnce: (tab: string): string => `Couldn't open ${tab}: one of its parts is too large for the editor to keep in memory at once.`,
  /**
   * In the status bar, when Open joined stream was pressed and joining the
   * whole stream failed: a part would not read, would not unpack, or unpacked
   * to another length than its block said. The core does not say which part,
   * so neither does this, and `read or unpacked` is true of a stored run and
   * a packed one alike. `tab` is the title the tab would have had, which names
   * what was pressed. Also said for any refusal this build has no words for.
   */
  failed: (tab: string): string => `Couldn't open ${tab}: one of its parts couldn't be read or unpacked.`,
  /** Which of the above a refusal of Open joined stream is, by the core's
   *  refusal tag. A part the core decodes whole that unpacks to too much, or
   *  that it will not unpack for any other reason, refuses the stream as
   *  `failed`, so `too-large-zstd-window` says what `failed` says. So does a
   *  tag this build does not know. `too-large-output` is the stream itself,
   *  too large to hold whole with gaps in it. */
  refused: (refused: string, tab: string): string => {
    if (!isRefusalTag(refused)) return JOINED.failed(tab);
    switch (refused) {
      case "too-large-copy":
        return JOINED.tooLarge(tab);
      case "too-large-lazy":
        return JOINED.partTooLarge(tab);
      case "too-large-input":
        return JOINED.partTooLargeInput(tab);
      case "too-large-zstd-frame":
        return JOINED.partZstdFrameTooLarge(tab);
      case "too-large-xz-block":
        return JOINED.partXzBlockTooLarge(tab);
      case "too-many-xz-blocks":
        return JOINED.partXzTooManyBlocks(tab);
      case "too-much-at-once":
        return JOINED.partTooMuchAtOnce(tab);
      case "too-large-output":
        return JOINED.tooLargeWithGaps(tab);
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
        return JOINED.failed(tab);
      default:
        return unknownRefusal(refused);
    }
  },
  /** Names the tab a joined stream opens in. The same shape as
   *  `UNPACKED.tabTitle`. */
  tabTitle: (field: string, file: string): string => `${field} joined from ${file}`,
  /**
   * Typing in that tab, when every run it joins is stored as it sits in the
   * file. The tab is what refuses: a field lying wholly in one of those runs
   * can be edited in the file's own tab. A stream with any unpacked run gets
   * `UNPACKED.readOnly` instead, since those bytes are in no place to edit.
   */
  readOnly: (file: string): string => `This tab is read-only. Edit in ${file} instead`,
} as const;

export const UNPACKED = {
  /** Heading over the one row saying which decoder step produced this field's
   *  bytes. The groups above it say which fields decided the field's shape;
   *  this says the bytes are there at all. In a tab of a joined stream it
   *  heads that line only for a run that was unpacked, under the rows saying
   *  where the byte is kept (`JOINED.underCursor`). */
  originHead: "Unpacked from",
  /** Names the tab: what was unpacked, and what out of, in the words for what
   *  the stream's codec does: `image unscrambled from update.203`. */
  tabTitle: (field: string, file: string, kind: CodecKind | null | undefined): string => `${field} ${codecWords(kind).from} ${file}`,
  /** On the listing heading, in the inspector and in the report, for a
   *  stream that opened: `Open unpacked`, `Open unscrambled`. */
  open: (kind: CodecKind | null | undefined): string => codecWords(kind).open,
  /** In the status bar after Open unpacked was pressed on a stream large
   *  enough to take several goes, until the tab opens. `percent` is how much
   *  of the compressed data has been read and `size` what it has unpacked to
   *  so far; the final size is not known until the end. Only deflate, zlib,
   *  gzip, zstd and xz streams unpack in goes (`codec/lazy/`), so these
   *  words are always the ones for compression. An xz stream is not
   *  unpacked a go at a time, though: one past 64 MiB unpacked is laid out
   *  from its index and block headers, and one that fits is copied a piece
   *  at a time and then unpacked in a single go. So for xz nothing is
   *  unpacked while `percent` moves, and a stream that fits reaches 100%
   *  before it is unpacked. `size` is left out while nothing has been
   *  unpacked, rather than saying "0 B unpacked so far" for the whole of an
   *  xz stream's wait. */
  unpacking: (field: string, percent: string, size: string | null): string =>
    size === null
      ? `Unpacking ${field}… ${percent} through the compressed data. A new tab opens when unpacking finishes.`
      : `Unpacking ${field}… ${percent} through the compressed data, ${size} unpacked so far. A new tab opens when unpacking finishes.`,
  /** In the status bar after Open unpacked, or Open joined stream, was
   *  pressed on a stream whose bytes have not been read from the file yet.
   *  They are read and the tab opens without a second press; a large stream
   *  then says `unpacking` instead. Any kind of stream, so no codec's verb. */
  loading: (field: string): string => `Loading ${field} from the file… A new tab opens when it is ready.`,
  /** In the status bar when the stream's bytes were read and dropped again
   *  before it could be opened, or when the core refused a joined stream as
   *  `too-much-at-once`: the editor keeps at most `resident` of the file in
   *  memory (`RESIDENT_BYTES` in `doc.ts`, written by `formatLimit`), and a
   *  stream that needs more of the file than that at once never has all of it
   *  there. `tab` is the title the tab would have had, as in
   *  `JOINED.failed`. */
  tooMuchAtOnce: (tab: string, resident: string): string =>
    `Couldn't open ${tab}: it needs more than ${resident} of the file in memory at once, and the editor keeps at most ${resident}.`,
  /** In the status bar when reading the stream's bytes from the file failed.
   *  `reason` is the `ReadFailure` message, which names the bytes and says
   *  why. */
  readFailed: (tab: string, reason: string): string => `Couldn't open ${tab}: ${reason}`,
  openTitle: (field: string): string => `Open ${field} as a document of its own`,
  /** Typing, pasting or any other edit inside an unpacked stream. A byte of it
   *  is worked out from every compressed byte before it, so there is nowhere to
   *  put a change to one. */
  readOnly: "Unpacked data cannot be edited yet",
  /** Where the byte under the cursor came from. `bits` is the stretch of the
   *  compressed run the decoder read, worded by `bits` below, and `step` says
   *  what the decoder did there. */
  origin: (bits: string, file: string, step: string): string => `from ${UNPACKED.originRow(bits, file, step)}`,
  /**
   * The same fact without the leading `from`, for the panel, where the heading
   * over the row already supplies it.
   *
   * The file name stays: several unpacked streams can be open at once, and the
   * panel is read without a glance at the tab strip, so a bit address with no
   * file in front of it names nothing. The step stays because it is the half
   * that says whether anything new was stored there.
   *
   * The noun comes in with `bits`, since it is not always "bits": a step that
   * read nothing is worded differently from one that read a range, and this
   * sentence should not have to know which it was handed.
   */
  originRow: (bits: string, file: string, step: string): string => `${bits} of ${file}: ${step}`,
  /** One end of that range: `@0x1a3.5` is bit 5 of byte 0x1a3. Marked like
   *  every other address, since it is one, and it is read beside byte counts
   *  and code numbers that are not. */
  bit: (bit: number): string => `${ADDRESS_MARK}${byteDigits(Math.floor(bit / 8))}.${bit % 8}`,
  /**
   * The stretch of the compressed run a step read, noun and all: `bits @0x1a3.5
   * to @0x1a4.2` is half-open, from the first bit up to but not including the
   * second.
   *
   * A step that read nothing is `no bits at @0x6.0`. Its two ends are the same
   * bit, and `bits @0x6.0 to @0x6.0` would put the step on a bit it never
   * touched. This is the usual case for LZMA, not a corner of it: the range
   * coder pulls a byte only when its arithmetic runs short, so most symbols
   * pull none and one later symbol pulls the byte that paid for several. Two
   * other steps are empty for other reasons: LZMA properties a container
   * supplied instead of the run holding them (lzip fixes them by convention,
   * 7z writes them in the archive header), and a deflate match that read no
   * extra bits past the code that named it.
   *
   * The position is kept because it is real and it is what the reader asked.
   * The trace tiles the run, so an empty step's one bit is where the decoder
   * stood: the bit the next read would have started at. It is also the only
   * thing there is to look by, since a mark of no width cannot be drawn in the
   * other tab.
   *
   * `===` rather than `<=`: the trace asserts that steps tile, so an end before
   * its start is a bug, and a range that reads backwards shows it where "no
   * bits" would hide it.
   */
  bits: (from: number, to: number): string =>
    from === to ? `no bits at ${UNPACKED.bit(from)}` : `bits ${UNPACKED.bit(from)} to ${UNPACKED.bit(to)}`,
  /**
   * What the decoder did, in the format's own words rather than the decoder's.
   *
   * `match, 5 bytes back 12` says a run of five bytes copied from twelve back;
   * a reader who has never written an inflater can still see that nothing new
   * was stored there. A header or table step names its field, because "header"
   * alone does not say which of a dozen fields the cursor is standing on.
   */
  step: (kind: string, len?: number, dist?: number, field?: string): string => {
    if (kind === "match" && len !== undefined && dist !== undefined) {
      return `match, ${len === 1 ? "1 byte" : `${len.toLocaleString()} bytes`} back ${dist.toLocaleString()}`;
    }
    if ((kind === "header" || kind === "table") && field !== undefined) {
      const named = UNPACKED.fieldName[field];
      if (named !== undefined) return named;
    }
    return UNPACKED.stepName[kind] ?? kind;
  },
  /** The steps that are only themselves, with nothing to measure. */
  stepName: {
    literal: "literal",
    stored: "stored",
    pixel: "pixel",
    block: "block header",
    header: "block header",
    table: "Huffman table",
    "end-of-block": "end of block",
    opaque: "unpacked",
    filtered: "filtered row",
    dc: "DC difference",
    ac: "AC coefficient",
    zrl: "ZRL, 16 zero coefficients",
    eob: "EOB, the rest of the block is zero",
    base64: "base64 group",
    hex: "hex digit pair",
    // A pair with "-" in it, which some dumps have for a byte that was not read.
    "hex-unknown": "unknown hex digit pair",
    ignored: "ignored",
    // Bytes of a joined stream no part gave: a block missing from a dump.
    missing: "missing",
  } as Readonly<Record<string, string>>,
  /**
   * The named fields a deflate header and its code tables are made of, keyed by
   * what the core calls each one. The format's own names are kept, because a
   * reader with RFC 1951 open should be able to find the same word there;
   * what is added is the few words saying what it decides.
   */
  fieldName: {
    bfinal: "last-block flag",
    btype: "block type",
    hlit: "literal code count",
    hdist: "distance code count",
    hclen: "code-length count",
    len: "stored length",
    nlen: "stored length check",
    padding: "padding to the next byte",
    wrapper: "wrapper bytes",
    token: "sequence token",
    length_extra: "extra length bits",
    offset: "match offset",
    frame_header: "frame header",
    block_header: "block header",
    block_checksum: "block checksum",
    content_checksum: "content checksum",
    frequency_table: "frequency table",
    filter: "row filter",
    pass: "Adam7 pass",
    row: "row number",
    filter_def: "filter definition",
    footer: "footer",
    pxu_flags: "element type and compression",
    pxu_width: "elements per row",
    pxu_height: "rows",
    pxu_bits: "index bits per token",
    lzma_props: "LZMA properties (lc, lp, pb)",
    range_init: "range decoder init",
    unpacked_size: "unpacked size",
    code_len: "code-length code",
    lit_len: "literal code length",
    dist_len: "distance code length",
    repeat: "repeated code lengths",
  } as Readonly<Record<string, string>>,
  /** The marks the two tabs keep on each other, named where a reader hovers. */
  linkedIn: "The bits this byte was unpacked from",
  linkedOut: "The bytes these bits unpacked to",
  /** Clicking one of those marks. */
  followIn: (file: string): string => `Show these bits in ${file}`,
  followOut: (tab: string): string => `Show these bytes in ${tab}`,
};

/**
 * A list read as a table of its own, in a tab beside the file's.
 *
 * Every word for what a row is comes from the format: samples of a WAV,
 * records of a dBase file, values of a list nothing has a better word for. So
 * the strings take the singular and make the plural here, rather than each
 * caller working out whether it holds one word or two.
 */
/** Which block, channel or row a table is, outermost first, written the way
 *  the inspector writes an element and counted from 0 as it is:
 *  `blocks[1] (of 2), channels[2] (of 64)`, or without the counts,
 *  `blocks[1], channels[2]`, where room is short. The index is never grouped
 *  with commas, since `blocks[1,024]` reads as two indices. */
function placesText(places: readonly TablePlace[], counts: boolean): string {
  return places.map((p) => (counts ? `${p.list}[${p.index}] (of ${p.of.toLocaleString()})` : `${p.list}[${p.index}]`)).join(", ");
}

export const TABLE = {
  /** The button that opens the table, wherever it is offered: the panel at the
   *  cursor, the listing heading, a run chip's tooltip. The row word carries
   *  what the table is of, so a reader who presses it knows what the rows will
   *  be before the tab opens. */
  open: (rowWord: string): string => `View ${plural(rowWord)} as table`,
  /** Names the tab. The file stays on it because several tables can be open at
   *  once, and `samples as table` alone names the wrong one as readily as the
   *  right one. */
  tabTitle: (field: string, file: string, places: readonly TablePlace[] = []): string =>
    places.length === 0 ? `${field} as table · ${file}` : `${field} as table · ${placesText(places, false)} · ${file}`,
  /** The same on hover, spelled out: what the rows are, and where they came
   *  from, with the counts the tab leaves out. */
  tabTooltip: (rowWord: string, field: string, file: string, places: readonly TablePlace[] = []): string =>
    places.length === 0
      ? `Table of ${plural(rowWord)} from ${field} of ${file}`
      : `Table of ${plural(rowWord)} from ${field}, ${placesText(places, true)}, of ${file}`,
  /** The table's name over it, with which one of several it is when it sits
   *  in counted lists: `samples, blocks[1] (of 2), channels[2] (of 64)`. */
  title: (field: string, places: readonly TablePlace[]): string =>
    places.length === 0 ? field : `${field}, ${placesText(places, true)}`,
  /** What the export's file name says the table is: `samples.blocks[1].channels[2]`. */
  exportTable: (field: string, places: readonly TablePlace[]): string =>
    [field, ...places.map((p) => `${p.list}[${p.index}]`)].join("."),
  /** How many rows there are, in the bar above them. */
  count: (n: number, rowWord: string): string => countText(n, rowWord),
  /**
   * What one row is, said once above the table so the columns do not have to
   * say it. A rate makes the spacing worth stating: 44,100 rows a second is
   * the fact that turns a quarter of a million rows into five seconds of
   * sound.
   */
  rowMeaning: (rowWord: string, columnWord: string, spacing: string): string =>
    `Each row is one ${rowWord} of each ${columnWord}, ${spacing} apart.`,
  /** The same where the shape has no word for a column. */
  rowMeaningPlain: (rowWord: string, spacing: string): string => `Each row is one ${rowWord}, ${spacing} apart.`,
  /** Following one of those facts to where it is stored. Not on the button
   *  itself, which is read as a fact rather than as a control: the label and
   *  the value are what the reader came for, and where it lives is the answer
   *  to pressing it. */
  factTitle: (label: string): string => `Show where ${label} is stored`,
  /** The same, for a fact the bar writes in another unit than the file does:
   *  the value as written comes first. */
  factTitleWritten: (label: string, written: string): string => `${label} = ${written}. Show where ${label} is stored`,
  /** The row's number. A bare `#` because the column beside it already says
   *  what the rows are. */
  index: "#",
  /** The same line turned, where it is a line of numbers across the top with
   *  nothing beside it saying what they count: `sample #`, above 0, 1, 2. */
  turnedIndex: (rowWord: string): string => `${rowWord} #`,
  /** What the format calls the row, for a table whose rows have names: a
   *  TDMS channel's path. */
  rowName: "name",
  /** When the rows are spaced in time, where they are in it. The unit is in
   *  the heading rather than in every cell, and is the one the last row's
   *  time calls for: `time (ms)` for 4,096 samples 64 µs apart. */
  time: (unit: string): string => `time (${unit})`,
  /** A column the shape's names do not cover, numbered from 0 as the title
   *  numbers the lists a table sits in: `channel 0`. The number has no
   *  thousands separator, like an index in the title. */
  column: (columnWord: string, n: number): string => `${columnWord} ${n}`,
  /** A column of a table whose columns come in groups, each group and each
   *  column in it numbered from 0: `IF 1 channel 4`. */
  groupColumn: (groupWord: string, group: number, columnWord: string, n: number): string => `${groupWord} ${group} ${columnWord} ${n}`,
  /** The same on hover, with the group's word written out and each index
   *  written as the title writes `channels[2] (of 64)`: the index in square
   *  brackets and the count after it, `Polarisation [1] (of 4), channel [4]
   *  (of 96)`. A bare `1 (of 4)` reads as the first of four. As in the title,
   *  a count has thousands separators and an index does not. */
  groupColumnTitle: (spelled: string, group: number, groups: number, columnWord: string, n: number, per: number): string =>
    `${spelled} [${group}] (of ${groups.toLocaleString()}), ${columnWord} [${n}] (of ${per.toLocaleString()})`,
  /** A column of a group the file names, by that name: `CR channel 4` for
   *  the third polarisation product of a PSRFITS file whose `POL_TYPE` is
   *  `AABBCRCI`. */
  namedGroupColumn: (groupName: string, columnWord: string, n: number): string => `${groupName} ${columnWord} ${n}`,
  /** The same on hover, written as `groupColumnTitle` with the name before
   *  the index: `Polarisation product CR [2] (of 4), channel [4] (of 3,328)`.
   *  CR is the real part of a cross product of the two polarisations, so
   *  a named group is called a product. */
  namedGroupColumnTitle: (spelled: string, groupName: string, group: number, groups: number, columnWord: string, n: number, per: number): string =>
    `${spelled} product ${groupName} [${group}] (of ${groups.toLocaleString()}), ${columnWord} [${n}] (of ${per.toLocaleString()})`,
  /** The word to number columns by when the shape gives none. */
  columnFallback: "column",
  /** The two columns of the data lens: where the row is kept, and how much of
   *  the file it is. Off until the reader asks, since a table of samples is
   *  about the sound and not about the bytes. */
  storedAt: "Stored at",
  size: "Size",
  /**
   * The same two columns for a table whose cells are in several places rather
   * than in one run: a pandas frame's row is one value out of each of a few
   * blocks, and a transposed tensor's row steps through its storage.
   *
   * The row shows where its first cell is, because that is the one address
   * that is true of the row, and says where to find the others. There is no
   * one length, so the size column says what there is instead of a number
   * covering bytes the row does not hold.
   */
  cellsApart: "This row's cells are in different places. Hover a cell for its address.",
  sizePerCell: "per cell",
  /** A cell with no bytes behind it, in the address column: short enough for
   *  the column, with the whole reason on the cell's hover below. */
  noBytes: (why: "counted" | "nowhere"): string => (why === "counted" ? "computed" : "unknown"),
  /**
   * The same on the cell's own hover, which is where there is room to say why.
   *
   * Two cases. A counted index label was worked out from a start and a step
   * and was never written anywhere. The other is a value whose place this
   * reading could not work out, which says only that.
   */
  noBytesWhy: (why: "counted" | "nowhere"): string =>
    why === "counted" ? "No bytes: computed from the index's start and step." : "No bytes: unknown location.",
  /** Where one cell's bytes are, on its hover, when the address columns are
   *  shown. `@+` in front of the address means it counts from the start of an
   *  unpacked stream rather than of the file; see `DECODED_PLUS_TITLE`. */
  cellAt: (address: string, size: string): string => `${address} · ${size}`,
  /** The hover of a cell a masked array hides, above whatever else the cell
   *  says. The array's own word for it, and the address line under it, when
   *  the addresses are on, is where the number it hides is. */
  maskedCell: "Masked",
  /** The tab is open on a field the file no longer has: the template changed
   *  under it, or the bytes it read did. Said rather than left blank, since an
   *  empty tab reads as something broken. */
  gone: "These rows are no longer in the file",
  /**
   * The choice that draws the table one way round or the other, as a label
   * and its two answers: `Samples in: (o) rows ( ) columns`. It names the rows
   * by the format's word, as the button that opened the table did, so the
   * reader knows which of the two things on screen the choice is about.
   *
   * Two answers side by side and not a checkbox or a button, because which way
   * round the table is drawn is a state the reader needs to see, and some
   * tables arrive turned. `Show samples as columns`, ticked or not, left the
   * other state to be worked out; a button reading `Swap rows and columns`
   * looks the same either way. Here the state is the answer that is filled in,
   * and the other answer is what a click gets.
   */
  arrange: (rowWord: string): string => `${heading(plural(rowWord))} in:`,
  arrangeRows: "rows",
  arrangeColumns: "columns",
  arrangeTitle: (rowWord: string): string => `One ${rowWord} per row, or one ${rowWord} per column. Changes the display only.`,
  /** Why `columns` cannot be chosen, on a table too long to turn. */
  turnTooMany: (rowWord: string, limit: number): string =>
    `Too many ${plural(rowWord)} to show as columns. The limit is ${limit.toLocaleString()}.`,
  /** Why `rows` cannot be chosen, on a table too wide to draw across. */
  acrossTooMany: (rowWord: string, columnWord: string | null, limit: number): string =>
    `Too many ${plural(columnWord ?? "column")} to show ${plural(rowWord)} as rows. The limit is ${limit.toLocaleString()} ${plural(columnWord ?? "column")}.`,
  /** The sentence saying what a row is, for a table drawn turned, where it is
   *  a column that is one. */
  columnMeaning: (rowWord: string, columnWord: string, spacing: string): string =>
    `Each column is one ${rowWord} of each ${columnWord}, ${spacing} apart.`,
  columnMeaningPlain: (rowWord: string, spacing: string): string => `Each column is one ${rowWord}, ${spacing} apart.`,
  /** The checkbox that adds them. "byte" rather than "file": inside an
   *  unpacked stream the addresses are of the stream, and what is true of both
   *  is that they are addresses of bytes. */
  addresses: "Show byte addresses",
  /**
   * The copy button. It copies the rows that are selected, so that is what it
   * says, with how many: `Copy 3 selected rows`. It said `Copy 1 item`, in
   * the format's word for a row, which read as one item of something going to
   * the clipboard and left out that the selection decides which. `rows` is
   * what is highlighted on screen, whichever way round the table is drawn.
   * With nothing selected it is disabled and still says what it would copy.
   */
  copy: "Copy selected rows",
  copyRows: (n: number): string => (n === 1 ? "Copy selected row" : `Copy ${n.toLocaleString()} selected rows`),
  copyTitle: "Copy the selected rows to the clipboard as tab-separated text, with their headings (Ctrl+C)",
  copyTitleNone: "Select rows to copy them as tab-separated text",
  copied: (n: number): string => `Copied ${countText(n, "row")} as tab-separated text.`,
  copyTooBig: (n: number, limit: number): string =>
    `Selection too large to copy: ${n.toLocaleString()} rows, limit ${limit.toLocaleString()}.`,
  copyPending: "Rows are still loading. Try again in a moment.",
  copyFailed: "Couldn't copy to the clipboard.",
  /**
   * Saving the table as a file. The button opens a short form rather than
   * saving at once, because there are three things to say first and none of
   * them has an answer that suits everybody: how much of the table, which
   * format, and, for a table drawn turned, which way round.
   */
  exportOpen: "Export...",
  exportOpenTitle: "Save the table, or the selected rows, as a CSV, TSV or JSON file",
  exportStop: "Stop export",
  exportWhat: "Export",
  exportAll: "Whole table",
  exportSelected: (n: number): string => `Selected ${n === 1 ? "row" : "rows"} only (${n.toLocaleString()})`,
  exportSelectedNone: "Selected rows only (none selected)",
  exportFormat: "Format",
  /**
   * Which way round the file is written, asked only of a table drawn turned:
   * the right way up there is nothing to ask. The file is one record to a row
   * unless the reader says otherwise, since that is the way a script or a
   * spreadsheet import expects a table, and the way it stays however the
   * table happens to be drawn.
   */
  /** Asked in the words the bar asks it in, `Samples in: rows / columns`, so
   *  the two are seen to be the same question with separate answers. The
   *  answer that matches the table on screen says so: the file does not
   *  follow the screen unless the reader picks that one. */
  exportLayout: (rowWord: string): string => `${heading(plural(rowWord))} in`,
  exportByRow: "rows",
  exportAsShown: "columns, as on screen",
  exportJsonLayout: (rowWord: string): string => `JSON is always written as one object per ${rowWord}`,
  /** How big the file will be, said before the reader commits to it. */
  exportSize: (rows: number, columns: number): string =>
    `Writes ${countText(rows, "row")} of ${countText(columns, "column")}, under one heading row.`,
  exportSizeShown: (rows: number, columns: number): string => `Writes ${countText(rows, "row")} of ${countText(columns, "column")}, as on screen.`,
  exportSizeJson: (rows: number, rowWord: string): string => `Writes ${countText(rows, "object")}, one per ${rowWord}.`,
  exportSave: "Save file",
  exportProgress: (done: number, total: number): string => `Exporting row ${done.toLocaleString()} of ${total.toLocaleString()}...`,
  exported: (rows: number, format: string): string => `Exported ${countText(rows, "row")} as ${format}.`,
  exportStopped: "Export stopped.",
  exportFailed: (message: string): string => `Couldn't export: ${message}`,
} as const;

/**
 * One line saying where a byte of an unpacked stream came from, as the status
 * bar and the inspector both say it:
 * `from bits 0x1a3.5 to 0x1a4.2 of hello.txt.zst: match, 5 bytes back 12`,
 * or, for a step that read nothing, `from no bits at 0x6.0 of hello.txt.lz:
 * literal`.
 *
 * Takes the step's parts rather than the step, so that the wording lives here
 * and nothing here has to know the shape the core sends it in.
 */
export function unpackedOrigin(
  file: string,
  inStart: number,
  inEnd: number,
  kind: string,
  len?: number,
  dist?: number,
  field?: string,
): string {
  return UNPACKED.origin(UNPACKED.bits(inStart, inEnd), file, UNPACKED.step(kind, len, dist, field));
}

/** The same for the panel, where the heading over the row says `from`. */
export function unpackedOriginRow(
  file: string,
  inStart: number,
  inEnd: number,
  kind: string,
  len?: number,
  dist?: number,
  field?: string,
): string {
  return UNPACKED.originRow(UNPACKED.bits(inStart, inEnd), file, UNPACKED.step(kind, len, dist, field));
}

/**
 * The Steps section: how the field's value comes out of its bytes, a label and
 * what that step comes to on each row (`stepsview.ts`). Rows that take a code of
 * a compressed block apart are labelled in `DECODED`, and a checksum's in
 * `CHECKED`.
 */
export const STEPS = {
  title: "Steps",
  /** The field's bytes in file order. A field of a stream has none of its own
   *  in the file, so its bytes are named after the stream. */
  bytes: (from: "file" | "unpacked" | "joined", count: number): string =>
    `${from === "file" ? "Stored" : from === "joined" ? "Stream" : "Unpacked"} ${count === 1 ? "byte" : "bytes"}`,
  /** Not `Bits used`, which can be read as a count of bits. */
  bits: "Field bits",
  /** The varint figure's own word for the bits that are not continuation bits. */
  valueBits: "Value bits",
  number: "Number",
  signed: "Signed number",
  zigzag: "Zigzag decoded",
  /** Where the core does not say how the bits come to the value. The word over
   *  the box at the top, which holds the same thing. */
  value: "Value",
  /** What the format calls the number: `deflate` for 8. Not `Name`, which is
   *  the field's name in the Properties list. */
  meaning: "Meaning",
  reads: "Fields used",
  /** Directly under the row for the formula. */
  substituted: "With values",
  result: "Result",
} as const;

/**
 * What one code of a compressed block stands for, as rows of the Steps section.
 *
 * A code and the thing it encodes are two levels, and the panel used to show
 * them as one. The bits at the cursor are a Huffman prefix code, nine of them;
 * `literal 'M'` is what this block's table says those nine bits mean. Showing
 * the second as fields of the first put two inferences in the column a reader
 * checks the file against, with `0 bytes` beside each, and neither is written
 * in the file at all.
 *
 * So the box above holds the bits and the steps hold the reading. Nothing here is stored anywhere: it is worked
 * out again from the block's tables on the click that lands the cursor on the
 * code, which is why the rows say what they say rather than being one number
 * apiece. The widths are the point of the section. A reader told `8 + 0 + 5 +
 * 0` who can see the Length row say 13 bits has checked the arithmetic; one
 * told `match 3 back 4` has taken it on trust.
 */
export const DECODED = {
  /**
   * The rows' labels.
   *
   * One rule holds the whole section together: the value beside a label is
   * exactly the thing the label names and nothing else. `Symbol` gets `77`.
   * `Length code` gets `symbol 259`. Every further fact is its own row or its
   * own muted line underneath. What this replaced glued four of them together
   * with an equals sign, so a row labelled `Symbol` read `77 = literal 'M'
   * (0x4d)`, three of whose four parts are not a symbol.
   *
   * All three kinds read down in the order the decoder works: the symbol or
   * symbols the bits stand for, then what the code did, under a label naming its
   * kind, then where the bytes went.
   *
   * `Length code` and `Distance code` are RFC 1951's own words. `Literal
   * byte` and `End of block` carry the kind that used to sit inside the
   * value, which is label work.
   */
  literalLabel: "Literal byte",
  endLabel: "End of block",
  symbolLabel: "Symbol",
  lengthLabel: "Length code",
  distanceLabel: "Distance code",
  copiesLabel: "Copies",
  /**
   * Where the step's output went, in the unpacked stream's own addresses.
   *
   * `Written at`, not `Unpacks to`, which this replaces. The section's rule is
   * that the value is exactly the thing the label names, and `Unpacks to`
   * names a value: read cold, `Unpacks to @+0x0` says either "this code unpacks
   * to what is at @+0x0", which is wrong and which the `Literal byte` row two
   * up has already answered, or "its output was written at +0x0", which is
   * right. `Written at` can only be read the second way.
   *
   * It also pairs with `endWrites` on the end-of-block row: one says a step
   * wrote nothing, the other says where a step's bytes went, on the same verb.
   * The end mark has no row here at all, since `@+0x1c` and a count of no bytes
   * would put it somewhere it never was.
   */
  writtenLabel: "Written at",
  /**
   * The byte a literal code stood for, hex first and the character after it.
   *
   * Hex first so the number sits in the same place whether or not there is a
   * glyph to follow it: `0x0a` alone, `0x4d 'M'`. A reader checking these bits
   * against the hex view wants the number and a reader reading the stream
   * wants the character, and neither should have to hunt for their half in a
   * column two hundred pixels wide.
   *
   * For a literal the symbol number and the byte are the same number in two
   * bases, since symbols 0 to 255 of the literal/length alphabet are the bytes
   * themselves. That is why they are two rows and not one phrase: `77 =
   * literal 'M' (0x4d)` stated one fact twice and dressed it as an equation.
   */
  literalByte: (byte: number): string => {
    const hex = `0x${byte.toString(16).padStart(2, "0")}`;
    return byte >= 0x20 && byte <= 0x7e ? `${hex} '${String.fromCharCode(byte)}'` : hex;
  },
  /** What the end mark produced, said outright so the missing `Unpacks to`
   *  row reads as an answer rather than as a gap. The house says `no bits`
   *  where a step read none; this is the other side of it. */
  endWrites: "writes no bytes",
  /** Which symbol of the alphabet a code stood for: the bare number, under a
   *  label that already says Symbol. */
  symbolNumber: (symbol: number): string => symbol.toLocaleString(),
  /** The same, on a match's two rows, where the label names the code rather
   *  than the symbol and so the word has to be carried. What the symbol came
   *  to is not repeated here: the Copies row above already says `5 bytes back
   *  1`, and saying each half again under its own code is what made these rows
   *  read as `X = Y`. */
  codeSymbol: (symbol: number): string => `symbol ${symbol.toLocaleString()}`,
  /** What the match copies, in the words the status bar already uses for the
   *  same step: `match, 5 bytes back 12` there, and here the same phrase under
   *  a label that supplies the verb. */
  copies: (len: number, dist: number): string =>
    `${len === 1 ? "1 byte" : `${len.toLocaleString()} bytes`} back ${dist.toLocaleString()}`,
  /**
   * A distance of one, which is not really a copy: it is deflate's way of
   * writing a run of one byte, the byte before repeated. Said outright under
   * the Copies row, because `34 bytes back 1` reads as a mistake to anybody
   * who has not met the idiom, and it is the format working exactly as
   * intended.
   */
  repeated: (len: number): string => `one byte, repeated ${len.toLocaleString()} times`,
  /**
   * The same for a copy that reads bytes it is in the middle of writing: the
   * distance is shorter than the length, so the last part of the copy is bytes
   * this step itself produced. Legal, common, and the other thing that reads
   * as a bug when a reader checks the arithmetic and finds the source run
   * shorter than the length.
   */
  overlap: (dist: number): string => `overlapping copy: the last ${dist.toLocaleString()} bytes, repeated`,
  /**
   * How wide one code was, under the row it belongs to, and what followed it.
   *
   * The four widths across a match have to add up to the Length row two
   * sections down, so each says its own two and the reader can add them. `no
   * extra bits` is written out rather than left off: an absent clause would
   * read as a row that had nothing more to say, and what a reader is checking
   * is that nothing else was read there.
   */
  codeBits: (codeBits: number, extraBits: number): string => {
    const code = `${codeBits}-bit code`;
    return extraBits === 0 ? `${code}, no extra bits` : `${code}, then ${countText(extraBits, "extra bit")}`;
  },
  /**
   * Where a fixed block's code width came from, under the width line that
   * states it.
   *
   * In a dynamic block that width line is a button to the row of the block's
   * own code-length table that set it, so a reader who doubts the number can
   * go and look at the bits that chose it. A fixed block has no such row: RFC
   * 1951 chose the widths and nothing in the file could have chosen otherwise,
   * so the same words are a dead end with nowhere to click. This is what the
   * reader would have found there, said outright instead. It is drawn in
   * italic and takes no hover, so that it reads as a fact rather than as a
   * link that has stopped working.
   *
   * The range and not the section alone, because the range is the half a
   * reader can check: told `symbols 256 to 279`, they can see their symbol 256
   * inside it and that seven bits follows. `fixed by RFC 1951` on its own
   * would be one more number to take on trust, which is the thing this whole
   * section exists not to ask for.
   */
  rfcFixed: (range: string): string => `fixed by RFC 1951 for ${range}`,
  /**
   * Which run of the fixed code a symbol falls in. Straight out of RFC 1951
   * section 3.2.6: literal/length symbols 0 to 143 are eight bits, 144 to 255
   * are nine, 256 to 279 are seven and 280 to 287 are eight, and every
   * distance symbol is five.
   *
   * The distance alphabet is named in the phrase rather than left to the row
   * it sits under. Its symbols run 0 to 31 and the literal/length alphabet's
   * first run is 0 to 143, so a bare `symbols 0 to 31` under a Distance code
   * row could be read as a range of the alphabet the row above it is about.
   * `distance symbol` is the panel's existing phrase for the same thing, as in
   * `code length for distance symbol 3`.
   */
  fixedRange: (symbol: number, distance: boolean): string => {
    if (distance) return "distance symbols 0 to 31";
    if (symbol <= 143) return "symbols 0 to 143";
    if (symbol <= 255) return "symbols 144 to 255";
    if (symbol <= 279) return "symbols 256 to 279";
    return "symbols 280 to 287";
  },
  /**
   * What the symbol and its extra bits came to, on its own line under the
   * width, and only where there were extra bits to add.
   *
   * Two sums meet on these rows and used to share a line: `7-bit code, then 1
   * extra bit: 11 + 1` put bit widths and a decoded length either side of one
   * colon, and read cold the `11 + 1` looks like more bit counts. Split, each
   * line is checkable against exactly one row: the width against Length two
   * sections down, this against Copies at the top. The leading word says
   * which sum it is, and the `=` stays, because unlike the row it came from
   * this really is an equation.
   */
  lengthSum: (base: number, extra: number, total: number): string =>
    `length ${base.toLocaleString()} + ${extra.toLocaleString()} = ${total.toLocaleString()}`,
  distanceSum: (base: number, extra: number, total: number): string =>
    `distance ${base.toLocaleString()} + ${extra.toLocaleString()} = ${total.toLocaleString()}`,
  /**
   * Where the step's output landed, in the unpacked stream: one address for a
   * single byte, and the first and last for a run. The leading `+` on both
   * says they count from the front of the stream rather than of the file, and
   * carries what it counts from on the mark itself, which `dom.ts`'s `address`
   * puts there.
   *
   * No size on the end, which is where this parts company with the Integrity
   * section's `Covers` row. A size there is worth comparing, since the rows it
   * sits among can disagree with it. Here it cannot: the count is the range by
   * construction, the `Copies` row above has already said it outright, and the
   * width lines have already added up to it. On a literal it is worse than
   * redundant, since it is `1 byte` on every literal there has ever been.
   */
  wrote: (from: string, to: string | null): string => (to === null ? from : `${from} to ${to}`),
  /**
   * The line under the box of noughts and ones, naming the bytes those bits
   * were packed into, in the order the decoder read them.
   *
   * What this replaced was an assertion and nothing else: `Bits in reading
   * order, low bit of each byte first` told the reader there were byte
   * boundaries in the box and drew none of them, so checking it meant working
   * the boundaries out by hand from an offset three lines up. The fill in the
   * box now draws them and this line names them. That is the same fact twice
   * on purpose. The fill is a colour, and a colour cannot be read out, cannot
   * be searched for, and is the half of the pair a reader who cannot tell the
   * two tints apart does not get; the addresses are the half they can take to
   * the hex view.
   *
   * `then` between the clauses rather than a comma or an `and`, because the
   * order is the whole of what the line is for: it is the order the binary
   * column disagrees with. A code that fits inside one byte has one clause and
   * no `then`, and reads `9 bits from 0x69`.
   */
  bitsFrom: (parts: readonly { readonly bits: number; readonly at: string }[]): string =>
    parts.map((p) => `${countText(p.bits, "bit")} from ${p.at}`).join(", then "),
  /**
   * The convention itself, on the caption's own line, for the reader who wants
   * to know why these bits are the other way round from the Binary view.
   *
   * Two sentences where there were three. The one dropped said that the bits
   * could be compared against the tables in RFC 1951, which the Decoded
   * section's own sublines now say for each width and say more usefully, by
   * naming the table row or the RFC range the width came from.
   */
  bitsFromTitle:
    "DEFLATE reads each byte low bit first, so this shows the code exactly as RFC 1951 writes it. The Binary view reads every byte high bit first, which is why the same bits look reversed there.",
} as const;

/** Shown where fields would be when nothing has said what the file's are. */
export const NO_TEMPLATE = "No template selected";

/** The same, with the way out, where there is room for a second sentence. */
export const NO_TEMPLATE_HINT = `${NO_TEMPLATE}. Pick one from the Template menu to see the file's fields.`;

/** For a file whose first bytes matched no built-in template. Saying "none
 *  selected" there would suggest an answer exists and the user missed it. */
export const NO_TEMPLATE_MATCH = "No template matched this file. Pick one from the Template menu if you know the format.";

/** The Template menu's half that is not built in: formats described by a
 *  `.ksy` from the Kaitai Struct format library. The converter panel's own
 *  strings are `KSY` further down; these are the chooser's.
 *
 *  Named after where the description came from, because that is the one thing
 *  a reader needs to know about them: they were not written for Qubero, and a
 *  few of them say more than the template can carry. Once a format is picked
 *  the menu shows only its own name, so `note` is the only place that says
 *  where it came from, and it is also where a shortfall is said out loud
 *  rather than left for the reader to notice in a wrong-looking field. */
export const KAITAI_TEMPLATE = {
  group: "From Kaitai Struct",
  note: (gaps: number): string =>
    gaps === 0
      ? "Format description from Kaitai Struct, converted in full."
      : `Format description from Kaitai Struct. ${gaps === 1 ? "1 part" : `${gaps} parts`} of it could not be converted and read as plain bytes.`,
  /** On the note, after it. It opens the converter with the shipped
   *  description in it, which is where the parts left out are listed. */
  source: "Show the .ksy",
  sourceTitle: "Open the format description this template was converted from",
};

/** The Logical tab for an ELF or a SQLite database, when the parsed header
 *  has no field of a name the tab reads it by. Shown after `LOGICAL_FAILED`'s "Couldn't read the
 *  objects:", so it is the clause after that colon and starts with a capital
 *  as the core's messages do.
 *
 *  It fires on one cause only. The tab once reached into the header by child
 *  index, the template grew a field in the middle, and a file with four
 *  program headers listed "0 mapped regions"; the fields are read by name now,
 *  and this is what is said when a name is not there. A truncated or malformed
 *  file cannot get here: a structure lists every field it has, and one that
 *  cannot be read fails the whole listing with the core's own message. So a
 *  name is missing only when the template names it differently from the code
 *  that asks, which is Qubero's fault, and the line says so before anything
 *  else. An earlier draft said "The file may be truncated", which sent a
 *  reader to check a file that was never at fault, and "no program or section
 *  header table", which reads both as no program-header table or
 *  section-header table and as no program, or no table.
 *
 *  The field is named with the template's own underscored name, because that
 *  is what the Listing prints under the ELF header and a reader who wants to
 *  see for themselves can. "The Logical tab" is the tab's label; "outline" is
 *  what the code calls it and no screen does. "Qubero's ELF template" is true
 *  of an eBPF file as well: `bpf` routes here and its header is `elf.rs`'s
 *  `body()`. */
export const TEMPLATE_FIELD_MISSING = (format: string, name: string): string =>
  `This is a bug in Qubero, not a problem with the file. Qubero's ${format} template has no field called ${name}, which the Logical tab needs.`;

/**
 * The treemap: what a box stands for, and what the five ways of dividing the
 * file are called.
 *
 * The dropdown reads as one question with five answers, which is why the
 * options are singular keys rather than plurals: "group by structure", "group
 * by byte value". The label is the question and the option finishes it.
 */
export const TREEMAP = {
  /** The rail's heading over the treemap. The word anybody who has used
   *  WizTree or SpaceSniffer already has, and the partner of "Minimap" over
   *  the byte-class map above it: two words a reader can look up, whose known
   *  meanings are the two questions the rail's two pictures answer, where a
   *  thing is and how much of the file it is. Neither heading has room for a
   *  subtitle saying so; this one shares its row with the picker and the
   *  corner button. */
  title: "Treemap",
  /** The heading's tooltip, mirroring the minimap's. A picture whose partner
   *  says what it is for and which says nothing itself leaves the reader to
   *  work out the difference. */
  what: "How much of the file each part is. Every box's area is its share, and boxes inside a box are the parts of it. Click a box to go to its bytes. Double-click to open it.",
  /** The picker's label, on its tooltip and for a screen reader; what shows
   *  in the picker is the mode itself. The spreadsheet and file-manager phrase
   *  for choosing what one thing is divided by. */
  groupBy: "Group by",
  /** The five ways of dividing the file. "Byte class" is the five classes the
   *  minimap's legend names, at the minimap's own cell size; "Byte value" is
   *  the 256 values. A category and a number, and the value map's four groups
   *  (00, 01-1F, 20-7F, 80-FF) are not called classes anywhere, so the two
   *  words do not collide. */
  modes: { structure: "Structure", order: "In order", classes: "Byte class", kinds: "Field type", bytes: "Byte value", bits: "Bit value" },
  /** Rectangles too small to point at, drawn as one. The leading ellipsis is
   *  the mark this app uses for content cut short rather than absent. */
  pooled: (n: number): string => `… ${n.toLocaleString()} more`,
  /** The second line of the pooled box's tooltip. The first line already
   *  carries its size and share like any other box's, so those are written
   *  here only when a caller has something to put in them; both callers pass
   *  nothing, and a bare " · ()" is what they used to get. */
  pooledTitle: (n: number, noun: string, size: string, share: string): string =>
    `${countText(n, noun)}, too small to draw${size === "" ? "" : ` · ${size} (${share})`}`,
  /** Bytes that are not claimed by anything *yet*. Drawn as an empty box, so
   *  the map's total area stays the whole file: leave them out and every
   *  share on a half-walked map is quietly inflated. "Read" is the word of
   *  the progress line over this map ("Reading the fields…"); the byte-class
   *  map's own pending box says "not scanned yet" to match its line, and
   *  "unmapped" beside either is the final answer, not a pending one. */
  unwalked: "not read yet",
  /** The walk behind the field-type map, in the same shape as the byte scan's
   *  line, which is the line directly above it. */
  reading: (percent: number): string => `Reading the fields… ${percent}%`,
  failed: (message: string): string => `Couldn't read the fields: ${message}`,
  /** The root of the trail, where the root is not a template node with a name
   *  of its own. */
  root: "File",
  /** Both mouse verbs and the way back, in the order a reader meets them. The
   *  same two verbs as the minimap above, and "box" because that is what a
   *  reader calls the shape. The way back is held until there is somewhere to
   *  go back to: in a 256px rail a third sentence costs a third of the map,
   *  and Backspace means nothing before a reader has opened anything. "One
   *  level" is what it does: one crumb off the trail, not the whole trail. */
  hint: "Click a box to go to its bytes. Double-click to open it.",
  hintBack: "Backspace goes back one level.",
  /** On the tooltip of a box with more inside it than the picture is showing,
   *  since nothing about a drawn box says whether opening it would add
   *  anything. */
  openHint: "Double-click to open",
  /** Out of the box the reader opened, one level. A button of its own before
   *  the trail: the trail says where they are, and a row of names does not
   *  look like a way out until someone has worked out that it is one. */
  back: "Back to the box outside this one",
  backIcon: "\u2191",
  /** The map over the whole window and back in the rail. A glance and a read
   *  are different jobs and the same map does both, so the control that
   *  switches between them is a corner button rather than a mode. Escape
   *  also puts it back, and this tooltip is the one place that says so. */
  grow: "Fill the window",
  shrink: "Back to the sidebar (Esc)",
  growIcon: "\u2922",
  shrinkIcon: "\u2921",
  /** What a zoomed map is a picture of. A treemap fills its box whatever it
   *  is a picture of, so without this line nothing says whether the boxes on
   *  screen are the file or half a per cent of it. */
  zoomedTo: (name: string, size: string, share: string | null, at: string | null, unpacks: string | null = null): string => {
    const parts = [size];
    if (share !== null) parts.push(`${share} of file`);
    if (at !== null) parts.push(at);
    if (unpacks !== null) parts.push(unpacks.charAt(0).toLowerCase() + unpacks.slice(1));
    // Wraps after a dot, and never between a number and its unit.
    return [name, ...parts.map((p) => p.replaceAll(" ", "\u00a0"))].join("\u00a0\u00b7 ");
  },
  /** Byte values, in four contiguous groups. Zero is on its own because it is
   *  the one value every reader wants isolated, which the plain 00-7F split
   *  would have buried in among the text. */
  byteGroups: [
    { from: 0x00, to: 0x00, label: "00", title: "0x00 · zeros" },
    { from: 0x01, to: 0x1f, label: "01-1F", title: "0x01 to 0x1F · control characters" },
    { from: 0x20, to: 0x7f, label: "20-7F", title: "0x20 to 0x7F · printable ASCII" },
    { from: 0x80, to: 0xff, label: "80-FF", title: "0x80 to 0xFF · high bit set" },
  ],
  /** A run of an array too long to draw one box per element. Indexes rather
   *  than offsets: the box beside it is the next run of the same array, and
   *  what tells them apart is which elements they hold. The detail is the
   *  count alone: a run is openable, so the tooltip's last line already says
   *  "Double-click to open", and this line was saying it a second time. */
  runName: (from: number, to: number): string => `[${from.toLocaleString()}\u2013${to.toLocaleString()}]`,
  runDetail: (n: number, noun: string): string => countText(n, noun),
  /** The five things a stretch of bytes can be when nothing describes it. The
   *  same words the minimap's legend uses, because they are the same five
   *  colours and the same scan. */
  classLabel: ["Zeros", "One repeated byte", "Text", "Data", "High entropy"] as readonly string[],
  /** Under a class box: how many separate places in the file the class sits
   *  in. "Runs" because the pooled box beside it counts runs too, and
   *  "separate" so that "12 runs" is not read as twelve passes of the scan. */
  classDetail: (runs: number): string => (runs === 1 ? "in one run" : `in ${runs.toLocaleString()} separate runs`),
  /** The tail of a file the scan has not reached. Drawn empty, so the map's
   *  area stays the whole file while it fills in. "Scanned" to match the
   *  "Scanning the file…" line it sits under, and to be a different word
   *  from the field walk's "not read yet". */
  unscanned: "not scanned yet",
  byteNoun: "byte value",
  /** One byte value's tooltip: which of the four groups it is in, since a
   *  zoomed map may not be showing the group. The count is not repeated here
   *  because the tooltip's first line already says "1,234 bytes". */
  byteDetail: (_count: number, group: string): string => group,
  /** Two rectangles are one number, so the number is written out under them.
   *  What it means is in the title, since a bare 41% says nothing on its own. */
  bits: { set: "1", clear: "0" },
  bitsLine: (setShare: string, clearShare: string): string => `1 bits ${setShare} · 0 bits ${clearShare}`,
  bitsTitle: (which: "1" | "0", count: string, share: string): string =>
    `${which} bits · ${count} · ${share} (random or compressed data is near 50%; zeros pull it down)`,
  /** How much of the picture a box is, and what the picture is of. Every mode
   *  draws the whole file, with what it has not read yet as a box of its own,
   *  so an unopened share is a share of the file however far the reading has
   *  got. Once a reader opens a box, that box is the picture, and the share
   *  has to say so: "12% of file" from inside a part is a wrong number in
   *  confident words. */
  ofFile: (share: string): string => `${share} of file`,
  ofPart: (share: string, part: string): string => `${share} of ${part}`,
  /** Before the buttons under the map, one for each stream the map has no box
   *  for, since its bytes are not bytes of the file. */
  streamsLeftOut: "Streams not in the map:",
  showStream: (name: string): string => `Show the ${name} stream in the map`,
  /** In the tooltip of a compressed field's box, and after the field's own
   *  size and address when it is opened: how large the stream in it is. `out`
   *  is the codec's own word: `Unpacked size: 128 KiB`, `Unscrambled size`. */
  streamSize: (out: string, size: string): string => `${out.charAt(0).toUpperCase()}${out.slice(1)} size: ${size}`,
  /** Bytes the picture does not show field by field, where the program has
   *  not found out whether fields cover them. */
  restOfFile: "rest of file",
  restOfField: "rest of field",
  restDetail: "these bytes may have fields that the map does not show",
  /** The characters of a JSON object that are around its fields. */
  syntax: "syntax",
  syntaxDetail: "the name, brackets, commas and spaces around the fields",
  /** In place of `hint` when some of the boxes are in a stream, where a click
   *  has no bytes of the file to go to. "At cursor" is the panel's title. */
  hintStream: "Click a box to show its field in At cursor. Double-click to open it.",
} as const;

/**
 * The B-trees tab: one HDF5 version 1 B-tree drawn as bands, and the same
 * nodes again by file address.
 *
 * Two traps run through every string here. A number with no stated origin:
 * every count is either a field the Listing shows by that name (`node_level`,
 * `entries_used`, `symbol_count`) or a sum the row names, and there is
 * deliberately no "% full", because HDF5's capacity per node has not been
 * checked against the specification and a guessed denominator would be a
 * number from nowhere. And a label whose value is not the thing it names: an
 * index node's width is not its entry count, `0, 0, 0` is not a chunk index,
 * and "level 2" is not two below the root. Each of those has a string below
 * that says the other reading out loud.
 *
 * Two of these were paragraphs of caption until the picture was changed to
 * carry them. The number on a box is explained by the band the picture now
 * draws below the last row of boxes, because every box's number counts what is
 * in the band directly beneath it; and the band is also what says where a
 * chunk tree stops, which used to be the sentence "The chunks themselves are
 * not drawn". A caption that a reader has to hold in mind while looking at a
 * picture is a fault in the picture.
 *
 * HDF5's own names for the two node kinds are `TREE` and `SNOD` ("symbol
 * table node"). They are called index node and link table here: what a TREE
 * holds is pointers into the index, and what an SNOD holds is the group's
 * links, so the names say what is inside. The signature is carried along in
 * brackets on the readout, because it is the first four bytes a reader sees
 * after pressing the box and it is the term the specification is written in.
 */
export const BTREES = {
  /** The rail tab beside Contents and Logical. Standard, searchable
   *  vocabulary, and the tab is shown only for HDF5, so it cannot be taken
   *  for any other tree in the file. */
  tab: "B-trees",
  /** The tab's tooltip, in the minimap's order: the question the picture
   *  answers, then what one mark is, then the verbs. Two pictures share the
   *  panel and nothing about a band of boxes says which question it answers,
   *  so both are named. "The number of ... below it" is the phrase the two
   *  version 1 width captions use too, so the words here are the words there.
   *
   *  It is not quite the version 2 caption's phrase. A version 2 box's own
   *  records count towards its width as well as the records below it
   *  (`widthRecords` says why), so "below it" is short by the box's own
   *  records: one at the root of the measured file. "In or below it" would
   *  mend that and break chunks, which are never in a node, and a clause per
   *  version would double the length of a sentence that has to cover both.
   *  The tooltip orients; the caption under the picture is per version and
   *  carries the exact rule, so this stays.
   *
   *  A comma and not "and" between the two things said about a box: "each box
   *  under its parent and its width" reads for one beat as a box under its
   *  width, because "and" offers "its width" to the preposition before "in
   *  proportion to" takes it back. The comma makes them two parallel
   *  fragments, which is what they are. The width rule also has to stay inside
   *  the "Top:" part, because every mark on the bottom picture is one pixel
   *  wide and a loose sentence about box width would be false of it. */
  what: "The shape of one B-tree in this HDF5 file: how far it branches, how deep it goes, and where its nodes sit in the file. Top: the tree, root at the top, each box under its parent, its width proportional to the number of links, chunks or records below it. Bottom: the same nodes placed by file address. Click a node or an entry to go to its bytes. Double-click a node to open it in the Listing.",
  /** Under the heading, which is the owning object's path. The two jobs a
   *  version 1 tree does are two different pictures (a group tree has a row a
   *  chunk tree does not), so the job is stated rather than left to be read
   *  off the shape. "B-tree" is repeated because the heading is a path and
   *  the tab is a plural. */
  jobLinksByName: "Links by name",
  jobLinksByOrder: "Links by creation order",
  jobChunks: "Chunks by offset",
  jobChunksV2: (filtered: boolean): string => `Chunks by offset, ${filtered ? "filtered" : "unfiltered"}`,
  /** The same line for a version 2 tree doing neither job. A version 2 tree is
   *  typed, and four of the twelve types index something that is not a group's
   *  links or a dataset's chunks. `typeName` is the specification's own phrase
   *  for the type, so the line says what the file says.
   *
   *  No possessive: shared object header messages belong to the file rather
   *  than to the object in the heading, and type 0 is named "testing", which
   *  "this object's testing" would make nonsense of. */
  jobOther: (typeName: string): string => typeName.charAt(0).toUpperCase() + typeName.slice(1),
  /** The same line for a version 2 tree whose type byte no version of the
   *  specification names. `jobOther` cannot serve: the walk sends an empty
   *  name for one of those, and the line would read "B-tree indexing  ·
   *  version 2 B-tree".
   *
   *  The byte is the only fact there is, so the line is the byte and, in
   *  `leafRecordsTitle`'s and `recordsUnknown`'s own words, that nothing names
   *  it. Without that clause a bare "type 200" reads as a code this knew and
   *  chose not to spell out. Decimal, because the Listing prints the `type`
   *  field in decimal. */
  jobUnknown: (type: number): string =>
    `Record type ${type.toLocaleString()}, not named by any version of the HDF5 specification`,
  /** Appended to whichever of the three job lines is shown. The two versions
   *  are different structures with different silhouettes, and a reader who has
   *  seen one and is now looking at the other needs to be told which.
   *
   *  "version 2 B-tree" rather than a bare "version 2", because an HDF5 object
   *  header has versions 1 and 2 of its own and the heading above this line is
   *  an object's path. One word buys the one reading. */
  versionTag: (v: number): string => ` · version ${v} B-tree`,
  /** Line 1 of the heading when the owning object is past the Contents list's
   *  cap. Not "unnamed object": an HDF5 object can genuinely have no name, and
   *  this one has one that was not fetched. The rail already says "{n} more not
   *  listed" for the cap, so this says the same thing in the same words, and
   *  keeps the tree's address so the heading still says which tree is up. */
  headGroup: (path: string): string => `${BTREES.headGroupWord} ${path}`,
  headDataset: (path: string): string => `${BTREES.headDatasetWord} ${path}`,
  /** The kind words on their own, for the heading of a tree whose owner the
   *  contents list could not name. Capitalised because the heading starts with
   *  one. */
  headGroupWord: "Group",
  headDatasetWord: "Dataset",
  headObjectWord: "Object",
  unnamed: (kind: string, treeAt: string): string => `${kind} not listed under Logical · tree at ${treeAt}`,
  /** What a box's width is, under the picture. A box shows two marks, its
   *  width and the number printed on it, and they are two different facts: the
   *  number is the node's own entry count and the width is the total at the
   *  bottom of its subtree (in a version 1 tree; `widthRecords` says how a
   *  version 2 tree differs). Left unsaid, a reader takes the wide box with
   *  "3" on it for a mistake.
   *
   *  A sentence, not "Width: ...". A width is not a count, and a colon puts a
   *  count where the reader was promised a width. And "below it" rather than
   *  the old "reached through it", which was a riddle: what made the spatial
   *  word wrong was that nothing used to be drawn below a link table, whose
   *  links are inside it. The picture now draws that band (`leafLinks`), so
   *  every box in the picture, bottom row included, has the things its width
   *  counts drawn directly below it. */
  widthGroup: "Box width is proportional to the number of links below it.",
  widthChunk: "Box width is proportional to the number of chunks below it.",
  /** The same line for a version 2 tree, where the boxes are counted in
   *  records rather than in links or chunks: both kinds of node hold records,
   *  because a version 2 tree is a B-tree and not a B+ tree.
   *
   *  "In it and in the nodes below it", not the version 1 captions' "below
   *  it" and not the old "in the leaf nodes at or below it". In a version 2
   *  internal node one record sits between every two children, so records
   *  live at every level, and a width that counted only the leaves' records
   *  left the root's weight 48 short of the number printed on the band under
   *  it: 1,952 against 2,000, the 48 being the root's one record and its two
   *  children's 23 and 24. The width now counts a box's own records plus
   *  everything under it, so the root's weight is the band's number, and this
   *  sentence says so. A version 1 tree has no such clause because a version
   *  1 index node's entries are pointers at child nodes, which are drawn as
   *  boxes of their own and so add nothing.
   *
   *  "In it" names the same count the key line prints on the box, but as one
   *  part of what the width is made of, not as a second key to the number;
   *  the caption still never says what the printed number is.
   *
   *  "In the nodes below it" and not "below it" alone, because on a version 2
   *  screen the band under the bottom row also prints a count of records, and
   *  "records below it" would offer the band. Records are inside nodes and
   *  the sentence keeps them there. For a leaf the second half is empty and
   *  the sentence still reads right: its width is its own records.
   *
   *  Nothing here about the number printed on a box. The key line above says
   *  that, and says it beside a drawn box, which is the one thing a sentence
   *  cannot do; saying it twice in two lines in two different words is the
   *  defect this caption would otherwise be.
   *
   *  The second sentence is for the reader who has seen a version 1 group tree
   *  and is looking for the bottom row of link tables that is not there. "Such
   *  as", not a bracketed list, because there are twelve record types and a
   *  bracket reads as all of them. */
  widthRecords: "Box width is proportional to the number of records in it and in the nodes below it.",
  /** The key to the number printed on a box, shown beside a drawn box with `N`
   *  in it. The sentence that used to say this ("Number on a box: its own
   *  entry count") was a fact the reader had to hold in mind while looking at
   *  the picture; the drawn box says where the number appears, so the words
   *  only have to say what it counts. "That node" rather than "this node": the
   *  drawn box is a key, and "this" invites reading it as a node in the tree. */
  entriesChip: "N",
  entriesKey: "entries in that node",
  /** The same key for a version 2 tree, where the number is a record count.
   *  Same shape, one noun changed, so the legend reads the same way in both
   *  and only the word differs.
   *
   *  "Records" because that is the word every other line on a version 2 screen
   *  uses: the readout says "holds 7 records", the summary row says "49 leaf
   *  nodes holding 1,952 records", the band says "2,000 records". One noun for
   *  one number. Version 1 keeps "entries", where the two rows hold different
   *  things and the generic term is the one that covers both, and where
   *  `entries_used` is what the Listing calls the field at the bytes a click
   *  lands on. */
  recordsKey: "records in that node",
  /** The band under the last row of boxes: the links or chunks the tree
   *  indexes. They are not nodes, so they are drawn as one dashed, undivided
   *  band rather than as boxes, and the label is a count with its unit.
   *
   *  Drawn at all because the picture has to say where each kind of tree ends.
   *  A group tree's bottom row of link tables and a chunk tree's bottom row of
   *  index nodes look alike, and the only thing that told a reader the chunk
   *  tree had no further row was a caption saying "the chunks themselves are
   *  not drawn". It also makes the number printed on a box readable without
   *  being told: every box's number is how many things are in the band
   *  directly below it, which at the root is two or three boxes to count.
   *
   *  "Or more" when the walk hit its node cap, because the count is then a
   *  floor. The warning line under the summary counts nodes, and nothing in it
   *  says the link or chunk total is short as well. It goes after the noun
   *  rather than in front of the number, so that the tooltip's own verb can
   *  never run into it: "point at at least 400 chunks" is a stutter, and
   *  "point at 400 chunks or more" is not. */
  leafLinks: (n: number, capped: boolean): string => `${countText(n, "link")}${capped ? " or more" : ""}`,
  leafChunks: (n: number, capped: boolean): string => `${countText(n, "chunk")}${capped ? " or more" : ""}`,
  /** The band's tooltip, and the one string that stops the band being read two
   *  ways. The band sits in the same place under both kinds of tree and means
   *  something different under each: a group's links are inside the link
   *  tables in the row above, and a dataset's chunks are somewhere else in the
   *  file. So each tooltip carries the readout's own verb, `holds` or `points
   *  at`, and then the location word in plain English, because a reader who
   *  reads those two verbs as synonyms still has to get the fact.
   *
   *  The second sentence denies both places a reader would go looking: the
   *  boxes above and the address picture below, named in `stripCaption`'s own
   *  words. "These" only while the count is a total: with `or more` on it the
   *  number no longer names a set anyone can point at. */
  leafLinksTitle: (nodes: number, links: number, capped: boolean): string =>
    `${BTREES.leafLinks(links, capped)}, one per entry of the ${perEntryOf(nodes, "link table", capped)} above. The tree ends here: links are not nodes.`,
  leafChunksTitle: (nodes: number, chunks: number, capped: boolean): string =>
    `${BTREES.leafChunks(chunks, capped)}, one per entry of the ${perEntryOf(nodes, "index node", capped)} above, each a block of data elsewhere in the file. The tree ends here: chunks are not nodes.`,
  /** The same band under a version 2 tree, for the two record types this tab
   *  decodes. The noun is still what the tree indexes and not "records": a
   *  version 2 tree is a B-tree, its records sit inside the internal nodes and
   *  the leaves, and a band of "records" under the leaves would put them where
   *  a B+ tree keeps them. One record per link and per chunk, so the header's
   *  `record_count` is the link or chunk count exactly. Never "or more": that
   *  count is the header's own field and stands when the walk was capped.
   *
   *  Word for word `leafLinks(n, false)` and `leafChunks(n, false)`; a name of
   *  their own so the call site says which tree it is drawing. Only for types
   *  5 and 10. Type 6 is a group tree whose records this does not decode, and
   *  takes `leafRecords`, which claims nothing about what a record holds. */
  leafLinksV2: (n: number): string => countText(n, "link"),
  leafChunksV2: (n: number): string => countText(n, "chunk"),
  /** The band under a version 2 tree whose record type this does not decode.
   *  "Record" is the only honest noun left, and the field name is on the label
   *  because the summary row just above prints "49 leaf nodes holding 1,952
   *  records" with a smaller number: internal nodes hold records too, so the
   *  header's total and the bottom row's sum differ, and one noun over two
   *  numbers needs its origin said where both are on screen. */
  leafRecords: (n: number): string => `${countText(n, "record")} · record_count in the tree header`,
  /** The three tooltips. Each says where the indexed things live, that the
   *  records naming them are in every row rather than in a row of their own,
   *  and that the count is the header's `record_count`; then the closing
   *  sentence of `leafLinksTitle`, verbatim but for the noun. `rowAbove` is
   *  not used and cannot be: nothing in the row above holds a version 2
   *  tree's links, which are in the fractal heap.
   *
   *  `capped` adds one clause saying the count stands anyway, because
   *  `omitted` prints "At least N more nodes not drawn" under the summary and
   *  a reader who has read that will ask whether this number is short too.
   *
   *  `typeName` is null for a type byte no version of the specification names,
   *  which the walk reports as an empty name; the byte is printed instead, so
   *  the sentence never reads `records of type ""`. */
  leafLinksV2Title: (n: number, capped: boolean): string =>
    `${countText(n, "link")}, one record each in the nodes above. The names are in the group's fractal heap, not in the tree. The count is the tree header's record_count${capped ? ", so it stands though not every node was drawn" : ""}. The tree ends here: links are not nodes.`,
  leafChunksV2Title: (n: number, capped: boolean): string =>
    `${countText(n, "chunk")}, one record each in the nodes above, each a block of data elsewhere in the file. The count is the tree header's record_count${capped ? ", so it stands though not every node was drawn" : ""}. The tree ends here: chunks are not nodes.`,
  leafRecordsTitle: (n: number, typeName: string | null, typeByte: number, capped: boolean): string =>
    `${countText(n, "record")}, the tree header's record_count, held in the nodes above${capped ? "; it stands though not every node was drawn" : ""}. Records of ${typeName === null ? `type ${typeByte.toLocaleString()}, which no version of the HDF5 specification names,` : `type "${typeName}"`} are not decoded here, so what each one refers to is not shown.`,
  /** One row of the summary for a row of index nodes. The level is written with
   *  the field's own name, `node_level`, because that is where the number came
   *  from and what the Listing calls it at those bytes; a bare "level 2" is a
   *  number with no origin and two directions. The direction is stated once, in
   *  the title, rather than on every row. */
  rowIndex: (n: number, level: number): string => `${countText(n, "index node")} · node_level ${level.toLocaleString()}`,
  /** On the summary rows. HDF5 counts levels up from the leaves, which is the
   *  opposite of how the picture is stacked, so a reader who assumed "level 2
   *  is two rows down" would be wrong about every row but one. */
  levelTitle: "node_level as the file writes it: 0 on the bottom row of index nodes, highest at the root",
  /** The summary row for the link tables, and for a chunk tree's bottom row of
   *  index nodes. Two counts on one line need the relation between them said,
   *  or "36 link tables · 1,204 links" can be read as 1,204 each; the verb says
   *  it. "Pointing at" on the chunk row is the same verb as the readout's and
   *  as the chunk band's tooltip, so the row a reader is looking at and the
   *  band beneath it are described the same way. This is the line in words for
   *  the band the picture draws, which is redundancy on purpose: it is the one
   *  place the counts can be read without hovering anything. */
  rowLinks: (nodes: number, links: number): string =>
    `${countText(nodes, "link table")} holding ${countText(links, "link")}`,
  rowChunks: (nodes: number, chunks: number): string =>
    `${countText(nodes, "index node")} pointing at ${countText(chunks, "chunk")}`,
  /** The same two rows for a version 2 tree, whose nodes are internal nodes
   *  and leaves and whose entries are records.
   *
   *  `rowInternal`'s second number is rows of this picture rather than a field
   *  of the file, and says so: a version 2 node writes no level of its own, so
   *  `node_level` would be a field name over a number the file never wrote.
   *  `levelTitle` does not belong on these lines for the same reason.
   *
   *  `rowLeaves` joins its two counts with a verb, the way `rowLinks` does and
   *  for the same reason: "49 leaf nodes · 1,952 records" reads as 1,952 each.
   *  The noun is "leaf node" because the plural of "leaf" the pluraliser makes
   *  is "leafs". */
  rowInternal: (n: number, above: number): string =>
    `${countText(n, "internal node")} · ${countText(above, "row")} above the leaves`,
  rowLeaves: (nodes: number, records: number): string =>
    `${countText(nodes, "leaf node")} holding ${countText(records, "record")}`,
  /** Siblings too narrow to press, drawn as one box. Says what happened to
   *  them in `TREEMAP.pooledTitle`'s words. Not `… N more`: the treemap's
   *  ellipsis marks content cut short beside content that was drawn, and here
   *  nothing in the pool is drawn on its own. `noun` is singular; `countText`
   *  makes the plural. */
  pooled: (n: number, noun: string): string => `${countText(n, noun)}, too narrow to draw apart`,
  /** The two node kinds, by what they hold, and the signature each one carries
   *  in the file. See the block comment for why these and not HDF5's own
   *  names, and why the signature is here anyway. */
  kindIndex: "index node",
  kindLinks: "link table",
  signIndex: "TREE",
  signLinks: "SNOD",
  /** The two kinds a version 2 tree is made of. Not `kindIndex` for a `BTIN`:
   *  "index node" was coined here because what a `TREE` holds needed
   *  explaining, and "internal node" is the specification's own word for a
   *  `BTIN`. The summary row says "internal node" too, so a reader never has
   *  two names for one box. The signatures come from the walk, so the readout
   *  reads "leaf node (BTLF) at 0x…". */
  kindInternal: "internal node",
  kindLeaf: "leaf node",
  /** First line of a node's readout and tooltip, and the whole tooltip of a
   *  mark on the address strip. The signature is what is written at that
   *  address, so the line a reader takes to the hex view names both what we
   *  call it and what they will find there. */
  selectedAt: (kind: string, sign: string, address: string): string => `${kind} (${sign}) at ${address}`,
  /** The node's own count, `entries_used` or `symbol_count`, with the verb that
   *  fits the kind: an index node points at things and a link table holds
   *  names. One string with a swappable noun read "36 link tables" on a box
   *  that holds no link table; the verb is what makes the count the count of
   *  the right thing. `noun` is singular and is what the next row down holds:
   *  index nodes, link tables, chunks, or links. */
  pointsAt: (n: number, noun: string): string => `points at ${countText(n, noun)}`,
  holds: (n: number, noun: string): string => `holds ${countText(n, noun)}`,
  /** One entry of a node, drawn as a slice of its box and written out on
   *  hover and in the readout. Which of how many first, because that is what
   *  a reader pressing the third slice of nine is checking, then where it is
   *  and how long, in the readout's own order. */
  entryAt: (noun: string, index: number, of: number, address: string, bytes: string): string =>
    `${noun} [${index.toLocaleString()}] of ${of.toLocaleString()} at ${address} · ${bytes}`,
  /** What a version 2 group's record holds, on the record itself. This is what
   *  used to be a red line under the whole picture saying no first or last link
   *  is shown: the same fact, on the thing it is a fact about, when the reader
   *  is looking at it. */
  recordLinkHash: "holds the hash of a link's name and its id in the group's fractal heap",
  /** A record of a type this tab does not decode. Two words: the summary under
   *  the picture already says which type and why, and a sentence here would
   *  say it once a record. */
  recordNotDecoded: "not decoded",
  /** And which node it is inside, so a slice pressed in a row of them still
   *  says which box it came out of. */
  entryIn: (kind: string, sign: string, address: string): string => `in the ${kind} (${sign}) at ${address}`,
  /** The width line of a node's readout and tooltip: what this box's width
   *  stands for, as a number. A box carries two marks and they are two
   *  different counts. The number printed on it is the node's own entries,
   *  which `holds` and `pointsAt` put in words on the line above; the width is
   *  the total of what the tree indexes in and under the box, which is
   *  `Placed.count`, and until this line nothing on the box said so. The
   *  captions (`widthGroup`, `widthChunk`, `widthRecords`) give the rule once
   *  for the whole picture; this gives the number for the one box under the
   *  pointer, which is the only way a reader can check the rule against a box,
   *  and that check is what found the root of a version 2 tree weighing 1,952
   *  under a band saying 2,000.
   *
   *  "Width stands for", with the width as the subject. Not "width: 1,204
   *  links", for the reason `widthGroup` gives: a width is not a count, and a
   *  colon puts a count where a width was promised. Not "drawn 1,204 links
   *  wide", which reads for a beat as 1,204 links having been drawn, under a
   *  version 2 caption that has just said records are not drawn. Not "spans
   *  1,204 links", which never says "width" and so reads as a second count of
   *  the same kind as "points at".
   *
   *  One string with a swappable noun is safe here where it was not for
   *  `holds` and `pointsAt`. Those verbs say what the node does to the things
   *  counted, so the verb had to agree with the noun. Here the verb describes
   *  the width, and the noun is the unit the width is measured in: it stands
   *  for links, chunks or records the same way. What does change is the place
   *  clause, and it changes with the version rather than with the noun, which
   *  is why there are two of these and no verb switch.
   *
   *  "At least" when the subtree was not all walked, in `omitted`'s words and
   *  position: "or more" after the noun runs into "below it" and reads as a
   *  direction. `place` works the flag out by carrying `truncated` up the
   *  tree, because the core carries it up only in `ranges`, which a version 2
   *  group tree never runs.
   *
   *  Not shown at all when the count is 0, and the count is `Placed.count`,
   *  not `Placed.weight`. The weight is floored to 1 so an empty node is still
   *  a box that can be pressed, and that floor is a fact about the drawing;
   *  this line prints facts about the file, and a 1 here against "holds 0
   *  records" on the line above would be neither. The same rule leaves the
   *  line off a version 1 node above the bottom row whose children the walk
   *  never reached: its entries are child nodes and not links or chunks, so
   *  there is no honest number, and the `truncated` line already says why.
   *  `noun` is singular; `countText` makes the plural. */
  widthStands: (n: number, noun: string, floor: boolean): string =>
    `width stands for ${floor ? "at least " : ""}${countText(n, noun)} below it`,
  /** The same line for a version 2 tree, whose boxes are counted in records
   *  and whose own records count towards the width.
   *
   *  `widthRecords`'s clause, word for word: "in it and in the nodes below
   *  it". "Below it" alone would be short by the box's own records, which is
   *  the error this whole line exists to let a reader catch, and it would also
   *  offer the band, which on a version 2 screen prints a count of records
   *  too.
   *
   *  A leaf keeps only "in it". The second half on a leaf sends a reader below
   *  it, where the band prints the header's `records_total`, a different
   *  number. */
  widthStandsV2: (n: number, leaf: boolean, floor: boolean): string =>
    `width stands for ${floor ? "at least " : ""}${countText(n, "record")} in it${leaf ? "" : " and in the nodes below it"}`,
  /** The second readout line of a version 2 internal node, which points at one
   *  more child than it holds records. That is what a B-tree is, as against a
   *  B+ tree: a record sits between every two children and is not repeated
   *  below. The reason is on the line rather than in a tooltip, because the
   *  mismatch is visible in one glance at two lines that read "holds 7
   *  records" and "points at 8 child nodes", and nobody who thinks they have
   *  found a bug hovers over the thing to check. */
  pointsAtChildren: (n: number): string =>
    `points at ${countText(n, "child node")}, one more than its record count: a record sits between every two children`,
  /** A group-tree node's key range, as the two link names at its ends. Two
   *  labelled facts rather than "X to Y": a link name can contain a space or
   *  the word "to", and the labels survive that. One link is one fact. */
  selectedRange: (first: string, last: string): string =>
    first === last ? `link ${first}` : `first link ${first} · last link ${last}`,
  /** A chunk-tree node's key range. The keys are offsets into the dataset
   *  counted in elements, so "element offset" is on the visible line: a reader
   *  who saw `0, 0, 0` with no label would take it for a chunk index and the
   *  range for three chunks. */
  selectedChunkRange: (first: string, last: string): string =>
    `first chunk at element offset ${first} · last at ${last}`,
  /** The line under a chunk range. HDF5 writes one number per dimension and
   *  then one more, an offset within an element, that is always 0; so a reader
   *  counting the numbers in `950, 950, 0` gets a rank one too high and a
   *  dimension that does not exist. The rank is stated as a number so nobody
   *  counts, and the 0 is named for what it is. `coords` is how many numbers
   *  one key holds; the caller leaves the line out when it is 0. */
  chunkRangeNote: (coords: number): string =>
    `${(coords - 1).toLocaleString()} dimensions. The last number of each offset is always 0: HDF5 writes it as the offset within an element.`,
  /** The same line for a version 2 chunk tree, whose records hold one number
   *  per dimension and no trailing zero. It earns its row rather than being
   *  left out: a reader who learned from a version 1 tree that the last number
   *  is padding will read `950, 950, 0` here as two dimensions. Saying what
   *  the numbers are closes that without naming the other version. */
  chunkRangeNoteV2: (coords: number): string => `${countText(coords, "dimension")}, one number per dimension`,
  /** Over the address strip. Says which axis this is, since the picture above
   *  it is in tree order and the two look alike, and that the rows are the
   *  same rows.
   *
   *  "In the same rows" rather than "and rows": the tree picture ends in a
   *  band of links or chunks, which are not nodes and have no address of their
   *  own here, so it has one band more than the strip has rows. A reader
   *  counting four bands above and three below needs the sentence to say that
   *  the rows being matched are the rows of nodes. */
  stripCaption: "The same nodes, placed by file address",
  /** Under the strip. The strip is zoomed to the tree's own span, not the
   *  file, and a reader who assumed the file would misjudge every distance on
   *  it; the warning sits beside the two numbers that are the span. */
  stripSpan: (from: string, to: string): string => `${from} to ${to} · this tree's span, not the whole file`,
  /** Nodes whose addresses land on one pixel column of the strip, drawn as one
   *  mark. Same shape as `pooled`; the strip merges by address and the tree by
   *  width, so the reason is worded for the strip. */
  stripPooled: (n: number): string => `${countText(n, "node")}, too close together to draw apart`,
  /** Under the summary rows when the walk hit its cap. "At least": the count is
   *  the nodes the walk saw and did not take, not their descendants, which it
   *  never saw. The rail's "{n} more not listed", with the floor said out
   *  loud. */
  omitted: (n: number): string => `At least ${n.toLocaleString()} more nodes not drawn`,
  /** Under the summary rows of a version 2 tree whose records this does not
   *  read. A version 2 tree is typed and there are twelve types; two of them
   *  are read here. The shape is still the file's own shape, because it comes
   *  out of the header and the child pointers and not out of the records at
   *  all, so the picture stands and this says what it does not cover.
   *
   *  The origin of the counts is stated exactly. A `BTIN` and a `BTLF` write
   *  no count of their own: a node's record count is in the child pointer that
   *  named it, and the root's is in the `BTHD` header. "From the node headers"
   *  would have been an origin the file does not have.
   *
   *  No "yet", which would promise, and no "failed", which would be wrong:
   *  nothing went wrong here. The type's own name is quoted because several of
   *  them contain a comma. */
  recordsUnread: (typeName: string): string =>
    `Records of type "${typeName}" are not decoded here. The shape and counts come from the tree header and the child pointers.`,
  /** The same for a type byte no version of the specification names. In
   *  decimal, because the Listing prints the `type` field in decimal and a
   *  reader should be able to match the number at those bytes. The second
   *  sentence is word for word `recordsUnread`'s: the picture is as good in
   *  both cases and only the reason differs. */
  recordsUnknown: (type: number): string =>
    `Records of type ${type.toLocaleString()} are not decoded here: no version of the HDF5 specification names that type. The shape and counts come from the tree header and the child pointers.`,
  /** Under the summary rows of a version 2 group tree, which shows no first or
   *  last link anywhere. Not an omission to be inferred: the records genuinely
   *  do not hold a name, and a reader looking for the range a version 1 group
   *  tree has is owed the reason rather than left to guess the walk failed.
   *
   *  Named in `selectedRange`'s words, "first link" and "last link", so the
   *  missing thing is named the same way whether it is there or not. Shown
   *  only for the type whose records are read: where they are not,
   *  `recordsUnread` already accounts for the missing range, and two notes
   *  about one absence read as two problems. */
  nodeLinkHashes: "records hold name hashes and fractal heap ids; the link names are in the heap",
  /** In the readout of a node with no template path: one the template does
   *  not place at the address the walk read it from, whether it places it
   *  somewhere else or not at all (`hdf5_tree.rs`, `placed`). Every node of
   *  a well-formed tree has a path, and every node of every tree in the sample
   *  collection is checked to have one, a file behind a user block and a
   *  MATLAB 7.3 `.mat` file included.
   *
   *  It used to name those two as where it happens, because the walk ignored
   *  the base address and every file with a user block lost its nodes' paths.
   *  With that fixed, nothing known is left but a file the template and the
   *  walk read differently, and the code cannot say which of the two is
   *  wrong: a malformed file and a gap in the template look the same from
   *  here. So the reason is the two of them, and neither is called likely.
   *  "A bug in Qubero" is the phrase the ELF template's missing-field message
   *  already uses.
   *
   *  Fact, consequence, reason, and the consequence stays: the readout comes
   *  up on the first press, so this line is what stops the second one, and a
   *  reader who has just read the hint under the picture is owed the
   *  contradiction spelled out rather than left to find it. "On this node"
   *  and not "here", which could be the node or the whole tab, and is the
   *  hint's own "does nothing on those".
   *
   *  The fact is "does not show this node at this address" and not "has no
   *  node at this address": `placed` checks the address of the template's
   *  node under the pointer the walk followed, and never whether anything
   *  else in the Listing sits at the walk's address.
   *
   *  "In the Listing" and not "placed", the template's word: `stripCaption`
   *  says "placed by file address" of the strip, and one word with two
   *  meanings on one screen is an ambiguity. */
  notInListing: "Not in the Listing: the Listing does not show this node at this address, so double-click does nothing on this node. Either the file is malformed, or this is a bug in Qubero.",
  /** On a node whose children were not all read, in a tree that shows no key
   *  ranges at all: a version 2 group tree, one indexing something else, and
   *  any tree whose records were not read. `truncated`'s "first and last link
   *  not shown" would read there as a second thing gone wrong, when no range
   *  was ever going to be shown. */
  truncatedNoRange: "Not all of this node's children were read.",
  /** The empty state. One string, because the caller cannot tell which of the
   *  reasons applies. So it says only what is known, which is where it looked
   *  and that it found nothing there. Not "this file has no B-trees": this
   *  sentence claims nothing about the rest of the file.
   *
   *  It said "version 1 B-tree" and "this tab draws version 1 B-trees only"
   *  while that was true. Both versions are drawn now, so the version is gone
   *  from the first sentence and the reasons that are left are reasons a file
   *  has no tree of either kind. The four ways of indexing chunks that are not
   *  a tree are named because they are what a reader will find in the Listing
   *  instead, and a chunked dataset with no B-tree is the commonest way to
   *  arrive here in a file a recent library wrote. */
  none: "No B-tree found for the object at the cursor, or for the root group. This happens for a group small enough to keep its links in its own header, for a dataset that is not chunked, and for a chunked dataset whose chunks are indexed by an array (fixed, extensible, single-chunk or implicit) rather than by a tree.",
  /** The mouse verbs. The first sentence is the treemap's and means the same.
   *  The second is not: the treemap's "open it" zooms into the box, and here a
   *  double-click puts the node in the Listing, so the destination is named
   *  the way the minimap names its Block section.
   *
   *  The third sentence comes when `someUnplaced`: the panel writes this line
   *  per tree, from whether any of the tree's nodes has no template path, and
   *  without it the second sentence is a promise that fails on those nodes.
   *  It names no cause, since the tree's line is no place to guess at one;
   *  `notInListing` gives what can be said. Which nodes they are is not
   *  said, because the hint speaks for the whole tree and cannot point at a
   *  box; the readout says it on the node itself at the first press. "Some"
   *  and not "all but the root": the root's path comes from the tree header
   *  and is usually kept when the rest are lost, but a header the template
   *  could not read loses it too. Not a count, which would sit under
   *  `omitted`'s "At least N more nodes not drawn" and invite a reader to
   *  reconcile the two. "Not in the Listing" and not "not placed", for the
   *  reason `notInListing` gives. */
  hint: (noun: string, someUnplaced: boolean): string => {
    // "An entry", "a record": the noun is the tree's, so the article has to be
    // worked out rather than written into the sentence.
    const one = `${/^[aeiou]/i.test(noun) ? "an" : "a"} ${noun}`;
    return someUnplaced
      ? `Click a node or ${one} to go to its bytes. Double-click a node to open it in the Listing. Some nodes of this tree are not in the Listing, and double-click does nothing on those.`
      : `Click a node or ${one} to go to its bytes. Double-click a node to open it in the Listing.`;
  },
  /** On a node whose children the walk did not all reach, in its tooltip and
   *  readout. Both consequences on one line because they always arrive
   *  together: a node with an unreached child keeps no range (see
   *  `hdf5_tree.rs`, `ranges`), so a separate "range not known" line would say
   *  the same thing twice. `noun` is `link` or `chunk` by the tree's job. */
  truncated: (noun: string): string =>
    `Not all of this node's children were read; first and last ${noun} not shown.`,
  /** The rail's two shapes for pending and failed, naming what is being read.
   *  `TREEMAP.failed` says "the fields", which this walk does not read. */
  reading: "Reading the B-tree…",
  failed: (message: string): string => `Couldn't read the B-tree: ${message}`,
} as const;

/**
 * What the treemap calls one field kind. `TemplateNode.kind` is the
 * evaluator's vocabulary and half of it is not self-explaining: `unread`,
 * `unset` and `magic` say nothing to someone reading a picture.
 *
 * `bytes` and `unread` share one entry because `fieldClass` already treats
 * them as one colour, and "unread bytes" beside the treemap's own "not read
 * yet" box would be two different meanings of the same word touching.
 */
export const KIND_LABEL: Readonly<Record<string, string>> = {
  uint: "unsigned ints",
  int: "signed ints",
  float: "floats",
  str: "strings",
  // Its own row rather than one more kind of text. A disassembled line reads
  // like a string and is not one, and a picture that told a reader six hundred
  // kilobytes of a program were strings was wrong about the file.
  insn: "machine code",
  bytes: "raw bytes",
  unread: "raw bytes",
  magic: "magic numbers",
  enum: "enums",
  flags: "flags",
  unset: "unset values",
  scale: "scale factors",
};

/** How many children a row stands for, named by what they are: `97,280 blocks`
 *  for a run of quantised weights, `2,560 values` for a run of numbers, and
 *  `items` for a list whose format has no word of its own for them. */
/**
 * The row of boxes directly above the band of links or chunks, named by what
 * is on it, for `BTREES.leafLinksTitle` and `BTREES.leafChunksTitle`.
 *
 * No numeral when there is one box: "The 1 link table in the row above" is a
 * numeral a reader stops on, and the single box is right there to be counted.
 * "Drawn" only when the walk was capped, which is the case where the row on
 * screen is short of the row in the file and the count would otherwise be read
 * as the file's.
 */
/** The row a band's things came out of, for the two version 1 band tooltips:
 *  "the link table above", "the 36 link tables above", and "the link tables
 *  drawn above" where the walk stopped early and the row on screen is not the
 *  whole row. */
function perEntryOf(nodes: number, noun: string, capped: boolean): string {
  if (capped) return `${plural(noun)} drawn`;
  return nodes === 1 ? noun : countText(nodes, noun);
}

export function countText(n: number, noun: string): string {
  return `${n.toLocaleString()} ${n === 1 ? noun : plural(noun)}`;
}

/** A count from 1 as a place in a run: `1st`, `2nd`, `12th`, `1,001st`. */
export function ordinal(n: number): string {
  const tens = n % 100;
  const suffix = tens >= 11 && tens <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
  return `${n.toLocaleString()}${suffix}`;
}

/**
 * What one child of a row stands for. The format names them when it has a word
 * for them: blocks, tensors, entries. Otherwise a list holds items and a
 * structure has fields, and which of the two a node is, is the core's `list`
 * rather than a reading of its type name.
 */
export function childWord(n: { readonly unit?: string; readonly list: boolean }): string {
  return n.unit ?? (n.list ? "item" : "field");
}

/** The same word as a heading over the children themselves: `Fields` over a
 *  structure, `Tensors` over a list the format names. One fixed word would be
 *  a third name for what the count beside it already calls tensors. */
export function childrenHead(n: { readonly unit?: string; readonly list: boolean }): string {
  return heading(plural(childWord(n)));
}

/**
 * The word over the column of chips beside the hex grid, which is the same
 * question the sidebar's `childrenHead` answers: what is in this list.
 *
 * `Fields` was written into the view as a literal. Inside a deflate stream the
 * column holds Huffman codes, and a heading that calls them fields is the same
 * two-levels-in-one mistake the code panel exists to undo: a code is not a
 * field of the file's structure, it is a symbol of a block's alphabet.
 *
 * One word only where the column has one thing in it. A screen holding a run
 * of codes heads `Codes`; a screen holding a header, a chunk and a run of
 * codes has no one word for its contents, and `Fields` is the honest general
 * one to fall back to. An entry the format has no word for is a field, the
 * same fallback the sidebar takes.
 *
 * Entries covering bytes nothing describes are passed over rather than counted
 * as fields. An unmapped stretch is not a field either, and letting one break
 * the agreement would flip the heading back and forth as the reader scrolled
 * past a gap in the middle of a run.
 */
export function chipsHead(entries: Iterable<{ readonly gap: boolean; readonly unit: string | null }>): string {
  let word: string | null = null;
  for (const entry of entries) {
    if (entry.gap) continue;
    const unit = entry.unit ?? "field";
    if (word === null) word = unit;
    else if (word !== unit) return "Fields";
  }
  return word === null ? "Fields" : heading(plural(word));
}

/** A noun as a heading over the things it counts. */
function heading(word: string): string {
  return word.charAt(0).toUpperCase() + word.slice(1);
}

/** The panel at the cursor, where a structure now shows what is in it rather
 *  than only how much. */
export const INSIDE = {
  /** The rest of a structure too long to list at once. The ellipsis is the
   *  mark this app already uses for content elided rather than absent, on the
   *  chips and on the trail's `… 4 internal levels`. Not a twisty: a twisty
   *  promises the click folds something shut again, and this one only reads
   *  more rows. The count stays, since three rows left and three thousand are
   *  not the same button. */
  more: (rest: number): string => `… ${rest.toLocaleString()} more`,
  /** What the glyph does not say, for a screen reader and for hovering. */
  moreTitle: (page: number, rest: number, noun: string): string => `Show ${page} more ${plural(noun)} (${rest.toLocaleString()} not shown)`,
  /** The last page, where the click finishes the list rather than paging it. */
  moreRest: (rest: number, noun: string): string => `Show the remaining ${countText(rest, noun)}`,
} as const;

/** More than one of them. Nouns here are the words formats use for what they
 *  hold, so this covers the endings those run to and no more. */
function plural(noun: string): string {
  if (/[^aeiou]y$/.test(noun)) return `${noun.slice(0, -1)}ies`;
  if (/(s|x|z|ch|sh)$/.test(noun)) return `${noun}es`;
  return `${noun}s`;
}

/**
 * What the views say about a value its format rules out, or one Qubero has no
 * name for. The reason itself is the core's: it is built there so that a row,
 * a chip's tooltip and the inspector say the same words about the same bytes,
 * and nothing here rewrites it. These are the words around it: the counts an
 * ancestor carries, and the line the overview panel opens with.
 *
 * `invalid` and `undefined` are the two tiers, and the difference is who says
 * the value is wrong. On screen the second tier is "unrecognised": a format
 * can have "undefined" as a value of its own (an HDF5 address), and one word
 * for both would give a row two readings. The format ruling a value out is a finding; Qubero
 * having no name for one is not, so only the first is marked in red. See
 * `docs/DESIGN-wrong-values.md`.
 */
export const PROBLEMS = {
  /** A structure or a run with wrong values under it, at the end of its row.
   * The dot leads, the way every other trailing fact on these rows does.
   * Counted over what has been read, so a row that may yet find more says so
   * rather than offering a total it cannot stand behind. */
  within: (invalid: number, undefined_: number, soFar: boolean): string => {
    const parts: string[] = [];
    if (invalid > 0) parts.push(`${invalid.toLocaleString()} invalid`);
    if (undefined_ > 0) parts.push(`${undefined_.toLocaleString()} unrecognised`);
    if (parts.length === 0) return "";
    return `\u00b7 ${parts.join(", ")}${soFar ? " so far" : ""}`;
  },
  /** The tooltip of a chip over a structure whose fields have no chips of
   * their own, when some of their values are wrong. */
  inside: (invalid: number, undefined_: number): string => `${PROBLEMS.overview(invalid, undefined_)} inside`,
  /** The overview panel's third fact, when the file has any: how many wrong
   * values are in it, and the one way in for a reader who does not know where
   * to look. Either half is dropped when it is zero. */
  overview: (invalid: number, undefined_: number): string => {
    const parts: string[] = [];
    if (invalid > 0) parts.push(`${invalid.toLocaleString()} invalid ${invalid === 1 ? "value" : "values"}`);
    if (undefined_ > 0) parts.push(`${undefined_.toLocaleString()} unrecognised`);
    return parts.join(", ");
  },
  /** The name of the overview panel's third fact, beside the count. The other
   * two are `Size` and `Type`; this one is what is wrong with what is in it. */
  wrongLabel: "Wrong values",
  /** What the overview line's control does: it opens the listing on the first
   * of them, which is where a reader starts from. */
  showFirst: "Show first",
  /** A table column whose cells hold wrong values, at the end of its heading.
   * The same words a listing row's count uses, and deliberately: a reader who
   * has learnt `\u00b7 2 invalid` on a row should not have to learn a second
   * form for a column. The dot keeps it off the unit, which already spends the
   * parentheses: `left (dB) \u00b7 2 invalid`.
   *
   * `soFar` while rows are still unread, which for a run of samples is always:
   * a table is read a screenful at a time, and a bare count would be a claim
   * about the whole column that the view cannot make. */
  column: (invalid: number, undefined_: number, soFar: boolean): string =>
    PROBLEMS.within(invalid, undefined_, soFar),
  /** The glyph itself, one shape for both tiers so a reader learns one: the
   * colour repeats the tier and the words carry it. A screen reader gets the
   * words, not this, so it is hidden from one. */
  glyph: "\u25cf",
} as const;

/**
 * The report listing's own words. The mockup that settled them,
 * `c2-listing.html`, lives outside this repository in
 * `../qubero2-extras/mockups/`; it has the reviewed wording for the SQLite
 * case, and these are the general forms of the same rows.
 */
/** Said on hover by the lanes at the left of the hex view's rows. `name` is the
 *  structure's own heading. */
export const HEXLANES = {
  part: (name: string): string => `Scroll here to switch ${name} between heading, bytes and fields`,
  file: "Scroll here to switch every part between heading, bytes and fields",
  /** The triangle in front of a heading in the hex view. Scrolling out from
   *  fields gives bytes first, so the one over fields names no scroll. */
  hide: "Hide bytes (Ctrl + scroll out)",
  hideFields: "Hide fields",
  show: "Show bytes (Ctrl + scroll in)",
  /** What a screen reader calls it, with whether the bytes are shown. */
  bytesOf: (name: string): string => `Bytes of ${name}`,
  /** The button at the right of a heading, which is pressed in while the
   *  structure is shown as one row per field. */
  fields: "Fields",
  asFields: "Show one row per field (Ctrl + scroll in)",
  asBytes: "Show rows of bytes (Ctrl + scroll out)",
  /** On the arrow in the row of a field too long for one row. */
  bytesBelow: "The bytes of this field are in the rows below",
  /** What a screen reader calls it, with whether it is pressed. */
  fieldsOf: (name: string): string => `Fields of ${name}`,
  /** In the status bar, where there is a wheel and room for it. */
  hint: "Ctrl + scroll: heading only, bytes or fields",
  /** After a key that would have changed a byte that was hidden. The bytes are
   *  shown now, and the key has changed nothing. */
  openedToEdit: "That byte was hidden, so it was not changed. Press the key again to change it.",
};

export const REPORT = {
  /** A part of the file made of a run of a structure's plain fields, which
   *  has no field of its own to name it. Where it sits is the whole of what
   *  can be said about it: a run that opens the file is a header, and the
   *  same words at the end of one would be a lie. A git pack ends with its
   *  checksums at the root, which is exactly that case. In the middle,
   *  nothing more specific than the fields themselves can be claimed, and the
   *  rows one line below already carry their names. */
  unnamedPart: (where: "start" | "end" | "middle"): string =>
    where === "start" ? "Header" : where === "end" ? "Trailer" : "Fields",
  /** The last chip under a hex view heading, for the values that are not
   *  drawn: how many, with the names of those that did not fit. `named` is
   *  empty when only values past the most a heading shows are left. */
  moreComputed: (left: number, named: string): { text: string; title: string } => ({
    text: `+${left}`,
    title: named === "" ? `${left} more in the listing` : `${left} more: ${named}`,
  }),
  /** The same chip when the part is too long to count its values. */
  uncountedComputed: { text: "more in listing", title: "This part is too long to show in full here. The listing shows all of it." },
  /** What the heading of a part with no bytes in the file says in place of an
   *  address and a size: its values are worked out from other fields. */
  computedPart: "computed",
  /** Bytes inside a part that none of its fields covers: the empty middle of
   *  a b-tree page. The same word as `GAP_LABEL` above, because it is the
   *  same claim, that the template describes no field here, and that is all
   *  either row knows. "Unused" would be a claim about the format, and a
   *  template that misses a field it should have read would then be telling
   *  the reader those bytes are spare. Where the row sits says the rest: a
   *  gap inside a structure is one line of that structure's own listing. */
  gap: "unmapped",
  /** The verdict beside a gap row: every byte of it was read and each one is
   *  zero. "verified" is doing the work: it says the bytes were looked at,
   *  where a bare "zeros" could pass as a guess about padding. Only a whole
   *  read earns it. A gap past the check's size cap never gets this string,
   *  however many of its bytes were zero so far. */
  gapZeros: "verified zeros",
  /** The same check found at least one byte that is not zero. Nothing is
   *  said: bytes not being all zero is the ordinary case, and a row saying
   *  so on every gap is one more thing between the reader and the rows that
   *  do say something. The zeros verdict and the two no-verdict rows are the
   *  ones worth a word. */
  gapNonzero: "",
  /** No verdict, and none coming: the gap is past the size cap on the check.
   *  Opens the same way as `gapUnread` so the two no-verdict rows read as one
   *  pattern at a scan, with the tail carrying the difference: this one does
   *  not resolve. */
  gapTooLarge: "not checked, too large",
  /** No verdict yet: the gap's bytes have not been read from the file. Not
   *  the situation `reading` below describes; nothing is being fetched. This
   *  is the verdict column saying the read has not happened, and "yet" says
   *  it can. */
  gapUnread: "not checked yet",
  /** Where a part is too small a slice of the file for a percentage to say
   *  anything: under one per cent, "0%" would read as absent. The number the
   *  reader wants at that size is the byte count beside it. */
  tinyShare: "<1%",
  /** What reads this field, said on the field's own row: `\u2192 cells` after
   *  a cell count. A field exists because something uses it, and that is the
   *  answer to what a length prefix is doing in the middle of a header.
   *
   *  The arrow is already this listing's mark for the relationship: a list
   *  placed by an earlier array of offsets has the type `offsets \u2192 X`.
   *  Same relationship, same glyph, on purpose. */
  reads: (name: string): string => `\u2192 ${name}`,
  /** The same link, spelled out for a tooltip and for a reader who cannot see
   *  the arrow. The inspector's panel says DEPENDS ON, so this says depends
   *  rather than coining a second word for one relationship. */
  readsLabel: (name: string): string => `${name} depends on this field`,
  /** The length of a value the template works out rather than reads. Not
   *  blank: with the address blank too, two empty cells read as something
   *  broken rather than as a value that is nowhere in the file. */
  notStored: "not stored",
  /** The two ends of a list that is only partly drawn. `rest` is already
   *  counted and named: "249,800 items". A click draws the next page, not all
   *  of it, so both labels promise "more" and state the remainder instead of
   *  promising the whole of that end.
   *
   *  Mirrored tails rather than one row's "left", which means "remaining after
   *  this point" and is wrong above the window. The rows are often both on
   *  screen, one at each end of two hundred drawn ones, and the pair has to
   *  read as two edges of one window rather than two unrelated controls. */
  more: (rest: string, side: "earlier" | "later"): string => `Show more · ${rest} ${side === "earlier" ? "above" : "below"}`,
  /** A stretch whose bytes have not arrived yet. Same situation as the older
   *  listing's, and the same words. */
  reading: "Loading bytes needed to map these fields…",
  /** The same stretch while the fields under it wait on a large compressed
   *  stream being unpacked, a go at a time between frames. Redrawn as it goes.
   *  `percent` is how much of the compressed data has been read, the one
   *  measure of progress there is. The size unpacked so far is left out: it
   *  changes on every redraw, and beside a percentage it reads as a total. */
  unpacking: (percent: string): string => `Unpacking the compressed data to read these fields… ${percent}`,
  /** The same stretch while the core works these fields out a go at a time
   *  and has no progress to give: many fields come before them, a go ran out
   *  before it reached the stream they are in, or that stream waits for
   *  others to finish unpacking first. Which one is not known here, so the
   *  words claim none of them. */
  working: "Reading these fields…",
  /** The control on a heading or a row that shows the bytes behind it, and
   *  the one that puts them away again. Both are the mockup's own. */
  showBytes: "bytes",
  hideBytes: "hide bytes ✕",
  /** The tail of a field the strip did not draw, at the end of the bytes it
   *  did: a strip is for seeing where fields are rather than for reading a
   *  kilobyte of one. The count is what is missing, not the field's size,
   *  which the row above and the chip below both already give.
   *
   *  It replaced a label. The cut mark used to go under the column in place
   *  of the field's name, so a run of free space and a forty-byte SQL string
   *  were both called "unused…"; the name stays put now and the tail carries
   *  the cut. No ellipsis with it: the plus already says the run goes on.
   *  "bytes" stays, or a bare "+3,958" after a row of hex pairs reads as one
   *  more value. */
  bytesCut: (rest: number): string => `+${bitSizeText(rest * 8)}`,
  /** The control that opens a long list in a pane of its own, on the list’s
   *  heading and on both ends of a drawn window. Not a bare "Show all": next
   *  to "Show more · 249,800 values below" that reads as drawing a quarter of
   *  a million rows where they stand, which either stops the click or makes
   *  the pane a surprise. Verb first and capitalized, like the row it sits
   *  beside. */
  paneOpen: "Show all in pane",
  /** What the pane calls the list it is showing: its name, and how big it is,
   *  which is the thing the reader opened it to face. The count drops its noun
   *  when the list’s own name already is that noun, since "tensors · 100,000
   *  tensors" says it twice. */
  paneTitle: (name: string, count: number, unit: string): string =>
    `${name} · ${plural(unit) === name ? count.toLocaleString() : countText(count, unit)}`,
  /** Closing the pane. The byte strip spells itself out as "hide bytes ✕"
   *  because an inline strip has no frame to say what the glyph would close;
   *  a pane has a title bar saying what it is, so the glyph is enough and the
   *  word goes to the label. */
  paneClose: "✕",
  paneCloseLabel: "Close",
  /** One row of the pane whose bytes are still being fetched. `gapUnread`
   *  above is the other state, where nothing is coming; this is `reading` cut
   *  down to one cell of one row. Unquoted, where a real string value in the
   *  list would be quoted, so a token list that happens to hold the text
   *  "loading…" is still telling the truth. */
  paneWaiting: "loading…",
  /** The same count, spoken, now that it is a control. The total rather than
   *  the remainder: the visible `+3,812 bytes` already gives what is missing,
   *  and what the click delivers is the field. "as a hex dump" is doing work:
   *  a bare "Show all" beside a byte count reads as a promise to draw 3,824
   *  hex pairs into a column a dozen wide. */
  bytesCutOpen: (size: number): string => `Show all ${bitSizeText(size)} as a hex dump`,
  /** The same control with the dump open. It names the thing the click takes
   *  away, and cannot be read as `hideBytes`, which closes the whole strip.
   *  The visible text does not change either way: "3,812 bytes are not drawn
   *  in this column" stays true while the dump is open, and a minus form
   *  would claim the bytes had gone somewhere. */
  bytesCutClose: "Hide the hex dump",
  /** What the dump calls the field it is showing. The same shape as the list
   *  pane's title, since it is the same question: which one, and how far does
   *  it go. No address, because the first line of the dump begins with one. */
  dumpHead: (name: string, size: number): string => `${name} \u00b7 ${bitSizeText(size)}`,
  /** The tail of a bits chip: what the field is, how long it turned out to be,
   *  and the rule that decided where it stopped. A varint's bytes do not read
   *  as bytes, and the chip has just drawn the split; this says what the split
   *  is. The type name and the size come from the field, so only the rule is
   *  copy, and only the rules the mockup settled have any.
   *
   *  A rule with no wording yet drops the colon and says the first two things,
   *  which are both true and neither invented. `bitsRule` below is the list of
   *  what is still to draft. */
  bitsNote: (type: string, sizeBits: number, rule: string): string => {
    const rest = REPORT.bitsRule(rule);
    const head = `${type}, ${bitSizeText(sizeBits)}`;
    return rest === "" ? head : `${head}: ${rest}`;
  },
  /** How a variable-length number says where it ends, keyed by the rule the
   *  core named. `high_bit` is the mockup's own wording, reviewed; the other
   *  three follow its register. An unknown rule says nothing rather than
   *  something invented. */
  bitsRule: (rule: string): string =>
    rule === "high_bit"     ? "high bit 0 ends it" :
    rule === "sqlite_ninth" ? "no high bit on the 9th byte; all 8 bits are value" :
    rule === "ebml_size"    ? "leading zeros count the bytes; the marker bit is not part of the value" :
    rule === "ebml_id"      ? "leading zeros count the bytes; the marker bit is part of the value" :
    "",
  /** The last column of a table of records: where in the file the row it just
   *  showed is actually written. The mockup's own heading, and the one thing
   *  in the table that is about the file rather than about the data. */
  storedAt: "stored at",
  /** A cell of a record table whose value is a page number pointing at another
   *  page of the same file: a SQLite schema row's `rootpage`, and a b-tree
   *  interior page's `left_child_page`. Clicking it goes there.
   *
   *  The number comes first because it is the stored value and the column is
   *  a numeric one; the trailing arrow is the same "goes to" mark the mockup
   *  writes cross-references with, and `reads` above uses for the other
   *  direction. Lowercase, because it is a value and not a heading. */
  pageLink: (n: number): string => `page ${n} →`,
  /** The same link spelled out, for a tooltip and for a reader who cannot see
   *  the arrow. Verb first, like `readsLabel`. */
  pageLinkLabel: (n: number): string => `go to page ${n}`,
  /** The last row of a b-tree interior page. Its child pointer is stored in
   *  the page header rather than in a cell, and it has no key because it has
   *  no upper bound: every key above the last one in the table is on it.
   *
   *  Says what the row covers rather than that something is absent, so it
   *  cannot be taken for an unread or missing value; those have styling and
   *  words of their own. A table b-tree keys on the rowid and says so; an
   *  index b-tree's keys are the indexed columns, which have no one word
   *  between them. */
  rightMostRowids: "all higher rowids",
  rightMostKeys: "all higher keys",
  /** The section an image file opens with: the picture, before the parts of
   *  the file that encode it. Named for what it is, the way "Header" names
   *  the run of fields below it. */
  imageCard: "Image",
  /** The picture's size in pixels, beside it, where a part of the file would
   *  say its size in bytes. A multiplication sign, since "1920 x 1200" reads
   *  as a letter x. */
  imagePixels: (width: number, height: number): string => `${width.toLocaleString()} × ${height.toLocaleString()} pixels`,
  /** The card while the browser is still decoding the picture, and the card
   *  while the bytes it needs have not all arrived. Both are waits; the
   *  second says what it is waiting for, since a streamed file can take a
   *  while to land. */
  imageDecoding: "Decoding the image…",
  imageLoading: "Loading the image's bytes…",
  /** The browser could not turn the bytes into a picture. The file may be
   *  truncated, damaged, or in a variant the browser does not handle; the
   *  card cannot tell which, so it says only what happened. */
  imageFailed: "Couldn't decode this image",
  /** The picture's bytes did not all load from the file: a read failed, or
   *  the file needs more of itself in memory at once than the editor keeps.
   *  Pairs with `imageLoading`, which the card said before. */
  imageNotLoaded: "Couldn't load the image's bytes",
  /** Some of the image's bytes cannot be made. `why` names the part:
   *  `blocks[2].compressed unpacks to 65280 bytes, not the 65281 the file
   *  says`. */
  imageUnreadable: (why: string): string => `Image includes unreadable bytes: ${why}`,
  /** A file past the size the card is willing to hand the browser whole.
   *  The size is the file's, and the limit is named so the line reads as a
   *  rule rather than a fault. */
  imageTooLarge: (size: string, limit: string): string => `Not decoded: this file is ${size}, and the picture is only shown for files up to ${limit}.`,
} as const;

/**
 * The one switch a template offers over its own rows, at the top of the
 * listing. Keyed by template, because what the hidden rows are called is the
 * format's business: a pickle hides opcode bytes, and the next format to hide
 * something of its own says so in its own words rather than borrowing these.
 *
 * `label` is the checkbox; `title` is its hover, and names the opcodes so a
 * reader who has never written a pickle knows what would appear.
 */
export const LISTING_SWITCH: Readonly<Record<string, { readonly label: string; readonly title: string }>> = {
  picklefpf: {
    label: "Show opcode rows",
    title: "PROTO, MEMOIZE, MARK and the other opcode bytes written between the values",
  },
  joblib: {
    label: "Show opcode rows",
    title: "PROTO, MEMOIZE, MARK and the other opcode bytes written between the values, and the padding in front of each array",
  },
};

// ---- the JPEG cards ----

/** What a JPEG's tables read as once they are laid out the way they are used
 *  rather than the way they are stored. Every one of these sits on a card in
 *  the listing; the field names underneath are the format's own and are not
 *  repeated here. */
export const JPEG = {
  /** A quantisation table's own line: which of the four it is, and whether
   *  its numbers are one byte or two. Both are read straight off the table's
   *  own fields, and both matter to a reader comparing two of them. */
  quantTable: (id: string, precision: string): string => `Quantisation table ${id}, ${precision}`,
  /** The sentence under the grid. The numbers mean nothing without it: a
   *  reader who does not know where the low frequencies are cannot tell a
   *  gentle table from a brutal one, and the whole point of drawing the
   *  square is that the pattern is visible. */
  quantNote: "Each coefficient is divided by its number here, so bigger numbers throw more away. The average brightness is the top left cell and the finest detail is the bottom right.",
  /** The range in the grid, said in words beside it, since a tint alone
   *  cannot be read off as a number. */
  quantRange: (low: string, high: string): string => `${low} to ${high}`,
  /** A Huffman table's own line. A JPEG has up to four of each kind and the
   *  class is what tells two tables with the same id apart, so both are on
   *  the line and the class comes first. */
  huffmanTable: (kind: string, id: string): string => `Huffman table, ${kind} ${id}`,
  /** What the bar row is: sixteen counts, one per code length. The ends are
   *  named rather than drawn as an axis, since sixteen bars need no scale. */
  huffmanCounts: "Codes by length, 1 to 16 bits",
  /** One bar, as a tooltip: how many codes are that long. */
  huffmanBar: (count: string, bits: number): string => `${count} of ${bits === 1 ? "1 bit" : `${bits} bits`}`,
  /** The total, which the file never writes down: it is the sixteen counts
   *  added up, and it is also how many symbols follow them. */
  huffmanTotal: (symbols: string): string => `${symbols} in all`,
  /** The way into the codes themselves, which are not stored anywhere and
   *  are worked out from the counts. Closed to begin with: the shape of the
   *  table is the answer to most questions, and two hundred rows of bits is
   *  the answer to one. */
  huffmanShow: "Show the codes",
  huffmanHide: "Hide the codes",
  /** Column headings for those codes. */
  huffmanCodeColumn: "code",
  huffmanBitsColumn: "bits",
  huffmanSymbolColumn: "symbol",
  /** The counts add up to a different number than there are symbols, so the
   *  codes cannot be rebuilt. Says what is wrong rather than showing a table
   *  that would be wrong. */
  huffmanMismatch: "The counts and the symbols disagree, so the codes cannot be worked out.",
  /** The picture the frame header describes, as one line: how big, how many
   *  bits a sample, and what the sampling factors add up to. */
  frameSize: (width: string, height: string): string => `${width} × ${height} pixels`,
  framePrecision: (bits: string): string => `${bits}-bit samples`,
  /** The chroma subsampling, named the way it is spoken. Only where the
   *  notation applies; a frame it does not fit says nothing and leaves the
   *  per-channel factors in the table to speak for themselves. */
  frameSubsampling: (ratio: string): string => `${ratio} subsampling`,
  /** A frame with one channel, which has no colour to subsample. */
  frameGreyscale: "greyscale",
  /** Column headings for the channels of a frame. "sampling" carries its own
   *  h × v because the two numbers are not interchangeable. */
  frameColumns: ["channel", "sampling h × v", "quantisation table"] as const,
  /** The scan's summary line, which is all of it that shows until the reader
   *  asks for more: how many channels are in the scan, how much of the file
   *  the entropy-coded bits take, and whether they were decoded. A baseline
   *  scan is; the kinds a baseline decoder cannot read are not. */
  scanComponents: (channels: string): string => `${channels} in this scan`,
  scanEntropy: (size: string): string => `${size} of entropy-coded data, not decoded`,
  scanEntropyDecoded: (size: string): string => `${size} of entropy-coded data, decoded`,
  /** Only when there are any. A file with no restart markers says nothing
   *  rather than "0 restart markers", which reads as a fault. */
  scanRestarts: (count: string): string => `${count} in the data`,
  /** The count is not in yet because the bytes are not. */
  scanRestartsUnread: "restart markers not counted yet",
  scanShow: "Show the scan header",
  scanHide: "Hide the scan header",
  /** Which coefficients this scan carries. A baseline file writes 0 to 63
   *  once; a progressive one writes a different band in every scan, which is
   *  the only way to tell its scans apart. */
  scanBand: (from: string, to: string): string => `coefficients ${from} to ${to}`,
  /** Column headings for the channels of a scan: which of the frame's
   *  channels this is, and the two tables it is decoded with. */
  scanColumns: ["channel", "DC table", "AC table"] as const,
  /** What a card counts, for the lines that count them. Nouns rather than
   *  whole sentences, since `countText` puts the number in front and makes
   *  the plural. */
  codeNoun: "code",
  channelNoun: "channel",
  restartNoun: "restart marker",
  /** A card whose fields have not been read from the file yet. */
  waiting: "Loading the table's bytes…",
} as const;

/** The PNG cards in the listing and the report (`pngcards.ts`). */
export const PNG = {
  /** The palette's own line: how many colours, and how many of them the
   *  tRNS chunk makes see-through, which is the one thing the grid cannot
   *  say at a glance about a colour that is only slightly so. */
  paletteHead: (colours: number): string => countText(colours, "colour"),
  paletteSeeThrough: (n: number): string => `${n.toLocaleString()} see-through`,
  /** One swatch, as a tooltip and to a screen reader: which entry it is, its
   *  colour, and its alpha where tRNS gives it one. A pixel of a palette
   *  image holds this entry's number. */
  paletteEntry: (index: number, colour: string, alpha: number | null): string =>
    `Entry ${index}: ${colour}${alpha === null ? "" : `, alpha ${alpha}`}`,
  /** What the grid is, for a reader who has not met a palette image. */
  paletteNote:
    "Each pixel of a palette image holds the number of one of these colours rather than the colour itself. The tRNS chunk, where there is one, gives the first entries an alpha.",
  /** The chunk's own fields, which the card stands in for. */
  chunkLength: (bytes: number): string => `length ${bytes.toLocaleString()}`,
  chunkCrc: (crc: string): string => `CRC-32 ${crc}`,
  /** A card whose fields have not been read from the file yet. */
  waiting: "Loading the palette's bytes…",
} as const;

/** The inspector's editor for a field whose type is an enum: its value as a
 *  name and a number, and the values the format defines to pick from. */
export const ENUMS = {
  heading: (n: number): string => `Defined values (${n})`,
  /** The field's value: `SHORT_BINUNICODE 0x8c`, or the number alone where the
   *  format has no name for it. */
  value: (name: string | null, number: string): string => (name === null ? number : `${name} ${number}`),
  notDefined: (number: string): string => `${number} is not a defined value.`,
  /** A value with a name from a counted run of values rather than from the
   *  list, such as an ELF section index past the named ones. */
  namedOutside: (number: string, name: string): string => `${number} is ${name}.`,
  filter: "Filter by name or number",
  noMatch: (query: string): string => `No defined value matches "${query}".`,
  other: "Other number",
  apply: "Apply",
} as const;

/** The table of values beside a folded run in the hex view. A cell says its
 *  value and nothing else; everything about which element it is lives in the
 *  tooltip, since a table of a hundred cells has no room to repeat itself. */
export const VALUES = {
  cell: (run: string, index: number, type: string, text: string): string => `${run}[${index}] · ${type} · ${text}`,
  /** One field of a record drawn on one line, in the same order as `cell`:
   *  which record, then which field, its type and its value.
   *  `ops[51] length · u8 · 5`. */
  segment: (record: string, field: string, type: string, value: string): string => `${record} ${field} · ${type} · ${value}`,
  /**
   * A code of a traced block: where it sits in the run, what it decodes to,
   * and how wide it is, which is the whole point of an entropy-coded symbol.
   *
   * The same `run[index]` form as `cell` above, so the number cannot be read
   * as anything but a position. `symbol 0 · literal 'M' · 9 bits`, which this
   * replaces, said "symbol 0" about a thing that is alphabet symbol 77: the
   * index in the run and the symbol the code stands for are two different
   * numbers, and the word for the second was being spent on the first.
   *
   * The run is named from what it holds rather than from the entry the column
   * folded. Beside the bytes a whole block is one entry, and the cells under
   * it are the block's codes, which sit in its `codes` run: `dynamic block,
   * last[46]` would name a different node altogether, since index 46 of the
   * block is a row of its code table.
   */
  code: (unit: string, index: number, text: string, bits: number): string =>
    `${plural(unit)}[${index}] · ${text} · ${bits === 1 ? "1 bit" : `${bits.toLocaleString()} bits`}`,
  /** A value the row above began: the same tint over the bits it ends in,
   *  with its text where it started. */
  continued: (run: string, index: number): string => `${run}[${index}] · continued from the row above`,
  continuedLabel: "continued from the row above",
  /** The other half of a value the row edge cuts: this is the earlier piece,
   *  and the value is on the row below because that is where more of it is. */
  continues: (run: string, index: number): string => `${run}[${index}] · continues on the row below`,
  continuesLabel: "continues on the row below",
  rest: (n: number): string => `+${n}`,
  restTip: (n: number, unit: string | null): string => `${countText(n, unit ?? "value")} more on this row`,
  /** A record that reads exactly as the one above it. The ditto is the table
   *  convention for it, and one muted glyph leaves the records that do say
   *  something else as the only text on the screen. An empty cell was not
   *  free to take: the table already draws one for a piece of a value whose
   *  text is on another row. */
  ditto: "\u2033",
  dittoLabel: (unit: string | null): string => `same as the ${unit ?? "value"} above`,
} as const;

/** What `b[n]` means in a shift-and-mask expression. Worth saying, because the
 *  same panel writes `@0x131+4b` for an address four bits into a byte, and one
 *  `b` there is bits and the other is bytes. */
export const BYTE_NOTE = "b[n] is the byte at address n";

// ---- searching ----

export const SEARCH_LABELS = {
  find: "Find",
  replace: "Replace with",
  kind: "Search type",
  kinds: { text: "Text", hex: "Hex", regex: "Regex" },
  fold: "Ignore case",
  /** Folding is ASCII only, and a checkbox that quietly does nothing to an
   *  umlaut has to say so somewhere. */
  foldNote: "A to Z only",
  next: "Next",
  previous: "Previous",
  /** "all" carries the thing to know before clicking on a huge file: unlike
   *  Next, this reads all of it. */
  count: "Count all",
  stop: "Stop",
  replaceOne: "Replace",
  replaceAll: "Replace all",
  close: "Close",
  /** The replace row is folded away, because the bar is opened to find. */
  showReplace: "Show replace",
  hideReplace: "Hide replace",
} as const;

/** What the find and replace boxes show when empty. Two stacked boxes with no
 *  visible labels are told apart by these, and for hex they also teach the
 *  format before the first mistake. */
export const SEARCH_PLACEHOLDER = {
  text: { find: "Find", replace: "Replace with" },
  regex: { find: "Find", replace: "Replace with" },
  hex: { find: "89 50 4e 47", replace: "00 ff" },
} as const;

/**
 * A character named in a sentence about itself, quoted so that a refused dash
 * or middle dot does not read as stray punctuation. One with no glyph to show
 * is written as its code point instead: empty quotes say nothing, and a
 * combining mark would attach itself to the quote.
 */
export function quotedChar(char: string): string {
  return /[\p{C}\p{Z}\p{M}]/u.test(char)
    ? `U+${(char.codePointAt(0) ?? 0).toString(16).padStart(4, "0").toUpperCase()}`
    : `"${char}"`;
}

/** Which characters the hex view's text column is drawn in. */
export const HEXGLYPHS = {
  /** The chooser, named the way its neighbour "Column beside the bytes" is,
   *  and reusing that neighbour's own word for the column. Not "encoding":
   *  that is the text view's word for a different question, and the last
   *  entry here is not an encoding at all. */
  label: "Text column character set",
  /** Bare, and first, the way the text view's "Auto-detect" is. Qualifying it
   *  as printable ASCII would imply the pages below are not. */
  ascii: "ASCII",
  groupPages: "Windows and ISO",
  groupDos: "DOS",
  /** The one entry that is not a page needs the group to say so, since the
   *  toolbar shows an option without the group it came from. */
  groupScreen: "Control characters drawn too",
  /** CP437 as the DOS video hardware drew it, which has a face, a note or an
   *  arrow where the encoding has nothing. Named for the screen first: beside
   *  the DOS pages, anything leading with "CP437" is skimmed as one of them. */
  screen: "DOS screen (CP437)",
  /** On the chooser. The only place the dimmed stand-in is explained: a cell
   *  carries no hover text of its own, and until the reader hovers here the
   *  screen says nothing but "ASCII". */
  title: "Text column character set. A dimmed · is a byte with no character in this set.",
  /** Typing a character the chosen set has no byte for. The same shape as the
   *  text view's refusal, so a reader meets one sentence across the two views,
   *  and "character set" points at the chooser by the name it is under. */
  refused: (char: string, set: string): string =>
    `${quotedChar(char)} isn't in ${set}. Pick another character set to type it.`,
} as const;

/** The plain text view: the file read as the text it is. Everything here is a
 *  mark in the margin rather than a sentence, because the text is what the
 *  reader came for and the marks are the exceptions. */
export const TEXTVIEW = {
  /** The main view's button, beside Hex and Listing. */
  viewButton: "Text",
  regionLabel: "File as text",
  /** A line too long to draw across the screen; the rest of it is there, the
   *  view is not drawing it. */
  lineClipped: "…",
  /** The core stopped the line at its own limit: what follows is the same line
   *  carrying on. */
  lineCut: "line continues",
  /** Bytes on this line do not fit the encoding it is being read in. Named
   *  rather than "not this encoding", so the mark says what it means without
   *  the reader looking up at the chooser. Takes the encoding the file was
   *  settled as, never the chooser's own label. */
  lineLossy: (encoding: string): string => `not ${encoding}`,
  /** Bytes on this line cannot be read: a part of a joined stream that will
   *  not unpack, or bytes a dump does not have. They are drawn as `?`, and the
   *  whole reason is on hover over them and over this mark. Not "unreadable
   *  bytes", which beside `not UTF-8` reads as text the encoding cannot
   *  read. */
  lineUnreadable: (state: UnreadState): string =>
    ({ unknown: "unknown bytes", missing: "missing bytes", undecoded: "hex not decoded", packed: "unpacking failed", mixed: "unreadable bytes" })[state],
  /** Beside the encoding, when nothing in the file said which it was. */
  guessed: "guessed",
  /** Typing a character the encoding has no room for. The encoding is named
   *  because it may have been a guess, and this is where a wrong guess is
   *  found out, so the way to act on it is in the sentence. "to type it" keeps
   *  that conditional: a file that really is ASCII and a mistyped key need no
   *  encoding changed.
   *
   *  @see quotedChar for how the character itself is written. Every encoding
   *  offered here holds ASCII, so the quote character can never be the
   *  refused one. */
  refused: (char: string, encoding: string): string =>
    `${quotedChar(char)} isn't in ${encoding}. Pick another encoding to type it.`,
  /** The encoding chooser's first entry. "Auto-detect" rather than "from the
   *  file", which would claim the file said, and only a byte-order mark does. */
  encodingAuto: "Auto-detect",
  encodingLabel: "Encoding",
  /** Groups in the encoding chooser. Which family a code page belongs to is
   *  what a reader already knows about a file, so it is what the list is cut
   *  by. ASCII sits under Unicode because UTF-8 is a superset of it. */
  encodingUnicode: "Unicode",
  encodingWindows: "Windows and ISO",
  encodingDos: "DOS",
  /** The clipboard would not take it. */
  copyFailed: "Couldn't copy to the clipboard.",
  /** Some of the selection's bytes cannot be made. `why` is what the listing
   *  says of the part: `blocks[2].compressed unpacks to 65280 bytes, not the
   *  65281 the file says`. The same words the hex view's copy gives. */
  copyUnreadable: (why: string): string => `Couldn't copy: the selection includes unreadable bytes (${why}).`,
  /** What the file was read as, beside the chooser. */
  readAs: (encoding: string, guessed: boolean): string => (guessed ? `${encoding}, guessed` : encoding),
  /** Which line ending the file uses, beside the encoding. Counted over the
   *  whole of the file indexed so far rather than over the screen, so it does
   *  not change as the reader scrolls.
   *
   *  One kind is named on its own, because that is the whole answer. A file
   *  with more than one is the interesting case and says so, largest share
   *  first: a stray carriage return in a file of line feeds is what somebody
   *  opening a file in a hex editor is looking for. The shares are whole
   *  percentages and none of them is nought: a file said to be mixed and then
   *  shown as one ending at a hundred per cent contradicts itself, so a kind
   *  that is in the file at all is at least one per cent of it, and the
   *  largest gives up whatever that took. */
  lineEndings: (counts: { lf: number; cr: number; crlf: number }): string => {
    const kinds = [
      ["LF", counts.lf],
      ["CRLF", counts.crlf],
      ["CR", counts.cr],
    ] as const;
    const seen = kinds.filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]);
    const total = seen.reduce((n, [, k]) => n + k, 0);
    if (seen.length === 0 || total === 0) return "";
    const one = seen[0];
    if (seen.length === 1 || one === undefined) return one?.[0] ?? "";
    const rest = seen.slice(1).map(([name, n]) => [name, Math.max(1, Math.round((n / total) * 100))] as const);
    const top = Math.max(1, 100 - rest.reduce((n, [, share]) => n + share, 0));
    const parts = [`${one[0]} ${top}%`, ...rest.map(([name, share]) => `${name} ${share}%`)];
    return `Mixed: ${parts.join(", ")}`;
  },
} as const;

/** The offer to open the file a hex dump describes. */
export const DUMP = {
  heading: "This file is a hex dump",
  /** What was found, in one line. */
  summary: (tool: string, bytes: number): string =>
    `${tool === "" ? "A" : tool} dump of ${bytes.toLocaleString()} ${bytes === 1 ? "byte" : "bytes"}`,
  open: "Open those bytes",
  /** What to call the opened bytes when the dump did not name the file it
   *  dumped. Two tabs called the same thing is worse than a made-up name. */
  fallbackName: (file: string): string => {
    const cut = file.replace(/\.(txt|log|prn|asc|out|dump)$/i, "");
    return cut === file ? `${file} (bytes)` : cut;
  },
  /** Where the dump starts, when it is not the front of a file. The address
   *  is marked because it is read in a line of prose, beside a byte count
   *  that is not an address. */
  startsAt: (at: number): string => `from ${formatOffset(at * 8)}`,
  /** The tab's tooltip: where these bytes came from. */
  origin: (file: string, tool: string): string => `Decoded from the ${tool === "" ? "hex" : tool} dump in ${file}`,
  /** Stretches the dump did not describe. They read as zeros; where that
   *  belongs is the mark's own tooltip, not the row. */
  holes: (n: number): string => `${n.toLocaleString()} ${n === 1 ? "gap" : "gaps"} in the dump`,
  holesTitle: "Not in the dump; reads as zeros",
  /** Bytes the two spellings disagree about. The columns are named, since a
   *  bare "hex and text disagree" would read as this app's own two views. */
  conflicts: (n: number): string =>
    `hex and text columns disagree on ${n.toLocaleString()} ${n === 1 ? "byte" : "bytes"}`,
} as const;

/**
 * Where an HDF5 dataset with external storage has its values, after its shape in
 * the contents list, where another dataset has `contiguous`: `external file:
 * a.raw`, or `3 external files: a.raw, b.raw, …`. The second name is left out
 * when the two are too long for the column.
 */
export function externalFilesText(count: number, files: readonly string[]): string {
  if (count === 1) return `external file: ${files[0]}`;
  const two = files.slice(0, 2);
  const shown = two.join(", ").length > 40 ? two.slice(0, 1) : two;
  return `${count.toLocaleString()} external files: ${shown.join(", ")}${count > shown.length ? ", …" : ""}`;
}

/** Opening a folder, or several dropped items. A folder of plain files opens
 *  as a list to open them from, one at a time; a folder holding a dataset
 *  opens as that dataset. See `folderview.ts` and `folderzip.ts`. */
export const FOLDER = {
  /**
   * The welcome screen's hint under `Open a file`, with the way to open a
   * folder as a link at its end: `You can also drag a file or folder onto this
   * page, or [open a folder].` A file is the default and the button is the one
   * thing to press, so a folder is the rare extra, last; a link leading the
   * line under the button read as a second choice beside it. The drag names
   * folders too, so the link needs no tooltip to say they can be dragged.
   * `drag`, not `drop`: the hint is read before a drag starts. The overlay
   * shown mid-drag keeps `Drop to open`, since by then letting go is the one
   * thing left to do.
   */
  hintBefore: "You can also drag a file or folder onto this page, or ",
  open: "open a folder",
  hintAfter: ".",
  /** Reading a large folder's list of files, once that has taken a moment. */
  listing: (folder: string, count: number): string => `Listing ${folder}: ${count.toLocaleString()} files so far…`,
  /** A dataset's files read once for their CRC-32s before it opens. */
  reading: (folder: string, done: string, total: string): string => `Reading ${folder}: ${done} of ${total}…`,
  cancel: "Cancel",
  stopped: (folder: string): string => `Stopped opening ${folder}.`,
  empty: (folder: string): string => `The folder ${folder} is empty.`,
  /**
   * The browser gave no way to read what was dragged in. Any ZIP of the
   * folder reads, stored or deflated, so the way out is only to zip it. This
   * lands in the welcome status line or the toolbar, and the toolbar has no
   * folder link to point at.
   */
  unreadable: "Couldn't read the folder. Zip it and open the .zip instead.",
  files: (n: number): string => `${n.toLocaleString()} ${n === 1 ? "file" : "files"}`,
  /** The list's heading for several items dropped together, which have no
   *  folder name to go by. */
  dropped: (n: number): string => `${n.toLocaleString()} dropped files`,
  /** Under the list's heading: `4 files · 12.3 MB`. */
  sub: (files: string, size: string): string => `${files} · ${size}`,
  filterPlaceholder: "Filter by name",
  filterLabel: "Filter the files by name",
  filterNone: (text: string): string => `No files match "${text}".`,
  capped: (shown: number, n: number): string =>
    `Showing the first ${shown.toLocaleString()} of ${n.toLocaleString()} files. Type in the filter to narrow the list.`,
  /** The first row of a dataset's list, which opens every file as the one
   *  dataset again. */
  wholeDataset: "Whole dataset",
  /** The bar above the views while a file of a folder is open. */
  bar: (folder: string, files: string): string => `${folder} · ${files}`,
  barFiles: "Files",
  barPrev: (folder: string): string => `Previous file in ${folder}`,
  barNext: (folder: string): string => `Next file in ${folder}`,
  openedFile: (file: string, folder: string): string => `Opened ${file} from ${folder}.`,
  /** What reads a folder as one thing, by the template that read it. */
  kinds: { bp5: "ADIOS2 BP5 dataset", zarr: "Zarr store", omezarr: "OME-Zarr store", hdf5: "HDF5 file with external files" } as const,
  /**
   * A dataset's folder without a file the dataset reads, said once for the
   * whole folder as it opens: `The folder has no mmd.0.`, `The folder has no
   * mmd.0 and no data.0.` The bare fact, and not what it costs: that is said
   * where it bites, on each record whose formats are missing and each block
   * that has no values. `and no`, since `no mmd.0 or data.0` reads as
   * neither or as one of the two.
   */
  missing: (files: readonly string[]): string => `The folder has no ${files.join(" and no ")}.`,
  /** `Opened steps.bp5 as an ADIOS2 BP5 dataset: 4 files, 40 MB.` */
  openedDataset: (folder: string, kind: string, files: string, size: string, missing: readonly string[]): string => {
    const opened = `Opened ${folder} as ${/^([AEIOU]|HDF)/.test(kind) ? "an" : "a"} ${kind}: ${files}, ${size}.`;
    return missing.length === 0 ? opened : `${opened} ${FOLDER.missing(missing)}`;
  },
  /** Only the first dataset in a folder of several is read. */
  severalDatasets: (n: number, folder: string, read: string, rest: string): string =>
    `${n} datasets in ${folder}: ${read} is read; ${rest} is listed as files only. Open ${rest} on its own to read it.`,
  /** The dataset tab's tooltip. */
  datasetOrigin: (kind: string, files: string, folder: string): string =>
    `${kind}: the ${files} of the folder ${folder}, read together. Save as writes them as one ZIP.`,
} as const;

/**
 * Save as, for a file opened from a folder and for a dataset read from one:
 * the one place a ZIP of the folder, and its CRC-32s, are asked about.
 */
export const SAVE_AS = {
  title: "Save as",
  thisFile: (file: string, size: string): string => `This file: ${file} (${size})`,
  wholeFolder: (zip: string, files: string, size: string): string =>
    `The whole folder as one ZIP: ${zip} (${files}, ${size}, stored without compression)`,
  /** Under the whole-folder choice, when the open file has edits: the ZIP
   *  takes the edited file, not the one on disk. */
  withEdits: (file: string): string => `Includes your unsaved edits to ${file}.`,
  /** A dataset has only the ZIP to save, so it is a statement, not a choice. */
  datasetOnly: (zip: string, files: string, size: string): string =>
    `${zip} (${files}, ${size}, stored without compression).`,
  /** Beside a spinner, while the CRC-32s a dataset's ZIP is written with are
   *  still being read. Saving waits for them. */
  calculating: (done: string, total: string): string => `Calculating checksums (${done} of ${total})…`,
  ok: "Save…",
  cancel: "Cancel",
  /** The toolbar button's tooltip while a file of a folder is open. */
  buttonTitle: "Save this file or the whole folder (Ctrl+S)",
  progress: (zip: string, done: string, total: string): string => `Saving ${zip}: checksums ${done} of ${total}…`,
  done: (zip: string, size: string): string => `Saved ${zip} (${size}).`,
} as const;

/**
 * The CRC-32 fields of a dataset read from a folder too large to sum before it
 * opened: 0 in the document, the sums taken in the background, and Save as
 * always writing them. See `sumjob.ts`.
 *
 * Shown in the checksum step's result slot, where `Valid` or `Mismatch`
 * would be, and for the central directory's copy, which has no Integrity
 * section, under the value. None of them is a verdict: `Mismatch` means damage,
 * and a field that holds a number other than 0 is checked like any other.
 */
export const ARCHIVE_SUMS = {
  /** Not started: the sums wait for the page to be idle. */
  onSave: "Computed on save.",
  calculateNow: "Calculate now",
  /** Beside a spinner. */
  calculating: "Calculating CRC-32…",
  /** The sum is known and the field still holds 0. */
  placeholder: "Placeholder checksum (0).",
  /** Writes the sum into the field as an ordinary, undoable edit. */
  updateTo: (crc: string): string => `Update to: ${crc}`,
  /** The file's bytes were edited, so a sum of them as they were on disk is
   *  no longer theirs and is not offered. */
  outdated: "Outdated",
} as const;

/** The row above the views when one file of a BP5 dataset is opened by
 *  itself, which reads less than it would with the rest of its folder. */
export const DATASET_MEMBER = {
  heading: "One file of an ADIOS2 BP5 dataset",
  /** What this file needs the others for, by template. */
  facts: {
    adiosbp5md: "Its FFS records stay bytes: the formats they are written in are in mmd.0.",
    adiosbp5idx: "Its steps point into md.0 and data.N.",
    adiosbp5mmd: "These formats describe the records in md.0.",
  } as Record<string, string>,
  open: "Open the folder…",
  openTitle: "Pick the folder this file is in; it opens as the whole dataset.",
  /** A file lifted out of a dataset, which reads in the dataset and not here. */
  lifted: (dataset: string): string => `Opened on its own from the dataset ${dataset}. The dataset's records are read in the ${dataset} tab.`,
  /** `file` is the file that is open, or the one that goes with it, and
   *  `pick` is the sentence saying which folder to pick instead. */
  wrongFolder: (folder: string, file: string, pick: string): string => `File not found in the folder "${folder}": ${file}. ${pick}`,
  pick: "Pick the folder that has the whole dataset.",
} as const;

/** The same row over a LOFAR `_bf.raw` file opened by itself, which is told by
 *  its name: the file has no header. The button is `DATASET_MEMBER.open`. */
export const LOFAR_RAW = {
  heading: "Raw samples of a LOFAR beamformed observation",
  /** `h5` is the name of the HDF5 file that describes the samples. */
  fact: (h5: string): string => `This file contains only samples. Their number type and array shape are in ${h5}.`,
  openTitle: "Pick the folder that has this file and its .h5 file; they open together as one HDF5 file.",
  pick: "Pick the folder that has both the .h5 file and the .raw file.",
} as const;

/** File names in a sentence: up to three, or the first two and a count. */
function fileList(files: readonly string[]): string {
  if (files.length > 3) return `${files[0]}, ${files[1]} and ${(files.length - 2).toLocaleString()} more`;
  return files.length === 1 ? files[0]! : `${files.slice(0, -1).join(", ")} and ${files[files.length - 1]}`;
}

/** The same row over an HDF5 file opened by itself, when some of its datasets
 *  have their values in other files. The names are as the HDF5 file spells
 *  them. The button is `DATASET_MEMBER.open`, and is for external files. */
export const HDF5_ELSEWHERE = {
  heading: "Values stored in other files are not shown",
  /** `1 dataset has its values in the external file a.raw.` */
  external: (datasets: number, files: readonly string[]): string => {
    const whose = datasets === 1 ? "1 dataset has its values" : `${datasets.toLocaleString()} datasets have their values`;
    return `${whose} in ${files.length === 1 ? "the external file" : `${files.length.toLocaleString()} external files:`} ${fileList(files)}.`;
  },
  /** A virtual dataset is made of datasets in other HDF5 files, its source
   *  files. `%b` in a name stands for the number of the file, so how many
   *  files such a name means is not known. */
  virtual: (datasets: number, files: readonly string[]): string => {
    const what = datasets === 1 ? "the virtual dataset from its" : `the ${datasets.toLocaleString()} virtual datasets from their`;
    const pattern = files.some((name) => name.includes("%b"));
    const from = pattern ? "source files:" : files.length === 1 ? "source file," : `${files.length.toLocaleString()} source files:`;
    return `Qubero can't assemble ${what} ${from} ${fileList(files)}.`;
  },
  openTitle: (files: number): string =>
    `Pick the folder that has this .h5 file and its external ${files === 1 ? "file" : "files"}; they open together as one HDF5 file.`,
  pick: (files: number): string => `Pick the folder that has both the .h5 file and its external ${files === 1 ? "file" : "files"}.`,
} as const;

/** The page is an older build than the site now serves, and is about to reload
 *  itself once. Names the page as the thing out of date: the file and the
 *  reader did nothing wrong, and the browser's cache is nobody's business
 *  here. */
export const PAGE_OUT_OF_DATE = "This page is out of date. Reloading\u2026";

/** The one reload is spent and loading still failed, so a stale page is ruled
 *  out. Says only what is known and the two things that can help; no support
 *  address or status page is named because neither exists. Ctrl and not Cmd
 *  for the same reason every other shortcut here says Ctrl: the buttons do. */
export const EDITOR_WONT_LOAD =
  "Couldn't load the editor, even after reloading. Try a hard refresh (Ctrl+Shift+R). If that doesn't help, this browser may not support WebAssembly.";

export const NO_MATCH = "No match.";
export const WRAPPED_ON = "Wrapped to the start of the file.";
export const WRAPPED_BACK = "Wrapped to the end of the file.";
export const COUNTING = (n: number): string => `${n.toLocaleString()} matches so far…`;
export const COUNT_STOPPED = (n: number): string => `Stopped at ${n.toLocaleString()} matches.`;
export const COUNTED = (n: number): string => (n === 1 ? "1 match." : `${n.toLocaleString()} matches.`);
export const REPLACED = (n: number): string => (n === 1 ? "Replaced 1 match." : `Replaced ${n.toLocaleString()} matches.`);
export const BAD_REPLACEMENT = "Replacement is hex too: pairs of digits, like 00 ff";

/**
 * What each group of rows decided, where several roles sit under one property.
 * One noun each: the property above them has already supplied the subject and
 * the verb, so a heading repeated down one narrow panel says the one word that
 * is not already on screen.
 *
 * `Bit width` is the exception. Beside `Length` a bare `Width` reads as a
 * synonym of it, and the unit is the entire difference between the two
 * questions: a run of grid values is as long as the count says, and each value
 * in it is as wide as the packing said.
 */
export const ROLE_GROUP: Readonly<Record<string, string>> = {
  position: "Position",
  length: "Length",
  width: "Bit width",
  count: "Count",
  type: "Type",
  value: "Value",
  name: "Name",
  // Whether the field is there at all. Kept apart from `Type` for the diagram,
  // where `Type` is already the arrow from a field to the box of the type it is
  // read as: an arrow saying `type` from a flag to an optional field would read
  // as that flag naming the type.
  condition: "Condition",
  // Only the diagram draws one: a resolved field has taken its case already, so
  // no panel over a file ever has one to show. The word names what the arrow
  // says, which is that this value of the switch picks that shape.
  case: "Case",
};

/** The same words on an arrow over the hex grid. The core writes the role as
 *  one lower-case word; the arrow says what the panel beside it says. */
export function roleLabel(role: string): string {
  return ROLE_GROUP[role] ?? role;
}

/** The one label for all the arrows that end on one row of the diagram:
 *  `length, condition`. Each word once, in the order of `ROLE_GROUP`, so that
 *  two rows with the same words have them the same way round. */
export function roleWords(roles: Iterable<string>): string {
  const order = Object.keys(ROLE_GROUP);
  return [...new Set(roles)]
    .sort((a, b) => order.indexOf(a) - order.indexOf(b))
    .map((r) => roleLabel(r).toLowerCase())
    .join(", ");
}

/**
 * What one clause is allowed to name. Every field is optional because the
 * panel supplies what it can read: a run whose parent will not resolve has no
 * name to put in the sentence, and the clause has to hold without it.
 */
export type HowContext = {
  /** The one field the answer names, as the reader would name it (`len`,
   *  `tensors[3].offset`), when there is exactly one. */
  readonly field?: string;
  /** How many fields the expression reads, when it is not exactly one. */
  readonly fields?: number;
  /** What the field sits in, by name. For a stream field, the compressed run. */
  readonly parent?: string;
  /** Its index in that parent, zero-based, as the core labels `tensors[3]`. */
  readonly index?: number;
  /** What the parent calls its children (`childWord`): `field`, `tensor`, `item`. */
  readonly child?: string;
};

/** The clause every row that reads the file shares. One field is named; more
 *  than one are counted, because two dotted paths do not fit the line and the
 *  expansion lists them anyway; none at all is still an expression, and the
 *  expansion shows it. */
function fromFields(c: HowContext): string {
  if (c.field !== undefined) return `from ${c.field}`;
  if (c.fields !== undefined && c.fields > 1) return `from ${c.fields.toLocaleString()} fields`;
  return "from an expression";
}

/**
 * The properties list: for the field at the cursor, where it is, how long it
 * is, and how each of those was settled.
 *
 * Every clause here is the second, muted line under a fact the panel has
 * already printed: `Position 0x40`, and under it `after machine`. So a clause
 * never repeats the number and never says "this field"; the row supplies
 * both. What it adds is the one thing the number cannot say, which is whether
 * the file decided it or the template did, and through which field.
 *
 * The two tables are keyed by the words the core sends in `Shape` and typed
 * against them, so a case the core grows is a compile error here rather than
 * a silent blank in the panel. `unknown` is an empty string on purpose: the
 * core says it when it does not know, and a clause invented to fill the line
 * would print in the same place and the same voice as the ones it does know.
 * The panel prints nothing for it, and draws no triangle.
 *
 * `from {field}` is the one pattern shared across the rows. A reader learns
 * it once on Position and reads it at a glance on Length, Count, Type and
 * Name; five verbs would be five things to learn.
 */
export const PROPERTIES = {
  /** The hover on the Position row's address, which is a link to the field's
   *  first byte. Names the hex view's keys that do the same. */
  goToStart: "Go to the start of this field (Alt+↑). Alt+↓ goes to the next field.",
  /**
   * The section heading. What every inspector calls the list of a selected
   * thing's attributes, from DevTools to Blender, so it costs nothing to
   * learn. "Layout" was the runner-up and lost on Type, Name and Read by,
   * which are not layout. "Depends on", which this replaces, named the edges;
   * these rows are about the field.
   */
  title: "Properties",

  /**
   * The label column. One noun each, and the same nouns the arrows over the
   * hex grid use (`ROLE_GROUP`), so a row and an arrow about the same thing
   * say the same word.
   *
   * Two differ. `Formula`: the editor above is already headed `Value`, so the
   * row for a value worked out from other fields cannot be, and what its fact
   * column holds is the expression, so the label says that. `Read by` rather
   * than `Used by`: the other field's expression reads this one's value, and
   * "read" says exactly that without suggesting the field is consumed. Not
   * `Referenced by`: too long for the column, and a pointer references a
   * field too, which is the `Points to` row.
   */
  row: {
    position: "Position",
    length: "Length",
    type: "Type",
    count: "Count",
    formula: "Formula",
    name: "Name",
    pointsTo: "Points to",
    readBy: "Read by",
  },

  /**
   * The row for a field whose bytes the file has twice: a card's SAK, which a
   * Proxmark3 dump has in `Card.SAK` and in block 0 of the tag's memory.
   *
   *   In the JSON     09 · differs
   *   Card.SAK
   *
   * The label says where the other value is, and the value comes first with
   * the result after it. The result is the same two words whichever field the
   * reader is on, since neither value is the right one.
   *
   * `In tag memory` rather than `In memory`, which a programmer reads as RAM.
   * Not `Copies`: that is the label of what an LZ77 match does.
   */
  copy: {
    label: (inJson: boolean): string => (inJson ? "In the JSON" : "In tag memory"),
    result: { same: "same", differs: "differs", differs_as_usual: "usual difference", not_compared: "not compared" } as const,
    /** On a JSON value that is in the memory in pieces, which of its bytes
     *  this piece is compared with: `69 · same as decoded byte 4 of this
     *  string`, or `69 · differs: decoded byte 4 of this string is 70`. The value is the
     *  memory's, as the label says, and the reader is on the string. */
    resultOfPart: (state: "same" | "differs", part: string, value: string | undefined): string => {
      // `byte 4 of 4`, whose total is the length of the string in view.
      // "decoded", since byte 4 of the text is another one.
      const which = `decoded ${part.replace(/ of \d+$/, "")}`;
      if (state === "same") return `same as ${which} of this string`;
      return value === undefined ? `differs from ${which} of this string` : `differs: ${which} of this string ${part.startsWith("bytes") ? "are" : "is"} ${value}`;
    },
    /** On a structure of the memory, whose own bytes the panel shows only as
     *  the values of its fields: `ff 07 81 · differs from ff 07 80 here`. */
    differsFrom: (own: string): string => `differs from ${own} here`,
    /** The line under it, which is the link: the field, and which of its bytes
     *  when not all of them are in the other. */
    field: (name: string, part: string | undefined): string => (part === undefined ? name : `${name}, ${part}`),
    /** The same link's hover. */
    goTo: (name: string, tab: string): string => `Go to ${name} in the ${tab} tab`,
    /** For the same link in the tab it leads to a field of. */
    goToHere: (name: string): string => `Go to ${name}`,
  },

  /**
   * How the field came to be where it is, keyed by `Shape.placed`.
   *
   * `after machine` says only that: the field starts where the one before it
   * ended. How long that one was is that field's own Length row, and nothing
   * here claims to have read it. `index 3 in tensors` rather than "element 3":
   * the breadcrumb two inches up calls the same element `tensors[3]`, and
   * "index" is the word programmers read zero-based. `linked from` covers both
   * ends of a chain: for the head, the named field is a pointer in a header
   * and not a previous element, so nothing here may say "the element before
   * it". With no field to name, the chain clause says what the field is, an
   * element of a linked list, which is true of the head and of every link
   * after it; "linked from another field" named nothing and read as a clue.
   * `where offsets[3] points` is the plain reading of a pointer table entry,
   * and the reciprocal of the `Points to` row on that entry. The stream case
   * keeps "unpacked", the word every other string uses for it. The element
   * fallback without an index cannot fire, since the panel always passes one;
   * it says "its parent" like the other fallbacks and not "a run", which is
   * this app's word for a repeat and not the reader's.
   */
  placed: {
    root: (): string => "the whole file",
    /** `first field of header`, and `first code of dynamic block` for the
     *  codes of a compressed block, where the reader's word for one of them is
     *  not "field" and the thing they are first of is the block rather than
     *  the run that holds them. The child word comes from what the parent
     *  calls its children, as it does on the Length row's `total length of its
     *  fields`, so one vocabulary answers both. */
    first: (c: HowContext): string => `first ${c.child ?? "field"} of ${c.parent ?? "its parent"}`,
    follows: (c: HowContext): string => (c.field === undefined ? "after the previous field" : `after ${c.field}`),
    element: (c: HowContext): string =>
      c.index === undefined ? `an element of ${c.parent ?? "its parent"}` : `index ${c.index.toLocaleString()} in ${c.parent ?? "its parent"}`,
    pointer: (c: HowContext): string => (c.field === undefined ? "where an offset table points" : `where ${c.field} points`),
    chain: (c: HowContext): string => (c.field === undefined ? "an element of a linked list" : `linked from ${c.field}`),
    /**
     * An element of a list whose every element was placed by a descriptor of
     * its own: a FITS heap array by the count and offset in some row's cell.
     * The same shape as `pointer`, so it reads at a glance once that one is
     * known, with the role noun in front, since the label is a path into the
     * table (`rows[3].col1[0]`) and on its own reads as a field like any
     * other. "Descriptor" is the one word for such a record everywhere it
     * appears: the type column's `descriptors → u8[]` and the formula rows'
     * `descriptor.count`. The panel names the descriptor itself, the first of
     * the fields the core names, rather than counting them.
     */
    gathered: (c: HowContext): string => (c.field === undefined ? "where a descriptor points" : `where descriptor ${c.field} points`),
    /**
     * A field of a union: one stretch of bytes with several readings laid over
     * it, so every field of it starts at the same place. The same shape as
     * `first`, down to taking the parent's own word for its children, since it
     * is answering the same question about the same kind of parent.
     *
     * It says what is true rather than naming the construct. "union member"
     * would be shorter and is the word a C programmer would reach for, but not
     * every structure marked this way came from a `union`, and a row claiming
     * one where the file never said so is a claim the reader cannot check.
     */
    overlap: (c: HowContext): string => `same start as every ${c.child ?? "field"} of ${c.parent ?? "its parent"}`,
    address: fromFields,
    /**
     * A step of a decoder's trace, which is now the fallback rather than the
     * answer: a block's own header field, a row of its code tables, and the
     * run of codes itself. The steps of a trace tile, so each of these
     * genuinely begins where the step before it ended, and that is worth
     * saying.
     *
     * `where the decoder read it`, which this replaces, answered by appealing
     * to the decoder rather than to the file. It was true and it was the end
     * of the reader's line of enquiry: there is nothing to go and look at in
     * an answer whose subject is a program. What the codes themselves say now
     * is `after literal 'Z'`, naming the step in front, and this says the same
     * thing where there is no name to give.
     */
    trace: (): string => "after the previous step",
    stream: (c: HowContext): string => (c.parent === undefined ? "start of the unpacked stream" : `start of unpacked ${c.parent}`),
    /** The front of a stream joined from several runs: a PDB stream's pages, a
     *  BAM's BGZF blocks. The same shape as `stream`, on the one word the type
     *  column (`joined → Bam`) and the `+` of every address inside also use,
     *  so the reader meets one word for the one operation. */
    stitched: (c: HowContext): string => (c.parent === undefined ? "start of the joined stream" : `start of joined ${c.parent}`),
    unknown: (): string => "",
  } satisfies Record<Shape["placed"], (c: HowContext) => string>,

  /**
   * How long it turned out to be, keyed by `Shape.sized`.
   *
   * Each clause says what settled the length, plainly, and none is a hint
   * for the reader to work out. Two used to be: `fixed by the type` named
   * the wrong thing once the core told `type` from `fixed`, and `ends after
   * its last field` described a struct ending, which every struct does, and
   * left it to the reader to infer that the fields inside had set the length.
   *
   * `fixed by the format` says whose decision it was, which is the question
   * the row answers and the one the number cannot settle: a FITS card is 80
   * bytes because the format says so, and `Card` above it does not say 80.
   * "Fixed size" describes the field and skips the question; "always this
   * length" cannot say whether it means this file or every file. "Format"
   * rather than "template": the format is what fixed the 80 and the template
   * only writes it down, and "format" is a word the reader had before they
   * opened this app.
   * `total length of its fields`, not "sum of its fields", which reads as
   * adding the values up. `element count from e_phnum`, not "counted by
   * e_phnum": a field is not an actor, and "element count" says what was
   * taken from it. `no bytes of its own` sits under a fact of `0 bytes`, so
   * the zero reads as a kind of field and not as a measurement that failed;
   * "not stored in the file" would be false for a pointer holder, whose
   * bytes are all at the target.
   */
  sized: {
    /** Nothing. The length row already reads `8 bytes` and the type row above
     *  it already reads `u64 le`, so a clause saying the second explains the
     *  first is a line the reader has to read to find out it says nothing. */
    type: (): string => "",
    /** A width the format chose and nothing in the file could have chosen
     *  otherwise. Not a code of a deflate fixed-Huffman block, which is that
     *  answer too and has a better one: `DECODED.rfcFixed` names the run of
     *  RFC 1951's own table the symbol falls in, which a reader can check.
     *  This stands for everything else, where the format has one width and
     *  there is no range to give. */
    fixed: (): string => "fixed by the format",
    expression: fromFields,
    terminated: (): string => "ends at a terminator",
    remaining: (c: HowContext): string => `rest of ${c.parent ?? "its parent"}`,
    children: (c: HowContext): string => `total length of its ${plural(c.child ?? "field")}`,
    /** A list of places rather than a stretch of bytes: the elements are
     *  wherever the offsets said, and the number is measured to the end of the
     *  structure the list was declared in, because that is as far as they can
     *  be. The elements come first because the line wraps at this width, and
     *  "to the end of header" on a line of its own is the misreading this
     *  case exists to prevent: a reader going into the header for a block
     *  that is not there. */
    scattered: (c: HowContext): string => `elements where its offsets point; measured to the end of ${c.parent ?? "its parent"}`,
    /** Named where one field holds the count; counted where an expression
     *  reads more than one, since the expansion lists them. With neither the
     *  count is a literal or a bare expression, and the core does not say
     *  which, so the clause can only say the length follows from the count. */
    count: (c: HowContext): string => {
      if (c.field !== undefined) return `element count from ${c.field}`;
      if (c.fields !== undefined && c.fields > 1) return `element count from ${c.fields.toLocaleString()} fields`;
      return "from its element count";
    },
    /** The varint, the instruction and the JSON scalar alike: each was
     *  measured by decoding it, and none holds a length. Not "self-delimiting",
     *  which is the varint's word and not the instruction's, and not "its own
     *  bytes mark the end", which made the bytes the actor and read as a
     *  riddle. */
    encoded: (): string => "decoded from its own bytes",
    /** "Measured" rather than "set": the decoder found out how many bits it
     *  took, it did not choose. Nothing with "read" in it, because the row two
     *  lines down is labelled `Read by`. */
    trace: (): string => "measured by the decoder",
    /**
     * A code-length table written in this file settled the width: a literal is
     * nine bits because this block's own table gave symbol 77 a nine-bit code,
     * and the same byte in the next block is very likely a different width.
     *
     * The opposite answer to `fixed` above, and the reason the two are told
     * apart: both come out as a literal number of bits, and "fixed by the
     * format" over a dynamic block's code would be false about the one thing
     * the reader is looking at. The row it names is a row of the block's own
     * table, with the name the listing gives it, so the clause leads to the
     * bits that decided the width. Without a name to give, the table is still
     * the answer and the block still holds it.
     */
    table: (c: HowContext): string => (c.field === undefined ? "from this block's code lengths" : `from ${c.field}`),
    nothing: (): string => "no bytes of its own",
    unknown: (): string => "",
  } satisfies Record<Shape["sized"], (c: HowContext) => string>,

  /**
   * The Length clause for a match, which is the one place `sized.encoded` had
   * to be overruled rather than reworded.
   *
   * The core reports `Encoded` for a match, and correctly: how far it runs is
   * settled by decoding it, exactly as it is for a varint. But `decoded from
   * its own bytes` is written for a varint, and a match has no bytes of its
   * own: it is four runs of bits with no boundary between them, spread across
   * whichever bytes they fall in. Rewording that clause to cover both would
   * have made it vaguer for the varints, which are nearly all of its uses, so
   * this is a case of its own and the table above keeps its one entry per
   * word the core sends.
   *
   * What it says is what the number is a total of, in the words of the two
   * rows above it: `11-bit code, no extra bits` and `1-bit code, no extra
   * bits` are the parts, and this row is their sum. `each code says how many
   * extra bits follow it`, which this replaces, described the mechanism and
   * left the reader to work out that the mechanism was the answer to "why
   * 12". "Total length" rather than "total", for the reason `total length of
   * its fields` gives: a total of two codes reads as adding their values, and
   * the `width` clause two rows up already does arithmetic on values. Not
   * "width", which `Bit width` has taken for the packing width of a run's
   * values. "Its two codes" rather than "each code": it counts the rows to
   * add without renaming them, and pins both, so "total length" cannot be
   * read as the total of the length code alone.
   */
  sizedMatch: (): string => "total length of its two codes and their extra bits",

  /** A switch picked the type. The value is the case that matched, and it is
   *  the half the reader checks: `from chunk_type` alone would send them to
   *  the field to find out which case this was. Without a value to show, which
   *  is what a table read out of a decoder's block has, the field alone. */
  typeFrom: (field: string, value: string): string => (value === "" ? `from ${field}` : `from ${field} = ${value}`),

  /** Over the list of structures round the field, each with the field's
   *  offset inside it: `section_headers[3]  @+0x14`, nearest first. "Offset"
   *  because that is what `@+0x14` is; "within" because the rows are the
   *  things it is within. */
  within: "Offset within",

  /** The same words on the `+` of one of those offsets, naming the structure
   *  it counts from. The name is already three characters to its right, so
   *  this is the least necessary of the two `+` hovers; it is here because a
   *  mark that explains itself in one place and not in the other is a mark the
   *  reader cannot trust. See `DECODED_PLUS_TITLE`. */
  withinPlusTitle: (name: string): string => `Offset within ${name}`,
  withinAt: (name: string, at: string): string => `${at} in ${name}`,

  /**
   * The control under the rows that opens the same rows for each structure
   * the field sits inside. Counts structures, not levels: "3 more levels up"
   * is a direction and says nothing about what it opens, while an enclosing
   * structure is a thing the reader can name and click. `n` is how many of
   * them have anything to say; a struct the template placed and sized
   * outright has no rows and is not counted.
   */
  enclosing: (n: number): string => countText(n, "enclosing structure"),

  /**
   * The Read by row: fields elsewhere whose length, count, position, type,
   * bit width or name reads this field's value.
   *
   * One answer, and only where it is worth a row. `none` is shown only where
   * it is a finding: on a field the template calls machinery, where a length
   * that settles no length is worth knowing about. Everywhere else a row
   * saying nothing reads this field is left off, because nearly every field
   * is read by nothing and a row that always says the same thing is a row
   * nobody reads.
   *
   * Three strings stood here and are gone. `not searched` said only that the
   * panel had declined to answer, on field after field. `searched only in
   * {parent}` and `{parent} has 12,000 fields, search limit 400` explained a
   * half-finished search, which is the thing not worth doing: the partial
   * walk costs what the whole one costs, and what it finds cannot be told
   * from the whole answer once it is a list of names on screen. So the search
   * is over the file or it does not run, and a search that does not run
   * leaves no row.
   */
  /**
   * The clause under the Points to row: which field is read at that address,
   * and what it says there.
   *
   * The address is the row's own answer and is a place to go. The clause is
   * what saves the going: `values · 2003:07:19 13:30:49` says the four bytes
   * under the cursor are where a date is kept, which is the question a reader
   * who has stopped on a pointer is asking. The separator is the one the
   * annotation column uses between a name and what it holds, so the row and
   * the chip over the same bytes read the same way.
   */
  pointsTo: {
    target: (field: string, value: string): string => (value === "" ? field : `${field} · ${value}`),
  },

  /**
   * The second clause under Position, for a field written in one place and
   * read in another: a TIFF entry's date is written as four bytes in the entry
   * and the date itself is at the far end of them.
   *
   * The row's own answer is where the field is written, which is where the
   * cursor is, so the address here is the other one and has to say which it
   * is. `read at` rather than "value at" or "points to": Points to is the row
   * a pointer gets, and this is not the pointer. It is the field the pointer
   * placed, and what happened to it is that its bytes were read there.
   */
  readAt: (at: string): string => `read at ${at}`,

  readBy: {
    found: (n: number): string => (n === 0 ? "none" : countText(n, "field")),
    /** The collapsed answer where one field reads this one: which field, and
     *  what it took from it. A bare `1 field` makes the reader open the row to
     *  learn a name that fits on it. */
    one: (name: string, role: string): string => `${name} (${roleLabel(role).toLowerCase()})`,
    /** One row of the expansion, before the field's name, which is a link:
     *  `length of` data. A phrase rather than a column of role words, because
     *  under this heading a bare `Length` reads as this field's length, and
     *  it is the other field's. */
    what: (role: string): string => `${roleLabel(role).toLowerCase()} of`,
  },
} as const;

/**
 * The switch over the properties list that also shows how the file stores a
 * name, where an encoding's own lists and entries make that differ.
 *
 * A Parquet footer is Thrift, which keeps a struct as a list of (id, value)
 * entries, so the field Parquet calls `meta_data.data_page_offset` is stored at
 * `fields[id = 3].value.fields[7].value`. The list shows the first and keeps
 * the second behind this switch. `Full paths` would read as absolute paths,
 * and `Encoding steps` as the steps of encoding a value.
 */
export const STORED_PATHS = {
  toggle: "Paths as stored",
  title: "Also show, under each name, the field's path as the file stores it: the full path through the encoding's own lists, entries and values. Under each formula, show it as it is written in the template.",
  /** Before the stored path, on a muted line under the name it spells out. */
  storedAs: "stored as",
  /** The same where the row does not start with the name, so the line says
   *  whose path it is: an offset can be stored at a path too. */
  subjectStoredAs: (name: string): string => `${name} stored as`,
  /** Before the expression as the template has it, under a formula written
   *  with the short names. Not `stored as`: the expression is not in the file. */
  inTemplate: "written in the template as",
} as const;

/** The arrows over the hex grid, and the graph view. Both show what the
 *  properties list shows, so the words for it are here rather than in either
 *  view, and neither can drift from the other. */
export const LINKS = {
  button: "Dependencies",
  title: "Draw arrows from the fields the field at the cursor depends on, and outline the structure it is in",
  /** One line of a field chip's tooltip in the hex view: a field that decided
   *  this one's length, count, type or position. `role` is `roleLabel`'s word
   *  and `at` the deciding field's address, null when it is not in the file. */
  origin: (role: string, name: string, value: string, at: string | null): string =>
    `${role} from ${name}${value === "" ? "" : ` = ${value}`}${at === null ? "" : `, at ${at}`}`,
  /**
   * A dependency the overlay could not draw because the field it leaves from
   * is not on screen.
   *
   * The field is named rather than counted: an arrow that is missing because
   * its far end is a thousand rows away looks exactly like no dependency at
   * all, and the name is what lets the reader go and find it. Past three the
   * line would not fit, so the rest are counted.
   */
  offScreen: (fields: readonly { name: string; at: string; above: boolean }[]): string => {
    const first = fields[0];
    if (first === undefined) return "";
    if (fields.length === 1) {
      return `Depends on ${first.name} at ${first.at}, off screen ${first.above ? "above" : "below"}.`;
    }
    const named = fields.slice(0, 3).map((f) => `${f.name} at ${f.at}`);
    const rest = fields.length - named.length;
    const list = rest > 0 ? `${named.join(", ")}, and ${rest.toLocaleString()} more` : named.join(", ");
    return `Depends on ${fields.length.toLocaleString()} fields off screen: ${list}.`;
  },
};

/** The graph view. */
export const GRAPH = {
  button: "Graph",
  /** Kept on screen rather than shown once. A note about a slow layout that
   *  has already gone by the time the layout is slow is no warning at all. */
  experimental: "Experimental. Laying out a large file may be slow, or may not finish. Double-click a field to go to its bytes.",
  /**
   * More fields under the cursor than the view will lay out.
   *
   * The verdict first, because it is what a skim has to catch, then the
   * numbers as the evidence for it, then the one thing to do and where to do
   * it. Contents is named because it is the panel that is on screen in every
   * view and reaches inside a part; "put the cursor somewhere" tells a reader
   * looking at a graph nothing about how.
   *
   * Never "the first N": the walk is breadth-first, so the fields shown are
   * the top of the structure and not a prefix of the file.
   *
   * `root` is null when the graph covers the whole file.
   */
  omitted: (shown: number, total: number, root: string | null): string => {
    const where = root === null ? "this file" : root;
    return (
      `Too many fields in ${where} to draw: ${shown.toLocaleString()} of ${total.toLocaleString()} shown. ` +
      `Click a smaller part under Contents to graph just that part.`
    );
  },
  /** Over the sliders. Each label finishes the sentence this starts: pull
   *  together the fields that are of the same type, and so on. */
  forcesHeading: "Pull together",
  force: {
    depends: "Dependencies",
    kind: "Same type",
    near: "Near in the file",
    sibling: "Same parent",
  },
  /**
   * A structure's plain fields, counted instead of drawn.
   *
   * A field that no arrow touches is the same shape as every other field that
   * no arrow touches, so a dozen of them drawn round their parent is a
   * starburst that says one thing twelve times. Counted, the picture is the
   * connections, with the rest noted beside them.
   */
  folded: (n: number): string => countText(n, "plain field"),
  /** The boundary drawn round the fields of one type. The count is the fact
   *  the eye cannot get from the shape once a group holds more than a handful,
   *  and it is what lets two groups be compared at a glance. */
  hull: (kind: string, n: number): string => `${kind} \u00b7 ${countText(n, "field")}`,
};

/**
 * The diagram view: the format as boxes and arrows.
 *
 * Every other view is about this file. This one is about the format the file
 * was opened with, so its words say "the format" and never "the file", and
 * nothing in it is a measurement of anything on disk.
 *
 * Plain and short on purpose; the wording is the coordinator's to settle.
 */
export const DIAGRAM = {
  /** The main view's button, beside Hex, Listing, Text and Strings. */
  button: "Diagram",
  regionLabel: "The format as boxes and arrows",
  /** Under the title, once, so a reader knows what they are looking at before
   *  they look for their file in it. */
  about: (format: string): string => `${format} file structure`,
  /** Between the line above and what it says was left out of the drawing. */
  noteJoin: " · ",
  noTemplate: "No format chosen. Pick one above to draw its structure.",
  /** Over an empty board while a new drawing is built and laid out, which
   *  takes seconds for a format of a few hundred types. */
  drawing: "Drawing the diagram…",
  /** Over the empty board for a format read as one value, such as JSON or a
   *  pickle read as the object it builds: what the file holds decides its
   *  structure, so the format has no boxes to draw. */
  nothingToDraw: (format: string): string => `${format} has no fixed layout of fields to draw. This file's fields are in the Listing.`,
  /** The title of a strip that stands for several types with the same
   *  fields, such as NumPy's 26 datetime64 and timedelta64 units. The first
   *  name leads, so a reader looking for it finds it; the hover lists all. */
  alikeTitle: (names: readonly string[]): string =>
    names.length === 2 ? `${names[0]} and ${names[1]}` : `${names[0]} and ${names.length - 1} more types`,
  alikeHover: (names: readonly string[]): string =>
    `These ${names.length} types have the same fields, so one strip shows ${names.length === 2 ? "both" : `all ${names.length}`}:\n${names.join(", ")}`,
  /**
   * Types the picture leaves out.
   *
   * The count and nothing else, because the reasons differ per type and the
   * line cannot carry them: one is unreachable from the root, another is a
   * named number rather than a structure, a third is past the core's cap. A
   * sentence naming one of those would be wrong about the other two.
   */
  omitted: (n: number): string => (n === 1 ? "1 type not drawn" : `${n.toLocaleString()} types not drawn`),
  /** The row that stands for the fields a long type's box does not show.
   *  Clicking it shows them. */
  more: (n: number): string => `… ${n.toLocaleString()} more field${n === 1 ? "" : "s"}`,
  moreTitle: "Show the rest of this type's fields",
  less: "Show less",
  /** The default row of a switch's box, which `_` used to stand for. */
  otherCase: "other",
  otherCaseTitle: "Default case: any value no other case lists",
  /** After the first few keys of a row that stands for many cases. */
  andMore: (n: number): string => `and ${n.toLocaleString()} more`,
  /** The last line of a big switch's box: how many cases it leaves out, and
   *  how many of those this file has. Clicking it opens the case list. */
  moreCaseLink: (hidden: number, found: number): string =>
    `${hidden.toLocaleString()} more case${hidden === 1 ? "" : "s"}${found > 0 ? ` (${found.toLocaleString()} in this file)` : ""}`,
  moreCaseLinkTitle: "List every case of this switch",
  /** On the × of a case the reader added from the case list. */
  removeCase: "Remove this case from the diagram",
  /** The panel at the right that lists every case of one switch. */
  caseList: {
    label: "Case list",
    resize: "Resize the case list: drag, or use the Left and Right arrow keys",
    close: "Close the case list",
    /** Under the title. `found` is null before the file is counted. */
    facts: (cases: number, found: number | null, unnamed: number): string =>
      [
        `${cases.toLocaleString()} case${cases === 1 ? "" : "s"}`,
        found === null ? "" : `${found.toLocaleString()} in this file`,
        unnamed === 0 ? "" : `${unnamed.toLocaleString()} more enum value${unnamed === 1 ? "" : "s"} use the default`,
      ]
        .filter((x) => x !== "")
        .join(" · "),
    filter: "Filter cases",
    perLabel: "One row per",
    perTag: "tag value",
    perType: "case type",
    colTag: "Tag",
    colCase: "Case",
    colCount: "In this file",
    sortTitle: "Sort by this column",
    /** In the Case column of an enum value no case names. */
    takesDefault: "default:",
    addTitle: "Click to add this case to the diagram",
    removeTitle: "Click to remove this case from the diagram",
    /** At the end of a row's Case cell: what clicking the row does, or that
     *  the box already draws the case. */
    add: "Add",
    remove: "Remove",
    inDiagram: "In diagram",
    /** On the dash in the In this file column. */
    countedUnderOther: "Counted in the other row",
    notCounted: "File not counted yet",
    noMatch: (q: string): string => `No cases match "${q}"`,
  },
  /** On a box's title. The core names a type by what the format calls it, which
   *  two types in one format may share; this says which one this is. */
  boxPath: (path: string): string => `Path: ${path}`,
  /**
   * What the open file has, laid over the picture of what the format can have.
   *
   * The counts are of this file; everything else in the view is of the format,
   * so each of these says "this file" out loud rather than leaving the reader
   * to work out which of the two they are reading.
   */
  count: (n: number): string => `×${n.toLocaleString()}`,
  /** The same while the count is not finished, which makes every number a
   *  floor: `+` is the standard "at least". Shown for 0 and 1 too, which a
   *  finished count leaves bare, since bare means exactly that many. */
  countSoFar: (n: number): string => `×${n.toLocaleString()}+`,
  countTitle: (n: number, what: string): string =>
    n === 1 ? `This file has 1 of these: ${what}` : `This file has ${n.toLocaleString()} of these: ${what}`,
  /** The hover while the count is still running, the finished sentence with
   *  "at least" in it and the state after it. */
  countTitleCounting: (n: number, what: string): string =>
    n === 1
      ? `This file has at least 1 ${what}. Still counting.`
      : `This file has at least ${n.toLocaleString()} of these: ${what}. Still counting.`,
  /** The same once the count has stopped at its limit and waits to be told to
   *  go on. */
  countTitleStopped: (n: number, what: string, walked: number): string =>
    n === 1
      ? `This file has at least 1 ${what}. Only the first ${walked.toLocaleString()} fields are counted.`
      : `This file has at least ${n.toLocaleString()} of these: ${what}. Only the first ${walked.toLocaleString()} fields are counted.`,
  /** None found by a count that has not finished. Never drawn faded, since
   *  that says the file has none. */
  noneYet: "None of these found yet. Still counting.",
  noneInFirst: (walked: number): string =>
    `None of these in the first ${walked.toLocaleString()} fields. The rest of this file is not counted.`,
  /** On a box or row the file has none of, once the count is finished. */
  unusedTitle: "This file has none of these",
  /** A switch's row is a case, and what is counted is how often it was taken. */
  caseTitle: (value: string, n: number): string =>
    n === 1 ? `Case ${value} taken once in this file` : `Case ${value} taken ${n.toLocaleString()} times in this file`,
  caseTitleCounting: (value: string, n: number): string =>
    n === 1
      ? `Case ${value} taken at least once in this file. Still counting.`
      : `Case ${value} taken at least ${n.toLocaleString()} times in this file. Still counting.`,
  caseTitleStopped: (value: string, n: number, walked: number): string =>
    n === 1
      ? `Case ${value} taken at least once in this file. Only the first ${walked.toLocaleString()} fields are counted.`
      : `Case ${value} taken at least ${n.toLocaleString()} times in this file. Only the first ${walked.toLocaleString()} fields are counted.`,
  /** The toolbar toggle. It hides boxes, which are types, and "not found"
   *  is a fact about the count that stays true while the count runs, where
   *  "has none of" would be a claim about the file. */
  onlyUsed: "Hide types not found in this file",
  onlyUsedTitle: "Leave out the types not found in this file, and lay the rest out again.",
  /** Added to the title while the count is not finished. */
  onlyUsedTitleSoFar: " Types not found yet are left out too.",
  /** At the right of the toolbar while the count runs. The number is how many
   *  fields have been looked at, which is the one that moves; how many there
   *  are is not known until the end. */
  counting: (walked: number): string => (walked === 0 ? "Counting…" : `Counting… ${walked.toLocaleString()} fields so far`),
  /** The same once a count has stopped at its limit, beside the button that
   *  carries it on. */
  stopped: (walked: number): string => `Counted the first ${walked.toLocaleString()} fields of this file.`,
  keepCounting: "Keep counting",
  keepCountingTitle: "Continue the count in the background. The counts on the drawing update as it goes.",
  /** What a double click does. One title for every row that has one, whether
   *  the row is a field of the file's first structure or a type the count
   *  found: "the first one" is true of a field there is only one of. */
  goTitle: "Double-click to go to the first one in this file",
  /** A field the file has, but inside an unpacked stream, whose offsets are not
   *  the file's, so the hex cursor cannot be put on it. Follows a count
   *  sentence on hover, so it names what it is about. */
  inStream: "No double-click here: the first one is inside an unpacked stream, which the hex view cannot go to",
  /**
   * The two pictures the view can draw.
   *
   * Named for what they look like rather than for what they are for, because a
   * reader picking between two drawings is picking a drawing. Neither is a
   * summary of the other: one says what decides what, the other what comes
   * after what.
   */
  modeLabel: "How to draw it",
  modeTitle: "Boxes joined by arrows, or each type as a strip of its fields in file order",
  modeArrows: "Boxes and arrows",
  modeStrips: "Strips",
  /** Under the name of the last box of a run, where the first box carries the
   *  count. */
  runLast: "last",
  /** Under the name of a field that may not be there, with what decides it. */
  when: (cond: string): string => `when ${cond}`,
  /** On the mark beside a field whose contents are somewhere else. */
  placedTitle: "Read at an address this field points to, not where it is written",
  fit: "Fit",
  fitTitle: "Fit the whole diagram in the window",
  /** On the list of a choice's cases inside a strip's box, whose leading
   *  numbers are the values the choice reads and not counts. */
  caseListTitle: "Case value → the type it picks",
  /** The columns, as a screen reader reads them out. The table itself shows no
   *  header row: four of them repeated per box is more ink than the words are
   *  worth. */
  column: {
    pos: "Offset within the type",
    size: "Size",
    type: "Type",
    name: "Field",
    /** A switch box's rows are values rather than fields, so its first column
     *  is the value the switch reads and not a place in the file. */
    caseValue: "Value",
  },
} as const;

/**
 * The strings view: what a file that is not a text file has to say in words.
 *
 * The one fact on a row is the text. Everything else says where it is and what
 * is unusual about it, so a page of ordinary strings reads as a column of text
 * with a quiet margin, and the rows worth stopping at are the ones with
 * something in that margin.
 */
export const STRINGSVIEW = {
  /** The main view's button, beside Hex, Listing and Text. */
  viewButton: "Strings",
  regionLabel: "Strings found in the file",

  // ---- the controls ----

  minimumLabel: "Minimum length",
  /** After the number. A hex editor's reader reads a bare 4 as bytes. */
  minimumUnit: "characters",
  minimumTitle:
    "Strings shorter than this are left out. Counted in characters, not bytes: 4 characters of UTF-16 is 8 bytes.",
  lookForLabel: "Look for",
  lookForGroup: "Encodings to look for",
  /** The toggles. ASCII names UTF-8 too, or a reader takes UTF-8 for something
   *  that is not scanned. */
  encodingToggle: {
    ascii: "ASCII and UTF-8",
    utf16le: "UTF-16 LE",
    utf16be: "UTF-16 BE",
  } as Readonly<Record<string, string>>,
  encodingToggleTitle: {
    ascii:
      "One pass finds both: UTF-8 is ASCII with wider characters allowed. A string holding one is tagged UTF-8; one holding none is tagged ASCII. Like the Unix strings command, it finds any run of printable ASCII at least the minimum length, noise included.",
    utf16le:
      "UTF-16, little-endian, searched for at every byte offset. A match is found only when the bytes around it mark it as a string: a null terminator after it, or a length prefix of more than 2 bytes in front. Not found: unterminated text with no length prefix, and text that is only CJK or kana, since those code units are also pairs of ASCII letters. Read those in the Text view with UTF-16 LE chosen.",
    utf16be:
      "UTF-16, big-endian, searched for at every byte offset. A match is found only when the bytes around it mark it as a string: a null terminator after it, or a length prefix of more than 2 bytes in front. Not found: unterminated text with no length prefix, and text that is only CJK or kana, since those code units are also pairs of ASCII letters. Read those in the Text view with UTF-16 BE chosen.",
  } as Readonly<Record<string, string>>,
  /** Only offered when a template is reading the file, since it is the
   *  template that says which bytes are numbers or code. The streams are
   *  named by the same words the status line counts them under (`9 in
   *  scrambled data`). The streams hidden are the ones `packs()` in the
   *  core's `readas.rs` picks: compressed, base64, hex, scrambled, filtered and
   *  steganographic. Stored streams and the text encodings other than base64
   *  and hex are their own text, so they are not. The label names the three kinds a
   *  file is likely to have, and the hover text all five. `packed data`
   *  lost: it is the code's word, and a programmer can read it as bit-packed
   *  fields. */
  hideInsideToggle: "Hide strings inside numeric data, machine code, or compressed, encoded or scrambled data",
  hideInsideTitle:
    "Hide strings that lie inside fields the template reads as numeric data, machine code, or compressed, encoded (base64 or hex), scrambled, filtered or steganographic data. A string found in such a field is most likely not meant as text. The status line still counts the hidden strings.",
  /** "Filter" alone, beside the app's Find, would be taken for it. */
  filterPlaceholder: "Filter strings",
  filterLabel: "Filter strings by text",
  filterTitle:
    "Show only the strings whose text contains this. Case is ignored. Filters what has been found so far; the scan is not affected.",

  // ---- one row ----

  offsetTitle: "First byte of the text. A length prefix, where there is one, sits just before it.",
  /** What the encoding column says on hover. The names themselves are the
   *  core's, and are the ones the text view's chooser and the panel use. */
  encodingTitle: {
    ASCII: "Printable ASCII, one byte per character",
    "UTF-8": "UTF-8, with at least one character beyond ASCII",
    "UTF-16 LE": "UTF-16, little-endian: two bytes per code unit",
    "UTF-16 BE": "UTF-16, big-endian: two bytes per code unit",
  } as Readonly<Record<string, string>>,
  /** The zero that ends a string, drawn as the control picture for it rather
   *  than spelled out. The common case has to stay quiet, and what a reader
   *  wants to notice is a row in a column of these that has none. */
  terminatorMark: "␀",
  terminatorTitle: (bytes: number): string =>
    bytes === 1
      ? "Null-terminated: a zero byte follows the text"
      : "Null-terminated: two zero bytes follow the text, one UTF-16 code unit",

  /** The number in front of the string, as the row says it.
   *
   *  A reading the file does not vouch for says "possible" rather than
   *  carrying a mark of its own. The hedge is in the leading words because
   *  that is where the eye lands and because a note too long for the row is
   *  cut from its end, which is where a mark would have been. */
  prefix: (
    kind: string,
    bytes: readonly number[],
    value: number,
    counts: string,
    withTerminator: boolean,
    weak: boolean,
  ): { readonly before: string; readonly hex: string; readonly after: string } => {
    const term = withTerminator ? ", terminator included" : "";
    const what = weak ? "possible length prefix" : "length prefix";
    return {
      before: `${what} ${kind}`,
      // A leading space and no "=", so that dropping the hex on a narrow pane
      // leaves "length prefix u64 LE = 20 bytes", which still reads.
      hex: " " + bytes.map((b) => b.toString(16).padStart(2, "0")).join(" "),
      after: ` = ${countText(value, unitWord(counts))}${term}`,
    };
  },
  /** Why a reading is only possible. The number is no wider than one character
   *  of the string, and nothing else in the file counts a string that way, so
   *  the match may be the run's own edge read a second time. */
  prefixWeakTitle: (wide: boolean): string =>
    wide
      ? "Probably a coincidence. The code unit before a run of text is never a printable character (it would be part of the run), and neither is a short length stored in one code unit."
      : "Probably a coincidence. The byte before a run of text is never a printable character (it would be part of the run), and neither is a short length stored in one byte, so the two match by chance about once in 161 runs.",
  /** The readings that come to the same number, which is nearly always the
   *  same number written at narrower widths. Named rather than counted: which
   *  widths agreed is the fact, and "3 readings" is not. */
  prefixAlso: (kinds: readonly string[]): string => ` (also ${kinds.join(", ")})`,
  /** The same, spelled out, one reading a line, with the arithmetic the row
   *  has no room for. */
  prefixTitle: (readings: readonly PrefixReading[], lenBytes: number, wide: boolean): string => {
    const lines = readings.map((r) => {
      const hex = r.bytes.map((b) => b.toString(16).padStart(2, "0")).join(" ");
      const check =
        r.counts !== "bytes"
          ? ` (${countText(lenBytes, "byte")} of text)`
          : r.with_terminator
            ? ` (${lenBytes} of text + ${r.value - lenBytes} terminator)`
            : "";
      return `${r.kind} at ${formatOffset(r.at * 8)}: ${hex} = ${countText(r.value, unitWord(r.counts))}${check}`;
    });
    // Straight after the readings: a reader hovering a "possible" note is
    // asking why, and that is the answer.
    if (readings[0]?.weak === true) {
      lines.push(STRINGSVIEW.prefixWeakTitle(wide));
    }
    if (readings.length > 1) {
      lines.push("Several readings come to the same number. Nothing in the bytes says which width was meant.");
    }
    lines.push("Click to put the cursor on the number.");
    return lines.join("\n");
  },

  /** A string inside a run the template reads as numbers, code or packed
   *  data: which field, then what one element of it is. The field name is set
   *  in code type by the view, so `in samples` does not read as English. */
  inside: (what: string): { readonly before: string; readonly after: string } => ({
    before: "in ",
    after: ` (${what})`,
  }),
  /** Field names are quoted here, since a tooltip has no code type: `Inside
   *  data, which the template reads as compressed data` says data twice.
   *  Packed data is named by what its codec does: compressed, scrambled,
   *  encoded. The core marks no string inside a stored stream (`packs()` in
   *  `readas.rs`), and of the encodings only base64 and hex, so `encoding`
   *  here is one of those two, and `what` is the codec's name. */
  insideTitle: (kind: StringInsideKind, name: string, what: string, at: number, len: number, codec: CodecKind | null = null): string => {
    const where = `${what}, ${formatBytes(len)} at ${formatOffset(at * 8)}`;
    switch (kind) {
      case "numbers":
        return `Inside "${name}", which the template reads as numeric data (${where}). Numeric data often contains printable bytes by chance. If this is real text, the template may be reading the wrong bytes.`;
      case "code":
        return `Inside "${name}", which the template reads as machine code (${where}). Machine code often contains printable bytes by chance.`;
      case "packed": {
        // Base64 and hex, the encodings marked here, are printable
        // throughout: the string is the encoded text itself, so the sentence
        // names the encoding and not encoded data in general, most of which
        // (quoted-printable) is readable text. Stored bytes are not changed, so
        // a string in them would be real text, and they get no such sentence.
        const w = codecWords(codec);
        const chance =
          codec === "encoding"
            ? what === "hex"
              ? "Hex digits are printable throughout, so this string is most likely just hex digits, not readable text. "
              : "Base64 text is printable throughout, so this string is most likely just base64 characters, not readable text. "
            : codec === "stored"
              ? ""
              : `${sentenceStart(w.data)} often contains printable bytes by chance. `;
        return `Inside "${name}", which the template reads as ${w.data} (${where}). ${chance}Click to open the ${w.outData} in a tab, which has its own Strings view.`;
      }
    }
  },

  /** A UTF-16 surrogate with no partner. The real term on the row; the name
   *  for the encoding that allows it goes in the tooltip, where there is room
   *  to say what it is. */
  loneSurrogate: "lone surrogate",
  loneSurrogateTitle:
    "A UTF-16 surrogate with no partner, shown as �. Not valid UTF-16, but valid WTF-16, which Windows filenames and V8 heap dumps can hold.",

  /** A run cut at the length limit, and the piece that carries it on. Both
   *  ends are named, because a row that starts in the middle of a word with
   *  nothing to say why is the one thing worse than a cut. */
  continuesAt: (offset: number): string => `continues at ${formatOffset(offset * 8)}`,
  continuesAtTitle: (offset: number, limit: number): string =>
    `Cut at ${countText(limit, "byte")}. The rest of the text is the string at ${formatOffset(offset * 8)}.`,
  continuedFrom: (offset: number): string => `continued from ${formatOffset(offset * 8)}`,
  continuedFromTitle: (offset: number, limit: number): string =>
    `The rest of the string at ${formatOffset(offset * 8)}, which was cut at ${countText(limit, "byte")}.`,

  /** The length, far right, so a prefix reading has something on the row to be
   *  checked against. */
  length: (bytes: number): string => bitSizeText(bytes * 8),
  /** "of text" says the prefix and the terminator are not counted in it. */
  lengthTitle: (bytes: number, units: number, chars: number): string => {
    const parts = [`${countText(bytes, "byte")} of text`];
    if (units !== bytes) parts.push(countText(units, "code unit"));
    if (chars !== units) parts.push(countText(chars, "character"));
    return parts.join(" · ");
  },

  // ---- the status line ----

  /** Two facts joined by a middle dot, count then progress, in that order
   *  every time: a reader watching the list grow reads the same two places. */
  statusFound: (n: number): string => (n === 0 ? "No strings yet" : countText(n, "string")),
  statusFiltered: (shown: number, n: number): string =>
    `${shown.toLocaleString()} of ${countText(n, "string")} match`,
  /** The strings inside numbers, code and packed data, after the count of all
   *  of them. Said by kind, because "in code" and "in numbers" send a reader
   *  to different conclusions. */
  statusInside: (counts: InsideCounts): string => `(${insideKinds(counts, true)})`,
  /** The count when some are hidden, so it does not read as every string. */
  statusShown: (n: number): string => (n === 0 ? "No strings shown" : `${countText(n, "string")} shown`),
  statusHidden: (hidden: number, counts: InsideCounts): string =>
    `${hidden.toLocaleString()} hidden (${insideKinds(counts, false)})`,
  statusScanning: (scanned: number, total: number): string =>
    `first ${formatBytes(scanned)} of ${formatBytes(total)} scanned…`,
  statusWhole: "whole file scanned",
  /** Scanned to the end and found nothing. Names the minimum, because that is
   *  the control to reach for and it is on screen. */
  statusNone: (min: number): string => `No strings of ${min} or more characters · whole file scanned`,
  /** The list is as long as this view holds, so the rest of the file was not
   *  scanned. Said outright, with the two things that would let it be. */
  statusCapped: (scanned: number, total: number): string =>
    `stopped at ${formatBytes(scanned)} of ${formatBytes(total)}, the most this view holds. To scan further, raise the minimum length or turn off an encoding.`,
  /** After the progress: bytes of a joined stream that cannot be made, which
   *  no string was looked for in. `why` is the first part's reason, which
   *  names it: `blocks[2].compressed unpacks to 65280 bytes, not the 65281
   *  the file says`. */
  statusUnreadable: (bytes: number, why: string): string => `${formatBytes(bytes)} unreadable, not scanned: ${why}`,
  statusNoEncodings: "All three encodings are off. Turn one on above to scan for strings.",
  scanProgressLabel: (scanned: number, total: number): string =>
    `Scanned ${formatBytes(scanned)} of ${formatBytes(total)}`,
};

/** How many strings lie inside each reading the template gives: numbers,
 *  code, and packed data, the last by what its codec does. A string inside a
 *  packed stream the core sent no kind for counts as compression. */
export type InsideCounts = {
  readonly numbers: number;
  readonly code: number;
  readonly packed: Readonly<Partial<Record<CodecKind, number>>>;
};

/** "Compressed data" at the start of a sentence. */
function sentenceStart(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

/** "27 in numeric data, 4 in machine code, 9 in scrambled data", leaving out
 *  the kinds with none. Without the "in" after "hidden", which would read as
 *  hidden in the code, and without the count there when there is one kind,
 *  since it is the count already in front. */
function insideKinds(counts: InsideCounts, inside: boolean): string {
  const kinds: { readonly n: number; readonly words: string }[] = [
    { n: counts.numbers, words: "numeric data" },
    { n: counts.code, words: "machine code" },
    ...CODEC_KIND_ORDER.map((k) => ({ n: counts.packed[k] ?? 0, words: codecWords(k).data })),
  ].filter((k) => k.n > 0);
  // "8,727 hidden (machine code)": one kind needs no second count.
  const [only] = kinds;
  if (!inside && kinds.length === 1 && only !== undefined) return only.words;
  return kinds.map((k) => `${k.n.toLocaleString()} ${inside ? "in " : ""}${k.words}`).join(", ");
}

/** One reading of the bytes in front of a string, as the view hands it over. */
export type PrefixReading = {
  readonly kind: string;
  readonly at: number;
  readonly bytes: readonly number[];
  readonly value: number;
  readonly counts: string;
  readonly with_terminator: boolean;
  readonly weak: boolean;
};

/** The singular of what a length prefix counted, for `countText`. The core
 *  answers in the plural because that is how a count reads; one of them needs
 *  the other form. */
function unitWord(counts: string): string {
  return counts === "code units" ? "code unit" : counts === "characters" ? "character" : "byte";
}

/**
 * The `.ksy` converter panel: Kaitai Struct text in, one of this app's
 * templates out, with a report of everything the conversion could not carry
 * across.
 *
 * The report matters as much as the template, so its three groups lead with the
 * news in that order: what could not be expressed, what was expressed another
 * way, and, folded away, what every field became. Each heading carries its
 * count, a count of nothing included: a `.ksy` that converted with nothing left
 * behind is the good news, and a missing heading would leave a reader looking
 * for it.
 *
 * The word "gap" is not used here. Elsewhere in the app a gap is bytes no field
 * covers; these are constructs a template cannot express.
 */
export const KSY = {
  /** The button under the template list. It opens the panel rather than
   *  choosing a template, which is what every row above it does. */
  menuEntry: "Convert a .ksy…",
  /** What the chooser calls the template a converted `.ksy` produced, in place
   *  of a built-in's name. The toolbar puts "Template:" in front. */
  menuApplied: (id: string): string => `${id} (from .ksy)`,
  regionLabel: "Kaitai .ksy converter",

  // ---- the three columns ----

  openButton: "Open .ksy…",
  openTitle: "Open a .ksy file from this computer",
  /** The list of shipped descriptions, beside the file picker. Picking one puts
   *  it in the box to read, edit and apply. */
  bundledPlaceholder: "Bundled .ksy…",
  bundledLabel: "Bundled .ksy",
  bundledTitle: "One of the format descriptions Qubero ships with",
  /** One entry of that list: the id the format is opened by, then what it
   *  calls itself. The id alone for the ones that carry no title. */
  bundledOption: (id: string, title: string): string => (title === "" ? id : `${id} · ${title}`),
  /** The name slot, for a shipped description the list beside it does not
   *  offer: one that is there only for another format to import. */
  bundledName: (id: string): string => `${id}.ksy (bundled)`,
  /** In the text box while it is empty. */
  placeholder: "Paste a .ksy here, or drop one on the window.",
  sourceLabel: "Kaitai .ksy",
  reportLabel: "Conversion report",
  templateLabel: "Template",
  /** The right column before anything has converted. */
  templateEmpty: "The template appears here as you type.",
  /** The right column while the text does not convert. What is wrong with it is
   *  in the middle column. */
  templateFailed: "No template: the .ksy did not convert.",

  // ---- the report ----

  gapsHeading: (n: number): string => `Could not be expressed (${n.toLocaleString()})`,
  gapsTitle:
    "These parts of the .ksy have no equivalent in a template. Each field is read as plain bytes instead, never guessed at.",
  notesHeading: (n: number): string => `Converted another way (${n.toLocaleString()})`,
  notesTitle: "The same reading, reached differently: a string compared as its bytes read as one big-endian number, say.",
  fieldsHeading: (n: number): string => `What each field became (${n.toLocaleString()})`,
  /** On every report line. Clicking one moves the cursor to that line of the
   *  .ksy, which is not what a line of a report usually does. */
  lineTitle: "Go to this line of the .ksy",
  /** Over the one line that replaces the report when nothing converted. The
   *  path in the .ksy comes first, the way the Kaitai compiler writes it. */
  failedHeading: "The .ksy did not convert",

  // ---- the bottom bar ----

  apply: "Use this template",
  applyTitle: "Read the open file with this template (Ctrl+Enter)",
  close: "Close",
  closeTitle: "Close the converter (Escape)",
  /** After applying, where the other status messages go. */
  applied: (id: string): string => `Reading the file as ${id}.`,
  /** A bundled description that the panel converted but the template chooser
   *  would not take. It means the build disagrees with itself, so it names the
   *  format and says where the refusal came from rather than advising. */
  cannotApply: (id: string): string => `Could not read the file as ${id}: the bundled description was refused.`,
  /** A .ksy dropped with no file open. It describes how to read a file, so
   *  there has to be one. */
  needsFile: "Open a file first. A .ksy says how to read one.",
  /** A .ksy dropped on a tab of unpacked bytes, which is read by whatever
   *  declared it rather than by a template of the reader's choosing. */
  notHere: "A .ksy reads the file, not an unpacked stream.",
} as const;

/** The ImHex pattern converter. The panel is the same tool as the `.ksy` one,
 *  so anything that means the same thing is worded the same way; what is new
 *  here is the list of include files a pattern still needs, and the browser for
 *  the ImHex pattern library. */
export const HEXPAT = {
  /** The button under the template list, beside the `.ksy` one. */
  menuEntry: "Convert an ImHex pattern…",
  /** What the chooser calls the template a converted pattern produced, in
   *  place of a built-in's name. The toolbar puts "Template:" in front. */
  menuApplied: (id: string): string => `${id} (from .hexpat)`,
  regionLabel: "ImHex pattern converter",

  // ---- the three columns ----

  openButton: "Open .hexpat…",
  openTitle: "Open a .hexpat file from this computer",
  /** The list of shipped patterns, beside the file picker. */
  bundledPlaceholder: "Bundled .hexpat…",
  bundledLabel: "Bundled .hexpat",
  bundledTitle: "One of the ImHex patterns Qubero ships with",
  bundledOption: (id: string, title: string): string => (title === "" ? id : `${id} · ${title}`),
  bundledName: (id: string): string => `${id}.hexpat (bundled)`,
  placeholder: "Paste an ImHex pattern here, or drop a .hexpat on the window.",
  sourceLabel: "ImHex pattern",
  reportLabel: "Conversion report",
  templateLabel: "Template",
  templateEmpty: "The template appears here as you type.",
  templateFailed: "No template: the pattern did not convert.",

  // ---- the report ----

  gapsHeading: (n: number): string => `Could not be expressed (${n.toLocaleString()})`,
  gapsTitle:
    "These parts of the pattern have no equivalent in a template. Each field is read as plain bytes instead, never guessed at.",
  notesHeading: (n: number): string => `Converted another way (${n.toLocaleString()})`,
  notesTitle: "The same reading, reached differently: a string compared as its bytes read as one big-endian number, say.",
  fieldsHeading: (n: number): string => `What each field became (${n.toLocaleString()})`,
  /** On every report line. A path here is the line and column in the pattern,
   *  so clicking goes there. */
  lineTitle: "Go to this line of the pattern",
  failedHeading: "The pattern did not convert",

  // ---- include files the pattern still needs ----

  /** Over the boxes, in the report column. */
  includesHeading: (n: number): string => (n === 1 ? "Needs 1 more file" : `Needs ${n} more files`),
  /** Under that heading. Says what to do; the file may be one of the ImHex
   *  library's, which Qubero does not ship, or one of the reader's own. */
  includesNote: "Qubero does not have these files. Paste each one to finish converting.",
  includeLabel: (path: string): string => `Text of ${path}`,
  includePlaceholder: (path: string): string => `Paste ${path}`,
  /** On a box that has been filled in. */
  includeFilled: "Added",

  // ---- the library browser ----

  libraryButton: "ImHex library…",
  libraryButtonTitle: "Browse the patterns in the ImHex pattern library",
  libraryTitle: "ImHex pattern library",
  libraryClose: "Close",
  libraryCloseLabel: "Close the pattern list",
  librarySearchLabel: "Search patterns",
  librarySearchPlaceholder: "Name or description",
  libraryCount: (shown: number, total: number): string =>
    shown === total ? `${total.toLocaleString()} patterns` : `${shown.toLocaleString()} of ${total.toLocaleString()} patterns`,
  libraryEmpty: (q: string): string => `No pattern matches "${q}".`,
  libraryLoading: "Loading the pattern list…",
  libraryFailed: "The pattern list did not load.",
  /** What the converter makes of a pattern, on its row. The counts come from a
   *  run over the whole library, so a row says this before it is fetched. */
  libraryWhole: "Converts whole",
  libraryGaps: (n: number): string => (n === 1 ? "1 part read as bytes" : `${n} parts read as bytes`),
  libraryRefused: "Does not convert",
  /** A pattern that needs other files from the library alongside it. Those are
   *  fetched with it. */
  libraryNeeds: (n: number): string => (n === 1 ? "1 extra file" : `${n} extra files`),
  /** Over the picked pattern, before anything is downloaded. */
  noticeHeading: "Downloaded when you use it",
  noticeBody:
    "Qubero fetches this pattern from GitHub, uses it for this session and does not save it. The ImHex pattern library is under the GPL-2.0 licence.",
  /** The one button that reaches the network. It names the files it will get. */
  fetch: (file: string, extra: number): string =>
    extra === 0 ? `Fetch ${file}` : extra === 1 ? `Fetch ${file} and 1 more file` : `Fetch ${file} and ${extra} more files`,
  fetching: "Fetching…",
  fetchFailed: (file: string, why: string): string => `Could not fetch ${file}: ${why}`,

  // ---- the bottom bar ----

  apply: "Use this template",
  applyTitle: "Read the open file with this template (Ctrl+Enter)",
  close: "Close",
  closeTitle: "Close the converter (Escape)",
  applied: (id: string): string => `Reading the file as ${id}.`,
  cannotApply: (id: string): string => `Could not read the file as ${id}: the bundled pattern was refused.`,
  /** A .hexpat dropped with no file open. */
  needsFile: "Open a file first. An ImHex pattern says how to read one.",
  /** A .hexpat dropped on a tab of unpacked bytes. */
  notHere: "An ImHex pattern reads the file, not an unpacked stream.",
} as const;

/** The note under a template converted from a bundled ImHex pattern, in the
 *  overview panel, and the chooser's heading for those patterns. */
export const HEXPAT_TEMPLATE = {
  group: "From ImHex patterns",
  note: (gaps: number): string =>
    gaps === 0
      ? "ImHex pattern, converted in full."
      : `ImHex pattern. ${gaps === 1 ? "1 part" : `${gaps} parts`} of it could not be converted and read as plain bytes.`,
  /** On the note, after it. It opens the converter with the pattern in it. */
  source: "Show the pattern",
  sourceTitle: "Open the ImHex pattern this template was converted from",
};

/** The settings dialog, and the two toolbar controls that open it: the
 *  template in use, and the gear. Only the hex view has settings here so far. */
export const SETTINGS = {
  // ---- the toolbar ----

  chip: (name: string): string => `Template: ${name}`,
  chipNone: "No template",
  chipTitle: "Change the template. It applies to every view.",
  gearLabel: "Settings",
  gearTitle: "Settings: offsets, template, hex view and listing",
  gotoPlaceholder: "Go to offset",
  gotoLabel: (dec: boolean): string => (dec ? "Go to offset, decimal. Start with 0x for hex" : "Go to offset, hexadecimal"),
  /** The switch joined to the go-to box. It is the same setting as "Show
   *  offsets as", so it changes every view, not only what the box reads. */
  gotoHex: "0x",
  gotoDec: "Dec",
  gotoHexTitle: "Offsets in hex",
  gotoDecTitle: "Offsets in decimal",
  gotoNotHex: (v: string): string => `Not a hex offset: ${v}`,
  /** `hex` is the text again when it would be a hex offset with `0x` in
   *  front, and null when it would not. */
  gotoNotDecimal: (v: string, hex: string | null): string =>
    hex === null ? `Not a decimal offset: ${v}` : `Not a decimal offset: ${v}. For hex, type 0x${hex}`,
  gotoPastEnd: (at: string, bytes: number): string => `Past the end of the file: ${at}. The file is ${bytes.toLocaleString("en-US")} ${bytes === 1 ? "byte" : "bytes"}.`,
  /** The status bar's second number, which is a button that swaps the base. */
  swapToHex: "Show all offsets in hex",
  swapToDec: "Show all offsets in decimal",

  // ---- the dialog ----

  title: "Settings",
  closeLabel: "Close settings",
  close: "Close",

  offsetsHeading: "Offsets",
  offsetsAs: "Show offsets as",
  hexDigits: "Hex offset digits",
  /** Each choice is labelled with what an offset looks like in it. */
  hexDigitsPlain: "4000a002",
  hexDigitsUnderscore: "4000_a002",
  hexDigitsColon: "4000:A002",
  decimal: "Decimal",

  hexHeading: "Hex view",
  bytesAs: "Show bytes as",
  hex: "Hex",
  binary: "Binary",
  perRow: "Bytes per row",
  column: "Column beside the bytes",
  columnText: "Text",
  columnFields: "Fields",
  condensed: "Condensed",
  /** On the one toggle still lit, which cannot be turned off. */
  lastOn: "One column stays on",
  columnNote: "Saved separately for files with a template and files without one.",

  listingHeading: "Listing",
  listingColumns: "Address, size and number type",
  listingColumnsCursor: "Selected row",
  listingColumnsAll: "Every row",

  templateHeading: "Template",
  current: (name: string): string => `Current template: ${name}`,
  currentNone: "Current template: none",
  searchLabel: "Search templates",
  searchPlaceholder: 'Name, .ext, hex bytes, or "text"',
  searchHint:
    'Bytes match from the start of the file. Add $ for the end of the file (49 45 4E 44$) or * for any offset (*57 41 56 45). Quote text that could be hex: "cafe".',
  clearSearch: "Clear search",
  templates: (n: number): string => `Templates (${n})`,
  noTemplate: "No template",
  currentTag: "Current",
  fileSignatureSub: "Marks only the signature bytes this file was identified by",
  kaitaiTag: "Kaitai Struct",
  ksyTag: "from .ksy",
  hexpatTag: "from .hexpat",

  // ---- why a row matched ----

  reasonExt: (ext: string): string => `.${ext}`,
  reasonStart: (bytes: string): string => `starts ${bytes}`,
  reasonAt: (offset: number, bytes: string): string =>
    `at ${byteDigits(offset)}: ${bytes}`,
  reasonEnd: (bytes: string): string => `ends ${bytes}`,

  signatures: (n: number): string => `Signatures with no template (${n})`,
  fromWikidata: "Signature only, from Wikidata",
  fromMagic: "Signature only, from file(1) magic",
  more: (shown: number, n: number): string => `${shown} of ${n} shown. Narrow the search.`,
  noTemplateMatches: (q: string): string => `No template matches "${q}".`,
  noMatches: (q: string): string => `No matches for "${q}". Try a name, an extension like .exe, or hex bytes.`,
} as const;

/** The row width that is one record of what is on screen, as a button beside
 *  8, 16 and 32. It reads a stream of records as the table it is: the same
 *  field of every record in the same column. `every` is false where the
 *  records are only mostly that length, which the reader wants to know before
 *  trusting the columns. */
export function strideSegment(bytes: number, every: boolean, unit: string | null): string {
  const word = unit ?? "record";
  return `${bytes} (${every ? `one ${word}` : `most ${plural(word)}`})`;
}

/** The file map strips (`filemap.ts`), the bars under the inspector's
 *  trail, and the stack of maps in the At cursor panel (`viz/zoomstack.ts`).
 *  Its own block rather than a key of `VIZ`, whose end every batch piece
 *  appends to. */
export const LOCATOR = {
  /** Hover card title over bytes that none of the fields the strip is
   *  drawn from covers: the gaps between a PDF's objects. */
  notInAnyField: "Bytes not in any field",
  /** Hover card line: the part's share of the whole file. */
  shareOfFile: (share: string): string => `${share} of the file`,
  /** Hover card line: a field's share of the structure it is in, named as
   *  the inspector's trail names it (`entries[3]`, `file (ZIP)`). */
  shareOf: (share: string, parent: string): string => `${share} of ${parent}`,
  /** The At cursor section heading. */
  title: "Position in the file",
  /** Under the heading while the structures on the way down to the field
   *  are still being read. */
  reading: "Reading the fields…",
  /** Caption of the second strip of a deep path, when the strips of the
   *  structures between it and the first are left out. Counts strips, not
   *  the trail's crumbs. */
  levelsNotDrawn: (n: number, name: string): string => `${name} (${n} ${n === 1 ? "level" : "levels"} above it not drawn)`,
} as const;

/** The diagram pieces in `viz/`, starting with the example piece every batch
 *  piece is modelled on (`viz/childstrip.ts`). Each piece adds its own block
 *  of words under its own key, so two pieces never edit the same lines. */
export const VIZ = {
  /** Shared by every zoomable piece: puts the picture back as first drawn. */
  resetZoom: "Reset zoom",
  /** The bit-order ribbon (`viz/bitpack.ts`): a field packed from the low
   *  end of each byte, its bits as stored against the number they are read
   *  as. The deflate wording moved here from `bitorder.ts`, where it was
   *  reviewed. */
  bitPack: {
    title: (name: string): string => `Bit order of ${name}`,
    label: "How this field's bits are reordered between the bytes and the value",
    stored: (from: string, to: string): string => (from === to ? `As stored: byte ${from}, high bit first` : `As stored: bytes ${from} to ${to}, each high bit first`),
    read: "As read: each part as the number it is",
    readOne: "As read: the number, high bit first",
    /** The bottom row while the comparison is on. */
    readHex: "Wrong reading: high bit first, as the hex view shows the bits",
    compare: "Compare with the high-bit-first reading",
    compareOff: "Hide the high-bit-first reading",
    compareTitle: "Show the number these bits make when read high bit first, as the hex view shows them",
    caption: "Deflate takes each byte's bits from the low end. A Huffman code is read in that order, so its digits come out mirrored; extra bits are a number stored low bit first, so their digits keep the byte's order.",
    captionNumber: "Packed low bit first: the field's bits in its first byte are the lowest bits of the number, and each later byte holds the next higher bits.",
    huffman: "Huffman code",
    extra: "Extra bits",
    lengthCode: "Length code",
    lengthExtra: "Length extra bits",
    distanceCode: "Distance code",
    distanceExtra: "Distance extra bits",
    /** A legend entry for a part that is a number, with what it reads as. */
    partValue: (label: string, value: string): string => `${label} = ${value}`,
    partStored: (label: string, stored: string, value: string): string => `${label} = ${stored} as stored, read as ${value}`,
    partCompare: (label: string, right: string, wrong: string): string => `${label} = ${right} (high bit first: ${wrong})`,
    /** The hover card on one bit of the field. */
    codeBit: (part: string, bit: number, of: number): string => `${part}: bit ${bit} of ${of}, in the order the code is read`,
    numberBit: (part: string, bit: number): string => `${part}: bit ${bit} of the number (bit 0 is the lowest)`,
    bitValue: (v: number): string => `Bit value: ${v}`,
    storedAs: (low: number): string => `Stored as bit ${low} of its byte (bit 0 is the lowest)`,
    /** The hover card on a bit of the same bytes that belongs to another field. */
    otherBit: "Bit of another field",
    otherBitOf: (name: string): string => `Bit of ${name}`,
    goToOther: "Click to go to that field",
  },
  /** The varint figure (`viz/varintfigure.ts`): a variable-length number's
   *  bytes split into framing and value bits, and the value bits joined. */
  varint: {
    title: (type: string, name: string): string => `${type} bytes of ${name}`,
    stored: (from: string, to: string): string => (from === to ? `As stored: byte ${from}, high bit first` : `As stored: bytes ${from} to ${to}, each high bit first`),
    number: (width: number): string => `The number: ${width === 1 ? "1 value bit" : `${width} value bits`}, high bit first`,
    /** How the value bits of several bytes join, by the order the type uses. */
    joinLowFirst: "The first byte holds the lowest value bits of the number, and each later byte holds the next higher value bits.",
    joinHighFirst: "The first byte holds the highest value bits of the number, and each later byte holds the next lower value bits.",
    joinSevenZip: "The first byte holds the highest value bits of the number. The bytes after it hold the rest, lowest byte first.",
    /** The legend, one entry per role. */
    payload: "value bits",
    continuation: "continuation bit",
    marker: "length marker",
    /** Hover cards. */
    groupTitle: (byte: number): string => `Value bits from byte ${byte}`,
    groupBits: (bits: string): string => `Bits ${bits}`,
    shifted: (by: number, value: string): string => `Shifted left by ${by}: ${value}`,
    more: "Continuation bit: 1",
    moreLine: "Another byte follows",
    stop: "Continuation bit: 0",
    stopLine: "Last byte of the number",
    unmatched: (value: string): string => `Couldn't match these bits to the value ${value}, so only the bytes are drawn.`,
    /** The row glyph's hover card. */
    glyphTitle: (bytes: number, width: number): string => `${bytes === 1 ? "1 byte" : `${bytes} bytes`}, ${width === 1 ? "1 value bit" : `${width} value bits`}`,
  },
  /** The bit ruler (`viz/bitruler.ts`): a word's bits in rows, as an RFC
   *  draws a header, with each field or flag boxed over its bits. */
  bitRuler: {
    titleFlags: (name: string): string => `Bits of ${name}`,
    titleBytes: (from: string, to: string): string => (from === to ? `Fields in byte ${from}` : `Fields in bytes ${from} to ${to}`),
    titleRecords: (name: string, records: string): string => `${name} in each of ${records}`,
    /** Stacked rows when only some of the list's elements have the field. */
    titleSome: (name: string, shown: number, records: string): string => `${name} in ${shown.toLocaleString()} of the ${records}`,
    /** Stacked rows when the list is longer than the figure stacks. */
    titleFirst: (name: string, shown: number, records: string): string => `${name} in the first ${shown.toLocaleString()} of the ${records}`,
    order: "Bit order in each byte",
    highFirst: "7 to 0",
    highFirstTitle: "High bit first, as the hex view shows them",
    lowFirst: "0 to 7",
    lowFirstTitle: "Low bit first, the order that low-bit-first formats such as deflate read them",
    perRow: "Bits per row",
    set: "Set",
    clear: "Clear",
    setUnnamed: "Set, but the format gives this bit no name",
    unnamedSet: "unnamed bit, set",
    bit: (n: number): string => `Bit ${n}`,
    bitRange: (lo: number, hi: number): string => (lo === hi ? `Bit ${lo} of the value` : `Bits ${lo} to ${hi} of the value`),
    mask: (hex: string): string => `Mask ${hex}`,
    byteBit: (addr: string, low: number): string => `${addr}, bit ${low} of the byte (bit 0 is the lowest)`,
    bitValue: (v: number): string => `Bit value: ${v}`,
    /** The row glyph's hover card: the bytes' bits as the glyph draws them. */
    glyphBits: (bits: string): string => `Bits, high bit first: ${bits}`,
    setIn: (n: number, of: number): string => (n === of ? `set in all ${of}` : n === 0 ? `clear in all ${of}` : `set in ${n} of ${of}`),
    showClear: (n: number): string => (n === 1 ? "Show the 1 clear flag" : `Show the ${n} clear flags`),
    hideClear: (n: number): string => (n === 1 ? "Hide the 1 clear flag" : `Hide the ${n} clear flags`),
    /** A legend entry for a field the format adjusts after reading it. */
    storedRead: (name: string, stored: string, value: string): string => `${name} = ${stored} as stored, read as ${value}`,
  },
  /** The records of a list as a grid of squares, one per record, opened from
   *  a listing heading (`viz/recordtiles.ts`). `word` is what the list calls
   *  one record, in the singular: chunk, event, record. */
  tiles: {
    /** The heading button, in the shape of `TABLE.open`. */
    button: (word: string): string => `View ${plural(word)} as tiles`,
    buttonTitle: (word: string): string => `Show each ${word} as a square. The colour shows its type and the fill shows its size.`,
    /* `what` below is "type" where the format says what kind each record
       is, and "name" where the records only have names (WAD lumps). */
    /** Over the grid. */
    title: (count: number, word: string): string => `${countText(count, word)} in file order`,
    /** Under the title, when the list is longer than the grid reads. */
    firstOf: (shown: number, total: number, word: string): string => `Showing the first ${countText(shown, word)} of ${total.toLocaleString()}`,
    /** Under the legend: what the colour and the fill stand for. */
    key: (word: string, what: string, largest: string, size: string): string =>
      `Colour: ${word} ${what}. Fill: size, as a share of the largest ${word} (${largest}, ${size}).`,
    /** The same, when every record is one size and the fill says nothing. */
    keySameSize: (word: string, what: string, size: string): string => `Colour: ${word} ${what}. Every ${word} is ${size}.`,
    /** After the key, when some tiles stand for several records. */
    keyRuns: (word: string, same: "type" | "colour"): string =>
      `A tile marked with a count, such as ×12, stands for that many ${plural(word)} in a row with the same ${same} and size.`,
    /** The grey legend entry, for the types that had no colour left. */
    otherTypes: (kinds: number, count: number, word: string, what: string): string => `${countText(kinds, `other ${what}`)}, ${countText(count, word)}`,
    /** On a legend entry. */
    highlight: (type: string): string => `Highlight the ${type} tiles`,
    highlightOther: "Highlight the grey tiles",
    showAll: "Show all tiles again",
    /** Hover card lines. */
    typeLine: (type: string): string => `Type: ${type}`,
    nameLine: (name: string): string => `Name: ${name}`,
    /** Hover card over a tile that stands for a run of the same record. */
    runTitle: (word: string, from: number, to: number): string => {
      const words = plural(word);
      return `${words.charAt(0).toUpperCase()}${words.slice(1)} ${from.toLocaleString()} to ${to.toLocaleString()}`;
    },
    runLine: (count: number, word: string, size: string): string => `${countText(count, word)} of ${size} each`,
  },
  /** One field's value in every record of a list, as a line beside the
   *  field's value in the listing (`viz/sparkline.ts`). */
  spark: {
    /** Read by a screen reader in place of the line. `count` of the `total`
     *  records have the field; in a list of records of several types, some
     *  may not. */
    label: (field: string, count: number, total: number, word: string, min: string, max: string): string =>
      count === total
        ? `${field} in each of ${countText(count, word)}, from ${min} to ${max}`
        : `${field} in ${count.toLocaleString()} of ${countText(total, word)}, from ${min} to ${max}`,
    /** Hover card over one record. */
    pointTitle: (field: string, record: string): string => `${field} in ${record}`,
    /** Hover card over a stretch of records drawn as one pixel. */
    binTitle: (field: string, from: number, to: number, word: string): string =>
      `${field} in ${plural(word)} ${from.toLocaleString()} to ${to.toLocaleString()}`,
    binLine: (min: string, max: string): string => `From ${min} to ${max}`,
    /** Under the value, when the records either side have the same value. */
    sameRun: (count: number, word: string, from: number, to: number): string =>
      count === to - from + 1
        ? `Same value in ${plural(word)} ${from.toLocaleString()} to ${to.toLocaleString()}`
        : `Same value in ${count.toLocaleString()} of ${plural(word)} ${from.toLocaleString()} to ${to.toLocaleString()}`,
  },
  childStrip: {
    /** The section's heading in the At cursor panel: the structure the
     *  cursor is in, with its fields drawn where their bytes are. */
    title: (name: string): string => `Byte layout of ${name}`,
    /** Under the strip, when a structure has more children than are drawn.
     *  The noun is the structure's own word for them: fields, items, chunks. */
    firstOf: (shown: number, total: number, noun: string): string =>
      `Showing the first ${countText(shown, noun)} of ${total.toLocaleString()}`,
  },
  /** The Stride tab in the rail (`viz/strideraster.ts`): the file's bytes as
   *  a grid of cells, a chosen number of bytes to a row, with the
   *  autocorrelation line that suggests the number. */
  stride: {
    tab: "Stride",
    tabTitle: "Each byte of the file as one cell of a grid. When bytes per row equals the record size, fixed-size records line up in columns.",
    perRow: "Bytes per row",
    perRowTitle: "The up and down arrow keys change the bytes per row by one, in this box or with the grid focused",
    /** Beside the box while it holds a number the grid cannot be drawn at;
     *  the grid stays at the last good one. */
    perRowBad: (max: number): string => `Bytes per row must be a whole number from 1 to ${max.toLocaleString()}.`,
    larger: "Show larger",
    close: "Close",
    /** The canvas, for a screen reader. */
    rasterLabel: (perRow: number): string => `The file's bytes, ${perRow.toLocaleString()} per row`,
    colourBy: "Colour the bytes by",
    byValue: "Value",
    /** The same names and colours as the rail map's legend (`TREEMAP.classLabel`). */
    byKind: "Zeros / text / data",
    zero: "Zeros",
    text: "Text",
    other: "Data",
    unread: "Not read yet",
    /** The ends of the grey ramp in the legend. */
    low: "0x00",
    high: "0xff",
    autocorrelation: "Autocorrelation",
    /** Under the line: what its axis counts, read off its highest peak. */
    lagNote: (lag: number): string => `X axis: lag in bytes. A peak at lag ${lag.toLocaleString()} means the bytes repeat every ${countText(lag, "byte")}.`,
    /** A second line under it, when the file is longer than what was looked at. */
    lagWindow: (window: string): string => `Computed from the first ${window}.`,
    computing: "Computing autocorrelation…",
    noRepeat: (maxLag: number): string => `No repeat found at any lag up to ${countText(maxLag, "byte")}.`,
    tooShort: "Too few bytes to look for repeats.",
    failed: "Could not compute the autocorrelation.",
    /** Before the buttons that set the row width to a peak of the line. */
    suggested: "Suggested bytes per row",
    peakButton: (lag: number): string => lag.toLocaleString(),
    peakTitle: (lag: number): string => `Set bytes per row to ${lag.toLocaleString()}`,
    /** The hover card on the line. */
    lagTitle: (lag: number): string => `Lag ${countText(lag, "byte")}`,
    lagValue: (r: number): string => `Autocorrelation ${r.toFixed(2)}`,
    lagClick: (lag: number): string => `Click to set ${lag.toLocaleString()} bytes per row`,
    /** The hover card on the grid. */
    oneByte: (hex: string, dec: number): string => `${hex} (${dec})`,
    manyBytes: (n: number, hex: string): string => `${countText(n, "byte")}, largest value ${hex}`,
    rowColumn: (row: number, column: number): string => `Row ${row.toLocaleString()}, column ${column.toLocaleString()}`,
    rowColumns: (row: number, from: number, to: number): string => `Row ${row.toLocaleString()}, columns ${from.toLocaleString()} to ${to.toLocaleString()}`,
    span: (from: string, to: string): string => `${from} to ${to}`,
  },
  indexLookup: {
    /** The section's heading when the number picks one entry of a table: a
     *  string table, a palette, a list of records. */
    title: (table: string): string => `Lookup in ${table}`,
    /** The heading when the number is an offset to one structure, which is
     *  drawn as its own fields. `field` is the full label,
     *  `entries[5].value.offset`, since a bare `offset` could be any field. */
    pointsTo: (field: string): string => `Where ${field} points`,
    previous: "Previous entry (Left arrow)",
    next: "Next entry (Right arrow)",
    /** A table entry by its index from 0, in brackets as the listing writes
     *  it, so `Entry [255] of 256` reads as the last of 256. */
    entry: (i: number): string => `Entry [${i}]`,
    entryOf: (i: number, count: number): string => `Entry [${i}] of ${count.toLocaleString()}`,
    /** Where an entry starts, counted from the start of its table. */
    offsetIn: (offset: string, table: string): string => `Offset ${offset} in ${table}`,
    /** A string table's entry that is the empty string, which most of them
     *  start with. */
    emptyString: "Empty string",
    alpha: (a: number): string => `alpha ${a}`,
    /** A palette entry's three channels, beside its `#rrggbb`. */
    rgb: (r: number, g: number, b: number): string => `rgb(${r}, ${g}, ${b})`,
    /** Which fields of the same kind as the one at the cursor land on an
     *  entry. `scanned` is how many were read, of `total`. */
    pointedAtBy: (label: string): string => `Pointed at by ${label}`,
    pointedAtByCount: (n: number, field: string): string => `Pointed at by ${n.toLocaleString()} ${field} fields`,
    usedBy: (n: number): string => `Used by ${countText(n, "pixel")}`,
    ofFirst: (scanned: number): string => `(of the first ${scanned.toLocaleString()})`,
    noPointer: (field: string, scanned: number, total: number): string =>
      scanned >= total ? `No ${field} field points to this entry` : `None of the first ${scanned.toLocaleString()} ${field} fields point to this entry`,
    noPixel: (scanned: number, total: number): string =>
      scanned >= total ? "No pixel uses this entry" : `None of the first ${scanned.toLocaleString()} pixels use this entry`,
    /** Under the index row after a step, when more than one field points at
     *  the entry: the row shows the first, this counts the rest. */
    morePointers: (n: number, field: string): string =>
      n === 1 ? `1 more ${field} field points to this entry` : `${n.toLocaleString()} more ${field} fields point to this entry`,
    morePixels: (n: number): string => (n === 1 ? "1 more pixel uses this entry" : `${n.toLocaleString()} more pixels use this entry`),
    /** Under the strip: what the numbers on the axis count from. */
    axisFromTable: (table: string): string => `Axis: byte offsets from the start of ${table}`,
    axisFile: "Axis: file offsets",
    axisFrom: (address: string): string => `Axis: byte offsets from ${address}`,
    /** Under the strip, when a large table is read only around the entry. */
    window: (from: number, to: number, count: number): string =>
      `Showing entries ${from.toLocaleString()} to ${to.toLocaleString()} of ${count.toLocaleString()}`,
  },
  /** The pointer arcs (`viz/pointerarcs.ts`): every offset, length and count
   *  in the file drawn as an arc over the file's bytes, in a rail tab and in
   *  a card under a listing heading. The role words on the chips and in the
   *  hover card are `ROLE_GROUP`'s, the words the inspector and the arrows
   *  over the hex grid use. */
  pointerArcs: {
    tab: "Pointers",
    tabTitle: "Every offset, length and count in this file, drawn as an arc from the field that holds it to the field it refers to",
    /** The heading button that opens the card, and its hover text. */
    button: "Pointers",
    buttonTitle: "Show the offsets, lengths and counts that point into or out of this part",
    /** The figure's name for a screen reader. */
    figureLabel: "Pointers in this file, drawn as arcs over the file's bytes",
    /** The key under the figure. What an arc joins is said by the tab's and
     *  the heading button's hover text, so this is only the two sides. */
    legend: "Above the bar: arcs pointing forward. Below: arcs pointing back.",
    /** Beside the hatched swatch, under the figure. */
    unclaimed: "Bytes no field covers",
    /** Hover text of a role chip. `word` is the role's name, lower case. */
    chipTitle: (word: string, n: number): string => `Show or hide the ${countText(n, `${word} arc`)}`,
    /** The status line while the fields are being checked. */
    finding: (fields: number): string => `Finding pointers: ${countText(fields, "field")} checked so far`,
    /** The status line when the walk stopped at its limit. */
    capped: (fields: number): string => `Checked the first ${countText(fields, "field")} only. Pointers in later fields are not drawn.`,
    /** In place of the figure, for a file with none. */
    none: "No offsets, lengths or counts found in this file's fields",
    /** In place of the card's figure, for a part with none. */
    noneHere: (name: string): string => `No offsets, lengths or counts point into or out of ${name}`,
    /** Hover card of one arc: what the field holds, about which field. */
    arcTitle: (role: string, target: string): string => `${role} of ${target}`,
    holds: (field: string, value: string): string => `${field} = ${value}`,
    /** Where the arc leaves and lands, and how far it reaches. */
    reach: (from: string, to: string, bytes: number, forward: boolean): string =>
      `From ${from} to ${to}, ${countText(bytes, "byte")} ${forward ? "forward" : "back"}`,
    /** Hover card of a bundle: arcs too close together to draw apart. */
    bundleTitle: (n: number, role: string): string => countText(n, `${role} arc`),
    /** Where the bundle's arcs leave and land, one range a line, with the
     *  listing's spaced en dash. */
    bundleFrom: (a: string, b: string): string => `From ${a} – ${b}`,
    bundleTo: (a: string, b: string): string => `To ${a} – ${b}`,
    bundleHint: "Zoom in to see each arc. Click to go to the first one.",
  },
  /** The rail tab that draws an executable's sections twice, at their file
   *  offsets and at their virtual addresses, joined by bands
   *  (`viz/spacebands.ts`). */
  spaceBands: {
    tab: "Memory map",
    tabTitle: "Where each section is in the file and where it is loaded in memory",
    title: "Sections in the file and in memory",
    fileHead: "File",
    memoryHead: "Memory",
    /** The colour key: the permissions a stretch has in memory. */
    access: {
      exec: "Executable",
      "write-exec": "Writable and executable",
      write: "Writable",
      read: "Read-only",
      unloaded: "Not loaded",
    },
    /** Names of the stretches that are not sections. */
    names: {
      elfHeader: "ELF header",
      programHeaderTable: "Program header table",
      sectionHeaderTable: "Section header table",
      peHeaders: "Headers",
      overlay: "Data after the last section",
      /** A section with no name, by its index in the section table. */
      section: (index: number): string => `Section ${index}`,
      /** A program header by its index from 0 and its type, as `LOAD`. */
      programHeader: (index: number, type: string): string => `Program header ${index} (${type})`,
    },
    /** The sentence over the drawing. `fileOnly` and `memoryOnly` are section
     *  names; a long list is cut to its first few and a count. */
    summary: (loaded: number, fileOnly: readonly string[], memoryOnly: readonly string[]): string => {
      const names = (list: readonly string[]): string =>
        list.length <= 4 ? list.join(", ") : `${list.slice(0, 3).join(", ")} and ${(list.length - 3).toLocaleString()} more`;
      const parts = [loaded === 0 ? "No section is loaded into memory." : `Loaded into memory: ${countText(loaded, "section")}.`];
      if (fileOnly.length > 0 && loaded > 0) parts.push(`In the file only: ${names(fileOnly)}.`);
      if (memoryOnly.length > 0) parts.push(`No bytes in the file: ${names(memoryOnly)}.`);
      return parts.join(" ");
    },
    /** Under the summary, when long gaps of unmapped addresses are cut out of
     *  the memory column. */
    cutNote: (bytes: string): string => `The memory column skips ${bytes} of unmapped addresses at the zigzag marks.`,
    linked: "Zoom both columns together",
    linkedTitle: "When off, the wheel zooms only the column under the pointer",
    reading: "Reading the section table…",
    failed: (message: string): string => `Could not read the headers: ${message}`,
    /** Why the headers could not be read, after `failed`. */
    missing: {
      elfHeader: "the ELF header is missing",
      peHeader: "the PE header is missing",
      optionalHeader: "the PE optional header is missing",
      imageBase: "the PE optional header has no image base",
      sectionTable: "the PE section table is missing",
      format: "not an ELF or PE file",
    },
    /** Hover card lines. `perms` is three letters, as `r-x`. */
    perms: (perms: string): string => `Permissions: ${perms}`,
    permsFrom: (perms: string, index: number, type: string): string => `Permissions: ${perms}, from program header ${index} (${type})`,
    permsFromFlags: (perms: string): string => `Permissions: ${perms}, from the section flags`,
    sectionFlags: (flags: string): string => `Section flags: ${flags}`,
    inFile: (at: string, size: string): string => `File: ${at}, ${size}`,
    noFileBytes: "File: no bytes, filled with zeros when loaded",
    inMemory: (at: string, size: string): string => `Memory: ${at}, ${size}`,
    /** A PE address is the image base plus the address relative to it,
     *  which is the number the section table states. */
    inMemoryRva: (at: string, size: string, rva: string): string => `Memory: ${at} (RVA ${rva}), ${size}`,
    notLoaded: "Memory: not loaded",
    noSection: "Not in any section",
    unmapped: "Unmapped addresses",
    unmappedRange: (from: string, to: string, size: string): string => `${from} to ${to}, ${size}`,
    notToScale: "Not drawn to scale",
    /** Beside a cut on the memory side. */
    cutLabel: (size: string): string => `${size} unmapped`,
    /** The hover card's foot: what a click on this part of the drawing selects. */
    click: {
      bytes: "Click to select its bytes",
      "section-header": "Click to select its section header",
      "section-entry": "Click to select its entry in the section table",
      "program-header": "Click to select its program header",
      "loading-header": "Click to select the program header that loads it",
      "image-base": "Click to select the image base field",
    },
  },
  /** The picture of an image file in its content card, and in the report's
   *  JPEG and PNG sections, with what is drawn over it (`viz/pixelgrid.ts`). */
  pixelGrid: {
    /** The buttons that choose what is drawn over the picture. */
    modesLabel: "Overlay",
    modes: {
      picture: "Picture only",
      blocks: "Blocks",
      /** The legend under the picture says per what: MCU or block. */
      bits: "Bits",
      restart: "Restart intervals",
      passes: "Passes",
    },
    channel: "Channel",
    allChannels: "All channels",
    opacity: "Opacity",
    /** Zooms so one pixel of the picture is one pixel of the screen. */
    actualSize: "Actual size",
    // ----- the hover card -----
    pixel: (x: number, y: number): string => `Pixel ${x.toLocaleString()}, ${y.toLocaleString()}`,
    /** A place the JPEG scan codes past the right or bottom edge of the
     *  picture, which every scan does to make up whole MCUs. */
    padding: (x: number, y: number): string => `Padding at ${x.toLocaleString()}, ${y.toLocaleString()}`,
    paddingNote: "Padding the encoder added to fill the last MCU. Not part of the picture.",
    decoded: (hex: string): string => `Colour as the browser decodes it: #${hex}`,
    /** Separated as the At cursor panel separates them. */
    samples: (values: readonly string[]): string => `Samples: ${values.join(" · ")}`,
    mcu: (x: number, y: number, bits: string): string => `MCU ${x.toLocaleString()}, ${y.toLocaleString()}: ${bits}`,
    block: (channel: string, x: number, y: number, bits: string): string => `${channel} block ${x.toLocaleString()}, ${y.toLocaleString()}: ${bits}`,
    interval: (n: number, of: number): string => `Restart interval ${(n + 1).toLocaleString()} of ${of.toLocaleString()}`,
    scanline: (pass: number | null, row: number, filter: string): string =>
      pass === null ? `Scanline ${row.toLocaleString()}, filter ${filter}` : `Pass ${pass}, scanline ${row.toLocaleString()} of the pass, filter ${filter}`,
    /** The foot of a JPEG pixel's card: where the bits a click selects
     *  start, the MCU's or, with one channel's bits shown, its block's. */
    mcuStarts: (address: string): string => `MCU starts at ${address}`,
    blockStarts: (channel: string, address: string): string => `${channel} block starts at ${address}`,
    /** The foot of a PNG pixel's card: where its samples are. */
    inUnfiltered: (address: string): string => `${address} in the unfiltered image data`,
    // ----- the legend under the picture -----
    heatAll: "Bits per MCU:",
    heatChannel: (channel: string): string => `Bits per ${channel} block:`,
    heatClass: (from: number, to: number): string => `${from.toLocaleString()}–${to.toLocaleString()}`,
    passesLead: "Adam7 pass:",
    restartLead: (n: number): string => `Restart intervals of ${countText(n, "MCU")}, alternating light and dark`,
    blocksLead: (channel: string, bw: number, bh: number, mw: number, mh: number): string =>
      `Thin lines: ${channel} blocks of ${bw} × ${bh} pixels. Thick lines: MCUs of ${mw} × ${mh} pixels.`,
    /** No channel is subsampled, so a block of any channel is an MCU. */
    blocksSame: (mw: number, mh: number): string => `Lines: MCUs of ${mw} × ${mh} pixels, each holding one 8 × 8 block of every channel.`,
    filtersLead: "Scanline filter:",
    filterItem: (filter: string, n: number): string => `${filter} (${countText(n, "scanline")})`,
    /** Says what the strip down the left of a PNG is. */
    stripOne: "The strip on the left shows the filter of each scanline.",
    stripPasses: "The strip on the left shows the filter of each scanline, in one column for each pass, 1 to 7.",
    stripCut: (shown: number, total: number): string => `Filters shown for the first ${shown.toLocaleString()} of ${countText(total, "scanline")}.`,
    /** The caption of the picture in the report's PNG section. */
    pngFigureLead: (interlaced: boolean): string =>
      interlaced ? "The Adam7 pass that stores each pixel, drawn over the picture. Lower the opacity to see the picture." : "The picture, pixel for pixel.",
    pngFigureCaption: "Hover a pixel for its stored samples and its scanline. Click a pixel to show its samples in the At cursor panel.",
    /** Under the picture while what is drawn over it is read: a JPEG's scan,
     *  or a PNG's scanlines. */
    readingScan: "Reading the scan to draw over the picture…",
    readingScanlines: "Reading the scanlines to draw over the picture…",
    alt: (w: number, h: number): string => `The picture, ${w.toLocaleString()} × ${h.toLocaleString()} pixels`,
  },
  /** A run of numbers as a plot (`viz/valueplot.ts`): a line per channel, or
   *  a grid of colours for a run with two dimensions. */
  valuePlot: {
    /** The listing heading's button, and what it does. */
    button: "Plot",
    buttonTitle: (count: number, unit: string): string => `Plot all ${countText(count, unit)} in the pane beside the listing`,
    /** The list pane's two ways of showing its list. */
    paneRows: "List",
    paneRowsTitle: (unit: string): string => `Show one row per ${unit}`,
    panePlot: "Plot",
    panePlotTitle: "Show the values as a plot",
    /** While the bytes of the run are still arriving. */
    reading: "Reading the values…",
    /** In place of the plot when uPlot's module did not arrive (a dropped
     *  connection, or a chunk gone after a deploy). No Try again button:
     *  Chrome keeps a failed module import and answers a second import of it
     *  with the same failure, so only a reload asks the server again. */
    loadFailed: "Couldn't load the plotting library. Reload the page to try again.",
    /** A run longer than the plot reads. */
    firstOf: (shown: number, total: number, unit: string): string =>
      `Plotting the first ${shown.toLocaleString()} of ${countText(total, unit)}`,
    /** Hover card over the line. The title is the element's number in its run,
     *  counted from 0 as the listing counts, and its time when the run has a
     *  rate. */
    at: (word: string, index: number): string => `${word.charAt(0).toUpperCase()}${word.slice(1)} ${index.toLocaleString()}`,
    atTime: (word: string, index: number, seconds: string): string =>
      `${word.charAt(0).toUpperCase()}${word.slice(1)} ${index.toLocaleString()} at ${seconds}`,
    /** One channel's value, or the one value of a run with one channel. */
    channelValue: (channel: string, value: string): string => `${channel}: ${value}`,
    oneValue: (value: string): string => `Value: ${value}`,
    /** The card's title over a run that is not a table: the element's index,
     *  as the listing writes it. */
    index: (index: number): string => `[${index.toLocaleString()}]`,
    /** When one pixel of the line stands for several elements, the card says
     *  which, and the lowest and highest of them, which is what the line drawn
     *  there shows. */
    inPixel: (word: string, from: number, to: number): string =>
      `In this pixel, ${plural(word)} ${from.toLocaleString()} to ${to.toLocaleString()}:`,
    channelRange: (channel: string, low: string, high: string): string => `${channel}: ${low} to ${high}`,
    oneRange: (low: string, high: string): string => `Lowest ${low}, highest ${high}`,
    /** The muted foot of the card: where the element is and what type. */
    where: (offset: string, type: string): string => `${offset} · ${type}`,
    /** A miniSEED record's decoded samples in the At cursor panel. A sample of
     *  a Steim record is a sum of differences, so it is at no one place; the
     *  card names the 64-byte frame its difference was read from, which is
     *  what a click selects, and the offset is where that frame starts.
     *  Sample 0 is stored whole, as the forward integration constant in the
     *  second word of frame 0, and its card says so ("forward integration
     *  constant" is the samples panel's name for it). */
    samplesTitle: "Decoded samples",
    fromFrame: (frame: number, offset: string): string => `Difference read from frame ${frame.toLocaleString()}, which starts at ${offset}`,
    fromConstant: (offset: string): string => `Read from the forward integration constant at ${offset}`,
    /** The choice over a run with two dimensions. */
    grid: "Grid",
    gridTitle: "Show the values as a grid of colours, one cell per value",
    line: "Line",
    lineTitle: "Show the values as one line, in the order they are stored",
    /** Over the grid: its shape, in the order the values are stored. */
    shape: (rows: number, columns: number): string =>
      `${countText(rows, "row")} of ${countText(columns, "value")}`,
    /** Over the grid when it is drawn smaller than one pixel a value. `n` is
     *  the most values any one pixel averages; a pixel at the grid's edge, or
     *  where the cells do not divide evenly, averages fewer. */
    meanOf: (n: number): string => `Each pixel shows the mean of up to ${n.toLocaleString()} values`,
    /** The colour scale's range. */
    rangeFull: "Full range",
    rangeFullTitle: "Colours run from the lowest value to the highest",
    rangeClip: "Middle 99%",
    rangeClipTitle: "Colours run over the middle 99% of values; values outside that take the end colours",
    /** Hover card over the grid. */
    cell: (row: number, column: number): string => `Row ${row.toLocaleString()}, column ${column.toLocaleString()}`,
    /** The foot of a card over one element: its index in the run, counted
     *  from 0 as the listing counts, where it is, and its type. */
    element: (index: number, offset: string, type: string): string => `[${index.toLocaleString()}] · ${offset} · ${type}`,
    cellMean: (n: number, value: string): string => `Mean of ${n.toLocaleString()} values: ${value}`,
  },
  structLayout: {
    /** The listing heading's button, beside `bytes`, `list` and `table`. */
    button: "layout",
    buttonTitle: (name: string): string => `Show the byte layout of ${name}: each field at its offset, gaps between fields marked`,
    buttonTitleOn: (name: string): string => `Show the fields of ${name} as a list again`,
    /** The figure's heading. A struct layout is what pahole prints. */
    title: (name: string): string => `Struct layout of ${name}`,
    rowWidth: "Bytes per row",
    rowWidthTitle: (n: number): string => `${n} bytes per row`,
    /** The summary line under the heading, its parts joined with ` · `. */
    size: (bytes: number, fields: number): string => `${countText(bytes, "byte")} in ${countText(fields, "field")}`,
    /** For a list whose elements are all one size: `4 segments, each 56
     *  bytes in 8 fields`. */
    elementsEach: (count: number, noun: string, bytes: number, fields: number): string =>
      `${countText(count, noun)}, each ${countText(bytes, "byte")} in ${countText(fields, "field")}`,
    padding: (bytes: number): string => `${countText(bytes, "byte")} padding`,
    /** Bytes no field anywhere covers, in the word the hex view and the
     *  listing use for them (`GAP_LABEL`). */
    unmapped: (bytes: number): string => `${countText(bytes, "byte")} ${GAP_LABEL}`,
    noGaps: "no gaps between fields",
    misaligned: (n: number): string => countText(n, "misaligned number"),
    /** Inside a gap's box: the full label, and the one used when it does not
     *  fit. */
    gapShort: (bytes: number): string => `${bytes} B`,
    gapPaddingNext: (next: string, align: number): string => `No field covers these bytes. After them, ${next} starts at a multiple of ${align} bytes.`,
    gapPaddingTail: (name: string, align: number): string => `No field covers these bytes. They make ${name} a multiple of ${align} bytes long.`,
    gapUnread: "No field covers these bytes.",
    /** A gap in this structure that fields elsewhere in the file are read
     *  from: `224 bytes of program_headers`. */
    gapOf: (bytes: number, owner: string): string => `${countText(bytes, "byte")} of ${owner}`,
    gapOfOthers: (bytes: number): string => `${countText(bytes, "byte")} of other parts of the file`,
    gapOther: (name: string, owners: readonly string[]): string => `Not part of ${name}. Fields of ${owners.slice(0, 3).join(", ")}${owners.length > 3 ? ` and ${owners.length - 3} more` : ""} are read from these bytes.`,
    /** In the summary line, for those gaps. Not "in other fields", which
     *  reads as more fields of this structure and invites adding the count to
     *  the size before it. */
    other: (bytes: number): string => `${countText(bytes, "byte")} belong to other parts of the file`,
    /** On a field the format itself calls padding. */
    namedPadding: "The format calls this field padding",
    /** Hover card lines for a field. `rel` is an offset like `+0x08`, and
     *  `record` is the name of the structure the rows count from. */
    fromStart: (rel: string, record: string, size: string): string => `${rel} from the start of ${record} · ${size}`,
    /** For a member of a structure inside the record: its offset in that
     *  structure as well. */
    inGroup: (rel: string, group: string): string => `${rel} from the start of ${group}`,
    aligned: (align: number): string => `Aligned to ${align} bytes`,
    notAligned: (bytes: number, rel: string): string => `Not aligned: ${bytes}-byte number at ${rel}`,
    /** A break standing for rows that are wholly one field. */
    folded: (rows: number, name: string, bytes: number): string => `${countText(rows, "more row")} of ${name} (${countText(bytes, "byte")})`,
    /** The same for rows that are wholly one gap, whose box says what it is. */
    foldedGap: (rows: number, bytes: number): string => `${countText(rows, "more row")} (${countText(bytes, "byte")})`,
    /** A row's key, when more names are keyed than fit beside it. */
    keyMore: (n: number): string => `+${n} more`,
    /** Under the figure: fields of the structure stored somewhere else. */
    placed: "Fields read from elsewhere in the file:",
    reading: "Reading the fields…",
    tooLarge: (size: string, limit: string): string => `Too large to draw as rows of bytes: ${size} (the limit is ${limit})`,
  },
  icicle: {
    /** The treemap heading's tooltip while the panel shows In order, where
     *  `TREEMAP.what` ("every box's area is its share") is not true. */
    what: "The file's structure in file order. Each bar spans the bytes of one field, at its offset in the file, and each row down shows the fields inside the bars above it. Click a bar to go to its bytes. Double-click to open it.",
    /** Under the picture, in place of the treemap's hint. The wheel and the
     *  drag are said once, since nothing else in the rail zooms. */
    hint: "Click a bar to go to its bytes. Double-click to open it. Scroll to zoom, drag to pan.",
    /** For a screen reader, on the canvas. */
    label: (name: string): string => `Fields of ${name} in file order`,
    /** A bar of bytes inside a structure that none of its fields covers. */
    gapDetail: "No field covers these bytes",
    /** A bar standing for neighbouring fields too narrow to draw one by one.
     *  Its name is the count, in the structure's own word for its children,
     *  and `noun` is that word. */
    foldDetail: (noun: string): string => `These ${plural(noun)} are too narrow to draw separately. Double-click to zoom in.`,
    /** On a structure with invalid values somewhere under it, which its bar
     *  marks with a red edge. "Invalid" is the listing's word for them. */
    wrongInside: (n: number): string => `${n.toLocaleString()} invalid ${n === 1 ? "value" : "values"} inside`,
    /** A structure whose children are not in file order and too many to read
     *  all of, so only the first ones are drawn and zooming in will not show
     *  the rest. */
    unread: (shown: number, total: number, noun: string): string =>
      `Showing the first ${shown.toLocaleString()} of ${countText(total, noun)}. The ${plural(noun)} are not stored in file order, so the rest are not drawn.`,
  },
  /**
   * The lineage breadcrumb (`viz/lineage.ts`): which compressed runs and
   * joined streams a tab, or the field under the cursor, sits inside, from the
   * file down. "Unpacked" and "joined" are the words the listing and the
   * report already use for the two ways a stream is made.
   */
  lineage: {
    /** Heading of the At cursor section listing those streams, the file
     *  first and the one holding the field last. */
    title: "File and streams this field is in",
    /** A tab's title: the streams' names, outermost first, as the At cursor
     *  trail joins its steps. */
    tabTitle: (names: readonly string[]): string => names.join(" › "),
    /** The line under an unpacked stream's name: the stream's own size
     *  first, since the row is the stream, then the run it came from. The
     *  address at the end is a link to the run, so the line is drawn as this
     *  and then the address: `48 bytes decoded from 18 bytes of deflate at
     *  @0x2`. "Decoded" covers inflating and a PNG's unfiltering alike. */
    unpackedBefore: (outBits: number, inBits: number, codec: string): string =>
      `${bitSizeText(outBits)} decoded from ${bitSizeText(inBits)} of ${codec} at `,
    /** The same in one string, for the hover card. */
    unpacked: (inBits: number, codec: string, at: string, outBits: number): string =>
      `${bitSizeText(outBits)} decoded from ${bitSizeText(inBits)} of ${codec} at ${at}`,
    /** In place of those for a run stored without compression (a zip entry's
     *  `stored` method), which is the same bytes out as in. */
    storedBefore: (bits: number): string => `${bitSizeText(bits)} stored at `,
    stored: (bits: number, at: string): string => `${bitSizeText(bits)} stored at ${at}`,
    /** The line under a joined stream's name. `parts` is null when the core
     *  has not said how many. */
    joined: (outBits: number, parts: number | null): string =>
      parts === null
        ? `${bitSizeText(outBits)} joined from several parts`
        : parts === 1
          ? `${bitSizeText(outBits)} in one part`
          : `${bitSizeText(outBits)} joined from ${countText(parts, "part")}`,
    /** In the hover card of a joined stream: the run its first byte is in,
     *  named as the listing names it (`chunks[2].image_data`). */
    firstPart: (label: string): string => `First part: ${label}`,
    /** In the hover card of a stream called by the name of the file it holds,
     *  when that name is written in the outer file: `Name from:
     *  members[0].name in x.avro.gz` for a gzip header's name. `field` is
     *  the field as the template text writes it. */
    nameFromField: (field: string, outer: string): string => `Name from: ${field} in ${outer}`,
    /** The same when the outer file writes no name and it was made from the
     *  outer file's own name: `Name guessed from: x.avro.gz, with .gz
     *  removed`, or for a `.tgz`, `with .tgz changed to .tar`. "Guessed",
     *  since nothing in the file says so. */
    nameGuessed: (outer: string, suffix: string, replacement: string): string =>
      replacement === ""
        ? `Name guessed from: ${outer}, with ${suffix} removed`
        : `Name guessed from: ${outer}, with ${suffix} changed to ${replacement}`,
    /** The foot of a hover card: where the run is, in the stream or file one
     *  row up. */
    where: (at: string, parent: string): string => `${at} in ${parent}`,
    /** Beside the name of the stream the tab shows. */
    thisTab: "this tab",
    /** On the name of a stream with no tab yet, which opens one. */
    open: (name: string): string => `Open ${name} in its own tab`,
    /** On the name of the file, or of a stream whose tab is open. */
    goToTab: (name: string): string => `Go to the tab for ${name}`,
    /** On the address of a run. */
    goToRun: (parent: string): string => `Go to these bytes in ${parent}`,
  },
} as const;

/** The tabs at the top of the right sidebar, and the Template tab's text. */
export const SIDEBAR = {
  atCursor: "At cursor",
  template: "Template",
  noTemplate: "No template for this file.",
  /** On the Template tab's marked line, after the number type it is about,
   *  when the field was read through a `same as ..., but big-endian` line and
   *  its numbers are in the other byte order from the one the line writes. */
  readAs: (order: "big" | "little"): string => `read as ${order}-endian`,
  /** Beside the Template tab's copy button, while the line just clicked is
   *  marked, when the click found no such field in this file: its switch arm
   *  is not the one taken, its list is empty, or it is optional and absent. */
  notInFile: "Not in this file",
  /** The same, when the field is in a switch arm the file does not take and
   *  the switch is read once: `Not in this file: cputype is 0x1000007`. The
   *  field the switch reads and its value are written as the template writes
   *  them, so the reader can find them on the lines above. */
  notInFileIs: (on: string, value: string): string => `Not in this file: ${on} is ${value}`,
  /** The same, when the switch is read more than once (inside a list) and no
   *  read takes the arm: `Not in this file: command is never 1`. `keys` are the
   *  arm's keys as written, at most three. */
  notInFileNone: (on: string, keys: readonly string[]): string =>
    `Not in this file: ${on} is never ${keys.length < 2 ? (keys[0] ?? "") : `${keys.slice(0, -1).join(", ")} or ${keys.at(-1) ?? ""}`}`,
  /** The same, when the search stopped after `n` elements of the list `list`
   *  (a node's name as the Listing shows it), which has more. The list is
   *  named because the clicked field may be a list itself, and "elements"
   *  alone would read as its own. */
  notInFirst: (n: number, list: string): string =>
    list === "" ? `Not found in the first ${n.toLocaleString()} fields` : `Not found in the first ${n.toLocaleString()} elements of ${list}`,
  /** The Template tab's copy button, as its tooltip and accessible name. */
  copyTemplate: "Copy the template text",
  /** Beside the Template tab's copy button, after the template text was put
   *  on the clipboard. The button says what was copied. */
  copied: (lines: number): string => `Copied ${lines.toLocaleString()} lines.`,
  /** In the same place, when the clipboard refused the text. Short enough to
   *  fit between the tabs and the button. */
  copyFailed: "Couldn't copy.",
} as const;

/** The page inside another app's iframe (`/?embed`, embed.ts). */
export const EMBED = {
  /** The toolbar button that shows the controls a phone-width toolbar has no
   *  room for: file name and size, file type, Go to offset, Dependencies and
   *  settings. */
  more: "More",
} as const;

/** The decoded pane beside the hex view (`decodedpane.ts`): what the bytes at
 *  the cursor decode to, on a wide window. */
export const DECODEDPANE = {
  /** The folded pane's bar, and the pane's heading while it has nothing to
   *  show. */
  name: "Decoded",
  /** The folded bar's tooltip. */
  openTitle: "Show the table, picture or unpacked data at the cursor, beside the bytes",
  /** The same bar, disabled, when the window has no room for the pane beside
   *  a whole row of bytes. */
  noRoom: "No room for the decoded pane. Widen the window or collapse a side panel.",
  /** The arrow in the pane's heading that folds it, as its tooltip and
   *  accessible name. The side panels' arrows say the same. */
  close: "Collapse",
  /** The handle between the At cursor panel and the pane, as its accessible
   *  name and tooltip. */
  resize: "Drag to change the decoded pane's width",
  /** In the pane when the field at the cursor is not in a compressed run, a
   *  record list or a picture. It names what the pane shows otherwise. */
  nothing: "No table, picture or unpacked data at the cursor.",
  /** After the name in the pane's heading: what kind of thing is shown.
   *  `out` is the codec's word for its output: `unpacked`, `extracted`. */
  text: (out: string, size: string): string => `${out} text, ${size}`,
  bytes: (out: string, size: string): string => `${out} bytes, ${size}`,
  picture: (out: string, size: string): string => `${out} picture, ${size}`,
  table: "table",
  filePicture: "picture",
  /** The heading's button that opens what the pane shows as a tab of its
   *  own, where there is room for all of it. */
  openTab: "Open in a tab",
  /** The status line's message for a key or an undo that would edit, pressed
   *  while the pane has the keyboard. */
  readOnly: "The decoded pane is read-only",
  /** In the status bar in place of the hex view's Overwrite and Hex, while
   *  the pane has the keyboard. */
  hasKeyboard: "Decoded pane, read-only",
  /** In the pane while the bytes at the cursor are read from the file, before
   *  it is known what they are. */
  loadingCursor: "Loading the bytes at the cursor…",
  /** In the pane while the bytes of the run are read from the file. */
  loading: (name: string): string => `Loading ${name} from the file…`,
  /** In the pane while a large run is unpacked a part at a time. `percent`
   *  is how much of the packed data has been read, `size` what it has come
   *  to so far, or null while nothing has been unpacked. */
  unpacking: (name: string, percent: string, size: string | null): string =>
    size === null ? `Unpacking ${name}… ${percent} of the packed data read.` : `Unpacking ${name}… ${percent} of the packed data read, ${size} unpacked so far.`,
  /** In the pane for a run that would not unpack. `why` is the core's reason
   *  (`refusedText`): `too large to unpack (over 64 MiB packed)`. */
  refused: (name: string, why: string): string => `${name} was not unpacked: ${why}.`,
  /** The same where the core's reason is only that unpacking failed. `codec`
   *  is the run's type: `deflate`. */
  damaged: (name: string, codec: string): string => `${name} was not unpacked: its packed data could not be read as ${codec}.`,
  /** In the pane when reading the run's bytes from the file failed, or the
   *  run needs more of the file in memory at once than the editor keeps. */
  failed: (name: string, reason: string): string => `Couldn't unpack ${name}: ${reason}`,
  tooMuchAtOnce: (resident: string): string => `it needs more than ${resident} of the file in memory at once`,
  notOpened: "its bytes could not be read",
  /** In the pane for a run that unpacks to nothing. */
  empty: (name: string): string => `${name} is empty: 0 bytes.`,
} as const;
