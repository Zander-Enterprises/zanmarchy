<!-- The Models page: the list of `zanmarchy models status`. It changes nothing. -->
<script lang="ts">
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import Report from "../report/Report.svelte";

  interface Model {
    name: string;
    purpose: string;
    runner: string;
    download_gib: number;
    memory_gib: number;
    fit: string;
    state: string;
  }

  /** A preview: `zanmarchy models` has no real install until #38. */
  const PREVIEW = "zanmarchy models install --all --dry-run";

  const RUNNERS: Record<string, string> = { ollama: "Ollama", comfyui: "ComfyUI" };
  const STATES: Record<string, string> = {
    installed: "Installed",
    missing: "Missing",
    damaged: "Damaged",
    unreadable: "Can't be read",
    ambiguous: "Unclear: found in more than one registry",
    rejected_cloud: "Refused: a cloud model",
  };
  const FITS: Record<string, string> = {
    fits: "Fits this PC",
    fits_with_offload: "Fits, with part of it on the processor",
    too_big: "Too big for this PC",
    unknown: "Not known whether it fits this PC",
  };

  /** The words for what the report says, or else what it says. */
  const words = (table: Record<string, string>, said: string) => table[said] ?? visible(said);

  let copied = $state("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(PREVIEW);
      copied = "Copied.";
    } catch {
      copied = "Copying did not work: mark the command and copy it by hand.";
    }
  }
</script>

<Report title="Models" command="zanmarchy_models">
  {#snippet children({ models }: { models: Model[] })}
    {#if models.length === 0}
      <p>zanmarchy lists no models.</p>
    {:else}
      <p class="note">
        Sizes and fit are estimates. “Installed” means the files are there; their contents aren't checked here.
      </p>
      <ul aria-label="Models">
        {#each models as model, index (index)}
          <li>
            <h2>{visible(model.name)}</h2>
            <p>{visible(model.purpose)}</p>
            <p class="note">
              {words(RUNNERS, model.runner)} · {model.download_gib} GiB download · needs {model.memory_gib} GiB of memory
            </p>
            <p>{words(STATES, model.state)} · {words(FITS, model.fit)}</p>
          </li>
        {/each}
      </ul>
      {#if models.some((model) => model.state === "missing")}
        <div class="preview">
          <h2>Installing</h2>
          <p>zanmarchy can't install models yet. This command shows what installing would take, and changes nothing:</p>
          <p><code>{PREVIEW}</code></p>
          <Button onclick={copy}>Copy the command</Button>
          <p role="status">{copied}</p>
        </div>
      {/if}
    {/if}
  {/snippet}
</Report>

<style>
  ul {
    display: grid;
    gap: var(--c);
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: var(--a);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
  }
  .preview {
    display: grid;
    gap: var(--b);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  code {
    user-select: text;
  }
</style>
