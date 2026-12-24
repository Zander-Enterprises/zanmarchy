// Tests for the pull requests view: both hosts, what is asked and when, the
// questions before opening and merging, and others' texts as only text.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { MOONSEED, PLANET, screenOf } from "../frame/fixtures/backend";
import GitView from "../frame/GitView.svelte";
import type { Host } from "../frame/protocol";
import { syncOf } from "../sync/fixtures/backend";
import type { SyncLook } from "../sync/protocol";
import { checkOf, checksOf, listOf, pullOf, PullsBackend, questionOf, textOfAnother, viewOf } from "./fixtures/backend";
import type { Checks, Listing, MergeQuestion, Pull } from "./protocol";
import { outcomes } from "./pulls.svelte";
import { CHECKS_READ, mergeableWords, segmentsOf } from "./words";

/** From another branch than the one checked out, so that the form is still offered. */
const FROM_ELSEWHERE = pullOf(7, { source: textOfAnother("elsewhere") });

/** As the backend words a refusal of a yes to what has changed. */
const CHANGED = "Nothing was merged now: since you were asked, this changed: the commit. Check it and confirm again.";

let shown: ReturnType<typeof mount> | undefined;
let backend: PullsBackend;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  outcomes.clear();
  clearMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 10; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const view = () => textIn($("[aria-label='Pull requests']"));
const dialog = () => textIn($("dialog"));
const rows = () => all("[data-row]").map(textIn);
const find = (label: string) => all("button").find((one) => textIn(one).startsWith(label));
const button = (label: string) => {
  const found = find(label);
  if (!found) throw new Error(`no button "${label}" in ${textIn(document.body)}`);
  return found as HTMLButtonElement;
};

/** A key as a browser handles it, which turns Enter on a button into a click. */
async function press(key: string) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  focused?.dispatchEvent(event);
  if (key === "Enter" && !event.defaultPrevented && focused instanceof HTMLButtonElement) focused.click();
  await settle();
}

async function use(label: string) {
  button(label).focus();
  await press("Enter");
}

/** A click or Space, which also move the focus. */
async function click(label: string) {
  button(label).focus();
  button(label).click();
  await settle();
}

function setUp(pulls?: Pull[], look?: SyncLook, host: Host = "forgejo", repository = MOONSEED) {
  backend = new PullsBackend(screenOf([MOONSEED, PLANET], host, repository), pulls, look);
  return backend;
}

/** The Git page, on the pull requests. */
async function open() {
  shown = mount(GitView, { target: document.body, props: {} });
  await vi.waitFor(() => expect(find("Pull requests")).toBeDefined());
  await click("Pull requests");
}

const inDialog = (label: string) => all("dialog button").find((one) => textIn(one) === label) as HTMLButtonElement;
/** The yes of the merge question, which the button that opens it is not. */
const yes = () => inDialog("Merge");

async function agree() {
  yes().focus();
  yes().click();
  await settle();
}

async function choose(number: number) {
  await click(`#${number} `);
}

/** What the owner types into a field. */
function type(selector: string, words: string) {
  const field = $<HTMLInputElement>(selector) as HTMLInputElement;
  field.value = words;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

async function chooseHost(host: Host) {
  const list = $<HTMLSelectElement>("select") as HTMLSelectElement;
  list.value = host;
  list.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
}

test.each<[Host, typeof MOONSEED]>([
  ["forgejo", MOONSEED],
  ["github", PLANET],
])("the view works the same on %s, open ones first", async (host, repository) => {
  const closed = pullOf(3, { state: "merged" });
  setUp([pullOf(7)], undefined, host, repository);
  backend.replies.git_pull_list = () => listOf([pullOf(7)], [closed]);
  await open();
  const [first, second] = rows();
  expect(first).toContain("#7 Counts moon 7");
  expect(first).toContain("Open: “topic” into “main”, by Moon Counter");
  expect(first).toContain("All checks passed");
  expect(second).toContain("Merged: “topic” into “main”, by Moon Counter");
  await choose(7);
  expect(view()).toContain("Passed: build (passed)");
  expect(view()).toContain("aaaaaaaaaaaa Count the moons, a deleted account");
  await click("Merge…");
  expect(dialog()).toContain("Branch: “topic” → “main”");
  await agree();
  expect(backend.given("git_pull_merge")).toEqual([
    { repository: repository.id, host, number: 7, method: "squash", token: "token-1" },
  ]);
  expect(view()).toContain("Pull request #7 is merged.");
});

test("a host is asked only when the view opens, on Refresh and for what is chosen", async () => {
  setUp();
  shown = mount(GitView, { target: document.body, props: {} });
  await settle();
  expect(backend.count("git_pull_list")).toBe(0);
  await click("Pull requests");
  window.dispatchEvent(new Event("focus"));
  await settle();
  expect(backend.count("git_pull_list")).toBe(1);
  expect(backend.count("git_pull_show")).toBe(0);
  await click("Refresh");
  expect(backend.count("git_pull_list")).toBe(2);
});

test("an answer for a host that has been left is dropped", async () => {
  setUp();
  const slow = later<Listing>();
  backend.replies.git_pull_list = ({ host }) =>
    host === "forgejo" ? slow.promise : listOf([pullOf(8, { title: textOfAnother("On GitHub") })]);
  await open();
  await chooseHost("github");
  slow.resolve(listOf([pullOf(7, { title: textOfAnother("On Forgejo") })]));
  await settle();
  expect(rows().join()).toContain("On GitHub");
  expect(view()).not.toContain("On Forgejo");
});

test("a question for a pull request that has been left is dropped", async () => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<MergeQuestion>();
  backend.replies.git_pull_merge_ask = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await choose(8);
  slow.resolve(questionOf(pullOf(7)));
  await settle();
  expect($("dialog")).toBeNull();
});

