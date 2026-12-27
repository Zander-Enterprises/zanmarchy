// Tests for how the window catches up with the chat backend, and for sending,
// stopping and asking again, without a screen.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import { Conversation } from "./conversation.svelte";
import { answer, Backend, cardOf, endOf, entryOf, later, project, question, SESSION, viewOf } from "./fixtures/backend";
import type { ChatView } from "./protocol";

let conversation: Conversation;

afterEach(async () => {
  conversation.close();
  // The end of listening is asked for in a later step.
  await new Promise((done) => setTimeout(done));
  clearMocks();
});

async function opened(view: Partial<ChatView> = {}): Promise<Backend> {
  const backend = new Backend(view);
  conversation = new Conversation();
  await conversation.open();
  return backend;
}

const texts = () => conversation.messages.map((message) => message.text);

test("opens the session used last and shows what was saved", async () => {
  const messages = [question(1, "hi"), answer(2, { state: "complete", text: "hello", model: "qwen" })];
  const backend = await opened({ messages });
  expect(backend.calls).toEqual([{ command: "chat_open", args: { session: null } }]);
  expect(texts()).toEqual(["hi", "hello"]);
  expect(conversation.isReady).toBe(true);
  expect(conversation.news).toBe("");
});

test("an answer grows piece by piece, also when the pieces come at once", async () => {
  const backend = await opened();
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  expect(conversation.running?.id).toBe(2);
  void backend.tell({ type: "text", answer: 2, text: "a" });
  void backend.tell({ type: "text", answer: 2, text: "b" });
  await backend.tell({ type: "text", answer: 2, text: "c" });
  expect(texts()).toEqual(["hi", "abc"]);
  await backend.tell(endOf(2));
  expect(conversation.running).toBeUndefined();
  expect(conversation.last).toMatchObject({ state: "complete", model: "qwen" });
  expect(backend.count("chat_open")).toBe(1);
});

test("that a model is slow is shown and said before its answer, and stays with it", async () => {
  const backend = await opened();
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  await backend.tell({ type: "slow", answer: 2, warning: "Slow." });
  expect(conversation.running).toMatchObject({ text: "", problem: "Slow." });
  expect(conversation.news).toBe("Slow. Rook is answering.");
  await backend.tell(endOf(2, { problem: "Slow." }));
  expect(conversation.last).toMatchObject({ state: "complete", problem: "Slow." });
  expect(conversation.news).toBe("Rook's answer has ended. Complete.");
});

test("that a model is thinking is kept on its answer until it stops", async () => {
  const backend = await opened();
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  await backend.tell({ type: "thinking", answer: 2, since_ms: 7 });
  expect(conversation.running?.thinking_since_ms).toBe(7);
  await backend.tell({ type: "thinking", answer: 2, since_ms: null });
  expect(conversation.running?.thinking_since_ms).toBeUndefined();
});

test("a chat opened during a slow answer says that it is slow", async () => {
  await opened({ messages: [question(1, "hi"), answer(2, { problem: "Slow." })] });
  expect(conversation.news).toBe("Slow. Rook is answering.");
});

test("after a reload in the middle of an answer nothing is missing or doubled", async () => {
  const backend = new Backend();
  const view = later<ChatView>();
  backend.replies.chat_open = () => view.promise;
  conversation = new Conversation();
  const opening = conversation.open();
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(1));
  // These arrive before the view, which holds the first two already.
  backend.seq = 3;
  await backend.tell({ type: "text", answer: 2, text: "a" });
  await backend.tell({ type: "text", answer: 2, text: "b" });
  await backend.tell({ type: "text", answer: 2, text: "c" });
  await backend.send({ session: SESSION + 1, seq: 6, type: "text", answer: 2, text: "other" });
  view.resolve(viewOf({ seq: 5, messages: [question(1, "hi"), answer(2, { text: "ab" })] }));
  await opening;
  expect(texts()).toEqual(["hi", "abc"]);
  expect(conversation.seq).toBe(6);
  expect(conversation.running?.id).toBe(2);
});

test("events of another session and events seen before change nothing", async () => {
  const backend = await opened({ seq: 4, messages: [question(1, "hi"), answer(2, { text: "ab" })] });
  await backend.send({ session: SESSION + 1, seq: 5, type: "text", answer: 2, text: "x" });
  await backend.send({ session: SESSION, seq: 4, type: "text", answer: 2, text: "x" });
  expect(texts()).toEqual(["hi", "ab"]);
  expect(backend.count("chat_open")).toBe(1);
});

