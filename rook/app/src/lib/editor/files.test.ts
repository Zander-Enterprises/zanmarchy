// Tests for the editor page's logic: the tree, tabs, saving, questions, disk
// changes and closing never lose the owner's text or let a late answer win.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import { Files, filesOf, forgetFiles, setFolder, unsavedCount, unsavedOf } from "./files.svelte";
import { EditorBackend } from "./fixtures/backend";

let sessions = 0;

afterEach(() => {
  clearMocks();
});

function made(files: Record<string, string> = {}) {
  const session = ++sessions;
  const backend = new EditorBackend(files, session);
  const editor = new Files(session);
  return { backend, editor, session };
}

test("a folder loads, reloads, toggles once and ignores a slow older answer", async () => {
  const { backend, editor, session } = made({ "old.ts": "old" });
  await editor.list("");
  expect(editor.folder("").entries.map((entry) => entry.path)).toEqual(["old.ts"]);
  expect(editor.folder("").isLoading).toBe(false);

  const hold = backend.hold("editor_list");
  const slow = editor.list("");
  await hold.reached;
  backend.put(session, "new.ts", "new");
  await editor.list("");
  hold.release();
  await slow;
  expect(editor.folder("").entries.map((entry) => entry.path)).toEqual(["new.ts", "old.ts"]);

  backend.seed(session, { "src/a.ts": "a" });
  const before = backend.given("editor_list").length;
  await editor.toggle("src");
  expect(editor.folder("src").isOpen).toBe(true);
  expect(editor.folder("src").entries.map((entry) => entry.path)).toEqual(["src/a.ts"]);
  const loaded = backend.given("editor_list").length;
  expect(loaded).toBe(before + 1);
  await editor.toggle("src");
  await editor.toggle("src");
  expect(editor.folder("src").isOpen).toBe(true);
  expect(backend.given("editor_list").length).toBe(loaded);

  backend.errors.editor_list = "the folder can't be read";
  await editor.list("src");
  expect(editor.folder("src").problem).toContain("can't be read");
});

test("two quick opens make one tab, and opening a tab again only shows it", async () => {
  const { backend, editor } = made({ "a.ts": "one", "b.ts": "two" });
  const hold = backend.hold("editor_open");
  const first = editor.open("a.ts");
  await hold.reached;
  const second = editor.open("a.ts");
  expect(editor.tabs).toHaveLength(1);
  hold.release();
  await Promise.all([first, second]);
  expect(editor.tabs[0]!.text).toBe("one");
  expect(editor.tabs[0]!.saved).toBe("one");
  expect(editor.tabs[0]!.isUnsaved).toBe(false);
  expect(editor.active).toBe("a.ts");

  await editor.open("b.ts");
  await editor.open("a.ts");
  expect(editor.tabs.map((tab) => tab.path)).toEqual(["a.ts", "b.ts"]);
  expect(editor.active).toBe("a.ts");
  expect(backend.given("editor_open")).toHaveLength(2);
  editor.show("b.ts");
  expect(editor.active).toBe("b.ts");
  editor.show("missing.ts");
  expect(editor.active).toBe("b.ts");
});

test("typing during a save stays unsaved and the sent text is what was saved", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "two");
  const hold = backend.hold("editor_save");
  const saving = editor.save("a.ts");
  await hold.reached;
  expect(backend.given("editor_save")[0]!.text).toBe("two");
  expect(tab!.isSaving).toBe(true);
  editor.edit("a.ts", "three");
  hold.release();
  await saving;
  expect(tab!.saved).toBe("two");
  expect(tab!.text).toBe("three");
  expect(tab!.isUnsaved).toBe(true);
  expect(tab!.isSaving).toBe(false);
  expect(backend.read(session, "a.ts")).toBe("two");
});

