// Tests for taking an answer's text apart and for what stays in the box.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { partsOf, visible, withoutSent } from "./text";

const text = (words: string) => ({ kind: "text", text: words, label: "" });
const code = (words: string, label = "") => ({ kind: "code", text: words, label });

test("each paragraph is a part, with its line breaks", () => {
  expect(partsOf("one\n\n \ntwo\n  three\n")).toEqual([text("one"), text("two\n  three")]);
  expect(partsOf("")).toEqual([]);
  expect(partsOf("\n \n")).toEqual([]);
});

test("a fenced block is code, with its label and its spaces", () => {
  expect(partsOf("Try:\n\n```sh\n  ls -l\n\n```\n\nDone.")).toEqual([
    text("Try:"),
    code("  ls -l\n", "sh"),
    text("Done."),
  ]);
  expect(partsOf("~~~\r\na\r\n~~~")).toEqual([code("a")]);
  expect(partsOf("1. Run:\n      ```sh\n      ls\n\t```\nout")).toEqual([
    text("1. Run:"),
    code("      ls", "sh"),
    text("out"),
  ]);
});

test("a block that is still being written is code to the end", () => {
  expect(partsOf("Try:\n```js\nlet a")).toEqual([text("Try:"), code("let a", "js")]);
});

test("only a fence of the same kind and at least the same length closes a block", () => {
  expect(partsOf("````\n```\n~~~~\n```` no\n`````\nout")).toEqual([code("```\n~~~~\n```` no"), text("out")]);
});

test("backticks within a line are not a fence", () => {
  expect(partsOf("```a``` b")).toEqual([text("```a``` b")]);
});

test("a very long run of blank lines doesn't hold up the window", () => {
  expect(partsOf(`a${"\n".repeat(300_000)}b`)).toEqual([text("a"), text("b")]);
  expect(partsOf(`a\n${" ".repeat(300_000)}\nb`)).toEqual([text("a"), text("b")]);
});

test("a fence deeper within the code doesn't close the block", () => {
  const body = 'def f():\n    """\n    ```\n    f()\n    ```\n    """';
  expect(partsOf(`\`\`\`python\n${body}\n\`\`\`\nout`)).toEqual([code(body, "python"), text("out")]);
  // Three more than the opener still closes it.
  expect(partsOf("  ```\na\n     ```\nout")).toEqual([code("a"), text("out")]);
});

test("the characters Rook's rules call invisible, and control characters, are written out", () => {
  const rules = readFileSync(join(import.meta.dirname, "../../../src-tauri/src/policy/paths.rs"), "utf8");
  const list = /const INVISIBLE[^=]*=([\s\S]*?);/.exec(rules)?.[1] ?? "";
  const pairs = [...list.matchAll(/\('\\u\{(\w+)\}', '\\u\{(\w+)\}'\)/g)].map(([, from = "", to = ""]) => [
    parseInt(from, 16),
    parseInt(to, 16),
  ]);
  expect(pairs.length).toBeGreaterThan(0);
  // A tag, which could spell out a hidden text.
  expect(visible("a\u{e0041}b")).toBe("a\\u{e0041}b");
  // Ordinary Hangul, also in single letters, Mongolian, and an emoji.
  for (const word of ["한글", "\u1112\u1161\u11ab", "ᠮᠣᠩᠭᠣᠯ", "\u2764\ufe0f"]) expect(visible(word)).toBe(word);
  // Every character of every plane, so neither list can have more.
  for (let at = 0; at < 0x110000; at++) {
    const isControl = at < 0x20 || (at >= 0x7f && at < 0xa0);
    const isLayout = at === 0x09 || at === 0x0a;
    const isHidden = (isControl && !isLayout) || pairs.some(([from = 0, to = 0]) => from <= at && at <= to);
    const plain = `a${String.fromCodePoint(at)}b`;
    const shown = isHidden ? `a\\u{${at.toString(16)}}b` : plain;
    if (visible(plain) !== shown) throw new Error(`U+${at.toString(16)} differs`);
  }
});

test("what was added while a message went out stays in the box", () => {
  expect(withoutSent("hello", "hello")).toBe("");
  expect(withoutSent("hello\n\nasked", "hello")).toBe("asked");
  expect(withoutSent("changed", "hello")).toBe("changed");
  expect(withoutSent("hello there", "hello")).toBe("hello there");
});
