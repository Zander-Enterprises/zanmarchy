// The chat beside the code, in the whole app: who opens it, what goes with it,
// and what it must not do to a card. Keys and focus: interaction.md.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, entryOf, project, question, SESSION, viewOf } from "../chat/fixtures/backend";
import { forgetFiles } from "../editor/files.svelte";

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

// CodeMirror throws on it inside its own update; a browser fires it later.
document.addEventListener("selectionchange", (event) => event.stopImmediatePropagation(), true);

const usualWidth = window.innerWidth;

function resize(width: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: width });
  window.dispatchEvent(new Event("resize"));
  flushSync();
}

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", View);
  resize(1280);
});

afterEach(async () => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  forgetFiles(SESSION);
  clearMocks();
  vi.unstubAllGlobals();
  resize(usualWidth);
});

const $ = <E extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const pane = () => $("main .pane") as HTMLElement;
const isBeside = () => pane().classList.contains("beside") && $("main")!.classList.contains("split");
const isAway = () => pane().classList.contains("hidden");
const banner = () => $("[aria-label='Waiting for your permission']");
const button = (label: string) =>
  [...document.querySelectorAll("button")].find(
    (one) => (one.getAttribute("aria-label") ?? one.textContent?.trim()) === label,
  ) as HTMLButtonElement;
