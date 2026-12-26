// Takes an answer's text apart into paragraphs and code blocks. Nothing here
// makes HTML: the view shows both as text, so an answer can't bring in markup,
// images or links.

export interface Part {
  kind: "text" | "code";
  text: string;
  /** What the model wrote after the opening fence, usually a language. */
  label: string;
}

// `[^]`, not `.`: a line separator in the line would make this take quadratic time.
const FENCE = /^(\s*)(`{3,}|~{3,})([^]*)$/;
// A fence opens a block at any indent, as models indent the blocks in their
// lists. One indented this much more than the opener is part of the code.
const DEEPER = 4;
export const widthOf = (indent: string) => indent.replace(/\t/g, "    ").length;

export interface Fence {
  marks: string;
  /** How far its line is indented. */
  width: number;
  /** What the model wrote after it, usually a language. */
  label: string;
}

/** The block this line opens, if it is a fence. */
export function fenceOf(line: string): Fence | null {
  const [, indent = "", marks = "", rest = ""] = FENCE.exec(line) ?? [];
  // Backticks later in the line make it code within a sentence, not a fence.
  if (marks === "" || (marks.startsWith("`") && rest.includes("`"))) return null;
  return { marks, width: widthOf(indent), label: rest.trim() };
}

/** Whether this line ends the block `fence` opened. */
export function closesFence(fence: Fence, line: string): boolean {
  const [, indent = "", marks = "", rest = ""] = FENCE.exec(line) ?? [];
  const isDeeper = widthOf(indent) >= fence.width + DEEPER;
  return marks.startsWith(fence.marks) && rest.trim() === "" && !isDeeper;
}

/**
 * The parts in order. Each paragraph is its own, so while an answer grows only
 * its last part changes, and a selection in the others stays. A block that isn't
 * closed yet is code to the end.
 */
export function partsOf(text: string): Part[] {
  const parts: Part[] = [];
  let lines: string[] = [];
  let fence: Fence | null = null;

  const addText = () => {
    if (lines.length > 0) parts.push({ kind: "text", text: lines.join("\n"), label: "" });
    lines = [];
  };
  const addCode = (label: string) => {
    parts.push({ kind: "code", text: lines.join("\n"), label });
    lines = [];
  };

  for (const line of text.split(/\r?\n/)) {
    const opened: Fence | null = fence ? null : fenceOf(line);
    if (opened) {
      addText();
      fence = opened;
    } else if (fence && closesFence(fence, line)) {
      addCode(fence.label);
      fence = null;
    } else if (!fence && line.trim() === "") {
      addText();
    } else {
      lines.push(line);
    }
  }
  if (fence) addCode(fence.label);
  else addText();
  return parts;
}

// The control characters but tab and line feed, and then the same as INVISIBLE in
// src-tauri/src/policy/paths.rs, which says what they are; a test compares them.
export const INVISIBLE =
  /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u00ad\u034f\u061c\u115f\u1160\u180b-\u180f\u200b-\u200f\u2028-\u202e\u2060-\u206f\u3164\ufe00-\ufe0e\ufeff\uffa0\u{1bca0}-\u{1bca3}\u{1d173}-\u{1d17a}\u{e0000}-\u{e0fff}]/gu;

export const writtenOut = (hidden: string) => `\\u{${hidden.codePointAt(0)?.toString(16)}}`;

/**
 * Text with the characters nobody would see, or that turn the order of others
 * around, written out like \u{202e}. For code, tool names and paths, where what
 * is read must be what is there.
 */
export function visible(text: string): string {
  return text.replace(INVISIBLE, writtenOut);
}

export const oneLine = (text: string) => text.replace(/[\t\n]/g, writtenOut);

/**
 * `visible` for what must stay on one line, such as a tool's name: tabs and line
 * breaks are written out too, so none can pass for the end of it.
 */
export function visibleLine(text: string): string {
  return oneLine(visible(text));
}

/**
 * A code block as it is copied: as it is shown, so that nothing unseen goes along, and without
 * line breaks at its end, which would run the last line where it is pasted.
 */
export function codeToCopy(code: string): string {
  let end = code.length;
  while (code[end - 1] === "\n") end--;
  return visible(code.slice(0, end));
}

/**
 * What stays in the message box once `sent` has gone out: text that was added
 * below it meanwhile. A draft that was changed otherwise stays whole.
 */
export function withoutSent(draft: string, sent: string): string {
  if (!draft.startsWith(sent)) return draft;
  const rest = draft.slice(sent.length);
  return rest === "" || rest.startsWith("\n") ? rest.replace(/^\n+/, "") : draft;
}
