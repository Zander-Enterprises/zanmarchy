# Rules for every AI agent on Zan's machines

Claude Code, Codex and Qwen Code all read this file. It lives in the Zanmarchy
repository at `agents/AGENTS.md`; edit it there, and `zanmarchy apply` installs it.

## Where code lives: Forgejo first, then GitHub

- **Forgejo on the server PC (`@@server_name@@`) is the source of truth.** GitHub is
  downstream of it.
- Development happens on the server PC. On another PC, work in a clone whose
  `origin` is Forgejo:
  `ssh://git@@@server_address@@:2222/<owner>/<repo>.git`
  (`@@github_user@@/<repo>` on GitHub is `@@forgejo_user@@/<repo>` on Forgejo; organizations
  keep their names). It needs Tailscale.
- **Flow:** commit -> push to `origin` (Forgejo) -> promote to GitHub from the server:
  `ssh -t @@server_user@@@@@server_name@@ '~/apps/promote/promote <repo>'`
- **Never push straight to GitHub.** In a correct clone `github` is a read-only
  remote. Check `git remote -v` before pushing; if `origin` pushes to GitHub,
  stop and say so. To convert a PC's clones: `bash <(ssh @@server_user@@@@@server_name@@ cat apps/promote/use-forgejo)`
- `promote` asks before it pushes because that can start deploys. Let Zan answer
  it unless they told you to promote.
- **Forgejo API (PRs: open, review, merge, close):** use `forgejo-api METHOD PATH`
  (body on stdin with a trailing `-`), e.g.
  `forgejo-api GET "repos/<owner>/<repo>/pulls?state=open"`. It tunnels over SSH
  to the server, so the hub password gate is not in the way. The token is in
  `~/.config/forgejo/token` (repository and issue scopes only); never print it.
  Merge PRs on Forgejo (`POST .../pulls/<n>/merge` with `{"Do":"squash"}`), never
  by squashing locally and pushing main. One PR per piece of work: push fixes to
  the same branch instead of opening a new PR.
- Never force-push to get past a difference between Forgejo and GitHub. `promote`
  prints the commands that bring GitHub's commits in first.
- Commit as `@@git_name@@ <@@git_email@@>`.
  Never put a Gmail or other personal address in a commit; `promote` refuses it.

## Home folders

- Always create and clone repositories in `~/Documents/Projects/<name>`.
  Keep the existing login-critical dotfiles checkout where it is.
- Keep tools in `~/Tools/<tool>`, user-facing app files in
  `~/Documents/<app>`, and games, Steam libraries and mods in `~/Games`.
  Use hidden configuration and data directories for internal files.
  Never create another visible app folder at the top of the home directory.

## Downloads

- Save requested downloads in `~/Downloads` and link directly to that copy.

## Never break a login

- `~/dotfiles` must stay at `~/dotfiles`. `~/.config/hypr` and others are links
  into it, and Hyprland crashes at login if they lead nowhere. Never move, rename
  or delete it, and never put it in a synced or shared folder (Documents,
  Downloads, MEGA, Syncthing, Taildrive).
- Before a change to Hyprland, SDDM, uwsm, the graphics driver, the kernel or
  PAM: run `login-guard status`, and after it check `hyprctl configerrors`.
- Never turn off, remove or edit the installed copy of `login-guard`.
- Ask before restarting, logging out or ending the session.
