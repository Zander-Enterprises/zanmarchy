// Tests for the signs while an answer is waited for.
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { answer } from "./fixtures/backend";
import MessageView from "./MessageView.svelte";
import type { Message, Refused } from "./protocol";
import { elapsed } from "./words";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.useRealTimers();
  if (shown) await unmount(shown);
  shown = undefined;
});

/** Shows a running answer that was asked for `seconds` ago. */
function show(more: Partial<Message> = {}, refused: Refused[] = [], seconds = 0): HTMLElement {
  const message = answer(2, { created_ms: Date.now() - seconds * 1000, ...more });
  const props = { message, isWaiting: false, refused, unasked: [], changed: [], session: null, isBusy: false, say: () => {} };
  shown = mount(MessageView, { target: document.body, props });
  flushSync();
  return document.querySelector("article") as HTMLElement;
}

test("the time is said in seconds, minutes and hours", () => {
  expect([-5, 0, 59_999, 65_000, 3_720_000].map(elapsed)).toEqual(["0 s", "0 s", "59 s", "1 min 05 s", "1 h 02 min"]);
});

test("a spinner and the time that has passed, which goes on and is read out by no live region", () => {
  vi.useFakeTimers();
  const article = show({}, [], 65);
  expect(article.textContent).toContain("Waiting for the first words. 1 min 05 s");
  expect(article.textContent).toContain("The model may be loading or busy.");
  expect(article.querySelector("[aria-hidden=true]")).not.toBeNull();
  vi.advanceTimersByTime(2000);
  flushSync();
  expect(article.textContent).toContain("1 min 07 s");
  expect(article.querySelector("[role=status], [aria-live]:not(.copy *), [role=timer]")).toBeNull();
});

test("a thinking model is said so, with how long it has been thinking", () => {
  vi.useFakeTimers();
  const article = show({ thinking_since_ms: Date.now() - 5000 }, [], 65);
  expect(article.textContent).toContain("The model is thinking. 5 s");
  expect(article.textContent).not.toContain("may be loading");
});

test("a tool call shows that the model is at work", () => {
  const article = show({}, [{ tool: "read", why: "no" }]);
  expect(article.textContent).toContain("The model has used a tool and has written no words yet.");
  expect(article.textContent).not.toContain("may be loading");
});

test("a warning that the model is slow takes the place of the guess that it is loading", () => {
  const article = show({ problem: "This model is slow." });
  expect(article.textContent).toContain("This model is slow.");
  expect(article.textContent).not.toContain("may be loading");
});

test("the sign stays while words come, and goes when the answer ends", async () => {
  expect(show({ text: "Half" }).textContent).toContain("Still writing…");
  if (shown) await unmount(shown);
  const ended = show({ text: "All", state: "complete" });
  expect(ended.textContent).not.toContain("Still writing");
  expect(ended.querySelector("[aria-hidden=true]")).toBeNull();
});
