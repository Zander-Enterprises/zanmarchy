// Tests for the question before Rook closes during a push: it asks every time,
// starts on keeping Rook open, and never closes by itself.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test } from "vitest";
import { MOONSEED, screenOf } from "../frame/fixtures/backend";
import ClosingQuestion from "./ClosingQuestion.svelte";
import { SyncBackend, syncOf } from "./fixtures/backend";

let shown: ReturnType<typeof mount>;
let backend: SyncBackend;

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
