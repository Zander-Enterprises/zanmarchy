<!-- The yes to a change, which stands below its very last line. It takes no
  press until all of it has been in view for a second, and Enter never presses it. -->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import type { ChatPlace } from "../shell/location";
  import { HOLD } from "./change";

  interface Props {
    /** Whether the yes makes a new file. */
    isNewFile: boolean;
    /** Where the chat is. The second starts again when that changes, as the button has moved. */
    place?: ChatPlace;
    /** The IDs of what to read before pressing it. */
    describedBy: string;
    onallow: () => void;
  }

  let { isNewFile, place, describedBy, onallow }: Props = $props();
  const id = $props.id();

  // How much of the button counts as all of it: a window may miss 1 by a fraction of a pixel.
  const WHOLE = 0.99;

  let holder = $state<HTMLElement>();
  let isHeld = $state(true);

  function hold(button: HTMLElement) {
    // A button that is off drops the focus, so what scrolls takes it.
    if (document.activeElement === button) holder?.closest<HTMLElement>("[tabindex]")?.focus({ preventScroll: true });
    isHeld = true;
  }

  // A button that scrolls in, or whose window comes back or changes size, may meet a press already on
  // its way, as a new one would, so each of these starts the second again. None runs while the window
  // is hidden. A window that can't tell what is in view leaves the button off.
  $effect(() => {
    void place;
    const button = holder?.querySelector("button");
    if (!button || typeof IntersectionObserver === "undefined") return;
    hold(button);
    let timer: ReturnType<typeof setTimeout> | undefined;
    let isWhole = false;
    const startOver = () => {
      clearTimeout(timer);
      hold(button);
      if (isWhole && !document.hidden) timer = setTimeout(() => (isHeld = false), HOLD);
    };
    const view = new IntersectionObserver(
      (seen) => {
        // The last of them is how it is now.
        isWhole = (seen[seen.length - 1]?.intersectionRatio ?? 0) >= WHOLE;
        startOver();
      },
      { threshold: WHOLE },
    );
    view.observe(button);
    addEventListener("focus", startOver);
    addEventListener("resize", startOver);
    document.addEventListener("visibilitychange", startOver);
    return () => {
      clearTimeout(timer);
      view.disconnect();
      removeEventListener("focus", startOver);
      removeEventListener("resize", startOver);
      document.removeEventListener("visibilitychange", startOver);
    };
  });

  // Also one an input method sends: a button has nothing to compose, so none of them may press it.
  function noEnter(event: KeyboardEvent) {
    if (event.key === "Enter") event.preventDefault();
  }
</script>

<!-- Stays once the button is on, so that the button never moves for it. -->
<p id="{id}-hold">It turns on after a second fully in view.</p>
<!-- The key comes from the button inside. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div bind:this={holder} onkeydown={noEnter}>
  <Button describedBy="{describedBy} {id}-hold" disabled={isHeld} onclick={onallow}>
    {isNewFile ? "Create the file" : "Change the file"}
  </Button>
</div>

<style>
  p {
    color: var(--secondary);
  }
</style>
