// Indent guides. Each line gets a class that says how many to draw: the content
// security policy blocks a style attribute, and theme.ts holds the classes.
import { countColumn, type EditorState, RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** The widths of one indent step there are classes for, and the most guides on a line. */
export const GUIDE_STEPS = [2, 3, 4, 8] as const;
export const GUIDE_LEVELS = 16;

/** How far into a file its step is looked for, and how far past blank lines for a neighbour. */
const LOOKED_AT = 200;
const BLANKS = 50;

/** The columns of a line's indent, or null for a blank line. */
function indentOf(state: EditorState, number: number): number | null {
  const text = state.doc.line(number).text;
  const first = text.search(/\S/);
  return first < 0 ? null : countColumn(text, state.tabSize, first);
}

/** One step of this file's indent: its smallest one, or a tab's width if it has none. */
function stepOf(state: EditorState): number {
  let smallest = Infinity;
  for (let number = 1; number <= Math.min(state.doc.lines, LOOKED_AT); number++) {
    const indent = indentOf(state, number) ?? 0;
    // One column is a comment's star, not a step.
    if (indent > 1) smallest = Math.min(smallest, indent);
  }
  const found = smallest === Infinity ? state.tabSize : smallest;
  return [...GUIDE_STEPS].reverse().find((step) => step <= found) ?? GUIDE_STEPS[0];
}

/** The indent of the closest line that is not blank, going one way. */
function neighbour(state: EditorState, number: number, way: 1 | -1): number {
  for (let at = number + way; at >= 1 && at <= state.doc.lines && Math.abs(at - number) <= BLANKS; at += way) {
    const indent = indentOf(state, at);
    if (indent !== null) return indent;
  }
  return 0;
}

/** A blank line carries on the guides that the lines around it both have. */
function levelsOf(state: EditorState, number: number, step: number): number {
  const indent = indentOf(state, number) ?? Math.min(neighbour(state, number, -1), neighbour(state, number, 1));
  return Math.min(Math.ceil(indent / step), GUIDE_LEVELS);
}

/** Only the lines in sight, so that a large file costs no more than a small one. */
function guidesIn(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const step = stepOf(view.state);
  for (const { from, to } of view.visibleRanges) {
    let line = view.state.doc.lineAt(from);
    while (line.from <= to) {
      const levels = levelsOf(view.state, line.number, step);
      if (levels > 0) builder.add(line.from, line.from, Decoration.line({ class: `cm-guides-${step}-${levels}` }));
      if (line.number === view.state.doc.lines) break;
      line = view.state.doc.line(line.number + 1);
    }
  }
  return builder.finish();
}

export const indentGuides = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = guidesIn(view);
    }

    update(update: ViewUpdate) {
      const isStale = update.docChanged || update.viewportChanged || update.startState.tabSize !== update.state.tabSize;
      if (isStale) this.decorations = guidesIn(update.view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);