test("a second save during one waits and then saves the newest text once", async () => {
  const { backend, editor } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "two");
  const hold = backend.hold("editor_save");
  const first = editor.save("a.ts");
  await hold.reached;
  editor.edit("a.ts", "three");
  const second = editor.save("a.ts");
  const third = editor.save("a.ts");
  expect(backend.given("editor_save")).toHaveLength(1);
  hold.release();
  await Promise.all([first, second, third]);
  expect(backend.given("editor_save")).toHaveLength(2);
  expect(backend.given("editor_save")[1]!.text).toBe("three");
  expect(tab!.saved).toBe("three");
  expect(tab!.isUnsaved).toBe(false);
  expect(tab!.isSaving).toBe(false);

  await editor.save("a.ts");
  expect(backend.given("editor_save")).toHaveLength(2);
});

test("changed on disk keeps the owner's text, and keep mine saves over it", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk");
  await editor.save("a.ts");
  expect(tab!.isChangedOnDisk).toBe(true);
  expect(tab!.text).toBe("mine");
  expect(tab!.saved).toBe("one");
  expect(backend.read(session, "a.ts")).toBe("disk");

  await editor.keepMine("a.ts");
  expect(tab!.isChangedOnDisk).toBe(false);
  expect(tab!.text).toBe("mine");
  expect(tab!.saved).toBe("mine");
  expect(backend.read(session, "a.ts")).toBe("mine");
});

test("take disk replaces the owner's text and raises its version", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk");
  await editor.save("a.ts");
  const version = tab!.version;
  await editor.takeDisk("a.ts");
  expect(tab!.text).toBe("disk");
  expect(tab!.saved).toBe("disk");
  expect(tab!.version).toBeGreaterThan(version);
  expect(tab!.isChangedOnDisk).toBe(false);
  expect(tab!.isUnsaved).toBe(false);
});

test("what is typed while the disk's version is read is not thrown away", async () => {
  const { backend, editor, session } = made({ "a.ts": "old" });
  await editor.open("a.ts");
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk");
  const hold = backend.hold("editor_open");
  const taking = editor.takeDisk("a.ts");
  await hold.reached;
  editor.edit("a.ts", "mine and more");
  hold.release();
  await taking;
  expect(editor.tabs[0]!.text).toBe("mine and more");
  expect(editor.tabs[0]!.isChangedOnDisk).toBe(true);
});

test("disk text compares without changing the tab", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk");
  await editor.save("a.ts");
  const before = { text: tab!.text, saved: tab!.saved, stamp: tab!.stamp, version: tab!.version };
  expect(await editor.diskText("a.ts")).toBe("disk");
  expect(tab!.text).toBe(before.text);
  expect(tab!.saved).toBe(before.saved);
  expect(tab!.stamp).toBe(before.stamp);
  expect(tab!.version).toBe(before.version);
  expect(tab!.isChangedOnDisk).toBe(true);
});

test("keep mine says so again when the disk changed in between", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk one");
  await editor.save("a.ts");
  const hold = backend.hold("editor_open");
  const keeping = editor.keepMine("a.ts");
  await hold.reached;
  backend.put(session, "a.ts", "disk two");
  hold.release();
  await keeping;
  expect(tab!.isChangedOnDisk).toBe(true);
  expect(tab!.text).toBe("mine");
  expect(tab!.saved).toBe("one");
  expect(backend.read(session, "a.ts")).toBe("disk two");
});

test("keep mine cannot save a deleted file and says the text is still here", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.remove(session, "a.ts");
  await editor.keepMine("a.ts");
  expect(tab!.problem).toMatch(/gone/i);
  expect(tab!.problem).toMatch(/still here/i);
  expect(tab!.text).toBe("mine");
  expect(tab!.saved).toBe("one");
});

test("the question for opening keeps the yes in that tab and asks again for another file", async () => {
  const { backend, editor, session } = made({ ".env": "SECRET=1" });
  backend.asks.add(".env");
  await editor.open(".env");
  const [tab] = editor.tabs;
  expect(editor.question).toEqual({ path: ".env", forWhat: "open" });
  expect(tab!.text).toBe("");

  backend.put(session, ".env", "SECRET=2");
  await editor.answer(true);
  expect(editor.question).toEqual({ path: ".env", forWhat: "open" });
  expect(tab!.text).toBe("");

  await editor.answer(true);
  expect(editor.question).toBeNull();
  expect(tab!.text).toBe("SECRET=2");
  expect(tab!.confirmed).not.toBeNull();
  const lastOpen = backend.given("editor_open").slice(-1)[0]!;
  expect(lastOpen.confirmed).toBe(tab!.confirmed);
});

