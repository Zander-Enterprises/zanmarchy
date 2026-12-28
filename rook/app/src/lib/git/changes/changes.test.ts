// Tests for the Changes view: staging, committing, amending and undoing by keyboard,
// what it says when something can't be done, late answers, long lists, and text as
// only text.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { display } from "./changes.svelte";
import ChangesView from "./ChangesView.svelte";
import { ChangesBackend, changeOf, diffOf, fileOf, LAST, lookOf, named, textOf } from "./fixtures/backend";
import type { Change, Content, Diff, FileView, Look, Name } from "./protocol";

let shown: ReturnType<typeof mount> | undefined;
let backend: ChangesBackend;
/** A new one for each test, since drafts are kept by it. */
let repository = "";
let tests = 0;

beforeEach(() => {
  repository = `repository-${++tests}`;
  display.isSplit = false;
});

afterEach(async () => {
  await close();
  clearMocks();
  vi.restoreAllMocks();
});

const settle = async () => {
  await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const page = () => textIn(document.body);
const alerts = () => all("[role=alert]").map(textIn).join(" ");
const statuses = () => all("[role=status]").map(textIn).join(" ");
const hasButton = (label: string) => all("button").some((one) => textIn(one) === label);
const button = (label: string) => {
  const found = all("button").find((one) => textIn(one) === label);
  if (!found) throw new Error(`no button "${label}" in ${page()}`);
  return found as HTMLButtonElement;
};
const rows = () => all("li");
const row = (name: string) => rows().find((one) => textIn(one).includes(name)) as HTMLElement;
const lines = (side = "unstaged") => all(`[data-side=${side}] [data-line]`);
const title = () => $<HTMLInputElement>("input[type=text]") as HTMLInputElement;
const description = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const commitButton = () => all("button").find((one) => textIn(one).startsWith("Commit to")) as HTMLButtonElement;
const reasonFor = (control: HTMLElement) =>
  (control.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => textIn(document.getElementById(id)))
    .join(" ");
const act = (name: string) => row(name).querySelector<HTMLElement>(".act") as HTMLElement;
const nameButton = (name: string) => row(name).querySelector<HTMLElement>(".file") as HTMLElement;

async function close() {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
}

function show(id = repository) {
  shown = mount(ChangesView, {
    target: document.body,
    props: { id, name: "Moonseed", host: "forgejo", frame: {} as never },
  });
  flushSync();
}

async function open(look: Look, ...files: FileView[]) {
  backend = new ChangesBackend(look);
  backend.replies.git_changes_file = ({ file }) => files.find((one) => one.change.path.id === file) ?? null;
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));
}

/** Opens a view of one changed file with that file chosen. */
async function openFile(content: Content, more: Partial<Diff> = {}) {
  await open(lookOf([changeOf("a.ts")]), fileOf(5, diffOf("a.ts", content, more)));
  row("a.ts").querySelector("button")?.click();
  await vi.waitFor(() => expect($("[data-side]")).not.toBeNull());
  flushSync();
}

function press(key: string, more: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  document.activeElement?.dispatchEvent(event);
  // A browser turns these into a click by itself.
  if ((key === " " || key === "Enter") && !event.defaultPrevented && !more.ctrlKey) {
    const focused = document.activeElement;
    if (focused instanceof HTMLButtonElement) focused.click();
  }
  flushSync();
}

function type(field: HTMLInputElement | HTMLTextAreaElement, text: string) {
  field.value = text;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

const STAGED = lookOf([changeOf("a.ts", { staged: "modified", unstaged: null })]);

test("says what happened to each file, and how much of it is staged, in words", async () => {
  const files: [Change, string][] = [
    [changeOf("a", { unstaged: "untracked" }), "Not staged: new, not known to Git yet"],
    [changeOf("b", { staged: "added", unstaged: "modified" }), "Partly staged: new, then changed"],
    [changeOf("c", { staged: "deleted", unstaged: null }), "Staged: deleted"],
    [changeOf("d", { staged: "renamed", unstaged: null, from: named("old") }), "Staged: renamed from old"],
    [changeOf("e", { unstaged: null, conflict: "both_modified" }), "In conflict: both sides changed it"],
    [changeOf("f", { submodule: true }), "Not staged: changed; a repository inside this one"],
  ];
  await open(lookOf(files.map(([change]) => change)));
  expect(rows().map((one) => textIn(one.querySelector(".note")))).toEqual(files.map(([, words]) => words));
  // The marks differ too, not only a colour.
  const [none, partly, fully, alsoFully, conflict, alsoNone] = rows().map((one) => one.querySelector("svg")?.innerHTML);
  expect(new Set([none, partly, fully, conflict]).size).toBe(4);
  expect([alsoFully, alsoNone]).toEqual([fully, none]);
  // Nothing is offered for the file in conflict.
  expect(rows().map((one) => textIn(one.querySelectorAll("button")[1]))).toEqual([
    "Stage",
    "Stage rest",
    "Unstage",
    "Unstage",
    "",
    "Stage",
  ]);
});

test("a file is staged from the list by keyboard, by what was shown of it", async () => {
  await open(lookOf([changeOf("a.ts"), changeOf("b.ts")]), fileOf(5, diffOf("b.ts", textOf(["+1"]))));
  row("a.ts").querySelector("button")?.focus();
  press("ArrowDown");
  expect(document.activeElement).toBe(row("b.ts").querySelector("button"));
  // The row's box is drawn left of its name.
  press("ArrowLeft");
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Stage: b.ts");
  // The list is one stop for Tab.
  expect(all("li [tabindex='0']")).toEqual([document.activeElement]);

  backend.replies.git_changes_look = () => ({
    ...lookOf([changeOf("b.ts", { staged: "modified", unstaged: null }), changeOf("a.ts")]),
    number: 2,
  });
  press(" ");
  await vi.waitFor(() => expect(statuses()).toContain("Staged b.ts."));
  await settle();
  expect(backend.given("git_changes_stage")).toEqual([
    { repository, shown: 5, area: "unstaged", pick: { kind: "file" } },
  ]);
  // The rows keep their places, and the focus its button.
  expect(rows().map((one) => textIn(one).includes("b.ts"))).toEqual([false, true]);
  expect(document.activeElement).toBe(row("b.ts").querySelectorAll("button")[1]);
  expect(document.activeElement?.textContent).toBe("Unstage");
});

test("Stage on one file never stages another that is opened meanwhile", async () => {
  const names = ["a.ts", "b.ts", "c.ts"];
  await open(lookOf(names.map((name) => changeOf(name))));
  const slow = later<FileView>();
  const fileNamed = (name: string) => fileOf(names.indexOf(name) + 5, diffOf(name, textOf([`+${name}`])));
  backend.replies.git_changes_file = ({ file }) => {
    const name = names.find((one) => named(one).id === file) ?? "";
    return name === "c.ts" ? slow.promise : fileNamed(name);
  };
  nameButton("c.ts").click();
  await settle();
  act("a.ts").click();
  await settle();
  nameButton("b.ts").click();
  slow.resolve(fileNamed("c.ts"));
  await vi.waitFor(() => expect(textIn($("[data-side]"))).toContain("b.ts"));
  await settle();
  expect(backend.given("git_changes_stage")).toEqual([]);
  expect(alerts()).toContain("a.ts: Another file was opened first, so this one was not staged. Press Stage again.");
});

test("files staged in quick succession wait for their turn, and each failure is told", async () => {
  const names = ["a.ts", "b.ts", "c.ts"];
  const files = names.map((name, at) => fileOf(at + 5, diffOf(name, textOf(["+1"]))));
  await open(lookOf(names.map((name) => changeOf(name))), ...files);
  const slow = later<null>();
  backend.replies.git_changes_stage = ({ shown }) => (shown === 5 ? slow.promise : null);
  for (const name of names) act(name).click();
  // The same press again is no action of its own.
  act("c.ts").click();
  await settle();
  expect(backend.given("git_changes_stage").map(({ shown }) => shown)).toEqual([5]);
  slow.reject({ kind: "other", message: "It has changed." });
  await vi.waitFor(() => expect(statuses()).toContain("Staged c.ts."));
  await settle();
  expect(backend.given("git_changes_stage").map(({ shown }) => shown)).toEqual([5, 6, 7]);
  expect(alerts()).toContain("a.ts: It has changed.");
});

test("lines, parts and Stage all don't wait, and say so when something else runs", async () => {
  await openFile(textOf(["+1"]));
  const slow = later<null>();
  backend.replies.git_changes_stage = () => slow.promise;
  button("Stage part 1").click();
  await settle();
  expect(alerts()).toBe("");
  for (const press of [() => lines()[0]?.click(), () => button("Stage 1 line").click(), () => button("Stage all").click()]) {
    press();
    await settle();
  }
  expect(alerts()).toContain("still busy with the action before, so “Stage” did nothing");
  expect(alerts()).toContain("still busy with the action before, so “Stage all” did nothing");
  slow.resolve(null);
  await vi.waitFor(() => expect(statuses()).toContain("Staged a part of a.ts."));
  await settle();
  expect(backend.given("git_changes_stage").length).toBe(1);
  expect(backend.given("git_changes_stage_all")).toEqual([]);
});

/** The second click of a double click, and Enter that is held down. */
const REPEATS: [string, (target: HTMLElement) => void][] = [
  ["a double click", (target) => target.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }))],
  [
    "a held Enter",
    (target) => {
      target.focus();
      press("Enter", { repeat: true });
    },
  ],
];

