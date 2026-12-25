// Tests for a chat's mode on the screen (#59): what it says, what the switch
// sends, and what is listed as read without a card.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, endOf, project, question, SESSION, viewOf } from "./fixtures/backend";
import type { CardFile, ChatView, Mode, ReadFile } from "./protocol";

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
const lists = () =>
  [...document.querySelectorAll("article")].map((article) =>
    [...article.querySelectorAll(".box li")].map((item) => item.textContent?.replace(/\s+/g, " ").trim()),
  );

const inProject = (more: Partial<ChatView> = {}): Partial<ChatView> => ({
  folder: project("app"),
  can_read_unasked: true,
  ...more,
});

async function show(view: Partial<ChatView>): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

const sent = (backend: Backend) =>
  backend.calls.filter((call) => call.command === "chat_set_mode").map((call) => call.args);

test("a Home chat says that it asks, and offers nothing else", async () => {
  await show({});
  expect(composer().textContent).toContain("Home chats always ask before a read.");
  expect(button("Read without asking")).toBeUndefined();
  expect(button("Always ask")).toBeUndefined();
});

test("the switch asks the backend, and shows what the backend then holds", async () => {
  const backend = await show(inProject());
  backend.replies.chat_set_mode = ({ mode }) => {
    backend.replies.chat_open = () => viewOf(inProject({ mode: mode as Mode }));
    return null;
  };
  expect(composer().textContent).toContain("Asks before each read.");
  button("Read without asking")?.click();
  expect(document.activeElement).toBe($("textarea"));
  await vi.waitFor(() => expect(composer().textContent).toContain("Reads in this folder without asking."));
  await vi.waitFor(() => expect(button("Always ask")?.disabled).toBe(false));
  button("Always ask")?.click();
  await vi.waitFor(() => expect(composer().textContent).toContain("Asks before each read."));
  expect(sent(backend)).toEqual([
    { session: SESSION, mode: "read_in_folder" },
    { session: SESSION, mode: "ask_always" },
  ]);
});

test("the window never takes a mode the backend doesn't hold", async () => {
  const backend = await show(inProject());
  backend.replies.chat_set_mode = () => null;
  button("Read without asking")?.click();
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(2));
  await vi.waitFor(() => expect(button("Read without asking")?.disabled).toBe(false));
  expect(composer().textContent).toContain("Asks before each read.");
});

test("a change that is refused is said, and the chat stays as it was", async () => {
  const backend = await show(inProject());
  backend.replies.chat_set_mode = () => Promise.reject({ kind: "busy", message: "wait for the answer" });
  button("Read without asking")?.click();
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("This chat was not changed."));
  expect($("[role=alert]")?.textContent).toContain("wait for the answer");
  expect(composer().textContent).toContain("Asks before each read.");
});

test("a screen reader is told the sentence when it changes, and with the button", async () => {
  await show(inProject());
  const sentence = composer().querySelector("p[role=status]");
  expect(sentence?.textContent).toBe("Asks before each read.");
  expect(sentence?.id).toBeTruthy();
  expect(button("Read without asking")?.getAttribute("aria-describedby")).toBe(sentence?.id);
});

// Rook takes an unused chat again instead of making one, and its mode with it.
test("New session that takes the chat on screen again shows the mode it has now", async () => {
  const backend = await show(inProject({ mode: "read_in_folder" }));
  backend.replies.session_new = () => SESSION;
  backend.replies.chat_open = () => viewOf(inProject());
  button("New session")?.click();
  await vi.waitFor(() => expect(button("Start session")).toBeDefined());
  button("Start session")?.click();
  await vi.waitFor(() => expect(composer().textContent).toContain("Asks before each read."));
  expect(composer().textContent).not.toContain("Reads in this folder without asking.");
});

test("the switch is off while an answer is written", async () => {
  await show(inProject({ messages: [question(1, "hi"), answer(2)] }));
  expect(button("Read without asking")?.disabled).toBe(true);
});

test("each read without a card is listed under its answer, as text", async () => {
  const backend = await show(
    inProject({
      mode: "read_in_folder",
      messages: [question(1, "hi"), answer(2, { state: "complete" }), question(3, "more"), answer(4)],
      unasked: { 2: [{ path: "/p/old.txt", kind: "file", action: "read" }] },
    }),
  );
  expect(lists()).toEqual([[], ["/p/old.txt"], [], []]);
  const tell = (path: string, kind: CardFile["kind"], action: ReadFile["action"] = "read") =>
    backend.tell({ type: "unasked", answer: 4, files: [{ path, kind, action }] });
  await tell("/p", "folder");
  await tell("/p/a\u202eb", "file");
  await tell("/p/gone", "missing", "search");
  await tell("/p", "folder", "search");
  await tell("/p/new.txt", "file", "search");
  await backend.tell(endOf(4));
  flushSync();
  expect(lists()).toEqual([
    [],
    ["/p/old.txt"],
    [],
    [
      "/p A folder's list of files.",
      "/p/a\\u{202e}b",
      "/p/gone Nothing was there.",
      "/p A search of this folder.",
      "/p/new.txt A search of this file.",
    ],
  ]);
  // Each list says how many it holds, and a long one scrolls, by keyboard too.
  const boxes = [...document.querySelectorAll<HTMLElement>("article [role=group][tabindex='0']")];
  const names = boxes.map((list) => document.getElementById(list.getAttribute("aria-labelledby") ?? "")?.textContent);
  expect(names).toEqual(["Reads allowed without asking (1):", "Reads allowed without asking (5):"]);
  expect($("section[aria-label=Approvals] [role=group]")).toBeNull();
});

test("a card in a chat that reads without asking says why it asks", async () => {
  const backend = await show(inProject({ mode: "read_in_folder", messages: [question(1, "hi"), answer(2)] }));
  await backend.tell({ type: "ask", answer: 2, card: cardOf() });
  flushSync();
  const said = $("section[aria-label=Approvals]")?.textContent?.replace(/\s+/g, " ");
  expect(said).toContain(
    "Allowing lets this one call run. Reads here mostly don't ask. This one asks because something it names may hold a sign-in or personal data, or has a second name.",
  );
  expect(said).not.toContain("The next one asks again.");
});

test.each([
  ["read_in_folder", true],
  ["ask_always", false],
] as const)("a search's card says why it asks only where reads mostly don't (%s)", async (mode, says) => {
  const backend = await show(inProject({ mode, messages: [question(1, "hi"), answer(2)] }));
  await backend.tell({ type: "ask", answer: 2, card: cardOf({ action: "search", tool: "grep", can_allow: false }) });
  flushSync();
  const said = $("section[aria-label=Approvals]")?.textContent?.replace(/\s+/g, " ");
  expect(said).toContain("A search only reads: it changes and runs nothing. It can't be allowed here yet.");
  expect(
    said?.includes(
      "This one asks because a file it would go through may hold a sign-in or personal data, or has a second name, so a narrower search may run.",
    ),
  ).toBe(says);
});