test("a save asks first, then keeps the file from the saved answer for the next save", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  backend.asks.add("a.ts");
  editor.edit("a.ts", "two");
  await editor.save("a.ts");
  expect(editor.question).toEqual({ path: "a.ts", forWhat: "save" });
  expect(tab!.text).toBe("two");
  expect(tab!.saved).toBe("one");
  expect(backend.read(session, "a.ts")).toBe("one");

  await editor.answer(true);
  expect(editor.question).toBeNull();
  expect(tab!.saved).toBe("two");
  expect(backend.read(session, "a.ts")).toBe("two");
  const confirmedAfterSave = tab!.confirmed;
  expect(confirmedAfterSave).not.toBeNull();

  editor.edit("a.ts", "three");
  await editor.save("a.ts");
  expect(editor.question).toBeNull();
  expect(tab!.saved).toBe("three");
  expect(backend.read(session, "a.ts")).toBe("three");
  expect(backend.given("editor_save").slice(-1)[0]!.confirmed).toBe(confirmedAfterSave);
});

test("closing a saved tab closes at once and its neighbour becomes active", async () => {
  const { editor } = made({ "a.ts": "a", "b.ts": "b", "c.ts": "c" });
  await editor.open("a.ts");
  await editor.open("b.ts");
  await editor.open("c.ts");
  expect(editor.active).toBe("c.ts");
  editor.close("c.ts");
  expect(editor.tabs.map((tab) => tab.path)).toEqual(["a.ts", "b.ts"]);
  expect(editor.active).toBe("b.ts");
  editor.close("a.ts");
  expect(editor.active).toBe("b.ts");
  editor.close("b.ts");
  expect(editor.tabs).toHaveLength(0);
  expect(editor.active).toBeNull();
});

test("closing with unsaved text cancels, discards or saves", async () => {
  const { backend, editor, session } = made({ "a.ts": "one", "b.ts": "two" });
  await editor.open("a.ts");
  editor.edit("a.ts", "mine");

  editor.close("a.ts");
  expect(editor.closing).toBe("a.ts");
  expect(editor.tabs).toHaveLength(1);
  await editor.answerClose("cancel");
  expect(editor.closing).toBeNull();
  expect(editor.tabs[0]!.text).toBe("mine");

  editor.close("a.ts");
  await editor.answerClose("discard");
  expect(editor.tabs).toHaveLength(0);
  expect(backend.read(session, "a.ts")).toBe("one");

  await editor.open("a.ts");
  editor.edit("a.ts", "new");
  await editor.open("b.ts");
  editor.show("a.ts");
  editor.close("a.ts");
  await editor.answerClose("save");
  expect(editor.tabs.map((tab) => tab.path)).toEqual(["b.ts"]);
  expect(editor.active).toBe("b.ts");
  expect(backend.read(session, "a.ts")).toBe("new");
});

test("closing with save waits, and typing during that save keeps the tab open", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "two");
  editor.close("a.ts");
  const hold = backend.hold("editor_save");
  const closing = editor.answerClose("save");
  await hold.reached;
  editor.edit("a.ts", "three");
  hold.release();
  await closing;
  expect(editor.tabs).toHaveLength(1);
  expect(editor.closing).toBeNull();
  expect(tab!.text).toBe("three");
  expect(tab!.saved).toBe("two");
  expect(backend.read(session, "a.ts")).toBe("two");
});

test("closing with save keeps the tab and its text when the save fails", async () => {
  const { backend, editor } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  editor.close("a.ts");
  backend.errors.editor_save = "the disk is full";
  await editor.answerClose("save");
  expect(editor.tabs).toHaveLength(1);
  expect(editor.closing).toBeNull();
  expect(tab!.text).toBe("mine");
  expect(tab!.isUnsaved).toBe(true);
  expect(tab!.problem).toContain("disk is full");
});

