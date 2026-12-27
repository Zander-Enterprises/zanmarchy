// Tests for the editor's page: its questions, "changed on disk", the path by
// keyboard, and switching tabs without losing text, cursor or undo.
import { redo, undo } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend as ChatBackend } from "../chat/fixtures/backend";
import EditorPage from "./EditorPage.svelte";
import { filesOf } from "./files.svelte";
import { EditorBackend } from "./fixtures/backend";

let page: ReturnType<typeof mount> | undefined;
let sessions = 100;

// The test window fires this at once, inside CodeMirror's own update, which then
// throws. A browser fires it later. The tests move the cursor through CodeMirror.
document.addEventListener("selectionchange", (event) => event.stopImmediatePropagation(), true);

afterEach(async () => {
  if (page) await unmount(page);
  page = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
  document.body.innerHTML = "";
});

function show(
  files: Record<string, string>,
  set: (backend: EditorBackend) => void = () => {},
  folder = "",
) {
  const session = ++sessions;
  const backend = new EditorBackend(files, session);
  set(backend);
  const onback = vi.fn();
  page = mount(EditorPage, { target: document.body, props: { session, folder, project: "moonseed", onback } });
  flushSync();
  return { backend, session, onback, files: filesOf(session, folder) };
}

const $ = <E extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<E>(selector);
const $$ = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const button = (label: string) =>
  $$("button").find((one) => (one.getAttribute("aria-label") ?? one.textContent?.trim()) === label)!;
const row = (name: string) => $$("[role=treeitem]").find((one) => one.querySelector(".name")?.textContent === name)!;
const tabs = () => $$("[role=tab]").map((tab) => tab.textContent?.replace(/\s+/g, " ").trim());
const dialog = () => $<HTMLDialogElement>("dialog[open]");
const title = () => dialog()?.querySelector("h2")?.textContent;
const foot = () => $(".foot")?.textContent?.replace(/\s+/g, " ").trim();

const view = () => {
  const host = $$(".code > div").find((div) => div.shadowRoot)!;
  return EditorView.findFromDOM(host.shadowRoot!.querySelector<HTMLElement>(".cm-content")!)!;
};
const text = () => view().state.sliceDoc();

function type(insert: string) {
  const at = view().state.selection.main.head;
  view().dispatch({ changes: { from: at, insert }, selection: { anchor: at + insert.length }, userEvent: "input.type" });
  flushSync();
}

function press(key: string, more: KeyboardEventInit = {}, at: EventTarget = document.activeElement ?? document.body) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, composed: true, cancelable: true, ...more });
  at.dispatchEvent(event);
  flushSync();
  return event;
}

const save = () => press("s", { ctrlKey: true }, view().contentDOM);

async function open(name: string) {
  await vi.waitFor(() => expect(row(name)).toBeTruthy());
  row(name).click();
  // The new tab's editor, not the one of the tab before it.
  await vi.waitFor(() => {
    expect($(".path")?.textContent).toContain(name);
    expect(view().state.doc.length).toBeGreaterThan(0);
  });
}

test("by keyboard alone a file is found, edited, saved and closed", async () => {
  const { backend, session, files } = show({ "src/tides.ts": "low", "src/waves.ts": "up", "README.md": "read" });
  // The focus lands on the tree once it is listed.
  await vi.waitFor(() => expect(document.activeElement).toBe(row("src")));
  press("ArrowRight");
  await vi.waitFor(() => expect(row("tides.ts")).toBeTruthy());
  expect(row("src").getAttribute("aria-expanded")).toBe("true");
  press("ArrowRight");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("tides.ts")));
  press("ArrowDown");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("waves.ts")));
  press("ArrowUp");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("tides.ts")));
  expect(row("tides.ts").getAttribute("aria-level")).toBe("2");

  // A button clicks itself on Enter; the test window does not do that for it.
  (document.activeElement as HTMLElement).click();
  await vi.waitFor(() => expect(view().hasFocus).toBe(true));
  expect(text()).toBe("low");

  type("very ");
  expect(foot()).toContain("Ln 1, Col 6");
  expect(foot()).toContain("Unsaved");
  expect(tabs()).toEqual(["tides.ts ●, unsaved"]);

  const event = save();
  expect(event.defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(foot()).toContain("Saved"));
  expect(backend.read(session, "src/tides.ts")).toBe("very low");

  press("w", { ctrlKey: true }, view().contentDOM);
  expect(files.tabs).toHaveLength(0);
  expect(document.body.textContent).toContain("No file open");
  await vi.waitFor(() => expect(document.activeElement?.getAttribute("role")).toBe("treeitem"));
});

