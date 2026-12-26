// Tests for copying an answer and its code.
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { answer } from "./fixtures/backend";
import MessageView from "./MessageView.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  if (shown) await unmount(shown);
  shown = undefined;
});

const SOURCE = "Run:\n```sh\n  ls \u202e-l\n\n```\nDone.";

/** Shows a complete answer. Returns what was said to a screen reader. */
function show(text = SOURCE): string[] {
  const said: string[] = [];
  const message = answer(2, { text, state: "complete" });
  const say = (words: string) => said.push(words);
  const props = { message, isWaiting: false, refused: [], unasked: [], changed: [], session: null, isBusy: false, say };
  shown = mount(MessageView, { target: document.body, props });
  flushSync();
  return said;
}

const copy = (label: string) => document.querySelector<HTMLButtonElement>(`button[aria-label='${label}']`);

/** A clipboard that keeps what is written to it. */
function clipboard(result: Promise<void> = Promise.resolve()) {
  const write = vi.fn(() => result);
  vi.spyOn(navigator, "clipboard", "get").mockReturnValue({ writeText: write } as unknown as Clipboard);
  return write;
}

test("the whole answer is copied as the model wrote it, and a screen reader is told", async () => {
  const write = clipboard();
  vi.useFakeTimers();
  const said = show();
  copy("Copy the answer")?.click();
  await vi.advanceTimersByTimeAsync(0);
  flushSync();
  expect(write).toHaveBeenCalledWith(SOURCE);
  // Emptied first, so that a second copy is said too.
  expect(said).toEqual(["", "Copied."]);
  expect(copy("Copy the answer")?.textContent).toBe("Copied");
  await vi.advanceTimersByTimeAsync(2000);
  flushSync();
  expect(copy("Copy the answer")?.textContent).toBe("Copy");
});

test("a code block is copied alone, as it is shown and without a last line break", async () => {
  const write = clipboard();
  show();
  copy("Copy the code")?.click();
  await vi.waitFor(() => expect(write).toHaveBeenCalledWith("  ls \\u{202e}-l"));
});

test("a copy that fails is said and shown", async () => {
  clipboard(Promise.reject(new Error("no")));
  const said = show();
  copy("Copy the answer")?.click();
  const words = "Rook could not copy it. Select the text and press Ctrl+C.";
  await vi.waitFor(() => expect(said).toEqual(["", words]));
  flushSync();
  expect(document.body.textContent).toContain(words);
});

test("the buttons are buttons, so the keyboard reaches them; an empty answer has none", () => {
  show();
  expect([...document.querySelectorAll("button")].map((button) => button.tabIndex)).toEqual([0, 0]);
});

test("an answer without text has nothing to copy", () => {
  show("");
  expect(document.querySelector("button")).toBeNull();
});
