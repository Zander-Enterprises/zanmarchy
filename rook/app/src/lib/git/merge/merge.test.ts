// Tests for the merge view: the look before a merge, the unfinished merge with
// its choices, and the questions that Enter must never answer with a yes.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { named } from "../changes/fixtures/backend";
import { MOONSEED } from "../frame/fixtures/backend";
import { Frame } from "../frame/frame.svelte";
import { syncOf } from "../sync/fixtures/backend";
import { outcomes } from "../sync/sync.svelte";
import SyncControl from "../sync/SyncControl.svelte";
import { fileOf, lookOf, MergeBackend, mergingOf, NOTHING, OURS, SIDES, stateOf, THEIRS } from "./fixtures/backend";

let shown: ReturnType<typeof mount> | undefined;
let backend: MergeBackend;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  outcomes.clear();
  clearMocks();
  vi.restoreAllMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 8; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const page = () => textIn(document.body);
const alerts = () => all("[role=alert]").map(textIn).join(" ");
const nameOfButton = (one: HTMLElement) => one.getAttribute("aria-label") ?? textIn(one);
const buttons = () => all("button").map(nameOfButton);
const button = (label: string) => {
  const found = all("button").find((one) => nameOfButton(one) === label);
  if (!found) throw new Error(`no button "${label}" in ${buttons().join(", ")}`);
  return found as HTMLButtonElement;
};
const title = () => textIn($("dialog h2"));

/** A key as a browser handles it, which turns some into a click by itself. */
function press(key: string) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  focused?.dispatchEvent(event);
  if ((key === "Enter" || key === " ") && !event.defaultPrevented && focused instanceof HTMLButtonElement) {
    focused.click();
  }
  flushSync();
}

async function use(label: string, key = "Enter") {
  button(label).focus();
  press(key);
  await settle();
}

/** Enter where the question put the focus: on the safe choice. */
async function enter() {
  press("Enter");
  await settle();
}

const list = () => $<HTMLSelectElement>("dialog select") as HTMLSelectElement;

async function choose(value: string) {
  list().value = value;
  list().dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
}

async function open(state = NOTHING, look = syncOf({ kind: "nothing_to_do" })) {
  backend = new MergeBackend(state, look);
  const { id, name } = MOONSEED;
  shown = mount(SyncControl, { target: document.body, props: { frame: new Frame(), id, name, host: "forgejo" } });
  await settle();
}

const REPOSITORY = { repository: MOONSEED.id };
const SPROUT = `here ${named("sprout").id}`;
const F = { ...REPOSITORY, sides: SIDES, file: named("f").id };
const question = (token: string) => ({ description: `Loses work (${token}).`, token, lost: 0 });
const done = { done: { commits: 2, is_forward: false, files: { note: null, differ: [] }, undo: "git reset --keep abc" } };

test("a merge without conflicts is shown first and then done", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf();
  backend.replies.git_merge_start = () => done;
  await use("Merge a branch…");
  expect(title()).toBe("Merge a branch");
  // Nothing is chosen yet, so choosing is where it starts.
  expect(document.activeElement).toBe(list());
  // Nothing to say yes to before a branch is chosen.
  expect(buttons()).not.toContain("Merge into topic");
  expect(all("dialog option").map(textIn)).toEqual(["Choose a branch", "sprout", "origin/topic"]);
  await choose(SPROUT);
  expect(backend.given("git_merge_look")).toEqual([{ ...REPOSITORY, branch: named("sprout").id, remote: false }]);
  expect(textIn($("dialog"))).toContain("sprout brings 2 commits into topic. No conflicts");
  expect(textIn($("dialog ul"))).toBe("Names the craters (Robin Example) and older ones");
  expect(backend.count("git_merge_start")).toBe(0);
  await use("Merge into topic");
  expect(backend.given("git_merge_start")).toEqual([{ ...REPOSITORY, look: 1, token: null }]);
  expect(backend.count("git_merge_ask")).toBe(0);
  expect(page()).toContain("Merged sprout into topic: 2 commits. To undo it before you push, run this in a terminal: git reset --keep abc");
});