test("the tree closes folders, leads to parents, jumps by letter and leaves a refused entry", async () => {
  const { backend } = show({ "src/a.ts": "a", "zeta.ts": "z" }, (backend) => {
    backend.replies.editor_list = ({ folder }) => ({
      entries:
        folder === ""
          ? [
              { name: "src", path: "src", kind: "folder" },
              { name: "key", path: "key", kind: "file", refused: true },
              { name: "zeta.ts", path: "zeta.ts", kind: "file" },
            ]
          : [{ name: "a.ts", path: "src/a.ts", kind: "file" }],
      cut: folder === "src",
    });
  });
  await vi.waitFor(() => expect(row("src")).toBeTruthy());
  row("src").focus();
  press("ArrowRight");
  await vi.waitFor(() => expect(row("a.ts")).toBeTruthy());
  expect(document.body.textContent).toContain("More entries were left out");
  row("a.ts").focus();
  press("ArrowLeft");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("src")));
  press("ArrowLeft");
  await vi.waitFor(() => expect(row("a.ts")).toBeUndefined());
  press("z");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("zeta.ts")));
  press("Home");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("src")));

  expect(row("key").getAttribute("aria-disabled")).toBe("true");
  row("key").click();
  flushSync();
  expect(backend.given("editor_open")).toHaveLength(0);
  expect($$("[role=treeitem][tabindex='0']")).toHaveLength(1);
});

test("switching tabs keeps each one's text, cursor and undo, and leaving the page does too", async () => {
  const { files, session } = show({ "a.rs": "alpha", "b.txt": "beta" });
  await open("a.rs");
  view().dispatch({ selection: { anchor: 5 } });
  type(" one");
  await open("b.txt");
  expect(text()).toBe("beta");
  type("new ");

  press("PageUp", { ctrlKey: true }, view().contentDOM);
  await vi.waitFor(() => expect(text()).toBe("alpha one"));
  expect(view().state.selection.main.head).toBe(9);
  // The language is named once it is there, after the text.
  await vi.waitFor(() => expect(foot()).toContain("Rust"));
  undo(view());
  flushSync();
  expect(text()).toBe("alpha");
  expect(files.tabs.map((tab) => tab.text)).toEqual(["alpha", "new beta"]);
  redo(view());

  await unmount(page!);
  page = mount(EditorPage, { target: document.body, props: { session, folder: "", project: "moonseed", onback: () => {} } });
  flushSync();
  await vi.waitFor(() => expect(text()).toBe("alpha one"));
  undo(view());
  flushSync();
  expect(text()).toBe("alpha");
});

test("the arrow keys switch tabs and Delete closes; two of one name show their folders", async () => {
  const { files } = show({ "a/x.ts": "one", "b/x.ts": "two" });
  await vi.waitFor(() => expect(row("a")).toBeTruthy());
  files.open("a/x.ts");
  files.open("b/x.ts");
  await vi.waitFor(() => expect(tabs()).toEqual(["x.ts a", "x.ts b"]));
  const selected = () => $<HTMLElement>("[role=tab][aria-selected=true]")!;
  selected().focus();
  press("ArrowLeft");
  await vi.waitFor(() => expect(document.activeElement?.textContent).toContain("a"));
  expect(files.active).toBe("a/x.ts");
  press("Delete");
  expect(files.tabs.map((tab) => tab.path)).toEqual(["b/x.ts"]);
});

test.each([
  ["Cancel", ["a.ts ●, unsaved"], "one"],
  ["Discard changes", [], "one"],
  ["Save and close", [], "mine one"],
])("closing unsaved text asks, and %s does that", async (answer, left, onDisk) => {
  const { backend, session, files } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close without saving?"));
  // The safe choice has the focus.
  expect(document.activeElement).toBe(button("Cancel"));
  button(answer).click();
  await vi.waitFor(() => expect(tabs()).toEqual(left));
  expect(dialog()).toBeNull();
  expect(backend.read(session, "a.ts")).toBe(onDisk);
  if (answer === "Cancel") expect(files.tabs[0]!.text).toBe("mine one");
});

