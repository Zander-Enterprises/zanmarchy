// Tests for the sessions in the sidebar, in the whole app: starting one in a
// folder, going from one to another, relinking one whose folder has gone, and
// deleting one.
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "../../App.svelte";
import { Drafts } from "../chat/drafts.svelte";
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
  worktree,
} from "../chat/fixtures/backend";
import type { ChatView, PickedProject, SessionView } from "../chat/protocol";
import { groupsOf, Sessions } from "./sessions.svelte";
import { whenOf } from "./when";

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
const rows = () => [...document.querySelectorAll<HTMLButtonElement>("[aria-label=Sessions] [data-session]")];
const row = (at: number) => rows()[at] as HTMLButtonElement;
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim().startsWith(label));
const notice = () => $("[data-folder-notice]")?.textContent;
const news = () => $("section[aria-label=Composer] .actions [role=status]")?.textContent;
const heading = () => $("main .pane h1")?.textContent;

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

const projects = (names: string[], left_out = 0, picked: PickedProject[] = []) => ({
  path: PROJECTS,
  real: PROJECTS,
  names,
  left_out,
  picked,
});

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
  const then = whenOf(0);
  expect(texts).toEqual([
    ["a\\u{202e}b <b>x</b>", then],
    ["New session", `${then} · Answering`],
    ["c", `${then} · Folder missing · Waits for permission`],
    ["d", `${then} · Folder can't be used`],
  ]);
  expect(heads().map((head) => head.querySelector(".name")?.textContent)).toEqual(["Home", "app", "gone", "link"]);
  expect(heads()[0]?.textContent).toContain("Broad access");
  // Nothing can start in a folder that can't be used.
  expect(named("New session in app")).not.toBeNull();
  expect(named("New session in gone")).toBeNull();
  expect(named("New session in link")).toBeNull();
  expect(rows().map((entry) => entry.getAttribute("aria-current"))).toEqual(["true", null, null, null]);
  expect($("[aria-label=Sessions] b")).toBeNull();
  expect(heading()).toContain("a\\u{202e}b");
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
  expect(rows().map((entry) => entry.querySelector(".name")?.textContent)).toEqual(["h1", "h2", "a1"]);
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

test.each([
  ["one", 1, "Not offered: 1 entry there that can't be read, or is a link, or has a name that can't be shown."],
  ["several", 3, "Not offered: 3 entries there that can't be read, or are links, or have a name that can't be shown."],
] as const)("the note about folders not offered is right for %s", async (_, leftOut, note) => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.project_list = () => projects(["app"], leftOut);
  click("New session");
  await vi.waitFor(() => expect(described(select())?.replace(/\s+/g, " ")).toContain(note));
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

test("right after a switch the hint says Send isn't ready yet, until the pause ends", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  type("for the first");
  pass(2000);
  await goTo(1);
  pass(2000);
  await goTo(0);
  expect(box().value).toBe("for the first");
  expect(described(box())).toBe("Send isn't ready yet: the text in the box just changed.");
  click("Send");
  expect(backend.count("chat_send")).toBe(0);
  pass(1200);
  await vi.waitFor(() => expect(described(box())).toBe("Enter sends. Shift+Enter makes a new line."), {
    timeout: 3000,
  });
  click("Send");
  expect(backend.count("chat_send")).toBe(1);
});

test("during the pause after a switch, an answer is said over Send isn't ready yet", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions(), {
    [OTHER]: { messages: [question(1, "hi"), answer(2)] },
  });
  await goTo(1);
  type("for the second");
  pass(2000);
  await goTo(0);
  await goTo(1);
  expect(box().value).toBe("for the second");
  expect(described(box())).toBe("Rook is answering. You can type now and send when it has ended.");
  // Ending the answer before the pause ends shows Send is still held at that moment.
  await backend.send({ session: OTHER, seq: 1, ...endOf(2) });
  flushSync();
  expect(described(box())).toBe("Send isn't ready yet: the text in the box just changed.");
  pass(1200);
  await vi.waitFor(() => expect(described(box())).toBe("Enter sends. Shift+Enter makes a new line."), {
    timeout: 3000,
  });
});

