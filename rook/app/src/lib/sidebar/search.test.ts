// Tests for the search box over the chats, in the whole app.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, later, project, SESSION, viewOf } from "../chat/fixtures/backend";
import type { FoundChat, SearchResult } from "../chat/protocol";

const OTHER = SESSION + 1;

let app: ReturnType<typeof mount> | undefined;
let backend: Backend;
/** What the backend was asked to search for. */
let asked: unknown[];
let replies: (SearchResult | Promise<SearchResult>)[];

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const field = () => $<HTMLInputElement>("input[type=search]") as HTMLInputElement;
const hits = () => [...document.querySelectorAll<HTMLButtonElement>("[data-found]")];
const said = () => $("section[aria-label=Sessions] [role=status]")?.textContent;
const listIsHidden = () => $("[data-session]")?.closest("section [hidden]") !== null;

const hit = (session: number, more: Partial<FoundChat> = {}): FoundChat => ({
  session,
  title: "Read this",
  folder: project("app"),
  before: "the ",
  found: "Moon",
  after: " rises",
  ...more,
});

beforeEach(async () => {
  asked = [];
  replies = [];
  backend = new Backend();
  backend.replies.session_list = () => [
    entryOf(SESSION, { title: "Fix the bar" }),
    entryOf(OTHER, { title: "Read this", folder: project("app") }),
  ];
  backend.replies.chat_open = ({ session }) =>
    viewOf({ session: typeof session === "number" ? session : SESSION });
  backend.replies.session_search = ({ text }) => {
    asked.push(text);
    return replies.shift() ?? { found: [], more: false };
  };
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelectorAll("[data-session]").length).toBe(2));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});

afterEach(async () => {
  vi.useRealTimers();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

function type(text: string) {
  field().value = text;
  field().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** Lets the typing rest, and the answer arrive. */
async function rest(ms = 200) {
  await vi.advanceTimersByTimeAsync(ms);
  flushSync();
}

function press(on: Element | null, key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  on?.dispatchEvent(event);
  flushSync();
  return event;
}

test("typing waits a moment, then what was found stands in place of the list", async () => {
  replies = [{ found: [hit(OTHER, { title: "a\u202eb", before: "<b>\u202e" })], more: false }];
  type("mo");
  await rest(199);
  type("moon");
  expect(listIsHidden()).toBe(true);
  expect(said()).toBe("Searching…");
  await rest(199);
  expect(asked).toEqual([]);
  await rest(1);
  expect(asked).toEqual(["moon"]);
  expect(said()).toBe("1 chat found");
  const [one] = hits();
  expect(one?.querySelector(".name")?.textContent).toBe("app / a\\u{202e}b");
  expect(one?.querySelector(".piece")?.textContent).toBe("<b>\\u{202e}Moon rises");
  expect(one?.querySelector("mark")?.textContent).toBe("Moon");
  expect($("[data-found] b")).toBeNull();
});

test("says when there are more, and when there is none", async () => {
  replies = [{ found: [hit(OTHER), hit(SESSION)], more: true }];
  type("moon");
  await rest();
  expect(said()).toBe("The first 2 chats that match; there are more");
  type("zzz");
  await rest();
  expect(said()).toBe("No chat found");
  expect(hits()).toEqual([]);
});

test("a late answer to older text never replaces a newer one", async () => {
  const slow = later<SearchResult>();
  replies = [slow.promise, { found: [hit(SESSION)], more: false }];
  type("old");
  await rest();
  type("new");
  await rest();
  slow.resolve({ found: [hit(OTHER)], more: false });
  await rest(0);
  expect(hits().map((one) => one.dataset.found)).toEqual([String(SESSION)]);
});

test("choosing a result opens the chat, and the search stays", async () => {
  replies = [{ found: [hit(OTHER)], more: false }];
  type("moon");
  await rest();
  hits()[0]?.click();
  await rest(0);
  expect(backend.calls[backend.calls.length - 1]).toEqual({ command: "chat_open", args: { session: OTHER } });
  expect(hits()[0]?.getAttribute("aria-current")).toBe("true");
});

test("the arrows lead through the results, and Escape or the button back to the list", async () => {
  replies = [{ found: [hit(OTHER), hit(SESSION)], more: false }];
  type("moon");
  await rest();
  field().focus();
  press(field(), "ArrowDown");
  expect(document.activeElement).toBe(hits()[0]);
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(hits()[1]);
  press(document.activeElement, "ArrowUp");
  press(document.activeElement, "ArrowUp");
  expect(document.activeElement).toBe(field());

  press(document.activeElement, "ArrowDown");
  expect(press(document.activeElement, "Escape").defaultPrevented).toBe(true);
  expect(field().value).toBe("");
  expect(document.activeElement).toBe(field());
  expect(listIsHidden()).toBe(false);
  expect(said()).toBeUndefined();

  type("moon");
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Show all chats")?.click();
  flushSync();
  expect(listIsHidden()).toBe(false);
  // What was not yet asked for is not asked for any more.
  await rest();
  expect(asked).toEqual(["moon"]);
});

test("blanks search for nothing, and a failure is said", async () => {
  type("   ");
  await rest();
  expect(asked).toEqual([]);
  expect(listIsHidden()).toBe(false);
  const failing = later<SearchResult>();
  replies = [failing.promise];
  type("moon");
  await rest();
  failing.reject({ kind: "store", message: "the disk is full" });
  await rest(0);
  expect($("section[aria-label=Sessions] [role=alert]")?.textContent).toContain("the disk is full");
});