test.each([
  ["none", () => listOf([]), "Forgejo lists none for this repository"],
  ["not set up", () => ({ problem: { kind: "not_set_up", why: "no token file" } }), "Forgejo is not set up"],
  ["not signed in", () => ({ problem: { kind: "not_signed_in", why: "HTTP 401" } }), "Not signed in to Forgejo"],
  ["unreachable", () => ({ problem: { kind: "no_answer", why: "timed out" } }), "Forgejo can't be reached"],
  ["loading", () => new Promise(() => {}), "Asking Forgejo for the pull requests…"],
])("the state '%s' has its own text", async (_state, answer, words) => {
  setUp().replies.git_pull_list = answer;
  await open();
  expect(view()).toContain(words);
});

test("what Forgejo first may not change on GitHub is read only, with the reason", async () => {
  setUp([FROM_ELSEWHERE], undefined, "github", MOONSEED);
  await open();
  expect(view()).toContain("GitHub is only updated with `promote`.");
  await choose(7);
  expect(find("Merge…")).toBeUndefined();
  expect(find("Open a pull request")).toBeUndefined();
  expect(button("Open in the browser")).toBeDefined();
});

test("Enter never merges, and the focus starts on Cancel", async () => {
  setUp();
  await open();
  await choose(7);
  await use("Merge…");
  expect(document.activeElement).toBe(button("Cancel"));
  await press("Enter");
  expect($("dialog")).toBeNull();

  await use("Merge…");
  yes().focus();
  await press("Enter");
  expect($("dialog")).not.toBeNull();
  expect(backend.count("git_pull_merge")).toBe(0);
});

test("failing and running checks are stated in the question, with words", async () => {
  setUp();
  const checks = checksOf("failed", [checkOf("build", "failed"), checkOf("lint", "running")]);
  backend.replies.git_pull_show = () => viewOf(pullOf(7), { checks });
  backend.replies.git_pull_merge_ask = () =>
    questionOf(pullOf(7), { description: "Warning: checks failed: “build”. Still running: “lint”." });
  await open();
  await choose(7);
  expect(view()).toContain("Failed: build");
  expect(view()).toContain("Still running: lint");
  await click("Merge…");
  expect(dialog()).toContain("Warning: checks failed: “build”. Still running: “lint”.");
});

test("a change since the question leads to a new question, never to a second try", async () => {
  setUp();
  let asked = 0;
  backend.replies.git_pull_merge_ask = () =>
    questionOf(pullOf(7), { description: `Commit: ${++asked}`, token: `token-${asked}` });
  backend.replies.git_pull_merge = () => Promise.reject({ kind: "ask_again", message: CHANGED });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  expect(backend.count("git_pull_merge")).toBe(1);
  expect(backend.count("git_pull_merge_ask")).toBe(2);
  expect(backend.count("git_pull_list")).toBe(2);
  expect(dialog()).toContain(`! ${CHANGED} This is so now:`);
  expect(dialog()).toContain("Commit: 2");
  expect(document.activeElement).toBe(button("Cancel"));
});

test("an answer that came too late is not worded as a change", async () => {
  setUp();
  const expired = "Nothing was merged now: That confirmation has expired; please confirm again.";
  backend.replies.git_pull_merge = () => Promise.reject({ kind: "ask_again", message: expired });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  expect(dialog()).toContain(`! ${expired} This is so now:`);
  expect(dialog()).not.toContain("changed");
});

test("a refusal that comes after another one was chosen is still said", async () => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<never>();
  backend.replies.git_pull_merge = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await choose(8);
  slow.reject({ kind: "ask_again", message: CHANGED });
  await settle();
  expect($("dialog")).toBeNull();
  expect(textIn($(".said [role=alert]"))).toBe(`! Pull request #7. ${CHANGED}`);
  expect(backend.count("git_pull_list")).toBe(2);
});

