// Tests for the approval card, in the whole app: what it shows, what it sends,
// and that no key meant for something else can allow a call.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, onTestFinished, test, vi } from "vitest";
import App from "../../App.svelte";
import { answer, Backend, cardOf, endOf, question, SESSION, viewOf } from "../chat/fixtures/backend";
import type { Card, CardLines, Form } from "../chat/protocol";
import type { Line } from "../git/changes/protocol";

let app: ReturnType<typeof mount> | undefined;

/** Says how much of the yes to a change is in view: the test window lays nothing out. */
let inView: (...ratios: number[]) => void;
/** The share of the yes at which the window was last asked to speak up. */
let askedAt: number | undefined;

class View {
  constructor(
    private told: (seen: { intersectionRatio: number }[]) => void,
    options?: IntersectionObserverInit,
  ) {
    askedAt = options?.threshold as number | undefined;
  }
  observe() {
    inView = (...ratios) => {
      this.told(ratios.map((intersectionRatio) => ({ intersectionRatio })));
      flushSync();
    };
  }
  disconnect() {}
}

beforeEach(() => vi.stubGlobal("IntersectionObserver", View));

afterEach(async () => {
  vi.useRealTimers();
  if (app) await unmount(app);
  app = undefined;
  await new Promise((done) => setTimeout(done));
  clearMocks();
  vi.unstubAllGlobals();
});

const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const box = () => $<HTMLTextAreaElement>("textarea") as HTMLTextAreaElement;
const cards = () => $("section[aria-label=Approvals]") as HTMLElement;
const buttons = () => [...cards().querySelectorAll<HTMLButtonElement>("button")];
const button = (label: string) => buttons().find((b) => b.textContent === label) as HTMLButtonElement;
/** The buttons that can be seen and pressed, by name. */
const offered = () =>
  buttons()
    .filter((b) => b.parentElement?.style.visibility !== "hidden")
    .map((b) => b.textContent);
const decisions = (backend: Backend) =>
  backend.calls.filter((call) => call.command === "chat_decide").map((call) => call.args);

/** An app with a running answer. No card is open yet. */
async function running(): Promise<Backend> {
  const backend = new Backend({ messages: [question(1, "hi"), answer(2)] });
  backend.replies.chat_decide = () => true;
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect($("[data-folder-notice=none]")).toBeNull());
  flushSync();
  return backend;
}

async function ask(backend: Backend, card: Card = cardOf()) {
  await backend.tell({ type: "ask", answer: 2, card });
  flushSync();
}

/** Waits until the hold on a new card's yes is over. */
async function waitForAllow() {
  await vi.waitFor(() => expect(button("Allow this once").disabled).toBe(false), { timeout: 3000 });
}

test("a card shows the full path and what is asked for, as text", async () => {
  const backend = await running();
  const path = "/home/user/a\n\u202eb.txt";
  await ask(backend, cardOf({ input: { path: "note.txt", offset: 3 }, files: [{ path, kind: "file" }] }));
  const card = cards().querySelector("[role=group]");
  expect(card?.querySelector("h2")?.textContent).toBe("Rook asks to read a file");
  // On one line, with nothing that turns the order around.
  expect(card?.querySelector("li code")?.textContent).toBe("/home/user/a\\u{a}\\u{202e}b.txt");
  expect(card?.textContent).toContain('"offset": 3');
  expect(card?.textContent).toContain("A file.");
});