test("a switch while typing also holds Send, and the hint says so over an empty box", async () => {
  const pass = heldClock();
  const backend = await show(twoSessions());
  backend.replies.chat_send = () => 2;
  type("still writ");
  await goTo(1);
  expect(box().value).toBe("");
  expect(described(box())).toBe("Send isn't ready yet: the text in the box just changed.");
  type("ing here");
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
  pass(1200);
  await vi.waitFor(() => expect(described(box())).toBe("Enter sends. Shift+Enter makes a new line."), {
    timeout: 3000,
  });
  press(box(), "Enter");
  expect(backend.calls.slice(-1)).toEqual([{ command: "chat_send", args: { session: OTHER, text: "ing here" } }]);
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
      args: { session: SESSION, from: "/home/user/Documents/Projects/old", folder: { kind: "project", name: "new" } },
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

/** The two sessions, with a backend that takes a deleted one off its list. */
async function showDeletable(views: Record<number, Partial<ChatView>> = {}) {
  const list = twoSessions();
  const backend = await show(list, views);
  backend.replies.session_delete = ({ session }) => {
    const at = list.findIndex((entry) => entry.session === session);
    if (at >= 0) list.splice(at, 1);
    return null;
  };
  return { list, backend };
}

/** Presses the Delete button of the chat with this title, and lets the question fill. */
async function askToDelete(title: string) {
  // A backslash in a written-out title would be an escape in the selector.
  const found = named(`Delete chat: ${title.replace(/\\/g, "\\\\")}`);
  if (!found) throw new Error(`no chat "${title}"`);
  found.focus();
  found.click();
  flushSync();
  await new Promise((done) => setTimeout(done));
  flushSync();
}

test("the question names the files Rook may have left, and offers no yes before it can", async () => {
  const { backend } = await showDeletable();
  const said = later<string[]>();
  backend.replies.session_kept_files = () => said.promise;
  await askToDelete("Read this");
  expect(button("Delete chat")).toBeUndefined();
  expect($("dialog ul")).toBeNull();

  said.resolve(["/p/.rook-write-1", "/p/a\u202eb"]);

  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  expect($("dialog")?.textContent).toContain("The old versions Rook kept of files changed in it are deleted too.");
  expect($("dialog")?.textContent?.replace(/\s+/g, " ")).toContain(
    "Rook may have left these files there. They can hold your own text, so look before you remove them.",
  );
  expect([...document.querySelectorAll("dialog li bdi")].map((file) => file.textContent)).toEqual([
    "/p/.rook-write-1",
    "/p/a\\u{202e}b",
  ]);
});

test("the question of a chat with no old version kept does not speak of old versions", async () => {
  const { backend } = await showDeletable();
  backend.replies.session_holds = () => ({ messages: 2, notes: 0, old_versions: 0 });
  await askToDelete("Read this");
  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  expect($("dialog")?.textContent).not.toContain("old versions");
  expect($("dialog")?.textContent).toContain("The files in its folder stay as they are.");
});

test("the question says so when Rook can't look for its files, and still takes a yes", async () => {
  const { backend } = await showDeletable();
  backend.replies.session_kept_files = () => Promise.reject({ kind: "store", message: "no \u202estore" });
  await askToDelete("Read this");
  expect($("dialog [role=alert]")?.textContent).toBe(
    "Rook couldn't look for files it may have left there: no \\u{202e}store",
  );
  expect($("dialog ul")).toBeNull();
  expect(button("Delete chat")).toBeDefined();
});

/** Has the window read the list again, with the chat "a" as `entry` says. */
function listAnew(list: SessionView[], entry: Partial<SessionView> = {}) {
  list[0] = entryOf(SESSION, { title: "a", ...entry });
  window.dispatchEvent(new Event("focus"));
}

/** Lets an answer begin in the chat "a", with its question open, and end. */
async function answerAndEnd(list: SessionView[]) {
  listAnew(list, { doing: "answering" });
  await vi.waitFor(() => expect($("dialog")?.textContent).toContain("still answering"));
  listAnew(list);
}

test("the files are asked for again whenever an answer ends, and only then", async () => {
  const list = [entryOf(SESSION, { title: "a", doing: "answering" })];
  const backend = await show(list);
  const listed = () => $("dialog li")?.textContent;
  const look = vi.fn((): string[] | Promise<string[]> => []);
  backend.replies.session_kept_files = look;
  await askToDelete("a");

  // The file appears while the answer goes on, after the question opened.
  look.mockReturnValue(["/p/.rook-write-late"]);
  listAnew(list);
  await vi.waitFor(() => expect(listed()).toBe("/p/.rook-write-late"));
  expect(button("Delete chat")).toBeDefined();
  expect(look).toHaveBeenCalledTimes(1);

  // A list read again asks nothing.
  listAnew(list, { title: "b" });
  await vi.waitFor(() => expect($("dialog p")?.textContent).toContain("“b”"));
  expect(look).toHaveBeenCalledTimes(1);
  expect(button("Delete chat")).toBeDefined();

  // Another answer can leave more: no yes until the list is in again.
  const more = later<string[]>();
  look.mockReturnValue(more.promise);
  await answerAndEnd(list);
  await vi.waitFor(() => expect(look).toHaveBeenCalledTimes(2));
  expect(button("Delete chat")).toBeUndefined();
  expect($("dialog ul")).toBeNull();
  more.resolve(["/p/.rook-write-more"]);
  await vi.waitFor(() => expect(listed()).toBe("/p/.rook-write-more"));
});

test.each<[string, (old: ReturnType<typeof later<string[]>>) => void]>([
  ["list", (old) => old.resolve(["/p/old"])],
  ["failure", (old) => old.reject({ kind: "store", message: "late" })],
])("a late %s of an earlier look at the files replaces nothing", async (_, arrive) => {
  const list = [entryOf(SESSION, { title: "a" })];
  const backend = await show(list);
  const old = later<string[]>();
  backend.replies.session_kept_files = () => old.promise;
  await askToDelete("a");
  // An answer begins and ends while the first reply is still out.
  backend.replies.session_kept_files = () => ["/p/new"];
  await answerAndEnd(list);
  await vi.waitFor(() => expect($("dialog li")?.textContent).toBe("/p/new"));

  arrive(old);
  await new Promise((done) => setTimeout(done));
  flushSync();

  expect($("dialog li")?.textContent).toBe("/p/new");
  expect($("dialog [role=alert]")).toBeNull();
});

test("deleting a chat in a worktree says that the worktree stays", async () => {
  const list = [entryOf(SESSION, { title: "a" }), entryOf(OTHER, { title: "b", folder: worktree("app", "fix-it") })];
  const backend = await show(list);
  backend.replies.session_kept_files = () => [];
  await askToDelete("a");
  expect($("dialog")?.textContent).not.toContain("worktree");
  click("Cancel");
  await askToDelete("b");
  expect($("dialog")?.textContent).toContain("Its worktree stays, and you can remove it on the Git page.");
});

test("what a failed look at the files said goes with the next look", async () => {
  const list = [entryOf(SESSION, { title: "a" })];
  const backend = await show(list);
  backend.replies.session_kept_files = () => Promise.reject({ kind: "store", message: "no store" });
  await askToDelete("a");
  expect($("dialog [role=alert]")).not.toBeNull();

  backend.replies.session_kept_files = () => [];
  await answerAndEnd(list);

  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  expect($("dialog [role=alert]")).toBeNull();
});

const dialogText = () => $("dialog")?.textContent?.replace(/\s+/g, " ") ?? "";

test.each([
  [0, 0, "This chat has no messages. Rook can't bring it back.", null],
  [1, 1, "Its 1 message is deleted, and Rook can't bring it back.", "1 note saved from this chat stays in Memory."],
  [
    7,
    3,
    "Its 7 messages are deleted, and Rook can't bring them back.",
    "3 notes saved from this chat stay in Memory.",
  ],
])("the question says that %i messages go and %i notes stay", async (messages, notes, goes, stays) => {
  const { backend } = await showDeletable();
  backend.replies.session_holds = () => ({ messages, notes });
  await askToDelete("Read this");
  expect(dialogText()).toContain(goes);
  if (stays) expect(dialogText()).toContain(stays);
  else expect(dialogText()).not.toContain("in Memory");
  expect(dialogText()).toContain("Backups and disk snapshots made earlier may still hold this chat.");
});

test("there is no yes before the messages are counted, and it carries that number", async () => {
  const { backend } = await showDeletable();
  const counted = later<{ messages: number; notes: number }>();
  backend.replies.session_holds = () => counted.promise;
  await askToDelete("Read this");
  expect(button("Delete chat")).toBeUndefined();
  expect(dialogText()).not.toContain("is deleted, and");
  expect(document.activeElement).toBe(button("Cancel"));

  counted.resolve({ messages: 5, notes: 0 });

  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  click("Delete chat");
  await vi.waitFor(() => expect($("dialog")).toBeNull());
  expect(backend.changes).toEqual([{ command: "session_delete", args: { session: OTHER, messages: 5 } }]);
});

test("a chat that can't be counted can't be deleted, and the question says why", async () => {
  const list = [entryOf(SESSION, { title: "a" })];
  const backend = await show(list);
  backend.replies.session_holds = () => Promise.reject({ kind: "store", message: "no \u202estore" });
  await askToDelete("a");
  expect($("dialog [role=alert]")?.textContent).toBe(
    "Rook couldn't count this chat's messages, so it can't delete it: no \\u{202e}store",
  );
  expect(button("Delete chat")).toBeUndefined();
  expect(dialogText()).not.toContain("are deleted too");

  // The next look, after an answer, can succeed.
  backend.replies.session_holds = () => ({ messages: 4, notes: 0 });
  await answerAndEnd(list);

  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  expect($("dialog [role=alert]")).toBeNull();
  expect(dialogText()).toContain("Its 4 messages are deleted");
});

type Counted = { messages: number; notes: number };

test.each<[string, (old: ReturnType<typeof later<Counted>>) => void]>([
  ["count", (old) => old.resolve({ messages: 1, notes: 0 })],
  ["failure", (old) => old.reject({ kind: "store", message: "late" })],
])("a late %s of an earlier look at the messages replaces nothing", async (_, arrive) => {
  const list = [entryOf(SESSION, { title: "a" })];
  const backend = await show(list);
  const old = later<Counted>();
  backend.replies.session_holds = () => old.promise;
  await askToDelete("a");
  backend.replies.session_holds = () => ({ messages: 4, notes: 0 });
  await answerAndEnd(list);
  await vi.waitFor(() => expect(dialogText()).toContain("Its 4 messages"));

  arrive(old);
  await new Promise((done) => setTimeout(done));
  flushSync();

  expect(dialogText()).toContain("Its 4 messages");
  expect($("dialog [role=alert]")).toBeNull();
});

/** A backend whose first delete finds that messages were added since the question. */
async function showChanged(recount: () => unknown, look: () => unknown = () => []) {
  const { backend } = await showDeletable();
  const drop = backend.replies.session_delete;
  const count = vi.fn((): unknown => ({ messages: 2, notes: 0 }));
  backend.replies.session_holds = count;
  backend.replies.session_delete = () => {
    backend.replies.session_delete = drop as NonNullable<typeof drop>;
    count.mockImplementation(recount);
    backend.replies.session_kept_files = look;
    return Promise.reject({ kind: "changed", message: "messages were added" });
  };
  await askToDelete("Read this");
  button("Delete chat")?.focus();
  // As if the owner had scrolled down to the buttons.
  ($("dialog") as HTMLDialogElement).scrollTop = 50;
  click("Delete chat");
  return { backend, count };
}

test.each<[string, () => unknown, string]>([
  ["names a file left meanwhile", () => ["/p/.rook-write-late"], "/p/.rook-write-late"],
  [
    "says that it can't look for files",
    () => Promise.reject({ kind: "store", message: "no \u202estore" }),
    "couldn't look for files it may have left there: no \\u{202e}store",
  ],
])("a question that is asked again %s", async (_, look, said) => {
  await showChanged(() => ({ messages: 4, notes: 0 }), look);
  await vi.waitFor(() => expect(dialogText()).toContain(said));
  expect(button("Delete chat")).toBeDefined();
});

test("a yes for messages that were added since asks again, from Cancel", async () => {
  const { backend } = await showChanged(() => ({ messages: 4, notes: 0 }));
  await vi.waitFor(() => expect(dialogText()).toContain("Its 4 messages are deleted"));
  expect($("dialog [role=alert]")?.textContent).toContain("Nothing was deleted: messages were added");
  await vi.waitFor(() => expect(document.activeElement).toBe(button("Cancel")));
  expect($("dialog")?.scrollTop).toBe(0);
  expect(rows().length).toBe(2);

  click("Delete chat");

  await vi.waitFor(() => expect($("dialog")).toBeNull());
  expect(backend.changes.map((change) => change.args.messages)).toEqual([2, 4]);
});

test("a chat that can't be counted again can't be deleted", async () => {
  await showChanged(() => Promise.reject({ kind: "store", message: "gone \u202eaway" }));
  await vi.waitFor(() => expect(button("Delete chat")).toBeUndefined());
  expect(dialogText()).toContain("so it can't delete it: gone \\u{202e}away");
  expect(dialogText()).not.toContain("messages are deleted");
});

test("a delete that fails for another reason counts nothing again", async () => {
  const { backend } = await showDeletable();
  const count = vi.fn(() => ({ messages: 2, notes: 0 }));
  backend.replies.session_holds = count;
  backend.replies.session_delete = () => Promise.reject({ kind: "store", message: "full" });
  await askToDelete("Read this");
  button("Delete chat")?.focus();
  click("Delete chat");
  await vi.waitFor(() => expect(dialogText()).toContain("Nothing was deleted: full"));
  expect(count).toHaveBeenCalledTimes(1);
  expect(document.activeElement).toBe(button("Delete chat"));
});

test("deleting a chat asks first, and only a meant yes deletes", async () => {
  const backend = await show([
    entryOf(SESSION, { title: "a\u202eb" }),
    entryOf(OTHER, { title: "Read this", folder: project("a\u202epp") }),
  ]);
  await askToDelete("Read this");
  expect($("dialog h2")?.textContent).toBe("Delete this chat?");
  expect($("dialog p")?.textContent).toBe("“Read this” in a\\u{202e}pp");
  expect([...document.querySelectorAll("dialog p bdi")].map((part) => part.textContent)).toEqual([
    "Read this",
    "a\\u{202e}pp",
  ]);
  expect($("dialog")?.textContent).toContain("The files in its folder stay as they are.");
  expect($("dialog ul")).toBeNull();
  expect($("dialog")?.textContent).not.toContain("unsent text");
  expect(document.activeElement).toBe(button("Cancel"));
  // Enter on the yes button, the rest of a double click and a held Enter do nothing.
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  button("Delete chat")?.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(true);
  button("Delete chat")?.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 2 }));
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  button("Cancel")?.dispatchEvent(held);
  expect(held.defaultPrevented).toBe(true);
  flushSync();
  expect(backend.changes).toEqual([]);
  click("Cancel");
  expect($("dialog")).toBeNull();
  await askToDelete("a\\u{202e}b");
  expect($("dialog bdi")?.textContent).toBe("a\\u{202e}b");
  press($("dialog"), "Escape");
  expect($("dialog")).toBeNull();
  expect(backend.changes).toEqual([]);
  expect(rows().length).toBe(2);
});

