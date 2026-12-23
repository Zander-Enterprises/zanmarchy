// Tests for the History view: long histories page by page, what is not pushed,
// merges, use by keyboard, late answers, and strangers' text as only text.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { display } from "../changes/changes.svelte";
import { named, textOf } from "../changes/fixtures/backend";
import type { CommittedDiff } from "../changes/protocol";
import { GitBackend, MOONSEED, PEBBLE, screenOf } from "../frame/fixtures/backend";
import GitView from "../frame/GitView.svelte";
import type { Host } from "../frame/protocol";
import { commitOf, commitsFrom, committedDiffOf, fileOf, HistoryBackend, historyOf, openedOf } from "./fixtures/backend";
import HistoryView from "./HistoryView.svelte";
import type { Commit, CommitsPage, ListedCommit, Look } from "./protocol";
import { bodyOf, marksOf, pushedWords, timeOf } from "./words";

const REPOSITORY = "repository";

let shown: ReturnType<typeof mount> | undefined;
let backend: HistoryBackend;

beforeEach(() => {
  display.isSplit = false;
});

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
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
const statuses = () => all("[role=status]").map(textIn).join(" ");
const button = (label: string) => {
  const found = all("button").find((one) => textIn(one).startsWith(label));
  if (!found) throw new Error(`no button "${label}" in ${page()}`);
  return found;
};
const list = () => $("ul[aria-label^=Commits]") as HTMLElement;
const row = (key: string) => (all("[data-row]").find((one) => one.dataset.row === key) ?? null) as HTMLElement;
const focused = () => (document.activeElement as HTMLElement | null)?.dataset.row;

/** Rook may push Moonseed to Forgejo, but not to GitHub. */
async function open(look: Look, host: Host = "forgejo") {
  backend = new HistoryBackend(look);
  const props = { id: REPOSITORY, name: "Moonseed", host, frame: { find: () => MOONSEED } as never };
  shown = mount(HistoryView, { target: document.body, props });
  await vi.waitFor(() => expect($("h1")).not.toBeNull());
}

/** A click as the owner makes it, which also moves the focus. */
async function click(control: HTMLElement) {
  control.focus();
  control.click();
  await settle();
}

async function press(key: string) {
  document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  await settle();
}

/** Scrolls the commits so that `below` pixels are left under what is seen. */
async function scrollTo(below: number) {
  const sizes = { scrollHeight: 4000, clientHeight: 400, scrollTop: 3600 - below };
  for (const [name, value] of Object.entries(sizes)) {
    Object.defineProperty(list(), name, { value, configurable: true, writable: true });
  }
  list().dispatchEvent(new Event("scroll"));
  await settle();
}

/** A look with these commits, of which each one opens. */
async function openWith(...commits: Commit[]) {
  await open(historyOf(commits.map(({ entry }) => ({ ...entry, not_pushed: false }))));
  backend.replies.git_history_commit = ({ commit }) => commits.find(({ entry }) => entry.id === commit);
}

test("a long history comes page by page, only as far as it is scrolled", async () => {
  await open(historyOf(commitsFrom("commit", 0, 100), { more: true }));
  backend.replies.git_history_page = ({ after }) => ({ commits: commitsFrom("commit", after as number, 100), more: true });
  expect(list().children.length).toBe(100);
  expect(statuses()).toContain("The newest 100 commits are listed, and there are older ones.");
  await scrollTo(3000);
  expect(backend.given("git_history_page")).toEqual([]);

  // Many scroll events on the way ask once.
  const answer = later<CommitsPage>();
  backend.replies.git_history_page = () => answer.promise;
  await scrollTo(300);
  await scrollTo(200);
  await scrollTo(0);
  expect(backend.given("git_history_page")).toEqual([
    { repository: REPOSITORY, host: "forgejo", look: 1, after: 100 },
  ]);
  answer.resolve({ commits: commitsFrom("commit", 100, 100), more: false });
  await settle();
  expect(list().children.length).toBe(200);
  expect(statuses()).toContain("200 commits, and that is all.");
  await scrollTo(0);
  expect(backend.given("git_history_page").length).toBe(1);
});

