<!--
  One piece of an answer. Every word is text: there is no HTML and no image is loaded. A link
  acts as a button that asks before anything opens. What is code or an address has the unseen
  characters written out.
-->
<script lang="ts">
  import CopyButton from "./CopyButton.svelte";
  import LinkQuestion from "./LinkQuestion.svelte";
  import { type Block, type Inline, isTooLong, parse, wordsOf } from "./markdown";
  import { codeToCopy, visible, visibleLine } from "./text";

  interface Props {
    source: string;
    /** Whether more may be added at its end. */
    isOpen: boolean;
    say: (words: string) => void;
  }

  let { source, isOpen, say }: Props = $props();

  /** The address of the link that was pressed, while its question is open. */
  let asked = $state<string | null>(null);

  /** A link is a span, so that the line goes on after it, which WebKit allows no button. */
  function pressed(event: KeyboardEvent, address: string) {
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    if (!event.repeat) asked = address;
  }

  // Each derived only passes a change on, so a piece that stays is not taken apart again.
  const own = $derived(source);
  const open = $derived(isOpen);
  const blocks = $derived<Block[]>(isTooLong(own) ? [{ type: "paragraph", children: [own] }] : parse(own, open));
</script>

<!-- On one line each, since the words keep their spaces and line breaks. -->
<!-- A link within a link's words is drawn as text: a button can't stand in a button. -->
{#snippet words(nodes: Inline[], isInLink = false)}{#each nodes as node}{#if typeof node === "string"}{node}{:else if node.type === "strong"}<strong>{@render words(node.children, isInLink)}</strong>{:else if node.type === "em"}<em>{@render words(node.children, isInLink)}</em>{:else if node.type === "code"}<code class="inline" dir="ltr">{visible(node.text)}</code>{:else if node.type === "link"}{#if isInLink}{@render link(node.children, node.address)}{:else}<span role="button" tabindex="0" class="link" onclick={() => (asked = node.address)} onkeydown={(event) => pressed(event, node.address)}>{@render link(node.children, node.address)}</span>{/if}{:else if node.type === "image"}<span class="image">Image, not loaded: <bdi>{node.alt}</bdi> (<bdi class="address" dir="ltr">{visibleLine(node.address)}</bdi>)</span>{/if}{/each}{/snippet}

{#snippet link(children: Inline[], address: string)}{#if wordsOf(children) !== address}<bdi class="label">{@render words(children, true)}</bdi>{" "}(<bdi class="address" dir="ltr">{visibleLine(address)}</bdi>){:else}<bdi class="address" dir="ltr">{visibleLine(address)}</bdi>{/if}{/snippet}

{#snippet list(items: Block[][])}
  {#each items as item}
    <li dir="auto">{@render draw(item)}</li>
  {/each}
{/snippet}

{#snippet draw(all: Block[])}
  {#each all as block}
    {#if block.type === "paragraph"}
      <p class="text" dir="auto">{@render words(block.children)}</p>
    {:else if block.type === "heading"}
      <!-- Under the page's own headings. -->
      <svelte:element this={block.level < 3 ? "h3" : "h4"} class="text" dir="auto">{@render words(block.children)}</svelte:element>
    {:else if block.type === "code"}
      <div class="code copyable">
        <div class="head">
          <!-- Always Rook's own word first, so a label can't pass for one of its boxes. -->
          <p class="note">Code{#if block.label}{" · "}<span dir="auto">{visible(block.label)}</span>{/if}</p>
          <CopyButton text={codeToCopy(block.text)} label="Copy the code" {say} />
        </div>
        <code dir="ltr">{visible(block.text)}</code>
      </div>
    {:else if block.type === "list"}
      {#if block.start === null}
        <ul>{@render list(block.items)}</ul>
      {:else}
        <ol start={block.start}>{@render list(block.items)}</ol>
      {/if}
    {:else if block.type === "quote"}
      <blockquote>{@render draw(block.blocks)}</blockquote>
    {:else if block.type === "table"}
      <!-- A wide table scrolls by itself, so it is focusable for the keyboard. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="table" role="group" aria-label="Table" tabindex="0">
        <table>
          <thead>
            <tr>
              {#each block.head as cell, column}
                <th class={block.align[column]} dir="auto">{@render words(cell)}</th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each block.rows as row}
              <tr>
                {#each row as cell, column}
                  <td class={block.align[column]} dir="auto">{@render words(cell)}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else}
      <hr />
    {/if}
  {/each}
{/snippet}

{@render draw(blocks)}

{#if asked !== null}
  <LinkQuestion address={asked} onanswer={() => (asked = null)} />
{/if}

<style>
  .text {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  /* Headings are a little heavier than the words, and no louder. */
  h3,
  h4 {
    margin: var(--a) 0 0;
    font-size: var(--base);
    font-weight: var(--strong-weight);
  }
  h3 {
    font-size: var(--lead);
    letter-spacing: var(--lead-tracking);
  }
  strong {
    font-weight: var(--strong-weight);
  }
  ul,
  ol {
    display: grid;
    gap: var(--a);
    min-width: 0;
    padding-inline-start: var(--f);
  }
  li > :global(* + *) {
    margin-top: var(--a);
  }
  /* Said here: inside the chat's own list the browser counts these as nested. */
  ul {
    list-style-type: disc;
  }
  li ul {
    list-style-type: circle;
  }
  blockquote {
    display: grid;
    gap: var(--b);
    min-width: 0;
    margin: 0;
    padding-inline-start: var(--c);
    border-inline-start: var(--outline);
    color: var(--secondary);
  }
  hr {
    width: 100%;
    margin: 0;
    border: 0;
    border-top: var(--line);
  }
  .inline {
    padding: 0 var(--a);
    border-radius: var(--a);
    background: var(--hover);
    font-size: var(--sm);
  }
  .address {
    color: var(--secondary);
    overflow-wrap: anywhere;
  }
  /* In the line, as words that can also be selected. */
  .link {
    display: inline;
    text-decoration: underline;
    overflow-wrap: anywhere;
    cursor: pointer;
    user-select: text;
  }
  .image {
    color: var(--secondary);
  }
  .code {
    min-width: 0;
    padding: var(--b) var(--c) var(--c);
    border: var(--line);
    border-radius: var(--r);
    background: var(--surface);
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  .code > code {
    display: block;
    font-size: var(--sm);
  }
  .table {
    max-width: 100%;
    overflow-x: auto;
  }
  table {
    border-collapse: collapse;
    font-size: var(--sm);
  }
  th,
  td {
    padding: var(--a) var(--c);
    border: var(--line);
    text-align: start;
    vertical-align: top;
  }
  /* Words and names are not broken to fit a narrow window: the table scrolls instead. */
  th,
  td,
  td .address {
    overflow-wrap: normal;
  }
  table code {
    overflow-wrap: normal;
    white-space: pre;
  }
  th {
    background: var(--surface);
    font-weight: var(--strong-weight);
  }
  .left {
    text-align: left;
  }
  .center {
    text-align: center;
  }
  .right {
    text-align: right;
  }
</style>