test("closing with save closes once a save already on its way succeeds", async () => {
  const { backend, editor, session } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  editor.edit("a.ts", "two");
  const hold = backend.hold("editor_save");
  const saving = editor.save("a.ts");
  await hold.reached;
  editor.close("a.ts");
  expect(editor.closing).toBe("a.ts");
  const closing = editor.answerClose("save");
  hold.release();
  await Promise.all([saving, closing]);
  expect(editor.tabs).toHaveLength(0);
  expect(backend.read(session, "a.ts")).toBe("two");
});

test("no late answer opens a closed tab or changes another one", async () => {
  const { backend, editor } = made({ "a.ts": "one", "b.ts": "two" });
  const hold = backend.hold("editor_open");
  const opening = editor.open("a.ts");
  await hold.reached;
  editor.close("a.ts");
  expect(editor.tabs).toHaveLength(0);
  hold.release();
  await opening;
  expect(editor.tabs).toHaveLength(0);
  expect(editor.active).toBeNull();

  await editor.open("a.ts");
  await editor.open("b.ts");
  editor.show("a.ts");
  editor.edit("a.ts", "mine");
  const heldSave = backend.hold("editor_save");
  const saving = editor.save("a.ts");
  await heldSave.reached;
  editor.close("a.ts");
  await editor.answerClose("cancel");
  heldSave.release();
  await saving;
  expect(editor.tabs.map((tab) => tab.path)).toEqual(["a.ts", "b.ts"]);
  expect(editor.active).toBe("a.ts");
  expect(editor.tabs.find((tab) => tab.path === "a.ts")!.text).toBe("mine");
  expect(editor.tabs.find((tab) => tab.path === "b.ts")!.text).toBe("two");
});

test("check disk takes a changed version only into a tab without unsaved text", async () => {
  const { backend, editor, session } = made({ "a.ts": "one", "b.ts": "two" });
  await editor.open("a.ts");
  await editor.open("b.ts");
  const [a, b] = editor.tabs;
  backend.put(session, "a.ts", "disk a");
  backend.put(session, "b.ts", "disk b");
  editor.edit("b.ts", "mine b");
  const version = b!.version;
  await editor.checkDisk();
  expect(a!.text).toBe("disk a");
  expect(a!.saved).toBe("disk a");
  expect(a!.version).toBeGreaterThan(0);
  expect(a!.isChangedOnDisk).toBe(false);
  expect(b!.text).toBe("mine b");
  expect(b!.saved).toBe("two");
  expect(b!.version).toBe(version);
  expect(b!.isChangedOnDisk).toBe(true);
});

test("check disk leaves a tab needing a new yes as it is, without asking", async () => {
  const { backend, editor } = made({ ".env": "one" });
  backend.asks.add(".env");
  await editor.open(".env");
  await editor.answer(true);
  const [tab] = editor.tabs;
  expect(tab!.text).toBe("one");
  await editor.checkDisk();
  expect(backend.given("editor_open").slice(-1)[0]!.confirmed).toBe(tab!.confirmed);
  expect(editor.question).toBeNull();
  expect(tab!.text).toBe("one");
  expect(tab!.isChangedOnDisk).toBe(false);
});

test("check disk does not disturb a save that starts meanwhile", async () => {
  const { backend, editor } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "mine");
  const hold = backend.hold("editor_open");
  const checking = editor.checkDisk();
  await hold.reached;
  await editor.save("a.ts");
  hold.release();
  await checking;
  expect(tab!.text).toBe("mine");
  expect(tab!.saved).toBe("mine");
  expect(tab!.isChangedOnDisk).toBe(false);
});

test("two sessions with the same path stay apart", async () => {
  const oneSession = ++sessions;
  const twoSession = ++sessions;
  const backend = new EditorBackend({ "a.ts": "one" }, oneSession);
  backend.seed(twoSession, { "a.ts": "two" });
  const one = new Files(oneSession);
  const two = new Files(twoSession);
  await one.open("a.ts");
  await two.open("a.ts");
  expect(one.tabs[0]!.text).toBe("one");
  expect(two.tabs[0]!.text).toBe("two");
  one.edit("a.ts", "changed");
  expect(two.tabs[0]!.isUnsaved).toBe(false);
  await one.save("a.ts");
  expect(backend.read(oneSession, "a.ts")).toBe("changed");
  expect(backend.read(twoSession, "a.ts")).toBe("two");
});

