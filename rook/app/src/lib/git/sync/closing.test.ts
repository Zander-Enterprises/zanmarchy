// Tests for the question before Rook closes during a push: it asks every time,
// starts on keeping Rook open, and never closes by itself.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test } from "vitest";
import { type Files, Tab, filesOf, unsavedCount } from "../../editor/files.svelte";
import { MOONSEED, screenOf } from "../frame/fixtures/backend";
import ClosingQuestion from "./ClosingQuestion.svelte";
import { SyncBackend, syncOf } from "./fixtures/backend";

let shown: ReturnType<typeof mount>;
let backend: SyncBackend;
let made: Files[] = [];

function unsavedFile(session: number, path: string, text: string): Tab {
  const files = filesOf(session);
  if (!made.includes(files)) made.push(files);
  const tab = new Tab(path);
  tab.text = text;
  files.tabs.push(tab);
  return tab;
}

const settle = async () => {
  for (let turns = 0; turns < 5; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};

beforeEach(async () => {
  backend = new SyncBackend(syncOf({ kind: "nothing_to_do" }), screenOf([MOONSEED]));
  shown = mount(ClosingQuestion, { target: document.body });
  await settle();
});

afterEach(async () => {
  await unmount(shown);
  await settle();
  for (const files of made) files.tabs.splice(0, files.tabs.length);
  made = [];
  clearMocks();
});

const dialog = () => document.querySelector("dialog");
const text = () => dialog()?.textContent?.replace(/\s+/g, " ") ?? "";
const button = (label: string) => {
  const found = [...document.querySelectorAll("button")].find((one) => one.textContent === label);
  if (!found) throw new Error(`no button "${label}" in ${text()}`);
  return found;
};

/** What the backend sends, by the name that docs/rook-git.md gives it. */
async function closeWindow() {
  await emit("rook://git-closing");
  await settle();
}

async function press(label: string) {
  button(label).click();
  await settle();
}

test("closing during a push asks each time, and starts on keeping Rook open", async () => {
  expect(dialog()).toBeNull();
  for (let times = 0; times < 2; times++) {
    await closeWindow();
    expect(document.activeElement).toBe(button("Keep Rook open"));
    expect(text()).toContain("the server may already have the commits");
    await press("Keep Rook open");
    expect(dialog()).toBeNull();
  }
  await closeWindow();
  document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  await settle();
  expect(dialog()).toBeNull();
  expect(backend.count("git_close_rook")).toBe(0);
});

test("answers the backend on every close request, also while the question is open", async () => {
  await closeWindow();
  await closeWindow();
  expect(backend.count("git_is_pushing")).toBe(2);
});

test("a yes closes Rook, and a failure to close is said", async () => {
  await closeWindow();
  backend.replies.git_close_rook = () => Promise.reject("no window");
  await press("Stop the push and close");
  expect(text()).toContain("Rook did not close: no window");
  backend.replies.git_close_rook = () => null;
  await press("Stop the push and close");
  expect(backend.count("git_close_rook")).toBe(2);
});

test.each([
  ["merge", "Close Rook during a merge?", "to merge a pull request", "The merge has ended. Close Rook?"],
  [
    "opening",
    "Close Rook while a pull request is being opened?",
    "to open a pull request",
    "The opening of the pull request has ended. Close Rook?",
  ],
])("closing during the %s asks first, and says that closing does not call it back", async (kind, title, what, ended) => {
  backend.replies.git_is_pushing = () => false;
  backend.replies.git_pull_sending = () => kind;
  await closeWindow();
  expect(document.querySelector("dialog h2")?.textContent).toBe(title);
  expect(text()).toContain(what);
  expect(text()).toContain("Closing does not call it back");
  expect(document.activeElement).toBe(button("Keep Rook open"));
  expect(backend.count("git_close_rook")).toBe(0);

  backend.replies.git_pull_sending = () => null;
  await emit("rook://git-pulls");
  await settle();
  expect(document.querySelector("dialog h2")?.textContent).toBe(ended);
  await press("Close Rook");
  expect(backend.count("git_close_rook")).toBe(1);
});

test("what ended before the question could ask about it is never called a push", async () => {
  backend.replies.git_pull_sending = () => null;
  const closeAfterItEnded = async () => {
    backend.replies.git_is_pushing = () => false;
    await closeWindow();
    expect(document.querySelector("dialog h2")?.textContent).toBe("What Rook was doing has ended. Close Rook?");
    expect(text()).toContain("What Rook was doing ended while you were asked, so closing stops nothing.");
    expect(text()).not.toContain("push");
    await press("Keep Rook open");
  };
  await closeAfterItEnded();
  // Nor after a question about a push, which must not stick.
  backend.replies.git_is_pushing = () => true;
  await closeWindow();
  await press("Keep Rook open");
  await closeAfterItEnded();
});

test("closing with unsaved text asks how many files are lost, and keeping Rook open keeps them", async () => {
  backend.replies.git_is_pushing = () => false;
  const first = unsavedFile(101, "a.ts", "mine");
  unsavedFile(105, "b.ts", "also mine");
  await settle();
  await closeWindow();
  expect(document.querySelector("dialog h2")?.textContent).toBe("Close Rook with unsaved text?");
  expect(text()).toContain("2 files have text that isn't saved");
  expect(text()).toContain("Closing loses it");
  expect(document.activeElement).toBe(button("Keep Rook open"));
  expect(unsavedCount()).toBe(2);
  expect(backend.count("git_close_rook")).toBe(0);
  await press("Keep Rook open");
  expect(dialog()).toBeNull();
  expect(first.text).toBe("mine");
  expect(unsavedCount()).toBe(2);
  expect(backend.count("git_close_rook")).toBe(0);
});

test("closing during a push with unsaved text gives both reasons in one question", async () => {
  unsavedFile(102, "a.ts", "mine");
  await settle();
  await closeWindow();
  expect(document.querySelector("dialog h2")?.textContent).toBe("Close Rook during a push with unsaved text?");
  expect(text()).toContain("the server may already have the commits");
  expect(text()).toContain("1 file has text that isn't saved");
  expect(text()).toContain("Closing loses it");
  expect(button("Close and lose the changes")).toBeTruthy();
  expect(document.activeElement).toBe(button("Keep Rook open"));
  expect(backend.count("git_close_rook")).toBe(0);
});

test("the unsaved number is sent at the start and when it changes, not on every edit", async () => {
  expect(backend.given("editor_unsaved")).toEqual([{ count: 0 }]);
  const files = filesOf(103);
  made.push(files);
  const tab = unsavedFile(103, "a.ts", "one");
  await settle();
  expect(backend.given("editor_unsaved").slice(-1)[0]).toEqual({ count: 1 });
  const sent = backend.count("editor_unsaved");
  files.edit("a.ts", "two");
  files.edit("a.ts", "three");
  await settle();
  expect(backend.count("editor_unsaved")).toBe(sent);
  unsavedFile(103, "b.ts", "other");
  await settle();
  expect(backend.given("editor_unsaved").slice(-1)[0]).toEqual({ count: 2 });
  expect(tab.text).toBe("three");
});

test("when the unsaved text is saved while the question is open, it says so and doesn't close by itself", async () => {
  backend.replies.git_is_pushing = () => false;
  backend.replies.editor_save = () => ({ kind: "saved", stamp: "next", file: null });
  const tab = unsavedFile(104, "a.ts", "mine");
  tab.stamp = "disk";
  await settle();
  await closeWindow();
  expect(text()).toContain("1 file has text that isn't saved");
  await filesOf(104).save("a.ts");
  await settle();
  expect(tab.isUnsaved).toBe(false);
  expect(dialog()).not.toBeNull();
  expect(document.querySelector("dialog h2")?.textContent).toBe("Nothing is unsaved any more. Close Rook?");
  expect(text()).toContain("closing loses nothing");
  expect(document.activeElement).toBe(button("Keep Rook open"));
  expect(backend.count("git_close_rook")).toBe(0);
  await press("Close Rook");
  expect(backend.count("git_close_rook")).toBe(1);
});

test("when the push ends meanwhile it says so, and doesn't close by itself", async () => {
  await closeWindow();
  const ended = { repository: MOONSEED.id, host: "forgejo", doing: null, can_stop: false, progress: null } as const;
  // Another push still runs.
  await backend.tell(ended);
  await settle();
  expect(text()).toContain("Close Rook during a push?");
  backend.replies.git_is_pushing = () => false;
  await backend.tell(ended);
  await settle();
  expect(text()).toContain("The push has ended. Close Rook?");
  expect(document.activeElement).toBe(button("Keep Rook open"));
  expect(backend.count("git_close_rook")).toBe(0);
  await press("Close Rook");
  expect(backend.count("git_close_rook")).toBe(1);
});
