// Tests for what browser.ts mends in the test window.
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";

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

function editor() {
  const host = document.body.appendChild(document.createElement("div"));
  const root = host.attachShadow({ mode: "open" });
  return { host, root, view: new EditorView({ root, parent: root, doc: "a" }) };
}

// CodeMirror can't cancel that timer, so it must be harmless whenever it fires.
test("an editor that is gone asks for the focus late, while the next one has it", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const gone = editor();
  gone.view.focus();
  gone.view.contentDOM.dispatchEvent(new FocusEvent("focus"));
  gone.view.destroy();
  gone.host.remove();
  const next = editor();
  next.view.focus();

  expect(() => vi.runAllTimers()).not.toThrow();
  expect(gone.root.activeElement).toBeNull();
  expect(next.root.activeElement).toBe(next.view.contentDOM);
  next.view.destroy();
  next.host.remove();
  vi.useRealTimers();
});
