---
title: "A code editor in Rook — Plan"
status: approved
created: 2026-12-23
subject: Opening, editing and saving project files inside Rook, with language support later
relates_to: "docs/plans/zanmarchy.md (would become its Phase 11), docs/rook-engines.md, docs/rook-git.md"
---

# A code editor in Rook

> **Status: approved on 2026-12-23.** The trial (ED1) passed. ED2 to ED8 are not
> started, and nothing is published as an issue yet.

## Why

Rook can show what changed in a file (the Git screen) and talk about code (the
chat), but it can't open a file. To fix one line, the owner has to leave Rook
for Sublime Text, find the file again and come back. The aim is to read and fix
code next to the conversation about it.

If this is skipped, nothing breaks: Sublime Text still opens every file. That is
why the work starts with a small trial that is cheap to throw away.

**Assumption:** Sublime Text stays the default editor on every PC (decision
P-D25 in the [roadmap](zanmarchy.md)). Rook's editor is an extra.

## Terms

- **CodeMirror 6** is an MIT-licensed text editor component for web pages. It
  does the typing, selection, undo and colouring. It is not a whole IDE.
- **moon-ide** is Hugging Face's MIT-licensed IDE, built with the same tools as
  Rook: Tauri 2, Rust and Svelte 5
  (<https://github.com/huggingface/moon-ide>). This plan read commit
  `c4caeac4b128a690ede07818f33d73f59b27eb08`.
- A **language server** is a separate program that understands one language and
  gives an editor errors, autocomplete and "go to definition". **LSP** is the
  protocol it speaks. rust-analyzer is the one for Rust.
- **CSP** (Content Security Policy) is the list of what Rook's page may load and
  run. A strict one limits what injected content can do.
- A **shadow root** is a sealed part of a page with styles of its own.
- The **deny list** is Rook's list of secret places no engine may read
  (`rook/app/src-tauri/src/policy/secrets.rs`).

## What was found

These came from reading source code, before anything was built.

1. **Grok Build has no editor to reuse.** Its open source repository,
   `xai-org/grok-build`, is a terminal agent. The IDE of the same name, formerly
   Cursor, is a different product, and no public source for it was found.
2. **moon-ide's screens can't be lifted out, but its smaller parts can.**
   `Editor.svelte` (948 lines), `EditorTabs.svelte` (1,044) and
   `FileTree.svelte` (2,291) all import the app's one shared state object. But 22
   modules in `src/lib/editor/` import nothing from the app: the theme, language
   detection, search, sticky scroll and Git change marks among them.
3. **moon-ide has never had to work under a strict CSP.** Its setting is
   `"csp": null`. Rook's is `default-src 'self'`, which blocks style tags added
   by a script.
4. **CodeMirror works under Rook's CSP unchanged.** In a normal page
   it adds a `<style>` tag, which Rook would block. In a shadow root it uses
   `adoptedStyleSheets`, a browser feature that needs no tag
   (`style-mod.js`, `StyleSet`). ED1 proved it in the built app.
5. **moon-ide starts language servers with no sandbox** unless its Docker
   container is running (`crates/moon-core/src/lsp/spawn.rs`). Rook can't copy
   that part.
6. **CodeMirror has an official language server client**,
   `@codemirror/lsp-client` 6.3.2 (MIT). It may replace most of the code that
   would otherwise come from moon-ide.
7. **Rook already has the hard parts of saving.** `git/replace.rs` writes a new
   file beside the old one, swaps the two in one step, and swaps back if the old
   one changed meanwhile. It is tied to Git's types, so its core must be moved
   out before the editor can share it.

## The design

### Decisions

| # | Decision | Chosen | Rejected, and why |
|---|---|---|---|
| E-D1 | Editing component | CodeMirror 6. Small packages, restyled with Rook's own tokens | Monaco (VS Code's editor): heavier and harder to restyle. Writing one: years of work on typing, input methods and accessibility |
| E-D2 | Using moon-ide | Copy single modules that a step needs, each with its source commit and the MIT notice | Forking it: Rook would inherit an agent, containers and remote access it doesn't want. Copying its screens: finding 2 |
| E-D3 | Page security | Keep the CSP exactly as it is and mount the editor in a shadow root | `'unsafe-inline'` for styles: weakens every page of Rook for one component. A nonce (a one-time password for a style tag): not needed, since ED1 passed |
| E-D4 | Who touches files | Only Rust. The page sends a folder's session and a relative path, never a free path | Tauri's file system plugin: it would be a second set of path rules beside the deny list, and two copies of a rule drift apart |
| E-D5 | File tree | Rook's own small Svelte tree, loading one folder at a time | `@pierre/trees`, which moon-ide uses: another dependency for something Rook needs only a simple form of |
| E-D6 | Language servers | Last, one language first (Rust), always in Rook's sandbox | Starting them directly, as moon-ide does: see "Language servers run other people's code" |