test("a yes deletes that chat and its unsent text, and leaves the open one alone", async () => {
  const pass = heldClock();
  const { backend } = await showDeletable();
  await goTo(1);
  type("of the second");
  pass(2000);
  await goTo(0);
  type("of the first");
  const opens = backend.count("chat_open");
  await askToDelete("Read this");
  expect($("dialog")?.textContent).toContain("The unsent text in its box is lost too.");
  click("Delete chat");
  await vi.waitFor(() => expect(news()).toBe("Deleted the chat Read this."));
  flushSync();
  expect(backend.changes).toEqual([{ command: "session_delete", args: { session: OTHER, messages: 2 } }]);
  expect($("dialog")).toBeNull();
  expect(rows().map((entry) => entry.querySelector(".name")?.textContent)).toEqual(["Fix the bar"]);
  expect(backend.count("chat_open")).toBe(opens);
  expect(box().value).toBe("of the first");
  await vi.waitFor(() => expect(document.activeElement).toBe(row(0)));
  // A new session names the chats with unsent text: the deleted one isn't one.
  backend.replies.session_new = () => SESSION;
  named("New session in Home")?.click();
  await vi.waitFor(() => expect(backend.changes.length).toBe(2));
  expect(backend.changes[1]?.args).toMatchObject({ drafts: [SESSION] });
});

