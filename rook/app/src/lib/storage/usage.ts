// What disk_usage answers, the words for its parts, and where each block of the
// map goes.

export type Kind = "models" | "projects" | "documents" | "media" | "downloads" | "caches";
export type Measured = { kind: Kind; bytes: number; at_least: boolean };
export type Scan = { parts: Measured[]; stopped: boolean; unread: boolean };
export type Usage = { total: number; used: number; free: number; btrfs: boolean; scan: Scan | null };

export type Part = { kind: Kind | "other"; bytes: number; at_least: boolean };
export type Box = { left: number; top: number; width: number; height: number };

/** Each part's name, and what it counts. Only fixed folders: see storage.rs. */
export const PARTS: Record<Part["kind"], { name: string; counts: string }> = {
  models: { name: "Models", counts: ".ollama in your home folder" },
  projects: { name: "Projects", counts: "Documents/Projects" },
  documents: { name: "Documents", counts: "Documents, without Projects" },
  media: { name: "Media", counts: "Videos, Pictures and Music" },
  downloads: { name: "Downloads", counts: "Downloads" },
  caches: { name: "Caches", counts: ".cache in your home folder" },
  other: { name: "Other", counts: "The system, apps and everything else that was not measured" },
};

/** Bytes in binary units, as the design and the Models page write them. */
export function bytes(value: number): string {
  if (value < 1024) return `${value} ${value === 1 ? "byte" : "bytes"}`;
  const units = ["KiB", "MiB", "GiB", "TiB", "PiB"];
  let size = value / 1024;
  let at = 0;
  while (size >= 1023.95 && at < units.length - 1) {
    size /= 1024;
    at++;
  }
  return `${size.toLocaleString("en", { maximumFractionDigits: size < 10 ? 1 : 0 })} ${units[at]}`;
}

/** A part's size, saying where it is not the whole of it. */
export function sizeWords(part: Part): string {
  if (!part.at_least) return bytes(part.bytes);
  return part.bytes === 0 ? "not read" : `at least ${bytes(part.bytes)}`;
}

const sum = (parts: Part[]) => parts.reduce((all, part) => all + part.bytes, 0);

/** Whether the measured parts come to more than the disk uses. */
export const isOver = (used: number, scan: Scan) => sum(scan.parts) > used;

/** The measured parts and what is left of the used space, largest first. */
export function partsOf(used: number, scan: Scan): Part[] {
  const parts: Part[] = [...scan.parts];
  const rest = used - sum(parts);
  if (rest > 0) parts.push({ kind: "other", bytes: rest, at_least: false });
  return parts.sort((one, two) => two.bytes - one.bytes);
}

/**
 * Places for `parts`, largest first, in percent of a map that is `shape` times
 * as wide as it is high. Each block's area is its share of all the bytes.
 */
export function layout(parts: Part[], shape: number): (Part & Box)[] {
  const shown = parts.filter((part) => part.bytes > 0);
  return split(shown, { left: 0, top: 0, width: 100, height: 100 }, shape);
}

/** Cuts `box` across its longer side into two halves of about equal bytes. */
function split(parts: Part[], box: Box, shape: number): (Part & Box)[] {
  const [first] = parts;
  if (!first) return [];
  if (parts.length === 1) return [{ ...first, ...box }];
  const total = sum(parts);
  let cut = 1;
  let weight = first.bytes;
  for (const next of parts.slice(1, -1)) {
    if (Math.abs(total / 2 - weight) <= Math.abs(total / 2 - weight - next.bytes)) break;
    weight += next.bytes;
    cut++;
  }
  const near = { ...box };
  const far = { ...box };
  const side = box.width * shape >= box.height ? "width" : "height";
  near[side] *= weight / total;
  far[side] -= near[side];
  far[side === "width" ? "left" : "top"] += near[side];
  return [...split(parts.slice(0, cut), near, shape), ...split(parts.slice(cut), far, shape)];
}