test("Enter never discards, and Escape keeps the text", async () => {
  const { files } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  button("Close a.ts").click();
  await vi.waitFor(() => expect(dialog()).toBeTruthy());
  expect(press("Enter", {}, button("Discard changes")).defaultPrevented).toBe(true);
  press("Escape", {}, dialog()!);
  await vi.waitFor(() => expect(files.closing).toBeNull());
  expect(files.tabs[0]!.text).toBe("mine one");
});

async function changedOnDisk() {
  const shown = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  shown.backend.put(shown.session, "a.ts", "disk");
  save();
  await vi.waitFor(() => expect(button("Keep mine")).toBeTruthy());
  expect(foot()).toContain("Changed on disk");
  expect(shown.backend.read(shown.session, "a.ts")).toBe("disk");
  return shown;
}

test("changed on disk: keep mine writes the owner's text over it", async () => {
  const { backend, session } = await changedOnDisk();
  button("Keep mine").click();
  await vi.waitFor(() => expect(backend.read(session, "a.ts")).toBe("mine one"));
  await vi.waitFor(() => expect(button("Keep mine")).toBeUndefined());
  expect(text()).toBe("mine one");
});

test("changed on disk: taking the disk's shows it, and undo brings the text back", async () => {
  await changedOnDisk();
  button("Take the disk's").click();
  await vi.waitFor(() => expect(text()).toBe("disk"));
  expect(button("Keep mine")).toBeUndefined();
  expect(foot()).toContain("Saved");
  undo(view());
  expect(text()).toBe("mine one");
});

test("text brought back by undo counts as unsaved and is saved over the disk's version", async () => {
  const { backend, session, files } = await changedOnDisk();
  button("Take the disk's").click();
  await vi.waitFor(() => expect(text()).toBe("disk"));
  const stamp = files.tabs[0]!.stamp;
  // Typed just before the disk's text came, it is still one undo away.
  undo(view());
  flushSync();
  expect(text()).toBe("mine one");
  expect(foot()).toContain("Unsaved");
  expect(files.unsavedPaths).toEqual(["a.ts"]);
  save();
  await vi.waitFor(() => expect(backend.read(session, "a.ts")).toBe("mine one"));
  expect(backend.given("editor_save").slice(-1)[0]!.stamp).toBe(stamp);
  expect(button("Keep mine")).toBeUndefined();
});

test("undo still leads back when the disk's text has other line breaks", async () => {
  const { backend, session } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  backend.put(session, "a.ts", "disk\r\nmore");
  save();
  await vi.waitFor(() => expect(button("Take the disk's")).toBeTruthy());
  button("Take the disk's").click();
  await vi.waitFor(() => expect(text()).toBe("disk\r\nmore"));
  undo(view());
  expect(text()).toBe("mine one");
});

test("changed on disk: compare shows both, read only, and changes nothing", async () => {
  const { backend, session, files } = await changedOnDisk();
  // A real click focuses the button. Without that the test window, with the focus still in the
  // first editor, throws as it makes the second.
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($$("[aria-label=Comparison] .side > div")).toHaveLength(2));
  const sides = $$("[aria-label=Comparison] .side > div").map((host) => {
    const content = host.shadowRoot!.querySelector<HTMLElement>(".cm-content")!;
    const side = EditorView.findFromDOM(content)!;
    return [side.state.sliceDoc(), side.state.readOnly];
  });
  expect(sides).toEqual([
    ["mine one", true],
    ["disk", true],
  ]);
  expect(document.activeElement).toBe(button("Close comparison"));
  button("Close comparison").click();
  await vi.waitFor(() => expect($("[aria-label=Comparison]")).toBeNull());
  expect(text()).toBe("mine one");
  expect(files.tabs[0]!.isChangedOnDisk).toBe(true);
  expect(backend.read(session, "a.ts")).toBe("disk");
});

