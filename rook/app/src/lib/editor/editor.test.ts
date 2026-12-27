// Tests for the editor: where its styles go, its name, typing and cleaning up.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { EditorView } from "@codemirror/view";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import CodeEditor from "./CodeEditor.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
});

function showEditor(text: string) {
  shown = mount(CodeEditor, { target: document.body, props: { label: "Sample code", text } });
  flushSync();
}

const root = () => [...document.querySelectorAll("div")].find((div) => div.shadowRoot)?.shadowRoot;
const content = () => root()?.querySelector<HTMLElement>(".cm-content");
const view = () => EditorView.findFromDOM(content()!)!;

test("adds no style tag, which the content security policy would block", () => {
  const before = document.querySelectorAll("style").length;
  showEditor("fn main() {}");
  expect(content()).toBeTruthy();
  expect(document.querySelectorAll("style").length).toBe(before);
  expect(root()?.querySelectorAll("style").length).toBe(0);
  expect(root()?.adoptedStyleSheets.length).toBeGreaterThan(0);
});

test("shows its text and has a name for screen readers", () => {
  showEditor("fn main() {}");
  expect(content()?.textContent).toBe("fn main() {}");
  expect(content()?.getAttribute("aria-label")).toBe("Sample code");
  expect(content()?.getAttribute("role")).toBe("textbox");
});

test("takes a change", () => {
  showEditor("fn main() {}");
  view().dispatch({ changes: { from: 0, insert: "pub " } });
  expect(view().state.doc.toString()).toBe("pub fn main() {}");
});

test("is gone after it is closed", async () => {
  showEditor("fn main() {}");
  const closed = view();
  await unmount(shown!);
  shown = undefined;
  expect(closed.dom.isConnected).toBe(false);
});

test("the theme names only tokens that exist, and no raw colour or size", () => {
  const theme = readFileSync(join(import.meta.dirname, "theme.ts"), "utf8");
  const tokens = readFileSync(join(import.meta.dirname, "../tokens/tokens.css"), "utf8");
  const used = [...theme.matchAll(/var\((--[\w-]+)\)/g)].map(([, name]) => name);
  expect(used.length).toBeGreaterThan(0);
  expect(used.filter((name) => !tokens.includes(`${name}:`))).toEqual([]);
  expect(theme).not.toMatch(/#[0-9a-f]{3,8}\b|\d(?:px|em|rem)\b/i);
});

test("the current line's background lets the selection under it show", () => {
  showEditor("fn main() {}");
  view().dispatch({ selection: { anchor: 0, head: 7 } });
  expect(root()?.querySelector(".cm-activeLineGutter")).toBeTruthy();
  expect(root()?.querySelector(".cm-activeLine")).toBeTruthy();
  const theme = readFileSync(join(import.meta.dirname, "theme.ts"), "utf8");
  const tokens = readFileSync(join(import.meta.dirname, "../tokens/tokens.css"), "utf8");
  expect(theme).toContain('".cm-activeLine": { backgroundColor: "var(--editor-line)" }');
  // Eight digits, the last two how solid it is.
  const solid = /--editor-line: #[0-9a-f]{6}([0-9a-f]{2});/i.exec(tokens)?.[1] ?? "ff";
  expect(parseInt(solid, 16)).toBeLessThan(64);
});
