// The way to a chat's files, in the whole app: who has the button, what opens,
// and what a delete says of unsaved text.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, project, SESSION, viewOf } from "../chat/fixtures/backend";
import type { Folder } from "../chat/protocol";
import { filesOf, forgetFiles } from "../editor/files.svelte";
import { folderName } from "./location";

let app: ReturnType<typeof mount> | undefined;
/** What each listing of a folder was asked for. */
let listed: Record<string, unknown>[] = [];
/** The chat's folder, as the backend has it now. */
let current: Folder;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  forgetFiles(SESSION);
  clearMocks();
});

const button = (label: string) =>
  [...document.querySelectorAll("button")].find(
    (one) => (one.getAttribute("aria-label") ?? one.textContent?.trim()) === label,
  );
const header = () => document.querySelector("main header")?.textContent ?? "";

async function start(folder: Folder) {
  const backend = new Backend();
  current = folder;
  backend.replies.chat_open = () => viewOf({ folder: current });
  backend.replies.session_list = () => [entryOf(SESSION, { folder: current })];
  listed = [];
  backend.replies.editor_list = (args) => {
    listed.push(args);
    return { entries: [], cut: false };
  };
  app = mount(App, { target: document.body });
  // The header names the folder once the chat is open.
  await vi.waitFor(() => expect(header()).toContain(folder.kind === "home" ? "Home" : folderName(folder.path)));
  await vi.waitFor(() => expect(document.body.textContent).toContain("What would you like to do?"));
}

test.each([
  ["a Home chat", { kind: "home" as const, path: "/home/user", missing: false }],
  ["a chat whose folder is gone", project("gone", { missing: true })],
])("%s has no Files button", async (_, folder) => {
  await start(folder);
  expect(button("Files")).toBeUndefined();
});

test("a project's chat opens its files beside it, and back leads to the chat", async () => {
  await start(project("moonseed"));
  button("Files")!.click();
  await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  await vi.waitFor(() => expect(listed).toContainEqual({ session: SESSION, folder: "" }));
  expect(document.querySelector("h1")?.textContent).toBe("Files of moonseed");
  // "Editor" in the sidebar is marked as the page that is open.
  expect(document.querySelector("nav[aria-label=Sections] [aria-current]")?.textContent).toBe("Editor");
  button("Back to chat")!.click();
  flushSync();
  await vi.waitFor(() => expect(document.activeElement?.tagName).toBe("TEXTAREA"));
});

test("text left unsaved in the editor is named on the button after going back", async () => {
  await start(project("moonseed"));
  button("Files")!.click();
  await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  const files = filesOf(SESSION, project("moonseed").path);
  void files.open("a.ts");
  files.edit("a.ts", "mine");
  button("Back to chat")!.click();
  await vi.waitFor(() => expect(button("Files· unsaved")).toBeTruthy());
});

test("another section takes the editor's place without an error, and back again", async () => {
  await start(project("moonseed"));
  button("Files")!.click();
  await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  const nav = (label: string) =>
    [...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")]
      .find((one) => one.textContent?.trim() === label)!
      .click();
  nav("Notifications");
  await vi.waitFor(() => expect(button("Back to chat")).toBeUndefined());
  nav("Chat");
  await vi.waitFor(() => expect(button("Files")).toBeTruthy());
});

test("Editor in the sidebar opens a project chat's files, and marks unsaved text", async () => {
  await start(project("moonseed"));
  const editor = () =>
    [...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")].find(
      (one) => one.textContent === "Editor",
    )!;
  editor().click();
  await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  const files = filesOf(SESSION, project("moonseed").path);
  void files.open("a.ts");
  files.edit("a.ts", "mine");
  flushSync();
  expect(editor().dataset.mark).toBe("unsaved");
});

test.each([
  ["Editor", "the editor"],
  ["Sessions", "the text box"],
])("a chat started in the panel that %s opened leads to %s", async (opener, to) => {
  const backend = new Backend();
  const home: Folder = { kind: "home", path: "/home/user", missing: false };
  backend.replies.chat_open = ({ session }) =>
    viewOf(session === SESSION + 1 ? { session: SESSION + 1, folder: project("moonseed") } : { folder: home });
  backend.replies.session_list = () => [
    entryOf(SESSION, { folder: home }),
    entryOf(SESSION + 2, { title: "Forest", folder: project("moonseed") }),
  ];
  backend.replies.session_new = () => SESSION + 1;
  backend.replies.editor_list = () => ({ entries: [], cut: false });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(button("New session in moonseed")).toBeTruthy());
  // As a real press does, and unlike click(), the button gets the focus first.
  const press = (label: string) => {
    button(label)!.focus();
    button(label)!.click();
  };
  press(opener);
  await vi.waitFor(() => expect(document.querySelector("[role=dialog]")?.closest("[hidden]")).toBeNull());
  press("New session in moonseed");
  if (to === "the editor") await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  else await vi.waitFor(() => expect(document.activeElement?.tagName).toBe("TEXTAREA"));
  forgetFiles(SESSION + 1);
});

test("Editor without a project chat asks for one, and opens its files once chosen", async () => {
  const backend = new Backend();
  backend.replies.chat_open = ({ session }) =>
    viewOf(session === SESSION + 1 ? { session: SESSION + 1, folder: project("moonseed") } : { folder: { kind: "home", path: "/home/user", missing: false } });
  backend.replies.session_list = () => [
    entryOf(SESSION, { folder: { kind: "home", path: "/home/user", missing: false } }),
    entryOf(SESSION + 1, { title: "Forest", folder: project("moonseed") }),
  ];
  backend.replies.editor_list = () => ({ entries: [], cut: false });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(header()).toContain("Home"));
  [...document.querySelectorAll<HTMLElement>("nav[aria-label=Sections] button")]
    .find((one) => one.textContent === "Editor")!
    .click();
  await vi.waitFor(() => expect(document.querySelector("[role=dialog]")?.textContent).toContain("project folder"));
  document.querySelector<HTMLElement>(`[data-session="${SESSION + 1}"]`)!.click();
  await vi.waitFor(() => expect(button("Back to chat")).toBeTruthy());
  forgetFiles(SESSION + 1);
});

test("unsaved text is named on the Files button and in the question about deleting", async () => {
  await start(project("moonseed"));
  const files = filesOf(SESSION, project("moonseed").path);
  void files.open("a.ts");
  files.edit("a.ts", "mine");
  flushSync();
  expect(button("Files· unsaved")).toBeTruthy();
  button("Delete chat: New session")!.click();
  await vi.waitFor(() => expect(document.querySelector("dialog")?.textContent).toContain("you have not saved"));
});

test("a chat whose folder is changed shows its unsaved text in the new one", async () => {
  await start(project("moonseed"));
  const files = filesOf(SESSION, project("moonseed").path);
  void files.open("a.ts");
  files.edit("a.ts", "mine");
  current = project("harbour");
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(header()).toContain("harbour"));
  await vi.waitFor(() => expect(filesOf(SESSION, project("harbour").path).tabs[0]?.text).toBe("mine"));
  expect(files.tabs).toHaveLength(0);
});