test("a merge that will conflict says where before it starts, and then lists what is left", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf({ outcome: { conflicts: [named("f")] } });
  backend.replies.git_merge_start = () => {
    backend.state(stateOf(mergingOf([fileOf("f")])));
    return { stopped: { conflicts: [named("f")], note: "" } };
  };
  await use("Merge a branch…");
  await choose(SPROUT);
  expect(textIn($("ul[aria-label='Files that will conflict']"))).toBe("f");
  await use("Cancel");
  expect(backend.count("git_merge_start")).toBe(0);
  await use("Merge a branch…");
  await choose(SPROUT);
  await use("Merge into topic");
  expect(page()).toContain("Merging sprout into topic");
  expect(page()).toContain("1 file left to settle.");
  expect(page()).toContain("The merge stopped: 1 file in conflict.");
  expect(buttons()).not.toContain("Finish the merge");
  expect(buttons()).not.toContain("Merge a branch…");
});

test("a branch with nothing new and files in the way start nothing", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf({ outcome: "nothing_new", commits: 0 });
  await use("Merge a branch…");
  await choose(SPROUT);
  expect(textIn($("dialog"))).toContain("there is nothing to merge");
  expect(buttons()).not.toContain("Merge into topic");

  backend.replies.git_merge_look = () =>
    Promise.reject({ kind: "other", message: "These files are in the way:\nmoons.txt" });
  await choose(`there ${named("origin/topic").id}`);
  expect(alerts()).toContain("These files are in the way: moons.txt");
  expect(buttons()).not.toContain("Merge into topic");
  await use("Cancel");
  expect(backend.count("git_merge_start")).toBe(0);
});

test("a merge into the default branch asks first, and Enter never says yes", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf({ is_default: true });
  backend.replies.git_merge_ask = () => ({ ...question("d1"), description: "A pull request is the better way." });
  backend.replies.git_merge_start = () => done;
  const ask = async () => {
    await use("Merge a branch…");
    await choose(SPROUT);
    await use("Merge into topic");
    expect(title()).toBe("Merge into topic, the default branch?");
  };

  await ask();
  expect(textIn($("dialog"))).toContain("A pull request is the better way.");
  expect(document.activeElement).toBe(button("Cancel"));
  await enter();
  expect($("dialog")).toBeNull();
  expect(backend.count("git_merge_start")).toBe(0);

  await ask();
  await use("Merge into topic");
  expect(title()).toBe("Merge into topic, the default branch?");
  expect(backend.count("git_merge_start")).toBe(0);
  await use("Merge into topic", " ");
  expect(backend.given("git_merge_start")).toEqual([{ ...REPOSITORY, look: 1, token: "d1" }]);
});

test("Diverged offers to merge the server's branch", async () => {
  const both = { kind: "both_sides", here: 1, there: 2, no_push: null } as const;
  await open(NOTHING, syncOf(both, { theirs: named("origin/topic") }));
  backend.replies.git_merge_look = () => lookOf({ from_shown: "origin/topic" });
  await use("Merge origin/topic into your branch…");
  expect(backend.given("git_merge_look")).toEqual([
    { ...REPOSITORY, branch: named("origin/topic").id, remote: true },
  ]);
  expect(textIn($("dialog"))).toContain("origin/topic brings 2 commits into topic.");
  // The branch is chosen already, so it starts on the safe choice.
  expect(document.activeElement).toBe(button("Cancel"));
});

/** Says yes in the dialog to a look that the backend then refuses to act on. */
async function refused(isDefault: boolean) {
  await open();
  backend.replies.git_merge_look = () => lookOf({ is_default: isDefault });
  backend.replies.git_merge_ask = () => question("d1");
  backend.replies.git_merge_start = () => Promise.reject({ kind: "ask_again", message: "Not asked." });
  await use("Merge a branch…");
  await choose(SPROUT);
  await use("Merge into topic");
  if (isDefault) await use("Merge into topic", " ");
}

