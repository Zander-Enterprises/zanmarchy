// Tests for forgetting a chosen folder, in the whole app: where it is offered,
// what the question says, that only its own button says yes, and what is sent.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, project, PROJECTS, SESSION, viewOf } from "../chat/fixtures/backend";
import type { Folder, PickedProject, SessionView } from "../chat/protocol";
import * as files from "../editor/files.svelte";

const OTHER = SESSION + 1;
const SITE: PickedProject = { kind: "picked", project: 7, path: "/home/user/work/site" };
const SITE_FOLDER: Folder = { kind: "project", path: SITE.path, missing: false, picked: SITE.project };
const chatThere = (more: Partial<SessionView> = {}) => entryOf(OTHER, { title: "Fix the page", folder: SITE_FOLDER, ...more });

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const select = () => $<HTMLSelectElement>("select") as HTMLSelectElement;
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim().startsWith(label));
const offered = () => [...select().options].map((option) => option.textContent);
const dialog = () => $("dialog");
const dialogText = () => dialog()?.textContent?.replace(/\s+/g, " ") ?? "";
const named = () => [...document.querySelectorAll("dialog li")].map((item) => item.textContent);

function click(label: string) {
  const found = button(label);
  if (!found) throw new Error(`no button "${label}"`);
  found.focus();
  found.click();
  flushSync();
}

/** The app with these chats, the first of them open. The backend forgets as asked. */
async function show(list: SessionView[]): Promise<Backend> {
  const backend = new Backend();
  let picked = [SITE];
  backend.replies.session_list = () => list;
  backend.replies.chat_open = ({ session }) => {
    const id = typeof session === "number" ? session : (list[0]?.session ?? SESSION);
    const folder = list.find((entry) => entry.session === id)?.folder;
    return viewOf({ session: id, ...(folder && { folder }) });
  };
  backend.replies.project_list = () => ({ path: PROJECTS, real: PROJECTS, names: ["app"], left_out: 0, picked });
  backend.replies.project_forget = () => {
    picked = [];
    return null;
  };
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

/** "New session" with the chosen folder picked in its list. */
async function pickSite() {
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  select().value = "/picked/7";
  select().dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}

async function ask() {
  click("Forget this folder…");
  await vi.waitFor(() => expect(dialog()).not.toBeNull());
  flushSync();
}

test("only a chosen folder can be forgotten", async () => {
  await show([entryOf(SESSION)]);
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  for (const value of ["/home", "app"]) {
    select().value = value;
    select().dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(button("Forget this folder…")).toBeUndefined();
  }
});

test("the question starts on Cancel, Enter gives no yes, and Cancel and Escape change nothing", async () => {
  const backend = await show([entryOf(SESSION)]);
  await pickSite();
  await ask();
  expect(document.activeElement).toBe(button("Cancel"));
  expect(dialog()?.querySelector("code")?.textContent).toBe(SITE.path);
  expect(dialogText()).toContain("No file and no chat is deleted.");
  expect(dialogText()).not.toContain("These chats work there");
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  button("Forget folder")?.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(true);
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  button("Cancel")?.dispatchEvent(held);
  expect(held.defaultPrevented).toBe(true);

  // "Cancel" of the question, not of the form behind it.
  dialog()?.querySelector("button")?.click();
  flushSync();
  expect(dialog()).toBeNull();
  await new Promise((done) => setTimeout(done));
  // Nothing was forgotten, so the form doesn't take the focus to its list.
  expect(document.activeElement).not.toBe(select());
  await ask();
  dialog()?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  flushSync();
  expect(dialog()).toBeNull();
  // The form behind it stays.
  expect(offered()).toContain(SITE.path);
  expect(backend.changes).toEqual([]);
});

test("the yes forgets the folder the backend listed, and it is offered no more", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  await pickSite();
  await ask();
  click("Forget folder");
  await vi.waitFor(() => expect(offered()).toEqual(["Choose a folder", "Home (broad access)", "app"]));
  expect(backend.changes).toEqual([{ command: "project_forget", args: { project: 7, bound: [] } }]);
  expect(dialog()).toBeNull();
  expect(document.activeElement).toBe(select());
  expect(button("Start session")?.disabled).toBe(true);
});

