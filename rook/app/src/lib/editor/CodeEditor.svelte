<!--
  A code editor: CodeMirror in a shadow root. In the page itself it would add a
  <style> tag, which Rook's content security policy blocks; in a shadow root it
  uses adopted style sheets, which the policy allows.
-->
<script lang="ts" module>
  import {
    cursorLineBoundaryForward,
    defaultKeymap,
    history,
    historyKeymap,
    isolateHistory,
    selectLineBoundaryForward,
  } from "@codemirror/commands";
  import { bracketMatching, foldGutter, foldKeymap, type LanguageDescription, syntaxTree } from "@codemirror/language";
  import { Compartment, EditorSelection, EditorState, type Extension, type StateEffect } from "@codemirror/state";
  import {
    drawSelection,
    EditorView,
    highlightActiveLine,
    highlightActiveLineGutter,
    highlightSpecialChars,
    keymap,
    lineNumbers,
    type ViewUpdate,
  } from "@codemirror/view";
  import { reasonOf } from "../chat/protocol";
  import { gitMarks } from "./gitMarks";
  import { indentGuides } from "./guides";
  import { languageOf } from "./language";
  import { look, type Look } from "./look.svelte";
  import { type Marked, marksOf } from "./marks";
  import { type Outline, outlineOf } from "./outline";
  import { lineMarks } from "./protocol";
  import { theme } from "./theme";

  /** The project file whose committed version the gutter compares with. */
  interface Committed {
    session: number;
    path: string;
  }

  // Given the values, so that a kept state never asks about another file.
  function gutterMarks({ session, path }: Committed) {
    return gitMarks((text) => lineMarks(session, path, text));
  }

  /** What is kept of a file while another one is shown: cursor, undo and scroll place. */
  interface Memory {
    state: EditorState;
    version: number;
    scroll: StateEffect<unknown>;
  }

  const memories = new WeakMap<object, Memory>();
  // A kept state outlives its component, so it finds the one that shows it through the view.
  const listeners = new WeakMap<EditorView, (update: ViewUpdate) => void>();

  /**
   * Windows line breaks only if the file has no other kind. CodeMirror would
   * otherwise write every break as "\n", which changes the file.
   */
  function separatorOf(text: string): string {
    return text.includes("\r\n") && !/(^|[^\r])\n/.test(text) ? "\r\n" : "\n";
  }

  // Changed in place when the disk's text has other breaks, which keeps the undo history.
  const lineBreaks = new Compartment();

  // Changed in place: the owner's choices, and the language once it is there.
  const looks = new Compartment();
  const coloured = new Compartment();

  /** What the owner's choices add to the editor. The theme and the size are set by CSS. */
  function lookOf(choices: Look): Extension {
    return [
      choices.line_numbers ? lineNumbers() : [],
      choices.wrap ? EditorView.lineWrapping : [],
      EditorState.tabSize.of(choices.tab_width),
      choices.indent_guides ? indentGuides : [],
    ];
  }

  /** A carriage return at the line's end is a character, so stop before it. */
  function endBeforeCr(view: EditorView, isSelecting = false): boolean {
    const range = view.state.selection.main;
    const line = view.state.doc.lineAt(range.head);
    if (line.to <= line.from || view.state.doc.sliceString(line.to - 1, line.to) !== "\r") {
      return isSelecting ? selectLineBoundaryForward(view) : cursorLineBoundaryForward(view);
    }
    const end = line.to - 1;
    const selection = isSelecting ? EditorSelection.range(range.anchor, end) : EditorSelection.cursor(end);
    view.dispatch({ selection, userEvent: "select", scrollIntoView: true });
    return true;
  }

  /** A click behind a line that ends with a carriage return stops before it. */
  function clickBeforeCr(view: EditorView): void {
    const range = view.state.selection.main;
    if (!range.empty) return;
    const line = view.state.doc.lineAt(range.head);
    if (range.head !== line.to || line.from === line.to) return;
    if (view.state.doc.sliceString(line.to - 1, line.to) !== "\r") return;
    view.dispatch({ selection: EditorSelection.cursor(line.to - 1), userEvent: "select" });
  }

  function newState(
    text: string,
    label: string,
    isReadOnly: boolean,
    marked?: Marked,
    committed?: Committed,
  ): EditorState {
    // Not while comparing: a fold could hide a marked line.
    const isFoldable = !isReadOnly && !marked;
    return EditorState.create({
      doc: text,
      extensions: [
        lineBreaks.of(EditorState.lineSeparator.of(separatorOf(text))),
        EditorState.readOnly.of(isReadOnly),
        // What is pasted or dropped takes the file's own line breaks.
        EditorView.clipboardInputFilter.of((pasted, state) => pasted.replace(/\r\n?|\n/g, state.lineBreak)),
        looks.of(lookOf(look)),
        committed ? gutterMarks(committed) : [],
        marked ? marksOf(marked) : [],
        isFoldable ? [foldGutter(), keymap.of(foldKeymap)] : [],
        history(),
        drawSelection(),
        highlightActiveLine(),
        highlightActiveLineGutter(),
        highlightSpecialChars(),
        bracketMatching(),
        keymap.of([{ key: "End", run: (view) => endBeforeCr(view), shift: (view) => endBeforeCr(view, true) }]),
        // Tab is left out: it moves the focus on, as everywhere in Rook.
        keymap.of([...defaultKeymap, ...historyKeymap]),
        EditorView.domEventHandlers({
          click: (_event, editor) => clickBeforeCr(editor),
          mouseup: (_event, editor) => clickBeforeCr(editor),
        }),
        coloured.of([]),
        theme,
        EditorView.contentAttributes.of({ "aria-label": label }),
        EditorView.updateListener.of((update) => listeners.get(update.view)?.(update)),
      ],
    });
  }

  /** The smallest change from one text to the other, so that the cursor stays where it was. */
  function replaceText(view: EditorView, text: string) {
    const next = view.state.toText(text);
    const [was, is] = [view.state.doc.toString(), next.toString()];
    let from = 0;
    while (from < was.length && was[from] === is[from]) from++;
    let end = 0;
    while (end < Math.min(was.length, is.length) - from && was[was.length - 1 - end] === is[is.length - 1 - end]) end++;
    // A step of its own: joined to the typing before it, one undo would pass over the owner's text.
    view.dispatch({
      changes: { from, to: was.length - end, insert: next.slice(from, is.length - end) },
      annotations: isolateHistory.of("full"),
    });
  }
