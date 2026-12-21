---
title: "Zanmarchy roadmap — Plan"
status: active
created: 2026-12-20
subject: The whole Zanmarchy roadmap, from the unified repository to going public
relates_to: "README.md, AGENTS.md (this plan changes README.md's Order of work; see Z1)"
issues_repo: this repository's Forgejo tracker (<owner>/zanmarchy)
branch: claude/plan-zanmarchy
---

# Zanmarchy roadmap

> **Status: draft.** This plan is not a source of truth until the owner marks
> it `active`. Where it disagrees with `README.md` or `AGENTS.md`, those files
> win until Z1 lands. Phases 0–7 are published as issues #1–#91; Phase 8 is
> not published yet.

## Terms used in this plan

- **How this plan is made.** It was drafted with an AI planning workflow and
  is reviewed by a panel of AI reviewers (the council) before the owner
  approves it; after that, a bug hunter checks the imported code, a verifier
  checks every claim against its source, and an issue reviewer reads each
  issue as a newcomer would. Each review round is an *iteration*.
- **Omarchy** is the Arch Linux + Hyprland desktop that Zanmarchy sits on.
  Zanmarchy is a *layer* over it, not a fork (`README.md`, first section).
- **Apply** means `zanmarchy apply`, the planned command that installs this
  repository onto a PC as real files in `~/.config` and `~/.local`
  (`README.md`, "How it installs").
- **Profile** is a role a PC plays (laptop, desktop, headless), described by
  capabilities such as "has a battery", never by machine name
  (`profiles/README.md`).
- **The laptop (pilot)** is the one PC where everything is tried first.
- **Rook** is the planned desktop app: Tauri 2 with a Rust backend and a
  Svelte + TypeScript frontend (`rook/README.md`).
- **Engine** is a program that does Rook's model work: OpenCode with a local
  Ollama model, and the owner's own `claude` and `codex` CLIs.
- **Ollama** runs local language models; **ComfyUI** runs local image models.
- **KV cache** is the memory a model uses to remember the conversation so far.
- **Security Protocol** is the four-layer security system shown in Rook:
  baseline audit, scanning, response, and a local security AI. Layer 1
  already exists in `rook/security/`.
- **Wall** is the optional, signed view of the security status of the
  owner's other machines (`rook/security/README.md`, "Zempire Wall").
- **QML plugin** is an Omarchy shell plugin: a folder with a `manifest.json`
  and Quickshell QML files under `~/.config/omarchy/plugins/<plugin-id>/`
  (`/usr/share/omarchy/shell/plugins/README.md`, lines 1–13, Omarchy 4.6.1).
- **Brief waves** are the work stages W0–W8 of an earlier private planning
  brief. This plan says "brief wave W0" when it means one of them. Its own
  **Build wave** column means something else (see Sequencing).
- **Owner decision N** is one of the owner's numbered decisions of
  2026-12-20, which override that brief. They are paraphrased here.
- **login-risk** marks a change to Hyprland, SDDM, uwsm, the graphics
  driver, the kernel or PAM. It is made only after `login-guard status` is
  checked, and `hyprctl configerrors` is checked after it (`AGENTS.md`).
- **EICAR** is the industry's harmless test file that every antivirus
  reports as a virus.

## Why this exists

The owner runs several Omarchy PCs from a personal dotfiles checkout that
symlinks `~/.config/*` into itself (`docs/desktop.md`, lines 3–4). Moving or
deleting that checkout breaks login, which is why `login-guard` exists
(`maintenance/README.md`, "What covers it"). And every PC drifts: fixes made
on one machine, on unmerged branches or in uncommitted files never reach the
others. Zanmarchy replaces that with one repository whose defaults are the
owner's real setup, installed as real files, which survives Omarchy updates.

The repository exists (Phase 0). But only `maintenance/install` installs
from it, and that is done on one PC with every other PC still to do
(`README.md`, Order of work, item 1). Rook, its Security Protocol, safe
updates and the new taskbar and menu have no code yet. Without one plan that
puts them in a buildable order with clear foundations, each would start
from a different assumption, and the private values still in the tree would
make going public risky.

## The idea, as first described

The roadmap the owner had already seen, close to verbatim:

- **Phase 0 — repo unified.** Done.
- **Phase 1 — self-repair and maintenance tools,** in `maintenance/`, not
  rolled out.
- **Phase 2 — `zanmarchy apply`:** installs this repository onto a PC as real
  files, profiles laptop, desktop and headless; replaces the dotfiles
  symlink installer.
- **Phase 3 — safe Omarchy updates:** keep Zanmarchy defaults across
  `omarchy update`, with snapshot and rollback.
- **Phase 4 — shell:** a top-bar taskbar (icons only, next to the
  workspaces, pinned apps, minimized windows dimmed; Super+M already moves
  windows to `special:minimized`) and a new Super+Space menu (start menu plus
  command palette, file search and web search), as QML plugins.
- **Phase 5 — Rook:** chat; Apps, Updates and a disktree-like Storage view;
  local models through Ollama tuned for weak hardware; the Security Protocol
  (baseline audit, scanning, response, local security AI); media through
  ComfyUI; Claude and Codex through the owner's subscriptions, not API keys.
- **Phase 6 — going public:** a full privacy scrub before any GitHub
  repository exists, then promote.

### Understanding, written back

- **Outcome (said):** every PC runs from Zanmarchy as real files; Omarchy
  updates keep Zanmarchy's defaults; Rook is the one app for config changes,
  troubleshooting, apps, models, storage, updates and security; the shell
  gains a taskbar and a new menu; the repository can later go public.
- **For whom (said):** the owner first, maybe the public later (decision 15).
- **Success (assumed ⚠️):** the laptop (pilot) switched over with a rehearsed
  rollback, Rook used daily, then the other PCs on the owner's word.
- **Constraints (said):** nothing changes on any PC until the owner says so
  (decision 4, `AGENTS.md`); sudo and system installs are owner-only
  (decision 5); Forgejo first (decision 1); Rook is Rust, Tauri 2 and Svelte
  (decisions 17, 19); another AI designs the look and Claude builds it
  (decisions 10, 19).
- **Shape (owner, 2026-12-20):** one plan; each phase is a milestone.

## What we found

**The tracker is empty and most of the roadmap has no code yet.** On
2026-12-20 this repository's Forgejo tracker had no labels, milestones,
issues or pull requests. Every label here, `design` included, has to be
created with the owner's approval, and every phase after 0 starts from a
foundation that does not exist yet.

1. **Layout is done, apply is not.** `bin/README.md` says `zanmarchy` is
   "Not written yet"; `profiles/*/` hold only `.gitkeep`; `models/` holds a
   README.
2. **Only the stability tools install.** `maintenance/install` installs the
   shell watchdog, the emergency launcher, the update-safety-check timer and,
   where ckb-next runs, keyboard-guard (27 lines). It is done on one PC
   (`README.md`, Order of work, item 1). It already uses sudo itself
   (`omarchy pkg add foot fzf` and keyboard-guard's root service, lines
   9–11 and 25–27). Its line 3 says login-guard has its own install step,
   and today only the old dotfiles installer runs it (`os/omarchy/legacy-install.sh`,
   line 76). `emergency-launcher install` appends its own block to
   `~/.config/hypr/hyprland.lua` and reloads Hyprland (lines 130–138).
   `maintenance/README.md` still says `stability/install`, a path that no
   longer exists.
3. **Security layer 1 exists, with one privileged path.**
   `rook/security/bin/install-zempire` (owner-run, sudo) copies the folder to
   `/usr/local/lib/zempire/`, keeps the Wall deploy key in `/etc/zempire/`
   (lines 11–23), and enables the `zempire-audit` system timer. Its service
   writes `/var/lib/zempire/latest.json` in a `0700` state directory
   (`rook/security/systemd/zempire-audit.service`, lines 10–19). The audit
   expects a machine file inside the checkout today
   (`bin/security-audit`, lines 49 and 127).
4. **Omarchy has the hooks this plan needs.** `omarchy-update` runs
   `omarchy-hook post-update` (`/usr/share/omarchy/bin/omarchy-update`,
   line 252), and it already runs `omarchy-snapshot create` before updating
   (line 210); `omarchy-snapshot` needs sudo (its line 6). 7 of the 432 Omarchy
   migrations in `/usr/share/omarchy/migrations/` edit `~/.config/hypr`, so
   apply must not fight them.
5. **Hyprland's Lua config loads other files.** `config/hypr/hyprland.lua`
   `require`s one file per concern (lines 4–27) and loads
   `super-space.lua` with `pcall`, so Zanmarchy can own whole files instead
   of editing files Omarchy seeds.
6. **The shell plugin system fits the taskbar and menu.** Plugins declare
   `kinds` such as `menu`, `bar-widget` and `service` (plugins README, lines
   1–35). The dock already models minimized windows in `special:minimized`
   (`shell/plugins/dock/DockModel.js`, lines 59–69); Super+M is bound in
   `default/hypr/bindings/tiling.lua`, line 35. The Omarchy menu reads
   `default/omarchy/omarchy-menu.jsonc` plus the user file
   `~/.config/omarchy/extensions/omarchy-menu.jsonc` (README lines 115–133).
7. **Super+Space is already overridden for safety.**
   `maintenance/hypr/super-space.lua` falls back to the emergency launcher
   when the shell does not answer.
8. **Omarchy has its own Tailscale bar widget** (`omarchy.tailscale`,
   plugins README line 31), so the unmerged custom one may not be worth
   porting.
9. **Privacy findings today.** `tests/privacy-check` fails in nine files
   (`.gitmodules`, `agents/AGENTS.md`, `agents/install-claude-sessions.sh`,
   `config/git/config`, the boot-branding hook and script, `docs/desktop.md`,
   `os/omarchy/legacy-install.sh`, `rook/security/baseline.conf`). It reads
   history only for commit emails (lines 50–53), not earlier file content,
   so removed values stay in the Forgejo history. A8 clears
   three of the nine (the hook, the script and `legacy-install.sh`) by
   removing boot-branding.
