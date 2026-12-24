// Tests for the sessions in the sidebar, in the whole app: starting one in a
// folder, going from one to another, and relinking one whose folder has gone.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import {
  answer,
  Backend,
  endOf,
  entryOf,
  later,
  project,
  PROJECTS,
  question,
  SESSION,
  viewOf,
} from "../chat/fixtures/backend";
import type { ChatView, SessionView } from "../chat/protocol";

const OTHER = SESSION + 1;

let app: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  vi.restoreAllMocks();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const select = () => $<HTMLSelectElement>("select") as HTMLSelectElement;
const rows = () => [...document.querySelectorAll<HTMLButtonElement>("[aria-label=Sessions] li button")];
const row = (at: number) => rows()[at] as HTMLButtonElement;
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim().startsWith(label));
const notice = () => $("[data-folder-notice]")?.textContent;
const news = () => $("section[aria-label=Composer] .actions [role=status]")?.textContent;
const trail = () => $("main header")?.textContent;

/** The app with these sessions, the first of them open. */
async function show(list: SessionView[], views: Record<number, Partial<ChatView>> = {}): Promise<Backend> {
  const backend = new Backend();
  backend.replies.session_list = () => list;
  backend.replies.chat_open = ({ session }) => {
    const id = typeof session === "number" ? session : (list[0]?.session ?? SESSION);
    const folder = list.find((entry) => entry.session === id)?.folder;
    return viewOf({ session: id, ...(folder && { folder }), ...views[id] });
  };
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  await vi.waitFor(() => expect(rows().length).toBe(Math.min(list.length, 50)));
  flushSync();
  return backend;
}

function click(label: string) {
  const found = button(label);
  if (!found) throw new Error(`no button "${label}"`);
  found.focus();
  found.click();
  flushSync();
}

function type(text: string) {
  box().value = text;
  box().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

function choose(value: string) {
  select().value = value;
  select().dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}

function press(on: Element | null, key: string) {
  on?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  flushSync();
}

/** Clicks a session and waits until it is open. */
async function goTo(at: number) {
  row(at).focus();
  row(at).click();
  await vi.waitFor(() => expect(row(at).getAttribute("aria-current")).toBe("true"));
  flushSync();
}

/** Holds the clock that `send` looks at. Returns a function that moves it on. */
function heldClock(): (ms: number) => void {
  let now = 5000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  return (ms) => (now += ms);
}

const projects = (names: string[], left_out = 0) => ({ path: PROJECTS, real: PROJECTS, names, left_out });

/** The folders in the list, from top to bottom, and the button with this name. */
const heads = () => [...document.querySelectorAll<HTMLButtonElement>("[aria-label=Sessions] [aria-expanded]")];
const named = (label: string) => $<HTMLButtonElement>(`[aria-label="${label}"]`);
/** What an element's aria-describedby points to. */
const described = (on: Element | null | undefined) =>
  document.getElementById(on?.getAttribute("aria-describedby") ?? "")?.textContent;

const twoSessions = () => [
  entryOf(SESSION, { title: "Fix the bar" }),
  entryOf(OTHER, { title: "Read this", folder: project("app") }),
];

test("the list shows each session under its folder, with what it does", async () => {
  await show([
    entryOf(1, { title: "a\u202eb <b>x</b>" }),
    entryOf(2, { folder: project("app"), doing: "answering" }),
    entryOf(3, { title: "c", folder: project("gone", { missing: true }), doing: "asking" }),
    entryOf(4, { title: "d", folder: project("link", { missing: true, problem: "it is a link" }) }),
  ]);
  const texts = rows().map((entry) => [...entry.querySelectorAll("span")].map((span) => span.textContent));
  expect(texts).toEqual([
    ["a\\u{202e}b <b>x</b>"],
    ["New session", "Answering"],
    ["c", "Folder missing · Waits for permission"],
    ["d", "Folder can't be used"],
  ]);
  expect(heads().map((head) => head.querySelector(".name")?.textContent)).toEqual(["Home", "app", "gone", "link"]);
  expect(heads()[0]?.textContent).toContain("Broad access");
  // Nothing can start in a folder that can't be used.
  expect(named("New session in app")).not.toBeNull();
  expect(named("New session in gone")).toBeNull();
  expect(named("New session in link")).toBeNull();
  expect(rows().map((entry) => entry.getAttribute("aria-current"))).toEqual(["true", null, null, null]);
  expect($("[aria-label=Sessions] b")).toBeNull();
  expect(trail()).toContain("a\\u{202e}b");
});

test("Home comes first, then the projects, and their sessions, by last use", async () => {
  await show([
    entryOf(1, { title: "b1", folder: project("b") }),
    entryOf(2, { title: "h1" }),
    entryOf(3, { title: "a1", folder: project("a") }),
    entryOf(4, { title: "b2", folder: project("b") }),
    entryOf(5, { title: "h2" }),
  ]);
  const lists = [...document.querySelectorAll("[aria-label=Sessions] ul")].map((list) => [
    list.getAttribute("aria-label"),
    ...[...list.querySelectorAll(".name")].map((name) => name.textContent),
  ]);
  expect(lists).toEqual([
    ["Home", "h1", "h2"],
    ["b", "b1", "b2"],
    ["a", "a1"],
  ]);
  heads()[1]?.click();
  flushSync();
  expect(heads()[1]?.getAttribute("aria-expanded")).toBe("false");
  expect(rows().map((entry) => entry.textContent?.trim())).toEqual(["h1", "h2", "a1"]);
  // The open session is hidden, and Tab still finds the list.
  expect(document.querySelectorAll("[aria-label=Sessions] [role=group] [tabindex='0']").length).toBe(1);
});

test("a closed folder opens when one of its sessions comes on the screen, and only then", async () => {
  const list = twoSessions();
  const backend = await show(list);
  const isOpen = () => heads()[1]?.getAttribute("aria-expanded");
  heads()[1]?.click();
  flushSync();
  expect(isOpen()).toBe("false");
  backend.replies.session_new = () => OTHER;
  named("New session in app")?.click();
  await vi.waitFor(() => expect(isOpen()).toBe("true"));
  // A newer list doesn't undo what the owner closed.
  heads()[1]?.click();
  flushSync();
  list[1] = entryOf(OTHER, { title: "Newer", folder: project("app") });
  list.push(entryOf(OTHER + 1, { folder: project("last") }));
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(heads().length).toBe(3));
  expect(isOpen()).toBe("false");
});

