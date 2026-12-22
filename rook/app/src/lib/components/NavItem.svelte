<!-- One line of the sidebar: an icon and a name, marked when it is open. -->
<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";

  interface Props {
    label: string;
    icon?: IconName;
    current: boolean;
    onclick: () => void;
  }

  let { label, icon, current, onclick }: Props = $props();
</script>

<button type="button" aria-current={current ? "page" : undefined} {onclick}
  >{#if icon}<Icon name={icon} />{/if}{label}</button
>

<style>
  button {
    display: flex;
    align-items: center;
    gap: var(--c);
    width: 100%;
    min-height: var(--nav-height);
    padding: var(--a) var(--nav-inset);
    border-radius: var(--r);
    font-size: var(--sm);
    text-align: left;
    cursor: pointer;
    transition: background var(--ease);
  }
  button:hover {
    background: var(--hover);
  }
  button:active,
  button[aria-current] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
</style>
