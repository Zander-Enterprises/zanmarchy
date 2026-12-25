// What a card says of a change besides its lines.
import { hasBoxes, pathHasBoxes } from "../chat/judged";
import type { CardLines, Form } from "../chat/protocol";
import type { Line } from "../git/changes/protocol";

const counted = (count: number) => `${count.toLocaleString("en")} ${count === 1 ? "line" : "lines"}`;

export const countOf = ({ added, removed }: { added: number; removed: number }) =>
  `${counted(added)} added, ${counted(removed)} removed.`;

/** How long a new yes takes no press: one already on its way would meet it. */
export const HOLD = 1000;

/** A change that would leave a file that is there as it is. */
export const isUnchanged = ({ before, added, removed }: CardLines) => before !== null && added + removed === 0;

const ENDINGS: Record<Form["ending"], string> = {
  none: "no line breaks",
  unix: "Unix line breaks (LF)",
  windows: "Windows line breaks (CRLF)",
  mixed: "both kinds of line break",
};

const wouldHave = (ending: Form["ending"]) => `It would have ${ENDINGS[ending]}.`;

function newFileNotes({ bom, ending, final_newline }: Form): string[] {
  const notes: string[] = [];
  if (ending === "windows" || ending === "mixed") notes.push(wouldHave(ending));
  if (final_newline === false) notes.push("It would end without a line break.");
  if (bom) notes.push("It would have an invisible mark at its start (a byte-order mark).");
  return notes;
}

function endingNotes(before: Form, after: Form): string[] {
  if (after.ending === "none") return [];
  // Nothing there to compare with, so say which breaks it would get.
  if (before.ending === "none") return [wouldHave(after.ending)];
  if (before.ending !== after.ending) {
    return [`It has ${ENDINGS[before.ending]} now, and would have ${ENDINGS[after.ending]}.`];
  }
  return after.ending === "mixed" ? ["It has both kinds of line break, and still would."] : [];
}

function lastBreakNotes(before: Form, after: Form): string[] {
  // An empty text has no last line to say this of.
  if (before.final_newline === null || after.final_newline === null) return [];
  if (before.final_newline === after.final_newline) {
    return after.final_newline ? [] : ["It still would end without a line break."];
  }
  if (after.final_newline) return ["A line break would be added at its end."];
  return ["The line break at its end would be removed."];
}

function markNotes(before: Form, after: Form): string[] {
  if (before.bom === after.bom) return [];
  const mark = "invisible mark at its start (a byte-order mark)";
  return [after.bom ? `An ${mark} would be added.` : `The ${mark} would be removed.`];
}

/** What Rook put back of the file's style, which the engine's text left out. */
export function keptNotes({ kept }: CardLines): string[] {
  const notes: string[] = [];
  if (kept.windows_endings) notes.push("Rook kept the file's Windows line breaks (CRLF), which the engine left out.");
  if (kept.start_mark) notes.push("Rook kept the file's invisible start mark (a byte-order mark), which the engine left out.");
  return notes;
}

/** Said of a file whose name or path has a box, which is there before anything is opened. */
export function nameNotes(path: string): string[] {
  return pathHasBoxes(path)
    ? [
        "This file's name or path holds characters that are hidden or only look like others, or a name in it ends in a blank: each has a box around it.",
      ]
    : [];
}

/** A line's text, less the mark that the file starts with and still would, on the first line. */
function pastTheFilesMark({ before, after }: CardLines, { old, new: next, text }: Line): string {
  const onFirstLine = (old ?? 1) === 1 && (next ?? 1) === 1;
  return before?.bom && after.bom && onFirstLine ? text.replace(/^\ufeff/, "") : text;
}

/** Said before the lines are opened, so that nobody has to go looking for a box. */
function boxNotes(change: CardLines): string[] {
  const boxed = change.hunks.some(({ lines }) => lines.some((line) => hasBoxes(pastTheFilesMark(change, line))));
  return boxed ? ["Some characters in these lines are hidden or only look like others: the review puts a box around each."] : [];
}

function styleNotes(change: CardLines): string[] {
  const { before, after } = change;
  if (!before) return newFileNotes(after);
  return [
    ...keptNotes(change),
    ...endingNotes(before, after),
    ...lastBreakNotes(before, after),
    ...markNotes(before, after),
  ];
}

/** What the lines don't plainly show: what is boxed in them, and how the file would be written. */
export const notesOn = (change: CardLines): string[] => [...boxNotes(change), ...styleNotes(change)];
