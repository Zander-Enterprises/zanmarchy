// The chat off its own page, in the whole app: the button, the tray, and what
// goes with the chat from one place to the other. Keys: interaction.md.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, endOf, question, SESSION } from "../chat/fixtures/backend";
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
const tray = () => $("[role=region][aria-label='Chat tray']");
const isOpen = () => tray()?.classList.contains("tray") === true;
const toggle = () => $<HTMLButtonElement>("button[aria-label='Chat tray']") as HTMLButtonElement;
const mark = () => $(".strip [data-mark]")?.dataset.mark;
const said = () => $(".strip [role=status]")?.textContent;
const described = () => document.getElementById(toggle().getAttribute("aria-describedby")!)?.textContent;
const chatSays = () => $("section[aria-label=Composer] .actions [role=status]")?.textContent;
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

test("the chat page has the chat and nothing extra", async () => {
  await start();
  expect($(".strip")).toBeNull();
  expect(tray()).toBeNull();
  expect($("main .dock textarea")).not.toBeNull();
  expect($("main .dock footer[aria-label=Status]")).not.toBeNull();
});

test("another page has no chat box, approvals or status line until the tray is opened", async () => {
  await start();
  nav("Settings");
  expect(tray()?.classList.contains("hidden")).toBe(true);
  expect($("main .dock footer")).toBeNull();
  expect(toggle().getAttribute("aria-expanded")).toBe("false");

  click(toggle());
  expect(isOpen()).toBe(true);
  expect(toggle().getAttribute("aria-expanded")).toBe("true");
  expect(tray()?.querySelector("h2")?.textContent).toBe("New session");
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
});

test("there is one box and one conversation, which keep the draft from place to place", async () => {
  await start({ messages: [question(1, "where is the moon")] });
  const [first, conversation] = [box(), $("[aria-label=Messages]")];
  type("half a sentence");
  nav("Settings");
  click(toggle());
  expect(document.querySelectorAll("textarea")).toHaveLength(1);
  expect(box()).toBe(first);
  expect(box().value).toBe("half a sentence");
  expect(tray()?.querySelector("[aria-label=Messages]")).toBe(conversation);
  nav("Chat");
  expect(box()).toBe(first);
  expect(box().value).toBe("half a sentence");
});

test("the tray stays open or closed while Rook runs", async () => {
  await start();
  nav("Settings");
  click(toggle());
  nav("Chat");
  nav("Git");
  expect(isOpen()).toBe(true);
  click($<HTMLButtonElement>("button[aria-label='Close chat tray']")!);
  nav("Chat");
  nav("Settings");
  expect(isOpen()).toBe(false);
});