test("a project's own button starts a session there at once", async () => {
  const list = twoSessions();
  const backend = await show(list);
  type("kept");
  backend.replies.session_new = () => {
    list.unshift(entryOf(OTHER + 1, { folder: project("app") }));
    return OTHER + 1;
  };
  named("New session in app")?.focus();
  named("New session in app")?.click();
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(backend.changes).toEqual([
    { command: "session_new", args: { folder: { kind: "project", name: "app" }, drafts: [SESSION] } },
  ]);
  expect(notice()).toContain("Projects/app");
  expect(box().value).toBe("");
  expect(select()).toBeNull();
});

test("a project that went away before its button was pressed is reported", async () => {
  const list = twoSessions();
  const backend = await show(list);
  backend.replies.session_new = () => {
    list[1] = entryOf(OTHER, { folder: project("app", { missing: true }) });
    return Promise.reject({ kind: "folder_missing", message: "app is gone" });
  };
  named("New session in app")?.click();
  await vi.waitFor(() => expect($("[aria-label=Sessions] [role=alert]")?.textContent).toContain("app is gone"));
  await vi.waitFor(() => expect(named("New session in app")).toBeNull());
  expect(backend.count("chat_open")).toBe(1);
});

test("a list that can't be read says why and can be asked for again", async () => {
  const backend = await show([]);
  backend.replies.session_list = () => Promise.reject({ kind: "store", message: "the disk is full" });
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect($("[aria-label=Sessions] [role=alert]")?.textContent).toContain("the disk is full"));
  backend.replies.session_list = () => [entryOf(SESSION)];
  click("Try again");
  await vi.waitFor(() => expect(rows().length).toBe(1));
  expect($("[aria-label=Sessions] [role=alert]")).toBeNull();
});

test("broad access is said all the time in a Home session, and only there", async () => {
  const backend = await show(twoSessions());
  expect(notice()).toContain("Home · Broad access");
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  flushSync();
  expect(notice()).toContain("Home · Broad access");
  await backend.tell(endOf(2));
  await goTo(1);
  expect(notice()).toContain("/home/user/Documents/Projects/app · Project folder");
  expect(news()).toBe("Opened Read this, in project folder /home/user/Documents/Projects/app.");
  await goTo(0);
  expect(notice()).toContain("Home · Broad access");
  expect(news()).toBe("Opened Fix the bar, in Home, with broad access.");
});