test("reload lists the open folders again, and a closed one when it next opens", async () => {
  const { backend, editor, session } = made({ "open/a.ts": "a", "shut/b.ts": "b" });
  await editor.list("");
  await editor.toggle("open");
  await editor.toggle("shut");
  await editor.toggle("shut");
  backend.put(session, "open/new.ts", "new");
  backend.put(session, "shut/new.ts", "new");

  const names = (folder: string) => editor.peek(folder)!.entries.map((entry) => entry.name);
  await editor.reload();
  expect(names("open")).toEqual(["a.ts", "new.ts"]);
  expect(names("shut")).toEqual(["b.ts"]);
  await editor.toggle("shut");
  await expect.poll(() => names("shut")).toEqual(["b.ts", "new.ts"]);
});

test("peek gives what is known of a folder and makes nothing", async () => {
  const { editor } = made({ "src/a.ts": "a" });
  expect(editor.peek("src")).toBeUndefined();
  expect(editor.peek("src")).toBeUndefined();
  await editor.list("src");
  expect(editor.peek("src")).toBe(editor.folder("src"));
});

test("the count of unsaved files covers every session and follows a tab or a session that goes", async () => {
  const [one, two] = [++sessions, ++sessions];
  const backend = new EditorBackend({ "a.ts": "a", "b.ts": "b" }, one);
  backend.seed(two, { "c.ts": "c" });
  expect(unsavedOf(one)).toBe(false);
  const [first, second] = [filesOf(one), filesOf(two)];
  await first.open("a.ts");
  await first.open("b.ts");
  await second.open("c.ts");
  first.edit("a.ts", "mine");
  first.edit("b.ts", "mine");
  second.edit("c.ts", "mine");
  expect(unsavedCount()).toBe(3);

  first.close("a.ts");
  await first.answerClose("discard");
  expect(unsavedCount()).toBe(2);
  forgetFiles(two);
  expect(unsavedCount()).toBe(1);
  expect(unsavedOf(two)).toBe(false);
  expect(filesOf(two)).not.toBe(second);
  forgetFiles(one);
  expect(unsavedCount()).toBe(0);
});

test("filesOf keeps the same files per session and counts its unsaved text", async () => {
  const session = ++sessions;
  new EditorBackend({ "a.ts": "one" }, session);
  const first = filesOf(session);
  await first.open("a.ts");
  first.edit("a.ts", "mine");
  expect(filesOf(session)).toBe(first);
  expect(first.unsavedPaths).toEqual(["a.ts"]);
  expect(unsavedCount()).toBe(1);
  await first.save("a.ts");
  expect(first.unsavedPaths).toEqual([]);
  expect(unsavedCount()).toBe(0);
});

test("check disk notices a second change, and a replaced asking file counts as changed", async () => {
  const { backend, editor, session } = made({ "a.ts": "one", ".env": "KEY=1" });
  backend.asks.add(".env");
  await editor.open("a.ts");
  await editor.open(".env");
  await editor.answer(true);
  const [a, env] = editor.tabs;
  editor.edit("a.ts", "mine");
  backend.put(session, "a.ts", "disk one");
  await editor.checkDisk();
  const first = a!.diskVersion;
  expect(a!.isChangedOnDisk).toBe(true);
  expect(first).toBeGreaterThan(0);
  await editor.checkDisk();
  expect(a!.diskVersion).toBe(first);
  backend.put(session, "a.ts", "disk two");
  await editor.checkDisk();
  expect(a!.diskVersion).toBeGreaterThan(first);
  expect(a!.text).toBe("mine");

  backend.put(session, ".env", "KEY=2");
  await editor.checkDisk();
  expect(env!.text).toBe("KEY=1");
  expect(env!.saved).toBe("KEY=1");
  expect(env!.isChangedOnDisk).toBe(true);
  expect(editor.question).toBeNull();
  expect(backend.given("editor_open").slice(-1)[0]!.confirmed).toBe(env!.confirmed);
});

