// The Doctor page's words: what each program is for, what its state means, and
// the one next step. A version passes through `visibleLine`, since a program
// printed it; everything else here is fixed text.
import { visibleLine } from "../chat/text";
import type { IconName } from "../components/icons";
import type { Program, State } from "./protocol";

export interface ProgramInfo {
  name: string;
  purpose: string;
  optional: boolean;
}

export const PROGRAMS: Record<Program, ProgramInfo> = {
  ollama: { name: "Ollama", purpose: "Runs the local chat models.", optional: false },
  opencode: { name: "OpenCode", purpose: "Connects the chat to Ollama.", optional: false },
  comfyui: { name: "ComfyUI", purpose: "Runs local image models.", optional: true },
  git: { name: "Git", purpose: "Shows changes, history and commits.", optional: true },
  gh: { name: "gh", purpose: "Reads and updates repositories on GitHub.", optional: true },
  forgejo_api: { name: "forgejo-api", purpose: "Reads and updates repositories on Forgejo.", optional: true },
  claude: { name: "claude", purpose: "Runs the claude engine.", optional: true },
  codex: { name: "codex", purpose: "Runs the codex engine.", optional: true },
  clamav: { name: "ClamAV", purpose: "Scans files for viruses.", optional: true },
};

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

function view(words: string, tone: Tone, next: string, command: string | null = null): StateView {
  const icon: IconName = tone === "ok" ? "security" : "updates";
  return { words, icon, tone, next, command };
}

const ready = (words: string) => view(words, "ok", "Nothing to do.");

/** The commands for the Git settings that are not set, one a line. */
function identityCommand(nameSet: boolean, emailSet: boolean): string {
  const lines: string[] = [];
  if (!nameSet) lines.push('git config --global user.name "Your Name"');
  if (!emailSet) lines.push('git config --global user.email "you@example.com"');
  return lines.join("\n");
}

function gitView(version: string, nameSet: boolean, emailSet: boolean): StateView {
  const set = (is: boolean) => (is ? "set" : "not set");
  const words = `Installed, version ${visibleLine(version)} · Name ${set(nameSet)} · Email ${set(emailSet)}`;
  if (nameSet && emailSet) return ready(words);
  return view(words, "note", "Set your Git name and email, then check again.", identityCommand(nameSet, emailSet));
}

function notRunningView(program: Program): StateView {
  if (program === "ollama") {
    return view(
      "Not running",
      "problem",
      "Start it with this command, then check again. If the command is not found, install it with “sudo pacman -S ollama”.",
      "ollama serve",
    );
  }
  const next =
    program === "opencode"
      ? "Rook starts it when a chat needs it. If a chat fails to start, check that OpenCode is installed."
      : "Rook starts it when an image job needs it.";
  return view("Not running", "quiet", next);
}

/** Only gh and forgejo-api can be reported as not installed by the Git part. */
function notInstalledView(program: Program): StateView {
  if (program === "gh") {
    return view(
      "Not installed",
      "quiet",
      "Install the GitHub CLI and sign in, then check again.",
      "sudo pacman -S github-cli && gh auth login",
    );
  }
  return view(
    "Not installed",
    "quiet",
    "Run this in the Zanmarchy repository to copy it to a folder on your PATH, then check again.",
    "cp agents/bin/forgejo-api ~/.local/bin/",
  );
}

export function stateView(program: Program, state: State): StateView {
  const { name, optional } = PROGRAMS[program];
  const broken: Tone = optional ? "note" : "problem";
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
          : "Open the Git page, which asks Forgejo, then check again.",
      );
    case "not_installed":
      return notInstalledView(program);
    case "not_set_up":
      return view("Not set up", "quiet", "Set up forgejo-api in a terminal; its first lines say how.");
    case "not_signed_in":
      return program === "gh"
        ? view("Not signed in", "quiet", "Sign in to GitHub, then check again.", "gh auth login")
        : view("Not signed in", "quiet", "Give forgejo-api a new token in a terminal, then check again.");
    case "no_answer":
      return view("Can't be reached", "quiet", "Check the connection, then use the Git page and check again.");
    case "bad_answer":
      return view("Unexpected answer", "quiet", "Try the Git page again in a while, then check again.");
    case "stopped":
      return view("Check stopped", "quiet", "Open the Git page again, then check again.");
    case "not_saved":
      return view("Address not saved", "quiet", "See that Rook's data folder can be written, then check again.");
    case "installed":
      return ready("Installed");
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
