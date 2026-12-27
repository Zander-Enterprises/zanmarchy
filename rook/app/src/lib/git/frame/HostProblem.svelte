<!-- A host that can't be used now: what is wrong, and what to do in a terminal. -->
<script lang="ts" module>
  import type { Host, Trouble } from "./protocol";

  /** The others don't keep the host from being used, or are shown elsewhere. */
  export type HostTrouble = Exclude<Trouble, "not_asked" | "not_saved">;
</script>

<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import { GH_INSTALL, GH_SIGN_IN, HOSTS, troubleTitle } from "./words";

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
  const title = $derived(troubleTitle(trouble, host));
  const advice = $derived.by(() => {
    if (trouble === "stopped") return "What is on this PC can still be shown.";
    if (trouble === "no_answer") return "What is on this PC can still be shown. Check the connection, then try again.";
    if (trouble === "bad_answer") {
      return `What is on this PC can still be shown. Try again; if it stays, see in a browser whether ${name} works.`;
    }
    if (trouble === "not_installed") {
      return host === "github"
        ? `If “gh” is missing, run “${GH_INSTALL}” and then “${GH_SIGN_IN}” in a terminal, and try again.`
        : "If “forgejo-api” is missing, copy it from “agents/bin” in the Zanmarchy repository to a folder on your PATH, such as “~/.local/bin”. Its first lines say how to set it up. Then try again.";
    }
    if (host === "github") return `Run “${GH_SIGN_IN}” in a terminal, then try again.`;
    if (trouble === "not_set_up") return "Rook asks Forgejo through “forgejo-api”. Set that up in a terminal, then try again.";
    return "Forgejo refused the token of “forgejo-api”. Give it a new one in a terminal, then try again.";
  });
</script>

<ErrorPanel {title} reason={visible(reason)}>
  <p>{advice}</p>
  <!-- Not turned off while it tries, which would take the focus away. -->
  <Button onclick={onretry}>{isTrying ? `Asking ${name}…` : "Try again"}</Button>
</ErrorPanel>
