// Tests for renaming a chat from its place in the list, in the whole app.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, SESSION, viewOf } from "../chat/fixtures/backend";

const OTHER = SESSION + 1;

let app: ReturnType<typeof mount> | undefined;
let backend: Backend;
let titles: Map<number, string>;
let renames: Record<string, unknown>[];
/** What the next rename fails with. */
let failure: string;

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const row = (session: number) => $<HTMLButtonElement>(`[data-session="${session}"]`);
const field = () => $<HTMLInputElement>("[aria-label='Chat name']");

beforeEach(async () => {
  titles = new Map([
    [SESSION, "Fix the bar"],
    [OTHER, "a\u202eb"],
  ]);
  renames = [];
  failure = "";
  backend = new Backend();
  backend.replies.session_list = () => [...titles].map(([session, title]) => entryOf(session, { title }));
  backend.replies.chat_open = () => viewOf({ session: SESSION });
  backend.replies.session_rename = (args) => {
    if (failure) return Promise.reject({ kind: "store", message: failure });
    renames.push(args);
    titles.set(args.session as number, (args.name as string) || "first question");
    return null;
  };
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(row(OTHER)).not.toBeNull());
  flushSync();
});

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

function press(on: Element | null, key: string, more: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  on?.dispatchEvent(event);
  flushSync();
  return event;
}

function start(session: number) {
  row(session)?.focus();
  press(row(session), "F2");
  return field() as HTMLInputElement;
}

test("F2 opens the name, Enter keeps it and the focus goes back to the chat", async () => {
  const input = start(SESSION);
  expect(document.activeElement).toBe(input);
  expect(input.value).toBe("Fix the bar");
  expect(input.maxLength).toBe(80);
  // The list's keys leave the field alone.
  expect(press(input, "Home").defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(input);

  input.value = "Forest";
  press(input, "Enter");
  await vi.waitFor(() => expect(row(SESSION)?.textContent).toContain("Forest"));
  await vi.waitFor(() => expect(document.activeElement).toBe(row(SESSION)));
  expect(renames).toEqual([{ session: SESSION, name: "Forest" }]);
  expect($("main .pane h1")?.textContent).toContain("Forest");
});

test("a chat without a name of its own starts with the name that is shown", async () => {
  titles.set(SESSION, "");
  // The list is read again after a rename.
  start(OTHER).value = "Forest";
  press(field(), "Enter");
  await vi.waitFor(() => expect(row(SESSION)?.textContent).toContain("New session"));
  renames = [];

  const input = start(SESSION);
  expect(input.value).toBe("New session");
  // Left as it is, the chat keeps the automatic name.
  press(input, "Enter");
  await vi.waitFor(() => expect(field()).toBeNull());
  expect(renames).toEqual([]);
});

test("an empty name brings the automatic title back", async () => {
  const input = start(SESSION);
  input.value = "";
  press(input, "Enter");
  await vi.waitFor(() => expect(row(SESSION)?.textContent).toContain("first question"));
  expect(renames).toEqual([{ session: SESSION, name: "" }]);
});

test("Escape, and Enter on a name nobody changed, leave the old one", async () => {
  let input = start(SESSION);
  input.value = "Forest";
  expect(press(input, "Escape").defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(document.activeElement).toBe(row(SESSION)));
  expect(field()).toBeNull();

  // Characters nobody would see are written out, and saving that would keep it so.
  input = start(OTHER);
  expect(input.value).toBe("a\\u{202e}b");
  press(input, "Enter");
  await vi.waitFor(() => expect(field()).toBeNull());
  expect(renames).toEqual([]);
});

test("the button opens the name too, and going to another control leaves the old one", async () => {
  $<HTMLButtonElement>("[aria-label='Rename chat: Fix the bar']")?.click();
  flushSync();
  const input = field() as HTMLInputElement;
  expect(document.activeElement).toBe(input);
  input.value = "Forest";
  row(OTHER)?.focus();
  flushSync();
  expect(field()).toBeNull();
  expect(document.activeElement).toBe(row(OTHER));
  expect(renames).toEqual([]);
});

test("a name that is not kept is said, and stays in the field", async () => {
  failure = "the disk is full";
  const input = start(SESSION);
  input.value = "Forest";
  press(input, "Enter");
  await vi.waitFor(() => expect($("[aria-label=Sessions] [role=alert]")?.textContent).toContain("the disk is full"));
  expect(field()?.value).toBe("Forest");
});
