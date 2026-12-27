<!-- One line of the sidebar: an icon and a name, marked when it is open. -->
<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";

  interface Props {
    label: string;
    icon?: IconName;
    current: boolean;
    onclick: () => void;
    /** Only the icon is seen; the name stays for screen readers and as a tooltip. */
    compact?: boolean;
    /** The page inside is open, though its own line is not shown. */
    active?: boolean;
    /** This line opens a list of its own. */
    group?: string;
    /** Something there wants a look. */
    mark?: "waiting" | "answering" | "draft" | "unsaved";
    /** The ID of what says what the mark stands for. */
    describedBy?: string;
  }

  let { label, icon, current, onclick, compact = false, active = false, group, mark, describedBy }: Props = $props();
</script>

<button
  type="button"
  class={{ compact }}
  title={compact ? label : undefined}
  aria-current={current ? "page" : undefined}
  aria-describedby={describedBy}
  data-active={active ? "" : undefined}
  data-group={group}
  data-mark={mark}
  {onclick}
  >{#if icon}<Icon name={icon} />{/if}<span class={{ "sr-only": compact }}>{label}</span>{#if group && !compact}<i
      aria-hidden="true"><Icon name="next" /></i
    >{/if}{#if mark}<b aria-hidden="true"></b>{/if}</button
>

<style>
  button {
    display: flex;
    position: relative;
    align-items: center;
    gap: var(--c);
    width: 100%;
    min-height: var(--navigation-item);
    padding: var(--a) var(--nav-inset);
    border-radius: var(--r);
    color: var(--secondary);
    font-size: var(--navigation-font);
    text-align: left;
    cursor: pointer;
    transition: background var(--ease);
  }
  .compact {
    justify-content: center;
    padding-inline: var(--a);
  }
  button:hover {
    background: var(--hover);
    color: var(--primary);
  }
  button:active,
  button[aria-current],
  button[data-active] {
    background: var(--hover);
    box-shadow: var(--chosen);
    color: var(--primary);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  i {
    display: flex;
    margin-left: auto;
  }
  b {
    position: absolute;
    top: var(--b);
    right: var(--b);
    width: var(--b);
    height: var(--b);
    border-radius: var(--pill);
    background: var(--primary);
  }
  [data-mark="draft"] > b {
    border: var(--outline);
    background: transparent;
  }
  [data-mark="waiting"] > b {
    top: var(--a);
    right: var(--a);
    display: grid;
    place-items: center;
    width: var(--d);
    height: var(--d);
    color: var(--canvas);
    font-size: var(--xs);
    font-weight: var(--danger-weight);
  }
  /* Drawn, so that the line's name stays its label. */
  [data-mark="waiting"] > b::after {
    content: "!";
  }
  /* Before the chevron of a line that opens a list. */
  button:has(i) > b {
    right: var(--g);
  }
</style>