test("a folder and a path with nothing there are named as such", async () => {
  const backend = await running();
  await ask(backend, cardOf({ files: [{ path: "/p", kind: "folder" }] }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to read a folder");
  expect(cards().textContent).toContain("its list of files is read");
  await ask(backend, cardOf({ number: 2, files: [{ path: "/p/x", kind: "missing" }] }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to read a path where nothing is");
});

test.each([
  ["write", "what this would change or run"],
  ["search", "A search only reads: it changes and runs nothing."],
  ["shell", "what this would change or run"],
] as const)("a %s card says why it offers no yes", async (action, why) => {
  const backend = await running();
  await ask(backend, cardOf({ action, can_allow: false }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to use a tool");
  expect(cards().textContent).toContain(why);
  expect(cards().textContent).toContain("be allowed here");
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
});

test("a card names every file the read brings with it, and only then says so", async () => {
  const backend = await running();
  await ask(backend);
  expect(cards().textContent).not.toContain("also reads");
  await ask(backend, cardOf({ number: 2, also: ["/p/AGENTS.md", "/p/a\u202eb/AGENTS.md"] }));
  expect(cards().textContent).toContain("With it, the engine also reads:");
  const named = [...cards().querySelectorAll("ul[aria-labelledby] code")].map((code) => code.textContent);
  expect(named).toEqual(["/p/AGENTS.md", "/p/a\\u{202e}b/AGENTS.md"]);
});

test.each([
  [0, "Allowing lets this one call run. The next one asks again."],
  [1, "Allowing lets this one call run, and read the file listed with it. The next one asks again."],
  [2, "Allowing lets this one call run, and read the 2 files listed with it. The next one asks again."],
])("the sentence by the buttons, with %i read along", async (count, said) => {
  const backend = await running();
  await ask(backend, cardOf({ also: ["/p/AGENTS.md", "/p/a/AGENTS.md"].slice(0, count) }));
  const allow = buttons().find((b) => b.textContent === "Allow this once");
  const effect = document.getElementById(allow?.getAttribute("aria-describedby") ?? "");
  expect(effect?.textContent?.replace(/\s+/g, " ").trim()).toBe(said);
  // The list scrolls; this sentence stays in view.
  expect(cards().querySelector(".asked")?.contains(effect)).toBe(false);
});

const PLAIN: Form = { bom: false, ending: "unix", final_newline: true };

const added = (text: string, at: number): Line => ({
  kind: "added",
  old: null,
  new: at,
  text,
  windows_ending: false,
  no_newline: false,
});

/** A card for a change that adds `texts`, one line each. */
function changeCard(texts: string[], more: Partial<CardLines> = {}, number = 1): Card {
  const lines = texts.map((text, at) => added(text, at + 1));
  const change: CardLines = {
    added: texts.length,
    removed: 0,
    before: PLAIN,
    after: PLAIN,
    kept: { windows_endings: false, start_mark: false },
    starts_programs: false,
    hunks: [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: lines.length, lines, cut: false }],
    ...more,
  };
  // As the backend decides it: a new file, or at least one line added or removed.
  const can_allow = change.before === null || change.added + change.removed > 0;
  return cardOf({ number, tool: "write", action: "write", input: null, change, can_allow });
}

/** A card whose change the backend shows no lines of. */
const unshownCard = (change: NonNullable<Card["change"]> = { why_unshown: "too long." }): Card => ({
  ...changeCard([]),
  change,
  can_allow: false,
});

const diff = () => cards().querySelector<HTMLElement>("[aria-label^='What would change']");

/** Opens the whole change, once the hold on the card is over. */
async function review() {
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  button("Review changes").focus();
  button("Review changes").click();
  await vi.waitFor(() => expect(document.activeElement).toBe(diff()));
}

test("a change card says what would change, and offers only to review or refuse it", async () => {
  const backend = await running();
  await ask(backend, changeCard(["one new line"]));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to change a file");
  expect(cards().textContent).toContain("It would be changed.");
  expect(cards().textContent).toContain("1 line added, 0 lines removed.");
  expect(cards().textContent).toContain('To say yes, press "Review changes": the button is below the last line.');
  expect(cards().textContent).not.toContain("called with");
  expect(cards().textContent).not.toContain("start programs");
  // No yes here: it stands below the lines, which aren't open.
  expect(buttons().map((b) => b.textContent)).toEqual(["Review changes", "Refuse"]);
  expect(diff()).toBeNull();
  // A new card takes no press that was on its way.
  expect(button("Review changes").disabled).toBe(true);
});

test("reviewing shows the lines with the yes below them, and takes the focus", async () => {
  const backend = await running();
  await ask(backend, changeCard(["one new line"]));
  await review();
  expect(diff()?.getAttribute("aria-label")).toBe("What would change in note.txt");
  expect(diff()?.textContent).toContain("Added, line 1:");
  expect(diff()?.textContent).toContain("one new line");
  expect(offered()).toEqual(["Back", "Change the file", "Refuse"]);
  // Inside the box that scrolls, after the last line.
  const lines = diff()?.querySelector("code") as HTMLElement;
  expect(diff()?.contains(button("Change the file"))).toBe(true);
  expect(lines.compareDocumentPosition(button("Change the file"))).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  diff()?.dispatchEvent(enter);
  flushSync();
  expect(decisions(backend)).toEqual([]);

  button("Back").click();
  await vi.waitFor(() => expect(document.activeElement).toBe(button("Review changes")));
  expect(diff()).toBeNull();
});

// A browser takes minutes over one very long line in some scripts.
test("a very long line is laid out in stretches, with all of its text", async () => {
  const backend = await running();
  const text = "\u4e00 ".repeat(5000);
  await ask(backend, changeCard([`${text}end`]));
  await review();
  const line = diff()?.querySelector("code");
  const stretches = [...(line?.querySelectorAll(".stretch") ?? [])];
  expect(stretches.length).toBeGreaterThan(5);
  for (const stretch of stretches) expect(stretch.textContent?.length).toBeLessThanOrEqual(2000);
  expect(line?.textContent).toBe(`${text}end`);
});

// The path may scroll away in a short window while the lines are read.
test("the box of lines is headed by the file's name", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await review();
  // Above the box's lines, so that it doesn't scroll with them.
  expect(diff()?.previousElementSibling?.textContent).toBe("note.txt");
});

// A later yes belongs to the review, so it mustn't appear under the pointer that opened it.
test("Refuse keeps its place when the review opens, and nothing takes that of Review changes", async () => {
  const backend = await running();
  await ask(backend, changeCard(["one new line"]));
  const refuse = button("Refuse");
  const row = refuse.parentElement as HTMLElement;
  const places = [...row.children];
  await review();
  expect(button("Refuse")).toBe(refuse);
  expect([...row.children]).toEqual(places);
  expect(offered()).toEqual(["Back", "Change the file", "Refuse"]);
  expect(row.contains(button("Back"))).toBe(false);
  expect(row.contains(button("Change the file"))).toBe(false);
});

test("where the dock scrolls, it scrolls by what the review adds, so that Refuse stays", async () => {
  const backend = await running();
  await ask(backend, changeCard(["one new line"]));
  const dock = $(".controls") as HTMLElement;
  Object.defineProperty(dock, "scrollTop", { value: 5, writable: true });
  // As if the open review pushed what stands below it down by 40.
  const place = () => ({ top: diff() ? 140 : 100 }) as DOMRect;
  vi.spyOn(button("Refuse").parentElement as HTMLElement, "getBoundingClientRect").mockImplementation(place);
  await review();
  await vi.waitFor(() => expect(dock.scrollTop).toBe(45));
  button("Back").click();
  await vi.waitFor(() => expect(dock.scrollTop).toBe(5));
});

/** Puts all of the yes below the lines in view, and waits until its hold is over. */
async function waitForYes(label = "Change the file") {
  inView(1);
  await vi.waitFor(() => expect(button(label).disabled).toBe(false), { timeout: 3000 });
}

/** Whether the yes is still off once `time` more has passed, on the fake clock. */
function isOffAfter(time: number): boolean {
  vi.advanceTimersByTime(time);
  flushSync();
  return button("Change the file").disabled;
}

/** The review of a short change is open, and no time passes by itself. */
async function reviewing(): Promise<Backend> {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  // Faked before the yes is there, so that no timer it sets goes unseen.
  vi.useFakeTimers();
  await review();
  return backend;
}

// However long the card has been there, and however long the button has stood below the fold.
test("the yes takes no press until all of it has been in view for a second", async () => {
  const backend = await reviewing();
  // Else a window would speak up only as the first of it shows and the last of it goes.
  expect(askedAt).toBe(0.99);
  button("Change the file").click();
  expect(decisions(backend)).toEqual([]);
  expect(isOffAfter(5000)).toBe(true);
  inView(0.5);
  expect(isOffAfter(5000)).toBe(true);
  // All but a fraction of a pixel is all of it.
  inView(0.995);
  expect(isOffAfter(999)).toBe(true);
  expect(isOffAfter(1)).toBe(false);
});

test("a yes that leaves the view and comes back is held for a second again", async () => {
  await reviewing();
  inView(1);
  expect(isOffAfter(1000)).toBe(false);
  // Told of two looks at once, the later one counts.
  inView(1, 0.5);
  expect(isOffAfter(0)).toBe(true);
  // Gone again before the second was over, which then never ends.
  inView(1);
  expect(isOffAfter(500)).toBe(true);
  inView(0);
  expect(isOffAfter(5000)).toBe(true);
  inView(1);
  expect(isOffAfter(999)).toBe(true);
  expect(isOffAfter(1)).toBe(false);
});

test.each([
  ["the window takes the focus back", () => window.dispatchEvent(new Event("focus"))],
  ["the window changes size", () => window.dispatchEvent(new Event("resize"))],
  ["the window says whether it is shown", () => document.dispatchEvent(new Event("visibilitychange"))],
])("the yes is held for a second again when %s", async (_when, happens) => {
  await reviewing();
  // What is out of view stays off, whatever happens to the window.
  inView(0.5);
  happens();
  expect(isOffAfter(5000)).toBe(true);
  inView(1);
  expect(isOffAfter(1000)).toBe(false);
  happens();
  expect(isOffAfter(999)).toBe(true);
  expect(isOffAfter(1)).toBe(false);
  // A second that is under way starts over too.
  happens();
  expect(isOffAfter(500)).toBe(true);
  happens();
  expect(isOffAfter(999)).toBe(true);
  expect(isOffAfter(1)).toBe(false);
});

test("no second of the yes runs out while the window is hidden", async () => {
  await reviewing();
  inView(1);
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  // Also if this fails, so that the tests after it have their window back.
  onTestFinished(() => hidden.mockRestore());
  document.dispatchEvent(new Event("visibilitychange"));
  expect(isOffAfter(5000)).toBe(true);
  hidden.mockReturnValue(false);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(isOffAfter(999)).toBe(true);
  expect(isOffAfter(1)).toBe(false);
});

test("a focused yes that leaves the view hands the focus to the lines", async () => {
  await reviewing();
  inView(1);
  expect(isOffAfter(1000)).toBe(false);
  button("Change the file").focus();
  inView(0.5);
  expect(document.activeElement).toBe(diff());
});

test("a window that can't tell what is in view leaves the yes off", async () => {
  vi.stubGlobal("IntersectionObserver", undefined);
  await reviewing();
  expect(isOffAfter(5000)).toBe(true);
});

test("the yes sends one approval for this card and leads back to the text box", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"], {}, 7));
  await review();
  await waitForYes();
  button("Change the file").focus();
  button("Change the file").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 7, decision: "approve" }]);
  expect(document.activeElement).toBe(box());
});

