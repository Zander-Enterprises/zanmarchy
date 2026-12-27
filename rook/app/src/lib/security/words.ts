// The Security page's words. All fixed text: nothing here comes from the file.
import type { IconName } from "../components/icons";
import type { Report, Result, Status } from "./protocol";

/** Both are only shown and copied, never run. */
export const RUN_AUDIT = "sudo systemctl start zempire-audit.service";
/** The installed audit, which the timer runs: a checkout's run skips the machine file. */
export const SEE_DETAILS = "sudo /usr/local/lib/zempire/rook/security/bin/security-audit";

type Refused = Extract<Report, { state: "refused" }>["why"];

const REFUSED: Record<Refused, string> = {
  link: "It is a link, not the file itself.",
  not_a_file: "It is not an ordinary file.",
  owner: "It does not belong to root.",
  mode: "Its permissions are not 0640, as the audit sets them.",
  too_large: "It is far larger than a copy of an audit.",
};

export interface Problem {
  title: string;
  words: string;
  command: string | null;
}

/** What to say when there is nothing to show from the copy. */
export function problemOf(report: Exclude<Report, { state: "report" }>): Problem {
  const installed = "If the audit is not installed, rook/security/README.md in Zanmarchy says how.";
  switch (report.state) {
    case "none":
      return { title: "There is no copy of an audit", words: installed, command: RUN_AUDIT };
    case "unreadable":
      return { title: "The copy can't be read", words: `You may not have permission. ${installed}`, command: null };
    case "refused":
      return { title: "The copy can't be trusted", words: `${REFUSED[report.why]} Rook shows nothing from it.`, command: null };
    case "unknown_version":
      return {
        title: "The copy is from another version",
        words: "Rook does not know this version of it. Bring Rook and the audit up to date.",
        command: null,
      };
    case "damaged":
      return { title: "The copy is damaged", words: "Run the audit again to write a new one.", command: RUN_AUDIT };
  }
}

export interface StatusView {
  words: string;
  icon: IconName;
}

export const STATUSES: Record<Status, StatusView> = {
  FAIL: { words: "Failed", icon: "updates" },
  WARN: { words: "Warning", icon: "updates" },
  SKIP: { words: "Not checked", icon: "updates" },
  INFO: { words: "Note", icon: "updates" },
  PASS: { words: "Passed", icon: "security" },
};

/** The one line above the results. "Nothing found" only for a whole, current copy. */
export function verdict(age: "fresh" | "old" | "ahead", results: Result[]): string {
  const total = (status: Status) =>
    results.filter((result) => result.status === status).reduce((sum, result) => sum + result.count, 0);
  const failed = total("FAIL");
  const warned = total("WARN");
  const skipped = total("SKIP");
  const unchecked = skipped ? ` ${skipped} not checked.` : "";
  if (failed || warned) {
    return `Found: ${failed} failed, ${warned} ${warned === 1 ? "warning" : "warnings"}.${unchecked}`;
  }
  if (skipped) return `Not everything was checked.${unchecked}`;
  if (age !== "fresh") return "This copy can't say how things are now.";
  if (!total("PASS")) return "No check passed or failed.";
  return "Nothing found.";
}

/** `2026-12-27T10:00:00+02:00` as the page shows it, in the audit's own zone. */
export function when(time: string): string {
  return `${time.slice(0, 10)} ${time.slice(11, 16)} (${time.slice(19)})`;
}