### Opening a file

The page asks for a file by session and relative path. Rust then:

1. finds the session's folder in the store, never taking it from the page;
2. follows every link and refuses a result outside that folder;
3. checks it against the deny list, with the same code the engines use, and
   asks first for a file that may hold a sign-in (answer 2);
4. refuses anything but a plain UTF-8 file up to a size limit set in ED2;
5. returns the text and a **stamp**: what identifies this exact version.

`Policy::judge` is made for an engine's tool calls and its approval cards, so the
editor needs its own entry point in `policy/`. That entry point reuses `resolve`
and `Secrets::refuse`; it adds no second list.

### Saving a file

This is the critical part: a mistake here loses the owner's work.

- The page sends the text and the stamp it opened. If the file on disk is no
  longer that version, nothing is written, and the owner chooses: keep mine,
  take the disk's, or compare.
- The write is the swap from finding 7, so a crash leaves the old file or the new
  one, never half of one.
- Line endings, a missing last newline and the file's permissions stay as they
  were.
- A file with a second name (a hard link) is refused, because a swap would
  silently separate the two names. Nothing inside `.git` can be saved.
- Closing a tab, a session or Rook with unsaved text asks first.

**Known limit:** unsaved text lives only in memory, so a crash loses it. Writing
drafts to disk would put file content in a new place, which needs its own
decision.

### Language servers run other people's code

Opening a Rust project in rust-analyzer can run that project's build scripts and
macros. Turning those two off is not enough: a project's own `.cargo/config.toml`
can name a program for Cargo to run. So opening a stranger's repository could run
their code with the owner's rights.

The sandbox in `src-tauri/src/sandbox/` is therefore the real protection:

- network off, and no writing in the project;
- the Rust toolchain and downloaded crates are readable, nothing else of Home;
- build output goes to a folder Rook makes for that one start;
- build scripts and macros are off at first, which costs some accuracy.

A project whose crates were never downloaded shows fewer results, because the
server can't fetch them. Rook should say so instead of showing false errors.

## The work

Sizes follow the roadmap: S is small, M is medium. Issue numbers don't exist yet.

| ID | Work | Size | Needs | Critical |
|---|---|---|---|---|
| ED0 | **Decision:** the five answers under "Decided by the owner". Done | S | — | — |
| ED1 | **Trial, page only:** CodeMirror in a shadow root, showing a built-in sample text under Rook's real CSP. Done | S | ED0 | no |
| ED2 | **Open files:** the policy entry point, and commands to list a folder and open a file | M | ED0 | yes |
| ED3 | **Save files:** move the swap out of `git/replace.rs` into a shared module, then the save command | M | ED2 | yes |
| ED4 | **The editor view:** file tree, tabs, unsaved marks, the "changed on disk" choice and the close question | M | ED1, ED3 | yes |
| ED5 | **Comfort:** search in the file, sticky scroll, Git change marks, open file by name, and links from the Git screen | M | ED4 | no |
| ED6 | **Spike:** rust-analyzer inside the sandbox, and `@codemirror/lsp-client` against moon-ide's Rust client; a written finding | M | ED4 | yes |
| ED7 | **Rust support:** errors, hover, autocomplete, go to definition | M | ED6 | yes |
| ED8 | **Look:** restyle from a design handoff | S | ED4, the handoff | no |

ED1 and ED2 can run at the same time; they share no files.

### Where to stop

- **After ED1:** passed; CodeMirror needs no weaker CSP.
- **After ED4:** Rook has a usable small editor. ED5 to ED8 are each optional.
- **After ED6:** if rust-analyzer is useless inside the sandbox, ship without
  language support. The sandbox is not loosened to make it work.

### Done means

| ID | Checked by |
|---|---|
| ED1 | In the **built** app on WebKitGTK: colours, cursor, selection and scrolling work, the console shows no CSP error, and `tauri.conf.json` is unchanged. The dev server doesn't count, since it serves the page differently |
| ED2 | Tests refuse: `..`, a link leading outside, a deny-listed file by its name and by a link, a `.env` file opened without the question, another session's folder, a device or pipe, a binary file and one over the limit. Each condition is shown to change the answer |
| ED3 | Tests cover: changed since opening, changed in the last moment, a full disk, a read-only file, a hard link, a deleted file, `.git`, and Windows line endings. The existing Git tests pass unchanged after the move |
| ED4 | Component tests for each unsaved-text question; by keyboard alone, a file can be found, edited, saved and closed |
| ED6 | A test project whose build script, macro and `.cargo/config.toml` each try to write a file in Home and reach the network. None succeeds |
| ED7 | ED6's test project stays harmless; the server ends when the session closes and when Rook is killed |

