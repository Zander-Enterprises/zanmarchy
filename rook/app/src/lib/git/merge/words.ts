// What the merge view says. The sides are always named by their branches, and
// "ours" and "theirs" never stand alone.
import { visible } from "../../chat/text";
import type { Name } from "../changes/protocol";
import { count, files, nameOf } from "../changes/words";
import type { Outcome } from "../sync/words";
import type { Aborted, InConflict, Keep, Merged, MergeLook, Side } from "./protocol";

/** A side by its branch, or by the start of its commit's id. */
export const sideName = (side: Side) => (side.branch ? nameOf(side.branch) : side.commit.slice(0, 12));

const names = (all: Name[]) => all.map(nameOf).join("\n");

/** What stands for a branch in the dialog's list. */
export const branchKey = (isRemote: boolean, name: Name) => `${isRemote ? "there" : "here"} ${name.id}`;

/** What to do about the files in conflict. */
export const BY_HAND =
  "Press a button to keep one side. Or open a file and, at every place in it where Git put marker lines, edit the text until it reads as you want and delete the three marker lines (and a ||||||| line, if there is one). Then save the file and press Mark as settled.";

/**
 * Whose lines stand where in a file in conflict. It goes by position, because
 * the names Git writes on the marker lines differ with how a merge was begun.
 */
export const markerWords = (ours: string, theirs: string) =>
  `In a file, ${ours}'s lines follow <<<<<<<, and ${theirs}'s stand between ======= and >>>>>>>. What follows a ||||||| line, if there is one, up to =======, is the text from before both changed it.`;

export function conflictWords({ conflict }: InConflict, ours: string, theirs: string): string {
  const words = {
    both_modified: "changed on both",
    both_added: "added on both",
    both_deleted: "deleted or renamed on both",
    added_by_us: `only ${ours} has it under this name`,
    added_by_them: `only ${theirs} has it under this name`,
    deleted_by_us: `deleted on ${ours}, changed on ${theirs}`,
    deleted_by_them: `deleted on ${theirs}, changed on ${ours}`,
  };
  return words[conflict];
}

/** The sides to keep, each with what keeping it does to the file. */
export function choicesFor(file: InConflict, ours: string, theirs: string): { side: Keep; label: string }[] {
  if (!file.in_ours && !file.in_theirs) return [{ side: "ours", label: "Delete it" }];
  const label = (has: boolean, on: string) => (has ? `Keep ${on}'s version` : `Delete it, as on ${on}`);
  return [
    { side: "ours", label: label(file.in_ours, ours) },
    { side: "theirs", label: label(file.in_theirs, theirs) },
  ];
}

export function mergedWords(look: MergeLook, merged: Merged): Outcome {
  const from = visible(look.from_shown);
  const into = nameOf(look.into);
  if (merged === "nothing_new") return { isProblem: false, text: `${from} has nothing new, so nothing was merged.` };
  if ("stopped" in merged) {
    const { conflicts, note } = merged.stopped;
    const text = conflicts.length
      ? `The merge stopped: ${files(conflicts.length)} in conflict. Settle each one below, then finish the merge.`
      : "Git stopped before the merge commit. Finish or abort the merge below.";
    return { isProblem: false, text, note };
  }
  const { commits, undo, files: left } = merged.done;
  return {
    isProblem: false,
    text: `Merged ${from} into ${into}: ${count(commits, "commit")}. To undo it before you push, run this in a terminal: ${undo}`,
    differ: left.differ,
    note: left.note,
  };
}

export function abortedWords({ files: put, copies, stashed }: Aborted): Outcome {
  const words = [`Aborted the merge: ${files(put.length)} put back.`];
  if (copies.length) words.push(`As they were, these are in the Trash:\n${names(copies.map((one) => one.copy))}`);
  if (stashed) words.push("Changes that Git had put aside when the merge began are in the stash list now.");
  return { isProblem: false, text: words.join("\n") };
}