test.each([
  { isDefault: false, asked: 0, why: "topic is now the default branch, or may be it, so Rook has to ask first." },
  { isDefault: true, asked: 1, why: "what you were asked about has changed, or the question was too old." },
])("a refused start is not tried again with the old look (default: $isDefault)", async ({ isDefault, asked, why }) => {
  await refused(isDefault);
  expect(backend.count("git_merge_start")).toBe(1);
  expect(backend.count("git_merge_ask")).toBe(asked);
  // The dialog is open again, on the same branch, with a new look.
  expect(backend.given("git_merge_look")).toHaveLength(2);
  expect(title()).toBe("Merge a branch");
  expect(list().value).toBe(SPROUT);
  expect(textIn($("dialog [role=alert]"))).toBe(`! Nothing was merged: ${why} Check what Rook says now, and merge again.`);
  await use("Cancel");
  expect(page()).toContain(`Nothing was merged: ${why}`);
});

test("stepping through the branches with the keys looks at none until the owner stops", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf();
  await use("Merge a branch…");
  const key = (name: string) => list().dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
  for (const step of ["ArrowDown", "s"]) {
    key(step);
    await choose(SPROUT);
  }
  expect(backend.count("git_merge_look")).toBe(0);
  expect(textIn($("dialog"))).toContain("Press Enter to see what merging this branch would bring.");
  expect(buttons()).not.toContain("Merge into topic");
  key("Enter");
  await settle();
  expect(backend.count("git_merge_look")).toBe(1);
  expect(textIn($("dialog"))).not.toContain("Press Enter to see");
  expect(buttons()).toContain("Merge into topic");

  // Leaving the list ends the stepping too.
  key("ArrowDown");
  await choose(`there ${named("origin/topic").id}`);
  expect(backend.count("git_merge_look")).toBe(1);
  list().dispatchEvent(new FocusEvent("blur"));
  await settle();
  expect(backend.count("git_merge_look")).toBe(2);
  list().dispatchEvent(new FocusEvent("blur"));
  await settle();
  expect(backend.count("git_merge_look")).toBe(2);

  // A choice with the mouse is looked at straight away.
  key("ArrowDown");
  list().dispatchEvent(new Event("pointerdown", { bubbles: true }));
  await choose(SPROUT);
  expect(backend.count("git_merge_look")).toBe(3);

  // A click into the list that changes nothing leaves the choice not yet looked at.
  key("ArrowDown");
  await choose(`there ${named("origin/topic").id}`);
  list().dispatchEvent(new Event("pointerdown", { bubbles: true }));
  const hint = all("dialog [role=status] p").map(textIn);
  expect(hint).toContain("Press Enter to see what merging this branch would bring.");
  key("Enter");
  await settle();
  expect(backend.count("git_merge_look")).toBe(4);
});

test("a look that fails or still runs is not asked for again", async () => {
  await open();
  let fail = () => {};
  backend.replies.git_merge_look = () => new Promise((_, reject) => (fail = () => reject({ message: "No." })));
  await use("Merge a branch…");
  await choose(SPROUT);
  const leave = async () => {
    list().dispatchEvent(new FocusEvent("blur"));
    await settle();
  };
  await leave();
  fail();
  await settle();
  await leave();
  expect(backend.count("git_merge_look")).toBe(1);

  // Chosen again after another one, it is looked at anew.
  const key = () => list().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
  key();
  await choose(`there ${named("origin/topic").id}`);
  key();
  await choose(SPROUT);
  await leave();
  expect(backend.count("git_merge_look")).toBe(2);
});

test("an unfinished merge is shown when the repository is opened, with each file's choices", async () => {
  await open(
    stateOf(
      mergingOf([
        fileOf("f"),
        fileOf("gone", { conflict: "deleted_by_them", in_theirs: false }),
        fileOf("old", { conflict: "both_deleted", in_ours: false, in_theirs: false }),
        fileOf("vendor", { submodule: true }),
      ]),
    ),
  );
  expect(page()).toContain("4 files left to settle.");
  expect(page()).toContain("gone: deleted on sprout, changed on topic");
  expect(buttons()).toEqual([
    "Branch: topic",
    "Fetch from Forgejo",
    "Keep topic's version: f…",
    "Keep sprout's version: f…",
    "Open in editor: f",
    "Mark as settled: f",
    "Keep topic's version: gone…",
    "Delete it, as on sprout: gone…",
    "Open in editor: gone",
    "Mark as settled: gone",
    "Delete it: old…",
    "Mark as settled: old",
    "Abort the merge…",
  ]);
  expect(page()).toContain("vendor: changed on both This is a repository of its own");
  expect(page()).toContain("Abort goes back to topic as it was before this merge");
  expect(page()).toContain(`at commit ${OURS.slice(0, 12)}`);
});

