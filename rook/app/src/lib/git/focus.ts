// What the Git page's views share for buttons that change or go away when pressed.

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