test("Enter never presses the yes, and Space is left to it", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await review();
  await waitForYes();
  const press = (key: string, more: KeyboardEventInit = {}) =>
    button("Change the file").dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more }));
  // A browser clicks a button on the key only if the event isn't cancelled.
  expect(press("Enter")).toBe(false);
  expect(press("Enter", { repeat: true })).toBe(false);
  expect(press("Enter", { isComposing: true })).toBe(false);
  expect(press("Enter", { ctrlKey: true })).toBe(false);
  expect(press(" ")).toBe(true);
  expect(press("Tab")).toBe(true);
});

test("the second press of a double click sends no second yes, and none from where Review changes was", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await review();
  await waitForYes();
  const second = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 });
  button("Change the file").dispatchEvent(second);
  expect(decisions(backend)).toEqual([]);
  // The hidden button that had the first press stands where it stood.
  expect(button("Review changes").parentElement?.style.visibility).toBe("hidden");
});

test("the yes to a new file says that it creates it, and tells what to read first", async () => {
  const backend = await running();
  const files: Card["files"] = [{ path: "/home/user/new\u00a0.sh", kind: "missing" }];
  await ask(backend, { ...changeCard(["all:"], { before: null, starts_programs: true }), files });
  await review();
  const yes = button("Create the file");
  const described = yes.getAttribute("aria-describedby")?.split(" ") ?? [];
  const said = described.map((id) => document.getElementById(id)?.textContent?.replace(/\s+/g, " ").trim());
  expect(said).toEqual([
    NAMED,
    "1 line added, 0 lines removed.",
    "Warning: this file can start programs later.",
    "A yes below the last line lets Rook write exactly what the lines show.",
    // Read with the button, since a button that is off can't say why by itself.
    "It turns on after a second fully in view.",
  ]);
  expect(button("Change the file")).toBeUndefined();
});