test("the files in conflict come with what to do, true for a merge begun anywhere", async () => {
  await open(stateOf(mergingOf([fileOf("f")], { by_rook: false, theirs: { branch: null, commit: THEIRS } })));
  // A file can have more than one such place.
  expect(page()).toContain(
    "Press a button to keep one side. Or open a file and, at every place in it where Git put marker lines, edit the text until it reads as you want and delete the three marker lines (and a ||||||| line, if there is one). Then save the file and press Mark as settled.",
  );
  // By position: the names on the marker lines differ with how it was begun.
  expect(page()).toContain(
    `In a file, topic's lines follow <<<<<<<, and ${THEIRS.slice(0, 12)}'s stand between ======= and >>>>>>>. What follows a ||||||| line, if there is one, up to =======, is the text from before both changed it.`,
  );
  expect(page()).not.toContain("HEAD");
});

const status = () => $("section [role=status][tabindex]") as HTMLElement;

test("after a file is settled the focus goes to the next one, and then to the count", async () => {
  await open(stateOf(mergingOf([fileOf("f"), fileOf("g"), fileOf("h")])));
  const settled = (left: string[]) => () => {
    backend.state(stateOf(mergingOf(left.map((name) => fileOf(name))), { finish: left.length ? null : 3 }));
    return null;
  };
  const count = status();
  backend.replies.git_merge_settle = settled(["f", "h"]);
  await use("Mark as settled: g");
  expect(document.activeElement).toBe(button("Keep topic's version: h…"));
  // The same element, whose new text a screen reader then reads out.
  expect(status()).toBe(count);
  expect(textIn(count)).toBe("2 files left to settle.");

  // The last in the list: the one before it takes over.
  backend.replies.git_merge_settle = settled(["f"]);
  await use("Mark as settled: h");
  expect(document.activeElement).toBe(button("Keep topic's version: f…"));

  backend.replies.git_merge_settle = settled([]);
  await use("Mark as settled: f");
  expect(document.activeElement).toBe(count);
  expect(textIn(count)).toBe("Nothing is in conflict any more. Check the message below and press Finish the merge.");
  expect(page()).not.toContain("marker lines");
});

test("a merge with too many changed files to show says so, not that none is in conflict", async () => {
  await open(stateOf(mergingOf([], { more: true })));
  expect(textIn(status())).toBe(
    "There are too many changed files to show here. Use a terminal to go on with this merge.",
  );
  expect(page()).not.toContain("Nothing is in conflict");
  expect(button("Abort the merge…").disabled).toBe(false);
});

test("a merge that has just stopped gets the focus, and one found on opening does not take it", async () => {
  await open();
  backend.replies.git_merge_look = () => lookOf({ outcome: { conflicts: [named("f")] } });
  backend.replies.git_merge_start = () => {
    backend.state(stateOf(mergingOf([fileOf("f")])));
    return { stopped: { conflicts: [named("f")], note: "" } };
  };
  await use("Merge a branch…");
  await choose(SPROUT);
  // As a browser has it, where a closed dialog gives the focus back.
  button("Merge a branch…").focus();
  button("Merge into topic").click();
  await settle();
  expect(document.activeElement).toBe(status());

  await unmount(shown as ReturnType<typeof mount>);
  await open(stateOf(mergingOf([fileOf("f")])));
  expect(document.activeElement).toBe(document.body);
});

