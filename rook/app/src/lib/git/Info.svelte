<!-- A small "i" button that opens an explanation, so that long text stays off the page. -->
<script lang="ts">
  import { type Snippet, tick } from "svelte";

  let { label, children }: { label: string; children: Snippet } = $props();

  const id = $props.id();
  let isOpen = $state(false);
  let opener: HTMLButtonElement;
  let text: HTMLElement;

  /**
   * Fixed, so that no scrolling box around it cuts it off, and towards the side
   * that has room. Where an ancestor holds fixed things, its own corner is taken off.
   */
  function place() {
    if (!isOpen) return;
    // From a known corner: without one, it stands where the page's flow puts it.
    text.style.left = text.style.top = "0";
    const button = opener.getBoundingClientRect();
    const box = text.getBoundingClientRect();
    const { clientWidth, clientHeight } = document.documentElement;
    const left = button.left + box.width <= clientWidth ? button.left : Math.max(0, button.right - box.width);
    const isAbove = button.bottom + box.height > clientHeight && button.top >= box.height;
    text.style.left = `${left - box.left}px`;
    text.style.top = `${(isAbove ? button.top - box.height : button.bottom) - box.top}px`;
  }

  async function toggle() {
    isOpen = !isOpen;
    await tick();
    place();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || !isOpen) return;
    event.preventDefault();
    event.stopPropagation();
    isOpen = false;
    opener.focus();
  }
</script>

<!-- The button moves when the window or a box around it does. -->
<svelte:window onresize={place} />
<svelte:document onscrollcapture={place} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="info" onkeydown={pressed} onfocusout={(event) => {
  if (!event.currentTarget.contains(event.relatedTarget as Node | null)) isOpen = false;
}}>
  <button
    type="button"
    bind:this={opener}
    aria-label={label}
    title={label}
    aria-expanded={isOpen}
    aria-controls={id}
    onclick={toggle}
  ></button>
  <!-- Always there, hidden while closed, so that describedby and finding in the page still work. -->
  <div class="text" {id} bind:this={text} hidden={!isOpen}>{@render children()}</div>
</div>

<style>
  .info {
    position: relative;
    display: flex;
    flex: none;
    align-items: center;
  }
  button {
    width: var(--f);
    height: var(--f);
    border-radius: var(--pill);
    color: var(--secondary);
    cursor: pointer;
  }
  button::after {
    content: "ⓘ" / "";
  }
  button:hover,
  button[aria-expanded="true"] {
    background: var(--hover);
    color: var(--primary);
  }
  .text {
    position: fixed;
    z-index: var(--popover);
    max-height: var(--field-limit);
    overflow-y: auto;
    display: grid;
    gap: var(--b);
    width: max-content;
    max-width: var(--git-popover);
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
    box-shadow: var(--shadow);
    color: var(--primary);
    font: var(--sm) / var(--leading) var(--sans);
    text-align: left;
    overflow-wrap: anywhere;
  }
  .text[hidden] {
    display: none;
  }
</style>
