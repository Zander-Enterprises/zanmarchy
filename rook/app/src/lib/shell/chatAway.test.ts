// The chat off its own page, in the whole app: what says that it wants a look,
// the ways back, and what goes with it. Keys: interaction.md.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, endOf, entryOf, question, SESSION } from "../chat/fixtures/backend";
import type { ChatView } from "../chat/protocol";

let app: ReturnType<typeof mount> | undefined;
/** Reports the yes to a change as fully in view: the test window lays nothing out. */
let comeIntoView: () => void;

class View {
  constructor(private told: (seen: { intersectionRatio: number }[]) => void) {}
  observe() {
    comeIntoView = () => {
      this.told([{ intersectionRatio: 1 }]);
      flushSync();
    };
  }
  disconnect() {}
}

beforeEach(() => vi.stubGlobal("IntersectionObserver", View));

afterEach(async () => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
  vi.unstubAllGlobals();
});

const $ = <E extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const isAway = () => $("main .pane")?.classList.contains("hidden") === true;
const chat = () =>
  [...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")].find((b) => b.textContent === "Chat")!;
const mark = () => chat().dataset.mark;
const said = () => $("p.said")?.textContent;
const described = () => document.getElementById(chat().getAttribute("aria-describedby") ?? "")?.textContent;
const chatSays = () => $("section[aria-label=Composer] .actions [role=status]")?.textContent;
const banner = () => $("[aria-label='Waiting for your permission']");
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === label) as HTMLButtonElement;

function click(element: HTMLElement) {
  element.click();
  flushSync();
}