test("keeping one side asks first, and Enter never says yes", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  backend.replies.git_merge_ask_keep = () => ({ goes: false, question: question("k1") });
  backend.replies.git_merge_keep = () => ({ copies: [{ path: named("f"), copy: named("f.from-topic") }] });

  await use("Keep sprout's version: f…");
  expect(backend.given("git_merge_ask_keep")).toEqual([{ ...F, side: "theirs" }]);
  expect(title()).toBe("Keep only sprout's version of f?");
  expect(document.activeElement).toBe(button("Cancel"));
  await enter();
  expect($("dialog")).toBeNull();

  await use("Keep sprout's version: f…");
  await use("Keep that version");
  expect(title()).toBe("Keep only sprout's version of f?");
  expect(backend.count("git_merge_keep")).toBe(0);
  await use("Keep that version", " ");
  expect(backend.given("git_merge_keep")).toEqual([{ ...F, side: "theirs", token: "k1" }]);
  expect(page()).toContain("f is settled as on sprout. As it was, it is in the Trash: f.from-topic");
});

test("keeping the side that lacks the file says that it is deleted", async () => {
  await open(stateOf(mergingOf([fileOf("f", { conflict: "deleted_by_them", in_theirs: false })])));
  backend.replies.git_merge_ask_keep = () => ({ goes: true, question: question("k1") });
  await use("Delete it, as on sprout: f…");
  expect(title()).toBe("Delete f, as on sprout?");
  await use("Delete the file");
  expect(backend.count("git_merge_keep")).toBe(0);
});

test("aborting a merge begun elsewhere asks first, and Enter never says yes", async () => {
  await open(stateOf(mergingOf([fileOf("f")], { by_rook: false })));
  backend.replies.git_merge_ask_abort = () => question("a1");
  backend.replies.git_merge_abort = () => {
    backend.state(NOTHING);
    return { files: [named("f")], copies: [{ path: named("f"), copy: named("f.copy") }], stashed: false };
  };
  expect(page()).toContain("this merge was begun outside Rook, so it asks");

  await use("Abort the merge…");
  expect(title()).toBe("Abort the merge?");
  expect(document.activeElement).toBe(button("Cancel"));
  await enter();
  expect($("dialog")).toBeNull();

  await use("Abort the merge…");
  await use("Abort the merge");
  expect(backend.count("git_merge_abort")).toBe(0);
  await use("Abort the merge", " ");
  expect(backend.given("git_merge_abort")).toEqual([{ ...REPOSITORY, sides: SIDES, token: "a1" }]);
  expect(page()).toContain("Aborted the merge: 1 file put back. As they were, these are in the Trash: f.copy");
  expect(buttons()).toContain("Merge a branch…");
});

test("Rook's own untouched merge is aborted without a question", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  backend.replies.git_merge_ask_abort = () => null;
  backend.replies.git_merge_abort = () => ({ files: [named("f")], copies: [], stashed: false });
  await use("Abort the merge…");
  expect(backend.given("git_merge_abort")).toEqual([{ ...REPOSITORY, sides: SIDES, token: null }]);
});

test("a yes that is out of date is asked again, and says that nothing was done", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  const tokens = ["a1", "a2"];
  backend.replies.git_merge_ask_abort = () => question(tokens.shift() ?? "a3");
  backend.replies.git_merge_abort = () => Promise.reject({ kind: "ask_again", message: "Not asked." });
  await use("Abort the merge…");
  await use("Abort the merge", " ");
  expect(textIn($("dialog"))).toContain("Something has changed since you were asked, so nothing was done.");
  expect(textIn($("dialog"))).toContain("Loses work (a2).");
  expect(document.activeElement).toBe(button("Cancel"));
});

test("an answer goes to the merge that was asked about, and a refusal is shown", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  backend.replies.git_merge_ask_keep = () => ({ goes: false, question: question("k1") });
  backend.replies.git_merge_keep = () =>
    Promise.reject({ kind: "stale", message: "This has changed, so nothing was done." });
  await use("Keep topic's version: f…");
  // Another merge is under way by the time of the yes.
  backend.state(stateOf(mergingOf([fileOf("f")], { theirs: { branch: named("other"), commit: "d".repeat(40) } })));
  // A look that comes anew, as every answer of the backend does.
  backend.now(syncOf({ kind: "nothing_to_do" }));
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(page()).toContain("Merging other into topic");
  await use("Keep that version", " ");
  expect(backend.given("git_merge_keep")).toEqual([{ ...F, side: "ours", token: "k1" }]);
  expect(alerts()).toContain("This has changed, so nothing was done.");
});