test.each(REPEATS)("%s on a file's button doesn't undo what the first press did", async (_, again) => {
  const partly = changeOf("a.ts", { staged: "modified" });
  await open(lookOf([partly]), fileOf(5, diffOf("a.ts", textOf(["+1"])), diffOf("a.ts", textOf(["+0"]))));
  expect(act("a.ts").textContent).toBe("Stage rest");
  const after = lookOf([changeOf("a.ts", { staged: "modified", unstaged: null })], { number: 2 });
  backend.replies.git_changes_look = () => (backend.given("git_changes_stage").length > 0 ? after : lookOf([partly]));
  act("a.ts").click();
  await vi.waitFor(() => expect(act("a.ts").textContent).toBe("Unstage"));
  await settle();
  again(act("a.ts"));
  await settle();
  expect(backend.given("git_changes_stage").map(({ area }) => area)).toEqual(["unstaged"]);
  // A press of its own still counts.
  act("a.ts").click();
  await vi.waitFor(() => expect(backend.given("git_changes_stage").length).toBe(2));
});

test.each(REPEATS)("%s on a part's button doesn't take the next part too", async (_, again) => {
  await openFile(textOf(["+1"], ["+2"]));
  const after = fileOf(6, diffOf("a.ts", textOf(["+2"])));
  backend.replies.git_changes_stage = () => {
    backend.replies.git_changes_file = () => after;
    return null;
  };
  button("Stage part 1").click();
  await vi.waitFor(() => expect(lines().length).toBe(1));
  await settle();
  again(button("Stage part 1"));
  await settle();
  expect(backend.given("git_changes_stage").length).toBe(1);
});

const isStagedElsewhere = () => statuses().includes("probably by another program");

/** A look at one staged file whose staged content is known by `staged`. */
const stagedAs = (staged: string, number: number) =>
  lookOf([changeOf("a.ts", { staged: "modified" })], { number }, { staged });

test("says beside Commit when something else changed what is staged, until the owner has looked", async () => {
  const a = changeOf("a.ts", { staged: "modified", unstaged: null });
  const look = (staged: string, number: number) => lookOf([a, changeOf("b.ts")], { number }, { staged });
  await open(look("one", 1), fileOf(5, diffOf("b.ts", textOf(["+1"]))));
  expect(isStagedElsewhere()).toBe(false);
  // The same file is still the only staged one, but with other content.
  backend.replies.git_changes_look = () => look("two", 2);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
  expect(reasonFor(commitButton())).toContain("probably by another program");
  await backend.tell(repository);
  await settle();
  nameButton("b.ts").click();
  await settle();
  expect(isStagedElsewhere()).toBe(true);

  // Staging another file is no sign that the note was seen.
  let staged = 3;
  backend.replies.git_changes_stage = () => {
    const number = staged++;
    backend.replies.git_changes_look = () => look(`own ${number}`, number);
    return null;
  };
  act("b.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged b.ts."));
  await settle();
  expect(isStagedElsewhere()).toBe(true);

  button("I have looked").focus();
  button("I have looked").click();
  await settle();
  expect(isStagedElsewhere()).toBe(false);
  expect(hasButton("I have looked")).toBe(false);
  expect(document.activeElement).toBe(title());
  // Rook's own action changes it too, and that is no news.
  act("b.ts").click();
  await vi.waitFor(() => expect(backend.given("git_changes_stage").length).toBe(2));
  await settle();
  expect(isStagedElsewhere()).toBe(false);
});

