// Tests for finding files by parts of their names.
import { expect, test } from "vitest";
import { matches, namesOf } from "./match";

const names = namesOf(["tide/readme.md", "src/Tide.ts", "src/old/tide.ts", "src/waves.ts"]);

test("every part must be there, in any order and case", () => {
  expect(matches(names, "TIDE src")).toEqual(["src/Tide.ts", "src/old/tide.ts"]);
  expect(matches(names, "tide waves")).toEqual([]);
});

test("a match in the file's name comes before one in a folder's, then the shorter path", () => {
  expect(matches(names, "tide")).toEqual(["src/Tide.ts", "src/old/tide.ts", "tide/readme.md"]);
});

test("no query gives every file", () => {
  expect(matches(names, "  ")).toHaveLength(4);
});

test("twenty thousand names are searched quickly", () => {
  const many = namesOf(Array.from({ length: 20_000 }, (_, at) => `src/part${at % 100}/file-${at}.ts`));
  const started = performance.now();
  for (const query of ["", "f", "fi", "file-19", "file-19999"]) matches(many, query);
  // Generous for a busy PC: five keystrokes, the widest ones included.
  expect(performance.now() - started).toBeLessThan(2_000);
  expect(matches(many, "file-19999")).toEqual(["src/part99/file-19999.ts"]);
});