test("a file that may not be settled is settled only after a yes to that doubt", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  backend.replies.git_merge_settle = ({ accepted }) =>
    accepted === 7 ? null : { number: 7, why: "markers", message: "f still has conflict markers." };
  await use("Mark as settled: f");
  expect(title()).toBe("Mark f as settled anyway?");
  expect(textIn($("dialog"))).toContain("f still has conflict markers.");
  await enter();
  expect(backend.given("git_merge_settle")).toEqual([{ ...F, accepted: null }]);

  await use("Mark as settled: f");
  await use("Mark as settled", " ");
  expect(backend.given("git_merge_settle")[2]).toEqual({ ...F, accepted: 7 });
  expect(page()).toContain("Marked f as settled.");
});

test("Open in editor names the file and the merge", async () => {
  await open(stateOf(mergingOf([fileOf("f")])));
  backend.replies.git_merge_open = () => null;
  await use("Open in editor: f");
  expect(backend.given("git_merge_open")).toEqual([F]);
  expect(page()).toContain("Opened f in your editor.");
});

test("Finish commits the settled merge with Git's message, or the owner's", async () => {
  await open(stateOf(mergingOf([]), { finish: 3 }));
  expect(page()).toContain("Nothing is in conflict any more.");
  const field = () => $<HTMLInputElement>("section input[type=text]") as HTMLInputElement;
  expect(field().value).toBe("Merge branch 'sprout'");
  field().value = "Brings in sprout";
  field().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
  // Kept while the owner looks at something else.
  await unmount(shown as ReturnType<typeof mount>);
  await open(stateOf(mergingOf([]), { finish: 4 }));
  expect(field().value).toBe("Brings in sprout");
  backend.replies.git_merge_finish = () => {
    backend.state(NOTHING);
    return { commit: "e".repeat(40), changed_by_hook: false, note: null };
  };
  // Abort stays when no file is left in conflict.
  expect(buttons()).toContain("Abort the merge…");
  await use("Finish the merge");
  expect(backend.given("git_merge_ask_finish")).toEqual([{ ...REPOSITORY, finish: 4 }]);
  expect(backend.given("git_merge_finish")).toEqual([
    { ...REPOSITORY, finish: 4, title: "Brings in sprout", description: "Names the craters.", token: null },
  ]);
  expect(page()).toContain("Committed as eeeeeeeeee.");
});

/** A settled merge, whose message no draft of another test has changed. */
const settledMerge = (commit: string) =>
  stateOf(mergingOf([], { ours: { branch: named("topic"), commit: commit.repeat(40) } }), { finish: 3 });
const field = (selector = "section input[type=text]") => $<HTMLInputElement>(selector) as HTMLInputElement;
const type = (value: string) => {
  field().value = value;
  field().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
};

test("Finish says why it is off, and Ctrl+Enter in a field presses it", async () => {
  await open(settledMerge("1"));
  backend.replies.git_merge_finish = () => ({ commit: "e".repeat(40), changed_by_hook: false, note: null });
  const ctrlEnter = async (selector?: string, more: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, ...more });
    field(selector).dispatchEvent(event);
    await settle();
  };
  const why = () => textIn(document.getElementById(button("Finish the merge").getAttribute("aria-describedby") ?? ""));

  expect(why()).toBe("");
  type("  ");
  expect(button("Finish the merge").disabled).toBe(true);
  expect(why()).toBe("Write a title first.");
  expect(field().getAttribute("aria-describedby")).toBe(button("Finish the merge").getAttribute("aria-describedby"));
  await ctrlEnter();
  expect(backend.count("git_merge_ask_finish")).toBe(0);

  type("Brings in sprout");
  await ctrlEnter(undefined, { repeat: true });
  await ctrlEnter(undefined, { ctrlKey: false });
  expect(backend.count("git_merge_finish")).toBe(0);
  await ctrlEnter("section textarea");
  expect(backend.count("git_merge_finish")).toBe(1);
  await ctrlEnter();
  expect(backend.count("git_merge_finish")).toBe(2);
});

const FINISH_ASKED = "Finish the merge into topic, the default branch?";

