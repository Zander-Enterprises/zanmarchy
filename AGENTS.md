# Rules for agents working on Zanmarchy

- Stability comes first. Every safeguard needs a way to fail that leaves the
  desktop as it was without it.
- Never edit `/usr/share/omarchy/`; updates overwrite it.
- Never test by freezing, locking or sending keys to a desktop someone is using.
- Run `tests/launcher` before committing. After a Hyprland change, check
  `login-guard status` and `hyprctl configerrors`.
- No host names, addresses, keys or account names outside `dotfiles/`. `security/`
  reads those from files git ignores.
- `dotfiles/` is an import for now; see "Status" in `README.md`.
- Write down what wasn't tested.
