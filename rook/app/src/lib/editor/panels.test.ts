// Tests for what stands around the text: the path, the outline, the search in a
// file, folding and closing the folders.
import { rust } from "@codemirror/lang-rust";
import { foldedRanges } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import EditorPage from "./EditorPage.svelte";
import { filesOf } from "./files.svelte";
import { EditorBackend } from "./fixtures/backend";
import { iconOf } from "./icons";
import { itemAt, outlineOf } from "./outline";
import { matchesIn, matchFrom, MOST } from "./search";

let page: ReturnType<typeof mount> | undefined;
let sessions = 500;

// The test window fires this inside CodeMirror's own update, which then throws.
document.addEventListener("selectionchange", (event) => event.stopImmediatePropagation(), true);

afterEach(async () => {
  await settle();
  if (page) await unmount(page);
  page = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
  document.body.innerHTML = "";
});

const RUST = `use std::io;

pub enum Decision {
    Cancel,
}

pub struct Store;

impl Store {
    pub fn remove(&self) {
        fn inner() {}
    }
}

mod tests {
    const LIMIT: u32 = 1;
}

fn delete_theme() {
    Store.remove();
}
`;

function show(files: Record<string, string>) {
  const session = ++sessions;
  new EditorBackend(files, session);
  const props = { session, folder: "", project: "moonseed", onback: () => {} };
  page = mount(EditorPage, { target: document.body, props });
  flushSync();
  return filesOf(session, "");
}

const $ = <E extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<E>(selector);
const $$ = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const button = (label: string) =>
  $$("button").find((one) => (one.getAttribute("aria-label") ?? one.textContent?.trim()) === label)!;
const row = (name: string) => $$("[role=treeitem]").find((one) => one.querySelector(".name")?.textContent === name)!;
const view = () => {
  const host = $$(".code > div").find((div) => div.shadowRoot)!;
  return EditorView.findFromDOM(host.shadowRoot!.querySelector<HTMLElement>(".cm-content")!)!;
};
const selected = () => view().state.sliceDoc(view().state.selection.main.from, view().state.selection.main.to);
const items = () => $$("[aria-label=Outline] li button").map((one) => one.querySelector(".name")?.textContent);
const found = () => $("[role=search] [role=status]")?.textContent;

function press(key: string, more: KeyboardEventInit = {}, at: EventTarget = document.activeElement ?? document.body) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, composed: true, cancelable: true, ...more });
  at.dispatchEvent(event);
  flushSync();
  return event;
}

/**
 * CodeMirror looks at the focus a moment after it moved. The test window throws
 * if the editor has gone by then, so wait before what takes it away.
 */
const settle = () => new Promise((done) => setTimeout(done, 30));

async function open(name: string) {
  await vi.waitFor(() => expect(row(name)).toBeTruthy());
  (document.activeElement as HTMLElement | null)?.blur();
  $(".code > div")?.shadowRoot?.querySelector<HTMLElement>(".cm-content")?.blur();
  await settle();
  row(name).click();
  await vi.waitFor(() => {
    expect($(".path")?.textContent).toContain(name);
    expect(view().state.doc.length).toBeGreaterThan(0);
  });
}

function lookFor(query: string) {
  const input = $<HTMLInputElement>("[role=search] input")!;
  input.value = query;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
  return input;
}

const stateOf = (doc: string) => EditorState.create({ doc, extensions: [rust()] });

test("the outline names each function and type with its line, and not what a function holds", () => {
  const { items, isCut } = outlineOf(stateOf(RUST));
  expect(items.map((item) => [item.name, item.kind, item.line, item.level])).toEqual([
    ["Decision", "type", 3, 0],
    ["Store", "type", 7, 0],
    ["impl Store", "type", 9, 0],
    ["remove", "function", 10, 1],
    ["tests", "other", 15, 0],
    ["LIMIT", "other", 16, 1],
    ["delete_theme", "function", 19, 0],
  ]);
  expect(isCut).toBe(false);
  expect(itemAt(items, RUST.indexOf("fn inner"))?.name).toBe("remove");
  expect(itemAt(items, 0)).toBeUndefined();
});

test("matches are found whatever their case, and nothing typed is a pattern", () => {
  expect(matchesIn("a.b A.B axb", "a.b")).toEqual([
    { from: 0, to: 3 },
    { from: 4, to: 7 },
  ]);
  expect(matchesIn("abc", "")).toEqual([]);
  expect(matchesIn("abc", "(")).toEqual([]);
  expect(matchesIn("x".repeat(MOST + 5), "x")).toHaveLength(MOST);
  const two = matchesIn("one one", "one");
  expect(matchFrom(two, 1)).toBe(1);
  expect(matchFrom(two, 5)).toBe(0);
  expect(matchFrom([], 0)).toBe(-1);
});

