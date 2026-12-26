// Between the Git page and the chats. App gives the page the way to a chat
// through a context, and says here which repository the page is to open on.
import { invoke } from "@tauri-apps/api/core";
import type { FolderPick } from "../../chat/protocol";

/** What App gives the Git page: shows the chat of a repository, or throws why not. */
export type ChatOfRepository = (repository: string) => Promise<void>;

/** The context's key. */
export const GIT_CHAT = Symbol("chat from Git");

/** What a chat asks of the page: its repository, or null to choose none. */
export interface Wanted {
  repository: string | null;
}

let wanted: Wanted | null = null;

/** Has the next Git page open on this repository, or on none. */
export function openOn(repository: string | null): void {
  wanted = { repository };
}

/** What the page was asked to open on, once. */
export function takeWanted(): Wanted | null {
  const taken = wanted;
  wanted = null;
  return taken;
}

/** The repository that is the folder of this chat. */
export const repositoryOfChat = (session: number): Promise<string> =>
  invoke<string>("git_chat_repository", { session });

/** Finds the chat used last in the repository's folder, or starts one there. */
export async function chatOfRepository(
  repository: string,
  start: (folder: FolderPick) => Promise<number>,
): Promise<{ session: number; isNew: boolean }> {
  const found = await invoke<{ session: number | null; project: string }>("git_repository_chat", { repository });
  if (found.session !== null) return { session: found.session, isNew: false };
  return { session: await start({ kind: "project", name: found.project }), isNew: true };
}
