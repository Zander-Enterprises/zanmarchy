// Tests for the chat's keys, in the whole app: a new chat, stop, and the chats beside
// the open one, and that they keep quiet at a question.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, entryOf, project, question, SESSION, viewOf } from "./fixtures/backend";
import { chatKey } from "./keys";
import type { ChatView, SessionView } from "./protocol";

const OTHER = SESSION + 1;
const THIRD = SESSION + 2;

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
  document.body.innerHTML = "";
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const rows = () => [...document.querySelectorAll<HTMLElement>("[data-session]")];
const openRow = () => $<HTMLElement>("[data-session][aria-current]")?.dataset.session;
const form = () => $("[role=group][aria-label='New session']");
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === label);

const NEW = { key: "n", ctrlKey: true };
const STOP = { key: "S", ctrlKey: true, shiftKey: true };
const NEXT = { key: "PageDown", altKey: true };
const PREVIOUS = { key: "PageUp", altKey: true };

/** Presses a key where the focus is, and says whether the app used it. */
function press(init: KeyboardEventInit): boolean {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document.body).dispatchEvent(event);
  flushSync();
  return event.defaultPrevented;
}

/** A chat in Home and two in a project, the Home one open. */
async function show(view: Partial<ChatView> = {}): Promise<Backend> {
  const list: SessionView[] = [
    entryOf(SESSION),
    entryOf(OTHER, { folder: project("app") }),
    entryOf(THIRD, { folder: project("app") }),
  ];
  const backend = new Backend();
  backend.replies.session_list = () => list;
  backend.replies.chat_open = ({ session }) => {
    const id = typeof session === "number" ? session : SESSION;
    return viewOf({ session: id, ...(id === SESSION && view) });
  };
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(rows().length).toBe(3));
  await vi.waitFor(() => expect(openRow()).toBe(String(SESSION)));
  flushSync();
  return backend;
}

const running = { messages: [question(1, "q"), answer(2, { state: "running" })] };

test("only the exact chord is one of the chat's keys", () => {
  const of = (init: KeyboardEventInit) => chatKey(new KeyboardEvent("keydown", init));
  expect([NEW, STOP, NEXT, PREVIOUS].map(of)).toEqual(["new", "stop", "next", "previous"]);
  for (const chord of [NEW, STOP, NEXT, PREVIOUS]) {
    expect(of({ ...chord, metaKey: true })).toBeNull();
    expect(of({ ...chord, isComposing: true })).toBeNull();
    const { ctrlKey, altKey, shiftKey } = chord as KeyboardEventInit;
    expect(of({ ...chord, ctrlKey: !ctrlKey })).toBeNull();
    expect(of({ ...chord, altKey: !altKey })).toBeNull();
    expect(of({ ...chord, shiftKey: !shiftKey })).toBeNull();
  }
  expect(of({ key: "Enter", ctrlKey: true })).toBeNull();
  expect(of({ key: "Home", altKey: true })).toBeNull();
});

test("Ctrl+N opens the choice of the folder once and starts nothing", async () => {
  const backend = await show();
  expect($("[title='New session (Ctrl+N)'] button")?.textContent).toBe("New session");
  box().focus();
  expect(press(NEW)).toBe(true);
  await vi.waitFor(() => expect(document.activeElement?.tagName).toBe("SELECT"));
  expect(form()).not.toBeNull();
  // Again: back to the choice, which stays as it is.
  box().focus();
  press(NEW);
  expect(document.activeElement?.tagName).toBe("SELECT");
  expect(backend.changes).toEqual([]);
});

test("a held key acts once", async () => {
  const backend = await show(running);
  expect(press({ ...STOP, repeat: true })).toBe(true);
  press({ ...NEW, repeat: true });
  press({ ...NEXT, repeat: true });
  expect(backend.count("chat_stop")).toBe(0);
  expect(backend.count("chat_open")).toBe(1);
  expect(form()).toBeNull();
});

test("Ctrl+Shift+S stops the answer with one press, from the text box, and sends nothing", async () => {
  const backend = await show(running);
  await vi.waitFor(() => expect(button("Stop")).toBeDefined());
  expect(button("Stop")?.parentElement?.title).toBe("Stop the answer (Ctrl+Shift+S)");
  box().focus();
  expect(press(STOP)).toBe(true);
  await vi.waitFor(() => expect(backend.count("chat_stop")).toBe(1));
  expect(document.activeElement).toBe(box());
  expect(backend.count("chat_send")).toBe(0);
});

