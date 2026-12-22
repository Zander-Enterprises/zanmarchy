// Tests for how the window catches up with the chat backend, and for sending,
// stopping and asking again, without a screen.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import { Conversation } from "./conversation.svelte";
import { answer, Backend, endOf, later, question, SESSION, viewOf } from "./fixtures/backend";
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
  expect(conversation.problem).toEqual({ what: "The question was not asked again.", why: "not this folder" });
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
  await backend.tell({ type: "ask", answer: 2, card: { tool: "c", input: {}, files: [] } });
  expect(conversation.card?.tool).toBe("c");
  await backend.tell(endOf(2, { state: "stopped" }));
  expect(conversation.card).toBeNull();
  expect(conversation.refused[2]?.map((call) => call.tool)).toEqual(["a", "b"]);
});