test.each([
  ["while it is still on screen", async () => {}, ""],
  ["after another one was chosen", () => choose(8), "Pull request #7. "],
  ["after the view was left", () => click("History"), "Pull request #7. "],
])("a merge refused %s is named only where that is needed", async (_when, moveOn, name) => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<never>();
  const refusal = "Nothing was merged now: the host did not allow it.";
  backend.replies.git_pull_merge = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await moveOn();
  slow.reject({ kind: "refused", message: refusal });
  await settle();
  if (!find("Refresh")) await click("Pull requests");
  expect(textIn($(".said [role=alert]"))).toBe(`! ${name}${refusal}`);
});

test("a question that fails after another one was chosen names the one it was about", async () => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<never>();
  backend.replies.git_pull_merge_ask = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await choose(8);
  slow.reject({ kind: "refused", message: "It is already closed." });
  await settle();
  expect(textIn($(".said [role=alert]"))).toBe("! Pull request #7. It is already closed.");
});

test.each(["answered", "refused"])("a view that was left and then %s does not replace an unknown result", async (how) => {
  setUp([FROM_ELSEWHERE]);
  const again = later<MergeQuestion>();
  const unsure = "Forgejo did not say whether it merged.";
  let asked = 0;
  let merged = 0;
  backend.replies.git_pull_merge_ask = () => (++asked === 2 ? again.promise : questionOf(FROM_ELSEWHERE));
  backend.replies.git_pull_merge = () =>
    ++merged === 1 ? Promise.reject({ kind: "ask_again", message: CHANGED }) : { state: "unknown", message: unsure };
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  // Its second question is still on its way. The view that comes next gets no answer to its own merge.
  await click("History");
  await click("Pull requests");
  await choose(7);
  await click("Merge…");
  await agree();
  if (how === "answered") again.resolve(questionOf(FROM_ELSEWHERE));
  else again.reject({ kind: "refused", message: "It could not be asked." });
  await settle();
  expect(view()).toContain(unsure);
  expect(find("Merge…")).toBeUndefined();
  expect(find("Open a pull request")).toBeUndefined();
});

test.each(["before the refusal", "while it asks again"])("a view that was left %s keeps the reason", async (when) => {
  setUp();
  const merge = later<never>();
  const again = later<MergeQuestion>();
  let asked = 0;
  backend.replies.git_pull_merge_ask = () => (++asked === 1 ? questionOf(pullOf(7)) : again.promise);
  backend.replies.git_pull_merge = () => merge.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  if (when === "before the refusal") await click("History");
  merge.reject({ kind: "ask_again", message: CHANGED });
  await settle();
  if (when !== "before the refusal") await click("History");
  again.resolve(questionOf(pullOf(7)));
  await settle();
  await click("Pull requests");
  expect(view()).toContain(`Pull request #7. ${CHANGED}`);
  expect($("dialog")).toBeNull();
});

test("saying no to the GitHub-only question leaves the reason why nothing was merged", async () => {
  setUp([pullOf(7)], undefined, "github", PLANET);
  let asked = 0;
  backend.replies.git_pull_merge_ask = () =>
    ++asked === 1 ? questionOf(pullOf(7)) : Promise.reject({ kind: "confirm_github_only", message: "Confirm once." });
  backend.replies.git_pull_merge = () => Promise.reject({ kind: "ask_again", message: CHANGED });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  expect(dialog()).toContain("Does Forgejo really have no copy of Paper Planet?");
  inDialog("Cancel").click();
  await settle();
  expect(textIn($(".said [role=alert]"))).toBe(`! ${CHANGED}`);
});

test("a view that was left keeps that the GitHub-only answer is still wanted", async () => {
  setUp([pullOf(7)], undefined, "github", PLANET);
  const slow = later<never>();
  backend.replies.git_pull_merge = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await click("History");
  slow.reject({ kind: "confirm_github_only", message: "Nothing was merged now: confirm once that it is only there." });
  await settle();
  await click("Pull requests");
  expect(view()).toContain("Pull request #7. Nothing was merged now: confirm once that it is only there.");
});

