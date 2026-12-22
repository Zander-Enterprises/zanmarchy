<!--
  The question asked once before the first push or pull request of a GitHub-only
  repository. The branch control (#108) and the pull requests (#113) open it; the
  frame itself doesn't. Only the backend decides whether the answer counts, and it
  can't tell the owner's yes from a call by the page's own code: a stored yes is no
  proof that the owner gave it.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { Frame } from "./frame.svelte";
  import type { Repository } from "./protocol";

  interface Props {
    frame: Frame;
    repository: Repository;
    /** True once the backend has kept the owner's yes. */
    onanswer: (isConfirmed: boolean) => void;
  }

  let { frame, repository, onanswer }: Props = $props();

  // The question stays about the repository and the addresses it was asked for.
  const asked = untrack(() => repository);
  const toConfirm = asked.to_confirm ?? "";
  // Fetches and pushes usually go to the same one.
  const addresses = [...new Set(toConfirm.split("\n").filter(Boolean))];
  const id = $props.id();
  let dialog: HTMLDialogElement;
  let cancelPlace: HTMLElement;
  let isSaving = $state(false);
  let failed = $state("");

  onMount(() => {
    dialog.showModal();
    // The safe choice, so Enter on a new question confirms nothing.
    cancelPlace.querySelector("button")?.focus();
  });

  /** Closed first, which gives the focus back to what opened it. */
  function answer(isConfirmed: boolean) {
    dialog.close();
    onanswer(isConfirmed);
  }

  /** Not while the yes is on its way: it would count after a "Cancel". */
  function cancel() {
    if (!isSaving) answer(false);
  }

  async function confirm() {
    if (isSaving) return;
    isSaving = true;
    failed = "";
    try {
      await frame.confirmGitHubOnly(asked.id, toConfirm);
    } catch (error) {
      failed = reasonOf(error);
      return;
    } finally {
      isSaving = false;
    }
    answer(true);
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    cancel();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  aria-labelledby="{id}-title"
  aria-describedby="{id}-facts"
  onkeydown={pressed}
  oncancel={(event) => {
    event.preventDefault();
    cancel();
  }}
>
  <h2 id="{id}-title">Does Forgejo really have no copy of {visible(asked.name)}?</h2>
  <div id="{id}-facts">
    {#each addresses as address (address)}
      <p><code>{visible(address)}</code></p>
    {/each}
    <p>
      Rook found none, but it can't see a repository that your Forgejo account can't see. If there is a copy, answer
      Cancel: GitHub is then only updated from Forgejo.
    </p>
    <p>After a yes, Rook may push this repository to GitHub and open pull requests there. It asks this only once.</p>
  </div>
  {#if isSaving}
    <Spinner>Asking Forgejo once more…</Spinner>
  {/if}
  {#if failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>Not confirmed: {visible(failed)}</p>
  {/if}
  <div class="row">
    <div bind:this={cancelPlace}><Button onclick={cancel}>Cancel</Button></div>
    <Button onclick={confirm}>Yes, it is only on GitHub</Button>
  </div>
</dialog>

<style>
  dialog {
    max-width: var(--page);
    padding: var(--d);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
    color: inherit;
  }
  dialog::backdrop {
    background: var(--veil);
  }
  p,
  .row {
    margin-top: var(--c);
  }
  code {
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
