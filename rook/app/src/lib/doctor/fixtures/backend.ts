// A stand-in for the Doctor backend in tests. It answers what a test tells it.
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Check } from "../protocol";

/** Every program absent, so the page has its hardest case. */
export const missingChecks = (): Check[] => [
  { program: "ollama", state: { state: "not_running" } },
  { program: "opencode", state: { state: "not_running" } },
  { program: "comfyui", state: { state: "not_running" } },
  { program: "git", state: { state: "git_missing" } },
  { program: "gh", state: { state: "not_installed" } },
  { program: "forgejo_api", state: { state: "not_installed" } },
  { program: "claude", state: { state: "absent" } },
  { program: "codex", state: { state: "absent" } },
  { program: "clamav", state: { state: "absent" } },
];

export class DoctorBackend {
  calls: string[] = [];
  replies: Record<string, () => unknown>;

  constructor(reply: Check[] = missingChecks()) {
    this.replies = { doctor_check: () => reply };
    mockIPC((command) => {
      this.calls.push(command);
      return this.replies[command]?.();
    });
  }

  count(command: string) {
    return this.calls.filter((call) => call === command).length;
  }
}
