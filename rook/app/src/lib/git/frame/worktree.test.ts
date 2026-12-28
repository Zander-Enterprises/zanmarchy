// Removing a chat's worktree from the Git page: where the button is, what the
// question holds, and what follows each answer.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { filesOf, forgetFiles } from "../../editor/files.svelte";
import { EditorBackend } from "../../editor/fixtures/backend";
import { GitBackend, MOONSEED, screenOf } from "./fixtures/backend";
import GitView from "./GitView.svelte";
import type { AskedToRemove, Repository } from "./protocol";

const TREE: Repository = { ...MOONSEED, id: "id-tree", name: "Moonseed / fix", is_worktree: true };

const ASKED: AskedToRemove = {
  token: "token-1",
  project: "Moonseed",
  name: "fix",
  branch: "rook/fix",
  title: "Fix the bar",
  ignored: [".env", "target/"],
  more: 3,
};

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const page = () => document.body.textContent?.replace(/\s+/g, " ") ?? "";
const dialog = () => document.querySelector("dialog")?.textContent?.replace(/\s+/g, " ") ?? "";
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((one) => one.textContent?.trim() === label);

function click(label: string) {
  button(label)!.focus();
  button(label)!.click();
  flushSync();
}

/** The page on `chosen`, with a question and a removal that succeed. */
async function open(chosen: Repository = TREE) {
  const backend = new GitBackend(screenOf([MOONSEED, TREE], "forgejo", chosen));
  backend.replies.git_worktree_ask_remove = () => ASKED;
  backend.replies.git_worktree_remove = () => {
    backend.replies.git_look = () => screenOf([MOONSEED], "forgejo");
    return { repository: MOONSEED.id, branch: "rook/fix" };
  };
  shown = mount(GitView, { target: document.body, props: {} });
  await vi.waitFor(() => expect(backend.count("git_look")).toBe(2));
  flushSync();
  return backend;
}

async function ask() {
  click("Remove this worktree…");
  await vi.waitFor(() => expect(document.querySelector("dialog")).not.toBeNull());
  flushSync();
}

test("offers it for a chat's worktree and for no other repository", async () => {
  await open(MOONSEED);
  expect(button("Remove this worktree…")).toBeUndefined();
});

test("names what stays and what goes, and starts on Cancel", async () => {
  const backend = await open();
  await ask();
  expect(backend.calls.find((call) => call.command === "git_worktree_ask_remove")?.args).toEqual({
    repository: "id-tree",
  });
  for (const words of ["“fix”", "rook/fix stays", "“Fix the bar”", ".env", "target/", "and 3 more", "for good"]) {
    expect(dialog()).toContain(words);
  }
  expect(document.activeElement).toBe(button("Cancel"));
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  button("Remove worktree")!.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(true);
  click("Cancel");
  expect(backend.count("git_worktree_remove")).toBe(0);
});

test("after Cancel the focus is on its button, also if the press never focused it", async () => {
  await open();
  (document.activeElement as HTMLElement).blur();
  // As assistive technology presses: a click without focus.
  button("Remove this worktree…")!.click();
  await vi.waitFor(() => expect(document.querySelector("dialog")).not.toBeNull());
  flushSync();
  click("Cancel");
  expect(document.activeElement).toBe(button("Remove this worktree…"));
});

test("says that there are no ignored files", async () => {
  const backend = await open();
  backend.replies.git_worktree_ask_remove = () => ({ ...ASKED, ignored: [], more: 0 });
  await ask();
  expect(dialog()).toContain("It has no ignored files or folders.");
  expect(dialog()).not.toContain("for good");
});

test("removes it after a yes, shows the project and says what stays", async () => {
  const backend = await open();
  await ask();
  click("Remove worktree");
  await vi.waitFor(() => expect(page()).toContain("The worktree “fix” of Moonseed is gone."));
  expect(backend.calls.find((call) => call.command === "git_worktree_remove")?.args).toEqual({
    repository: "id-tree",
    token: "token-1",
  });
  expect(page()).toContain("The branch rook/fix stays, and its chat can be linked to the project.");
  expect(document.querySelector("[role=status]")?.textContent).toBe("Moonseed on Forgejo");
  expect(button("Remove this worktree…")).toBeUndefined();
  // Its button is gone: the focus is on the repository's, also after a press that left it nowhere.
  await vi.waitFor(() => expect(document.activeElement?.textContent).toMatch(/^Repository:/));
});

