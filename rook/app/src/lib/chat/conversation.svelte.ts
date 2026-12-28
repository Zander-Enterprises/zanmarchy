// The open conversation: what the window shows of it, and what the owner can ask
// of it. It lives in the app, not in the view, so an answer goes on arriving
// while a section is open. How it catches up is in docs/rook-chat.md.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { SvelteMap } from "svelte/reactivity";
import {
  CHAT_EVENT,
  type Card,
  type ChangedFile,
  type ChatEvent,
  type ChatView,
  type Decision,
  type Folder,
  kindOf,
  type Message,
  type Mode,
  otherChatOf,
  type ReadFile,
  reasonOf,
  type Refused,
  type SessionView,
} from "./protocol";
import type { MemoryView } from "../memory/protocol";
import { visible } from "./text";
import { ANSWERING, ASKING, ended } from "./words";

/** Something the owner asked for that didn't happen. */
export interface Problem {
  /** The session it was asked for in. */
  session: number;
  /** What to say while that one is on the screen. */
  here: string;
  /** What to say while another one is. */
  elsewhere: string;
  why: string;
  /** The chat that stood in the way, if one did. */
  other?: number;
}

/** How long the end of a stopped answer may take to come, in milliseconds. */
const STOP_PATIENCE = 2000;

export class Conversation {
  /**
   * The sessions with a send or a retry whose answer isn't on the screen yet, and
   * that answer once the backend has replied.
   */
  #asked = new SvelteMap<number, number | null>();

  /** Null until a view has come. */
  session = $state<number | null>(null);
  /** The last event that is in what is shown. */
  seq = $state(0);
  folder = $state<Folder | null>(null);
  /** The oldest first. */
  messages = $state<Message[]>([]);
  /** The tool call the running answer waits for. */
  card = $state<Card | null>(null);
  /** Refused calls by answer. The backend forgets them when the answer ends. */
  refused = $state<Record<number, Refused[]>>({});
  /** The session of each answer in `refused`, so that they go with their chat. */
  #refusedIn = new Map<number, number>();
  /** Which calls ask first, as the backend has it. */
  mode = $state<Mode>("ask_always");
  canReadUnasked = $state(false);
  /** What was read without a card, by answer. */
  unasked = $state<Record<number, ReadFile[]>>({});
  /** The files written or tried after a yes, by answer. */
  changed = $state<Record<number, ChangedFile[]>>({});
  /** The model pinned to this chat (#60), from the store. */
  pinnedModel = $state<string | null>(null);
  /** The model chosen for every chat (#60), from the store. */
  chosenModel = $state<string | null>(null);
  /** Whether memory is on for all chats, and whether this one has it off (#211). */
  memoryOn = $state(false);
  memoryOff = $state(false);
  /** Whether what is sent next goes to the cloud model (#253). */
  cloud = $state(false);
  /** The chat whose mode or memory is being changed: nothing goes out before that is saved. */
  #changing = $state<number | null>(null);
  /** What is being done to the model, in words; empty when nothing is. */
  switching = $state("");

