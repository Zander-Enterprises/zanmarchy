// Tests for the Git page's frame: its two switchers, every kind of repository
// and broken state in words, and that a late answer never shows under another name.
import { clearMocks } from "@tauri-apps/api/mocks";
import { type Component, flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import Shell from "../../shell/Shell.svelte";
import { lookOf } from "../changes/fixtures/backend";
import { commitOf, historyOf } from "../history/fixtures/backend";
import AskingView from "./fixtures/AskingView.svelte";
import {
  ELSEWHERE,
  GitBackend,
  MOONSEED,
  ORCHARD,
  PEBBLE,
  PLANET,
  screenOf,
  UNKNOWN,
} from "./fixtures/backend";
import { Frame } from "./frame.svelte";
import GitHubOnlyQuestion from "./GitHubOnlyQuestion.svelte";
import GitView from "./GitView.svelte";
import HostProblem from "./HostProblem.svelte";
import type { Host, Repository, ScreenView } from "./protocol";

const ALL = [MOONSEED, PEBBLE, PLANET, ORCHARD, ELSEWHERE, UNKNOWN];

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const page = () => document.body.textContent?.replace(/\s+/g, " ") ?? "";
const host = () => $<HTMLInputElement>("input[type=radio]:checked") as HTMLInputElement;
const where = () => $("[role=status]")?.textContent;
const about = () => $("[aria-label='About this repository']")?.textContent?.replace(/\s+/g, " ");
const rows = () => [...document.querySelectorAll<HTMLButtonElement>("li button")];
const names = () => rows().map((row) => row.textContent);
const button = (label: string) => {
  const found = [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) =>
    b.textContent?.trim().startsWith(label),
  );
  if (!found) throw new Error(`no button "${label}"`);
  return found;
};

function show(component: Component<any>, props: Record<string, unknown> = {}) {
  shown = mount(component, { target: document.body, props });
  flushSync();
}

async function open(view: ScreenView, props: Record<string, unknown> = {}): Promise<GitBackend> {
  const backend = new GitBackend(view);
  show(GitView, props);
  await vi.waitFor(() => expect(backend.count("git_look")).toBe(2));
  await vi.waitFor(() => expect(page()).not.toContain("Asking Forgejo"));
  return backend;
}

function click(label: string) {
  button(label).focus();
  button(label).click();
  flushSync();
}

function chooseHost(to: Host) {
  $<HTMLInputElement>(`input[type=radio][value=${to}]`)?.click();
  flushSync();
}

async function openList() {
  click("Repository:");
  await vi.waitFor(() => expect(document.activeElement).toBe($("input[type=search]")));
}

async function chooseRepository(repository: Repository) {
  await openList();
  rows()
    .find((row) => row.textContent === repository.name)
    ?.click();
  flushSync();
}

function press(key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  document.activeElement?.dispatchEvent(event);
  flushSync();
}

test("Git is a section, with places for changes, history and pull requests", async () => {
  const backend = new GitBackend(screenOf([MOONSEED], "forgejo", MOONSEED));
  backend.replies.git_changes_look = () => lookOf([]);
  backend.replies.git_history_look = () => historyOf([commitOf("first")]);
  show(Shell);
  click("Git");
  await vi.waitFor(() => expect(where()).toBe("Moonseed on Forgejo"));
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Changes"));
  click("History");
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("History"));
  click("Pull requests");
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Pull requests"));
  expect(button("Pull requests").getAttribute("aria-current")).toBe("page");
});

test("each switcher changes only its own choice", async () => {
  const backend = await open(screenOf(ALL, "forgejo", MOONSEED));
  chooseHost("github");
  expect(where()).toBe("Moonseed on GitHub");
  await chooseRepository(PLANET);
  expect(host().value).toBe("github");
  expect(where()).toBe("Paper Planet on GitHub");
  await vi.waitFor(() =>
    expect(backend.saved).toEqual([
      { host: "github", repository: MOONSEED.id },
      { host: "github", repository: PLANET.id },
    ]),
  );
});

