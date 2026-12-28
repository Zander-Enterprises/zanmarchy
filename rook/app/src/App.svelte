<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, setContext, tick, untrack } from "svelte";
  import { receiveAsks } from "./ask";
  import { receiveClicks } from "./clicked";
  import ApprovalCard from "./lib/approvals/ApprovalCard.svelte";
  import ChatView from "./lib/chat/ChatView.svelte";
  import { Conversation } from "./lib/chat/conversation.svelte";
  import { Drafts } from "./lib/chat/drafts.svelte";
  import { chatKey } from "./lib/chat/keys";
  import ModeControl from "./lib/chat/ModeControl.svelte";
  import NotesControl from "./lib/chat/NotesControl.svelte";
  import ModelPicker from "./lib/chat/ModelPicker.svelte";
  import SendControls from "./lib/chat/SendControls.svelte";
  import SendNotice from "./lib/chat/SendNotice.svelte";
  import { reasonOf, type SessionView } from "./lib/chat/protocol";
  import { visible } from "./lib/chat/text";
  import { ASKED, CLOUD_STANDING, hintFor, opened } from "./lib/chat/words";
  import { filesOf, forgetFiles, setFolder, unsavedOf } from "./lib/editor/files.svelte";
  import { chatHolding, OPEN_FROM_GIT, type OpenFromGit } from "./lib/editor/fromGit";
  import { chatOfRepository, GIT_CHAT, openOn, repositoryOfChat, type ChatOfRepository } from "./lib/git/frame/chats";
  import ClosingQuestion from "./lib/git/sync/ClosingQuestion.svelte";
  import { folderLabel, type Location } from "./lib/shell/location";
  import Shell from "./lib/shell/Shell.svelte";
  import ChatSearch from "./lib/sidebar/ChatSearch.svelte";
  import NewSession from "./lib/sidebar/NewSession.svelte";
  import SessionList from "./lib/sidebar/SessionList.svelte";
  import { Sessions, titleOf } from "./lib/sidebar/sessions.svelte";

  const version = invoke<string>("app_version");
  const conversation = new Conversation(() => void all.refresh());
  const drafts = new Drafts(() => conversation.place);
  const all: Sessions = new Sessions(
    (list) => conversation.see(list),
    () => drafts.sessions(),
  );
  let location = $state<Location>({ kind: "session" });
  let shell = $state<ReturnType<typeof Shell>>();
  let newSession = $state<ReturnType<typeof NewSession>>();
  let list = $state<ReturnType<typeof SessionList>>();

  const entry = $derived(all.find(conversation.session));
  const title = $derived.by(() => {
    if (entry && entry.title !== "") return titleOf(entry);
    return conversation.messages.length > 0 ? "Conversation" : "New session";
  });

  const toTextBox = () => shell?.focusComposer();

  /** Why no chat was started in a folder from the system's folder chooser. */
  let folderProblem = $state("");

  /** The system's folder chooser is open, for the folder under the composer. */
  let isChoosing = false;

  /** The folder under the composer was pressed: another folder is another chat. */
  async function chooseFolder() {
    // A second press while the chooser is open would start a second chat.
    if (isChoosing) return;
    isChoosing = true;
    folderProblem = "";
    try {
      const session = await all.startChosen();
      if (session !== null) await startSession(session);
    } catch (error) {
      folderProblem = reasonOf(error);
    } finally {
      isChoosing = false;
    }
  }

  /** A chat that is not on the screen and waits at a card. */
  const asking = $derived(
    all.list.find((other) => other.doing === "asking" && other.session !== conversation.session),
  );

  async function openAsking(session: number) {
    await openSession(session);
    await tick();
    toTextBox();
  }

  /** After a chat was chosen in the dialog, which is closed by now. */
  async function afterChoice(session: number, forEditor: boolean) {
    await tick();
    // Not if the owner has gone elsewhere meanwhile.
    if (location.kind !== "session" || conversation.session !== session) return;
    if (forEditor && filesPlace?.session === session) openFiles();
    else toTextBox();
  }

  /** The chat on the screen, if it works in a project folder that is there. */
  const filesPlace = $derived(
    conversation.folder?.kind === "project" &&
      !conversation.folder.missing &&
      !conversation.opening &&
      conversation.session !== null
      ? { session: conversation.session, folder: conversation.folder.path }
      : null,
  );

  // Before the page changes, so that another folder's files can't save.
  $effect.pre(() => {
    if (filesPlace !== null) setFolder(filesPlace.session, filesPlace.folder);
  });

  function openFiles() {
    if (filesPlace === null) return;
    location = { kind: "files", session: filesPlace.session };
  }

  setContext<OpenFromGit>(OPEN_FROM_GIT, (file) => {
    const chat = chatHolding(all.list, file);
    return chat && (() => void openInFiles(chat.session, chat.path));
  });

  /** Shows the chat, then its files with this one open. */
  async function openInFiles(session: number, path: string) {
    await openSession(session);
    await tick();
    // Not if the owner has gone elsewhere, or the chat's folder turned out gone.
    if (location.kind !== "session" || filesPlace?.session !== session) return;
    void filesOf(session, filesPlace.folder).open(path);
    openFiles();
  }

  /** Why the chat's repository could not be shown, and for which chat. */
  let gitProblem = $state.raw<{ session: number; why: string } | null>(null);

  /** The Git page on the chat's repository, or for a Home chat on none. */
  async function openGit() {
    const { session, folder } = conversation;
    if (session === null || !folder) return;
    gitProblem = null;
    let repository: string | null = null;
    try {
      if (folder.kind === "project") repository = await repositoryOfChat(session);
    } catch (error) {
      gitProblem = { session, why: reasonOf(error) };
      return;
    }
    // Not if the owner has gone elsewhere meanwhile.
    if (conversation.session !== session || location.kind !== "session") return;
    openOn(repository);
    location = { kind: "section", id: "git" };
    await tick();
    shell?.focusSection();
  }

  // By the same ways as the sidebar, so unsent text stays with its chat.
  setContext<ChatOfRepository>(GIT_CHAT, async (repository) => {
    const from = location;
    const { session, isNew } = await chatOfRepository(repository, (folder) => all.start(folder));
    if (location !== from) return;
    await (isNew ? startSession(session) : openSession(session));
    await tick();
    toTextBox();
  });

  async function backToChat() {
    location = { kind: "session" };
    await tick();
    toTextBox();
  }

  // Files are always those of the chat on the screen, which a delete can change.
  $effect.pre(() => {
    if (location.kind === "files" && location.session !== conversation.session) location = { kind: "session" };
  });

  // On another page this moves nothing: Chat in the sidebar is marked and the text is said.
  onMount(() =>
    receiveAsks((texts) => {
      drafts.add(texts);
      conversation.news = ASKED;
    }),
  );

  onMount(() => receiveClicks(openClicked));

  /** A clicked notification: as a click on the chat in the list, unless a question is open. */
  async function openClicked(session: number) {
    if (asksSomething()) return;
    // So that Enter presses nothing that had the focus, such as a card's Allow.
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && !canEdit(focused)) focused.blur();
    await openSession(session);
  }

  onMount(() => {
    void conversation.open();
    return () => conversation.close();
  });

  onMount(() => all.follow());
  $effect.pre(() => {
    void conversation.place;
    untrack(() => drafts.arrive());
  });
  // Also for the session that the first start makes, which no event tells of.
  $effect.pre(() => {
    void conversation.session;
    untrack(() => void all.refresh());
  });

  /** An open question, which keeps the keys. The chats' own panel is no such thing. */
  const asksSomething = () => document.querySelector("dialog[open]") !== null;

  function pressEnter() {
    if (!drafts.hasAsked) void send();
  }

  /** Only the owner's Enter or Send comes here. The box keeps what isn't sent. */
  async function send() {
    const { session } = conversation;
    const { text } = drafts;
    if (session === null || text.trim() === "" || !conversation.isReady) return;
    if (drafts.isHeld()) return;
    drafts.see();
    if (await conversation.send(text)) drafts.sent(session, text);
  }

  /** Shows a session. The unsent text of the one before stays with that one. */
  async function openSession(session: number) {
    const choice = shell?.closeSessions();
    location = { kind: "session" };
    const isThere = session === conversation.session && !conversation.opening && conversation.openProblem === "";
    if (!isThere) {
      await conversation.open(session);
      if (conversation.session === session) conversation.news = opened(title, conversation);
    }
    if (choice) await afterChoice(session, choice.forEditor);
  }

  async function startSession(session: number) {
    // Closed first, so that only what the owner does from here on moves the focus.
    const choice = shell?.closeSessions();
    // By then the panel has given the focus back, which is no move of the owner's.
    await tick();
    const before = document.activeElement;
    // An unused one that was taken again is in the list already, further down.
    void all.refresh();
    // The one on the screen, taken again, is new to the backend, which may have
    // taken its mode back. So it is loaded once more.
    if (session === conversation.session) {
      location = { kind: "session" };
      await conversation.open(session);
    } else {
      await openSession(session);
    }
    // Not before: until then the box belongs to the session before. The owner may
    // have moved the focus since; the button that had it may be gone.
    const now = document.activeElement;
    if (now !== before && now !== document.body) return;
    if (choice) await afterChoice(session, choice.forEditor);
    else toTextBox();
  }

  /** As `startSession`, with the owner's words for it in its box, not sent. */
  function startWith(session: number, words: string) {
    // Before it is shown, so that the pause on new text holds Send.
    if (words) drafts.give(session, words);
    void startSession(session);
  }

  /** Nothing of a deleted chat stays in the window. */
  async function deleted(entry: SessionView) {
    const wasOpen = conversation.place === entry.session;
    drafts.drop(entry.session);
    forgetFiles(entry.session);
    await conversation.drop(entry.session);
    await all.refresh();
    const said = `Deleted the chat ${titleOf(entry)}.`;
    conversation.news = wasOpen && conversation.session !== null ? `${said} ${opened(title, conversation)}` : said;
  }

  function relinked(session: number) {
    void all.refresh();
    if (conversation.session === session) void conversation.open();
  }

  /** Shows the chat beside the open one in the list, as a click on it would. */
  async function openBeside(step: 1 | -1) {
    // Not while one is on its way: the place in the list is not yet the new one.
    if (conversation.opening) return;
    const session = list?.beside(conversation.place, step);
    if (session === undefined) return;
    // A click in the list takes the focus out of the card. The key does so too, or a Space
    // pressed while the chat is loaded would answer the card that was left.
    if (document.querySelector("[aria-label=Approvals]")?.contains(document.activeElement)) toTextBox();
    await openSession(session);
    await tick();
    // What had the focus may have gone with the page before.
    if (document.activeElement === document.body) toTextBox();
  }

  function chatKeys(event: KeyboardEvent) {
    const key = chatKey(event);
    // An open question keeps the keys. At a card only
    // Stop is off, as it would end what the card asks about; the others leave it waiting.
    if (key === null || asksSomething()) return;
    if (key === "stop" && conversation.card !== null) return;
    event.preventDefault();
    if (event.repeat) return;
    if (key === "sessions" || key === "new") shell?.showSessions();
    if (key === "sessions") return;
    if (key === "new") newSession?.choose();
    else if (key === "stop") void conversation.stop();
    else void openBeside(key === "next" ? 1 : -1);
  }

  function canEdit(node: EventTarget): boolean {
    if (!(node instanceof HTMLElement)) return false;
    if (node.isContentEditable) return true;
    const editable = node.getAttribute("contenteditable");
    if (editable !== null && editable.toLowerCase() !== "false") return true;
    if (node instanceof HTMLTextAreaElement) return !node.readOnly && !node.disabled;
    if (node instanceof HTMLInputElement) {
      const type = node.type.toLowerCase();
      const notText = ["button", "checkbox", "color", "file", "hidden", "image", "radio", "range", "reset", "submit"];
      return !node.readOnly && !node.disabled && !notText.includes(type);
    }
    return false;
  }

  /** Reload would drop unsaved text, so the menu is kept to editable text or a selection. */
  function contextMenu(event: MouseEvent) {
    if ((window.getSelection()?.toString() ?? "") !== "") return;
    if (event.composedPath().some(canEdit)) return;
    event.preventDefault();
  }
