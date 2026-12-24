// Tests for what a card says of a change besides its lines.
import { expect, test } from "vitest";
import type { CardLines, Form } from "../chat/protocol";
import { countOf, notesOn } from "./change";

const PLAIN: Form = { bom: false, ending: "unix", final_newline: true };
const EMPTY: Form = { bom: false, ending: "none", final_newline: null };

const change = (before: Form | null, after: Partial<Form>, added = 1, removed = 1): CardLines => ({
  added,
  removed,
  before,
  after: { ...PLAIN, ...after },
  kept: { windows_endings: false },
  starts_programs: false,
  hunks: [],
});

test("the lines are counted in words", () => {
  expect(countOf(change(PLAIN, {}, 1, 0))).toBe("1 line added, 0 lines removed.");
  expect(countOf(change(PLAIN, {}, 1200, 2))).toBe("1,200 lines added, 2 lines removed.");
});

const windows: Form = { ...PLAIN, ending: "windows" };
const mixed: Form = { ...PLAIN, ending: "mixed" };
const open: Form = { ...PLAIN, final_newline: false };
const marked: Form = { ...PLAIN, bom: true };

test.each([
  ["nothing to say", PLAIN, {}, []],
  [
    "other line breaks",
    windows,
    {},
    ["It has Windows line breaks (CRLF) now, and would have Unix line breaks (LF)."],
  ],
  ["both kinds, kept", mixed, { ending: "mixed" }, ["It has both kinds of line break, and still would."]],
  [
    "a first line break",
    { ...open, ending: "none" },
    {},
    ["It would have Unix line breaks (LF).", "A line break would be added at its end."],
  ],
  [
    "Windows breaks where there was none",
    { ...open, ending: "none" },
    { ending: "windows" },
    ["It would have Windows line breaks (CRLF).", "A line break would be added at its end."],
  ],
  ["Windows breaks in an empty file", EMPTY, { ending: "windows" }, ["It would have Windows line breaks (CRLF)."]],
  ["still no line break", { ...open, ending: "none" }, { ending: "none", final_newline: false }, ["It still would end without a line break."]],
  ["last break removed", PLAIN, { final_newline: false }, ["The line break at its end would be removed."]],
  ["still no last break", open, { final_newline: false }, ["It still would end without a line break."]],
  ["emptied", PLAIN, EMPTY, []],
  ["filled", EMPTY, {}, ["It would have Unix line breaks (LF)."]],
  ["mark removed", marked, {}, ["The invisible mark at its start (a byte-order mark) would be removed."]],
  ["mark added", PLAIN, { bom: true }, ["An invisible mark at its start (a byte-order mark) would be added."]],
  ["a new file with a mark", null, { bom: true }, ["It would have an invisible mark at its start (a byte-order mark)."]],
  ["a plain new file", null, {}, []],
  ["a new empty file", null, EMPTY, []],
  ["a new file with both kinds", null, { ending: "mixed" }, ["It would have both kinds of line break."]],
] as const)("%s", (_, before, after, notes) => {
  expect(notesOn(change(before, after))).toEqual(notes);
});

test("boxes in the lines are told of before how the file would be written", () => {
  const holding = (text: string): CardLines["hunks"] => [
    {
      old_start: 1,
      old_lines: 0,
      new_start: 1,
      new_lines: 1,
      lines: [{ kind: "added", old: null, new: 1, text, windows_ending: false, no_newline: false }],
      cut: false,
    },
  ];
  const said = "Some characters in these lines are hidden or only look like others: the review puts a box around each.";
  // Also for a new file.
  expect(notesOn({ ...change(null, { ending: "mixed" }), hunks: holding("p\u0430y") })).toEqual([
    said,
    "It would have both kinds of line break.",
  ]);
  expect(notesOn({ ...change(PLAIN, {}), hunks: holding("pay") })).toEqual([]);
});

test("kept line breaks are said first, beside what else there is to say", () => {
  const kept = { ...change(windows, { ending: "windows", final_newline: false }), kept: { windows_endings: true } };
  expect(notesOn(kept)).toEqual([
    "Rook kept the file's Windows line breaks (CRLF), which the engine left out.",
    "The line break at its end would be removed.",
  ]);
});
