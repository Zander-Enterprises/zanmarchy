// The frame's words for what the backend says.
import type { Host, Kind, Repository } from "./protocol";

export const HOSTS: Record<Host, string> = { forgejo: "Forgejo", github: "GitHub" };

/** In the order the repository switcher lists them. */
export const KINDS: Record<Kind, string> = {
  forgejo_first: "Forgejo-first",
  github_only: "GitHub only",
  this_pc: "Only on this PC",
  elsewhere: "On neither Forgejo nor GitHub",
  unknown: "Unknown",
};

export const KIND_NOTES: Record<Kind, string> = {
  forgejo_first: "Forgejo has it, or one of this name; Rook never pushes it to GitHub",
  github_only: "Forgejo has no repository of this name",
  this_pc: "it has no copy on a server that Rook knows of",
  elsewhere: "it is on another server, and Rook doesn't push there",
  unknown: "Rook can't tell yet where it belongs",
};

/** What Rook can do with a repository on a host, and why not more. */
export function accessOf(repository: Repository, host: Host): string {
  const { access, remote, reason } = repository[host];
  if (access === "write") return `Rook may push to ${HOSTS[host]}, through the remote “${remote}”.`;
  if (access === "asks_first") {
    return `Before the first push or pull request on ${HOSTS[host]}, Rook asks you once whether Forgejo really has no copy.`;
  }
  const what = access === "read_only" ? "Read-only." : "No network actions.";
  // The warning about `origin` is shown too, and can be the same text.
  return reason === null || reason === repository.origin_warning ? what : `${what} ${reason}`;
}