test("the yes is there only once every line is shown", async () => {
  const backend = await running();
  const texts = Array.from({ length: 1200 }, (_, at) => `line-${at}`);
  await ask(backend, changeCard(texts));
  await review();
  expect(button("Change the file")).toBeUndefined();
  button("Show more lines (700 more)").click();
  flushSync();
  expect(button("Change the file")).toBeUndefined();
  button("Show more lines (200 more)").click();
  flushSync();
  expect(diff()?.textContent).toContain("line-1199");
  // New, so held again.
  expect(button("Change the file").disabled).toBe(true);
});

test("an empty new file can be said yes to, below what says it is empty", async () => {
  const backend = await running();
  await ask(backend, changeCard([], { before: null, hunks: [] }));
  await review();
  expect(offered()).toEqual(["Back", "Create the file", "Refuse"]);
});

test("where the backend takes no yes, the lines have none below them", async () => {
  const backend = await running();
  await ask(backend, { ...changeCard(["x"]), can_allow: false });
  await review();
  expect(offered()).toEqual(["Back", "Refuse"]);
});

test.each([
  ["shows no lines", unshownCard()],
  ["changes nothing", changeCard([], { hunks: [] })],
])("a change card that %s offers no yes, whatever the backend says", async (_, card) => {
  const backend = await running();
  await ask(backend, { ...card, can_allow: true });
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
});

// So Tab from the lines, where the review puts the focus, leads to the yes.
test("Shift+Tab from the text box reaches Refuse, then the yes, then the lines", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await review();
  await waitForYes();
  const stops = [...document.querySelectorAll<HTMLElement>("a[href], button, input, select, textarea, [tabindex]")].filter(
    (stop) =>
      !stop.hasAttribute("disabled") &&
      stop.getAttribute("tabindex") !== "-1" &&
      stop.parentElement?.style.visibility !== "hidden",
  );
  const at = stops.indexOf(box());
  expect(stops.slice(at - 4, at).reverse()).toEqual([button("Refuse"), button("Change the file"), diff(), button("Back")]);
});

test("Refuse on a change card under review sends a no", async () => {
  const backend = await running();
  await ask(backend, changeCard(["x"]));
  await review();
  button("Refuse").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 1, decision: "deny" }]);
  expect(document.activeElement).toBe(box());
});

test("the next change card is not open, and the focus goes to the text box", async () => {
  const backend = await running();
  await ask(backend, changeCard(["first"]));
  await review();
  await ask(backend, changeCard(["second"], {}, 2));
  expect(diff()).toBeNull();
  expect(button("Review changes").disabled).toBe(true);
  expect(document.activeElement).toBe(box());
});

test("a new file that can start programs is named and warned about", async () => {
  const backend = await running();
  const after: Form = { bom: true, ending: "windows", final_newline: false };
  const files: Card["files"] = [{ path: "/home/user/new.sh", kind: "missing" }];
  await ask(backend, { ...changeCard(["all:"], { before: null, after, starts_programs: true }), files });
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to create a file");
  expect(cards().textContent).toContain("It would be created.");
  expect(cards().querySelector(".warning")?.textContent).toContain("can start programs later");
  expect(cards().querySelector(".warning")?.textContent).toContain("is not complete");
  // The list scrolls; the warning stays in view.
  expect(cards().querySelector(".asked")?.contains(cards().querySelector(".warning"))).toBe(false);
  for (const note of ["Windows line breaks (CRLF)", "without a line break", "byte-order mark"]) {
    expect(cards().textContent).toContain(note);
  }
  // What the button says about itself holds the warning.
  const described = button("Review changes").getAttribute("aria-describedby") ?? "";
  const said = described.split(" ").map((id) => document.getElementById(id)?.textContent);
  expect(said.join(" ")).toContain("can start programs later");
});

// In a short window the whole sentences would leave the lines almost no room.
test("beside the lines, the warning and what can be done are said in a few words", async () => {
  const backend = await running();
  await ask(backend, changeCard(["all:"], { starts_programs: true }));
  const warning = () => cards().querySelector(".warning")?.textContent?.trim();
  const whole = warning();
  await review();
  expect(warning()).toBe("Warning: this file can start programs later.");
  const said = () => cards().textContent?.replace(/\s+/g, " ");
  expect(said()).toContain("A yes below the last line lets Rook write exactly what the lines show.");
  expect(said()).toContain("Rook keeps the old version until you delete this chat.");
  expect(said()).not.toContain("To say yes");
  button("Back").click();
  await vi.waitFor(() => expect(warning()).toBe(whole));
  expect(said()).toContain("To say yes");
});

test("characters nobody would see are written out, and a long line is shown whole", async () => {
  const backend = await running();
  const long = `${"x".repeat(3000)}end`;
  await ask(backend, changeCard(["a\u200bb\u202ec", long]));
  await review();
  expect(diff()?.textContent).toContain("a\\u{200b}b\\u{202e}c");
  expect(diff()?.textContent).toContain(long);
  expect(diff()?.textContent).not.toContain("not shown");
});