test("coming back during a merge shows no Merge and no form until it has ended", async () => {
  setUp([FROM_ELSEWHERE]);
  const slow = later<{ state: "merged"; message: string }>();
  let under: string | null = null;
  backend.replies.git_pull_sending = () => under;
  backend.replies.git_pull_merge = () => {
    under = "merge";
    return slow.promise;
  };
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  // Said in the line that stays in view, wherever the page is scrolled to.
  expect(textIn($(".said"))).toContain("Merging on Forgejo…");
  await click("History");
  await click("Pull requests");
  await choose(7);
  expect(find("Merge…")).toBeUndefined();
  expect(find("Open a pull request")).toBeUndefined();
  expect(textIn($(".said"))).toContain(
    "Rook is still finishing a merge you started, in this or another repository. It merges and opens nothing else until that has ended.",
  );
  // Another one has ended, and this one has not.
  await backend.ended();
  await settle();
  expect(find("Merge…")).toBeUndefined();

  const listed = backend.count("git_pull_list");
  under = null;
  slow.resolve({ state: "merged", message: "Pull request #7 is merged." });
  await backend.ended();
  await settle();
  expect(backend.count("git_pull_list")).toBe(listed + 1);
  expect(textIn($(".said"))).toContain("Pull request #7 is merged.");
  expect(view()).not.toContain("still finishing");
  expect(find("Merge…")).toBeDefined();
  expect(find("Open a pull request")).toBeDefined();
});

test("an opening that is still on its way is named as one", async () => {
  setUp([]).replies.git_pull_sending = () => "opening";
  await open();
  expect(view()).toContain("Rook is still finishing opening a pull request you started, in this or another repository.");
  expect(find("Open a pull request")).toBeUndefined();
});

test("a question is not asked again while an earlier write is on its way", async () => {
  setUp();
  const slow = later<string>();
  backend.replies.git_pull_sending = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  slow.resolve("opening");
  await settle();
  await click("With a merge commit");
  expect(backend.count("git_pull_merge_ask")).toBe(1);
  expect(textIn($(".said"))).toContain("Nothing more was started: Rook is still opening a pull request.");
  // Once it has ended, the line is no longer true.
  backend.replies.git_pull_sending = () => null;
  await backend.ended();
  await settle();
  expect(textIn($(".said"))).not.toContain("Nothing more was started");
});

/** The page with a filled-in form for “topic”, and pull request #7 chosen. */
async function fillFormAndChoose() {
  setUp([FROM_ELSEWHERE]);
  await open();
  await click("Open a pull request from “topic”…");
  type("input[type=text]", "Count the moons");
  await choose(7);
}

test("while a merge question is being read, no opening is sent, and the page says why", async () => {
  await fillFormAndChoose();
  const slow = later<MergeQuestion>();
  backend.replies.git_pull_merge_ask = () => slow.promise;
  await click("Merge…");
  await click("Open pull request on Forgejo");
  expect(backend.count("git_pull_open")).toBe(0);
  expect(textIn($(".said"))).toContain("Rook is still asking about a merge. Press the button again in a moment.");
  slow.resolve(questionOf(FROM_ELSEWHERE));
  await settle();
  expect(textIn($(".said"))).not.toContain("still asking");
  await agree();
  expect(backend.count("git_pull_merge")).toBe(1);
});

test("the line about an opening on its way goes once it has ended, also without a result", async () => {
  setUp([], undefined, "github", PLANET);
  const slow = later<never>();
  backend.replies.git_pull_open = () => slow.promise;
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on GitHub");
  await click("Open pull request on GitHub");
  expect(textIn($(".said"))).toContain("Nothing more was started");
  // This refusal is asked about, and says nothing itself.
  slow.reject({ kind: "confirm_github_only", message: "Confirm once." });
  await settle();
  expect(dialog()).toContain("Does Forgejo really have no copy of Paper Planet?");
  expect(textIn($(".said"))).not.toContain("Nothing more was started");
});

test.each(["Open pull request on Forgejo", "Merge…"])(
  "while an opening is on its way, “%s” starts nothing and says why",
  async (label) => {
    await fillFormAndChoose();
    const slow = later<{ state: "unknown"; message: string }>();
    backend.replies.git_pull_open = () => slow.promise;
    await click("Open pull request on Forgejo");
    await click(label);
    expect(backend.count("git_pull_open")).toBe(1);
    expect(backend.count("git_pull_merge_ask")).toBe(0);
    expect(textIn($(".said"))).toContain(
      "Nothing more was started: Rook is still opening a pull request. Press the button again when that has ended.",
    );
    slow.resolve({ state: "unknown", message: "It may still appear." });
    await settle();
    expect(textIn($(".said"))).toContain("It may still appear.");
  },
);

test("while a merge is on its way, no new question is asked, and the page says why", async () => {
  setUp();
  backend.replies.git_pull_merge = () => later<never>().promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await click("Merge…");
  expect(backend.count("git_pull_merge_ask")).toBe(1);
  expect(textIn($(".said"))).toContain("Nothing more was started: Rook is still merging a pull request.");
});

test("a change found while an earlier write is on its way is said in place of a new question", async () => {
  setUp();
  const slow = later<string>();
  backend.replies.git_pull_sending = () => slow.promise;
  backend.replies.git_pull_merge = () => Promise.reject({ kind: "ask_again", message: CHANGED });
  await open();
  await choose(7);
  await click("Merge…");
  // The answer about an earlier write comes only now, with the question on screen.
  slow.resolve("opening");
  await settle();
  await agree();
  expect(backend.count("git_pull_merge_ask")).toBe(1);
  expect(textIn($(".said"))).toContain(CHANGED);
});

