// How a line or a path that the owner judges is shown: everything that only looks
// like something else is written out, and a line is cut into what can be laid out.
import { INVISIBLE, oneLine, writtenOut } from "./text";

// Spaces other than the ordinary one, and what is drawn as nothing or as a space.
// The same as LOOKALIKE in src-tauri/src/change/marks.rs; a test compares them,
// and also the letter lists below with those there.
// U+FE0F only picks how an emoji or a keycap looks; anywhere else it shows as nothing. Digits, # and *
// count as emoji to Unicode, so they are named apart: only in a keycap does it change them.
const LOOKALIKE =
  /[\u00a0\u1680\u17b4\u17b5\u2000-\u200a\u202f\u205f\u2800\u3000\ufff0-\ufffb]|(?<!\p{Extended_Pictographic}|\p{Emoji_Modifier}|[0-9#*](?=\ufe0f\u20e3))\ufe0f/u;

const JUDGED = new RegExp(`${INVISIBLE.source}|${LOOKALIKE.source}`, "gu");

// Latin letters.
const LATIN = /[A-Za-z\u00aa\u00ba\u00c0-\u00d6\u00d8-\u00f6\u00f8-\u02af\u1d00-\u1d7f\u1e00-\u1eff\u2c60-\u2c7f\ua720-\ua7ff\uab30-\uab6f]/u;
// The alphabets with letters that pass for Latin ones: Greek, Coptic, Cyrillic, Armenian, Cherokee and Lisu.
const OTHER_ALPHABETS =
  /[\u0370-\u03ff\u0400-\u052f\u0531-\u058a\u13a0-\u13ff\u1c80-\u1c8f\u1f00-\u1fff\u2c80-\u2cff\u2de0-\u2dff\ua4d0-\ua4ff\ua640-\ua69f\uab70-\uabbf\u{1e030}-\u{1e08f}]/u;
// Full-width and mathematical letters, which pass for plain ones wherever they stand.
const WIDE_AND_MATH =
  /[\u2102\u210a-\u2113\u2115\u2119-\u211d\u2124\u2128\u212a-\u212d\u212f-\u2131\u2133\u2134\u213c-\u213f\u2145-\u2149\uff21-\uff3a\uff41-\uff5a\u{1d400}-\u{1d7ff}]/u;
// Full-width digits, which pass for plain ones too. Unlike the letters, they don't make a word Latin.
const WIDE_DIGITS = /[\uff10-\uff19]/u;
// What holds a word together besides its letters and what can't be seen: digits, _, marks on letters
// and what is drawn as nothing.
const WORD_JOINERS = /[0-9_\u0300-\u036f\u17b4\u17b5\u1ab0-\u1aff\u1dc0-\u1dff\u20d0-\u20ff\ufe0f\ufe20-\ufe2f\ufff0-\ufffb]/u;

/** What stands between the brackets of a pattern that is one [...] class, to be joined with others. */
export function inside({ source }: RegExp): string {
  // Escapes are set aside first, so that \] doesn't count as a bracket.
  if (!/^\[(?!\^)[^[\]]*\]$/.test(source.replace(/\\./g, ""))) throw new Error(`Not a single [...] class: ${source}`);
  return source.slice(1, -1);
}

// One class and not a group of alternatives: WebKit gives up on a repeated group over a long word.
export const WORD = new RegExp(
  `[${[LATIN, OTHER_ALPHABETS, WIDE_AND_MATH, WIDE_DIGITS, WORD_JOINERS, INVISIBLE].map(inside).join("")}]+`,
  "gu",
);
const either = (...lists: RegExp[]) => lists.map((list) => list.source).join("|");
// A word without one of these holds nothing to mark.
const SUSPECT = new RegExp(either(OTHER_ALPHABETS, WIDE_AND_MATH, WIDE_DIGITS), "u");

interface Found {
  at: number;
  text: string;
  what: "hidden character" | "look-alike letter";
}

/** Letters that pass for others: full-width and mathematical ones and full-width digits, and those of
 * another alphabet in a word that has Latin ones too. Counted as in src-tauri/src/change/marks.rs. */
function lookalikesIn(line: string): Found[] {
  const found: Found[] = [];
  for (const { 0: word, index } of line.matchAll(WORD)) {
    if (!SUSPECT.test(word)) continue;
    // In code, the letter of \n, \r and \t belongs to the escape, not to the word that follows.
    const own = line[index - 1] === "\\" ? word.replace(/^[nrt]/, "") : word;
    const hasLatin = LATIN.test(own) || WIDE_AND_MATH.test(own);
    let at = index;
    for (const text of word) {
      if (WIDE_AND_MATH.test(text) || WIDE_DIGITS.test(text) || (hasLatin && OTHER_ALPHABETS.test(text))) {
        found.push({ at, text, what: "look-alike letter" });
      }
      at += text.length;
    }
  }
  return found;
}

/** Everything in a line that gets a box, in order. */
function boxedIn(line: string): Found[] {
  const hidden = [...line.matchAll(JUDGED)].map(
    ({ 0: text, index }): Found => ({ at: index, text, what: "hidden character" }),
  );
  return [...hidden, ...lookalikesIn(line)].sort((one, other) => one.at - other.at);
}

/** Whether a line has a character that gets a box. */
export const hasBoxes = (line: string) => boxedIn(line).length > 0;

/** `visible`, and also what only looks like a space or like nothing. */
export function judged(text: string): string {
  return text.replace(JUDGED, writtenOut);
}

/** The same for what must stay on one line, such as a path on a card. */
export function judgedLine(text: string): string {
  return oneLine(judged(text));
}

export interface Piece {
  text: string;
  /** What to say of a marked piece, which doesn't read as it looks. */
  mark?: string;
  /** A marked letter that passes for another. Its text is the letter itself. */
  isLookalike?: boolean;
  /** Right-to-left letters, to be shown on their own. */
  isApart?: boolean;
}

// A run of right-to-left letters and numbers, by the blocks Unicode keeps for them: the same as
// RIGHT_TO_LEFT in src-tauri/src/change/marks.rs.
const RIGHT_TO_LEFT = /([\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc\u{10800}-\u{10fff}\u{1e800}-\u{1efff}]+)/u;

// Such letters reorder what is around them without any control character, so each run is its own piece.
const rightToLeftApart = (text: string): Piece[] =>
  text
    .split(RIGHT_TO_LEFT)
    .map((part, index) => (index % 2 ? { text: part, isApart: true } : { text: part }))
    .filter((piece) => piece.text);

/** Text in pieces: what gets a box, and each run of right-to-left letters. */
function boxedPieces(text: string): Piece[] {
  const pieces: Piece[] = [];
  let taken = 0;
  const addUpTo = (at: number) => {
    for (const piece of rightToLeftApart(text.slice(taken, at))) pieces.push(piece);
  };
  for (const { at, text: found, what } of boxedIn(text)) {
    const mark = `${what} U+${found.codePointAt(0)?.toString(16).toUpperCase().padStart(4, "0")}`;
    addUpTo(at);
    // A look-alike letter stays as it is, so that the word it is in can still be read.
    pieces.push(what === "look-alike letter" ? { text: found, mark, isLookalike: true } : { text: writtenOut(found), mark });
    taken = at + found.length;
  }
  addUpTo(text.length);
  return pieces;
}

// The same, with the blanks at the end as one more marked piece.
function endMarkedPieces(text: string, what: "line" | "name"): Piece[] {
  // Counted from the end: a pattern such as /[ \t]*$/ takes minutes over a long run of blanks in a line.
  let end = text.length;
  while (text[end - 1] === " " || text[end - 1] === "\t") end--;
  const blanks = text.slice(end);
  const pieces = boxedPieces(text.slice(0, end));
  if (blanks) {
    const count = blanks.length === 1 ? "1 space or tab" : `${blanks.length} spaces or tabs`;
    pieces.push({ text: blanks, mark: `${count} at the end of the ${what}` });
  }
  return pieces;
}

/**
 * A line in pieces, so that what was written out and the blanks at its end can
 * be marked as such. Text that only reads like \u{202e} stays unmarked.
 */
export const piecesOf = (line: string): Piece[] => endMarkedPieces(line, "line");

const onOneLine = (pieces: Piece[]) => pieces.map((piece) => ({ ...piece, text: oneLine(piece.text) }));

/**
 * A file's or folder's name in pieces, with its tabs and line breaks written out. Blanks at its end
 * are marked, as the name would else read as the one without them.
 */
export const namePiecesOf = (name: string): Piece[] => onOneLine(endMarkedPieces(name, "name"));

/** A sentence that names files. Blanks at the end of a part of it are no name's. */
export const sentencePiecesOf = (sentence: string): Piece[] => onOneLine(boxedPieces(sentence));

/** Whether a card draws a box in this path. */
export const pathHasBoxes = (path: string) => path.split("/").some((name) => namePiecesOf(name).some((piece) => piece.mark));

// A browser can take minutes to lay out one very long line of some scripts, such as Chinese or
// Hebrew words, as the time grows with the square of the length. In stretches of about this many
// characters, each laid out on its own, it doesn't.
const STRETCH = 2000;

// Where to end a stretch: after a space if one is near, and never inside a character.
function cutAt(text: string, room: number): number {
  const spaced = text.lastIndexOf(" ", room - 1) + 1;
  if (spaced > room / 2) return spaced;
  const last = text.charCodeAt(room - 1);
  return last >= 0xd800 && last <= 0xdbff ? room - 1 : room;
}

// How many spaces and tabs the text starts with.
function blanksAt(text: string): number {
  let count = 0;
  while (text[count] === " " || text[count] === "\t") count++;
  return count;
}

/**
 * A line's pieces in stretches of about `size` characters. A marked piece stays whole, and blanks
 * stay with what stands before them, since a stretch of blanks alone would show as empty rows.
 */
export function stretchesOf(pieces: Piece[], size = STRETCH): Piece[][] {
  let stretch: Piece[] = [];
  const stretches = [stretch];
  let room = size;
  // Whether the stretch has anything to see.
  let hasInk = false;
  const add = (piece: Piece) => {
    stretch.push(piece);
    room -= piece.text.length;
  };
  // Before something to see that the stretch has no room for.
  const makeRoom = () => {
    if (hasInk) stretches.push((stretch = []));
    room = size;
    hasInk = false;
  };
  for (const piece of pieces) {
    let rest = piece.text;
    while (rest) {
      const blanks = piece.mark ? 0 : blanksAt(rest);
      if (blanks) {
        add({ ...piece, text: rest.slice(0, blanks) });
        rest = rest.slice(blanks);
        continue;
      }
      if (room <= 0) makeRoom();
      const cut = piece.mark || rest.length <= room ? rest.length : cutAt(rest, room);
      if (cut) {
        add({ ...piece, text: rest.slice(0, cut) });
        hasInk = true;
      }
      rest = rest.slice(cut);
      // What is left starts the next one.
      if (rest) room = 0;
    }
  }
  return stretches;
}
