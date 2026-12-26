import { expect, test } from "vitest";
import { whenOf } from "./when";

test("today has its time, then comes yesterday, then the date", () => {
  const now = new Date(2026, 0, 2, 0, 30);
  const at = (...date: [number, number, number, number, number]) => whenOf(new Date(...date).getTime(), now);
  expect(at(2026, 0, 2, 0, 5)).toBe("Today 00:05");
  expect(at(2026, 0, 1, 23, 59)).toBe("Yesterday");
  expect(at(2026, 0, 1, 0, 0)).toBe("Yesterday");
  expect(at(2025, 11, 31, 23, 59)).toBe("Dec 31, 2025");
  expect(whenOf(new Date(2026, 0, 2, 9, 0).getTime(), new Date(2026, 2, 5))).toBe("Jan 2");
});
