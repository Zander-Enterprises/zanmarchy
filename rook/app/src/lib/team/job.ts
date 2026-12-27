// What the backend says about the team's job (`team/jobs.rs`), and what it is told.

/** Sent with the whole `Job` on every change. */
export const JOB_EVENT = "rook://job";

export type Size = "small" | "large";

export interface Models {
  manager: string;
  reviewer: string;
  /** `suits` is the largest task a coder gets. */
  coders: { model: string; suits: Size }[];
}

export type Task = { name: string; change: string; files: string[] } & (
  | { state: "waiting" }
  | { state: "coding"; source: string }
  | { state: "checking" }
  | { state: "done"; source: string }
  | { state: "stuck"; why: string }
);

/** What a model or the owner wrote in it is any text. */
export type Job = {
  project: string;
  asked: string;
  is_paused: boolean;
  is_stopped: boolean;
  /** The branch with the finished tasks; null while there is none. */
  branch: string | null;
  tasks: Task[];
  /** The models that could not be reached any more. */
  lost: { source: string; why: string }[];
  /** The folder with unfinished work, once the job has ended. */
  left: string | null;
} & ({ phase: "planning" | "working" | "ended" } | { phase: "failed"; why: string });

export interface TeamView {
  job: Job | null;
  /** Those of the last job. */
  models: Models | null;
}

export const isRunning = (job: Job | null) => job?.phase === "planning" || job?.phase === "working";
