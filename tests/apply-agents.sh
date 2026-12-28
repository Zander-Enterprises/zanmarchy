# shellcheck shell=bash disable=SC2034,SC2088,SC2154
# The global rules of the coding agents: config/apply.d/agents and doctor's agents-global check.
# Sourced by tests/apply after tests/apply-writes.sh, whose helpers it uses.
pidns_require || exit 1

# The agents the check looks for. They are only looked up, never run.
mkdir -p "$work/agent-bin"
for tool in claude codex qwen; do
  printf '#!/bin/bash\n' >"$work/agent-bin/$tool"
  chmod +x "$work/agent-bin/$tool"
done

umask 022
mkrepo
cp "$REPO/config/apply.d/agents" "$work/repo/config/apply.d/"
mkdir -p "$work/repo/agents"
# rules N: the stand-in rules text, version N.
rules() { printf 'RULES-TEXT %s\n' "$1" >"$work/repo/agents/AGENTS.md"; git -C "$work/repo" add -A; }
rules 1
rule_files=(.config/agents/AGENTS.md .claude/CLAUDE.md .codex/AGENTS.md .qwen/QWEN.md)
# How many of the four are real files, mode 0644, with the rules' content.
real_rules() {
  local file n=0
  for file in "${rule_files[@]}"; do
    [[ -f $h/$file && ! -L $h/$file && $(stat -c %a "$h/$file") == 644 ]] &&
      cmp -s "$work/repo/agents/AGENTS.md" "$h/$file" && n=$((n + 1))
  done
  echo "$n"
}
applied() { clear_home; rules 1; ap apply --profile laptop; }
# doc [ENV=VALUE...]: doctor with the three agents installed.
doc() { zm ZANMARCHY_REPO="$work/repo" PATH="$work/agent-bin:$work/bin:/usr/bin" "$@" doctor; }
# says LABEL: the status and message of that line of the check.
says() { sed -n "s/^\([A-Z]*\) *agents-global $1: /\1 /p" <<<"$out"; }
note='; a custom file name is not checked'

# --- apply writes them, once
for profile in laptop desktop headless; do
  clear_home
  ap apply --profile "$profile"
  check "agents, $profile: four real files with the same rules" "0 4" "$rc $(real_rules)"
done
before=$(snapshot)
ap apply --profile headless --json
check "agents: a second apply writes nothing" "0 False 1" \
  "$rc $(json 'd["data"]["changed"]') $([[ $(snapshot) == "$before" ]] && echo 1)"

# --- the check, before and after apply
clear_home
doc
check "agents check: before the first apply a missing file is a warning" \
  "0 WARN ~/.codex/AGENTS.md is missing; apply has not installed the rules yet" "$rc $(says Codex)"
applied; before=$(snapshot)
doc
check "agents check: all four as apply wrote them" "0 4" "$rc $(grep -cE '^OK +agents-global ' <<<"$out")"
check "... it writes nothing and shows none of the rules" "1 " \
  "$([[ $(snapshot) == "$before" ]] && echo 1) $(grep -F RULES-TEXT <<<"$out$err")"

rm "$h/.codex/AGENTS.md"
doc
check "agents check: missing" "1 FAIL ~/.codex/AGENTS.md is missing" "$rc $(says Codex)"
zm ZANMARCHY_REPO="$work/repo" PATH="$work/agent-bin:$work/bin:/usr/bin" doctor --json
check "... and in --json" "1 agents-global" "$rc $(json 'd["errors"][0]["id"]')"
applied; rm "$h/.config/agents/AGENTS.md"
doc
check "agents check: the shared file missing" "1 FAIL ~/.config/agents/AGENTS.md is missing" "$rc $(says shared)"

applied; echo RULES-TEXT-MINE >>"$h/.claude/CLAUDE.md"
doc
check "agents check: edited" \
  "1 FAIL ~/.claude/CLAUDE.md differs from what apply wrote to ~/.config/agents/AGENTS.md" "$rc $(says 'Claude Code')"
check "... and none of it is shown" "" "$(grep -F RULES-TEXT <<<"$out$err")"

applied; mkdir -p "$h/dotfiles"; cp "$h/.claude/CLAUDE.md" "$h/dotfiles/rules"
ln -sf "$h/dotfiles/rules" "$h/.claude/CLAUDE.md"
doc
check "agents check: a link into ~/dotfiles is a warning" \
  "0 WARN ~/.claude/CLAUDE.md still leads into ~/dotfiles" "$rc $(says 'Claude Code')"
rm "$h/dotfiles/rules"
doc
check "agents check: a link that leads nowhere" "1 FAIL ~/.claude/CLAUDE.md is a link that leads nowhere" \
  "$rc $(says 'Claude Code')"
ln -sf "$h/.config/agents/AGENTS.md" "$h/.claude/CLAUDE.md"
doc
check "agents check: another link, even to the same rules" "1 FAIL ~/.claude/CLAUDE.md is a link, not a real file" \
  "$rc $(says 'Claude Code')"
applied; chmod 000 "$h/.claude/CLAUDE.md"
doc
check "agents check: a file that can't be read" "1 FAIL ~/.claude/CLAUDE.md is not a file that can be read" \
  "$rc $(says 'Claude Code')"

