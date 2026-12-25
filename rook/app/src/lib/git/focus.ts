// What the Git page's views and Settings share for the keyboard, and for buttons
// that change or go away when pressed.

/**
 * Whether the key is for an input method's open word; see Composer.svelte. WebKit
 * can send it after the composition has ended, and then only the key code tells.
 */
export const isForInputMethod = (event: KeyboardEvent): boolean => event.isComposing || event.keyCode === 229;

/** Runs `act` at Enter in a field, once however long the key is held. */
export function atEnter(event: KeyboardEvent, act: () => void): void {
  // Such an Enter picks the word.
  if (event.key !== "Enter" || isForInputMethod(event)) return;
  event.preventDefault();
  if (!event.repeat) act();
}

/** `atEnter`, but only with Ctrl held. */
export function atCtrlEnter(event: KeyboardEvent, act: () => void): void {
  if (event.ctrlKey) atEnter(event, act);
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
