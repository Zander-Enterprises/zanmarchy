// The line under a message that asked Rook to remember something: what it says, that it deletes
// the note only after a yes, and that a deleted note's words don't stay.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import type { Note } from "../memory/protocol";
import type { Remembered as Outcome } from "./protocol";
import Remembered from "./Remembered.svelte";

let shown: ReturnType<typeof mount> | undefined;
let notes: Note[] = [];
let asked: { command: string; args: unknown }[] = [];
let fails: Record<string, string> = {};

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  document.body.innerHTML = "";
  clearMocks();
  fails = {};
});

const note = (id: number, project: string | null = null, updated_ms = 2000): Note => ({
  id,
  text: "I use pnpm",
  project,
  source: "chat",
  cloud: false,
  created_ms: 2000,
  updated_ms,
});

const settle = async () => {
  await new Promise((done) => setTimeout(done));
  flushSync();
};

async function show(remembered: Outcome) {
  asked = [];
  mockIPC((command, args) => {
    asked.push({ command, args });
    if (fails[command]) throw fails[command];
    if (command === "memory_delete") notes = [];
    return command === "memory_list" ? { on: true, limit: 500, notes } : null;
  });
  shown = mount(Remembered, { target: document.body, props: { remembered, asked: 2000 } });
  await settle();
}

const text = () => document.body.textContent?.replace(/\s+/g, " ").trim();
const button = (name: string) =>
  [...document.querySelectorAll("button")].find((one) => one.textContent?.trim() === name) as HTMLButtonElement;

async function press(name: string) {
  button(name).click();
  await settle();
}

test("says what was saved, and for where", async () => {
  notes = [note(7)];
  await show({ saved: 7 });
  expect(text()).toBe("Saved to memory for everywhere: I use pnpm Delete");
  await unmount(shown as object);
  notes = [note(7, "/home/user/Documents/Projects/alpha", 3000)];
  await show({ saved: 7 });
  expect(text()).toBe("Saved to memory for this project: I use pnpm (changed since) Delete");
});

test("says why nothing was saved, and reads no notes for it", async () => {
  await show({ refused: "A note has at most 500 characters." });
  expect(text()).toBe("! Not saved to memory: A note has at most 500 characters.");
  expect(asked).toEqual([]);
});

test("deletes the note only after a yes, and then says that it is deleted", async () => {
  notes = [note(7)];
  await show({ saved: 7 });
  await press("Delete");
  const dialog = document.querySelector("dialog") as HTMLDialogElement;
  expect(dialog.textContent).toContain("I use pnpm");
  expect(document.activeElement).toBe(button("Cancel"));
  await press("Cancel");
  expect(asked.filter((call) => call.command === "memory_delete")).toEqual([]);
  expect(document.querySelector("dialog")).toBeNull();

  await press("Delete");
  await press("Delete note");
  expect(asked.filter((call) => call.command === "memory_delete")).toEqual([
    { command: "memory_delete", args: { id: 7 } },
  ]);
  expect(document.querySelector("dialog")).toBeNull();
  expect(text()).toBe("The note saved from this message is deleted.");
  expect(document.activeElement?.textContent).toContain("is deleted");
});

test("keeps the question and says why when the note can't be deleted", async () => {
  notes = [note(7)];
  fails = { memory_delete: "the drive is full" };
  await show({ saved: 7 });
  await press("Delete");
  await press("Delete note");
  expect(document.querySelector("dialog")?.textContent).toContain("Nothing was deleted: the drive is full");
});

test("says so when the note can't be read", async () => {
  fails = { memory_list: "the store is damaged" };
  await show({ saved: 7 });
  expect(text()).toBe("! Saved to memory, but the note can't be read: the store is damaged");
});
