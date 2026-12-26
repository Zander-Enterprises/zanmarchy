// The words of the sync control and the branch menu, for an owner new to Git.
import { visible } from "../../chat/text";
import type { Name } from "../changes/protocol";
import { count, nameOf } from "../changes/words";
import type { Host } from "../frame/protocol";
import { HOSTS } from "../frame/words";
import type { Branch, Doing, Progress, Promote, Pulled, Pushed, SyncLook, Switched } from "./protocol";

export const commits = (number: number) => count(number, "commit");

/** What came of an action. `kind` is the backend's, for a problem. */
export interface Outcome {
  isProblem: boolean;
  kind?: unknown;
  text: string;
  /** With a problem: what was done all the same. */
  done?: string;
  /** With a problem: how to do the rest later. It comes last. */
  later?: string;
  /** The action of the sync control that this came of. */
  doing?: Doing;
  /** Files that are not as on the branch. */
  differ?: Name[];
  /** What Git, a hook or the server wrote, or a command to keep. */
  note?: string | null;
}

/** The fetch of GitHub's copy of a Forgejo repository looks at both, to compare them. */
const fetchedFrom = (look: SyncLook, host: Host) =>
  host === "github" && look.promote ? "GitHub and Forgejo" : HOSTS[host];

export const fetchLabel = (look: SyncLook, host: Host) => `Fetch from ${fetchedFrom(look, host)}`;

export interface Next {
  /** What is so now. */
  about: string;
  /** The one next step; null when there is no button for it. */
  button: { label: string; doing: Exclude<Doing, "ask"> } | null;
}

export const pushLabel = (number: number, host: Host) => `Push ${commits(number)} to ${HOSTS[host]}`;

const them = (number: number) => (number === 1 ? "it" : "them");

/** Git calls it a merge too, but the way out of it differs. */
export const SEVERAL_BRANCHES = "merge of several branches";

/**
 * That `operation`, named as the backend names it, is half finished, what Rook
 * doesn't do meanwhile, and the way out. Only a merge of one branch is finished
 * in Rook.
 */
export function unfinishedWords(operation: string, meanwhile: string): string {
  const way =
    operation === "merge" ? "Finish or abort it below." : "Finish or stop it in a terminal first: “git status” says how.";
  return `A ${operation} is not finished in this repository, so ${meanwhile}. ${way}`;
}

/** `hasSeveral`: the merge under way is one of several branches. */
export function nextOf(look: SyncLook, host: Host, hasSeveral = false): Next {
  const { step } = look;
  const on = HOSTS[host];
  // Named, because the History view compares with all branches there.
  const name = look.branch ? nameOf(look.branch) : "";
  const there = `branch ${name} on ${on}`;
  switch (step.kind) {
    case "no_server":
      return { about: visible(step.reason), button: null };
    case "no_commits":
      return { about: "This branch has no commits yet. Make the first one, and it can be pushed.", button: null };
    case "unfinished": {
      const operation = hasSeveral ? SEVERAL_BRANCHES : step.operation;
      return { about: unfinishedWords(operation, "Rook doesn't pull, push or merge now"), button: null };
    }
    case "no_branch":
      return {
        about: "You are on no branch, so there is nothing to pull or push. Open the branch menu to switch to one.",
        button: null,
      };
    case "fetch":
      return {
        about: `Rook has to look at ${fetchedFrom(look, host)} before it can say what is new. Fetching does that and changes none of your files.`,
        button: { label: fetchLabel(look, host), doing: "fetch" },
      };
    case "nothing_to_do":
      return { about: `Nothing to do: your branch and the ${there} are the same.`, button: null };
    case "push":
      if (step.commits === null) {
        return {
          about: `${on} has no branch ${name} yet. Pushing makes it there, with your commits.`,
          button: { label: `Push this branch to ${on}`, doing: "push" },
        };
      }
      return {
        about: `You have ${commits(step.commits)} that the ${there} does not have yet. Pushing sends ${them(step.commits)}.`,
        button: { label: pushLabel(step.commits, host), doing: "push" },
      };
    case "pull":
      return {
        about: `The ${there} has ${commits(step.commits)} that you do not have yet. Pulling adds ${them(step.commits)} to your branch and files.`,
        button: { label: `Pull ${commits(step.commits)} from ${on}`, doing: "pull" },
      };
    case "both_sides":
      return {
        about: `Both sides have new commits: ${step.here} here and ${step.there} in the ${there}.`,
        button: null,
      };
    case "not_allowed":
      return { about: `Rook does not push this to ${on}: ${visible(step.reason)}`, button: null };
  }
}

