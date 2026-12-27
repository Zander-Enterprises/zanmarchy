// Tests for the chat on the screen, in the whole app: what the owner sees, and
// what the keyboard, the buttons and scrolling do.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { viewOf as sectionView } from "../shell/fixtures/view";
import { sections } from "../shell/navigation";
import { answer, Backend, cardOf, endOf, entryOf, later, question, SESSION, viewOf } from "./fixtures/backend";
import type { ChatView, Message } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  sections.length = 0;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const area = () => $("main section.content") as HTMLElement;
const articles = () => [...document.querySelectorAll("article")];
// Not one in the closed sessions panel, which nobody can press.
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (b) => b.textContent?.startsWith(label) && !b.closest("[hidden]"),
  );
const hint = () => document.getElementById(box().getAttribute("aria-describedby") ?? "")?.textContent;
// Beside Stop and Send; the chat's mode has a status of its own.
const news = () => $("section[aria-label=Composer] .actions [role=status]")?.textContent;

async function show(view: Partial<ChatView> = {}): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

function type(text: string) {
  box().value = text;
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** Presses a key in the text box. True if the box would still act on it. */
function press(key: string, more: Record<string, unknown> = {}): boolean {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  for (const [name, value] of Object.entries(more)) Object.defineProperty(event, name, { value });
  const acts = box().dispatchEvent(event);
  flushSync();
  return acts;
}

/** Clicks a button the way a mouse or a key does: it has the focus then. */
function click(label: string) {
  const found = button(label);
  if (!found) throw new Error(`no button "${label}"`);
  found.focus();
  found.click();
  flushSync();
}

const half = (more: Partial<Message> = {}) => [question(1, "hi"), answer(2, { text: "half", ...more })];

test("an answer says which notes it got, also when that is heard after its end", async () => {
  const backend = await show({ messages: [question(1, "hi"), answer(2, { state: "stopped" })] });
  expect(articles()[1]?.textContent).not.toContain("Used");
  await backend.tell({ type: "notes", answer: 2, notes: { used: [4, 5], left_out: 0 } });
  flushSync();
  expect(articles()[1]?.textContent).toContain("Used 2 notes");
  expect(articles()[0]?.textContent).not.toContain("Used");
});

test("a message goes out with Enter and its answer appears piece by piece", async () => {
  const backend = await show();
  backend.replies.chat_send = () => 2;
  type("How?\n<b>now</b>");
  expect(press("Enter")).toBe(false);
  await vi.waitFor(() => expect(box().value).toBe(""));
  expect(backend.calls[1]).toEqual({ command: "chat_send", args: { session: SESSION, text: "How?\n<b>now</b>" } });

  await backend.tell({ type: "started", question: question(1, "How?\n<b>now</b>"), answer: answer(2) });
  flushSync();
  expect(articles()[0]?.textContent).toContain("You");
  expect(articles()[0]?.textContent).toContain("How?\n<b>now</b>");
  expect(articles()[1]?.textContent).toContain("Rook · the model is shown when the answer ends");
  expect(articles()[1]?.textContent).toContain("Waiting for the first words.");
  expect(articles()[1]?.textContent).toContain("The model may be loading or busy. If Rook has to start its engine");
  expect(button("Stop")).toBeDefined();

  await backend.tell({ type: "text", answer: 2, text: "Like " });
  flushSync();
  expect(articles()[1]?.textContent).toContain("Like");
  expect(articles()[1]?.textContent).toContain("Still writing…");
  await backend.tell({ type: "text", answer: 2, text: "this." });
  await backend.tell(endOf(2, { model: "qwen3.5:4b" }));
  flushSync();
  expect(articles()[1]?.textContent).toContain("Like this.");
  expect(articles()[1]?.textContent).toContain("Rook · qwen3.5:4b");
  expect(articles()[1]?.querySelector(".note")).toBeNull();
  expect(news()).toContain("Complete.");
  expect(button("Stop")).toBeUndefined();
  expect(button("Ask again")).toBeUndefined();
});

test("nothing a model writes becomes live", async () => {
  const hostile = '<img src="http://x.test/a.png"><script>1</script>[a](http://x.test) ![b](http://x.test/b.png)';
  const messages = [
    question(1, hostile),
    answer(2, { text: `${hostile}\n\`\`\`${hostile}\n${hostile}\n\`\`\``, model: hostile, problem: hostile }),
  ];
  await show({
    messages,
    refused: [{ tool: hostile, why: hostile }],
    card: cardOf({ tool: hostile, input: { [hostile]: hostile }, files: [{ path: hostile, kind: "file" }] }),
  });
  expect($("main")?.querySelectorAll("img, script, a, iframe, video").length).toBe(0);
  expect(articles()[1]?.querySelector(".code code")?.textContent).toBe(hostile);
});

test("a code block's label comes after a word of Rook's own", async () => {
  await show({ messages: half({ state: "complete", text: "```Waiting for permission\na\n```\n~~~\nb\n~~~" }) });
  const names = [...document.querySelectorAll(".code .note")].map((note) => note.textContent);
  expect(names).toEqual(["Code · Waiting for permission", "Code"]);
});

test("hidden characters are written out where they could mislead, not in prose", async () => {
  const hidden = "a\u202eb";
  const shown = "a\\u{202e}b";
  await show({
    messages: half({ text: `${hidden}\n\`\`\`${hidden}\n${hidden}` }),
    refused: [{ tool: hidden, why: "no" }],
    card: cardOf({ tool: hidden, input: { command: hidden }, files: [{ path: hidden, kind: "file" }] }),
  });
  expect(articles()[1]?.querySelector(".text")?.textContent).toBe(hidden);
  expect($(".code .note")?.textContent).toBe(`Code · ${shown}`);
  const places = "article code, section[aria-label=Approvals] code";
  const codes = [...document.querySelectorAll(places)].map((code) => code.textContent);
  expect(codes).toEqual([shown, shown, shown, shown, `{\n  "command": "${shown}"\n}`]);
});

test("a paragraph that is done isn't drawn again as the answer grows", async () => {
  const backend = await show({ messages: half({ text: "one\n\ntwo" }) });
  const words = () => [...(articles()[1]?.querySelectorAll(".text") ?? [])];
  const [first] = words();
  const changes: MutationRecord[] = [];
  const watcher = new MutationObserver((records) => changes.push(...records));
  watcher.observe(first as Node, { characterData: true, childList: true, subtree: true });
  await backend.tell({ type: "text", answer: 2, text: " more\n\nthree" });
  flushSync();
  await new Promise((done) => setTimeout(done));
  watcher.disconnect();
  expect(words().map((word) => word?.textContent)).toEqual(["one", "two more", "three"]);
  expect(words()[0]).toBe(first);
  expect(changes).toEqual([]);
});

test("an error leaves the typed message in place and says why", async () => {
  const backend = await show();
  backend.replies.chat_send = () => Promise.reject({ kind: "busy", message: "an answer is still being written" });
  type("keep me");
  press("Enter");
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("an answer is still being written"));
  expect(box().value).toBe("keep me");
  click("Close");
  expect($("[role=alert]")).toBeNull();
  expect(document.activeElement).toBe(box());
});