test("a page that fails is not asked for again by scrolling, but by the button", async () => {
  await open(historyOf(commitsFrom("commit", 0, 3), { more: true }));
  backend.replies.git_history_page = () => Promise.reject({ kind: "other", message: "Git took too long" });
  await scrollTo(0);
  expect(page()).toContain("Older commits can't be read");
  expect(page()).toContain("Git took too long");
  await scrollTo(0);
  expect(backend.given("git_history_page").length).toBe(1);
  backend.replies.git_history_page = () => ({ commits: commitsFrom("commit", 3, 1), more: false });
  await click(button("Try again"));
  expect(list().children.length).toBe(4);
  expect(focused()).toBe("id-commit 3");
});

test("each commit says who made it, what is on it and whether it is pushed, in words", async () => {
  const marks = [
    { kind: "head" as const },
    { kind: "local" as const, name: named("topic") },
    { kind: "remote" as const, name: named("origin/topic") },
    { kind: "tag" as const, name: named("v1") },
  ];
  const mine = commitOf("mine", { not_pushed: true, marks });
  const merged = commitOf("merged", { parents: ["a", "b"] });
  await open(historyOf([mine, merged, commitOf("", { id: "untitled", time: null })]));
  expect(textIn(row("id-mine"))).toContain("Not pushed · Robin Example, ");
  expect(textIn(row("id-mine"))).toContain(timeOf(mine.time));
  expect(textIn(row("id-mine"))).toContain("you are here, branch topic, server's branch origin/topic, tag v1");
  expect(row("id-mine").querySelector("path")).not.toBeNull();
  expect(textIn(row("id-merged"))).toContain("Merge: combines two branches");
  expect(textIn(row("id-merged"))).not.toContain("Not pushed");
  expect(row("id-merged").querySelector("path")).toBeNull();
  expect(textIn(row("untitled"))).toContain("(no title)");
  expect(textIn(row("untitled"))).toContain("no date that can be read");
  expect(page()).toContain("1 commit is not pushed to Forgejo yet. Compared with all branches on Forgejo");
});

test("for a host Rook may not push to, no word suggests a push", async () => {
  const mine = commitOf("mine", { not_pushed: true });
  await open(historyOf([mine]), "github");
  backend.replies.git_history_commit = () => openedOf(mine, []);
  await click(row("id-mine"));
  expect(page()).toContain("1 commit is not on GitHub yet.");
  expect(textIn(row("id-mine"))).toContain("Not on GitHub · Robin Example");
  expect(page()).toContain("This commit is not on GitHub yet.");
  expect(page()).toContain("as of the last fetch.");
  expect(page()).not.toMatch(/push/i);
});

test("says what the commits are compared with, and when Rook can't tell", () => {
  const words = (not_pushed: Look["not_pushed"], more: Partial<Look> = {}) =>
    pushedWords(historyOf([], { not_pushed, ...more }), { name: "Forgejo", canPush: true });
  const compared = "Compared with all branches on Forgejo that Rook knows, as of the last fetch or push.";
  const unseen = { against: { kind: "branches" as const, has_this: false }, count: 2, more: false };
  const missing = "2 commits are not pushed to Forgejo yet.";
  expect(words(unseen)).toBe(`${missing} Rook has seen no branch topic on Forgejo. ${compared}`);
  expect(words(unseen, { branch: null })).toBe(`${missing} ${compared}`);
  const against = { kind: "branches" as const, has_this: true };
  expect(words({ against, count: 0, more: false })).toBe(
    `As far as Rook knows, every commit here is on Forgejo. ${compared}`,
  );
  expect(words({ against, count: 10_000, more: true })).toContain("More than 10,000 commits");
  const unknown = words({ against: { kind: "nothing", why: "This copy has no remote." }, count: 0, more: false });
  expect(unknown).toBe("Rook can't tell which commits are on Forgejo. This copy has no remote.");
  expect(words(null)).toBe("");
});

test("a date no calendar has does not break the list", () => {
  expect(timeOf(null)).toBe("no date that can be read");
  expect(timeOf(1e18)).toBe("no date that can be read");
  expect(timeOf(1_700_000_000)).toContain("2023");
});

