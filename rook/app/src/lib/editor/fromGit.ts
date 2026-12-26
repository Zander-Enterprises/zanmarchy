// The way from a changed file on the Git page to the editor: which chat's files
// hold it. App gives the Git page the way through a context.
import type { SessionView } from "../chat/protocol";
import type { Change } from "../git/changes/protocol";

/** What opens the file at this full path, or null if no chat's project holds it. */
export type OpenFromGit = (file: string) => (() => void) | null;

/** The context's key. */
export const OPEN_FROM_GIT = Symbol("open from Git");

/** The text of a Git id, which is its exact bytes in hex; null if not UTF-8. */
function textOf(id: string): string | null {
  const bytes = Uint8Array.from(id.match(/../g) ?? [], (pair) => parseInt(pair, 16));
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** The full path of a changed file that is there to be opened, else null. */
export function fileOf(repository: string, change: Change): string | null {
  const isDeleted =
    change.unstaged === "deleted" ||
    (change.unstaged === null && change.staged === "deleted") ||
    change.conflict === "both_deleted";
  if (isDeleted || change.submodule) return null;
  const [folder, name] = [textOf(repository), textOf(change.path.id)];
  // A repository of its own that isn't tracked ends with a slash.
  if (folder === null || name === null || name.endsWith("/")) return null;
  return `${folder}/${name}`;
}

/**
 * The chat whose project folder holds the file, with the path from that folder.
 * The list has the one used last first, so that one is taken if several do.
 */
export function chatHolding(list: readonly SessionView[], file: string): { session: number; path: string } | null {
  const chat = list.find(
    ({ folder }) => folder.kind === "project" && !folder.missing && file.startsWith(`${folder.path}/`),
  );
  return chat ? { session: chat.session, path: file.slice(chat.folder.path.length + 1) } : null;
}
