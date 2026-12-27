// Tests for the Git page's way from and to the chats: what it opens on, what it
// suggests, and the button that leads to the repository's chat.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { chatOfRepository, GIT_CHAT, openOn, takeWanted } from "./chats";
import { GitBackend, MOONSEED, PEBBLE, PLANET, screenOf } from "./fixtures/backend";
import GitView from "./GitView.svelte";
import type { Host, Repository } from "./protocol";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  takeWanted();
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const page = () => document.body.textContent?.replace(/\s+/g, " ") ?? "";
const where = () => document.querySelector("[role=status]")?.textContent;
const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("button")];
const button = (label: string) => buttons().find((one) => one.textContent?.trim().startsWith(label));

/** The Git page, with the last choice `last` on `host`. */
async function open(last: Repository, host: Host, toChat?: (repository: string) => Promise<void>) {
  const backend = new GitBackend(screenOf([MOONSEED, PEBBLE, PLANET], host, last));
  const context = new Map(toChat ? [[GIT_CHAT, toChat]] : []);
  shown = mount(GitView, { target: document.body, context });
  flushSync();
  await vi.waitFor(() => expect(backend.count("git_look")).toBe(2));
  await vi.waitFor(() => expect(page()).not.toContain("Asking Forgejo"));
  return backend;
}

test("opens on the repository a chat asked for, once, and keeps the host", async () => {
  openOn(PEBBLE.id);
  const backend = await open(MOONSEED, "forgejo");
  expect(where()).toBe("Pebble Lab on Forgejo");
  expect(backend.saved).toEqual([{ host: "forgejo", repository: PEBBLE.id }]);
  expect(takeWanted()).toBeNull();
});

test("changes the host for a repository that this one doesn't list", async () => {
  openOn(PLANET.id);
  await open(MOONSEED, "forgejo");
  expect(where()).toBe("Paper Planet on GitHub");
});

test("chooses no repository for one that has gone since", async () => {
  openOn("id-gone");
  const backend = await open(MOONSEED, "forgejo");
  expect(where()).toBe("No repository chosen on Forgejo");
  expect(backend.saved).toEqual([]);
});

test("from a Home chat chooses none, and only suggests the last one", async () => {
  openOn(null);
  const backend = await open(MOONSEED, "forgejo");
  expect(where()).toBe("No repository chosen on Forgejo");
  expect(backend.saved).toEqual([]);
  button("Choose Moonseed, used last")?.click();
  flushSync();
  expect(where()).toBe("Moonseed on Forgejo");
});

test("suggests nothing that the host doesn't list", async () => {
  openOn(null);
  await open(PLANET, "forgejo");
  expect(button("Choose Paper Planet")).toBeUndefined();
});

test("offers the repository's chat, says who commits, and says why none opened", async () => {
  const toChat = vi.fn(() => Promise.reject({ kind: "refused", message: "No chat can work there." }));
  await open(MOONSEED, "forgejo", toChat);
  expect(page()).toContain("A model can change files, but not commit them. You commit here.");
  button("Chat about this repository")?.click();
  await vi.waitFor(() => expect(page()).toContain("No chat was opened: No chat can work there."));
  expect(toChat).toHaveBeenCalledWith(MOONSEED.id);
});

test("takes the chat of the repository, or starts one in its folder", async () => {
  const backend = new GitBackend(screenOf([MOONSEED]));
  const start = vi.fn(async () => 9);
  const pick = { kind: "project", name: "Moonseed" };
  backend.replies.git_repository_chat = () => ({ session: 4, pick });
  await expect(chatOfRepository(MOONSEED.id, start)).resolves.toEqual({ session: 4, isNew: false });
  expect(start).not.toHaveBeenCalled();
  const worktree = { kind: "worktree", project: "Moonseed", name: "fix-it" };
  backend.replies.git_repository_chat = () => ({ session: null, pick: worktree });
  await expect(chatOfRepository(MOONSEED.id, start)).resolves.toEqual({ session: 9, isNew: true });
  expect(start).toHaveBeenCalledWith(worktree);
});