test("a merge says so and lists what it changed, and its files show their lines", async () => {
  const merge = commitOf("merge", { parents: ["a", "b"] });
  const files = [fileOf("side.ts", { kind: "added" }), fileOf("new.ts", { kind: "renamed", from: named("old.ts") })];
  const message = "merge\n\nWhy it was merged.\n";
  await openWith(openedOf(merge, files, { message, committer: { name: "Sam", email: "sam@example.com" } }));
  await click(row("id-merge"));
  expect($("h2")?.textContent).toBe("merge");
  expect(page()).toContain("This commit combines two branches. Below is what the merge changed");
  expect(textIn($("[aria-label=Message]"))).toBe("Why it was merged.");
  expect(page()).toContain("Written by Robin Example <robin@example.com>");
  expect(page()).toContain("Put into the history by Sam <sam@example.com>");
  expect(page()).toContain("2 files changed");
  expect(textIn(row("file-side.ts"))).toBe("side.ts new");
  expect(textIn(row("file-new.ts"))).toBe("new.ts renamed from old.ts");
  expect(statuses()).toContain("merge is open below the list.");

  backend.replies.git_history_diff = () => committedDiffOf("side.ts", textOf([" same", "-old", "+now"]));
  await click(row("file-side.ts"));
  expect(backend.given("git_history_diff")).toEqual([
    { repository: REPOSITORY, host: "forgejo", commit: "id-merge", file: "file-side.ts" },
  ]);
  expect($("h3")?.textContent).toBe("side.ts");
  expect(all("code").map(textIn)).toEqual(expect.arrayContaining(["same", "old", "now"]));
  // Only to read: no line can be marked, and nothing can be staged or undone.
  expect($("[data-line]")).toBeNull();
  expect(page()).not.toMatch(/Stage|Revert|Undo|Amend/);
});

test.each([
  ["the first commit", { parents: [] }, "This is the first commit, so every file in it is new."],
  ["where a shallow copy ends", { is_cut_off: true }, "This copy of the repository is shallow"],
  ["a commit without changes", {}, "This commit changed no files."],
])("%s says what its list of files is", async (_, more, words) => {
  await openWith(openedOf(commitOf("one", more), []));
  await click(row("id-one"));
  expect(page()).toContain(words);
});

test("a title that Git cut or changed leaves the whole message", () => {
  const message = "A title\non two lines\n\nThe rest\n\nin parts";
  expect(bodyOf(openedOf(commitOf("A title on two lines"), [], { message }))).toBe("The rest\n\nin parts");
  expect(bodyOf(openedOf(commitOf("A title on"), [], { message }))).toBe(message);
});

test("many files are shown in parts, and a cut list says how many there are", async () => {
  const files = Array.from({ length: 250 }, (_, at) => fileOf(`f${at}`));
  await openWith(openedOf(commitOf("big"), files, { total: 12_000 }));
  await click(row("id-big"));
  expect(page()).toContain("12,000 files changed, and only the first 250 are listed");
  expect(row("file-f200")).toBeNull();
  await click(button("Show more files (50 more)"));
  expect(focused()).toBe("file-f200");
  expect(row("file-f249")).not.toBeNull();
});

test("a long diff is shown in parts, and a file without a change says so", async () => {
  await openWith(openedOf(commitOf("one"), [fileOf("long.ts"), fileOf("same.ts")]));
  await click(row("id-one"));
  const texts = Array.from({ length: 700 }, (_, at) => `+text ${at}`);
  backend.replies.git_history_diff = ({ file }) =>
    file === "file-long.ts" ? committedDiffOf("long.ts", textOf(texts)) : null;
  await click(row("file-long.ts"));
  expect(page()).toContain("text 499");
  expect(page()).not.toContain("text 500");
  await click(button("Show more lines (200 more)"));
  expect(page()).toContain("text 699");
  // The button is gone, and the lines can be scrolled by keyboard.
  expect(document.activeElement?.getAttribute("aria-label")).toBe("What changed in long.ts");
  await click(row("file-same.ts"));
  expect(page()).toContain("There is nothing to show for this file.");
});

test.each([
  ["size", { content: { kind: "binary", old: 10, new: 20 } }, "Size before: 10 bytes. Size after: 20 bytes."],
  ["submodule", { content: { kind: "submodule", old: null, new: "a".repeat(40) } }, "none before, aaaaaaaaaa after."],
  ["program", { new_mode: "100755" }, "This commit let the file be run as a program."],
  ["no program", { old_mode: "100755" }, "This commit stopped the file from being run as a program."],
] as [string, Partial<CommittedDiff>, string][])("a file of an old commit is not told as it is now: %s", async (_, more, words) => {
  await openWith(openedOf(commitOf("one"), [fileOf("a")]));
  backend.replies.git_history_diff = () => ({ ...committedDiffOf("a", textOf([])), ...more });
  await click(row("id-one"));
  await click(row("file-a"));
  expect(page()).toContain(words);
  expect(page()).not.toMatch(/\bnow\b/);
});

