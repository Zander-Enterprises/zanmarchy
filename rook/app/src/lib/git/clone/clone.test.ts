// Tests for the clone dialog: everything by keyboard, what starts a clone and
// what stops it, and the two hosts.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { MOONSEED, screenOf } from "../frame/fixtures/backend";
import GitView from "../frame/GitView.svelte";
import { choiceOf, CloneBackend, entryOf, listOf, offerOf, ROCKET } from "./fixtures/backend";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  clearMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 8; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const dialog = () => $("dialog");
const words = () => textIn(dialog());
const alerts = () => all("dialog [role=alert]").map(textIn).join(" ");
const rows = () => all("dialog li button").map(textIn);
const buttons = () => all("dialog button").map(textIn);
const button = (label: string) => {
  const found = all("button").find((one) => textIn(one).startsWith(label));
  if (!found) throw new Error(`no button "${label}" in ${all("button").map(textIn).join(", ")}`);
  return found as HTMLButtonElement;
};

/** A key as a browser handles it, which turns Enter on a button into a click. */
function press(key: string) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  focused?.dispatchEvent(event);
  if (key === "Enter" && !event.defaultPrevented && focused instanceof HTMLButtonElement) focused.click();
  flushSync();
}

async function use(label: string) {
  button(label).focus();
  press("Enter");
  await settle();
}

async function escape() {
  press("Escape");
  await settle();
}

async function start(backend: CloneBackend) {
  shown = mount(GitView, { target: document.body, props: {} });
  await settle();
  return backend;
}

/** The dialog, opened from the repository switcher. */
async function open(backend = new CloneBackend()) {
  await start(backend);
  await use("Repository:");
  await use("Clone a repository…");
  return backend;
}

async function chooseHost(host: string) {
  const list = $<HTMLSelectElement>("dialog select") as HTMLSelectElement;
  list.value = host;
  list.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
}

test("a repository is found, cloned and selected by keyboard alone", async () => {
  const backend = new CloneBackend();
  backend.clones();
  await open(backend);
  const search = $<HTMLInputElement>("dialog input[type=search]") as HTMLInputElement;
  expect(document.activeElement).toBe(search);
  expect(textIn($("dialog h2"))).toBe("Clone a repository");
  expect(rows()).toEqual([
    "o/rocket private About o/rocket",
    "o/moonseed public, already on this PC About o/moonseed",
  ]);

  search.value = " ROCK ";
  search.dispatchEvent(new Event("input", { bubbles: true }));
  await settle();
  expect(rows()).toEqual(["o/rocket private About o/rocket"]);
  expect(words()).toContain("1 repository");

  await use("o/rocket");
  expect(backend.args("git_clone_choose")).toEqual([{ host: "forgejo", list: 1, index: 0 }]);
  // Not on a button, so a second Enter starts nothing.
  expect(document.activeElement).toBe($("dialog h3"));
  press("Enter");
  expect(words()).toContain("o/rocket on Forgejo. Folder: ~/Documents/Projects/rocket");
  expect(backend.count("git_clone_start")).toBe(0);

  await use("Clone from Forgejo");
  expect(backend.args("git_clone_start")).toEqual([{ number: 7, host: "forgejo", attempt: expect.any(Number) }]);
  expect(dialog()).toBeNull();
  expect($("[role=status]")?.textContent).toBe("rocket on Forgejo");
  expect(backend.saved[backend.saved.length - 1]).toEqual({ host: "forgejo", repository: ROCKET.id });
  expect(document.activeElement).toBe(button("Repository:"));
});

test("Escape before starting starts nothing, and gives the focus back", async () => {
  const backend = await open();
  await escape();
  expect(dialog()).toBeNull();
  expect(document.activeElement).toBe(button("Repository:"));

  await use("Repository:");
  await use("Clone a repository…");
  await use("o/rocket");
  await escape();
  expect(dialog()).toBeNull();
  expect(backend.count("git_clone_start")).toBe(0);
  expect(backend.count("git_clone_stop")).toBe(0);
});

test("choosing a repository that is on this PC opens it", async () => {
  const backend = new CloneBackend(screenOf([MOONSEED, ROCKET], "forgejo", ROCKET));
  await open(backend);
  await use("o/moonseed");
  expect(dialog()).toBeNull();
  expect($("[role=status]")?.textContent).toBe("Moonseed on Forgejo");
  expect(backend.count("git_clone_choose")).toBe(0);
});

test("a host that is not set up does not hide the other", async () => {
  const backend = new CloneBackend();
  const list = backend.replies.git_clone_list;
  backend.replies.git_clone_list = (args) =>
    args.host === "forgejo" ? { problem: { kind: "not_set_up", why: "no token" } } : list?.(args);
  await open(backend);
  expect(words()).toContain("Forgejo is not set up");

  await chooseHost("github");
  expect(rows()).toEqual(["o/comet private About o/comet"]);
  expect(words()).not.toContain("not set up");

  await chooseHost("forgejo");
  expect(words()).toContain("Forgejo is not set up");
  backend.replies.git_clone_list = list as NonNullable<typeof list>;
  await use("Try again");
  expect(rows()).toHaveLength(2);
  expect(document.activeElement).toBe($("dialog input[type=search]"));
});