</script>

<script lang="ts">
  import { untrack } from "svelte";

  interface Props {
    /** What a screen reader calls the editor. */
    label: string;
    /** The text of the file. A later change shows only when `version` or `file` changes. */
    text: string;
    version?: number;
    /** The open file. Its cursor, undo history and scroll place are kept under it. */
    file?: object;
    /** The file's name or path, which says what it is coloured as. */
    path?: string;
    isReadOnly?: boolean;
    /** Lines to mark, as the text was when the editor was made. */
    marked?: Marked;
    /** Marks what changed since the last commit; read when the file is first shown. */
    committed?: Committed;
    /** The owner typed; `file` says into which. */
    onchange?: (file: object, text: string) => void;
    /** Where the cursor is: line and column from 1, then its place in the text. */
    onplace?: (line: number, column: number, at: number) => void;
    /** What the file is coloured as, once that is known, and why not if it failed to load. */
    onlanguage?: (language: { name: string; problem?: string }) => void;
    /** A Rust file's functions and types, whenever the parser has read it anew. */
    onoutline?: (outline: Outline) => void;
  }

  let {
    label,
    text,
    version = 0,
    file,
    path = "",
    isReadOnly = false,
    marked,
    committed,
    onchange,
    onplace,
    onlanguage,
    onoutline,
  }: Props = $props();

  let view = $state.raw<EditorView>();
  /** What the view shows now. */
  let shown: { file: object; version: number } | undefined;

  export function focus() {
    view?.focus();
  }

  /** The text as places in it are counted: every line break is one character. */
  export function content(): string {
    return view?.state.doc.toString() ?? "";
  }

  export function selection(): { from: number; text: string } {
    const range = view?.state.selection.main;
    if (!view || !range) return { from: 0, text: "" };
    return { from: range.from, text: view.state.sliceDoc(range.from, range.to) };
  }

  /** Selects and scrolls there, and leaves the focus where it is. */
  export function select(from: number, to = from) {
    view?.dispatch({ selection: EditorSelection.single(from, to), scrollIntoView: true, userEvent: "select" });
  }

  function tellPlace(state: EditorState) {
    const head = state.selection.main.head;
    const line = state.doc.lineAt(head);
    onplace?.(line.number, head - line.from + 1, head);
  }

  function tellOutline(state: EditorState) {
    if (path.endsWith(".rs")) onoutline?.(outlineOf(state));
  }

  function updated(update: ViewUpdate) {
    if (update.docChanged && shown) onchange?.(shown.file, update.state.sliceDoc());
    if (update.docChanged || update.selectionSet) tellPlace(update.state);
    // The parser also works on after a change, and says so with a new tree.
    if (syntaxTree(update.state) !== syntaxTree(update.startState)) tellOutline(update.state);
  }

  function remember() {
    if (!view || !shown) return;
    memories.set(shown.file, { state: view.state, version: shown.version, scroll: view.scrollSnapshot() });
  }

  /** The text was replaced from outside. Undo leads back to what was there. */
  function reload(editor: EditorView) {
    const separator = separatorOf(text);
    // On its own first: the new text is split by the separator that is in force.
    if (separator !== editor.state.lineBreak) {
      editor.dispatch({ effects: lineBreaks.reconfigure(EditorState.lineSeparator.of(separator)) });
    }
    replaceText(editor, text);
  }

  /** Brings a state, new or kept, to the owner's choices. Undo and cursor stay. */
  function follow(editor: EditorView, choices: Look) {
    editor.dispatch({ effects: looks.reconfigure(lookOf(choices)) });
  }

  /** Colours the file when its language is there. A file no longer shown is left alone. */
  async function colour(editor: EditorView, key: object, name: string) {
    let found: LanguageDescription | null = null;
    try {
      found = await languageOf(name);
      // Only the colours: a language's own keys and typing habits are left out.
      const language = (await found?.load())?.language;
      if (shown?.file !== key) return;
      if (language && coloured.get(editor.state) !== language) {
        editor.dispatch({ effects: coloured.reconfigure(language) });
      }
      onlanguage?.({ name: found?.name ?? "Plain text" });
    } catch (error) {
      if (shown?.file !== key) return;
      const what = found?.name ?? "The language list";
      onlanguage?.({ name: "Plain text", problem: `${what} did not load: ${reasonOf(error)}` });
    }
  }

  /** Puts a file in the view, as it was left if it was shown before. */
  function load(editor: EditorView, key: object) {
    const memory = memories.get(key);
    shown = { file: key, version };
    if (memory) {
      editor.setState(memory.state);
      if (memory.version !== version) reload(editor);
      follow(editor, look);
      editor.dispatch({ effects: memory.scroll });
    } else {
      editor.setState(newState(text, label, isReadOnly, marked, committed));
    }
    tellPlace(editor.state);
    tellOutline(editor.state);
    if (path) void colour(editor, key, path);
  }

  function show(editor: EditorView, key: object, to: number) {
    if (key !== shown?.file) {
      remember();
      load(editor, key);
    } else if (to !== shown.version) {
      shown = { file: key, version: to };
      reload(editor);
      tellPlace(editor.state);
    }
  }

  function startEditor(host: HTMLElement) {
    // A shadow root stays for as long as its host, so it may be there already.
    const root = host.shadowRoot ?? host.attachShadow({ mode: "open" });
    return untrack(() => {
      const editor = new EditorView({ root, parent: root });
      listeners.set(editor, updated);
      load(editor, file ?? editor);
      view = editor;
      return () => {
        remember();
        shown = undefined;
        editor.destroy();
      };
    });
  }

  $effect(() => {
    const [editor, key, to] = [view, file, version];
    if (editor && key) untrack(() => show(editor, key, to));
  });

  // Open files follow a changed choice at once.
  $effect(() => {
    const choices = { ...look };
    const editor = view;
    if (editor) untrack(() => follow(editor, choices));
  });

  // Text of another size has other line heights, which CodeMirror must measure anew.
  $effect(() => {
    if (look.font_size) view?.requestMeasure();
  });
</script>

<div
  data-editor-theme={look.theme}
  style:--editor-code-size="{look.font_size}px"
  {@attach startEditor}
></div>

<style>
  div {
    height: 100%;
    min-height: 0;
    /* Room for the ring, which the line numbers would cover. */
    padding: var(--ring-gap);
    overflow: hidden;
    background: var(--editor-bg);
  }
  /* Thinner than a button's ring: the cursor shows the focus too, and a heavy frame tires. */
  div:focus-within {
    outline: var(--line);
    outline-color: var(--info);
    outline-offset: var(--ring-inset);
  }
</style>