test("a message another chat stands in the way of stays, names that chat and goes there", async () => {
  const backend = await show();
  backend.replies.session_list = () => [entryOf(SESSION), entryOf(9, { title: "Fix\u202e it" })];
  const why = "another chat waits for your answer, so nothing was sent";
  backend.replies.chat_send = () => Promise.reject({ kind: "other_chat", message: why, chat: 9 });
  type("keep me");
  press("Enter");
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain(why));
  // The list is read again on the other chat's events.
  await backend.send({ session: 9, seq: 1, type: "answered", answer: 1, number: 1 });
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("That chat is “Fix\\u{202e} it”."));
  expect(box().value).toBe("keep me");
  expect(articles()).toHaveLength(0);

  backend.replies.chat_open = () => viewOf({ session: 9 });
  click("Go to that chat");
  await vi.waitFor(() => expect(backend.calls).toContainEqual({ command: "chat_open", args: { session: 9 } }));
  await vi.waitFor(() => expect($("[role=alert]")).toBeNull());
  expect(box().value).toBe("");
  expect(document.activeElement).toBe(box());
});

test("text that arrives while a message goes out stays in the box", async () => {
  const backend = await show();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  type("first");
  press("Enter");
  expect(box().value).toBe("first");
  type("first\n\nsecond");
  reply.resolve(2);
  await vi.waitFor(() => expect(box().value).toBe("second"));
});

