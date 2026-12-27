<!-- One role on the Team page: what it is told, and the owner's words for it. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { reasonOf } from "../chat/protocol";
  import { idsOf } from "../components/aria";
  import Button from "../components/Button.svelte";
  import { dropRepeat } from "../git/focus";
  import { drafts } from "./drafts.svelte";
  import { MAX_WORDS, PARTS, type Role, ROLES } from "./protocol";

  interface Props {
    role: Role;
    /** Called with the role as it is saved. */
    onsaved: (role: Role) => void;
  }

  let { role, onsaved }: Props = $props();

  const id = $props.id();
  const { name, does } = $derived(ROLES[role.role]);
  const saved = $derived(role.words ?? role.default_words);
  const text = $derived(drafts[role.role] ?? saved);
  const isChanged = $derived(text.trim() !== saved);
  const isTooLong = $derived(new TextEncoder().encode(text.trim()).length > MAX_WORDS);

  let isSaving = $state(false);
  let failed = $state("");
  let done = $state("");

  function typed(event: Event & { currentTarget: HTMLTextAreaElement }) {
    drafts[role.role] = event.currentTarget.value;
    done = "";
  }

  /** Empty words bring back Rook's. What was typed stays if saving fails. */
  async function save(words: string, said: string) {
    if (isSaving) return;
    isSaving = true;
    failed = "";
    done = "";
    try {
      onsaved(await invoke<Role>("team_set_words", { role: role.role, words }));
      delete drafts[role.role];
      done = said;
    } catch (error) {
      failed = reasonOf(error);
    }
    isSaving = false;
  }

  function saveTyped() {
    if (isChanged && !isTooLong) void save(text, "Saved.");
  }

  function useDefault() {
    if (role.words !== null) void save("", role.default_words ? "Rook's words are back." : "Your words are gone.");
  }
</script>

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section aria-labelledby="{id}-name" onkeydowncapture={dropRepeat} onclickcapture={dropRepeat}>
  <h2 id="{id}-name">{name}</h2>
  <p>{does}</p>
  {#if !role.is_running}
    <p class="note">Rook doesn't run this role yet. What you write here is kept for it.</p>
  {/if}

  <h3 id="{id}-gets">What it is told, in this order</h3>
  <ol aria-labelledby="{id}-gets">
    {#each role.gets as part (part)}
      <li>{PARTS[part]}</li>
    {/each}
  </ol>

  <label for="{id}-words">Your words for the {name.toLowerCase()}</label>
  <textarea
    id="{id}-words"
    value={text}
    rows="6"
    readonly={isSaving}
    placeholder={role.default_words ? undefined : "Nothing yet. For example: answer briefly, in plain words."}
    aria-invalid={isTooLong || undefined}
    aria-describedby={idsOf(isTooLong && `${id}-long`)}
    oninput={typed}></textarea>
  {#if isTooLong}
    <p id="{id}-long">These words are too long to save. A role takes at most {MAX_WORDS / 1024} KiB.</p>
  {/if}

  <div class="row">
    <Button form="primary" unavailable={isSaving || !isChanged || isTooLong} onclick={saveTyped}>Save</Button>
    <Button unavailable={isSaving || role.words === null} onclick={useDefault}>
      {role.default_words ? "Use Rook's words" : "Remove your words"}
    </Button>
  </div>
  <p role="status">{done}</p>
  {#if failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{failed}</p>
  {/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  h3,
  label,
  .note {
    font-size: var(--sm);
  }
  .note {
    color: var(--secondary);
  }
  ol {
    display: grid;
    gap: var(--a);
    padding-inline-start: var(--d);
  }
  textarea {
    max-height: var(--field-limit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
    resize: vertical;
  }
  textarea[readonly] {
    border-style: dotted;
    color: var(--secondary);
  }
  ::placeholder {
    color: var(--secondary);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