test("this view's own merge is not taken for an earlier one", async () => {
  setUp();
  const slow = later<never>();
  let under: string | null = null;
  backend.replies.git_pull_sending = () => under;
  backend.replies.git_pull_merge = () => {
    under = "merge";
    return slow.promise;
  };
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await backend.ended();
  await settle();
  expect(textIn($(".said"))).toContain("Merging on Forgejo…");
  expect(view()).not.toContain("still finishing");
});

test("a failure to ask what is on its way is said", async () => {
  setUp().replies.git_pull_sending = () => Promise.reject("Rook did not answer.");
  await open();
  expect(textIn($(".said [role=alert]"))).toBe(
    "! Rook can't tell whether a merge or an opening is still on its way: Rook did not answer.",
  );
  expect(view()).not.toContain("The branch can't be read");
  backend.replies.git_pull_sending = () => null;
  await backend.ended();
  await settle();
  expect(view()).not.toContain("Rook can't tell");
});

test("an unknown result stays held after leaving the view and switching host, until Refresh", async () => {
  setUp([FROM_ELSEWHERE]);
  const unsure = "Forgejo did not say whether it merged.";
  backend.replies.git_pull_merge = () => ({ state: "unknown", message: unsure });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  const roundTrips = [
    async () => {
      await click("History");
      await click("Pull requests");
    },
    async () => {
      await chooseHost("github");
      await chooseHost("forgejo");
    },
  ];
  for (const goAndComeBack of roundTrips) {
    await goAndComeBack();
    await choose(7);
    expect(view()).toContain(unsure);
    expect(find("Merge…")).toBeUndefined();
    expect(find("Open a pull request")).toBeUndefined();
  }
  await click("Refresh");
  expect(view()).not.toContain(unsure);
  expect(find("Merge…")).toBeDefined();
  expect(find("Open a pull request")).toBeDefined();
});

test("an unknown result that arrives after the view was left is there on every return", async () => {
  setUp([FROM_ELSEWHERE]);
  const slow = later<{ state: "unknown"; message: string }>();
  const unsure = "Forgejo did not say whether it merged.";
  backend.replies.git_pull_merge = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await click("History");
  slow.resolve({ state: "unknown", message: unsure });
  await settle();
  for (let visit = 0; visit < 2; visit++) {
    await click("Pull requests");
    await choose(7);
    expect(view()).toContain(unsure);
    expect(find("Merge…")).toBeUndefined();
    await click("History");
  }
});

test("a switch of branch is noticed, and a draft stays with its branch", async () => {
  setUp([]);
  await open();
  expect(find("Open a pull request from “topic”…")).toBeDefined();
  await backend.switchTo("other", MOONSEED.id);
  await settle();
  expect(find("Open a pull request from “other”…")).toBeDefined();

  await click("Open a pull request from “other”…");
  type("input[type=text]", "Only for other");
  await backend.switchTo("topic", MOONSEED.id);
  await settle();
  // The form of the other branch is gone, and topic's own starts fresh.
  expect($("[aria-label='New pull request']")).toBeNull();
  await backend.switchTo("other", MOONSEED.id);
  await settle();
  expect($<HTMLInputElement>("input[type=text]")?.value).toBe("Only for other");
  await backend.switchTo("topic", MOONSEED.id);
  await settle();
  await click("Open a pull request from “topic”…");
  expect($<HTMLInputElement>("input[type=text]")?.value).toBe("Count the moons");
});

test("an opening that ends after a switch keeps the draft begun on the other branch", async () => {
  setUp([]);
  const slow = later<{ state: "opened"; pull: Pull }>();
  backend.replies.git_pull_open = () => slow.promise;
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on Forgejo");
  await backend.switchTo("other", MOONSEED.id);
  await settle();
  await click("Open a pull request from “other”…");
  type("input[type=text]", "Only for other");
  slow.resolve({ state: "opened", pull: pullOf(9) });
  await settle();
  expect($<HTMLInputElement>("input[type=text]")?.value).toBe("Only for other");
});

test("switches that can't be watched for are said, and the form still works", async () => {
  setUp([]).replies.git_changes_open = () => Promise.reject({ kind: "other", message: "The folder has gone." });
  await open();
  expect(view()).toContain("A switch of branch is not noticed here, so press Refresh after one: The folder has gone.");
  expect(find("Open a pull request from “topic”…")).toBeDefined();
});