/** Each side's marked lines: the sign beside them and what is read with them. */
const marks = () =>
  $$("[aria-label=Comparison] .side > div").map((host) => ({
    lines: [...host.shadowRoot!.querySelectorAll(".cm-marked")].map((line) => line.textContent),
    signs: [...host.shadowRoot!.querySelectorAll(".cm-marks .cm-gutterElement")].filter(
      (one) => one.textContent === "+" && (one as HTMLElement).style.visibility !== "hidden",
    ).length,
  }));
const comparison = () => $("[aria-label=Comparison] [role=status]")?.textContent;

test("compare marks the lines that only one side has, with a sign and in words", async () => {
  await changedOnDisk();
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($$("[aria-label=Comparison] .side > div")).toHaveLength(2));
  expect(marks()).toEqual([
    { lines: ["Only in yours: mine one"], signs: 1 },
    { lines: ["Only on the disk: disk"], signs: 1 },
  ]);
  expect(comparison()).toBe("+ marks a line that only one side has: 1 line in yours, 1 line on the disk.");
});

test("compare says why when no line could be marked", async () => {
  const { backend } = await changedOnDisk();
  backend.replies.editor_compare = () => ({ kind: "too_much", reason: "more than 2000 lines differ" });
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect(comparison()).toBe("No line is marked: more than 2000 lines differ."));
  expect(marks().map((side) => side.lines)).toEqual([[], []]);
});

test("a file that may hold secrets asks before it opens; no closes the tab", async () => {
  const { backend, files } = show({ ".env": "KEY=1" }, (backend) => backend.asks.add(".env"));
  await vi.waitFor(() => expect(row(".env")).toBeTruthy());
  row(".env").click();
  await vi.waitFor(() => expect(title()).toBe("Open a file that may hold secrets?"));
  expect(document.activeElement).toBe(button("Cancel"));
  expect(document.body.textContent).not.toContain("KEY=1");
  button("Cancel").click();
  await vi.waitFor(() => expect(files.tabs).toHaveLength(0));

  row(".env").click();
  await vi.waitFor(() => expect(dialog()).toBeTruthy());
  button("Open it").click();
  await vi.waitFor(() => expect(text()).toBe("KEY=1"));
  expect(backend.given("editor_open").slice(-1)[0]!.confirmed).toBeTruthy();
});

test("a save that asks writes only after the yes", async () => {
  const { backend, session } = show({ "a.ts": "one" });
  await open("a.ts");
  backend.asks.add("a.ts");
  type("mine ");
  save();
  await vi.waitFor(() => expect(title()).toBe("Save a file that may hold secrets?"));
  expect(backend.read(session, "a.ts")).toBe("one");
  button("Save it").click();
  await vi.waitFor(() => expect(backend.read(session, "a.ts")).toBe("mine one"));
});

test("shows Rust's reason for a file it does not open, and for a save that failed", async () => {
  const { backend } = show({ "a.ts": "one", "b.ts": "two" });
  await open("a.ts");
  backend.errors.editor_save = "the disk is full";
  type("mine ");
  save();
  await vi.waitFor(() => expect($(".bar[role=alert]")?.textContent).toContain("the disk is full"));
  expect(text()).toBe("mine one");

  backend.errors.editor_open = "it is not text";
  row("b.ts").click();
  await vi.waitFor(() => expect(document.body.textContent).toContain("This file was not opened"));
  expect(document.body.textContent).toContain("it is not text");
  expect($$(".code")).toHaveLength(0);
});

test.each([
  ["Windows line breaks", "one\r\ntwo\r\n"],
  ["mixed line breaks", "one\r\ntwo\nthree\r"],
  ["no last line break, with a start mark", "\uFEFFone\ntwo"],
])("saving keeps %s as they were", async (_, before) => {
  const { backend, session } = show({ "a.txt": before });
  await open("a.txt");
  view().dispatch({ selection: { anchor: view().state.doc.length } });
  type("!");
  save();
  await vi.waitFor(() => expect(backend.read(session, "a.txt")).toBe(`${before}!`));
});

test("Enter and pasted lines take a Windows file's own line breaks", async () => {
  const { files } = show({ "a.txt": "one\r\ntwo" });
  await open("a.txt");
  view().dispatch({ selection: { anchor: 3 } });
  press("Enter", {}, view().contentDOM);
  expect(files.tabs[0]!.text).toBe("one\r\n\r\ntwo");
  const [pasted] = view().state.facet(EditorView.clipboardInputFilter);
  expect(pasted!("a\nb\rc\r\nd", view().state)).toBe("a\r\nb\r\nc\r\nd");
});