test("a new session starts in Home unless a project is chosen", async () => {
  const list = [entryOf(SESSION)];
  const backend = await show(list);
  // Projects is a link here, so its real path is shown.
  backend.replies.project_list = () => ({ ...projects(["app", "b"], 2), real: "/mnt/disk/work" });
  backend.replies.session_new = () => {
    list.unshift(entryOf(OTHER, { folder: project("b") }));
    return OTHER;
  };
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  flushSync();
  expect(document.activeElement).toBe(select());
  const form = () => $("[aria-label='New session']")?.textContent;
  expect([...select().options].map((option) => option.textContent)).toEqual(["Home (broad access)", "app", "b"]);
  expect(form()).toContain("Broad access: a Home session works in your whole home folder.");
  expect(form()).toMatch(/Not offered: 2\s+entries/);
  expect(described(select())).toContain("Not offered: 2");
  expect(described(button("Start session"))).toContain("Broad access");
  choose("b");
  expect(described(button("Start session"))).toBe("Works in /mnt/disk/work/b.");
  click("Start session");
  await vi.waitFor(() => expect(notice()).toContain("Projects/b"));
  expect(backend.changes).toEqual([
    { command: "session_new", args: { folder: { kind: "project", name: "b" }, drafts: [] } },
  ]);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  expect(select()).toBeNull();
});

test("Home is asked for by name", async () => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.session_new = () => OTHER;
  click("New session");
  click("Start session");
  await vi.waitFor(() => expect(backend.changes.length).toBe(1));
  expect(backend.changes[0]?.args).toEqual({ folder: { kind: "home" }, drafts: [] });
});

test("a project that went away before the start isn't replaced by Home", async () => {
  const backend = await show([entryOf(SESSION)]);
  let names = ["app"];
  backend.replies.project_list = () => projects(names);
  backend.replies.session_new = () => Promise.reject({ kind: "folder_missing", message: "app is gone" });
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(2));
  choose("app");
  names = [];
  click("Start session");
  await vi.waitFor(() => expect($("[aria-label='New session'] [role=alert]")?.textContent).toContain("app is gone"));
  await vi.waitFor(() => expect(button("Start session")?.disabled).toBe(true));
  expect(select().selectedOptions[0]?.textContent).toBe("Choose a folder");
  expect(backend.count("chat_open")).toBe(1);
});

test("without a Projects folder the picker says why and still offers Home", async () => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.project_list = () => Promise.reject({ kind: "folder_missing", message: "no Projects folder" });
  click("New session");
  await vi.waitFor(() => expect($("[aria-label='New session']")?.textContent).toContain("no Projects folder"));
  expect(button("Start session")?.disabled).toBe(false);
});

test("Escape closes the picker, starts nothing and gives the focus back", async () => {
  const backend = await show([entryOf(SESSION)]);
  click("New session");
  await vi.waitFor(() => expect(document.activeElement).toBe(select()));
  press(select(), "Escape");
  await vi.waitFor(() => expect(document.activeElement).toBe(button("New session")));
  expect(select()).toBeNull();
  expect(backend.changes).toEqual([]);
});

test("unsent text stays with its session and goes to no other", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  type("for the first");
  pass(2000);
  await goTo(1);
  expect(box().value).toBe("");
  expect(row(0).textContent).toContain("Unsent text");
  type("for the second");
  press(box(), "Enter");
  await vi.waitFor(() => expect(box().value).toBe(""));
  expect(backend.calls.filter((call) => call.command === "chat_send")).toEqual([
    { command: "chat_send", args: { session: OTHER, text: "for the second" } },
  ]);
  await goTo(0);
  expect(box().value).toBe("for the first");
});

test("a press on Send right after a session with old text was opened doesn't send it", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  const waiting = [["theirs"]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  await emit("rook://ask");
  await vi.waitFor(() => expect(box().value).toBe("theirs"));
  await goTo(1);
  pass(60_000);
  await goTo(0);
  expect(box().value).toBe("theirs");
  click("Send");
  pass(900);
  click("Send");
  expect(backend.count("chat_send")).toBe(0);
  pass(200);
  click("Send");
  expect(backend.count("chat_send")).toBe(1);
});