test("a missing event opens the session again", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2)] });
  backend.replies.chat_open = () =>
    viewOf({ seq: 3, messages: [question(1, "hi"), answer(2, { text: "abc" })] });
  await backend.send({ session: SESSION, seq: 3, type: "text", answer: 2, text: "c" });
  await vi.waitFor(() => expect(texts()).toEqual(["hi", "abc"]));
  expect(backend.calls[backend.calls.length - 1]).toEqual({ command: "chat_open", args: { session: SESSION } });
  backend.seq = 3;
  await backend.tell({ type: "text", answer: 2, text: "d" });
  expect(texts()).toEqual(["hi", "abcd"]);
});

test("a late reply to an older open is dropped", async () => {
  const backend = await opened();
  const slow = later<ChatView>();
  backend.replies.chat_open = () => slow.promise;
  const first = conversation.open(1);
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(2));
  backend.replies.chat_open = () => viewOf({ session: 2 });
  await conversation.open(2);
  slow.resolve(viewOf({ session: 1 }));
  await first;
  expect(conversation.session).toBe(2);
});

test("a conversation that doesn't open says why and can be opened again", async () => {
  const backend = new Backend();
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "the disk is full" });
  conversation = new Conversation();
  await conversation.open();
  expect(conversation.openProblem).toBe("the disk is full");
  expect(conversation.isReady).toBe(false);
  backend.replies.chat_open = () => viewOf();
  await conversation.open();
  expect(conversation.openProblem).toBe("");
  // It listens once, however often it is opened.
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  expect(texts()).toEqual(["hi", ""]);
});

test("a second send does nothing until the first one's answer is there", async () => {
  const backend = await opened();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  expect(await conversation.send("hi")).toBe(false);
  reply.resolve(2);
  expect(await sent).toBe(true);
  // The reply came before the event.
  expect(conversation.isReady).toBe(false);
  expect(await conversation.send("hi")).toBe(false);
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  expect(conversation.asking).toBe(false);
  await backend.tell(endOf(2));
  expect(conversation.isReady).toBe(true);
  expect(backend.count("chat_send")).toBe(1);
});

test("an answer that began and ended before the reply leaves nothing waiting", async () => {
  const backend = await opened();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  await backend.tell({ type: "started", question: question(1, "hi"), answer: answer(2) });
  await backend.tell(endOf(2));
  reply.resolve(2);
  await sent;
  expect(conversation.isReady).toBe(true);
});

test("a refused send says why and lets the owner try again", async () => {
  const backend = await opened();
  backend.replies.chat_send = () => Promise.reject({ kind: "too_long", message: "too long: 16 KiB" });
  expect(await conversation.send("hi")).toBe(false);
  expect(conversation.problem?.why).toBe("too long: 16 KiB");
  expect(conversation.isReady).toBe(true);
});

test("a folder that went missing turns sending off", async () => {
  const backend = await opened();
  backend.replies.chat_send = () => Promise.reject({ kind: "folder_missing", message: "gone" });
  expect(await conversation.send("hi")).toBe(false);
  expect(conversation.folder?.missing).toBe(true);
  expect(conversation.isReady).toBe(false);
});

test("stop names the answer and is sent once", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2, { text: "half" })] });
  void conversation.stop();
  await conversation.stop();
  expect(backend.calls.slice(1)).toEqual([{ command: "chat_stop", args: { session: SESSION, answer: 2 } }]);
  await backend.tell(endOf(2, { state: "stopped" }));
  expect(conversation.last).toMatchObject({ state: "stopped", text: "half" });
  await conversation.stop();
  expect(backend.count("chat_stop")).toBe(1);
});

test("a stop for an answer whose end was lost looks again", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2)] });
  backend.replies.chat_stop = () => false;
  backend.replies.chat_open = () =>
    viewOf({ seq: 1, messages: [question(1, "hi"), answer(2, { state: "complete", text: "all" })] });
  await conversation.stop();
  expect(conversation.last).toMatchObject({ state: "complete", text: "all" });
});

test("a stop that fails says so and can be tried again", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2)] });
  backend.replies.chat_stop = () => Promise.reject("no backend");
  await conversation.stop();
  expect(conversation.problem?.why).toBe("no backend");
  await conversation.stop();
  expect(backend.count("chat_stop")).toBe(2);
});