const DOING: Record<Doing, (on: string) => string> = {
  fetch: (on) => `Fetching from ${on}…`,
  pull: (on) => `Pulling from ${on}…`,
  push: (on) => `Pushing to ${on}…`,
  ask: (on) => `Getting the facts about ${on} for a question…`,
};

export const doingWords = (doing: Doing, host: Host) => DOING[doing](HOSTS[host]);

export const PARTS: Record<Progress["part"], string> = {
  preparing: "Getting the commits ready",
  receiving: "Receiving",
  sending: "Sending",
  finishing: "Finishing",
};

/** A time from the backend, in the way of this PC. */
export const timeOf = (seconds: number) => new Date(seconds * 1000).toLocaleString();

export const lastFetchWords = (host: Host, seconds: number | null) =>
  seconds === null
    ? `No fetch from ${HOSTS[host]} is known.`
    : `Last successful fetch from ${HOSTS[host]}: ${timeOf(seconds)}.`;

const AGO: [Intl.RelativeTimeFormatUnit, number][] = [
  ["day", 86_400],
  ["hour", 3_600],
  ["minute", 60],
];

/** The line under the bar's action: how long ago the last fetch was. */
export function fetchedAgo(seconds: number | null, now = Date.now() / 1000): string {
  if (seconds === null) return "Never fetched";
  const past = Math.max(0, now - seconds);
  const found = AGO.find(([, size]) => past >= size);
  if (!found) return "Last fetched just now";
  const [unit, size] = found;
  const format = new Intl.RelativeTimeFormat("en", { numeric: "always" });
  return `Last fetched ${format.format(-Math.floor(past / size), unit)}`;
}

const leftBy =(files: Switched): Partial<Outcome> => ({ differ: files.differ, note: files.note });

export function pulledWords(pulled: Pulled, host: Host): Outcome {
  if (pulled === "nothing_new") return { isProblem: false, text: `${HOSTS[host]} has nothing new for this branch.` };
  const { commits: got, files } = pulled.moved;
  return { isProblem: false, text: `Pulled ${commits(got)} from ${HOSTS[host]}.`, ...leftBy(files) };
}

export function pushedWords(pushed: Pushed, host: Host): Outcome {
  const follows = pushed.now_follows ? ` From now on your branch follows the one on ${HOSTS[host]}.` : "";
  return { isProblem: false, text: `Pushed ${nameOf(pushed.branch)} to ${HOSTS[host]}.${follows}`, note: pushed.note };
}

export const switchedWords = (branch: Name, files: Switched): Outcome => ({
  isProblem: false,
  text: `You are on ${nameOf(branch)} now.`,
  ...leftBy(files),
});

export const createdWords = (name: string, files: Switched): Outcome => ({
  isProblem: false,
  text: `Created ${name}, and you are on it now.`,
  ...leftBy(files),
});

/** How many commits wait for `promote`, as of the last fetch from both. */
export function waitingWords({ is_fetched, between, branch }: Promote, host: Host): string {
  if (!is_fetched) {
    // Only the fetch on GitHub's side gets both.
    const how = host === "github" ? "fetch here" : "choose GitHub as the host and fetch there";
    return `To see how many commits wait to be promoted to GitHub, ${how}: that looks at both.`;
  }
  if (!branch) return "Rook doesn't know which branch is the default, so it can't count what waits to be promoted.";
  const on = nameOf(branch);
  if (!between) return `One of the two has no branch ${on}, so Rook can't count what waits to be promoted.`;
  if (between.only_forgejo === 0) return `GitHub has every commit that Forgejo has on ${on}.`;
  const verb = between.only_forgejo === 1 ? "waits" : "wait";
  return `${commits(between.only_forgejo)} on ${on} ${verb} to be promoted: on Forgejo, but not on GitHub.`;
}

/** What to know about a branch, beside its name. */
export function branchFacts(branch: Branch): string {
  const facts: string[] = [];
  if (branch.is_current) facts.push("you are here");
  if (branch.is_default) facts.push("the default branch");
  if (branch.points_to) facts.push(`another name for ${nameOf(branch.points_to)}`);
  if (branch.open_in) facts.push(`open in ${nameOf(branch.open_in)}`);
  const { upstream } = branch;
  if (upstream?.standing === "gone") facts.push(`${nameOf(upstream.name)}, which it follows, is gone`);
  if (upstream && typeof upstream.standing === "object") {
    const { ahead, behind } = upstream.standing.known;
    const there = nameOf(upstream.name);
    if (ahead + behind === 0) facts.push(`same as ${there}`);
    if (ahead > 0) facts.push(`has ${commits(ahead)} that ${there} doesn't have`);
    if (behind > 0) facts.push(`lacks ${commits(behind)} of ${there}`);
  }
  if (branch.title) facts.push(`last commit: ${visible(branch.title)}`);
  return facts.join("; ");
}
