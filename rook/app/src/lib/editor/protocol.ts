// What the editor backend sends the editor, as docs/rook-editor.md has it.
import { invoke } from "@tauri-apps/api/core";

export type EntryKind = "file" | "folder";

export interface Entry {
  name: string;
  /** Relative to the project's folder. */
  path: string;
  kind: EntryKind;
  /** The policy refuses it, so it can't be opened. */
  refused?: boolean;
}

export interface Listing {
  entries: Entry[];
  /** More than 5,000 entries exist and the rest were left out. */
  cut: boolean;
}

export type OpenAnswer =
  | { kind: "text"; text: string; stamp: string }
  | { kind: "ask"; file: string };

export type SaveAnswer =
  | { kind: "saved"; stamp: string; file: string | null }
  | { kind: "changed" }
  | { kind: "ask"; file: string };

/** Lists one folder of a session's project; `""` is the project itself. */
export function listFolder(session: number, folder: string): Promise<Listing> {
  return invoke<Listing>("editor_list", { session, folder });
}

export interface Names {
  /** Paths from the project's folder, only of files that can be opened. */
  files: string[];
  /** A limit was reached or a folder couldn't be read, so files are missing. */
  cut: boolean;
}

/** Every file of a session's project, by name. */
export function listNames(session: number): Promise<Names> {
  return invoke<Names>("editor_files", { session });
}

/** The lines only on one side, from 1; or why none are marked. */
export type Compared =
  | { kind: "marked"; mine: number[]; disk: number[] }
  | { kind: "too_much"; reason: string };

/** Compares the owner's text with the disk's by whole lines. */
export function compareTexts(mine: string, disk: string): Promise<Compared> {
  return invoke<Compared>("editor_compare", { mine, disk });
}

/**
 * Lines of the given text, from 1, that differ from the last commit. `removed`
 * names the line that lines were removed just before, one past the last at the end.
 */
export interface LineMarks {
  added: number[];
  changed: number[];
  removed: number[];
}

/** Null where there is nothing to mark. */
export function lineMarks(session: number, path: string, text: string): Promise<LineMarks | null> {
  return invoke<LineMarks | null>("editor_marks", { session, path, text });
}

/** Opens one file, with the confirmation for a question if there was one. */
export function openFile(session: number, path: string, confirmed: string | null): Promise<OpenAnswer> {
  return invoke<OpenAnswer>("editor_open", { session, path, confirmed });
}

/** Saves one file only if `stamp` still names the version on disk. */
export function saveFile(
  session: number,
  path: string,
  text: string,
  stamp: string,
  confirmed: string | null,
): Promise<SaveAnswer> {
  return invoke<SaveAnswer>("editor_save", { session, path, text, stamp, confirmed });
}
