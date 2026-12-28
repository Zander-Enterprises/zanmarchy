// What the chat says about an answer and about sending, in one place, so the
// screen and a screen reader are told the same.
import type { Conversation } from "./conversation.svelte";
import type { Message, State } from "./protocol";
import { visible } from "./text";

/** How far an answer is. */
const STATES: Record<State, string> = {
  running: "Still writing…",
  complete: "Complete.",
  stopped: "Stopped before it was finished.",
  failed: "Failed before it was finished.",
  interrupted: "Interrupted: Rook ended while this was being written.",
};

export const ANSWERING = "Rook is answering.";
export const ASKING = "The answer waits for your permission. Answer the card above the text box, or press Stop.";
/** After text from `rook --ask`. */
export const ASKED =
  "Another program added text here. Read all of it, scrolling if it is long, then press Send: Enter doesn't send it.";

export const ended = (state: State) => `Rook's answer has ended. ${STATES[state]}`;

/** After the owner went to another session, whose title is `title`. */
export function opened(title: string, conversation: Conversation): string {
  const { folder, running, card } = conversation;
  const what = folder?.worktree ? "worktree" : "project folder";
  const place = folder?.kind === "home" ? "Home, with broad access" : `${what} ${visible(folder?.path ?? "")}`;
  const missing = folder?.problem ? ` It can't be used: ${visible(folder.problem)}.` : " The folder is missing.";
  const doing = running ? ` ${card ? ASKING : ANSWERING}` : "";
  return `Opened ${title}, in ${place}.${folder?.missing ? missing : ""}${doing}`;
}

/** Why the first words can take long. No event says which of these it is. */
export const WHY_SLOW =
  "The model may be loading or busy. If Rook has to start its engine, it first looks through the chat's folder, which can take a while.";

/** What is known of an answer that is being written. `hasUsedTool`: it has asked for one. */
export function doingOf(answer: Message, hasUsedTool: boolean): string {
  if (answer.thinking_since_ms !== undefined) return "The model is thinking.";
  if (answer.text !== "") return STATES.running;
  return hasUsedTool ? "The model has used a tool and has written no words yet." : "Waiting for the first words.";
}

/** The line under an answer that has ended; empty under one that is complete. */
export function stateOf(answer: Message): string {
  if (answer.state === "complete") return answer.text === "" ? "The model wrote nothing." : "";
  return STATES[answer.state];
}

/** A length of time, as "5 s", "2 min 05 s" or "1 h 02 min". */
export function elapsed(milliseconds: number): string {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  const two = (count: number) => String(count).padStart(2, "0");
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ${two(seconds % 60)} s`;
  return `${Math.floor(seconds / 3600)} h ${two(Math.floor(seconds / 60) % 60)} min`;
}

/** Stands by the composer of a chat that answers in the cloud. */
export const CLOUD_STANDING = "Cloud: text leaves this PC";

/** Which model wrote an answer: only what the engine reported. A cloud answer
 * is named by Rook's own mark, however far it got: there is one cloud model. */
export function modelOf(answer: Message): string {
  if (answer.cloud) return "Cloud: DeepSeek Flash";
  if (answer.model !== null) return answer.model;
  if (answer.state === "running") return "the model is shown when the answer ends";
  return answer.engine === null ? "model not reported" : `model not reported by ${answer.engine}`;
}

/** During the send pause; true whether the box changed by a switch, typing or rook --ask. */
const HELD = "Send isn't ready yet: the text in the box just changed.";

/** Why nothing can go out now; empty if a message can. */
function whyNot(conversation: Conversation): string {
  if (conversation.openProblem !== "") return "Nothing can be sent until the conversation opens.";
  if (conversation.card) return ASKING;
  if (conversation.folder?.problem) return "Nothing can be sent while the folder can't be used.";
  if (conversation.folder?.missing) return "Nothing can be sent while the folder is missing.";
  if (conversation.running) return "Rook is answering. You can type now and send when it has ended.";
  if (conversation.asking) return "Sending…";
  if (conversation.switching) return `${conversation.switching} You can type now and send when it is done.`;
  if (conversation.opening) return "Opening the conversation…";
  return "";
}

/**
 * The line under the text box: what sends now, or why nothing can go out.
 * `hasAsked` while text from `rook --ask` waits to be read. `held` while the
 * pause keeps Send from sending text the owner may not have seen yet.
 */
export function hintFor(conversation: Conversation, hasAsked: boolean, held: boolean): string {
  const reason = whyNot(conversation) || (held ? HELD : "");
  if (hasAsked) return reason === "" ? ASKED : `${ASKED} ${reason}`;
  return reason === "" ? "Enter sends. Shift+Enter makes a new line." : reason;
}
