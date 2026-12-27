// The Drives screen's words for what the server answered. Names and the one
// model go through `visible`; the rest is Rook's own wording.
import { visible } from "../../chat/text";
import type { IconName } from "../../components/icons";
import { ago, spaceWords } from "../format";
import type {
  BackupDrive,
  CheckResult,
  DriveState,
  Hardware,
  Health,
  KeptCopies,
  MainDrive,
  ReadCheck,
  Reason,
  Run,
  RunResult,
} from "../protocol";
import type { StatusWords } from "../status";

const REASONS: Record<Reason, string> = {
  some_files_unreadable: "Some files couldn't be read.",
  no_space: "The drive filled up.",
  drive_too_small: "The files could never fit on this drive.",
  drive_unavailable: "The drive went away during the copy.",
  other: "The backup tool reported another problem.",
};

const RUNS: Record<RunResult, string> = {
  completed: "Completed",
  completed_with_warnings: "Completed with warnings",
  failed: "Failed",
  unknown: "Result unknown",
};

const CHECKS: Record<CheckResult, string> = {
  passed: "Passed",
  errors_found: "Errors found",
  unknown: "Result unknown",
};

const HEALTHS: Record<Health, string> = {
  passed: "Healthy",
  failing: "Failing",
  unknown: "Unknown",
};

/** The status shown first on a backup drive's card. */
export function backupStatus(drive: BackupDrive): StatusWords {
  const detail = (state: DriveState): string => {
    switch (state) {
      case "not_set_up":
        return "Run sudo drive-backup setup in a terminal on the server.";
      case "not_connected":
        return "Rook can't see this drive.";
      case "failing":
        return "This drive reports that it is failing. Copy to another drive and replace it.";
      case "read_errors":
        return "The last full read check found errors on this drive.";
      case "failed":
        return drive.last_run === null ? "No run was recorded." : reasonWords(drive.last_run.reason);
      case "overdue":
        return "The last good copy is more than 36 hours old, or there is none.";
      case "incomplete":
        return drive.last_run === null ? "No run was recorded." : reasonWords(drive.last_run.reason);
      case "unknown":
        return "Rook can't tell how this drive is.";
      default:
        return "";
    }
  };
  const words: Record<DriveState, string> = {
    not_set_up: "Not set up",
    not_connected: "Not connected",
    failing: "Failing",
    read_errors: "Read errors found",
    copying: "Copying",
    failed: "Last copy failed",
    overdue: "No copy in 36 hours",
    incomplete: "Last copy incomplete",
    unknown: "Unknown",
    healthy: "Healthy",
  };
  const progress =
    drive.state === "copying" && drive.copy?.progress_percent != null
      ? `${drive.copy.progress_percent}%`
      : "";
  return {
    icon: iconOf(drive.state),
    words: progress === "" ? words[drive.state] : `${words[drive.state]} — ${progress}`,
    detail: detail(drive.state),
  };
}

function iconOf(state: DriveState): IconName {
  if (state === "healthy") return "security";
  if (state === "copying") return "updates";
  return "storage";
}

export function mainStatus(drive: MainDrive): StatusWords {
  if (drive.hardware.health === "failing") {
    return {
      icon: "storage",
      words: "Failing",
      detail: "This drive reports that it is failing. Copy to another drive and replace it.",
    };
  }
  if (drive.hardware.health === "unknown") {
    return { icon: "storage", words: "Health unknown", detail: "Rook can't tell how this drive is." };
  }
  return { icon: "security", words: "Healthy", detail: "" };
}

/** The summary first on the screen, never better than the worst drive. */
export function summaryOf(drives: { main: MainDrive; backups: BackupDrive[] }): string {
  const worst = [mainConcern(drives.main), ...drives.backups.map(backupConcern)]
    .filter((concern): concern is Concern => concern !== null)
    .sort((left, right) => left.rank - right.rank)[0];
  if (worst === undefined) return "No backup drives are set up.";
  if (worst.rank === RANK.healthy) return "Your files are safe";
  return worst.words;
}

interface Concern {
  rank: number;
  words: string;
}

// Worst first. Not the server's order for one drive's state, which would put a
// running copy above another drive's failed one.
const RANK: Record<DriveState, number> = {
  failing: 0,
  read_errors: 1,
  failed: 2,
  overdue: 3,
  not_connected: 4,
  not_set_up: 5,
  incomplete: 6,
  unknown: 7,
  copying: 8,
  healthy: 9,
};

