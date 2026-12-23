// Tests for the approval card, in the whole app: what it shows, what it sends,
// and that no key meant for something else can allow a call.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, endOf, question, SESSION, viewOf } from "../chat/fixtures/backend";
import type { Card } from "../chat/protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const cards = () => $("section[aria-label=Approvals]") as HTMLElement;
const buttons = () => [...cards().querySelectorAll<HTMLButtonElement>("button")];
const button = (label: string) => buttons().find((b) => b.textContent === label) as HTMLButtonElement;
const decisions = (backend: Backend) =>
  backend.calls.filter((call) => call.command === "chat_decide").map((call) => call.args);

/** An app with a running answer. No card is open yet. */
async function running(): Promise<Backend> {
  const backend = new Backend({ messages: [question(1, "hi"), answer(2)] });
  backend.replies.chat_decide = () => true;
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

async function ask(backend: Backend, card: Card = cardOf()) {
  await backend.tell({ type: "ask", answer: 2, card });
  flushSync();
}

/** Waits until the hold on a new card's yes is over. */
async function waitForAllow() {
  await vi.waitFor(() => expect(button("Allow this once").disabled).toBe(false), { timeout: 3000 });
}

test("a card shows the full path and what is asked for, as text", async () => {
  const backend = await running();
  const path = "/home/user/a\n\u202eb.txt";
  await ask(backend, cardOf({ input: { path: "note.txt", offset: 3 }, files: [{ path, kind: "file", unseen: false }] }));
  const card = cards().querySelector("[role=group]");
  expect(card?.querySelector("h2")?.textContent).toBe("Rook asks to read a file");
  // On one line, with nothing that turns the order around.
  expect(card?.querySelector("li code")?.textContent).toBe("/home/user/a\\u{a}\\u{202e}b.txt");
  expect(card?.textContent).toContain('"offset": 3');
  expect(card?.textContent).toContain("A file.");
});

test("a folder and a path with nothing there are named as such", async () => {
  const backend = await running();
  await ask(backend, cardOf({ files: [{ path: "/p", kind: "folder", unseen: false }] }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to read a folder");
  expect(cards().textContent).toContain("its list of files is read");
  await ask(backend, cardOf({ number: 2, files: [{ path: "/p/x", kind: "missing", unseen: false }] }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to read a path where nothing is");
});

test.each([
  ["write", "what this would change or run"],
  ["search", "A search only reads: it changes and runs nothing."],
  ["shell", "what this would change or run"],
] as const)("a %s card says why it offers no yes", async (action, why) => {
  const backend = await running();
  await ask(backend, cardOf({ action }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to use a tool");
  expect(cards().textContent).toContain(why);
  expect(cards().textContent).toContain("be allowed here");
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
});

test("a card names every file the read brings with it, and only then says so", async () => {
  const backend = await running();
  await ask(backend);
  expect(cards().textContent).not.toContain("also reads");
  await ask(backend, cardOf({ number: 2, also: ["/p/AGENTS.md", "/p/a\u202eb/AGENTS.md"] }));
  expect(cards().textContent).toContain("With it, the engine also reads:");
  const named = [...cards().querySelectorAll("ul[aria-labelledby] code")].map((code) => code.textContent);
  expect(named).toEqual(["/p/AGENTS.md", "/p/a\\u{202e}b/AGENTS.md"]);
});

test.each([
  [0, "Allowing lets this one call run. The next one asks again."],
  [1, "Allowing lets this one call run, and read the file listed with it. The next one asks again."],
  [2, "Allowing lets this one call run, and read the 2 files listed with it. The next one asks again."],
])("the sentence by the buttons, with %i read along", async (count, said) => {
  const backend = await running();
  await ask(backend, cardOf({ also: ["/p/AGENTS.md", "/p/a/AGENTS.md"].slice(0, count) }));
  const allow = buttons().find((b) => b.textContent === "Allow this once");
  const effect = document.getElementById(allow?.getAttribute("aria-describedby") ?? "");
  expect(effect?.textContent?.replace(/\s+/g, " ").trim()).toBe(said);
  // The list scrolls; this sentence stays in view.
  expect(cards().querySelector(".asked")?.contains(effect)).toBe(false);
});

test("a card says that the engine can't see a path outside, only when the backend says so", async () => {
  const backend = await running();
  // The window doesn't judge by the text.
  await ask(backend, cardOf({ files: [{ path: "/elsewhere/x", kind: "file", unseen: false }] }));
  expect(cards().textContent).not.toContain("can't see it");
  await ask(backend, cardOf({ number: 2, files: [{ path: "/home/user/x", kind: "file", unseen: true }] }));
  expect(cards().textContent).toContain("Outside the session's folder: the engine can't see it, even after a yes.");
});

test("each part of a path is on its own, so right-to-left names can't swap places", async () => {
  const backend = await running();
  const path = "/home/\u05d0\u05d1/\u05d2\u05d3/x.txt";
  await ask(backend, cardOf({ input: { path }, files: [{ path, kind: "file", unseen: false }], also: [path] }));
  const alone = (code: Element) => [...code.querySelectorAll("bdi")].map((part) => part.textContent);
  const parts = ["", "home", "\u05d0\u05d1", "\u05d2\u05d3", "x.txt"];
  const [named, brought] = cards().querySelectorAll("li code");
  for (const code of [named as Element, brought as Element]) {
    expect(alone(code)).toEqual(parts);
    expect(code.textContent).toBe(path);
  }
  // In the input too, where a quote also parts one name from the next.
  const input = cards().querySelector("code.input") as Element;
  expect(alone(input)).toEqual(expect.arrayContaining(["path", "\u05d0\u05d1", "\u05d2\u05d3"]));
  expect(input.textContent).toBe(JSON.stringify({ path }, null, 2));
});

test("a new card takes no focus, so what is typed stays in the text box", async () => {
  const backend = await running();
  box().focus();
  await ask(backend);
  expect(document.activeElement).toBe(box());
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  box().dispatchEvent(enter);
  flushSync();
  expect(decisions(backend)).toEqual([]);
  expect(cards().querySelector("[autofocus]")).toBeNull();
});

test("Shift+Tab from the text box reaches Refuse, then Allow, then the call", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  // Tab goes by document order: nothing here sets a number above 0.
  const stops = [...document.querySelectorAll<HTMLElement>("a[href], button, input, select, textarea, [tabindex]")].filter(
    (stop) => !stop.hasAttribute("disabled") && stop.getAttribute("tabindex") !== "-1",
  );
  expect(stops.filter((stop) => stop.tabIndex > 0)).toEqual([]);
  const at = stops.indexOf(box());
  expect(stops.slice(at - 3, at).reverse()).toEqual([
    button("Refuse"),
    button("Allow this once"),
    cards().querySelector(".asked"),
  ]);
});

test("Allow is off for the first moment", async () => {
  const backend = await running();
  await ask(backend);
  expect(button("Allow this once").disabled).toBe(true);
  button("Allow this once").click();
  expect(decisions(backend)).toEqual([]);
  await waitForAllow();
});

test("Allow sends one yes for this card and leads back to the text box", async () => {
  const backend = await running();
  await ask(backend, cardOf({ number: 5 }));
  await waitForAllow();
  button("Allow this once").focus();
  button("Allow this once").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 5, decision: "approve" }]);
  expect(document.activeElement).toBe(box());
  await backend.tell({ type: "answered", answer: 2, number: 5 });
  flushSync();
  expect($("section[aria-label=Approvals] [role=group]")).toBeNull();
});

test("Refuse sends a no", async () => {
  const backend = await running();
  await ask(backend);
  button("Refuse").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 1, decision: "deny" }]);
});