Every step runs `rook/verify`. The critical ones also need an independent
reviewer.

## New dependencies

Each needs the owner's yes before it is added. Before ED1, Rook's page had one
runtime dependency, `@tauri-apps/api`.

| Step | Package | License |
|---|---|---|
| ED1 | Added: `@codemirror/state`, `view`, `commands`, `language`, `lang-rust`, and `@lezer/highlight`, which names the parts of code to style | MIT |
| ED4 | Added: `@codemirror/language-data`, CodeMirror's list of languages, which brings 36 more packages. Chosen over one `@codemirror/lang-…` package at a time, which would leave many files plain | MIT |
| ED5 | `@codemirror/search`; `diff` only if moon-ide's Git change marks are used | MIT; `diff` is BSD-3-Clause |
| ED6–ED7 | `@codemirror/lsp-client`, `lint`, `autocomplete`; the rust-analyzer program | MIT for the first three; the program still to check |

The versions are pinned exactly, like the rest of `package.json`. The security
record of the later ones is checked by the step that adds them.

## Decided by the owner

ED0 is done: on 2026-12-23 the owner approved the recommendation on all five.

1. **Where the editor lives:** beside the chat, in the session's own folder,
   because fixing code next to its conversation is the point. Rejected: a section
   of its own in the sidebar, like Git. (The trial page is one, until ED4.)
2. **Files that hold secrets:** Rook has two groups today. Places on the deny
   list, such as SSH keys, are refused to engines. Files like `.env` stay open to
   them, but always ask first (`policy/sign_ins.rs`). The editor refuses the first
   group and offers Sublime Text instead, and opens the second only after a "this
   file may hold secrets" question.
3. **Home sessions:** not at first; project folders only. Home holds login files,
   where a bad save can break signing in.
4. **The look:** decision 10 says ChatGPT designs and Claude builds. ED4 is built
   plain with Rook's existing tokens, and ED8 restyles it.
5. **ED1's CodeMirror packages:** approved. Later packages still need a yes each.
6. **The new look, on 2026-12-26:** like the editor Cursor, with colours for many
   languages and settings for them. Approved with it: `@codemirror/language-data`,
   and the chat beside the code, closed until the owner opens it.

## What the trial showed (ED1)

**It works, and the CSP stays as it is.** Rook was built with its real CSP and run
on an off-screen desktop inside `tests/walled`, with a virtual mouse and keyboard.
Pictures were taken after each step.

| Checked | Result |
|---|---|
| Things the CSP blocked | None, as counted on the page by its `securitypolicyviolation` events |
| The same editor without a shadow root | One block (`style-src-elem`), and an unreadable editor. So the check can fail, and the shadow root is what makes the difference |
| Colours, cursor, dragging a selection, wheel scrolling, typing, undo | Work |
| Tab | Moves on to the next control, as elsewhere in Rook |
| `tauri.conf.json` | Unchanged |

Two faults showed only in the pictures, and are fixed: the line numbers covered
the focus ring, and the current line's background covered the selection. ED4
should therefore be checked in the built app too, not only by component tests.

**Cost:** the editor is a 403 kB script (134 kB compressed) with Rust as its only
language. It loads the first time the page is opened, not when Rook starts.

**The packages:** six were added and bring eight more. All 14 are MIT, run nothing
on installation and had no known advisories on 2026-12-23. One was unexpected:
`@codemirror/streamparser`, published on 2026-10-07. It is code its author moved
out of `@codemirror/language`, whose source now lives at `code.haverbeke.berlin`.

The page is `src/lib/editor/EditorTrial.svelte`, with one line in
`shell/navigation.ts` and its text in `sample.ts`. ED4 removes all three, and keeps `CodeEditor.svelte` and
`theme.ts`.

## Not planned

An extension marketplace, a debugger, a terminal, remote editing, several cursors
on one file by different people, and letting an engine type into the editor. An
engine's edits are a separate matter with their own approval rules
([rook-engines.md](../rook-engines.md)).

## Still unproven ⚠️

- Input methods and screen readers in a shadow root on WebKitGTK.
- Copy and paste. On the test desktop paste failed in the chat box as well, so the
  trial could not tell. Try it by hand in a real window before ED4.
- The editor on a real screen: the trial drew without the graphics card.
- How useful rust-analyzer is without network, build scripts and macros.
- How much memory it takes next to a local model on the laptop.

## Next

Add it to the roadmap as Phase 11, with E-D1 to E-D6 in its decision table, and
publish ED0 to ED8 as issues. Record moon-ide in the roadmap's licences item (P5)
once the first of its modules is copied.
