<!-- The handoff's Button in its four forms. IconButton is the square one. -->
<script lang="ts" module>
  /** Primary for a view's main action; danger for one that deletes. */
  export type ButtonForm = "secondary" | "primary" | "danger" | "ghost";
</script>

<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    onclick: () => void;
    form?: ButtonForm;
    disabled?: boolean;
    /** Looks and reads as disabled but keeps the focus, while something runs. The
        caller ignores a press. */
    unavailable?: boolean;
    /** Names a button whose content has no words. */
    label?: string;
    /** The ID of what to read before pressing it. */
    describedBy?: string;
    /** For a button that opens something below it: whether it is open. */
    expanded?: boolean;
    square?: boolean;
    children: Snippet;
  }

  let {
    onclick,
    form = "secondary",
    disabled = false,
    unavailable = false,
    label,
    describedBy,
    expanded,
    square = false,
    children,
  }: Props = $props();
</script>

<button
  type="button"
  class={[form, { square }]}
  {disabled}
  aria-disabled={unavailable || undefined}
  aria-label={label}
  aria-describedby={describedBy}
  aria-expanded={expanded}
  {onclick}>{@render children()}</button
>

<style>
  button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--b);
    width: fit-content;
    /* A long name, such as a branch's, wraps and stays in the button. */
    max-width: 100%;
    overflow-wrap: anywhere;
    min-height: var(--hit);
    padding: var(--a) var(--button-inset);
    border: var(--outline);
    border-radius: var(--r);
    font-size: var(--sm);
    cursor: pointer;
    transition: background var(--ease);
  }
  button:hover {
    background: var(--hover);
  }
  button:active {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  .ghost {
    padding-inline: var(--b);
    border-color: transparent;
  }
  .primary {
    background: var(--primary);
    color: var(--canvas);
    font-weight: var(--primary-weight);
  }
  /* Enabled only: this outranks :disabled, whose text is the same grey. */
  .primary:enabled:not([aria-disabled]):hover,
  .primary:enabled:not([aria-disabled]):active {
    background: var(--secondary);
  }
  .danger {
    border-style: dashed;
    font-weight: var(--danger-weight);
  }
  .square {
    width: var(--hit);
    padding: 0;
  }
  button:disabled,
  button[aria-disabled] {
    border-style: dotted;
    background: var(--surface);
    box-shadow: none;
    color: var(--secondary);
    cursor: not-allowed;
  }
</style>