test("deleting the open chat shows the one used last, with nothing of the deleted one", async () => {
  const messages = [question(1, "a secret"), answer(2, { state: "complete", text: "kept quiet" })];
  const { backend } = await showDeletable({ [SESSION]: { messages } });
  expect($("main")?.textContent).toContain("a secret");
  type("typed");
  await askToDelete("Fix the bar");
  click("Delete chat");
  await vi.waitFor(() => expect(news()).toContain("Deleted the chat Fix the bar. Opened Read this"));
  flushSync();
  expect(backend.calls[backend.calls.length - 1]).toEqual({ command: "chat_open", args: { session: null } });
  expect(rows().length).toBe(1);
  expect(row(0).getAttribute("aria-current")).toBe("true");
  expect(row(0).textContent).not.toContain("Unsent text");
  expect($("main")?.textContent).not.toContain("a secret");
  expect(box().value).toBe("");
});

test("a delete that fails or is refused says why and leaves the chat", async () => {
  const { backend } = await showDeletable();
  type("typed");
  backend.replies.session_delete = () => Promise.reject({ kind: "store", message: "the disk is \u202efull" });
  const asking = vi.spyOn(Drafts.prototype, "asking");
  await askToDelete("Fix the bar");
  click("Delete chat");
  const alert = () => $("dialog [role=alert]")?.textContent;
  await vi.waitFor(() => expect(alert()).toContain("Nothing was deleted: the disk is \\u{202e}full"));
  backend.replies.session_delete = () => Promise.reject({ kind: "busy", message: "stop the answer first" });
  click("Delete chat");
  await vi.waitFor(() => expect(alert()).toContain("Nothing was deleted: stop the answer first"));
  // The question is still open, so another try would move what came since.
  expect(asking.mock.calls).toEqual([[SESSION]]);
  click("Cancel");
  expect(asking.mock.calls).toEqual([[SESSION], [null]]);
  expect($("dialog")).toBeNull();
  expect(rows().length).toBe(2);
  expect(row(0).getAttribute("aria-current")).toBe("true");
  expect(box().value).toBe("typed");
});