test("a long message scrolls by keyboard, and a button leads back to the chosen commit", async () => {
  const [one, two] = [commitOf("one"), commitOf("two")];
  await open(historyOf([one, two]));
  backend.replies.git_history_commit = () => openedOf(two, [], { message: `two\n\n${"line\n".repeat(500)}` });
  await click(row("id-two"));
  expect($("[aria-label=Message]")?.tabIndex).toBe(0);
  row("id-one").focus();
  await click(button("Back to the commits"));
  expect(focused()).toBe("id-two");

  // The list has begun again without it.
  const grown = historyOf([commitOf("new"), one], { number: 2, more: true });
  backend.replies.git_history_look = () => grown;
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-new")).not.toBeNull());
  await click(button("Back to the commits"));
  expect(focused()).toBe("id-new");
});

test("list and detail work by keyboard, each list as one stop for Tab", async () => {
  await open(historyOf(commitsFrom("commit", 0, 3), { more: true }));
  backend.replies.git_history_commit = () => openedOf(commitOf("commit 1"), [fileOf("a"), fileOf("b")]);
  const stops = () => [...list().querySelectorAll<HTMLElement>("[tabindex='0']")].map((one) => one.dataset.row);
  expect(stops()).toEqual(["id-commit 0"]);
  row("id-commit 0").focus();
  await press("ArrowUp");
  expect(focused()).toBe("id-commit 0");
  await press("ArrowDown");
  expect(focused()).toBe("id-commit 1");
  expect(stops()).toEqual(["id-commit 1"]);
  // Moving opens nothing.
  expect(backend.given("git_history_commit")).toEqual([]);
  await click(row("id-commit 1"));
  expect(focused()).toBe("id-commit 1");
  expect(row("id-commit 1").getAttribute("aria-current")).toBe("true");
  row("file-a").focus();
  await press("End");
  expect(focused()).toBe("file-b");

  // Down on the last commit loads the next page and goes on in it.
  backend.replies.git_history_page = () => ({ commits: commitsFrom("commit", 3, 2), more: false });
  row("id-commit 1").focus();
  await press("End");
  expect(focused()).toBe("id-commit 2");
  await press("ArrowDown");
  await vi.waitFor(() => expect(focused()).toBe("id-commit 3"));
  await press("Home");
  expect(focused()).toBe("id-commit 0");
});

test("choosing a commit or file brings what opens below its list into view", async () => {
  const seen: (string | null)[] = [];
  vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(function (this: Element) {
    // By then it is open.
    seen.push(this.getAttribute("aria-label"), textIn($("h3") ?? $("h2")));
  });
  const answer = later<Commit>();
  await open(historyOf([commitOf("one"), commitOf("two")], { more: true }));
  backend.replies.git_history_commit = () => answer.promise;
  await click(row("id-one"));
  expect(seen).toEqual([]);
  answer.resolve(openedOf(commitOf("one"), [fileOf("a.ts")]));
  await settle();
  const commits = "Commits; the arrow keys move between them";
  expect(seen).toEqual([commits, "one"]);
  backend.replies.git_history_diff = () => committedDiffOf("a.ts", textOf(["+new"]));
  await click(row("file-a.ts"));
  expect(seen.slice(2)).toEqual(["Files of this commit; the arrow keys move between them", "a.ts"]);

  // Not when the owner has gone on meanwhile.
  const late = later<Commit>();
  backend.replies.git_history_commit = () => late.promise;
  await click(row("id-two"));
  button("Show").focus();
  late.resolve(openedOf(commitOf("two"), []));
  await settle();
  expect(seen.length).toBe(4);
});