test("a retry adds a new answer and keeps the old one", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2, { state: "failed", text: "ha" })] });
  expect(conversation.isUnanswered).toBe(true);
  backend.replies.chat_retry = () => 3;
  expect(await conversation.retry()).toBe(true);
  await backend.tell({ type: "started", question: null, answer: answer(3) });
  expect(conversation.messages.map((message) => message.id)).toEqual([1, 2, 3]);
  expect(conversation.messages[1]?.state).toBe("failed");
  expect(backend.calls.slice(1)).toEqual([{ command: "chat_retry", args: { session: SESSION } }]);
});

test("a refused retry says why and can be tried again", async () => {
  const backend = await opened({ messages: [question(1, "hi"), answer(2, { state: "failed" })] });
  backend.replies.chat_retry = () => Promise.reject({ kind: "refused", message: "not this folder" });
  expect(await conversation.retry()).toBe(false);
  expect(conversation.problemTitle).toBe("The question was not asked again.");
  expect(conversation.problem?.why).toBe("not this folder");
  expect(conversation.isReady).toBe(true);
  expect(conversation.messages.length).toBe(2);
});

test("a complete answer can't be asked for again", async () => {
  await opened({ messages: [question(1, "hi"), answer(2, { state: "complete" })] });
  expect(conversation.isUnanswered).toBe(false);
});

test("refused calls stay after the answer has ended, a card doesn't", async () => {
  const messages = [question(1, "hi"), answer(2)];
  const backend = await opened({ messages, refused: [{ tool: "a", why: "no" }] });
  await backend.tell({ type: "refused", answer: 2, call: { tool: "b", why: "never" } });
  await backend.tell({ type: "ask", answer: 2, card: cardOf({ tool: "c" }) });
  expect(conversation.card?.tool).toBe("c");
  await backend.tell(endOf(2, { state: "stopped" }));
  expect(conversation.card).toBeNull();
  expect(conversation.refused[2]?.map((call) => call.tool)).toEqual(["a", "b"]);
});

/** A running answer that waits at a card. */
const waiting = () => ({ messages: [question(1, "hi"), answer(2)], card: cardOf() });

test.each([
  ["no session", () => (conversation.session = null)],
  ["no running answer", () => (conversation.messages = [question(1, "hi")])],
  ["no card", () => (conversation.card = null)],
])("with %s, an answer to a card goes nowhere", async (_, take) => {
  const backend = await opened(waiting());
  take();
  await conversation.decide("approve");
  expect(backend.count("chat_decide")).toBe(0);
});

test("an answer to a card that was taken doesn't look again", async () => {
  const backend = await opened(waiting());
  backend.replies.chat_decide = () => true;
  await conversation.decide("deny");
  expect(backend.count("chat_decide")).toBe(1);
  expect(backend.count("chat_open")).toBe(1);
});

const OTHER = SESSION + 1;

/** Makes `chat_open` answer for both sessions, each with its own messages. */
function bothOpen(backend: Backend, views: Record<number, Partial<ChatView>> = {}) {
  backend.replies.chat_open = ({ session }) => {
    const id = typeof session === "number" ? session : SESSION;
    return viewOf({ session: id, ...views[id] });
  };
}

test("a late word that a card was gone doesn't reopen a session that was left", async () => {
  const backend = await opened(waiting());
  bothOpen(backend);
  const reply = later<boolean>();
  backend.replies.chat_decide = () => reply.promise;
  const decided = conversation.decide("approve");
  await conversation.open(OTHER);
  reply.resolve(false);
  await decided;
  expect(conversation.session).toBe(OTHER);
  expect(backend.count("chat_open")).toBe(2);
});

test("a send whose reply came doesn't keep another session, or a return to this one, waiting", async () => {
  const backend = await opened();
  bothOpen(backend);
  backend.replies.chat_send = () => 2;
  expect(await conversation.send("hi")).toBe(true);
  // Its event never comes here: the session is left first.
  await conversation.open(OTHER);
  expect(conversation.isReady).toBe(true);
  await conversation.open(SESSION);
  expect(conversation.isReady).toBe(true);
});

test("a send without a reply yet holds back its own session only", async () => {
  const backend = await opened();
  bothOpen(backend);
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  await conversation.open(OTHER);
  expect(conversation.asking).toBe(false);
  await conversation.open(SESSION);
  expect(conversation.asking).toBe(true);
  expect(await conversation.send("hi")).toBe(false);
  await conversation.open(OTHER);
  reply.resolve(2);
  expect(await sent).toBe(true);
  await conversation.open(SESSION);
  expect(conversation.asking).toBe(false);
  expect(backend.count("chat_send")).toBe(1);
});

