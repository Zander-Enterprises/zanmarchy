# agents

One short global `AGENTS.md` and the shared skills, installed for every coding agent on the
device (Claude Code, Codex, Qwen Code, OpenCode). Skills load only when used.

`AGENTS.md` is a template: `zanmarchy apply` fills it from `~/.config/zanmarchy/values`, one
`name=value` line each. It needs `server_name`, `server_address`, `server_user`, `forgejo_user`,
`github_user`, `git_name` and `git_email`. If one is missing, apply installs none of the rules
files and names what it lacks.

Use [the blank values template](../profiles/examples/values) as a guide.
Keep real values outside the checkout. Git's optional identity is separate,
in `~/.config/zanmarchy/gitconfig`. `zanmarchy doctor` compares the global rules
with what each agent actually loads, using hashes.

## Shared skills

Skills have a separate rollout so a configuration-only pilot can run offline
with an uninitialized submodule. Use `zanmarchy plan --only skills` to preview
paths, modes and decisions. This seed-only preview omits file contents.
Review the pinned source in the checkout before using
`zanmarchy apply --only skills` to seed missing directories. Both
require the recorded `agents/zans-skills` commit locally and a clean tracked
tree. Neither command downloads code or runs the submodule installer.

Each directory with a `SKILL.md` is copied by name with its tracked support
files. Claude uses `~/.claude/skills`, Codex and OpenCode share `~/.agents/skills`,
and Qwen uses `~/.qwen/skills`. A missing pin, duplicate name, unsafe file
or link in the source stops the run. Existing directories are kept whole.
Private overrides do not replace pinned files. Helpers are written before
SKILL.md so an interrupted run cannot advertise a partial installation.
Roll back an interrupted run before retrying. `zanmarchy rollback` can undo the
latest run and keeps subsequently edited files.

## Headless and desktop services

`zanmarchy plan --profile headless` previews a server setup. Full apply
installs the session keeper and the Claude supervisor, service and timer
definitions on every profile. The Forgejo API helper is seeded once. The
HTTPS server URL and token remain local. Credentials, agent settings, running
daemons, lingering and service activation are outside apply.

An owner who wants persistent sessions can review the units and arrange
activation at a future login after checking Claude supports `daemon run`.
Starting the supervisor while a daemon runs can interrupt open sessions.
The optional Remote Control unit stays out of apply. Its display name defaults
to the hostname and can be set in `~/.config/zanmarchy/remote-control`.
Trust and sign-in remain owner decisions.