test("the owner's own old text isn't sent by an Enter right after the switch either", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  type("mine");
  pass(60_000);
  await goTo(1);
  await goTo(0);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
  pass(1000);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(1);
});

test("text from rook --ask stays in the session that was open, and Enter doesn't send it", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  const waiting = [["theirs"]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  await emit("rook://ask");
  await vi.waitFor(() => expect(box().value).toBe("theirs"));
  await goTo(1);
  expect(box().value).toBe("");
  await goTo(0);
  expect(box().value).toBe("theirs");
  pass(2000);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
});

test("text typed while another session opens stays with the one on the screen", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  const view = later<ChatView>();
  backend.replies.chat_open = () => view.promise;
  row(1).click();
  flushSync();
  type("for the first");
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
  view.resolve(viewOf({ session: OTHER, folder: project("app") }));
  await vi.waitFor(() => expect(box().value).toBe(""));
  expect(row(0).textContent).toContain("Unsent text");
  // The rest of the sentence, typed before the owner saw the switch.
  type(", still");
  pass(900);
  type(", still more");
  pass(900);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
  pass(1000);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(1);
});

test("text typed after a session didn't open is that session's", async () => {
  const backend = await show(twoSessions());
  type("for the first");
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "the disk is full" });
  row(1).click();
  await vi.waitFor(() => expect($("main")?.textContent).toContain("the disk is full"));
  await vi.waitFor(() => expect(box().value).toBe(""));
  type("for the second");
  // Another one is opened instead.
  backend.replies.chat_open = () => viewOf();
  await goTo(0);
  expect(box().value).toBe("for the first");
  expect(row(1).textContent).toContain("Unsent text");
});

test("the list follows an answer in a session that isn't open", async () => {
  const list = twoSessions();
  const backend = await show(list);
  list[1] = entryOf(OTHER, { title: "Read this", folder: project("app"), doing: "answering" });
  await backend.send({ session: OTHER, seq: 1, type: "started", question: null, answer: answer(9) });
  await vi.waitFor(() => expect(row(1).textContent).toContain("Answering"));
  expect(button("Stop")).toBeUndefined();
});

test("many sessions are one stop for Tab, and the arrow keys move between them", async () => {
  await show(Array.from({ length: 120 }, (_, at) => entryOf(at + 1, { title: `s${at + 1}` })));
  const stops = () => [...document.querySelectorAll("[aria-label=Sessions] [role=group] button[tabindex='0']")];
  expect(stops()).toEqual([row(0)]);
  row(0).focus();
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(row(1));
  expect(stops()).toEqual([row(1)]);
  press(document.activeElement, "End");
  expect(document.activeElement).toBe(row(49));
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(row(49));
  press(document.activeElement, "Home");
  press(document.activeElement, "ArrowUp");
  expect(document.activeElement).toBe(heads()[0]);
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(named("New session in Home"));
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(row(0));
  // Also when their folder is closed.
  heads()[0]?.click();
  flushSync();
  expect(rows()).toEqual([]);
  click("Show more sessions (70 more)");
  await vi.waitFor(() => expect(rows().length).toBe(100));
  await vi.waitFor(() => expect(document.activeElement).toBe(row(50)));
});

