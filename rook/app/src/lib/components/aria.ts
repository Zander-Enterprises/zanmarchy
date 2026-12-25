// What components share for screen readers.

/** The IDs that apply, as `aria-describedby` wants them. */
export function idsOf(...ids: (string | false | null | undefined)[]): string | undefined {
  return ids.filter(Boolean).join(" ") || undefined;
}
