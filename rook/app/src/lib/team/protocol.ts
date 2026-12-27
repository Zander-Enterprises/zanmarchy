// What the backend says about the team's roles (`team/mod.rs`), and the page's words for it.

export type RoleId = "chat" | "keeper" | "manager" | "coder" | "reviewer";
export type Part = "project_rules" | "your_role" | "notes" | "chat" | "brief" | "findings" | "change" | "checks" | "reasoning";

export interface Role {
  role: RoleId;
  is_running: boolean;
  /** What it is told, in this order. */
  gets: Part[];
  default_words: string;
  /** The owner's own words, if they wrote any. */
  words: string | null;
}

/** The backend's limit, in bytes (`MAX_WORDS`). */
export const MAX_WORDS = 4 * 1024;

export const ROLES: Record<RoleId, { name: string; does: string }> = {
  chat: { name: "Chat", does: "Answers you in an ordinary chat." },
  keeper: { name: "Memory keeper", does: "Keeps short notes and finds the right ones when a job starts." },
  manager: { name: "Manager", does: "Talks with you, splits a job into small tasks and hands them out." },
  coder: { name: "Coder", does: "Does one small task." },
  reviewer: { name: "Reviewer", does: "Checks each change before the pull request." },
};

export const PARTS: Record<Part, string> = {
  project_rules: "The project's rules (AGENTS.md)",
  your_role: "The words below",
  notes: "Notes from memory",
  chat: "The chat",
  brief: "The brief for the task",
  findings: "What was wrong in the tries before",
  change: "The finished change",
  checks: "The test results",
  reasoning: "The coder's reasoning",
};
