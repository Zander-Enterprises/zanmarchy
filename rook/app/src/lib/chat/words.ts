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
  const place = folder?.kind === "home" ? "Home, with broad access" : `project folder ${visible(folder?.path ?? "")}`;
  const missing = folder?.problem ? ` It can't be used: ${visible(folder.problem)}.` : " The folder is missing.";
  const doing = running ? ` ${card ? ASKING : ANSWERING}` : "";
  return `Opened ${title}, in ${place}.${folder?.missing ? missing : ""}${doing}`;
}

/** The line under an answer; empty under one that is complete. */
export function stateOf(answer: Message): string {
  if (answer.text === "") {
    // No event says which of these it is.
    if (answer.state === "running")
      return "Waiting for the first words. The model may be loading or busy. If Rook has to start its engine, it first looks through the chat's folder, which can take a while.";
    if (answer.state === "complete") return "The model wrote nothing.";
  }
  return answer.state === "complete" ? "" : STATES[answer.state];
}

/** Which model wrote an answer: only what the engine reported. */
export function modelOf(answer: Message): string {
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
