// The Markdown an answer is drawn from. It only makes a tree of words, never HTML, so nothing a
// model writes becomes live. A model decides the text, so every step takes linear time.
import { closesFence, fenceOf, type Fence, widthOf } from "./text";

export type Inline =
  | string
  | { type: "strong" | "em"; children: Inline[] }
  | { type: "code"; text: string }
  | { type: "link"; children: Inline[]; address: string }
  | { type: "image"; alt: string; address: string };

export type Align = "left" | "center" | "right" | null;

export type Block =
  | { type: "paragraph"; children: Inline[] }
  | { type: "heading"; level: number; children: Inline[] }
  | { type: "code"; label: string; text: string }
  /** `start` is null for a bulleted list. */
  | { type: "list"; start: number | null; items: Block[][] }
  | { type: "quote"; blocks: Block[] }
  | { type: "table"; align: Align[]; head: Inline[][]; rows: Inline[][][] }
  | { type: "rule" };

/** How deep quotes, lists and styles go. Beyond it they show as written. */
const DEPTH = 8;
/** How long a piece of text can be and still be taken apart anew as it grows. */
export const LONGEST = 30_000;
/** How many pieces an answer is cut into at most; the rest is one plain piece. */
const PIECES = 3_000;
/** How far a link's address is looked for. */
const ADDRESS = 2_000;

const MARKER = /^([ \t]*)([-*+]|\d{1,9}[.)])([ \t]+|$)/;

// ---- Pieces -------------------------------------------------------------------------------

/**
 * The answer cut at its blank lines and around its code blocks. While it grows only the last
 * piece changes, so the ones before are neither taken apart nor drawn again. A list stays one
 * piece over its blank lines, until it is long.
 */
export function piecesOf(text: string): string[] {
  const pieces: string[] = [];
  let lines: string[] = [];
  let length = 0;
  let fence: Fence | null = null;
  /** Whether the open block stands by itself, not in a list. */
  let isAlone = false;
  let hasBlank = false;

  const cut = () => {
    while (lines.length > 0 && lines[lines.length - 1]?.trim() === "") lines.pop();
    if (lines.length > 0) pieces.push(lines.join("\n"));
    lines = [];
    length = 0;
    hasBlank = false;
  };
  const add = (line: string) => {
    lines.push(line);
    length += line.length + 1;
  };
  const isList = () => MARKER.test(lines[0] ?? "");

  const all = text.split(/\r?\n/);
  for (let at = 0; at < all.length; at++) {
    const line = all[at] as string;
    if (pieces.length >= PIECES) {
      pieces.push(all.slice(at).join("\n"));
      return pieces;
    }
    // A list's item has ended where a line isn't indented, and its open block with it.
    if (fence && !isAlone && /^\S/.test(line)) fence = null;
    if (fence) {
      add(line);
      if (!closesFence(fence, line)) continue;
      fence = null;
      if (isAlone) cut();
      continue;
    }
    if (line.trim() === "") {
      if (lines.length === 0) continue;
      hasBlank = true;
      add(line);
      continue;
    }
    const inList = MARKER.test(line);
    if (hasBlank && !/^[ \t]/.test(line) && !(inList && isList() && length < LONGEST)) cut();
    hasBlank = false;
    fence = fenceOf(line.replace(MARKER, ""));
    if (fence) {
      isAlone = !inList && !isList();
      if (isAlone) cut();
    }
    add(line);
  }
  cut();
  return pieces;
}

/** Whether a piece is too long to be taken apart again with each word that comes. */
export function isTooLong(piece: string): boolean {
  if (piece.length <= LONGEST) return false;
  // A code block is one run of text however long it is.
  const end = piece.indexOf("\n");
  return fenceOf(end < 0 ? piece : piece.slice(0, end)) === null;
}

// ---- Blocks -------------------------------------------------------------------------------

interface Marker {
  indent: number;
  /** How wide the marker and the spaces after it are with the indent. */
  content: number;
  /** The first number; null for a bullet. */
  start: number | null;
  rest: string;
}

