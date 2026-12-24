// Tests for how a line or a path that the owner judges is shown.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { hasBoxes, inside, judged, judgedLine, namePiecesOf, pathHasBoxes, piecesOf, stretchesOf, WORD } from "./judged";

const marksOf = (line: string) => piecesOf(line).flatMap((piece) => (piece.mark ? [piece.text] : []));

type Is = (at: number) => boolean;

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
  const lists = [...rustList("policy/paths.rs", "INVISIBLE"), ...rustList("change/marks.rs", "LOOKALIKE")];
  // Every character of every plane, so neither side can have more. Tab is layout.
  for (let at = 0; at < 0x110000; at++) {
    const isControl = (at < 0x20 && at !== 0x09 && at !== 0x0a) || (at >= 0x7f && at < 0xa0);
    const isListed = isControl || lists.some(([from, to]) => from <= at && at <= to);
    const isMarked = judged(`a${String.fromCodePoint(at)}b`).startsWith("a\\u{");
    if (isMarked !== isListed) throw new Error(`U+${at.toString(16)} differs`);
  }
});

const lettersMarked = (line: string) =>
  piecesOf(line)
    .filter((piece) => piece.mark?.startsWith("look-alike letter U+"))
    .map((piece) => String.fromCodePoint(parseInt(piece.mark?.split("U+")[1] ?? "", 16)))
    .join("");

test("a letter that passes for another stays as it is, boxed and said to be one", () => {
  // Cyrillic а in a Latin word.
  expect(piecesOf("p\u0430y")).toEqual([
    { text: "p" },
    { text: "\u0430", mark: "look-alike letter U+0430", isLookalike: true },
    { text: "y" },
  ]);
  // Boxes of both sorts keep their order. What can't be seen is still written out.
  expect(marksOf("\u00a0p\u0430\u200by")).toEqual(["\\u{a0}", "\u0430", "\\u{200b}"]);
  // Only text is written out here: a name's letters are marked by namePiecesOf.
  expect(judgedLine("/p\u0430y")).toBe("/p\u0430y");
  expect(hasBoxes("p\u0430y") && hasBoxes("a\u200bb") && hasBoxes("a\u00a0b")).toBe(true);
  expect(hasBoxes("\u043f\u0440\u0438 a\tb  ")).toBe(false);
});

test("a name is marked like a line, and its tabs and line breaks are written out", () => {
  expect(namePiecesOf("p\u0430y\t\u00a0\n\u05d0.sh ")).toEqual([
    { text: "p" },
    { text: "\u0430", mark: "look-alike letter U+0430", isLookalike: true },
    { text: "y\\u{9}" },
    { text: "\\u{a0}", mark: "hidden character U+00A0" },
    { text: "\\u{a}" },
    { text: "\u05d0", isApart: true },
    { text: ".sh" },
    // Blanks at the end of a name are not said to end a line.
    { text: " ", mark: "1 space or tab at the end of the name" },
  ]);
  expect(namePiecesOf("my  pay")).toEqual([{ text: "my  pay" }]);
  expect(namePiecesOf("pay \t")).toEqual([{ text: "pay" }, { text: " \\u{9}", mark: "2 spaces or tabs at the end of the name" }]);
  expect(namePiecesOf("")).toEqual([]);
});

test("a path has a box where one of its names does", () => {
  for (const path of ["/a/p\u0430y", "/a/pay ", "/a /pay", "/a\t/pay", "/a/ /pay"]) {
    expect(pathHasBoxes(path), path).toBe(true);
  }
  for (const path of ["/a/pay", "/a b/my pay", "/\u043f/ pay", ""]) expect(pathHasBoxes(path), path).toBe(false);
});

// WebKit, which draws the window, gives up on a repeated group over a long word, and the tests' own
// engine doesn't, so the shape of the pattern is tested.
test("a word is one class, repeated", () => {
  expect(WORD.source.replace(/\\./g, "")).toMatch(/^\[[^[\]]+\]\+$/);
});

test("only a pattern that is one class can be joined into a word's", () => {
  expect(inside(/[a\]b-c]/u)).toBe("a\\]b-c");
  for (const list of [/a]/, /a/u, /[a]|[b]/u, /[^a]/u, /[a]+/u, /(?:[a])/u]) {
    expect(() => inside(list), list.source).toThrow("Not a single [...] class");
  }
});

