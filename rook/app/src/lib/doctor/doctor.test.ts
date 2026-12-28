// Tests for the Doctor page: every state's words, the whole list when
// everything is missing, a copy that runs nothing, and unfiltered program text.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { sections } from "../shell/navigation";
import Doctor from "./Doctor.svelte";
import { DoctorBackend, missingChecks } from "./fixtures/backend";
import type { Check, Program, State } from "./protocol";
import { PROGRAMS, stateView, stillWorks } from "./words";

let shown: ReturnType<typeof mount> | undefined;

const settle = async () => {
  for (let turns = 0; turns < 10; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string, within: ParentNode = document) => [
  ...within.querySelectorAll<HTMLElement>(selector),
];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const row = (program: Program) => $(`[data-program='${program}']`) as HTMLElement;
const rows = () => all("[data-program]");

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  await settle();
  clearMocks();
  document.body.replaceChildren();
});

async function show(backend: DoctorBackend) {
  shown = mount(Doctor, { target: document.body, props: {} });
  await vi.waitFor(() => expect(backend.count("doctor_check")).toBe(1));
  await settle();
}

test("Overview is a line under This PC, with a known icon", () => {
  expect(sections.find((section) => section.id === "doctor")).toMatchObject({ label: "Overview", icon: "chart", group: "This PC" });
});

// The tests have no layout, so the rule itself is read: beside a long state, a
// column that can't wrap left the program's name one letter wide.
test("a program's state may go under its name", () => {
  const source = readFileSync(join(import.meta.dirname, "Doctor.svelte"), "utf8");
  const row = source.match(/\.checks > li \{[^}]*\}/)?.[0] ?? "";
  expect(row).toContain("flex-wrap: wrap");
});

test("every state has its own words, icon and next step", () => {
  // Unlike kinds of state have unlike drawings, and none of them reads as updating.
  const table: [Program, State, string, string, string][] = [
    ["ollama", { state: "running", version: "0.5.1", started_by_rook: true }, "Running, version 0.5.1", "security", "Nothing to do"],
    ["ollama", { state: "not_running" }, "Not running", "stop", "Start it"],
    ["opencode", { state: "not_running" }, "Not running", "stop", "when a chat needs it"],
    ["ollama", { state: "not_installed" }, "Not installed", "plus", "Install it"],
    ["opencode", { state: "not_installed" }, "Not installed", "plus", "Install it"],
    ["comfyui", { state: "not_installed" }, "Not installed", "plus", "ROOK_COMFYUI_DIR"],
    ["comfyui", { state: "not_running" }, "Not running", "stop", "image job"],
    ["ollama", { state: "leaves_machine" }, "Set for another machine", "bell", "OLLAMA_HOST"],
    ["ollama", { state: "runtime_error" }, "Gave an error", "bell", "Restart Ollama"],
    ["git", { state: "git_installed", version: "2.56.1", name_set: true, email_set: true }, "Installed, version 2.56.1 · Name set · Email set", "security", "Nothing to do"],
    ["git", { state: "git_installed", version: "2.56.1", name_set: false, email_set: true }, "Installed, version 2.56.1 · Name not set · Email set", "bell", "Set your Git name"],
    ["git", { state: "git_too_old", version: "2.0.0" }, "Installed, version 2.0.0, too old for Rook", "bell", "Update it"],
    ["git", { state: "git_missing" }, "Not installed", "plus", "Install it"],
    ["gh", { state: "ready" }, "Ready", "security", "Nothing to do"],
    ["gh", { state: "not_asked" }, "Not checked yet", "moon", "first asks GitHub"],
    ["forgejo_api", { state: "not_asked" }, "Not checked yet", "moon", "Open the Git page"],
    ["gh", { state: "not_installed" }, "Not installed", "plus", "GitHub CLI"],
    ["forgejo_api", { state: "not_installed" }, "Not installed", "plus", "Zanmarchy repository"],
    ["forgejo_api", { state: "not_set_up" }, "Forgejo is not set up", "person", "first lines"],
    ["gh", { state: "not_signed_in" }, "Not signed in to GitHub", "person", "Sign in to GitHub"],
    ["forgejo_api", { state: "not_signed_in" }, "Not signed in to Forgejo", "person", "new token"],
    ["gh", { state: "no_answer" }, "GitHub can't be reached", "bell", "connection"],
    ["gh", { state: "bad_answer" }, "GitHub gave an answer that Rook can't use", "bell", "in a while"],
    ["gh", { state: "stopped" }, "GitHub was not asked to the end", "bell", "check again"],
    ["gh", { state: "not_saved" }, "Address not saved", "bell", "data folder"],
    ["claude", { state: "installed" }, "Installed, sign-in not checked", "moon", "sign in from a terminal"],
    ["codex", { state: "installed" }, "Installed, sign-in not checked", "moon", "sign in from a terminal"],
    ["clamav", { state: "installed" }, "Installed", "security", "Nothing to do"],
    ["clamav", { state: "absent" }, "Not installed", "plus", "ClamAV"],
    ["codex", { state: "absent" }, "Not installed", "plus", "Install codex"],
    ["ollama", { state: "timed_out" }, "Timed out", "bell", "Check again"],
    ["ollama", { state: "failed" }, "Check failed", "bell", "Check again"],
  ];
  for (const [program, state, words, icon, next] of table) {
    const view = stateView(program, state);
    expect([program, view.words, view.icon, view.next.includes(next)]).toEqual([program, words, icon, true]);
  }
});