test("a host without the chosen repository asks for one, and lists its own", async () => {
  const backend = await open(screenOf(ALL, "github", PLANET));
  chooseHost("forgejo");
  expect(where()).toBe("No repository chosen on Forgejo");
  expect(page()).toContain("Paper Planet is not on Forgejo.");
  expect(about()).toBeUndefined();
  await vi.waitFor(() => expect(backend.saved).toEqual([{ host: "forgejo", repository: null }]));
  await openList();
  expect(names()).toEqual(["Moonseed", "Pebble Lab", "Night Orchard", "Third Host", "Riddle"]);
  chooseHost("github");
  expect(names()).toContain("Paper Planet");
  press("Escape");
  // The choice itself was kept.
  expect(where()).toBe("Paper Planet on GitHub");
  // And so is the reason, for the next time the host doesn't list it.
  chooseHost("forgejo");
  expect(page()).toContain("Paper Planet is not on Forgejo.");
});

test("says so when a second look no longer lists the chosen repository", async () => {
  const backend = await open(screenOf(ALL, "forgejo", MOONSEED));
  backend.replies.git_look = () => screenOf([PEBBLE]);
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(where()).toBe("No repository chosen on Forgejo"));
  expect(page()).toContain("Moonseed is gone from ~/Documents/Projects.");
});

test("the search narrows the list and says how many are left", async () => {
  await open(screenOf(ALL, "github"));
  await openList();
  const search = $<HTMLInputElement>("input[type=search]") as HTMLInputElement;
  const type = (text: string) => {
    search.value = text;
    search.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  type(" PAPER ");
  expect(names()).toEqual(["Paper Planet"]);
  expect($("[role=group] [role=status]")?.textContent).toBe("1 repository");
  type("nothing like it");
  expect(names()).toEqual([]);
  expect($("[role=group] [role=status]")?.textContent).toBe("No repository has that in its name.");
});

test("both switchers work by keyboard and say their value", async () => {
  await open(screenOf(ALL, "forgejo", MOONSEED));
  // Native controls: the radios say which is chosen, the button has it in its name.
  expect(host().closest("fieldset")?.querySelector("legend")?.textContent).toBe("Host");
  expect(host().labels?.[0]?.textContent?.trim()).toBe("Forgejo");
  expect(button("Repository:").textContent).toBe("Repository: Moonseed");
  expect(button("Repository:").getAttribute("aria-expanded")).toBe("false");
  await openList();
  expect(button("Repository:").getAttribute("aria-expanded")).toBe("true");
  expect($("input[type=search]")?.closest("label")?.textContent).toContain("Search by name");
  expect(rows()[0]?.getAttribute("aria-current")).toBe("true");
  press("Escape");
  expect($("input[type=search]")).toBeNull();
  expect(document.activeElement).toBe(button("Repository:"));
  expect(where()).toBe("Moonseed on Forgejo");
  await chooseRepository(PEBBLE);
  expect(document.activeElement?.textContent).toBe("Repository: Pebble Lab");
  expect(where()).toBe("Pebble Lab on Forgejo");
  expect(document.querySelectorAll("[tabindex]").length).toBe(0);
});

test.each<[string, Repository, Host, string]>([
  ["Forgejo-first on Forgejo", MOONSEED, "forgejo", "Rook may push to Forgejo, through the remote “origin”."],
  ["Forgejo-first on GitHub", MOONSEED, "github", "Read-only. GitHub is only updated with `promote`."],
  ["no GitHub remote", PEBBLE, "github", "No network actions. This copy has no GitHub remote."],
  ["GitHub only", PLANET, "github", "Before the first push or pull request on GitHub, Rook asks you once"],
  ["on this PC, on Forgejo", ORCHARD, "forgejo", "No network actions."],
  ["on this PC, on GitHub", ORCHARD, "github", "No network actions."],
  ["a third host", ELSEWHERE, "github", "No network actions."],
  ["unknown", UNKNOWN, "github", "Read-only. Rook cannot tell whether Forgejo has a copy."],
])("says what Rook can do with a repository: %s", async (_, repository, side, words) => {
  await open(screenOf(ALL, side, repository));
  expect(about()).toContain(words);
});

test.each<[Repository, string]>([
  [MOONSEED, "Kind: Forgejo-first (Forgejo has it, or one of this name; Rook never pushes it to GitHub)"],
  [PLANET, "Kind: GitHub only (Forgejo has no repository of this name)"],
  [ORCHARD, "Kind: Only on this PC (it has no copy on a server that Rook knows of)"],
  [ELSEWHERE, "Kind: On neither Forgejo nor GitHub (it is on another server, and Rook doesn't push there)"],
  [UNKNOWN, "Kind: Unknown (Rook can't tell yet where it belongs)"],
])("says what kind a repository is: %#", async (repository, words) => {
  await open(screenOf(ALL, "github", repository));
  expect(about()).toContain(words);
});

test("warns when origin leads to GitHub, and gives a shared reason once", async () => {
  const why = "A push to origin would reach GitHub.";
  const direct: Repository = {
    ...MOONSEED,
    forgejo: { ...MOONSEED.forgejo, access: "read_only", reason: why },
    origin_warning: why,
  };
  await open(screenOf([direct], "forgejo", direct));
  expect(about()).toContain("“origin” leads to GitHub.");
  expect(about()?.split(why).length).toBe(2);
});

test("says when there are no repositories", async () => {
  await open(screenOf([]));
  expect($("h1")?.textContent).toBe("No repositories");
});

test("says when Git is missing, asks nobody, and can try again", async () => {
  const backend = new GitBackend(screenOf([MOONSEED]));
  const look = backend.replies.git_look;
  backend.replies.git_look = () => Promise.reject({ kind: "no_git", message: "Rook needs Git" });
  show(GitView);
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("Rook can't use Git"));
  expect($("[role=alert]")?.textContent).toContain("Rook needs Git");
  expect(backend.count("git_ask_forgejo")).toBe(0);
  if (look) backend.replies.git_look = look;
  click("Try again");
  await vi.waitFor(() => expect($("h1")?.textContent).toBe("Choose a repository"));
  // The button has gone, so the focus moves on.
  await vi.waitFor(() => expect(document.activeElement).toBe(host()));
  await vi.waitFor(() => expect(backend.count("git_ask_forgejo")).toBe(1));
});

