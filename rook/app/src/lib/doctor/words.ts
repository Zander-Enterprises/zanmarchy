// The Doctor page's words: what each program is for, what its state means, and
// the one next step. A host's troubles are worded as on the Git page. A version
// passes through `visibleLine`, since a program printed it; the rest is fixed.
import { visibleLine } from "../chat/text";
import type { IconName } from "../components/icons";
import { GH_INSTALL, GH_SIGN_IN, troubleTitle } from "../git/frame/words";
import type { Host } from "../git/frame/protocol";
import type { Program, State } from "./protocol";

export interface ProgramInfo {
  name: string;
  purpose: string;
  optional: boolean;
  /** What still works while an optional program is not there. */
  without?: string;
}

export const PROGRAMS: Record<Program, ProgramInfo> = {
  ollama: { name: "Ollama", purpose: "Runs the local chat models.", optional: false },
  opencode: { name: "OpenCode", purpose: "Connects the chat to Ollama.", optional: false },
  comfyui: { name: "ComfyUI", purpose: "Runs local image models.", optional: true, without: "Chat still works." },
  git: {
    name: "Git",
    purpose: "Shows changes, history and commits.",
    optional: true,
    without: "Chat still works, without new worktrees.",
  },
  gh: {
    name: "gh",
    purpose: "Reads and updates repositories on GitHub.",
    optional: true,
    without: "Local Git work and Forgejo still work.",
  },
  forgejo_api: {
    name: "forgejo-api",
    purpose: "Reads and updates repositories on Forgejo.",
    optional: true,
    without: "Local Git work still works; so does pushing to a Forgejo remote once Rook knows Forgejo's address.",
  },
  claude: { name: "claude", purpose: "Runs the claude engine.", optional: true, without: "Local chat still works." },
  codex: { name: "codex", purpose: "Runs the codex engine.", optional: true, without: "Local chat still works." },
  clamav: { name: "ClamAV", purpose: "Scans files for viruses.", optional: true, without: "The rest of Rook still works." },
};

const MISSING: State["state"][] = ["not_installed", "absent", "git_missing"];

/** What still works, said only for an optional program that is not there. */
export function stillWorks(program: Program, state: State): string | null {
  return MISSING.includes(state.state) ? (PROGRAMS[program].without ?? null) : null;
}

/** A state's colour. "problem" is only for a program Rook can't do without. */
export type Tone = "ok" | "problem" | "quiet" | "note";

export interface StateView {
  words: string;
  icon: IconName;
  tone: Tone;
  next: string;
  /** A command the owner may run; the page only copies it. */
  command: string | null;
}

/** The drawing of a state that is not fine, by what kind of state it is. */
const ICONS: Record<State["state"], IconName> = {
  not_installed: "plus",
  absent: "plus",
  git_missing: "plus",
  not_running: "stop",
  not_asked: "moon",
  installed: "moon",
  not_set_up: "person",
  not_signed_in: "person",
  // Something is wrong. The first two are only ever drawn when fine.
  running: "bell",
  ready: "bell",
  git_installed: "bell",
  git_too_old: "bell",
  leaves_machine: "bell",
  runtime_error: "bell",
  no_answer: "bell",
  bad_answer: "bell",
  stopped: "bell",
  not_saved: "bell",
  timed_out: "bell",
  failed: "bell",
};

/** A state's view before its drawing is picked. */
type Unsigned = Omit<StateView, "icon">;

function view(words: string, tone: Tone, next: string, command: string | null = null): Unsigned {
  return { words, tone, next, command };
}

const ready = (words: string) => view(words, "ok", "Nothing to do.");

/** The commands for the Git settings that are not set, one a line. */
function identityCommand(nameSet: boolean, emailSet: boolean): string {
  const lines: string[] = [];
  if (!nameSet) lines.push('git config --global user.name "Your Name"');
  if (!emailSet) lines.push('git config --global user.email "you@example.com"');
  return lines.join("\n");
}

function gitView(version: string, nameSet: boolean, emailSet: boolean): Unsigned {
  const set = (is: boolean) => (is ? "set" : "not set");
  const words = `Installed, version ${visibleLine(version)} · Name ${set(nameSet)} · Email ${set(emailSet)}`;
  if (nameSet && emailSet) return ready(words);
  return view(words, "note", "Set your Git name and email, then check again.", identityCommand(nameSet, emailSet));
}

function notRunningView(program: Program): Unsigned {
  if (program === "ollama") {
    return view("Not running", "problem", "Start it with this command, then check again.", "ollama serve");
  }
  const need = program === "opencode" ? "a chat" : "an image job";
  return view("Not running", "quiet", `Rook starts it when ${need} needs it.`);
}

