<!--
  The Drives screen: a summary line that is never better than the worst drive,
  then one card for each drive. Back up now is its one change to the server, after
  the owner's yes. Every rule is in docs/hub-api.md.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import { dropRepeat } from "../../git/focus";
  import Question from "../../git/Question.svelte";
  import ReaderFrame from "../ReaderFrame.svelte";
  import { Figures } from "../reading.svelte";
  import StatusWord from "../StatusWord.svelte";
  import type { BackedUp, BackupDrive, BackupQuestion, Drives } from "../protocol";
  import { BLOCKED, outcomeWords, UNCOUNTED, utcWords, type Outcome, type Uncounted } from "./backup";
  import { backupDetails, backupStatus, mainDetails, mainStatus, summaryOf, type Detail } from "./words";

  type Card = Extract<BackupQuestion, { kind: "question" }>;

  const id = $props.id();
  const figures = new Figures<Drives>("hub_drives");
  let isGone = false;
  onMount(() => {
    const stop = figures.start();
    return () => {
      isGone = true;
      stop();
    };
  });

  /** While it asks or sends, no other backup is started. */
  let running = $state<"" | "ask" | "send">("");
  /** The drive that is being asked about or sent a yes. */
  let runningDrive = $state("");
  let question = $state.raw<(Card & { drive: string; again?: Uncounted }) | null>(null);
  /** What the newest question or yes led to. */
  let told = $state.raw<{ drive: string; name: string; outcome: Outcome } | null>(null);
  /** The line under the heading, for when the drive has no card to say it in. */
  let awayLine = $state<HTMLElement>();
  let view = $state<HTMLElement>();

  /** The drive whose words these are: its card says them, while it is shown. */
  const wordsDrive = $derived(running ? runningDrive : (told?.drive ?? ""));
  const hasCard = $derived(
    figures.state.kind === "ready" && figures.state.data.backups.some((drive) => drive.id === wordsDrive),
  );
  const lineIn = (card: Element | null) => card?.querySelector<HTMLElement>("[role=status]");

  // A reading can turn the button off, or take the cards away. Focus does not go with it.
  $effect.pre(() => {
    void figures.state;
    const focused = document.activeElement;
    const card = focused?.closest("article");
    if (!(focused instanceof HTMLElement) || !card) return;
    void tick().then(() => {
      if (focused.isConnected && !focused.matches(":disabled")) return;
      // Never to another drive's button: to this card's words or heading, or with
      // the card gone to the words under the page's heading, else to Reload.
      const line = card.isConnected ? lineIn(card) : awayLine;
      if (line?.textContent) return line.focus();
      const reload = view?.querySelector<HTMLElement>("[role=alert] button");
      (card.isConnected ? card.querySelector("h2") : (reload ?? awayLine))?.focus();
    });
  });

  const noticeWords = $derived.by(() => {
    if (running === "ask") return "Asking the server…";
    if (running === "send") return "Sending your yes to the server…";
    if (told === null) return "";
    const drives = figures.state.kind === "ready" ? figures.state.data : null;
    return outcomeWords(told.outcome, visible(told.name), told.drive, drives);
  });

  /** Brings what was said into sight and reads the drives again, under the cards. */
  async function lookAgain() {
    figures.refresh();
    await tick();
    const line = hasCard ? lineIn(document.getElementById(`${id}-${wordsDrive}-ask`)?.closest("article") ?? null) : awayLine;
    line?.scrollIntoView?.({ block: "nearest" });
  }

  async function ask(drive: string, name: string, again?: Uncounted) {
    if (running) return;
    running = "ask";
    runningDrive = drive;
    if (!again) told = null;
    let outcome: Outcome;
    try {
      const reply = await invoke<BackupQuestion>("hub_ask_backup", { drive });
      running = "";
      if (reply.kind === "question") {
        question = { ...reply, drive, again };
        return;
      }
      outcome = reply;
    } catch (error) {
      running = "";
      outcome = { kind: "failed", reason: reasonOf(error) };
    }
    told = { drive, name, outcome };
    await lookAgain();
  }

  /** Back to the button that asked. */
  function focusAsker(drive: string) {
    document.getElementById(`${id}-${drive}-ask`)?.querySelector("button")?.focus();
  }

  async function answer(isConfirmed: boolean) {
    if (question === null) return;
    const { drive, name, token } = question;
    question = null;
    // After a yes too: a press by assistive technology leaves the dialog nothing to go back to.
    focusAsker(drive);
    if (!isConfirmed) return;
    running = "send";
    runningDrive = drive;
    let outcome: Outcome;
    try {
      outcome = await invoke<BackedUp>("hub_back_up", { drive, confirmation: token });
    } catch (error) {
      outcome = { kind: "failed", reason: reasonOf(error) };
    }
    running = "";
    told = { drive, name, outcome };
    // An uncounted yes gets a new question, which needs a new yes. Not once the
    // page is gone: asking would cancel a newer page's question.
    if (outcome.kind !== "too_late" && outcome.kind !== "not_counted") return lookAgain();
    if (!isGone) await ask(drive, name, outcome.kind);
  }