test("asks Forgejo once after the first look that succeeds, also one by focus", async () => {
  const backend = new GitBackend(screenOf([MOONSEED]));
  const look = backend.replies.git_look as () => unknown;
  backend.replies.git_look = () => Promise.reject({ kind: "other", message: "no folder" });
  show(GitView);
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("no folder"));
  expect(backend.count("git_ask_forgejo")).toBe(0);
  backend.replies.git_look = look;
  for (let looks = 1; looks <= 2; looks++) {
    window.dispatchEvent(new Event("focus"));
    await vi.waitFor(() => expect($("h1")?.textContent).toBe("Choose a repository"));
    await new Promise((done) => setTimeout(done));
  }
  expect(backend.count("git_ask_forgejo")).toBe(1);
});

test("says that every push is refused until Forgejo was reached", async () => {
  const never = { reached: false, problem: { kind: "no_answer", why: "cannot connect" } } as const;
  const backend = await open(screenOf([UNKNOWN], null, null, never));
  expect(page()).toContain("Rook refuses every push until it has reached Forgejo and got its list of repositories.");
  expect($("[role=alert]")?.textContent).toContain("Forgejo can't be reached");
  expect($("[role=alert]")?.textContent).toContain("cannot connect");
  backend.replies.git_look = () => screenOf([MOONSEED]);
  click("Try again");
  await vi.waitFor(() => expect($("[role=alert]")).toBeNull());
  expect(page()).not.toContain("refuses every push");
  await vi.waitFor(() => expect(document.activeElement).toBe(host()));
});

