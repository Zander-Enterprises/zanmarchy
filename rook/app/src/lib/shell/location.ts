// Where the shell is and what its breadcrumb and folder notice say, kept out of
// the components so they can be tested on their own.
import { visible } from "../chat/text";
import type { Section } from "./navigation";

/** Where the shell is: the open session (chat), one of the sections, or a chat's files. */
export type Location = { kind: "session" } | { kind: "section"; id: string } | { kind: "files"; session: number };

/**
 * The folder a session runs in. Home has broad access to the owner's files;
 * a project is one folder under ~/Documents/Projects. The conversation store
 * (#14) keeps each session's binding; the shell only shows it.
 */
export type SessionFolder = { kind: "home" } | { kind: "project"; path: string };

/** Where the chat is: the whole page, the tray beside another page, or nowhere in sight. */
export type ChatPlace = "page" | "tray" | "hidden";

/** The section a location names, if it is in the list. */
export function findSection(location: Location, list: readonly Section[]): Section | undefined {
  if (location.kind !== "section") return undefined;
  return list.find((section) => section.id === location.id);
}

/** True when two locations are the same place. */
export function sameLocation(a: Location, b: Location): boolean {
  if (a.kind === "section" && b.kind === "section") return a.id === b.id;
  return a.kind === b.kind;
}

/**
 * The breadcrumb, from the outside in; the last item is the page. `section` is
 * the open section, already found with findSection; without one it is the session.
 */
export function breadcrumb(
  section: Section | undefined,
  folder: SessionFolder | null,
  sessionTitle: string,
): string[] {
  if (section) return [section.label];
  if (folder === null) return [sessionTitle];
  return [folderLabel(folder), sessionTitle];
}

/** A session's folder as it is named on the screen. */
export function folderLabel(folder: SessionFolder): string {
  return folder.kind === "home" ? "Home" : folderName(folder.path);
}

/** The folder notice in two parts: the path (empty without a folder) and the rest. */
export function folderNoticeParts(folder: SessionFolder | null): { path: string; rest: string } {
  if (folder === null) return { path: "", rest: "No session folder" };
  if (folder.kind === "home") return { path: "~/", rest: " · Home · Broad access" };
  return { path: visible(folder.path), rest: " · Project folder" };
}

/** The persistent folder notice: what the session can reach, in words. */
export function folderNotice(folder: SessionFolder | null): string {
  const { path, rest } = folderNoticeParts(folder);
  return path + rest;
}

/**
 * The problems with a section list, one message each; empty if it is sound.
 * A test-time guard: location.test.ts runs it on the real navigation list, so
 * a bad entry fails rook/verify instead of reaching the app.
 */
export function problems(list: readonly Section[]): string[] {
  const found: string[] = [];
  const seen = new Set<string>();
  list.forEach((section, index) => {
    const name = `section ${index + 1}`;
    if (!/^[a-z][a-z0-9-]*$/.test(section.id)) {
      found.push(`${name}: id "${section.id}" is not lowercase letters, digits and dashes`);
    }
    if (seen.has(section.id)) found.push(`${name}: id "${section.id}" is used twice`);
    seen.add(section.id);
    if (section.label.trim() === "") found.push(`${name}: label is empty`);
  });
  return found;
}

/** The last name in a path, to show. */
export function folderName(path: string): string {
  const parts = path.split("/").filter((part) => part !== "");
  return visible(parts[parts.length - 1] ?? path);
}