function mainConcern(drive: MainDrive): Concern | null {
  if (drive.hardware.health === "failing") {
    return { rank: RANK.failing, words: `${visible(drive.name)}: drive is failing.` };
  }
  if (drive.hardware.health === "unknown") {
    return { rank: RANK.unknown, words: `${visible(drive.name)}: Rook can't tell how it is.` };
  }
  return null;
}

function backupConcern(drive: BackupDrive): Concern {
  const name = visible(drive.name);
  const words: Record<DriveState, string> = {
    not_set_up: `${name}: backup isn't set up.`,
    not_connected: `${name}: drive isn't connected.`,
    failing: `${name}: drive is failing.`,
    read_errors: `${name}: read errors were found.`,
    copying: `${name}: a copy is running now.`,
    failed: `${name}: the last copy failed.`,
    overdue: `${name}: no copy in 36 hours.`,
    incomplete: `${name}: the last copy is incomplete.`,
    unknown: `${name}: Rook can't tell how it is.`,
    healthy: "",
  };
  return { rank: RANK[drive.state], words: words[drive.state] };
}

/** The numbers after a backup drive's status. Ages come from `checkedAt`. */
export function backupDetails(drive: BackupDrive, checkedAt: string): Detail[] {
  const rows: Detail[] = [];
  rows.push({ label: "Last good copy", value: drive.last_good_at === null ? "None recorded" : ago(checkedAt, drive.last_good_at) });
  rows.push({ label: "Daily copy", value: drive.daily_at === null ? "Not reported" : `${drive.daily_at} UTC` });
  rows.push({ label: "Space", value: spaceWords(drive.space) });
  rows.push({ label: "Kept copies", value: keptWords(drive.kept_copies, checkedAt) });
  rows.push({ label: "Last copy", value: runWords(drive.last_run) });
  rows.push({ label: "Read check", value: checkWords(drive.read_check) });
  rows.push({ label: "Drive health", value: HEALTHS[drive.hardware.health] });
  rows.push(...hardwareDetails(drive.hardware));
  // The state can be worse than the copy, but a copy that runs still says so.
  if (drive.copy !== null) {
    const progress = drive.copy.progress_percent;
    rows.push({ label: "Copy in progress", value: progress == null ? "Yes, progress unknown" : `${progress}%` });
  }
  return rows;
}

export function mainDetails(drive: MainDrive): Detail[] {
  return [
    { label: "Space", value: spaceWords(drive.space) },
    ...hardwareDetails(drive.hardware),
  ];
}

export interface Detail {
  label: string;
  value: string;
}

export function reasonWords(reason: Reason | null): string {
  return reason === null ? "No reason was reported." : REASONS[reason];
}

function keptWords(kept: KeptCopies | null, checkedAt: string): string {
  if (kept === null) return "Not reported";
  const copies = `${kept.count.toLocaleString("en")} ${kept.count === 1 ? "copy" : "copies"}`;
  const newest = kept.newest_at === null ? "" : `, newest ${ago(checkedAt, kept.newest_at)}`;
  const oldest = kept.oldest_at === null ? "" : `, oldest ${ago(checkedAt, kept.oldest_at)}`;
  return `${copies}${newest}${oldest}`;
}

function runWords(run: Run | null): string {
  if (run === null) return "No run recorded";
  if (run.result === "failed") return `${RUNS.failed}: ${reasonWords(run.reason)}`;
  if (run.result === "completed_with_warnings") return `${RUNS.completed_with_warnings}: ${reasonWords(run.reason)}`;
  return RUNS[run.result];
}

function checkWords(check: ReadCheck | null): string {
  return check === null ? "No read check recorded" : CHECKS[check.result];
}

function hardwareDetails(hardware: Hardware): Detail[] {
  return [
    { label: "Model", value: hardware.model === null ? "Not reported" : visible(hardware.model) },
    { label: "Temperature", value: hardware.temperature_c === null ? "Not reported" : `${hardware.temperature_c} °C` },
    { label: "Hours on", value: hardware.hours_on === null ? "Not reported" : `${hardware.hours_on.toLocaleString("en")} hours` },
    { label: "Wear", value: hardware.wear_percent === null ? "Not reported" : `${hardware.wear_percent}%` },
  ];
}