test("keep mine and take the disk's ask again when the disk file was replaced", async () => {
  const { backend, editor, session } = made({ ".env": "KEY=1" });
  backend.asks.add(".env");
  await editor.open(".env");
  await editor.answer(true);
  const [tab] = editor.tabs;
  backend.put(session, ".env", "KEY=2");
  await editor.keepMine(".env");
  expect(editor.question).toEqual({ path: ".env", forWhat: "save" });
  editor.edit(".env", "KEY=3");
  await editor.answer(true);
  expect(editor.question).toBeNull();
  expect(backend.read(session, ".env")).toBe("KEY=3");

  backend.put(session, ".env", "KEY=4");
  await editor.takeDisk(".env");
  expect(editor.question).toEqual({ path: ".env", forWhat: "open" });
  expect(tab!.text).toBe("KEY=3");
  await editor.answer(true);
  expect(editor.question).toBeNull();
  expect(tab!.text).toBe("KEY=4");
});

test("two secret questions come one after the other", async () => {
  const { backend, editor } = made({ ".env": "ONE", ".key": "TWO" });
  backend.asks.add(".env");
  backend.asks.add(".key");
  const first = editor.open(".env");
  const second = editor.open(".key");
  await first;
  await second;
  expect(editor.question).toEqual({ path: ".env", forWhat: "open" });
  await editor.answer(true);
  expect(editor.question).toEqual({ path: ".key", forWhat: "open" });
  await editor.answer(true);
  expect(editor.question).toBeNull();
  expect(editor.tabs.find((tab) => tab.path === ".env")!.text).toBe("ONE");
  expect(editor.tabs.find((tab) => tab.path === ".key")!.text).toBe("TWO");
});

test("a second save that waits ends in changed or ask with the first save", async () => {
  for (const outcome of ["changed", "ask"] as const) {
    const { backend, editor, session } = made({ "a.ts": "one" });
    await editor.open("a.ts");
    const [tab] = editor.tabs;
    editor.edit("a.ts", "two");
    if (outcome === "changed") backend.put(session, "a.ts", "disk");
    else backend.asks.add("a.ts");
    const hold = backend.hold("editor_save");
    const first = editor.save("a.ts");
    await hold.reached;
    editor.edit("a.ts", "three");
    const second = editor.save("a.ts");
    hold.release();
    await Promise.all([first, second]);
    expect(backend.given("editor_save")).toHaveLength(1);
    expect(tab!.text).toBe("three");
    if (outcome === "changed") {
      expect(tab!.isChangedOnDisk).toBe(true);
    } else {
      expect(editor.question).toEqual({ path: "a.ts", forWhat: "save" });
      expect(tab!.isChangedOnDisk).toBe(false);
    }
    expect(tab!.isSaving).toBe(false);
  }
});

test("a waiting save whose chat moved to another folder is not sent and ends", async () => {
  const session = ++sessions;
  const backend = new EditorBackend({ "a.ts": "one" }, session);
  setFolder(session, "/old");
  const editor = filesOf(session, "/old");
  await editor.open("a.ts");
  editor.edit("a.ts", "two");
  const hold = backend.hold("editor_save");
  const first = editor.save("a.ts");
  await hold.reached;
  editor.edit("a.ts", "three");
  const second = editor.save("a.ts");
  setFolder(session, "/new");
  hold.release();
  await Promise.all([first, second]);
  expect(backend.given("editor_save")).toHaveLength(1);
  expect(editor.tabs).toEqual([]);
  const [moved] = filesOf(session, "/new").tabs;
  expect(moved!.isSaving).toBe(false);
  expect(moved!.text).toBe("three");
  forgetFiles(session);
});

// Without the rule, "Keep mine" waits for the finished save for ever and this test hangs.
test("a save that ended while the chat was in another folder holds nothing up after the return", async () => {
  const session = ++sessions;
  const backend = new EditorBackend({ "a.ts": "one" }, session);
  setFolder(session, "/old");
  const editor = filesOf(session, "/old");
  await editor.open("a.ts");
  editor.edit("a.ts", "two");
  const hold = backend.hold("editor_save");
  const saving = editor.save("a.ts");
  await hold.reached;
  setFolder(session, "/new");
  hold.release();
  await saving;
  setFolder(session, "/old");
  editor.edit("a.ts", "three");
  await editor.keepMine("a.ts");
  expect(backend.read(session, "a.ts")).toBe("three");
  expect(editor.tabs[0]!.isUnsaved).toBe(false);
  forgetFiles(session);
});

