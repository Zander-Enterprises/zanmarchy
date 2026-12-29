# Rook's Doctor page (issues #51 and #114)

One page names every program Rook drives, what Rook needs it for, how it stands
and one next step. The backend is `rook/app/src-tauri/src/doctor/`, the page is
`rook/app/src/lib/doctor/Doctor.svelte`. In the window it is called "Overview", under
"This PC" in the sidebar.

## Where each state comes from

- **Ollama, OpenCode, ComfyUI** come from the runtime's own `Runtime::status`,
  which the window also uses. The Doctor asks no runtime a second way, starts
  no runtime and downloads nothing. For one that is not running it also asks
  `Runtime::has_program` whether the file a start would run is there, and says
  "Not installed" if not: `ollama` on Rook's `PATH`, `opencode` on the `PATH`
  Rook gives it, and for ComfyUI the file `.venv/bin/python` in
  `ROOK_COMFYUI_DIR` (default `~/Tools/ComfyUI`).
- **Git** is `Git::find` (installed and version) plus
  `commit::identity_configured`, which reports only whether a name and an email
  are set, never their values.
- **gh and forgejo-api** are what the Git part already knows: Forgejo's answer
  in `Rule::forgejo`, and what the newest read from GitHub found
  (`git::github_last`, noted in `git/host_api.rs`). The Doctor asks neither host
  and runs neither program. Until the Git page has asked, the Doctor looks for
  the program on Rook's `PATH`, where the Git part runs it from: a missing one
  is "Not installed", a found one "Not checked yet". What the Git part has
  learned wins over this look.
- **claude, codex and ClamAV** are looked for as executable files on `PATH`,
  without running them. No sign-in file is opened and no sign-in is started, so
  an installed `claude` or `codex` says that its sign-in is not checked.
  ClamAV is looked for as `clamscan`.

The checks run at the same time, each with a time limit, and the page shows them
once the last one has answered or run out of time. A check that hangs or fails
changes only its own lines. The three runtimes are one check, because
`Runtime::status` answers for them together.

`Runtime::status` also runs `omarchy models status`, which only reads; the
Doctor ignores that part.

## The page

Each line shows the program's name, why Rook needs it, its state in words with
an icon, and one next step. A command the owner should run is shown as text with
a Copy button and is never run. Everything but Ollama and OpenCode is marked
"Optional" and is never shown as a failure; one that is not there also says
what still works without it. While `forgejo-api` is "Not checked yet", its
step says that Rook refuses to push if it has never reached Forgejo: the push
rule (`git/rule.rs`) needs Forgejo's address for every push, also one to GitHub.
"Check again" runs the checks
afresh. If the whole check fails, the page opens, says so and offers the same
button. Versions and the whole check's reason are filtered before they are
shown; a program's output and server addresses are never part of a state.

## Tested

The backend tests cover each check getting its own limit while a hanging check
holds up nothing, Git's identity being only set or not set, a program being
found without being run, a missing runtime or host program being named "not
installed" (and a learned state winning), every Git host `Trouble` having a Doctor state, what a
read from GitHub leaves behind, and program or endpoint words never reaching a
line. The page tests cover every state's words and icon, the whole list when
everything is missing, Check again, a whole check that fails, a copied command
that runs nothing, and a version with control characters and markup.

**Not tested** against real Ollama, OpenCode, ComfyUI, Git, gh, forgejo-api,
claude, codex or ClamAV; the tests use stand-ins and made-up files.
