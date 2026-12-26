<!--
  The Server screen: up time, CPU, memory, disk, GPU and the apps' health,
  read-only. A missing figure says so; it is never shown as 0.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { visible } from "../../chat/text";
  import ReaderFrame from "../ReaderFrame.svelte";
  import { Figures } from "../reading.svelte";
  import StatusWord from "../StatusWord.svelte";
  import { duration, spaceWords } from "../format";
  import type { ServerFigures } from "../protocol";
  import { appStatus } from "./words";

  const figures = new Figures<ServerFigures>("hub_server");
  onMount(() => figures.start());

  const NOT_REPORTED = "Not reported";
</script>

<ReaderFrame title="Server" state={figures.state} onreload={figures.reload}>
  {#snippet children(server)}
    {@const facts = server.server}
    <section class="card" aria-labelledby="server-figures">
      <h2 id="server-figures">This server</h2>
      <dl>
        <div>
          <dt>Up time</dt>
          <dd>{facts.uptime_seconds === null ? NOT_REPORTED : duration(facts.uptime_seconds)}</dd>
        </div>
        <div>
          <dt>CPU</dt>
          <dd>{facts.cpu_percent === null ? NOT_REPORTED : `${facts.cpu_percent}%`}</dd>
        </div>
        <div>
          <dt>Memory</dt>
          <dd>{spaceWords(facts.memory)}</dd>
        </div>
        <div>
          <dt>Disk</dt>
          <dd>{spaceWords(facts.disk)}</dd>
        </div>
        <div>
          <dt>GPU</dt>
          <dd>
            {#if facts.gpu === null}
              {NOT_REPORTED}
            {:else}
              <span>{visible(facts.gpu.name)}</span>
              <span> · Usage: {facts.gpu.used_percent === null ? NOT_REPORTED : `${facts.gpu.used_percent}%`}</span>
              <span> · Memory: {spaceWords(facts.gpu.memory)}</span>
            {/if}
          </dd>
        </div>
      </dl>
    </section>

    <section class="card" aria-labelledby="server-apps">
      <h2 id="server-apps">Apps</h2>
      <ul>
        {#each server.apps.apps as app (app.id)}
          <li>
            <span>{visible(app.name)}</span>
            <StatusWord status={appStatus(app.state)} />
          </li>
        {:else}
          <li class="note">No apps are listed.</li>
        {/each}
      </ul>
    </section>
  {/snippet}
</ReaderFrame>

<style>
  .card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
  }
  /* One column of labels, so that the values line up. */
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: baseline;
    gap: var(--a) var(--c);
    margin: 0;
  }
  dl > div {
    display: contents;
  }
  dt {
    color: var(--secondary);
    font-size: var(--xs);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  ul {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
    overflow-wrap: anywhere;
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
