// The Server screen's words for what the server answered. A name goes through
// `visible`; the rest is Rook's own wording.
import type { AppState } from "../protocol";
import type { StatusWords } from "../status";

export function appStatus(state: AppState): StatusWords {
  const words: Record<AppState, string> = {
    healthy: "Healthy",
    restarting: "Restarting",
    stopped: "Stopped",
    unknown: "Unknown",
  };
  const icon: Record<AppState, StatusWords["icon"]> = {
    healthy: "security",
    restarting: "updates",
    stopped: "storage",
    unknown: "storage",
  };
  return { icon: icon[state], words: words[state], detail: "" };
}
