// Tests for the Security page: each state in words, worst first, and that
// "Nothing found" is said only for a whole, current copy.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { icons } from "../components/icons";
import { sections } from "../shell/navigation";
import type { Report, Result, Status } from "./protocol";
import Security from "./Security.svelte";
import { verdict, when } from "./words";

const TIME = "2026-12-27T10:00:00+02:00";
const RUN = "sudo systemctl start zempire-audit.service";
const DETAILS = "sudo /usr/local/lib/zempire/rook/security/bin/security-audit";

const result = (status: Status, more: Partial<Result> = {}): Result => ({
  id: status.toLowerCase(),
  status,
  count: 1,
  summary: `${status} title`,
  ...more,
});

let shown: ReturnType<typeof mount> | undefined;
let asked: string[] = [];

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  asked = [];
  clearMocks();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const settle = async () => {
  for (let turns = 0; turns < 10; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};

/** Shows the page; `answer` is what the backend says to each call. */
async function show(answer: () => Report | Promise<Report>) {
  mockIPC((command) => {
    asked.push(command);
    return answer();
  });
  shown = mount(Security, { target: document.body, props: {} });
  await settle();
}

const report = (results: Result[], age: "fresh" | "old" | "ahead" = "fresh") =>
  show(() => ({ state: "report", age, time: TIME, results }));
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const text = () => document.body.textContent?.replace(/\s+/g, " ") ?? "";
const commands = () => all(".command code").map((code) => code.textContent);
const press = async (label: string) => {
  const button = all("button").find((one) => (one.getAttribute("aria-label") ?? one.textContent?.trim()) === label);
  expect(button, label).toBeDefined();
  button?.click();
  await settle();
};

test.each([
  [{ state: "none" }, "There is no copy of an audit", "rook/security/README.md", [RUN]],
  [{ state: "unreadable" }, "The copy can't be read", "permission", []],
  [{ state: "refused", why: "link" }, "The copy can't be trusted", "It is a link", []],
  [{ state: "refused", why: "not_a_file" }, "The copy can't be trusted", "not an ordinary file", []],
  [{ state: "refused", why: "owner" }, "The copy can't be trusted", "does not belong to root", []],
  [{ state: "refused", why: "mode" }, "The copy can't be trusted", "not 0640", []],
  [{ state: "refused", why: "too_large" }, "The copy can't be trusted", "far larger", []],
  [{ state: "unknown_version" }, "The copy is from another version", "does not know this version", []],
  [{ state: "damaged" }, "The copy is damaged", "Run the audit again", [RUN]],
] as [Report, string, string, string[]][])("%o is said in words", async (answer, title, words, shownCommands) => {
  await show(() => answer);
  expect(all("h2").map((heading) => heading.textContent)).toEqual([title]);
  expect(text()).toContain(words);
  expect(commands()).toEqual(shownCommands);
  expect(text()).not.toContain("Nothing found");
  expect(asked).toEqual(["security_report"]);
});

test("lists each result with its state, in the order sent", async () => {
  await report([result("FAIL"), result("WARN"), result("SKIP"), result("INFO"), result("PASS", { count: 3 })]);
  expect(all("li").map((line) => line.querySelector(".state span")?.textContent)).toEqual([
    "Failed",
    "Warning",
    "Not checked",
    "Note",
    "Passed",
  ]);
  expect(text()).toContain("Found: 1 failed, 1 warning. 1 not checked.");
  expect(text()).toContain("PASS title (3 times)");
  expect(text()).not.toContain("FAIL title (");
  expect(text()).toContain("Audit run 2026-12-27 10:00 (+02:00).");
  expect(text()).not.toContain("old");
  expect(commands()).toEqual([DETAILS]);
});

test("says when a copy is old or dated ahead, with its date and the command", async () => {
  await report([result("PASS")], "old");
  expect(text()).toContain("This copy is old: the audit ran 2026-12-27 10:00 (+02:00).");
  expect(commands()).toEqual([RUN, DETAILS]);
  expect(text()).not.toContain("Nothing found");
  await unmount(shown!);
  document.body.replaceChildren();
  await report([result("PASS")], "ahead");
  expect(text()).toContain("dated 2026-12-27 10:00 (+02:00), which is in the future");
  expect(commands()).toEqual([RUN, DETAILS]);
});

test.each([
  ["fresh", [result("PASS"), result("INFO")], "Nothing found."],
  ["fresh", [result("INFO")], "No check passed or failed."],
  ["old", [result("PASS")], "This copy can't say how things are now."],
  ["ahead", [result("PASS")], "This copy can't say how things are now."],
  ["fresh", [result("PASS"), result("SKIP", { count: 2 })], "Not everything was checked. 2 not checked."],
  ["fresh", [result("FAIL", { count: 2 })], "Found: 2 failed, 0 warnings."],
  ["old", [result("WARN", { count: 2 })], "Found: 0 failed, 2 warnings."],
] as const)("the verdict of a %s copy of %o", (age, results, words) => {
  expect(verdict(age, [...results])).toBe(words);
});

test("a time keeps the audit's own zone", () => {
  expect(when("2026-01-02T03:04:05-05:30")).toBe("2026-01-02 03:04 (-05:30)");
});

test("writes out hidden characters from the file", async () => {
  await report([result("FAIL", { id: "a\u202eb", summary: "one\u200btwo\nthree" })]);
  expect(text()).toContain("a\\u{202e}b");
  expect(text()).toContain("one\\u{200b}two\\u{a}three");
});

test("says it is reading, and reads once at a time", async () => {
  let done: (value: Report) => void = () => {};
  await show(() => new Promise<Report>((resolve) => (done = resolve)));
  expect(text()).toContain("Reading the audit's copy…");
  done({ state: "none" });
  await settle();
  await press("Read again");
  await press("Reading…");
  expect(asked).toHaveLength(2);
  // Emptied, so that the same words are announced again.
  expect(said()).toBe("");
  done({ state: "damaged" });
  await settle();
  expect(text()).toContain("The copy is damaged");
  expect(said()).toBe("The copy is damaged");
});

const said = () => document.querySelector("[role=status]")?.textContent;
const HOUR = 60 * 60 * 1000;

test.each([
  ["the window getting the focus", () => window.dispatchEvent(new Event("focus"))],
  ["the page becoming visible", () => document.dispatchEvent(new Event("visibilitychange"))],
  ["an hour passing", () => vi.advanceTimersByTime(HOUR)],
])("reads again on %s, and no longer says nothing was found", async (_, happen) => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  let age: "fresh" | "old" = "fresh";
  await show(() => ({ state: "report", age, time: TIME, results: [result("PASS")] }));
  expect(said()).toBe("Nothing found.");
  age = "old";
  happen();
  await settle();
  expect(asked).toHaveLength(2);
  expect(text()).not.toContain("Nothing found");
  expect(said()).toBe("This copy can't say how things are now.");
});

