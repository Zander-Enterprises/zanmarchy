// The keys for daily use of the chat, from anywhere in the window. They are listed in
// ../shell/interaction.md. None of them sends a message or answers a card.

export type ChatKey = "new" | "sessions" | "stop" | "next" | "previous";

/** What the chat's keys ask for; null for every other key. */
export function chatKey(event: KeyboardEvent): ChatKey | null {
  // AltGr, which types characters, counts as Ctrl with Alt.
  if (event.metaKey || event.isComposing) return null;
  const { ctrlKey, altKey, shiftKey } = event;
  const key = event.key.toLowerCase();
  if (ctrlKey && !altKey && !shiftKey && key === "n") return "new";
  if (ctrlKey && !altKey && !shiftKey && key === "k") return "sessions";
  if (ctrlKey && !altKey && shiftKey && key === "s") return "stop";
  if (ctrlKey || !altKey || shiftKey) return null;
  if (key === "pagedown") return "next";
  return key === "pageup" ? "previous" : null;
}
