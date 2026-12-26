// Tests for "Undo" at a changed file, in the whole app.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, endOf, question, viewOf } from "./fixtures/backend";
import type { ChangedFile, ChatView } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const file = (more: Partial<ChangedFile> = {}): ChangedFile => ({
  id: 5,
  path: "/p/a.txt",
  added: 2,
  removed: 1,
  state: "written",
  note: null,
  ...more,
});

/** The app with one answer that changed `changed`, ended unless `view` says else. */
async function show(changed: ChangedFile, view: Partial<ChatView> = {}): Promise<Backend> {
  const messages = [question(1, "hi"), answer(2, { state: "complete" })];
  const backend = new Backend({ messages, changed: { 2: [changed] }, ...view });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

/** A backend that asks about the change, and counts what it is asked. */
async function asking(to_trash = false) {
  const backend = await show(file());
  const asked: unknown[] = [];
  const done: unknown[] = [];
  backend.replies.chat_undo_ask = (args) => {
    asked.push(args);
    return { file: "/p/a.txt", to_trash, token: "t1" };
  };
  backend.replies.chat_undo = (args) => {
    done.push(args);
    return null;
  };
  return { backend, asked, done };
}

const line = () => document.querySelector("article [aria-labelledby$='-changed'] li");
const button = (label: string, within: ParentNode = document) =>
  [...within.querySelectorAll("button")].find((found) => found.textContent === label);
const dialog = () => document.querySelector("dialog");
const said = () => line()?.querySelector("[role=status]");
const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim();

async function open() {
  button("Undo", line()!)!.click();
  await vi.waitFor(() => expect(dialog()).not.toBeNull());
  flushSync();
}

test("Undo asks first, by file name, starts on Cancel, and Cancel undoes nothing", async () => {
  const { asked, done } = await asking();
  expect(dialog()).toBeNull();
  await open();
  expect(asked).toEqual([{ session: 7, change: 5 }]);
  expect(done).toEqual([]);
  expect(text(dialog())).toContain("A yes puts back what a.txt held before Rook's change.");
  expect(text(dialog())).toContain("/p/a.txt");
  expect(document.activeElement).toBe(button("Cancel", dialog()!));
  // Enter on the yes button clicks nothing.
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  button("Undo", dialog()!)!.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(true);
  button("Cancel", dialog()!)!.click();
  flushSync();
  expect(dialog()).toBeNull();
  expect(done).toEqual([]);
  expect(button("Undo", line()!)).toBeDefined();
});

test("a yes carries the token and says Undone, where the focus goes", async () => {
  const { backend, done } = await asking();
  await open();
  button("Undo", dialog()!)!.click();
  await vi.waitFor(() => expect(text(said())).toBe("Undone."));
  expect(done).toEqual([{ session: 7, change: 5, token: "t1" }]);
  await backend.tell({ type: "changed", answer: 2, file: file({ state: "undone" }) });
  flushSync();
  expect(text(line())).toContain("Written, then undone.");
  expect(button("Undo", line()!)).toBeUndefined();
  await vi.waitFor(() => expect(document.activeElement).toBe(said()));
});

test("a created file is said to go to the Trash", async () => {
  await asking(true);
  await open();
  expect(text(dialog())).toContain("Rook created a.txt. A yes moves it to the Trash.");
});

test("a yes that fails says why, and may be tried again", async () => {
  const { backend } = await asking();
  backend.replies.chat_undo = () => Promise.reject({ kind: "refused", message: "It changed\u202e." });
  await open();
  button("Undo", dialog()!)!.click();
  await vi.waitFor(() => expect(text(said())).toBe("It changed\\u{202e}."));
  expect(button("Undo", line()!)).toBeDefined();
});

// Undoing a later change of the same file can make this one possible.
test("a refusal says why and keeps the button, which works on the next try", async () => {
  const backend = await show(file());
  backend.replies.chat_undo_ask = () => Promise.reject({ kind: "refused", message: "It was changed." });
  button("Undo", line()!)!.click();
  await vi.waitFor(() => expect(text(said())).toBe("It was changed."));
  expect(dialog()).toBeNull();
  backend.replies.chat_undo_ask = () => ({ file: "/p/a.txt", to_trash: false, token: "t2" });
  await open();
});

test("a double click and Enter held down don't ask", async () => {
  const { asked } = await asking();
  const undo = button("Undo", line()!)!;
  undo.dispatchEvent(new MouseEvent("click", { detail: 2, bubbles: true, cancelable: true }));
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  undo.dispatchEvent(held);
  expect(held.defaultPrevented).toBe(true);
  await new Promise((done) => setTimeout(done));
  expect(asked).toEqual([]);
});

test("there is no button where the backend says why, or for a file that was not written", async () => {
  await show(file({ no_undo: "Rook can't undo this one." }));
  expect(text(line())).toContain("Rook can't undo this one.");
  expect(button("Undo", line()!)).toBeUndefined();
  await unmount(app!);
  clearMocks();
  document.body.replaceChildren();
  await show(file({ state: "not_written" }));
  expect(button("Undo", line()!)).toBeUndefined();
});

test("while an answer runs there is no button", async () => {
  const messages = [question(1, "hi"), answer(2)];
  const backend = await show(file(), { messages });
  expect(button("Undo", line()!)).toBeUndefined();
  expect(text(line())).toContain("You can undo this once the answer has ended.");
  await backend.tell(endOf(2));
  flushSync();
  expect(button("Undo", line()!)).toBeDefined();
});