test("what a delete leaves on this PC is said until the next question", async () => {
  const { backend } = await showDeletable();
  const drop = backend.replies.session_delete;
  backend.replies.session_delete = (args) => {
    drop?.(args);
    return "The chat is deleted, but a copy stays \u202ehere";
  };
  const said = () => $("p.failed[role=alert]")?.textContent;
  await askToDelete("Read this");
  click("Delete chat");
  await vi.waitFor(() => expect(said()).toContain("The chat is deleted, but a copy stays \\u{202e}here"));
  expect($("dialog")).toBeNull();
  expect(rows().length).toBe(1);
  await askToDelete("Fix the bar");
  expect(said()).toBeUndefined();
});

test("a chat that answers or waits for a permission can't be confirmed", async () => {
  const list = [
    entryOf(SESSION, { title: "a", doing: "answering" }),
    entryOf(OTHER, { title: "b", doing: "asking" }),
  ];
  await show(list);
  for (const [title, why] of [
    ["b", "this chat is waiting for your answer. Open it to answer or to press Stop."],
    ["a", "this chat is still answering. Open it to press Stop."],
  ] as const) {
    await askToDelete(title);
    expect($("dialog p")?.textContent).toBe(`“${title}” in Home`);
    expect($("dialog")?.textContent).toContain(`Stop the answer first: ${why}`);
    expect(button("Delete chat")).toBeUndefined();
    click("Cancel");
  }
  // The answer ends while the question is open.
  await askToDelete("a");
  list[0] = entryOf(SESSION, { title: "a" });
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(button("Delete chat")).toBeDefined());
  expect($("dialog")?.textContent).not.toContain("Stop the answer first");
});

