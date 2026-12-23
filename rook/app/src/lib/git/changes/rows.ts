// Lays out a diff for the screen: how much of it is shown at once, and which
// lines stand beside each other.
import type { Content, Line, LineAt } from "./protocol";

/** How many lines of a diff are shown at first, and added by "Show more lines". */
export const LINES_AT_ONCE = 500;
/** A longer line, as in a minified file, is cut on the screen. */
const LONGEST = 2000;

export interface Row {
  at: LineAt;
  line: Line;
}

export interface Block {
  /** The hunk's number, as the commands take it. */
  hunk: number;
  /** Where it is in the file. Empty for a file Git has no other side for. */
  place: string;
  rows: Row[];
  /** False while its end is not shown. */
  isWhole: boolean;
}

/** One line of the two columns. An unchanged line is the same on both sides. */
export interface Pair {
  left: Row | null;
  right: Row | null;
}

export const keyOf = (at: LineAt) => `${at.hunk}:${at.line}`;

/** What `keyOf` made a key from. */
export function placeOf(key: string): LineAt {
  const [hunk = 0, line = 0] = key.split(":").map(Number);
  return { hunk, line };
}

function hunksOf(content: Content): { place: string; lines: Line[] }[] {
  if (content.kind === "raw_text") return [{ place: "", lines: content.lines }];
  if (content.kind !== "text") return [];
  return content.hunks.map((hunk) => {
    // A file that was deleted has no lines on the new side.
    const [start, count] = hunk.new_lines > 0 ? [hunk.new_start, hunk.new_lines] : [hunk.old_start, hunk.old_lines];
    return { place: count > 1 ? `lines ${start} to ${start + count - 1}` : `line ${start}`, lines: hunk.lines };
  });
}

export const linesOf = (content: Content): Line[] => hunksOf(content).flatMap((hunk) => hunk.lines);

/** Some lines end as on Windows and some don't. */
export const isMixed = (lines: Line[]) =>
  lines.some((line) => line.windows_ending) && lines.some((line) => !line.windows_ending);

/** The first `limit` lines, by hunk. */
export function blocksOf(content: Content, limit: number): Block[] {
  const blocks: Block[] = [];
  let left = limit;
  for (const [hunk, { place, lines }] of hunksOf(content).entries()) {
    if (left <= 0 || lines.length === 0) break;
    const rows = lines.slice(0, left).map((line, at) => ({ at: { hunk, line: at }, line }));
    blocks.push({ hunk, place, rows, isWhole: rows.length === lines.length });
    left -= rows.length;
  }
  return blocks;
}

/** Puts the removed lines of a change beside the added ones. */
export function pairsOf(rows: Row[]): Pair[] {
  const pairs: Pair[] = [];
  let removed: Row[] = [];
  let added: Row[] = [];
  const flush = () => {
    for (let at = 0; at < Math.max(removed.length, added.length); at++) {
      pairs.push({ left: removed[at] ?? null, right: added[at] ?? null });
    }
    removed = [];
    added = [];
  };
  for (const row of rows) {
    if (row.line.kind === "added") {
      added.push(row);
      continue;
    }
    // A removed line after an added one begins the next change.
    if (row.line.kind === "context" || added.length > 0) flush();
    if (row.line.kind === "removed") removed.push(row);
    else pairs.push({ left: row, right: row });
  }
  flush();
  return pairs;
}

/** The start of a line, and how many characters of it are left out. */
export function shortened(text: string): { text: string; hidden: number } {
  return { text: text.slice(0, LONGEST), hidden: Math.max(0, text.length - LONGEST) };
}
