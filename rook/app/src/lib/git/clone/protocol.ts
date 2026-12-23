// What the Git backend sends the clone dialog, as docs/rook-git.md (G7) has it.
import type { HostTrouble } from "../frame/HostProblem.svelte";
import type { Host } from "../frame/protocol";
import type { Progress } from "../sync/protocol";

export const CLONE_EVENT = "rook://git-clone";

/** Carried by CLONE_EVENT. */
export type CloneProgress = Progress;

export interface Entry {
  /** As `owner/name`. */
  full_name: string;
  description: { text: string; cut: boolean };
  private: boolean;
  /** The ID of the repository on this PC that is this one. */
  here: string | null;
}

/** A host's repositories, or why it can't be asked now. */
export type Listed =
  | { number: number; repositories: Entry[]; whole: boolean }
  | { problem: { kind: HostTrouble; why: string } };

/** One way to have the chosen repository. */
export interface Offer {
  host: Host;
  full_name: string;
  /** The folder a clone would make. */
  target: string;
  here: string | null;
  /** Why it can't be cloned. */
  refused: string | null;
}

export interface Choice {
  number: number;
  /** Forgejo's first, when it has the chosen GitHub repository too. */
  offers: Offer[];
  /** Why Rook can't tell whether Forgejo has it too. */
  unsure: string | null;
}

export interface Done {
  repository: string;
  has_submodules: boolean;
}
