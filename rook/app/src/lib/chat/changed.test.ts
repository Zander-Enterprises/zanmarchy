// Tests for the list of the files an answer changed, and for words that come
// under an answer that has ended, in the whole app.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, endOf, question, viewOf } from "./fixtures/backend";
import type { ChangedFile, ChatView } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

async function show(view: Partial<ChatView>): Promise<Backend> {
  const backend = new Backend(view);
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

const file = (more: Partial<ChangedFile> = {}): ChangedFile => ({
  id: 1,
  path: "/p/a.txt",
  added: 2,
  removed: 1,
  state: "written",
  note: null,
  ...more,
});

const articles = () => [...document.querySelectorAll("article")];
/** What each answer and message lists as changed, line by line. */
const lists = () =>
  articles().map((article) =>
    [...article.querySelectorAll("[aria-labelledby$='-changed'] li")].map((line) =>
      line.textContent?.replace(/\s+/g, " ").trim(),
    ),
  );

const two = () => [question(1, "hi"), answer(2, { state: "complete" }), question(3, "more"), answer(4)];

test("a view lists the files under the answer that wrote them, each with how it went", async () => {
  await show({
    messages: two(),
    changed: {
      2: [
        file(),
        file({ id: 2, path: "/p/b.txt", added: 1, removed: 0, state: "not_written", note: "Rook did not write it." }),
        file({ id: 3, path: "/p/c\u202e.txt", state: "unknown" }),
        // As a row that was recovered after a crash is listed, see `writes/listed.rs`: no reason
        // is known, so none is said.
        file({ id: 4, path: "/p/d.txt", state: "not_written" }),
      ],
    },
  });
  expect(lists()).toEqual([
    [],
    [
      "/p/a.txt 2 lines added, 1 line removed. Written. You can undo this once the answer has ended.",
      "/p/b.txt 1 line added, 0 lines removed. Not written. Rook did not write it.",
      "/p/c\\u{202e}.txt 2 lines added, 1 line removed. Rook can't tell whether it was written.",
      "/p/d.txt 2 lines added, 1 line removed. Not written.",
    ],
    [],
    [],
  ]);
  // It says how many it holds, and a long one scrolls, by keyboard too.
  const list = document.querySelector("article [aria-labelledby$='-changed'][tabindex='0']");
  const name = document.getElementById(list?.getAttribute("aria-labelledby") ?? "");
  expect(name?.textContent).toBe("Files changed (4):");
});

test("a listed path marks a letter that passes for another, as the card does", async () => {
  await show({ messages: two(), changed: { 2: [file({ path: "/p/p\u0430y.py" })] } });
  const path = document.querySelector("article [aria-labelledby$='-changed'] li code");
  expect(path?.textContent).toBe("/p/p\u0430y.py");
  const marks = [...(path?.querySelectorAll("[role='img']") ?? [])];
  expect(marks.map((mark) => [mark.getAttribute("aria-label"), mark.textContent])).toEqual([
    ["look-alike letter U+0430", "\u0430"],
  ]);
});

test("a change that is told of shows at once, under an answer that has ended too", async () => {
  const backend = await show({ messages: two() });
  expect(lists()).toEqual([[], [], [], []]);
  await backend.tell({ type: "changed", answer: 4, file: file({ id: 9, path: "/p/nine" }) });
  await backend.tell({ type: "changed", answer: 4, file: file({ id: 8, path: "/p/eight" }) });
  await backend.tell(endOf(4));
  await backend.tell({ type: "changed", answer: 2, file: file() });
  flushSync();
  const written = (path: string) => `${path} 2 lines added, 1 line removed. Written. Undo`;
  // In the order the changes were made.
  expect(lists()).toEqual([[], [written("/p/a.txt")], [], [written("/p/eight"), written("/p/nine")]]);

  // A later word of one change takes the earlier one's place.
  await backend.tell({ type: "changed", answer: 4, file: file({ id: 8, path: "/p/eight", state: "unknown" }) });
  flushSync();
  expect(lists()[3]).toEqual([
    "/p/eight 2 lines added, 1 line removed. Rook can't tell whether it was written.",
    written("/p/nine"),
  ]);
});

test("words added under an answer that has ended show without a reload", async () => {
  const backend = await show({ messages: two() });
  const problem = 'Rook can\'t tell whether "a.txt" was written.';
  await backend.tell({ type: "told", answer: 2, problem });
  flushSync();
  expect(articles()[1]?.textContent).toContain(problem);
  expect(articles()[3]?.textContent).not.toContain(problem);
  // The answer that is running goes on.
  await backend.tell({ type: "text", answer: 4, text: "more words" });
  flushSync();
  expect(articles()[3]?.textContent).toContain("more words");
});

test("another chat doesn't keep the list of this one", async () => {
  const backend = await show({ messages: two(), changed: { 2: [file()] } });
  backend.replies.session_new = () => 2;
  backend.replies.chat_open = () => viewOf({ session: 2, messages: two() });
  const button = (label: string) => [...document.querySelectorAll("button")].find((b) => b.textContent === label);
  button("New session")?.click();
  await vi.waitFor(() => expect(button("Start session")).toBeDefined());
  button("Start session")?.click();
  await vi.waitFor(() => expect(lists()).toEqual([[], [], [], []]));
});
