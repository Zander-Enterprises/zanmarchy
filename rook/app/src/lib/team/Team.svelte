<!-- The Team page: the team's job, and what each role is told before it starts. See docs/rook-team.md. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import Job from "./Job.svelte";
  import Machines from "./Machines.svelte";
  import type { Role } from "./protocol";
  import RoleWords from "./RoleWords.svelte";

  let roles = $state.raw<Role[] | null>(null);
  let unread = $state("");

  async function look() {
    unread = "";
    try {
      roles = await invoke<Role[]>("team_roles");
    } catch (error) {
      unread = reasonOf(error);
    }
  }

  function saved(role: Role) {
    roles = roles?.map((one) => (one.role === role.role ? role : one)) ?? null;
  }

  onMount(() => void look());
</script>

<div class="page">
  <h1>Team</h1>
  <Job />
  <Machines />
  <p>
    In a project, every role starts with the whole AGENTS.md at the top of its folder. If Rook can't give a model that
    file, it says so under the answer. Where your words here disagree with it, AGENTS.md wins. A change here counts from
    your next message.
  </p>
  {#if unread}
    <ErrorPanel title="The roles can't be read" reason={unread}>
      <Button onclick={look}>Try again</Button>
    </ErrorPanel>
  {:else if roles === null}
    <Spinner>Reading the roles…</Spinner>
  {:else}
    {#each roles as role (role.role)}
      <RoleWords {role} onsaved={saved} />
    {/each}
  {/if}
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
</style>
