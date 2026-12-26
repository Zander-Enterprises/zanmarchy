// Tests that what must be known before acting is on the page and not only read out,
// that the box over the file list tells the truth, and for the ⓘ popover.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import ChangesView from "./changes/ChangesView.svelte";
import { ChangesBackend, changeOf, LAST, lookOf } from "./changes/fixtures/backend";
import type { Change, Look } from "./changes/protocol";
import { MOONSEED, screenOf } from "./frame/fixtures/backend";
import { Frame } from "./frame/frame.svelte";
import GitView from "./frame/GitView.svelte";
import { SyncBackend, syncOf } from "./sync/fixtures/backend";
import type { Step } from "./sync/protocol";
import SyncControl from "./sync/SyncControl.svelte";

let shown: ReturnType<typeof mount> | undefined;
let tests = 0;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  clearMocks();
  vi.restoreAllMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 5; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";

/** What of the page is seen: not what is only read out, and not what is closed. */
function seen(): string {
  const body = document.body.cloneNode(true) as HTMLElement;
  for (const unseen of body.querySelectorAll(".sr-only, [hidden]")) unseen.remove();
  return textIn(body);
}

/** A view of its own repository, since drafts are kept by that. */
async function openChanges(look: Look) {
  new ChangesBackend(look);
  const props = { id: `shown-${++tests}`, name: "Moonseed", host: "forgejo" as const, frame: {} as never };
  shown = mount(ChangesView, { target: document.body, props });
  await vi.waitFor(() => expect(document.querySelector("h1")?.textContent).toBe("Changes"));
}

async function openSync(step: Step) {
  new SyncBackend(syncOf(step), screenOf([MOONSEED], "forgejo", MOONSEED));
  const { id, name } = MOONSEED;
  shown = mount(SyncControl, { target: document.body, props: { frame: new Frame(), id, name, host: "forgejo" } });
  await settle();
}

const STAGED = changeOf("a.ts", { staged: "modified", unstaged: null });
const UNSTAGED = changeOf("b.ts");
const PARTLY = changeOf("c.ts", { staged: "modified" });

test("says on the page whose name a commit goes under, and the committer if another", async () => {
  const look = lookOf([STAGED]);
  const author = { name: "Robin Example", email: "robin@example.com" };
  const committer = { name: "Kit Example", email: "kit@example.com" };
  await openChanges({ ...look, to_commit: { ...look.to_commit!, author, committer } });
  expect(seen()).toMatch(/As Robin Example.*, committed by Kit Example/);
});

test("says on the page that only staged files go in, when some are not", async () => {
  await openChanges(lookOf([STAGED, UNSTAGED]));
  expect(seen()).toContain("Only what is staged goes into the commit: 1 file.");
});

test("keeps that to a screen reader when everything goes in", async () => {
  await openChanges(lookOf([STAGED]));
  expect(seen()).not.toContain("Only what is staged");
  expect(textIn(document.body)).toContain("Only what is staged");
});

test("says on the page why the last commit can't be amended, with the rest behind the mark", async () => {
  const amend_off = "Amending needs a newer Git. Update Git, or amend in a terminal.";
  await openChanges({ ...lookOf([STAGED]), last: { ...LAST, off: null, amend_off } });
  expect(seen()).toContain("Amend is off: Amending needs a newer Git.");
  expect(seen()).not.toContain("Update Git");
  document.querySelector<HTMLButtonElement>("[aria-label='Why Amend is off']")?.click();
  await settle();
  expect(seen()).toContain("Update Git, or amend in a terminal.");
});

test.each<[string, Step, string]>([
  ["no server", { kind: "no_server", reason: "This copy has no GitHub remote." }, "This copy has no GitHub remote."],
  ["not allowed", { kind: "not_allowed", reason: "Only promote does." }, "Only promote does."],
])("says on the page why there is no push: %s", async (_, step, words) => {
  await openSync(step);
  expect(seen()).toContain(words);
  expect(seen()).not.toContain("Nothing to send or get");
});

test("says on the page that every push is refused, with a repository chosen too", async () => {
  const problem = { kind: "no_answer" as const, why: "It took too long." };
  const screen = screenOf([MOONSEED], "forgejo", MOONSEED);
  new SyncBackend(syncOf({ kind: "nothing_to_do" }), { ...screen, forgejo: { reached: false, problem } });
  shown = mount(GitView, { target: document.body, props: {} });
  await settle();
  expect(seen()).toContain("Rook refuses every push until it has reached Forgejo");
});

const header = () => document.querySelector("[aria-label='Changed files'] .head .all svg")?.outerHTML;
const rowBox = () => document.querySelector("[aria-label='Changed files'] li .act svg")?.outerHTML;

test("draws the boxes by how much is staged", async () => {
  type State = "none" | "partly" | "fully" | "conflict" | "some";
  const drawn = {} as Record<State, { header: string | undefined; row: string | undefined }>;
  const states: [State, Change[]][] = [
    ["none", [UNSTAGED]],
    ["partly", [PARTLY]],
    ["fully", [STAGED]],
    ["conflict", [changeOf("d.ts", { unstaged: null, conflict: "both_modified" })]],
    ["some", [STAGED, UNSTAGED]],
  ];
  for (const [state, changes] of states) {
    await openChanges(lookOf(changes));
    drawn[state] = { header: header(), row: rowBox() };
    await unmount(shown!);
    shown = undefined;
    clearMocks();
  }
  const { none, partly, fully, conflict, some } = drawn;
  // Every row state has its own drawing.
  expect(new Set([none.row, partly.row, fully.row, conflict.row]).size).toBe(4);
  expect([none.header, partly.header, fully.header]).toEqual([none.row, partly.row, fully.row]);
  expect(some.header).toBe(partly.row);
});

test("still shows that files are staged while a search hides some", async () => {
  const many = Array.from({ length: 201 }, (_, at) => changeOf(`page-${at}.md`));
  await openChanges(lookOf([changeOf("docs.md", { staged: "modified", unstaged: null }), ...many]));
  const before = header();
  const search = document.querySelector<HTMLInputElement>("input[type=search]")!;
  search.value = "page";
  search.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
  expect(header()).toBe(before);
  expect(document.querySelector("[aria-label='Changed files'] .head button")).toBeNull();
});

test("opens the mark's text, and closes it at Escape with the focus back on the mark", async () => {
  await openChanges({ ...lookOf([STAGED]), last: { ...LAST, off: "It is on a server. Make a new commit." } });
  const mark = document.querySelector<HTMLButtonElement>("[aria-label='Why Amend and Undo are off']")!;
  const text = document.getElementById(mark.getAttribute("aria-controls")!)!;
  expect([mark.getAttribute("aria-expanded"), text.hidden]).toEqual(["false", true]);
  mark.focus();
  mark.click();
  await settle();
  expect([mark.getAttribute("aria-expanded"), text.hidden]).toEqual(["true", false]);
  mark.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  flushSync();
  expect([mark.getAttribute("aria-expanded"), text.hidden]).toEqual(["false", true]);
  expect(document.activeElement).toBe(mark);
  expect(all("[aria-expanded=true]")).toEqual([]);
});
