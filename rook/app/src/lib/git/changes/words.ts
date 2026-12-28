// The Changes view's words for what the backend says. They are the only place
// that turns names from the owner's files into sentences, through `visible`.
import { visible } from "../../chat/text";
import type {
  Area,
  Change,
  Committed,
  CommittedDiff,
  Conflict,
  Content,
  Discarded,
  Kind,
  Line,
  Look,
  Name,
  Person,
  Pick,
} from "./protocol";
import { linesOf } from "./rows";

export const nameOf = (name: Name) => visible(name.shown);

export const count = (number: number, one: string, many = `${one}s`) =>
  `${number.toLocaleString("en")} ${number === 1 ? one : many}`;

export const files = (number: number) => count(number, "file");
export const lines = (number: number) => count(number, "line");

/** The one line that stands for them while it is closed. */
export const leftLine = (number: number) =>
  `Rook may have left ${files(number)} behind. Look inside before you delete ${number === 1 ? "it" : "any"}.`;

/** What is said about the files Rook seems to have left. A name is no proof. */
export const leftoverWords = (number: number) =>
  number === 1
    ? "Rook thinks it left this file behind, from a change that did not finish. It may be your old version of a file, so look inside before you delete it. A Rook run from another account or PC on this folder may still be writing it."
    : `Rook thinks it left these ${files(number)} behind, from changes that did not finish. Each may be your old version of a file, so look inside before you delete any. A Rook run from another account or PC on this folder may still be writing one.`;

const KINDS: Record<Kind, string> = {
  added: "new",
  modified: "changed",
  deleted: "deleted",
  renamed: "renamed",
  type_changed: "became another kind of file",
  untracked: "new, not known to Git yet",
};

const CONFLICTS: Record<Conflict, string> = {
  both_modified: "both sides changed it",
  both_added: "both sides added it",
  both_deleted: "both sides deleted it",
  added_by_us: "only this side has it",
  added_by_them: "only the other side has it",
  deleted_by_us: "this side deleted it, the other changed it",
  deleted_by_them: "the other side deleted it, this one changed it",
};

/** How much of a file is staged. Each has its own mark in FileList.svelte too. */
export type Stagedness = "none" | "partly" | "fully" | "conflict";

export function stagednessOf(change: Change): Stagedness {
  if (change.conflict) return "conflict";
  if (change.staged && change.unstaged) return "partly";
  return change.staged ? "fully" : "none";
}

export const STAGEDNESS: Record<Stagedness, string> = {
  none: "Not staged",
  partly: "Partly staged",
  fully: "Staged",
  conflict: "In conflict",
};

/** Which mark stands for a file, beside its name and above its diff. */
export function statusOf(change: Change): string {
  if (change.conflict) return "conflicted";
  const kind = change.staged ?? change.unstaged;
  if (kind === "added" || kind === "untracked") return "new";
  return kind === "deleted" || kind === "renamed" ? kind : "changed";
}

/** How many lines the shown sides of a file add and remove, or null if none of them has lines. */
export function lineCounts(contents: Content[]): { added: number; removed: number } | null {
  const lines = contents.flatMap(linesOf);
  if (lines.length === 0) return null;
  const of = (kind: Line["kind"]) => lines.filter((line) => line.kind === kind).length;
  return { added: of("added"), removed: of("removed") };
}

/** What happened to a file. */
export function whatHappened(change: Change): string {
  if (change.conflict) return CONFLICTS[change.conflict];
  const kinds = [change.staged, change.unstaged].filter((kind) => kind !== null);
  const happened = [...new Set(kinds)]
    .map((kind) => (kind === "renamed" && change.from ? `renamed from ${nameOf(change.from)}` : KINDS[kind]))
    .join(", then ");
  return isRepository(change) ? `${happened}; a repository inside this one` : happened;
}

/** Git ends the name of a repository it doesn't know yet with a slash. */
const isUnknownRepository = (change: Change) => change.unstaged === "untracked" && change.path.shown.endsWith("/");
const isRepository = (change: Change) => change.submodule || isUnknownRepository(change);

/** What the button in a file's row does; null when Rook can't do either. */
export function rowAction(change: Change): { area: Area; label: string } | null {
  if (change.conflict || isUnknownRepository(change)) return null;
  if (!change.unstaged) return { area: "staged", label: "Unstage" };
  return { area: "unstaged", label: change.staged ? "Stage rest" : "Stage" };
}