test("Forgejo's repository is offered first, and Rook says when it cannot tell", async () => {
  const backend = new CloneBackend();
  backend.replies.git_clone_choose = () => choiceOf([offerOf("forgejo"), offerOf("github")]);
  await open(backend);
  await chooseHost("github");
  await use("o/comet");
  expect(words()).toContain("Forgejo has this repository too");
  expect(buttons()).toEqual(["Clone from Forgejo", "Clone from GitHub", "Back to the list", "Cancel"]);

  await use("Back to the list");
  expect(document.activeElement).toBe($("dialog input[type=search]"));
  backend.replies.git_clone_choose = () => choiceOf([offerOf("github")], "Forgejo did not answer");
  await use("o/comet");
  expect(words()).toContain("Rook can't tell whether Forgejo has this repository too: Forgejo did not answer");
  expect(words()).not.toContain("has this repository too, or one");
});

test("a repository that cannot be cloned says why and has no button to clone it", async () => {
  const backend = new CloneBackend();
  const refused = "~/Documents/Projects/rocket is there already, so nothing was cloned.";
  backend.replies.git_clone_choose = () => choiceOf([offerOf("forgejo", { refused })]);
  await open(backend);
  await use("o/rocket");
  expect(words()).toContain(refused);
  expect(buttons()).toEqual(["Back to the list", "Cancel"]);
});

test("closing the dialog during a clone says that it stops it, and does", async () => {
  const backend = new CloneBackend();
  const running = later();
  backend.replies.git_clone_start = () => running.promise;
  await open(backend);
  await use("o/rocket");
  await use("Clone from Forgejo");
  expect(words()).toContain("Cloning o/rocket from Forgejo into ~/Documents/Projects/rocket.");
  expect(words()).toContain("Escape or “Stop the clone” ends it. Rook never clones in the background.");
  await emit("rook://git-clone", { part: "receiving", percent: 40 });
  await settle();
  expect(words()).toContain("Receiving: 40%");
  expect($("dialog progress")?.getAttribute("value")).toBe("40");

  await escape();
  await escape();
  const [{ attempt }] = backend.args("git_clone_start") as [{ attempt: number }];
  expect(backend.args("git_clone_stop")).toEqual([{ attempt }]);
  expect(words()).toContain("Stopping…");

  running.reject({ kind: "stopped", message: "Stopped. Nothing was cloned." });
  await settle();
  expect(alerts()).toContain("Stopped. Nothing was cloned.");
  await escape();
  expect(dialog()).toBeNull();
  expect(backend.count("git_clone_stop")).toBe(1);
});

test("a dialog that goes away with its page stops the clone", async () => {
  const backend = new CloneBackend();
  backend.replies.git_clone_start = () => new Promise(() => {});
  await open(backend);
  await use("o/rocket");
  await use("Clone from Forgejo");
  await unmount(shown as NonNullable<typeof shown>);
  shown = undefined;
  expect(backend.count("git_clone_stop")).toBe(1);
});

/** A clone that runs until the test ends it. */
async function cloning() {
  const backend = new CloneBackend();
  backend.replies.git_clone_start = () => new Promise(() => {});
  await open(backend);
  await use("o/rocket");
  await use("Clone from Forgejo");
  return backend;
}

test("pressing Stop the clone stops that clone", async () => {
  const backend = await cloning();
  await use("Stop the clone");
  const [{ attempt }] = backend.args("git_clone_start") as [{ attempt: number }];
  expect(backend.args("git_clone_stop")).toEqual([{ attempt }]);
  expect(buttons()).toEqual(["Stopping…"]);
});

test("a dialog that is closed any other way goes away and stops the clone", async () => {
  const backend = await cloning();
  $<HTMLDialogElement>("dialog")?.close();
  await settle();
  expect(dialog()).toBeNull();
  expect(backend.count("git_clone_stop")).toBe(1);
  expect(document.activeElement).toBe(button("Repository:"));
});

// The stop can come too late. The page then stays where the owner left it.
test.each([false, true])("a clone that succeeds after its dialog was closed, submodules %s", async (submodules) => {
  const backend = new CloneBackend();
  const answer = later();
  backend.replies.git_clone_start = () => answer.promise;
  await open(backend);
  await use("o/rocket");
  await use("Clone from Forgejo");
  $<HTMLDialogElement>("dialog")?.close();
  await settle();
  const saved = backend.saved.length;
  const shownBefore = $("[role=status]")?.textContent;
  expect(shownBefore).toBe("Moonseed on Forgejo");

  backend.replies.git_look = () => screenOf([MOONSEED, ROCKET], "forgejo", MOONSEED);
  answer.resolve({ repository: ROCKET.id, has_submodules: submodules });
  await settle();

  expect($("[role=status]")?.textContent).toBe(shownBefore);
  expect(backend.saved).toHaveLength(saved);
});