</script>

<!-- Folders are moved in other programs, so look again when the owner is back. -->
<!-- Captured, so that no control can keep a key from them. -->
<svelte:window onfocus={() => all.refresh()} oncontextmenu={contextMenu} onkeydowncapture={chatKeys} />

<Shell
  bind:this={shell}
  bind:draft={() => drafts.text, (text) => (drafts.text = text)}
  bind:location
  answering={conversation.running !== undefined || all.list.some((other) => other.doing === "answering")}
  waiting={conversation.card !== null}
  waitingElsewhere={asking && { title: titleOf(asking), open: () => void openAsking(asking.session) }}
  drafted={drafts.sessions().some((session) => drafts.has(session))}
  heading={title === "New session" ? "" : title}
  onnoeditor={() => shell?.showSessions(true)}
  onfolder={chooseFolder}
  news={conversation.news}
  folder={conversation.folder}
  sessionTitle={title}
  composerHint={hintFor(conversation, drafts.hasAsked, drafts.held)}
  composerStanding={conversation.cloud ? CLOUD_STANDING : undefined}
  onsend={pressEnter}
  onfiles={filesPlace === null ? undefined : openFiles}
  filesUnsaved={filesPlace !== null && unsavedOf(filesPlace.session)}
  ongit={conversation.folder && !conversation.opening ? openGit : undefined}
  gitProblem={gitProblem?.session === conversation.session ? gitProblem.why : ""}
  filesGiven={location.kind === "files"
    ? {
        session: location.session,
        folder: conversation.folder?.path ?? "",
        project: conversation.folder ? folderLabel(conversation.folder) : "",
        onback: backToChat,
      }
    : undefined}
