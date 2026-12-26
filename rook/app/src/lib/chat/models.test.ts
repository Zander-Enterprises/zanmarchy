// Tests for the model picker (#60): what it shows, what it asks of the backend,
// and that a message waits for a model to load and stays when its model is gone.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, later, question, SESSION, viewOf } from "./fixtures/backend";
import type { ChatView, ModelEntry } from "./protocol";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const composer = () => $("section[aria-label=Composer]") as HTMLElement;
const picker = () => $(".model > button") as HTMLButtonElement;
const list = () => $("[aria-label='Choose a model']");
const options = () => [...document.querySelectorAll<HTMLButtonElement>("[aria-label=Models] button")];
const pinBox = () => $("[aria-label='Choose a model'] input") as HTMLInputElement;
const box = () => $("textarea") as HTMLTextAreaElement;
const send = () => [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Send");
const words = (element: Element | null) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const press = (key: string) => document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));

const INSTALLED: ModelEntry[] = ["first:latest", "second:latest"].map((name) => ({
  name,
  engine: "opencode",
  place: "this_pc",
}));

async function show(view: Partial<ChatView> = {}, models = INSTALLED): Promise<Backend> {
  const backend = new Backend(view);
  backend.replies.model_list = () => models;
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  await vi.waitFor(() => expect(words(picker())).not.toBe("Loading models…"));
  flushSync();
  return backend;
}

async function openList(): Promise<void> {
  picker().click();
  await vi.waitFor(() => expect(list()).not.toBeNull());
  await new Promise((done) => setTimeout(done));
  flushSync();
}

const changes = (backend: Backend) =>
  backend.calls
    .filter((call) => call.command === "chat_choose_model" || call.command === "chat_pin_model")
    .map((call) => [call.command, call.args]);

test("with nothing chosen it shows the first of the list, which Rook takes by itself", async () => {
  await show();
  expect(words(picker())).toBe("Model: first:latest · Automatic");
});

test.each([
  [{ chosen_model: "second:latest" }, "Model: second:latest"],
  [{ chosen_model: "first:latest", pinned_model: "second:latest" }, "Model: second:latest · Pinned"],
  [{ pinned_model: "gone:latest" }, "Model: gone:latest · Pinned · Missing"],
])("%o is shown as %s", async (view, shown) => {
  await show(view);
  expect(words(picker())).toBe(shown);
});

test("each model says in words that it runs on this PC, and the keys move and close", async () => {
  await show({ chosen_model: "second:latest" });
  await openList();
  expect(options().map(words)).toEqual(["first:latest Runs on this PC", "second:latest Runs on this PC"]);
  expect(document.activeElement).toBe(options()[1]);
  press("ArrowDown");
  expect(document.activeElement).toBe(options()[0]);
  press("ArrowUp");
  expect(document.activeElement).toBe(options()[1]);
  press("Escape");
  await vi.waitFor(() => expect(list()).toBeNull());
  expect(document.activeElement).toBe(picker());
});

test("a press outside closes the list", async () => {
  await show();
  await openList();
  box().dispatchEvent(new Event("pointerdown", { bubbles: true }));
  flushSync();
  expect(list()).toBeNull();
});

test("nothing is sent while a chosen model loads, and then it is shown", async () => {
  const backend = await show();
  const loading = later<null>();
  backend.replies.chat_choose_model = () => loading.promise;
  box().value = "keep me";
  box().dispatchEvent(new Event("input", { bubbles: true }));
  await openList();
  options()[1]?.click();
  flushSync();
  expect(words(picker())).toBe("Loading second:latest…");
  expect(composer().textContent).toContain("You can type now and send when it is done.");
  expect(send()?.disabled).toBe(true);
  box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  expect(backend.count("chat_send")).toBe(0);
  expect(box().value).toBe("keep me");

  backend.replies.chat_open = () => viewOf({ chosen_model: "second:latest" });
  loading.resolve(null);
  await vi.waitFor(() => expect(words(picker())).toBe("Model: second:latest"));
  expect(changes(backend)).toEqual([["chat_choose_model", { session: SESSION, model: "second:latest" }]]);
});

test("a model that can't be loaded is said, and the one before stays", async () => {
  const backend = await show();
  backend.replies.chat_choose_model = () => Promise.reject({ kind: "no_model", message: "it does not fit" });
  await openList();
  options()[1]?.click();
  await vi.waitFor(() => expect(composer().textContent).toContain("it does not fit"));
  expect(composer().textContent).toContain("The model was not changed.");
  expect(words(picker())).toBe("Model: first:latest · Automatic");
});

test("the box pins the model in use, a pinned chat changes only itself, and unticking unpins", async () => {
  const backend = await show();
  const holds = (view: Partial<ChatView>) => (backend.replies.chat_open = () => viewOf(view));

  await openList();
  expect(pinBox().checked).toBe(false);
  holds({ pinned_model: "first:latest" });
  pinBox().click();
  await vi.waitFor(() => expect(words(picker())).toBe("Model: first:latest · Pinned"));

  await openList();
  expect(pinBox().checked).toBe(true);
  holds({ pinned_model: "second:latest" });
  options()[1]?.click();
  await vi.waitFor(() => expect(words(picker())).toBe("Model: second:latest · Pinned"));

  await openList();
  holds({});
  pinBox().click();
  await vi.waitFor(() => expect(words(picker())).toBe("Model: first:latest · Automatic"));
  expect(changes(backend)).toEqual([
    ["chat_pin_model", { session: SESSION, model: "first:latest" }],
    ["chat_pin_model", { session: SESSION, model: "second:latest" }],
    ["chat_pin_model", { session: SESSION, model: null }],
  ]);
});

test("nothing is chosen while an answer is being written", async () => {
  const backend = await show({ messages: [question(1, "go"), answer(2, { state: "running", text: "Ad" })] });
  await openList();
  expect(list()?.textContent).toContain("when the answer has ended");
  options()[1]?.click();
  expect(options()[1]?.getAttribute("aria-disabled")).toBe("true");
  expect(pinBox().disabled).toBe(true);
  expect(changes(backend)).toEqual([]);
});

test("a message whose model is gone stays in the box, and the model is named", async () => {
  const backend = await show({ pinned_model: "gone:latest" });
  backend.replies.chat_send = () =>
    Promise.reject({ kind: "no_model", message: "gone:latest is missing from Ollama on this PC" });
  box().value = "keep me";
  box().dispatchEvent(new Event("input", { bubbles: true }));
  box().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  await vi.waitFor(() => expect(composer().textContent).toContain("gone:latest is missing"));
  expect(box().value).toBe("keep me");
  await openList();
  expect(list()?.textContent).toContain("Choose another model.");
  // The missing one can be let go of, but not pinned again.
  expect(pinBox().disabled).toBe(false);
});

test("no model installed is said", async () => {
  await show({}, []);
  expect(words(picker())).toBe("No model installed");
  await openList();
  expect(list()?.textContent).toContain("ollama pull");
  expect(pinBox().disabled).toBe(true);
});

test("a list that can't be read is said, and can be asked for again", async () => {
  const backend = await show();
  backend.replies.model_list = () => Promise.reject({ kind: "no_model", message: "Ollama is not running" });
  await openList();
  await vi.waitFor(() => expect(list()?.textContent).toContain("Ollama is not running"));
  backend.replies.model_list = () => INSTALLED;
  [...document.querySelectorAll("button")].find((b) => words(b) === "Try again")?.click();
  await vi.waitFor(() => expect(options()).toHaveLength(2));
});