test("back leads to the chat, and the reload button lists again", async () => {
  const { backend, session, onback } = show({ "a.ts": "one" });
  await vi.waitFor(() => expect(row("a.ts")).toBeTruthy());
  backend.put(session, "b.ts", "two");
  button("Reload the file list").click();
  await vi.waitFor(() => expect(row("b.ts")).toBeTruthy());
  button("Back to chat").click();
  expect(onback).toHaveBeenCalled();
});

test("a comparison goes away when the tab is no longer changed or another tab is shown", async () => {
  const { backend, session } = await changedOnDisk();
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($("[aria-label=Comparison]")).toBeTruthy());
  button("Keep mine").click();
  await vi.waitFor(() => expect(backend.read(session, "a.ts")).toBe("mine one"));
  expect($("[aria-label=Comparison]")).toBeNull();
  type(" more");
  backend.put(session, "a.ts", "disk two");
  save();
  await vi.waitFor(() => expect(button("Keep mine")).toBeTruthy());
  expect($("[aria-label=Comparison]")).toBeNull();

  // Switching away and back drops it too.
  await unmount(page!);
  page = undefined;
  const other = show({ "a.ts": "one", "b.ts": "two" });
  await open("a.ts");
  type("mine ");
  other.backend.put(other.session, "a.ts", "disk");
  save();
  await vi.waitFor(() => expect(button("Compare")).toBeTruthy());
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($("[aria-label=Comparison]")).toBeTruthy());
  await open("b.ts");
  other.files.show("a.ts");
  flushSync();
  expect($("[aria-label=Comparison]")).toBeNull();
});

test("a second disk change while comparing is read again, and a late answer loses", async () => {
  const { backend, session, files } = await changedOnDisk();
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($$("[aria-label=Comparison] .side > div")).toHaveLength(2));
  const sides = () =>
    $$("[aria-label=Comparison] .side > div").map((host) => {
      const content = host.shadowRoot!.querySelector<HTMLElement>(".cm-content")!;
      return EditorView.findFromDOM(content)!.state.sliceDoc();
    });
  expect(sides()).toEqual(["mine one", "disk"]);
  backend.put(session, "a.ts", "disk two");
  await files.checkDisk();
  flushSync();
  await vi.waitFor(() => expect(sides()).toEqual(["mine one", "disk two"]));

  const holdCheck = backend.hold("editor_open");
  backend.put(session, "a.ts", "disk three");
  const checking = files.checkDisk();
  await holdCheck.reached;
  const holdRefresh = backend.hold("editor_open");
  holdCheck.release();
  await checking;
  flushSync();
  await holdRefresh.reached;
  backend.put(session, "a.ts", "disk four");
  await files.checkDisk();
  flushSync();
  await vi.waitFor(() => expect(sides()).toEqual(["mine one", "disk four"]));
  holdRefresh.release();
  await new Promise((done) => setTimeout(done));
  flushSync();
  expect(sides()).toEqual(["mine one", "disk four"]);
});

test("a carriage return at a line's end is shown and End stops before it", async () => {
  const { backend, session } = show({ "a.txt": "one\r\ntwo\nthree\r" });
  await open("a.txt");
  const root = $$(".code > div").find((div) => div.shadowRoot)?.shadowRoot;
  expect(root?.querySelector(".cm-specialChar")).toBeTruthy();
  view().dispatch({ selection: { anchor: 0 } });
  press("End", {}, view().contentDOM);
  expect(view().state.selection.main.head).toBe(3);
  type("!");
  save();
  await vi.waitFor(() => expect(backend.read(session, "a.txt")).toBe("one!\r\ntwo\nthree\r"));

  view().dispatch({ selection: { anchor: 0 } });
  press("End", { shiftKey: true }, view().contentDOM);
  expect(view().state.sliceDoc(0, view().state.selection.main.to)).toBe("one!");

  view().dispatch({ selection: { anchor: view().state.doc.length } });
  view().contentDOM.dispatchEvent(new MouseEvent("click", { bubbles: true, composed: true }));
  flushSync();
  expect(view().state.selection.main.head).toBe(view().state.doc.length - 1);
});

