<!-- A host that can't be used now: what is wrong, and what to do in a terminal. -->
<script lang="ts" module>
  export type HostTrouble = "not_set_up" | "not_signed_in" | "no_answer" | "bad_answer";
</script>

<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import type { Host } from "./protocol";
  import { HOSTS } from "./words";

  interface Props {
    host: Host;
    trouble: HostTrouble;
    reason: string;
    /** Whether it is being tried again now. */
    isTrying: boolean;
    onretry: () => void;
  }

  let { host, trouble, reason, isTrying, onretry }: Props = $props();

  const name = $derived(HOSTS[host]);
  const title = $derived(
    {
      not_set_up: `${name} is not set up`,
      not_signed_in: `Not signed in to ${name}`,
      no_answer: `${name} can't be reached`,
      bad_answer: `${name} gave an answer that Rook can't use`,
    }[trouble],
  );
  const advice = $derived.by(() => {
    if (trouble === "no_answer") return "What is on this PC can still be shown. Check the connection, then try again.";
    if (trouble === "bad_answer") {
      return `What is on this PC can still be shown. Try again; if it stays, see in a browser whether ${name} works.`;
    }
    if (host === "github") return "Run “gh auth login” in a terminal, then try again.";
    if (trouble === "not_set_up") return "Rook asks Forgejo through “forgejo-api”. Set that up in a terminal, then try again.";
    return "Forgejo refused the token of “forgejo-api”. Give it a new one in a terminal, then try again.";
  });
</script>

<ErrorPanel {title} reason={visible(reason)}>
  <p>{advice}</p>
  <!-- Not turned off while it tries, which would take the focus away. -->
  <Button onclick={onretry}>{isTrying ? `Asking ${name}…` : "Try again"}</Button>
</ErrorPanel>