test("Enter sends only when it should", async () => {
  const backend = await show();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  type("  \n");
  press("Enter");
  type("日本");
  expect(press("Enter", { shiftKey: true })).toBe(true);
  expect(press("Enter", { isComposing: true })).toBe(true);
  expect(press("Enter", { keyCode: 229 })).toBe(true);
  // Held down since before the box had the focus: neither sent nor a new line.
  expect(press("Enter", { repeat: true })).toBe(false);
  expect(backend.count("chat_send")).toBe(0);
  press("Enter");
  press("Enter", { repeat: true });
  press("Enter");
  expect(backend.count("chat_send")).toBe(1);
});

test("while an answer is written, Enter keeps the text and says why", async () => {
  const backend = await show({ messages: half() });
  type("next");
  press("Enter");
  expect(backend.count("chat_send")).toBe(0);
  expect(box().value).toBe("next");
  expect(hint()).toContain("Rook is answering.");
});

/** Has `rook --ask` put a text in the box. */
async function ask(backend: Backend, text: string) {
  const waiting = [[text]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  await emit("rook://ask");
  await vi.waitFor(() => expect(box().value).toContain(text));
  flushSync();
}

/** Holds the clock that `send` looks at. Returns a function that moves it on. */
function heldClock(): (ms: number) => void {
  let now = 5000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  return (ms) => (now += ms);
}

test("text from rook --ask goes out with Send, not with Enter", async () => {
  const pass = heldClock();
  const backend = await show();
  backend.replies.chat_send = () => 2;
  type("mine");
  await ask(backend, "theirs");
  expect(hint()).toBe(
    "Another program added text here. Read all of it, scrolling if it is long, then press Send: Enter doesn't send it." +
      " Send isn't ready yet: the text in the box just changed.",
  );
  expect(news()).toContain("Another program added text here.");
  pass(2000);
  expect(press("Enter")).toBe(false);
  type("mine\n\ntheirs, read");
  press("Enter");
  expect(backend.count("chat_send")).toBe(0);

  click("Send");
  expect(backend.calls.slice(1)).toEqual([
    { command: "chat_send", args: { session: SESSION, text: "mine\n\ntheirs, read" } },
  ]);
});

test("a press on Send right after text from rook --ask came doesn't send it", async () => {
  const pass = heldClock();
  const backend = await show();
  type("mine");
  await ask(backend, "theirs");
  pass(900);
  click("Send");
  expect(backend.count("chat_send")).toBe(0);
  expect(hint()).toContain("Another program added text here.");
  expect(button("Send")?.disabled).toBe(false);
  pass(200);
  click("Send");
  expect(backend.count("chat_send")).toBe(1);
});

test("the box grows with its text, only grows until it is emptied, and then goes back", async () => {
  const pass = heldClock();
  const backend = await show();
  backend.replies.chat_send = () => 2;
  // Like a real box: as high as its text, but never less than the box itself.
  Object.defineProperty(box(), "scrollHeight", {
    configurable: true,
    get: () => Math.max(box().value.split("\n").length * 20, parseFloat(box().style.height) || 0),
  });
  type("a\nb\nc\nd");
  expect(box().style.height).toBe("80px");
  await ask(backend, "theirs");
  expect(box().style.height).toBe("120px");
  type("a\nb\nc\nd\n\ntheirs\ne");
  expect(box().style.height).toBe("140px");
  type("a");
  expect(box().style.height).toBe("140px");
  type("");
  expect(box().style.height).toBe("");

  await ask(backend, "1\n2\n3");
  expect(box().style.height).toBe("60px");
  pass(2000);
  click("Send");
  await vi.waitFor(() => expect(box().value).toBe(""));
  flushSync();
  expect(box().style.height).toBe("");
});

test("after a Send that failed, Enter may send the same text", async () => {
  const pass = heldClock();
  const backend = await show();
  backend.replies.chat_send = () => Promise.reject({ kind: "store", message: "the disk is full" });
  await ask(backend, "theirs");
  pass(2000);
  click("Send");
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("the disk is full"));
  expect(box().value).toBe("theirs");
  press("Enter");
  expect(backend.count("chat_send")).toBe(2);
});