test("a written-out character is marked, so text that only reads like it is told apart", async () => {
  const backend = await running();
  await ask(backend, changeCard(["a\u202eb", "a\\u{202e}b", "two  ", "\ttab\t"]));
  await review();
  const lines = [...(diff()?.querySelectorAll("code") ?? [])];
  const marks = lines.map((line) =>
    [...line.querySelectorAll("[role='img']")].map((mark) => [mark.getAttribute("aria-label"), mark.textContent]),
  );
  expect(marks).toEqual([
    [["hidden character U+202E", "\\u{202e}"]],
    [],
    [["2 spaces or tabs at the end of the line", "  "]],
    [["1 space or tab at the end of the line", "\t"]],
  ]);
  // No column is kept for the tick of a marked line: nothing here can be marked.
  expect(diff()?.querySelector(".mark")).toBeNull();
  // The two read the same, and only one is marked. The blanks stay as they are.
  expect(lines.map((line) => line.textContent)).toEqual(["a\\u{202e}b", "a\\u{202e}b", "two  ", "\ttab\t"]);
});

test("tabs are drawn wherever they stand, so they can't pass for spaces, and stay in the text", async () => {
  const backend = await running();
  const texts = ["\t\tif (a)\tb", "    four spaces", "end\t "];
  await ask(backend, changeCard(texts));
  await review();
  const lines = [...(diff()?.querySelectorAll("code") ?? [])];
  const tabs = lines.map((line) => [...line.querySelectorAll(".tab")].map((tab) => tab.textContent));
  expect(tabs).toEqual([["\t\t", "\t"], [], ["\t"]]);
  expect(lines.map((line) => line.textContent)).toEqual(texts);
});

/** Each box under `from`: what it is called, what it says on hover, what it holds and its classes. */
const boxes = (from: Element | null | undefined) =>
  [...(from?.querySelectorAll("[role='img']") ?? [])].map((mark) => [
    mark.getAttribute("aria-label"),
    mark.getAttribute("title"),
    mark.textContent,
    mark.classList.contains("lookalike"),
  ]);
const CYRILLIC_A = ["look-alike letter U+0430", "look-alike letter U+0430", "\u0430", true];
const BOXED = "Some characters in these lines are hidden or only look like others: the review puts a box around each.";

test("a letter that passes for another stays itself, in a box of its own kind", async () => {
  const backend = await running();
  const texts = ["p\u0430y()", "a\u200bb", "\u043f\u0440\u0438\u0432\u0435\u0442"];
  await ask(backend, changeCard(texts));
  // Said before the lines are opened.
  expect(cards().textContent).toContain(BOXED);
  await review();
  const hidden = "hidden character U+200B";
  expect(boxes(diff())).toEqual([CYRILLIC_A, [hidden, hidden, "\\u{200b}", false]]);
  expect(diff()?.querySelector("code")?.textContent).toBe("p\u0430y()");
});

test.each([
  ["a hidden character", "a\u200bb", true],
  ["a look-alike letter", "p\u0430y", true],
  ["another alphabet, tabs and blanks at the end", "\t\u043f\u0440\u0438\u0432\u0435\u0442  ", false],
])("the first view, for %s: whether it says there are hidden or look-alike characters", async (_, text, isSaid) => {
  const backend = await running();
  await ask(backend, changeCard([text]));
  expect(cards().textContent?.includes(BOXED)).toBe(isSaid);
});

test("a look-alike in a line that doesn't change is told of too", async () => {
  const backend = await running();
  const lines: Line[] = [{ ...added("p\u0430y", 1), kind: "context", old: 1 }, added("more", 2)];
  const hunks = [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 2, lines, cut: false }];
  await ask(backend, changeCard([], { added: 1, hunks }));
  expect(cards().textContent).toContain(BOXED);
});

test("a look-alike in a name is marked wherever a change card shows it", async () => {
  const backend = await running();
  const path = "/home/user/p\u0430y.py";
  await ask(backend, { ...changeCard(["x"]), files: [{ path, kind: "file" }], also: [path] });
  for (const code of cards().querySelectorAll("li code")) {
    expect(boxes(code)).toEqual([CYRILLIC_A]);
    expect(code.textContent).toBe(path);
  }
  expect(cards().querySelectorAll("li code")).toHaveLength(2);
  await review();
  // Above the lines, where the path may be out of sight.
  const heading = diff()?.previousElementSibling;
  expect(heading?.textContent).toBe("p\u0430y.py");
  expect(boxes(heading)).toEqual([CYRILLIC_A]);
  // The group's name is text, which holds no box.
  expect(diff()?.getAttribute("aria-label")).toBe("What would change in p\u0430y.py");
});

const NAMED =
  "This file's name or path holds characters that are hidden or only look like others, or a name in it ends in a blank: each has a box around it.";

test.each([
  ["a change, a look-alike in the name", changeCard(["x"]), "/home/user/p\u0430y.py", true],
  ["a change, a space in a folder that only looks like one", changeCard(["x"]), "/home/a\u00a0b/x.py", true],
  ["a change that changes nothing", changeCard([]), "/home/user/p\u0430y.py", true],
  ["a change that can't be shown", unshownCard(), "/p\u0430y", true],
  ["a change, a blank at the end of the file's name", changeCard(["x"]), "/home/user/pay.py ", true],
  ["a change, a blank at the end of a folder's name", changeCard(["x"]), "/home/user /pay.py", true],
  ["a change, a blank only inside the name", changeCard(["x"]), "/home/user/my pay.py", false],
  ["a change of a plain name", changeCard(["x"]), "/home/user/\u05d0.txt.sh", false],
  ["a card to read", cardOf({}), "/home/user/p\u0430y.py", false],
])("the first view says of a marked file name only where there is one: %s", async (_, card, path, isSaid) => {
  const backend = await running();
  await ask(backend, { ...card, files: [{ path, kind: "file" }] });
  expect(cards().textContent?.includes(NAMED)).toBe(isSaid);
});