10. **Claude.** Anthropic lets a user sign in to the *unmodified* Claude Code
    binary with their own subscription, and forbids apps from offering
    claude.ai login or collecting its tokens
    (https://code.claude.com/docs/en/legal-and-compliance). Trilium Notes
    works this way: it runs the user's installed Claude Code after a one-time
    `/login` in a terminal
    (https://docs.triliumnotes.org/user-guide/llm/providers/subscription-based.html).
    Programmatic `claude -p` use reportedly draws from a fixed monthly credit
    per plan that does not roll over (VentureBeat, 2026-05-13,
    https://venturebeat.com/ai/anthropic-reinstates-openclaw-and-third-party-agent-usage-on-claude-subscriptions-with-a-catch/,
    owner-supplied ⚠️ secondary source).
11. **Codex.** `codex app-server` supports ChatGPT sign-in and owns the
    tokens and their refresh; stdio is the safe transport
    (https://developers.openai.com/codex/app-server).
12. **disktree** is MIT-licensed Rust, with its scanner in UI-free crates
    per its README; it pins Rust 1.97 (github.com/tobi/disktree) ⚠️ the
    crate manifests were not read.
13. **What runs on the laptop (measured 2026-12-20).** It has 30 GB of RAM
    and an NVIDIA GPU that addresses 6 GiB. The only text model
    `omarchy-models` (Omarchy's own local-model runner, finding 17) offers
    for it is Inkling 2 Mini, which needs 22 GiB
    (`omarchy models list --json`). Its catalog has none of the brief's
    text models (Qwen3.5 4B and 9B, Qwen3-Coder 30B) and not its video
    model (Wan 2.2). It lists both image models (Z-Image Turbo, FLUX.2
    Klein 4B), and rates FLUX.2 Klein at 12 GiB in its own runtime. Whether
    either fits ComfyUI on this GPU is not measured yet (CU1).
14. **PRX-SD** is young (about 25 commits, no releases, last commit
    2026-05-24) and ships no confirmed ML weights
    (https://github.com/openprx/prx-sd).
15. **Tauri 2** tests Rust with a mock runtime and the frontend with
    `mockIPC` (https://v2.tauri.app/develop/tests/), and documents WebKitGTK
    problems on Wayland with NVIDIA (https://v2.tauri.app/develop/debug/linux-graphics/,
    seen as a search snippet ⚠️).
16. **Bugs in the imported code** (a bug-hunter pass, 2026-12-20).
    `bin/apps-sync` reads its lists from `~/.config/apps`; if that folder is
    missing, every list is empty and `status` proposes removing about 230
    packages, kernel, NVIDIA, SDDM and Hyprland included, which `apply`
    then removes after one yes (lines 14, 23, 58, 135–138). F1 fixes it.
    `config/hypr/hyprland.lua` line 19 requires `hypr.monitors`, but
    `monitors.lua` is git-ignored, so a clean HOME gets a Lua error (A19).
    The boot-branding post-update hook calls `omarchy plymouth set`, which
    needs sudo and touches Plymouth and SDDM; on Omarchy 4.6.1 it fails
    silently. The owner dropped it (P-D14), and A8 removes it from the repo. The weekly update reminder and `update-safety-check` are
    independent, so the reminder's click can run `omarchy update` when the
    safety check said wait (U1). `login-guard` is wired to `~/dotfiles`
    throughout and has no tests (`maintenance/bin/login-guard`, lines 31, 57,
    86, 92; A10). `wall.sh` reads
    `allowed_signers` from the installed copy under `/usr/local/lib/zempire/`,
    and the installer copies git-ignored machine files with `go=rX` (S3).
    Hyprland bindings call `default-app`, which reads
    `~/.config/default-apps/apps.conf` (line 11), while the repo keeps
    `apps/default-apps.conf` (A12). `agents/bin/forgejo-api` uses plain curl,
    not an SSH tunnel as the agent rules say (A14). The audit unit runs
    with `ProtectSystem=strict` and can write only its 0700 StateDirectory
    (`rook/security/systemd/zempire-audit.service`, lines 18–20), so a redacted copy elsewhere needs `ReadWritePaths=` (S2).
    To confirm: that `update-safety-check` only checks the `linux-omarchy`
    kernel (`maintenance/bin/update-safety-check`, lines 51, 180; U1).
17. **Omarchy already ships model and agent tools.** Omarchy 4.6.1 has
    `omarchy-models` (local models in Podman, a catalog, a best fit per
    machine, memory reporting), the `omarchy.local-models` shell plugin, the
    `omarchy.agents` bar panel, `omarchy-agent-usage-claude`, `-codex`,
    `-opencode` (usage records) and `omarchy-agent-account-*`
    (subscription accounts) (`/usr/share/omarchy/bin/`,
    `/usr/share/omarchy/shell/plugins/`). On the laptop, `opencode` 2.5.1 and
    `ollama` 0.40.19 are installed; `ollama.service` is a disabled system
    unit.
18. **Ollama's settings.** `OLLAMA_KV_CACHE_TYPE=q8_0` roughly halves
    KV-cache memory and needs flash attention. Below 24 GiB of VRAM the
    default context is 4k tokens, while agents need about 64k
    (https://docs.ollama.com/faq, https://docs.ollama.com/context-length).
    Most of these are server-wide environment settings.

## Is it realistic?

**Yes, with apply first and the three tracks after it.** The apply engine and the Rook scaffold are ordinary
engineering. The risk is in what touches login (apply, updates, Super+Space)
and what depends on others (the CLIs' terms, a scanner, local models on weak
hardware).

- **Effort (assumed ⚠️, one issue per sitting):** 116 issues, 6 of them
  decisions and one deferred (MD3): Phase 0 has 2, Phase 1 22, Phase 2 24, Phase 3 11, Phase 4 12,
  Phase 5 6, Phase 6 9, Phase 7 6, Phase 8 24.
- **Running cost:** nothing new per month. Claude and Codex use existing
  subscriptions; models run locally. Disk: each model is several GB,
  shown by `models install --all --dry-run` before anything downloads.
- **Risks, and the answer to each:**
  1. *An apply bug breaks login:* preview first, backups, atomic writes,
     the apps-sync fix first (F1), login-guard extended to applied files
     (A10; until then it protects only the dotfiles links), and the laptop (pilot) with a rehearsed
     rollback before any other PC (A16). Zanmarchy does not touch the boot
     or login screens (P-D14).
  2. *A cloud CLI reads a secret and sends it away:* a deny list enforced
     by Rook for every engine, and every file read by a cloud CLI approved
     one by one (R6a, R6b, Data and privilege map).
  3. *`claude -p` usage runs out:* R15 measures it and R16 shows usage.
  4. *The laptop cannot run a useful chat model:* OL1 tests this before any
     Rook backend is built on it, at the context length Rook will use. The
     smallest context that passes is 16k tokens (assumed ⚠️; agents are
     advised to have 64k, finding 18). If it fails, the owner is asked what
     to do before R7 starts. S8 does not use the chat model: it has its own,
     Foundation-Sec-1.1-8B-Instruct on the CPU (P-D21), which OL1 also tests on the laptop
     before it is pinned; if that is too slow, the owner is asked before S8
     starts. CU1 does the same for images: if creating
     or editing does not fit, the owner is asked before MD1 or MD2 starts,
     and MD2 is deferred the way MD3 is.
  5. *WebKitGTK misbehaves on Hyprland:* workarounds in docs/LOCAL-DEV.md
     (R1), tried on the laptop.

## Decisions taken

Owner decisions this plan relies on, paraphrased:

| Owner decision | In short | Where |
|---|---|---|
| 1 | Forgejo first; GitHub only when the owner says | D8 |
| 2 | Full scrub before any GitHub repository; machine files stay out; Wall opt-in | Phase 7; S3 |
| 3 | Fresh history: copy functionality, not history | P3 |
| 4 | Nothing changes on a PC until the owner says; pilot first; repos in `~/Documents/Projects`; find why moving dotfiles broke login | Safety; A11, A16, D2, R10 |
| 5 | sudo and system installs are owner-only | `owner-only` label |
| 6 | Unify first (brief wave W0), then Rook, then the rest | Sequencing |
| 7 | Claude and Codex through the owner's subscriptions, not API keys | R15–R17 |
| 8 | Scanner engine is a candidate; a local security AI that does not run all the time | S5, S8, S10; P-D21, P-D22 |
| 9 | Install the brief's models; community optimizations for weak hardware | M1–M3, CU1: installed through Ollama and ComfyUI where they fit; video is deferred (MD3) |
| 10, 19 | ChatGPT designs the look; Claude builds it; Tauri 2 + Svelte/TypeScript | D4, R5; `design` |
| 11 | Keep Omarchy updates exactly as now, without losing defaults | Phase 5 |
| 12, 13 | One Security Protocol inventory, shown inside Rook in four layers | S1–S10 |
| 14, 16 | No old personal menu plugin; no picture wallpapers | Not built |
| 15 | Dev tools install automatically | A13 |
| 17 | Rook is written in Rust | R1 |
| 18 | Every agent gets the shared skills and one global AGENTS.md | A14 |
| 20 | User versus system apps; four apps out of the defaults, not uninstalled | A12, A13 |
| 21, 22 | Taskbar and Super+Space menu as QML plugins | SH1–SH8 |
| 23 | Rook Storage is disktree inside Rook, with attribution | ST1–ST3 |

Answers the owner gave on 2026-12-20 to this plan's questions are folded
into the rows below.

| # | Decision | Chosen | Rejected, and why |
|---|---|---|---|
| P-D1 | Order | W0 is the repository plus `zanmarchy apply`. After it, three tracks run in parallel: Rook (Phases 2–4), Shell (6), and Updates (5, once R1 lands). Phase numbers are milestone labels, not an order | `README.md`'s order (updates and rollback before Rook): predates decision 6. Shell after Rook: the owner chose parallel, and the two share no files |
| P-D2 | Brief waves W0a–W0c | Apps manifest stays in Phase 1 because apply needs it; update safety is Phase 5; disk caps join Storage (ST3) | All of W0a–W0c before Rook: the owner limited W0 to apply |
| P-D3 | Privacy before public | Scrub and a release gate on a fresh-history export before any GitHub repository (decisions 2, 3) | Scrubbing the Forgejo history: removed values stay in old commits (finding 9) |
| P-D4 | `zanmarchy` language | Bash now; a later Rust rewrite is possible and must keep A2's JSON contract | Rust now: the existing tools are bash, and Rook does not need the CLI in-process |
| P-D5 | Rook's local agent engine | OpenCode's server API over Ollama | Rook's own Rust tool loop: it would rebuild tool calling, permissions and sessions that OpenCode already has |
| P-D6 | Claude and Codex | Rook drives the owner's installed, already signed-in `claude` and `codex` CLIs, as Trilium does. It never starts a sign-in, never reads their credentials, uses no API keys and has no API-key fallback | Embedding the Agent SDK or a claude.ai sign-in: forbidden (finding 10). API keys: decision 7 |
| P-D7 | Scanner | ClamAV first; PRX-SD evaluated later (S10); the security AI sits on top of either | PRX-SD first: young, no releases (finding 14) |
| P-D8 | Who owns which config file | Zanmarchy owns whole files it adds (plugins, hooks, `~/.config/hypr/zanmarchy/*.lua`, P-D20). A file Omarchy seeds, such as every `config/hypr/*.lua` today, is never replaced. `hyprland.lua` alone gets one marked, idempotent line, `require("hypr.zanmarchy.init")`, which apply checks for and the post-update hook re-checks; the other `config/hypr/*.lua` files become Zanmarchy-owned files loaded from it. A1 lists the include mechanism for each non-Lua format already in `config/` (git `[include]`, alacritty `import`, ghostty `config-file`, foot `include`), or classifies the file as Zanmarchy-owned or never touched; the current `config/hypr` content moves into Zanmarchy-owned files (A19) | Replacing Omarchy-seeded files: 7 Omarchy migrations edit `~/.config/hypr` and would conflict on every update (finding 4) |
| P-D9 | Home of shell plugins and hooks | `config/omarchy/plugins/` and `config/omarchy/hooks/`, where the idle plugin and hooks already are | `os/omarchy/plugins/`: a second home for the same kind of file |
| P-D10 | Rook's helper processes | Rook starts OpenCode and ComfyUI as its own child processes on demand and stops them on exit; Ollama stays the system service it already is | systemd user units for them: more moving parts, and they would keep models loaded when Rook is closed |
| P-D11 | How Rook reads audit results | The root audit unit is the one writer of a redacted copy readable by the owner's group (0640), through `ReadWritePaths=` and an explicit chgrp/chmod step (S2); without it, Rook runs the user-level audit and marks root-only checks as skipped | Reading the `0700` state directory: needs root. pkexec, sudo or a polkit rule: not without a separate owner decision |
| P-D13 | Local AI runtime (owner, 2026-12-20) | Ollama for chat (through OpenCode) and the security AI; ComfyUI for images. Local video is deferred until a model fits the hardware or a stronger PC is ready (MD3). Only Omarchy's usage tools (`omarchy-agent-usage-*`) are reused | `omarchy-models`: on the laptop it offers one text model, needing 22 GiB, and lacks the brief's small Qwen models (finding 13). A separate usage tracker: duplicates Omarchy's |
| P-D14 | Boot and login screens (owner, 2026-12-20) | Zanmarchy leaves them alone. A8 deletes the boot-branding hook, its script and its logo from the repo, which only stops shipping them: nothing on any PC is changed, removed or reset | Keeping it as an owner-only step: it needs sudo after every update, touches Plymouth and SDDM, and fails silently on Omarchy 4.6.1 (finding 16) |
| P-D15 | A Git screen in Rook (owner, 2026-12-20) | A GitHub Desktop-style screen in Rook, with one switcher for the host (Forgejo or GitHub) and a separate one for the repository (Phase 8) | One combined switcher: the owner asked for two |
| P-D16 | What does the Git work | The installed `git`, `forgejo-api` and `gh` programs, run as subprocesses | A Git library inside Rook: it would not reliably use the owner's SSH setup, hooks and signing the way `git` does. Calling the hosts' APIs directly: Rook would have to hold tokens |
| P-D17 | Writing to repositories that live only on GitHub (owner, 2026-12-20) | Rook may push and may open and merge pull requests there, after the owner confirms once per repository that Forgejo has no copy. Merging into a default branch still asks every time | Refusing always: there is no Forgejo copy to protect. Asking on every push: the owner chose once per repository |
| P-D18 | Promoting (owner, 2026-12-20) | Rook shows how many commits wait and the `promote` command to copy | A button that opens a terminal on the server |
| P-D19 | GitHub pull requests on a Forgejo-first repository (assumed ⚠️, not asked) | Read-only in Rook. An outside contribution is brought into Forgejo with the commands `promote` prints | Merging them on GitHub: it would get commits Forgejo lacks, and `promote` stops on those |
| P-D12 | install-zempire and apply | Stays a separate, owner-run installer; apply only prints the command | Making it an apply module: apply runs as the user and never uses sudo |
| P-D20 | Where shared Hyprland settings live (owner, 2026-12-21) | `~/.config/hypr/zanmarchy/`, loaded by `require("hypr.zanmarchy.init")`; Omarchy's bootstrap reloads every `hypr.*` module. `~/.config/zanmarchy` stays the private-values folder on Rook's deny list, and apply installs nothing in it (`docs/apply.md`, option A) | `~/.config/zanmarchy/init.lua` with an exception in Rook's deny list: a hole in a secrets rule every engine and sandbox must copy, and `zanmarchy.*` is not reloaded. `~/.local/state`, `~/.local/lib` or moving the private values: see `docs/apply.md` |
| P-D21 | The security AI's model (owner, 2026-12-21, from the laptop planning session; to confirm in review) | Cisco Foundation AI's **Foundation-Sec-1.1-8B-Instruct**, from its official Q4_K_M GGUF (`fdtn-ai/Foundation-Sec-1.1-8B-Instruct-Q4_K_M-GGUF`, one file of 4,920,780,160 bytes, about 4.6 GiB). M2's follow-up ships a Modelfile in `models/` that builds it under a local name. Its `FROM` is the sha256-checked local GGUF. It sets `TEMPLATE` (the GGUF has none; the model uses `<|system|>`/`<|user|>`/`<|assistant|>`), `PARAMETER stop "<|end_of_text|>"`, `PARAMETER num_gpu 0` and `PARAMETER num_ctx 8192`. So it runs on the CPU for any caller and never competes with chat for the 6 GiB GPU. Memory is the weights (about 4.6 GiB) plus the f16 KV cache at 128 KiB per token: about 1 GiB at 8k, against 8 GiB at its full 64k. S8 also sends `num_ctx` and `num_gpu: 0` with each request. Ollama loads the model when there is something to read and unloads it once the answer is written (`keep_alive: 0`). Its licence is the Llama 3.1 Community License for Meta's weights plus Apache 2.0 for Cisco's changes (the model's `NOTICE.md`). Both allow running it on the owner's PCs, and the repository ships no weights | A general model such as the 4B chat model: not trained on security text, and it would share the GPU with chat. The Reasoning variant: it writes a long reasoning trace before each answer, which is slow on a CPU, and its card gives 32,768 tokens of context against Instruct's 64k. The first 8B Instruct (2025): 1.1 replaces it. A bare `hf.co/` pull: no chat template. Ollama tags made by the community: not published by Cisco. Q8_0: 8.5 GB for little gain in reading alerts |
| P-D22 | Automatic quarantine (owner, 2026-12-21; Zan's answers of the same day in PR #134) | A **confirmed ClamAV match** is quarantined without asking, because quarantine can be undone. This applies to S5's on-demand scans and S6's scheduled scans alike; afterwards the owner is told. Every other action needs the owner's approval. **Confirmed** is an allowlist: a signature from ClamAV's official signed `main`, `daily` or `bytecode` databases, with no `.UNOFFICIAL` suffix and no `Heuristics.`, `PUA.` or `YARA.` prefix. Anything else only raises an alert. Heuristic and PUA matches are never quarantined automatically. Fixed code in S7a does the move, and it works on file descriptors, never a path read twice. It opens the file under the scanned folder with `openat2(RESOLVE_BENEATH \| RESOLVE_NO_SYMLINKS)` and `O_NOFOLLOW`, then requires a regular file owned by the owner, with one link, on the quarantine's filesystem. It hashes that descriptor and rescans the same bytes with ClamAV, and checks that `st_ctime` is unchanged. It moves with `renameat2(..., RENAME_NOREPLACE)` and checks the stored inode afterwards. A hard-linked file or one on another filesystem is never moved, because the move would become copy plus unlink, so it gets an alert instead; with the owner's approval it can be locked in place (`fchmod` to 0, old mode recorded, undone by restore). Nothing is ever deleted. S5 takes no path from ClamAV's text: it lists the files itself, refuses names with control characters, and matches output only against exact paths it passed. Root-owned files are refused. Restore never overwrites and never follows a symlink: if the original place is unsafe or taken, it restores into `$XDG_DATA_HOME/rook/restored/`, so the bytes always come back. A restore records the file's hash in the released list, so a later scan alerts on that content instead of quarantining it again. Only S7a's restore writes that list. R6a stops every engine from writing it or the quarantine folder. The security AI cannot start, widen, stop or undo a quarantine: it has no tools, and no code reads its answer to decide anything. ClamAV still does the detecting; the model only reads text | Approving every quarantine (the plan until now): a known-bad file stays usable until the owner looks. Only scans the owner starts: a scheduled scan would leave a known-bad file in place until the owner returns. A denylist of weak signature names: new or third-party families would count as confirmed. Letting the model choose: it reads text an attacker can write. Deleting: it cannot be undone |

## What exists today

See findings 1–9. In short: the layout, the imported configuration in
`config/`, `apps/`, `agents/` and `bin/` (still installed from dotfiles,
`README.md` "Status"), the stability tools (only the emergency launcher and keyboard-guard have
logic tests, `tests/launcher` and `tests/keyboard-guard`), security layer 1 and
`tests/privacy-check`. `docs/desktop.md` still describes the dotfiles
layout and symlink installer; it is history, not how Zanmarchy installs.

## The design

### Foundations, by phase

| Phase | Foundation | Why first |
|---|---|---|
| 1 Apply | A1 manifest format and file ownership; A2 command skeleton, JSON envelope and fake-HOME harness | Every apply issue writes manifest entries and is tested against a fake HOME |
| 2 Rook | R1 scaffold with `rook/verify`, a first test and docs/LOCAL-DEV.md; R2 runtime; R3 store; R4 unstyled shell; R6a adapter boundary and deny list; R6b read sandbox; R7 OpenCode backend; R8 entry point | Every Rook issue needs a build, a runtime rule, a place to store data, a screen to live in and one safety boundary |
| 3 Security | S1 inventory, data model and placement | The layers and the views share one shape |
| 4 Rook sections | M1 model manifest; ST1 storage scanner | Views are thin over them |
| 5 Updates | U1 `zanmarchy update` | Reminder, Rook and CLI must never start two updates |
| 6 Shell | SH1 plugin scaffold | Taskbar and menu are both plugins installed by apply |
| 7 Public | P1 clear current findings | A gate that already fails proves nothing |

### Apply (Phase 1)

There is one manifest file per module in `config/apply.d/`, so modules can
be built in parallel. Each entry gives the source, destination, mode, copy or
render, and profile. Each file is in one class: **Zanmarchy-owned** (a whole
file Zanmarchy adds and may replace), **seeded once** (written if missing,
never again), or **never touched**. Precedence, low to high: Omarchy's
defaults, Zanmarchy's shared settings, the profile, the machine override in
`~/.config/zanmarchy`, then the user's own changes, which are never
overwritten. `plan` shows diffs and writes nothing. `apply` backs up,
writes atomically, and keeps a journal of hashes plus the Omarchy version.
`rollback` refuses to overwrite a later edit and never disables
login-guard. The journal has **one writer**, `zanmarchy`: Rook changes
config only through `zanmarchy edit --json` and `zanmarchy undo` (A20). A1
classifies every file already in `config/`, as a table or a rule with
exceptions. A **never manage, never back up** list covers SSH and GPG
keys, the Forgejo token, `~/.config/omarchy/agent-local/`, the `claude` and
`codex` credentials and every
other token. The apps module also installs the `bin/` helpers and the default-apps
mapping (`apps/default-apps.conf` to `~/.config/default-apps/apps.conf`)
before the Hyprland files that call them (A12 blocks A19). `bin/apps-sync`
stays only until A13 replaces it, and F1 first makes it refuse an empty list
and never remove anything. Apply never uses sudo, so the stability module
turns `maintenance/install`'s sudo steps into owner commands (A9). Every
existing hook is classified in A8, except boot-branding, which A8 deletes
(P-D14). Every `--json` output uses one envelope with a
`schema_version` (documented in `docs/apply.md`), which a later Rust rewrite
must keep.

### Rook (Phases 2–4)

A Tauri 2 app in `rook/app/`. **Rook owns** sessions, the conversation
store, each session's folder binding and the approval UI. Each session runs
in one folder: Home (broad access, shown persistently) or a project under
`~/Documents/Projects/<name>`. **One adapter per engine** maps Rook's
permission mode onto that engine's own controls:

| Engine | How Rook reaches it | How permissions map |
|---|---|---|
| OpenCode over Ollama (local) | child process on loopback with a per-launch password; pinned version installed through the app manifest; no provider keys in its auth file | its permission setting is "ask", and each permission event becomes a Rook approval card |
| `claude` (owner's login) | spawned with a cleaned environment (no `ANTHROPIC_API_KEY`, which would silently switch to API billing), never with a permission-skipping flag | Rook's permission mode becomes claude's permission mode and allowed tools |
| `codex app-server` (owner's login) | stdio child process | Rook's mode becomes codex's sandbox and approval policy; approval requests become cards |

A **secret-path deny list** (at least `~/.ssh`, `~/.gnupg`,
`~/.config/forgejo`, the `claude` and `codex` credential files,
`~/.config/zanmarchy`, `~/.config/omarchy/agent-local/` (omarchy-models'
key), `~/.config/gh`, Git's own stored-credential files, browser profiles and
keyrings) is enforced by Rook's
backend through every adapter. The working directory is always the
session's folder. For cloud engines, the prompt and attachments are
previewed before sending, and each tool read is approved one by one. The
deny list holds for shell tools too. **Engines may read a repository but never
write its Git side:** a Git directory, a hooks folder or a Git config file.
Git runs programs named there, so an engine that could write them could make
Rook's own `git` run its code later, without a card (tried on git 2.56.1: a
`core.fsmonitor` set in a repository ran on a plain `git status`). For the
same reason, engines never write the Security Protocol's records or its
quarantine (`$XDG_DATA_HOME/rook/security/`, `$XDG_DATA_HOME/rook/quarantine/`):
the released-hash list there turns off automatic quarantine for a file
(P-D22). R6a's write tool refuses these paths and its gate tests them through the shell too, so an
engine that fails is sandboxed or refused, as for the token. Commits are
therefore made by the owner, in the Git screen or a terminal. In shell tools: every shell or exec call from a cloud
engine is "ask" in every mode. OpenCode's bash permission is "ask".
claude's Bash is "ask" in every mode; its path deny rules are only a second
layer, because Bash deny patterns match command prefixes, not paths. codex's
`untrusted` policy still runs commands it deems read-only (such as `cat`),
and its sandbox limits writes, not reads, so codex alone fails the gate.
One gate runs in every session type: no session can read the Forgejo token
through the read tool or the shell tool. R6a tests it against a fake
engine; R7, R16 and R17 run it against the real engines. A working
folder is not a read boundary, so an engine that fails the gate is either
refused outright or launched by the adapter inside an OS-level read sandbox
that hides the deny paths (bubblewrap or landlock, chosen in R6b with a
reason). codex is planned to run inside that sandbox (R17). Each engine's
sandbox exempts only its own credential file, which goes back only to its
issuer, and hides every other deny path: the Forgejo token, SSH and GPG
keys, the other engine's credentials and `~/.config/zanmarchy`. It also blocks
the keyring service and the SSH and GPG agents, which hand out or use secrets
without any file being read, and makes the Git side of repositories
read-only. `gh` keeps its token in the keyring, so without this an approved
`gh auth token` would give it to a cloud engine; R6a also refuses that command
outright, as a second layer. R6b checks
that codex's own per-command sandbox still starts inside the outer one
(nested user namespaces). If a
CLI is missing or not signed in, Rook says so and tells the owner to sign in
from a terminal; Rook has no sign-in screen.

**Rook runtime** (R2). R2 is the single contract with the local runtimes:
their status, the locality check, and which model is loaded. A loopback
address alone does not prove a model is local, because Ollama serves its
cloud models through the same daemon. So the check is "loopback and not a
cloud model": R2 refuses any model whose metadata names a remote host or
remote model, and its test includes a cloud-model fixture on loopback that
must be refused. OpenCode and
ComfyUI are Rook's child processes, started on demand and stopped when Rook
exits (P-D10); fixed names and ports are recorded in `docs/rook-runtime.md`.
One model is loaded at a time, and the chat model is unloaded before a
ComfyUI job. Ollama is a system unit, so its server-wide settings
(`OLLAMA_NO_CLOUD=1`, `OLLAMA_CONTEXT_LENGTH`, `OLLAMA_MAX_LOADED_MODELS=1`,
flash attention, KV cache) are an owner step.
The owner may still run omarchy-models separately: R2 detects a running model
through `omarchy models status --json` (one function with a fixture test) and
tells the owner instead of stopping it. The security AI (S8) calls Ollama
directly with no tools. The `rook` binary is single-instance (R8). A failed
token gate in R7 or R16 stops that issue and makes R6b one of its blockers.

**Config and troubleshooting.** Config changes from chat show a diff, back
up through the apply journal and can be undone (R13); any change to a
login-risk path runs `login-guard status` before and `hyprctl configerrors`
after (R11). The Doctor view lists missing backends and what to do (R14).
The look comes from the design handoff (D4). Backend and CLI work builds
on the unstyled shell (R4) and never waits for it: the chat backend (R9a),
approvals and the model picker (R11, R12), the engine adapters and their token gates
(R16, R17), benchmarks (M3) and media (MD1) all hang off R9a, so the Phase 2
safety tests never wait for the design. Chat, the sidebar and folder
picker, approvals and the composer (R9b, R10, R11, R12) build on the
unstyled shell, because chat must not wait for a handoff with no date; R19
restyles all of them once R5 lands. The other section views (R14, S4, S7b,
S9, M4, AP1, ST2, U5, MD2) are blocked by R5, so each of those is styled
once.

### Security Protocol (Phase 3)

Layers 1–3 are a command-line tool and timers in `rook/security/`, which
headless machines use on their own. Rook only displays them and asks for
approvals. The only privileged path is the owner-run `install-zempire`
(finding 3, P-D12). Scanning uses ClamAV at user level: `clamscan` is never
given `--move` or `--remove`; enabling `freshclam` and `clamd` and checking
signature age are owner-run steps. Quarantine moves files into the user's
own data directory at mode `0400`, never executable. A confirmed ClamAV
match is quarantined without asking, by fixed code in S7a. Confirmed means
an official signed signature, not `Heuristics.*`, `PUA.*`, `YARA.*` or
`*.UNOFFICIAL`. Both S5's on-demand scans and S6's scheduled scans call that
code. It works on the open file descriptor, rescans those exact bytes, and
never moves a hard-linked file or one on another filesystem, so it never
deletes. Every other quarantine, every restore and every other action waits
for the owner's approval (P-D22). Rook cannot quarantine a root-owned file
and says so. Restore never overwrites or follows a link; when the original
place is unsafe, it restores into `$XDG_DATA_HOME/rook/restored/`. The
security AI (S8)
is Foundation-Sec-1.1-8B-Instruct in Ollama, on the CPU only (P-D21). It is
loaded when there is a new alert, finding or audit result to read, or when
the owner asks, and unloaded when it has answered. It reads text only:
alerts, audit results and logs, all treated as untrusted. It has no tools
and explains and recommends only. Nothing reads its answer to decide
anything, so it cannot start, widen or stop a quarantine. Wall checks
signatures only against the root-owned installed copy of `allowed_signers`.
Machine-private files live in `~/.config/zanmarchy`, not in the checkout; the audit refuses to create one as root (S3), and the
owner-run installer copies it into the root-owned install, so the root timer
never reads the home folder (S2).

### Data and privilege map

| Data | Path | Mode | Written by | Read by | May leave the machine | Retention | Enforced and tested in |
|---|---|---|---|---|---|---|---|
| Apply journal and backups | `$XDG_STATE_HOME/zanmarchy/` | 0700 | `zanmarchy` only (one writer) | `zanmarchy`, Rook | no | 3 generations (ST3) | A4, A5 |
| Machine-private config | `~/.config/zanmarchy/` | 0700 | owner, A7, S3 | apply, audit | no | kept | A7, S3, R6a |
| Conversations | `$XDG_DATA_HOME/rook/rook.db` | 0600 | Rook | Rook | only what each send previews | until deleted | R3 |
| Findings and alerts | `$XDG_DATA_HOME/rook/security/` | 0700 | security tools | Rook | no | capped (ST3) | S5, ST3; engines cannot write it: R6a |
| Quarantine | `$XDG_DATA_HOME/rook/quarantine/` | 0700, files 0400 | S7a only: on its own for a confirmed ClamAV match from S5 or S6, otherwise after the owner's approval; never S8 or an engine | S7a | no | until the owner decides | S7a; engines cannot write it: R6a |
| Released hashes (files the owner restored) | `$XDG_DATA_HOME/rook/security/released.json` | 0600 | S7a's restore only | S7a, before an automatic quarantine | no | kept | S7a; engines cannot write it: R6a |
| Restored files whose original place was unsafe or taken | `$XDG_DATA_HOME/rook/restored/` | 0700 | S7a's restore | owner | no | until the owner moves them | S7a |
| Security AI answers | `$XDG_DATA_HOME/rook/security/ai/`, each pointing at the finding it explains, never replacing it | 0700 | S8 | Rook (shown as text; nothing acts on it) | no | capped (ST3) | S8; engines cannot write it: R6a |
| Security AI model | Ollama's model store (the system unit's) | Ollama's | Ollama, when the owner pulls it (OL1, then M2) | Ollama, for S8 only | no | until the owner removes it | OL1, M2, S8 |
| Audit result (root) | `/var/lib/zempire/latest.json` | 0700 dir | root unit | root | via Wall only, if enrolled | latest | S2 |
| Audit result (redacted): check id, result, time, one-line summary; no hostnames, keys or file paths | `/var/lib/zempire-public/status.json`, made writable with `ReadWritePaths=` and set by an explicit `chgrp`/`chmod` step | 0640, owner's group | root unit (not the installer, so it never goes stale) | Rook | no | latest | S2, S4 |
| Wall deploy key | `/etc/zempire/` | root only | installer | root unit | public key only | kept | S2, S9 |
| allowed_signers and machine files | `~/.config/zanmarchy/security/`, copied to `/usr/local/lib/zempire/rook/security/machines/` (today world-readable, `go=rX`) | 0600 at home; installed: allowed_signers 0644 root (public keys only, and S9 reads it as the owner), machine files 0640 root with the owner's group | owner, installer | root unit, `wall.sh` | no | kept | S2, S3, S9 |
| Forgejo token, SSH and GPG keys | `~/.config/forgejo`, `~/.ssh`, `~/.gnupg` | owner's | owner | never Rook or apply | no | kept | A1 never-manage list, R6a test |
| `claude` and `codex` credentials | their own files | theirs | the CLIs | the CLIs and Omarchy's `omarchy-agent-usage-*` tools; Rook only runs those tools as plain subprocesses and receives their JSON, never opening the files | no | kept | R6b, R16, R17 |
| Local model endpoints | Ollama and ComfyUI on `127.0.0.1` | no API key by default, so there are two controls: the loopback binding, and no cloud models (`OLLAMA_NO_CLOUD=1` plus R2's metadata check) | Ollama, ComfyUI | Rook, OpenCode, S8 | no; a cloud model is refused; a non-loopback endpoint is shown as "leaves this machine" and goes through the cloud preview, and S8 refuses it | — | OL1, R2 (tests: loopback, and a cloud model on loopback refused), M1, S8 |
| Git repositories | `~/Documents/Projects/<name>` | the owner's | owner, through `git` | Rook's Git screen; engines only inside their own session's folder, never writing the Git side | yes: the owner's push to that repository's host | the owner's | G1, G2, G6; engines: R6a, R6b |
| Host sign-ins (`gh`, `forgejo-api`, SSH keys, Git's stored credentials) | their own files and the keyring | theirs | the owner | the programs themselves; Rook runs them and receives only results | only to the host that issued them | kept | G1, G10; engines: R6a (paths, `gh auth token`), R6b (keyring and agents) |
| Pull requests and checks | memory only | — | Forgejo, GitHub | Rook's Git screen; shown as untrusted text | only what the owner submits to that host | until Rook closes | G10, G11 |
| Git screen settings (last host and repository, Forgejo's address, and the GitHub-only repositories the owner confirmed) | `$XDG_DATA_HOME/rook/git.json` | 0600 | Rook | Rook | no | kept | G2 |
| Discarded files | the desktop's Trash | the owner's | Rook, before a discard | owner | no | until the owner empties it | G8 |

### Updates (Phase 5)

`omarchy update` stays the only updater (decision 11). `zanmarchy update`
checks preconditions and runs the update once under a lock; it relies on
the snapshot `omarchy-update` already takes (finding 4) instead of a second
one, and U3 rehearses rolling it back; then the `post-update` hook re-applies Zanmarchy's defaults.
It first reads `update-safety-check`'s verdict
(`~/.local/state/update-safety/latest.md`) and stops on "wait"; the weekly
reminder's click goes through it too. Whether that check must cover every
installed kernel, not only `linux-omarchy`, is to confirm in U1.
The journal records the Omarchy version from `omarchy-version` (not
`/usr/share/omarchy/version`, which is stale), so a changed file after a version
bump is an Omarchy migration, and a changed file with no bump is a user
edit; both are staged as a diff instead of overwritten.

### Shell (Phase 6)

Two QML plugins in `config/omarchy/plugins/` (P-D9), installed by apply. The
taskbar is a `bar-widget` right of the workspaces and follows the dock's
minimize semantics. The menu is a `menu` plugin that reads Omarchy's menu
definition files, so it keeps every current action as Omarchy changes. Its
Ask Rook row calls `rook --ask` (R8). Super+Space keeps the
emergency-launcher fallback. Logic lives in plain JS model files with unit
tests, as Omarchy's dock does.

### Git (Phase 8)

The owner asked for this on 2026-12-20: *"add git functionality in a screen
too… Github desktop basically but inside of rook, and it can run with forgejo
and github through a seperate switcher of the repo switcher"*.

**Two switchers.** The **host switcher** chooses Forgejo or GitHub. It decides
which repositories are listed, which remote (a named copy on a server) the
screen fetches from and pushes to, and whose pull requests are shown. The
**repository switcher** chooses the repository within that host. A repository
on both hosts appears under both, and changing the host keeps it selected.
One that is on neither appears under both as "Only on this PC", without
network actions. The list holds the repositories directly under
`~/Documents/Projects`, the same folders sessions use (R10). On the GitHub side
the screen uses the remote called `github`, or else an `origin` that leads to
GitHub, and never `upstream`. If there is neither, the GitHub side says "This
copy has no GitHub remote" and shows no pull requests, counts or network
actions. `~/dotfiles` is
left out on purpose: the desktop is linked to it, so switching a branch there
could break login.

**How it works.** Rook's backend runs three installed programs with fixed
argument lists, never through a shell (P-D16). All three were found on the
laptop on 2026-12-20: `git` 2.56.1, `gh` 2.107.0 (signed in, token in the
keyring) and `forgejo-api`, whose source is `agents/bin/forgejo-api`.

| Program | Used for | When it is missing or not ready |
|---|---|---|
| `git`, with the owner's SSH setup | everything local, plus fetch, pull, push and clone | the screen says so and does nothing else. If SSH fails, local work continues and the message says what to check in a terminal |
| `forgejo-api` | Forgejo's repository list, pull requests and checks | Forgejo lists and pull requests show "not set up" or "cannot reach Forgejo"; local work and Git over SSH continue |
| `gh`, signed in by the owner | the same for GitHub | GitHub lists and pull requests show "not installed" or "sign in from a terminal"; everything else continues |

Rook has no sign-in for any of them, never asks a program to print a token,
and never answers a password or an unknown-host question. Commits use the
repository's configured name and email, shown next to the commit button; if
none is set, committing is refused with the commands that set it. Hooks and
commit signing run as they do in a terminal, and Rook never skips them. Git's
file-watcher setting (`core.fsmonitor`) is switched off on every call.

**Forgejo first.** The backend sorts each repository by where its remotes
really lead, after Git's own URL rewriting and SSH aliases, and applies the
rule on every push. Git pushes to every push address a remote has, so all of
them must be allowed, and so must the address large files (LFS) are uploaded
to. Each push names its remote and branch, and takes no tags or submodules
along. The interface only shows the result.

| Repository | Forgejo side | GitHub side |
|---|---|---|
| **Forgejo-first**: a remote leads to Forgejo (also while Forgejo is offline, because Rook remembers its address), or Forgejo has a repository of the same name | everything | read-only: fetch, compare the two hosts, read pull requests and checks. No push and no pull request changes. The screen says how many commits wait to be promoted. A clone whose `origin` still pushes to GitHub gets a warning and a pointer to the conversion step |
| **GitHub only**: no Forgejo remote, and Forgejo answered that it has none of that name | not listed | reading works; pushing and pull requests after the owner confirms once for this repository (P-D17). The confirmation lapses if Forgejo later has one of that name |
| **Unknown**: no remote matches the remembered Forgejo address, and Forgejo did not answer or a remote cannot be identified | local work only | reading works, writing is refused with the reason |

Until Rook has reached Forgejo once, it does not know the address, so every
push is refused and the screen says why. A PC without Forgejo can therefore
only read and commit; that is a known limit for the public release.

`promote` runs on the server and asks the owner before it pushes. Rook never
runs it and never answers it; it shows how many commits wait and the command
to copy (P-D18).

**What always asks the owner:** force-push, discarding changes, deleting a
branch or a stash, and merging into the default branch, whether locally or
through a pull request. Settling a conflict by keeping one side, and aborting a
merge that was begun outside Rook, count as discarding. Every discard first
puts a copy in the Trash. The backend enforces this: a first call returns what
will happen and a confirmation that works once, for that exact branch, commit
or file content. If anything changed in between, it asks again. There is no
"don't ask again". Files that Git ignores, such as a local `.env`, are never
overwritten: switching, pulling and merging refuse when one is in the way (on
git 2.56.1 a switch overwrites it by default, and a real merge does so even
when told not to). Three things are not offered at all: a force-push without a
lease (the check that nobody else pushed meanwhile), a force-push to the
default branch, and a force-push to a GitHub copy of a Forgejo-first
repository.

**Sessions, approvals and engines.** From a project session, the screen opens
on that session's repository; from the screen, the owner can start a session
in that folder. A Home session selects none. Approval cards (R11) answer an
engine's request; this screen's confirmations answer the owner's own click,
so neither replaces the other and an approved card never confirms a Git
action here. **Rook's engines may not use this screen or its backend**, and
may not write a repository's Git side (see the engine rules above). In their
own shell every command asks (R11) and the card shows it in full; the push
rule above does not reach there. If
an engine is running in the same folder, the screen warns before it changes
anything.

**What comes first, and why.**

1. *Seeing, committing and syncing* (G1–G6, G12–G16): the daily loop, with
   amending or undoing the last commit while it is not pushed.
2. *Hosts* (G7, G10, G11, G19): clone and pull requests. On Forgejo a
   change reaches the default branch by pull request, so this comes next.
3. *Recovery and merging* (G8, G9, G17, G18): discard, stash, merge and
   conflicts. These can lose work, so they build on a tested base.
4. *Fitting in* (G20–G24): sessions, the Doctor, the design and a trial.

Not planned: changing pushed or older commits, revert, cherry-pick, rebase,
tags, submodules, large-file storage (LFS), creating a repository on a host,
and AI-written commit messages. A terminal covers them until the owner misses
one. The screen shows a submodule or an LFS file as such and
does not pretend to manage it.

Views are built on the unstyled shell (R4), so they do not wait for the
design. ChatGPT designs the Git screens from an addendum to the Rook prompt;
G22 accepts the result and G23 applies it.

## Sequencing

W0 is serial: W0a (A1), then W0b (A2). After it, three tracks run in parallel (P-D1):
**Rook** (Phases 2–4 and 8), **Shell** (Phase 6) and **Updates** (Phase 5, from
R1 on). Phase 7 closes. The **Build wave** of an issue is computed from two
rules: it comes after all its blockers, and **issues that touch the same
files never share a wave** (the Touches column). Paths in Touches that start
with `src/` or `src-tauri/` are inside `rook/app/`; they are proposed, and
the issue may refine them. **Exception:** append-only registration points
(the module lists in `src-tauri/src/lib.rs` and `src-tauri/src/git/mod.rs`,
`docs/rook-git.md`, where each issue adds its own section,
`rook/app/Cargo.toml`, the navigation
list in `src/lib/shell/`) are not counted as overlaps; within a wave they
merge in ID order and the later branch merges `main` first.

Mapping from the roadmap the owner saw: its Phases 1 and 2 are Phase 1
here; its Phase 5 is split into 2–4; its Phase 3 is 5; its 4 is 6; its 6
is 7.

| Phase (milestone) | Foundations | Exit criteria |
|---|---|---|
| 0 Unified repository (done) | — | `README.md` follows decisions 2 and 6 (Z1); the other PCs' work is inventoried or recorded as blocked (Z2) |
| 1 Apply and the pilot | A1, A2 | On a fake HOME a second apply writes nothing and rollback leaves later edits alone (`tests/apply`); on the laptop (pilot) the owner ran apply, `login-guard status` and `hyprctl configerrors` were clean and a rollback was rehearsed (A16); apps and agents followed (A17). No other PC changed |
| 2 Rook core | R1–R4, R6a, R6b, R7, R8 | `rook/verify` passes; offline local chat works on the laptop; a denied command stays blocked; for each engine a project session cannot read a sibling folder and a Home session cannot read the Forgejo token; a cancelled cloud send sends nothing (mock test) |
| 3 Security Protocol | S1 | Rook shows the same audit results as the CLI; a scan of a disposable folder finds the owner-supplied EICAR file; on fixtures a confirmed ClamAV signature match is quarantined without asking from an on-demand and from a scheduled scan, a heuristic, PUA, YARA or unofficial match only raises an alert, a file swapped or hard-linked between scan and move is never moved, and restore round-trips without overwriting; the security AI ignores an instruction hidden in a synthetic alert; nothing runs as root except owner-run steps |
| 4 Models, Apps, Storage, Media | M1, ST1 | A second `models install --all` transfers nothing; benchmarks recorded for the laptop; Storage never deletes a locked item and permanent delete asks separately; one image is created and one edited on the laptop, and both open |
| 5 Safe updates | U1 | On the laptop one real `omarchy update` through `zanmarchy update` kept every default, staged a conflict as a diff, and the owner rehearsed a snapshot rollback |
| 6 Shell | SH1 | Both plugins pass `omarchy-plugin-validate` and their model tests; on the laptop Super+Space opens the new menu, the emergency launcher still opens when the shell does not answer (tested without freezing a desktop in use) and `hyprctl configerrors` is clean |
| 7 Going public | P1 | The release gate passes on the fresh-history export; the clean-user test passes; the owner creates the GitHub repository and runs promote (D8) |
| 8 Git in Rook | G1, G2, G3, G10 | `rook/verify` passes; in tests, no action pushes to GitHub for a Forgejo-first repository, and none of the actions that always ask runs without a fresh confirmation; no ignored file is overwritten; no engine can reach the Git backend or write a Git directory, hook or Git config; on the laptop the owner commits, pushes and merges a pull request on a disposable Forgejo repository, pushes to a disposable GitHub-only repository after confirming it once, and restores a discarded file from the Trash (G24) |

## Issue breakdown

Phases 0–7 are published (#1–#91). Phase 8 is proposed; its milestone and
issues do not exist yet. Forgejo has no sub-issues, so each phase becomes a milestone (`Phase N — Name`) and labels carry the
rest; "Blocked by" goes into each issue body. The labels: `decision`, `design` (UI
work), `foundation`, `owner-only` (the issue contains an owner step, such as sudo or a rollout; the builder still does the rest),
`login-risk`, `privacy`, `docs`, `area:apply`, `area:rook`, `area:security`,
`area:updates`, `area:shell`, `deferred` (outside the numbered waves until
its stated condition holds), `size:S` (half a day), `size:M` (a day or
two). Nothing is larger than M.

Every `login-risk` issue says in its body that `login-guard status` is
checked before and `hyprctl configerrors` after, on the laptop (pilot) only.
Every `owner-only` issue ends with exact commands for the owner; the builder
does not run them.

| ID | Title | Phase | Size | Blocked by | Labels | Touches | Build wave |
|---|---|---|---|---|---|---|---|
| A1 | Apply 1 — Manifest format: one manifest file per module, precedence, file-ownership classes against Omarchy's migrations, and the never-manage list (docs/apply.md) | 1 | M | — | area:apply, foundation | `docs/apply.md`, `config/apply.d/` | W0a |
| A2 | Apply 2 — `bin/zanmarchy` in bash with `doctor`, the versioned `--json` envelope, and a fake-HOME test harness | 1 | M | A1 | area:apply, foundation | `bin/zanmarchy`, `lib/zanmarchy/common.sh`, `tests/apply`, `docs/apply.md` | W0b |
| Z1 | Docs — README order of work, going-public rule and maintenance/README.md paths follow owner decisions | 0 | S | — | docs | `README.md`, `maintenance/README.md` | W1 |
| Z2 | Decision — inventory the Dev PC, the second desktop and the unmerged dotfiles branches for work the repo misses | 0 | S | — | decision, owner-only | — | W1 |
| F1 | Fix — `bin/apps-sync` refuses a missing or empty list and never removes packages | 1 | S | — | area:apply, login-risk | `bin/apps-sync` | W1 |
| A3 | Apply 3 — `zanmarchy plan`: preview every file apply would write, with diffs, writing nothing | 1 | M | A2 | area:apply | `lib/zanmarchy/engine.sh`, `tests/apply` | W1 |
| A4 | Apply 4 — `zanmarchy apply`: back up, write real files atomically, journal hashes and the Omarchy version; a second apply changes nothing | 1 | M | A3 | area:apply, login-risk | `lib/zanmarchy/engine.sh`, `tests/apply` | W2 |
| A5 | Apply 5 — `zanmarchy verify` and `zanmarchy rollback`, which never overwrite a later edit and keep login-guard active | 1 | M | A4 | area:apply, login-risk | `lib/zanmarchy/engine.sh`, `tests/apply` | W3 |
| A6 | Apply 6 — Profiles laptop/desktop/headless by detected capability | 1 | M | A2 | area:apply, login-risk | `profiles/`, `config/apply.d/profiles` | W1 |
| A7 | Apply 7 — Private values move to local includes in `~/.config/zanmarchy` (git identity, monitors, agent hosts, remote-control name) | 1 | M | A4 | area:apply, privacy, login-risk | `config/git/`, `config/hypr/`, `agents/AGENTS.md`, `config/apply.d/private` | W3 |
| A8 | Apply 8 — Runtime-written files (the theme) stay outside the checkout; the boot-branding hook, script and logo are removed from the repo with every reference to them (P-D14); each remaining hook is classified (setup-fingerprint reviewed) | 1 | M | A4 | area:apply, login-risk | `config/omarchy/theme`, `config/omarchy/hooks/`, `config/omarchy/branding/boot-logo.png`, `maintenance/bin/boot-branding`, `os/omarchy/legacy-install.sh`, `docs/desktop.md`, `rook/security/docs/runbooks/secure-boot-bitlocker.md`, `config/apply.d/omarchy` | W4 |
| A9 | Apply 9 — The stability tools, without boot-branding (P-D14), become an apply module with no sudo (package and keyboard-guard steps become owner commands) and no edit or reload of `hyprland.lua` | 1 | M | A4 | area:apply, login-risk | `maintenance/`, `config/apply.d/maintenance` | W3 |
| A10 | Apply 10 — login-guard guards Zanmarchy-applied files: new repo marker and require pattern, fake-HOME `tests/login-guard`; installed copy replaced by an owner-run step on the laptop | 1 | M | A4, A11 | area:apply, login-risk | `maintenance/bin/login-guard`, `tests/login-guard` | W4 |
| A11 | Apply 11 — Root cause of why moving `~/dotfiles` broke login, from code, logs, a fake HOME or a VM only (docs/login.md) | 1 | S | — | area:apply | `docs/login.md` | W1 |
| A12 | Apply 12 — App manifest (user and system apps, profiles, exclusions), the default-apps mapping and the `bin/` helpers; `zanmarchy apps plan` (read-only) | 1 | M | A2, F1 | area:apply | `apps/`, `lib/zanmarchy/apps.sh` | W2 |
| A13 | Apply 13 — `zanmarchy apps install --profile` replaces `bin/apps-sync`: dev tools included, sudo steps hand the owner a command, Hyprland, SDDM and uwsm installs get the login checks, nothing uninstalled | 1 | M | A12, A4 | area:apply, owner-only | `lib/zanmarchy/apps.sh` | W3 |
| A14 | Apply 14 — Agents module: one global AGENTS.md (with a correct description of `forgejo-api`), the shared skills for every agent, and the headless replacement for `agents/install-claude-sessions.sh` | 1 | M | A4 | area:apply | `agents/`, `config/apply.d/agents` | W4 |
| A19 | Apply 19 — Move `config/hypr` content, the Super+Space block and the MEGAsync rule behind one marked `require("hypr.zanmarchy.init")` line; create `monitors.lua` once if missing | 1 | M | A4, A12 | area:apply, login-risk | `config/hypr/`, `config/apply.d/hypr` | W4 |
| A20 | Apply 20 — `zanmarchy edit --json <path>` and `zanmarchy undo <id>`, so the journal keeps one writer | 1 | S | A5 | area:apply, login-risk | `lib/zanmarchy/engine.sh`, `tests/apply` | W4 |
| A15 | Apply 15 — Review the 37 launchers; account-linked URLs move to local files | 1 | S | A7 | area:apply, privacy | `apps/launchers/` | W4 |
| A16 | Apply 16 — Pilot step 1 on the laptop: config and apply chain (plan, owner-run apply, verify, rollback rehearsal, login checks) | 1 | S | A5, A6, A7, A8, A9, A10, A19 | area:apply, owner-only, login-risk | — | W5 |
| A17 | Apply 17 — Pilot step 2 on the laptop: app installs and the agents module | 1 | S | A16, A13, A14 | area:apply, owner-only, login-risk | — | W6 |
| A18 | Apply 18 — Rename the idle plugin's id off its personal prefix, after the pilot | 1 | S | A16 | area:shell | `config/omarchy/plugins/` | W6 |
| D2 | Decision — when to roll Zanmarchy out to the other PCs and retire `~/dotfiles` | 1 | S | A17 | decision, owner-only | — | W7 |
| D4 | Decision — the Rook design handoff from ChatGPT (tokens, components, screens) is received and accepted | 2 | S | — | decision, owner-only, design | — | W1 |
| R1 | Rook 1 — Tauri 2 scaffold in `rook/app/`: rust-toolchain.toml ≥ 1.97 (checked against Tauri's MSRV), pinned Node and package manager, `rook/verify` (cargo fmt --check, clippy, cargo test, svelte-check, vitest), a first passing test, docs/LOCAL-DEV.md | 2 | M | — | area:rook, foundation | `rook/app/`, `rook/verify`, `docs/LOCAL-DEV.md` | W1 |
| R2 | Rook 2 — Runtime: the one contract with Ollama and ComfyUI (status, a "loopback and not a cloud model" check, one model loaded at a time), OpenCode as a child process, and detection of a running omarchy-models model (docs/rook-runtime.md) | 2 | M | R1 | area:rook, foundation | `src-tauri/src/runtime/`, `docs/rook-runtime.md` | W2 |
| R3 | Rook 3 — Conversation store (SQLite) with folder binding, migrations and tests | 2 | M | R1 | area:rook, foundation | `src-tauri/src/store/` | W2 |
| R4 | Rook 4 — Unstyled app shell: sidebar, breadcrumb, composer, status line, section navigation | 2 | M | R1 | area:rook, foundation | `src/lib/shell/` | W2 |
| R5 | Rook 5 — Design tokens and components from the handoff applied to the shell | 2 | M | R4, D4 | area:rook, design | `src/lib/shell/`, `src/lib/tokens/` | W3 |
| R6a | Rook 6a — Engine-adapter trait and secret-path deny list; gate tested against a fake engine: no session reads the Forgejo token through the read or shell tool | 2 | M | R2, R3 | area:rook, foundation | `src-tauri/src/policy/`, `src-tauri/src/engines/mod.rs` | W3 |
| R6b | Rook 6b — OS read sandbox for engines (bubblewrap or landlock, chosen with a reason): each engine sees only its own credential file; codex's inner sandbox still starts | 2 | M | R6a | area:rook, foundation | `src-tauri/src/sandbox/` | W4 |
| R7 | Rook 7 — OpenCode server backend with Ollama as its provider, at the context length OL1 recorded: pinned install, supervision, per-launch password, permissions set to ask, mock-tested; real token gate | 2 | M | R2, R6a, A12, OL1 | area:rook, foundation | `src-tauri/src/engines/opencode.rs`, `apps/packages` | W4 |
| R8 | Rook 8 — Single instance and `rook --ask <text>`: a second call reaches the running Rook (tested) | 2 | S | R1 | area:rook, foundation | `src-tauri/src/main.rs` | W2 |
| OL1 | Rook 0 — Owner starts Ollama and pulls the 4B chat model (`qwen3.5:4b-q4_K_M`); sets `OLLAMA_NO_CLOUD=1` and the context length in the unit's override; done when it answers and makes one tool call through OpenCode at that context (64k, or the largest that leaves the laptop usable, at least 16k), with memory and tokens/s recorded; also imports the security AI's model (P-D21) and records its CPU-only speed and memory before it is pinned | 2 | S | — | area:rook, owner-only | — | W1 |
| R9a | Rook 9a — Chat backend over OpenCode: streaming, stop, retry, model attribution, tested headless | 2 | M | R7, OL1 | area:rook | `src-tauri/src/chat/` | W5 |
| R9b | Rook 9b — Chat view on the unstyled shell | 2 | M | R9a, R4 | area:rook | `src/lib/chat/` | W6 |
| R19 | Rook 19 — Restyle every view built on the unstyled shell: chat, sidebar and folder picker, approvals, composer and model picker | 2 | M | R5, R9b, R10, R11, R12 | area:rook, design | `src/lib/chat/`, `src/lib/sidebar/`, `src/lib/approvals/`, `src/lib/composer/` | W8 |
| R20 | Rook 20 — Auto routing by rules across the local, Claude and Codex engines; Auto never picks a cloud engine by itself | 2 | M | R16, R17 | area:rook, design | `src-tauri/src/routing/`, `src/lib/composer/` | W9 |
| R10 | Rook 10 — Folder sessions: Home and `~/Documents/Projects/<name>`, new-session picker, relink a missing folder | 2 | M | R9b, R3 | area:rook, design | `src/lib/sidebar/`, `src-tauri/src/store/` | W7 |
| R11 | Rook 11 — Approvals: permission modes mapped onto OpenCode, approval card defaulting to Review changes, confinement test, login checks for login-risk paths | 2 | M | R9a, R4 | area:rook, design | `src/lib/approvals/`, `src-tauri/src/policy/` | W6 |
| R12 | Rook 12 — Model picker, with Pin for this chat | 2 | M | R9a, R4 | area:rook, design | `src/lib/composer/` | W6 |
| R13 | Rook 13 — Config changes from chat through `zanmarchy edit` and `undo`, with login checks on login-risk paths | 2 | M | R11, A20 | area:rook, design, login-risk | `src-tauri/src/config_edit/`, `src/lib/chat/` | W7 |
| R14 | Rook 14 — Doctor view: each missing backend (Ollama, OpenCode, ComfyUI, claude, codex, ClamAV) and what to do | 2 | S | R7, R5 | area:rook, design | `src/lib/doctor/`, `src-tauri/src/doctor/` | W5 |
| R15 | Rook 15 — Spike: `claude -p` versus an interactive session, and how usage is counted; a written finding | 2 | S | R2 | area:rook | `docs/rook-claude.md` | W3 |
| R16 | Rook 16 — Claude adapter: the owner's signed-in `claude` CLI, cleaned environment, Bash always ask; usage from `omarchy-agent-usage-claude` behind one parser with a fixture test, or "usage unavailable"; real token gate | 2 | M | R15, R11, R12 | area:rook | `src-tauri/src/engines/claude.rs`, `src/lib/usage/` | W7 |
| R17 | Rook 17 — Codex adapter: the owner's signed-in `codex app-server` over stdio inside the R6b sandbox, tested to start signed in; usage through R16's parser; real token gate | 2 | M | R11, R12, R6b, R16 | area:rook | `src-tauri/src/engines/codex.rs`, `src/lib/usage/` | W8 |
| R18 | Rook 18 — Installing Rook: build on each PC or a prebuilt Forgejo release, decided with a reason; apply installs a real binary and desktop entry | 2 | M | R1, A4 | area:rook, area:apply | `config/apply.d/rook`, `rook/package` | W3 |
| S1 | Security 1 — Security Protocol inventory, data model and placement: layers 1–3 are CLI/daemon in `rook/security/`, Rook only displays (docs/security/PROTOCOL.md) | 3 | M | — | area:security, foundation | `docs/security/PROTOCOL.md` | W1 |
| S2 | Security 2 — Owner-run `install-zempire` stays separate from apply and asks, after showing the diff, before replacing allowed_signers (root-owned 0644); machine files install 0640, root with the owner's group; the root unit writes the redacted copy (`ReadWritePaths=`, chgrp/chmod 0640) | 3 | M | S1, S3 | area:security, owner-only | `rook/security/bin/install-zempire`, `rook/security/systemd/` | W3 |
| S3 | Security 3 — Machine file and allowed_signers move to `~/.config/zanmarchy/security/` (refused as root), never the checkout; Wall opt-in | 3 | S | S1 | area:security, privacy | `rook/security/bin/security-audit` | W2 |
| S4 | Security 4 — Baseline audit in Rook: the redacted copy, or the user-level audit with root-only checks marked skipped | 3 | M | S1, S2, R5 | area:security, design | `src/lib/security/`, `src-tauri/src/security/` | W4 |
| S5 | Security 5 — ClamAV on-demand scan of a chosen folder (owner installs clamav and runs freshclam): lists the files itself and reads ClamAV's output only for exact paths it passed; never `--move` or `--remove`, signature age shown | 3 | M | S1 | area:security, owner-only | `rook/security/scan/` | W2 |
| S6 | Security 6 — Scheduled quick and full scans as user units, which pass confirmed signature matches to S7a's quarantine; freshclam and clamd activation are owner-run | 3 | M | S5, S7a | area:security, owner-only | `rook/security/systemd/user/` | W4 |
| S7a | Security 7a — Quarantine and restore core in `respond/`: automatic for a confirmed ClamAV signature match (P-D22), done on file descriptors, never deletes; restore never overwrites | 3 | M | S5 | area:security | `rook/security/respond/` | W3 |
| S7b | Security 7b — Quarantine view in Rook: findings and quarantined files, with approval before each quarantine or restore through S7a | 3 | M | S7a, R5 | area:security, design | `src/lib/security/` | W5 |
| S8 | Security 8 — Security AI: Foundation-Sec-1.1-8B-Instruct through Ollama on the CPU, loaded only when there is something to read and unloaded after (P-D21); calls Ollama directly with no tools, refuses a non-loopback endpoint or a cloud model (R2's check), treats file and log text as untrusted, only recommends | 3 | M | S5, R2, OL1 | area:security | `rook/security/ai/` | W3 |
| S9 | Security 9 — Wall view in Rook: signatures checked only against the root-owned installed allowed_signers; off until enrolled | 3 | M | S4, S2 | area:security, design | `src/lib/security/wall/` | W6 |
| S10 | Security 10 — Evaluate PRX-SD as a second engine on disposable files | 3 | S | S5 | area:security | `docs/security/prx-sd.md` | W3 |
| M1 | Models 1 — Model manifest and lockfile for Ollama and ComfyUI; `zanmarchy models install --all --dry-run`, `status` and `verify` on fixtures, showing what fits this machine; no cloud models accepted | 4 | M | A2 | area:rook, foundation | `models/`, `lib/zanmarchy/models.sh` | W1 |
| M2 | Models 2 — The real install queue: one pull at a time, resume, skip verified models; the owner starts it | 4 | M | M1 | area:rook, owner-only | `lib/zanmarchy/models.sh` | W2 |
| M3 | Models 3 — Benchmarks and weak-hardware settings (context length, flash attention, q8_0 KV cache) recorded for the laptop | 4 | M | M2, R9a | area:rook | `docs/models-benchmarks.md` | W6 |
| M4 | Models 4 — Models view in Rook, reading `zanmarchy models status --json` | 4 | M | M1, R5 | area:rook, design | `src/lib/models/` | W4 |
| AP1 | Apps 1 — Apps view in Rook, reading `zanmarchy apps plan --json` | 4 | M | A12, R5 | area:rook, design | `src/lib/apps/` | W4 |
| ST1 | Storage 1 — Storage scanner reusing disktree's MIT scanner with attribution; Zanmarchy data classes as locked kinds | 4 | M | R1 | area:rook, foundation | `src-tauri/src/storage/` | W2 |
| ST2 | Storage 2 — Treemap, marking, review list, move to Trash; permanent delete asks separately | 4 | M | ST1, R5 | area:rook, design | `src/lib/storage/` | W4 |
| ST3 | Storage 3 — Caps on Zanmarchy-owned reports, logs and recovery copies | 4 | S | ST1 | area:rook | `src-tauri/src/storage/caps.rs` | W3 |
| CU1 | Media 0 — Owner installs ComfyUI in a venv, loopback only, and downloads its own test model; done when one image is created and one edited on the laptop, with memory use recorded for both | 4 | S | R2 | area:rook, owner-only | `docs/comfyui.md` | W3 |
| MD1 | Media 1 — Create an image through ComfyUI with an audited workflow template, using a model CU1 showed to fit | 4 | M | R9a, M2, CU1 | area:rook | `src-tauri/src/media/` | W6 |
| MD2 | Media 2 — Edit the last image, with lineage (model, seed, source) | 4 | M | MD1, R5 | area:rook, design | `src-tauri/src/media/`, `src/lib/media/` | W7 |
| MD3 | Media 3 — Animate an image into a short video, once a model fits the hardware or a stronger PC is ready | 4 | M | MD2 | area:rook, design, deferred | `src-tauri/src/media/`, `src/lib/media/` | deferred |
| U1 | Updates 1 — `zanmarchy update`: one entry point for the reminder click (live after the owner re-runs install-zempire), Rook and the CLI; reads the update-safety-check verdict first; one `omarchy update` under a lock | 5 | M | A5, R1 | area:updates, foundation | `lib/zanmarchy/update.sh`, `rook/security/bin/zempire-update-reminder` | W4 |
| U2 | Updates 2 — Post-update hook re-applies defaults; the journal's Omarchy version tells a migration from a user edit; conflicts staged | 5 | M | U1 | area:updates, login-risk | `config/omarchy/hooks/post-update.d/` | W5 |
| U3 | Updates 3 — Find and rehearse rollback of the snapshot `omarchy-update` already takes; write the rollback path | 5 | M | U1 | area:updates, owner-only, login-risk | `lib/zanmarchy/update.sh` | W5 |
| U4 | Updates 4 — Post-update smoke checks that never lock or send keys to a desktop in use | 5 | M | U2 | area:updates | `tests/update-smoke` | W6 |
| U5 | Updates 5 — Updates view in Rook | 5 | M | U1, R5 | area:updates, design | `src/lib/updates/` | W5 |
| U6 | Updates 6 — The unlock freeze: reproduce in a VM or a spare session (never the desktop in use), report upstream, keep the watchdog until fixed | 5 | S | — | area:updates | `docs/freeze.md` | W1 |
| D6 | Decision — the shell design handoff (menu and taskbar) is received and accepted | 6 | S | — | decision, owner-only, design | — | W1 |
| SH1 | Shell 1 — QML plugin scaffold under `config/omarchy/plugins/` with manifest, `omarchy-plugin-validate`, a JS model test, installed by apply | 6 | M | A4 | area:shell, foundation, login-risk | `config/omarchy/plugins/`, `config/apply.d/omarchy`, `tests/plugins` | W3 |
| SH2 | Shell 2 — Taskbar model: pinned, running and minimized windows, origin workspace remembered, unit-tested | 6 | M | SH1 | area:shell | `config/omarchy/plugins/taskbar/` | W4 |
| SH3 | Shell 3 — Taskbar bar widget next to the workspaces: icons only, minimized dimmed, click restores | 6 | M | SH2, D6 | area:shell, design | `config/omarchy/plugins/taskbar/` | W5 |
| SH4 | Shell 4 — Taskbar context menu, drag to reorder pins, overflow menu | 6 | M | SH3 | area:shell, design | `config/omarchy/plugins/taskbar/` | W7 |
| SH5 | Shell 5 — Menu idle layout (start menu) built from Omarchy's menu definition files | 6 | M | SH1, D6 | area:shell, design | `config/omarchy/plugins/menu/` | W4 |
| SH6 | Shell 6 — Palette search: apps, settings and menu actions, calculator, ranking rules | 6 | M | SH5 | area:shell, design | `config/omarchy/plugins/menu/` | W5 |
| SH7 | Shell 7 — File search, web search row and Ask Rook row | 6 | M | SH6, R8 | area:shell, design | `config/omarchy/plugins/menu/` | W7 |
| SH8 | Shell 8 — Super+Space opens the new menu and keeps the emergency-launcher fallback | 6 | S | SH6, A9 | area:shell, login-risk | `maintenance/hypr/super-space.lua` | W6 |
| P1 | Public 1 — Clear every privacy-check finding still left after A7, A8 and A14 | 7 | M | A7, A8, A14, A15 | privacy, foundation | `agents/`, `docs/desktop.md`, `rook/security/baseline.conf`, `.gitmodules` | W5 |
| P2 | Public 2 — Release gate for an export tree and its single commit: content, filenames, image metadata, symlinks, no git-ignored machine files; synthetic violations | 7 | M | P1 | privacy | `tests/release-gate` | W6 |
| P3 | Public 3 — Fresh-history export: one new commit from `main`'s tree, checked by the release gate | 7 | S | P2 | privacy | `tests/release-gate` | W7 |
| P4 | Public 4 — Clean-user test: empty HOME, no private overlay, apply and verify | 7 | M | P1, A16 | privacy | `tests/apply` | W6 |
| P5 | Public 5 — Licences and attribution (disktree, Omarchy-derived code, fonts, icons) | 7 | S | ST1, SH2 | privacy | `LICENSES/` | W5 |
| D8 | Decision — the owner creates the GitHub repository and runs promote on the export | 7 | S | P3, P4, P5 | decision, owner-only | — | W8 |
| G1 | Git 1 — Run the installed `git` safely: fixed arguments, one operation per repository, one-use confirmations | 8 | M | R1 | area:rook, foundation | `src-tauri/src/git/run.rs`, `src-tauri/src/git/confirm.rs`, `docs/rook-git.md` | W2 |
| G2 | Git 2 — Find the repositories, sort them by host, and enforce the Forgejo-first push rule | 8 | M | G1 | area:rook, foundation | `src-tauri/src/git/hosts.rs`, `src-tauri/src/git/repos.rs`, `docs/rook-git.md` | W3 |
| G3 | Git 3 — Read changed files and diffs, staged and unstaged | 8 | M | G1 | area:rook, foundation | `src-tauri/src/git/status.rs`, `src-tauri/src/git/diff.rs`, `docs/rook-git.md` | W3 |
| G4 | Git 4 — Stage and unstage by file, hunk and line, and commit with the repository's identity | 8 | M | G3 | area:rook | `src-tauri/src/git/stage.rs`, `src-tauri/src/git/commit.rs` | W4 |
| G5 | Git 5 — Branches and history: list, create, switch, delete with confirmation, and read commits | 8 | M | G2, G3 | area:rook | `src-tauri/src/git/branch.rs`, `src-tauri/src/git/log.rs`, `docs/rook-git.md` | W4 |
| G6 | Git 6 — Fetch, fast-forward pull, push, and force-push with a lease and a confirmation | 8 | M | G2, G3 | area:rook | `src-tauri/src/git/sync.rs` | W4 |
| G7 | Git 7 — Clone dialog: list a host's repositories and clone one into `~/Documents/Projects` | 8 | M | G2, G10, G12 | area:rook, design | `src-tauri/src/git/clone.rs`, `src/lib/git/clone/` | W5 |
| G8 | Git 8 — Discard changes with a copy in the Trash, and stash | 8 | M | G4 | area:rook | `src-tauri/src/git/discard.rs`, `src-tauri/src/git/stash.rs` | W5 |
| G9 | Git 9 — Merge a branch, and resolve or abort conflicts | 8 | M | G5, G8 | area:rook | `src-tauri/src/git/merge.rs` | W6 |
| G10 | Git 10 — Read pull requests and checks from Forgejo (`forgejo-api`) and GitHub (`gh`) | 8 | M | G2 | area:rook, foundation | `src-tauri/src/git/forge/` | W4 |
| G11 | Git 11 — Open and merge pull requests, each merge confirmed against the exact commit | 8 | M | G10, G6 | area:rook | `src-tauri/src/git/forge/` | W5 |
| G12 | Git 12 — Git screen frame with separate host and repository switchers | 8 | M | G2, R4 | area:rook, design | `src/lib/git/frame/` | W4 |
| G13 | Git 13 — Changes view: file list, diff, staging and the commit box | 8 | M | G4, G12 | area:rook, design | `src/lib/git/changes/` | W5 |
| G14 | Git 14 — Branch menu and the fetch, pull and push control | 8 | M | G5, G6, G12 | area:rook, design | `src/lib/git/sync/` | W5 |
| G15 | Git 15 — History view | 8 | S | G5, G12 | area:rook, design | `src/lib/git/history/` | W5 |
| G16 | Git 16 — Amend and undo the last commit, only while it is not pushed | 8 | S | G4, G13 | area:rook, design | `src-tauri/src/git/commit.rs`, `src/lib/git/changes/` | W6 |
| G17 | Git 17 — Discard and stash in the Changes view | 8 | S | G8, G13, G14 | area:rook, design | `src/lib/git/changes/`, `src/lib/git/stash/`, `src/lib/git/sync/SwitchRefused.svelte` | W7 |
| G18 | Git 18 — Merge and conflict view | 8 | M | G9, G14 | area:rook, design | `src/lib/git/merge/`, `src/lib/git/sync/Diverged.svelte` | W7 |
| G19 | Git 19 — Pull request view: list, checks, open and merge | 8 | M | G11, G12 | area:rook, design | `src/lib/git/pulls/` | W6 |
| G20 | Git 20 — Link the Git screen to folder sessions, and keep engines out of it | 8 | S | G12, R10, R11 | area:rook, design | `src/lib/git/session/`, `src/lib/sidebar/` | W9 |
| G21 | Git 21 — Doctor lines for `git`, `gh` and `forgejo-api` | 8 | S | G4, G10, R14 | area:rook, design | `src/lib/doctor/`, `src-tauri/src/doctor/` | W6 |
| G22 | Decision — the design handoff for the Git screens is received and accepted | 8 | S | — | decision, owner-only, design | — | W1 |
| G23 | Git 23 — Restyle the Git screens from the design handoff | 8 | M | R5, G22, G7, G13, G14, G15, G16, G17, G18, G19, G20 | area:rook, design | `src/lib/git/` | W10 |
| G24 | Git 24 — Laptop trial with a real Forgejo repository and a real GitHub repository | 8 | S | G23, G21, R18 | area:rook, owner-only | `docs/rook-git.md` | W11 |

## Safety

- **Nothing is rolled out to any PC until the owner says so.** Work is
  built in the repository, tested against fake HOMEs and fixtures, tried by
  the owner on the laptop (pilot), and rolled out only on the owner's word
  (D2). `~/dotfiles` stays where it is until then (decision 4).
- **login-risk** issues (F1, A4–A10, A16, A17, A19, A20, R13, U2, U3, SH1, SH8): `login-guard
  status` before, `hyprctl configerrors` after, on the laptop only. A10
  changes only the repository's source of login-guard; the installed copy
  is replaced by an owner-run step on the laptop and is never disabled
  during a switch-over or a rollback.
- **The boot and login screens are left alone** (P-D14). A8 deletes the
  boot-branding files from the repo only. It never runs `omarchy plymouth
  set` or `reset`, and never removes a copy or a logo already on a PC.
- **sudo and system installs are owner-only** (decision 5): A13, A16, A17,
  OL1, CU1, M2's real run, S2, S5's ClamAV install, S6, U1's re-run of
  install-zempire (an owner step in its body), U3, D2 and D8 hand the owner exact commands.
  Packages that need no sudo (cargo, npm, pip in a venv) may be installed by
  the builder. WebKitGTK and other system packages for R1 are owner-only.
- **Rook never uses pkexec, sudo or a polkit rule** without a separate
  owner decision (P-D11).
- **The only automatic response is quarantining a confirmed ClamAV
  signature match** (P-D22), from an on-demand (S5) or scheduled (S6) scan.
  Fixed code in S7a does it on the open file descriptor, after rescanning
  those exact bytes. It refuses root-owned, hard-linked and cross-filesystem
  files, never deletes, and every quarantine can be restored without
  overwriting anything. Heuristic, PUA, YARA and unofficial matches,
  restores and every other action wait for the owner. File names never come
  from ClamAV's text output. Engines cannot write the quarantine or the
  released-hash list (R6a). The security AI (S8) has no tools and nothing
  acts on its answer, so text an attacker writes into a file or log cannot
  start, widen, stop or undo a quarantine.
- **A11 never moves, renames or deletes the real `~/dotfiles`**; it reads
  code and logs, or reproduces with a fake HOME or in a VM.
- **The Git screen** (Phase 8) always asks before a force-push, a discard, a
  branch or stash deletion and a merge into the default branch, never
  overwrites ignored files, and never pushes a Forgejo-first repository to
  GitHub. Engines never write a Git directory, hooks folder or Git config. Its tests use temporary
  repositories and stand-ins for `gh` and `forgejo-api`, never a real
  repository or host.
- **Never test by freezing, locking or sending keys to a desktop someone is
  using** (`AGENTS.md`); U4 and SH8 find another way or record the test as
  not done.
- **No private values in new files** (`AGENTS.md`): every pull request runs
  `tests/privacy-check` and adds no finding.
- **Nothing goes to GitHub** until the release gate passes on the export
  and the owner runs promote (decisions 1, 2).

## What is deliberately not built

- The old personal menu plugin (decision 14) and picture wallpapers
  (decision 16).
- Boot or login screen branding (P-D14).
- A fork of Omarchy or edits under `/usr/share/omarchy` (`AGENTS.md`).
- Any API-key path for Claude or Codex, an embedded Agent SDK, or a sign-in
  screen in Rook (P-D6).
- Automatic deletion by the Security Protocol or Storage.
- Uninstalling the apps taken out of the defaults (decision 20).
- In Rook's Git screen: running `promote`, a host sign-in, Git tools for
  engines, and history rewriting (Phase 8's "Not planned" list).
- A custom OS image: no owner decision asks for one now.
- Porting the unmerged custom Tailscale bar plugin, unless Z2 shows that
  Omarchy's own widget lacks something the owner uses (finding 8).

## ⚠️ Still unproven

- That a fake HOME tests apply faithfully enough: proven only on the laptop
  (A16).
- That the 4B model is good enough for OpenCode's tool use on the laptop
  (OL1), and which larger ones are usable there (M3).
- That an image model fits ComfyUI on the laptop's 6 GiB GPU (CU1).
- How `claude -p` usage is counted against the plan, and whether an
  interactive session is better (R15).
- That disktree's scanner crate builds without its UI framework (ST1).
- That WebKitGTK runs cleanly on the laptop's Hyprland and GPU (R1).
- That update smoke checks can run without touching a desktop in use (U4).
- That Foundation-Sec-1.1-8B-Instruct answers fast enough on the laptop's
  CPU to be useful at `num_ctx` 8192. No source states a CPU speed for it;
  OL1 measures it before the model is pinned (P-D21). `num_gpu 0` is
  documented (Ollama's `docs/api.md`), and Ollama's scheduler then uses no
  GPU; OL1 confirms it with `ollama ps` ("100% CPU").
- That `git` and SSH work from Rook as in a terminal, with the owner's agent
  and any prompts; tests cannot show it, only the laptop trial (G24).
- That the Dev PC and the second desktop hold nothing this plan misses (Z2).

## Open threads

For the owner:

1. **The Dev PC (Z2).** Work on a third PC, the Dev PC, has not been pulled
   yet and may hold things this plan misses; the second desktop also has
   uncommitted work. Blocks the completeness of Phase 1.
2. **Design handoffs (D4, D6, G22).** When do the Rook, shell and Git screen
   designs arrive, and in what format? Blocks R5, SH3, SH5, G23 and every Rook
   `design` view that waits for R5.

## Issue map

**Approved by the owner on 2026-12-20: the 91 issues of Phases 0–7, their eight
milestones and the labels.** Phase 8 was added at the owner's request the same
day; its rows are not published yet. This table is generated from the Issue breakdown, which wins if
the two ever differ. "Issue" is filled in the moment each issue is created.

| ID | Title | Milestone | Labels | Blocked by | Wave | Issue |
|---|---|---|---|---|---|---|
| A1 | Apply 1 — Manifest format: one manifest file per module, precedence, file-ownership classes against Omarchy's migrations, and the never-manage list (docs/apply.md) | Phase 1 — Apply and the pilot | area:apply, foundation, size:M | — | W0a | #1 |
| A2 | Apply 2 — `bin/zanmarchy` in bash with `doctor`, the versioned `--json` envelope, and a fake-HOME test harness | Phase 1 — Apply and the pilot | area:apply, foundation, size:M | A1 | W0b | #12 |
| Z1 | Docs — README order of work, going-public rule and maintenance/README.md paths follow owner decisions | Phase 0 — Unified repository | docs, size:S | — | W1 | #2 |
| Z2 | Decision — inventory the Dev PC, the second desktop and the unmerged dotfiles branches for work the repo misses | Phase 0 — Unified repository | decision, owner-only, size:S | — | W1 | #3 |
| F1 | Fix — `bin/apps-sync` refuses a missing or empty list and never removes packages | Phase 1 — Apply and the pilot | area:apply, login-risk, size:S | — | W1 | #4 |
| A3 | Apply 3 — `zanmarchy plan`: preview every file apply would write, with diffs, writing nothing | Phase 1 — Apply and the pilot | area:apply, size:M | A2 | W1 | #20 |
| A4 | Apply 4 — `zanmarchy apply`: back up, write real files atomically, journal hashes and the Omarchy version; a second apply changes nothing | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A3 | W2 | #33 |
| A5 | Apply 5 — `zanmarchy verify` and `zanmarchy rollback`, which never overwrite a later edit and keep login-guard active | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A4 | W3 | #42 |
| A6 | Apply 6 — Profiles laptop/desktop/headless by detected capability | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A2 | W1 | #21 |
| A7 | Apply 7 — Private values move to local includes in `~/.config/zanmarchy` (git identity, monitors, agent hosts, remote-control name) | Phase 1 — Apply and the pilot | area:apply, privacy, login-risk, size:M | A4 | W3 | #43 |
| A8 | Apply 8 — Runtime-written files (the theme) stay outside the checkout; the boot-branding hook, script and logo are removed from the repo with every reference to them (P-D14); each remaining hook is classified (setup-fingerprint reviewed) | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A4 | W4 | #44 |
| A9 | Apply 9 — The stability tools, without boot-branding (P-D14), become an apply module with no sudo (package and keyboard-guard steps become owner commands) and no edit or reload of `hyprland.lua` | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A4 | W3 | #45 |
| A10 | Apply 10 — login-guard guards Zanmarchy-applied files: new repo marker and require pattern, fake-HOME `tests/login-guard`; installed copy replaced by an owner-run step on the laptop | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A4, A11 | W4 | #46 |
| A11 | Apply 11 — Root cause of why moving `~/dotfiles` broke login, from code, logs, a fake HOME or a VM only (docs/login.md) | Phase 1 — Apply and the pilot | area:apply, size:S | — | W1 | #5 |
| A12 | Apply 12 — App manifest (user and system apps, profiles, exclusions), the default-apps mapping and the `bin/` helpers; `zanmarchy apps plan` (read-only) | Phase 1 — Apply and the pilot | area:apply, size:M | A2, F1 | W2 | #22 |
| A13 | Apply 13 — `zanmarchy apps install --profile` replaces `bin/apps-sync`: dev tools included, sudo steps hand the owner a command, Hyprland, SDDM and uwsm installs get the login checks, nothing uninstalled | Phase 1 — Apply and the pilot | area:apply, owner-only, size:M | A12, A4 | W3 | #47 |
| A14 | Apply 14 — Agents module: one global AGENTS.md (with a correct description of `forgejo-api`), the shared skills for every agent, and the headless replacement for `agents/install-claude-sessions.sh` | Phase 1 — Apply and the pilot | area:apply, size:M | A4 | W4 | #48 |
| A19 | Apply 19 — Move `config/hypr` content, the Super+Space block and the MEGAsync rule behind one marked `require("hypr.zanmarchy.init")` line; create `monitors.lua` once if missing | Phase 1 — Apply and the pilot | area:apply, login-risk, size:M | A4, A12 | W4 | #49 |
| A20 | Apply 20 — `zanmarchy edit --json <path>` and `zanmarchy undo <id>`, so the journal keeps one writer | Phase 1 — Apply and the pilot | area:apply, login-risk, size:S | A5 | W4 | #55 |
| A15 | Apply 15 — Review the 37 launchers; account-linked URLs move to local files | Phase 1 — Apply and the pilot | area:apply, privacy, size:S | A7 | W4 | #56 |
| A16 | Apply 16 — Pilot step 1 on the laptop: config and apply chain (plan, owner-run apply, verify, rollback rehearsal, login checks) | Phase 1 — Apply and the pilot | area:apply, owner-only, login-risk, size:S | A5, A6, A7, A8, A9, A10, A19 | W5 | #57 |
| A17 | Apply 17 — Pilot step 2 on the laptop: app installs and the agents module | Phase 1 — Apply and the pilot | area:apply, owner-only, login-risk, size:S | A16, A13, A14 | W6 | #66 |
| A18 | Apply 18 — Rename the idle plugin's id off its personal prefix, after the pilot | Phase 1 — Apply and the pilot | area:shell, size:S | A16 | W6 | #67 |
| D2 | Decision — when to roll Zanmarchy out to the other PCs and retire `~/dotfiles` | Phase 1 — Apply and the pilot | decision, owner-only, size:S | A17 | W7 | #79 |
| D4 | Decision — the Rook design handoff from ChatGPT (tokens, components, screens) is received and accepted | Phase 2 — Rook core | decision, owner-only, design, size:S | — | W1 | #6 |
| R1 | Rook 1 — Tauri 2 scaffold in `rook/app/`: rust-toolchain.toml ≥ 1.97 (checked against Tauri's MSRV), pinned Node and package manager, `rook/verify` (cargo fmt --check, clippy, cargo test, svelte-check, vitest), a first passing test, docs/LOCAL-DEV.md | Phase 2 — Rook core | area:rook, foundation, size:M | — | W1 | #7 |
| R2 | Rook 2 — Runtime: the one contract with Ollama and ComfyUI (status, a "loopback and not a cloud model" check, one model loaded at a time), OpenCode as a child process, and detection of a running omarchy-models model (docs/rook-runtime.md) | Phase 2 — Rook core | area:rook, foundation, size:M | R1 | W2 | #13 |
| R3 | Rook 3 — Conversation store (SQLite) with folder binding, migrations and tests | Phase 2 — Rook core | area:rook, foundation, size:M | R1 | W2 | #14 |
| R4 | Rook 4 — Unstyled app shell: sidebar, breadcrumb, composer, status line, section navigation | Phase 2 — Rook core | area:rook, foundation, size:M | R1 | W2 | #15 |
| R5 | Rook 5 — Design tokens and components from the handoff applied to the shell | Phase 2 — Rook core | area:rook, design, size:M | R4, D4 | W3 | #23 |
| R6a | Rook 6a — Engine-adapter trait and secret-path deny list; gate tested against a fake engine: no session reads the Forgejo token through the read or shell tool | Phase 2 — Rook core | area:rook, foundation, size:M | R2, R3 | W3 | #24 |
| R6b | Rook 6b — OS read sandbox for engines (bubblewrap or landlock, chosen with a reason): each engine sees only its own credential file; codex's inner sandbox still starts | Phase 2 — Rook core | area:rook, foundation, size:M | R6a | W4 | #34 |
| R7 | Rook 7 — OpenCode server backend with Ollama as its provider, at the context length OL1 recorded: pinned install, supervision, per-launch password, permissions set to ask, mock-tested; real token gate | Phase 2 — Rook core | area:rook, foundation, size:M | R2, R6a, A12, OL1 | W4 | #35 |
| R8 | Rook 8 — Single instance and `rook --ask <text>`: a second call reaches the running Rook (tested) | Phase 2 — Rook core | area:rook, foundation, size:S | R1 | W2 | #16 |
| OL1 | Rook 0 — Owner starts Ollama and pulls the 4B chat model (`qwen3.5:4b-q4_K_M`); sets `OLLAMA_NO_CLOUD=1` and the context length in the unit's override; done when it answers and makes one tool call through OpenCode at that context (64k, or the largest that leaves the laptop usable, at least 16k), with memory and tokens/s recorded; also imports the security AI's model (P-D21) and records its CPU-only speed and memory before it is pinned | Phase 2 — Rook core | area:rook, owner-only, size:S | — | W1 | #8 |
| R9a | Rook 9a — Chat backend over OpenCode: streaming, stop, retry, model attribution, tested headless | Phase 2 — Rook core | area:rook, size:M | R7, OL1 | W5 | #50 |
| R9b | Rook 9b — Chat view on the unstyled shell | Phase 2 — Rook core | area:rook, size:M | R9a, R4 | W6 | #58 |
| R19 | Rook 19 — Restyle every view built on the unstyled shell: chat, sidebar and folder picker, approvals, composer and model picker | Phase 2 — Rook core | area:rook, design, size:M | R5, R9b, R10, R11, R12 | W8 | #80 |
| R20 | Rook 20 — Auto routing by rules across the local, Claude and Codex engines; Auto never picks a cloud engine by itself | Phase 2 — Rook core | area:rook, design, size:M | R16, R17 | W9 | #89 |
| R10 | Rook 10 — Folder sessions: Home and `~/Documents/Projects/<name>`, new-session picker, relink a missing folder | Phase 2 — Rook core | area:rook, design, size:M | R9b, R3 | W7 | #68 |
| R11 | Rook 11 — Approvals: permission modes mapped onto OpenCode, approval card defaulting to Review changes, confinement test, login checks for login-risk paths | Phase 2 — Rook core | area:rook, design, size:M | R9a, R4 | W6 | #59 |
| R12 | Rook 12 — Model picker, with Pin for this chat | Phase 2 — Rook core | area:rook, design, size:M | R9a, R4 | W6 | #60 |
| R13 | Rook 13 — Config changes from chat through `zanmarchy edit` and `undo`, with login checks on login-risk paths | Phase 2 — Rook core | area:rook, design, login-risk, size:M | R11, A20 | W7 | #69 |
| R14 | Rook 14 — Doctor view: each missing backend (Ollama, OpenCode, ComfyUI, claude, codex, ClamAV) and what to do | Phase 2 — Rook core | area:rook, design, size:S | R7, R5 | W5 | #51 |
| R15 | Rook 15 — Spike: `claude -p` versus an interactive session, and how usage is counted; a written finding | Phase 2 — Rook core | area:rook, size:S | R2 | W3 | #25 |
| R16 | Rook 16 — Claude adapter: the owner's signed-in `claude` CLI, cleaned environment, Bash always ask; usage from `omarchy-agent-usage-claude` behind one parser with a fixture test, or "usage unavailable"; real token gate | Phase 2 — Rook core | area:rook, size:M | R15, R11, R12 | W7 | #70 |
| R17 | Rook 17 — Codex adapter: the owner's signed-in `codex app-server` over stdio inside the R6b sandbox, tested to start signed in; usage through R16's parser; real token gate | Phase 2 — Rook core | area:rook, size:M | R11, R12, R6b, R16 | W8 | #81 |
| R18 | Rook 18 — Installing Rook: build on each PC or a prebuilt Forgejo release, decided with a reason; apply installs a real binary and desktop entry | Phase 2 — Rook core | area:rook, area:apply, size:M | R1, A4 | W3 | #52 |
| S1 | Security 1 — Security Protocol inventory, data model and placement: layers 1–3 are CLI/daemon in `rook/security/`, Rook only displays (docs/security/PROTOCOL.md) | Phase 3 — Security Protocol | area:security, foundation, size:M | — | W1 | #9 |
| S2 | Security 2 — Owner-run `install-zempire` stays separate from apply and asks, after showing the diff, before replacing allowed_signers (root-owned 0644); machine files install 0640, root with the owner's group; the root unit writes the redacted copy (`ReadWritePaths=`, chgrp/chmod 0640) | Phase 3 — Security Protocol | area:security, owner-only, size:M | S1, S3 | W3 | #26 |
| S3 | Security 3 — Machine file and allowed_signers move to `~/.config/zanmarchy/security/` (refused as root), never the checkout; Wall opt-in | Phase 3 — Security Protocol | area:security, privacy, size:S | S1 | W2 | #17 |
| S4 | Security 4 — Baseline audit in Rook: the redacted copy, or the user-level audit with root-only checks marked skipped | Phase 3 — Security Protocol | area:security, design, size:M | S1, S2, R5 | W4 | #36 |
| S5 | Security 5 — ClamAV on-demand scan of a chosen folder (owner installs clamav and runs freshclam): lists the files itself and reads ClamAV's output only for exact paths it passed; never `--move` or `--remove`, signature age shown | Phase 3 — Security Protocol | area:security, owner-only, size:M | S1 | W2 | #18 |
| S6 | Security 6 — Scheduled quick and full scans as user units, which pass confirmed signature matches to S7a's quarantine; freshclam and clamd activation are owner-run | Phase 3 — Security Protocol | area:security, owner-only, size:M | S5, S7a | W4 | #27 |
| S7a | Security 7a — Quarantine and restore core in `respond/`: automatic for a confirmed ClamAV signature match (P-D22), done on file descriptors, never deletes; restore never overwrites | Phase 3 — Security Protocol | area:security, size:M | S5 | W3 | #135 |
| S7b | Security 7b — Quarantine view in Rook: findings and quarantined files, with approval before each quarantine or restore through S7a | Phase 3 — Security Protocol | area:security, design, size:M | S7a, R5 | W5 | #37 |
| S8 | Security 8 — Security AI: Foundation-Sec-1.1-8B-Instruct through Ollama on the CPU, loaded only when there is something to read and unloaded after (P-D21); calls Ollama directly with no tools, refuses a non-loopback endpoint or a cloud model (R2's check), treats file and log text as untrusted, only recommends | Phase 3 — Security Protocol | area:security, size:M | S5, R2, OL1 | W3 | #28 |
| S9 | Security 9 — Wall view in Rook: signatures checked only against the root-owned installed allowed_signers; off until enrolled | Phase 3 — Security Protocol | area:security, design, size:M | S4, S2 | W6 | #53 |
| S10 | Security 10 — Evaluate PRX-SD as a second engine on disposable files | Phase 3 — Security Protocol | area:security, size:S | S5 | W3 | #29 |
| M1 | Models 1 — Model manifest and lockfile for Ollama and ComfyUI; `zanmarchy models install --all --dry-run`, `status` and `verify` on fixtures, showing what fits this machine; no cloud models accepted | Phase 4 — Models, Apps, Storage, Media | area:rook, foundation, size:M | A2 | W1 | #30 |
| M2 | Models 2 — The real install queue: one pull at a time, resume, skip verified models; the owner starts it | Phase 4 — Models, Apps, Storage, Media | area:rook, owner-only, size:M | M1 | W2 | #38 |
| M3 | Models 3 — Benchmarks and weak-hardware settings (context length, flash attention, q8_0 KV cache) recorded for the laptop | Phase 4 — Models, Apps, Storage, Media | area:rook, size:M | M2, R9a | W6 | #61 |
| M4 | Models 4 — Models view in Rook, reading `zanmarchy models status --json` | Phase 4 — Models, Apps, Storage, Media | area:rook, design, size:M | M1, R5 | W4 | #39 |
| AP1 | Apps 1 — Apps view in Rook, reading `zanmarchy apps plan --json` | Phase 4 — Models, Apps, Storage, Media | area:rook, design, size:M | A12, R5 | W4 | #40 |
| ST1 | Storage 1 — Storage scanner reusing disktree's MIT scanner with attribution; Zanmarchy data classes as locked kinds | Phase 4 — Models, Apps, Storage, Media | area:rook, foundation, size:M | R1 | W2 | #19 |
| ST2 | Storage 2 — Treemap, marking, review list, move to Trash; permanent delete asks separately | Phase 4 — Models, Apps, Storage, Media | area:rook, design, size:M | ST1, R5 | W4 | #41 |
| ST3 | Storage 3 — Caps on Zanmarchy-owned reports, logs and recovery copies | Phase 4 — Models, Apps, Storage, Media | area:rook, size:S | ST1 | W3 | #31 |
| CU1 | Media 0 — Owner installs ComfyUI in a venv, loopback only, and downloads its own test model; done when one image is created and one edited on the laptop, with memory use recorded for both | Phase 4 — Models, Apps, Storage, Media | area:rook, owner-only, size:S | R2 | W3 | #32 |
| MD1 | Media 1 — Create an image through ComfyUI with an audited workflow template, using a model CU1 showed to fit | Phase 4 — Models, Apps, Storage, Media | area:rook, size:M | R9a, M2, CU1 | W6 | #62 |
| MD2 | Media 2 — Edit the last image, with lineage (model, seed, source) | Phase 4 — Models, Apps, Storage, Media | area:rook, design, size:M | MD1, R5 | W7 | #71 |
| MD3 | Media 3 — Animate an image into a short video, once a model fits the hardware or a stronger PC is ready | Phase 4 — Models, Apps, Storage, Media | area:rook, design, deferred, size:M | MD2 | deferred | #82 |
| U1 | Updates 1 — `zanmarchy update`: one entry point for the reminder click (live after the owner re-runs install-zempire), Rook and the CLI; reads the update-safety-check verdict first; one `omarchy update` under a lock | Phase 5 — Safe updates | area:updates, foundation, size:M | A5, R1 | W4 | #63 |
| U2 | Updates 2 — Post-update hook re-applies defaults; the journal's Omarchy version tells a migration from a user edit; conflicts staged | Phase 5 — Safe updates | area:updates, login-risk, size:M | U1 | W5 | #72 |
| U3 | Updates 3 — Find and rehearse rollback of the snapshot `omarchy-update` already takes; write the rollback path | Phase 5 — Safe updates | area:updates, owner-only, login-risk, size:M | U1 | W5 | #73 |
| U4 | Updates 4 — Post-update smoke checks that never lock or send keys to a desktop in use | Phase 5 — Safe updates | area:updates, size:M | U2 | W6 | #83 |
| U5 | Updates 5 — Updates view in Rook | Phase 5 — Safe updates | area:updates, design, size:M | U1, R5 | W5 | #74 |
| U6 | Updates 6 — The unlock freeze: reproduce in a VM or a spare session (never the desktop in use), report upstream, keep the watchdog until fixed | Phase 5 — Safe updates | area:updates, size:S | — | W1 | #10 |
| D6 | Decision — the shell design handoff (menu and taskbar) is received and accepted | Phase 6 — Shell | decision, owner-only, design, size:S | — | W1 | #11 |
| SH1 | Shell 1 — QML plugin scaffold under `config/omarchy/plugins/` with manifest, `omarchy-plugin-validate`, a JS model test, installed by apply | Phase 6 — Shell | area:shell, foundation, login-risk, size:M | A4 | W3 | #54 |
| SH2 | Shell 2 — Taskbar model: pinned, running and minimized windows, origin workspace remembered, unit-tested | Phase 6 — Shell | area:shell, size:M | SH1 | W4 | #64 |
| SH3 | Shell 3 — Taskbar bar widget next to the workspaces: icons only, minimized dimmed, click restores | Phase 6 — Shell | area:shell, design, size:M | SH2, D6 | W5 | #75 |
| SH4 | Shell 4 — Taskbar context menu, drag to reorder pins, overflow menu | Phase 6 — Shell | area:shell, design, size:M | SH3 | W7 | #84 |
| SH5 | Shell 5 — Menu idle layout (start menu) built from Omarchy's menu definition files | Phase 6 — Shell | area:shell, design, size:M | SH1, D6 | W4 | #65 |
| SH6 | Shell 6 — Palette search: apps, settings and menu actions, calculator, ranking rules | Phase 6 — Shell | area:shell, design, size:M | SH5 | W5 | #76 |
| SH7 | Shell 7 — File search, web search row and Ask Rook row | Phase 6 — Shell | area:shell, design, size:M | SH6, R8 | W7 | #85 |
| SH8 | Shell 8 — Super+Space opens the new menu and keeps the emergency-launcher fallback | Phase 6 — Shell | area:shell, login-risk, size:S | SH6, A9 | W6 | #86 |
| P1 | Public 1 — Clear every privacy-check finding still left after A7, A8 and A14 | Phase 7 — Going public | privacy, foundation, size:M | A7, A8, A14, A15 | W5 | #77 |
| P2 | Public 2 — Release gate for an export tree and its single commit: content, filenames, image metadata, symlinks, no git-ignored machine files; synthetic violations | Phase 7 — Going public | privacy, size:M | P1 | W6 | #87 |
| P3 | Public 3 — Fresh-history export: one new commit from `main`'s tree, checked by the release gate | Phase 7 — Going public | privacy, size:S | P2 | W7 | #90 |
| P4 | Public 4 — Clean-user test: empty HOME, no private overlay, apply and verify | Phase 7 — Going public | privacy, size:M | P1, A16 | W6 | #88 |
| P5 | Public 5 — Licences and attribution (disktree, Omarchy-derived code, fonts, icons) | Phase 7 — Going public | privacy, size:S | ST1, SH2 | W5 | #78 |
| D8 | Decision — the owner creates the GitHub repository and runs promote on the export | Phase 7 — Going public | decision, owner-only, size:S | P3, P4, P5 | W8 | #91 |
| G1 | Git 1 — Run the installed `git` safely: fixed arguments, one operation per repository, one-use confirmations | Phase 8 — Git in Rook | area:rook, foundation, size:M | R1 | W2 | #96 |
| G2 | Git 2 — Find the repositories, sort them by host, and enforce the Forgejo-first push rule | Phase 8 — Git in Rook | area:rook, foundation, size:M | G1 | W3 | #97 |
| G3 | Git 3 — Read changed files and diffs, staged and unstaged | Phase 8 — Git in Rook | area:rook, foundation, size:M | G1 | W3 | #98 |
| G4 | Git 4 — Stage and unstage by file, hunk and line, and commit with the repository's identity | Phase 8 — Git in Rook | area:rook, size:M | G3 | W4 | #99 |
| G5 | Git 5 — Branches and history: list, create, switch, delete with confirmation, and read commits | Phase 8 — Git in Rook | area:rook, size:M | G2, G3 | W4 | #100 |
| G6 | Git 6 — Fetch, fast-forward pull, push, and force-push with a lease and a confirmation | Phase 8 — Git in Rook | area:rook, size:M | G2, G3 | W4 | #101 |
| G7 | Git 7 — Clone dialog: list a host's repositories and clone one into `~/Documents/Projects` | Phase 8 — Git in Rook | area:rook, design, size:M | G2, G10, G12 | W5 | #104 |
| G8 | Git 8 — Discard changes with a copy in the Trash, and stash | Phase 8 — Git in Rook | area:rook, size:M | G4 | W5 | #105 |
| G9 | Git 9 — Merge a branch, and resolve or abort conflicts | Phase 8 — Git in Rook | area:rook, size:M | G5, G8 | W6 | #110 |
| G10 | Git 10 — Read pull requests and checks from Forgejo (`forgejo-api`) and GitHub (`gh`) | Phase 8 — Git in Rook | area:rook, foundation, size:M | G2 | W4 | #102 |
| G11 | Git 11 — Open and merge pull requests, each merge confirmed against the exact commit | Phase 8 — Git in Rook | area:rook, size:M | G10, G6 | W5 | #106 |
| G12 | Git 12 — Git screen frame with separate host and repository switchers | Phase 8 — Git in Rook | area:rook, design, size:M | G2, R4 | W4 | #103 |
| G13 | Git 13 — Changes view: file list, diff, staging and the commit box | Phase 8 — Git in Rook | area:rook, design, size:M | G4, G12 | W5 | #107 |
| G14 | Git 14 — Branch menu and the fetch, pull and push control | Phase 8 — Git in Rook | area:rook, design, size:M | G5, G6, G12 | W5 | #108 |
| G15 | Git 15 — History view | Phase 8 — Git in Rook | area:rook, design, size:S | G5, G12 | W5 | #109 |
| G16 | Git 16 — Amend and undo the last commit, only while it is not pushed | Phase 8 — Git in Rook | area:rook, design, size:S | G4, G13 | W6 | #111 |
| G17 | Git 17 — Discard and stash in the Changes view | Phase 8 — Git in Rook | area:rook, design, size:S | G8, G13, G14 | W7 | #112 |
| G18 | Git 18 — Merge and conflict view | Phase 8 — Git in Rook | area:rook, design, size:M | G9, G14 | W7 | #115 |
| G19 | Git 19 — Pull request view: list, checks, open and merge | Phase 8 — Git in Rook | area:rook, design, size:M | G11, G12 | W6 | #113 |
| G20 | Git 20 — Link the Git screen to folder sessions, and keep engines out of it | Phase 8 — Git in Rook | area:rook, design, size:S | G12, R10, R11 | W9 | #116 |
| G21 | Git 21 — Doctor lines for `git`, `gh` and `forgejo-api` | Phase 8 — Git in Rook | area:rook, design, size:S | G4, G10, R14 | W6 | #114 |
| G22 | Decision — the design handoff for the Git screens is received and accepted | Phase 8 — Git in Rook | decision, owner-only, design, size:S | — | W1 | #95 |
| G23 | Git 23 — Restyle the Git screens from the design handoff | Phase 8 — Git in Rook | area:rook, design, size:M | R5, G22, G7, G13, G14, G15, G16, G17, G18, G19, G20 | W10 | #117 |
| G24 | Git 24 — Laptop trial with a real Forgejo repository and a real GitHub repository | Phase 8 — Git in Rook | area:rook, owner-only, size:S | G23, G21, R18 | W11 | #118 |

## Iteration log

- **2026-12-21, review of PR #134** — Zan decided that scheduled scans (S6)
  also quarantine confirmed signature matches on their own, and that
  `Heuristics.*` and `PUA.*` matches only raise an alert. The review's fixes:
  - S7 is split into S7a, the `respond/` core blocked only by S5 (new issue
    #135), and S7b, the view (#37). S6 is now blocked by S7a.
  - "Confirmed" became an allowlist of official signatures.
  - S5 never takes a path from ClamAV's text output.
  - S7a works on file descriptors and refuses hard links and other
    filesystems, so it never deletes.
  - Restore never overwrites or follows a link.
  - Engines cannot write the quarantine or the released-hash list (R6a).
  - The AI's answers have their own folder.
  - The model's memory counts the KV cache at `num_ctx` 8192.
  - M2's follow-up ships a Modelfile that pins the CPU.
  116 issues.
- **2026-12-21, security AI model and automatic quarantine** — From the
  owner's laptop planning session, to confirm in review: the security AI
  uses Foundation-Sec-1.1-8B-Instruct on the CPU, loaded only when needed
  (P-D21), and a confirmed ClamAV match is quarantined without asking
  (P-D22). The model is not in `models/manifest.json` or `lock.json` yet.
  That follow-up, for M2 (#38), waits for OL1's CPU test and ships the
  Modelfile with it.
- **2026-12-21, Hyprland settings location** — The owner chose option A
  (P-D20): shared Hyprland settings live in `~/.config/hypr/zanmarchy/`, so the
  marked line is `require("hypr.zanmarchy.init")` (P-D8, A19) and nothing is
  installed in `~/.config/zanmarchy`.
- **2026-12-20, Git phase published** — The owner approved filing the 24 Git
  issues (#95 to #118) and merging this plan into `main`.
- **2026-12-20, Phase 8 review** — A fresh reviewer found the Git phase not
  ready, and the owner answered its questions (P-D17, P-D18). Engines can no
  longer write a repository's Git side, and the engine sandbox now covers the
  keyring, because `gh` keeps its token there (R6a, R6b; same titles and
  blockers). Ignored files are protected from switching, pulling and merging,
  and all push addresses are checked. The clone dialog moved into G7, and G16
  is now amend and undo of an unpushed commit. Still 24 issues.
- **2026-12-20, Git in Rook** — The owner asked for a GitHub Desktop-style
  screen in Rook with separate host and repository switchers. Phase 8 adds it
  as 24 issues (P-D15, P-D16). The 91 published issues are unchanged. The council
  has not reviewed this phase.
- **2026-12-20, issues published** — All 91 issues are on the tracker as #1 to
  #91, with their milestones, labels and blocking links. The Issue map holds
  each number. Phases have a milestone and no epic issue, because the approved
  list has none.
- **2026-12-20, breakdown approved** — The owner approved filing all 91 issues,
  the eight milestones and the labels. That includes Z1, the README rewrite.
  Issue numbers are recorded in the Issue map as each issue is created.
- **2026-12-20, pre-publish** — The owner dropped the boot-branding hook, so
  Zanmarchy leaves the boot and login screens alone (P-D14). A8 now deletes
  its files from the repo and moves from W3 to W4, because it shares
  `maintenance/` with A9. That frees SH1 to start in W3, so SH2–SH8 and P5
  move one or two waves earlier. No blocker changed. The Issue map is filled
  in for the owner to read; the breakdown is not approved yet.
- **2026-12-20, close-out** — The council released pp.2, and its last fixes
  are applied. Cloud models served through the local Ollama are now refused,
  and the laptop tests state the context length and cover image editing.
- **2026-12-20, post-pass pp.2** — The owner reversed the pp.1 runtime choice
  and went back to Ollama and ComfyUI, because omarchy-models offers only one
  text model for the laptop and it needs 22 GiB of memory. Local video is
  deferred (MD3). The laptop's fit is now tested before Rook is built on it
  (OL1, CU1), and Auto routing became its own issue (R20). The plan has 91
  issues.
- **2026-12-20, post-pass pp.1 (owner chose omarchy-models)** — The owner
  chose omarchy-models as the whole local AI runtime, so Ollama and ComfyUI
  are gone from the plan, CU1 is deleted, and chat, the security AI and media
  all use its loopback endpoint (P-D13). The council's other items widened
  R19, tightened the usage and allowed_signers handling, and added a
  loopback-only endpoint row to the data map. 88 issues.
- **2026-12-20, reviewer pass** — A verifier and a fresh issue reviewer
  found six wrong claims and three issues that could not start. The plan
  now recommends wrapping Omarchy's own model and agent-usage tools
  (P-D13, finding 17), splits R6 into R6a and R6b, fixes the order of S2
  and S3, the redacted-copy writer and several blockers and labels. 89
  issues.
- **2026-12-20, bug hunter pass** — Twelve findings from a bug-hunter pass
  over the imported code were folded into the plan (finding 16): a new fix
  issue F1 stops `apps-sync` from mass-uninstalling, and A8, A9, A10, A12,
  A14, A19, S2, S3 and U1 were rewritten. Two suspected findings are marked
  "to confirm". 88 issues.
- **2026-12-20, wave 1 close** — The council released 1.5 and the owner
  approved it. The chat view now builds on the unstyled shell with a
  separate restyle issue (R19), and approvals and the model picker wait for
  the unstyled shell they draw on.
- **2026-12-20, iteration 1.5** — The chat issue is split into a headless
  backend (R9a) and a view (R9b), so the safety tests and the adapters no
  longer wait for the design handoff. Each engine's sandbox now exposes only
  that engine's own credentials, and codex is tested to start signed in
  inside it.
- **2026-12-20, iteration 1.4** — The cloud-engine gate now runs in every
  session type, and an engine that fails it is refused or run inside an
  OS-level read sandbox, which is the plan for codex. The chat path also
  waits for the design tokens (R5), A20 is login-risk, and the include rules
  and the redacted audit mode are made consistent.
- **2026-12-20, iteration 1.3** — Council items from 1.2: the deny list
  now holds for shell tools with one token gate per engine; `config/hypr`
  moves behind one `require` line (A19); the journal has one writer
  (A20); machine file and redacted audit path fixed; section views wait for
  R5; registration-point exception; Ollama install (OL1); single instance;
  residency through Ollama. 85 issues.
- **2026-12-20, iteration 1.2** — Applied the owner's answers: one plan,
  bash CLI, OpenCode over Ollama, the owner's signed-in `claude` and `codex`
  CLIs with no API keys, W0 is apply only, the shell in parallel, the laptop
  as pilot, ClamAV first, fresh history for going public. Applied the
  council's 20 items: a secret-path deny list and engine adapters, an
  OpenCode foundation, a Rook runtime section, file ownership against
  Omarchy migrations, the security privilege path, a data and privilege
  map, a JSON contract and an entry point, wider login-risk labels, three
  parallel tracks with file-disjoint waves and a Touches column, splits and
  blocker fixes. Grew from 71 to 82 issues; removed seven decision issues
  the owner answered.
- **2026-12-20, iteration 1.1** — First draft: the roadmap as the owner saw
  it, the repository, the empty tracker, Omarchy 4.6.1 and outside research
  on Claude, Codex, disktree, Ollama, PRX-SD and Tauri.

## Provenance

- Repository `main` at `cdd7753`: `README.md`, `AGENTS.md`, module READMEs,
  `docs/desktop.md`, `maintenance/install`, `maintenance/hypr/super-space.lua`,
  `config/hypr/hyprland.lua`, `rook/security/` (installer, audit, units),
  `tests/privacy-check`.
- Installed Omarchy 4.6.1 in `/usr/share/omarchy`: plugins README, dock
  model, bindings, `omarchy-update`, `migrations/`.
- This repository's Forgejo tracker, read 2026-12-20.
- Private, not in the repository: the earlier brief and owner decisions
  1–23, a migration map, an app inventory, the Rook and shell design
  prompts.
- The owner's answers of 2026-12-20, and the URLs in findings 10–15.

## Council record

- **Option:** Plan. **Length:** long. **Iterations per wave:** 5 (the
  owner's override of 10).
- **Experts:** Product strategist; Systems architect; Data and security
  (in the seat usually held by a database expert, since this is a local
  desktop with no database); Delivery planner; House rules.

| Iteration | Commit | Votes (pass / revise / block) | Scores | Items raised |
|---|---|---|---|---|
| 1.1 | ddf0da3 | 0 / 4 / 1 | 7, 6, 5, 6, 6 | 20 |
| 1.2 | 6568481 | 2 / 3 / 0 | 8, 8, 8, 7, 8 | 18 (20 of 20 from 1.1 done) |
| 1.3 | 1e185ea | 4 / 1 / 0 | 9, 9, 9, 9, 8 | 6 (19 of 19 from 1.2 done) |
| 1.4 | d51d8a7 | 4 / 1 / 0 | 9, 8, 9, 9, 8 | 3 (7 of 7 from 1.3 done) |
| 1.5 | 53ba35b | 5 / 0 / 0 | 9, 10, 8, 9, 9 | 0 (4 of 4 from 1.4 done) |
| post-pass | bafd8c3 | 2 / 3 / 0 | 8, 9, 7, 8, 8 | 10 |
| pp.1 | f14412a | 3 / 2 / 0 | 9, 9, 9, 7, 8 | 11 (10 of 10 from post-pass done) |
| pp.2 | b62d009 | 4 / 1 / 0 | 9, 9, 9, 9, 8 | 5 (11 of 11 from pp.1 done) |

- **Waves:** w1: released at 1.5, owner approved.
- **Current:** Phases 0–7 were released after pp.2 and are published. Phase 8
  came later; one fresh reviewer read it, not the council. **Next:** publishing
  Phase 8.

## Build ledger

| Wave | Issue | Path | Length | Model | Result | PR @ sha | Council | Merged |
|---|---|---|---|---|---|---|---|---|