test("only Ollama and OpenCode are required", () => {
  for (const [program, info] of Object.entries(PROGRAMS) as [Program, (typeof PROGRAMS)[Program]][]) {
    expect([program, info.optional]).toEqual([program, program !== "ollama" && program !== "opencode"]);
    expect(info.name.length).toBeGreaterThan(0);
    expect(info.purpose.length).toBeGreaterThan(0);
  }
});

test("an optional program is never shown as a failure", () => {
  const states: State[] = [
    { state: "not_running" },
    { state: "runtime_error" },
    { state: "git_installed", version: "2.56.1", name_set: false, email_set: false },
    { state: "git_too_old", version: "2.0.0" },
    { state: "git_missing" },
    { state: "not_installed" },
    { state: "not_set_up" },
    { state: "not_signed_in" },
    { state: "no_answer" },
    { state: "bad_answer" },
    { state: "absent" },
    { state: "timed_out" },
    { state: "failed" },
  ];
  for (const [program, info] of Object.entries(PROGRAMS) as [Program, (typeof PROGRAMS)[Program]][]) {
    if (!info.optional) continue;
    for (const state of states) expect([program, stateView(program, state).tone]).not.toEqual([program, "problem"]);
  }
});

test("a missing required program is a problem with a command to install it", () => {
  for (const program of ["ollama", "opencode"] as const) {
    const found = stateView(program, { state: "not_installed" });
    expect([found.tone, found.command]).toEqual(["problem", `sudo pacman -S ${program}`]);
  }
});

test("a found claude or codex is no failure, and nothing is offered to run", () => {
  for (const program of ["claude", "codex"] as const) {
    const found = stateView(program, { state: "installed" });
    expect([found.tone, found.command]).toEqual(["quiet", null]);
  }
});

test("forgejo-api not asked yet says when pushing is refused", () => {
  expect(stateView("forgejo_api", { state: "not_asked" }).next).toContain("never reached Forgejo, it refuses to push");
  expect(stateView("gh", { state: "not_asked" }).next).not.toContain("push");
});

test("an optional program that is not there says what still works, and only then", async () => {
  const missing: Partial<Record<Program, State>> = {
    comfyui: { state: "not_installed" },
    git: { state: "git_missing" },
    gh: { state: "not_installed" },
    forgejo_api: { state: "not_installed" },
    claude: { state: "absent" },
    codex: { state: "absent" },
    clamav: { state: "absent" },
  };
  for (const [program, info] of Object.entries(PROGRAMS) as [Program, (typeof PROGRAMS)[Program]][]) {
    const state = missing[program];
    expect([program, Boolean(info.without)]).toEqual([program, info.optional]);
    if (state) expect(stillWorks(program, state)).toBe(info.without);
    expect(stillWorks(program, { state: "timed_out" })).toBeNull();
  }
  expect(stillWorks("ollama", { state: "not_installed" })).toBeNull();

  await show(new DoctorBackend());
  expect(row("clamav").textContent).toContain("The rest of Rook still works.");
  expect(row("ollama").textContent).not.toContain("still work");
});

