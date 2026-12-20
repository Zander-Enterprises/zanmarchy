# Running unfamiliar code safely

Cloning a stranger's repo and running `npm install`, `pip install`, `make` or a
`curl … | bash` installer gives that code everything your user can reach:
SSH keys, the `gh` token, browser cookies, `.env` files, Stripe keys. Run it in a
throwaway Docker container instead.

**Container:** a lightweight, isolated copy of a Linux system. It sees only
what you hand it, and `--rm` deletes it when you exit.

## Quick recipe

```bash
cd /path/to/unfamiliar-repo

docker run --rm -it \
  --network none \
  --cap-drop ALL --security-opt no-new-privileges \
  -v "$PWD":/work:ro -w /work \
  node:22 bash
```

- `--network none`: no internet, so nothing can be sent anywhere. Remove it only if the code must download dependencies, and then only after you've read the install scripts.
- `-v "$PWD":/work:ro`: the container sees **only this folder**, read-only. Never mount your home folder, `~/.ssh`, `~/.config` or the Docker socket.
- `--rm`: everything is thrown away on exit.
- Swap `node:22` for `python:3.13`, `rust:1`, `ubuntu:24.04` and so on.

If it needs to write (build output), copy the folder first and mount the copy
writable: `cp -r . /tmp/try && docker run … -v /tmp/try:/work …`.

## Rules of thumb

- Read `package.json` `scripts` (especially `preinstall`/`postinstall`), `setup.py` and `Makefile` before running anything.
- Never paste secrets into a container running unknown code.
- `sudo docker …` is fine; don't add yourself to the `docker` group (the audit warns about it): that group is root without a password.
- For AUR packages, see `aur-review.md`.
