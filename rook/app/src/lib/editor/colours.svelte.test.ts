// Tests for colours and feel: the themes' contrast, a file's language, and the
// owner's choices reaching an open editor.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { undo, undoDepth } from "@codemirror/commands";
import { syntaxTree } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { EditorView } from "@codemirror/view";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import CodeEditor from "./CodeEditor.svelte";
import { languageOf } from "./language";
import { look, THEMES, USUAL } from "./look.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  Object.assign(look, USUAL);
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

const host = () => [...document.querySelectorAll("div")].find((div) => div.shadowRoot)!;
const root = () => host().shadowRoot!;
const view = () => EditorView.findFromDOM(root().querySelector<HTMLElement>(".cm-content")!)!;

function show(props: Record<string, unknown>) {
  const all = $state({ label: "Sample code", text: "", ...props });
  shown = mount(CodeEditor, { target: document.body, props: all });
  flushSync();
  return all;
}

const description = (name: string) => languages.find((one) => one.name === name)!;
const tree = () => syntaxTree(view().state).topNode.name;

const read = (file: string) => readFileSync(join(import.meta.dirname, file), "utf8");
const tokensCss = read("../tokens/tokens.css").replace(/\/\*[\s\S]*?\*\//g, "");

/** The custom properties of every rule with this selector; the first value counts. */
function rule(selector: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const part of tokensCss.split("}")) {
    const [head = "", body = ""] = part.split("{");
    if (head.trim() !== selector) continue;
    for (const [, name = "", value = ""] of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)) {
      if (!found.has(name)) found.set(name, value.trim());
    }
  }
  return found;
}

/** Red, green, blue and how solid, each from 0 to 1. */
function parts(hex: string): number[] {
  const digits = hex.slice(1);
  const full = digits.length === 3 ? [...digits].map((digit) => digit + digit).join("") : digits;
  return [0, 2, 4, 6].map((at) => parseInt(full.slice(at, at + 2) || "ff", 16) / 255);
}