test.each([
  ["goes on to the chat that opens next", true],
  ["stays in the box when no chat opens", false],
])("text from rook --ask that came while the open chat was deleted %s", async (_, opens) => {
  const pass = heldClock();
  const { backend } = await showDeletable();
  if (!opens) backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "no" });
  const drop = backend.replies.session_delete;
  const removed = later<null>();
  backend.replies.session_delete = (args) => {
    drop?.(args);
    return removed.promise;
  };
  const waiting: string[][] = [];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  /** Has `rook --ask` add a text, and waits until the box holds `all`. */
  const arrives = async (text: string, all: string) => {
    waiting.push([text]);
    await emit("rook://ask");
    await vi.waitFor(() => expect(box().value).toBe(all));
  };
  type("mine");
  await arrives("before", "mine\n\nbefore");
  await askToDelete("Fix the bar");
  await arrives("asked", "mine\n\nbefore\n\nasked");
  click("Delete chat");
  await arrives("deleting", "mine\n\nbefore\n\nasked\n\ndeleting");

  removed.resolve(null);

  await vi.waitFor(() => expect(news()).toContain("Deleted the chat Fix the bar."));
  flushSync();
  expect(rows().length).toBe(1);
  expect(box().value).toBe("asked\n\ndeleting");
  pass(2000);
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
});

test("the question doesn't call text that rook --ask adds after it opened lost", async () => {
  const { backend } = await showDeletable();
  await askToDelete("Fix the bar");
  const waiting = [["theirs"]];
  backend.replies.take_asks = () => waiting.shift() ?? [];
  await emit("rook://ask");
  await vi.waitFor(() => expect(box().value).toBe("theirs"));
  flushSync();
  expect($("dialog")?.textContent).toContain("Its 2 messages are deleted");
  expect($("dialog")?.textContent).not.toContain("The unsent text");
});

test.each([
  ["first", "second"],
  ["second", "third"],
])("after deleting the %s of three chats the focus goes to the %s", async (deleted, next) => {
  const list = ["first", "second", "third"].map((title, at) => entryOf(SESSION + at, { title }));
  const backend = await show(list);
  backend.replies.session_delete = ({ session }) => {
    list.splice(
      list.findIndex((entry) => entry.session === session),
      1,
    );
    return null;
  };
  await askToDelete(deleted);
  click("Delete chat");
  await vi.waitFor(() => expect(rows().length).toBe(2));
  await vi.waitFor(() => expect(document.activeElement?.querySelector(".name")?.textContent).toBe(next));
});

test("a focus the owner has moved meanwhile stays where it is after a delete", async () => {
  const { list, backend } = await showDeletable();
  const read = later<SessionView[]>();
  await askToDelete("Read this");
  backend.replies.session_list = () => read.promise;
  click("Delete chat");
  await vi.waitFor(() => expect($("dialog")).toBeNull());
  box().focus();

  read.resolve([...list]);

  await vi.waitFor(() => expect(news()).toBe("Deleted the chat Read this."));
  await new Promise((done) => setTimeout(done));
  expect(document.activeElement).toBe(box());
});

test("a chat that went meanwhile is no error", async () => {
  const { list, backend } = await showDeletable();
  await askToDelete("Read this");
  list.splice(1, 1);
  window.dispatchEvent(new Event("focus"));
  await vi.waitFor(() => expect(rows().length).toBe(1));
  click("Delete chat");
  await vi.waitFor(() => expect(news()).toBe("Deleted the chat Read this."));
  expect($("dialog")).toBeNull();
  expect(backend.changes.length).toBe(1);
});

test("a list that was on its way doesn't bring a deleted chat back", async () => {
  const backend = new Backend();
  backend.replies.session_list = twoSessions;
  const sessions = new Sessions(
    () => {},
    () => [],
  );
  await sessions.refresh();
  const old = later<SessionView[]>();
  backend.replies.session_list = () => old.promise;
  const reading = sessions.refresh();
  await sessions.delete(OTHER, 2);
  old.resolve(twoSessions());
  await reading;
  expect(sessions.list.map((entry) => entry.session)).toEqual([SESSION]);
});

