// The open conversation: what the window shows of it, and what the owner can ask
// of it. It lives in the app, not in the view, so an answer goes on arriving
// while a section is open. How it catches up is in docs/rook-chat.md.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  CHAT_EVENT,
  type Card,
  type ChatEvent,
  type ChatView,
  type Folder,
  kindOf,
  type Message,
  reasonOf,
  type Refused,
} from "./protocol";
import { ANSWERING, ASKING, ended } from "./words";

/** Something the owner asked for that didn't happen. */
export interface Problem {
  what: string;
  why: string;
}

export class Conversation {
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

  opening = $state(true);
  /** Why the conversation could not be opened; empty if it could. */
  openProblem = $state("");
  problem = $state<Problem | null>(null);
  /** From a send or a retry until its answer is on the screen. */
  asking = $state(false);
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
      !this.asking,
  );

  #listening: Promise<UnlistenFn> | undefined;
  /** Goes up with each `open`, so a late reply to an older one is dropped. */
  #turn = 0;
  /** What arrived while a view was on its way. */
  #kept: ChatEvent[] = [];
  /** The answer a send or retry began, until it is on the screen. */
  #begun: number | null = null;
  /** The answer a stop was sent for. */
  #stopping: number | null = null;

  /** Loads a session: by default this one, or the one used last. */
  async open(session: number | null = this.session): Promise<void> {
    const turn = ++this.#turn;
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
      this.openProblem = reasonOf(error);
      this.opening = false;
    }
  }

  /** Stops listening, when the window's app goes away. */
  close(): void {
    this.#turn++;
    const report = (error: unknown) => console.error("the chat can't stop listening:", error);
    this.#listening?.then((stop) => stop()).catch(report);
    this.#listening = undefined;
  }

  /** Sends a message. True once the backend has it. */
  send(text: string): Promise<boolean> {
    return this.#ask("chat_send", { text }, "Your message was not sent. It is still in the box.");
  }

  /** Asks the last question again. True once the backend has begun. */
  retry(): Promise<boolean> {
    return this.#ask("chat_retry", {}, "The question was not asked again.");
  }

  /** Ends the running answer. A second call for the same one does nothing. */
  async stop(): Promise<void> {
    const answer = this.running?.id;
    if (answer === undefined || this.#stopping === answer) return;
    this.#stopping = answer;
    this.problem = null;
    try {
      const hasStopped = await invoke<boolean>("chat_stop", { session: this.session, answer });
      // It had ended before, but its end never came here: look again.
      if (!hasStopped && this.running?.id === answer) await this.open();
    } catch (error) {
      this.#stopping = null;
      this.problem = { what: "The answer was not stopped.", why: reasonOf(error) };
    }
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

  async #ask(command: string, args: { text?: string }, failed: string): Promise<boolean> {
    // Set before anything is awaited: a second click or Enter stops here.
    if (!this.isReady) return false;
    this.asking = true;
    this.problem = null;
    this.asks++;
    try {
      this.#begun = await invoke<number>(command, { session: this.session, ...args });
    } catch (error) {
      this.asking = false;
      // The folder's own notice says it, and stays until the folder is back.
      if (kindOf(error) === "folder_missing" && this.folder) this.folder.missing = true;
      else this.problem = { what: failed, why: reasonOf(error) };
      return false;
    }
    this.#settle();
    return true;
  }

  /** The reply to a send and the event about it come in either order. */
  #settle(): void {
    if (this.#begun === null || !this.messages.some((message) => message.id === this.#begun)) return;
    this.#begun = null;
    this.asking = false;
  }

  #show(view: ChatView): void {
    const before = this.running?.id;
    if (view.session !== this.session) {
      this.refused = {};
      this.problem = null;
    }
    this.session = view.session;
    this.seq = view.seq;
    this.folder = view.folder;
    this.messages = view.messages;
    this.card = view.card;
    this.opening = false;
    if (this.running) {
      this.refused[this.running.id] = view.refused;
      this.news = this.card ? ASKING : ANSWERING;
    } else if (before !== undefined) {
      const answer = this.messages.find((message) => message.id === before);
      this.news = answer ? ended(answer.state) : "";
    }
    this.#settle();

    const kept = this.#kept;
    this.#kept = [];
    for (const event of kept) this.#receive(event);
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

  #apply(event: ChatEvent): void {
    if (event.type === "started") {
      if (event.question) this.messages.push(event.question);
      this.messages.push(event.answer);
      this.card = null;
      this.news = ANSWERING;
      this.#settle();
      return;
    }
    const answer = this.running;
    if (answer?.id !== event.answer) return;
    switch (event.type) {
      case "text":
        answer.text += event.text;
        break;
      case "refused":
        this.refused[answer.id] = [...(this.refused[answer.id] ?? []), event.call];
        break;
      case "ask":
        this.card = event.card;
        this.news = ASKING;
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
