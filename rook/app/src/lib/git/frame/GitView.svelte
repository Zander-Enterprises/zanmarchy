<!--
  The Git page: the two switchers, what the chosen repository may do on the chosen
  host, its branch and next step (../sync), and the places for changes, history and
  pull requests (places.ts).
-->
<script lang="ts">
  import { getContext, onMount, tick } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import EmptyState from "../../components/EmptyState.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { changeCounts } from "../changes/changes.svelte";
  import CloneDialog from "../clone/CloneDialog.svelte";
  import { hasNoFocus } from "../focus";
  import "../git.css";
  import Info from "../Info.svelte";
  import SyncControl from "../sync/SyncControl.svelte";
  import WorkQuestion from "../WorkQuestion.svelte";
  import { type ChatOfRepository, GIT_CHAT, takeWanted } from "./chats";
  import { Frame } from "./frame.svelte";
  import Grip, { sideWidth } from "./Grip.svelte";
  import HostProblem from "./HostProblem.svelte";
  import HostSwitcher from "./HostSwitcher.svelte";
  import { type Place, places as allPlaces } from "./places";
  import PlaceView from "./PlaceView.svelte";
  import RepositorySwitcher from "./RepositorySwitcher.svelte";
  import { accessOf, HOSTS, KIND_NOTES, KINDS } from "./words";

  let { places = allPlaces }: { places?: readonly Place[] } = $props();
  const aboutChat = $props.id();

  const frame = new Frame(takeWanted());
  const toChat = getContext<ChatOfRepository | undefined>(GIT_CHAT);
  /** Why no chat was opened, and for which repository. */
  let chatProblem = $state.raw<{ id: string; why: string } | null>(null);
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

  async function openChat(id: string) {
    chatProblem = null;
    try {
      await toChat?.(id);
    } catch (error) {
      chatProblem = { id, why: reasonOf(error) };
    }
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
  <div class="alone">
    <ErrorPanel
      level={1}
      title={frame.problem.isGit ? "Rook can't use Git" : "The repositories can't be shown"}
      reason={visible(frame.problem.why)}
    >
      <Button onclick={() => andKeepFocus(() => frame.look())}>Try again</Button>
    </ErrorPanel>
  </div>
{:else if !frame.view}
  <div class="alone"><Spinner>Looking for repositories…</Spinner></div>
{:else}
  <div class="git" style:--git-wish={sideWidth()}>
    <p role="status" class="sr-only">{where}</p>
    <div class="top">
      <!-- Over the bar's left end, so that the sync control's messages can take the whole width. -->
      <div class="lead">
        <div class="repository">
          <RepositorySwitcher bind:this={repositorySwitcher} {frame} onclone={() => (isCloning = true)} />
          {#if repository}
            <section aria-label="About this repository">
              <Info label="About this repository">
                <p>Kind: {KINDS[repository.kind]} ({KIND_NOTES[repository.kind]})</p>
                <p>{visible(accessOf(repository, frame.host))}</p>
                {#if repository.origin_warning}
                  <p>
                    <span aria-hidden="true">{"! "}</span>In this clone, “origin” leads to GitHub. {visible(
                      repository.origin_warning,
                    )}
                  </p>
                {/if}
              </Info>
            </section>
          {/if}
        </div>
        <div class="host">
          <HostSwitcher bind:this={hostSwitcher} value={frame.host} onchange={(host) => frame.chooseHost(host)} />
        </div>
      </div>
      {#if repository}
        {#key `${frame.host} ${repository.id}`}
          <PlaceView View={SyncControl} {frame} id={repository.id} name={repository.name} host={frame.host} />
        {/key}
      {:else}
        <div class="bare"></div>
      {/if}
    </div>

    <div class="notices">
      {#if repository && toChat}
        <div class="to-chat">
          <Button describedBy="{aboutChat}-chat" onclick={() => openChat(repository.id)}>Chat about this repository</Button>
          <span id="{aboutChat}-chat">A model can change files, but not commit them. You commit here.</span>
          {#if chatProblem?.id === repository.id}
            <p role="alert"><span aria-hidden="true">{"! "}</span>No chat was opened: {visible(chatProblem.why)}</p>
          {/if}
        </div>
      {/if}
      {#if !forgejo?.reached}
        <p>Rook refuses every push until it has reached Forgejo and got its list of repositories.</p>
      {/if}
      {#if repository?.origin_warning}
        <p>
          <span aria-hidden="true">{"! "}</span>In this clone, “origin” leads to GitHub. {visible(
            repository.origin_warning,
          )}
        </p>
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
    </div>

    {#if repository}
      <div class="work">
        <nav aria-label="Git views">
          {#each places as one (one.id)}
            <button
              type="button"
              aria-current={one === place ? "page" : undefined}
              data-count={one.id === "changes" ? changeCounts.get(repository.id) : undefined}
              onclick={() => (placeId = one.id)}>{one.label}</button
            >
          {/each}
        </nav>
        {#if View}
          <!-- A new view for each, so nothing of one is ever shown under another. -->
          {#key `${frame.host} ${repository.id}`}
            <PlaceView {View} {frame} id={repository.id} name={repository.name} host={frame.host} />
          {/key}
        {/if}
        <Grip />
      </div>
    {:else}
      <div class="alone">
        {#if frame.view.repositories.length === 0}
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
            {#if frame.suggestion}
              {const last = $derived(frame.suggestion)}
              <Button onclick={() => frame.chooseRepository(last.id)}>Choose {visible(last.name)}, used last</Button>
            {/if}
          </EmptyState>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<WorkQuestion />

<!-- Outside the page above, so that a clone goes on whatever that shows. -->
{#if isCloning}
  <CloneDialog {frame} onclose={closedClone} />
{/if}

<style>
  .alone {
    height: 100%;
    overflow: auto;
    padding: var(--f);
  }
  .git {
    container: git / inline-size;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    /* Where messages leave the views too little, the whole page scrolls. */
    overflow: clip auto;
  }
  /* Its lists and notes open over the tabs below. */
  .top {
    position: relative;
    z-index: calc(var(--overlay) + var(--overlay));
    flex: none;
  }
  .lead {
    position: absolute;
    top: 0;
    left: 0;
    z-index: var(--overlay);
    display: flex;
    height: var(--git-bar);
  }
  .repository {
    display: flex;
    width: var(--git-repository);
    border-right: var(--line);
    border-bottom: var(--line);
  }
  .repository > :global(.switcher) {
    flex: 1;
  }
  .repository section {
    display: flex;
    padding-right: var(--a);
  }
  .host {
    display: flex;
    width: var(--git-host);
    border-right: var(--line);
    border-bottom: var(--line);
  }
  .host > :global(fieldset) {
    flex: 1;
  }
  .bare {
    height: var(--git-bar);
    border-bottom: var(--line);
  }
  p {
    overflow-wrap: anywhere;
  }
  /* What the owner must act on, under the bar. */
  .notices {
    flex: none;
    max-height: var(--field-limit);
    overflow-y: auto;
    font-size: var(--sm);
  }
  .notices > :global(*) {
    padding: var(--a) var(--c);
    border-bottom: var(--line);
  }
  .to-chat {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  .work {
    position: relative;
    display: flex;
    flex: 1 0 var(--git-work);
    flex-direction: column;
    min-height: 0;
    overflow: clip;
  }
  .work > :global(:not(nav):not(button)) {
    flex: 1;
    min-height: 0;
  }
  /* Over the top of the left pane, which every view leaves free. */
  nav {
    position: absolute;
    top: 0;
    left: 0;
    z-index: var(--overlay);
    display: flex;
    width: var(--git-side);
    height: var(--git-tabs);
    border-right: var(--line);
    border-bottom: var(--line);
    background: var(--canvas);
  }
  nav button {
    flex: 1;
    min-width: 0;
    padding: 0 var(--git-tab-inset);
    border-bottom: var(--focus);
    border-color: transparent;
    color: var(--secondary);
    font-size: var(--git-tab-text);
    white-space: nowrap;
    cursor: pointer;
  }
  nav button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  nav button:hover {
    background: var(--hover);
  }
  nav button[aria-current] {
    border-color: var(--info);
    color: var(--primary);
    font-weight: var(--primary-weight);
  }
  nav button[data-count]::after {
    content: attr(data-count);
    margin-left: var(--a);
    padding: 0 var(--b);
    border-radius: var(--pill);
    background: var(--hover);
    font-size: var(--xs);
  }
</style>
