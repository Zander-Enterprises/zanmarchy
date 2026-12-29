# Refuse activation when a user's Lua could register a shared shortcut twice.
# Match bindings.lua and super-space.lua. o.rebind deliberately replaces a key.
function shared(chord, replace,    parts,count,i,mod,super,shift,alt,ctrl,key) {
  chord = toupper(chord)
  gsub(/[[:space:]]/, "", chord)
  count = split(chord, parts, /[+]/)
  key = parts[count]
  for (i = 1; i < count; i++) {
    mod = parts[i]
    if (mod ~ /^(SUPER|MOD4|WIN|LOGO)$/) super = 1
    else if (mod == "SHIFT") shift = 1
    else if (mod ~ /^(ALT|MOD1)$/) alt = 1
    else if (mod ~ /^(CTRL|CONTROL)$/) ctrl = 1
    else return 1
  }
  if (!super) return 0
  # A physical code may name a shared key on this keyboard layout.
  if (key ~ /^CODE:/) return 1
  if (replace) return 0
  if (ctrl) return alt && !shift && key == "SPACE"
  if (alt && !shift) return 0
  if (key ~ /^[0-9]$/) return 1
  if (alt) return key == "B"
  if (key ~ /^(RETURN|ENTER)$/) return 1
  return shift ? key ~ /^(B|N|F)$/ : key ~ /^(SPACE|W|Q)$/
}

/^[[:space:]]*--/ { next }
FILENAME !~ /\/zanmarchy\/hypr[.]lua$/ && /hypr[.]workspaces|zanmarchy\/super-space[.]lua|default-app launch|close-app|hypr-errors-ai|o[.]workspaces[.]reconcile|MEGAsync/ { exit 1 }

{
  line = $0
  while (match(line, /(^|[^[:alnum:]_])(o|hl)[[:space:]]*[.][[:space:]]*(re)?bind[[:space:]]*([(]|$)/)) {
    replace = substr(line, RSTART, RLENGTH) ~ /rebind/
    line = substr(line, RSTART + RLENGTH)
    sub(/^[[:space:]]*/, "", line)
    # A computed or split expression cannot be checked without running user code.
    if (!match(line, /^("[^"\\]*"|'[^'\\]*')/)) exit 1
    if (shared(substr(line, 2, RLENGTH - 2), replace)) exit 1
    line = substr(line, RLENGTH + 1)
    if (line !~ /^[[:space:]]*,/) exit 1
  }
}