test("both Git settings get their own command line, shown as they are copied", async () => {
  await show(
    new DoctorBackend([
      { program: "git", state: { state: "git_installed", version: "2.56.1", name_set: false, email_set: false } },
    ]),
  );
  expect(row("git").querySelector("code")?.textContent).toBe(
    'git config --global user.name "Your Name"\ngit config --global user.email "you@example.com"',
  );
});

test("with everything missing the page still names every program and next step", async () => {
  const backend = new DoctorBackend();
  await show(backend);

  expect(rows()).toHaveLength(9);
  expect($("h1")?.textContent).toBe("Overview");
  for (const check of missingChecks()) {
    const line = row(check.program);
    expect(line.textContent).toContain(PROGRAMS[check.program].name);
    expect(line.textContent).toContain(PROGRAMS[check.program].purpose);
  }
  expect(all(".optional")).toHaveLength(7);
  expect(row("ollama").textContent).toContain("ollama serve");
  expect(row("git").textContent).toContain("pacman -S git");
  expect(row("gh").textContent).toContain("github-cli");
  expect(row("forgejo_api").textContent).toContain("forgejo-api");
  expect(row("clamav").textContent).toContain("pacman -S clamav");
  expect(all("button").every((button) => button.getAttribute("type") === "button")).toBe(true);
  expect(all("button").some((button) => textIn(button) === "Check again")).toBe(true);
});

test("Check again asks again and shows what came back", async () => {
  const backend = new DoctorBackend();
  await show(backend);
  expect(row("ollama").textContent).toContain("Not running");

  backend.replies.doctor_check = () => [
    { program: "ollama", state: { state: "running", version: "0.5.1", started_by_rook: true } },
    { program: "opencode", state: { state: "ready" } },
    { program: "comfyui", state: { state: "ready" } },
    { program: "git", state: { state: "git_installed", version: "2.56.1", name_set: true, email_set: true } },
    { program: "gh", state: { state: "ready" } },
    { program: "forgejo_api", state: { state: "ready" } },
    { program: "claude", state: { state: "installed" } },
    { program: "codex", state: { state: "installed" } },
    { program: "clamav", state: { state: "installed" } },
  ] satisfies Check[];
  all("button").find((button) => textIn(button) === "Check again")?.click();
  await vi.waitFor(() => expect(backend.count("doctor_check")).toBe(2));
  await settle();
  expect(row("ollama").textContent).toContain("Running");
  // The tag says what the program is, whatever its state.
  expect(all(".optional")).toHaveLength(7);
});

test("a whole check that fails still opens the page and says so", async () => {
  const backend = new DoctorBackend();
  backend.replies.doctor_check = () => Promise.reject({ message: "the whole check broke" });
  shown = mount(Doctor, { target: document.body, props: {} });
  await vi.waitFor(() => expect($("[role=alert]")).not.toBeNull());
  await settle();
  expect($("h1")?.textContent).toBe("Overview");
  expect($("[role=alert]")?.textContent).toContain("The check did not finish");
  expect($("[role=alert]")?.textContent).toContain("the whole check broke");

  backend.replies.doctor_check = () => missingChecks();
  all("button").find((button) => textIn(button) === "Check again")?.click();
  await vi.waitFor(() => expect(rows()).toHaveLength(9));
  await settle();
  expect($("[role=alert]")).toBeNull();
});

test("a command is copied, and nothing is run", async () => {
  const backend = new DoctorBackend();
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await show(backend);

  const button = all("button").find((one) => textIn(one) === "Copy") as HTMLButtonElement;
  button.focus();
  button.click();
  await vi.waitFor(() => expect(copy).toHaveBeenCalledWith("ollama serve"));
  await settle();
  expect($("[role=status]")?.textContent).toBe("Copied.");
  expect(backend.count("doctor_check")).toBe(1);
});

test("what a program printed is shown filtered, never as markup", async () => {
  const backend = new DoctorBackend([
    {
      program: "ollama",
      state: { state: "running", version: '1.0\n\u001b[31mred\u202e\u0007 <img src=x>', started_by_rook: true },
    },
  ]);
  await show(backend);
  const line = row("ollama");
  expect(line.textContent).toContain("\\u{a}");
  expect(line.textContent).toContain("\\u{1b}");
  expect(line.textContent).toContain("\\u{202e}");
  expect(line.textContent).toContain("\\u{7}");
  expect(line.textContent).not.toContain("\u001b");
  expect(line.querySelector("img")).toBeNull();
});
