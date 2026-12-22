// Tests for how a diff is laid out: which lines stand beside each other, and how
// much of a long one is shown.
import { expect, test } from "vitest";
import { hunkFrom, linesFrom } from "./fixtures/backend";
import type { Content } from "./protocol";
import { blocksOf, keyOf, pairsOf, placeOf, shortened } from "./rows";

const content = (...hunks: string[][]): Content => ({ kind: "text", hunks: hunks.map(hunkFrom), cut: false });

test("side by side, removed lines stand beside the added ones of the same change", () => {
  const [block] = blocksOf(content([" a", "-b", "-c", "+B", " d", "+e", "-f", "+F"]), 100);
  const pairs = pairsOf(block?.rows ?? []).map(({ left, right }) => [left?.line.text, right?.line.text]);
  expect(pairs).toEqual([
    ["a", "a"],
    ["b", "B"],
    ["c", undefined],
    ["d", "d"],
    [undefined, "e"],
    ["f", "F"],
  ]);
});

test("only the first lines are shown, and a part that isn't whole says so", () => {
  const diff = content(["+1", "+2"], ["+3", "+4"], ["+5"]);
  const shown = (limit: number) => blocksOf(diff, limit).map((block) => [block.hunk, block.rows.length, block.isWhole]);
  expect(shown(3)).toEqual([
    [0, 2, true],
    [1, 1, false],
  ]);
  expect(shown(5)).toEqual([
    [0, 2, true],
    [1, 2, true],
    [2, 1, true],
  ]);
});

test("a new file's lines are one part without a place", () => {
  const [block] = blocksOf({ kind: "raw_text", lines: linesFrom(["+1"]), cut: false }, 10);
  expect(block).toMatchObject({ hunk: 0, place: "", isWhole: true });
});

test("a part says where it is, on the old side if nothing is left", () => {
  const places = blocksOf(content([" 1", "+2", " 3"], ["+1"], ["-1", "-2"]), 10).map((block) => block.place);
  expect(places).toEqual(["lines 1 to 3", "line 1", "lines 1 to 2"]);
});

test("a line's key leads back to its place", () => {
  expect(placeOf(keyOf({ hunk: 3, line: 14 }))).toEqual({ hunk: 3, line: 14 });
});

test("a very long line is cut, and says by how much", () => {
  expect(shortened("x".repeat(2003))).toEqual({ text: "x".repeat(2000), hidden: 3 });
  expect(shortened("short")).toEqual({ text: "short", hidden: 0 });
});
