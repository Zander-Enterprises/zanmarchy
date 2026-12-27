// Tests for projects chosen with the system's folder chooser, in the whole app:
// the button in "New session", the folder under the composer, and that the page
// names a chosen folder by its number and never by its path.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Backend, entryOf, project, PROJECTS, SESSION, viewOf } from "../chat/fixtures/backend";
import type { Folder, PickedProject, SessionView } from "../chat/protocol";
import { pickOf } from "./sessions.svelte";

const OTHER = SESSION + 1;
const SITE: PickedProject = { kind: "picked", project: 7, path: "/home/user/work/site" };
const SITE_FOLDER: Folder = { kind: "project", path: SITE.path, missing: false, picked: SITE.project };
/** What the page must send for it: the number, without the path. */
const SITE_PICK = { kind: "picked", project: 7 };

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
const notice = () => $("[data-folder-notice]")?.textContent;
const folderButton = () => $<HTMLButtonElement>("[data-folder-notice] button") as HTMLButtonElement;
const described = (on: Element | null | undefined) =>
  document.getElementById(on?.getAttribute("aria-describedby") ?? "")?.textContent?.trim();

/** The app with these sessions, the first of them open, and one chosen project. */
async function show(list: SessionView[]): Promise<Backend> {
  const backend = new Backend();
  backend.replies.session_list = () => list;
  backend.replies.chat_open = ({ session }) => {
    const id = typeof session === "number" ? session : (list[0]?.session ?? SESSION);
    const folder = list.find((entry) => entry.session === id)?.folder;
    return viewOf({ session: id, ...(folder && { folder }) });
  };
  backend.replies.project_list = () => ({ path: PROJECTS, real: PROJECTS, names: ["app"], left_out: 0, picked: [SITE] });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

/** Has the backend start a session in the chosen folder. */
function startsInSite(backend: Backend, list: SessionView[]) {
  backend.replies.session_new = () => {
    list.unshift(entryOf(OTHER, { folder: SITE_FOLDER }));
    return OTHER;
  };
}

function click(label: string) {
  const found = button(label);
  if (!found) throw new Error(`no button "${label}"`);
  found.focus();
  found.click();
  flushSync();
}

async function openForm() {
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  flushSync();
}

test("a folder from the system's chooser starts a session there, named by its number", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  let asked = 0;
  backend.replies.project_choose = () => {
    asked += 1;
    return SITE;
  };
  startsInSite(backend, list);
  await openForm();
  click("Choose a folder…");
  await vi.waitFor(() => expect(notice()).toContain("/home/user/work/site"));
  expect(asked).toBe(1);
  expect(backend.changes).toEqual([{ command: "session_new", args: { folder: SITE_PICK, drafts: [] } }]);
  expect(select()).toBeNull();
});

test("a chosen folder that is in the projects folder starts a session by its name", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  backend.replies.project_choose = () => ({ kind: "project", name: "app" });
  backend.replies.session_new = () => {
    list.unshift(entryOf(OTHER, { folder: project("app") }));
    return OTHER;
  };
  await openForm();
  click("Choose a folder…");
  await vi.waitFor(() => expect(notice()).toContain("Projects/app"));
  expect(backend.changes).toEqual([
    { command: "session_new", args: { folder: { kind: "project", name: "app" }, drafts: [] } },
  ]);
});

test("closing the system's chooser starts nothing and leaves the form", async () => {
  const backend = await show([entryOf(SESSION)]);
  let asked = 0;
  backend.replies.project_choose = () => {
    asked += 1;
    return null;
  };
  await openForm();
  click("Choose a folder…");
  await vi.waitFor(() => expect(asked).toBe(1));
  await vi.waitFor(() => expect(button("Choose a folder…")?.disabled).toBe(false));
  expect(backend.changes).toEqual([]);
  expect(select()).not.toBeNull();
  expect($("[role=alert]")).toBeNull();
});

test("a folder that can't be a project is said in the form, and nothing starts", async () => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.project_choose = () =>
    Promise.reject({ kind: "refused", message: "/home/user is your home folder or holds it" });
  await openForm();
  click("Choose a folder…");
  await vi.waitFor(() =>
    expect($("[aria-label='New session'] [role=alert]")?.textContent).toContain(
      "No session was started: /home/user is your home folder or holds it",
    ),
  );
  expect(backend.changes).toEqual([]);
});

test("a folder chosen before is offered in the list by its path and started by its number", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  startsInSite(backend, list);
  await openForm();
  expect([...select().options].map((option) => option.textContent)).toEqual([
    "Home (broad access)",
    "app",
    "/home/user/work/site",
  ]);
  select().value = "/picked/7";
  select().dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
  expect(described(button("Start session"))).toBe("Works in /home/user/work/site.");
  click("Start session");
  await vi.waitFor(() => expect(notice()).toContain("/home/user/work/site"));
  expect(backend.changes).toEqual([{ command: "session_new", args: { folder: SITE_PICK, drafts: [] } }]);
});

test("the folder under the composer leads to the chooser and to a new chat, not to another folder for this one", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  backend.replies.project_choose = () => SITE;
  startsInSite(backend, list);
  expect(folderButton().textContent).toContain("Home · Broad access");
  expect(folderButton().title).toBe("Choose another folder, for a new chat there");
  folderButton().click();
  await vi.waitFor(() => expect(notice()).toContain("/home/user/work/site"));
  // A new session, and nothing that changes the folder of the one that was open.
  expect(backend.changes).toEqual([{ command: "session_new", args: { folder: SITE_PICK, drafts: [] } }]);
});

test("a second press on the folder while the chooser is open asks for no second chooser", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  let asked = 0;
  let answer: (folder: PickedProject) => void = () => {};
  backend.replies.project_choose = () => {
    asked += 1;
    return new Promise<PickedProject>((done) => (answer = done));
  };
  startsInSite(backend, list);
  folderButton().click();
  folderButton().click();
  await new Promise((done) => setTimeout(done));
  expect(asked).toBe(1);
  answer(SITE);
  await vi.waitFor(() => expect(notice()).toContain("/home/user/work/site"));
  expect(backend.changes.length).toBe(1);
  // Once it has closed, the folder can be pressed again.
  folderButton().click();
  await vi.waitFor(() => expect(asked).toBe(2));
});

test("the folder under the composer says why no chat was started, and says nothing when the chooser is closed", async () => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.project_choose = () => null;
  folderButton().click();
  await new Promise((done) => setTimeout(done));
  flushSync();
  expect($("footer[aria-label=Status] [role=alert]")).toBeNull();

  backend.replies.project_choose = () => Promise.reject({ kind: "refused", message: "/mnt/disk is not in your home folder" });
  folderButton().click();
  await vi.waitFor(() =>
    expect($("footer[aria-label=Status] [role=alert]")?.textContent).toContain(
      "No chat was started there: /mnt/disk is not in your home folder",
    ),
  );
  expect(backend.changes).toEqual([]);

  // The next try takes the old reason away.
  backend.replies.project_choose = () => null;
  folderButton().click();
  await vi.waitFor(() => expect($("footer[aria-label=Status] [role=alert]")).toBeNull());
});

test("another session in a folder is asked for by its number if it was chosen, else by its name", () => {
  expect(pickOf({ kind: "home", path: "/home/user", missing: false })).toEqual({ kind: "home" });
  expect(pickOf(project("app"))).toEqual({ kind: "project", name: "app" });
  expect(pickOf(SITE_FOLDER)).toEqual(SITE_PICK);
  // Number 0 is a number too.
  expect(pickOf({ ...SITE_FOLDER, picked: 0 })).toEqual({ kind: "picked", project: 0 });
});
