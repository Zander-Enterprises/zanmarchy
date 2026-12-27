// Tests for the Memory page: what it shows, what it asks the backend to do, and
// that a note is deleted only after a yes.
import { mockIPC } from "@tauri-apps/api/mocks";
import { flushSync } from "svelte";
import { afterEach, beforeEach, expect, test } from "vitest";
import {
  $,
  all,
  alerts,
  button,
  cleanUp,
  labelled,
  press,
  settle,
  show,
  textIn,
  type,
  use,
} from "../hub/fixtures/screen";
import { sections } from "../shell/navigation";
import Memory from "./Memory.svelte";
import { type Note, NOTES_CHANGED } from "./protocol";

const ALPHA = "/home/user/Documents/Projects/alpha";
const GONE = "/home/user/Documents/Projects/gone";

const note = (id: number, text: string, changes: Partial<Note> = {}): Note => ({
  id,
  text,
  project: null,
  source: "typed",
  cloud: false,
  created_ms: 1000,
  updated_ms: 1000,
  ...changes,
});

let notes: Note[];
let on: boolean;
let calls: [string, unknown][];
/** Commands that fail, with what they say. */
let failing: Record<string, string>;

beforeEach(() => {
  notes = [
    note(1, "Use tabs"),
    note(2, "Alpha uses port 8000", { project: ALPHA, source: "chat", cloud: true }),
    note(3, "Old one", { project: GONE, source: "chat_gone", updated_ms: 2000 }),
  ];
  on = true;
  calls = [];
  failing = {};
});

afterEach(cleanUp);

async function open() {
  mockIPC((command, args) => {
    calls.push([command, args]);
    if (failing[command]) throw failing[command];
    if (command === "memory_list") return { on, limit: 500, notes };
    if (command === "memory_reach") return { local: 3, cloud: 1, held_back: 2 };
    if (command === "project_list") {
      return { path: "/home/user/Documents/Projects", real: "", names: ["alpha"], left_out: 0 };
    }
    if (command === "memory_delete") notes = notes.filter((one) => one.id !== (args as { id: number }).id);
    if (command === "memory_set_on") on = (args as { on: boolean }).on;
    return null;
  });
  show(Memory);
  await settle();
}

const page = () => textIn(document.body);
const rows = () => all("ul[aria-label=Notes] li");
const words = () => rows().map((row) => textIn(row.querySelector(".words")));
const row = (at: number) => rows()[at] as HTMLElement;
const asked = (command: string) => calls.filter(([name]) => name === command).map(([, args]) => args);
const field = (label: string) => labelled(label) as HTMLInputElement;

async function choose(label: string, value: string) {
  const select = field(label) as unknown as HTMLSelectElement;
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
}

async function tickBox(box: HTMLInputElement) {
  box.click();
  await settle();
}

const cloudBox = (at: number) => row(at).querySelector("input[type=checkbox]") as HTMLInputElement;

test("Memory has its line in the sidebar, before Settings", () => {
  const ids = sections.map((section) => section.id);
  expect(sections.find((section) => section.id === "memory")).toMatchObject({ label: "Memory", icon: "storage" });
  expect(ids.slice(-2)).toEqual(["memory", "settings"]);
});

test("shows each note with its place and source, and says that chats use them", async () => {
  await open();
  expect(page()).toContain("Rook's chats use these notes");
  expect(page()).toContain("A message that begins with “remember that” or “remember:” saves one.");
  expect(words()).toEqual(["Use tabs", "Alpha uses port 8000", "Old one"]);
  expect(textIn(row(0))).toContain("Everywhere · Typed by you");
  expect(textIn(row(1))).toContain("alpha · From a chat ·");
  expect(textIn(row(2))).toContain("gone · From a chat that is gone");
  expect(textIn(row(2))).toContain("changed");
  expect(textIn(row(0))).not.toContain("changed");
  expect(cloudBox(1).checked).toBe(true);
  expect(cloudBox(0).checked).toBe(false);
});

test("searches the notes, without regard to case", async () => {
  await open();
  type(field("Search"), " PORT ");
  expect(words()).toEqual(["Alpha uses port 8000"]);
  type(field("Search"), "nothing like it");
  expect(words()).toEqual([]);
  expect(page()).toContain("No note matches.");
});

test("filters by where a note belongs, and says what a chat there would get", async () => {
  await open();
  expect(page()).not.toContain("would get");
  await choose("Show", ALPHA);
  expect(words()).toEqual(["Alpha uses port 8000"]);
  expect(page()).toContain(
    "A chat in alpha would get 3 notes with a local model, and 1 note with a cloud engine (2 held back)",
  );
  await choose("Show", "everywhere");
  expect(words()).toEqual(["Use tabs"]);
  expect(page()).toContain("A chat in Home would get");
  // A folder that is gone can still be chosen.
  await choose("Show", GONE);
  expect(words()).toEqual(["Old one"]);
  expect(asked("memory_reach")).toEqual([{ project: ALPHA }, { project: null }, { project: GONE }]);
});