test("asks again when something has changed, and tells a refusal", async () => {
  const backend = await open();
  backend.replies.git_worktree_remove = () => Promise.reject({ kind: "ask_again", message: "changed" });
  await ask();
  click("Remove worktree");
  await vi.waitFor(() => expect(dialog()).toContain("Something has changed since you were asked"));
  expect(backend.count("git_worktree_ask_remove")).toBe(2);
  backend.replies.git_worktree_remove = () => Promise.reject({ kind: "refused", message: "stop the answer first" });
  click("Remove worktree");
  await vi.waitFor(() => expect(page()).toContain("stop the answer first"));
  expect(backend.count("git_worktree_ask_remove")).toBe(2);
  backend.replies.git_worktree_ask_remove = () => Promise.reject({ kind: "refused", message: "1 file has changes" });
  click("Remove this worktree…");
  await vi.waitFor(() => expect(page()).toContain("1 file has changes"));
  expect(document.querySelector("dialog")).toBeNull();
});

const OTHER: Repository = { ...MOONSEED, id: "id-other", name: "Other" };

async function choose(name: string) {
  [...document.querySelectorAll("button")].find((one) => one.textContent?.trim().startsWith("Repository:"))!.click();
  flushSync();
  await vi.waitFor(() => expect(document.querySelector("input[type=search]")).not.toBeNull());
  [...document.querySelectorAll<HTMLButtonElement>("li button")].find((row) => row.textContent === name)!.click();
  flushSync();
}

/** A yes whose answer comes after the owner has gone to another repository. */
async function answeredElsewhere() {
  const backend = await open();
  backend.replies.git_look = () => screenOf([MOONSEED, TREE, OTHER], "forgejo");
  window.dispatchEvent(new FocusEvent("focus"));
  await vi.waitFor(() => expect(backend.count("git_look")).toBe(3));
  let answer!: { give: (value: unknown) => void; refuse: (error: unknown) => void };
  backend.replies.git_worktree_remove = () => new Promise((give, refuse) => (answer = { give, refuse }));
  await ask();
  click("Remove worktree");
  await vi.waitFor(() => expect(answer).toBeDefined());
  await choose("Other");
  return { backend, answer };
}

test("says that a removal failed, though another repository is chosen by then", async () => {
  const { answer } = await answeredElsewhere();
  answer.refuse({ kind: "other", message: "Git failed: no room" });
  await vi.waitFor(() => expect(page()).toContain("Removing the worktree “fix” of Moonseed failed: Git failed: no room"));
});

test("says that something changed, though another repository is chosen by then", async () => {
  const { backend, answer } = await answeredElsewhere();
  answer.refuse({ kind: "ask_again", message: "changed" });
  await vi.waitFor(() => expect(page()).toContain("so nothing was done"));
  expect(backend.count("git_worktree_ask_remove")).toBe(1);
});

test("leaves the owner where they are when a removal ends after a switch", async () => {
  const { backend, answer } = await answeredElsewhere();
  backend.replies.git_look = () => screenOf([MOONSEED, OTHER], "forgejo");
  answer.give({ repository: MOONSEED.id, branch: "rook/fix" });
  await vi.waitFor(() => expect(page()).toContain("The worktree “fix” of Moonseed is gone."));
  expect(document.querySelector("[role=status]")?.textContent).toBe("Other on Forgejo");
});

test("has no yes while the editor holds unsaved text of a file in the worktree", async () => {
  const session = 7_001;
  new EditorBackend({ "a.ts": "one" }, session);
  const files = filesOf(session, "/home/user/Documents/Projects/.rook-worktrees/Moonseed/fix");
  await files.open("a.ts");
  files.edit("a.ts", "mine");
  clearMocks();
  await open();
  await ask();
  expect(dialog()).toContain("you have not saved");
  expect(button("Remove worktree")).toBeUndefined();
  forgetFiles(session);
});