test("the focus goes into the form and back to its button, and Cancel clears what was typed", async () => {
  setUp([]);
  await open();
  await use("Open a pull request from “topic”…");
  expect(document.activeElement).toBe($("[aria-label='New pull request'] select"));
  type("input[type=text]", "Changed my mind");
  await use("Cancel");
  expect(document.activeElement).toBe(button("Open a pull request from “topic”…"));
  await use("Open a pull request from “topic”…");
  expect($<HTMLInputElement>("input[type=text]")?.value).toBe("Count the moons");
});

test("an opened detail is said, and a button above the list also scrolls to it", async () => {
  const scrolled = vi.spyOn(HTMLElement.prototype, "scrollIntoView").mockImplementation(() => {});
  setUp([pullOf(4)]);
  await open();
  const heard = () => textIn($("[aria-label='Pull requests'] p.heard"));
  expect(heard()).toBe("");
  await click("Show pull request #4");
  expect(heard()).toBe("Pull request #4 is shown below the list.");
  expect(scrolled.mock.contexts).toContain($("[aria-label='The chosen pull request']"));
  scrolled.mockRestore();
});

test("an opening refused as not pushed leads to the branch control", async () => {
  setUp([]);
  backend.replies.git_pull_open = () =>
    Promise.reject({
      kind: "not_pushed",
      message:
        "The server's branch topic is not at the commit you see here, so nothing was opened: push it first, or fetch if someone else pushed.",
    });
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on Forgejo");
  expect(view()).toContain("is not at the commit you see here");
  await click("Go to the branch control");
  expect(document.activeElement).toBe($("section[aria-label='Branch and Forgejo']"));
});

test("a long question opens at its top, with the focus on Cancel", async () => {
  // As a browser does, which scrolls a dialog to the button that gets the focus.
  const focus = HTMLElement.prototype.focus;
  const scrolls = vi.spyOn(HTMLElement.prototype, "focus").mockImplementation(function (this: HTMLElement, options) {
    const dialog = this.closest("dialog");
    if (dialog && !options?.preventScroll) dialog.scrollTop = 400;
    else if (dialog) dialog.scrollTop ||= 1;
    focus.call(this, options);
  });
  setUp();
  await open();
  await choose(7);
  await click("Merge…");
  expect($("dialog")?.scrollTop).toBe(0);
  expect(document.activeElement).toBe(button("Cancel"));
  scrolls.mockRestore();
});

test("Enter is spoken of only where there is something to say yes to", async () => {
  setUp().replies.git_pull_merge_ask = () => questionOf(pullOf(7), { method: null, token: null });
  await open();
  await choose(7);
  await click("Merge…");
  expect(yes()).toBeUndefined();
  expect(dialog()).not.toContain("Enter does not confirm this");
});

test("a long run of punctuation is read without delay", () => {
  const run = ".".repeat(65_000);
  const started = performance.now();
  expect(segmentsOf(`https://a.example/${run}b and https://b.example${run}`)).toEqual([
    { text: `https://a.example/${run}b`, isLink: true },
    { text: " and ", isLink: false },
    { text: "https://b.example", isLink: true },
    { text: run, isLink: false },
  ]);
  expect(performance.now() - started).toBeLessThan(1000);
});

test("after an unknown result only Refresh is offered", async () => {
  setUp([FROM_ELSEWHERE]);
  backend.replies.git_pull_merge = () => ({ state: "unknown", message: "Forgejo did not say whether it merged." });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  expect(view()).toContain("Forgejo did not say whether it merged.");
  expect(view()).toContain("Look at the pull requests on Forgejo");
  expect(find("Merge…")).toBeUndefined();
  expect(find("Open a pull request")).toBeUndefined();
  expect(backend.count("git_pull_list")).toBe(1);
  await click("Refresh");
  expect(find("Merge…")).toBeDefined();
});

test("another way of merging asks again, and one must be chosen where none is preselected", async () => {
  setUp();
  backend.replies.git_pull_merge_ask = ({ method }) =>
    questionOf(pullOf(7), { method: method as MergeQuestion["method"], token: method ? "token-2" : null });
  await open();
  await choose(7);
  await click("Merge…");
  expect(dialog()).toContain("Choose how to merge it:");
  expect(all("dialog button").map(textIn)).toEqual(["With a merge commit", "Squashed", "Cancel"]);
  await click("Squashed");
  expect(backend.given("git_pull_merge_ask").map((args) => args.method)).toEqual([null, "squash"]);
  expect(yes()).toBeDefined();
});

test("the GitHub-only question comes first, and a yes leads to the merge question", async () => {
  setUp([pullOf(7)], undefined, "github", PLANET);
  let isConfirmed = false;
  backend.replies.git_confirm_github_only = () => void (isConfirmed = true);
  backend.replies.git_pull_merge_ask = () =>
    isConfirmed ? questionOf(pullOf(7)) : Promise.reject({ kind: "confirm_github_only", message: "Confirm once." });
  await open();
  await choose(7);
  await click("Merge…");
  expect(dialog()).toContain("Does Forgejo really have no copy of Paper Planet?");
  await click("Yes, it is only on GitHub");
  expect(dialog()).toContain("Merge pull request #7?");
  expect(backend.count("git_pull_merge")).toBe(0);
});

