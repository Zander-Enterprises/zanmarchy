// Marks in the gutter for lines added, changed or removed since the last commit,
// each with its own shape and with words for a screen reader.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { Decoration, EditorView, gutter, GutterMarker, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { Words } from "./marks";
import type { LineMarks } from "./protocol";

/** How long typing must pause before the marks are asked for. */
export const PAUSE_MS = 400;

/** `removedBelow` is for lines removed after the last line. */
type Kind = "added" | "changed" | "removed" | "removedBelow";

const WORDS: Record<Kind, string> = {
  added: "Added:",
  changed: "Changed:",
  removed: "Lines removed above:",
  removedBelow: "Lines removed below:",
};

class Mark extends GutterMarker {
  constructor(readonly kind: Kind) {
    super();
  }

  eq(other: Mark) {
    return other.kind === this.kind;
  }

  toDOM() {
    const shape = document.createElement("div");
    shape.className = `cm-gitMark cm-gitMark-${this.kind}`;
    return shape;
  }
}

const setMarks = StateEffect.define<LineMarks | null>();

/** Each marked line's marks, at the line's start. */
function placed(state: EditorView["state"], marks: LineMarks): RangeSet<Mark> {
  const ranges: Range<Mark>[] = [];
  const put = (line: number, kind: Kind) => {
    if (line >= 1 && line <= state.doc.lines) ranges.push(new Mark(kind).range(state.doc.line(line).from));
  };
  for (const line of marks.added) put(line, "added");
  for (const line of marks.changed) put(line, "changed");
  for (const line of marks.removed) {
    if (line > state.doc.lines) put(state.doc.lines, "removedBelow");
    else put(line, "removed");
  }
  return RangeSet.of(ranges, true);
}

// Until the next answer, the marks move along with the lines.
const field = StateField.define<RangeSet<Mark>>({
  create: () => RangeSet.empty,
  update(marks, transaction) {
    let next = marks.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (!effect.is(setMarks)) continue;
      next = effect.value ? placed(transaction.state, effect.value) : RangeSet.empty;
    }
    return next;
  },
});

const spoken = EditorView.decorations.compute([field], (state) => {
  const words: Range<Decoration>[] = [];
  for (const cursor = state.field(field).iter(); cursor.value; cursor.next()) {
    // A mark that typing moved off a line's start is not read in the middle of one.
    if (state.doc.lineAt(cursor.from).from !== cursor.from) continue;
    words.push(Decoration.widget({ widget: new Words(WORDS[cursor.value.kind]), side: -1 }).range(cursor.from));
  }
  return Decoration.set(words, true);
});

type Ask = (text: string) => Promise<LineMarks | null>;

/**
 * Asks after the file is shown, after a pause in typing and when the window gets
 * the focus. It goes with the view's state, so no answer reaches another file.
 */
class Asking {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private isAsking = false;
  /** It was time to ask while another request ran. */
  private isStale = false;
  private isGone = false;
  private readonly refresh = () => this.later(0);

  constructor(
    private readonly view: EditorView,
    private readonly ask: Ask,
  ) {
    window.addEventListener("focus", this.refresh);
    this.later(0);
  }

  update(update: ViewUpdate) {
    if (update.docChanged) this.later(PAUSE_MS);
  }

  destroy() {
    this.isGone = true;
    clearTimeout(this.timer);
    window.removeEventListener("focus", this.refresh);
  }

  private later(ms: number) {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.now(), ms);
  }

  private async now() {
    // One at a time; what changed meanwhile, here or in Git, is asked about when this one ends.
    if (this.isAsking) {
      this.isStale = true;
      return;
    }
    this.isStale = false;
    this.isAsking = true;
    const asked = this.view.state.doc;
    // A failure is no marks, and no error: they are only a hint.
    const marks = await this.ask(this.view.state.sliceDoc()).catch(() => null);
    this.isAsking = false;
    if (this.isGone) return;
    if (this.view.state.doc !== asked) return this.later(PAUSE_MS);
    this.view.dispatch({ effects: setMarks.of(marks) });
    if (this.isStale) this.later(0);
  }
}

// A solid bar, a broken bar and an arrowhead, so that colour is not the only sign.
const look = EditorView.baseTheme({
  ".cm-gitMarks": { width: "var(--editor-mark-space)" },
  ".cm-gitMarks .cm-gutterElement": { position: "relative" },
  ".cm-gitMark": { position: "absolute", left: "0", width: "var(--editor-mark-width)" },
  ".cm-gitMark-added": { top: "0", bottom: "0", background: "var(--editor-mark-added)" },
  ".cm-gitMark-changed": {
    top: "0",
    bottom: "0",
    background:
      "repeating-linear-gradient(var(--editor-mark-changed) 0 var(--editor-mark-width), transparent 0 calc(var(--editor-mark-width) * 2))",
  },
  ".cm-gitMark-removed, .cm-gitMark-removedBelow": {
    width: "var(--editor-mark-space)",
    height: "var(--editor-mark-space)",
    background: "var(--editor-mark-removed)",
    clipPath: "polygon(0 0, 100% 50%, 0 100%)",
  },
  ".cm-gitMark-removed": { top: "0" },
  ".cm-gitMark-removedBelow": { bottom: "0" },
});

export function gitMarks(ask: Ask): Extension {
  return [
    field,
    spoken,
    gutter({ class: "cm-gitMarks", markers: (view) => view.state.field(field) }),
    look,
    ViewPlugin.define((view) => new Asking(view, ask)),
  ];
}
