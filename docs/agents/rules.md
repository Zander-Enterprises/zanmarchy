<!-- Moved from AGENTS.md. Paths are relative to the repository root unless they are links. -->

# Rules for agents working on Zanmarchy

- Stability comes first. Every safeguard needs a way to fail that leaves the
  desktop as it was without it.
- Never edit `/usr/share/omarchy/`; updates overwrite it.
- Never test by freezing, locking or sending keys to a desktop someone is using.
- Nothing may kill, lock, freeze, type into or log out the desktop. A test that
  starts or signals processes calls `pidns_enter` (`tests/pidns.sh`) at top
  level first: it then runs walled off, as PID 1 of PID, mount, network and IPC
  namespaces and a session and process group of its own, with no session variables and the owner's runtime
  dir, buses and sockets hidden, no `/dev/uinput`, `dri`, `input` or tty
  devices, every host file read-only (the real HOME included) and a private
  `/tmp` and fake HOME as the only writable places. So neither a signal nor
  `hyprctl`, D-Bus, `wtype`, a uinput keyboard nor a write to `~/.config/hypr`
  can reach the desktop. That wall is the protection. Inside it, kill
  only PIDs you started, checked with `pid_ok` and `child_ok` (a group: with
  `group_ok`), never by name or pattern. Code signals a group only while its
  leader is its own unreaped child that still leads it, never after a reap. And
  write every variable in an `rm -r` path as `${x:?}`.
- Compiled tests can't call `pidns_enter`: run `cargo test`, test binaries,
  `rook/verify`, vitest and any other command that starts processes through
  `tests/walled <command>`, which wraps it in the same wall. Prove a new wall
  with `tests/walled --check` before trusting it.
- `tests/no-wide-kills` is a second line of defence, not the guard: it catches
  known patterns (wide kills, session and input commands, unguarded deletes,
  unwalled tests) but can't see through `eval` or a command built at run time.
- Run `tests/launcher`, `tests/keyboard-guard` and `tests/no-wide-kills` before
  committing. After a Hyprland change, check `login-guard status` and
  `hyprctl configerrors`.
- Install real files, never links into the checkout.
- Nothing changes on any PC until the owner says so: build, test on one PC, then roll out.
- No host names, addresses, keys or account names in new files. `rook/security/`
  reads those from files git ignores. `config/`, `apps/` and `agents/` still hold
  some from the import; `tests/privacy-check` lists them.
- `config/`, `apps/`, `agents/` and `bin/` are an import for now; see "Status" in `README.md`.
- Write down what wasn't tested.