test.each([
  ["/home/user/p\u0430y.py", true],
  ["/home/user/pay.py", false],
])("Review changes is described by what is said of a marked name: %s", async (path, isSaid) => {
  const backend = await running();
  await ask(backend, { ...changeCard(["x"]), files: [{ path, kind: "file" }] });
  const ids = button("Review changes").getAttribute("aria-describedby")?.split(" ") ?? [];
  const described = ids.map((id) => document.getElementById(id));
  expect(described.every(Boolean)).toBe(true);
  expect(described.some((part) => part?.textContent === NAMED)).toBe(isSaid);
});

test("blanks at the end of a name are boxed, of a file and of a folder, also on a card to read", async () => {
  const backend = await running();
  const path = "/home/a dir /pay.py  ";
  await ask(backend, cardOf({ files: [{ path, kind: "file" }], also: [path] }));
  const one = "1 space or tab at the end of the name";
  const two = "2 spaces or tabs at the end of the name";
  const shown = [...cards().querySelectorAll("li code")];
  expect(shown).toHaveLength(2);
  for (const code of shown) {
    expect(boxes(code)).toEqual([
      [one, one, " ", false],
      [two, two, "  ", false],
    ]);
    expect(code.textContent).toBe(path);
  }
  // The card to read keeps its own words.
  expect(cards().textContent).not.toContain(NAMED);
});

test("why a change can't be shown marks the name it says", async () => {
  const backend = await running();
  // The words before the name end in a blank, which is no name's.
  const why_unshown = 'the lines of "p\u0430y.py" are over 1 MiB.';
  await ask(backend, unshownCard({ why_unshown }));
  const why = [...cards().querySelectorAll("p")].find((said) => said.textContent?.startsWith("Why:"));
  expect(boxes(why)).toEqual([CYRILLIC_A]);
  expect(why?.textContent).toBe(`Why: ${why_unshown}`);
});

// A part that starts right to left would otherwise be laid out so, and show "txt.sh" first.
test("a name that starts right to left is laid out from left to right, with those letters on their own", async () => {
  const backend = await running();
  const path = "/home/user/\u05d0.txt.sh";
  await ask(backend, { ...changeCard(["x"]), files: [{ path, kind: "file" }] });
  const names = () => [...cards().querySelectorAll("bdi[dir='ltr']")].filter((part) => part.textContent === "\u05d0.txt.sh");
  const inner = (part: Element | undefined) => [...(part?.querySelectorAll("bdi") ?? [])].map((run) => run.textContent);
  expect(names()).toHaveLength(1);
  expect(inner(names()[0])).toEqual(["\u05d0"]);
  await review();
  // The path and the heading above the lines.
  expect(names()).toHaveLength(2);
  expect(inner(names()[1])).toEqual(["\u05d0"]);
});

const WINDOWS: Form = { ...PLAIN, ending: "windows" };
const KEPT = "Rook kept the file's Windows line breaks (CRLF), which the engine left out.";
const KEPT_MARK = "Rook kept the file's invisible start mark (a byte-order mark), which the engine left out.";

test.each([
  ["with lines", {}],
  ["with nothing that would change", { added: 0, hunks: [] }],
])("a card %s says each thing of the file that was kept", async (_, more) => {
  const backend = await running();
  let number = 1;
  for (const [windows_endings, start_mark] of [[true, false], [false, true], [true, true]] as const) {
    const kept = { windows_endings, start_mark };
    await ask(backend, changeCard(["x"], { before: WINDOWS, after: WINDOWS, kept, ...more }, number++));
    expect([cards().textContent?.includes(KEPT), cards().textContent?.includes(KEPT_MARK)]).toEqual([
      windows_endings,
      start_mark,
    ]);
  }
});

// No editor shows the mark, so the owner sees an added or removed one only by its box.
test("a start mark has a box on the line that gains or loses it", async () => {
  const backend = await running();
  const removed: Line = { ...added("\ufeffmoon", 1), kind: "removed", old: 1, new: null };
  const lines = [removed, added("moon", 1), added("\ufeffsun", 2)];
  const hunks = [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 2, lines, cut: false }];
  await ask(backend, changeCard([], { added: 2, removed: 1, hunks }));
  await review();
  const marked = [...(diff()?.querySelectorAll("code") ?? [])].map((code) => boxes(code));
  const MARK = ["hidden character U+FEFF", "hidden character U+FEFF", "\\u{feff}", false];
  expect(marked).toEqual([[MARK], [], [MARK]]);
  expect(cards().textContent).toContain(BOXED);
});

// A pattern that tries each blank as the start of those at the end never finishes.
test("a huge run of blanks within a line doesn't hold up the review", async () => {
  const backend = await running();
  const text = `${" ".repeat(100_000)}x`;
  const lines: Line[] = [{ ...added(text, 1), kind: "context", old: 1 }, added(text, 2)];
  const hunks = [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 2, lines, cut: false }];
  await ask(backend, changeCard([], { added: 1, hunks }));
  await vi.waitFor(() => expect(button("Review changes").disabled).toBe(false), { timeout: 3000 });
  const start = performance.now();
  button("Review changes").click();
  flushSync();
  expect(performance.now() - start).toBeLessThan(2000);
  expect(diff()?.querySelectorAll("code")).toHaveLength(2);
  expect(diff()?.querySelectorAll("[role='img']")).toHaveLength(0);
});

