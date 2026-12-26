// Marks whole lines in CodeMirror: a sign beside each, and words in the line
// itself for a screen reader, which hears nothing of what stands beside it.
import type { Extension } from "@codemirror/state";
import { Decoration, EditorView, gutter, GutterMarker, WidgetType } from "@codemirror/view";

export interface Marked {
  /** From 1. */
  lines: readonly number[];
  /** Read before each marked line. */
  words: string;
}

class Sign extends GutterMarker {
  toDOM() {
    return document.createTextNode("+");
  }
}

class Words extends WidgetType {
  constructor(readonly words: string) {
    super();
  }

  eq(other: Words) {
    return other.words === this.words;
  }

  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-markWords";
    span.textContent = `${this.words} `;
    return span;
  }
}

export function marksOf({ lines, words }: Marked): Extension {
  const marked = new Set(lines);
  const sign = new Sign();
  const line = Decoration.line({ class: "cm-marked" });
  const spoken = Decoration.widget({ widget: new Words(words), side: -1 });
  return [
    gutter({
      class: "cm-marks",
      lineMarker: (view, block) => (marked.has(view.state.doc.lineAt(block.from).number) ? sign : null),
    }),
    EditorView.decorations.of((view) => {
      const there = lines.filter((number) => number <= view.state.doc.lines);
      return Decoration.set(
        there.flatMap((number) => {
          const { from } = view.state.doc.line(number);
          return [line.range(from), spoken.range(from)];
        }),
        true,
      );
    }),
  ];
}
