// What the Git page's views share for the keyboard, and for buttons that change or
// go away when pressed.

/** Runs `act` at Ctrl+Enter in a field, once however long the keys are held. */
export function atCtrlEnter(event: KeyboardEvent, act: () => void): void {
  if (event.key !== "Enter" || !event.ctrlKey) return;
  // This Enter picks an input method's word; see Composer.svelte.
  if (event.isComposing || event.keyCode === 229) return;
  event.preventDefault();
  if (!event.repeat) act();
}

/** Whether what had the focus is gone, so that no control has it now. */
export function hasNoFocus(): boolean {
  const now = document.activeElement;
  return !now || now === document.body || !now.isConnected;
}

/**
 * For the capture handlers of a view: the rest of a double click and Enter held
 * down do nothing, because the same button can mean something else by then.
 */
export function dropRepeat(event: MouseEvent | KeyboardEvent): void {
  const isRepeat = event instanceof KeyboardEvent ? event.key === "Enter" && event.repeat : event.detail > 1;
  if (!isRepeat || !(event.target instanceof Element && event.target.closest("button"))) return;
  event.preventDefault();
  event.stopPropagation();
}
