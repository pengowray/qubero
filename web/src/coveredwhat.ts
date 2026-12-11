import type { FieldCheck, TemplateNode } from "./doc.ts";
import { CHECKED } from "./strings.ts";

/**
 * What a sum over bytes of the file is a sum of, in words, or null where the
 * shape of the file does not say: a PNG chunk, a FLAC frame, a card's
 * application directory, either header of a 7z archive. Only the data of an
 * archive's entry can be called the entry's stored data.
 *
 * The core says where the bytes are; only the reader's own vocabulary says
 * what they are, and it depends on where the field sits. A check on a field
 * inside a record whose name says `head` covers that record's header, which is
 * true of every format that has one, so this is read off the field's path and
 * name rather than off the format's name. A field at the top of the file sits
 * in no record, and all that can be said of one there is whether it covers
 * every byte before it. The trailing SHA-1 of a git index does. A 7z's
 * `next_header_crc` covers a header at the other end of the file.
 */
export function coveredWhat(
  path: readonly number[],
  n: Pick<TemplateNode, "name" | "offset_bits">,
  check: Pick<FieldCheck, "over" | "place" | "blanked" | "stored_data">,
): string | null {
  // A sum whose own bytes are among the ones it covers is sealing the record
  // it is part of, not that record's contents. Tar is the one format here that
  // does it, and 512 bytes described as `this entry's stored data` would be
  // false twice over: none of the data is in them, and all of the header is.
  //
  // `this header` holds for tar and would not hold for an Ogg page or a PE
  // image, neither of which has a check declared yet. When one does, the noun
  // is the template's to say rather than this function's to guess.
  if (check.blanked !== null) return CHECKED.header;
  if (path.length > 1 && n.name.includes("head")) return CHECKED.header;
  if (check.stored_data) return CHECKED.file;
  if (path.length > 1 || check.over === null || check.place !== null) return null;
  const [at, length] = check.over;
  return at === 0 && (at + length) * 8 === n.offset_bits ? CHECKED.upTo : null;
}
