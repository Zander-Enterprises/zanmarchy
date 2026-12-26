// Finds files by parts of their names, for "open by name".
import { baseName } from "./tree";

export interface Name {
  path: string;
  lower: string;
}

/** Lower case once, so that no keystroke does it for every file again. */
export const namesOf = (paths: readonly string[]): Name[] =>
  paths.map((path) => ({ path, lower: path.toLowerCase() }));

/**
 * The paths that hold every part of `query`, parts being split at spaces. Those
 * whose file name holds them all come first, then shorter paths.
 */
export function matches(names: readonly Name[], query: string): string[] {
  const parts = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = names.filter(({ lower }) => parts.every((part) => lower.includes(part)));
  const ranked = found.map(({ path, lower }) => {
    const name = baseName(lower);
    return { path, rank: parts.every((part) => name.includes(part)) ? 0 : 1 };
  });
  ranked.sort(
    (a, b) => a.rank - b.rank || a.path.length - b.path.length || (a.path < b.path ? -1 : a.path > b.path ? 1 : 0),
  );
  return ranked.map((one) => one.path);
}
