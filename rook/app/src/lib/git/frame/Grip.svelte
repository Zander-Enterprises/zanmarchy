<!-- The handle that widens the left pane, by dragging or with the arrow keys. -->
<script lang="ts" module>
  /** The owner's width in pixels, for as long as Rook runs; null is the default. */
  let chosen = $state<number | null>(null);
  const NARROWEST = 240;
  const WIDEST = 560;
  const STEP = 16;

  export const sideWidth = () => (chosen === null ? null : `${chosen}px`);
</script>

<script lang="ts">
  let grip: HTMLButtonElement;

  const clamp = (width: number) => Math.min(WIDEST, Math.max(NARROWEST, width));
  const now = () => chosen ?? grip.offsetLeft;

  function dragged(event: PointerEvent) {
    if (!grip.hasPointerCapture(event.pointerId) || !grip.parentElement) return;
    chosen = clamp(event.clientX - grip.parentElement.getBoundingClientRect().left);
  }

  function pressed(event: KeyboardEvent) {
    if (event.key === "Home") chosen = null;
    else if (event.key === "ArrowLeft") chosen = clamp(now() - STEP);
    else if (event.key === "ArrowRight") chosen = clamp(now() + STEP);
    else return;
    event.preventDefault();
  }
</script>

<button
  type="button"
  bind:this={grip}
  aria-label="Width of the left pane: the arrow keys change it, Home resets it"
  onpointerdown={(event) => grip.setPointerCapture(event.pointerId)}
  onpointermove={dragged}
  onkeydown={pressed}
></button>

<style>
  button {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(var(--git-side) - var(--a));
    z-index: var(--overlay);
    width: var(--git-grip);
    padding: 0;
    cursor: col-resize;
    touch-action: none;
  }
  button:hover,
  button:active {
    background: var(--edge);
  }
</style>
