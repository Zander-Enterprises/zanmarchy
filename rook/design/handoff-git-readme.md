# Rook · Git | Frames 50–74

Open the top-level index.html and choose Git. **Sample data · States** opens the numbered index. Search by number, name or state. The source Rook.html is the original shell input. The assembled preview includes the later Storage explorer and Git.

Everything shown in Git is fictional. No Git, terminal, editor, network, filesystem, engine or session actions run. The only operation outside the page is copying the example text `promote Moonseed` at the user's request. It stands in for the owner's promotion command. Never execute it from Rook. The preview resets on reload. State examples are independent, including the success, failure, cancellation and stale-review examples. Returning to the explicit GitHub-only question sample resets its answer.

## Design source

Run `python build.py` with Python 3 and Node to regenerate the interactive index and the 79 standalone HTML references in screens/. The references use a shared responsive stylesheet. Open the interactive index for focus management, form input and state changes. No build is needed to view the package.

* [rook.css](rook.css) contains the original token definitions and shell rules, including both local Geist faces. [git.css](git.css) scopes layout extensions under the Git main landmark and the collapsed shell. Git adds semantic status tokens for positive, negative, attention and information states. The bundled SVGs include the existing Rook lockup and sidebar icons. Inline SVG paths in state.js supply the Git controls.
* At 1440 × 900 the shell uses a 21vw sidebar, a 395px change list and a flexible diff. At 1280 × 800 the change list uses 29vw. At 960 × 700 the sidebar uses 226px, the change list 280px, and switchers drop decorative icons. Ctrl B reduces navigation to 64px. Lists and details scroll independently. The commit form stays below the list. A short viewport can scroll the whole left column as well.
* Use each component's function arguments as Svelte props. Replace data-a with callback props. Bind state.js fixtures as immutable inputs in production. views.js composes the pages. dialogs.js contains the dialog bodies. preview.js provides local demonstration transitions only. Keep actual authorization, repository classification and operations outside these components.

## Component contract

Every interactive component uses the shared 34px minimum button, 8px radius, 13px labels and 12px metadata unless noted. Hover uses the raised neutral surface. Pressed and current states use weight, an inset border or an underline. Keyboard focus has a 2px white outline. Disabled actions keep their explanation nearby. Running operations show text and Cancel. Failure text goes beside the operation, with output in a wrapping code block. Unknown metrics always read **Not checked**, never zero, passed or up to date. Reduced motion removes transitions.

| Component and props | Anatomy and semantics | Keyboard and states |
|---|---|---|
| HostSwitcher(host) | Button with server icon, caption, host and chevron. Named dialog of choices. | Enter or Space opens. Tab to a host. Selection refreshes permission text and sync destination. |
| RepositorySwitcher(name) | Book icon, caption, local name, chevron. Search field and grouped buttons in dialog. | Type to filter. Tab to local, Forgejo-first, GitHub-only or unknown entries and Clone. Selecting a repository preserves the host. |
| SyncControl(status, host) | Destination and count in the action name. Busy text with Cancel. | Enter runs the preview. Current, offline and refused states prevent writes. Divergence offers Pull or a separate force-push review. |
| ChangedFile(i, name, status, mask) | 38px row, 18px checkbox, file button, status word. Checked means fully staged, dash means mixed, empty means unstaged. | Space on checkbox toggles the file. Enter on name opens it. Conflicts require settlement. |
| Diff(data, mode, edit, mask) | Unified or paired columns, hunk header, old/new sign, number, code and staged label. Button rows expose aria-pressed. Context and historical lines are text. | Same renderer for Changes and History. Pick, extend and stage below. Non-text previews keep file controls. |
| CommitBox(branch, title, body) | Form with title, optional multiline body, identity, branch action, described reason and last commit. | Ctrl Enter submits if eligible. No staged edit, missing identity, conflict, missing title and read-only states explain the block. Pushed commits disable Amend and Undo. |
| CommitRow(i, title, hash) | Full-width button, subject, hash, author and push state. | Enter selects detail. Unpushed commits carry explicit text. |
| CheckRow(name, result) | Read-only name and bold sign plus word. | No tab stop. Passed, failed, running, skipped, none or Not checked. |
| ConflictRow(name, branch, source) | Filename, named versions, two keep buttons, editor and settlement. | Each Keep opens its own loss dialog. Finish is disabled until zero files remain. |
| Confirmation(title, loss, action, confirm, more) | Native labelled modal up to 490px wide. Git, repository, host, loss, optional method, Cancel and dashed action. | Tab stays inside. Cancel receives focus. No remembered bypass. Git decisions never appear in inline assistant approval cards. |

## Keyboard and focus

Tab follows the sidebar, header actions, host, repository, branch, transfer, section navigation, Merge, More, notices, list, commit form, detail and footer. Shift Tab reverses it. Enter or Space activates a button. Navigation uses aria-current with ordinary buttons. Search filters while typing. Ctrl K opens the sample index. Ctrl B toggles navigation. Shortcuts apply only while Git has focus.

In Changes, Space on a staging box toggles the whole file. Space on a changed line selects it. Shift Up or Down adds the adjacent changed line. S stages the selection or unstages a fully staged selection. Hunk and file buttons operate independently of selection. Ctrl Enter in either form field commits only staged edits. Plain Enter in the description inserts a newline.

Escape in a chooser, state index, search, shortcut sheet, review or confirmation closes it and returns to the opening control. Nested steps return to the original launcher. In the clone progress example Escape cancels the preview. Elsewhere Escape first clears a line selection. It never discards edits, aborts a merge or stops a running transfer. Other page surfaces stay in place. If an opener disappears, focus moves to the current section button.

| Confirmed decision | Focus destination |
|---|---|
| Allow GitHub only, force-push, discard, Undo, restore stash, abort outside merge, finish or merge successfully | Result status, then Tab continues into the page |
| Delete branch or create and switch | Branch switcher |
| Delete stash | Create stash in the remaining list |
| Keep either version or mark settled | Finish merge in the one-conflict example |
| Merge to default with conflicts | First named Keep action |
| Pull request changed since review | Review latest commit, then Cancel in the renewed review |

## Boundaries and verification

Forgejo is authoritative. A GitHub mirror exposes promotion text and Copy only for promotion. Offline reads can use local data. Missing identity, unverified ownership, missing remotes and unavailable hosts are distinct. In production, bind the GitHub-only answer to the repository, invalidate stale review on a changed head and verify Trash availability before replacing any file. Engines have no Git capability.

Static generation and DOM fixture tests covered all 79 states, Cancel focus, line staging, GitHub restrictions, repeated repository selection, stale pull requests and external merge abort. Browser startup was blocked in the workspace. Visual layout, screen-reader behavior, real clipboard access, native keyboard traversal and full WCAG conformance remain unverified. No live desktop, host, terminal command, installation or deployment was tested.
