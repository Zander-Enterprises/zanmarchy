// The unsent text of each session. It stays with the session it was typed in, so
// going to another one neither loses it nor puts it where Send would send it to
// the wrong one. Nothing is saved: closing or reloading the window loses it.
import { SvelteMap } from "svelte/reactivity";
import { addToDraft } from "../../ask";
import { withoutSent } from "./text";

interface Draft {
  text: string;
  /**
   * Text from `rook --ask` is in it, and the owner has not pressed Send or emptied
   * the box since. Any program can put text there, also right before an Enter, so
   * until then Enter doesn't send.
   */
  hasAsked: boolean;
}

const NONE: Draft = { text: "", hasAsked: false };

/**
 * How long nothing is sent after text came into the box that the owner may not
 * have seen, in milliseconds: a press that was already on its way would send it
 * unread.
 */
const PAUSE = 1000;

export class Drafts {
  /** By session. Under null what came before any was open. */
  #all = new SvelteMap<number | null, Draft>();
  #place: () => number | null;
  // Times are by `performance.now()`.
  /** When the owner last typed. */
  #typedAt = -Infinity;
  /** Whether what is typed now was begun in the session before. */
  #isTypingOn = false;
  /** Until when nothing may be sent. */
  #heldUntil = -Infinity;
  /** Whether Send is in that pause; turns itself off when the pause ends. */
  held = $state(false);
  /** Ends `held` when the pause has ended. */
  #unhold: ReturnType<typeof setTimeout> | undefined;
  /** The chat last asked about deleting, and what `add` put in its box since. */
  #asking: { session: number; since: string[] } | null = null;

  /** `place` gives the session that the text box belongs to. */
  constructor(place: () => number | null) {
    this.#place = place;
  }

  get text(): string {
    return this.#here().text;
  }

  /** What the owner types. */
  set text(text: string) {
    const now = performance.now();
    if (now - this.#typedAt >= PAUSE) this.#isTypingOn = false;
    if (this.#isTypingOn) this.#hold(now + PAUSE);
    // An empty box has nothing unread.
    else if (text === "") this.#hold(now);
    this.#typedAt = now;
    this.#put(this.#place(), { ...this.#here(), text });
  }

  get hasAsked(): boolean {
    return this.#here().hasAsked;
  }

  /** Whether the text is so new in the box that nothing may be sent yet. */
  isHeld(): boolean {
    return performance.now() < this.#heldUntil;
  }

  /** Holds sends until `until`; `held` follows the pause on its own, for the hint. */
  #hold(until: number): void {
    const left = until - performance.now();
    this.#heldUntil = until;
    this.held = left > 0;
    clearTimeout(this.#unhold);
    if (!this.held) return;
    this.#unhold = setTimeout(() => this.#release(), left);
  }

  /** Ends `held`; a timer that fired before the pause's end waits for the rest. */
  #release(): void {
    const left = this.#heldUntil - performance.now();
    this.held = left > 0;
    if (this.held) this.#unhold = setTimeout(() => this.#release(), left);
  }

  /** Whether a session has unsent text. */
  has(session: number): boolean {
    return this.#of(session).text.trim() !== "";
  }

  /** The sessions with anything in their box. */
  sessions(): number[] {
    return [...this.#all.keys()].filter((session) => session !== null);
  }

  /** The question about deleting a chat opened; null once it closed and the chat is kept. */
  asking(session: number | null): void {
    this.#asking = session === null ? null : { session, since: [] };
  }

  /**
   * Forgets the text of a deleted chat, as the question said. What `rook --ask`
   * added to its box after the question opened came unseen, so that moves on to
   * the chat that opens next.
   */
  drop(session: number): void {
    const since = this.#asking?.since ?? [];
    this.#all.delete(session);
    if (since.length > 0) this.#put(null, { text: addToDraft("", since), hasAsked: true });
  }

  /** Adds texts from `rook --ask` below what is in the box. */
  add(texts: readonly string[]): void {
    if (this.#asking && this.#asking.session === this.#place()) this.#asking.since.push(...texts);
    const text = addToDraft(this.text, texts);
    this.#put(this.#place(), { text, hasAsked: true });
    this.#hold(performance.now() + PAUSE);
  }

  /** Puts the owner's own words below what is in a session's box. */
  give(session: number, words: string): void {
    const draft = this.#of(session);
    this.#put(session, { ...draft, text: addToDraft(draft.text, [words]) });
  }

  /** The owner pressed Send, so has seen what is in the box. */
  see(): void {
    this.#put(this.#place(), { ...this.#here(), hasAsked: false });
  }

  /** Takes out what went out in `session`, which may not be on the screen now. */
  sent(session: number, text: string): void {
    const draft = this.#of(session);
    this.#put(session, { ...draft, text: withoutSent(draft.text, text) });
  }

  /**
   * The box belongs to another session now. What came before any was open goes to
   * the first one.
   */
  arrive(): void {
    const loose = this.#all.get(null);
    if (loose && this.#place() !== null) {
      const draft = this.#here();
      this.#all.delete(null);
      this.#put(this.#place(), {
        text: addToDraft(draft.text, [loose.text]),
        hasAsked: draft.hasAsked || loose.hasAsked,
      });
    }
    // Someone who types right now began in the session before, and the rest of it
    // with its Enter would go out here. So the hold then lasts until they pause.
    const now = performance.now();
    this.#isTypingOn = now - this.#typedAt < PAUSE;
    this.#hold(this.text !== "" || this.#isTypingOn ? now + PAUSE : now);
  }

  #here(): Draft {
    return this.#of(this.#place());
  }

  #of(session: number | null): Draft {
    return this.#all.get(session) ?? NONE;
  }

  #put(session: number | null, draft: Draft): void {
    if (draft.text === "") this.#all.delete(session);
    else this.#all.set(session, draft);
  }
}