test("the rest of a double click and Enter held down do nothing, because the lists move", async () => {
  const files = Array.from({ length: 250 }, (_, at) => fileOf(`f${at}`));
  await open(historyOf([commitOf("a"), commitOf("b")], { more: true }));
  backend.replies.git_history_commit = ({ commit }) => openedOf(commitOf(String(commit).slice(3)), files);
  await click(row("id-a"));
  for (const other of ["id-b", "file-f1"]) {
    row(other).dispatchEvent(new MouseEvent("click", { detail: 2, bubbles: true, cancelable: true }));
    await settle();
  }
  expect($("h2")?.textContent).toBe("a");
  expect($("h3")).toBeNull();
  for (const label of ["Show older commits", "Show more files"]) {
    const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
    button(label).dispatchEvent(held);
    expect(held.defaultPrevented, label).toBe(true);
  }
});

test("Show older commits never loses the focus, and takes it from nothing else", async () => {
  await open(historyOf(commitsFrom("commit", 0, 3), { more: true }));
  backend.replies.git_history_page = () => Promise.reject({ kind: "other", message: "Git took too long" });
  await click(button("Show older commits"));
  expect(page()).toContain("Git took too long");
  expect(focused()).toBe("id-commit 0");

  // The owner goes on while the page is on its way.
  const slow = later<CommitsPage>();
  backend.replies.git_history_page = () => slow.promise;
  await click(button("Try again"));
  row("id-commit 1").focus();
  slow.resolve({ commits: commitsFrom("commit", 3, 3), more: true });
  await settle();
  expect(list().children.length).toBe(6);
  expect(focused()).toBe("id-commit 1");

  // Scrolling loads a page, which takes the button away.
  backend.replies.git_history_page = () => new Promise(() => {});
  button("Show older commits").focus();
  await scrollTo(0);
  expect(focused()).toBe("id-commit 1");
});

test("a new look that replaces the list while older commits load gets the focus", async () => {
  await open(historyOf(commitsFrom("commit", 0, 6), { more: true }));
  const late = later<CommitsPage>();
  backend.replies.git_history_page = () => late.promise;
  await click(button("Show older commits"));
  backend.replies.git_history_look = () => historyOf(commitsFrom("other", 0, 9), { number: 2 });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-other 0")).not.toBeNull());
  late.resolve({ commits: commitsFrom("commit", 6, 3), more: false });
  await settle();
  expect(focused()).toBe("id-other 0");
});

test("strangers' text is only text, with hidden characters made visible", async () => {
  const evil = "<img src=x onerror=alert(1)>\u202egnp.exe\u001b[31m";
  const seen = "<img src=x onerror=alert(1)>\\u{202e}gnp.exe\\u{1b}[31m";
  const commit = commitOf(evil, {
    id: "evil",
    author: { name: evil, email: evil },
    marks: [
      { kind: "local", name: named(evil) },
      { kind: "tag", name: named(evil) },
    ],
  });
  const files = [fileOf(evil)];
  await open(historyOf([commit], { branch: named(evil) }));
  backend.replies.git_history_commit = () => openedOf(commit, files, { message: `${evil}\n\n${evil}` });
  backend.replies.git_history_diff = () => committedDiffOf(evil, textOf([`+${evil}`]));
  await click(row("evil"));
  await click(row(`file-${evil}`));
  expect($("img")).toBeNull();
  expect(document.body.textContent).not.toMatch(/[\u202e\u001b]/);
  expect(all("[aria-label]").map((one) => one.ariaLabel).join()).not.toMatch(/[\u202e\u001b]/);
  for (const place of ["h2", "h3", "[aria-label=Message]"]) expect($(place)?.textContent).toBe(seen);
  expect(marksOf(commit)).toBe(`branch ${seen}, tag ${seen}`);
});

test("a commit with very many branches names only some", () => {
  const marks = Array.from({ length: 13 }, (_, at) => ({ kind: "tag" as const, name: named(`v${at}`) }));
  expect(marksOf(commitOf("one", { marks }))).toMatch(/tag v9, and 3 more$/);
});

test("a repository without commits has its own text", async () => {
  await open(historyOf([], { not_pushed: null }));
  expect($("h1")?.textContent).toBe("No commits yet");
  expect($("ul")).toBeNull();
  // The first commit was made elsewhere.
  backend.replies.git_history_look = () => historyOf([commitOf("first")], { number: 2 });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("History"));
  expect(row("id-first")).not.toBeNull();
});

