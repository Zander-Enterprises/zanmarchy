// Tests for pressing a link in an answer: it asks with the whole address, and nothing
// opens or is fetched without a yes.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { answer } from "./fixtures/backend";
import MessageView from "./MessageView.svelte";

let shown: ReturnType<typeof mount> | undefined;
/** Every command the window sent. */
let sent: { command: string; args: unknown }[] = [];

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  clearMocks();
});

/** Shows one answer; `browse` is what the opener does. */
function show(text: string, browse: () => unknown = () => null) {
  sent = [];
  mockIPC((command, args) => {
    sent.push({ command, args });
    return browse();
  });
  const message = answer(2, { text, state: "complete" });
  const props = { message, isWaiting: false, refused: [], unasked: [], changed: [], session: null, isBusy: false, say: () => {} };
  shown = mount(MessageView, { target: document.body, props });
  flushSync();
}

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const links = () => [...document.querySelectorAll<HTMLElement>(".link")];
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("dialog button")].find((b) => b.textContent?.trim() === label);

function press(text: string, at = 0) {
  links()[at]?.focus();
  links()[at]?.click();
  flushSync();
  expect($("dialog[open]"), text).not.toBeNull();
}

function keydown(target: HTMLElement | undefined, init: KeyboardEventInit): boolean {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  target?.dispatchEvent(event);
  return event.defaultPrevented;
}

test.each(["Enter", " "])("a link is reached by Tab and pressed by %j, once however long it is held", (key) => {
  show("See [docs](https://evil.example/).");
  // Not a button: WebKit would draw it as a block, and the full stop after it alone.
  expect([links()[0]?.tagName, links()[0]?.getAttribute("role"), links()[0]?.tabIndex]).toEqual(["SPAN", "button", 0]);
  keydown(links()[0], { key, repeat: true });
  flushSync();
  expect($("dialog")).toBeNull();
  expect(keydown(links()[0], { key })).toBe(true);
  flushSync();
  expect($("dialog[open]")).not.toBeNull();
});

test("a press asks with the real address, starting on Cancel, and Enter never says yes", async () => {
  show("See [https://bank.example](https://evil.example/a?b=1).");
  expect(links().map((link) => link.textContent)).toEqual(["https://bank.example (https://evil.example/a?b=1)"]);
  expect($("dialog")).toBeNull();
  expect(sent).toEqual([]);

  press("the link");
  expect($("dialog code")?.textContent).toBe("https://evil.example/a?b=1");
  expect($("dialog")?.textContent).not.toContain("bank.example");
  expect(document.activeElement).toBe(button("Cancel"));
  expect(keydown(button("Open in the browser"), { key: "Enter" })).toBe(true);
  expect(keydown(button("Cancel"), { key: "Enter", repeat: true })).toBe(true);
  button("Open in the browser")?.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  flushSync();
  button("Cancel")?.click();
  flushSync();
  expect($("dialog")).toBeNull();
  expect(sent).toEqual([]);
});

test("a yes opens exactly that address, by the opener of pull requests' links", async () => {
  show("[docs](https://example.com/docs)");
  press("the link");
  button("Open in the browser")?.click();
  await vi.waitFor(() => expect($("dialog")).toBeNull());
  expect(sent).toEqual([{ command: "git_pull_browse", args: { url: "https://example.com/docs" } }]);
});

test("an address the rules refuse is said to be refused", async () => {
  show("[go](javascript:alert)", () => Promise.reject({ kind: "other", message: "Rook did not open this address." }));
  press("the link");
  button("Open in the browser")?.click();
  await vi.waitFor(() => expect($("dialog [role=alert]")?.textContent).toBe("! Rook did not open this address."));
  expect($("dialog code")?.textContent).toBe("javascript:alert");
  button("Cancel")?.click();
  flushSync();
  expect($("dialog")).toBeNull();
  expect(sent).toHaveLength(1);
});

test("unseen characters are written out in the question", () => {
  show("[x](http://a\u202e.test)");
  press("the link");
  expect($("dialog code")?.textContent).toBe("http://a\\u{202e}.test");
});

test("an image is no button, and a link in a link's words is no second one", () => {
  show("![pic](http://x.test/p.png) and [[in](http://in.test)](http://out.test)");
  expect(links()).toHaveLength(1);
  expect($("button button")).toBeNull();
  press("the outer link");
  expect($("dialog code")?.textContent).toBe("http://out.test");
  expect($("img, a, [href], [src]")).toBeNull();
});
