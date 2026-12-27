// The kept notes, for a line under a message that shows some. Read again when the Memory page
// or another such line has changed one, so that a deleted note's words are gone here too.
import { invoke } from "@tauri-apps/api/core";
import { onMount } from "svelte";
import { type MemoryView, type Note, NOTES_CHANGED } from "../memory/protocol";
import { reasonOf } from "./protocol";

/** Reads while `isWanted` says so. Call it while a component is set up. */
export function noteReader(isWanted: () => boolean) {
  /** Null while nothing is wanted or it is being read. */
  let kept = $state.raw<Note[] | null>(null);
  let failed = $state("");
  /** Goes up with each look, so a late reply is dropped. */
  let turn = 0;

  async function look() {
    const mine = ++turn;
    kept = null;
    failed = "";
    if (!isWanted()) return;
    try {
      const memory = await invoke<MemoryView>("memory_list");
      if (mine === turn) kept = memory.notes;
    } catch (error) {
      if (mine === turn) failed = reasonOf(error);
    }
  }

  onMount(() => {
    void look();
    window.addEventListener(NOTES_CHANGED, look);
    return () => window.removeEventListener(NOTES_CHANGED, look);
  });

  return {
    look,
    get kept() {
      return kept;
    },
    get failed() {
      return failed;
    },
  };
}
