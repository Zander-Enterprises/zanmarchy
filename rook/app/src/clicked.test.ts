import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "./App.svelte";
import { Backend, cardOf, viewOf, SESSION } from "./lib/chat/fixtures/backend";

const OTHER = SESSION + 1;
let app: ReturnType<typeof mount>;

afterEach(async () => {
  await unmount(app);
  document.body.innerHTML = "";
  clearMocks();
});

/** Two chats; the first one is on the screen, with a card and unsent text. */
async function twoChats() {
  const backend = new Backend();
  backend.replies.chat_open = ({ session }) =>
    session === OTHER ? viewOf({ session: OTHER, card: cardOf() }) : viewOf({ card: cardOf() });
  app = mount(App, { target: document.body });
  const allow = () =>
    [...document.querySelectorAll("button")].find((button) => button.textContent?.trim() === "Allow this once");
  await vi.waitFor(() => expect(allow()?.disabled).toBe(false), { timeout: 3000 });
  return { backend, allow: () => allow() as HTMLButtonElement };
}

const opened = (backend: Backend) =>
  backend.calls.filter((call) => call.command === "chat_open").map((call) => call.args.session);

test("a clicked notification opens its chat, answers nothing and leaves no button in focus", async () => {
  const { backend, allow } = await twoChats();
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  box.value = "not sent yet";
  box.dispatchEvent(new Event("input", { bubbles: true }));
  allow().focus();

  await emit("rook://open-chat", OTHER);
  await vi.waitFor(() => expect(opened(backend)).toEqual([null, OTHER]));
  await vi.waitFor(() => expect(box.value).toBe(""));
  expect(document.activeElement).not.toBeInstanceOf(HTMLButtonElement);
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open", "chat_open"]);

  await emit("rook://open-chat", SESSION);
  await vi.waitFor(() => expect(box.value).toBe("not sent yet"));
});

test("a click on the chat that is on the screen takes the focus off Allow", async () => {
  const { backend, allow } = await twoChats();
  allow().focus();
  await emit("rook://open-chat", SESSION);
  await vi.waitFor(() => expect(document.activeElement).toBe(document.body));
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open"]);
});

test("the text box keeps the focus", async () => {
  const { backend } = await twoChats();
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  box.focus();
  await emit("rook://open-chat", SESSION);
  expect(document.activeElement).toBe(box);
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open"]);
});

test("a clicked notification changes nothing under an open dialog", async () => {
  const { backend } = await twoChats();
  const dialog = document.body.appendChild(document.createElement("dialog"));
  dialog.open = true;
  await emit("rook://open-chat", OTHER);
  expect(opened(backend)).toEqual([null]);
  dialog.remove();
  await emit("rook://open-chat", OTHER);
  await vi.waitFor(() => expect(opened(backend)).toEqual([null, OTHER]));
});