test("adds a note for everywhere or for a project, and empties the box", async () => {
  await open();
  type(field("New note"), "first");
  await use("Add note");
  expect(field("New note").value).toBe("");
  type(field("New note"), "second");
  await choose("Where it belongs", "alpha");
  await use("Add note");
  expect(asked("memory_add")).toEqual([
    { text: "first", project: null },
    { text: "second", project: "alpha" },
  ]);
});

test("keeps the text of a note that is refused, and says why", async () => {
  failing.memory_add = "This looks like a password.";
  await open();
  type(field("New note"), "kept text");
  await use("Add note");
  expect(alerts()).toEqual(["! This looks like a password."]);
  expect(field("New note").value).toBe("kept text");
});

test("edits a note, warns that its cloud yes goes, and keeps the box if refused", async () => {
  await open();
  await use("Edit", row(1));
  expect(document.activeElement).toBe(field("Note"));
  expect(textIn(row(1))).toContain("A changed text is for local models only");
  type(field("Note"), "Alpha uses port 9000");
  failing.memory_edit = "No.";
  await use("Save", row(1));
  expect(alerts()).toEqual(["! No."]);
  expect(field("Note").value).toBe("Alpha uses port 9000");
  delete failing.memory_edit;
  await use("Save", row(1));
  expect(asked("memory_edit")[1]).toEqual({ id: 2, text: "Alpha uses port 9000" });
  expect(field("Note")).toBeUndefined();
  expect(document.activeElement).toBe(button("Edit", row(1)));
});

test("leaves an edit without saving it", async () => {
  await open();
  await use("Edit", row(0));
  expect(textIn(row(0))).not.toContain("local models only");
  await use("Cancel", row(0));
  expect(asked("memory_edit")).toEqual([]);
  expect(words()[0]).toBe("Use tabs");
});

test("allows a note for the cloud with the text on the screen, and takes it back", async () => {
  await open();
  await tickBox(cloudBox(0));
  await tickBox(cloudBox(1));
  expect(asked("memory_set_cloud")).toEqual([
    { id: 1, allowed: true, seen: "Use tabs" },
    { id: 2, allowed: false, seen: "Alpha uses port 8000" },
  ]);
});

test("shows what holds when the cloud choice does not take", async () => {
  failing.memory_set_cloud = "The note has changed.";
  await open();
  await tickBox(cloudBox(0));
  expect(alerts()).toEqual(["! The note has changed."]);
  expect(cloudBox(0).checked).toBe(false);
});

test("tells the window when it has changed a note", async () => {
  let told = 0;
  const hear = () => told++;
  window.addEventListener(NOTES_CHANGED, hear);
  await open();
  expect(told).toBe(0);
  await use("Delete", row(0));
  button("Delete note").click();
  await settle();
  expect(told).toBe(1);
  window.removeEventListener(NOTES_CHANGED, hear);
});

test("turns memory off, and then says a chat would get nothing", async () => {
  await open();
  const box = all("label").find((one) => textIn(one) === "Memory")?.querySelector("input") as HTMLInputElement;
  expect(box.checked).toBe(true);
  await tickBox(box);
  expect(asked("memory_set_on")).toEqual([{ on: false }]);
  expect(box.checked).toBe(false);
  await choose("Show", "everywhere");
  expect(page()).toContain("Memory is off, so a chat would get no notes.");
});

test("deletes a note only after a yes, which Enter doesn't give", async () => {
  await open();
  await use("Delete", row(0));
  const dialog = $<HTMLDialogElement>("dialog") as HTMLDialogElement;
  expect(textIn(dialog)).toContain("Use tabs");
  expect(document.activeElement).toBe(button("Cancel", dialog));
  button("Delete note", dialog).focus();
  press("Enter");
  await settle();
  expect(asked("memory_delete")).toEqual([]);
  await use("Cancel", dialog);
  expect($("dialog")).toBeNull();
  expect(words()).toHaveLength(3);

  await use("Delete", row(0));
  button("Delete note").click();
  flushSync();
  await settle();
  expect(asked("memory_delete")).toEqual([{ id: 1 }]);
  expect($("dialog")).toBeNull();
  expect(words()).toEqual(["Alpha uses port 8000", "Old one"]);
});

test("shows all notes again when the last note of a gone folder is deleted", async () => {
  await open();
  await choose("Show", GONE);
  await use("Delete", row(0));
  button("Delete note").click();
  await settle();
  expect(words()).toEqual(["Use tabs", "Alpha uses port 8000"]);
});

test("says that nothing was deleted when the delete fails", async () => {
  failing.memory_delete = "The disk is full.";
  await open();
  await use("Delete", row(0));
  button("Delete note").click();
  await settle();
  expect(textIn($("dialog"))).toContain("Nothing was deleted: The disk is full.");
  expect(words()).toHaveLength(3);
});

test("says when the notes can't be read, and reads again", async () => {
  failing.memory_list = "The store is damaged.";
  await open();
  expect(alerts()[0]).toContain("The store is damaged.");
  delete failing.memory_list;
  await use("Try again");
  expect(words()).toHaveLength(3);
});

test("says why no project can be chosen", async () => {
  failing.project_list = "Documents/Projects can't be opened";
  await open();
  expect(page()).toContain("No project can be chosen: Documents/Projects can't be opened");
});