test("choosing says what is being checked until the answer is there", async () => {
  const backend = new CloneBackend();
  const answer = later();
  backend.replies.git_clone_choose = () => answer.promise;
  await open(backend);
  // There before the text changes, so that a screen reader says the change.
  const status = $("dialog p[role=status]");
  expect(textIn(status)).toBe("2 repositories");

  await use("o/rocket");
  expect($("dialog p[role=status]")).toBe(status);
  expect(textIn(status)).toBe("Checking o/rocket…");
  await use("o/rocket");
  expect(backend.count("git_clone_choose")).toBe(1);

  answer.resolve(choiceOf([offerOf("forgejo")]));
  await settle();
  expect(textIn($("dialog h3"))).toBe("o/rocket");
});

test("an answer about the host that was left is dropped, also a refusal", async () => {
  const backend = new CloneBackend();
  const answers = [later(), later()];
  let asked = 0;
  backend.replies.git_clone_choose = () => answers[asked++]?.promise;
  await open(backend);

  for (const answer of answers) {
    await chooseHost("forgejo");
    await use("o/rocket");
    await chooseHost("github");
    expect(textIn($("dialog p[role=status]"))).toBe("1 repository");
    if (answer === answers[0]) answer.resolve(choiceOf([offerOf("forgejo")]));
    else answer.reject("out of date");
    await settle();
    expect($("dialog h3")).toBeNull();
    expect(rows()).toEqual(["o/comet private About o/comet"]);
    expect(alerts()).toBe("");
  }
  expect(backend.count("git_clone_choose")).toBe(2);
});

test("a list that could not be asked for can be asked for again", async () => {
  const backend = new CloneBackend();
  const list = backend.replies.git_clone_list as NonNullable<typeof backend.replies.git_clone_list>;
  backend.replies.git_clone_list = () => Promise.reject("Rook made a mistake");
  await open(backend);
  expect(alerts()).toContain("Rook made a mistake");
  expect(rows()).toEqual([]);

  backend.replies.git_clone_list = list;
  await use("Try again");
  expect(rows()).toHaveLength(2);
  expect(alerts()).toBe("");
  expect(document.activeElement).toBe($("dialog input[type=search]"));
});

test("a repository that is on this PC is offered with no folder, which may have another name", async () => {
  const backend = new CloneBackend();
  backend.replies.git_clone_choose = () => choiceOf([offerOf("forgejo", { here: MOONSEED.id }), offerOf("github")]);
  await open(backend);
  await use("o/rocket");
  const [here, there] = all("dialog section").map(textIn);
  expect(here).toContain("o/rocket on Forgejo. Already on this PC.");
  expect(here).not.toContain("Folder");
  expect(there).toContain("o/rocket on GitHub. Folder: ~/Documents/Projects/rocket");
});

test("the name of a chosen repository is described by what each host offers", async () => {
  const backend = new CloneBackend();
  backend.replies.git_clone_choose = () =>
    choiceOf([offerOf("forgejo", { here: MOONSEED.id }), offerOf("github", { refused: "The folder is taken." })]);
  await open(backend);
  await use("o/rocket");

  const ids = $("dialog h3")?.getAttribute("aria-describedby")?.split(" ") ?? [];
  const said = ids.map((id) => textIn(document.getElementById(id)));
  expect(said).toEqual([
    "o/rocket on Forgejo. Already on this PC.",
    "o/rocket on GitHub. Folder: ~/Documents/Projects/rocket ! The folder is taken.",
  ]);
});

test("the dialog starts on the host that the Git page has", async () => {
  const backend = await open(new CloneBackend(screenOf([MOONSEED], "github", MOONSEED)));
  expect($<HTMLSelectElement>("dialog select")?.value).toBe("github");
  expect(rows()).toEqual(["o/comet private About o/comet"]);
  expect(backend.args("git_clone_list")).toEqual([{ host: "github" }]);
});

test("a clone with submodules says that they were not fetched before it closes", async () => {
  const backend = new CloneBackend();
  backend.clones(true);
  await open(backend);
  await use("o/rocket");
  await use("Clone from Forgejo");
  expect(words()).toContain("which Rook did not fetch");
  expect(words()).toContain("git submodule update --init");
  expect($("[role=status]")?.textContent).toBe("rocket on Forgejo");
  expect(document.activeElement).toBe(button("Close"));
  await use("Close");
  expect(dialog()).toBeNull();
});

test("the page with no repository opens the dialog, and text from a server stays text", async () => {
  const backend = new CloneBackend(screenOf([]));
  const description = { text: "<img src=x> \u202eevil", cut: true };
  backend.replies.git_clone_list = () => listOf([entryOf("o/odd", { description })], { whole: false });
  await start(backend);
  await use("Clone a repository…");
  expect($("dialog img")).toBeNull();
  expect(rows()).toEqual(["o/odd private <img src=x> \\u{202e}evil…"]);
  expect(words()).toContain("Forgejo has more repositories than Rook read");
});
