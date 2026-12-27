// Tests for one chat's memory switch on the screen (#211): when it is there,
// what it says and sends, and that it follows the switch for all chats.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { NOTES_CHANGED } from "../memory/protocol";
import { answer, Backend, question, SESSION, viewOf } from "./fixtures/backend";
import type { ChatView } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const composer = () => $("section[aria-label=Composer]") as HTMLElement;
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);
const USES = "This chat uses your notes.";
const DOESNT = "This chat doesn't use your notes, and saves none.";

async function show(view: Partial<ChatView> = {}): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

const sent = (backend: Backend) =>
  backend.calls.filter((call) => call.command === "chat_set_memory").map((call) => call.args);

test("the switch asks the backend, and shows what the backend then holds", async () => {
  const backend = await show();
  backend.replies.chat_set_memory = ({ on }) => {
    backend.replies.chat_open = () => viewOf({ memory_off: !on });
    return null;
  };
  expect(composer().textContent).toContain(USES);
  button("Don't use notes")?.click();
  expect(document.activeElement).toBe($("textarea"));
  await vi.waitFor(() => expect(composer().textContent).toContain(DOESNT));
  await vi.waitFor(() => expect(button("Use notes")?.disabled).toBe(false));
  button("Use notes")?.click();
  await vi.waitFor(() => expect(composer().textContent).toContain(USES));
  expect(sent(backend)).toEqual([
    { session: SESSION, on: false },
    { session: SESSION, on: true },
  ]);
});

test("nothing can be sent until the switch is saved", async () => {
  const backend = await show();
  let save = (_: null) => {};
  backend.replies.chat_set_memory = () => new Promise((done) => (save = done));
  const box = $<HTMLTextAreaElement>("textarea")!;
  box.value = "What do you know about me?";
  box.dispatchEvent(new Event("input", { bubbles: true }));
  button("Don't use notes")?.click();
  await vi.waitFor(() => expect(sent(backend)).toHaveLength(1));
  flushSync();
  box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  expect(button("Don't use notes")?.disabled).toBe(true);
  expect(backend.count("chat_send")).toBe(0);
  save(null);
  await vi.waitFor(() => expect(button("Don't use notes")?.disabled).toBe(false));
});

test("a change that is refused is said, and the chat stays as it was", async () => {
  const backend = await show();
  backend.replies.chat_set_memory = () => Promise.reject({ kind: "busy", message: "wait for the answer" });
  button("Don't use notes")?.click();
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("This chat was not changed."));
  expect(composer().textContent).toContain(USES);
});

test("a screen reader is told the sentence, which is also the tooltip", async () => {
  await show({ memory_off: true });
  const sentence = [...composer().querySelectorAll("p[role=status]")].find((p) => p.textContent === DOESNT);
  expect(sentence?.id).toBeTruthy();
  expect(button("Use notes")?.getAttribute("aria-describedby")).toBe(sentence?.id);
  expect(button("Use notes")?.closest("[title]")?.getAttribute("title")).toBe(DOESNT);
});

test("the switch is off while an answer is written", async () => {
  await show({ messages: [question(1, "hi"), answer(2)] });
  expect(button("Don't use notes")?.disabled).toBe(true);
});

test("with memory off for all chats there is no switch", async () => {
  await show({ memory_on: false, memory_off: true });
  expect(button("Use notes")).toBeUndefined();
  expect(button("Don't use notes")).toBeUndefined();
  expect(composer().textContent).not.toContain("notes");
});

test("before there is a chat there is no switch", async () => {
  const backend = new Backend();
  backend.replies.chat_open = () => new Promise(() => {});
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(1));
  flushSync();
  expect(button("Don't use notes")).toBeUndefined();
});

test("the switch goes and comes with the one for all chats, turned on the Memory page", async () => {
  const backend = await show();
  const turns = async (on: boolean) => {
    backend.replies.memory_list = () => ({ on, limit: 500, notes: [] });
    window.dispatchEvent(new Event(NOTES_CHANGED));
  };
  await turns(false);
  await vi.waitFor(() => expect(button("Don't use notes")).toBeUndefined());
  await turns(true);
  await vi.waitFor(() => expect(button("Don't use notes")).toBeDefined());
});