test("the GitHub-only question also comes before an opening, which follows a yes and no Cancel", async () => {
  setUp([], undefined, "github", PLANET);
  let isConfirmed = false;
  backend.replies.git_confirm_github_only = () => void (isConfirmed = true);
  backend.replies.git_pull_open = () =>
    isConfirmed
      ? { state: "opened", pull: pullOf(9) }
      : Promise.reject({ kind: "confirm_github_only", message: "Confirm once." });
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on GitHub");
  // The form has a Cancel of its own.
  inDialog("Cancel").click();
  await settle();
  expect(backend.count("git_pull_open")).toBe(1);
  await click("Open pull request on GitHub");
  await click("Yes, it is only on GitHub");
  expect(backend.count("git_pull_open")).toBe(3);
  expect(view()).toContain("Pull request #9 is open.");
});

test("an opening with an unknown result is not offered again", async () => {
  setUp([]);
  backend.replies.git_pull_open = () => ({ state: "unknown", message: "Forgejo did not say whether it opened." });
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on Forgejo");
  expect(view()).toContain("Forgejo did not say whether it opened.");
  expect(find("Open pull request on")).toBeUndefined();
  expect(backend.count("git_pull_open")).toBe(1);
});

test("a refused merge says why, and leaves no question to say yes to", async () => {
  setUp();
  backend.replies.git_pull_merge = () => Promise.reject({ kind: "other", message: "Nothing was merged now: no." });
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  expect(view()).toContain("Nothing was merged now: no.");
  expect($("dialog")).toBeNull();
  expect(backend.count("git_pull_merge_ask")).toBe(1);
});

test("commits and checks that can't be read are said, and the rest is shown", async () => {
  setUp();
  backend.replies.git_pull_show = () =>
    viewOf(pullOf(7), {
      commits: null,
      commits_problem: "The pull request changed meanwhile.",
      checks: null,
      checks_problem: "HTTP 500",
    });
  await open();
  await choose(7);
  expect(view()).toContain("The commits could not be read: The pull request changed meanwhile.");
  expect(view()).toContain("The checks could not be read: HTTP 500");
  expect(view()).toContain("Why it counts moons.");
});

test("a description is only text: nothing in it runs or loads, and a link shows where it leads", async () => {
  setUp();
  const description = [
    '<img src="https://example.com/a.png" onerror="alert(1)"><script>alert(2)</script>',
    "![a picture](https://example.com/b.png) and [the docs](https://example.com/docs).",
    "javascript:alert(3)",
  ].join("\n");
  backend.replies.git_pull_show = () => viewOf(pullOf(7, { description: textOfAnother(description) }));
  await open();
  await choose(7);
  expect(all("img, script, iframe, a")).toEqual([]);
  expect(view()).toContain('<img src="https://example.com/a.png" onerror="alert(1)">');
  expect(view()).toContain("javascript:alert(3)");
  expect(backend.count("git_pull_browse")).toBe(0);
  await click("https://example.com/docs");
  expect(backend.given("git_pull_browse")).toEqual([{ url: "https://example.com/docs" }]);

});

test("a link that is not opened says why, and shows the address to copy", async () => {
  setUp();
  const address = "https://exämple.com/docs";
  backend.replies.git_pull_show = () => viewOf(pullOf(7, { description: textOfAnother(`See ${address} first.`) }));
  backend.replies.git_pull_browse = () =>
    Promise.reject({ kind: "other", message: "Rook did not open this address." });
  await open();
  await choose(7);
  await click(address);
  expect(textIn($(".said [role=alert]"))).toBe("! Rook did not open this address.");
  expect(all("code").map(textIn)).toContain(address);

  // It goes with the next address that does open.
  backend.replies.git_pull_browse = () => null;
  await click("Open in the browser");
  expect(view()).not.toContain("Rook did not open this address.");
});

test("checks are read for the first 20 open ones only, and for another when it is chosen", async () => {
  setUp(Array.from({ length: 50 }, (_, at) => pullOf(at + 1)));
  await open();
  await vi.waitFor(() => expect(rows()[CHECKS_READ - 1]).toContain("All checks passed"));
  expect(backend.count("git_pull_checks")).toBe(CHECKS_READ);
  expect(rows()).toHaveLength(50);
  expect(rows()[CHECKS_READ]).toContain("Checks are read for the first 20 only: choose it to read them");
  await choose(CHECKS_READ + 1);
  expect(rows()[CHECKS_READ]).toContain("All checks passed");
  expect(backend.count("git_pull_checks")).toBe(CHECKS_READ);
});

