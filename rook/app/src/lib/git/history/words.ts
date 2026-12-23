// The History view's words for what the backend says. They are the only place that
// turns strangers' text into sentences, through `visible`.
import { visible } from "../../chat/text";
import { count, files, nameOf, personOf, whatHappened } from "../changes/words";
import type { Host, Repository } from "../frame/protocol";
import { HOSTS } from "../frame/words";
import type { Commit, CommitFile, Entry, ListedCommit, Look, Mark } from "./protocol";

const TIMES = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeStyle: "short" });

/** Anyone can write any date into a commit, also one no calendar has. */
export function timeOf(seconds: number | null): string {
  const time = new Date(seconds === null ? Number.NaN : seconds * 1000);
  return Number.isNaN(time.getTime()) ? "no date that can be read" : TIMES.format(time);
}

export const titleOf = (commit: Entry) => visible(commit.title) || "(no title)";

/** How many branches it combines, in words; empty for a commit that is no merge. */
function combines({ parents }: Entry): string {
  if (parents.length < 2) return "";
  return `combines ${parents.length === 2 ? "two" : parents.length.toLocaleString("en")} branches`;
}

/** The host that the commits are compared with. */
export interface Server {
  name: string;
  /** Whether Rook may push there. If not, no word suggests a push. */
  canPush: boolean;
}

export function serverOf(host: Host, repository: Repository | undefined): Server {
  const access = repository?.[host].access;
  return { name: HOSTS[host], canPush: access === "write" || access === "asks_first" };
}

/** What a commit is that the server lacks. */
export const missingFrom = ({ name, canPush }: Server) => (canPush ? `not pushed to ${name}` : `not on ${name}`);

/** What stands under a commit's title in the list. */
export function noteOf(commit: ListedCommit, server: Server): string {
  const about = `${visible(commit.author.name)}, ${timeOf(commit.time)}`;
  const missing = commit.not_pushed && (server.canPush ? "Not pushed" : `Not on ${server.name}`);
  const merge = combines(commit);
  return [missing, merge && `Merge: ${merge}`, about].filter(Boolean).join(" · ");
}

function markWords(mark: Mark): string {
  switch (mark.kind) {
    case "head":
      return "you are here";
    case "local":
      return `branch ${nameOf(mark.name)}`;
    case "remote":
      return `server's branch ${nameOf(mark.name)}`;
    case "tag":
      return `tag ${nameOf(mark.name)}`;
  }
}

/** How many names of one commit are shown. */
const NAMED = 10;

/** The branches and tags on a commit. */
export function marksOf({ marks }: Entry): string {
  const words = marks.slice(0, NAMED).map(markWords);
  if (marks.length > NAMED) words.push(`and ${(marks.length - NAMED).toLocaleString("en")} more`);
  return words.join(", ");
}

const commits = (number: number) => count(number, "commit");

/** Which history this is. */
export function whichHistory({ branch }: Look, { canPush }: Server): string {
  const what = branch
    ? `The commits of the branch ${nameOf(branch)}`
    : "You are on no branch. These are the commits up to where you are";
  const push = canPush ? ", and a push sends commits to a server" : "";
  return `${what}, the newest first. A commit is one saved step of the work${push}.`;
}

/** How many commits the server lacks, and what tells so. */
export function pushedWords({ branch, not_pushed }: Look, server: Server): string {
  if (!not_pushed) return "";
  const { against, count: number, more } = not_pushed;
  const host = server.name;
  if (against.kind === "nothing") return `Rook can't tell which commits are on ${host}. ${visible(against.why)}`;

  const unseen = branch && !against.has_this ? `Rook has seen no branch ${nameOf(branch)} on ${host}. ` : "";
  const last = server.canPush ? "fetch or push" : "fetch";
  const compared = `${unseen}Compared with all branches on ${host} that Rook knows, as of the last ${last}.`;
  // A branch that was deleted there still counts.
  if (number === 0) return `As far as Rook knows, every commit here is on ${host}. ${compared}`;
  const missing = `${number === 1 ? "is" : "are"} ${missingFrom(server)}`;
  if (more) return `More than ${commits(number)} ${missing}, and only that many are marked. ${compared}`;
  return `${commits(number)} ${missing} yet. ${compared}`;
}

/** How much of the history is in the list. */
export const loadedWords = (number: number, hasMore: boolean) =>
  hasMore ? `The newest ${commits(number)} are listed, and there are older ones.` : `${commits(number)}, and that is all.`;

export const personAndTime = (person: Commit["committer"], time: number | null) => `${personOf(person)}, ${timeOf(time)}`;

/** Who put the commit into the history, if that was not its author. */
export function committerOf({ entry, committer, committed }: Commit): string {
  const isAuthor = committer.name === entry.author.name && committer.email === entry.author.email;
  return isAuthor ? "" : `Put into the history by ${personAndTime(committer, committed)}`;
}

/** The message without the title, which stands above it; all of it if the title was cut. */
export function bodyOf({ entry, message }: Commit): string {
  const [first = "", ...rest] = message.split(/\n\n+/);
  const isTitle = first.replace(/\n/g, " ") === entry.title;
  return visible(isTitle ? rest.join("\n\n") : message);
}

/** What the list of files is, for the commits where that is not plain. */
export function aboutFiles({ entry, files: listed }: Commit): string {
  if (entry.is_cut_off) {
    return "This copy of the repository is shallow: it was made without the older commits and ends here. So Rook can't tell what this commit changed.";
  }
  const merge = combines(entry);
  if (merge) {
    const what = `This commit ${merge}.`;
    if (listed.length === 0) return `${what} It changed no file in the branch it was made on.`;
    return `${what} Below is what the merge changed in the branch it was made on.`;
  }
  if (entry.parents.length === 0) return "This is the first commit, so every file in it is new.";
  return listed.length === 0 ? "This commit changed no files." : "";
}

export function filesWords({ files: listed, total }: Commit): string {
  if (total === 0) return "";
  const cut = total > listed.length ? `, and only the first ${listed.length.toLocaleString("en")} are listed` : "";
  return `${files(total)} changed${cut}`;
}

export const fileWords = ({ kind, ...file }: CommitFile) =>
  whatHappened({ ...file, staged: kind, unstaged: null, conflict: null });

/** Says why the list began anew. */
export function changedWords(before: Look, now: Look): string {
  if (before.branch?.id === now.branch?.id) return "The history has changed, so the list begins again at the newest commit.";
  return now.branch ? `You are on the branch ${nameOf(now.branch)} now, and this is its history.` : "You are on no branch now.";
}