test("a send that fails after a switch is said to be in another session", async () => {
  const backend = await opened();
  bothOpen(backend);
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  await conversation.open(OTHER);
  reply.reject({ kind: "folder_missing", message: "gone" });
  expect(await sent).toBe(false);
  expect(conversation.problemTitle).toContain("in another session was not sent");
  expect(conversation.folder?.missing).toBe(false);
  // Going on to read it doesn't wipe it, and then it is about this one.
  await conversation.open(SESSION);
  expect(conversation.problem?.why).toBe("gone");
  expect(conversation.problemTitle).toBe("Your message was not sent. It is still in the box.");
  // Once seen, it goes when its session is left.
  await conversation.open(OTHER);
  expect(conversation.problem).toBeNull();
});

test("a send that fails on the way back changes nothing of the session still on the screen", async () => {
  const backend = await opened();
  bothOpen(backend);
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  await conversation.open(OTHER);
  const view = later<ChatView>();
  backend.replies.chat_open = () => view.promise;
  const back = conversation.open(SESSION);
  reply.reject({ kind: "folder_missing", message: "gone" });
  expect(await sent).toBe(false);
  expect(conversation.session).toBe(OTHER);
  expect(conversation.folder?.missing).toBe(false);
  expect(conversation.problemTitle).toContain("in another session was not sent");
  view.resolve(viewOf());
  await back;
  expect(conversation.problemTitle).toBe("Your message was not sent. It is still in the box.");
});

test("a send that fails while its session is being left is still said", async () => {
  const backend = await opened();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sent = conversation.send("hi");
  const view = later<ChatView>();
  backend.replies.chat_open = () => view.promise;
  const away = conversation.open(OTHER);
  reply.reject({ kind: "store", message: "the disk is full" });
  await sent;
  view.resolve(viewOf({ session: OTHER }));
  await away;
  expect(conversation.problemTitle).toContain("in another session was not sent");
});

test("a running answer goes on after a switch away and back", async () => {
  const backend = await opened({ seq: 3, messages: [question(1, "hi"), answer(2, { text: "ab" })] });
  bothOpen(backend, { [SESSION]: { seq: 5, messages: [question(1, "hi"), answer(2, { text: "abcd" })] } });
  await conversation.open(OTHER);
  expect(conversation.running).toBeUndefined();
  await backend.send({ session: SESSION, seq: 4, type: "text", answer: 2, text: "c" });
  await backend.send({ session: SESSION, seq: 5, type: "text", answer: 2, text: "d" });
  expect(texts()).toEqual([]);
  await conversation.open(SESSION);
  expect(texts()).toEqual(["hi", "abcd"]);
  await backend.send({ session: SESSION, seq: 6, type: "text", answer: 2, text: "e" });
  expect(texts()).toEqual(["hi", "abcde"]);
  await conversation.stop();
  expect(backend.calls.filter((call) => call.command === "chat_stop")).toEqual([
    { command: "chat_stop", args: { session: SESSION, answer: 2 } },
  ]);
});

test("a stopped answer whose end never comes is looked at again, and can be stopped again", async () => {
  const messages = [question(1, "hi"), answer(2)];
  const backend = await opened({ messages });
  vi.useFakeTimers();
  try {
    await conversation.stop();
    await vi.advanceTimersByTimeAsync(1000);
    expect(backend.count("chat_open")).toBe(1);
    await vi.advanceTimersByTimeAsync(1500);
    expect(backend.count("chat_open")).toBe(2);
    // The backend still has it running.
    await conversation.stop();
    expect(backend.count("chat_stop")).toBe(2);
    backend.replies.chat_open = () => viewOf({ messages: [question(1, "hi"), answer(2, { state: "stopped" })] });
    await vi.advanceTimersByTimeAsync(2500);
    expect(conversation.last?.state).toBe("stopped");
    // Nothing is left to look at.
    await vi.advanceTimersByTimeAsync(5000);
    expect(backend.count("chat_open")).toBe(3);
  } finally {
    vi.useRealTimers();
  }
});

test("stop reaches the session on the screen, and events of the one before change nothing", async () => {
  const messages = [question(1, "hi"), answer(2, { text: "a" })];
  const backend = await opened({ messages });
  bothOpen(backend, { [OTHER]: { messages: [question(5, "yo"), answer(6, { text: "b" })] } });
  await conversation.open(OTHER);
  await backend.send({ session: SESSION, seq: 1, type: "text", answer: 2, text: "x" });
  expect(texts()).toEqual(["yo", "b"]);
  await conversation.stop();
  expect(backend.calls.filter((call) => call.command === "chat_stop")).toEqual([
    { command: "chat_stop", args: { session: OTHER, answer: 6 } },
  ]);
});

