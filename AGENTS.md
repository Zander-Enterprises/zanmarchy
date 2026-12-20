# Rules for agents working on Zanmarchy

- Stability comes first. Every safeguard needs a way to fail that leaves the
  desktop as it was without it.
- Never edit `/usr/share/omarchy/`; updates overwrite it.
- Never test by freezing, locking or sending keys to a desktop someone is using.
- Run `tests/launcher` and `tests/keyboard-guard` before committing. After a
  Hyprland change, check `login-guard status` and `hyprctl configerrors`.
- Install real files, never links into the checkout.
- Nothing changes on any PC until the owner says so: build, test on one PC, then roll out.
- No host names, addresses, keys or account names in new files. `rook/security/`
  reads those from files git ignores. `config/`, `apps/` and `agents/` still hold
  some from the import; `tests/privacy-check` lists them.
- `config/`, `apps/`, `agents/` and `bin/` are an import for now; see "Status" in `README.md`.
- Write down what wasn't tested.
