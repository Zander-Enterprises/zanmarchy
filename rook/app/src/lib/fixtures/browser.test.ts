// Tests for what browser.ts mends in the test window.
import { expect, test } from "vitest";

test("a shadow root whose focused element was taken away has no focus, as in a browser", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = host.attachShadow({ mode: "open" });
  const frame = root.appendChild(document.createElement("div"));
  const button = frame.appendChild(document.createElement("button"));
  button.focus();
  expect(root.activeElement).toBe(button);
  frame.remove();
  expect(root.activeElement).toBeNull();
  host.remove();
});