/** Whether "Stage all" takes something of this file. */
export const canStage = (change: Change) => rowAction(change)?.area === "unstaged";

/** Whether "Unstage all" takes something of this file. */
export const canUnstage = (change: Change) => change.staged !== null && !change.conflict;

export const AREAS: Record<Area, { title: string; verb: string; done: string }> = {
  unstaged: { title: "Not staged", verb: "Stage", done: "Staged" },
  staged: { title: "Staged", verb: "Unstage", done: "Unstaged" },
};

/** Says that an action worked. */
export function doneWords(area: Area, pick: Pick, name: Name): string {
  const what = pick.kind === "file" ? "" : pick.kind === "hunk" ? "a part of " : `${lines(pick.lines.length)} of `;
  return `${AREAS[area].done} ${what}${nameOf(name)}.`;
}

/** Says that a button did nothing, since another action was still running. */
export const busyWords = (button: string) =>
  `Rook was still busy with the action before, so “${button}” did nothing. Look at the page and press it again.`;

/** How many of the files that were left out are named. */
const NAMED = 20;

/** Stands where "Stage all" would be while a search hides files. */
export const CLEAR_SEARCH = "Clear the search to stage all files.";

/** Says what "Stage all" or "Unstage all" did, and what it leaves to the owner. */
function allMovedWords(verb: string, taken: Change[], leftOut: Name[]): string {
  const left = new Set(leftOut.map((name) => name.id));
  const done = `${verb} ${files(taken.filter((change) => !left.has(change.path.id)).length)}.`;
  if (leftOut.length === 0) return done;
  const names = leftOut.slice(0, NAMED).map(nameOf).join(", ");
  const more = leftOut.length > NAMED ? ` and ${files(leftOut.length - NAMED)} more` : "";
  return `${done} These were left out, because they are in conflict, repositories of their own, or left by a Rook that was cut off: ${names}${more}.`;
}

/** Says what "Stage all" did with these files, and what it leaves to the owner. */
export const allStagedWords = (taken: Change[], leftOut: Name[]) => allMovedWords("Staged", taken, leftOut);

/** Says what "Unstage all" did with these files, and what it leaves to the owner. */
export const allUnstagedWords = (taken: Change[], leftOut: Name[]) => allMovedWords("Unstaged", taken, leftOut);

/** Says what a discard did, and where the copies are. */
export function discardedWords(done: Discarded, pick: Pick): string {
  const names = done.files.map(nameOf).join(", ");
  const part = pick.kind === "hunk" ? "one part" : pick.kind === "lines" ? lines(pick.lines.length) : "the changes";
  const first = `Discarded ${part} in ${names}.`;
  if (done.copies.length === 0) return `${first} No copy was needed in the Trash.`;
  const copies = done.copies.map((one) => nameOf(one.copy)).join(", ");
  return `${first} The copies are in the Trash: ${copies}.`;
}

function size(bytes: number | null): string {
  if (bytes === null) return "not there";
  if (bytes < 1000) return count(bytes, "byte");
  const units = ["kB", "MB", "GB", "TB"];
  let value = bytes / 1000;
  while (value >= 1000 && units.length > 1) {
    value /= 1000;
    units.shift();
  }
  return `${value.toFixed(1)} ${units[0]}`;
}

const NO_LINES = {
  binary: "This is a binary file, so there are no lines to show.",
  image: "This is an image. Rook doesn't show pictures here.",
  too_large: "This file is too large to show line by line.",
  lfs: "Git LFS keeps this file outside Git, so there are no lines to show.",
};

/** When the new side of a diff is: a commit's can have changed again since. */
type NewSide = "now" | "after";

function contentNotice(content: Content, hasOtherChange: boolean, when: NewSide): string {
  switch (content.kind) {
    case "text":
    case "raw_text":
      if (linesOf(content).length > 0) {
        return content.cut ? "This change is very long. Only its beginning is here, and the rest is not shown." : "";
      }
      return hasOtherChange ? "" : "No line changed: the file is empty, or only its details changed.";
    case "submodule": {
      const [old, now] = [content.old, content.new].map((commit) => commit && shortId(commit));
      if (!old && !now) return "This is a repository of its own inside this one. Git doesn't record it yet.";
      return `This is a repository of its own inside this one. Git records only its commit: ${old ?? "none"} before, ${now ?? "none"} ${when}.`;
    }
    default:
      return `${NO_LINES[content.kind]} Size before: ${size(content.old)}. Size ${when}: ${size(content.new)}.`;
  }
}

