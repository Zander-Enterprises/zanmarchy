// Tests for the keys that change the size of everything in Rook.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import { followSizeKeys, textSize } from "./textSize.svelte";

let stop = () => {};

afterEach(() => {
  stop();
  document.body.replaceChildren();
  clearMocks();
});

function backend() {
  const calls: unknown[] = [];
  mockIPC((command, args) => {
    calls.push([command, args]);
    return 125;
  });
  stop = followSizeKeys();
  return calls;
}

/** A text box whose own handler keeps every key from the window. */
function textBox() {
  const box = document.body.appendChild(document.createElement("textarea"));
  box.addEventListener("keydown", (event) => event.stopPropagation());
  return box;
}

function press(target: Element, init: KeyboardEventInit) {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event.defaultPrevented;
}

const sent = (change: string) => ["text_size_change", { change }];

test("Ctrl with plus, minus and 0 changes the size, on the number pad too, also from a text box", async () => {
  const calls = backend();
  const box = textBox();
  const keys: [KeyboardEventInit, string][] = [
    [{ key: "+", code: "BracketRight" }, "larger"],
    [{ key: "=", code: "Equal" }, "larger"],
    [{ key: "+", code: "NumpadAdd" }, "larger"],
    [{ key: "-", code: "Slash" }, "smaller"],
    [{ key: "_", code: "Minus", shiftKey: true }, "smaller"],
    [{ key: "-", code: "NumpadSubtract" }, "smaller"],
    [{ key: "0", code: "Digit0" }, "normal"],
    // Without Num Lock.
    [{ key: "Insert", code: "Numpad0" }, "normal"],
  ];
  for (const [key] of keys) expect(press(box, { ctrlKey: true, ...key }), key.code).toBe(true);
  expect(calls).toEqual(keys.map(([, change]) => sent(change)));
  await vi.waitFor(() => expect(textSize.percent).toBe(125));
});

test("other keys, and these without Ctrl or with Alt or Super, are left alone", () => {
  const calls = backend();
  const box = textBox();
  const left: KeyboardEventInit[] = [
    { key: "+" },
    { key: "0" },
    { key: "+", ctrlKey: true, altKey: true },
    { key: "-", ctrlKey: true, metaKey: true },
    { key: "s", ctrlKey: true },
    { key: "1", code: "Numpad1", ctrlKey: true },
  ];
  for (const key of left) expect(press(box, key)).toBe(false);
  expect(calls).toEqual([]);
});