test("Alt+PageDown and Alt+PageUp walk the list and keep each chat's unsent text", async () => {
  const backend = await show();
  expect(rows()[0]?.title).toBe("Next chat (Alt+PageDown), previous chat (Alt+PageUp)");
  box().focus();
  box().value = "half a thought";
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();

  press(PREVIOUS);
  expect(backend.count("chat_open")).toBe(1);
  press(NEXT);
  await vi.waitFor(() => expect(openRow()).toBe(String(OTHER)));
  expect(box().value).toBe("");
  expect(document.activeElement).toBe(box());
  press(NEXT);
  await vi.waitFor(() => expect(openRow()).toBe(String(THIRD)));
  press(NEXT);
  expect(backend.count("chat_open")).toBe(3);
  press(PREVIOUS);
  await vi.waitFor(() => expect(openRow()).toBe(String(OTHER)));
  press(PREVIOUS);
  await vi.waitFor(() => expect(openRow()).toBe(String(SESSION)));
  expect(box().value).toBe("half a thought");
  expect(backend.count("chat_send")).toBe(0);
});

test("a chat in a closed folder is still the next one", async () => {
  await show();
  const folder = [...document.querySelectorAll<HTMLButtonElement>("button[aria-expanded=true]")].find((b) =>
    b.textContent?.includes("app"),
  );
  folder?.click();
  flushSync();
  expect(rows()).toHaveLength(1);
  press(NEXT);
  await vi.waitFor(() => expect(openRow()).toBe(String(OTHER)));
});

const cardTitle = () => $("[aria-label=Approvals] h2")?.textContent;

/** A chat whose card waits, with the focus on the card's Refuse. */
async function showCard(): Promise<Backend> {
  const backend = await show({ ...running, card: cardOf() });
  await vi.waitFor(() => expect(button("Refuse")).toBeDefined());
  button("Refuse")?.focus();
  expect(document.activeElement).toBe(button("Refuse"));
  return backend;
}

test("at a card Ctrl+Shift+S does nothing", async () => {
  const backend = await showCard();
  expect(press(STOP)).toBe(false);
  expect(backend.count("chat_stop")).toBe(0);
  expect(backend.count("chat_decide")).toBe(0);
  expect(document.activeElement).toBe(button("Refuse"));
});

test("a key leaves a waiting card as a click does, and it waits unanswered on the way back", async () => {
  const backend = await showCard();
  const title = cardTitle();
  expect(press(NEXT)).toBe(true);
  // Out of the card at once, while the card is still on the screen.
  expect(document.activeElement).toBe(box());
  await vi.waitFor(() => expect(openRow()).toBe(String(OTHER)));
  expect(cardTitle()).toBeUndefined();

  press(PREVIOUS);
  await vi.waitFor(() => expect(cardTitle()).toBe(title));
  expect(openRow()).toBe(String(SESSION));
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open", "chat_open", "chat_open"]);
  const byKey = backend.calls[1];

  rows()[1]?.click();
  await vi.waitFor(() => expect(openRow()).toBe(String(OTHER)));
  expect(backend.calls[3]).toEqual(byKey);
});

test("past the end of the list the focus stays in the card", async () => {
  const backend = await showCard();
  expect(press(PREVIOUS)).toBe(true);
  expect(document.activeElement).toBe(button("Refuse"));
  expect(backend.count("chat_open")).toBe(1);
  expect(backend.count("chat_decide")).toBe(0);
});

test("Ctrl+N at a card goes to the choice of the folder and answers nothing", async () => {
  const backend = await showCard();
  const title = cardTitle();
  expect(press(NEW)).toBe(true);
  await vi.waitFor(() => expect(document.activeElement?.tagName).toBe("SELECT"));
  expect(cardTitle()).toBe(title);
  expect(backend.count("chat_decide")).toBe(0);
});

test("at the question of a link none of the keys does anything", async () => {
  const linked = answer(2, { state: "running", text: "[docs](https://example.com)" });
  const backend = await show({ messages: [question(1, "q"), linked] });
  await vi.waitFor(() => expect($("button.link")).not.toBeNull());
  $<HTMLButtonElement>("button.link")?.click();
  await vi.waitFor(() => expect($("dialog[open]")).not.toBeNull());
  for (const chord of [NEW, STOP, NEXT, PREVIOUS]) expect(press(chord)).toBe(false);
  expect(backend.count("chat_open")).toBe(1);
  expect(backend.count("chat_stop")).toBe(0);
  expect(form()).toBeNull();
});

test("at a dialog none of the keys does anything", async () => {
  const backend = await show(running);
  $<HTMLButtonElement>("[data-delete]")?.click();
  await vi.waitFor(() => expect($("dialog[open]")).not.toBeNull());
  for (const chord of [NEW, STOP, NEXT, PREVIOUS]) expect(press(chord)).toBe(false);
  expect(backend.count("chat_open")).toBe(1);
  expect(backend.count("chat_stop")).toBe(0);
  expect(form()).toBeNull();
});
