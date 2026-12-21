# Rook design handoff: the Git screens

The look of Rook's Git section, designed by ChatGPT from the Git addendum to
the Rook design prompt. Decision G22 (#95) records whether it is accepted;
G23 (#117) restyles the Git screens with it.

## What arrived

- **When and how:** from the owner on 2026-12-21, in the same ZIP export as
  the main Rook design (D4, #6). The owner keeps the original ZIP outside this
  repository.
- **Format:** static HTML and CSS. Each component is a plain JavaScript
  function that returns HTML, with sample data in `state.js`.
- **Where:** this folder, next to the main design. Open any file in
  `screens/` in a browser.

**Merge this after #120, the main handoff (#6).** Every screen loads
`rook.css` and the icons in `assets/` from it, and links to `Rook.html#vN`
frames that only it adds. This branch has #120 merged into it, because it
also repoints the Git links in `Rook.html` and `storage.html` at
`screens/changes.html`. Until #120 is merged, this PR's diff shows #120's
changes too.

| File | What it is |
|---|---|
| `git.css` | Git's layout, under `#git`, on top of the main tokens. It adds seven colour tokens, an approved exception; see below. |
| `components/*.js` | One function per component: `HostSwitcher`, `RepositorySwitcher`, `SyncControl`, `ChangedFile`, `Diff`, `CommitBox`, `CommitRow`, `CheckRow`, `ConflictRow`, `Confirmation`. Their arguments are the props. `Sidebar.html` adds Git to the compact nav. |
| `state.js`, `views.js`, `dialogs.js` | The sample data, how the pages are composed, and the dialog bodies. |
| `preview.js` | Demonstration clicks and focus moves for the interactive preview. It does no real work. |
| `screens/*.html` | The 79 states as static pages, one file each. |
| `handoff-git-readme.md` | The designer's own notes: the component contract, keyboard and focus, and where focus lands after each confirmation. Its build and preview steps refer to files that are not in this repository. |

## What was left out or changed

- **Left out:** the build scripts and the assembled interactive preview, as
  for the main design. There is therefore no clickable Git preview in the
  repository, only the 79 static screens. The scripts were read, not run.
- **Changed:** the sample commit email was at `example.invalid` and is now
  at `example.com` everywhere, because `tests/privacy-check` allows only
  `example.com` and `example.org`.
- **Changed, by the owner's decision** ("projects default to empty; user
  adds existing folders or creates new ones"): the sidebar in every screen
  and in `components/Sidebar.html` no longer shows the mockup's two sample
  projects, and the device is labelled "This PC". The screens keep only the
  sample repository's folder, Moonseed. `screens/empty.html` (no
  repositories) shows the default empty sidebar instead: "No project folders
  yet." with "Add an existing folder" and "Create a new folder", the same as
  frame v1 of the main design (#120).
- **Changed:** the sidebar's Git item leads to `screens/changes.html`. It
  appears 62 times in `Rook.html` and once in `storage.html`, and #120
  leaves it without a link until this PR. In the screens, the anchors left
  over from the one-page preview now lead to files: `#changes` to
  `screens/changes.html`, `#session` to `screens/session.html`, and
  `#vindex` to `Rook.html#vindex`.
- **Changed:** `components/Sidebar.html` is a fragment. Its links and icon
  paths are now relative to its own folder (`../Rook.html#vN`, `../screens/`,
  `../assets/`), so it opens on its own with nothing broken. Before, they
  pointed at anchors that only existed in the one-page preview.
- A script checked every `href`, `src` and `url()` in this folder's HTML,
  CSS and Markdown: `Rook.html`, `storage.html`, the 79 screens,
  `components/Sidebar.html`, the stylesheets and the READMEs. It takes
  `<base>` into account. Each link leads to a file and, where it names one,
  to an existing `id`. The `.js` files are reference source for G23 and are
  not loaded by any page here.
- Nothing else was changed.

The files were checked with `tests/privacy-check` (emails, host names,
addresses, keys and the owner's deny list), which finds nothing, and
searched for the removed project and device names. Names were not checked
beyond that. The sample repositories (Moonseed, Paper Planet, Night Orchard,
Pebble Lab) and the person (Kit) are made up.

## Approved exception: colour in the Git screens

Both prompts fix "no coloured UI accents". The owner approved an exception
for the Git screens: "keep the 7 Git colour tokens for the diff screens"
(recorded in #95). `git.css` adds `--positive` (mint), `--negative` (coral),
`--attention` (amber) and `--info` (blue), and three tinted backgrounds:
`--added-bg`, `--removed-bg` and `--selected-bg`. Signs and words still
appear next to every colour, so nothing depends on colour alone. The rest of
Rook keeps the rule.

## What it covers

The addendum's numbered screens are all present (50–74). These are the
states that #95 asks to check:

| Asked for | Screens |
|---|---|
| Host and repository switchers, kept separate | `changes`, `rail`, `repos` |
| Repository kind, GitHub-only question, no GitHub remote | `githubOnly`, `unknown`, `noRemote`; `mirror` (read-only GitHub side with the promote command to copy); `direct` (clone still pushes to GitHub) |
| Changes and diff | `files`, `unified`, `split`, `hunk`, `line`; commit box `draft`, `pushed`, `identity`, `unstaged`; `clean`, `hook`, `refresh`; `binary`, `image`, `large`, `submodule`, `lfs` |
| Confirmations | discard `file`, `hunk`, `line`, `discarded`, `trash`; `deleteBranch`, `deleteStash`, `force`, `defaultBranch`, `ours`, `theirs`, `abort`, `review`, `arrived` |
| Pull request pages | `requests` (list and detail with passed, failed, running, skipped and none), `newRequest`, `pushFirst`, `already`, `review`, `arrived` |
| Empty and error states | `empty`, `missing` (no `git`), `unreachable`, `setup`, `auth`, `offline`, `never`, `unchecked`, `none` |
| Also | branches, sync in every state, stash, history, merge and conflicts (including `mergeBlocked` and `reopened`), clone, `session`, `engine`, `doctor` |

## Gaps

None against the addendum.

Not gaps, but worth knowing:

- The components are plain functions that build HTML strings. G23 (#117)
  turns each one into a Svelte component with callback props, as the
  designer's notes plan.
- The repository has the 79 static screens, not the clickable one-page
  preview, which is build output.
- Render, screen-reader and keyboard testing are part of building the
  components in G23, not the designer's work.
- The empty sidebar in `screens/empty.html` uses the design's own classes.

## Not tested

The files were read, checked with `tests/privacy-check`, and their links
checked by a script. Nothing was opened in a browser, and nothing in the
export was run.