test("closing while a save runs has no discard, updates the question, and closes only when chosen", async () => {
  const { editor, backend } = made({ "a.ts": "one" });
  await editor.open("a.ts");
  const [tab] = editor.tabs;
  editor.edit("a.ts", "two");
  const firstHold = backend.hold("editor_save");
  const firstSave = editor.save("a.ts");
  await firstHold.reached;
  editor.close("a.ts");
  await editor.answerClose("discard");
  expect(editor.closing).toBe("a.ts");
  expect(editor.tabs).toHaveLength(1);
  editor.edit("a.ts", "three");
  firstHold.release();
  await firstSave;
  expect(editor.closing).toBe("a.ts");
  expect(tab!.isSaving).toBe(false);
  expect(tab!.isUnsaved).toBe(true);
  await editor.answerClose("cancel");
  expect(editor.closing).toBeNull();

  editor.edit("a.ts", "four");
  const secondHold = backend.hold("editor_save");
  const secondSave = editor.save("a.ts");
  await secondHold.reached;
  editor.close("a.ts");
  secondHold.release();
  await secondSave;
  expect(editor.closing).toBeNull();
  expect(editor.tabs).toHaveLength(1);
  expect(tab!.isUnsaved).toBe(false);

  editor.edit("a.ts", "five");
  const thirdHold = backend.hold("editor_save");
  const thirdSave = editor.save("a.ts");
  await thirdHold.reached;
  editor.close("a.ts");
  const closing = editor.answerClose("save");
  thirdHold.release();
  await Promise.all([thirdSave, closing]);
  expect(editor.tabs).toHaveLength(0);
});

test("unsaved text comes along to a chat's new folder, where only keep mine writes it", async () => {
  const session = ++sessions;
  const backend = new EditorBackend({ "a.ts": "one", "b.ts": "two" }, session);
  setFolder(session, "/old");
  const old = filesOf(session, "/old");
  await old.open("b.ts");
  await old.open("a.ts");
  old.edit("a.ts", "mine");
  setFolder(session, "/new");
  const current = filesOf(session, "/new");
  expect(current.tabs.map((tab) => tab.path)).toEqual(["a.ts"]);
  expect(current.active).toBe("a.ts");
  expect(current.tabs[0]!.isChangedOnDisk).toBe(true);
  expect(old.tabs.map((tab) => tab.path)).toEqual(["b.ts"]);
  expect(unsavedCount()).toBe(1);

  // The new folder has another file of that name.
  backend.put(session, "a.ts", "another");
  await current.save("a.ts");
  expect(backend.read(session, "a.ts")).toBe("another");
  await current.keepMine("a.ts");
  expect(backend.read(session, "a.ts")).toBe("mine");
  forgetFiles(session);
  expect(unsavedOf(session)).toBe(false);
});

test("a folder the chat has left saves nothing, and two unsaved texts of one name both stay", async () => {
  const session = ++sessions;
  const backend = new EditorBackend({ "a.ts": "one" }, session);
  setFolder(session, "/new");
  const current = filesOf(session, "/new");
  await current.open("a.ts");
  current.edit("a.ts", "newer");
  const old = filesOf(session, "/old");
  await old.open("a.ts");
  old.edit("a.ts", "mine");
  await old.save("a.ts");
  expect(backend.given("editor_save")).toHaveLength(0);
  expect(unsavedCount()).toBe(2);
  setFolder(session, "/old");
  expect(old.tabs[0]!.text).toBe("mine");
  expect(current.tabs[0]!.text).toBe("newer");
  await old.save("a.ts");
  expect(backend.read(session, "a.ts")).toBe("mine");
  forgetFiles(session);
  expect(unsavedCount()).toBe(0);
});