test("Right leads to a chat's Delete button and Left back; Up and Down pass it by", async () => {
  await show(twoSessions());
  const toDelete = named("Delete chat: Fix the bar");
  const stops = () => [...document.querySelectorAll("[aria-label=Sessions] [role=group] [tabindex='0']")];
  row(0).focus();
  press(document.activeElement, "ArrowLeft");
  expect(document.activeElement).toBe(row(0));
  press(document.activeElement, "ArrowRight");
  expect(document.activeElement).toBe(toDelete);
  // The list is still one stop for Tab.
  expect(stops()).toEqual([toDelete]);
  press(document.activeElement, "ArrowLeft");
  expect(document.activeElement).toBe(row(0));
  press(document.activeElement, "ArrowRight");
  press(document.activeElement, "ArrowDown");
  expect(document.activeElement).toBe(heads()[1]);
  press(document.activeElement, "ArrowUp");
  expect(document.activeElement).toBe(row(0));
  press(document.activeElement, "ArrowRight");
  press(document.activeElement, "ArrowUp");
  expect(document.activeElement).toBe(named("New session in Home"));
});

const form = () => $("[aria-label='New session']");
const radios = () => [...document.querySelectorAll<HTMLInputElement>("[aria-label='New session'] input[type=radio]")];
const field = () => $<HTMLInputElement>("[aria-label='New session'] input[type=text]");
const formText = () => form()?.textContent?.replace(/\s+/g, " ") ?? "";

function write(text: string) {
  const input = field() as HTMLInputElement;
  input.value = text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** The form open, with a worktree of `app` chosen. */
async function newWorktree(start: () => unknown = () => ({ branch: "main", title: "Add the bar" })) {
  const list = [entryOf(SESSION, { title: "Old" })];
  const backend = await show(list);
  const asked: unknown[] = [];
  backend.replies.project_list = () => projects(["app", "b"]);
  backend.replies.worktree_start = ({ project }) => (asked.push(project), start());
  backend.replies.session_new = () => {
    list.unshift(entryOf(OTHER, { folder: worktree("app", "fix-it") }));
    return OTHER;
  };
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  choose("app");
  radios()[1]?.click();
  flushSync();
  return { backend, list, asked };
}

const startsFrom = () => vi.waitFor(() => expect(formText()).toContain("Starts from main: Add the bar."));

test("a project offers its own folder, chosen, or a new worktree; Home offers no choice", async () => {
  const backend = await show([entryOf(SESSION)]);
  backend.replies.project_list = () => projects(["app"]);
  backend.replies.session_new = () => OTHER;
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(2));
  expect(radios()).toEqual([]);
  choose("app");
  expect(radios().map((radio) => [radio.parentElement?.textContent?.trim(), radio.checked])).toEqual([
    ["In the project folder", true],
    ["In a new worktree", false],
  ]);
  expect(radios()[0]?.closest("fieldset")?.querySelector("legend")?.textContent).toBe("Where it works");
  expect(field()).toBeNull();
  radios()[1]?.click();
  flushSync();
  expect(field()?.closest("label")?.textContent?.trim()).toBe("What should be done?");
  choose("/home");
  expect([radios().length, field()]).toEqual([0, null]);
  choose("app");
  radios()[0]?.click();
  flushSync();
  click("Start session");
  await vi.waitFor(() => expect(backend.changes.length).toBe(1));
  expect(backend.changes[0]?.args).toEqual({ folder: { kind: "project", name: "app" }, drafts: [] });
});

test("a new worktree says what it starts from, and starts only with words and a known start", async () => {
  const start = later<unknown>();
  await newWorktree(() => start.promise);
  write("Fix it");
  expect(button("Start session")?.disabled).toBe(true);
  start.resolve({ branch: "main", title: "a\u202eb <b>x</b>" });
  await vi.waitFor(() => expect(button("Start session")?.disabled).toBe(false));
  expect(formText()).toContain("Starts from main: a\\u{202e}b <b>x</b>.");
  expect(formText()).toContain("Your uncommitted changes and ignored files, such as .env, are not in it.");
  expect(form()?.querySelector("b")).toBeNull();
  expect(described(field())).toContain("Starts from main");
  expect(described(button("Start session"))).toContain("are not in it");
  write("  \t ");
  expect(button("Start session")?.disabled).toBe(true);
});

