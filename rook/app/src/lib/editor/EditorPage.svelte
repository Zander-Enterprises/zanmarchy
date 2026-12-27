<!--
  The editor beside a project's chat: the file tree and outline, the tabs, the
  file and a line about it. What is open is kept in Files, so it stays when the
  page goes.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import IconButton from "../components/IconButton.svelte";
  import Spinner from "../components/Spinner.svelte";
  import Icon from "../components/Icon.svelte";
  import { dropRepeat, hasNoFocus } from "../git/focus";
  import { type BesideChat, TO_CODE } from "../shell/location";
  import { onChatWrite } from "./chatWrites";
  import CodeEditor from "./CodeEditor.svelte";
  import Compare from "./Compare.svelte";
  import EditorIcon from "./EditorIcon.svelte";
  import EditorQuestions from "./EditorQuestions.svelte";
  import { filesOf, type Tab } from "./files.svelte";
  import FileTree from "./FileTree.svelte";
  import FindBar from "./FindBar.svelte";
  import { look } from "./look.svelte";
  import OpenByName from "./OpenByName.svelte";
  import Outline from "./Outline.svelte";
  import { itemAt, type Outline as Items, type OutlineItem } from "./outline";
  import PathBar from "./PathBar.svelte";
  import TabStrip from "./TabStrip.svelte";
  import { baseName } from "./tree";

  interface Props {
    session: number;
    /** The chat's project folder, kept apart from other folders of the chat. */
    folder: string;
    /** The project's name, as the sidebar has it. */
    project: string;
    /** Back to the chat page. */
    onback: () => void;
    /** The chat beside the code, which the shell holds. */
    chat?: BesideChat;
  }

  // The name has a default: on the way to another section the page can lose what it was given first.
  let { session, folder, project = "", onback, chat }: Props = $props();

  // Then the files that were shown stay, as nothing else tells what they are of.
  let known = untrack(() => filesOf(session, folder));
  const files = $derived.by(() => {
    if (session !== undefined && folder !== undefined) known = filesOf(session, folder);
    return known;
  });
  const id = $props.id();
  const panelId = `${id}-panel`;
  const tabIdBase = `${id}-tab`;
  const activeIndex = $derived(files.tabs.findIndex((one) => one.path === files.active));

  let page = $state<HTMLElement>();
  let tree = $state<ReturnType<typeof FileTree>>();
  let editor = $state<ReturnType<typeof CodeEditor>>();
  let finder = $state<ReturnType<typeof FindBar>>();
  let line = $state(1);
  let column = $state(1);
  let place = $state(0);
  /** The outline of the file that was read last. */
  let outlined = $state.raw<{ tab: Tab; outline: Items } | null>(null);
  /** What the file that was read last is coloured as. */
  let coloured = $state.raw<{ tab: Tab; name: string; problem?: string } | null>(null);
  /** The file that is searched in, while the search is open. */
  let searched = $state.raw<Tab | null>(null);
  /** The file whose editor takes the focus as soon as it is there. */
  let wanted = $state<string | null>(null);
  /** What had the focus when a file was asked for. */
  let focusAtOpen: Element | null = null;
  let comparison = $state.raw<{ tab: Tab; disk: string | null; diskVersion: number } | null>(null);
  let comparisonSeq = 0;
  let bar = $state<HTMLElement>();
  let isFinding = $state(false);
  /** What had the focus before the box for a name. */
  let beforeFinding: Element | null = null;

  const tab = $derived(files.tabs.find((one) => one.path === files.active));
  const language = $derived(coloured && coloured.tab === tab ? coloured : null);
  const isComparing = $derived(comparison !== null && comparison.tab === tab && tab.isChangedOnDisk);
  const isShowingText = $derived(tab !== undefined && tab.stamp !== null && !isComparing);
  const outline = $derived(isShowingText && outlined && outlined.tab === tab ? outlined.outline : null);
  const item = $derived(outline ? itemAt(outline.items, place) : undefined);

  const saveState = $derived.by(() => {
    if (!tab) return "";
    if (tab.stamp === null) return tab.problem ? "Not opened" : "Opening…";
    if (tab.isSaving) return "Saving…";
    if (tab.isChangedOnDisk) return "Changed on disk";
    return tab.isUnsaved ? "Unsaved" : "Saved";
  });
  /** For a screen reader, which sees no mark on a tab. */
  const news = $derived(tab ? `${visible(baseName(tab.path))}: ${saveState}` : "");

  /** Reads the tree and the open files again. Unsaved text stays, and is marked. */
  function readAgain() {
    void files.reload();
    void files.checkDisk();
  }

  onMount(() => onChatWrite(readAgain));

  onMount(() => {
    readAgain();
    // The button that led here is gone.
    void tick().then(() => {
      if (!hasNoFocus()) return;
      if (tab) wanted = tab.path;
      else tree?.focus();
    });
  });

  // Once the project is listed, if the focus still has no place.
  let hasListed = false;
  $effect(() => {
    if (hasListed || !files.peek("")?.entries.length) return;
    hasListed = true;
    void tick().then(() => {
      if (hasNoFocus() && !files.active) tree?.focus();
    });
  });

  // Another folder of the same chat shows its own files.
  let shownFiles = untrack(() => files);
  $effect(() => {
    if (files === shownFiles) return;
    shownFiles = files;
    hasListed = false;
    wanted = null;
    isFinding = false;
    comparisonSeq++;
    comparison = null;
    readAgain();
  });

  // Keep the comparison in step with the tab and the disk version.
  $effect(() => {
    const current = comparison;
    if (current === null) return;
    if (current.tab !== tab || !current.tab.isChangedOnDisk) {
      comparisonSeq++;
      comparison = null;
      return;
    }
    if (current.tab.diskVersion !== current.diskVersion) void compare(current.tab);
  });

  // A search belongs to the text it was opened on.
  $effect(() => {
    if (searched !== null && (searched !== tab || !isShowingText)) searched = null;
  });

  $effect(() => {
    if (wanted === null || !editor || tab?.path !== wanted || tab.stamp === null) return;
    const target = editor;
    wanted = null;
    void tick().then(() => {
      // A file that opened late must not take the focus from a chat the owner has gone to.
      if (chat?.hasFocus() && document.activeElement !== focusAtOpen) return;
      target.focus();
    });
  });

  function open(path: string) {
    wanted = path;
    focusAtOpen = document.activeElement;
    void files.open(path);
  }

  /** Puts the focus on the open file, or on the tree, if what had it has gone. */
  async function keepFocus() {
    await tick();
    if (!hasNoFocus()) return;
    if (editor) editor.focus();
    else tree?.focus();
  }

  function close(path: string) {
    files.close(path);
    void keepFocus();
  }

  /** Back from the chat beside: to the text, or to the tree where no text is shown. */
  function takeFocus() {
    if (editor && !isComparing) editor.focus();
    else tree?.focus();
  }

  onMount(() => {
    window.addEventListener(TO_CODE, takeFocus);
    return () => window.removeEventListener(TO_CODE, takeFocus);
  });

  async function save() {
    if (tab) await files.save(tab.path);
  }

  async function keepMine(path: string) {
    const answered = files.keepMine(path);
    await answered;
    await keepFocus();
  }

  async function takeDisk(path: string) {
    await files.takeDisk(path);
    await keepFocus();
  }

  async function compare(one: Tab) {
    const seq = ++comparisonSeq;
    const diskVersion = one.diskVersion;
    if (files.active !== one.path || !files.tabs.includes(one)) return;
    const disk = await files.diskText(one.path);
    if (seq !== comparisonSeq) return;
    if (files.active !== one.path || !files.tabs.includes(one) || !one.isChangedOnDisk) return;
    if (one.diskVersion !== diskVersion) {
      void compare(one);
      return;
    }
    comparison = { tab: one, disk, diskVersion };
  }

  async function endComparison() {
    comparisonSeq++;
    comparison = null;
    await tick();
    bar?.querySelector<HTMLElement>("button:last-of-type")?.focus();
  }

  function switchTab(step: number) {
    const at = files.tabs.findIndex((one) => one.path === files.active);
    const to = files.tabs[(at + step + files.tabs.length) % files.tabs.length];
    if (!to) return;
    files.show(to.path);
    wanted = to.path;
  }

  function findByName() {
    beforeFinding = document.activeElement;
    isFinding = true;
  }

  /** Opens the search in the open file, or goes back to it. */
  function searchInFile() {
    if (!tab || !isShowingText) return;
    if (searched === tab) finder?.focus();
    else searched = tab;
  }

  function endSearch() {
    searched = null;
    editor?.focus();
  }

  function jump(to: OutlineItem) {
    editor?.select(to.at);
    editor?.focus();
  }

  /** Opens the chosen file, or gives the focus back. */
  async function found(path: string | null) {
    isFinding = false;
    await tick();
    if (path !== null) return open(path);
    // The editor's text is in a shadow root, which only it can focus.
    if (beforeFinding?.shadowRoot) editor?.focus();
    else (beforeFinding as HTMLElement | null)?.focus();
    await keepFocus();
  }

  /** Ctrl+S from anywhere in the window; the other keys only from in here. */
  function shortcut(event: KeyboardEvent) {
    const isChord = event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
    if (!isChord || document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    const isInside = page !== undefined && event.composedPath().includes(page);
    if (key === "s") {
      event.preventDefault();
      if (!event.repeat) void save();
    } else if (key === "p" && !page?.closest("[inert]")) {
      // Also from the sidebar, but not while something lies over the page.
      event.preventDefault();
      if (!event.repeat) findByName();
    } else if (isInside && key === "f") {
      event.preventDefault();
      if (!event.repeat) searchInFile();
    } else if (isInside && key === "w" && files.active !== null) {
      event.preventDefault();
      if (!event.repeat) close(files.active);
    } else if (isInside && (key === "pageup" || key === "pagedown")) {
      event.preventDefault();
      switchTab(key === "pageup" ? -1 : 1);
    }
  }
</script>

<!-- Files are changed in other programs too. -->
<svelte:window onkeydown={shortcut} onfocus={() => files.checkDisk()} />

<div class="page" data-editor-theme={look.theme} bind:this={page}>
  <h1 class="sr-only">Files of {visible(project)}</h1>
  <p role="status" class="sr-only">{news}</p>

  <div class="head">
    <Button form="ghost" label="Back to chat" onclick={onback}><span aria-hidden="true">‹ Chat</span></Button>
    <button type="button" class="by-name" title={visible(project)} onclick={findByName}>
      <EditorIcon name="search" />
      <span class="sr-only">Open a file by name in</span>
      <span class="project">{visible(project)}</span>
      <kbd>Ctrl P</kbd>
    </button>
    {#if tab}
      <div class="save">
        <Button
          square
          label="Save"
          form={tab.isUnsaved ? "primary" : "ghost"}
          unavailable={!tab.isUnsaved || tab.isSaving}
          onclick={save}><EditorIcon name="save" /></Button
        >
      </div>
    {/if}
    {#if chat}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <span
        class="chat"
        onclickcapture={dropRepeat}
        onkeydowncapture={dropRepeat}
        title={chat.isOpen === undefined
          ? "Open the chat page: this window is too narrow to show it here"
          : "Chat beside the code (Ctrl+Shift+J)"}
        ><Button
          form="ghost"
          square
          label="Chat beside the code"
          expanded={chat.isOpen}
          onclick={chat.toggle}><Icon name="chat" /></Button
        ></span
      >
    {/if}
  </div>

  <div class="middle">
    <div class="side">
      <div class="explorer">
        <h2>Explorer</h2>
        <Button form="ghost" square label="Close all folders" onclick={() => files.closeFolders()}
          ><EditorIcon name="collapse" /></Button
        >
        <IconButton form="ghost" label="Reload the file list" icon="updates" onclick={() => files.reload()} />
      </div>
      <p class="root" title={visible(project)}>{visible(project)}</p>
      <FileTree bind:this={tree} {files} onopen={open} />
      {#if outline && outline.items.length > 0}
        <Outline {outline} onjump={jump} onleave={() => editor?.focus()} />
      {/if}
    </div>

    <div class="main">
      <div class="tabs">
        <TabStrip {files} onclose={close} {panelId} {tabIdBase} />
      </div>
      {#if tab}
        <PathBar path={tab.path} {item} onjump={jump} onsearch={isShowingText ? searchInFile : undefined} />
      {/if}
      {#if searched && searched === tab && editor}
        <FindBar bind:this={finder} {editor} text={searched.text} onclose={endSearch} />
      {/if}

      {#if tab?.isChangedOnDisk}
        <div class="bar" role="alert" bind:this={bar}>
          <p><span aria-hidden="true">{"! "}</span>This file changed on the disk.</p>
          <div class="answers">
            <Button onclick={() => keepMine(tab.path)}>Keep mine</Button>
            <Button onclick={() => takeDisk(tab.path)}>Take the disk's</Button>
            <Button onclick={() => compare(tab)}>Compare</Button>
          </div>
        </div>
      {/if}
      {#if tab?.problem && tab.stamp !== null}
        <p class="bar" role="alert"><span aria-hidden="true">{"! "}</span>{visible(tab.problem)}</p>
      {/if}

      <div
        class="body"
        id={panelId}
        role="tabpanel"
        aria-labelledby={tab ? `${tabIdBase}-${activeIndex}` : undefined}
      >
        {#if !tab}
          <div class="empty">
            <strong>No file open</strong>
            <p>Choose a file on the left. Arrows move in the tree, Enter opens, Ctrl+P finds a file by name, Ctrl+S saves.</p>
          </div>
        {:else if tab.stamp === null && tab.problem}
          <div class="alone">
            <ErrorPanel title="This file was not opened" reason={visible(tab.problem)}>
              <Button onclick={() => close(tab.path)}>Close the tab</Button>
            </ErrorPanel>
          </div>
        {:else if tab.stamp === null}
          <div class="alone"><Spinner>Opening {visible(baseName(tab.path))}…</Spinner></div>
        {:else}
          <!-- Hidden, not gone, while comparing: the editor keeps its place. -->
          <div class={["code", { away: isComparing }]}>
            <CodeEditor
              bind:this={editor}
              file={tab}
              text={tab.text}
              version={tab.version}
              path={tab.path}
              committed={{ session: files.session, path: tab.path }}
              label="Code of {visible(tab.path)}"
              onchange={(file, text) => files.edit((file as Tab).path, text)}
              onplace={(atLine, atColumn, at) => ([line, column, place] = [atLine, atColumn, at])}
              onlanguage={(next) => tab && (coloured = { tab, ...next })}
              onoutline={(next) => tab && (outlined = { tab, outline: next })}
            />
          </div>
          {#if isComparing && comparison}
            <Compare mine={tab.text} disk={comparison.disk} path={tab.path} onclose={endComparison} />
          {/if}
        {/if}
      </div>
    </div>
  </div>

  <div class="foot">
    {#if tab}
      <p class="state">{saveState}</p>
      {#if tab.stamp !== null}
        <p>Ln {line}, Col {column}</p>
        <p role="status">
          {#if language?.problem}
            <span aria-hidden="true">{"! "}</span>Plain text: {visible(language.problem)}
          {:else}
            {language?.name ?? "Plain text"}
          {/if}
        </p>
        <!-- Rook opens no other text. -->
        <p>UTF-8</p>
      {/if}
    {/if}
  </div>
</div>

<EditorQuestions {files} onanswered={keepFocus} />
{#if isFinding}
  <OpenByName session={files.session} onclose={found} />
{/if}

<style>
  .page {
    /* Text only for a screen reader, far down a list, would else make the window scroll. */
    position: relative;
    overflow: clip;
    container: editor / inline-size;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    color: var(--primary);
    background: var(--canvas);
  }
  /* As high as the bar over the other pages. */
  .head {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--b);
    height: var(--bar-height);
    padding-inline: var(--b);
    border-bottom: var(--line);
    white-space: nowrap;
  }
  .by-name {
    display: flex;
    flex: 0 1 var(--editor-search);
    align-items: center;
    gap: var(--b);
    min-width: 0;
    min-height: var(--editor-row);
    padding: var(--a) var(--b);
    border: var(--line);
    border-radius: var(--r);
    background: var(--editor-side);
    color: var(--secondary);
    font-size: var(--xs);
    cursor: pointer;
  }
  .by-name:hover {
    background: var(--hover);
  }
  .project {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  kbd {
    padding-inline: var(--a);
    border: var(--line);
    border-radius: var(--a);
    font: inherit;
    white-space: nowrap;
  }
  .save,
  .chat {
    flex: none;
    margin-left: auto;
  }
  .save + .chat {
    margin-left: 0;
  }
  .middle {
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .side {
    display: flex;
    flex: none;
    flex-direction: column;
    width: var(--editor-tree);
    min-height: 0;
    border-right: var(--line);
    background: var(--editor-side);
  }
  .explorer {
    display: flex;
    flex: none;
    align-items: center;
    height: var(--editor-tabs);
    padding-inline: var(--c) var(--a);
  }
  h2 {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-size: var(--xs);
    font-weight: var(--primary-weight);
    letter-spacing: normal;
    text-overflow: ellipsis;
  }
  .root {
    flex: none;
    overflow: hidden;
    padding: var(--a) var(--c) 0;
    font-size: var(--sm);
    font-weight: var(--primary-weight);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .tabs {
    display: flex;
    flex: none;
    height: var(--editor-tabs);
    border-bottom: var(--line);
    background: var(--editor-side);
  }
  .bar {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    max-height: var(--field-limit);
    padding: var(--a) var(--c);
    overflow-y: auto;
    border-bottom: var(--line);
    background: var(--surface);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .bar p {
    margin-right: auto;
  }
  /* Together on the message's line, or together below it. */
  .answers {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  .body {
    flex: 1;
    min-height: 0;
  }
  .code {
    height: 100%;
  }
  .away {
    display: none;
  }
  .alone {
    height: 100%;
    padding: var(--f);
    overflow: auto;
  }
  .empty {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: var(--b);
    height: 100%;
    padding: var(--f);
    color: var(--secondary);
    font-size: var(--sm);
    text-align: center;
  }
  .empty > strong {
    color: var(--primary);
    font-size: var(--lead);
    font-weight: var(--lead-weight);
  }
  .foot {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    column-gap: var(--d);
    min-height: var(--editor-status);
    padding-inline: var(--c);
    border-top: var(--line);
    color: var(--secondary);
    font-size: var(--xs);
    white-space: nowrap;
  }
  .state {
    margin-right: auto;
    color: var(--primary);
  }
</style>
