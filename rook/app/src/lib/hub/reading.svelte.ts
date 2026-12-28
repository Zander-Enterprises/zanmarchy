// What both read-only screens share: one read on opening, a quiet one every 30
// seconds while the page is open and the window visible, and clearing what is
// older than 2 minutes. A later read always wins over an older answer.
import { invoke } from "@tauri-apps/api/core";
import { reasonOf } from "../chat/protocol";
import type { Reading } from "./protocol";

export const REFRESH_MS = 30_000;
export const MAX_AGE_MS = 120_000;
/** How often the age of what is shown is looked at. */
const AGE_STEP_MS = 1_000;

export type ReadingState<T> =
  | { kind: "loading" }
  | { kind: "ready"; data: T }
  | { kind: "failed"; reason: string }
  | { kind: "old" }
  | { kind: "off" };

export class Figures<T> {
  state = $state.raw<ReadingState<T>>({ kind: "loading" });

  readonly #command: string;
  #mounted = false;
  /** The newest read; only its answer is kept. */
  #request = 0;
  #refresh: ReturnType<typeof setInterval> | undefined;
  #age: ReturnType<typeof setInterval> | undefined;

  constructor(command: string) {
    this.#command = command;
  }

  /** Called from `onMount`; the returned function stops everything. */
  start() {
    this.#mounted = true;
    document.addEventListener("visibilitychange", this.#visibility);
    if (this.#isVisible()) {
      this.#startRefresh();
      void this.#load(this.state.kind === "loading");
    }
    return () => this.stop();
  }

  stop() {
    this.#mounted = false;
    this.#request++;
    document.removeEventListener("visibilitychange", this.#visibility);
    this.#stopRefresh();
    this.#clearAge();
  }

  reload = () => {
    void this.#load(true);
  };

  /** Reads again and keeps what is shown until the answer is in. */
  refresh = () => {
    void this.#load(false);
  };

  #isVisible = () => document.visibilityState !== "hidden";

  #visibility = () => {
    if (!this.#mounted) return;
    if (this.#isVisible()) {
      this.#startRefresh();
      void this.#load(this.state.kind === "loading");
    } else {
      this.#stopRefresh();
    }
  };

  #startRefresh() {
    if (this.#refresh !== undefined) return;
    this.#refresh = setInterval(() => void this.#load(false), REFRESH_MS);
  }

  #stopRefresh() {
    if (this.#refresh === undefined) return;
    clearInterval(this.#refresh);
    this.#refresh = undefined;
  }

  #clearAge() {
    if (this.#age === undefined) return;
    clearInterval(this.#age);
    this.#age = undefined;
  }

  /**
   * Clears the figures once they are two minutes old. A timer stands still
   * while the PC sleeps, so the wall clock is asked too; set back, it can't
   * make them younger.
   */
  #armAge(age_ms: number) {
    this.#clearAge();
    let left = MAX_AGE_MS - age_ms;
    let last = Date.now();
    this.#age = setInterval(() => {
      const now = Date.now();
      left -= Math.max(AGE_STEP_MS, now - last);
      last = now;
      if (left > 0) return;
      this.#clearAge();
      this.state = { kind: "old" };
    }, AGE_STEP_MS);
  }

  async #load(showLoading: boolean) {
    if (!this.#mounted) return;
    const request = ++this.#request;
    if (showLoading) this.state = { kind: "loading" };
    try {
      const reading = await invoke<Reading<T> | null>(this.#command);
      if (!this.#mounted || request !== this.#request) return;
      if (reading === null) {
        this.#clearAge();
        this.state = { kind: "off" };
        return;
      }
      const age = Math.max(0, reading.age_ms);
      if (age >= MAX_AGE_MS) {
        this.#clearAge();
        this.state = { kind: "old" };
        return;
      }
      this.state = { kind: "ready", data: reading.data };
      this.#armAge(age);
    } catch (error) {
      if (!this.#mounted || request !== this.#request) return;
      this.#clearAge();
      this.state = { kind: "failed", reason: reasonOf(error) };
    }
  }
}