test.each([
  ["focus", () => window.dispatchEvent(new Event("focus"))],
  ["the hourly timer", () => vi.advanceTimersByTime(HOUR)],
])("a read started by %s that fails takes the verdict away", async (_, happen) => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  let fails = false;
  await show(() =>
    fails ? Promise.reject("gone") : { state: "report", age: "fresh", time: TIME, results: [result("PASS")] },
  );
  expect(text()).toContain("Nothing found.");
  fails = true;
  happen();
  await settle();
  expect(text()).toContain("The copy was not read");
  expect(text()).not.toContain("Nothing found");
});

test("does not read while hidden, before the hour, or after it is left", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  await show(() => ({ state: "none" }));
  const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  document.dispatchEvent(new Event("visibilitychange"));
  vi.advanceTimersByTime(HOUR - 1);
  await settle();
  expect(asked).toHaveLength(1);
  seen.mockRestore();
  await unmount(shown!);
  shown = undefined;
  window.dispatchEvent(new Event("focus"));
  document.dispatchEvent(new Event("visibilitychange"));
  expect(vi.getTimerCount()).toBe(0);
  await settle();
  expect(asked).toHaveLength(1);
});

test("a failed call hides what was shown, says why and can be tried again", async () => {
  let fails = false;
  await show(() => (fails ? Promise.reject("gone\u202e") : { state: "none" }));
  fails = true;
  await press("Read again");
  expect(text()).toContain("The copy was not read");
  expect(text()).toContain("gone\\u{202e}");
  expect(text()).not.toContain("There is no copy of an audit");
  fails = false;
  await press("Read again");
  expect(text()).toContain("There is no copy of an audit");
  expect(text()).not.toContain("was not read");
});

test("copies a command without running it, and says if it could not", async () => {
  const writeText = vi.fn<(command: string) => Promise<void>>().mockResolvedValue();
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  await show(() => ({ state: "none" }));
  await press("Copy the command that runs the audit");
  expect(writeText).toHaveBeenCalledWith(RUN);
  expect(document.querySelector("[role=status]")?.textContent).toBe("Copied.");
  writeText.mockRejectedValue(new Error("no"));
  await press("Copy the command that runs the audit");
  expect(document.querySelector("[role=status]")?.textContent).toContain("Copying did not work");
  expect(asked).toEqual(["security_report"]);
});

const isShown = () => !document.querySelector("[role=status]")?.classList.contains("sr-only");

test("shows the verdict once, and what a copy did", async () => {
  vi.stubGlobal("navigator", { clipboard: { writeText: () => Promise.resolve() } });
  await report([result("PASS")]);
  // Announced, and not shown a second time.
  expect(said()).toBe("Nothing found.");
  expect(isShown()).toBe(false);
  await press("Copy the command that shows the details");
  expect(said()).toBe("Copied.");
  expect(isShown()).toBe(true);
  await press("Read again");
  expect(isShown()).toBe(false);
});

test("unlike states have unlike drawings, and none reads as updating", async () => {
  await report([result("FAIL"), result("WARN"), result("SKIP"), result("INFO"), result("PASS")]);
  const drawings = all("li .state path").map((path) => path.getAttribute("d"));
  expect(new Set(drawings).size).toBe(5);
  expect(drawings).not.toContain(icons.updates);
});

test("is a page of This PC", async () => {
  const page = sections.find((section) => section.id === "security");
  expect([page?.group, page?.label, page?.icon]).toEqual(["This PC", "Security", "security"]);
  expect((await page!.view()).default).toBe(Security);
});