test("the identifier is copied, or marked to be copied by hand", async () => {
  await openWith(openedOf(commitOf("one"), []));
  await click(row("id-one"));
  const write = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await click(button("Copy identifier"));
  expect(write).toHaveBeenCalledWith("id-one");
  expect(statuses()).toContain("Copied the identifier id-one.");
  write.mockRejectedValue(new Error("not allowed"));
  await click(button("Copy identifier"));
  expect(statuses()).not.toContain("Copied");
  expect(statuses()).toContain("press Ctrl+C to copy it");
  expect(getSelection()?.toString()).toBe("id-one");
});

test("a late commit or file never shows under another one", async () => {
  const answers = { "id-a": later<Commit>(), "id-b": later<Commit>() };
  await open(historyOf([commitOf("a"), commitOf("b")]));
  backend.replies.git_history_commit = ({ commit }) => answers[commit as keyof typeof answers].promise;
  await click(row("id-a"));
  await click(row("id-b"));
  expect($("h2")?.textContent).toBe("b");
  answers["id-a"].resolve(openedOf(commitOf("a"), [fileOf("only-in-a")]));
  await settle();
  expect(page()).not.toContain("only-in-a");
  expect(page()).toContain("Reading the commit…");
  answers["id-b"].resolve(openedOf(commitOf("b"), [fileOf("shared"), fileOf("other")]));
  await vi.waitFor(() => expect(row("file-shared")).not.toBeNull());

  const diffs = { "file-shared": later<CommittedDiff>(), "file-other": later<CommittedDiff>() };
  backend.replies.git_history_diff = ({ file }) => diffs[file as keyof typeof diffs].promise;
  await click(row("file-shared"));
  await click(row("file-other"));
  diffs["file-shared"].resolve(committedDiffOf("shared", textOf(["+from shared"])));
  await settle();
  expect(page()).not.toContain("from shared");
  diffs["file-other"].resolve(committedDiffOf("other", textOf(["+from other"])));
  await vi.waitFor(() => expect(page()).toContain("from other"));
});

test("the same file of another commit is another diff", async () => {
  await openWith(openedOf(commitOf("a"), [fileOf("shared")]), openedOf(commitOf("b"), [fileOf("shared")]));
  const late = later<CommittedDiff>();
  backend.replies.git_history_diff = () => late.promise;
  await click(row("id-a"));
  await click(row("file-shared"));
  await click(row("id-b"));
  backend.replies.git_history_diff = () => committedDiffOf("shared", textOf(["+of b"]));
  await click(row("file-shared"));
  late.resolve(committedDiffOf("shared", textOf(["+of a"])));
  await vi.waitFor(() => expect(page()).toContain("of b"));
  expect(page()).not.toContain("of a");
});

test("a page of an older look is dropped when the branch has changed meanwhile", async () => {
  await open(historyOf(commitsFrom("topic", 0, 3), { more: true }));
  const late = later<CommitsPage>();
  backend.replies.git_history_page = () => late.promise;
  await scrollTo(0);
  backend.replies.git_history_look = () => historyOf([commitOf("main 0")], { number: 2, branch: named("main") });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-main 0")).not.toBeNull());
  late.resolve({ commits: commitsFrom("topic", 3, 3), more: true });
  await settle();
  expect(list().children.length).toBe(1);
  expect(page()).not.toContain("topic 3");
  expect(statuses()).toContain("You are on the branch main now, and this is its history.");
});