test("Ctrl+J opens the tray at the text box, and closes it again", async () => {
  await start();
  nav("Settings");
  const settings = $<HTMLButtonElement>("nav[aria-label=Sections] [aria-current]")!;
  settings.focus();
  expect(ctrlJ().defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(isOpen()).toBe(true);
  ctrlJ();
  await vi.waitFor(() => expect(document.activeElement).toBe(settings));
  expect(isOpen()).toBe(false);
});

test.each([
  ["held down", { repeat: true }],
  ["with Shift", { shiftKey: true }],
  ["with Alt", { altKey: true }],
  ["with the logo key", { metaKey: true }],
  ["without Ctrl", { ctrlKey: false }],
])("J %s opens nothing", async (_, more) => {
  await start();
  nav("Settings");
  ctrlJ(more);
  expect(isOpen()).toBe(false);
});

test("Ctrl+J on the chat page goes to the text box and leaves the tray as it was", async () => {
  await start();
  box().blur();
  ctrlJ();
  expect(document.activeElement).toBe(box());
  nav("Settings");
  expect(isOpen()).toBe(false);
});

test("Escape in the tray closes it and gives the focus back", async () => {
  await start();
  nav("Settings");
  const settings = $<HTMLButtonElement>("nav[aria-label=Sections] [aria-current]")!;
  settings.focus();
  ctrlJ();
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  press("Escape");
  await vi.waitFor(() => expect(document.activeElement).toBe(settings));
  expect(isOpen()).toBe(false);
});

test("an Escape that something inside has used leaves the tray open", async () => {
  await start();
  nav("Settings");
  click(toggle());
  box().addEventListener("keydown", (event) => event.preventDefault(), { once: true });
  press("Escape", {}, box());
  expect(isOpen()).toBe(true);
});

test("the close button gives the focus to the chat button", async () => {
  await start();
  nav("Settings");
  click(toggle());
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  const close = $<HTMLButtonElement>("button[aria-label='Close chat tray']")!;
  close.focus();
  click(close);
  await vi.waitFor(() => expect(document.activeElement).toBe(toggle()));
});

test("Full page shows the chat page with the focus in the box", async () => {
  await start();
  nav("Settings");
  click(toggle());
  click($<HTMLButtonElement>("button[aria-label='Open as the chat page']")!);
  expect(tray()).toBeNull();
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
});

test("sending from the tray stays on the page", async () => {
  const backend = await start();
  backend.replies.chat_send = () => 2;
  nav("Settings");
  click(toggle());
  type("hello");
  press("Enter", {}, box());
  await vi.waitFor(() => expect(backend.count("chat_send")).toBe(1));
  await vi.waitFor(() => expect(box().value).toBe(""));
  expect(isOpen()).toBe(true);
});

test("the chat button marks an answer and, more strongly, a waiting card", async () => {
  const backend = await running();
  nav("Settings");
  expect(mark()).toBe("answering");
  expect(described()).toBe("Rook is answering.");
  // Said on the chat page already.
  expect(said()).toBe("");

  await ask(backend);
  expect(mark()).toBe("waiting");
  expect(toggle().classList.contains("primary")).toBe(true);
  expect(said()).toContain("waits for your permission");
  // A card opens nothing by itself.
  expect(isOpen()).toBe(false);

  // An open tray says it all itself.
  click(toggle());
  expect(said()).toBe("");
  await backend.tell(endOf(2));
  flushSync();
  expect(mark()).toBeUndefined();
});

test("opening the tray at a waiting card focuses the box, and the yes waits again", async () => {
  const backend = await running();
  backend.replies.chat_decide = () => true;
  nav("Settings");
  await ask(backend);
  const allow = () => button("Allow this once");
  // Long after the card came, while it was out of sight.
  await vi.waitFor(() => expect(allow().disabled).toBe(false), { timeout: 3000 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  click(toggle());
  expect(allow().disabled).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  await vi.advanceTimersByTimeAsync(1000);
  expect(allow().disabled).toBe(false);
  expect(backend.count("chat_decide")).toBe(0);
});

test("an open review survives the move, and its yes waits a second again", async () => {
  const backend = await running();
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
  await ask(backend, cardOf({ tool: "write", action: "write", input: null, change }));
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  click(button("Review changes"));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  comeIntoView();
  await vi.advanceTimersByTimeAsync(1000);
  const yes = button("Change the file");
  expect(yes.disabled).toBe(false);

  nav("Settings");
  click(toggle());
  expect(button("Change the file")).toBe(yes);
  expect(yes.disabled).toBe(true);
  comeIntoView();
  await vi.advanceTimersByTimeAsync(999);
  expect(yes.disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  flushSync();
  expect(yes.disabled).toBe(false);
});

test("Escape at a card in the tray closes the tray and answers nothing", async () => {
  const backend = await running();
  nav("Settings");
  click(toggle());
  await ask(backend);
  button("Refuse").focus();
  press("Escape");
  await vi.waitFor(() => expect(isOpen()).toBe(false));
  expect(backend.count("chat_decide")).toBe(0);
  expect(mark()).toBe("waiting");
});

test("text from rook --ask opens the tray on another page, sends nothing and takes no focus", async () => {
  const backend = await start();
  const waiting: string[][] = [];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  nav("Settings");
  const settings = $<HTMLButtonElement>("nav[aria-label=Sections] [aria-current]")!;
  settings.focus();
  waiting.push(["from a program"]);
  await emit("rook://ask");
  await vi.waitFor(() => expect(isOpen()).toBe(true));
  expect(box().value).toBe("from a program");
  expect(document.activeElement).toBe(settings);
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open"]);
});

test("the conversation keeps following, or keeps its place, from one place to the other", async () => {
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
  nav("Settings");
  // What a browser does to an area out of sight says nothing about the reader.
  scroll(0);
  await more(700);
  click(toggle());
  expect(top).toBe(600);

  scroll(250);
  click($<HTMLButtonElement>("button[aria-label='Close chat tray']")!);
  scroll(0);
  await more(900);
  nav("Chat");
  expect(top).toBe(250);
});

test("with the tray closed the strip says the news, and nothing is said twice", async () => {
  const backend = await running();
  nav("Settings");
  await backend.tell(endOf(2));
  flushSync();
  const ended = "Rook's answer has ended. Complete.";
  expect(said()).toBe(ended);
  expect(described()).toBe("");

  click(toggle());
  expect(said()).toBe("");
  expect(chatSays()).toBe("");
  // Nor on closing it again.
  click(toggle());
  expect(said()).toBe("");
  nav("Chat");
  expect(chatSays()).toBe("");
});

test("news that comes while the tray is open is said in the tray", async () => {
  const backend = await running();
  nav("Settings");
  click(toggle());
  await backend.tell(endOf(2));
  flushSync();
  expect(chatSays()).toBe("Rook's answer has ended. Complete.");
  expect(said()).toBe("");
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

test("Review changes waits a second again after the card moves", async () => {
  const backend = await running();
  await ask(backend, changeCard());
  const review = () => button("Review changes");
  await vi.waitFor(() => expect(review().disabled).toBe(false), { timeout: 3000 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  nav("Settings");
  click(toggle());
  expect(review().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  expect(review().disabled).toBe(false);
});

test("Allow waits a second again when the card goes from the tray to the page", async () => {
  const backend = await running();
  nav("Settings");
  click(toggle());
  await ask(backend);
  const allow = () => button("Allow this once");
  await vi.waitFor(() => expect(allow().disabled).toBe(false), { timeout: 3000 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  nav("Chat");
  expect(allow().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  expect(allow().disabled).toBe(false);
});

test("Escape on the chat page leaves an open tray open", async () => {
  await start();
  nav("Settings");
  click(toggle());
  nav("Chat");
  expect(press("Escape", {}, box()).defaultPrevented).toBe(false);
  nav("Settings");
  expect(isOpen()).toBe(true);
});

test("Escape that ends a word being composed leaves the tray open", async () => {
  await start();
  nav("Settings");
  click(toggle());
  press("Escape", { isComposing: true }, box());
  expect(isOpen()).toBe(true);
});

test("closing the tray from outside it leaves the focus where it is", async () => {
  await start();
  nav("Settings");
  click(toggle());
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  const git = [...document.querySelectorAll<HTMLButtonElement>("nav[aria-label=Sections] button")].find(
    (b) => b.textContent === "Git",
  )!;
  git.focus();
  ctrlJ();
  await new Promise((done) => setTimeout(done));
  expect(isOpen()).toBe(false);
  expect(document.activeElement).toBe(git);
});

test.each([
  ["turned off", (opener: HTMLButtonElement) => (opener.disabled = true)],
  ["gone", (opener: HTMLButtonElement) => opener.remove()],
])("a tray opened from a button that is now %s gives the focus to the chat button", async (_, spoil) => {
  await start();
  nav("Settings");
  const opener = $("main > section.content")!.appendChild(document.createElement("button"));
  opener.focus();
  ctrlJ();
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  spoil(opener);
  press("Escape");
  await vi.waitFor(() => expect(document.activeElement).toBe(toggle()));
  opener.remove();
});

test.each(["the dialog", "the body"])("Ctrl+J from %s does nothing while a dialog is open", async (from) => {
  await start();
  nav("Settings");
  const dialog = document.body.appendChild(document.createElement("dialog"));
  dialog.showModal();
  press("j", { ctrlKey: true }, from === "the body" ? document.body : dialog);
  dialog.remove();
  expect(isOpen()).toBe(false);
});

test("text from rook --ask on the chat page leaves the tray closed", async () => {
  const backend = await start();
  const waiting = [["from a program"]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  await emit("rook://ask");
  await vi.waitFor(() => expect(box().value).toBe("from a program"));
  nav("Settings");
  expect(isOpen()).toBe(false);
});

test("a reader who scrolled up stays at the same message when the text wraps anew", async () => {
  await start({ messages: [1, 2, 3, 4, 5, 6].map((id) => question(id, "a long one")) });
  const area = $("[aria-label=Messages]")!.parentElement!;
  // Each message is taller in the narrow tray than on the page.
  const height = () => (isOpen() ? 150 : 100);
  let top = 0;
  Object.defineProperty(area, "clientHeight", { configurable: true, get: () => 100 });
  Object.defineProperty(area, "scrollHeight", { configurable: true, get: () => 6 * height() });
  Object.defineProperty(area, "scrollTop", { configurable: true, get: () => top, set: (to: number) => (top = to) });
  const rect = (from: number, tall: number) => ({ top: from, bottom: from + tall }) as DOMRect;
  area.getBoundingClientRect = () => rect(0, 100);
  area.querySelectorAll<HTMLElement>("ol > li").forEach((item, index) => {
    item.getBoundingClientRect = () => rect(index * height() - top, height());
  });
  const scroll = (to: number) => {
    top = to;
    area.dispatchEvent(new Event("scroll"));
    flushSync();
  };
  scroll(500);
  // In the third message, 30 below its start.
  scroll(230);
  nav("Settings");
  click(toggle());
  expect(top).toBe(2 * 150 + 30);
});

test("the session of the tray's title is the one on the screen", async () => {
  const backend = await start({ session: SESSION, messages: [question(1, "hi")] });
  nav("Settings");
  click(toggle());
  expect(tray()?.querySelector("h2")?.textContent).toBe("Conversation");
  expect(backend.count("chat_open")).toBe(1);
});