  opening = $state(true);
  /** Why the conversation could not be opened; empty if it could. */
  openProblem = $state("");
  problem = $state<Problem | null>(null);
  /** The problem in words that fit what is on the screen. */
  problemTitle = $derived(
    this.problem?.session === this.session ? this.problem?.here : this.problem?.elsewhere,
  );
  /** From a send or a retry until its answer is on the screen. */
  asking = $derived(this.session !== null && this.#asked.has(this.session));
  /** Counts the sends and retries, so the view can go to the newest message. */
  asks = $state(0);
  /** What a screen reader is told, in place of the streaming text. */
  news = $state("");

  last = $derived<Message | undefined>(this.messages[this.messages.length - 1]);
  /** The answer that is being written. Only the last message can be. */
  running = $derived(this.last?.state === "running" ? this.last : undefined);
  /** Whether the last question can be asked again, as the backend decides it. */
  isUnanswered = $derived(
    this.last !== undefined &&
      !this.running &&
      (this.last.role === "user" || this.last.state !== "complete"),
  );
  /** Whether a message or a retry can go out now. */
  isReady = $derived(
    this.session !== null &&
      !this.opening &&
      this.openProblem === "" &&
      !this.folder?.missing &&
      !this.running &&
      !this.asking &&
      this.#changing !== this.session &&
      this.switching === "",
  );

  #listening: Promise<UnlistenFn> | undefined;
  /** Goes up with each `open`, so a late reply to an older one is dropped. */
  #turn = 0;
  /** What arrived while a view was on its way. */
  #kept: ChatEvent[] = [];
  /** The session that was asked for last; null for the one used last. */
  #wanted = $state<number | null>(null);
  /**
   * The session the text box belongs to: the one on the screen, or the one that
   * didn't open. Null while it isn't known which one that will be.
   */
  place = $derived(this.session ?? this.#wanted);
  /** The answer a stop was sent for. */
  #stopping: number | null = null;
  /** Looks whether a stopped answer has ended here too. */
  #lookAgain: ReturnType<typeof setTimeout> | undefined;
  /** Called when a message found its folder missing. */
  #onmissing: () => void;

  constructor(onmissing: () => void = () => {}) {
    this.#onmissing = onmissing;
  }

  /**
   * Loads a session: by default the one that was asked for last, or the one used
   * last. Another session stays on the screen until the view has come.
   */
  async open(session: number | null = this.#wanted): Promise<void> {
    const turn = ++this.#turn;
    // A problem counts as seen once the owner leaves its session, which is now. It
    // isn't cleared when the other view has come: one that arises in between is new.
    if (session !== this.session) this.#forget(this.session);
    this.#wanted = session;
    this.opening = true;
    this.openProblem = "";
    // The view that comes now holds everything that arrived before this.
    this.#kept = [];
    try {
      // Listen first, so nothing is missed in between.
      await this.#listen();
      const view = await invoke<ChatView>("chat_open", { session });
      if (turn === this.#turn) this.#show(view);
    } catch (error) {
      if (turn !== this.#turn) return;
      this.#kept = [];
      // The session before isn't kept up to date any more, and it must not look
      // like the one that didn't open.
      if (session !== this.session) this.#clear();
      this.openProblem = reasonOf(error);
      this.opening = false;
    }
  }

  /**
   * Lets go of a deleted chat. One that is on the screen, or on its way there,
   * makes room for the one used last, as when none was chosen.
   */
  async drop(session: number): Promise<void> {
    this.#asked.delete(session);
    this.#forget(session);
    for (const [answer, of] of this.#refusedIn) {
      if (of !== session) continue;
      delete this.refused[answer];
      this.#refusedIn.delete(answer);
    }
    const wasWanted = this.#wanted === session;
    if (this.session === session) this.#clear();
    if (wasWanted) await this.open(null);
  }

  /** Takes over from a newer list how the open session's folder is. */
  see(list: readonly SessionView[]): void {
    const own = list.find((entry) => entry.session === this.session);
    if (own && !this.opening) this.folder = own.folder;
  }

  /** Stops listening, when the window's app goes away. */
  close(): void {
    this.#turn++;
    clearTimeout(this.#lookAgain);
    const report = (error: unknown) => console.error("the chat can't stop listening:", error);
    this.#listening?.then((stop) => stop()).catch(report);
    this.#listening = undefined;
  }

  /** Sends a message. True once the backend has it. */
  send(text: string): Promise<boolean> {
    return this.#ask(
      "chat_send",
      { text },
      "Your message was not sent. It is still in the box.",
      "A message in another session was not sent. It is still in the box there.",
    );
  }

  /** Asks the last question again. True once the backend has begun. */
  retry(): Promise<boolean> {
    return this.#ask(
      "chat_retry",
      {},
      "The question was not asked again.",
      "The question in another session was not asked again.",
    );
  }

  /** Ends the running answer. A second call for the same one does nothing. */
  async stop(): Promise<void> {
    const { session } = this;
    const answer = this.running?.id;
    if (session === null || answer === undefined || this.#stopping === answer) return;
    this.#stopping = answer;
    this.#forget(session);
    try {
      const hasStopped = await invoke<boolean>("chat_stop", { session, answer });
      // Its end is on the way, or never came here. Then look again, after which
      // Stop can be pressed again too.
      const look = async () => {
        if (this.#stopping === answer) this.#stopping = null;
        if (this.running?.id === answer && this.#wanted === session) await this.open();
      };
      if (!hasStopped) return await look();
      clearTimeout(this.#lookAgain);
      this.#lookAgain = setTimeout(() => void look(), STOP_PATIENCE);
    } catch (error) {
      if (this.#stopping === answer) this.#stopping = null;
      this.problem = {
        session,
        here: "The answer was not stopped.",
        elsewhere: "The answer in another session was not stopped.",
        why: reasonOf(error),
      };
    }
  }

  /**
   * Answers the card on the screen. The card goes when the backend says that it
   * has the answer; it takes one for each card.
   */
  async decide(decision: Decision): Promise<void> {
    const { session } = this;
    const answer = this.running?.id;
    const number = this.card?.number;
    if (session === null || answer === undefined || number === undefined) return;
    this.#forget(session);
    try {
      const isTaken = await invoke<boolean>("chat_decide", { session, answer, number, decision });
      // The card was gone by then, or its end never came here.
      if (!isTaken && this.#wanted === session) await this.open();
    } catch (error) {
      this.problem = {
        session,
        here: "Your answer to the card did not arrive, so nothing was allowed.",
        elsewhere: "Your answer to a card in another session did not arrive, so nothing was allowed.",
        why: reasonOf(error),
      };
    }
  }

  /** Sets which calls ask first in this chat, then shows what the backend holds. */
  setMode(mode: Mode): Promise<void> {
    return this.#changeChat("chat_set_mode", { mode });
  }

  /** Turns this chat's memory on or off (#211), then shows what the backend holds. */
  setMemory(on: boolean): Promise<void> {
    return this.#changeChat("chat_set_memory", { on });
  }

  /** Reads the switch for all chats again, after the Memory page. */
  async lookAtMemory(): Promise<void> {
    try {
      this.memoryOn = (await invoke<MemoryView>("memory_list")).on;
    } catch (error) {
      // The Memory page says why; what is shown stays until the chat is opened again.
      console.error("the chat can't read the memory switch:", error);
    }
  }

  /** Runs one command that changes the open chat, then loads the chat again. */
  async #changeChat(command: string, args: Record<string, unknown>): Promise<void> {
    const { session } = this;
    if (session === null) return;
    this.#forget(session);
    this.#changing = session;
    try {
      await invoke(command, { session, ...args });
    } catch (error) {
      this.problem = {
        session,
        here: "This chat was not changed.",
        elsewhere: "Another session was not changed.",
        why: reasonOf(error),
      };
    }
    if (this.#changing === session) this.#changing = null;
    if (this.#wanted === session) await this.open();
  }

  /** Saves `model` for every chat, then shows what the backend holds. */
  chooseModel(model: string): Promise<void> {
    return this.#changeModel(
      "chat_choose_model",
      model,
      "The model was not changed.",
      "A model in another session was not changed.",
    );
  }

  /** Pins `model` to this chat, or unpins it with null. */
  pinModel(model: string | null): Promise<void> {
    return this.#changeModel(
      "chat_pin_model",
      model,
      "This chat's pinned model was not changed.",
      "Another session's pinned model was not changed.",
    );
  }

  /** Runs one model command, then shows the session the backend holds. */
  async #changeModel(command: string, model: string | null, here: string, elsewhere: string): Promise<void> {
    const { session } = this;
    // One at a time, and none while this chat is answered. The backend refuses
    // it while another chat is.
    if (session === null || this.running || this.asking || this.switching !== "") return;
    // Until it is done, nothing is sent: it would go to the model before.
    this.switching = model === null ? "Unpinning the model…" : `Loading ${visible(model)}…`;
    this.#forget(session);
    try {
      await invoke(command, { session, model });
      if (this.#wanted === session) await this.open();
    } catch (error) {
      this.problem = { session, here, elsewhere, why: reasonOf(error) };
    } finally {
      this.switching = "";
    }
  }

  /** Takes away the problem if it is one of `session`. */
  #forget(session: number | null): void {
    if (this.problem?.session === session) this.problem = null;
  }

  /** Shows no session. */
  #clear(): void {
    this.session = null;
    this.seq = 0;
    this.folder = null;
    this.messages = [];
    this.card = null;
    this.mode = "ask_always";
    this.canReadUnasked = false;
    this.unasked = {};
    this.changed = {};
    this.pinnedModel = null;
    this.chosenModel = null;
    this.memoryOn = false;
    this.memoryOff = false;
    this.cloud = false;
  }

  #listen(): Promise<UnlistenFn> {
    if (!this.#listening) {
      const listening = listen<ChatEvent>(CHAT_EVENT, ({ payload }) => this.#receive(payload));
      this.#listening = listening;
      // Not kept, so that the next attempt to open listens again.
      listening.catch(() => {
        if (this.#listening === listening) this.#listening = undefined;
      });
    }
    return this.#listening;
  }

  /** `here` and `elsewhere` say what didn't happen, if it fails. */
  async #ask(command: string, args: { text?: string }, here: string, elsewhere: string): Promise<boolean> {
    const { session } = this;
    // Set before anything is awaited: a second click or Enter stops here.
    if (session === null || !this.isReady) return false;
    this.#asked.set(session, null);
    this.#forget(session);
    this.asks++;
    try {
      const answer = await invoke<number>(command, { session, ...args });
      this.#asked.set(session, answer);
    } catch (error) {
      // Deleted while this was on its way: there is nothing left to say.
      if (!this.#asked.delete(session)) return false;
      const kind = kindOf(error);
      // On the screen, and not being left.
      const isHere = () => this.session === session && this.#wanted === session;
      // The folder may lead somewhere else now, which its own notice says then.
      if (kind === "refused" && isHere()) await this.open();
      if (kind === "folder_missing") {
        if (isHere() && this.folder) this.folder.missing = true;
        this.#onmissing();
      }
      // That notice stays until the folder is back or the session is relinked.
      if (!isHere() || !this.folder?.missing) {
        this.problem = { session, here, elsewhere, why: reasonOf(error), other: otherChatOf(error) };
      }
      return false;
    }
    // Another session is on the screen: a view of this one will have the answer.
    if (this.session !== session) this.#asked.delete(session);
    this.#settle();
    return true;
  }

  /** The reply to a send and the event about it come in either order. */
  #settle(): void {
    if (this.session === null) return;
    const begun = this.#asked.get(this.session);
    if (this.messages.some((message) => message.id === begun)) this.#asked.delete(this.session);
  }

  #show(view: ChatView): void {
    const before = this.running?.id;
    if (view.session !== this.session) {
      // The events about these answers come while another session is shown.
      for (const [session, answer] of this.#asked) if (answer !== null) this.#asked.delete(session);
    }
    this.#wanted = view.session;
    this.session = view.session;
    this.seq = view.seq;
    this.folder = view.folder;
    this.messages = view.messages;
    this.card = view.card;
    this.mode = view.mode;
    this.canReadUnasked = view.can_read_unasked;
    this.unasked = view.unasked;
    this.changed = view.changed;
    this.pinnedModel = view.pinned_model;
    this.chosenModel = view.chosen_model;
    this.memoryOn = view.memory_on;
    this.memoryOff = view.memory_off;
    this.cloud = view.cloud ?? false;
    this.opening = false;
    if (this.running) {
      this.#keepRefused(this.running.id, view.refused);
      const doing = this.card ? ASKING : ANSWERING;
      // What stands under a running answer, such as that its model is slow.
      this.news = [this.running.problem, doing].filter(Boolean).join(" ");
    } else if (before !== undefined) {
      const answer = this.messages.find((message) => message.id === before);
      this.news = answer ? ended(answer.state) : "";
    }
    this.#settle();

    const kept = this.#kept;
    this.#kept = [];
    for (const event of kept) this.#receive(event);
  }

  /** Keeps the refused calls of an answer in the session on the screen. */
  #keepRefused(answer: number, calls: Refused[]): void {
    if (this.session === null) return;
    this.refused[answer] = calls;
    this.#refusedIn.set(answer, this.session);
  }

  #receive(event: ChatEvent): void {
    if (this.opening) {
      this.#kept.push(event);
      return;
    }
    // After a failed open nothing fits any more; the next one brings it all.
    if (this.openProblem !== "" || event.session !== this.session || event.seq <= this.seq) return;
    if (event.seq !== this.seq + 1) {
      void this.open();
      return;
    }
    this.seq = event.seq;
    this.#apply(event);
  }

  /** Puts a changed file in its answer's list, in place of what it has of it. */
  #list(answer: number, file: ChangedFile): void {
    const others = (this.changed[answer] ?? []).filter((listed) => listed.id !== file.id);
    this.changed[answer] = [...others, file].sort((one, other) => one.id - other.id);
  }

  #apply(event: ChatEvent): void {
    if (event.type === "started") {
      if (event.question) this.messages.push(event.question);
      this.messages.push(event.answer);
      this.card = null;
      this.news = ANSWERING;
      this.#settle();
      return;
    }
    // These three can be about an answer that has ended.
    if (event.type === "notes") {
      const noted = this.messages.find((message) => message.id === event.answer);
      if (noted) noted.notes = event.notes;
      return;
    }
    if (event.type === "changed") {
      this.#list(event.answer, event.file);
      return;
    }
    if (event.type === "told") {
      const told = this.messages.find((message) => message.id === event.answer);
      if (told) told.problem = event.problem;
      return;
    }
    const answer = this.running;
    if (answer?.id !== event.answer) return;
    switch (event.type) {
      case "text":
        answer.text += event.text;
        break;
      case "refused":
        this.#keepRefused(answer.id, [...(this.refused[answer.id] ?? []), event.call]);
        break;
      case "ask":
        this.card = event.card;
        this.news = ASKING;
        break;
      case "unasked":
        this.unasked[answer.id] = [...(this.unasked[answer.id] ?? []), ...event.files];
        break;
      case "answered":
        this.card = null;
        this.news = ANSWERING;
        break;
      case "thinking":
        answer.thinking_since_ms = event.since_ms ?? undefined;
        break;
      case "slow":
        answer.problem = event.warning;
        this.news = `${event.warning} ${ANSWERING}`;
        break;
      case "ended":
        answer.state = event.state;
        answer.engine = event.engine;
        answer.model = event.model;
        answer.problem = event.problem;
        this.card = null;
        this.news = ended(event.state);
        break;
    }
  }
}
