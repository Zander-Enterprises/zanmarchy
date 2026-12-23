<!--
  The question asked once before the first push or pull request of a GitHub-only
  repository. The branch control (#108) and the pull requests (#113) open it; the
  frame itself doesn't. Only the backend decides whether the answer counts, and it
  can't tell the owner's yes from a call by the page's own code: a stored yes is no
  proof that the owner gave it.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Question from "../Question.svelte";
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
  let failed = $state("");

  async function keep(): Promise<boolean> {
    failed = "";
    try {
      await frame.confirmGitHubOnly(asked.id, toConfirm);
      return true;
    } catch (error) {
      failed = reasonOf(error);
      return false;
    }
  }
</script>

<Question
  title="Does Forgejo really have no copy of {visible(asked.name)}?"
  yes="Yes, it is only on GitHub"
  prepare={keep}
  waiting="Asking Forgejo once more…"
  {onanswer}
>
  {#each addresses as address (address)}
    <p><code>{visible(address)}</code></p>
  {/each}
  <p>
    Rook found none, but it can't see a repository that your Forgejo account can't see. If there is a copy, answer Cancel:
    GitHub is then only updated from Forgejo.
  </p>
  <p>After a yes, Rook may push this repository to GitHub and open pull requests there. It asks this only once.</p>
  {#snippet problem()}
    {#if failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>Not confirmed: {visible(failed)}</p>
    {/if}
  {/snippet}
</Question>
