// Reads the editor's kept look into `look`, and saves what Settings changes.
import { invoke } from "@tauri-apps/api/core";
import { look, type Look } from "../editor/look.svelte";

export const lookSettings = $state({ isRead: false, failed: "" });

/** The read and the saves, one after another, so the last change is saved last. */
let queue: Promise<void> | undefined;
/** What was changed here, which a read that answers late must not undo. */
let chosen: Partial<Look> = {};

async function read() {
  try {
    Object.assign(look, await invoke<Look>("editor_look"), chosen);
  } catch (error) {
    lookSettings.failed = String(error);
  }
  lookSettings.isRead = true;
}

async function save() {
  try {
    await invoke("editor_look_set", { look: { ...look } });
    lookSettings.failed = "";
  } catch (error) {
    lookSettings.failed = String(error);
  }
}

/** Reads once; the window asks for it as it opens. */
export function readLook(): Promise<void> {
  return (queue ??= read());
}

/** Shows the change at once, and it holds even if it can't be saved. */
export function changeLook(change: Partial<Look>): Promise<void> {
  chosen = { ...chosen, ...change };
  Object.assign(look, change);
  queue = readLook().then(save);
  return queue;
}
