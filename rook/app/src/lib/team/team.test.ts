// Tests for the Team page: what each role is told, and saving the owner's words.
import { mockIPC } from "@tauri-apps/api/mocks";
import { flushSync } from "svelte";
import { afterEach, expect, test } from "vitest";
import { alerts, all, button, cleanUp, describing, labelled, leave, settle, show, textIn, use } from "../hub/fixtures/screen";
import { sections } from "../shell/navigation";
import { drafts } from "./drafts.svelte";
import { MAX_WORDS, type Role } from "./protocol";
import Team from "./Team.svelte";

afterEach(async () => {
  await cleanUp();
  delete drafts.chat;
  delete drafts.coder;
});

const CHAT: Role = {
  role: "chat",
  is_running: true,
  gets: ["project_rules", "your_role", "chat"],
  default_words: "",
  words: null,
};
const CODER: Role = {
  role: "coder",
  is_running: false,
  gets: ["project_rules", "your_role", "brief"],
  default_words: "You do one task.",
  words: null,
};

/** The answers to what the page asks for the job and the machines, which have tests of their own. */
const JOBLESS: Record<string, unknown> = {
  "plugin:event|listen": 1,
  "plugin:event|unlisten": null,
  job_look: { job: null, models: null },
  project_list: { path: "/p", real: "/p", names: [], left_out: 0 },
  model_list: [],
  machines_look: { machines: [], chosen: null, problem: null },
};

/** Shows the page over a backend that keeps the words it is given. */
async function open() {
  const roles = structuredClone([CHAT, CODER]);
  const backend = { saved: [] as unknown[], refuses: "" };
  mockIPC((command, payload) => {
    if (command in JOBLESS) return JOBLESS[command];
    if (backend.refuses) return Promise.reject({ kind: "store", message: backend.refuses });
    if (command === "team_roles") return structuredClone(roles);
    const { role, words } = payload as { role: string; words: string };
    backend.saved.push([command, role, words]);
    const one = roles.find((known) => known.role === role) as Role;
    one.words = words.trim() || null;
    return structuredClone(one);
  });
  show(Team);
  await settle();
  return backend;
}

/** The roles' blocks, without the job's. */
const blocks = () => all("section").filter((one) => one.querySelector("ol[aria-labelledby]"));
const block = (at: number) => blocks()[at] as HTMLElement;
const field = (name: string) => labelled(`Your words for the ${name}`) as unknown as HTMLTextAreaElement;
const isUnavailable = (label: string, within: HTMLElement) =>
  button(label, within).getAttribute("aria-disabled") === "true";

function write(into: HTMLTextAreaElement, text: string) {
  into.value = text;
  into.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

test("Team has its line in the sidebar, under Settings", () => {
  expect(sections.find((section) => section.label === "Team")?.group).toBe("Settings");
});

test("each role shows what it is told, in order, and Rook's words", async () => {
  await open();
  expect(blocks().map((one) => textIn(one.querySelector("h2")))).toEqual(["Chat", "Coder"]);
  expect(all("li", block(1)).map(textIn)).toEqual([
    "The project's rules (AGENTS.md)",
    "The words below",
    "The brief for the task",
  ]);
  expect([field("chat").value, field("coder").value]).toEqual(["", "You do one task."]);
  // Only a role that doesn't run yet says so.
  expect(textIn(block(0))).not.toContain("doesn't run this role yet");
  expect(textIn(block(1))).toContain("Rook doesn't run this role yet.");
});

test("words are saved, and Rook's brought back", async () => {
  const backend = await open();
  expect(isUnavailable("Save", block(1)) && isUnavailable("Use Rook's words", block(1))).toBe(true);
  await use("Save", block(1));
  await use("Use Rook's words", block(1));
  expect(backend.saved).toEqual([]);

  write(field("coder"), "Write a test first.");
  await use("Save", block(1));
  expect(backend.saved).toEqual([["team_set_words", "coder", "Write a test first."]]);
  expect(all("[role=status]", block(1)).map(textIn)).toEqual(["Saved."]);
  expect(isUnavailable("Save", block(1))).toBe(true);

  await use("Use Rook's words", block(1));
  expect(backend.saved[1]).toEqual(["team_set_words", "coder", ""]);
  expect(field("coder").value).toBe("You do one task.");
});

test("a role without words of Rook's offers to remove the owner's", async () => {
  const backend = await open();
  write(field("chat"), "Be brief.");
  await use("Save", block(0));
  await use("Remove your words", block(0));
  expect(backend.saved[1]).toEqual(["team_set_words", "chat", ""]);
  expect(field("chat").value).toBe("");
  expect(all("[role=status]", block(0)).map(textIn)).toEqual(["Your words are gone."]);
});

test("what was typed survives a failure and leaving the page", async () => {
  const backend = await open();
  write(field("chat"), "Be brief.");
  backend.refuses = "the disk is full";
  await use("Save", block(0));
  expect(alerts()).toEqual(["! the disk is full"]);
  expect(field("chat").value).toBe("Be brief.");

  await leave();
  await open();
  expect(field("chat").value).toBe("Be brief.");
  expect(isUnavailable("Save", block(0))).toBe(false);
});

test("words that are too long can't be saved, and the field says why", async () => {
  const backend = await open();
  // Two bytes each.
  const longest = "é".repeat(MAX_WORDS / 2);
  write(field("chat"), longest);
  expect(isUnavailable("Save", block(0))).toBe(false);
  write(field("chat"), `${longest}x`);
  expect(describing(field("chat"))).toEqual(["These words are too long to save. A role takes at most 4 KiB."]);
  await use("Save", block(0));
  expect(backend.saved).toEqual([]);
});

test("a page that can't read the roles says why and tries again", async () => {
  const backend = { fails: true };
  mockIPC((command) => {
    if (command in JOBLESS) return JOBLESS[command];
    return backend.fails ? Promise.reject({ kind: "store", message: "it is damaged" }) : [CHAT];
  });
  show(Team);
  await settle();
  expect(textIn(document.body)).toContain("it is damaged");
  backend.fails = false;
  await use("Try again");
  expect(blocks().map((one) => textIn(one.querySelector("h2")))).toEqual(["Chat"]);
});