test("can try again after the first question to Forgejo was stopped", async () => {
  const stopped = { reached: false, problem: { kind: "stopped", why: "Stopped." } } as const;
  const backend = await open(screenOf([UNKNOWN], null, null, stopped));
  expect($("[role=alert]")?.textContent).toContain("Forgejo was not asked to the end");
  const before = backend.count("git_ask_forgejo");
  click("Try again");
  await vi.waitFor(() => expect(backend.count("git_ask_forgejo")).toBe(before + 1));
});

test.each([
  ["forgejo", "not_installed", "Rook can't run its program for Forgejo", "agents/bin"],
  ["github", "not_installed", "Rook can't run its program for GitHub", "github-cli"],
  ["forgejo", "not_set_up", "Forgejo is not set up", "forgejo-api"],
  ["forgejo", "not_signed_in", "Not signed in to Forgejo", "new one"],
  ["forgejo", "no_answer", "Forgejo can't be reached", "connection"],
  ["forgejo", "bad_answer", "Forgejo gave an answer that Rook can't use", "in a browser"],
  ["github", "not_signed_in", "Not signed in to GitHub", "gh auth login"],
  ["github", "no_answer", "GitHub can't be reached", "connection"],
])("has words for a host that can't be used: %s %s", (name, trouble, title, advice) => {
  show(HostProblem, { host: name, trouble, reason: "why", isTrying: false, onretry: () => {} });
  expect($("h2")?.textContent).toContain(title);
  expect($("[role=alert]")?.textContent).toContain(advice);
});

test("many focus events during a slow look give at most one further look", async () => {
  const backend = await open(screenOf([MOONSEED], "forgejo", MOONSEED));
  const before = backend.count("git_look");
  const slow = later<ScreenView>();
  backend.replies.git_look = () => slow.promise;
  for (let events = 0; events < 20; events++) window.dispatchEvent(new Event("focus"));
  await new Promise((done) => setTimeout(done));
  expect(backend.count("git_look")).toBe(before + 1);
  const now = { ...MOONSEED, kind: "unknown", forgejo: UNKNOWN.forgejo } as const;
  backend.replies.git_look = () => screenOf([now]);
  slow.resolve(screenOf([MOONSEED]));
  // What the further look says is shown.
  await vi.waitFor(() => expect(about()).toContain("Unknown"));
  await new Promise((done) => setTimeout(done));
  expect(backend.count("git_look")).toBe(before + 2);
});

test("a look that ends after a choice leaves the choice alone", async () => {
  const backend = await open(screenOf(ALL, "forgejo", MOONSEED));
  const slow = later<ScreenView>();
  backend.replies.git_look = () => slow.promise;
  window.dispatchEvent(new Event("focus"));
  chooseHost("github");
  await chooseRepository(PLANET);
  slow.resolve(screenOf([...ALL], "forgejo", MOONSEED));
  await new Promise((done) => setTimeout(done));
  flushSync();
  expect(where()).toBe("Paper Planet on GitHub");
});

test("a view's late answer is never shown under another repository or host", async () => {
  const places = [{ id: "changes", label: "Changes", view: AskingView }];
  const asked = new Map<string, ReturnType<typeof later<string>>>();
  const backend = new GitBackend(screenOf(ALL, "forgejo", MOONSEED));
  backend.replies.test_data = ({ repository, host }) => {
    const answer = later<string>();
    asked.set(`${repository} ${host}`, answer);
    return answer.promise;
  };
  show(GitView, { places });
  const data = () => $("[data-view]")?.textContent;
  const answers = async (repository: Repository, side: Host) => {
    const key = `${repository.id} ${side}`;
    await vi.waitFor(() => expect(asked.has(key)).toBe(true));
    asked.get(key)?.resolve(key);
    await new Promise((done) => setTimeout(done));
    flushSync();
  };
  await vi.waitFor(() => expect(asked.size).toBe(1));
  await chooseRepository(PEBBLE);
  await vi.waitFor(() => expect(asked.size).toBe(2));
  chooseHost("github");
  await vi.waitFor(() => expect(asked.size).toBe(3));

  // The newest answer comes first, the older ones after it.
  await answers(PEBBLE, "github");
  expect(data()).toBe(`${PEBBLE.id} github`);
  await answers(PEBBLE, "forgejo");
  await answers(MOONSEED, "forgejo");
  expect($("h1")?.textContent).toBe("Pebble Lab");
  expect(data()).toBe(`${PEBBLE.id} github`);
  // And what a view does after its answer is for the repository it was made for.
  const acts = backend.calls.filter((call) => call.command === "test_act").map((call) => call.args);
  expect(acts.map((act) => act.data)).toEqual([
    `${PEBBLE.id} github`,
    `${PEBBLE.id} forgejo`,
    `${MOONSEED.id} forgejo`,
  ]);
  for (const act of acts) expect(`${act.repository} ${act.host}`).toBe(act.data);
});