test("emptying the box makes Enter send again", async () => {
  const backend = await show();
  await ask(backend, "theirs");
  type("");
  type("mine");
  expect(hint()).toContain("Enter sends.");
  press("Enter");
  expect(backend.count("chat_send")).toBe(1);
});

test("text from rook --ask that comes while a message goes out still waits for Send", async () => {
  const backend = await show();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  type("mine");
  press("Enter");
  await ask(backend, "theirs");
  await backend.tell({ type: "started", question: question(1, "mine"), answer: answer(2) });
  await backend.tell(endOf(2));
  reply.resolve(2);
  await vi.waitFor(() => expect(box().value).toBe("theirs"));
  flushSync();
  // So it is the text that holds Enter back, not a send that isn't over.
  expect(button("Send")?.disabled).toBe(false);
  press("Enter");
  expect(backend.count("chat_send")).toBe(1);
});

test("a double click on Send sends once and stops nothing", async () => {
  const backend = await show();
  backend.replies.chat_send = () => 2;
  type("hi");
  click("Send");
  expect(document.activeElement).toBe(box());
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  flushSync();
  // Send is where it was: the last button, now off.
  const buttons = document.querySelectorAll("section[aria-label=Composer] button");
  expect(buttons[buttons.length - 1]?.textContent).toBe("Send");
  button("Send")?.click();
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open", "chat_send"]);
});

test("stop ends the answer, and Ask again starts another", async () => {
  const backend = await show({ messages: half() });
  click("Stop");
  expect(backend.calls[1]).toMatchObject({ command: "chat_stop", args: { answer: 2 } });
  expect(document.activeElement).toBe(box());
  await backend.tell(endOf(2, { state: "stopped" }));
  flushSync();
  expect(articles()[1]?.textContent).toContain("half");
  expect(articles()[1]?.textContent).toContain("Stopped before it was finished.");

  backend.replies.chat_retry = () => 3;
  click("Ask again");
  expect(document.activeElement).toBe(box());
  await backend.tell({ type: "started", question: null, answer: answer(3) });
  flushSync();
  expect(backend.calls[2]).toEqual({ command: "chat_retry", args: { session: SESSION } });
  expect(backend.count("chat_retry")).toBe(1);
  expect(articles().length).toBe(3);
  expect(button("Ask again")).toBeUndefined();
});

test("a refused Ask again says why and can be pressed again", async () => {
  const backend = await show({ messages: half({ state: "failed" }) });
  backend.replies.chat_retry = () => Promise.reject({ kind: "refused", message: "not this folder" });
  type("kept");
  click("Ask again");
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("not this folder"));
  expect(button("Ask again")?.disabled).toBe(false);
  expect(box().value).toBe("kept");
});

test("the focus isn't lost when the answer ends while Stop has it", async () => {
  const backend = await show({ messages: half() });
  button("Stop")?.focus();
  await backend.tell(endOf(2));
  flushSync();
  expect(button("Stop")).toBeUndefined();
  expect(document.activeElement).toBe(box());
});

test.each([
  ["stopped", "Stopped before it was finished."],
  ["failed", "Failed before it was finished."],
  ["interrupted", "Interrupted: Rook ended while this was being written."],
] as const)("an answer that is %s says so, why, and what to do", async (state, words) => {
  await show({ messages: half({ state, problem: "the engine crashed" }) });
  expect(articles()[1]?.textContent).toContain(words);
  expect(articles()[1]?.textContent).toContain("the engine crashed");
  expect(articles()[1]?.textContent).toContain("model not reported by opencode");
  expect(button("Ask again")?.disabled).toBe(false);
});

test("a complete answer without a word says so", async () => {
  await show({ messages: half({ state: "complete", text: "" }) });
  expect(articles()[1]?.querySelector(".note")?.textContent).toBe("The model wrote nothing.");
});