test("a look that finds nothing new leaves the list, and a new one begins it again", async () => {
  const commits = commitsFrom("commit", 0, 3);
  await open(historyOf(commits, { more: true }));
  backend.replies.git_history_page = () => ({ commits: commitsFrom("commit", 3, 3), more: false });
  backend.replies.git_history_commit = ({ commit }) => openedOf(commitOf(String(commit).slice(3)), []);
  await scrollTo(0);
  await click(row("id-commit 5"));
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(backend.given("git_changes_refresh")).toEqual([{ repository: REPOSITORY }]);
  await backend.tell(REPOSITORY);
  await settle();
  expect(backend.given("git_history_look").length).toBe(2);
  expect(list().children.length).toBe(6);

  // One commit more: all that was there is still part of it.
  const grown: ListedCommit[] = [commitOf("new"), ...commits];
  backend.replies.git_history_look = () => historyOf(grown, { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-new")).not.toBeNull());
  expect(list().children.length).toBe(4);
  expect($("h2")?.textContent).toBe("commit 5");
  expect(statuses()).toContain("The history has changed");
  // Its row is gone, so the focus went to the list.
  await vi.waitFor(() => expect(focused()).toBe("id-new"));

  // Another history: the commit may not be part of it.
  backend.replies.git_history_look = () => historyOf([commitOf("else")], { number: 3 });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect($("h2")).toBeNull());
  expect(statuses()).toContain("commit 5 is closed");
});

test("another history starts at the top of the list, but more rows and new marks don't move it", async () => {
  const commits = commitsFrom("commit", 0, 3);
  await open(historyOf(commits, { more: true }));
  backend.replies.git_history_page = () => ({ commits: commitsFrom("commit", 3, 3), more: false });
  await scrollTo(0);
  expect(list().children.length).toBe(6);
  expect(list().scrollTop).toBe(3600);
  const marked = commits.map((commit) => ({ ...commit, not_pushed: true }));
  backend.replies.git_history_look = () => historyOf(marked, { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(textIn(list())).toContain("Not pushed"));
  expect(list().scrollTop).toBe(3600);

  // A new commit on the branch.
  const grown = [commitOf("new"), ...commits];
  backend.replies.git_history_look = () => historyOf(grown, { number: 3 });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-new")).not.toBeNull());
  expect(list().scrollTop).toBe(0);

  // Another branch, at the same commit.
  await scrollTo(0);
  backend.replies.git_history_look = () => historyOf(grown, { number: 4, branch: named("main") });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(list().scrollTop).toBe(0));
});

test("with a changed history the focus in the list goes to the first row, and focus elsewhere stays", async () => {
  const commits = commitsFrom("commit", 0, 3);
  await open(historyOf(commits, { more: true }));
  row("id-commit 1").focus();
  // The same commits, so the focused row stays in the list.
  backend.replies.git_history_look = () => historyOf(commits, { number: 2, more: true, branch: named("main") });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(focused()).toBe("id-commit 0"));

  button("Show older commits").focus();
  backend.replies.git_history_look = () => historyOf([commitOf("new"), ...commits], { number: 3, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-new")).not.toBeNull());
  await settle();
  expect(document.activeElement).toBe(button("Show older commits"));
});

test("when the row with the focus leaves the list, the focus goes to the first row", async () => {
  const commits = commitsFrom("commit", 0, 3);
  await open(historyOf(commits, { more: true }));
  row("id-commit 0").focus();
  // The newest commit was amended in another program.
  const amended = [commitOf("amended"), ...commits.slice(1)];
  backend.replies.git_history_look = () => historyOf(amended, { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-amended")).not.toBeNull());
  await vi.waitFor(() => expect(focused()).toBe("id-amended"));
  expect(row("id-commit 0")).toBeNull();
});

test("the open commit says that it is not pushed, also when the list no longer has it", async () => {
  const commits = commitsFrom("commit", 0, 2).map((commit) => ({ ...commit, not_pushed: true }));
  const older = commitOf("older", { not_pushed: true });
  await open(historyOf(commits, { more: true }));
  backend.replies.git_history_page = () => ({ commits: [older], more: false });
  backend.replies.git_history_commit = () => openedOf(older, [fileOf("a")]);
  await scrollTo(0);
  await click(row("id-older"));
  expect(page()).toContain("This commit is not pushed to Forgejo yet.");
  await click(row("file-a"));

  backend.replies.git_history_look = () => historyOf([commitOf("new"), ...commits], { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(row("id-new")).not.toBeNull());
  await settle();
  expect(row("id-older")).toBeNull();
  expect(page()).toContain("This commit is not pushed to Forgejo yet.");

  // After a push, and the open file stays.
  backend.replies.git_history_commit = () => openedOf({ ...older, not_pushed: false }, [fileOf("a")]);
  const pushed = commits.map((commit) => ({ ...commit, not_pushed: false }));
  backend.replies.git_history_look = () => historyOf([commitOf("new"), ...pushed], { number: 3, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(page()).not.toContain("This commit is not pushed"));
  expect($("h3")?.textContent).toBe("a");
});

test("when only marks have changed, the loaded pages stay and are marked anew", async () => {
  const listed = (not_pushed: boolean) => commitsFrom("commit", 0, 9).map((commit) => ({ ...commit, not_pushed }));
  const pages = (commits: ListedCommit[]) => {
    backend.replies.git_history_page = ({ after }) => {
      const at = after as number;
      return { commits: commits.slice(at, at + 3), more: at + 3 < commits.length };
    };
  };
  await open(historyOf(listed(true).slice(0, 3), { more: true }));
  pages(listed(true));
  await scrollTo(0);
  row("id-commit 5").focus();
  const before = row("id-commit 5");

  pages(listed(false));
  backend.replies.git_history_look = () => historyOf(listed(false).slice(0, 3), { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(page()).toContain("every commit here is on Forgejo."));
  expect(list().children.length).toBe(6);
  expect(textIn(list())).not.toContain("Not pushed");
  expect(document.activeElement).toBe(before);
  expect(statuses()).not.toContain("changed");
  expect(backend.given("git_history_page")[1]).toMatchObject({ look: 2, after: 3 });
  expect(button("Show older commits")).toBeDefined();
});

test("a view that is gone reads no more pages", async () => {
  await open(historyOf(commitsFrom("commit", 0, 3), { more: true }));
  backend.replies.git_history_page = ({ after }) => ({ commits: commitsFrom("commit", after as number, 3), more: true });
  await scrollTo(0);
  await scrollTo(0);
  expect(list().children.length).toBe(9);
  const slow = later<CommitsPage>();
  backend.replies.git_history_page = () => slow.promise;
  backend.replies.git_history_look = () => historyOf(commitsFrom("commit", 0, 3), { number: 2, more: true });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(backend.given("git_history_page").length).toBe(3));
  if (shown) await unmount(shown);
  shown = undefined;
  slow.resolve({ commits: commitsFrom("commit", 3, 3), more: true });
  await settle();
  expect(backend.given("git_history_page").length).toBe(3);
});

test("a commit that can't be read says why and can be tried again", async () => {
  await open(historyOf([commitOf("one")]));
  backend.replies.git_history_commit = () => Promise.reject({ kind: "other", message: "Git stopped\u202e" });
  await click(row("id-one"));
  expect(page()).toContain("This commit can't be shown");
  expect(page()).toContain("Git stopped\\u{202e}");
  backend.replies.git_history_commit = () => openedOf(commitOf("one"), []);
  await click(button("Try again"));
  expect(page()).toContain("Copy identifier");
  // The button is gone, so the focus went to the list.
  await vi.waitFor(() => expect(focused()).toBe("id-one"));
});

test("a history that can't be read says why, and an older one stays with a warning", async () => {
  await open(historyOf([commitOf("one")]));
  backend.replies.git_history_look = () => Promise.reject({ kind: "other", message: "Git is gone" });
  await backend.tell(REPOSITORY);
  await vi.waitFor(() => expect(page()).toContain("What you see may be out of date"));
  expect(row("id-one")).not.toBeNull();
  expect(page()).toContain("Git is gone");
});

test("another repository or host never gets the history of the one before", async () => {
  const git = new GitBackend(screenOf([MOONSEED, PEBBLE], "forgejo", MOONSEED));
  const older = later<CommitsPage>();
  const github = later<Look>();
  const looks: Record<string, unknown> = {
    [`${MOONSEED.id} forgejo`]: historyOf(commitsFrom("moon", 0, 3), { more: true }),
    [`${MOONSEED.id} github`]: github.promise,
    [`${PEBBLE.id} github`]: historyOf([commitOf("pebble")]),
  };
  git.replies.git_history_look = ({ repository, host }) => looks[`${repository} ${host}`];
  git.replies.git_history_page = () => older.promise;
  shown = mount(GitView, { target: document.body });
  await vi.waitFor(() => expect(all("button").some((one) => textIn(one) === "History")).toBe(true));
  await click(button("History"));
  await vi.waitFor(() => expect(row("id-moon 0")).not.toBeNull());
  await click(button("Show older commits"));

  // The host changes while a page is loading.
  const host = $<HTMLSelectElement>("select") as HTMLSelectElement;
  host.value = "github";
  host.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
  expect(page()).not.toContain("moon 0");
  // And the repository while a look is.
  await click(button("Repository:"));
  await click(all("li button").find((one) => textIn(one) === PEBBLE.name) as HTMLElement);
  await vi.waitFor(() => expect(row("id-pebble")).not.toBeNull());
  older.resolve({ commits: commitsFrom("moon", 3, 3), more: false });
  github.resolve(historyOf([commitOf("moon on github")]));
  await settle();
  expect(list().children.length).toBe(1);
  expect(page()).not.toContain("moon");
});