test("shows the last choice again, and saves quick choices in their order", async () => {
  const backend = await open(screenOf(ALL, "github", MOONSEED));
  expect(where()).toBe("Moonseed on GitHub");
  expect(backend.saved).toEqual([]);
  const first = later<null>();
  backend.replies.git_remember = () => first.promise;
  chooseHost("forgejo");
  chooseHost("github");
  await vi.waitFor(() => expect(backend.saved.length).toBe(1));
  backend.replies.git_remember = () => Promise.reject({ kind: "other", message: "disk full" });
  first.resolve(null);
  await vi.waitFor(() => expect(page()).toContain("may not come back after a restart: disk full"));
  expect(backend.saved.map((choice) => choice.host)).toEqual(["forgejo", "github"]);
});

test("a name is only ever text", async () => {
  const odd = { ...MOONSEED, name: "<img src=x>\u202egpj" };
  await open(screenOf([odd], "forgejo", odd));
  expect(where()).toBe("<img src=x>\\u{202e}gpj on Forgejo");
  expect($("img")).toBeNull();
});

/** The one-time question, as a later view opens it. */
function ask(): { backend: GitBackend; answers: boolean[] } {
  const backend = new GitBackend(screenOf(ALL, "github", PLANET));
  const answers: boolean[] = [];
  const props = { frame: new Frame(), repository: PLANET, onanswer: (yes: boolean) => answers.push(yes) };
  show(GitHubOnlyQuestion, props);
  return { backend, answers };
}

test("the GitHub-only question names the repository and its address, and starts on Cancel", () => {
  const { backend, answers } = ask();
  const addresses = [...document.querySelectorAll("dialog code")].map((one) => one.textContent);
  expect(addresses).toEqual(["https://***@github.com/o/planet"]);
  expect($("dialog h2")?.textContent).toBe("Does Forgejo really have no copy of Paper Planet?");
  expect(document.activeElement).toBe(button("Cancel"));
  // It stops at the question, and closes nothing behind it.
  const behind = vi.fn();
  document.addEventListener("keydown", behind);
  press("Escape");
  document.removeEventListener("keydown", behind);
  expect(behind).not.toHaveBeenCalled();
  expect(answers).toEqual([false]);
  expect(backend.calls).toEqual([]);
});

test("a yes counts only once the backend has kept it", async () => {
  const { backend, answers } = ask();
  backend.replies.git_confirm_github_only = () => Promise.reject({ kind: "refused", message: "Forgejo has one" });
  click("Yes");
  await vi.waitFor(() => expect($("dialog [role=alert]")?.textContent).toContain("Forgejo has one"));
  expect(answers).toEqual([]);
  // A refusal can mean that something has changed, so the page looks again.
  expect(backend.count("git_look")).toBeGreaterThan(0);

  const slow = later<null>();
  backend.replies.git_confirm_github_only = () => slow.promise;
  click("Yes");
  // Too late to take back, so Cancel must not look as if it did.
  click("Cancel");
  expect(answers).toEqual([]);
  slow.resolve(null);
  await vi.waitFor(() => expect(answers).toEqual([true]));
  expect(backend.calls.filter((call) => call.command === "git_confirm_github_only")[1]?.args).toEqual({
    repository: PLANET.id,
    asked: PLANET.to_confirm,
  });
});
