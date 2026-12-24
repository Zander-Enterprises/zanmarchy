// Tests for how a line or a path that the owner judges is shown.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { judged, judgedLine, piecesOf, stretchesOf } from "./judged";

const marksOf = (line: string) => piecesOf(line).flatMap((piece) => (piece.mark ? [piece.text] : []));

/** The pairs of characters in a list of a Rust file. */
function rustList(file: string, name: string): [number, number][] {
  const source = readFileSync(join(import.meta.dirname, "../../../src-tauri/src", file), "utf8");
  const list = new RegExp(`const ${name}[^=]*=([\\s\\S]*?);`).exec(source)?.[1] ?? "";
  const pairs = [...list.matchAll(/\('\\u\{(\w+)\}', '\\u\{(\w+)\}'\)/g)];
  expect(pairs.length).toBeGreaterThan(0);
  return pairs.map(([, from = "", to = ""]) => [parseInt(from, 16), parseInt(to, 16)]);
}

test("in a judged line, spaces and blank characters that look like others are written out", () => {
  const spaces = ["\u00a0", "\u1680", "\u2000", "\u2007", "\u200a", "\u202f", "\u205f", "\u3000"];
  for (const c of [...spaces, "\u17b4", "\u17b5", "\u2800", "\ufe0f", "\ufff0", "\ufffb"]) {
    const written = `\\u{${c.codePointAt(0)?.toString(16)}}`;
    expect(marksOf(`a${c}b`), written).toEqual([written]);
    expect(judged(`a${c}b`)).toBe(`a${written}b`);
    expect(judgedLine(`a${c}\nb`)).toBe(`a${written}\\u{a}b`);
  }
  // U+FE0F after an emoji or in a keycap only picks how it looks.
  for (const emoji of ["\u2764\ufe0f", "1\ufe0f\u20e3", "#\ufe0f\u20e3", "*\ufe0f\u20e3", "\u{1f44d}\u{1f3fd}\ufe0f"]) {
    expect(marksOf(emoji), emoji).toEqual([]);
  }
  expect(marksOf("\u2764\ufe0f\ufe0f")).toEqual(["\\u{fe0f}"]);
});

test("U+FE0F after a digit, # or * that no keycap follows is written out, on a line and in a path", () => {
  for (const base of ["2", "#", "*"]) {
    expect(marksOf(`v${base}\ufe0f next`), base).toEqual(["\\u{fe0f}"]);
    expect(judgedLine(`/p/v${base}\ufe0f/x`)).toBe(`/p/v${base}\\u{fe0f}/x`);
  }
});

test("what a judged line marks is what Rook's limit counts", () => {
  const lists = [...rustList("policy/paths.rs", "INVISIBLE"), ...rustList("change/mod.rs", "LOOKALIKE")];
  // Every character of every plane, so neither side can have more. Tab is layout.
  for (let at = 0; at < 0x110000; at++) {
    const isControl = (at < 0x20 && at !== 0x09 && at !== 0x0a) || (at >= 0x7f && at < 0xa0);
    const isListed = isControl || lists.some(([from, to]) => from <= at && at <= to);
    const isMarked = judged(`a${String.fromCodePoint(at)}b`).startsWith("a\\u{");
    if (isMarked !== isListed) throw new Error(`U+${at.toString(16)} differs`);
  }
});

// The line as the card holds it: its pieces, each mark saying which character it stands for.
function rebuilt(line: string): string {
  const named = /^hidden character U\+([0-9A-F]+)$/;
  return piecesOf(line)
    .map(({ text, mark }) => {
      const code = named.exec(mark ?? "")?.[1];
      return code ? String.fromCodePoint(parseInt(code, 16)) : text;
    })
    .join("");
}

test("a long line is cut into stretches that hold every piece of it in order", () => {
  const boxed = { text: "\\u{a0}", mark: "hidden character U+00A0" };
  const blanks = { text: " ".repeat(30), mark: "30 spaces or tabs at the end of the line" };
  const pieces = [{ text: "one two three four " }, boxed, { text: "a".repeat(25) }, { text: "\u{1f600}".repeat(9) }, blanks];
  const stretches = stretchesOf(pieces, 10);
  const joined = stretches.flat().map((piece) => piece.text).join("");
  expect(joined).toBe(pieces.map((piece) => piece.text).join(""));
  // A box stays whole. All else is no longer than a stretch, and no character is cut in two.
  expect(stretches.flat().filter((piece) => piece.mark)).toEqual([boxed, blanks]);
  for (const stretch of stretches) {
    const plain = stretch.filter((piece) => !piece.mark).map((piece) => piece.text).join("");
    expect(plain.trimEnd().length).toBeLessThanOrEqual(10);
    expect(plain).not.toMatch(/\p{Surrogate}/u);
  }
  // Where a space is near the end, the cut is after it.
  expect(stretches[0]).toEqual([{ text: "one two " }]);
  expect(stretchesOf([{ text: "short" }], 10)).toEqual([[{ text: "short" }]]);
  expect(stretchesOf([], 10)).toEqual([[]]);
  // What is kept with each part of a cut piece.
  expect(stretchesOf([{ text: "\u05d0".repeat(12), isApart: true }], 10).flat()).toEqual([
    { text: "\u05d0".repeat(10), isApart: true },
    { text: "\u05d0".repeat(2), isApart: true },
  ]);
});

// A stretch of blanks alone shows as an empty row, and many would push the rest out of sight.
test("no stretch of a line is only blanks, however long a run of them it holds", () => {
  const long = " ".repeat(100_000);
  const lines = [
    `echo ok${long}; second command`,
    `${long}indented far`,
    `echo ok${"\t".repeat(5000)}; after tabs`,
    `\u00a0${long}between two boxes${long}\u00a0`,
    `${"a".repeat(2000)}${long}b`,
    `${"a".repeat(1999)} ${long}\u05d0${long}c`,
    `${long}`,
    "a b ".repeat(2000),
  ];
  for (const line of lines) {
    const stretches = stretchesOf(piecesOf(line));
    const pieces = stretches.flat();
    expect(pieces.map((piece) => piece.text).join("")).toBe(piecesOf(line).map((piece) => piece.text).join(""));
    for (const stretch of stretches) {
      const isSeen = stretch.some((piece) => piece.mark || piece.text.trim() !== "");
      expect(isSeen, `${stretches.length} stretches of ${line.slice(0, 20)}`).toBe(true);
    }
  }
  const [first, second, ...others] = stretchesOf(piecesOf(`echo ok${long}; second command`));
  expect(first?.map((piece) => piece.text).join("")).toBe(`echo ok${long}`);
  expect(second).toEqual([{ text: "; second command" }]);
  expect(others).toEqual([]);
});

test("a judged line's pieces and marks still tell every character of it", () => {
  const some = ["a", " ", "\t", "\r", "\u00a0", "\ufe0f", "\u200b", "\u202e", "\\u{202e}", "\u05d0", "\u{e0041}", "\ufeff"];
  let seed = 1;
  const random = (below: number) => (seed = (seed * 48271) % 2147483647) % below;
  for (let round = 0; round < 3000; round++) {
    const line = Array.from({ length: random(12) }, () => some[random(some.length)]).join("");
    expect(rebuilt(line)).toBe(line);
  }
});
