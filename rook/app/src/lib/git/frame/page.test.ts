// Tests where the Git page puts Promote and the pull requests, a diff's line
// counts, and that a merge can't squeeze the list of changed files away.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import { lineCounts } from "../changes/words";
import { SyncBackend, syncOf } from "../sync/fixtures/backend";
import type { Promote } from "../sync/protocol";
import { MOONSEED, screenOf } from "./fixtures/backend";
import GitView from "./GitView.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  clearMocks();
});

const settle = async () => {
  for (let turns = 0; turns < 5; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);

const PROMOTE: Promote = {
  branch: { id: "main", shown: "main" },
  is_fetched: true,
  between: { only_forgejo: 4, only_github: 0 },
  forgejo_fetch: 1_767_000_000,
  github_fetch: null,
  command: "~/apps/promote/promote moonseed",
};

async function openPage() {
  new SyncBackend(syncOf({ kind: "nothing_to_do" }, { promote: PROMOTE }), screenOf([MOONSEED], "forgejo", MOONSEED));
  shown = mount(GitView, { target: document.body, props: {} });
  await settle();
}

test("puts Promote in the top row, where Escape closes what it opened", async () => {
  await openPage();
  const details = $<HTMLDetailsElement>(".page-row details")!;
  const summary = details.querySelector("summary")!;
  expect(details.open).toBe(false);
  expect(summary.textContent).toContain("4 commits on main wait to be promoted");
  details.open = true;
  const copy = details.querySelector("button")!;
  copy.focus();
  copy.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  expect(details.open).toBe(false);
  expect(document.activeElement).toBe(summary);
});

test("leaves nothing of Promote behind when the host changes", async () => {
  await openPage();
  $<HTMLInputElement>("input[type=radio][value=github]")!.click();
  await settle();
  // The new view brings its own, and the old view's is gone.
  expect(document.querySelectorAll(".page-row details").length).toBe(1);
});

test("reaches the pull requests from the status row, the other views by the tabs", async () => {
  await openPage();
  const tabs = [...document.querySelectorAll("nav[aria-label='Git views'] button")].map((one) => one.textContent);
  expect(tabs).toEqual(["Changes", "History"]);
  expect($(".foot")?.textContent).toContain("Forgejo · ");
  const pulls = $<HTMLButtonElement>(".foot button")!;
  expect(pulls.textContent).toBe("Pull requests");
  pulls.click();
  await settle();
  expect(pulls.getAttribute("aria-current")).toBe("page");
  expect($("[role=group][aria-label='Pull requests']")).not.toBeNull();
});

test("counts the added and removed lines of all the sides shown", () => {
  const line = (kind: "added" | "removed" | "context") => ({
    kind,
    old: null,
    new: null,
    text: "",
    windows_ending: false,
    no_newline: false,
  });
  const side = { kind: "raw_text" as const, lines: [line("added"), line("removed"), line("context")], cut: false };
  expect(lineCounts([side, side])).toEqual({ added: 2, removed: 2 });
  expect(lineCounts([])).toBeNull();
});

// A chat's worktree is named after its project and its task, which seldom fits.
test("shows a long name on two lines, and all of it on hover", async () => {
  await openPage();
  const names = [...document.querySelectorAll<HTMLElement>(".git-segment > .value")];
  expect(names.map((name) => name.title)).toEqual(["Moonseed", "topic"]);
  expect(names.map((name) => name.textContent)).toEqual(["Moonseed", "topic"]);
  // happy-dom lays nothing out, so the rule is read.
  const css = readFileSync(join(import.meta.dirname, "..", "git.css"), "utf8");
  expect(css.match(/\.git-segment > \.value \{[^}]*\}/)?.[0]).toContain("-webkit-line-clamp: 2;");
});

// happy-dom lays nothing out, so the rules that keep the list in sight are read.
test("keeps room for the changed files while a merge is half finished", () => {
  const source = (file: string) => readFileSync(join(import.meta.dirname, "..", file), "utf8");
  expect(source("changes/ChangesView.svelte")).toContain("minmax(var(--git-files-least), 1fr)");
  expect(source("merge/Unfinished.svelte")).toContain("max-height: var(--git-merge);");
  expect(source("sync/SyncControl.svelte")).toContain("max-height: var(--git-merge-notes);");
});
