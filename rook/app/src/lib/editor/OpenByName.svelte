<!--
  Ctrl+P on the editor's page: a box over the page that opens a file by parts of
  its name. Arrows choose, Enter opens, Escape closes.
-->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import { matches, type Name, namesOf } from "./match";
  import { listNames } from "./protocol";

  interface Props {
    session: number;
    /** The chosen file, or null if the box was closed without one. */
    onclose: (path: string | null) => void;
  }

  let { session, onclose }: Props = $props();

  /** The most rows drawn; typing more narrows the rest. */
  const SHOWN = 50;

  const id = $props.id();
  let dialog: HTMLDialogElement;
  let input: HTMLInputElement;
  let names = $state.raw<Name[] | null>(null);
  let problem = $state("");
  let isCut = $state(false);
  let query = $state("");
  let chosen = $state(0);

  const found = $derived(matches(names ?? [], query));
  const rows = $derived(found.slice(0, SHOWN));
  const said = $derived.by(() => {
    if (problem) return "";
    if (names === null) return "Listing the files…";
    if (found.length === 0) return "No file matches.";
    if (found.length > SHOWN) return `${found.length} files; the first ${SHOWN} are shown.`;
    return found.length === 1 ? "1 file." : `${found.length} files.`;
  });

  onMount(() => {
    dialog.showModal();
    input.focus();
    listNames(session).then(
      (listed) => {
        names = namesOf(listed.files);
        isCut = listed.cut;
      },
      (error) => (problem = reasonOf(error)),
    );
  });

  /** Closed first, so that the page can take the focus. */
  function close(path: string | null) {
    dialog.close();
    onclose(path);
  }

  async function move(step: number) {
    chosen = Math.max(0, Math.min(rows.length - 1, chosen + step));
    await tick();
    // Gone if Enter came before the list was drawn again.
    dialog?.querySelector("[aria-selected=true]")?.scrollIntoView?.({ block: "nearest" });
  }

  function pressed(event: KeyboardEvent) {
    // Ctrl+P again would otherwise ask the window to print.
    const isPrint = event.ctrlKey && event.key.toLowerCase() === "p";
    const isOurs = ["Escape", "Enter", "ArrowUp", "ArrowDown"].includes(event.key);
    if (event.isComposing || (!isOurs && !isPrint)) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") close(null);
    else if (event.key === "ArrowUp") void move(-1);
    else if (event.key === "ArrowDown") void move(1);
    else if (event.key === "Enter" && !event.repeat && rows[chosen]) close(rows[chosen]!);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  aria-label="Open a file by name"
  onkeydown={pressed}
  oncancel={(event) => {
    event.preventDefault();
    close(null);
  }}
>
  <input
    bind:this={input}
    bind:value={query}
    oninput={() => (chosen = 0)}
    type="text"
    role="combobox"
    aria-label="Parts of the file's name"
    aria-expanded="true"
    aria-controls="{id}-list"
    aria-activedescendant={rows[chosen] === undefined ? undefined : `${id}-${chosen}`}
    autocomplete="off"
    spellcheck="false"
    placeholder="Parts of a name"
  />
  {#if problem}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(problem)}</p>
  {/if}
  <p role="status">{said}</p>
  {#if isCut}
    <p><span aria-hidden="true">{"! "}</span>Not every file is listed: the project is too large, or a folder could not be read.</p>
  {/if}
  <ul id="{id}-list" role="listbox" aria-label="Files">
    {#each rows as path, at (path)}
      <!-- The keys come from the text box, which keeps the focus. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <li id="{id}-{at}" role="option" aria-selected={at === chosen} onclick={() => close(path)}>
        <bdi>{visible(path)}</bdi>
      </li>
    {/each}
  </ul>
</dialog>

<style>
  dialog {
    width: var(--page);
    max-width: 100%;
    max-height: var(--field-limit);
    margin-block: var(--bar-height) auto;
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
    color: inherit;
  }
  dialog[open] {
    display: flex;
    flex-direction: column;
    gap: var(--b);
  }
  dialog::backdrop {
    background: var(--veil);
  }
  input {
    flex: none;
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
  }
  p {
    color: var(--secondary);
    font-size: var(--xs);
  }
  ul {
    min-height: 0;
    overflow-y: auto;
    padding: 0;
    font-size: var(--sm);
    list-style: none;
  }
  li {
    padding: var(--a) var(--b);
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  li:hover {
    background: var(--hover);
  }
  li[aria-selected="true"] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
</style>
