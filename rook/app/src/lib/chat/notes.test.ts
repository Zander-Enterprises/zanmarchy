// The line under an answer that got notes: what it says, what it shows when it
// is opened, and that a deleted note's words don't stay.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { NOTES_CHANGED, type Note } from "../memory/protocol";
import type { NotesUsed } from "./protocol";
import UsedNotes from "./UsedNotes.svelte";

let shown: ReturnType<typeof mount> | undefined;
let notes: Note[] = [];
let calls = 0;
let fails = "";

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  document.body.innerHTML = "";
  clearMocks();
});

const note = (id: number, text: string, updated_ms = 1000): Note => ({
  id,
  text,
  project: null,
  source: "typed",
  cloud: false,
  created_ms: 1000,
  updated_ms,
});

function show(used: NotesUsed) {
  calls = 0;
  fails = "";
  mockIPC((command) => {
    expect(command).toBe("memory_list");
    calls++;
    if (fails) throw fails;
    return { on: true, limit: 500, notes };
  });
  shown = mount(UsedNotes, { target: document.body, props: { notes: used, asked: 2000 } });
  flushSync();
}

const summary = () => document.querySelector("summary") as HTMLElement;
const items = () => [...document.querySelectorAll("li")].map((item) => item.textContent?.trim().replace(/\s+/g, " "));
const text = () => document.body.textContent?.replace(/\s+/g, " ").trim();

async function toggle() {
  summary().click();
  await new Promise((done) => setTimeout(done));
  flushSync();
}

test("says how many notes were used and left out", async () => {
  notes = [];
  show({ used: [1], left_out: 0 });
  expect(summary().textContent).toBe("Used 1 note");
  await unmount(shown as object);
  show({ used: [1, 2], left_out: 1 });
  expect(summary().textContent).toBe("Used 2 notes · 1 note didn't fit and was left out");
});

test("with none that fit there is nothing to open", () => {
  show({ used: [], left_out: 3 });
  expect(document.querySelector("details")).toBeNull();
  expect(text()).toBe("3 notes didn't fit and were left out.");
});

test("opens to the notes it names, read only then", async () => {
  notes = [note(1, "Use tabs"), note(2, "Port 8000", 3000), note(3, "not in this answer")];
  show({ used: [2, 1, 9], left_out: 0 });
  // A native summary, which Enter and Space open.
  expect(summary().tagName).toBe("SUMMARY");
  expect(calls).toBe(0);
  await toggle();
  expect(items()).toEqual(["Port 8000 (changed since you asked)", "Use tabs", "a note that is deleted"]);
  await toggle();
  expect(document.querySelector("li")).toBeNull();
  expect(calls).toBe(1);
});

test("a note deleted on the Memory page goes from an open list", async () => {
  notes = [note(1, "Use tabs")];
  show({ used: [1], left_out: 0 });
  await toggle();
  notes = [];
  window.dispatchEvent(new Event(NOTES_CHANGED));
  await vi.waitFor(() => expect(items()).toEqual(["a note that is deleted"]));
  expect(text()).not.toContain("Use tabs");
  // A closed one reads nothing.
  await toggle();
  const before = calls;
  window.dispatchEvent(new Event(NOTES_CHANGED));
  expect(calls).toBe(before);
});

test("a late reply of an older read doesn't bring a deleted note back", async () => {
  const replies: ((view: unknown) => void)[] = [];
  mockIPC(() => new Promise((done) => replies.push(done)));
  shown = mount(UsedNotes, { target: document.body, props: { notes: { used: [1], left_out: 0 }, asked: 2000 } });
  flushSync();
  await toggle();
  window.dispatchEvent(new Event(NOTES_CHANGED));
  await vi.waitFor(() => expect(replies).toHaveLength(2));
  replies[1]?.({ on: true, limit: 500, notes: [] });
  replies[0]?.({ on: true, limit: 500, notes: [note(1, "Use tabs")] });
  await new Promise((done) => setTimeout(done));
  flushSync();
  expect(items()).toEqual(["a note that is deleted"]);
});

test("says why the notes can't be read", async () => {
  show({ used: [1], left_out: 0 });
  fails = "the store is damaged";
  await toggle();
  expect(document.querySelector("[role=alert]")?.textContent).toContain("can't be read: the store is damaged");
});
