// How a line or a path that the owner judges is shown: everything that only looks
// like something else is written out, and a line is cut into what can be laid out.
import { INVISIBLE, oneLine, writtenOut } from "./text";

// Spaces other than the ordinary one, and what is drawn as nothing or as a space.
// The same as LOOKALIKE in src-tauri/src/change/mod.rs; a test compares them.
// U+FE0F only picks how an emoji or a keycap looks; anywhere else it shows as nothing. Digits, # and *
// count as emoji to Unicode, so they are named apart: only in a keycap does it change them.
const LOOKALIKE =
  /[\u00a0\u1680\u17b4\u17b5\u2000-\u200a\u202f\u205f\u2800\u3000\ufff0-\ufffb]|(?<!\p{Extended_Pictographic}|\p{Emoji_Modifier}|[0-9#*](?=\ufe0f\u20e3))\ufe0f/u;

const JUDGED = new RegExp(`${INVISIBLE.source}|${LOOKALIKE.source}`, "gu");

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
  /** Right-to-left letters, to be shown on their own. */
  isApart?: boolean;
}

// A run of right-to-left letters and numbers, by the blocks Unicode keeps for them.
const RIGHT_TO_LEFT = /([\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc\u{10800}-\u{10fff}\u{1e800}-\u{1efff}]+)/u;

// Such letters reorder what is around them without any control character, so each run is its own piece.
const rightToLeftApart = (text: string): Piece[] =>
  text
    .split(RIGHT_TO_LEFT)
    .map((part, index) => (index % 2 ? { text: part, isApart: true } : { text: part }))
    .filter((piece) => piece.text);

/**
 * A line in pieces, so that what was written out and the blanks at its end can
 * be marked as such. Text that only reads like \u{202e} stays unmarked.
 */
export function piecesOf(line: string): Piece[] {
  // Counted from the end: a pattern such as /[ \t]*$/ takes minutes over a long run of blanks in a line.
  let end = line.length;
  while (line[end - 1] === " " || line[end - 1] === "\t") end--;
  const rest = line.slice(0, end);
  const blanks = line.slice(end);
  const pieces: Piece[] = [];
  let taken = 0;
  for (const found of rest.matchAll(JUDGED)) {
    const code = found[0].codePointAt(0)?.toString(16).toUpperCase().padStart(4, "0");
    for (const piece of rightToLeftApart(rest.slice(taken, found.index))) pieces.push(piece);
    pieces.push({ text: writtenOut(found[0]), mark: `hidden character U+${code}` });
    taken = found.index + found[0].length;
  }
  for (const piece of rightToLeftApart(rest.slice(taken))) pieces.push(piece);
  if (blanks) {
    const count = blanks.length === 1 ? "1 space or tab" : `${blanks.length} spaces or tabs`;
    pieces.push({ text: blanks, mark: `${count} at the end of the line` });
  }
  return pieces;
}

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