</script>

{#snippet details(rows: Detail[])}
  <dl>
    {#each rows as row (row.label)}
      <div>
        <dt>{row.label}</dt>
        <dd>{row.value}</dd>
      </div>
    {/each}
  </dl>
{/snippet}

{#snippet backUp(drive: BackupDrive)}
  <div id="{id}-{drive.id}-ask">
    <Button
      describedBy="{id}-{drive.id}"
      disabled={drive.backup_blocked !== null}
      unavailable={running !== ""}
      onclick={() => ask(drive.id, drive.name)}>Back up now</Button
    >
  </div>
  {#if drive.backup_blocked !== null}
    <p class="note">Back up now is off. {BLOCKED[drive.backup_blocked]}</p>
  {/if}
  <!-- There before its words, so that a screen reader is told of them. -->
  <p class="told" role="status" tabindex="-1">{wordsDrive === drive.id ? noticeWords : ""}</p>
{/snippet}

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div bind:this={view} onkeydowncapture={dropRepeat} onclickcapture={dropRepeat}>
  <ReaderFrame title="Drives" state={figures.state} onreload={figures.reload}>
    {#snippet notice()}
      <!-- Says it only while the drive has no card. -->
      <p class="told" role="status" tabindex="-1" bind:this={awayLine}>{hasCard ? "" : noticeWords}</p>
    {/snippet}
    {#snippet children(drives)}
      <p class="summary">{summaryOf(drives)}</p>
      <div class="drives">
        <article class="drive">
          <h2>{visible(drives.main.name)}</h2>
          <StatusWord status={mainStatus(drives.main)} />
          {@render details(mainDetails(drives.main))}
        </article>
        {#each drives.backups as drive (drive.id)}
          <article class="drive">
            <h2 id="{id}-{drive.id}" tabindex="-1">{visible(drive.name)}</h2>
            <StatusWord status={backupStatus(drive)} />
            {@render details(backupDetails(drive, drives.checked_at))}
            {@render backUp(drive)}
          </article>
        {:else}
          <p class="note">No backup drives are set up.</p>
        {/each}
      </div>
    {/snippet}
  </ReaderFrame>

  {#if question}
    <Question title="Back up to {visible(question.name)} now?" yes="Back up now" byEnter={false} onanswer={answer}>
      {#if question.again}<p>Nothing started: {UNCOUNTED[question.again]}. This is a new question.</p>{/if}
      <p>
        Your server starts copying to {visible(question.name)} now. Last good copy: {utcWords(question.last_good_at)}.
      </p>
      <p>The server waits one minute for your yes.</p>
    </Question>
  {/if}
</div>

<style>
  .summary {
    font-size: var(--lead);
    font-weight: var(--lead-weight);
    letter-spacing: var(--lead-tracking);
  }
  .told {
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  /* Takes no room while it says nothing. */
  .told:empty {
    position: absolute;
  }
  .drives {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  .drive {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
  }
  .drive h2 {
    overflow-wrap: anywhere;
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
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