test("a file's drawing goes by its name's end", () => {
  expect([iconOf("a/b.rs"), iconOf("Cargo.toml"), iconOf("README.md"), iconOf(".env")]).toEqual([
    "rust",
    "code",
    "file",
    "file",
  ]);
});

test("Ctrl+F searches the file: Enter and Shift+Enter go round, Escape goes back to the text", async () => {
  show({ "a.rs": "tide one\r\ntide two\r\nTide three" });
  await open("a.rs");
  view().focus();
  expect(press("f", { ctrlKey: true }, view().contentDOM).defaultPrevented).toBe(true);
  const input = $<HTMLInputElement>("[role=search] input")!;
  expect(document.activeElement).toBe(input);

  lookFor("tide");
  expect(found()).toBe("1 of 3");
  expect(selected()).toBe("tide");
  expect(view().state.doc.lineAt(view().state.selection.main.from).number).toBe(1);
  press("Enter");
  press("Enter");
  expect(found()).toBe("3 of 3");
  expect(selected()).toBe("Tide");
  expect(view().state.doc.lineAt(view().state.selection.main.from).number).toBe(3);
  press("Enter");
  expect(found()).toBe("1 of 3");
  press("Enter", { shiftKey: true });
  expect(found()).toBe("3 of 3");
  button("Next match").click();
  flushSync();
  expect(found()).toBe("1 of 3");

  lookFor("harbour");
  expect(found()).toBe("No match");
  expect(button("Next match").getAttribute("aria-disabled")).toBe("true");

  press("Escape", {}, input);
  expect($("[role=search]")).toBeNull();
  expect(view().hasFocus).toBe(true);
});

test("the search closes when another file is shown", async () => {
  const files = show({ "a.rs": "alpha", "b.rs": "beta" });
  await open("a.rs");
  button("Find in this file (Ctrl+F)").click();
  flushSync();
  expect($("[role=search]")).toBeTruthy();
  await open("b.rs");
  expect(files.active).toBe("b.rs");
  await vi.waitFor(() => expect($("[role=search]")).toBeNull());
});

test("the outline leads to its items by keyboard, and the path says which one holds the cursor", async () => {
  show({ "a.rs": RUST, "b.txt": "fn not_rust() {}" });
  await open("a.rs");
  await vi.waitFor(() => expect(items()).toContain("delete_theme"));
  const buttons = () => $$("[aria-label=Outline] li button");
  expect($$("[aria-label=Outline] li button[tabindex='0']")).toHaveLength(1);
  buttons()[0]!.focus();
  press("End");
  expect(document.activeElement).toBe(buttons()[buttons().length - 1]);
  press("ArrowUp");
  press("Home");
  expect(document.activeElement).toBe(buttons()[0]);

  buttons()[3]!.click();
  flushSync();
  expect(view().state.doc.lineAt(view().state.selection.main.head).number).toBe(10);
  expect(view().hasFocus).toBe(true);
  expect($(".crumbs .item")?.textContent?.trim()).toBe("remove");

  buttons()[0]!.focus();
  press("Escape");
  expect(view().hasFocus).toBe(true);

  await open("b.txt");
  expect($("[aria-label=Outline]")).toBeNull();
  expect($(".crumbs .item")).toBeNull();
});

test("Rust code folds by keyboard, and saving keeps what is folded away", async () => {
  const files = show({ "a.rs": "fn a() {\n    one();\n}\n" });
  await open("a.rs");
  view().focus();
  view().dispatch({ selection: { anchor: 0 } });
  press("{", { ctrlKey: true, shiftKey: true, keyCode: 219 }, view().contentDOM);
  expect(foldedRanges(view().state).size).toBe(1);
  expect(view().state.sliceDoc()).toContain("one();");
  expect(files.tabs[0]?.isUnsaved).toBe(false);
});

test("closing all folders hides their rows, and the path shows each part", async () => {
  show({ "src/themes/a.rs": "a" });
  await vi.waitFor(() => expect(row("src")).toBeTruthy());
  row("src").click();
  await vi.waitFor(() => expect(row("themes")).toBeTruthy());
  row("themes").click();
  await open("a.rs");
  expect($(".path")?.textContent?.replace(/\s/g, "")).toBe("src/themes/a.rs");
  button("Close all folders").click();
  flushSync();
  expect(row("themes")).toBeUndefined();
  expect(row("src").getAttribute("aria-expanded")).toBe("false");
});

test("the box at the top opens the files by name, and the foot says the encoding", async () => {
  show({ "a.rs": "a" });
  await open("a.rs");
  expect($(".foot")?.textContent).toContain("UTF-8");
  $<HTMLButtonElement>(".by-name")!.click();
  await vi.waitFor(() => expect($("dialog[open]")).toBeTruthy());
});
