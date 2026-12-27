// A Rust file's functions and types with their lines, from the parser the
// editor already colours the code with.
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";

export interface OutlineItem {
  kind: "function" | "type" | "other";
  name: string;
  /** From 1. */
  line: number;
  /** Where the name stands, and where the whole item starts and ends. */
  at: number;
  from: number;
  to: number;
  /** From 0; more for what stands in an impl, a trait or a module. */
  level: number;
}

export interface Outline {
  items: OutlineItem[];
  /** The parser has not reached the file's end. */
  isCut: boolean;
}

/** The node that holds each kind of item's name. */
const NAMED: Record<string, { kind: OutlineItem["kind"]; name: string }> = {
  FunctionItem: { kind: "function", name: "BoundIdentifier" },
  StructItem: { kind: "type", name: "TypeIdentifier" },
  EnumItem: { kind: "type", name: "TypeIdentifier" },
  UnionItem: { kind: "type", name: "TypeIdentifier" },
  TraitItem: { kind: "type", name: "TypeIdentifier" },
  TypeItem: { kind: "type", name: "TypeIdentifier" },
  ConstItem: { kind: "other", name: "BoundIdentifier" },
  StaticItem: { kind: "other", name: "BoundIdentifier" },
  ModItem: { kind: "other", name: "BoundIdentifier" },
};

/** The most time one look may take from typing, in milliseconds. */
const PARSE_TIME = 20;

type Node = ReturnType<typeof syntaxTree>["topNode"];

function itemOf(state: EditorState, node: Node, level: number): OutlineItem | null {
  const place = (kind: OutlineItem["kind"], name: string, at: number): OutlineItem => ({
    kind,
    name,
    line: state.doc.lineAt(at).number,
    at,
    from: node.from,
    to: node.to,
    level,
  });
  // An impl has no name of its own: what stands before its braces says what it is.
  if (node.name === "ImplItem") {
    const body = node.getChild("DeclarationList");
    const head = state.sliceDoc(node.from, body?.from ?? node.to).replace(/\s+/g, " ").trim();
    return place("type", head, node.from);
  }
  const named = NAMED[node.name];
  const name = named && node.getChild(named.name);
  return name ? place(named.kind, state.sliceDoc(name.from, name.to), name.from) : null;
}

function itemsIn(state: EditorState, parent: Node, level: number): OutlineItem[] {
  const items: OutlineItem[] = [];
  for (let node = parent.firstChild; node; node = node.nextSibling) {
    const item = itemOf(state, node, level);
    if (item) items.push(item);
    // Not into a function: what it holds is its own matter.
    const body = node.name === "FunctionItem" ? null : node.getChild("DeclarationList");
    if (body) items.push(...itemsIn(state, body, level + 1));
  }
  return items;
}

export function outlineOf(state: EditorState): Outline {
  const tree = ensureSyntaxTree(state, state.doc.length, PARSE_TIME) ?? syntaxTree(state);
  return { items: itemsIn(state, tree.topNode, 0), isCut: tree.length < state.doc.length };
}

/** The innermost item that holds this place, if any. */
export function itemAt(items: readonly OutlineItem[], place: number): OutlineItem | undefined {
  // The last one that holds it: what stands inside comes after what holds it.
  return [...items].reverse().find((item) => item.from <= place && place <= item.to);
}
