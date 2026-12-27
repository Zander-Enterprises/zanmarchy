// Tests that the open editor shows what a chat writes or undoes, while Rook's
// window keeps the focus: nothing else would make it read the disk again.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { CHAT_EVENT, type ChangedFile, type ChatEvent } from "../chat/protocol";
import EditorPage from "./EditorPage.svelte";
import { filesOf } from "./files.svelte";
import { EditorBackend } from "./fixtures/backend";

let page: ReturnType<typeof mount> | undefined;
let sessions = 9000;

// As in page.test.ts: the test window fires this inside CodeMirror's own update.
document.addEventListener("selectionchange", (event) => event.stopImmediatePropagation(), true);

afterEach(async () => {
  if (page) await unmount(page);
  page = undefined;
  await settled();
  clearMocks();
  document.body.innerHTML = "";
});

const settled = () => new Promise((done) => setTimeout(done));
const names = () => [...document.querySelectorAll("[role=treeitem] .name")].map((name) => name.textContent);

/** The editor with `a.ts` open, listed and listening. */
async function show(disk: Record<string, string>) {
  const session = ++sessions;
  const backend = new EditorBackend(disk, session);
  page = mount(EditorPage, {
    target: document.body,
    props: { session, folder: "", project: "moonseed", onback: () => {} },
  });
  const files = filesOf(session);
  await files.open("a.ts");
  await vi.waitFor(() => expect(names()).toContain("a.ts"));
  await settled();
  const tab = files.tabs[0]!;
  expect(tab.text).toBe(disk["a.ts"]);
  return { backend, session, files, tab };
}

/** What the chat backend sends once a write or an undo has ended. */
function tellChanged(session: number, path: string, state: ChangedFile["state"]): Promise<void> {
  const file: ChangedFile = { id: 1, path, added: 1, removed: 1, state, note: null };
  const event: ChatEvent = { session, seq: 1, type: "changed", answer: 1, file };
  return emit(CHAT_EVENT, event);
}

test("a file the chat wrote shows its new text, and an undo shows the old one", async () => {
  const { backend, session, tab } = await show({ "a.ts": "one" });
  backend.put(session, "a.ts", "two");
  await tellChanged(session, "a.ts", "written");
  await vi.waitFor(() => expect(tab.text).toBe("two"));
  expect(tab.isUnsaved).toBe(false);

  backend.put(session, "a.ts", "one");
  await tellChanged(session, "a.ts", "undone");
  await vi.waitFor(() => expect(tab.text).toBe("one"));
});

test("a file the chat created appears in the tree", async () => {
  const { backend, session } = await show({ "a.ts": "one" });
  backend.put(session, "new.ts", "new");
  await tellChanged(session, "new.ts", "written");
  await vi.waitFor(() => expect(names()).toContain("new.ts"));
});

test("unsaved text stays when the chat writes the file, and is marked", async () => {
  const { backend, session, files, tab } = await show({ "a.ts": "one" });
  files.edit("a.ts", "mine");
  backend.put(session, "a.ts", "two");
  await tellChanged(session, "a.ts", "written");
  await vi.waitFor(() => expect(tab.isChangedOnDisk).toBe(true));
  expect(tab.text).toBe("mine");
});

test("another chat of the same folder can have written the open file", async () => {
  const { backend, session, tab } = await show({ "a.ts": "one" });
  backend.put(session, "a.ts", "two");
  await tellChanged(session + 500, "a.ts", "written");
  await vi.waitFor(() => expect(tab.text).toBe("two"));
});

test("other news of a chat reads nothing, and nothing is heard once the page is gone", async () => {
  const { backend, session } = await show({ "a.ts": "one" });
  const reads = () => backend.given("editor_open").length + backend.given("editor_list").length;
  const before = reads();
  const words: ChatEvent = { session, seq: 1, type: "text", answer: 1, text: "Hello" };
  await emit(CHAT_EVENT, words);
  await settled();
  expect(reads()).toBe(before);

  await unmount(page!);
  page = undefined;
  await settled();
  await tellChanged(session, "a.ts", "written");
  await settled();
  expect(reads()).toBe(before);
});
