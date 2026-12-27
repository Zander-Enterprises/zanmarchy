// Search inside one file: the places where a few words stand, whatever their case.

/** The most places counted. */
export const MOST = 10_000;

export interface Range {
  from: number;
  to: number;
}

export function matchesIn(text: string, query: string): Range[] {
  if (query === "") return [];
  // Taken letter by letter: nothing in it is a pattern.
  const pattern = new RegExp(query.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&"), "giu");
  const found: Range[] = [];
  for (const match of text.matchAll(pattern)) {
    found.push({ from: match.index, to: match.index + match[0].length });
    if (found.length === MOST) break;
  }
  return found;
}

/** The first match at or after `place`, going round to the start; -1 with none. */
export function matchFrom(matches: readonly Range[], place: number): number {
  if (matches.length === 0) return -1;
  const at = matches.findIndex((match) => match.from >= place);
  return at < 0 ? 0 : at;
}
