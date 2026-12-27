import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "./App.svelte";
import { Backend, project } from "./lib/chat/fixtures/backend";
import { MOONSEED, screenOf } from "./lib/git/frame/fixtures/backend";

let app: ReturnType<typeof mount>;

afterEach(async () => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  await unmount(app);
  clearMocks();
});

test("shows the version the backend reports", async () => {
  mockIPC((command) => (command === "app_version" ? "9.8.7" : undefined));
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.body.textContent).toContain("Rook version 9.8.7"));
});

test("shows the shell, with the version in the status line", async () => {
  mockIPC((command) => (command === "app_version" ? "9.8.7" : undefined));
  app = mount(App, { target: document.body });
  expect(document.querySelector("aside[aria-label=Workspace]")).not.toBeNull();
  await vi.waitFor(() =>
    expect(document.querySelector("footer[aria-label=Status]")?.textContent).toContain("9.8.7"),
  );
});

test("opens a conversation and says how to send", async () => {
  new Backend();
  app = mount(App, { target: document.body });
  await vi.waitFor(() =>
    expect(document.querySelector("main section.content")?.textContent).toContain("What would you like to do?"),
  );
  expect(document.querySelector("section[aria-label=Composer]")?.textContent).toContain("Enter sends.");
});

test("says so when the backend does not answer", async () => {
  mockIPC(() => Promise.reject("no backend"));
  app = mount(App, { target: document.body });
  await vi.waitFor(() =>
    expect(document.querySelector("footer [role=alert]")?.textContent).toContain("no backend"),
  );
  // The design's mark for an error, which a screen reader skips.
  expect(document.querySelector("footer [role=alert] [aria-hidden=true]")?.textContent).toBe("! ");
});

test("asks before it closes during a push, also outside the Git page", async () => {
  const backend = new Backend();
  backend.replies.git_is_pushing = () => true;
  app = mount(App, { target: document.body });
  await vi.waitFor(async () => {
    await emit("rook://git-closing");
    expect(document.querySelector("dialog h2")?.textContent).toBe("Close Rook during a push?");
  });
});

/** A chat in the project Moonseed, and a Git page whose views go on waiting. */
function withGit(folder = project("Moonseed")) {
  const backend = new Backend({ folder });
  const never = () => new Promise(() => {});
  backend.replies.git_look = () => screenOf([MOONSEED], "forgejo", MOONSEED);
  backend.replies.git_ask_forgejo = () => null;
  backend.replies.git_remember = () => null;
  backend.replies.git_chat_repository = () => MOONSEED.id;
  for (const command of ["git_changes_look", "git_sync_look", "git_merge_state"]) backend.replies[command] = never;
  return backend;
}

const find = (label: string) =>
  [...document.querySelectorAll("button")].find((button) => button.textContent?.trim() === label);
/** The header's button, not the sidebar's item of the same name. */
const gitButton = () => [...document.querySelectorAll<HTMLButtonElement>("main header button")].find((b) => b.textContent === "Git");
const textBox = () => document.querySelector("textarea") as HTMLTextAreaElement;

async function type(text: string) {
  textBox().value = text;
  textBox().dispatchEvent(new Event("input", { bubbles: true }));
}

test("says why a chat's repository can't be shown, and stays", async () => {
  const backend = withGit();
  backend.replies.git_chat_repository = () =>
    Promise.reject({ kind: "no_repository", message: "It is not a Git repository." });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(gitButton()).toBeDefined());
  gitButton()?.click();
  await vi.waitFor(() =>
    expect(document.querySelector("main header [role=alert]")?.textContent).toContain("It is not a Git repository."),
  );
  expect(document.querySelector("textarea")).not.toBeNull();
  expect(document.querySelector(".git")).toBeNull();
});

test.each([
  ["the chat it has", 7],
  ["a new one where it has none", null],
])("goes to the Git page and back to %s, with the unsent text", async (_, session) => {
  const backend = withGit();
  backend.replies.git_repository_chat = () => ({ session, pick: { kind: "project", name: "Moonseed" } });
  backend.replies.session_new = () => 7;
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(gitButton()).toBeDefined());
  await type("half a question");
  gitButton()?.click();
  await vi.waitFor(() => expect(find("Chat about this repository")).toBeDefined());
  find("Chat about this repository")?.click();
  await vi.waitFor(() => expect(document.querySelector(".git")).toBeNull());
  expect(textBox().value).toBe("half a question");
  // A new one is started as the sidebar starts it, and told which chats have text.
  expect(backend.changes).toEqual(
    session === null
      ? [{ command: "session_new", args: { folder: { kind: "project", name: "Moonseed" }, drafts: [7] } }]
      : [],
  );
});

test("opens the Git page from a Home chat on no repository", async () => {
  const backend = withGit({ kind: "home", path: "/home/user", missing: false });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(gitButton()).toBeDefined());
  gitButton()?.click();
  await vi.waitFor(() => expect(find("Choose Moonseed, used last")).toBeDefined());
  expect(find("Chat about this repository")).toBeUndefined();
});

test("puts text from rook --ask in the message box and sends nothing", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "setInterval"] });
  // Each look at the clock is 2 s later, so the pause after such text is always
  // over and can't be what holds a send back.
  let now = 0;
  vi.spyOn(performance, "now").mockImplementation(() => (now += 2000));
  const backend = new Backend();
  const waiting = [['asked "this"\nplease'], ["and that"]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  app = mount(App, { target: document.body });
  const box = () => document.querySelector("textarea")?.value;
  // One waits as Rook starts, one comes later, once a message could go out.
  await vi.waitFor(() => expect(box()).toBe('asked "this"\nplease'));
  const send = () =>
    [...document.querySelectorAll("button")].find((button) => button.textContent === "Send");
  await vi.waitFor(() => expect(send()?.disabled).toBe(false));
  await emit("rook://ask");
  await vi.waitFor(() => expect(box()).toBe('asked "this"\nplease\n\nand that'));
  // Time enough for a send that would follow, also after the pause.
  await vi.advanceTimersByTimeAsync(5000);
  expect(backend.calls.map((call) => call.command)).toEqual(["chat_open"]);
});