test("the chats of the folder are named before the yes, and the open one then says it can't be used", async () => {
  const list = [chatThere(), entryOf(SESSION)];
  const backend = await show(list);
  const forget = backend.replies.project_forget!;
  backend.replies.project_forget = (args) => {
    const why = "not a folder you allow for chats";
    list[0] = chatThere({ folder: { ...SITE_FOLDER, picked: undefined, missing: true, problem: why } });
    return forget(args);
  };
  await pickSite();
  await ask();
  expect(named()).toEqual(["“Fix the page”"]);
  expect(dialogText()).toContain("They keep their history");
  expect(dialogText()).not.toContain("not saved");
  click("Forget folder");
  await vi.waitFor(() => expect(document.body.textContent).toContain("This conversation's folder can't be used"));
  expect(document.body.textContent).toContain("not a folder you allow for chats");
  expect(button("Relink…")).toBeDefined();
  expect(backend.changes).toEqual([{ command: "project_forget", args: { project: 7, bound: [OTHER] } }]);
});

test("the chats are read anew for the question", async () => {
  const list = [entryOf(SESSION)];
  await show(list);
  await pickSite();
  list.push(chatThere());
  await ask();
  expect(named()).toEqual(["“Fix the page”"]);
});

test.each(["answering", "asking"] as const)("while a chat there is %s there is no yes", async (doing) => {
  await show([entryOf(SESSION), chatThere({ doing })]);
  await pickSite();
  await ask();
  expect(named()).toEqual(["“Fix the page”"]);
  expect(dialogText()).toContain("Stop the answer first");
  expect(button("Forget folder")).toBeUndefined();
});

test("unsaved changes in a chat of the folder are named", async () => {
  vi.spyOn(files, "unsavedOf").mockImplementation((session) => session === OTHER);
  await show([entryOf(SESSION), chatThere()]);
  await pickSite();
  await ask();
  expect(dialogText()).toContain("Changes to files there that you have not saved can't be saved");
});

test("a refusal is said in the question, which then shows the chats as they are now", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  backend.replies.project_forget = () => {
    list.push(chatThere());
    return Promise.reject({ kind: "changed", message: "the chats in that folder changed \u{202e}" });
  };
  await pickSite();
  await ask();
  click("Forget folder");
  await vi.waitFor(() =>
    expect($("dialog [role=alert]")?.textContent).toContain(
      "Nothing was changed: the chats in that folder changed \\u{202e}",
    ),
  );
  expect(named()).toEqual(["“Fix the page”"]);
  expect(document.activeElement).toBe(button("Cancel"));
});

test("a folder offered for a relink can be forgotten there too", async () => {
  const gone = entryOf(SESSION, { folder: project("old", { missing: true }) });
  const backend = await show([gone]);
  click("Relink…");
  const relink = () => $<HTMLSelectElement>("[aria-label='Relink the folder'] select") as HTMLSelectElement;
  await vi.waitFor(() => expect(relink().options.length).toBe(3));
  relink().value = "/picked/7";
  relink().dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
  await ask();
  click("Forget folder");
  await vi.waitFor(() =>
    expect([...relink().options].map((option) => option.textContent)).toEqual(["Choose a folder", "app"]),
  );
  expect(document.activeElement).toBe(relink());
  expect(backend.changes).toEqual([{ command: "project_forget", args: { project: 7, bound: [] } }]);
});

test("a folder just chosen for a relink and then forgotten is not offered", async () => {
  const gone = entryOf(SESSION, { folder: project("old", { missing: true }) });
  const backend = await show([gone]);
  backend.replies.project_choose = () => SITE;
  click("Relink…");
  await vi.waitFor(() => expect(button("Choose a folder…")).toBeDefined());
  click("Choose a folder…");
  await vi.waitFor(() => expect(button("Forget this folder…")).toBeDefined());
  await ask();
  click("Forget folder");
  const relink = () => $<HTMLSelectElement>("[aria-label='Relink the folder'] select") as HTMLSelectElement;
  await vi.waitFor(() => expect([...relink().options].map((o) => o.textContent)).toEqual(["Choose a folder", "app"]));
});
