// Tests for the warning while a model works: that it comes and goes by itself,
// that the yes looks again, and that every action which changes files or
// branches waits for a yes meanwhile.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { type Component, flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../chat/fixtures/backend";
import { CHAT_EVENT } from "../chat/protocol";
import { gate, WARNING } from "./atWork.svelte";
import { ChangesBackend, changeOf, LAST, lookOf } from "./changes/fixtures/backend";
import ChangesView from "./changes/ChangesView.svelte";
import { MOONSEED } from "./frame/fixtures/backend";
import { Frame } from "./frame/frame.svelte";
import { fileOf, MergeBackend, mergingOf, NOTHING, stateOf } from "./merge/fixtures/backend";
import type { MergeState } from "./merge/protocol";
import { branchOf, syncOf } from "./sync/fixtures/backend";
import type { SyncLook } from "./sync/protocol";
import { outcomes } from "./sync/sync.svelte";
import SwitchRefused from "./sync/SwitchRefused.svelte";
import SyncControl from "./sync/SyncControl.svelte";
import WorkQuestion from "./WorkQuestion.svelte";

let shown: ReturnType<typeof mount>[] = [];
/** Whether a model works in the folder, as the backend says. */
let working = false;
let repositories = 0;

afterEach(async () => {
  for (const one of shown.reverse()) await unmount(one);
  shown = [];
  await settle();
  outcomes.clear();
  working = false;
  clearMocks();
  vi.restoreAllMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 8; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const nameOfButton = (one: HTMLElement) => one.getAttribute("aria-label") ?? textIn(one);
const button = (label: string) => {
  const found = all("button").find((one) => nameOfButton(one) === label);
  if (!found) throw new Error(`no button "${label}" in ${all("button").map(nameOfButton).join(", ")}`);
  return found as HTMLButtonElement;
};
const dialog = () => document.querySelector("dialog");
const title = () => textIn(document.querySelector("dialog h2"));
const warning = () => textIn(document.querySelector("dialog .warning"));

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

async function click(selector: string) {
  const found = document.querySelector<HTMLButtonElement>(selector);
  if (!found) throw new Error(`no ${selector}`);
  found.click();
  await settle();
}

async function type(selector: string, text: string) {
  const field = document.querySelector<HTMLInputElement>(selector) as HTMLInputElement;
  field.value = text;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
}

function show(component: Component<any>, props: Record<string, unknown> = {}) {
  shown.push(mount(component, { target: document.body, props }));
}

const chatEnded = () => emit(CHAT_EVENT, { session: 1, seq: 1, type: "ended" });

interface Calls {
  calls: { command: string }[];
}
const count = (backend: Calls, command: string) => backend.calls.filter((call) => call.command === command).length;

const STAGED = changeOf("a", { staged: "modified", unstaged: null });

/** The Changes view of a repository of its own, with a stash and, unless said, one staged file. */
async function changes(more: Parameters<typeof lookOf>[1] = {}, files = [STAGED]) {
  const repository = `at-work-${++repositories}`;
  const backend = new ChangesBackend(lookOf(files, more));
  backend.replies.git_stash_list = () => [{ commit: "stash-1", title: "On topic: wip", time: 0 }];
  backend.replies.git_model_works = () => working;
  show(WorkQuestion);
  show(ChangesView, { id: repository, name: "Moonseed", host: "forgejo", frame: {} });
  await settle();
  return backend;
}

async function sync(look: SyncLook, state: MergeState = NOTHING) {
  const backend = new MergeBackend(state, look);
  backend.replies.git_model_works = () => working;
  backend.replies.git_branches = () => ({ branches: [branchOf("sprout")], more: false });
  show(WorkQuestion);
  show(SyncControl, { frame: new Frame(), id: MOONSEED.id, name: MOONSEED.name, host: "forgejo" });
  await settle();
  return backend;
}

interface Action {
  name: string;
  /** Gets to just before the press. */
  open: () => Promise<Calls>;
  press: () => Promise<void>;
  command: string;
  title: string;
}

const NOTHING_NEW = syncOf({ kind: "nothing_to_do" });
const MERGING = stateOf(mergingOf([]), { finish: 3 });

const ACTIONS: Action[] = [
  {
    name: "a commit",
    open: async () => {
      const backend = await changes();
      await type("input[type=text]", "Add a moon");
      return backend;
    },
    press: () => use("Commit to topic"),
    command: "git_commit",
    title: "Commit?",
  },
  {
    name: "putting changes aside",
    open: async () => {
      const backend = await changes();
      await use("Put changes aside…");
      return backend;
    },
    press: () => use("Put changes aside"),
    command: "git_stash_put_aside",
    title: "Put changes aside?",
  },
  {
    name: "restoring a stash",
    open: async () => {
      const backend = await changes();
      await click("button.stash");
      return backend;
    },
    press: () => use("Restore stash"),
    command: "git_stash_restore",
    title: "Restore stash?",
  },
  {
    name: "a pull",
    open: () => sync(syncOf({ kind: "pull", commits: 1 })),
    press: () => click(".step > button"),
    command: "git_sync_pull",
    title: "Pull?",
  },
  {
    name: "a switch of branch",
    open: async () => {
      const backend = await sync(NOTHING_NEW);
      await click("button.git-segment");
      return backend;
    },
    press: () => use("sprout"),
    command: "git_branch_switch",
    title: "Switch branch?",
  },
  {
    name: "a new branch",
    open: async () => {
      const backend = await sync(NOTHING_NEW);
      await click("button.git-segment");
      await type("form input", "leaf");
      return backend;
    },
    press: () => use("Create the branch and switch to it"),
    command: "git_branch_create",
    title: "Create the branch and switch?",
  },
  {
    name: "an abort that loses nothing",
    open: async () => {
      const backend = await sync(NOTHING_NEW, MERGING);
      backend.replies.git_merge_ask_abort = () => null;
      return backend;
    },
    press: () => use("Abort the merge…"),
    command: "git_merge_abort",
    title: "Abort the merge?",
  },
  {
    name: "finishing a merge",
    open: () => sync(NOTHING_NEW, MERGING),
    press: () => use("Finish the merge"),
    command: "git_merge_finish",
    title: "Finish the merge?",
  },
  {
    name: "putting changes aside after a refused switch",
    open: async () => {
      const backend = new ChangesBackend(lookOf([]));
      backend.replies.git_model_works = () => working;
      show(WorkQuestion);
      show(SwitchRefused, { kind: "local_changes", message: "Changes are in the way.", repository: "refused" });
      await use("Put changes aside…");
      return backend;
    },
    press: () => use("Put changes aside"),
    command: "git_stash_put_aside",
    title: "Put changes aside?",
  },
];

test.each(ACTIONS)("$name runs at once while no model works there", async ({ open, press, command }) => {
  const backend = await open();
  await press();
  expect(dialog()).toBeNull();
  expect(count(backend, command)).toBe(1);
});

test.each(ACTIONS)("$name asks while a model works there, and Enter is no yes", async (action) => {
  const backend = await action.open();
  working = true;
  await action.press();
  expect(title()).toBe(action.title);
  expect(warning()).toContain(WARNING);
  expect(document.activeElement).toBe(button("Cancel"));
  await use("Cancel");
  expect(count(backend, action.command)).toBe(0);

  await action.press();
  const yes = title().slice(0, -1);
  await use(yes);
  expect(count(backend, action.command)).toBe(0);
  await use(yes, " ");
  expect(dialog()).toBeNull();
  expect(count(backend, action.command)).toBe(1);
});

/** Actions that ask anyway: the warning is in their own question. */
const ASKED: { name: string; ask: () => Promise<unknown> }[] = [
  {
    name: "a discard",
    ask: async () => {
      await changes({}, [changeOf("a")]);
      const row = document.querySelector("li > button.file") as HTMLElement;
      row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
      await settle();
      await use("Discard changes…");
    },
  },
  {
    name: "an undo of the last commit",
    ask: async () => {
      await changes({ last: LAST });
      await use("Undo");
    },
  },
  {
    name: "a delete of a branch",
    ask: async () => {
      const backend = await sync(NOTHING_NEW);
      backend.replies.git_branch_ask_delete = () => ({ description: "Gone.", token: "t", lost: 0 });
      await click("button.git-segment");
      await use("Delete sprout…");
    },
  },
  {
    name: "a pull without Forgejo",
    ask: async () => {
      const backend = await sync(syncOf({ kind: "pull", commits: 1 }));
      backend.replies.git_sync_pull = () => Promise.reject({ kind: "ask_again", message: "" });
      backend.replies.git_sync_ask_pull = () => ({ description: "Forgejo is silent.", token: "t", lost: 0 });
      // No model yet, so the pull itself is not held back.
      working = false;
      await click(".step > button");
      working = true;
      await chatEnded();
      await settle();
    },
  },
  {
    name: "an abort that loses something",
    ask: async () => {
      const backend = await sync(NOTHING_NEW, stateOf(mergingOf([fileOf("f")])));
      backend.replies.git_merge_ask_abort = () => ({ description: "Loses f.", token: "t", lost: 0 });
      await use("Abort the merge…");
    },
  },
  {
    name: "the merge dialog",
    ask: async () => {
      await sync(NOTHING_NEW);
      await use("Merge a branch…");
    },
  },
];

test.each(ASKED)("the question of $name has the warning", async ({ ask }) => {
  working = true;
  await ask();
  expect(warning()).toContain(WARNING);
  expect(all("dialog")).toHaveLength(1);
});

test("the warning goes and comes by itself, with the chats", async () => {
  await changes({ last: LAST });
  await use("Undo");
  expect(warning()).toBe("");
  working = true;
  await emit(CHAT_EVENT, { session: 1, seq: 1, type: "text" });
  await settle();
  // Text alone changes nobody's work.
  expect(warning()).toBe("");
  await chatEnded();
  await settle();
  expect(warning()).toContain(WARNING);
  working = false;
  await chatEnded();
  await settle();
  expect(warning()).toBe("");
});

test("the yes looks again: a model that has begun since keeps the question open", async () => {
  const backend = await changes({ last: LAST });
  await use("Undo");
  working = true;
  await use("Yes, undo");
  expect(title()).toBe("Undo the last commit?");
  expect(warning()).toContain(WARNING);
  expect(count(backend, "git_undo")).toBe(0);
  // Now it has been seen, so it is the owner's choice.
  await use("Yes, undo");
  expect(count(backend, "git_undo")).toBe(1);
});

test("a cancel while the yes is looking stays a cancel", async () => {
  const backend = await changes({ last: LAST });
  await use("Undo");
  const look = later<boolean>();
  backend.replies.git_model_works = () => look.promise;
  await use("Yes, undo");
  await use("Cancel");
  look.resolve(false);
  await settle();
  expect(count(backend, "git_undo")).toBe(0);
});

test("if Rook can't tell, it says so and asks", async () => {
  const backend = await changes();
  backend.replies.git_model_works = () => Promise.reject({ kind: "other", message: "The folder is silent." });
  await use("Put changes aside…");
  await use("Put changes aside");
  expect(warning()).toContain("can't tell whether a model works in this folder: The folder is silent.");
  expect(count(backend, "git_stash_put_aside")).toBe(0);
});

test("nothing runs where the question can't be shown, and a second press asks no second one", async () => {
  new ChangesBackend(lookOf([])).replies.git_model_works = () => true;
  await expect(gate.pass("r", "Commit")).resolves.toBe(false);

  show(WorkQuestion);
  await settle();
  const first = gate.pass("r", "Commit");
  await expect(gate.pass("r", "Pull")).resolves.toBe(false);
  await settle();
  expect(title()).toBe("Commit?");
  // The page is left: the question is answered with no.
  await unmount(shown.pop() as ReturnType<typeof mount>);
  await expect(first).resolves.toBe(false);
});