test("the note goes once nothing is staged, and Rook's own staging doesn't bring it back", async () => {
  await open(stagedAs("one", 1), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  backend.replies.git_changes_look = () => stagedAs("two", 2);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
  // The other program commits what it staged.
  backend.replies.git_changes_look = () => lookOf([changeOf("a.ts")], { number: 3 }, { staged: "nothing" });
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(false));
  backend.replies.git_changes_stage = () => {
    backend.replies.git_changes_look = () => stagedAs("own", 4);
    return null;
  };
  act("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  await settle();
  expect(isStagedElsewhere()).toBe(false);
  // What comes from outside after that is told.
  backend.replies.git_changes_look = () => stagedAs("three", 5);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
});

test("says when what is staged was changed again before the owner has looked", async () => {
  await open(stagedAs("one", 1));
  const changeTo = async (staged: string, number: number) => {
    backend.replies.git_changes_look = () => stagedAs(staged, number);
    await backend.tell(repository);
    await settle();
  };
  await changeTo("two", 2);
  expect(isStagedElsewhere()).toBe(true);
  expect(statuses()).not.toContain("changed again");
  await changeTo("three", 3);
  expect(statuses()).toContain("changed again, 2 times in all");
  // Each further one changes the text, so that a screen reader says it too.
  await changeTo("four", 4);
  expect(statuses()).toContain("changed again, 3 times in all");
  expect(reasonFor(button("I have looked"))).toContain("3 times in all");
  // It counts from the start once the owner has looked.
  button("I have looked").click();
  await changeTo("five", 5);
  expect(isStagedElsewhere()).toBe(true);
  expect(statuses()).not.toContain("changed again");
});

test("what was staged elsewhere while the view was away is said when it is back, and stays said", async () => {
  await open(stagedAs("one", 1));
  type(title(), "Kept");
  await close();
  backend.replies.git_changes_look = () => stagedAs("two", 2);
  for (const _ of ["back", "away and back again"]) {
    show();
    await vi.waitFor(() => expect(title()?.value).toBe("Kept"));
    await settle();
    expect(isStagedElsewhere()).toBe(true);
    await close();
  }
  // Another repository has its own.
  show(`${repository}-other`);
  await vi.waitFor(() => expect(title()).not.toBeNull());
  expect(isStagedElsewhere()).toBe(false);
});

const failedLook = () => Promise.reject({ kind: "other", message: "Git took too long" });

test("a look that fails in between hides no change of what is staged", async () => {
  await open(stagedAs("one", 1));
  backend.replies.git_changes_look = failedLook;
  await backend.tell(repository);
  await vi.waitFor(() => expect(alerts()).toContain("Git took too long"));
  backend.replies.git_changes_look = () => stagedAs("two", 2);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
});

test("an action takes no change for its own when the look before it failed", async () => {
  await open(stagedAs("one", 1), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  backend.replies.git_changes_look = failedLook;
  backend.replies.git_changes_stage = () => {
    backend.replies.git_changes_look = () => stagedAs("two", 2);
    return null;
  };
  act("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  await settle();
  expect(isStagedElsewhere()).toBe(true);
});

test("what Rook staged itself is no news, also when the view is left before it is done", async () => {
  await open(stagedAs("one", 1), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  const slow = later<null>();
  backend.replies.git_changes_stage = () => slow.promise;
  act("a.ts").click();
  await vi.waitFor(() => expect(backend.given("git_changes_stage").length).toBe(1));
  await close();
  backend.replies.git_changes_look = () => stagedAs("two", 2);
  slow.resolve(null);
  await settle();
  show();
  await vi.waitFor(() => expect(title()).not.toBeNull());
  await settle();
  expect(isStagedElsewhere()).toBe(false);
});

test("a change is still told after a look that can't tell, and after a staging that was refused", async () => {
  await open(stagedAs("one", 1), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  const unsure = { ...stagedAs("one", 2), to_commit: null, refused: "A merge is not finished." };
  backend.replies.git_changes_look = () => unsure;
  await backend.tell(repository);
  await vi.waitFor(() => expect(page()).toContain("A merge is not finished."));
  backend.replies.git_changes_stage = () => {
    backend.replies.git_changes_look = () => stagedAs("two", 3);
    return Promise.reject({ kind: "other", message: "It has changed." });
  };
  act("a.ts").click();
  await vi.waitFor(() => expect(alerts()).toContain("It has changed."));
  await settle();
  expect(isStagedElsewhere()).toBe(true);
});

test("a commit that is made clears the note and is the new starting point, a refused one is not", async () => {
  await open(stagedAs("one", 1));
  type(title(), "t");
  backend.replies.git_changes_look = () => stagedAs("two", 2);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
  backend.replies.git_commit = () => Promise.reject({ kind: "other", message: "No." });
  commitButton().click();
  await vi.waitFor(() => expect(alerts()).toContain("No."));
  await settle();
  expect(isStagedElsewhere()).toBe(true);

  // The view is away while the commit is made.
  const slow = later<unknown>();
  backend.replies.git_commit = () => slow.promise;
  commitButton().click();
  await settle();
  await close();
  slow.resolve({ commit: "abcdef0123456789", changed_by_hook: false, note: null });
  await settle();
  backend.replies.git_changes_look = () => lookOf([changeOf("a.ts")], { number: 3 }, { staged: "nothing" });
  show();
  await vi.waitFor(() => expect(statuses()).toContain("Committed as"));
  await settle();
  expect(isStagedElsewhere()).toBe(false);
  // Staged by something else since then.
  backend.replies.git_changes_look = () => stagedAs("three", 4);
  await backend.tell(repository);
  await vi.waitFor(() => expect(isStagedElsewhere()).toBe(true));
});

test("a look from before a commit that comes after it is no change by something else", async () => {
  await open(stagedAs("one", 1));
  const late = later<Look>();
  backend.replies.git_changes_look = () => late.promise;
  await backend.tell(repository);
  await settle();
  type(title(), "t");
  commitButton().click();
  await vi.waitFor(() => expect(statuses()).toContain("Committed as"));
  backend.replies.git_changes_look = () => lookOf([changeOf("a.ts")], { number: 3 }, { staged: "nothing" });
  late.resolve(stagedAs("one", 1));
  await settle();
  await settle();
  expect(isStagedElsewhere()).toBe(false);
});

test("a file whose turn comes after another was opened says why it was not staged", async () => {
  const names = ["a.ts", "b.ts"];
  await open(lookOf(names.map((name) => changeOf(name))));
  // Like the backend: only the newest number counts.
  let newest = 4;
  backend.replies.git_changes_file = ({ file }) =>
    fileOf(++newest, diffOf(names.find((name) => named(name).id === file) ?? "", textOf(["+1"])));
  backend.replies.git_changes_stage = ({ shown }) =>
    shown === newest ? null : Promise.reject({ kind: "other", message: "What you see is out of date" });
  nameButton("a.ts").click();
  await settle();
  act("b.ts").click();
  act("a.ts").click();
  await vi.waitFor(() => expect(alerts()).not.toBe(""));
  expect(alerts()).toBe("! a.ts: Another file was opened first, so this one was not staged. Press Stage again.");
  expect(backend.given("git_changes_stage").length).toBe(1);
});

test("a reason is told for each file, also when one name ends like another", async () => {
  await open(lookOf([changeOf("a.ts"), changeOf("data.ts")]));
  backend.replies.git_changes_file = ({ file }) =>
    fileOf(file === named("a.ts").id ? 5 : 6, diffOf(file === named("a.ts").id ? "a.ts" : "data.ts", textOf(["+1"])));
  backend.replies.git_changes_stage = () => Promise.reject({ kind: "other", message: "It has changed." });
  act("data.ts").click();
  act("a.ts").click();
  await vi.waitFor(() => expect(backend.given("git_changes_stage").length).toBe(2));
  await settle();
  expect(alerts()).toBe("! data.ts: It has changed. a.ts: It has changed.");
});

test("what was staged elsewhere just before a press isn't taken for Rook's doing", async () => {
  const look = (staged: string, number: number) =>
    lookOf([changeOf("a.ts", { staged: "modified" })], { number }, { staged });
  await open(look("one", 1), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  // No event has come yet.
  backend.replies.git_changes_look = () => look("two", 2);
  backend.replies.git_changes_stage = () => {
    backend.replies.git_changes_look = () => look("three", 3);
    return null;
  };
  act("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  await settle();
  expect(isStagedElsewhere()).toBe(true);
});

test("an opened file comes right after the list, is announced, and leaves the focus there", async () => {
  await open(lookOf([changeOf("a.ts")]), fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  nameButton("a.ts").focus();
  press("Enter");
  await vi.waitFor(() => expect(statuses()).toContain("a.ts is open below the list."));
  // Only for a screen reader: the message at the bottom would cover what was opened.
  expect(textIn($(".said"))).toBe("");
  expect(document.activeElement).toBe(nameButton("a.ts"));
  const list = $("[aria-label='Changed files']");
  const side = $("[data-side]") as HTMLElement;
  const form = $("[aria-label=Commit]") as HTMLElement;
  const isBefore = (one: HTMLElement | null, other: HTMLElement) =>
    Boolean((one?.compareDocumentPosition(other) ?? 0) & Node.DOCUMENT_POSITION_FOLLOWING);
  expect([isBefore(list, side), isBefore(side, form)]).toEqual([true, true]);
});

test("a file that has no changes any more when it is opened says so", async () => {
  await open(lookOf([changeOf("a.ts")]));
  nameButton("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("a.ts has no changes any more."));
});

test("a click marks a line too, and S takes the current line when none is marked", async () => {
  await openFile(textOf(["+1", "+2"]));
  expect(page()).toContain("A click or Space marks a line");
  expect(page()).toContain("or the current line if none is marked");
  lines()[1]?.click();
  flushSync();
  expect(lines()[1]?.getAttribute("aria-pressed")).toBe("true");
});

test("lines are marked and staged by keyboard, and the focus goes on to the next one", async () => {
  await openFile(textOf([" 0", "+1", "+2", "+3", " 4", "-5"]));
  expect(lines().map((line) => line.tabIndex)).toEqual([0, -1, -1, -1]);
  lines()[0]?.focus();
  press("ArrowDown");
  press(" ");
  expect(lines()[1]?.getAttribute("aria-pressed")).toBe("true");
  press("ArrowDown", { shiftKey: true });
  const pressed = () => lines().map((line) => line.getAttribute("aria-pressed"));
  expect(pressed()).toEqual(["false", "true", "true", "false"]);
  expect(hasButton("Stage 2 lines")).toBe(true);
  press("Escape");
  expect(pressed()).toEqual(["false", "false", "false", "false"]);
  press("ArrowUp", { shiftKey: true });

  // The two lines are staged, so they are not changes on this side any more.
  const after = fileOf(6, diffOf("a.ts", textOf([" 0", "+1", " 2", " 3", " 4", "-5"])));
  backend.replies.git_changes_file = () => after;
  press("s");
  await vi.waitFor(() => expect(lines().length).toBe(2));
  await settle();
  const picked = [
    { hunk: 0, line: 3 },
    { hunk: 0, line: 2 },
  ];
  expect(backend.given("git_changes_stage")).toEqual([
    { repository, shown: 5, area: "unstaged", pick: { kind: "lines", lines: picked } },
  ]);
  expect(document.activeElement).toBe(lines()[1]);
  expect(statuses()).toContain("Staged 2 lines of a.ts.");
  // Without marks, S takes the line with the focus.
  press("s");
  await vi.waitFor(() => expect(backend.given("git_changes_stage").length).toBe(2));
  expect(backend.given("git_changes_stage")[1]).toMatchObject({
    shown: 6,
    pick: { kind: "lines", lines: [{ hunk: 0, line: 5 }] },
  });
});

test("a part and a whole side are staged and unstaged by their buttons", async () => {
  const [left, right] = [diffOf("a.ts", textOf(["+1"], ["+2"])), diffOf("a.ts", textOf(["-3"]))];
  await open(lookOf([changeOf("a.ts", { staged: "modified" })]), fileOf(5, left, right));
  row("a.ts").querySelector("button")?.click();
  await vi.waitFor(() => expect(all("[data-side] h3").map(textIn)).toEqual(["Not staged", "Staged"]));
  for (const label of ["Stage part 2", "Unstage file"]) {
    button(label).click();
    await settle();
  }
  expect(backend.given("git_changes_stage").map(({ area, pick }) => [area, pick])).toEqual([
    ["unstaged", { kind: "hunk", hunk: 1 }],
    ["staged", { kind: "file" }],
  ]);
});

test("a narrow window keeps one column, and says why", async () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(300);
  display.isSplit = true;
  await openFile(textOf(["-old", "+new"]));
  expect($(".split")).toBeNull();
  expect(page()).toContain("too narrow for side by side");
});

test("added and removed lines have a sign and a word, in one column and side by side", async () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
  await openFile(textOf([" same", "-old", "+new"]));
  const said = () => lines().map((line) => [textIn(line.querySelector(".sign")), textIn(line.querySelector(".heard"))]);
  const expected = [
    ["−", "Removed, line 2:"],
    ["+", "Added, line 2:"],
  ];
  expect(said()).toEqual(expected);
  $<HTMLInputElement>("input[type=checkbox]")?.click();
  flushSync();
  expect(said()).toEqual(expected);
  // The unchanged line is on both sides, and the change is one row.
  expect(all(".split .line").map((line) => textIn(line.querySelector("code")))).toEqual(["same", "same", "old", "new"]);
  // The old number on the left, the new one on the right.
  expect(all(".split .line").map((line) => textIn(line.querySelector(".number")))).toEqual(["1", "1", "2", "2"]);
});

test("what can't be staged by line says why, and has no button for it", async () => {
  await openFile(textOf(["+1"]), { no_lines: "This file has a new name: stage it as a whole." });
  expect(page()).toContain("This file has a new name: stage it as a whole.");
  expect(lines()).toEqual([]);
  expect(hasButton("Stage part 1")).toBe(false);
  expect(hasButton("Stage file")).toBe(true);
});

test.each<[string, Content, string]>([
  ["binary", { kind: "binary", old: 10, new: 2500 }, "binary file, so there are no lines to show. Size before: 10 bytes. Size now: 2.5 kB."],
  ["image", { kind: "image", old: null, new: 1 }, "This is an image. Rook doesn't show pictures here. Size before: not there. Size now: 1 byte."],
  ["too large", { kind: "too_large", old: 1, new: 6_000_000 }, "too large to show line by line. Size before: 1 byte. Size now: 6.0 MB."],
  ["LFS", { kind: "lfs", old: 1, new: 2 }, "Git LFS keeps this file outside Git"],
  ["submodule", { kind: "submodule", old: "a".repeat(40), new: null }, "Git records only its commit: aaaaaaaaaa before, none now."],
  ["no line changed", textOf(), "No line changed"],
])("a file without lines gets a plain notice: %s", async (_, content, words) => {
  await openFile(content, { no_lines: "no lines to choose from" });
  expect(page()).toContain(words);
  // The notice has said it already.
  expect(page()).not.toContain("no lines to choose from");
});

test("a changed mode and a very long change are said", async () => {
  const content: Content = { ...(textOf(["+1"]) as Extract<Content, { kind: "text" }>), cut: true };
  await openFile(content, { new_mode: "100755", no_lines: "too long" });
  expect(page()).toContain("The file may be run as a program now.");
  expect(page()).toContain("Only its beginning is here");
});

test("a refusal reaches the owner, and the page looks again", async () => {
  await openFile(textOf(["+1"]));
  backend.replies.git_changes_stage = () => Promise.reject({ kind: "other", message: "It \u202ehas changed." });
  const before = backend.given("git_changes_look").length;
  button("Stage file").click();
  await vi.waitFor(() => expect(alerts()).toContain("It \\u{202e}has changed."));
  await settle();
  expect(backend.given("git_changes_look").length).toBeGreaterThan(before);
});

test("says when the file changed and was shown again, and when it has no changes any more", async () => {
  await openFile(textOf(["+1", "+2"]));
  lines()[0]?.click();
  flushSync();
  expect(hasButton("Stage 1 line")).toBe(true);
  // Another program's event is not about this repository.
  const looks = backend.given("git_changes_look").length;
  await backend.tell("another");
  await settle();
  expect(backend.given("git_changes_look").length).toBe(looks);

  backend.replies.git_changes_file = () => fileOf(6, diffOf("a.ts", textOf(["+x", "+2"])));
  await backend.tell(repository);
  await vi.waitFor(() => expect(statuses()).toContain("a.ts has changed, and Rook shows it as it is now."));
  // A mark would now be on another line.
  expect(hasButton("Stage 1 line")).toBe(false);

  backend.replies.git_changes_file = () => null;
  await backend.tell(repository);
  await vi.waitFor(() => expect(statuses()).toContain("a.ts has no changes any more."));
  expect($("[data-side]")).toBeNull();
});

test("a late answer about one file is never shown under another", async () => {
  await open(lookOf([changeOf("a.ts"), changeOf("b.ts")]));
  const [a, b] = [later<FileView>(), later<FileView>()];
  backend.replies.git_changes_file = ({ file }) => (file === named("a.ts").id ? a.promise : b.promise);
  row("a.ts").querySelector("button")?.click();
  await settle();
  row("b.ts").querySelector("button")?.click();
  await settle();
  a.resolve(fileOf(5, diffOf("a.ts", textOf(["+from a"]))));
  // The question about b goes out once a is answered.
  await vi.waitFor(() => expect(backend.given("git_changes_file").length).toBe(2));
  await settle();
  expect($(".diff h2")?.textContent).toBe("b.ts");
  expect(page()).not.toContain("from a");
  expect(page()).toContain("Reading the file…");
  b.resolve(fileOf(6, diffOf("b.ts", textOf(["+from b"]))));
  await vi.waitFor(() => expect(page()).toContain("from b"));
});

test("the backend is told in order which repository is on the page", async () => {
  backend = new ChangesBackend(lookOf([]));
  const slow = later<number>();
  backend.replies.git_changes_open = (args) => (args.repository === "first" ? slow.promise : 78);
  show("first");
  await settle();
  await close();
  show("second");
  await settle();
  const told = () => backend.calls.filter(({ command }) => /_(open|close)$/.test(command)).map(({ args }) => args);
  expect(told()).toEqual([{ repository: "first" }]);
  slow.resolve(77);
  await vi.waitFor(() => expect(told()).toEqual([{ repository: "first" }, { view: 77 }, { repository: "second" }]));
});

test("focus on the window asks the backend, which then sends its event", async () => {
  await open(lookOf([]));
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(backend.given("git_changes_refresh")).toEqual([{ repository }]);
});

test("says when the changes can't be read, and can try again", async () => {
  backend = new ChangesBackend(lookOf([]));
  const works = backend.replies.git_changes_look;
  backend.replies.git_changes_look = () => Promise.reject({ kind: "other", message: "Git took too long" });
  show();
  await vi.waitFor(() => expect(alerts()).toContain("Git took too long"));
  if (works) backend.replies.git_changes_look = works;
  button("Try again").focus();
  button("Try again").click();
  await vi.waitFor(() => expect(page()).toContain("Nothing has changed."));
  await vi.waitFor(() => expect(document.activeElement).toBe($("[aria-label=Changes]")));
});

test("Stage all goes by the look and the file that were shown, and names what it left out", async () => {
  const look = lookOf([changeOf("a.ts"), changeOf(".rook-discard-0a", { unstaged: "untracked" })], { number: 9 });
  await open(look, fileOf(5, diffOf("a.ts", textOf(["+1"]))));
  backend.replies.git_changes_stage_all = () => [named(".rook-discard-0a")];
  button("Stage all").click();
  await vi.waitFor(() => expect(statuses()).toMatch(/Staged 1 file\. These were left out.*: \.rook-discard-0a\./));
  await settle();
  nameButton("a.ts").click();
  await settle();
  button("Stage all").click();
  await settle();
  expect(backend.given("git_changes_stage_all")).toEqual([
    { repository, look: 9, shown: null },
    { repository, look: 9, shown: 5 },
  ]);
});

/** 300 changed files, 5 of them with "docs" in their name. */
const MANY = lookOf(
  Array.from({ length: 300 }, (_, at) => changeOf(`${at < 5 ? "docs" : "src"}-${String(at).padStart(3, "0")}`)),
);
const search = () => $<HTMLInputElement>("input[type=search]") as HTMLInputElement;
const stageAllButton = () => all("button").find((one) => textIn(one).startsWith("Stage all"));

test("Stage all is not there while a search hides files, and the page says why", async () => {
  await open(MANY);
  type(search(), "docs");
  expect(rows().length).toBe(5);
  stageAllButton()?.click();
  await settle();
  await settle();
  expect(backend.given("git_changes_stage_all")).toEqual([]);
  expect(stageAllButton()).toBeUndefined();
  expect(page()).toContain("Clear the search to stage all files.");
  type(search(), " ");
  expect(stageAllButton()).toBeDefined();
  expect(page()).not.toContain("Clear the search");
});

test("a search typed while Stage all still waits keeps it from staging what is hidden now", async () => {
  await open(MANY);
  const slow = later<Look>();
  backend.replies.git_changes_look = () => slow.promise;
  stageAllButton()?.click();
  await settle();
  type(search(), "docs");
  slow.resolve(MANY);
  await settle();
  await settle();
  expect(backend.given("git_changes_stage_all")).toEqual([]);
  expect(alerts()).toBe("! Nothing was staged, because a search hides some files now. Clear the search to stage all files.");
});

test("Stage all says how many files it takes, on the button when not all are shown, and afterwards", async () => {
  await open(MANY);
  expect(rows().length).toBe(200);
  expect(textIn(stageAllButton())).toBe("Stage all 300 files");
  const slow = later<Name[]>();
  backend.replies.git_changes_stage_all = () => slow.promise;
  stageAllButton()?.click();
  await vi.waitFor(() => expect(backend.given("git_changes_stage_all").length).toBe(1));
  // It is too late to hold it back, so what it says must not be about the 5.
  type(search(), "docs");
  slow.resolve([]);
  await vi.waitFor(() => expect(statuses()).toContain("Staged 300 files."));
  await settle();
  type(search(), "");
  button("Show more files (100 more)").click();
  await settle();
  expect(textIn(stageAllButton())).toBe("Stage all");
});

test("a search can still be cleared once the list is short", async () => {
  await open(MANY);
  type(search(), "docs");
  backend.replies.git_changes_look = () => ({ ...lookOf(MANY.status.changes.slice(0, 10)), number: 2 });
  await backend.tell(repository);
  await vi.waitFor(() => expect(page()).toContain("10 changed files"));
  expect(rows().length).toBe(5);
  type(search(), "");
  expect(rows().length).toBe(10);
});

test("says that marks are gone when another file is opened, also by its Stage button", async () => {
  const names = ["a.ts", "b.ts"];
  const files = names.map((name, at) => fileOf(at + 5, diffOf(name, textOf(["+1", "+2"]))));
  await open(lookOf(names.map((name) => changeOf(name))), ...files);
  nameButton("a.ts").click();
  await vi.waitFor(() => expect(lines().length).toBe(2));
  lines()[0]?.click();
  flushSync();
  act("b.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged b.ts."));
  await settle();
  expect(textIn($(".said"))).toContain("The marks in a.ts are gone, because another file was opened.");
  // Without marks there is nothing to say.
  act("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  await settle();
  expect(statuses()).not.toContain("The marks");
  lines()[0]?.click();
  flushSync();
  nameButton("b.ts").click();
  await settle();
  expect(textIn($(".said"))).toBe("The marks in a.ts are gone, because another file was opened.");
  expect(hasButton("Stage 1 line")).toBe(false);
});

test("Stage all is only there when it can do something", async () => {
  await open(lookOf([changeOf("a", { staged: "added", unstaged: null }), changeOf("b/", { unstaged: "untracked" })]));
  expect(hasButton("Stage all")).toBe(false);
});

test("a long list and a long diff come in pages, and the focus goes on where the next one begins", async () => {
  const names = Array.from({ length: 450 }, (_, at) => `file-${String(at).padStart(3, "0")}`);
  const content = textOf(Array.from({ length: 1200 }, (_, at) => `+line ${at}`));
  await open(lookOf(names.map((name) => changeOf(name))), fileOf(5, diffOf("file-000", content)));
  expect(rows().length).toBe(200);
  button("Show more files (250 more)").click();
  await settle();
  expect(rows().length).toBe(400);
  expect(textIn(document.activeElement)).toContain("file-200");
  type($<HTMLInputElement>("input[type=search]") as HTMLInputElement, "FILE-44");
  expect(rows().length).toBe(10);
  expect(statuses()).toContain("10 files found");
  type($<HTMLInputElement>("input[type=search]") as HTMLInputElement, "");

  rows()[0]?.querySelector("button")?.click();
  await vi.waitFor(() => expect(lines().length).toBe(500));
  // A part is staged as one only when all of it was shown.
  expect(hasButton("Stage part 1")).toBe(false);
  button("Show more lines (700 more)").click();
  await settle();
  expect(lines().length).toBe(1000);
  expect(document.activeElement).toBe(lines()[500]);
  button("Show more lines (200 more)").click();
  await settle();
  expect(hasButton("Stage part 1")).toBe(true);
  // It draws more than a thousand rows, which takes long on a busy PC.
}, 30_000);

test("markup in names, lines, people and hooks' output is only text", async () => {
  const evil = "<img src=x onerror=alert(1)>\u202e";
  const safe = "<img src=x onerror=alert(1)>\\u{202e}";
  const change = changeOf(evil, { staged: "modified" });
  const person = { name: evil, email: "e" };
  const look = lookOf([change], {}, { author: person, committer: person, branch: named(evil) });
  await open(look, fileOf(5, diffOf(evil, textOf([`+${evil}`]))));
  row("img").querySelector("button")?.click();
  await vi.waitFor(() => expect(lines().length).toBe(1));
  type(title(), "t");
  backend.replies.git_commit = () => Promise.reject({ kind: "other", message: `Stopped.\n${evil}` });
  commitButton().click();
  await vi.waitFor(() => expect($("[aria-label='What Git and the hooks wrote']")?.textContent).toContain(safe));
  expect($("img")).toBeNull();
  expect(document.body.textContent).not.toContain("\u202e");
  expect(textIn(lines()[0]?.querySelector("code"))).toBe(safe);
});

test.each<[string, Look, string, string]>([
  ["nothing staged", lookOf([changeOf("a")]), "t", "Nothing is staged yet, so there is nothing to commit. Press Stage beside a file"],
  ["nothing changed", lookOf([]), "t", "Nothing has changed, so there is nothing to commit."],
  ["no title", STAGED, "  ", "Write a title first."],
  ["no identity", { ...STAGED, to_commit: null, refused: "Git does not know whose commit this is." }, "t", "Git does not know whose commit this is."],
  [
    "more staged than listed",
    { ...STAGED, status: { ...STAGED.status, total: 5 }, to_commit: STAGED.to_commit && { ...STAGED.to_commit, files: 3 } },
    "t",
    "The list is cut off and leaves out 2 files",
  ],
])("Commit is off with the reason: %s", async (_, look, text, reason) => {
  await open(look);
  type(title(), text);
  expect(commitButton().disabled).toBe(true);
  for (const control of [commitButton(), title(), description()]) expect(reasonFor(control)).toContain(reason);
  title().focus();
  press("Enter", { ctrlKey: true });
  await settle();
  expect(backend.given("git_commit")).toEqual([]);
});

test.each<[string, Partial<Change>[], string]>([
  ["whole files", [{ staged: "added", unstaged: null }, { staged: "deleted", unstaged: null }, {}], "2 files."],
  ["some in part", [{ staged: "modified" }, { staged: "added", unstaged: null }], "2 files, 1 of them in part."],
  ["one in part", [{ staged: "modified" }], "1 file, in part."],
])("says by the button what goes into the commit: %s", async (_, changes, words) => {
  await open(lookOf(changes.map((change, at) => changeOf(`file-${at}`, change))));
  expect(reasonFor(commitButton())).toContain(`Only what is staged goes into the commit: ${words}`);
});

test("commits by keyboard what the last look showed, and names branch and author", async () => {
  await open({ ...STAGED, number: 12, on_default_branch: true });
  expect(textIn(commitButton())).toBe("Commit to topic");
  expect(page()).toContain("topic is the default branch here.");
  expect(page()).toContain("As Robin Example <robin@example.com>");
  expect(page()).not.toContain("committed by");
  type(title(), "Adds a line");
  type(description(), "Because.");
  expect(commitButton().disabled).toBe(false);
  description().focus();
  // This Enter ends an input method's word, and a held one is no second press.
  press("Enter", { ctrlKey: true, isComposing: true });
  press("Enter", { ctrlKey: true, repeat: true });
  press("Enter", { ctrlKey: true });
  await vi.waitFor(() => expect(statuses()).toContain("Committed as abcdef0123."));
  expect(backend.given("git_commit")).toEqual([
    { repository, look: 12, title: "Adds a line", description: "Because." },
  ]);
  expect([title().value, description().value]).toEqual(["", ""]);
  expect(document.activeElement).toBe(title());
});

test("says so without a branch, and names a committer who is someone else", async () => {
  const committer = { name: "Sam Example", email: "sam@example.com" };
  await open(lookOf([changeOf("a", { staged: "added", unstaged: null })], {}, { branch: null, committer }));
  expect(textIn(commitButton())).toBe("Commit to no branch");
  expect(page()).toContain("You are on no branch.");
  expect(page()).toContain("committed by Sam Example <sam@example.com>");
});

test("a failed commit keeps the message, also when the view goes away and comes back", async () => {
  await open(STAGED);
  type(title(), "Kept");
  type(description(), "Also kept");
  const message = "A hook or Git stopped the commit.\nlint: 3 errors\n";
  backend.replies.git_commit = () => Promise.reject({ kind: "other", message });
  commitButton().click();
  await vi.waitFor(() => expect(alerts()).toContain("A hook or Git stopped the commit."));
  expect($("[aria-label='What Git and the hooks wrote']")?.textContent).toContain("lint: 3 errors");

  await close();
  show(`${repository}-other`);
  await vi.waitFor(() => expect(title()?.value).toBe(""));
  await close();
  show();
  await vi.waitFor(() => expect(title()?.value).toBe("Kept"));
  expect(description().value).toBe("Also kept");
});

test("a commit under way can be stopped, and outlives its view", async () => {
  await open(STAGED);
  const slow = later<unknown>();
  backend.replies.git_commit = () => slow.promise;
  type(title(), "Slow");
  commitButton().click();
  await settle();
  expect(statuses()).toContain("Committing…");
  expect(title().readOnly).toBe(true);
  expect(commitButton().disabled).toBe(true);
  expect(document.activeElement).toBe(title());

  await close();
  show();
  await vi.waitFor(() => expect(statuses()).toContain("Committing…"));
  expect(reasonFor(button("Stop"))).toContain("can leave files where it has moved them");
  button("Stop").focus();
  button("Stop").click();
  await vi.waitFor(() => expect(statuses()).toContain("Stopping…"));
  expect(backend.given("git_commit_stop")).toEqual([{ repository }]);
  slow.reject({ kind: "other", message: "It was stopped." });
  await vi.waitFor(() => expect(alerts()).toContain("It was stopped."));
  expect(title().value).toBe("Slow");
  // Stop has gone, so the focus moves on.
  await vi.waitFor(() => expect(document.activeElement).toBe(title()));
});

test("says when a hook changed the commit or left it empty", async () => {
  await open(STAGED);
  const note = "A hook unstaged everything, so this commit is empty.";
  backend.replies.git_commit = () => ({ commit: "0123456789abcdef", changed_by_hook: true, note });
  type(title(), "t");
  commitButton().click();
  await vi.waitFor(() => expect(statuses()).toContain(note));
  expect(statuses()).toContain("A hook changed what was staged");
});

const WITH_LAST: Look = { ...STAGED, number: 3, last: LAST };
/** A field of the amend form. */
const amendField = (name: string) =>
  all("label")
    .find((one) => textIn(one).startsWith(name))
    ?.querySelector<HTMLInputElement | HTMLTextAreaElement>("input, textarea") as HTMLInputElement;
const question = () => $("dialog");

/** Presses Enter on the button, as the keyboard does. */
function enter(label: string) {
  button(label).focus();
  press("Enter");
}

test("the last commit is amended by keyboard, after a yes", async () => {
  await open(WITH_LAST);
  expect(page()).toContain("Last commit: Add the parser c0ffee1234");
  enter("Amend");
  await vi.waitFor(() => expect(document.activeElement).toBe(amendField("New title")));
  expect(amendField("New title").value).toBe(LAST.title);
  expect(amendField("New description").value).toBe(LAST.description);
  // Said before the click.
  expect(reasonFor(button("Amend commit"))).toContain("1 file staged: amending adds what is staged to the commit.");

  type(amendField("New title"), "A better title");
  enter("Amend commit");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  expect(textIn(question())).toContain("Replace the commit.");
  expect(textIn(document.activeElement)).toBe("Cancel");
  const asked = { repository, look: 3, title: "A better title", description: LAST.description };
  expect(backend.given("git_amend_ask")).toEqual([asked]);
  expect(backend.given("git_amend")).toEqual([]);

  enter("Yes, amend");
  await vi.waitFor(() => expect(statuses()).toContain("Amended: the last commit is now fedcba9876."));
  expect(backend.given("git_amend")).toEqual([{ ...asked, token: "amend-yes" }]);
  expect(amendField("New title")).toBeUndefined();
  expect([title().value, description().value]).toEqual(["", ""]);
});

test("Ctrl+Enter in the new message asks, and Cancel changes nothing", async () => {
  await open(WITH_LAST);
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  amendField("New description").focus();
  press("Enter", { ctrlKey: true });
  await vi.waitFor(() => expect(question()).not.toBeNull());
  enter("Cancel");
  expect(question()).toBeNull();
  expect(backend.given("git_amend")).toEqual([]);
  expect(amendField("New title").value).toBe(LAST.title);
  enter("Keep the commit");
  await vi.waitFor(() => expect(document.activeElement).toBe(button("Amend")));
  expect(amendField("New title")).toBeUndefined();
});

test("the last commit is undone by keyboard, and its message fills the empty box", async () => {
  await open(WITH_LAST);
  expect(reasonFor(button("Undo"))).toContain("leaves its changes staged");
  enter("Undo");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  expect(textIn(question())).toContain("Undo the commit.");
  expect(backend.given("git_undo")).toEqual([]);

  enter("Yes, undo");
  await vi.waitFor(() => expect(statuses()).toContain("Undid the commit “Add the parser”."));
  expect(backend.given("git_undo")).toEqual([{ repository, look: 3, token: "undo-yes" }]);
  expect([title().value, description().value]).toEqual([LAST.title, LAST.description]);
});

test.each([
  ["a title", "Mine", ""],
  ["a description", "", "Mine"],
])("an undo leaves a message with %s as typed", async (_, typedTitle, typedDescription) => {
  await open(WITH_LAST);
  type(title(), typedTitle);
  type(description(), typedDescription);
  enter("Undo");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  enter("Yes, undo");
  await vi.waitFor(() => expect(statuses()).toContain("Undid the commit"));
  expect([title().value, description().value]).toEqual([typedTitle, typedDescription]);
});

test("why Amend and Undo are off can be read", async () => {
  const off = "A remote already has the last commit (origin/topic).";
  await open({ ...STAGED, last: { ...LAST, off, amend_off: off } });
  expect(page()).toContain(off);
  expect(page()).not.toContain("Amend is off");
  for (const name of ["Amend", "Undo"]) {
    expect(button(name).disabled).toBe(true);
    expect(reasonFor(button(name))).toBe(off);
  }
});

test("says what Amend and Undo do, under the last commit", async () => {
  await open(WITH_LAST);
  const words =
    "Amend replaces it with a corrected commit. Undo removes it, keeps your files, and leaves its changes staged.";
  expect(reasonFor(button("Amend"))).toBe(words);
  expect(reasonFor(button("Undo"))).toBe(words);
});

test("the amend form says what goes in when nothing is staged", async () => {
  await open({ ...lookOf([changeOf("a.ts")]), last: LAST });
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  expect(reasonFor(button("Amend commit"))).toBe(
    "Nothing is staged, so only what you changed in the message goes in.",
  );
});

test("why the amend form's button is off is linked to its fields", async () => {
  await open(WITH_LAST);
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  type(amendField("New title"), "");
  for (const field of ["New title", "New description"]) {
    expect(reasonFor(amendField(field))).toBe("A commit needs a title.");
  }
});

test.each([
  ["an amend", ["Amend", "Amend commit", "Yes, amend"]],
  ["an undo", ["Undo", "Yes, undo"]],
])("after %s, the way back to the old commit is shown", async (_, presses) => {
  await open(WITH_LAST);
  for (const label of presses) {
    await vi.waitFor(() => expect(hasButton(label)).toBe(true));
    enter(label);
  }
  await vi.waitFor(() => expect(statuses()).toContain(LAST.way_back.replace("\n", " ")));
});

test("the way back stays when a later question is answered with Cancel", async () => {
  await open(WITH_LAST);
  for (const label of ["Amend", "Amend commit", "Yes, amend"]) {
    await vi.waitFor(() => expect(hasButton(label)).toBe(true));
    enter(label);
  }
  const wayBack = LAST.way_back.replace("\n", " ");
  await vi.waitFor(() => expect(statuses()).toContain(wayBack));

  await vi.waitFor(() => expect(button("Undo").disabled).toBe(false));
  enter("Undo");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  enter("Cancel");

  expect(statuses()).toContain(wayBack);
});

const lastSection = () => $("section[aria-label='Last commit']") as HTMLElement;
const commitSection = () => $("section[aria-label='Commit']") as HTMLElement;
const NOT_AMENDED = "The commit was not amended: a hook or Git stopped it.";

async function failAmend(command: "git_amend_ask" | "git_amend") {
  await open(WITH_LAST);
  backend.replies[command] = () => Promise.reject({ kind: "other", message: `${NOT_AMENDED}\nno-good` });
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  type(amendField("New title"), "Kept");
  enter("Amend commit");
  if (command === "git_amend") {
    await vi.waitFor(() => expect(question()).not.toBeNull());
    enter("Yes, amend");
  }
  await vi.waitFor(() => expect(alerts()).toContain(NOT_AMENDED));
}

test.each(["git_amend_ask", "git_amend"] as const)("a refusal of %s is told in the amend form", async (command) => {
  await failAmend(command);
  expect(textIn(lastSection())).toContain(NOT_AMENDED);
  expect(textIn(lastSection())).toContain("no-good");
  expect(textIn(commitSection())).not.toContain(NOT_AMENDED);
  expect(amendField("New title").value).toBe("Kept");
  enter("Keep the commit");
  await vi.waitFor(() => expect(amendField("New title")).toBeUndefined());
  expect(alerts()).toBe("");
});

/** Presses Amend commit, then Keep the commit before the question has come. */
async function keepWhileAsking() {
  await open(WITH_LAST);
  const slow = later<unknown>();
  backend.replies.git_amend_ask = () => slow.promise;
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  enter("Amend commit");
  enter("Keep the commit");
  await vi.waitFor(() => expect(amendField("New title")).toBeUndefined());
  return slow;
}

test.each([
  ["closed", []],
  ["closed and opened again", ["Amend"]],
])("no question comes for a form that was %s while it was fetched", async (_, presses) => {
  const slow = await keepWhileAsking();
  for (const label of presses) enter(label);
  slow.resolve({ description: "Replace the commit.", token: "amend-yes", lost: 0 });
  await new Promise((done) => setTimeout(done));
  expect(question()).toBeNull();
});

test("a refusal that comes after the form was closed is told in the commit box", async () => {
  const slow = await keepWhileAsking();
  slow.reject({ kind: "other", message: NOT_AMENDED });
  await vi.waitFor(() => expect(textIn(commitSection())).toContain(NOT_AMENDED));
});

test("a failed amend is still told when there is no last commit any more", async () => {
  await failAmend("git_amend");
  await close();
  backend.replies.git_changes_look = () => STAGED;
  show();
  await vi.waitFor(() => expect(textIn(commitSection())).toContain(NOT_AMENDED));
});

test("leaving the form focuses the section when Amend has gone off meanwhile", async () => {
  await open(WITH_LAST);
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  await close();
  backend.replies.git_changes_look = () => ({ ...WITH_LAST, last: { ...LAST, amend_off: "A conflict." } });
  show();
  await vi.waitFor(() => expect(page()).toContain("Amend is off: A conflict."));
  enter("Keep the commit");
  await vi.waitFor(() => expect(document.activeElement).toBe(lastSection()));
});

test("why Amend alone is off can be read before it is pressed, and Undo stays", async () => {
  const amend_off = "Amending needs Git 2.54 or newer.";
  await open({ ...STAGED, last: { ...LAST, amend_off } });
  expect(button("Amend").disabled).toBe(true);
  expect(reasonFor(button("Amend"))).toBe(`Amend is off: ${amend_off}`);
  expect(button("Undo").disabled).toBe(false);
});

test("a refused question is told, and nothing is asked", async () => {
  await open(WITH_LAST);
  const message = "The last commit or its branch has changed, so nothing was done.";
  backend.replies.git_undo_ask = () => Promise.reject({ kind: "other", message });
  enter("Undo");
  await vi.waitFor(() => expect(alerts()).toContain(message));
  expect(question()).toBeNull();
  // The page looked again.
  await vi.waitFor(() => expect(backend.given("git_changes_look").length).toBeGreaterThan(1));
});

test("an amend that fails or is stopped keeps the new message", async () => {
  await open(WITH_LAST);
  const slow = later<unknown>();
  backend.replies.git_amend = () => slow.promise;
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  type(amendField("New title"), "Kept");
  enter("Amend commit");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  enter("Yes, amend");
  await vi.waitFor(() => expect(statuses()).toContain("Amending…"));
  expect(button("Amend commit").disabled).toBe(true);
  expect(amendField("New title").readOnly).toBe(true);
  enter("Stop");
  await vi.waitFor(() => expect(statuses()).toContain("Stopping…"));
  slow.reject({ kind: "other", message: "It was stopped." });
  await vi.waitFor(() => expect(alerts()).toContain("It was stopped."));
  expect(amendField("New title").value).toBe("Kept");
});

test("an undo under way has no Stop", async () => {
  await open(WITH_LAST);
  const slow = later<unknown>();
  backend.replies.git_undo = () => slow.promise;
  enter("Undo");
  await vi.waitFor(() => expect(question()).not.toBeNull());
  enter("Yes, undo");
  await vi.waitFor(() => expect(statuses()).toContain("Undoing…"));
  expect(hasButton("Stop")).toBe(false);
  expect([button("Amend").disabled, button("Undo").disabled]).toEqual([true, true]);
  slow.resolve(null);
  await vi.waitFor(() => expect(statuses()).toContain("Undid the commit"));
});

test("a new message outlives its view, and says when the last commit is another", async () => {
  await open(WITH_LAST);
  enter("Amend");
  await vi.waitFor(() => expect(amendField("New title")).toBeDefined());
  type(amendField("New title"), "Half written");
  expect(statuses()).not.toContain("has changed since");

  await close();
  const other = { ...LAST, commit: "0123456789abcdef", title: "From a terminal" };
  backend.replies.git_changes_look = () => ({ ...WITH_LAST, last: other });
  show();
  await vi.waitFor(() => expect(statuses()).toContain("The last commit has changed since you began writing."));
  expect(amendField("New title").value).toBe("Half written");
});

const ASK = (description: string, token: string, files: { path: Name; never_in_git: boolean; goes: boolean }[]) => ({
  description,
  token,
  files,
  lines: 2,
});

test("a file is discarded from its menu after a question that names every file", async () => {
  backend = new ChangesBackend(lookOf([changeOf("a.ts"), changeOf("b.ts", { unstaged: "untracked" })]));
  backend.replies.git_changes_discard_ask = () =>
    ASK("Discard these changes?\nRook first puts a copy of each file, as it is now, in the Trash.\na.ts: the whole file goes\n2 not staged lines", "d1", [
      { path: named("a.ts"), never_in_git: false, goes: true },
      { path: named("b.ts"), never_in_git: true, goes: true },
    ]);
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));

  nameButton("a.ts").focus();
  press("F10", { shiftKey: true });
  await settle();
  expect(document.activeElement?.textContent).toContain("Discard changes…");
  // The menu is not the box that stages.
  expect(act("a.ts").querySelector(".menu")).toBeNull();
  press(" ");

  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  const dialog = $("dialog") as HTMLDialogElement;
  expect(dialog.textContent).toContain("a.ts");
  expect(dialog.textContent).toContain("b.ts");
  expect(dialog.textContent).toContain("never in Git");
  expect(dialog.textContent).toContain("Trash");
  expect(dialog.textContent).toContain("2 not staged lines");
  expect(dialog.textContent).toContain("Changed lines that go: 2.");
  expect(document.activeElement?.textContent).toBe("Cancel");

  // Enter never confirms it.
  button("Discard changes").focus();
  press("Enter");
  expect(backend.given("git_changes_discard").length).toBe(0);
  expect($("dialog")).not.toBeNull();

  backend.replies.git_changes_discard = () => ({
    files: [named("a.ts")],
    copies: [{ path: named("a.ts"), copy: named("a.ts") }],
  });
  press(" ");
  await vi.waitFor(() => expect(statuses()).toContain("The copies are in the Trash: a.ts"));
  expect(backend.given("git_changes_discard")).toEqual([
    { repository, target: { shown: null, file: named("a.ts").id, area: "unstaged", pick: { kind: "file" } }, token: "d1" },
  ]);
});

test("a part and marked lines are discarded from the diff", async () => {
  await openFile(textOf(["+1", "-2"]));

  button("Discard part 1…").focus();
  press(" ");
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  expect(backend.given("git_changes_discard_ask")[0]).toMatchObject({
    repository,
    target: { shown: 5, area: "unstaged", pick: { kind: "hunk", hunk: 0 } },
  });
  press("Escape");
  await vi.waitFor(() => expect($("dialog")).toBeNull());

  lines()[0]?.focus();
  press(" ");
  button("Discard 1 line…").focus();
  press(" ");
  await vi.waitFor(() => expect(backend.given("git_changes_discard_ask").length).toBe(2));
  expect(backend.given("git_changes_discard_ask")[1]).toMatchObject({ target: { area: "unstaged", pick: { kind: "lines" } } });
});

test("a discard asks again when the file changed while the question was open", async () => {
  backend = new ChangesBackend(lookOf([changeOf("a.ts")]));
  let asks = 0;
  backend.replies.git_changes_discard_ask = () => {
    asks++;
    return ASK(asks === 1 ? "Discard these changes?" : "Discard these changes now?", `t${asks}`, [
      { path: named("a.ts"), never_in_git: false, goes: true },
    ]);
  };
  backend.replies.git_changes_discard = () => Promise.reject({ kind: "ask_again", message: "changed" });
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));

  nameButton("a.ts").focus();
  press("F10", { shiftKey: true });
  await settle();
  button("Discard changes…").focus();
  press(" ");
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  button("Discard changes").focus();
  press(" ");

  await vi.waitFor(() => expect(backend.given("git_changes_discard_ask").length).toBe(2));
  expect($("dialog")?.textContent).toContain("Something has changed since you were asked");
  expect($("dialog")?.textContent).toContain("Discard these changes now?");
  expect(document.activeElement?.textContent).toBe("Cancel");
  expect(backend.given("git_changes_discard_ask")[1]).toMatchObject({ target: { shown: null, file: named("a.ts").id } });
});

test("a part that changed under its question is not asked about again", async () => {
  await openFile(textOf(["+1", "-2"]));
  backend.replies.git_changes_discard = () => Promise.reject({ kind: "ask_again", message: "It changed." });

  button("Discard part 1…").focus();
  press(" ");
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  button("Discard changes").focus();
  press(" ");

  // The same place may hold other lines now.
  await vi.waitFor(() => expect(alerts()).toContain("Nothing was discarded. It changed."));
  expect(alerts()).toContain("Choose the part or the lines again.");
  await settle();
  expect($("dialog")).toBeNull();
  expect(backend.given("git_changes_discard_ask").length).toBe(1);
});

test("a Trash that can't be used says that nothing was discarded", async () => {
  backend = new ChangesBackend(lookOf([changeOf("a.ts")]));
  backend.replies.git_changes_discard = () =>
    Promise.reject({ kind: "other", message: "Rook could not put a copy in the Trash, so nothing was changed." });
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));

  nameButton("a.ts").focus();
  press("F10", { shiftKey: true });
  await settle();
  button("Discard changes…").focus();
  press(" ");
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  button("Discard changes").focus();
  press(" ");
  await vi.waitFor(() => expect(alerts()).toContain("nothing was changed"));
  expect(statuses()).not.toContain("The copies are in the Trash");
});

test("Unstage all stands beside Stage all and unstages every staged file", async () => {
  const look = lookOf([changeOf("s.ts", { staged: "modified", unstaged: null }), changeOf("u.ts")]);
  backend = new ChangesBackend(look);
  backend.replies.git_changes_unstage_all = () => [];
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));

  expect(hasButton("Stage all")).toBe(true);
  expect(hasButton("Unstage all")).toBe(true);
  button("Unstage all").focus();
  press(" ");
  await vi.waitFor(() => expect(statuses()).toContain("Unstaged 1 file."));
  expect(backend.given("git_changes_unstage_all")).toEqual([{ repository, look: look.number, shown: null }]);
});

