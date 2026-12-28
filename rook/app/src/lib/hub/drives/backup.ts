// The words of Back up now: why it is off, the question's facts, and what is
// known after a yes.
import type { BackedUp, Blocked, Drives } from "../protocol";
import { reasonWords } from "./words";

export const BLOCKED: Record<Blocked, string> = {
  not_set_up: "Backup isn't set up on this drive.",
  not_connected: "The drive isn't connected.",
  failing: "The drive is failing. Replace it.",
  copy_running: "A copy is running or waiting to start.",
  read_check_running: "A read check is running.",
  no_space: "The drive is full.",
  too_soon: "A backup was asked for less than 5 minutes ago.",
};

/** A yes that counted for nothing, and gets a new question. */
export type Uncounted = "too_late" | "not_counted";

export const UNCOUNTED: Record<Uncounted, string> = {
  too_late: "your yes came too late",
  not_counted: "the server no longer counted your yes",
};

/** `2026-05-30T02:30:00Z` as `2026-05-30 02:30 UTC`. */
export function utcWords(time: string | null): string {
  return time === null ? "none recorded" : `${time.slice(0, 10)} ${time.slice(11, 16)} UTC`;
}

/** What the newest yes led to; `failed` is a rejection, so nothing started. */
export type Outcome = BackedUp | { kind: "failed"; reason: string };

/**
 * What is known now. `drives` is the newest reading, or null while there is
 * none. `name` is already safe to show.
 */
export function outcomeWords(outcome: Outcome, name: string, drive: string, drives: Drives | null): string {
  switch (outcome.kind) {
    case "started":
      return `${name}: ${progressWords(outcome.requested_at, drive, drives)}`;
    case "blocked":
      return `${name}: nothing started. ${BLOCKED[outcome.blocked]}`;
    case "too_late":
    case "not_counted":
      return `${name}: nothing started, because ${UNCOUNTED[outcome.kind]}.`;
    case "failed":
      return `${name}: nothing started. ${outcome.reason}`;
    case "unknown":
      return unknownWords(name, drive, drives);
  }
}

/** Speaks of the drive's card only while there is one. */
function unknownWords(name: string, id: string, drives: Drives | null): string {
  const words = `${name}: Rook doesn't know whether the server took your request. It was not sent again.`;
  const hasCard = drives?.backups.some((one) => one.id === id);
  return hasCard ? `${words} This card shows what the server says now.` : words;
}

/** How a copy that the server took stands. Both times are by the server's clock. */
function progressWords(requestedAt: string, id: string, drives: Drives | null): string {
  if (drives === null) return "started, and the server took the request. Rook can't read how it went right now.";
  const waiting = "started, and the server took the request. The copy hasn't shown up yet.";
  const requested = Date.parse(requestedAt);
  const drive = drives.backups.find((one) => one.id === id);
  // A reading from before the request says nothing about it.
  if (drive === undefined || Date.parse(drives.checked_at) <= requested) return waiting;
  if (drive.copy !== null) return "the copy is running.";
  const run = drive.last_run;
  if (run?.finished_at != null && Date.parse(run.finished_at) >= requested) {
    if (run.result === "completed") return "done. The copy completed.";
    if (run.result === "completed_with_warnings") return `done, with warnings. ${reasonWords(run.reason)}`;
    if (run.result === "failed") return `the copy failed. ${reasonWords(run.reason)}`;
    return "Rook doesn't know how the copy ended.";
  }
  // While the request waits, the server calls every drive busy.
  if (drive.backup_blocked === "copy_running") return waiting;
  return "Rook doesn't know whether the copy ran, as the server shows none.";
}
