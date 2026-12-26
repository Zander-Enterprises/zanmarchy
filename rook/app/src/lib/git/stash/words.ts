// The Stashes view's words for what the backend says, through `visible`.

import { visible } from "../../chat/text";
import { nameOf } from "../changes/words";
import type { Contents, Deleted, PutResult, Restored, Stash, StashFile } from "./protocol";

export const stashName = (stash: Stash) => visible(stash.title);

/** A date Git recorded, or an empty string when it has none. */
export const stashTime = (time: number | null) =>
  time === null ? "" : new Date(time * 1000).toLocaleString("en");

export interface StashEntry {
  key: string;
  file: StashFile;
  /** The file was new when the stash was made. */
  isNew: boolean;
}

/** Every file in a stash: what it changed, then what it added. */
export function filesOf(contents: Contents): StashEntry[] {
  const changed = contents.changed.files.map((file) => ({ key: `changed ${file.path.id}`, file, isNew: false }));
  const added = (contents.new?.files ?? []).map((file) => ({ key: `new ${file.path.id}`, file, isNew: true }));
  return [...changed, ...added];
}

export const contentsWords = (contents: Contents) =>
  `${(contents.changed.total + (contents.new?.total ?? 0)).toLocaleString("en")} ${
    contents.changed.total + (contents.new?.total ?? 0) === 1 ? "file" : "files"
  } in this stash.`;

/** Says what putting the changes aside did. */
export function putAsideWords(done: PutResult): string {
  const words = [`Put the changes aside as “${visible(done.stash.title)}”.`];
  if (done.copies.length > 0) {
    const copies = done.copies.map((one) => nameOf(one.copy)).join(", ");
    words.push(`The stash can't give these back exactly. As they were, they are in the Trash: ${copies}.`);
  }
  if (done.private.length > 0) {
    const names = done.private.map(nameOf).join(", ");
    words.push(`Only you could open these. Restoring the stash makes them readable for others: ${names}.`);
  }
  if (done.stayed.length > 0) {
    words.push(
      `Your changes are in the stash, but these files could not all be cleared from the folder. Nothing is lost: what changed since is still here. Don't delete that stash before you have looked at them.\n${visible(done.stayed.join("\n"))}`,
    );
  }
  if (done.still_staged) {
    words.push(
      `Your changes are in the stash and the files are cleared, but what was staged still shows as staged. ${visible(done.still_staged)}`,
    );
  }
  return words.join("\n");
}

/** Says what restoring a stash did, and that the stash was kept. */
export function restoredWords(done: Restored): string {
  const words: string[] = [];
  if (done.conflicts.length > 0) {
    const names = done.conflicts.map(nameOf).join(", ");
    words.push(`Restoring caused conflicts in ${names}. Settle them first. The stash was kept.`);
  } else {
    words.push("Restored the stash. The stash was kept.");
  }
  if (!done.staged_again) {
    words.push("Anything that was staged came back unstaged; the staged version is only in the stash.");
  }
  if (done.missing.length > 0) {
    const names = done.missing.map(nameOf).join(", ");
    words.push(`These new files did not come back: ${names}.`);
  }
  return words.join("\n");
}

/** Says what deleting a stash did. */
export const deletedWords = (done: Deleted, stash: Stash) =>
  `Deleted the stash “${stashName(stash)}”. Until Git cleans up, this brings it back: ${visible(done.bring_back)}`;