// The shown lines may all end alike while others in the file don't.
test("in a file with both kinds of line break, each shown line says if its is Windows'", async () => {
  const backend = await running();
  const card = changeCard(["x"], { after: { ...PLAIN, ending: "mixed" } });
  for (const line of (card.change as CardLines).hunks[0]?.lines ?? []) line.windows_ending = true;
  await ask(backend, card);
  await review();
  expect(diff()?.querySelector("code")?.textContent).toBe("x (Windows line break)");
});

// Right-to-left letters reorder what stands around them with no control character.
test("each right-to-left word of a judged line is on its own, so none can swap places", async () => {
  const backend = await running();
  const texts = [
    'to("\u05d0\u05d1", "\u05d2\u05d3") // \u0661\u0662 + \u0663',
    "\u0627\u0644\u0639 \u{10900}\u{10901}=1",
    "plain",
  ];
  await ask(backend, changeCard(texts));
  await review();
  const lines = [...(diff()?.querySelectorAll("code") ?? [])];
  expect(lines.map((line) => line.textContent)).toEqual(texts);
  expect(lines.map((line) => [...line.querySelectorAll("bdi")].map((word) => word.textContent))).toEqual([
    ["\u05d0\u05d1", "\u05d2\u05d3", "\u0661\u0662", "\u0663"],
    ["\u0627\u0644\u0639", "\u{10900}\u{10901}"],
    [],
  ]);
});

test("every line of a long change can be shown", async () => {
  const backend = await running();
  const texts = Array.from({ length: 700 }, (_, at) => `line-${at}`);
  await ask(backend, changeCard(texts));
  await review();
  expect(diff()?.textContent).not.toContain("line-699");
  button("Show more lines (200 more)").click();
  flushSync();
  expect(diff()?.textContent).toContain("line-699");
});

test("a change of nothing says so, and can only be refused", async () => {
  const backend = await running();
  await ask(backend, changeCard([], { hunks: [] }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to write a file without changing it");
  expect(cards().textContent).toContain("The file already holds exactly what would be written, so nothing would change.");
  // Beside the path there is only the path.
  expect(cards().querySelector("li")?.textContent?.trim()).toBe(cards().querySelector("li code")?.textContent);
  expect(cards().textContent).not.toContain("lines added");
  expect(cards().textContent).not.toContain("would be changed");
  expect(cards().textContent).toContain("There is nothing to write, so this can only be refused.");
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
  button("Refuse").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 1, decision: "deny" }]);
});

test("a change that can't be shown says why, holds no lines and can only be refused", async () => {
  const backend = await running();
  const why_unshown = '"a\u00a0b.txt" is over 1 MiB, more than Rook can show a change of.';
  await ask(backend, unshownCard({ why_unshown }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook asks to write a file but can't show the change");
  const said = () => cards().textContent?.replace(/\s+/g, " ");
  expect(said()).toContain('Why: "a\\u{a0}b.txt" is over 1 MiB, more than Rook can show a change of.');
  expect(said()).toContain(
    "Nothing has been changed. Rook only lets you refuse a change it can't show. The model isn't told the reason.",
  );
  // Beside the path of a file that is there, there is only the path.
  expect(cards().querySelector("li")?.textContent?.trim()).toBe(cards().querySelector("li code")?.textContent);
  expect(cards().textContent).not.toContain("would be changed");
  expect(cards().textContent).not.toContain("would be created");
  expect(cards().textContent).not.toContain("lines added");
  expect(cards().textContent).not.toContain("nothing would change");
  expect(cards().textContent).not.toContain("called with");
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
  button("Refuse").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 1, decision: "deny" }]);
});

test("a change that Rook can never make says so and why, and can only be refused", async () => {
  const backend = await running();
  const why_unshown = "The file is read-only.";
  await ask(backend, unshownCard({ why_unshown, is_impossible: true }));
  expect(cards().querySelector("h2")?.textContent).toBe("Rook can't make this change");
  const said = cards().textContent?.replace(/\s+/g, " ");
  expect(said).toContain(`Why: ${why_unshown}`);
  expect(said).toContain("Nothing has been changed. You can only refuse this. The model isn't told the reason.");
  expect(said).not.toContain("can't show");
  expect(buttons().map((b) => b.textContent)).toEqual(["Refuse"]);
});

test("a change that can't be shown to a file that isn't there says so", async () => {
  const backend = await running();
  const files: Card["files"] = [{ path: "/home/user/new.txt", kind: "missing" }];
  await ask(backend, { ...unshownCard({ why_unshown: "too many lines." }), files });
  expect(cards().querySelector("li")?.textContent).toContain("Nothing is there now.");
  expect(cards().textContent).not.toContain("would be created");
});

test("an empty new file is said to be empty", async () => {
  const backend = await running();
  await ask(backend, changeCard([], { before: null, hunks: [] }));
  await review();
  expect(diff()?.querySelector("p")?.textContent).toBe("The file would be empty.");
  // No lines are drawn, only what stands below them.
  expect(diff()?.querySelectorAll("code")).toHaveLength(0);
});

