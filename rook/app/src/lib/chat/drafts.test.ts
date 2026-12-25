// Tests that unsent text stays with its session: nothing is lost, and nothing
// turns up where Send would send it to another one.
import { afterEach, expect, test, vi } from "vitest";
import { Drafts } from "./drafts.svelte";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** Drafts with a session that a test changes. */
function made(open: number | null = 1) {
  const at = { open };
  return { at, drafts: new Drafts(() => at.open) };
}

test("each session keeps its own text", () => {
  const { at, drafts } = made();
  drafts.text = "for one";
  at.open = 2;
  expect(drafts.text).toBe("");
  drafts.text = "for two";
  at.open = 1;
  expect(drafts.text).toBe("for one");
  expect([drafts.has(1), drafts.has(2), drafts.has(3)]).toEqual([true, true, false]);
});

test("text from rook --ask waits for Send only in the session it came to", () => {
  const { at, drafts } = made();
  drafts.text = "mine";
  drafts.add(["theirs"]);
  expect(drafts.text).toBe("mine\n\ntheirs");
  at.open = 2;
  drafts.text = "typed";
  expect(drafts.hasAsked).toBe(false);
  at.open = 1;
  expect(drafts.hasAsked).toBe(true);
  // Emptied, the box is the owner's again.
  drafts.text = "";
  drafts.text = "new";
  expect(drafts.hasAsked).toBe(false);
});

test("of a deleted chat only what rook --ask added after the question opened moves on", () => {
  const { at, drafts } = made();
  drafts.text = "mine";
  drafts.add(["before"]);
  drafts.asking(1);
  drafts.add(["after"]);
  drafts.drop(1);
  expect(drafts.has(1)).toBe(false);
  at.open = 2;
  drafts.arrive();
  expect(drafts.text).toBe("after");
  expect(drafts.hasAsked).toBe(true);
});

test("a chat that has its own text gets what moves on below it", () => {
  const { at, drafts } = made(2);
  drafts.text = "next";
  at.open = 1;
  drafts.asking(1);
  drafts.add(["after"]);
  drafts.drop(1);
  at.open = 2;
  drafts.arrive();
  expect(drafts.text).toBe("next\n\nafter");
  expect(drafts.hasAsked).toBe(true);
});

test("a delete with nothing added since the question leaves the other boxes as they are", () => {
  // Text that came before any chat was open.
  const { at, drafts } = made(null);
  drafts.add(["loose"]);
  at.open = 2;
  drafts.text = "next";
  drafts.asking(1);
  drafts.drop(1);
  expect(drafts.text).toBe("next");
  at.open = null;
  expect(drafts.text).toBe("loose");
});

test("a question closed with the chat kept leaves the box whole and forgets what came", () => {
  const { at, drafts } = made();
  drafts.text = "mine";
  drafts.asking(1);
  drafts.add(["first"]);
  drafts.asking(null);
  expect(drafts.text).toBe("mine\n\nfirst");
  drafts.drop(1);
  at.open = null;
  expect(drafts.text).toBe("");
});

test("after a question that was closed only what comes after the next one moves on", () => {
  const { at, drafts } = made();
  drafts.asking(1);
  drafts.add(["first"]);
  drafts.asking(null);
  drafts.add(["between"]);
  drafts.asking(1);
  drafts.add(["second"]);
  drafts.drop(1);
  at.open = null;
  expect(drafts.text).toBe("second");
});

test("what comes into another chat's box than the one asked about does not move", () => {
  const { at, drafts } = made(2);
  drafts.asking(1);
  drafts.add(["theirs"]);
  drafts.drop(1);
  expect(drafts.text).toBe("theirs");
  at.open = null;
  expect(drafts.text).toBe("");
});

test("what went out leaves its own session's box, also after a switch", () => {
  const { at, drafts } = made();
  drafts.text = "same";
  at.open = 2;
  drafts.text = "same";
  drafts.sent(1, "same");
  expect(drafts.text).toBe("same");
  at.open = 1;
  expect(drafts.text).toBe("");
});

test("text that came before a session was open moves into the one that opens", () => {
  const { at, drafts } = made(null);
  drafts.text = "early";
  drafts.add(["theirs"]);
  drafts.arrive();
  expect(drafts.text).toBe("early\n\ntheirs");
  at.open = 1;
  drafts.arrive();
  drafts.arrive();
  expect(drafts.text).toBe("early\n\ntheirs");
  expect(drafts.hasAsked).toBe(true);
  at.open = null;
  expect(drafts.text).toBe("");
  expect(drafts.sessions()).toEqual([1]);
});

test("the hint's hold ends even when its timer fires just before the pause does", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let now = 5000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const { at, drafts } = made();
  drafts.text = "for one";
  now += 2000;
  at.open = 2;
  drafts.arrive();
  at.open = 1;
  drafts.arrive();
  expect(drafts.held).toBe(true);
  // The timer was set for the end of the pause, but it fires one millisecond early.
  now += 999;
  vi.advanceTimersByTime(1000);
  expect(drafts.held).toBe(true);
  expect(drafts.isHeld()).toBe(true);
  // So it waits for the rest instead of ending the hold or keeping it forever.
  now += 1;
  vi.advanceTimersByTime(1);
  expect(drafts.isHeld()).toBe(false);
  expect(drafts.held).toBe(false);
});

test("nothing goes out in the first second after a session's text came on the screen", () => {
  let now = 5000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  const { at, drafts } = made();
  drafts.arrive();
  drafts.text = "for one";
  expect(drafts.isHeld()).toBe(false);
  now += 2000;
  // An empty box has nothing unread.
  at.open = 2;
  drafts.arrive();
  expect(drafts.isHeld()).toBe(false);
  at.open = 1;
  drafts.arrive();
  now += 999;
  expect(drafts.isHeld()).toBe(true);
  now += 1;
  expect(drafts.isHeld()).toBe(false);
  // The rest of what is being typed comes into the next box, though it is empty.
  drafts.text = "for one, mor";
  at.open = 2;
  drafts.arrive();
  now += 900;
  drafts.text = "e";
  now += 900;
  expect(drafts.isHeld()).toBe(true);
  now += 100;
  expect(drafts.isHeld()).toBe(false);
  // Typed after a pause, so it was meant for here.
  drafts.text = "ew";
  expect(drafts.isHeld()).toBe(false);
});