test("a session that doesn't open isn't shown as the one before, and is what Try again opens", async () => {
  const backend = await opened({ messages: [question(1, "hi")] });
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "the disk is full" });
  await conversation.open(OTHER);
  expect(conversation.openProblem).toBe("the disk is full");
  expect(conversation.session).toBeNull();
  // The text box is that session's already.
  expect(conversation.place).toBe(OTHER);
  expect(conversation.folder).toBeNull();
  expect(texts()).toEqual([]);
  bothOpen(backend);
  await conversation.open();
  expect(conversation.session).toBe(OTHER);
});

test("a folder that is refused when a message goes out is looked at again", async () => {
  const backend = await opened();
  const folder = project("app", { missing: true, problem: "it leads to /home/user" });
  backend.replies.chat_open = () => viewOf({ folder });
  backend.replies.chat_send = () => Promise.reject({ kind: "refused", message: "no" });
  expect(await conversation.send("hi")).toBe(false);
  expect(conversation.folder?.problem).toBe("it leads to /home/user");
  // The folder's own notice says it.
  expect(conversation.problem).toBeNull();
  expect(conversation.isReady).toBe(false);
});

test("a deleted chat leaves no refused calls, and deleting another changes nothing", async () => {
  const messages = [question(1, "hi"), answer(2)];
  const backend = await opened({ messages, refused: [{ tool: "a", why: "no" }] });
  await conversation.drop(OTHER);
  expect(conversation.session).toBe(SESSION);
  expect(conversation.refused[2]).toHaveLength(1);
  expect(backend.count("chat_open")).toBe(1);
  backend.replies.chat_open = () => viewOf({ session: OTHER });
  await conversation.drop(SESSION);
  expect(conversation.refused[2]).toBeUndefined();
  expect(conversation.session).toBe(OTHER);
  expect(conversation.messages).toEqual([]);
  expect(backend.calls[backend.calls.length - 1]).toEqual({ command: "chat_open", args: { session: null } });
});

test("a deleted chat leaves no problem, also not from a send that was on its way", async () => {
  const backend = await opened();
  backend.replies.chat_send = () => Promise.reject({ kind: "too_long", message: "too long" });
  await conversation.send("hi");
  await conversation.drop(SESSION);
  expect(conversation.problem).toBeNull();
  const reply = later<number>();
  backend.replies.chat_send = () => reply.promise;
  const sending = conversation.send("hi");
  await vi.waitFor(() => expect(backend.count("chat_send")).toBe(2));
  backend.replies.chat_open = () => viewOf({ session: OTHER });
  await conversation.drop(SESSION);
  reply.reject({ kind: "no_session", message: "gone" });
  expect(await sending).toBe(false);
  expect(conversation.problem).toBeNull();
  expect(conversation.asking).toBe(false);
});

test("deleting a chat while another is on its way keeps that one coming", async () => {
  const backend = await opened({ messages: [question(1, "hi")] });
  const view = later<ChatView>();
  backend.replies.chat_open = () => view.promise;
  const opening = conversation.open(OTHER);
  await conversation.drop(SESSION);
  expect(conversation.session).toBeNull();
  expect(texts()).toEqual([]);
  await vi.waitFor(() => expect(backend.count("chat_open")).toBe(2));
  view.resolve(viewOf({ session: OTHER }));
  await opening;
  expect(conversation.session).toBe(OTHER);
});

test("deleting a chat that didn't open goes to the one used last", async () => {
  const backend = await opened();
  backend.replies.chat_open = () => Promise.reject({ kind: "store", message: "the disk is full" });
  await conversation.open(OTHER);
  backend.replies.chat_open = () => viewOf();
  await conversation.drop(OTHER);
  expect(conversation.openProblem).toBe("");
  expect(conversation.session).toBe(SESSION);
});

test("a newer list says how the open session's folder is", async () => {
  await opened({ folder: project("app") });
  conversation.see([entryOf(OTHER, { folder: project("b", { missing: true }) })]);
  expect(conversation.isReady).toBe(true);
  conversation.see([entryOf(SESSION, { folder: project("app", { missing: true }) })]);
  expect(conversation.isReady).toBe(false);
});