test("a letter is marked at the end of a word of a mebibyte", () => {
  for (const unit of ["a", "a\u0301_1\u200b"]) {
    const word = `${unit.repeat((1 << 20) / unit.length)}\u0430`;
    expect(hasBoxes(word), unit).toBe(true);
    expect(piecesOf(word).filter((piece) => piece.isLookalike).map((piece) => piece.text)).toEqual(["\u0430"]);
  }
});

test("the letters and runs of a line are the ones Rook's limits count", () => {
  const file = join(import.meta.dirname, "../../../src-tauri/src/change/marks_cases.json");
  const cases: { line: string; letters: string; apart: number; why: string }[] = JSON.parse(readFileSync(file, "utf8"));
  expect(cases.length).toBeGreaterThan(20);
  for (const { line, letters, apart, why } of cases) {
    const said = `${why}: ${JSON.stringify(line)}`;
    expect(lettersMarked(line), said).toBe(letters);
    // A run of tabs is drawn on its own too.
    const drawn = piecesOf(line).filter((piece) => piece.isApart).length + (line.match(/\t+/g)?.length ?? 0);
    expect(drawn, said).toBe(apart);
  }
});

test("the window and Rook have the same letters and right-to-left blocks", () => {
  const listed = (file: string, name: string): Is => {
    const list = rustList(file, name);
    return (at) => list.some(([from, to]) => from <= at && at <= to);
  };
  const [latin, other, wide, digits, joiners, rightToLeft] = [
    "LATIN",
    "OTHER_ALPHABETS",
    "WIDE_AND_MATH",
    "WIDE_DIGITS",
    "WORD_JOINERS",
    "RIGHT_TO_LEFT",
  ].map((name) => listed("change/marks.rs", name)) as [Is, Is, Is, Is, Is, Is];
  const invisible = listed("policy/paths.rs", "INVISIBLE");
  const lookalike = listed("change/marks.rs", "LOOKALIKE");
  // The first two planes, and the tags and marks of plane 14, which are invisible. No list
  // names anything else.
  const checked = [...Array(0x20000).keys(), ...Array.from({ length: 0x1000 }, (_, at) => 0xe0000 + at)];
  for (const at of checked) {
    const c = String.fromCodePoint(at);
    const isUnseen = (at < 0x20 && at !== 0x09 && at !== 0x0a) || (at >= 0x7f && at < 0xa0) || invisible(at);
    const isHidden = isUnseen || lookalike(at);
    const isLetter = latin(at) || other(at) || wide(at) || digits(at) || joiners(at);
    // Alone, after a Latin letter, and before or between Cyrillic ones.
    const got = [
      lettersMarked(c).includes(c),
      lettersMarked(`z${c}`).includes(c),
      lettersMarked(`${c}\u0430`).includes("\u0430"),
      lettersMarked(`z${c}\u0430`).includes("\u0430"),
      piecesOf(c).some((piece) => piece.isApart),
    ];
    // What can't be seen holds a word together. A look-alike space ends it.
    const isWord = isLetter || isUnseen;
    const want = [
      wide(at) || digits(at),
      wide(at) || digits(at) || other(at),
      latin(at) || wide(at),
      isWord,
      rightToLeft(at) && !isHidden,
    ];
    if (got.join() !== want.join()) throw new Error(`U+${at.toString(16)}: ${got.join()}, not ${want.join()}`);
  }
}, 120_000);

// The line as the card holds it: its pieces, each mark saying which character it stands for.
function rebuilt(line: string): string {
  const named = /^(?:hidden character|look-alike letter) U\+([0-9A-F]+)$/;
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
  const some = ["a", " ", "\t", "\r", "\u00a0", "\ufe0f", "\u200b", "\u202e", "\\u{202e}", "\u05d0", "\u{e0041}", "\ufeff", "\u0430", "\u{1d41a}", "\\n"];
  let seed = 1;
  const random = (below: number) => (seed = (seed * 48271) % 2147483647) % below;
  for (let round = 0; round < 3000; round++) {
    const line = Array.from({ length: random(12) }, () => some[random(some.length)]).join("");
    expect(rebuilt(line)).toBe(line);
  }
});