applied
doc CLAUDE_CONFIG_DIR="$h/c"
check "agents check: CLAUDE_CONFIG_DIR names the file" "1 FAIL ~/c/CLAUDE.md is missing" "$rc $(says 'Claude Code')"
doc CODEX_HOME="$h/x"
check "agents check: CODEX_HOME names the file" "1 FAIL ~/x/AGENTS.md is missing" "$rc $(says Codex)"
echo other >"$h/.codex/AGENTS.override.md"
doc
check "agents check: a Codex override wins" \
  "1 FAIL ~/.codex/AGENTS.override.md differs from what apply wrote to ~/.config/agents/AGENTS.md" "$rc $(says Codex)"
ln -sf "$h/nowhere" "$h/.codex/AGENTS.override.md"
doc
check "... also one that leads nowhere" "1 FAIL ~/.codex/AGENTS.override.md is a link that leads nowhere" \
  "$rc $(says Codex)"

# Qwen's settings are never read: a name set there changes nothing and is not shown.
applied
printf '{"contextFileName":"SECRET-NAME.md","context":{"fileName":"SECRET-NAME.md"}}\n' >"$h/.qwen/settings.json"
doc
check "agents check: Qwen's settings are not read" "0 OK ~/.qwen/QWEN.md is as apply wrote the rules$note " \
  "$rc $(says 'Qwen Code') $(grep -F SECRET <<<"$out$err")"

# Agents that are not installed: a PATH with all of /usr/bin but them, as this PC may have some.
mkdir "$work/no-agents"
ln -s /usr/bin/* "$work/no-agents/"
rm -f "${work:?}/no-agents/claude" "${work:?}/no-agents/codex" "${work:?}/no-agents/qwen"
applied; rm "$h/.claude/CLAUDE.md"
zm ZANMARCHY_REPO="$work/repo" PATH="$work/bin:$work/no-agents" doctor
check "agents check: an agent that is not installed is a warning" \
  "0 WARN ~/.claude/CLAUDE.md is missing (claude is not installed here)" "$rc $(says 'Claude Code')"
check "... also when its file is as apply wrote it" \
  "WARN ~/.codex/AGENTS.md is as apply wrote the rules (codex is not installed here)" "$(says Codex)"

# The owner's own shared file: apply leaves it, so there is nothing to compare with.
clear_home; mkdir -p "$h/.config/agents"; echo mine >"$h/.config/agents/AGENTS.md"
ap apply --profile laptop
rm "$h/.codex/AGENTS.md"
doc
check "agents check: no hash to compare with" \
  "1 WARN ~/.claude/CLAUDE.md can't be compared: apply has not written ~/.config/agents/AGENTS.md" "$rc $(says 'Claude Code')"
check "... and a missing file still fails" "FAIL ~/.codex/AGENTS.md is missing" "$(says Codex)"

applied; echo garbage >>"$state/journal"
doc
check "agents check: a journal that isn't understood" "1 1" \
  "$rc $(grep -cE '^FAIL +agents-global .*not understood' <<<"$out")"

# --- the owner's files are kept
clear_home; mkdir -p "$h/.claude" "$h/.codex" "$h/dotfiles"
echo MINE >"$h/.claude/CLAUDE.md"; echo DOTFILES >"$h/dotfiles/rules"
ln -s "$h/dotfiles/rules" "$h/.codex/AGENTS.md"
ap apply --profile laptop
check "agents: an owner's file and a link are left alone" "0 MINE $h/dotfiles/rules" \
  "$rc $(<"$h/.claude/CLAUDE.md") $(readlink "$h/.codex/AGENTS.md")"
ap apply --profile laptop --replace-links
check "... --replace-links too, while the text behind the link differs" "0 DOTFILES $h/dotfiles/rules" \
  "$rc $(<"$h/dotfiles/rules") $(readlink "$h/.codex/AGENTS.md")"
cp "$work/repo/agents/AGENTS.md" "$h/dotfiles/rules"
ap apply --profile laptop --replace-links
check "... and with the same text it becomes a real file, ~/dotfiles untouched" "0 3 0 1" \
  "$rc $(real_rules) $([[ -L $h/.codex/AGENTS.md ]] && echo 1 || echo 0) $(cmp -s "$work/repo/agents/AGENTS.md" "$h/dotfiles/rules" && echo 1)"

# --- verify and rollback
applied
ap verify
check "agents: verify agrees after apply" 0 "$rc"
echo MINE >>"$h/.claude/CLAUDE.md"
ap verify
check "agents: verify names an edited file" "1 1" "$rc $(grep -cE '^changed +~/\.claude/CLAUDE\.md$' <<<"$out")"
rules 2
ap apply --profile laptop
check "agents: a newer version updates the others and keeps the edit" "0 MINE RULES-TEXT 2" \
  "$rc $(tail -n1 "$h/.claude/CLAUDE.md") $(<"$h/.codex/AGENTS.md")"
ap rollback
check "agents: rollback keeps an updated private file, and says so" "1 RULES-TEXT 2 1" \
  "$rc $(<"$h/.codex/AGENTS.md") $(grep -c '^kept  ~/\.codex/AGENTS\.md: ' <<<"$out")"
applied; echo MINE >>"$h/.claude/CLAUDE.md"
ap rollback
check "agents: rollback removes what apply created and keeps an edited file" "1 MINE " \
  "$rc $(tail -n1 "$h/.claude/CLAUDE.md") $(cd "$h" && ls "${rule_files[0]}" "${rule_files[2]}" "${rule_files[3]}" 2>/dev/null)"