function modeNotice({ old_mode: old, new_mode: now }: CommittedDiff, when: NewSide): string {
  if (!old || !now || old === now) return "";
  const isAfter = when === "after";
  if (old === "100644" && now === "100755") {
    return isAfter ? "This commit let the file be run as a program." : "The file may be run as a program now.";
  }
  if (old === "100755" && now === "100644") {
    return isAfter
      ? "This commit stopped the file from being run as a program."
      : "The file may no longer be run as a program.";
  }
  return "The file became another kind of file.";
}

/** What to say about one side of a file, or its change in a commit, besides its lines. */
export function noticesOf(diff: CommittedDiff, when: NewSide = "now"): string[] {
  const renamed = diff.from ? `Renamed from ${nameOf(diff.from)}.` : "";
  const mode = modeNotice(diff, when);
  return [renamed, mode, contentNotice(diff.content, renamed + mode !== "", when)].filter((notice) => notice !== "");
}

export const SIGNS: Record<Line["kind"], { sign: string; words: string }> = {
  context: { sign: " ", words: "Unchanged" },
  added: { sign: "+", words: "Added" },
  removed: { sign: "−", words: "Removed" },
};

export const personOf = (person: Person) => visible(`${person.name} <${person.email}>`);

/** The branch a commit goes to, as the button names it. */
export function branchOf(look: Look): Name | null {
  return look.to_commit ? look.to_commit.branch : look.status.branch;
}

/** How many staged files the list doesn't have, because it is cut off. */
function unlisted({ status, to_commit }: Look): number {
  if (!to_commit || status.total <= status.changes.length) return 0;
  // Git counts a renamed file twice.
  const listed = status.changes.reduce((sum, { staged }) => sum + (staged === "renamed" ? 2 : staged ? 1 : 0), 0);
  return Math.max(0, to_commit.files - listed);
}

/** What a commit made now would hold; empty when that is nothing. */
export function toCommitWords({ status, to_commit }: Look): string {
  const staged = status.changes.filter((change) => change.staged);
  if (!to_commit || staged.length === 0) return "";
  const partly = staged.filter((change) => stagednessOf(change) === "partly").length;
  const inPart = partly === 0 ? "" : staged.length === 1 ? ", in part" : `, ${partly.toLocaleString("en")} of them in part`;
  return `Only what is staged goes into the commit: ${files(staged.length)}${inPart}.`;
}

export const NO_TITLE = "Write a title first.";

/** Why Commit is off; empty when it is on. */
export function whyNoCommit(look: Look, title: string): string {
  if (!look.to_commit) return look.refused ?? "Rook can't tell what is staged.";
  if (look.status.total === 0) return "Nothing has changed, so there is nothing to commit.";
  if (look.to_commit.files === 0) {
    return "Nothing is staged yet, so there is nothing to commit. Press Stage beside a file to put it into the commit.";
  }
  const hidden = unlisted(look);
  if (hidden > 0) {
    return `The list is cut off and leaves out ${files(hidden)} that count as staged. Rook commits only what it shows: commit in a terminal, or unstage some there.`;
  }
  return title.trim() === "" ? NO_TITLE : "";
}

/** How a commit is named where there is no room for its whole ID. */
export const shortId = (commit: string) => commit.slice(0, 10);

/** What became of a commit that was made, after the line that says it was. */
function madeWords(made: Committed, first: string): string {
  const words = [first];
  if (made.changed_by_hook) words.push("A hook changed what was staged, so the commit is not exactly what was shown.");
  if (made.note) words.push(made.note);
  return visible(words.join("\n"));
}

export const committedWords = (made: Committed) =>
  madeWords(made, made.commit ? `Committed as ${shortId(made.commit)}.` : "The commit was made.");

/** `wayBack` says how to get the commit back that was replaced. */
export const amendedWords = (made: Committed, wayBack: string) => {
  const first = made.commit ? `Amended: the last commit is now ${shortId(made.commit)}.` : "The commit was amended.";
  return `${madeWords(made, first)}\n${visible(wayBack)}`;
};