const nav = (label: string) =>
  click([...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")].find((b) => b.textContent === label)!);

function press(key: string, more: KeyboardEventInit = {}, at: EventTarget = document.activeElement ?? document.body) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  at.dispatchEvent(event);
  flushSync();
  return event;
}
const ctrlJ = (more: KeyboardEventInit = {}) => press("j", { ctrlKey: true, ...more });

function type(text: string) {
  box().value = text;
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

async function start(view: Partial<ChatView> = {}): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

const running = () => start({ messages: [question(1, "hi"), answer(2)] });

async function ask(backend: Backend, card = cardOf()) {
  await backend.tell({ type: "ask", answer: 2, card });
  flushSync();
}

test("another page has the chat's parts out of sight, and there is no tray", async () => {
  await start();
  expect(isAway()).toBe(false);
  nav("Git");
  expect(isAway()).toBe(true);
  expect($("[aria-label='Chat tray']")).toBeNull();
  expect(banner()).toBeNull();
});

test("there is one box and one conversation, which keep the draft from place to place", async () => {
  await start({ messages: [question(1, "where is the moon")] });
  const [first, conversation] = [box(), $("[aria-label=Messages]")];
  type("half a sentence");
  nav("Git");
  nav("Chat");
  expect(document.querySelectorAll("textarea")).toHaveLength(1);
  expect(box()).toBe(first);
  expect(box().value).toBe("half a sentence");
  expect($("[aria-label=Messages]")).toBe(conversation);
});

test("Ctrl+J leads from another page to the chat's text box", async () => {
  await start();
  nav("Git");
  expect(ctrlJ().defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(isAway()).toBe(false);
});

test.each([
  ["held down", { repeat: true }],
  ["with Shift", { shiftKey: true }],
  ["with Alt", { altKey: true }],
  ["with the logo key", { metaKey: true }],
  ["without Ctrl", { ctrlKey: false }],
])("J %s leads nowhere", async (_, more) => {
  await start();
  nav("Git");
  ctrlJ(more);
  await new Promise((done) => setTimeout(done));
  expect(isAway()).toBe(true);
});

test.each(["the dialog", "the body"])("Ctrl+J from %s does nothing while a dialog is open", async (from) => {
  await start();
  nav("Git");
  const dialog = document.body.appendChild(document.createElement("dialog"));
  dialog.showModal();
  press("j", { ctrlKey: true }, from === "the body" ? document.body : dialog);
  dialog.remove();
  expect(isAway()).toBe(true);
});

test("Chat is marked for an answer and, more strongly, a waiting card", async () => {
  const backend = await running();
  nav("Git");
  expect(mark()).toBe("answering");
  expect(described()).toBe("Rook is answering.");
  // Said on the chat page already.
  expect(said()).toBe("");

  await ask(backend);
  expect(mark()).toBe("waiting");
  expect(said()).toContain("waits for your permission");
  expect(banner()?.textContent).toContain("Rook waits for your permission");
  // A card moves nothing by itself, and the bar answers nothing.
  expect(isAway()).toBe(true);
  expect(banner()?.querySelectorAll("button")).toHaveLength(1);

  await backend.tell(endOf(2));
  flushSync();
  expect(mark()).toBeUndefined();
  expect(banner()).toBeNull();
});

test("the bar at a waiting card focuses the box, not the card, and the yes waits again", async () => {
  const backend = await running();
  backend.replies.chat_decide = () => true;
  await ask(backend);
  const allow = () => button("Allow this once");
  // Long after the card came, so that only the move can turn the yes off again.
  await vi.waitFor(() => expect(allow().disabled).toBe(false), { timeout: 3000 });
  nav("Git");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  click(button("Open the chat"));
  expect(allow().disabled).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  await vi.advanceTimersByTimeAsync(1000);
  expect(allow().disabled).toBe(false);
  expect(backend.count("chat_decide")).toBe(0);
});

test("another chat that waits is said on every page, and its button opens it", async () => {
  const backend = new Backend();
  backend.replies.session_list = () => [
    entryOf(SESSION),
    entryOf(SESSION + 1, { title: "Other chat", doing: "asking" }),
  ];
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(banner()?.textContent).toContain("in the chat “Other chat”"));
  expect(mark()).toBe("waiting");
  nav("Git");
  click(button("Open that chat"));
  await vi.waitFor(() => expect(backend.calls.some((call) => call.command === "chat_open" && (call.args as { session?: number }).session === SESSION + 1)).toBe(true));
  expect(isAway()).toBe(false);
});

test("an open review survives the move, and its yes waits a second again", async () => {
  const backend = await running();
  await ask(backend, changeCard());
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  click(button("Review changes"));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  comeIntoView();
  await vi.advanceTimersByTimeAsync(1000);
  const yes = button("Change the file");
  expect(yes.disabled).toBe(false);

  nav("Git");
  nav("Chat");
  expect(button("Change the file")).toBe(yes);
  expect(yes.disabled).toBe(true);
  comeIntoView();
  await vi.advanceTimersByTimeAsync(999);
  expect(yes.disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  flushSync();
  expect(yes.disabled).toBe(false);
});

test("Review changes waits a second again after the card was out of sight", async () => {
  const backend = await running();
  await ask(backend, changeCard());
  const review = () => button("Review changes");
  await vi.waitFor(() => expect(review().disabled).toBe(false), { timeout: 3000 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  nav("Git");
  nav("Chat");
  expect(review().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  expect(review().disabled).toBe(false);
});

test("Escape on another page answers no card", async () => {
  const backend = await running();
  await ask(backend);
  nav("Git");
  press("Escape");
  expect(backend.count("chat_decide")).toBe(0);
  expect(mark()).toBe("waiting");
});

test("text from rook --ask on another page is marked and said, sends nothing and moves nothing", async () => {
  const backend = await start();
  const waiting: string[][] = [];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  nav("Git");
  const here = $<HTMLButtonElement>("nav[aria-label=Sections] [aria-current]")!;
  here.focus();
  waiting.push(["from a program"]);
  await emit("rook://ask");
  await vi.waitFor(() => expect(mark()).toBe("draft"));
  expect(box().value).toBe("from a program");
  expect(document.activeElement).toBe(here);
  expect(isAway()).toBe(true);
  expect(said()).not.toBe("");
  expect(backend.calls.map((call) => call.command).filter((name) => name === "chat_send")).toEqual([]);
});

test("off its page the shell says the news, and nothing is said twice", async () => {
  const backend = await running();
  nav("Git");
  await backend.tell(endOf(2));
  flushSync();
  expect(said()).toBe("Rook's answer has ended. Complete.");
  nav("Chat");
  expect(said()).toBe("");
  expect(chatSays()).toBe("");
});

test("the conversation keeps following, or keeps its place, from one page to another", async () => {
  const backend = await running();
  const area = $("[aria-label=Messages]")!.parentElement!;
  let whole = 500;
  let top = 0;
  Object.defineProperty(area, "clientHeight", { configurable: true, get: () => 100 });
  Object.defineProperty(area, "scrollHeight", { configurable: true, get: () => whole });
  Object.defineProperty(area, "scrollTop", {
    configurable: true,
    get: () => top,
    set: (to: number) => (top = Math.max(0, Math.min(to, whole - 100))),
  });
  const scroll = (to: number) => {
    top = to;
    area.dispatchEvent(new Event("scroll"));
    flushSync();
  };
  const more = async (height: number) => {
    whole = height;
    await backend.tell({ type: "text", answer: 2, text: "x" });
    flushSync();
  };

  scroll(400);
  nav("Git");
  // What a browser does to an area out of sight says nothing about the reader.
  scroll(0);
  await more(700);
  nav("Chat");
  expect(top).toBe(600);

  scroll(250);
  nav("Git");
  scroll(0);
  await more(900);
  nav("Chat");
  expect(top).toBe(250);
});

test("a reader who scrolled up stays at the same message when the text wraps anew", async () => {
  await start({ messages: [1, 2, 3, 4, 5, 6].map((id) => question(id, "a long one")) });
  const area = $("[aria-label=Messages]")!.parentElement!;
  // The window is made narrower while another page is open.
  let height = 100;
  let top = 0;
  Object.defineProperty(area, "clientHeight", { configurable: true, get: () => 100 });
  Object.defineProperty(area, "scrollHeight", { configurable: true, get: () => 6 * height });
  Object.defineProperty(area, "scrollTop", { configurable: true, get: () => top, set: (to: number) => (top = to) });
  const rect = (from: number, tall: number) => ({ top: from, bottom: from + tall }) as DOMRect;
  area.getBoundingClientRect = () => rect(0, 100);
  area.querySelectorAll<HTMLElement>("ol > li").forEach((item, index) => {
    item.getBoundingClientRect = () => rect(index * height - top, height);
  });
  const scroll = (to: number) => {
    top = to;
    area.dispatchEvent(new Event("scroll"));
    flushSync();
  };
  scroll(500);
  // In the third message, 30 below its start.
  scroll(230);
  nav("Git");
  height = 150;
  nav("Chat");
  expect(top).toBe(2 * 150 + 30);
});

/** A card for a change of one line. */
function changeCard() {
  const line = { kind: "added" as const, old: null, new: 1, text: "x", windows_ending: false, no_newline: false };
  const form = { bom: false, ending: "unix" as const, final_newline: true };
  const change = {
    added: 1,
    removed: 0,
    before: form,
    after: form,
    kept: { windows_endings: false, start_mark: false },
    starts_programs: false,
    hunks: [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: 1, lines: [line], cut: false }],
  };
  return cardOf({ tool: "write", action: "write", input: null, change });
}