test("the second press of a double click and Enter held down answer nothing", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  const second = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 });
  button("Allow this once").dispatchEvent(second);
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  expect(button("Allow this once").dispatchEvent(held)).toBe(false);
  expect(decisions(backend)).toEqual([]);
});

test("the next card gets new buttons, without the focus and held again", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  const first = button("Allow this once");
  first.focus();
  await ask(backend, cardOf({ number: 2 }));
  expect(button("Allow this once")).not.toBe(first);
  expect(button("Allow this once").disabled).toBe(true);
  expect(document.activeElement).toBe(box());
});

test("a card that ends with the answer leaves the focus in the text box", async () => {
  const backend = await running();
  await ask(backend);
  button("Refuse").focus();
  await backend.tell(endOf(2, { state: "stopped" }));
  flushSync();
  expect($("section[aria-label=Approvals] [role=group]")).toBeNull();
  expect(document.activeElement).toBe(box());
});

test("an answer that was not taken brings a fresh view", async () => {
  const backend = await running();
  await ask(backend);
  backend.replies.chat_decide = () => false;
  backend.replies.chat_open = () => viewOf({ messages: [question(1, "hi"), answer(2, { state: "stopped" })] });
  button("Refuse").click();
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(2));
  await vi.waitFor(() => expect($("section[aria-label=Approvals] [role=group]")).toBeNull());
});

test("an answer that could not be passed on is said, and nothing was allowed", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  backend.replies.chat_decide = () => Promise.reject({ kind: "internal", message: "no way through" });
  button("Allow this once").click();
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("nothing was allowed"));
  expect($("[role=alert]")?.textContent).toContain("no way through");
  expect($("section[aria-label=Approvals] [role=group]")).not.toBeNull();
});