test("closing while saving offers no discard, changes the question, and closes only when chosen", async () => {
  const { backend, files, session } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  const hold = backend.hold("editor_save");
  save();
  await hold.reached;
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close while it is being saved?"));
  expect(button("Discard changes")).toBeUndefined();
  expect(button("Cancel")).toBeTruthy();
  expect(button("Close when saved")).toBeTruthy();
  expect(document.body.textContent).toContain("is being saved");
  files.edit("a.ts", "mine more");
  hold.release();
  await vi.waitFor(() => expect(title()).toBe("Close without saving?"));
  button("Cancel").click();
  await vi.waitFor(() => expect(dialog()).toBeNull());
  expect(files.tabs[0]!.text).toBe("mine more");
  expect(backend.read(session, "a.ts")).toBe("mine one");

  await unmount(page!);
  page = undefined;
  const clean = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  const cleanHold = clean.backend.hold("editor_save");
  save();
  await cleanHold.reached;
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close while it is being saved?"));
  cleanHold.release();
  await vi.waitFor(() => expect(dialog()).toBeNull());
  expect(clean.files.tabs).toHaveLength(1);
  expect(clean.files.closing).toBeNull();
  // The keys still reach the page.
  await vi.waitFor(() => expect(document.activeElement).not.toBe(document.body));

  type(" more");
  const chosenHold = clean.backend.hold("editor_save");
  save();
  await chosenHold.reached;
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close while it is being saved?"));
  button("Close when saved").click();
  await vi.waitFor(() => expect(dialog()).toBeNull());
  chosenHold.release();
  await vi.waitFor(() => expect(clean.files.tabs).toHaveLength(0));
});

test("save and close asks nothing more while the file is being saved", async () => {
  const { backend, files } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close without saving?"));
  const hold = backend.hold("editor_save");
  button("Save and close").click();
  await hold.reached;
  flushSync();
  expect(dialog()).toBeNull();
  hold.release();
  await vi.waitFor(() => expect(files.tabs).toHaveLength(0));
});

test("closing a tab that is not shown shows it before asking", async () => {
  const { backend, session, files } = show({ "a.ts": "one", "b.ts": "two" });
  await open("a.ts");
  type("mine ");
  await open("b.ts");
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close without saving?"));
  expect(files.active).toBe("a.ts");
  expect($(".path")?.textContent).toContain("a.ts");
  backend.put(session, "a.ts", "disk");
  button("Save and close").click();
  await vi.waitFor(() => expect(button("Keep mine")).toBeTruthy());
  expect(foot()).toContain("Changed on disk");

  await unmount(page!);
  page = undefined;
  const failing = show({ "a.ts": "one", "b.ts": "two" });
  await open("a.ts");
  type("mine ");
  await open("b.ts");
  failing.backend.errors.editor_save = "the disk is full";
  button("Close a.ts").click();
  await vi.waitFor(() => expect(title()).toBe("Close without saving?"));
  button("Save and close").click();
  await vi.waitFor(() => expect($(".bar[role=alert]")?.textContent).toContain("the disk is full"));
  expect(failing.files.active).toBe("a.ts");
});

test("a replaced asking file is marked changed, and Compare says so", async () => {
  const { backend, session, files } = show({ ".env": "KEY=1" }, (backend) => backend.asks.add(".env"));
  await vi.waitFor(() => expect(row(".env")).toBeTruthy());
  row(".env").click();
  await vi.waitFor(() => expect(title()).toBe("Open a file that may hold secrets?"));
  button("Open it").click();
  await vi.waitFor(() => expect(text()).toBe("KEY=1"));
  backend.put(session, ".env", "KEY=2");
  await files.checkDisk();
  flushSync();
  await vi.waitFor(() => expect(foot()).toContain("Changed on disk"));
  expect(files.question).toBeNull();
  expect(text()).toBe("KEY=1");
  button("Compare").focus();
  button("Compare").click();
  await vi.waitFor(() => expect($("[aria-label=Comparison]")).toBeTruthy());
  expect($("[aria-label=Comparison] .unread")?.textContent).toContain("asks");
  expect($$("[aria-label=Comparison] .side")[1]?.querySelector(".code")).toBeNull();
});