test.each<[string, () => Promise<void>]>([
  ["the view is left", () => click("History")],
  ["the host is switched", () => chooseHost("github")],
])("no more checks are asked for once %s", async (_when, leave) => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<Checks>();
  backend.replies.git_pull_checks = () => slow.promise;
  backend.replies.git_pull_list = ({ host }) => listOf(host === "forgejo" ? [pullOf(7), pullOf(8)] : []);
  await open();
  expect(backend.count("git_pull_checks")).toBe(1);
  await leave();
  slow.resolve(checksOf("passed"));
  await settle();
  expect(backend.count("git_pull_checks")).toBe(1);
});

test("pressing Refresh never has two calls for checks under way", async () => {
  setUp([pullOf(7), pullOf(8)]);
  const slow = later<Checks>();
  backend.replies.git_pull_checks = () => slow.promise;
  await open();
  await click("Refresh");
  await click("Refresh");
  expect(backend.count("git_pull_checks")).toBe(1);
  slow.resolve(checksOf("passed"));
  await settle();
  // Then the two of the newest list.
  expect(backend.count("git_pull_checks")).toBe(3);
});

test("when there is nothing to ask about any more, it says that nothing was sent", async () => {
  setUp([pullOf(7)], undefined, "github", PLANET);
  backend.replies.git_look = () => screenOf([{ ...PLANET, to_confirm: null }], "github", PLANET);
  backend.replies.git_pull_merge_ask = () => Promise.reject({ kind: "confirm_github_only", message: "Confirm once." });
  await open();
  await choose(7);
  await click("Merge…");
  expect($("dialog")).toBeNull();
  expect(view()).toContain("Nothing was sent to GitHub");
});

test("addresses are cut out of a text without the punctuation around them", () => {
  expect(segmentsOf("See http://a.example/x_(y). Or (https://b.example/?q=1).")).toEqual([
    { text: "See ", isLink: false },
    { text: "http://a.example/x_", isLink: true },
    { text: "(y). Or (", isLink: false },
    { text: "https://b.example/?q=1", isLink: true },
    { text: ").", isLink: false },
  ]);
  expect(segmentsOf("https://c.example.")).toEqual([
    { text: "https://c.example", isLink: true },
    { text: ".", isLink: false },
  ]);
});

test.each([true, false, null])("mergeable %s is never worded as permission", (mergeable) => {
  const words = mergeableWords(pullOf(7, { mergeable }), "GitHub");
  expect(words).not.toContain("allows");
  if (mergeable) expect(words).toContain("That is not permission to merge it");
});

test("opening sends the branch, commit, target and texts, and then shows the new one", async () => {
  setUp([]);
  backend.replies.git_pull_open = () => ({ state: "opened", pull: pullOf(9) });
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on Forgejo");
  expect(backend.given("git_pull_open")).toEqual([
    {
      repository: MOONSEED.id,
      host: "forgejo",
      wanted: {
        branch: "file-topic",
        commit: "c0ffee",
        target: "file-origin/main",
        title: "Count the moons",
        description: "",
      },
    },
  ]);
  expect(view()).toContain("Pull request #9 is open.");
});

test("an existing pull request into another branch shows its real target", async () => {
  setUp([]);
  const existing = pullOf(4, { target: textOfAnother("release") });
  backend.replies.git_pull_open = () => ({ state: "existing", pull: existing });
  await open();
  await click("Open a pull request from “topic”…");
  await click("Open pull request on Forgejo");
  expect(view()).toContain("already has an open pull request: #4 into “release”. Nothing new was opened.");
});

test("a branch with a pull request offers that one instead of the form", async () => {
  setUp([pullOf(4, { target: textOfAnother("release") })]);
  await open();
  expect(view()).toContain("This branch already has an open pull request: #4 into “release”.");
  expect(find("Open a pull request from")).toBeUndefined();
});

test("a branch that is not pushed says so and leads to the push", async () => {
  setUp([], syncOf({ kind: "push", commits: 2 }));
  await open();
  expect(view()).toContain("Forgejo does not have this branch’s newest commits. Push them first.");
  expect(find("Open a pull request from")).toBeUndefined();
  await click("Go to the branch control");
  expect(textIn(document.activeElement)).toBe("Push 2 commits to Forgejo");
});

test("a result that comes after the view was left is shown on coming back", async () => {
  setUp();
  const slow = later<{ state: "merged"; message: string }>();
  backend.replies.git_pull_merge = () => slow.promise;
  await open();
  await choose(7);
  await click("Merge…");
  await agree();
  await click("History");
  slow.resolve({ state: "merged", message: "Pull request #7 is merged." });
  await settle();
  await click("Pull requests");
  expect(view()).toContain("Pull request #7 is merged.");
});
