// What the window says of a cloud chat (#253): under which answers, by the
// composer and on a read's card.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { sections } from "../shell/navigation";
import { Conversation } from "./conversation.svelte";
import { answer, Backend, cardOf, endOf, question, viewOf } from "./fixtures/backend";
import type { Card, ChatView, Message, State } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  sections.length = 0;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const LABEL = "Cloud: DeepSeek Flash";
const STANDING = "Cloud: text leaves this PC";

const box = () => document.querySelector("textarea") as HTMLTextAreaElement;
/** The words a screen reader reads for the ids an element names. */
const wordsOf = (element: Element, attribute: string) =>
  (element.getAttribute(attribute) ?? "")
    .split(" ")
    .map((id) => document.getElementById(id)?.textContent?.replace(/\s+/g, " ").trim() ?? "")
    .join(" ");
const names = () => [...document.querySelectorAll("article")].map((article) => wordsOf(article, "aria-labelledby"));
const composer = () => document.querySelector("section[aria-label=Composer]")?.textContent ?? "";

async function show(view: Partial<ChatView> = {}): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

const asked = (id: number) => ({ ...question(id, "there"), cloud: true });
const answered = (id: number, state: State, more: Partial<Message> = {}) =>
  answer(id, { state, cloud: true, ...more });

test("every cloud answer is named so, however it ended, and no local one is", async () => {
  await show({
    messages: [
      question(1, "here"),
      answer(2, { state: "complete", model: "qwen" }),
      asked(3),
      answered(4, "complete", { model: "deepseek/deepseek-v4.1-flash-1214" }),
      asked(5),
      answered(6, "failed"),
      asked(7),
      answered(8, "stopped"),
      asked(9),
      answered(10, "interrupted"),
      asked(11),
      answered(12, "running"),
    ],
  });
  expect(names()).toEqual([
    "You",
    "Rook · qwen",
    ...["You", `Rook · ${LABEL}`, "You", `Rook · ${LABEL}`, "You", `Rook · ${LABEL}`],
    ...["You", `Rook · ${LABEL}`, "You", `Rook · ${LABEL}`],
  ]);
});

test("a cloud answer keeps its name from its start to its end", async () => {
  const backend = await show({ cloud: true });
  await backend.tell({ type: "started", question: asked(1), answer: answered(2, "running") });
  flushSync();
  expect(names()[1]).toBe(`Rook · ${LABEL}`);
  await backend.tell(endOf(2, { state: "failed", model: null, problem: "Rook can't reach the AI Gateway." }));
  flushSync();
  expect(names()[1]).toBe(`Rook · ${LABEL}`);
});

test("a cloud chat says by the composer that text leaves, and reads it with the text box", async () => {
  await show({ cloud: true });
  expect(composer()).toContain(STANDING);
  expect(wordsOf(box(), "aria-describedby")).toContain(STANDING);
  expect(wordsOf(box(), "aria-describedby")).toContain("Enter sends.");
});

test("a local chat says nothing of the cloud, also after cloud answers", async () => {
  await show({ messages: [asked(1), answered(2, "complete")] });
  expect(composer()).not.toContain(STANDING);
  expect(wordsOf(box(), "aria-describedby")).not.toContain("Cloud");
});

test("the mark goes with the chat that is shown", async () => {
  const backend = new Backend({ cloud: true });
  const conversation = new Conversation();
  await conversation.open();
  expect(conversation.cloud).toBe(true);
  // Read again after a pin, it is a local one.
  backend.replies.chat_open = () => viewOf();
  await conversation.open();
  expect(conversation.cloud).toBe(false);
  // Another chat that doesn't open shows nothing of the one before.
  backend.replies.chat_open = () => viewOf({ cloud: true });
  await conversation.open();
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "damaged" });
  await conversation.open(99);
  expect(conversation.cloud).toBe(false);
  conversation.close();
});

/** The card of a running answer, and what describes its yes. */
async function yesTo(card: Partial<Card>, cloud: boolean): Promise<string> {
  await show({
    cloud,
    messages: [question(1, "read it"), answer(2, { cloud })],
    card: cardOf(card),
  });
  const allow = [...document.querySelectorAll("button")].find((button) => button.textContent === "Allow this once");
  return wordsOf(allow as Element, "aria-describedby");
}

test("a read in the cloud says on its yes that the file goes to DeepSeek", async () => {
  expect(await yesTo({}, true)).toBe("Allowing sends this file to DeepSeek. The next one asks again.");
});

test("a folder's list and files read along are named as sent", async () => {
  const files: Card["files"] = [{ path: "/home/user/app", kind: "folder" }];
  expect(await yesTo({ files, also: ["/home/user/app/AGENTS.md"] }, true)).toBe(
    "Allowing sends this folder's list of files and the file listed with it to DeepSeek. The next one asks again.",
  );
});

test("several files read along, and a path where nothing is", async () => {
  const files: Card["files"] = [{ path: "/home/user/gone", kind: "missing" }];
  expect(await yesTo({ files, also: ["/a", "/b"] }, true)).toBe(
    "Allowing sends what is at this path and the 2 files listed with it to DeepSeek. The next one asks again.",
  );
});

test("a local read says nothing of DeepSeek", async () => {
  expect(await yesTo({}, false)).toBe("Allowing lets this one call run. The next one asks again.");
});
