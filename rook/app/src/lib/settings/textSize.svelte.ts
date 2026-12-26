// The size of everything in Rook, as Settings shows it, and the keys that
// change it. The backend keeps it and does the zoom.
import { invoke } from "@tauri-apps/api/core";

export type Change = "larger" | "smaller" | "normal";

export const textSize = $state<{ percent: number | null; failed: string }>({ percent: null, failed: "" });

async function ask(command: string, args?: Record<string, unknown>) {
  textSize.failed = "";
  try {
    const percent = await invoke<number>(command, args);
    textSize.percent = typeof percent === "number" ? percent : null;
  } catch (error) {
    textSize.failed = String(error);
  }
}

export const readSize = () => ask("text_size");
export const changeSize = (change: Change) => ask("text_size_change", { change });

/** Ctrl with plus, minus or 0, on the main keys or the number pad. */
export function sizeKey(event: KeyboardEvent): Change | null {
  // AltGr, which types characters, counts as Ctrl with Alt.
  if (!event.ctrlKey || event.altKey || event.metaKey) return null;
  if (event.key === "+" || event.key === "=" || event.code === "NumpadAdd") return "larger";
  if (event.key === "-" || event.key === "_" || event.code === "NumpadSubtract") return "smaller";
  if (event.key === "0" || event.code === "Numpad0") return "normal";
  return null;
}

function pressed(event: KeyboardEvent) {
  const change = sizeKey(event);
  if (change === null) return;
  event.preventDefault();
  event.stopPropagation();
  void changeSize(change);
}

/** Takes the keys before anything in the window can, the editor included. */
export function followSizeKeys(): () => void {
  window.addEventListener("keydown", pressed, { capture: true });
  return () => window.removeEventListener("keydown", pressed, { capture: true });
}