test("each part of a path is on its own, so right-to-left names can't swap places", async () => {
  const backend = await running();
  const path = "/home/\u05d0\u05d1/\u05d2\u05d3/x.txt";
  await ask(backend, cardOf({ input: { path }, files: [{ path, kind: "file" }], also: [path] }));
  const alone = (code: Element) => [...code.querySelectorAll("bdi")].map((part) => part.textContent);
  const parts = ["", "home", "\u05d0\u05d1", "\u05d2\u05d3", "x.txt"];
  const [named, brought] = cards().querySelectorAll("li code");
  for (const code of [named as Element, brought as Element]) {
    // Each from left to right, and its right-to-left letters on their own inside it.
    expect([...code.querySelectorAll(":scope > bdi[dir='ltr']")].map((part) => part.textContent)).toEqual(parts);
    expect([...code.querySelectorAll("bdi:not([dir])")].map((run) => run.textContent)).toEqual(["\u05d0\u05d1", "\u05d2\u05d3"]);
    expect(code.textContent).toBe(path);
  }
  // In the input too, where a quote also parts one name from the next.
  const input = cards().querySelector("code.input") as Element;
  expect(alone(input)).toEqual(expect.arrayContaining(["path", "\u05d0\u05d1", "\u05d2\u05d3"]));
  expect(input.textContent).toBe(JSON.stringify({ path }, null, 2));
});

test("a card writes out spaces in a path that look like the ordinary one", async () => {
  const backend = await running();
  const path = "/home/user/a\u00a0b/c\u2800.txt";
  await ask(backend, { ...changeCard(["x"]), files: [{ path, kind: "file" }], also: [path] });
  const shown = [...cards().querySelectorAll("li code")].map((code) => code.textContent);
  expect(shown).toEqual(Array(2).fill("/home/user/a\\u{a0}b/c\\u{2800}.txt"));
  await review();
  expect(diff()?.getAttribute("aria-label")).toBe("What would change in c\\u{2800}.txt");
});

test("a new card takes no focus, so what is typed stays in the text box", async () => {
  const backend = await running();
  box().focus();
  await ask(backend);
  expect(document.activeElement).toBe(box());
  const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  box().dispatchEvent(enter);
  flushSync();
  expect(decisions(backend)).toEqual([]);
  expect(cards().querySelector("[autofocus]")).toBeNull();
});

test("Shift+Tab from the text box reaches Refuse, then Allow, then the call", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  // Tab goes by document order: nothing here sets a number above 0.
  const stops = [...document.querySelectorAll<HTMLElement>("a[href], button, input, select, textarea, [tabindex]")].filter(
    (stop) => !stop.hasAttribute("disabled") && stop.getAttribute("tabindex") !== "-1",
  );
  expect(stops.filter((stop) => stop.tabIndex > 0)).toEqual([]);
  const at = stops.indexOf(box());
  expect(stops.slice(at - 3, at).reverse()).toEqual([
    button("Refuse"),
    button("Allow this once"),
    cards().querySelector(".asked"),
  ]);
});

test("Allow is off for the first moment", async () => {
  const backend = await running();
  await ask(backend);
  expect(button("Allow this once").disabled).toBe(true);
  button("Allow this once").click();
  expect(decisions(backend)).toEqual([]);
  await waitForAllow();
});

test("Allow sends one yes for this card and leads back to the text box", async () => {
  const backend = await running();
  await ask(backend, cardOf({ number: 5 }));
  await waitForAllow();
  button("Allow this once").focus();
  button("Allow this once").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 5, decision: "approve" }]);
  expect(document.activeElement).toBe(box());
  await backend.tell({ type: "answered", answer: 2, number: 5 });
  flushSync();
  expect($("section[aria-label=Approvals] [role=group]")).toBeNull();
});

test("Refuse sends a no", async () => {
  const backend = await running();
  await ask(backend);
  button("Refuse").click();
  expect(decisions(backend)).toEqual([{ session: SESSION, answer: 2, number: 1, decision: "deny" }]);
});

test("the second press of a double click and Enter held down answer nothing", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  const second = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 });
  button("Allow this once").dispatchEvent(second);
  const held = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
  expect(button("Allow this once").dispatchEvent(held)).toBe(false);
  expect(decisions(backend)).toEqual([]);
});

test("the next card gets new buttons, without the focus and held again", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  const first = button("Allow this once");
  first.focus();
  await ask(backend, cardOf({ number: 2 }));
  expect(button("Allow this once")).not.toBe(first);
  expect(button("Allow this once").disabled).toBe(true);
  expect(document.activeElement).toBe(box());
});

test("a card that ends with the answer leaves the focus in the text box", async () => {
  const backend = await running();
  await ask(backend);
  button("Refuse").focus();
  await backend.tell(endOf(2, { state: "stopped" }));
  flushSync();
  expect($("section[aria-label=Approvals] [role=group]")).toBeNull();
  expect(document.activeElement).toBe(box());
});

test("an answer that was not taken brings a fresh view", async () => {
  const backend = await running();
  await ask(backend);
  backend.replies.chat_decide = () => false;
  backend.replies.chat_open = () => viewOf({ messages: [question(1, "hi"), answer(2, { state: "stopped" })] });
  button("Refuse").click();
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(2));
  await vi.waitFor(() => expect($("section[aria-label=Approvals] [role=group]")).toBeNull());
});

test("an answer that could not be passed on is said, and nothing was allowed", async () => {
  const backend = await running();
  await ask(backend);
  await waitForAllow();
  backend.replies.chat_decide = () => Promise.reject({ kind: "internal", message: "no way through" });
  button("Allow this once").click();
  await vi.waitFor(() => expect($("[role=alert]")?.textContent).toContain("nothing was allowed"));
  expect($("[role=alert]")?.textContent).toContain("no way through");
  expect($("section[aria-label=Approvals] [role=group]")).not.toBeNull();
});
