<!--
  The Git page: the two switchers, what the chosen repository may do on the chosen
  host, its branch and next step (../sync), and the places for changes, history and
  pull requests (places.ts).
-->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import EmptyState from "../../components/EmptyState.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import CloneDialog from "../clone/CloneDialog.svelte";
  import { hasNoFocus } from "../focus";
  import SyncControl from "../sync/SyncControl.svelte";
  import { Frame } from "./frame.svelte";
  import HostProblem from "./HostProblem.svelte";
  import HostSwitcher from "./HostSwitcher.svelte";
  import { type Place, places as allPlaces } from "./places";
  import PlaceView from "./PlaceView.svelte";
  import RepositorySwitcher from "./RepositorySwitcher.svelte";
  import { accessOf, HOSTS, KIND_NOTES, KINDS } from "./words";

  let { places = allPlaces }: { places?: readonly Place[] } = $props();

  const frame = new Frame();
  let placeId = $state("changes");
  let hostSwitcher = $state<ReturnType<typeof HostSwitcher>>();
  let repositorySwitcher = $state<ReturnType<typeof RepositorySwitcher>>();
  let isCloning = $state(false);

  const place = $derived(places.find((one) => one.id === placeId) ?? places[0]);
  const View = $derived(place?.view);
  const repository = $derived(frame.repository);
  const forgejo = $derived(frame.view?.forgejo);
  /** Where a click goes, in words; a screen reader is told when it changes. */
  const where = $derived(
    `${repository ? visible(repository.name) : "No repository chosen"} on ${HOSTS[frame.host]}`,
  );

  onMount(() => {
    void frame.look();
    return () => frame.close();
  });

  async function closedClone() {
    isCloning = false;
    await tick();
    // The button that opened it can be gone, as on the empty page.
    if (hasNoFocus()) repositorySwitcher?.focus();
  }

  /** `retry`, and then the focus back on the page if its button has gone. */
  async function andKeepFocus(retry: () => Promise<void>) {
    const before = document.activeElement;
    await retry();
    await tick();
    const now = document.activeElement;
    // The owner may have moved it meanwhile.
    const isLost = now === null || now === document.body || now === before;
    if (isLost && !before?.isConnected) hostSwitcher?.focus();
  }
</script>

<!-- Remotes and folders are changed in other programs too. -->
<svelte:window onfocus={() => frame.look()} />

{#if frame.problem}
  <ErrorPanel
    level={1}
    title={frame.problem.isGit ? "Rook can't use Git" : "The repositories can't be shown"}
    reason={visible(frame.problem.why)}
  >
    <Button onclick={() => andKeepFocus(() => frame.look())}>Try again</Button>
  </ErrorPanel>
{:else if !frame.view}
  <Spinner>Looking for repositories…</Spinner>
{:else}
  <div class="page">
    <div class="switchers">
      <HostSwitcher bind:this={hostSwitcher} value={frame.host} onchange={(host) => frame.chooseHost(host)} />
      <RepositorySwitcher bind:this={repositorySwitcher} {frame} onclone={() => (isCloning = true)} />
    </div>
    <p role="status">{where}</p>

    {#if !forgejo?.reached}
      <p>Rook refuses every push until it has reached Forgejo and got its list of repositories.</p>
    {/if}
    {#if forgejo?.problem && forgejo.problem.kind !== "not_asked" && forgejo.problem.kind !== "not_saved"}
      <HostProblem
        host="forgejo"
        trouble={forgejo.problem.kind}
        reason={forgejo.problem.why}
        isTrying={frame.asking}
        onretry={() => andKeepFocus(() => frame.askForgejo())}
      />
    {:else if frame.asking}
      <Spinner>Asking Forgejo for its repositories…</Spinner>
    {/if}
    {#if frame.askProblem}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(frame.askProblem)}</p>
    {/if}
    {#if frame.unsaved}
      <p role="alert">
        <span aria-hidden="true">{"! "}</span>This choice may not come back after a restart: {visible(frame.unsaved)}
      </p>
    {/if}

    {#if repository}
      <section aria-label="About this repository">
        <p>Kind: {KINDS[repository.kind]} ({KIND_NOTES[repository.kind]})</p>
        <p>{visible(accessOf(repository, frame.host))}</p>
        {#if repository.origin_warning}
          <p>
            <span aria-hidden="true">{"! "}</span>In this clone, “origin” leads to GitHub. {visible(
              repository.origin_warning,
            )}
          </p>
        {/if}
      </section>
      {#key `${frame.host} ${repository.id}`}
        <PlaceView View={SyncControl} {frame} id={repository.id} name={repository.name} host={frame.host} />
      {/key}
      <nav aria-label="Git views">
        {#each places as one (one.id)}
          <button type="button" aria-current={one === place ? "page" : undefined} onclick={() => (placeId = one.id)}
            >{one.label}</button
          >
        {/each}
      </nav>
      {#if View}
        <!-- A new view for each, so nothing of one is ever shown under another. -->
        {#key `${frame.host} ${repository.id}`}
          <PlaceView {View} {frame} id={repository.id} name={repository.name} host={frame.host} />
        {/key}
      {:else if place}
        <EmptyState title="{place.label}: not built yet">{place.plan}</EmptyState>
      {/if}
    {:else if frame.view.repositories.length === 0}
      <EmptyState title="No repositories">
        Rook lists the Git repositories directly in ~/Documents/Projects, and there are none.
        <Button onclick={() => (isCloning = true)}>Clone a repository…</Button>
      </EmptyState>
    {:else}
      <EmptyState title="Choose a repository">
        {#if frame.missing?.isGone}
          {visible(frame.missing.name)} is gone from ~/Documents/Projects.
        {:else if frame.missing}
          {visible(frame.missing.name)} is not on {HOSTS[frame.host]}.
        {/if}
        Open the repository switcher to choose one on {HOSTS[frame.host]}.
      </EmptyState>
    {/if}
  </div>
{/if}

<!-- Outside the page above, so that a clone goes on whatever that shows. -->
{#if isCloning}
  <CloneDialog {frame} onclose={closedClone} />
{/if}

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  .switchers,
  nav {
    display: flex;
    flex-wrap: wrap;
    align-items: start;
    gap: var(--b);
  }
  section {
    display: grid;
    gap: var(--a);
    font-size: var(--sm);
  }
  p {
    overflow-wrap: anywhere;
  }
  nav button {
    min-height: var(--hit);
    padding: var(--a) var(--button-inset);
    border-radius: var(--r);
    font-size: var(--sm);
    cursor: pointer;
  }
  nav button:hover,
  nav button[aria-current] {
    background: var(--hover);
  }
  nav button[aria-current] {
    box-shadow: var(--chosen);
  }
</style>
