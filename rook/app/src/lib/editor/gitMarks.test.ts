// The gutter's marks of what changed since the last commit: their shapes and
// words, and that no answer lands on a newer text or another file.
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import CodeEditor from "./CodeEditor.svelte";
import { EditorBackend } from "./fixtures/backend";
import { gitMarks, PAUSE_MS } from "./gitMarks";
import { Words } from "./marks";

let shown: ReturnType<typeof mount> | undefined;

// The test moves the marks' timer on itself, so a busy PC can't make it late.
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  clearMocks();
  document.body.innerHTML = "";
  vi.useRealTimers();
});

const root = () => [...document.querySelectorAll("div")].find((div) => div.shadowRoot)!.shadowRoot!;
const view = () => EditorView.findFromDOM(root().querySelector<HTMLElement>(".cm-content")!)!;
/** Each line as a screen reader gets it. */
const lines = () => [...root().querySelectorAll(".cm-line")].map((line) => line.textContent);
const shapes = () =>
  [...root().querySelectorAll(".cm-gitMarks .cm-gitMark")].map((mark) => mark.classList[1]);
/** Lets `ms` pass, and whatever is due then happen. */
const after = (ms: number) => vi.advanceTimersByTimeAsync(ms);

function show(text: string, reply: (args: Record<string, unknown>) => unknown) {
  const backend = new EditorBackend();
  backend.replies.editor_marks = reply;
  const props = { label: "Code", text, committed: { session: 7, path: "src/a.rs" } };
  shown = mount(CodeEditor, { target: document.body, props });
  flushSync();
  return backend;
}

const none = { added: [], changed: [], removed: [] };

test("added, changed and removed lines each have their own shape and words", async () => {
  const backend = show("a\nb\nc\nd", () => ({ added: [1], changed: [2], removed: [3] }));
  await after(0);
  expect(shapes()).toEqual(["cm-gitMark-added", "cm-gitMark-changed", "cm-gitMark-removed"]);
  expect(lines()).toEqual(["Added: a", "Changed: b", "Lines removed above: c", "d"]);
  expect(backend.given("editor_marks")).toEqual([{ session: 7, path: "src/a.rs", text: "a\nb\nc\nd" }]);
});

test("lines removed at the end are marked under the last line", async () => {
  show("a\nb", () => ({ ...none, removed: [3] }));
  await after(0);
  expect(shapes()).toEqual(["cm-gitMark-removedBelow"]);
  expect(lines()).toEqual(["a", "Lines removed below: b"]);
});

test("the marks are asked for again only after typing pauses, with the text as it is then", async () => {
  const backend = show("a\r\nb", () => ({ ...none, changed: [1] }));
  await after(0);
  expect(shapes()).toHaveLength(1);
  view().dispatch({ changes: { from: 0, insert: "x" } });
  await after(PAUSE_MS - 1);
  // More typing starts the pause over.
  view().dispatch({ changes: { from: 0, insert: "y" } });
  await after(PAUSE_MS - 1);
  expect(backend.given("editor_marks")).toHaveLength(1);
  await after(1);
  expect(backend.given("editor_marks")).toHaveLength(2);
  // Windows line breaks go as the file has them.
  expect(backend.given("editor_marks")[1]!.text).toBe("yxa\r\nb");
});

test("an answer about an older text is not shown", async () => {
  let asked = 0;
  const backend = show("a", () => (asked++ === 0 ? { ...none, added: [1] } : none));
  const slow = backend.hold("editor_marks");
  await after(0);
  await slow.reached;
  view().dispatch({ changes: { from: 0, insert: "x" } });
  slow.release();
  await after(0);
  expect(shapes()).toEqual([]);
  await after(PAUSE_MS);
  expect(backend.given("editor_marks")).toHaveLength(2);
});

test("an answer that comes after the editor went is dropped", async () => {
  const backend = show("a", () => ({ ...none, added: [1] }));
  const slow = backend.hold("editor_marks");
  await after(0);
  await slow.reached;
  const gone = view();
  const dispatch = vi.spyOn(gone, "dispatch");
  await unmount(shown!);
  shown = undefined;
  slow.release();
  await after(PAUSE_MS);
  expect(dispatch).not.toHaveBeenCalled();
});

test("an answer about one file never marks the one shown after it", async () => {
  const backend = show("a", () => ({ ...none, added: [1] }));
  const slow = backend.hold("editor_marks");
  await after(0);
  await slow.reached;
  // As the editor does for another file: a state of its own, whose marks are not known yet.
  view().setState(EditorState.create({ doc: "a", extensions: gitMarks(() => new Promise(() => {})) }));
  slow.release();
  await after(0);
  expect(shapes()).toEqual([]);
});

test("the window's focus during a request asks once more, as a commit may have been made", async () => {
  let asked = 0;
  const backend = show("a", () => (asked++ === 0 ? { ...none, added: [1] } : none));
  const slow = backend.hold("editor_marks");
  await after(0);
  await slow.reached;
  window.dispatchEvent(new Event("focus"));
  await after(0);
  expect(backend.given("editor_marks")).toHaveLength(1);
  slow.release();
  await after(1);
  expect(backend.given("editor_marks")).toHaveLength(2);
  expect(shapes()).toEqual([]);
});

test("the hidden words are as high as their line, so that the arrow keys stop at a marked blank one", () => {
  const line = document.body.appendChild(document.createElement("div"));
  line.className = "cm-line";
  line.style.lineHeight = "18px";
  const words = new Words("Added:");
  const hidden = line.appendChild(words.toDOM());
  // A wrapped line of two rows: the words stand in the first.
  line.getBoundingClientRect = () => ({ top: 40, bottom: 76, height: 36 }) as DOMRect;
  hidden.getBoundingClientRect = () => ({ left: 12, right: 13, top: 48, bottom: 49 }) as DOMRect;
  expect(words.coordsAt(hidden)).toEqual({ left: 12, right: 12, top: 40, bottom: 58 });
});

test("nothing to mark, and a failure, show no marks and no error", async () => {
  let asked = 0;
  const backend = show("a\nb", () => (asked++ === 0 ? { ...none, added: [1] } : null));
  await after(0);
  expect(shapes()).toHaveLength(1);
  window.dispatchEvent(new Event("focus"));
  await after(0);
  expect(shapes()).toEqual([]);
  expect(backend.given("editor_marks")).toHaveLength(2);

  backend.errors.editor_marks = "no such conversation";
  window.dispatchEvent(new Event("focus"));
  await after(0);
  expect(backend.given("editor_marks")).toHaveLength(3);
  expect(lines()).toEqual(["a", "b"]);
});
