# 5. Package discipline: signatures enforced, only known repos, AUR packages
# and other installs match the app lists in apps.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "5. Packages"

  if ! has_pacman; then
    result SKIP packages "Package checks only support Arch/Omarchy so far"
    return
  fi

  # Package signatures. "Never" or "TrustAll" would let a tampered package install.
  # Only drop-ins that exist: grep also fails on a pattern that matched no file.
  local weak rc file files=(/etc/pacman.conf)
  for file in /etc/pacman.d/*.conf; do [[ ! -e $file ]] || files+=("$file"); done
  weak=$(grep -hE '^\s*(SigLevel|RemoteFileSigLevel)\s*=.*(Never|TrustAll)' "${files[@]}" 2>/dev/null)
  rc=$?
  if [[ -n $weak ]]; then
    result FAIL signatures "pacman accepts unsigned or untrusted packages: $weak"
  elif ((rc > 1)); then
    result SKIP signatures "Couldn't read pacman's settings"
  else
    result PASS signatures "pacman requires signed packages"
  fi

  # Repositories. Each extra repo is another party that can ship code as root.
  local repo repos extra=()
  repos=$(sed -n 's/^\[\(.*\)\]$/\1/p' /etc/pacman.conf) || repos=""
  while read -r repo; do
    case $repo in
      options | core | extra | multilib) ;;
      *) [[ " $ALLOWED_EXTRA_REPOS " == *" $repo "* ]] || extra+=("$repo") ;;
    esac
  done <<<"$repos"
  # pacman.conf always has sections, so none means it wasn't read.
  if [[ -z $repos ]]; then
    result SKIP repos "Couldn't read the package repositories"
  elif ((${#extra[@]})); then
    result WARN repos "Unexpected package repositories: ${extra[*]}" "Add to ALLOWED_EXTRA_REPOS if intended"
  else
    result PASS repos "Only expected package repositories (core, extra, multilib, $ALLOWED_EXTRA_REPOS)"
  fi

  # AUR packages: anyone can publish to the AUR and nobody reviews it, so each
  # one is a trust decision. Debug companions (<name>-debug) go with their package.
  local aur_installed aur_unexpected
  aur_installed=$(pacman -Qqm | grep -v -- '-debug$' | sort)
  aur_unexpected=$(comm -23 <(echo "$aur_installed") <(listed aur) | paste -sd ' ')
  if [[ -n $aur_unexpected ]]; then
    result WARN aur-unexpected "AUR/manual packages not in apps/aur: $aur_unexpected" \
      "Remove them, or review them and add them to apps/manifest and apps/aur"
  fi
  if [[ -n $aur_installed ]]; then
    result INFO aur-installed "AUR packages you trust: $(echo "$aur_installed" | paste -sd ' ')" \
      "Review PKGBUILD changes on every update: rook/security/docs/workflows/aur-review.md"
  fi

  # Other explicitly installed packages not in the app lists. The manifest's excluded
  # rows are only left out of the defaults, so having one installed is fine.
  local unexpected excluded installed
  excluded=$(awk '$3 == "excluded" {print $1}' "$APPS_DIR/manifest" 2>/dev/null)
  installed=$(pacman -Qqe) || installed=""
  unexpected=$(comm -23 <(drop_ignored <<<"$installed" | sort) <(sort -u <(listed packages) <(listed aur) <(echo "$excluded")) | paste -sd ' ')
  # Some package is always installed by name, so none means pacman failed.
  if [[ -z $installed ]]; then
    result SKIP unexpected-packages "Couldn't list the installed packages"
  elif [[ -n $unexpected ]]; then
    result WARN unexpected-packages "Installed but not in apps: $unexpected" \
      "Remove them, or add them to apps/manifest and the matching list (apps/packages or apps/aur)"
  else
    result PASS unexpected-packages "Installed packages match apps"
  fi

  # Docker group membership = root without a password (any container can mount /).
  if id -nG "$PRIMARY_USER" 2>/dev/null | tr ' ' '\n' | grep -x docker >/dev/null; then
    result WARN docker-group "$PRIMARY_USER is in the docker group (root-equivalent)" \
      "Malware running as you could become root through Docker"
  fi
  if command -v docker >/dev/null; then
    result INFO sandbox "Docker is available for running unfamiliar code" \
      "rook/security/docs/workflows/untrusted-code.md"
  fi
}
