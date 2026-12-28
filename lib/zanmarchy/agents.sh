# `zanmarchy doctor`'s agents-global check: does each coding agent read the global rules that
# apply wrote? Sourced after common.sh and engine.sh, never run. Reads; writes nothing, and
# never prints what a file holds.
# shellcheck shell=bash disable=SC2088

# The destinations of config/apply.d/agents. The first is the one the others are compared with.
ZM_RULES_DESTS=('~/.config/agents/AGENTS.md' '~/.claude/CLAUDE.md' '~/.codex/AGENTS.md' '~/.qwen/QWEN.md')

# Each of these sets ZM_AGENT_FILE, the rules file that agent reads.
zm_claude_rules() { ZM_AGENT_FILE=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/CLAUDE.md; }

zm_codex_rules() {
  local dir=${CODEX_HOME:-$HOME/.codex}
  ZM_AGENT_FILE=$dir/AGENTS.md
  # An override beside it wins.
  [[ ! -e $dir/AGENTS.override.md && ! -L $dir/AGENTS.override.md ]] || ZM_AGENT_FILE=$dir/AGENTS.override.md
}

# Qwen's settings can name another file. They are on the never-manage list, so they are not
# read and only the usual name is checked.
zm_qwen_rules() { ZM_AGENT_FILE=$HOME/.qwen/QWEN.md; }

# zm_rules_state FILE HASH APPLIED: sets ZM_STATUS and ZM_SAYS. HASH is what apply wrote to
# the first destination, or empty. APPLIED is 1 once apply has written any of them.
zm_rules_state() {
  local file=$1 want=$2 applied=$3 real dotfiles got
  real=$(readlink -e -- "$file")
  dotfiles=$(readlink -e -- "$HOME/dotfiles")
  ZM_STATUS=fail
  if [[ -n $dotfiles && $real == "$dotfiles"/* ]]; then
    ZM_STATUS=warn ZM_SAYS="still leads into ~/dotfiles"
  elif [[ -L $file && -z $real ]]; then
    ZM_SAYS="is a link that leads nowhere"
  elif [[ -L $file ]]; then
    ZM_SAYS="is a link, not a real file"
  elif [[ ! -e $file ]]; then
    ZM_SAYS="is missing"
    ((applied)) || ZM_STATUS=warn ZM_SAYS="is missing; apply has not installed the rules yet"
  elif [[ ! -f $file || ! -r $file ]]; then
    ZM_SAYS="is not a file that can be read"
  elif [[ -z $want ]]; then
    ZM_STATUS=warn ZM_SAYS="can't be compared: apply has not written ${ZM_RULES_DESTS[0]}"
  else
    got=$(zm_sha <"$file")
    if [[ $got == "$want" ]]; then ZM_STATUS=ok ZM_SAYS="is as apply wrote the rules"
    else ZM_SAYS="differs from what apply wrote to ${ZM_RULES_DESTS[0]}"; fi
  fi
}

# zm_rules_check LABEL FILE HASH APPLIED [COMMAND]: adds one line to the caller's checks.
# An agent whose COMMAND is not installed is a warning, whatever its file is like.
zm_rules_check() {
  local label=$1 file=$2 command=${5:-} shown
  shown=$file
  [[ $file != "$HOME"/* ]] || shown="~${file#"$HOME"}"
  zm_rules_state "$file" "$3" "$4"
  if [[ -n $command ]] && ! command -v "$command" >/dev/null; then
    ZM_STATUS=warn ZM_SAYS+=" ($command is not installed here)"
  fi
  checks+=("agents-global|$ZM_STATUS|$label: ${shown//[[:cntrl:]]/ } $ZM_SAYS")
}

# Adds the agents-global lines to the caller's checks.
zm_agents_checks() {
  local dest want applied=0
  if ! zm_load_journal; then
    checks+=("agents-global|fail|$ZM_JOURNAL_ERROR")
    return
  fi
  for dest in "${ZM_RULES_DESTS[@]}"; do
    [[ -z ${ZM_JOURNAL[$dest]:-} ]] || applied=1
  done
  want=${ZM_JOURNAL[${ZM_RULES_DESTS[0]}]:-}

  zm_rules_check shared "$(zm_home_path "${ZM_RULES_DESTS[0]}")" "$want" "$applied"
  zm_claude_rules
  zm_rules_check "Claude Code" "$ZM_AGENT_FILE" "$want" "$applied" claude
  zm_codex_rules
  zm_rules_check Codex "$ZM_AGENT_FILE" "$want" "$applied" codex
  zm_qwen_rules
  zm_rules_check "Qwen Code" "$ZM_AGENT_FILE" "$want" "$applied" qwen
  checks[-1]+="; a custom file name is not checked"
}