test("what a slow answer says of one stash is not shown under another", async () => {
  backend = new ChangesBackend(lookOf([changeOf("a.ts")]));
  backend.replies.git_stash_list = () => [
    { commit: "s1", title: "On topic: first", time: null },
    { commit: "s2", title: "On topic: second", time: null },
  ];
  const inside = (name: string) => ({
    changed: { entry: { id: name }, files: [{ path: named(name), from: null, kind: "modified", submodule: false }], total: 1 },
    new: null,
  });
  let answerFirst = () => {};
  backend.replies.git_stash_contents = (args) =>
    args.commit === "s2"
      ? inside("second.ts")
      : new Promise((resolve) => (answerFirst = () => resolve(inside("first.ts"))));
  show();
  await vi.waitFor(() => expect(hasButton("On topic: first")).toBe(true));

  button("On topic: first").focus();
  press(" ");
  button("On topic: second").focus();
  press(" ");
  await vi.waitFor(() => expect(hasButton("second.ts")).toBe(true));
  answerFirst();
  await settle();
  expect(hasButton("second.ts")).toBe(true);
  expect(hasButton("first.ts")).toBe(false);
});

test("changes are put aside under a name, and a stash is looked into, restored and deleted", async () => {
  const stash = { commit: "s1", title: "On topic: wip", time: null };
  backend = new ChangesBackend(lookOf([changeOf("a.ts")]));
  backend.replies.git_stash_list = () => [stash];
  backend.replies.git_stash_contents = () => ({
    changed: { entry: { id: "s1" }, files: [{ path: named("a.ts"), from: null, kind: "modified", submodule: false }], total: 1 },
    new: null,
  });
  backend.replies.git_stash_file = () => diffOf("a.ts", textOf(["+1"]));
  show();
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));
  await vi.waitFor(() => expect(hasButton("On topic: wip")).toBe(true));

  button("Put changes aside…").focus();
  press(" ");
  // The commit box has a text field too.
  const field = "[aria-label=Stashes] input";
  await vi.waitFor(() => expect(document.activeElement).toBe($(field)));
  type($<HTMLInputElement>(field)!, "before pull");
  backend.replies.git_stash_put_aside = () => ({
    stash: { commit: "s2", title: "On topic: before pull", time: 0 },
    copies: [{ path: named("a.ts"), copy: named("a.ts") }],
    private: [named("secret")],
    stayed: [],
    still_staged: null,
  });
  press("Enter");
  await vi.waitFor(() => expect(backend.given("git_stash_put_aside")).toEqual([{ repository, name: "before pull" }]));
  await vi.waitFor(() => expect(statuses()).toContain("Put the changes aside"));
  expect(statuses()).toContain("The stash can't give these back exactly");
  expect(statuses()).toContain("Only you could open these");

  button("On topic: wip").focus();
  press(" ");
  await vi.waitFor(() => expect(backend.given("git_stash_contents").length).toBe(1));
  await vi.waitFor(() => expect(hasButton("a.ts")).toBe(true));
  button("a.ts").focus();
  press(" ");
  await vi.waitFor(() => expect(backend.given("git_stash_file").length).toBe(1));

  backend.replies.git_stash_restore = () => ({ conflicts: [named("a.ts")], missing: [], staged_again: false });
  button("Restore stash").focus();
  press(" ");
  await vi.waitFor(() => expect(statuses()).toContain("The stash was kept"));
  expect(statuses()).toContain("Restoring caused conflicts in a.ts");

  backend.replies.git_stash_ask_delete = () => ({
    description: "Delete the stash On topic: wip? The changes in it are then gone.",
    token: "del-1",
    lost: 0,
  });
  button("Delete stash…").focus();
  press(" ");
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  expect(document.activeElement?.textContent).toBe("Cancel");
  button("Delete stash").focus();
  press("Enter");
  expect(backend.given("git_stash_delete").length).toBe(0);

  backend.replies.git_stash_delete = () => ({ commit: "s1", bring_back: "git stash store -m wip s1" });
  press(" ");
  await vi.waitFor(() => expect(statuses()).toContain("Deleted the stash"));
});