test("finishing a merge into the default branch begun elsewhere asks first, and Enter never says yes", async () => {
  await open(settledMerge("2"));
  backend.replies.git_merge_ask_finish = () => question("m1");
  backend.replies.git_merge_finish = () => ({ commit: "e".repeat(40), changed_by_hook: false, note: null });

  await use("Finish the merge");
  expect(title()).toBe(FINISH_ASKED);
  expect(document.activeElement).toBe(button("Cancel"));
  await enter();
  expect($("dialog")).toBeNull();

  await use("Finish the merge");
  await use("Finish the merge into topic");
  expect(title()).toBe(FINISH_ASKED);
  expect(backend.count("git_merge_finish")).toBe(0);
  await use("Finish the merge into topic", " ");
  expect(backend.given("git_merge_finish")).toEqual([
    { ...REPOSITORY, finish: 3, title: "Merge branch 'sprout'", description: "Names the craters.", token: "m1" },
  ]);
});

test("a refused finish asks again, and without a question stops", async () => {
  await open(settledMerge("3"));
  backend.replies.git_merge_finish = () => Promise.reject({ kind: "ask_again", message: "Not asked." });
  await use("Finish the merge");
  expect(backend.count("git_merge_finish")).toBe(1);
  expect(backend.count("git_merge_ask_finish")).toBe(2);
  expect(alerts()).toContain("Something changed, so nothing was done. Press Finish the merge again.");

  backend.replies.git_merge_ask_finish = () => question("m2");
  await use("Finish the merge");
  await use("Finish the merge into topic", " ");
  expect(textIn($("dialog"))).toContain("Something has changed since you were asked, so nothing was done.");
  expect(backend.count("git_merge_finish")).toBe(2);
});

test.each([
  { side: "ours", commit: "a" },
  { side: "theirs", commit: "c" },
])("a message never goes on another merge: the refused finish stops when $side moved", async ({ side, commit }) => {
  await open(settledMerge("4"));
  backend.replies.git_merge_finish = () => {
    const moved = { branch: named("topic"), commit: commit.repeat(40) };
    const next = mergingOf([], { ours: { branch: named("topic"), commit: "4".repeat(40) }, [side]: moved });
    backend.state(stateOf(next, { finish: 4 }));
    return Promise.reject({ kind: "ask_again", message: "Not asked." });
  };
  await use("Finish the merge");
  expect(backend.count("git_merge_ask_finish")).toBe(1);
  expect(backend.count("git_merge_finish")).toBe(1);
  expect(alerts()).toBe("! Something changed, so nothing was done.");
});

test.each([
  { now: { other: "cherry-pick" }, step: "cherry-pick", named: "cherry-pick" },
  { now: { other: "series of patches" }, step: "series of patches", named: "series of patches" },
  { now: "several_branches" as const, step: "merge", named: "merge of several branches" },
])("a half finished $named is only shown, with the way out", async ({ now, step, named }) => {
  const unfinished = { kind: "unfinished", operation: step } as const;
  await open({ now, finish: null, refused: null }, syncOf(unfinished));
  const way = "Finish or stop it in a terminal first: “git status” says how.";
  expect(page()).toContain(
    `A ${named} is not finished in this repository, so Rook doesn't pull, push or merge now. ${way}`,
  );
  // Said once, by the line of the sync control.
  expect(page().split("is not finished")).toHaveLength(2);
  expect(page()).not.toContain("below");
  expect(buttons()).not.toContain("Merge a branch…");
});

test("a half finished operation is explained where the sync line gives another reason", async () => {
  const noServer = { kind: "no_server", reason: "This repository has no server." } as const;
  await open({ now: { other: "rebase" }, finish: null, refused: null }, syncOf(noServer));
  expect(page()).toContain("This repository has no server.");
  expect(page()).toContain("A rebase is not finished in this repository, so Rook doesn't merge now.");
  expect(page().split("is not finished")).toHaveLength(2);
});

test("what stops a finish is said", async () => {
  await open(stateOf(mergingOf([]), { refused: "You are on no branch." }));
  expect(page()).toContain("The merge can't be finished yet: You are on no branch.");
  expect(buttons()).not.toContain("Finish the merge");
});