test("a command that waits for permission is shown, and can only be refused or stopped", async () => {
  await show({
    messages: half(),
    card: cardOf({ tool: "bash", action: "shell", input: { command: "ls /tmp" }, files: [], can_allow: false }),
    refused: [{ tool: "read", why: "a secret file" }],
  });
  const card = $("section[aria-label=Approvals]");
  expect(card?.textContent).toContain("bash");
  expect(card?.textContent).toContain('"command": "ls /tmp"');
  expect(card?.textContent).toContain("can't be allowed here");
  expect(news()).toContain("waits for your permission");
  expect(articles()[1]?.textContent).toContain("Waiting for your permission.");
  expect(articles()[1]?.textContent).toContain("a secret file");
  const labels = [...document.querySelectorAll("main button")].map((b) => b.textContent);
  // The header's Sessions and Git, the answer's Copy, then the card's and the composer's.
  // The last one is the folder under the composer, which leads to another chat.
  const folder = expect.stringContaining("Home · Broad access");
  const composer = ["Don't use notes", "No model installed", "Stop", "Send"];
  expect(labels).toEqual(["Sessions", "Git", "Copy", "Refuse", ...composer, folder]);
});

test("a missing folder leaves the history readable and turns sending off", async () => {
  const folder = { kind: "project", path: "/home/user/Documents/Projects/gone", missing: true } as const;
  const backend = await show({ folder, messages: half({ state: "failed" }) });
  expect(articles()[1]?.textContent).toContain("half");
  expect($("[role=alert]")?.textContent).toContain(folder.path);
  type("hi");
  press("Enter");
  expect(button("Send")?.disabled).toBe(true);
  expect(button("Ask again")?.disabled).toBe(true);
  expect(box().value).toBe("hi");
  expect(backend.calls.length).toBe(1);

  backend.replies.chat_open = () => viewOf({ folder: { ...folder, missing: false } });
  click("Check again");
  await vi.waitFor(() => expect($("[role=alert]")).toBeNull());
  flushSync();
  expect(button("Send")?.disabled).toBe(false);
});

test("a folder that is gone when a message goes out keeps the message", async () => {
  const backend = await show();
  backend.replies.chat_send = () => Promise.reject({ kind: "folder_missing", message: "gone" });
  type("keep me");
  press("Enter");
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("folder is missing"));
  flushSync();
  expect(document.querySelectorAll("[role=alert]").length).toBe(1);
  expect(box().value).toBe("keep me");
  expect(button("Send")?.disabled).toBe(true);
});

test("a Home session says so, before and after the first message", async () => {
  const backend = await show();
  expect(area().textContent).toContain("This is a Home session");
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  flushSync();
  expect($("[data-folder-notice=home]")?.textContent).toContain("Home · Broad access");
});

test("a conversation that doesn't open says so and can be tried again", async () => {
  const backend = new Backend();
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "the store is damaged" });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("the store is damaged"));
  type("kept");
  press("Enter");
  expect(box().value).toBe("kept");
  backend.replies.chat_open = () => viewOf();
  click("Try again");
  expect(document.activeElement).toBe(box());
  await vi.waitFor(() => expect($("[role=alert]")).toBeNull());
});

test("a screen reader is told of the beginning and the end, not of each piece", async () => {
  const backend = await show();
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  flushSync();
  expect(news()).toBe("Rook is answering.");
  await backend.tell({ type: "text", answer: 2, text: "words" });
  flushSync();
  expect(news()).toBe("Rook is answering.");
  expect(area().querySelector("[aria-live], [role=log], [role=status], [role=alert]")).toBeNull();
  await backend.tell(endOf(2));
  flushSync();
  expect(news()).toBe("Rook's answer has ended. Complete.");
});

/** Gives the scrolling area a size, which the test's browser doesn't work out. */
function sized(height: () => number) {
  Object.defineProperty(area(), "clientHeight", { configurable: true, get: () => 100 });
  Object.defineProperty(area(), "scrollHeight", { configurable: true, get: height });
  let top = 0;
  Object.defineProperty(area(), "scrollTop", {
    configurable: true,
    get: () => top,
    set: (to: number) => (top = Math.max(0, Math.min(to, height() - 100))),
  });
}

function scrollTo(top: number) {
  area().scrollTop = top;
  area().dispatchEvent(new Event("scroll"));
  flushSync();
}