test("each folder of a chat shows its own open files", async () => {
  const { backend, session, files } = show({ "a.ts": "one", "b.ts": "two" });
  await open("a.ts");
  type("mine ");
  await unmount(page!);
  page = mount(EditorPage, {
    target: document.body,
    props: { session, folder: "/other", project: "moonseed", onback: () => {} },
  });
  flushSync();
  const other = filesOf(session, "/other");
  expect(other.tabs).toHaveLength(0);
  expect(files.unsavedPaths).toEqual(["a.ts"]);
  await vi.waitFor(() => expect(row("a.ts")).toBeTruthy());
  row("a.ts").click();
  await vi.waitFor(() => expect(text()).toBe("one"));
  await unmount(page!);
  page = mount(EditorPage, {
    target: document.body,
    props: { session, folder: "", project: "moonseed", onback: () => {} },
  });
  flushSync();
  await vi.waitFor(() => expect(text()).toBe("mine one"));
  expect(backend.read(session, "b.ts")).toBe("two");
});

test("tabs are the only stops in the tablist, control the tabpanel, and close by Ctrl+W", async () => {
  const { files } = show({ "a/x.ts": "one", "b/x.ts": "two" });
  await vi.waitFor(() => expect(row("a")).toBeTruthy());
  await files.open("a/x.ts");
  await files.open("b/x.ts");
  await vi.waitFor(() => expect(tabs()).toEqual(["x.ts a", "x.ts b"]));
  const tablist = $("[role=tablist]")!;
  const panel = $("[role=tabpanel]")!;
  const tabEls = $$("[role=tab]");
  expect(tabEls).toHaveLength(2);
  for (const tabEl of tabEls) expect(tabEl.getAttribute("aria-controls")).toBe(panel.id);
  const selected = tabEls.find((tabEl) => tabEl.getAttribute("aria-selected") === "true")!;
  expect(panel.getAttribute("aria-labelledby")).toBe(selected.id);
  const described = document.getElementById(selected.getAttribute("aria-describedby") ?? "")?.textContent ?? "";
  expect(described).toContain("Delete");
  expect(described).toContain("Ctrl+W");
  const close = tablist.querySelector<HTMLElement>(".close")!;
  expect(close.getAttribute("aria-hidden")).toBe("true");
  expect(close.tabIndex).toBe(-1);
  selected.focus();
  press("w", { ctrlKey: true }, selected);
  await vi.waitFor(() => expect(files.tabs.map((tab) => tab.path)).toEqual(["a/x.ts"]));
  const now = $("[role=tab][aria-selected=true]")!;
  expect($("[role=tabpanel]")!.getAttribute("aria-labelledby")).toBe(now.id);
});

test("Ctrl+S and Ctrl+W do nothing while a dialog is open", async () => {
  const { backend, files } = show({ "a.ts": "one" });
  await open("a.ts");
  type("mine ");
  button("Close a.ts").click();
  await vi.waitFor(() => expect(dialog()).toBeTruthy());
  expect(press("s", { ctrlKey: true }, view().contentDOM).defaultPrevented).toBe(false);
  press("w", { ctrlKey: true }, view().contentDOM);
  expect(files.tabs).toHaveLength(1);
  expect(files.closing).toBe("a.ts");
  expect(backend.given("editor_save")).toHaveLength(0);
  expect(dialog()).toBeTruthy();
});

test("the window's right-click menu opens only over editable text or a selection", async () => {
  new ChatBackend();
  page = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("aside")).toBeTruthy());
  window.getSelection()?.removeAllRanges();

  const outside = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true });
  document.body.dispatchEvent(outside);
  expect(outside.defaultPrevented).toBe(true);

  const host = document.createElement("div");
  document.body.append(host);
  const shadow = host.attachShadow({ mode: "open" });
  const editable = document.createElement("div");
  editable.setAttribute("contenteditable", "true");
  shadow.append(editable);
  const inside = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true });
  editable.dispatchEvent(inside);
  expect(inside.defaultPrevented).toBe(false);

  const input = document.createElement("input");
  document.body.append(input);
  const onInput = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true });
  input.dispatchEvent(onInput);
  expect(onInput.defaultPrevented).toBe(false);

  const paragraph = document.createElement("p");
  paragraph.textContent = "selected words";
  document.body.append(paragraph);
  const range = document.createRange();
  range.selectNodeContents(paragraph);
  const selection = window.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  const selected = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true });
  paragraph.dispatchEvent(selected);
  expect(selected.defaultPrevented).toBe(false);
  selection.removeAllRanges();
});

