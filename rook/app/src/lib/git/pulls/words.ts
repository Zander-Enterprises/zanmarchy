// The pull request page's words for what the backend says. Others' texts pass
// through `visible`, and a check's state always has a word.
import { visibleLine } from "../../chat/text";
import type { SyncLook } from "../sync/protocol";
import type { CheckState, Checks, Method, Opened, Pull, Sending, Text } from "./protocol";

/** Another's text on one line. */
export const lineOf = ({ text, cut }: Text) => visibleLine(text) + (cut ? "…" : "");

export const titleOf = (pull: Pull) => lineOf(pull.title) || "(no title)";

export const authorOf = (author: Text | null) => (author ? lineOf(author) : "a deleted account");

export const branchesOf = ({ source, target, from_fork }: Pull) =>
  `${from_fork ? "a fork’s " : ""}“${lineOf(source)}” into “${lineOf(target)}”`;

export function stateOf({ state, draft }: Pull): string {
  if (state === "merged") return "Merged";
  if (state === "closed") return "Closed without merging";
  return draft ? "Open, a draft" : "Open";
}

export const CHECK_WORDS: Record<CheckState, string> = {
  passed: "Passed",
  failed: "Failed",
  running: "Still running",
  skipped: "Skipped",
};

/**
 * For how many open pull requests the list asks about checks by itself. Each is
 * a call to the host, and on GitHub several runs of `gh`.
 */
export const CHECKS_READ = 20;

/** All checks of a pull request in a few words, as `Pulls.checks` holds them. */
export function checksWords(checks: Checks | string | null | undefined): string {
  if (checks === undefined) return "Reading the checks…";
  if (checks === null) return `Checks are read for the first ${CHECKS_READ} only: choose it to read them`;
  if (typeof checks === "string") return "The checks could not be read";
  const has = (state: CheckState) => checks.checks.items.some((check) => check.state === state);
  const words = {
    passed: has("skipped") ? "Checks passed, some were skipped" : "All checks passed",
    failed: has("running") ? "Checks failed, others still running" : "Checks failed",
    running: "Checks still running",
    skipped: "Every check was skipped",
    none_reported: "No check has reported",
    unknown: "The result of the checks is not known",
  }[checks.overall];
  return checks.checks.whole ? words : `${words}; not all of them could be read`;
}

/** What the host says of merging an open one. It is no permission. */
export function mergeableWords({ mergeable }: Pull, on: string): string {
  if (mergeable === null) return `${on} has not said yet whether it can be merged. Press Refresh to ask again.`;
  if (!mergeable) return `${on} reports that it cannot be merged as it is, for example because of conflicts.`;
  return `${on} reports no conflicts. That is not permission to merge it: checks and branch rules can still stop it.`;
}

export const METHOD_WORDS: Record<Method, string> = {
  merge: "With a merge commit",
  squash: "Squashed",
  rebase: "Rebased",
  rebase_merge: "Rebased, with a merge commit",
  fast_forward: "Fast-forwarded",
};

export function openedWords(opened: Extract<Opened, { pull: Pull }>): string {
  const { number, target } = opened.pull;
  if (opened.state === "opened") return `Pull request #${number} is open.`;
  return `This branch already has an open pull request: #${number} into “${lineOf(target)}”. Nothing new was opened.`;
}

/** Why nothing is started while a merge or an opening is on its way. */
export function busyWords(underWay: Sending): string {
  const doing = underWay === "merge" ? "merging" : "opening";
  return `Nothing more was started: Rook is still ${doing} a pull request. Press the button again when that has ended.`;
}

/** Why the checked-out branch can have no pull request yet. */
export interface NotReady {
  why: string;
  /** The way on is in the branch control above. */
  isForSync: boolean;
}

const notYet = (why: string, isForSync = false): NotReady => ({ why, isForSync });

export function notReady({ step }: SyncLook, isDefault: boolean, on: string): NotReady | null {
  if (step.kind === "no_server") return notYet(step.reason);
  if (step.kind === "no_commits") return notYet("This repository has no commits yet.");
  if (step.kind === "no_branch") return notYet("No branch is checked out, so there is none to open one from.");
  if (step.kind === "unfinished") return notYet(`A ${step.operation} is not finished. Finish or abort it first.`, true);
  if (isDefault) return notYet("You are on the default branch. A pull request comes from another one: switch to it.", true);
  if (step.kind === "push") return notYet(`${on} does not have this branch’s newest commits. Push them first.`, true);
  if (step.kind === "pull") return notYet(`The branch on ${on} has commits that this one lacks. Pull them first.`, true);
  if (step.kind === "both_sides") {
    return notYet(`This branch and the one on ${on} each have commits the other lacks. Bring them together first.`, true);
  }
  return null;
}

export interface Segment {
  text: string;
  isLink: boolean;
}

// Stops at brackets and quotes, which mostly are the text's own around a link.
const LINK = /(https?:\/\/[^\s<>"'`()[\]{}]+)/i;
/** Punctuation that ends a sentence, not an address. */
const AFTER = ".,;:!?*";

/**
 * Where the address in `piece` ends. A loop from the end: a `$` pattern would
 * take minutes over a long run of punctuation in anyone's text.
 */
function addressEnd(piece: string): number {
  let end = piece.length;
  while (end > 0 && AFTER.includes(piece.charAt(end - 1))) end--;
  return end;
}

/** The text cut at its web addresses, so that each can be a button that shows it. */
export function segmentsOf(text: string): Segment[] {
  // What `split` caught stands at every second place.
  const pieces = text.split(LINK);
  return pieces.flatMap((piece, at) => {
    if (at % 2 === 0) return piece ? [{ text: piece, isLink: false }] : [];
    const end = addressEnd(piece);
    const link = { text: piece.slice(0, end), isLink: true };
    const after = piece.slice(end);
    return after ? [link, { text: after, isLink: false }] : [link];
  });
}
