// The file tree as one list of rows, from what Files knows of each folder.
import type { Files } from "./files.svelte";
import type { Entry } from "./protocol";

export interface Row {
  key: string;
  level: number;
  /** Where the row stands among its siblings, for a screen reader. */
  place: number;
  siblings: number;
  /** A file or a folder; without one the row is a note about its folder. */
  entry?: Entry;
  note?: string;
  isOpen: boolean;
}

const CUT = "More entries were left out: only 5,000 are listed.";

function notesOf(files: Files, path: string): string[] {
  const folder = files.peek(path);
  if (!folder) return ["Loading…"];
  if (folder.problem) return [folder.problem];
  if (folder.isLoading && folder.entries.length === 0) return ["Loading…"];
  if (folder.cut) return [CUT];
  return folder.entries.length === 0 ? ["Empty"] : [];
}

/** The rows of a folder and of the open folders in it; `""` is the project. */
export function rowsOf(files: Files, path = "", level = 1): Row[] {
  const entries = files.peek(path)?.entries ?? [];
  const notes = notesOf(files, path);
  const siblings = entries.length + notes.length;
  const rows: Row[] = entries.flatMap((entry, at) => {
    const isOpen = entry.kind === "folder" && !entry.refused && (files.peek(entry.path)?.isOpen ?? false);
    const row = { key: entry.path, level, place: at + 1, siblings, entry, isOpen };
    return isOpen ? [row, ...rowsOf(files, entry.path, level + 1)] : [row];
  });
  const noted = notes.map((note, at) => ({
    // No path holds a NUL, so no file has this key.
    key: `${path}\0${at}`,
    level,
    place: entries.length + at + 1,
    siblings,
    note,
    isOpen: false,
  }));
  return [...rows, ...noted];
}

/** The last name of a path. */
export const baseName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** The folder a path is in; `""` for the project itself. */
export const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));
