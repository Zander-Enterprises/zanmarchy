// Tests for the sync control and the branch menu: the one step for each state,
// the questions before something is lost, Stop, and all of it by keyboard.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { named } from "../changes/fixtures/backend";
import { CHANGES_EVENT } from "../changes/protocol";
import { MOONSEED, PEBBLE, PLANET, screenOf } from "../frame/fixtures/backend";
import { Frame } from "../frame/frame.svelte";
import GitView from "../frame/GitView.svelte";
import type { Host, Repository } from "../frame/protocol";
import { commitOf, historyOf } from "../history/fixtures/backend";
import { branchOf, SyncBackend, syncOf } from "./fixtures/backend";
import type { Branch, Promote, Step, SyncLook } from "./protocol";
import { outcomes } from "./sync.svelte";
import SyncControl from "./SyncControl.svelte";

let shown: ReturnType<typeof mount> | undefined;
let backend: SyncBackend;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  outcomes.clear();
  clearMocks();
  vi.restoreAllMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 5; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const page = () => textIn(document.body);
const alerts = () => all("[role=alert]").map(textIn).join(" ");
const buttons = () => all("button").map(textIn);
const button = (label: string) => {
  const found = all("button").find((one) => (one.getAttribute("aria-label") ?? textIn(one)) === label);
  if (!found) throw new Error(`no button "${label}" in ${page()}`);
  return found as HTMLButtonElement;
};
const search = () => $<HTMLInputElement>("input[type=search]");
const nameField = () => $<HTMLInputElement>("form input") as HTMLInputElement;

async function open(look: SyncLook, host: Host = "forgejo", repository: Repository = MOONSEED) {
  backend = new SyncBackend(look, screenOf([repository], host, repository));
  const { id, name } = repository;
  shown = mount(SyncControl, { target: document.body, props: { frame: new Frame(), id, name, host } });
  await settle();
}

/** A key as a browser handles it, which turns some into a click by itself. */
function press(key: string, more: KeyboardEventInit = {}) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  focused?.dispatchEvent(event);
  const clicks = key === "Enter" || key === " ";
  if (clicks && !event.defaultPrevented && focused instanceof HTMLButtonElement) focused.click();
  flushSync();
}

async function use(label: string) {
  button(label).focus();
  press("Enter");
  await settle();
}