test("Enter starts the worktree, and the words wait in the new chat's box, not sent", async () => {
  const pass = heldClock();
  const { backend } = await newWorktree();
  backend.replies.chat_send = () => 2;
  await startsFrom();
  write("  Fix it  ");
  // Such an Enter picks a word of an input method.
  field()?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true }));
  press(field(), "Enter");
  await vi.waitFor(() => expect(box().value).toBe("Fix it"));
  expect(backend.changes).toEqual([
    { command: "session_new", args: { folder: { kind: "new_worktree", project: "app", task: "Fix it" }, drafts: [] } },
  ]);
  await vi.waitFor(() => expect(document.activeElement).toBe(box()));
  await vi.waitFor(() => expect(notice()).toContain("app / fix-it · Worktree"));
  // A press that was on its way sends nothing.
  press(box(), "Enter");
  expect(backend.count("chat_send")).toBe(0);
  pass(2000);
  press(box(), "Enter");
  await vi.waitFor(() => expect(backend.count("chat_send")).toBe(1));
});

test("Enter and clicks start one worktree only", async () => {
  const { backend } = await newWorktree();
  const made = later<number>();
  backend.replies.session_new = () => made.promise;
  await startsFrom();
  write("Fix it");
  press(field(), "Enter");
  press(field(), "Enter");
  click("Start session");
  click("Start session");
  expect(backend.changes.length).toBe(1);
  expect(field()?.readOnly).toBe(true);
});

test("a worktree that could not be made leaves the words and the choice", async () => {
  const { backend } = await newWorktree();
  backend.replies.session_new = () => Promise.reject({ kind: "refused", message: "the branch is taken" });
  await startsFrom();
  write("Fix it");
  press(field(), "Enter");
  await vi.waitFor(() => expect(form()?.querySelector("[role=alert]")?.textContent).toContain("the branch is taken"));
  expect([field()?.value, radios()[1]?.checked, select().value]).toEqual(["Fix it", true, "app"]);
  expect(document.activeElement).toBe(field());
  expect(box().value).toBe("");
});

test("why no worktree can be made is said, and the project folder can still be chosen", async () => {
  const { backend } = await newWorktree(() => Promise.reject({ kind: "refused", message: "It has no commit\u202e." }));
  await vi.waitFor(() =>
    expect(form()?.querySelector("[role=alert]")?.textContent).toBe("! It has no commit\\u{202e}."),
  );
  write("Fix it");
  expect(button("Start session")?.disabled).toBe(true);
  press(field(), "Enter");
  expect(backend.changes).toEqual([]);
  radios()[0]?.click();
  flushSync();
  expect(button("Start session")?.disabled).toBe(false);
  expect(form()?.querySelector("[role=alert]")).toBeNull();
});

test("a late answer about another project is dropped, and the words stay", async () => {
  const late = later<unknown>();
  const next = later<unknown>();
  const answers = [late.promise, next.promise];
  const { asked } = await newWorktree(() => answers.shift());
  write("Fix it");
  choose("b");
  expect([field()?.value, radios()[1]?.checked]).toEqual(["Fix it", true]);
  expect(asked).toEqual(["app", "b"]);
  late.resolve({ branch: "old", title: "Of app" });
  await new Promise((done) => setTimeout(done));
  flushSync();
  expect(formText()).not.toContain("Of app");
  expect(button("Start session")?.disabled).toBe(true);
  next.resolve({ branch: "main", title: "Add the bar" });
  await startsFrom();
});

test("Escape in the task field closes the form, and the next one is empty", async () => {
  const { backend } = await newWorktree();
  write("Fix it");
  press(field(), "Escape");
  expect(form()).toBeNull();
  click("New session");
  await vi.waitFor(() => expect(select().options.length).toBe(3));
  choose("app");
  expect(radios()[0]?.checked).toBe(true);
  radios()[1]?.click();
  flushSync();
  expect(field()?.value).toBe("");
  expect(backend.changes).toEqual([]);
});

test("a worktree is a folder of its own after its project, and its button starts there", async () => {
  const list = [
    entryOf(1, { folder: worktree("app", "fix-it") }),
    entryOf(2, { folder: project("b") }),
    entryOf(3, { folder: project("app") }),
    entryOf(4, { folder: worktree("app", "more", { missing: true }) }),
    entryOf(5, { folder: worktree("lone", "task") }),
    entryOf(6),
  ];
  expect(groupsOf(list).map((group) => group.name)).toEqual([
    "Home",
    "app",
    "app / fix-it",
    "app / more",
    "b",
    "lone / task",
  ]);
  const backend = await show(list);
  backend.replies.session_new = () => 1;
  expect(named("New session in app / more")).toBeNull();
  named("New session in app / fix-it")?.click();
  await vi.waitFor(() => expect(backend.changes.length).toBe(1));
  expect(backend.changes[0]?.args.folder).toEqual({ kind: "worktree", project: "app", name: "fix-it" });
  expect(news() ?? "").not.toContain("project folder");
});

test("the owner's words go below a draft that is there, never in its place", () => {
  const drafts = new Drafts(() => 1);
  drafts.text = "mine";
  drafts.give(1, "Fix it");
  drafts.give(2, "Other");
  expect([drafts.text, drafts.hasAsked, drafts.has(2)]).toEqual(["mine\n\nFix it", false, true]);
});