>
  {#snippet sessions()}
    <NewSession bind:this={newSession} sessions={all} onstart={startWith} />
    <ChatSearch sessions={all} open={conversation.session} onopen={openSession}>
      <SessionList
        bind:this={list}
        sessions={all}
        open={conversation.session}
        hasDraft={(id) => drafts.has(id)}
        onopen={openSession}
        onstart={startSession}
        onasking={(session) => drafts.asking(session)}
        ondeleted={deleted}
      />
    </ChatSearch>
  {/snippet}
  {#snippet chat(place)}
    <ChatView {conversation} {place} {toTextBox} />
  {/snippet}
  {#snippet approvals(place)}
    <ApprovalCard {conversation} {place} {toTextBox} />
  {/snippet}
  {#snippet composerNotice()}
    <SendNotice {conversation} sessions={all} onrelink={relinked} onopen={openSession} {toTextBox} />
  {/snippet}
  {#snippet composerTools()}
    <ModeControl {conversation} {toTextBox} />
    <NotesControl {conversation} {toTextBox} />
  {/snippet}
  {#snippet composerActions(place)}
    <ModelPicker {conversation} />
    <SendControls {conversation} {place} draft={drafts.text} {send} {toTextBox} />
  {/snippet}
  {#snippet status()}
    {#if folderProblem}
      <p class="failed" role="alert">
        <span aria-hidden="true">{"! "}</span>No chat was started there: {visible(folderProblem)}
      </p>
    {/if}
    {#await version then number}
      <p>Rook version {number}</p>
    {:catch error}
      <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>Rook's backend did not answer: {error}</p>
    {/await}
  {/snippet}
</Shell>
<!-- Here, because a push goes on when the Git page is left. -->
<ClosingQuestion />

<style>
  .failed {
    color: var(--primary);
    font-weight: var(--strong-weight);
  }
</style>
