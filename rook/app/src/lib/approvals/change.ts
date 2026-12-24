// What a card says of a change besides its lines.
import type { CardChange, Form } from "../chat/protocol";

const counted = (count: number) => `${count.toLocaleString("en")} ${count === 1 ? "line" : "lines"}`;

export const countOf = ({ added, removed }: CardChange) => `${counted(added)} added, ${counted(removed)} removed.`;

/** A change that would leave a file that is there as it is. */
export const isUnchanged = ({ before, added, removed }: CardChange) => before !== null && added + removed === 0;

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

/** What the lines don't plainly show about how the file would be written. */
export function notesOn({ before, after }: CardChange): string[] {
  if (!before) return newFileNotes(after);
  return [...endingNotes(before, after), ...lastBreakNotes(before, after), ...markNotes(before, after)];
}
