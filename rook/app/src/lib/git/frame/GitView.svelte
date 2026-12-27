<!--
  The Git page: the two switchers, what the chosen repository may do on the chosen
  host, its branch and next step (../sync), and the places for changes, history and
  pull requests (places.ts).
-->
<script lang="ts">
  import { getContext, onMount, setContext, tick } from "svelte";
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
  import Sign from "../Sign.svelte";
  import SyncControl from "../sync/SyncControl.svelte";
  import WorkQuestion from "../WorkQuestion.svelte";
  import { type ChatOfRepository, GIT_CHAT, takeWanted } from "./chats";
  import { Frame } from "./frame.svelte";
  import Grip, { sideWidth } from "./Grip.svelte";
  import HostProblem from "./HostProblem.svelte";
  import HostSwitcher from "./HostSwitcher.svelte";
  import { type Place, places as allPlaces } from "./places";
  import PlaceView from "./PlaceView.svelte";
  import type { RemovedWorktree, Worktree } from "./protocol";
  import RemoveWorktree from "./RemoveWorktree.svelte";
  import RepositorySwitcher from "./RepositorySwitcher.svelte";
  import { PROMOTE_PLACE, type PromotePlace } from "./top";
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

  /** The pull requests are reached from the status row, the other views by the tabs. */
  const tabs = $derived(places.filter((one) => one.id !== "pulls"));
  const pulls = $derived(places.find((one) => one.id === "pulls"));
  let promotePlace = $state<HTMLElement>();
  setContext<PromotePlace>(PROMOTE_PLACE, () => promotePlace);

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

  async function removed(worktree: Worktree, answer: RemovedWorktree) {
    await frame.removedWorktree(worktree, answer);
    await tick();
    // The button that was pressed is gone with the worktree.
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
    <!-- The page's row under its name, which the frame shows: the chat, the host and Promote. -->
    <div class="page-row">
      {#if repository && toChat}
        <div class="to-chat">
          <Button describedBy="{aboutChat}-chat" onclick={() => openChat(repository.id)}>Chat about this repository</Button>
          <span id="{aboutChat}-chat">A model can change files, but not commit them. You commit here.</span>
          {#if chatProblem?.id === repository.id}
            <p role="alert"><span aria-hidden="true">{"! "}</span>No chat was opened: {visible(chatProblem.why)}</p>
          {/if}
        </div>
      {/if}
      {#if repository?.is_worktree}
        {#key repository.id}
          <RemoveWorktree
            repository={repository.id}
            onremoved={removed}
            onfailed={(worktree, why) => void frame.failedToRemove(worktree, why)}
          />
        {/key}
      {/if}
      <div class="end">
        <div class="host">
          <HostSwitcher bind:this={hostSwitcher} value={frame.host} onchange={(host) => frame.chooseHost(host)} />
        </div>
        <div class="promote" bind:this={promotePlace}></div>
      </div>
    </div>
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
      <!-- There before its words, so that a screen reader is told. -->
      <p role="status" class={frame.removal && "branch" in frame.removal ? "" : "sr-only"}>
        {#if frame.removal && "branch" in frame.removal}
          The worktree “<bdi>{visible(frame.removal.name)}</bdi>” of <bdi>{visible(frame.removal.project)}</bdi> is gone. The
          branch <bdi>{visible(frame.removal.branch)}</bdi> stays, and its chat can be linked to the project.
        {/if}
      </p>
      {#if frame.removal && "why" in frame.removal}
        <p role="alert">
          <span aria-hidden="true">{"! "}</span>Removing the worktree “<bdi>{visible(frame.removal.name)}</bdi>” of
          <bdi>{visible(frame.removal.project)}</bdi> failed: <bdi>{visible(frame.removal.why)}</bdi>
        </p>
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
          {#each tabs as one (one.id)}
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
      <!-- The status row: where this goes, and the way to the pull requests. -->
      <div class="foot">
        <p>
          <Sign name="server" />{HOSTS[frame.host]} · {visible(repository[frame.host].remote ?? "no remote")}
        </p>
        {#if pulls}
          <button type="button" aria-current={pulls === place ? "page" : undefined} onclick={() => (placeId = pulls.id)}
            >{pulls.label}</button
          >
        {/if}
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
    /* Its layers count only among themselves, so the Sessions panel covers them. */
    isolation: isolate;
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
  .page-row {
    position: relative;
    z-index: calc(var(--overlay) + var(--overlay) + var(--overlay));
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b) var(--c);
    padding: var(--b) var(--d);
    border-bottom: var(--line);
    font-size: var(--sm);
  }
  .to-chat {
    display: flex;
    flex: 1 1 var(--git-popover);
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  .to-chat span {
    color: var(--secondary);
    font-size: var(--xs);
  }
  .end {
    display: flex;
    align-items: center;
    gap: var(--c);
    margin-left: auto;
  }
  .host {
    display: flex;
    width: var(--git-host);
  }
  .host > :global(fieldset) {
    flex: 1;
    padding: 0;
  }
  /* The two hosts' names say what this is; a screen reader still gets "Host". */
  .host :global(legend) {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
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
  .foot {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    gap: var(--c);
    min-height: var(--git-foot);
    padding: 0 var(--c);
    border-top: var(--line);
    color: var(--secondary);
    font-size: var(--xs);
  }
  .foot p {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  .foot button {
    flex: none;
    align-self: stretch;
    color: inherit;
    cursor: pointer;
  }
  .foot button::after {
    content: "›" / "";
    margin-left: var(--b);
  }
  .foot button:hover,
  .foot button[aria-current] {
    color: var(--primary);
  }
  .foot button[aria-current] {
    font-weight: var(--primary-weight);
  }
  .foot button:focus-visible {
    outline-offset: var(--ring-inset);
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
    border-color: var(--primary);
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