const LEFT = named("build/.rook-discard-0a");
const leftoverList = () => $("ul[aria-label='Files Rook left behind']");
const asked = () => backend.given("git_changes_leftovers").length;
const LEFT_BEHIND = "Rook thinks it left";

/** Opens a view whose backend answers the question for left files with `reply`. */
async function openWithLeftovers(reply: () => unknown, look = lookOf([changeOf("a.ts")])) {
  backend = new ChangesBackend(look);
  backend.replies.git_changes_leftovers = reply;
  show();
  await vi.waitFor(() => expect(asked()).toBe(1));
  await settle();
}

test("names every file a stopped Rook left, closed below the list, and offers no deleting", async () => {
  const other = named("\u202ex/.rook-write-1b");
  await openWithLeftovers(() => [LEFT, other]);
  const list = leftoverList() as HTMLElement;
  // One closed line with the count; the warning is in what opens.
  const details = list.closest("details") as HTMLDetailsElement;
  expect(details.open).toBe(false);
  expect(textIn(details.querySelector("summary") as Element)).toBe(
    "! Rook may have left 2 files behind. Look inside before you delete any.",
  );
  expect(textIn(details.querySelector("p") as Element)).toContain("look inside before you delete any");
  expect([...list.querySelectorAll("li")].map(textIn)).toEqual([LEFT.shown, "\\u{202e}x/.rook-write-1b"]);
  // Tab reaches it, so that it scrolls by keyboard.
  expect(list.tabIndex).toBe(0);
  expect(list.compareDocumentPosition($("[aria-label='Changed files']") as Node)).toBe(Node.DOCUMENT_POSITION_PRECEDING);
  expect(list.closest("section")?.querySelector("button")).toBeNull();
  // Said by one live region, without the list, so that it is not read out twice.
  const live = all("[role=status]").filter((one) => textIn(one).includes("may have left"));
  expect(live.map(textIn)).toEqual(["Rook may have left 2 files behind. Look inside before you delete any."]);
  expect(live[0]?.contains(list)).toBe(false);
});