test("a session whose folder has gone can be read and relinked, with both paths shown", async () => {
  const list = [
    entryOf(SESSION, { title: "Old one", folder: project("old", { missing: true }) }),
    entryOf(OTHER, { folder: project("new") }),
  ];
  const messages = [question(1, "hi"), answer(2, { state: "complete", text: "kept" })];
  const backend = await show(list, { [SESSION]: { messages } });
  backend.replies.project_list = () => ({ ...projects(["new"]), real: "/mnt/disk/work" });
  backend.replies.session_relink = () => {
    list[0] = entryOf(SESSION, { title: "Old one", folder: project("new") });
    return null;
  };
  expect(document.querySelector("main")?.textContent).toContain("kept");
  type("next");
  expect(button("Send")?.disabled).toBe(true);

  expect($("[role=alert]")?.textContent).toContain("folder is missing");
  click("Relink…");
  await vi.waitFor(() => expect(select().options.length).toBe(2));
  // The form takes the notice's place and says itself what is missing.
  expect($("[role=alert]")).toBeNull();
  expect($("[aria-label='Relink the folder']")?.textContent).toContain("/home/user/Documents/Projects/old");
  press(select(), "Escape");
  expect($("[role=alert]")?.textContent).toContain("folder is missing");
  click("Relink…");
  await vi.waitFor(() => expect(select().options.length).toBe(2));
  // Home isn't offered, and nothing is chosen for the owner.
  expect([...select().options].map((option) => option.textContent)).toEqual(["Choose a folder", "new"]);
  expect(button("Use the new folder")?.disabled).toBe(true);
  choose("new");
  // All of it is tied to the button that does it.
  const facts = described(button("Use the new folder"))?.replace(/\s+/g, " ");
  expect(facts).toContain("/home/user/Documents/Projects/old");
  expect(facts).toContain("/home/user/Documents/Projects/new");
  expect(facts).toContain("/mnt/disk/work/new");
  expect(facts).toContain("Rook can't tell whether this is the same project");
  expect(facts).toContain("Your next message also gives the model the newest earlier messages.");
  expect(facts).toContain("Another session works in this folder already.");
  click("Use the new folder");
  await vi.waitFor(() => expect(button("Send")?.disabled).toBe(false));
  expect(backend.changes).toEqual([
    {
      command: "session_relink",
      args: { session: SESSION, from: "/home/user/Documents/Projects/old", name: "new" },
    },
  ]);
  expect(notice()).toContain("Projects/new");
  expect(document.querySelector("main")?.textContent).toContain("kept");
  expect(document.activeElement).toBe(box());
  expect(box().value).toBe("next");
});

test("a relink that fails says why and goes back to the choice", async () => {
  const backend = await show([entryOf(SESSION, { folder: project("old", { missing: true }) })]);
  backend.replies.project_list = () => projects(["new"]);
  backend.replies.session_relink = () => Promise.reject({ kind: "refused", message: "not \u202ethis one" });
  click("Relink…");
  await vi.waitFor(() => expect(select().options.length).toBe(2));
  choose("new");
  click("Use the new folder");
  const alert = () => $("[aria-label='Relink the folder'] [role=alert]")?.textContent;
  await vi.waitFor(() => expect(alert()).toContain("Nothing was changed: not \\u{202e}this one"));
  await vi.waitFor(() => expect(document.activeElement).toBe(select()));
});

test("Check again and a message that finds the folder missing read the list again", async () => {
  const list = [entryOf(SESSION, { folder: project("app") })];
  const backend = await show(list);
  list[0] = entryOf(SESSION, { folder: project("app", { missing: true }) });
  backend.replies.chat_send = () => Promise.reject({ kind: "folder_missing", message: "app is gone" });
  type("hi");
  click("Send");
  await vi.waitFor(() => expect(row(0).textContent).toContain("Folder missing"));
  expect(box().value).toBe("hi");
  list[0] = entryOf(SESSION, { folder: project("app") });
  click("Check again");
  await vi.waitFor(() => expect(row(0).textContent).not.toContain("Folder missing"));
});

test("a Home session whose folder is missing can't be relinked", async () => {
  await show([entryOf(SESSION, { folder: { kind: "home", path: "/home/user", missing: true } })]);
  expect(button("Check again")).toBeDefined();
  expect(button("Relink…")).toBeUndefined();
});

test("a Home session from another home folder says so, and a new one can be started", async () => {
  const problem = "your home folder is another one\u200b now";
  await show([entryOf(SESSION, { folder: { kind: "home", path: "/home/old\u202e", missing: true, problem } })]);
  const alert = $("[role=alert]")?.textContent;
  expect(alert).toContain("/home/old\\u{202e}: your home folder is another one\\u{200b} now");
  expect(alert).toContain("To go on, start a new session.");
  expect(row(0).textContent).toContain("Folder can't be used");
  expect(named("New session in Home")).not.toBeNull();
});

test("a folder that goes away or comes back is noticed when the owner is back in the window", async () => {
  const list = [entryOf(SESSION, { folder: project("app") })];
  await show(list);
  type("hi");
  list[0] = entryOf(SESSION, { folder: project("app", { missing: true, problem: "it is a link to /srv" }) });
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("folder can't be used"));
  expect($("[role=alert]")?.textContent).toContain("it is a link to /srv");
  expect(button("Send")?.disabled).toBe(true);
  button("Check again")?.focus();
  list[0] = entryOf(SESSION, { folder: project("app") });
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect($("[role=alert]")).toBeNull());
  expect(button("Send")?.disabled).toBe(false);
  expect(document.activeElement).toBe(box());
});
