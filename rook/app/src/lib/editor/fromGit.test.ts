// Tests for the way from a changed file on the Git page to the editor.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, project, PROJECTS, SESSION, viewOf } from "../chat/fixtures/backend";
import { changeOf, lookOf } from "../git/changes/fixtures/backend";
import { MOONSEED, screenOf } from "../git/frame/fixtures/backend";
import { filesOf, forgetFiles } from "./files.svelte";
import { chatHolding, fileOf } from "./fromGit";

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  forgetFiles(SESSION);
  clearMocks();
  document.body.innerHTML = "";
});

/** A Git id: the exact bytes in hex. */
const hex = (text: string) =>
  [...new TextEncoder().encode(text)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
const fileNamed = (path: string, more = {}) => changeOf(path, { path: { shown: path, id: hex(path) }, ...more });
const repository = hex(`${PROJECTS}/moonseed`);

test("a changed file's full path comes from the exact bytes, only while it is there", () => {
  expect(fileOf(repository, fileNamed("src/über.ts"))).toBe(`${PROJECTS}/moonseed/src/über.ts`);
  expect(fileOf(repository, fileNamed("a", { staged: "modified", unstaged: null }))).not.toBeNull();
  // Deleted and then made again is there.
  expect(fileOf(repository, fileNamed("a", { staged: "deleted", unstaged: "untracked" }))).not.toBeNull();
  for (const gone of [
    { unstaged: "deleted" },
    { staged: "deleted", unstaged: null },
    { conflict: "both_deleted", unstaged: null },
    { submodule: true },
  ]) {
    expect(fileOf(repository, fileNamed("a", gone))).toBeNull();
  }
  expect(fileOf(repository, fileNamed("nested/"))).toBeNull();
  expect(fileOf(repository, changeOf("a", { path: { shown: "a", id: "ff" } }))).toBeNull();
});

test("only a chat whose project folder holds the file is taken, the one used last", () => {
  const file = `${PROJECTS}/moonseed/src/a.ts`;
  const chats = [
    entryOf(1),
    entryOf(2, { folder: project("moon") }),
    entryOf(3, { folder: project("moonseed", { missing: true }) }),
    entryOf(4, { folder: { kind: "home", path: PROJECTS, missing: false } }),
    entryOf(5, { folder: project("moonseed") }),
    entryOf(6, { folder: project("moonseed") }),
  ];
  expect(chatHolding(chats, file)).toEqual({ session: 5, path: "src/a.ts" });
  expect(chatHolding(chats.slice(0, 4), file)).toBeNull();
});

const button = (label: string) =>
  [...document.querySelectorAll("button")].find((one) => one.textContent?.trim() === label);

/** The whole app on the Git page, with one changed file chosen. */
async function chooseFile(chatFolder: string) {
  const backend = new Backend();
  const folder = project(chatFolder);
  backend.replies.chat_open = () => viewOf({ folder });
  backend.replies.session_list = () => [entryOf(SESSION, { folder })];
  const repo = { ...MOONSEED, id: repository };
  backend.replies.git_look = () => screenOf([repo], "forgejo", repo);
  backend.replies.git_changes_look = () => lookOf([fileNamed("src/a.ts")]);
  for (const waits of ["git_changes_file", "git_sync_look", "git_merge_state"]) {
    backend.replies[waits] = () => new Promise(() => {});
  }
  backend.replies.editor_list = () => ({ entries: [], cut: false });
  backend.replies.editor_open = () => ({ kind: "text", text: "mine", stamp: "1" });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.body.textContent).toContain("What would you like to do?"));
  button("Git")!.click();
  flushSync();
  const listed = () =>
    [...document.querySelectorAll("button")].find((one) => one.textContent?.includes("a.ts"));
  await vi.waitFor(() => expect(listed()).toBeTruthy());
  listed()!.click();
  await vi.waitFor(() => expect(document.body.textContent).toContain("Reading the file"));
  return { folder };
}

test("Open in the editor leads to the files of the chat that holds the file, with it open", async () => {
  const { folder } = await chooseFile("moonseed");
  button("Open in the editor")!.click();
  await vi.waitFor(() => expect(document.querySelector("h1")?.textContent).toBe("Files of moonseed"));
  const files = filesOf(SESSION, folder.path);
  expect(files.active).toBe("src/a.ts");
  await vi.waitFor(() => expect(document.activeElement?.shadowRoot).toBeTruthy());
});

test("Open in the editor is not offered when no chat's folder holds the file", async () => {
  await chooseFile("harbour");
  expect(button("Open in the editor")).toBeUndefined();
});