function type(field: HTMLInputElement, text: string) {
  field.value = text;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

const FETCH = "Fetch from Forgejo";
const BOTH: Step = { kind: "both_sides", here: 1, there: 2, no_push: null };
const NO_PUSH: Step = { ...BOTH, no_push: "Rook may only read here." };
const UNFINISHED: Step = { kind: "unfinished", operation: "merge" };
/** What a pull and a push send of the look. */
const SHOWN = { repository: MOONSEED.id, host: "forgejo", branch: named("topic").id, commit: "c0ffee" };
const REPLACE = "Replace the branch on Forgejo…";
const question = (token: string, lost = 2) => ({ description: `Loses ${lost} commit(s).\nReally?`, token, lost });

test.each<[string, Step, string, string[]]>([
  ["nothing to do", { kind: "nothing_to_do" }, "your branch and the branch topic on Forgejo are the same", [FETCH]],
  [
    "ahead",
    { kind: "push", commits: 2 },
    "2 commits that the branch topic on Forgejo does not have yet. Pushing sends them.",
    ["Push 2 commits to Forgejo", FETCH],
  ],
  ["ahead by one", { kind: "push", commits: 1 }, "Pushing sends it.", ["Push 1 commit to Forgejo", FETCH]],
  [
    "behind",
    { kind: "pull", commits: 2 },
    "The branch topic on Forgejo has 2 commits that you do not have yet. Pulling adds them to",
    ["Pull 2 commits from Forgejo", FETCH],
  ],
  ["behind by one", { kind: "pull", commits: 1 }, "Pulling adds it to", ["Pull 1 commit from Forgejo", FETCH]],
  ["both, counted", BOTH, "1 here and 2 in the branch topic on Forgejo", ["Push 1 commit to Forgejo", FETCH]],
  ["both", BOTH, "Forgejo will most likely refuse", ["Push 1 commit to Forgejo", FETCH]],
  ["both, not allowed", NO_PUSH, "Even after a merge, Rook does not push this to Forgejo. Rook may only read", [FETCH]],
  ["unfinished", UNFINISHED, "A merge is not finished", [FETCH]],
  ["no remote branch", { kind: "push", commits: null }, "Forgejo has no branch topic yet", ["Push this branch to Forgejo", FETCH]],
  ["not allowed", { kind: "not_allowed", reason: "Only promote does." }, "Only promote does.", [FETCH]],
  ["no server", { kind: "no_server", reason: "No remote." }, "No remote.", []],
  ["no branch", { kind: "no_branch" }, "You are on no branch", [FETCH]],
  ["no commits", { kind: "no_commits" }, "no commits yet", [FETCH]],
])("shows the one next step and names the host: %s", async (_, step, words, expected) => {
  await open(syncOf(step));
  expect(page()).toContain(words);
  expect(buttons()).toEqual(["Branch: topic", ...expected]);
  // Only a step that is not known yet makes it fetch by itself.
  expect(backend.count("git_sync_fetch")).toBe(0);
});

test("a pull and a push send the branch and commit that the button was for", async () => {
  await open(syncOf({ kind: "pull", commits: 1 }));
  backend.replies.git_sync_pull = () => "nothing_new";
  backend.now(syncOf({ kind: "push", commits: 1 }));
  await use("Pull 1 commit from Forgejo");
  expect(backend.given("git_sync_pull")).toEqual([SHOWN]);
  backend.replies.git_sync_push = () => ({ branch: named("topic"), now_follows: true, note: null });
  await use("Push 1 commit to Forgejo");
  expect(backend.given("git_sync_push")).toEqual([SHOWN]);
});

test("a pull that replaces files offers no Stop, and says why", async () => {
  await open(syncOf({ kind: "pull", commits: 1 }));
  const pulling = later<unknown>();
  backend.replies.git_sync_pull = () => pulling.promise;
  await use("Pull 1 commit from Forgejo");
  expect(buttons()).toContain("Stop");
  await backend.tell({ repository: MOONSEED.id, host: "forgejo", doing: "pull", can_stop: false, progress: null });
  await settle();
  expect(buttons()).not.toContain("Stop");
  expect(page()).toContain("can't be stopped halfway");
  pulling.resolve("nothing_new");
  await settle();
  expect(page()).toContain("Forgejo has nothing new for this branch.");
});

test("when both sides have new commits it offers to merge the server's branch", async () => {
  await open(syncOf(BOTH, { theirs: named("origin/topic") }));
  expect(buttons()).toContain("Merge origin/topic into your branch…");
  expect(page()).toContain("Only if it does, Rook offers to replace the branch on Forgejo with yours");
  expect(page()).toContain("never for the default branch");
});

test("a push with both sides changed leads from the refusal to the question before a force-push", async () => {
  await open(syncOf(BOTH));
  backend.replies.git_sync_push = () => {
    backend.now(syncOf({ kind: "fetch" }));
    return Promise.reject({ kind: "other", message: "The server has commits on this branch." });
  };
  await use("Push 1 commit to Forgejo");
  expect(backend.given("git_sync_push")).toEqual([SHOWN]);
  expect(alerts()).toContain("The server has commits on this branch.");
  expect(buttons()).not.toContain(REPLACE);

  backend.now(syncOf(BOTH, { force: { never: null } }));
  await use(FETCH);
  expect(buttons()).toEqual(["Branch: topic", FETCH, REPLACE]);
  backend.replies.git_sync_ask_force = () => question("t1");
  await use(REPLACE);
  expect(textIn($("dialog h2"))).toBe("Remove 2 commits from the branch on Forgejo?");
});

test("a pull without an answer from Forgejo asks each time, starting on Cancel", async () => {
  const look = syncOf({ kind: "pull", commits: 1 });
  await open(look, "github", PLANET);
  const tokens = ["t1", "t2"];
  backend.replies.git_sync_ask_pull = () => question(tokens.shift() ?? "t3", 0);
  backend.replies.git_sync_pull = ({ token }) =>
    token === "t2" ? "nothing_new" : Promise.reject({ kind: "ask_again", message: "Not asked." });
  await use("Pull 1 commit from GitHub");
  expect(textIn($("dialog h2"))).toBe("Pull from GitHub without asking Forgejo?");
  expect(textIn($("dialog"))).not.toContain("Something has changed");
  expect(document.activeElement).toBe(button("Cancel"));
  // Before the answer nothing has gone wrong.
  expect(alerts()).toBe("");
  const shown = { ...SHOWN, repository: PLANET.id, host: "github" };
  expect(backend.given("git_sync_ask_pull")).toEqual([shown]);
  await use("Pull anyway");
  // The yes was out of date.
  expect(textIn($("dialog"))).toContain("Something has changed");
  await use("Pull anyway");
  expect(backend.given("git_sync_pull")).toEqual([shown, { ...shown, token: "t1" }, { ...shown, token: "t2" }]);
  expect($("dialog")).toBeNull();

  await use("Pull 1 commit from GitHub");
  await use("Cancel");
  expect($("dialog")).toBeNull();
  expect(backend.count("git_sync_pull")).toBe(4);
});

test("fetches once by itself before it shows any count", async () => {
  backend = new SyncBackend(syncOf({ kind: "fetch" }), screenOf([MOONSEED]));
  const fetching = later<null>();
  backend.replies.git_sync_fetch = () => fetching.promise;
  shown = mount(SyncControl, {
    target: document.body,
    props: { frame: new Frame(), id: MOONSEED.id, name: "Moonseed", host: "forgejo" },
  });
  await settle();
  expect(page()).toContain("Fetching from Forgejo…");
  backend.now(syncOf({ kind: "pull", commits: 3 }));
  fetching.resolve(null);
  await settle();
  expect(buttons()).toContain("Pull 3 commits from Forgejo");
  expect(backend.given("git_sync_fetch")).toEqual([{ repository: MOONSEED.id, host: "forgejo" }]);
});

test("offline, it says so, shows the last fetch, and doesn't go on trying", async () => {
  backend = new SyncBackend(syncOf({ kind: "fetch" }), screenOf([MOONSEED]));
  backend.replies.git_sync_fetch = () => Promise.reject({ kind: "other", message: "The server can't be reached." });
  shown = mount(SyncControl, {
    target: document.body,
    props: { frame: new Frame(), id: MOONSEED.id, name: "Moonseed", host: "forgejo" },
  });
  await settle();
  expect(alerts()).toContain("The server can't be reached.");
  expect(page()).toContain("Last successful fetch from Forgejo:");
  expect(buttons()).toEqual(["Branch: topic", FETCH]);
  expect(backend.count("git_sync_fetch")).toBe(1);
});

test("shows progress and stops it by keyboard, and the focus never lands on the next step", async () => {
  await open(syncOf({ kind: "push", commits: 1 }));
  const pushing = later<never>();
  backend.replies.git_sync_push = () => pushing.promise;
  await use("Push 1 commit to Forgejo");
  // One action at a time: only Stop is offered.
  expect(buttons()).toEqual(["Branch: topic", "Stop"]);
  await backend.tell({
    repository: MOONSEED.id,
    host: "forgejo",
    doing: "push",
    can_stop: true,
    progress: { part: "sending", percent: 40 },
  });
  await settle();
  expect(page()).toContain("Sending: 40%");
  expect($("[role=status] progress")).toBeNull();
  await use("Stop");
  expect(backend.given("git_sync_stop")).toEqual([{ repository: MOONSEED.id }]);
  expect(page()).toContain("Stopping…");
  backend.now(syncOf({ kind: "fetch" }));
  pushing.reject({ kind: "other", message: "The push was cut off, and the server may have taken it: fetch to see." });
  await settle();
  expect(alerts()).toContain("may have taken it");
  expect(buttons()).toContain(FETCH);
  expect(document.activeElement).toBe($("section"));
});

test("the owner's own Stop is no fault", async () => {
  await open(syncOf({ kind: "nothing_to_do" }));
  backend.replies.git_sync_fetch = () => Promise.reject({ kind: "stopped", message: "Stopped." });
  await use(FETCH);
  expect(alerts()).toBe("");
  expect(page()).toContain("Stopped.");
});

test("shows what another view started, and its end", async () => {
  await open(syncOf({ kind: "push", commits: 1 }, { running: { host: "github", doing: "fetch", can_stop: true } }));
  expect(page()).toContain("Fetching from GitHub…");
  expect(buttons()).toEqual(["Branch: topic", "Stop"]);
  backend.now(syncOf({ kind: "push", commits: 1 }));
  await backend.tell({ repository: "another", host: "github", doing: null, can_stop: false, progress: null });
  await settle();
  expect(page()).toContain("Fetching from GitHub…");
  await backend.tell({ repository: MOONSEED.id, host: "github", doing: null, can_stop: false, progress: null });
  await settle();
  expect(buttons()).toContain("Push 1 commit to Forgejo");
});

test("the event after an action reaches the control and the History view, which alone has a watch", async () => {
  backend = new SyncBackend(syncOf({ kind: "push", commits: 1 }), screenOf([MOONSEED], "forgejo", MOONSEED));
  const commit = commitOf("Counts the moons", { not_pushed: true });
  backend.replies.git_history_look = () => historyOf([commit]);
  shown = mount(GitView, { target: document.body });
  await settle();
  await use("History");
  const list = () => textIn($("ul[aria-label^=Commits]"));
  expect(list()).toContain("Not pushed");
  const watches = backend.count("git_changes_open");

  backend.replies.git_sync_push = async () => {
    backend.now(syncOf({ kind: "nothing_to_do" }));
    backend.replies.git_history_look = () => historyOf([{ ...commit, not_pushed: false }], { number: 2 });
    await emit(CHANGES_EVENT, { repository: MOONSEED.id });
    return { branch: named("topic"), now_follows: false, note: null };
  };
  await use("Push 1 commit to Forgejo");
  expect(list()).toContain("Counts the moons");
  expect(list()).not.toContain("Not pushed");
  expect(page()).toContain("Nothing to do");
  // One for the Changes view, which opens first, and one for the History view.
  expect([watches, backend.count("git_changes_open")]).toEqual([2, 2]);
});

test("Enter held down and a double click push once", async () => {
  await open(syncOf({ kind: "push", commits: 1 }));
  backend.replies.git_sync_push = () => ({ branch: named("topic"), now_follows: true, note: null });
  const push = button("Push 1 commit to Forgejo");
  push.focus();
  press("Enter", { repeat: true });
  push.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  await settle();
  expect(backend.count("git_sync_push")).toBe(0);
  await use("Push 1 commit to Forgejo");
  expect(backend.count("git_sync_push")).toBe(1);
  expect(page()).toContain("Pushed topic to Forgejo. From now on your branch follows the one on Forgejo.");
});

test("a force-push is offered only after a refused push", async () => {
  await open(syncOf(BOTH));
  expect(buttons()).not.toContain(REPLACE);
  backend.now(syncOf(BOTH, { force: { never: null } }));
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(buttons()).toContain(REPLACE);
  expect(page()).toContain("That removes 2 commits from the branch on Forgejo.");
});

test("a force-push is never offered for the default branch, which says why", async () => {
  await open(syncOf(BOTH, { force: { never: "This is the server's default branch." } }));
  expect(page()).toContain("This is the server's default branch.");
  // A normal push stays possible, without the promise of a force-push.
  expect(buttons()).toEqual(["Branch: topic", "Push 1 commit to Forgejo", FETCH]);
  expect(page()).toContain("Forgejo will most likely refuse it.");
  expect(page()).not.toContain("Rook offers to replace");
});

test("the question before a force-push starts on Cancel, and Enter does not confirm it", async () => {
  await open(syncOf(BOTH, { force: { never: null } }));
  backend.replies.git_sync_ask_force = () => question("t1");
  await use(REPLACE);
  expect(textIn($("dialog h2"))).toBe("Remove 2 commits from the branch on Forgejo?");
  expect($("dialog")?.textContent).toContain("Loses 2 commit(s).\nReally?");
  expect(document.activeElement).toBe(button("Cancel"));
  // The Enter that opened it, still held down.
  press("Enter", { repeat: true });
  expect($("dialog")).not.toBeNull();
  press("Enter");
  await settle();
  expect($("dialog")).toBeNull();
  await use(REPLACE);
  press("Escape");
  await settle();
  expect($("dialog")).toBeNull();
  expect(backend.count("git_sync_force_push")).toBe(0);
});

test("a changed state asks the owner again, with the new facts", async () => {
  await open(syncOf(BOTH, { force: { never: null } }));
  const questions = [question("t1"), question("t2", 3)];
  backend.replies.git_sync_ask_force = () => questions.shift();
  backend.replies.git_sync_force_push = ({ token }) =>
    token === "t2"
      ? { branch: named("topic"), now_follows: false, note: null }
      : Promise.reject({ kind: "ask_again", message: "Changed." });
  await use(REPLACE);
  await use("Replace the branch");
  expect(textIn($("dialog"))).toContain("Something has changed since you were asked");
  expect(textIn($("dialog h2"))).toBe("Remove 3 commits from the branch on Forgejo?");
  expect(document.activeElement).toBe(button("Cancel"));
  await use("Replace the branch");
  expect(backend.given("git_sync_force_push").map((given) => given.token)).toEqual(["t1", "t2"]);
  expect($("dialog")).toBeNull();
  expect(page()).toContain("Pushed topic to Forgejo.");
});

test("the first push of a GitHub-only repository asks its one-time question", async () => {
  await open(syncOf({ kind: "push", commits: null }, { asks_first: true }), "github", PLANET);
  backend.replies.git_sync_push = () => ({ branch: named("topic"), now_follows: true, note: null });
  await use("Push this branch to GitHub");
  expect(textIn($("dialog h2"))).toBe("Does Forgejo really have no copy of Paper Planet?");
  await use("Cancel");
  expect($("dialog")).toBeNull();
  expect(backend.count("git_sync_push")).toBe(0);

  await use("Push this branch to GitHub");
  // Another branch while the question is open: the yes is not about that one.
  backend.now(syncOf({ kind: "push", commits: null }, { asks_first: true, branch: named("other"), commit: "beef" }));
  window.dispatchEvent(new Event("focus"));
  await settle();
  backend.replies.git_confirm_github_only = () => null;
  // After the yes, the frame has nothing to ask about any more.
  backend.replies.git_look = () => screenOf([{ ...PLANET, to_confirm: null }]);
  await use("Yes, it is only on GitHub");
  expect(backend.given("git_sync_push")).toEqual([{ ...SHOWN, repository: PLANET.id, host: "github" }]);
  expect(page()).toContain("Pushed topic to GitHub.");
});

test("a push that finds no question to ask says so", async () => {
  const repository = { ...PLANET, to_confirm: null };
  await open(syncOf({ kind: "push", commits: null }, { asks_first: true }), "github", repository);
  await use("Push this branch to GitHub");
  expect($("dialog")).toBeNull();
  expect(alerts()).toContain("Nothing was pushed");
  expect(backend.count("git_sync_push")).toBe(0);
});

const promoteOf = (more: Partial<Promote> = {}): Promote => ({
  branch: named("main"),
  is_fetched: true,
  between: { only_forgejo: 4, only_github: 0 },
  forgejo_fetch: 1_767_000_000,
  github_fetch: null,
  command: "~/apps/promote/promote moonseed",
  ...more,
});

test("shows what waits to be promoted, and only copies the command", async () => {
  const copy = vi.fn(() => Promise.resolve());
  vi.spyOn(navigator, "clipboard", "get").mockReturnValue({ writeText: copy } as unknown as Clipboard);
  const step: Step = { kind: "not_allowed", reason: "Only promote updates GitHub." };
  await open(syncOf(step, { promote: promoteOf() }), "github");
  expect(page()).toContain("4 commits on main wait to be promoted");
  expect(page()).toContain("on the server that Forgejo runs on");
  expect($("details")?.hasAttribute("open")).toBe(true);
  expect(buttons()).toEqual(["Branch: topic", "Fetch from GitHub and Forgejo", "Copy the command"]);
  const before = backend.calls.length;
  await use("Copy the command");
  expect(copy).toHaveBeenCalledWith("~/apps/promote/promote moonseed");
  expect(page()).toContain("Copied.");
  expect(backend.calls.length).toBe(before);
});

test.each<[string, Partial<Promote>, string]>([
  ["nothing waits", { between: { only_forgejo: 0, only_github: 0 } }, "GitHub has every commit"],
  ["not fetched", { is_fetched: false, between: null }, "choose GitHub as the host and fetch there"],
  ["one has no such branch", { between: null }, "One of the two has no branch main"],
  ["no default known", { between: null, branch: null }, "doesn't know which branch is the default"],
  ["odd name", { command: null }, "can't write out the command"],
])("shows no command to promote when there is none: %s", async (_, more, words) => {
  await open(syncOf({ kind: "nothing_to_do" }, { promote: promoteOf(more) }));
  expect(page()).toContain(words);
  expect(buttons()).not.toContain("Copy the command");
});

test("on Forgejo the promote command is folded, but not that GitHub has commits Forgejo lacks", async () => {
  const promote = promoteOf({ between: { only_forgejo: 1, only_github: 2 } });
  await open(syncOf({ kind: "nothing_to_do" }, { promote }));
  const folded = $("details");
  expect(folded?.hasAttribute("open")).toBe(false);
  expect(folded?.querySelector("summary")?.textContent).toContain("1 commit on main waits to be promoted");
  expect(page()).toContain("GitHub has 2 commits that Forgejo doesn't have.");
  expect(folded?.textContent).not.toContain("GitHub has 2 commits");
});

test.each([
  ["local_changes", "a pull would replace your changes"],
  ["in_the_way", "pull again. Or the pull can wait"],
])("a pull refused because of files has its own words: %s", async (kind, words) => {
  await open(syncOf({ kind: "pull", commits: 1 }));
  backend.replies.git_sync_pull = () => Promise.reject({ kind, message: "In the way:\nnotes.txt" });
  await use("Pull 1 commit from Forgejo");
  expect(alerts()).toContain("notes.txt");
  expect(alerts()).toContain(words);
  expect(alerts()).not.toContain("try again");
  expect(alerts()).not.toContain("stay on this branch");
});

const MAIN = branchOf("main", { is_default: true });
const TOPIC = branchOf("topic", { is_current: true });
const OLD = branchOf("old", { upstream: { name: named("origin/old"), standing: "gone" } });
const THERE = branchOf("origin/fresh", { is_remote: true });

async function openMenu(branches: Branch[] = [MAIN, OLD, TOPIC, THERE]) {
  await open(syncOf({ kind: "nothing_to_do" }));
  backend.replies.git_branches = () => ({ branches, more: false });
  await use("Branch: topic");
}

test("the branch menu searches and switches by keyboard", async () => {
  await openMenu();
  expect(document.activeElement).toBe(search());
  type(search() as HTMLInputElement, "MAI");
  expect(all("li").map((row) => textIn(row.querySelector("button")))).toEqual(["main"]);
  backend.replies.git_branch_switch = () => ({ note: "a hook's text", differ: [named("odd.txt")] });
  backend.now(syncOf({ kind: "nothing_to_do" }, { branch: named("main") }));
  await use("main");
  expect(backend.given("git_branch_switch")).toEqual([{ repository: MOONSEED.id, branch: MAIN.name.id }]);
  expect(search()).toBeNull();
  expect(document.activeElement).toBe(button("Branch: main"));
  expect(page()).toContain("You are on main now.");
  expect(page()).toContain("odd.txt");
  expect(page()).toContain("a hook's text");
});

test("Escape closes the branch menu and gives the focus back", async () => {
  await openMenu();
  press("Escape");
  expect(search()).toBeNull();
  expect(document.activeElement).toBe(button("Branch: topic"));
});

test("a refused switch keeps the menu open and shows the whole text", async () => {
  await openMenu();
  const message = "Stopped in the middle.\n\nPut them back:\ngit restore a";
  backend.replies.git_branch_switch = () => Promise.reject({ kind: "other", message });
  await use("main");
  expect($("[role=alert]")?.textContent).toContain(message);
  expect(search()).not.toBeNull();
  backend.replies.git_branch_switch = () => Promise.reject({ kind: "local_changes", message: "notes.txt" });
  await use("main");
  expect(alerts()).toContain("notes.txt");
  expect(alerts()).toContain("You can commit them on this branch");
});

const CREATE = "Create the branch and switch to it";

test("a branch is made here from a server's, and switched to", async () => {
  await openMenu();
  await use("Make a branch here from origin/fresh");
  expect(document.activeElement).toBe(nameField());
  expect(nameField().value).toBe("fresh");
  backend.replies.git_branch_create = () => ({ switched: { note: null, differ: [] } });
  await use(CREATE);
  expect(backend.given("git_branch_create")).toEqual([
    { repository: MOONSEED.id, name: "fresh", start: THERE.name.id },
  ]);
  expect(page()).toContain("Created fresh, and you are on it now.");
  expect(search()).toBeNull();
  expect(document.activeElement).toBe(button("Branch: topic"));
});

test("a new branch whose switch is refused is said to exist, beside the form", async () => {
  await openMenu();
  type(nameField(), "fresh");
  const not_switched = { kind: "local_changes", message: "In the way:\nnotes.txt" };
  backend.replies.git_branch_create = () => ({ not_switched });
  await use(CREATE);
  const form = $("form");
  expect(textIn(form)).toContain("Created fresh, but the switch to it was refused. You are still on topic.");
  expect(textIn(form)).toMatch(/To switch to it later, choose it in the list above\.$/);
  expect(textIn(form)).toContain("notes.txt");
  expect(textIn(form)).toContain("You can commit them on this branch");
  expect(nameField().value).toBe("");

  backend.replies.git_branch_create = () => Promise.reject({ kind: "other", message: "There is one already." });
  type(nameField(), "old");
  await use(CREATE);
  expect(textIn($("form [role=alert]"))).toContain("There is one already.");
  expect(nameField().value).toBe("old");
});

test("a branch is deleted only after a question that starts on Cancel", async () => {
  await openMenu();
  // Neither the current nor the default branch.
  expect(buttons().filter((label) => label === "Delete…").length).toBe(1);
  const asking = later<unknown>();
  backend.replies.git_branch_ask_delete = () => asking.promise;
  await use("Delete old…");
  expect(page()).toContain("Asking the servers");
  await use("Stop asking");
  expect(backend.given("git_branch_stop")).toEqual([{ repository: MOONSEED.id }]);
  asking.resolve(question("t1", 0));
  await settle();
  expect(textIn($("dialog h2"))).toBe("Delete old?");
  expect(document.activeElement).toBe(button("Cancel"));

  // It changed meanwhile, so the owner is asked again.
  backend.replies.git_branch_ask_delete = () => question("t2", 1);
  backend.replies.git_branch_delete = ({ token }) =>
    token === "t2"
      ? { commit: "c0ffee", bring_back: "git branch old c0ffee", about: "This brings it back:" }
      : Promise.reject({ kind: "ask_again", message: "Changed." });
  await use("Delete the branch");
  expect(textIn($("dialog h2"))).toBe("Delete old, and 1 commit with it?");
  expect(document.activeElement).toBe(button("Cancel"));
  await use("Delete the branch");
  expect(page()).toContain("This brings it back:");
  expect(page()).toContain("git branch old c0ffee");
  expect(backend.given("git_branch_delete").map((given) => given.token)).toEqual(["t1", "t2"]);
});

test("names are only ever text", async () => {
  const odd = branchOf("<img src=x>\u202egpj");
  await openMenu([odd]);
  expect(textIn($("li button"))).toBe("<img src=x>\\u{202e}gpj");
  expect($("img")).toBeNull();
});

test("a look that fails keeps the control, and can be tried again", async () => {
  await open(syncOf({ kind: "nothing_to_do" }));
  const reply = backend.replies.git_sync_look;
  backend.replies.git_sync_look = () => Promise.reject({ kind: "other", message: "The folder is not answering." });
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(alerts()).toContain("The folder is not answering.");
  if (reply) backend.replies.git_sync_look = reply;
  await use("Look again");
  expect(alerts()).toBe("");
});

/** Leaves the control, as going to another page or repository does. */
async function leave() {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
}

/** A push that is still running, on a control that has just been opened. */
async function startPush() {
  await open(syncOf({ kind: "push", commits: 1 }));
  const pushing = later<unknown>();
  backend.replies.git_sync_push = () => pushing.promise;
  await use("Push 1 commit to Forgejo");
  return pushing;
}

const HOOK = "A hook on the server refused it.";

async function pushFailsAfterLeaving() {
  const pushing = await startPush();
  await leave();
  pushing.reject({ kind: "other", message: HOOK });
  await settle();
}

const PUSHED = { branch: named("topic"), now_follows: false, note: null };

test("a push that fails after the owner left is told on return, with its branch, and only until they leave", async () => {
  await pushFailsAfterLeaving();
  // As after a refused push, nothing is known of the server now. A fetch of Rook's own would clear the message.
  await open(syncOf({ kind: "fetch" }, { branch: named("main") }));
  expect(alerts()).toContain(`On branch topic: ${HOOK}`);
  expect(backend.count("git_sync_fetch")).toBe(0);
  await leave();
  await open(syncOf({ kind: "fetch" }));
  expect(alerts()).toBe("");
  expect(backend.count("git_sync_fetch")).toBe(1);
});

test("a success that the owner saw is not shown again", async () => {
  await open(syncOf({ kind: "push", commits: 1 }));
  backend.replies.git_sync_push = () => PUSHED;
  await use("Push 1 commit to Forgejo");
  expect(page()).toContain("Pushed topic to Forgejo.");
  await leave();
  await open(syncOf({ kind: "nothing_to_do" }));
  expect(page()).not.toContain("Pushed topic");
});

test("a success that comes after the owner left is told on return, once", async () => {
  const pushing = await startPush();
  await leave();
  pushing.resolve(PUSHED);
  await settle();
  await open(syncOf({ kind: "nothing_to_do" }));
  expect(page()).toContain("On branch topic: Pushed topic to Forgejo.");
  await leave();
  await open(syncOf({ kind: "nothing_to_do" }));
  expect(page()).not.toContain("Pushed topic");
});

test("a result is kept if the owner leaves before anything is on screen", async () => {
  await pushFailsAfterLeaving();
  const opening = open(syncOf({ kind: "push", commits: 1 }));
  backend.replies.git_sync_look = () => new Promise(() => {});
  await opening;
  await leave();
  await open(syncOf({ kind: "push", commits: 1 }));
  expect(alerts()).toContain(HOOK);
});

test("a fetch that fails after the owner left names no branch, since it is about none", async () => {
  await open(syncOf({ kind: "nothing_to_do" }));
  const fetching = later<unknown>();
  backend.replies.git_sync_fetch = () => fetching.promise;
  await use(FETCH);
  await leave();
  fetching.reject({ kind: "other", message: "No server." });
  await settle();
  await open(syncOf({ kind: "nothing_to_do" }));
  expect(alerts()).toBe("! No server.");
});

/** Leaves while the pull, push or question that `start` began waits for its answer. */
async function answerAfterLeaving(command: string, answer: "resolve" | "reject", value: unknown, start: () => Promise<void>) {
  const waiting = later<unknown>();
  backend.replies[command] = () => waiting.promise;
  await start();
  await leave();
  waiting[answer](value);
  await settle();
}

const ASK_AGAIN = { kind: "ask_again", message: "Not asked." };
const toForce = () => open(syncOf(BOTH, { force: { never: null } }));

test.each<[string, () => Promise<void>]>([
  [
    "a pull",
    async () => {
      await open(syncOf({ kind: "pull", commits: 1 }));
      await answerAfterLeaving("git_sync_pull", "reject", ASK_AGAIN, () => use("Pull 1 commit from Forgejo"));
    },
  ],
  [
    "a force-push",
    async () => {
      await toForce();
      backend.replies.git_sync_ask_force = () => question("t1");
      await use(REPLACE);
      await answerAfterLeaving("git_sync_force_push", "reject", ASK_AGAIN, () => use("Replace the branch"));
    },
  ],
  [
    "the facts for a force-push",
    async () => {
      await toForce();
      await answerAfterLeaving("git_sync_ask_force", "resolve", question("t1"), () => use(REPLACE));
    },
  ],
  [
    "a push of a repository that may be only on GitHub",
    async () => {
      await open(syncOf({ kind: "push", commits: 1 }));
      const unconfirmed = { kind: "confirm_github_only", message: "Not confirmed." };
      await answerAfterLeaving("git_sync_push", "reject", unconfirmed, () => use("Push 1 commit to Forgejo"));
    },
  ],
])("a question that comes up after the owner left becomes a plain message: %s", async (_, leaveWithQuestion) => {
  await leaveWithQuestion();
  await open(syncOf({ kind: "fetch" }));
  expect(alerts()).toContain("On branch topic: Nothing was pulled, pushed or replaced, because Rook had a question");
  expect(alerts()).toContain("Press the button again.");
  expect($("dialog")).toBeNull();
  expect(backend.count("git_sync_fetch")).toBe(0);
});

test.each<[string, () => Promise<void>]>([
  [
    "a fetch that failed",
    async () => {
      await open(syncOf({ kind: "nothing_to_do" }));
      await answerAfterLeaving("git_sync_fetch", "reject", { kind: "other", message: "No server." }, () => use(FETCH));
    },
  ],
  [
    "a success",
    async () => {
      const pushing = await startPush();
      await leave();
      pushing.resolve(PUSHED);
      await settle();
    },
  ],
  [
    "a Stop that failed",
    async () => {
      await startPush();
      await answerAfterLeaving("git_sync_stop", "reject", { kind: "other", message: "Not stopped." }, () => use("Stop"));
    },
  ],
])("the automatic fetch is not held back by %s", async (_, leaveWith) => {
  await leaveWith();
  await open(syncOf({ kind: "fetch" }));
  expect(backend.count("git_sync_fetch")).toBe(1);
});

test("a push that fails after the owner came back is shown there, and not again", async () => {
  const pushing = await startPush();
  await leave();
  await open(syncOf({ kind: "push", commits: 1 }, { running: { host: "forgejo", doing: "push", can_stop: true } }));
  pushing.reject({ kind: "other", message: HOOK });
  await settle();
  expect(alerts()).toContain(HOOK);
  await leave();
  await open(syncOf({ kind: "push", commits: 1 }));
  expect(alerts()).toBe("");
});

test("a failed push is told only for its own repository and host", async () => {
  await pushFailsAfterLeaving();
  await open(syncOf({ kind: "push", commits: 1 }), "forgejo", PEBBLE);
  expect(alerts()).toBe("");
  await leave();
  await open(syncOf({ kind: "push", commits: 1 }), "github");
  expect(alerts()).toBe("");
  await leave();
  await open(syncOf({ kind: "push", commits: 1 }));
  expect(alerts()).toContain(HOOK);
});

test("uncommitted changes can be put aside from a refused pull", async () => {
  await open(syncOf({ kind: "pull", commits: 1 }));
  backend.replies.git_sync_pull = () => Promise.reject({ kind: "local_changes", message: "In the way:\nnotes.txt" });
  await use("Pull 1 commit from Forgejo");
  expect(alerts()).toContain("notes.txt");

  button("Put changes aside…").focus();
  press(" ");
  await settle();
  const field = $<HTMLInputElement>("input[type=text]") as HTMLInputElement;
  expect(field).toBeTruthy();
  type(field, "before pull");
  backend.replies.git_stash_put_aside = () => ({
    stash: { commit: "s1", title: "On topic: before pull", time: 0 },
    copies: [],
    private: [],
    stayed: [],
    still_staged: null,
  });
  press("Enter");
  await vi.waitFor(() => expect(backend.given("git_stash_put_aside")).toEqual([{ repository: MOONSEED.id, name: "before pull" }]));
  await vi.waitFor(() => expect(page()).toContain("Put the changes aside"));
});

test("an ignored file in the way is not offered to be put aside", async () => {
  await open(syncOf({ kind: "pull", commits: 1 }));
  backend.replies.git_sync_pull = () => Promise.reject({ kind: "in_the_way", message: "In the way:\nnotes.txt" });
  await use("Pull 1 commit from Forgejo");
  expect(alerts()).toContain("notes.txt");
  expect(buttons()).not.toContain("Put changes aside…");
});

