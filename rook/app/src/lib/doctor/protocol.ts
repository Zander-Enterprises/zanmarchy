// What the Doctor backend sends the page. Only the state kinds are shown; a
// version can come from a program and is passed through `visibleLine`.

export type Program =
  | "ollama"
  | "opencode"
  | "comfyui"
  | "git"
  | "gh"
  | "forgejo_api"
  | "claude"
  | "codex"
  | "clamav";

export type State =
  | { state: "running"; version: string; started_by_rook: boolean }
  | { state: "not_running" }
  | { state: "leaves_machine" }
  | { state: "runtime_error" }
  | { state: "git_installed"; version: string; name_set: boolean; email_set: boolean }
  | { state: "git_too_old"; version: string }
  | { state: "git_missing" }
  | { state: "ready" }
  | { state: "not_asked" }
  | { state: "not_installed" }
  | { state: "not_set_up" }
  | { state: "not_signed_in" }
  | { state: "no_answer" }
  | { state: "bad_answer" }
  | { state: "stopped" }
  | { state: "not_saved" }
  | { state: "installed" }
  | { state: "absent" }
  | { state: "timed_out" }
  | { state: "failed" };

export interface Check {
  program: Program;
  state: State;
}