const toggle = () => button("Chat beside the code");
const chat = () =>
  [...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")].find((b) => b.textContent === "Chat")!;
/** The code editor's text is in a shadow root, so its host has the focus. */
const codeHost = () => [...document.querySelectorAll(".code > div")].find((div) => div.shadowRoot);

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
const chord = (more: KeyboardEventInit = {}) => press("J", { ctrlKey: true, shiftKey: true, ...more });
const settle = () => new Promise((done) => setTimeout(done));

function type(text: string) {
  box().value = text;
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

const folder = project("moonseed");

async function start(messages = [question(1, "hi"), answer(2)]): Promise<Backend> {
  const backend = new Backend();
  backend.replies.chat_open = () => viewOf({ folder, messages });
  backend.replies.session_list = () => [entryOf(SESSION, { folder })];
  backend.replies.editor_list = () => ({ entries: [{ name: "a.ts", path: "a.ts", kind: "file" }], cut: false });
  backend.replies.editor_open = () => ({ kind: "text", text: "const a = 1;", stamp: "1" });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(button("Files")).toBeTruthy());
  flushSync();
  return backend;
}

/** From the chat page to the editor's. */
async function toCodePage() {
  click(button("Files"));
  await vi.waitFor(() => expect(toggle()).toBeTruthy());
  await settle();
}

async function openBeside() {
  click(toggle());
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
}

async function toChatPage() {
  click(button("Back to chat"));
  await settle();
}

async function openFile() {
  await vi.waitFor(() => expect($("[role=treeitem]")).toBeTruthy());
  click($("[role=treeitem]")!);
  await vi.waitFor(() => expect(codeHost()).toBeTruthy());
  await settle();
}

async function ask(backend: Backend, card = cardOf()) {
  await backend.tell({ type: "ask", answer: 2, card });
  flushSync();
}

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

test("it is closed until the owner opens it, also when a card arrives", async () => {
  const backend = await start();
  await toCodePage();
  expect(isAway()).toBe(true);
  expect(toggle().getAttribute("aria-expanded")).toBe("false");
  await ask(backend);
  expect(isAway()).toBe(true);
  expect(toggle().getAttribute("aria-expanded")).toBe("false");
  expect(banner()).not.toBeNull();
});

test("the button shows the one chat beside the code, at the text box and never at a card", async () => {
  const backend = await start();
  const [first, messages] = [box(), $("[aria-label=Messages]")];
  type("half a sentence");
  await toCodePage();
  await ask(backend);
  await openBeside();
  expect(isBeside()).toBe(true);
  expect(toggle().getAttribute("aria-expanded")).toBe("true");
  expect(document.querySelectorAll("textarea")).toHaveLength(1);
  expect(box()).toBe(first);
  expect(box().value).toBe("half a sentence");
  expect($("main .pane [aria-label=Messages]")).toBe(messages);
  expect(button("Back to chat")).toBeTruthy();
  expect(backend.count("chat_decide")).toBe(0);

  click(toggle());
  await settle();
  expect(isAway()).toBe(true);
  expect(toggle().getAttribute("aria-expanded")).toBe("false");
});

test("a card that arrives beside the code takes no focus", async () => {
  const backend = await start();
  await toCodePage();
  await openBeside();
  toggle().focus();
  await ask(backend);
  expect(button("Allow this once")).toBeTruthy();
  expect(document.activeElement).toBe(toggle());
});

test("whether it is open lasts from page to page", async () => {
  await start();
  await toCodePage();
  await openBeside();
  nav("Git");
  expect(isAway()).toBe(true);
  nav("Chat");
  await toCodePage();
  expect(isBeside()).toBe(true);
});

const moves: [string, () => Promise<void>, () => Promise<void> | void][] = [
  [
    "from the chat page to beside the code",
    async () => {
      await toCodePage();
      await openBeside();
      await toChatPage();
    },
    () => click(button("Files")),
  ],
  ["from out of sight to beside the code", toCodePage, () => click(toggle())],
  [
    "from beside the code to the chat page with Ctrl+J",
    async () => {
      await toCodePage();
      await openBeside();
    },
    () => void press("j", { ctrlKey: true }),
  ],
  [
    "into a window that is wide enough again",
    async () => {
      await toCodePage();
      await openBeside();
      toggle().focus();
      resize(1099);
    },
    () => resize(1100),
  ],
];

test.each(moves)("Allow waits its second again %s", async (_, before, move) => {
  const backend = await start();
  await before();
  await ask(backend);
  const allow = () => button("Allow this once");
  await vi.waitFor(() => expect(allow().disabled).toBe(false), { timeout: 3000 });
  // The editor's page is loaded by now, so that no timer of it is faked.
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await move();
  flushSync();
  expect(allow().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(999);
  expect(allow().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  flushSync();
  expect(allow().disabled).toBe(false);
  expect(backend.count("chat_decide")).toBe(0);
});

test("an open review goes beside the code, where Review's yes waits a second again", async () => {
  const backend = await start();
  await toCodePage();
  await openBeside();
  await toChatPage();
  await ask(backend, changeCard());
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  click(button("Review changes"));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  comeIntoView();
  await vi.advanceTimersByTimeAsync(1000);
  const yes = button("Change the file");
  expect(yes.disabled).toBe(false);

  click(button("Files"));
  await vi.advanceTimersByTimeAsync(0);
  expect(isBeside()).toBe(true);
  expect(button("Change the file")).toBe(yes);
  expect(yes.disabled).toBe(true);
  comeIntoView();
  await vi.advanceTimersByTimeAsync(999);
  expect(yes.disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  flushSync();
  expect(yes.disabled).toBe(false);
});

test("Review changes waits a second again beside the code", async () => {
  const backend = await start();
  await toCodePage();
  await ask(backend, changeCard());
  const review = () => button("Review changes");
  await vi.waitFor(() => expect(review().disabled).toBe(false), { timeout: 3000 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  click(toggle());
  expect(review().disabled).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  expect(review().disabled).toBe(false);
});

test.each([
  ["closed", async () => {}],
  [
    "open, but the window too narrow",
    async () => {
      await openBeside();
      toggle().focus();
      resize(1099);
    },
  ],
  [
    "open, but another page shown",
    async () => {
      await openBeside();
      nav("Git");
    },
  ],
])("the bar says that a card waits while the chat is %s", async (_, set) => {
  const backend = await start();
  await toCodePage();
  await set();
  await ask(backend);
  expect(isAway()).toBe(true);
  expect(banner()?.textContent).toContain("Rook waits for your permission");
});

test("no bar is over the chat that is in sight beside the code", async () => {
  const backend = await start();
  await toCodePage();
  await openBeside();
  await ask(backend);
  expect(banner()).toBeNull();
  // Said once, by the chat itself.
  expect($("p.said")?.textContent).toBe("");
});

test("another chat that waits is still said over the chat beside the code", async () => {
  const backend = await start();
  await toCodePage();
  await openBeside();
  backend.replies.session_list = () => [
    entryOf(SESSION, { folder }),
    entryOf(SESSION + 1, { title: "Other chat", doing: "asking" }),
  ];
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(banner()?.textContent).toContain("in the chat “Other chat”"));
  expect(isBeside()).toBe(true);
});

test("unsent text is marked on Chat only while the chat is out of sight", async () => {
  // No answer under way, whose mark would win.
  await start([question(1, "hi")]);
  type("half a sentence");
  await toCodePage();
  expect(chat().dataset.mark).toBe("draft");
  await openBeside();
  expect(chat().dataset.mark).toBeUndefined();
});

test("Escape in the text box goes back to the code and answers nothing", async () => {
  const backend = await start();
  await toCodePage();
  await openFile();
  await openBeside();
  await ask(backend);
  box().focus();
  expect(press("Escape", {}, box()).defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(codeHost());
  expect(isBeside()).toBe(true);
  expect(backend.count("chat_decide")).toBe(0);
  expect(button("Allow this once")).toBeTruthy();
});

test("with no file open, Escape in the text box goes to the file tree", async () => {
  await start();
  await toCodePage();
  await vi.waitFor(() => expect($("[role=treeitem]")).toBeTruthy());
  await openBeside();
  press("Escape", {}, box());
  expect(document.activeElement?.getAttribute("role")).toBe("treeitem");
});

test.each([
  ["that ends a word being composed", { isComposing: true }],
  ["that WebKit sends after a composed word", { keyCode: 229 }],
])("an Escape %s leaves the focus in the box", async (_, more) => {
  await start();
  await toCodePage();
  await openBeside();
  expect(press("Escape", more, box()).defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(box());
});

test("Escape on the chat page is left alone, also after the chat was beside the code", async () => {
  await start();
  await toCodePage();
  await openBeside();
  await toChatPage();
  box().focus();
  expect(press("Escape", {}, box()).defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(box());
});

test("Ctrl+Shift+J opens and closes it, and closing from inside it goes back to the code", async () => {
  await start();
  await toCodePage();
  await openFile();
  expect(chord().defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(isBeside()).toBe(true);
  chord();
  await vi.waitFor(() => expect(document.activeElement).toBe(codeHost()));
  expect(isAway()).toBe(true);
});

test("closing it from outside it leaves the focus where it is", async () => {
  await start();
  await toCodePage();
  await openBeside();
  toggle().focus();
  click(toggle());
  await settle();
  expect(isAway()).toBe(true);
  expect(document.activeElement).toBe(toggle());
});

test.each([
  ["held down", { repeat: true }],
  ["with Alt", { altKey: true }],
  ["with the logo key", { metaKey: true }],
  ["without Ctrl", { ctrlKey: false }],
])("Ctrl+Shift+J %s opens nothing", async (_, more) => {
  await start();
  await toCodePage();
  chord(more);
  await settle();
  expect(isAway()).toBe(true);
});

test("Ctrl+Shift+J does nothing while a dialog is open", async () => {
  await start();
  await toCodePage();
  const dialog = document.body.appendChild(document.createElement("dialog"));
  dialog.showModal();
  chord();
  dialog.remove();
  expect(isAway()).toBe(true);
});

test("Ctrl+Shift+J does nothing under the sessions panel", async () => {
  await start();
  await toCodePage();
  press("k", { ctrlKey: true });
  await settle();
  chord();
  expect(isAway()).toBe(true);
});

test("Ctrl+Shift+J does nothing away from the editor's page", async () => {
  await start();
  nav("Git");
  expect(chord().defaultPrevented).toBe(false);
  nav("Chat");
  expect(chord().defaultPrevented).toBe(false);
  await toCodePage();
  expect(isAway()).toBe(true);
});

test.each([
  ["the button", () => click(toggle())],
  ["Ctrl+Shift+J", () => void chord()],
])("in a narrow window %s leads to the chat page", async (_, use) => {
  await start();
  await toCodePage();
  resize(1099);
  expect(toggle().hasAttribute("aria-expanded")).toBe(false);
  use();
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(pane().classList.contains("page")).toBe(true);
  // It did not open it for a wider window.
  resize(1280);
  await toCodePage();
  expect(isAway()).toBe(true);
});

test("a chat in use goes to its own page when the window gets too narrow, and typing goes on", async () => {
  await start();
  await toCodePage();
  await openBeside();
  resize(1099);
  expect(pane().classList.contains("page")).toBe(true);
  expect(document.activeElement).toBe(box());
});

test("a question open in the column stays in sight when the window gets too narrow", async () => {
  await start();
  await toCodePage();
  await openBeside();
  toggle().focus();
  const dialog = pane().appendChild(document.createElement("dialog"));
  dialog.setAttribute("open", "");
  resize(1099);
  dialog.remove();
  expect(pane().classList.contains("page")).toBe(true);
});

test("a chat not in use only goes out of sight when the window gets too narrow", async () => {
  await start();
  await toCodePage();
  await openBeside();
  toggle().focus();
  resize(1099);
  expect(isAway()).toBe(true);
  expect(document.activeElement).toBe(toggle());
});

test("a file that opens late takes no focus from the chat", async () => {
  const backend = await start();
  let arrive = () => {};
  backend.replies.editor_open = () =>
    new Promise((done) => (arrive = () => done({ kind: "text", text: "const a = 1;", stamp: "1" })));
  await toCodePage();
  await vi.waitFor(() => expect($("[role=treeitem]")).toBeTruthy());
  click($("[role=treeitem]")!);
  await openBeside();
  arrive();
  await vi.waitFor(() => expect(codeHost()).toBeTruthy());
  await settle();
  expect(document.activeElement).toBe(box());
});

test("the rest of a double click and Enter held down do nothing on the button", async () => {
  await start();
  await toCodePage();
  toggle().dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  flushSync();
  expect(isAway()).toBe(true);
  expect(press("Enter", { repeat: true }, toggle()).defaultPrevented).toBe(true);
});

test("a reader who scrolled up stays at the same message beside the code", async () => {
  await start([1, 2, 3, 4, 5, 6].map((id) => question(id, "a long one")));
  await toCodePage();
  await openBeside();
  await toChatPage();
  const area = $("[aria-label=Messages]")!.parentElement!;
  // Each message is taller beside the code than on the page.
  const height = () => (isBeside() ? 150 : 100);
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
  click(button("Files"));
  await vi.waitFor(() => expect(top).toBe(2 * 150 + 30));
});
