# Building Rook on your own PC

Rook is a Tauri 2 app in `rook/app/`: Rust in `src-tauri/`, Svelte and
TypeScript in `src/`. These steps are for Omarchy (Arch).

## Set up a PC

Do these in order. Omarchy already has git and [mise](https://mise.jdx.dev).

1. **Install the system packages.** This needs sudo, so the PC's owner runs it:

   ```sh
   sudo pacman -S --needed base-devel webkit2gtk-4.1
   ```

   WebKitGTK is the web view Tauri draws the window with. GTK 3 and libsoup 3
   come with it.

2. **Install Rust** through [rustup](https://rustup.rs), no sudo. Skip this if
   `rustup --version` works.

   ```sh
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain none
   ```

   Then **open a new terminal**, so it finds `cargo`.

3. **Clone the repository.** Replace `<address>` with its clone address:

   ```sh
   mkdir -p ~/Documents/Projects
   cd ~/Documents/Projects
   git clone <address> zanmarchy
   cd zanmarchy
   ```

4. **Run the check**, from that `zanmarchy` folder:

   ```sh
   rook/verify
   ```

   The first run downloads the pinned Rust and Node and compiles all of Tauri,
   so it is much slower than later ones. It ends with `all five checks passed`.

The versions are pinned in `rook/app/rust-toolchain.toml` and
`rook/app/.node-version`. npm is the one that comes with that Node.

## Check

`rook/verify` is the one check for Rook. It runs `cargo fmt --check`, `clippy`, `cargo test`, `svelte-check` and `vitest`,
and fails if any of them fails. If your Node is a different version it uses mise
to run the pinned one.

It first installs the locked npm packages if `package.json` or
`package-lock.json` changed, and stops if those two disagree, and fetches the
crates. Then it runs itself again inside `tests/walled`, the wall from
`tests/pidns.sh`: the tests start and signal processes, and one run outside the
wall once logged the owner out. In there the only writable folders are the
build output (`rook/app/target`, `rook/app/src-tauri/target`,
`rook/app/src-tauri/gen`, `rook/app/node_modules`), a private `/tmp` and a fake
HOME, and there is no network.

Agents run it as `tests/walled rook/verify` (the desktop's guard refuses
`rook/verify`, `cargo test`, test binaries and unwalled `tests/*` otherwise).
Walled from the start it has no network, so run `npm ci` in `rook/app` and
`cargo fetch --locked` first. Run a single test the same way:
`tests/walled cargo test --locked --manifest-path rook/app/Cargo.toml <name>`.
`tests/walled --check` proves the wall without running anything.

The tests open no window. Rust tests use Tauri's mock runtime (see
`src-tauri/src/lib.rs`), and frontend tests use `mockIPC` (see
`src/App.test.ts`).

`tests/rook-verify` checks `rook/verify` itself, with stand-ins for the tools.

To see the look without opening a window, run
`tests/walled node rook/shots.mjs` with the pinned Node, after `npm ci`. It
builds the frontend and has headless Chromium (which must be installed) take
pictures of it beside the design's first screen, at four window sizes. They land
in `rook/app/node_modules/.rook-shots`. It draws with Chromium, not the WebKitGTK
Rook uses, so small differences from the real window are possible.

## Run

Run `rook/verify` once first; it installs the npm packages. Then, from the
`zanmarchy` folder:

```sh
cd rook/app
mise exec "node@$(cat .node-version)" -- npm run tauri dev
```

It opens the window and reloads when you change a file. It uses port 1420. Stop
it with Ctrl+C. Only one Rook runs at a time, so close any other Rook first:
otherwise this one brings that one forward and ends (`docs/rook-instance.md`).

To build a program that runs without the dev server, also in `rook/app`:

```sh
mise exec "node@$(cat .node-version)" -- npm run tauri build -- --debug
target/debug/rook
```

Plain `cargo build` is not enough for that: the result looks for the dev server.

## Install Rook

This turns the checkout into a normal app: a program, an icon and a **Rook** entry
in the app launcher. It installs Rook and changes nothing else of Zanmarchy on the
PC. It is for laptops and desktops. Why it is built on the PC, and what apply
writes, are in [`apply.md`](apply.md#rook-the-built-program).

**Rook needs two other programs to be useful, and this installs neither:**

- [Ollama](https://ollama.com), running, with a model pulled: it runs the local model.
- OpenCode, in a version Rook has checked (2.6.6 today): Rook's chat works through
  it, and refuses any other version. `opencode --version` shows yours.

Both are in Zanmarchy's app list (`apps/packages`). Rook opens without them.

Set the PC up as [above](#set-up-a-pc), steps 1 to 3. The icons also need
ImageMagick, which Zanmarchy's app list has (`sudo pacman -S --needed imagemagick`).
Then, from the `zanmarchy` folder:

```sh
rook/package                      # builds; installs nothing
bin/zanmarchy plan --only rook    # shows what would change
bin/zanmarchy apply --only rook
```

`rook/package` names everything that is missing before it builds, and never uses
sudo. `--only rook` installs the six files of `config/apply.d/rook`, and fails with
the reason if nothing usable is packaged. A plain `bin/zanmarchy apply` installs
**all of Zanmarchy**, Rook included. Use `bin/zanmarchy` from the checkout: an
installed `zanmarchy` from before `--only` doesn't know it.

**Update it:**

```sh
git pull
rook/package
bin/zanmarchy apply --only rook
```

Then close Rook and open it again. To go back one version, run the `restore.sh` that
this `apply` printed.

**Take it off.** Remove the package first, or the next `apply` installs Rook again:

```sh
rm -r rook/app/target/rook-package
rm ~/.local/bin/rook ~/.local/share/applications/rook.desktop \
  ~/.local/share/icons/hicolor/{32x32,48x48,64x64,128x128}/apps/rook.png
```

Your conversations and settings stay.

**What was tried** on 2026-12-26, on a 12-thread PC, inside `tests/walled`: the
build from an empty release folder took about two and a half minutes while other
builds ran, left 1.2 GB in `rook/app/target/release` and made a 15 MB package.
The program from it, copied out of the checkout, opened in an off-screen Sway with
app id `rook`, showed its pages with no dev server, and took `rook --ask` from a
second call. Nothing was installed on a real PC.

## Adding to Rook

Several branches add lines to the same places. Put one entry per line, at the
end of the list:

- a Rust module or command: `src-tauri/src/lib.rs`
- a crate or a shared dependency: `Cargo.toml`
- a section in the navigation: `src/lib/shell/navigation.ts`

Colours, sizes, times, font weights, line heights and layers come from the tokens
in `src/lib/tokens/`. `tokens.test.ts` there fails on a raw one in any other
`.svelte` or `.css` file under `src/`. It reads the source, so it can't see a
value put together while Rook runs.

Only the webview labelled `main`, Rook's own page, may call anything: a command
needs a permission in `src-tauri/capabilities/default.json`. **A new command
needs `allow-<name>` there**, with `_` written as `-` (`git_look` is
`allow-git-look`), or the page is refused and the tests in
`src-tauri/src/acl_tests.rs` fail. The permission itself needs no file:
`build.rs` makes one for each command `lib.rs` registers. If a feature needs one
of Tauri's, add that single permission to the same file, and to `CORE` and
`CORE_COMMANDS` in those tests. Never name a window there or add `remote`: both
would let other pages in. The content security policy in `tauri.conf.json`
applies to built apps, not to `tauri dev`, so check anything it could block in a
build.

Commit `Cargo.lock` and `package-lock.json` when they change. To change a pinned
version, edit `rust-toolchain.toml` (and `rust-version` in `Cargo.toml`), or
`.node-version` (and `engines` and `packageManager` in `package.json`).

## Blank window, flicker or a crash on NVIDIA

WebKitGTK has known problems on Wayland with NVIDIA. Try these one at a time,
from `rook/app`, for one run only; don't put them in your Hyprland config:

```sh
WEBKIT_DISABLE_DMABUF_RENDERER=1 target/debug/rook   # slower drawing, avoids most problems
__NV_DISABLE_EXPLICIT_SYNC=1 target/debug/rook       # for "Error 71 (Protocol error)"
GDK_BACKEND=x11 target/debug/rook                    # last resort: run through XWayland
```

On a laptop with two GPUs, Hyprland and Rook may be using the other one, and then
none of this applies.

## What was tested

On 2026-12-20, on a laptop with an AMD and an NVIDIA GPU (driver 620.85, WebKitGTK
2.54.3):

- **Window contents:** drawn correctly, including the version from the Rust side,
  in an off-screen Sway session. A debug build was tried on each GPU. On NVIDIA it
  worked without a workaround, and with each of the first two. A release build and
  `tauri dev`, including reload after a change, were tried on the AMD GPU.
- **Hyprland:** the window opened without a crash on a hidden workspace, on the
  AMD GPU. A capture of it was blank, with and without the first workaround,
  probably because Hyprland doesn't ask hidden windows to draw.
- **These steps:** followed in order from an empty home folder with no Rust or Node,
  except the `pacman` line, because the packages were already installed.

**Not tested:** Rook visible on a Hyprland workspace, Hyprland on the NVIDIA GPU,
the NVIDIA problems themselves (none appeared), `GDK_BACKEND=x11`, suspend and
resume, and the steps on a real second PC.
