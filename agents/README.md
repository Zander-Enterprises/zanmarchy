# agents

One short global `AGENTS.md` and the shared skills, installed for every coding agent on the
device (Claude Code, Codex, Qwen Code, OpenCode). Skills load only when used.

`AGENTS.md` is a template: `zanmarchy apply` fills it from `~/.config/zanmarchy/values`, one
`name=value` line each. It needs `server_name`, `server_address`, `server_user`, `forgejo_user`,
`github_user`, `git_name` and `git_email`. If one is missing, apply installs none of the rules
files and names what it lacks.