test("the view follows the answer until the reader scrolls up", async () => {
  const backend = await show({ messages: half() });
  let whole = 500;
  sized(() => whole);
  const more = async (height: number) => {
    whole = height;
    await backend.tell({ type: "text", answer: 2, text: "x" });
    flushSync();
  };
  scrollTo(400);
  await more(600);
  expect(area().scrollTop).toBe(500);
  expect(button("Go to the newest message")).toBeUndefined();

  scrollTo(450);
  await more(700);
  expect(area().scrollTop).toBe(450);

  click("Go to the newest message");
  expect(area().scrollTop).toBe(600);
  expect(button("Go to the newest message")).toBeUndefined();
  expect(document.activeElement).toBe($("[aria-label=Messages]"));
  await more(800);
  expect(area().scrollTop).toBe(700);

  // Scrolled up, but the event about it comes after the next piece.
  area().scrollTop = 690;
  await more(900);
  expect(area().scrollTop).toBe(690);
});

test("sending goes to the newest message, wherever the reader was", async () => {
  const backend = await show({ messages: half({ state: "complete" }) });
  sized(() => 500);
  scrollTo(400);
  scrollTo(100);
  expect(button("Go to the newest message")).toBeDefined();
  backend.replies.chat_send = () => 4;
  type("next");
  press("Enter");
  expect(area().scrollTop).toBe(400);
});

test("a long conversation is drawn a page at a time, and reading isn't moved", async () => {
  const messages = Array.from({ length: 250 }, (_, index) => question(index + 1, `message ${index + 1}.`));
  await show({ messages });
  expect(articles().length).toBe(100);
  expect(articles()[0]?.textContent).toContain("message 151.");
  // Ten high each, so the 100 added above push the first one shown down by 1000.
  sized(() => articles().length * 10);
  scrollTo(0);
  click("Show earlier messages (150 more)");
  await vi.waitFor(() => expect(area().scrollTop).toBe(1000));
  expect(articles().length).toBe(200);
  click("Show earlier messages (50 more)");
  await vi.waitFor(() => expect(document.activeElement).toBe($("[aria-label=Messages]")));
  expect(area().scrollTop).toBe(1500);
  expect(articles().length).toBe(250);
  expect(button("Show earlier messages")).toBeUndefined();
});

test("a message sent from a section shows the chat", async () => {
  sections.push({ id: "test", label: "Test", view: sectionView("Test view") });
  const backend = await show();
  backend.replies.chat_send = () => 2;
  button("Test")?.click();
  await vi.waitFor(() => expect(area().textContent).toContain("Test view"));
  type("hi");
  press("Enter");
  expect($("[aria-label=Messages]")).not.toBeNull();
});

test("an answer goes on while a section is open, and a waiting tool is said there", async () => {
  sections.push({ id: "test", label: "Test", view: sectionView("Test view") });
  const backend = await show({ messages: half() });
  button("Test")?.click();
  await vi.waitFor(() => expect(area().textContent).toContain("Test view"));
  await backend.tell({ type: "text", answer: 2, text: " and more" });
  await backend.tell({ type: "ask", answer: 2, card: cardOf() });
  flushSync();
  expect(hint()).toBe("The answer waits for your permission. Answer the card above the text box, or press Stop.");
  expect($("section[aria-label=Approvals]")?.textContent).toContain("Rook asks to read a file");
  expect(button("Stop")).toBeDefined();
  await backend.tell(endOf(2));
  button("Chat")?.click();
  flushSync();
  expect(articles()[1]?.textContent).toContain("half and more");
  expect(backend.count("chat_open")).toBe(1);
});

test("every control of the chat is a button, a text box or the conversation itself", async () => {
  await show({ messages: half({ state: "stopped" }) });
  const reachable = [...document.querySelectorAll<HTMLElement>("main button, main textarea, main [tabindex]")];
  expect(reachable.map((control) => control.getAttribute("aria-label") ?? (control.textContent || control.tagName))).toEqual([
    "Sessions",
    "Git",
    "Messages",
    "Copy the answer",
    "Ask again",
    "TEXTAREA",
    "Don't use notes",
    "No model installed",
    "Send",
    // The folder under the composer, which leads to another chat.
    expect.stringContaining("Home · Broad access"),
  ]);
  expect($("[aria-label=Messages]")?.getAttribute("tabindex")).toBe("0");
});