function luminance(colour: number[]): number {
  const [r = 0, g = 0, b = 0] = colour.map((part) => (part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(one: number[], other: number[]): number {
  const [dark = 0, light = 0] = [luminance(one), luminance(other)].sort((a, b) => a - b);
  return (light + 0.05) / (dark + 0.05);
}

/** The colour a see-through one makes over another. */
const over = (top: number[], under: number[]) =>
  [0, 1, 2].map((at) => top[at]! * top[3]! + under[at]! * (1 - top[3]!));

test.each(Object.keys(THEMES))("every code colour of the theme %s is readable, also on the current line", (theme) => {
  const own = theme === "rook" ? new Map<string, string>() : rule(`[data-editor-theme="${theme}"]`);
  const tokens = new Map([...rule(":root"), ...own]);
  const colour = (name: string) => parts(tokens.get(name)!);
  const names = [...read("theme.ts").matchAll(/var\((--syntax-[\w-]+)\)/g)].map(([, name = ""]) => name);
  expect(new Set(names).size).toBeGreaterThanOrEqual(14);
  // A theme of its own sets every code colour, so that none is left from another.
  if (theme !== "rook") expect(names.filter((name) => !own.has(name))).toEqual([]);
  const page = colour("--editor-bg");
  const isReadable = (name: string, background: number[]) =>
    expect([name, contrast(colour(name), background) >= 4.5]).toEqual([name, true]);
  for (const name of [...names, "--primary"]) {
    isReadable(name, page);
    isReadable(name, over(colour("--editor-line"), page));
  }
  // The current line's own number is drawn in --primary.
  isReadable("--editor-gutter", page);
});

test.each([
  ["src/main.rs", "Rust"],
  ["a/App.svelte", "HTML"],
  ["web/index.ts", "TypeScript"],
  ["Cargo.toml", "TOML"],
  ["docker/Dockerfile", "Dockerfile"],
  ["notes.txt", null],
  ["rs", null],
])("%s is coloured as %s", async (path, name) => {
  expect((await languageOf(path))?.name ?? null).toBe(name);
});

test("the text shows at once, and a late language leaves cursor and undo alone", async () => {
  const rust = await description("Rust").load();
  let arrive = () => {};
  vi.spyOn(description("Rust"), "load").mockReturnValue(new Promise((done) => (arrive = () => done(rust))));
  const onlanguage = vi.fn();
  show({ text: "fn main() {}", path: "main.rs", onlanguage });
  expect(view().state.doc.toString()).toBe("fn main() {}");
  view().dispatch({ changes: { from: 0, insert: "pub " }, selection: { anchor: 4 }, userEvent: "input.type" });
  await vi.waitFor(() => expect(description("Rust").load).toHaveBeenCalled());
  arrive();
  await vi.waitFor(() => expect(onlanguage).toHaveBeenCalledWith({ name: "Rust" }));
  expect(tree()).toBe("SourceFile");
  expect(view().state.selection.main.head).toBe(4);
  expect(undoDepth(view().state)).toBe(1);
  undo(view());
  expect(view().state.doc.toString()).toBe("fn main() {}");
});

test("a language that arrives late does not touch the file shown by then", async () => {
  const rust = await description("Rust").load();
  let arrive = () => {};
  const load = vi
    .spyOn(description("Rust"), "load")
    .mockReturnValue(new Promise((done) => (arrive = () => done(rust))));
  const onlanguage = vi.fn();
  const props = show({ text: "fn main() {}", path: "main.rs", file: {}, onlanguage });
  await vi.waitFor(() => expect(load).toHaveBeenCalled());
  Object.assign(props, { text: "plain words", path: "notes.txt", file: {} });
  flushSync();
  arrive();
  await vi.waitFor(() => expect(onlanguage).toHaveBeenCalledWith({ name: "Plain text" }));
  await new Promise((done) => setTimeout(done));
  expect(tree()).toBe("");
  expect(onlanguage).not.toHaveBeenCalledWith({ name: "Rust" });
});

test("a language that fails to load leaves plain text and says so", async () => {
  vi.spyOn(description("Rust"), "load").mockRejectedValue(new Error("gone"));
  const onlanguage = vi.fn();
  show({ text: "fn main() {}", path: "main.rs", onlanguage });
  await vi.waitFor(() =>
    expect(onlanguage).toHaveBeenCalledWith({ name: "Plain text", problem: "Rust did not load: gone" }),
  );
  expect(view().state.doc.toString()).toBe("fn main() {}");
  expect(tree()).toBe("");
});

test("an open file follows the look at once, and keeps undo and cursor", () => {
  show({ text: "a\n  b" });
  view().dispatch({ changes: { from: 0, insert: "x" }, selection: { anchor: 1 }, userEvent: "input.type" });
  expect(host().dataset.editorTheme).toBe("dark");
  expect(host().style.getPropertyValue("--editor-code-size")).toBe("13px");
  expect(view().state.tabSize).toBe(4);
  expect(root().querySelector(".cm-lineNumbers")).toBeTruthy();
  expect(root().querySelector(".cm-lineWrapping")).toBeNull();
  expect(root().querySelector("[class*=cm-guides-]")).toBeTruthy();

  Object.assign(look, {
    theme: "dim",
    font_size: 18,
    tab_width: 8,
    wrap: true,
    line_numbers: false,
    indent_guides: false,
  });
  flushSync();
  expect(host().dataset.editorTheme).toBe("dim");
  expect(host().style.getPropertyValue("--editor-code-size")).toBe("18px");
  expect(view().state.tabSize).toBe(8);
  expect(root().querySelector(".cm-lineNumbers")).toBeNull();
  expect(root().querySelector(".cm-lineWrapping")).toBeTruthy();
  expect(root().querySelector("[class*=cm-guides-]")).toBeNull();
  expect(view().state.selection.main.head).toBe(1);
  expect(undoDepth(view().state)).toBe(1);
});

test("a kept file takes the look chosen while another was shown", () => {
  const first = {};
  const props = show({ text: "one", file: first });
  Object.assign(props, { text: "two", file: {} });
  flushSync();
  look.tab_width = 2;
  flushSync();
  Object.assign(props, { text: "one", file: first });
  flushSync();
  expect(view().state.tabSize).toBe(2);
});

/** The guide class of each line, "" for none. */
const guides = () =>
  [...root().querySelectorAll(".cm-line")].map((line) => /cm-guides-[\d-]+/.exec(line.className)?.[0] ?? "");

test("indent guides go by the file's own step and carry on through a blank line", () => {
  show({ text: "a {\n  b {\n    c\n\n    d\n  }\n}" });
  expect(guides()).toEqual(["", "cm-guides-2-1", "cm-guides-2-2", "cm-guides-2-2", "cm-guides-2-2", "cm-guides-2-1", ""]);
});

test("indent guides of a file indented by tabs are a tab apart", () => {
  show({ text: "a\n\tb\n\t\tc" });
  expect(guides()).toEqual(["", "cm-guides-4-1", "cm-guides-4-2"]);
});

test("the bracket beside the cursor and its partner are marked", () => {
  show({ text: "f(x)" });
  view().dispatch({ selection: { anchor: 1 } });
  expect(root().querySelectorAll(".cm-matchingBracket").length).toBe(2);
});