/** The programs the backend can report as not installed: a next step for each. */
const INSTALL: Partial<Record<Program, { next: string; command: string | null }>> = {
  ollama: { next: "Install it, then check again.", command: "sudo pacman -S ollama" },
  opencode: { next: "Install it, then check again.", command: "sudo pacman -S opencode" },
  comfyui: {
    next: "Rook starts it from ~/Tools/ComfyUI, or the folder ROOK_COMFYUI_DIR names, with Python in its .venv. Set it up there, then check again.",
    command: null,
  },
  gh: {
    next: "Install the GitHub CLI and sign in, then check again.",
    command: `${GH_INSTALL} && ${GH_SIGN_IN}`,
  },
  forgejo_api: {
    next: "Run this in the Zanmarchy repository to copy it to a folder on your PATH, then check again.",
    command: "cp agents/bin/forgejo-api ~/.local/bin/",
  },
};

function notInstalledView(program: Program): Unsigned {
  const step = INSTALL[program];
  const tone: Tone = PROGRAMS[program].optional ? "quiet" : "problem";
  return view("Not installed", tone, step?.next ?? "Install it, then check again.", step?.command ?? null);
}

/** Rook only looks for claude and codex: it can't say whether they are signed in. */
function installedView(program: Program): Unsigned {
  if (program === "clamav") return ready("Installed");
  return view("Installed, sign-in not checked", "quiet", "If you have not yet, sign in from a terminal.");
}

export function stateView(program: Program, state: State): StateView {
  const words = wordsOf(program, state);
  return { ...words, icon: words.tone === "ok" ? "security" : ICONS[state.state] };
}

function wordsOf(program: Program, state: State): Unsigned {
  const { name, optional } = PROGRAMS[program];
  const broken: Tone = optional ? "note" : "problem";
  // Only gh and forgejo-api have a host's troubles.
  const host: Host = program === "gh" ? "github" : "forgejo";
  switch (state.state) {
    case "running":
      return ready(state.version.trim() === "" ? "Running" : `Running, version ${visibleLine(state.version)}`);
    case "not_running":
      return notRunningView(program);
    case "leaves_machine":
      return view("Set for another machine", broken, "Remove OLLAMA_HOST, or set it to 127.0.0.1:11434, then restart Rook.");
    case "runtime_error":
      return view("Gave an error", broken, `Restart ${name}, then check again.`);
    case "git_installed":
      return gitView(state.version, state.name_set, state.email_set);
    case "git_too_old":
      return view(
        `Installed, version ${visibleLine(state.version)}, too old for Rook`,
        "note",
        "Update it, then check again.",
        "sudo pacman -Syu git",
      );
    case "git_missing":
      return view("Not installed", "quiet", "Install it, then check again.", "sudo pacman -S git");
    case "ready":
      return ready("Ready");
    case "not_asked":
      return view(
        "Not checked yet",
        "quiet",
        program === "gh"
          ? "Rook learns this when the Git page first asks GitHub, such as for its pull requests. Then check again."
          : "Open the Git page, which asks Forgejo, then check again. If Rook has never reached Forgejo, it refuses to push until it has once.",
      );
    case "not_installed":
      return notInstalledView(program);
    case "not_set_up":
      return view(troubleTitle(state.state, host), "quiet", "Set up forgejo-api in a terminal; its first lines say how.");
    case "not_signed_in":
      return program === "gh"
        ? view(troubleTitle(state.state, host), "quiet", "Sign in to GitHub, then check again.", GH_SIGN_IN)
        : view(troubleTitle(state.state, host), "quiet", "Give forgejo-api a new token in a terminal, then check again.");
    case "no_answer":
      return view(troubleTitle(state.state, host), "quiet","Check the connection, then use the Git page and check again.");
    case "bad_answer":
      return view(troubleTitle(state.state, host), "quiet", "Try the Git page again in a while, then check again.");
    case "stopped":
      return view(troubleTitle(state.state, host), "quiet", "Open the Git page again, then check again.");
    case "not_saved":
      return view("Address not saved", "quiet", "See that Rook's data folder can be written, then check again.");
    case "installed":
      return installedView(program);
    case "absent":
      return view(
        "Not installed",
        "quiet",
        `Install ${name} if you want to use it, then check again.`,
        program === "clamav" ? "sudo pacman -S clamav" : null,
      );
    case "timed_out":
      return view("Timed out", "note", "Check again.");
    case "failed":
      return view("Check failed", "note", "Check again.");
  }
}