function markerOf(line: string): Marker | null {
  const found = MARKER.exec(line);
  if (!found) return null;
  const [all, indent = "", mark = ""] = found;
  return {
    indent: widthOf(indent),
    content: widthOf(all),
    start: /\d/.test(mark) ? parseInt(mark, 10) : null,
    rest: line.slice(all.length),
  };
}

const indentOf = (line: string) => widthOf(/^[ \t]*/.exec(line)?.[0] ?? "");

/** The line without up to `width` of its indent. */
function outdent(line: string, width: number): string {
  let at = 0;
  for (let seen = 0; seen < width && (line[at] === " " || line[at] === "\t"); at++) seen += line[at] === "\t" ? 4 : 1;
  return line.slice(at);
}

const QUOTE = /^ {0,3}> ?/;

function isRule(line: string): boolean {
  const marks = line.replace(/\s/g, "");
  return marks.length >= 3 && /^(-+|\*+|_+)$/.test(marks) && indentOf(line) < 4;
}

function headingOf(line: string): { level: number; text: string } | null {
  const found = /^ {0,3}(#{1,6})(?:[ \t]+|$)/.exec(line);
  if (!found) return null;
  let text = line.slice(found[0].length).trimEnd();
  // Marks that close the heading are no words of it.
  let end = text.length;
  while (text[end - 1] === "#") end--;
  if (end < text.length && (end === 0 || text[end - 1] === " ")) text = text.slice(0, end).trimEnd();
  return { level: (found[1] as string).length, text };
}

/** A table row's cells; `\|` is a bar within one. */
function cellsOf(line: string): string[] {
  const row = line.trim();
  const cells: string[] = [];
  let cell = "";
  for (let at = row.startsWith("|") ? 1 : 0; at < row.length; at++) {
    if (row[at] === "\\" && row[at + 1] === "|") cell += row[++at];
    else if (row[at] === "|") {
      cells.push(cell.trim());
      cell = "";
    } else cell += row[at];
  }
  if (cell.trim() !== "") cells.push(cell.trim());
  return cells;
}

/** How each column is aligned, if the line is the one under a table's head. */
function alignmentsOf(line: string | undefined, columns: number): Align[] | null {
  if (!line?.includes("|")) return null;
  const cells = cellsOf(line);
  if (cells.length !== columns || !cells.every((cell) => /^:?-+:?$/.test(cell))) return null;
  return cells.map((cell) => {
    if (cell.endsWith(":")) return cell.startsWith(":") ? "center" : "right";
    return cell.startsWith(":") ? "left" : null;
  });
}

/** How the table that begins at `at` is aligned; null if none does. */
function tableAt(lines: string[], at: number, isOpen: boolean): Align[] | null {
  const line = lines[at] as string;
  if (!line.includes("|")) return null;
  const columns = cellsOf(line).length;
  const found = alignmentsOf(lines[at + 1], columns);
  if (found || !isOpen || !line.trimStart().startsWith("|")) return found;
  // Still being written: the line under the head has not all come.
  const under = lines[at + 1] ?? "";
  return at + 2 >= lines.length && /^[\s|:-]*$/.test(under) ? Array<Align>(columns).fill(null) : null;
}

/** Whether a line ends the paragraph before it. */
function startsBlock(lines: string[], at: number, depth: number, isOpen: boolean): boolean {
  const line = lines[at] as string;
  if (fenceOf(line) || headingOf(line) || isRule(line)) return true;
  if (tableAt(lines, at, isOpen)) return true;
  if (depth >= DEPTH) return false;
  if (QUOTE.test(line)) return true;
  const marker = markerOf(line);
  // Only a list that begins at 1, so that a year at the start of a line stays in its sentence.
  return marker !== null && marker.rest !== "" && (marker.start === null || marker.start === 1);
}

/** A block that begins at a line, and the line after it. */
type Read = [Block, number];

function readCode(lines: string[], at: number, fence: Fence): Read {
  const body: string[] = [];
  let next = at + 1;
  for (; next < lines.length; next++) {
    const line = lines[next] as string;
    if (closesFence(fence, line)) {
      next++;
      break;
    }
    body.push(outdent(line, fence.width));
  }
  return [{ type: "code", label: fence.label, text: body.join("\n") }, next];
}

function readQuote(lines: string[], at: number, depth: number, isOpen: boolean): Read {
  const body: string[] = [];
  let next = at;
  for (; next < lines.length && QUOTE.test(lines[next] as string); next++) {
    body.push((lines[next] as string).replace(QUOTE, ""));
  }
  return [{ type: "quote", blocks: blocksOf(body, depth + 1, isOpen && next === lines.length) }, next];
}

/** The lines of one item without their indent, and the line after them. */
function itemLines(lines: string[], at: number, list: Marker, item: Marker): [string[], number] {
  const body = [item.rest];
  let next = at + 1;
  while (next < lines.length) {
    let after = next;
    while (after < lines.length && (lines[after] as string).trim() === "") after++;
    const line = lines[after];
    // What is indented under the marker is the item's, over blank lines too.
    if (line === undefined || indentOf(line) < list.indent + 2) break;
    for (; next < after; next++) body.push("");
    body.push(outdent(line, Math.min(indentOf(line), item.content)));
    next++;
  }
  return [body, next];
}

function readList(lines: string[], at: number, first: Marker, depth: number, isOpen: boolean): Read {
  const items: Block[][] = [];
  let next = at;
  while (next < lines.length) {
    let after = next;
    while (after < lines.length && (lines[after] as string).trim() === "") after++;
    const line = lines[after] ?? "";
    const item = isRule(line) ? null : markerOf(line);
    const isSibling = item && item.indent <= first.indent + 1 && (item.start === null) === (first.start === null);
    if (!isSibling) break;
    const [body, end] = itemLines(lines, after, first, item);
    items.push(blocksOf(body, depth + 1, isOpen && end === lines.length));
    next = end;
  }
  return [{ type: "list", start: first.start, items }, next];
}

function readTable(lines: string[], at: number, align: Align[]): Read {
  const rows: Inline[][][] = [];
  let next = at + 2;
  for (; next < lines.length && (lines[next] as string).includes("|"); next++) {
    const cells = cellsOf(lines[next] as string);
    // What has more cells than the head keeps them in its last, so that nothing is lost.
    if (cells.length > align.length) cells.push(cells.splice(align.length - 1).join(" | "));
    rows.push(cells.map(inlineOf));
  }
  const head = cellsOf(lines[at] as string).map(inlineOf);
  return [{ type: "table", align, head, rows }, Math.min(next, lines.length)];
}

function readParagraph(lines: string[], at: number, depth: number, isOpen: boolean): Read {
  let next = at + 1;
  while (next < lines.length && (lines[next] as string).trim() !== "" && !startsBlock(lines, next, depth, isOpen)) next++;
  return [{ type: "paragraph", children: inlineOf(lines.slice(at, next).join("\n")) }, next];
}

/** The block that begins at `at`, a line with words. */
function blockAt(lines: string[], at: number, depth: number, isOpen: boolean): Read {
  const line = lines[at] as string;
  const fence = fenceOf(line);
  if (fence) return readCode(lines, at, fence);
  const heading = headingOf(line);
  if (heading) return [{ type: "heading", level: heading.level, children: inlineOf(heading.text) }, at + 1];
  if (isRule(line)) return [{ type: "rule" }, at + 1];
  if (depth < DEPTH && QUOTE.test(line)) return readQuote(lines, at, depth, isOpen);
  const marker = depth < DEPTH ? markerOf(line) : null;
  if (marker) return readList(lines, at, marker, depth, isOpen);
  const align = tableAt(lines, at, isOpen);
  if (align) return readTable(lines, at, align);
  return readParagraph(lines, at, depth, isOpen);
}

function blocksOf(lines: string[], depth: number, isOpen: boolean): Block[] {
  const blocks: Block[] = [];
  let at = 0;
  while (at < lines.length) {
    if ((lines[at] as string).trim() === "") {
      at++;
      continue;
    }
    const [block, next] = blockAt(lines, at, depth, isOpen);
    blocks.push(block);
    at = next;
  }
  return blocks;
}

/** A piece's blocks. `isOpen` while more may be added at its end. */
export const parse = (piece: string, isOpen = false): Block[] => blocksOf(piece.split("\n"), 0, isOpen);

// ---- Within a line ------------------------------------------------------------------------

/** A mark that may yet open a style or a link: `at` is its place among the nodes. */
interface Opener {
  mark: "*" | "**" | "_" | "__" | "[";
  at: number;
  /** How deep the deepest style after it goes. */
  depth: number;
  isImage?: boolean;
}

/** The nodes of a line as far as it has been read. */
class Line {
  nodes: Inline[] = [];
  #openers: Opener[] = [];
  /** For each mark, where in `#openers` it stands, the newest last. */
  #places = new Map<Opener["mark"], number[]>();

  open(mark: Opener["mark"], written: string, isImage = false): void {
    const places = this.#places.get(mark) ?? [];
    this.#places.set(mark, places);
    places.push(this.#openers.length);
    this.#openers.push({ mark, at: this.nodes.length, depth: 0, isImage });
    this.nodes.push(written);
  }

  /** Where the newest opener of this mark stands; -1 if there is none. */
  find(mark: Opener["mark"]): number {
    const places = this.#places.get(mark);
    return places?.[places.length - 1] ?? -1;
  }

  /** Takes the opener at `place` and all after it, which stay as written. */
  take(place: number): Opener {
    let opener: Opener | undefined;
    let depth = 0;
    while (this.#openers.length > place) {
      opener = this.#openers.pop() as Opener;
      this.#places.get(opener.mark)?.pop();
      depth = Math.max(depth, opener.depth);
    }
    return { ...(opener as Opener), depth };
  }

  /** The nodes after an opener, which goes with them. */
  after(opener: Opener): Inline[] {
    const inside = this.nodes.splice(opener.at + 1);
    this.nodes.pop();
    return joined(inside);
  }

  /** Notes on the newest opener that there is a style this deep after it. */
  holds(depth: number): void {
    const last = this.#openers[this.#openers.length - 1];
    if (last) last.depth = Math.max(last.depth, depth);
  }

  /** Makes a style of what follows the opener at `place`. False if that is too deep. */
  style(place: number): boolean {
    const opener = this.take(place);
    const depth = opener.depth + 1;
    this.holds(depth);
    if (depth > DEPTH) return false;
    const type = opener.mark.length === 2 ? "strong" : "em";
    this.nodes.push({ type, children: this.after(opener) });
    return true;
  }
}

/** The nodes with the words that stand side by side as one. */
function joined(nodes: Inline[]): Inline[] {
  const out: Inline[] = [];
  let words: string[] = [];
  const add = () => {
    const text = words.join("");
    if (text !== "") out.push(text);
    words = [];
  };
  for (const node of nodes) {
    if (typeof node === "string") words.push(node);
    else {
      add();
      out.push(node);
    }
  }
  add();
  return out;
}

const isSpace = (char: string) => /\s/.test(char);
const isWordChar = (char: string) => /[\p{L}\p{N}]/u.test(char);

/** How many of `char` stand at `at`. */
function runAt(text: string, at: number, char: string): number {
  let end = at;
  while (text[end] === char) end++;
  return end - at;
}

/** Where each run of backticks begins, by how long it is. */
function backtickRuns(text: string): Map<number, number[]> {
  const runs = new Map<number, number[]>();
  for (let at = text.indexOf("`"); at >= 0; at = text.indexOf("`", at)) {
    const length = runAt(text, at, "`");
    const places = runs.get(length) ?? [];
    runs.set(length, places);
    places.push(at);
    at += length;
  }
  // The newest last, so that the next one is taken from the end.
  for (const places of runs.values()) places.reverse();
  return runs;
}

/** The code between the backticks at `at` and the next run as long, and where it ends. */
function codeAt(text: string, at: number, length: number, runs: Map<number, number[]>): [Inline, number] | null {
  const places = runs.get(length) ?? [];
  while (places.length > 0 && (places[places.length - 1] as number) <= at) places.pop();
  const end = places.pop();
  if (end === undefined) return null;
  let code = text.slice(at + length, end);
  if (code.startsWith(" ") && code.endsWith(" ") && code.trim() !== "") code = code.slice(1, -1);
  return [{ type: "code", text: code }, end + length];
}

/** The address of a link from its "(", and where the link ends. */
function addressAt(text: string, at: number): [string, number] | null {
  let end = at + 1;
  let open = 0;
  const limit = Math.min(text.length, end + ADDRESS);
  for (; end < limit; end++) {
    const char = text[end] as string;
    if (isSpace(char) || (char === ")" && open === 0)) break;
    if (char === "(") open++;
    if (char === ")") open--;
  }
  const address = text.slice(at + 1, end);
  return address !== "" && text[end] === ")" ? [address, end + 1] : null;
}

/** Ends a link or an image at the "]" at `at`; returns where to read on. */
function bracket(line: Line, text: string, at: number): number {
  const place = line.find("[");
  if (place < 0) {
    line.nodes.push("]");
    return at + 1;
  }
  const opener = line.take(place);
  line.holds(opener.depth);
  const target = text[at + 1] === "(" ? addressAt(text, at + 1) : null;
  if (!target) {
    line.nodes.push("]");
    return at + 1;
  }
  const [address, end] = target;
  const children = line.after(opener);
  if (opener.isImage) line.nodes.push({ type: "image", alt: wordsOf(children), address });
  else line.nodes.push({ type: "link", children, address });
  return end;
}

/** The words of some nodes, without their styles. */
export function wordsOf(nodes: Inline[]): string {
  return nodes
    .map((node) => {
      if (typeof node === "string") return node;
      if (node.type === "code") return node.text;
      return node.type === "image" ? node.alt : wordsOf(node.children);
    })
    .join("");
}

/** Takes the run of `*` or `_` at `at`, as ends and beginnings of styles. */
function emphasis(line: Line, text: string, at: number): number {
  const char = text[at] as "*" | "_";
  const length = runAt(text, at, char);
  const before = text[at - 1] ?? " ";
  const after = text[at + length] ?? " ";
  // An underscore within a word, as in a name, is no mark.
  const canOpen = !isSpace(after) && !(char === "_" && isWordChar(before));
  const canClose = !isSpace(before) && !(char === "_" && isWordChar(after));
  const one = char;
  const two = `${char}${char}` as "**" | "__";

  let left = length <= 3 ? length : 0;
  while (canClose && left > 0) {
    const single = line.find(one);
    const double = left >= 2 ? line.find(two) : -1;
    const place = Math.max(single, double);
    if (place < 0) break;
    const mark = place === double ? two : one;
    if (!line.style(place)) line.nodes.push(mark);
    left -= mark.length;
  }
  if (length > 3 || !canOpen) line.nodes.push(length > 3 ? text.slice(at, at + length) : char.repeat(left));
  else {
    if (left >= 2) line.open(two, two);
    if (left % 2 === 1) line.open(one, one);
  }
  return at + length;
}

/** The words and marks of a paragraph, a heading or a cell. */
export function inlineOf(text: string): Inline[] {
  const line = new Line();
  const runs = backtickRuns(text);
  const special = /[\\`*_[\]!]/g;
  let from = 0;
  for (let found = special.exec(text); found; found = special.exec(text)) {
    const at = found.index;
    const char = found[0];
    line.nodes.push(text.slice(from, at));
    let next = at + 1;
    if (char === "\\") {
      // A sign after it is that sign and nothing more.
      const sign = text[at + 1] ?? "";
      const isSign = /^[!-/:-@[-`{-~]$/.test(sign);
      line.nodes.push(isSign ? sign : char);
      if (isSign) next++;
    } else if (char === "`") {
      const length = runAt(text, at, "`");
      const code = codeAt(text, at, length, runs);
      line.nodes.push(code ? code[0] : text.slice(at, at + length));
      next = code ? code[1] : at + length;
    } else if (char === "[") line.open("[", "[");
    else if (char === "!") {
      if (text[at + 1] === "[") {
        line.open("[", "![", true);
        next++;
      } else line.nodes.push("!");
    } else if (char === "]") next = bracket(line, text, at);
    else next = emphasis(line, text, at);
    from = special.lastIndex = next;
  }
  line.nodes.push(text.slice(from));
  return joined(line.nodes);
}