test("speaks of one left file as one, and never calls it safe to delete", async () => {
  await openWithLeftovers(() => [LEFT]);
  expect(all("details p").map(textIn)).toContain(
    "Rook thinks it left this file behind, from a change that did not finish. It may be your old version of a file, so look inside before you delete it. A Rook run from another account or PC on this folder may still be writing it.",
  );
  expect(all("[role=status]").map(textIn)).toContain(
    "Rook may have left 1 file behind. Look inside before you delete it.",
  );
  expect(page()).not.toContain("safe");
});

test("says nothing about left files when there are none", async () => {
  await openWithLeftovers(() => []);
  expect(leftoverList()).toBeNull();
  expect(page()).not.toContain(LEFT_BEHIND);
});

test("asks for left files once, not again after a look or after staging twice", async () => {
  await openWithLeftovers(() => [LEFT], lookOf([changeOf("a.ts"), changeOf("b.ts")]));
  backend.replies.git_changes_file = ({ file }) => {
    const name = file === named("a.ts").id ? "a.ts" : "b.ts";
    return fileOf(5, diffOf(name, textOf(["+1"])));
  };
  await backend.tell(repository);
  await settle();
  act("a.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  await settle();
  act("b.ts").click();
  await vi.waitFor(() => expect(statuses()).toContain("Staged b.ts."));
  await settle();
  expect(asked()).toBe(1);
});

test("asks for left files again after a discard that failed", async () => {
  await openWithLeftovers(() => []);
  backend.replies.git_changes_discard = () => Promise.reject({ kind: "other", message: "It could not be put back." });
  backend.replies.git_changes_leftovers = () => [LEFT];
  nameButton("a.ts").focus();
  press("F10", { shiftKey: true });
  await settle();
  button("Discard changes…").click();
  await vi.waitFor(() => expect($("dialog")).not.toBeNull());
  button("Discard changes").click();
  await vi.waitFor(() => expect(leftoverList()).not.toBeNull());
  expect(asked()).toBe(2);
});

const PUT = { stash: { commit: "s", title: "wip", time: 0 }, copies: [], private: [], still_staged: null };

test.each([
  ["that went well asks no", () => ({ ...PUT, stayed: [] }), 1],
  ["that left a file asks", () => ({ ...PUT, stayed: ["a.ts: it stayed"] }), 2],
  ["that failed asks", () => Promise.reject({ kind: "other", message: "No." }), 2],
])("a put aside %s again for left files", async (_, reply, times) => {
  await openWithLeftovers(() => []);
  backend.replies.git_stash_put_aside = reply;
  button("Put changes aside…").click();
  await settle();
  const field = $<HTMLInputElement>("[aria-label=Stashes] input") as HTMLInputElement;
  type(field, "wip");
  field.focus();
  press("Enter");
  await vi.waitFor(() => expect(backend.given("git_stash_put_aside").length).toBe(1));
  await settle();
  await settle();
  expect(asked()).toBe(times);
});

test("after a failure the next look asks for left files again", async () => {
  await openWithLeftovers(() => Promise.reject({ kind: "other", message: "No." }));
  backend.replies.git_changes_leftovers = () => [LEFT];
  await backend.tell(repository);
  await vi.waitFor(() => expect(leftoverList()).not.toBeNull());
  expect(page()).not.toContain("can't look for files");
});

test("asks for left files again once a change by Rook has ended", async () => {
  await openWithLeftovers(() => null);
  expect(leftoverList()).toBeNull();
  expect(alerts()).toBe("");
  backend.replies.git_changes_leftovers = () => [LEFT];
  await backend.tell(repository);
  await vi.waitFor(() => expect(leftoverList()).not.toBeNull());
  expect(asked()).toBe(2);
});

test("says in one line that left files can't be looked for, and still shows the changes", async () => {
  await openWithLeftovers(() => Promise.reject({ kind: "other", message: "Git took\ntoo long" }));
  expect(page()).toContain("Rook can't look for files left by a stop: Git took\\u{a}too long");
  expect(row("a.ts")).toBeDefined();
});

test("a late answer about left files is not shown for another repository", async () => {
  const slow = later<Name[]>();
  await openWithLeftovers(() => slow.promise);
  await close();
  backend.replies.git_changes_leftovers = () => [];
  show(`${repository}-other`);
  await vi.waitFor(() => expect($("h1")).not.toBeNull());
  slow.resolve([LEFT]);
  await settle();
  expect(page()).not.toContain(LEFT_BEHIND);
});

test("an action during the first question for left files waits, and then works", async () => {
  const slow = later<Name[]>();
  backend = new ChangesBackend(lookOf([changeOf("a.ts")]));
  backend.replies.git_changes_leftovers = () => slow.promise;
  backend.replies.git_changes_file = () => fileOf(5, diffOf("a.ts", textOf(["+1"])));
  show();
  await vi.waitFor(() => expect(asked()).toBe(1));
  act("a.ts").click();
  await settle();
  // The backend would refuse it now, because the asking holds the repository.
  expect(backend.given("git_changes_stage")).toEqual([]);
  slow.resolve([]);
  await vi.waitFor(() => expect(statuses()).toContain("Staged a.ts."));
  expect(backend.given("git_changes_stage").length).toBe(1);
  expect(alerts()).toBe("");
});
