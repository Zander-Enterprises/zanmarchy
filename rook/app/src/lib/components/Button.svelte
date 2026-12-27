<!-- The handoff's Button in its four forms, without the handoff's line around
  each: a fill says that it is a button. IconButton is the square one. -->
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
    /** Fully rounded ends: a pill, or with `square` a circle. */
    round?: boolean;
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
    round = false,
    children,
  }: Props = $props();
</script>

<button
  type="button"
  class={[form, { square, round }]}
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
    /* Always there, so that a button is as large in every form. Only a button
       that deletes, or one that is off, shows it. */
    border: var(--outline);
    border-color: transparent;
    border-radius: var(--r);
    font-size: var(--sm);
    cursor: pointer;
    transition: background var(--ease);
  }
  button:active {
    box-shadow: var(--chosen);
  }
  /* A fill and no line, a step lighter than a text field's. */
  .secondary {
    background: var(--hover);
  }
  /* Enabled only, here and below: these outrank the rule for a button that is off. */
  .secondary:enabled:not([aria-disabled]):hover,
  .secondary:enabled:not([aria-disabled]):active {
    background: var(--edge);
  }
  .ghost {
    padding-inline: var(--b);
  }
  .ghost:enabled:not([aria-disabled]):hover,
  .ghost:enabled:not([aria-disabled]):active,
  .danger:enabled:not([aria-disabled]):hover,
  .danger:enabled:not([aria-disabled]):active {
    background: var(--hover);
  }
  .primary {
    background: var(--primary);
    color: var(--canvas);
    font-weight: var(--primary-weight);
  }
  .primary:enabled:not([aria-disabled]):hover,
  .primary:enabled:not([aria-disabled]):active {
    background: var(--secondary);
  }
  .danger {
    border-color: var(--control);
    border-style: dashed;
    font-weight: var(--danger-weight);
  }
  .square {
    width: var(--hit);
    padding: 0;
  }
  .round {
    border-radius: var(--pill);
  }
  button:disabled,
  button[aria-disabled] {
    border-color: var(--control);
    border-style: dotted;
    background: var(--surface);
    box-shadow: none;
    color: var(--secondary);
    cursor: not-allowed;
  }
  /* A ghost has no line, off or not. */
  .ghost:disabled,
  .ghost[aria-disabled] {
    border-color: transparent;
  }
  /* Dimmed instead of dotted: dots around a pill or a circle read as a spinner. */
  .round:disabled,
  .round[aria-disabled] {
    border-color: transparent;
    background: var(--hover);
    color: var(--control);
  }
</style>