const box = () => $<HTMLInputElement>("[role=combobox]")!;
const options = () => $$("[role=option]").map((one) => one.textContent?.trim());
const said = () => dialog()?.querySelector("[role=status]")?.textContent;

function typeName(query: string) {
  box().value = query;
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

async function find(at: EventTarget) {
  const event = press("p", { ctrlKey: true }, at);
  await vi.waitFor(() => expect(said()).not.toBe("Listing the files…"));
  return event;
}

test("Ctrl+P also works with the focus beside the page, but not under a panel", async () => {
  show({ "a.ts": "one" });
  const beside = document.body.appendChild(document.createElement("button"));
  const page = $("h1")!.parentElement!;
  // As the shell does while the sessions panel lies over the page.
  page.parentElement!.toggleAttribute("inert", true);
  expect(press("p", { ctrlKey: true }, beside).defaultPrevented).toBe(false);
  expect(dialog()).toBeNull();

  page.parentElement!.toggleAttribute("inert", false);
  expect((await find(beside)).defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(box());
  beside.remove();
});

test("Ctrl+P opens a file by parts of its name, by keyboard alone", async () => {
  const { backend, session, files } = show({ "a.ts": "one", "src/tide-table.ts": "low", "src/waves.ts": "up" });
  await open("a.ts");
  view().focus();

  expect((await find(view().contentDOM)).defaultPrevented).toBe(true);
  expect(backend.given("editor_files")).toEqual([{ session }]);
  expect(document.activeElement).toBe(box());
  typeName("src ts");
  expect(options()).toEqual(["src/waves.ts", "src/tide-table.ts"]);
  expect(press("p", { ctrlKey: true }).defaultPrevented).toBe(true);
  press("ArrowDown");
  press("ArrowDown");
  expect(box().getAttribute("aria-activedescendant")).toBe($("[role=option][aria-selected=true]")!.id);
  press("ArrowUp");
  press("ArrowDown");
  press("Enter");

  await vi.waitFor(() => expect(files.active).toBe("src/tide-table.ts"));
  expect(dialog()).toBeNull();
  await vi.waitFor(() => expect(view().hasFocus).toBe(true));
  expect(text()).toBe("low");
});

test("Escape closes the box for a name and gives the focus back", async () => {
  const { files } = show({ "a.ts": "one" });
  await open("a.ts");
  view().focus();
  await find(view().contentDOM);
  press("Escape");
  await vi.waitFor(() => expect(view().hasFocus).toBe(true));
  expect(dialog()).toBeNull();
  expect(files.tabs).toHaveLength(1);

  row("a.ts").focus();
  await find(row("a.ts"));
  press("Escape");
  await vi.waitFor(() => expect(document.activeElement).toBe(row("a.ts")));
});

test("the box for a name says when files are missing, none matches or listing failed", async () => {
  const many = Array.from({ length: 60 }, (_, at) => `f${at}.ts`);
  const { backend } = show({ "a.ts": "one" }, (backend) => {
    backend.replies.editor_files = () => ({ files: [...many, "odd\u202ename"], cut: true });
  });
  await vi.waitFor(() => expect(row("a.ts")).toBeTruthy());
  await find(row("a.ts"));
  expect(said()).toBe("61 files; the first 50 are shown.");
  expect(options()).toHaveLength(50);
  expect(dialog()!.textContent).toContain("Not every file is listed");
  typeName("odd");
  expect(options()).toEqual(["odd\\u{202e}name"]);
  typeName("nothing");
  expect(said()).toBe("No file matches.");
  press("Enter");
  expect(dialog()).toBeTruthy();
  press("Escape");

  backend.errors.editor_files = "no such conversation";
  await vi.waitFor(() => expect(dialog()).toBeNull());
  press("p", { ctrlKey: true }, row("a.ts"));
  await vi.waitFor(() => expect(dialog()?.textContent).toContain("no such conversation"));
});
