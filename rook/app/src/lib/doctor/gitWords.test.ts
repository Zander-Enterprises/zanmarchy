// The Doctor's words about git, gh and forgejo-api against the Git screen's for
// the same state (#114).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { flushSync, mount, unmount } from "svelte";
import { expect, test } from "vitest";
import HostProblem, { type HostTrouble } from "../git/frame/HostProblem.svelte";
import type { Host } from "../git/frame/protocol";
import type { Program } from "./protocol";
import { stateView } from "./words";

/** What the Git screen shows for a host's trouble. */
async function gitScreen(host: Host, trouble: HostTrouble) {
  const target = document.body.appendChild(document.createElement("div"));
  const shown = mount(HostProblem, { target, props: { host, trouble, reason: "", isTrying: false, onretry: () => {} } });
  flushSync();
  const text = target.textContent?.replace(/\s+/g, " ") ?? "";
  await unmount(shown);
  target.remove();
  return text;
}

const source = (file: string) => readFileSync(join(import.meta.dirname, "../../../src-tauri/src/git", file), "utf8");

const HOST_PROGRAMS: [Program, Host][] = [
  ["gh", "github"],
  ["forgejo_api", "forgejo"],
];

// The next steps differ on purpose: the Doctor's button says "Check again" and
// it may send the owner to the Git page, whose own button says "Try again".
test("a host's trouble has the same words on both pages", async () => {
  const troubles = ["not_set_up", "not_signed_in", "no_answer", "bad_answer", "stopped"] as const;
  for (const [program, host] of HOST_PROGRAMS) {
    for (const trouble of troubles) {
      expect(await gitScreen(host, trouble)).toContain(stateView(program, { state: trouble }).words);
    }
  }
});

test("both pages give the same commands", async () => {
  const signIn = stateView("gh", { state: "not_signed_in" }).command;
  expect(await gitScreen("github", "not_signed_in")).toContain(`“${signIn}”`);

  // "Not installed" differs on purpose: the Doctor names it like its other
  // rows, under the program's name, and the Git screen says what Rook can't do.
  const gh = stateView("gh", { state: "not_installed" }).command ?? "";
  const ghAdvice = await gitScreen("github", "not_installed");
  for (const command of gh.split(" && ")) expect(ghAdvice).toContain(`“${command}”`);

  const copy = stateView("forgejo_api", { state: "not_installed" }).command ?? "";
  const [, from, to] = copy.match(/^cp (\S+)\/forgejo-api (\S+)\/$/) ?? [];
  const forgejoAdvice = await gitScreen("forgejo", "not_installed");
  expect(forgejoAdvice).toContain(`“${from}”`);
  expect(forgejoAdvice).toContain(`“${to}”`);
});

// The backend words these for the Git screen.
test("Git's install, update and identity commands match the backend's", () => {
  const run = source("run.rs");
  for (const state of [{ state: "git_missing" }, { state: "git_too_old", version: "2.0.0" }] as const) {
    expect(run).toContain(`\`${stateView("git", state).command}\``);
  }
  // On purpose, a refused commit offers the setting for its one repository and
  // names `--global`; the Doctor has no repository, so it gives the global one.
  const commit = source("commit.rs");
  const unset = stateView("git", { state: "git_installed", version: "2.56.1", name_set: false, email_set: false });
  for (const line of unset.command?.split("\n") ?? [""]) {
    const local = line.replace(" --global", "").replace(/"/g, '\\"');
    expect(commit).toContain(local);
  }
  expect(commit).toContain("`git config --global`");
});
