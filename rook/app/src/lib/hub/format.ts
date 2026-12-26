// The figures' words, shared by the Drives and Server screens. Ages are counted
// from the server's `checked_at`, never from this PC's clock.
import type { Space } from "./protocol";

/** How full something is; a figure that wasn't read says so. */
export function spaceWords(space: Space | null): string {
  if (space === null) return "Not reported";
  return `${bytes(space.used_bytes)} of ${bytes(space.total_bytes)} used`;
}

/** Bytes in the same units the Git screens use. */
function bytes(value: number): string {
  if (value < 1000) return `${value.toLocaleString("en")} ${value === 1 ? "byte" : "bytes"}`;
  const units = ["kB", "MB", "GB", "TB", "PB"];
  let size = value / 1000;
  let at = 0;
  while (size >= 1000 && at < units.length - 1) {
    size /= 1000;
    at++;
  }
  return `${size.toFixed(1)} ${units[at]}`;
}

/** How long something took, such as up time. */
export function duration(seconds: number): string {
  const all = Math.max(0, Math.floor(seconds));
  if (all < 60) return `${all} ${all === 1 ? "second" : "seconds"}`;
  const days = Math.floor(all / 86_400);
  const hours = Math.floor((all % 86_400) / 3_600);
  const minutes = Math.floor((all % 3_600) / 60);
  const parts: string[] = [];
  if (days > 0) parts.push(`${days} ${days === 1 ? "day" : "days"}`);
  if (hours > 0) parts.push(`${hours} ${hours === 1 ? "hour" : "hours"}`);
  if (minutes > 0 && days === 0) parts.push(`${minutes} ${minutes === 1 ? "minute" : "minutes"}`);
  return parts.join(", ");
}

/** A span of seconds in its largest unit. */
function span(seconds: number): string {
  const all = Math.max(0, Math.floor(seconds));
  if (all < 60) return `${all} ${all === 1 ? "second" : "seconds"}`;
  const minutes = Math.floor(all / 60);
  if (minutes < 60) return `${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} ${hours === 1 ? "hour" : "hours"}`;
  const days = Math.floor(hours / 24);
  return `${days} ${days === 1 ? "day" : "days"}`;
}

/** How long before `checkedAt` the time `when` was, from the answer alone. */
export function ago(checkedAt: string, when: string | null): string {
  if (when === null) return "not yet";
  const difference = (Date.parse(checkedAt) - Date.parse(when)) / 1000;
  if (!Number.isFinite(difference)) return "at an unknown time";
  if (difference < 0) return "in the future";
  return `${span(difference)} ago`;
}
