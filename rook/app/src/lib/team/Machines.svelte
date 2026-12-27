<!-- The owner's other machine on the Team page: which one Rook may use, and what its Ollama has. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import { dropRepeat, hasNoFocus } from "../git/focus";
  import { type Answer, type Machine, type MachinesView, SYSTEMS } from "./machines";

  let view = $state.raw<MachinesView | null>(null);
  let answer = $state.raw<Answer | null>(null);
  /** What is being asked, in words; empty while nothing is. */
  let asking = $state("");
  let failed = $state("");
  let title: HTMLElement | undefined;

  const isBusy = $derived(asking !== "");
  const chosen = $derived(view?.chosen ?? null);
  /** The chosen one is named also while Tailscale doesn't list it. */
  const isListed = $derived(view?.machines.some((machine) => machine.id === chosen?.id) ?? false);

  /** Runs one command at a time, and says why it failed. */
  async function run(whom: string, work: () => Promise<void>) {
    if (isBusy) return;
    asking = whom;
    failed = "";
    answer = null;
    try {
      await work();
    } catch (error) {
      failed = reasonOf(error);
    }
    asking = "";
    // The pressed button may have gone with the change.
    await tick();
    if (hasNoFocus()) title?.focus();
  }

  /** Asks only the Tailscale on this PC, as choosing does. */
  const look = () => run("Asking Tailscale…", async () => void (view = await invoke<MachinesView>("machines_look")));
  const choose = (id: string | null) =>
    run("Asking Tailscale…", async () => void (view = await invoke<MachinesView>("machine_choose", { id })));
  const ask = () => run("Asking that machine…", async () => void (answer = await invoke<Answer>("machine_ask")));

  function stateOf(machine: Machine) {
    if (machine.has_expired) return "its sign-in to Tailscale has run out";
    return machine.is_online ? "online" : "offline";
  }

  onMount(() => void look());
</script>

{#snippet actions()}
  <div class="row">
    <Button form="primary" unavailable={isBusy} onclick={ask}>Check its models</Button>
    <Button unavailable={isBusy} onclick={() => choose(null)}>Stop using it</Button>
  </div>
{/snippet}

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section aria-labelledby="machines-title" onkeydowncapture={dropRepeat} onclickcapture={dropRepeat}>
  <h2 id="machines-title" tabindex="-1" bind:this={title}>Your other machines</h2>
  <p>
    Choose the machine that runs your large models. Rook lists only those signed in to Tailscale as you, and contacts the
    chosen one only when you press “Check its models”.
  </p>
  <p class="note">Chats and jobs don't use its models yet.</p>

  {#if view?.problem}
    <p>{view.problem}</p>
  {:else if view?.machines.length === 0}
    <p>Tailscale lists no other computer of yours.</p>
  {/if}

  {#if view && (view.machines.length > 0 || chosen)}
    <ul aria-label="Your other machines">
      {#each view.machines as machine (machine.id)}
        <li>
          <h3>{visible(machine.name)}</h3>
          <p class="note">{SYSTEMS[machine.system] ?? visible(machine.system)} · {stateOf(machine)}{machine.id === chosen?.id ? " · chosen" : ""}</p>
          {#if machine.id === chosen?.id}
            {@render actions()}
          {:else}
            <div class="row">
              <Button label="Use this machine: {visible(machine.name)}" unavailable={isBusy} onclick={() => choose(machine.id)}>
                Use this machine
              </Button>
            </div>
          {/if}
        </li>
      {/each}
      {#if chosen && !isListed}
        <li>
          <h3>{visible(chosen.name)}</h3>
          <p class="note">Chosen, but Tailscale doesn't list it now</p>
          {@render actions()}
        </li>
      {/if}
    </ul>
  {/if}

  <div role="status">
    {#if isBusy}
      <p>{asking}</p>
    {:else if answer}
      <p>Ollama {visible(answer.version)} answers there.</p>
      {#if answer.models.length === 0}
        <p>It has no model that a chat could use.</p>
      {:else}
        <p>Models a chat could use: {answer.models.map(visible).join(", ")}</p>
      {/if}
    {/if}
  </div>
  {#if failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(failed)}</p>
  {/if}
  <div class="row">
    <Button form="ghost" unavailable={isBusy} onclick={look}>Look again</Button>
  </div>
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  ul {
    display: grid;
    gap: var(--c);
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: var(--a);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
