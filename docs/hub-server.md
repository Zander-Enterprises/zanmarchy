# Installing the hub server API

Rook's **Drives** and **Server** screens need your server to say how its backups,
drives and apps are doing. This page installs the small service in `server/hub-api/`
that answers, checks it, and removes it again. What it sends and accepts is in
[the server API](hub-api.md). Until it is installed, those screens have nothing to read.

It doesn't back anything up. It reads what your backup and health tools already
write, asks systemd (the program that runs your server's services) what is running,
and can ask for the backup you already have to start now.

## The three pieces

| Piece | Runs as | What it may do |
|---|---|---|
| `hub-api.service` | `hub-api`, a user made for it | answer requests, and write into one folder, the *spool* |
| `hub-api-request.path` | systemd | notice a request file in the spool |
| `hub-api-request.service` | the administrator (root) | check that request, then start one backup |

The service has no right to start, stop or delete a backup, so someone who breaks into
it can at most ask for a backup you already have, once in five minutes for each drive. The
checker treats the request as untrusted: it takes only a drive id, looks up what to
start in your settings file, and checks everything again.

**It listens on this machine only** (`127.0.0.1`, the *loopback* address). Rook sends
its token over `https://` only, and this service speaks plain `http://`, so a *TLS
proxy* (a program on the same machine that adds the encryption) stands in front of it
on your private network. The service refuses to start on a wildcard address, such as
`0.0.0.0`, or a public one.

## Before you start

The server needs systemd, Python 3.11 or newer (written for 3.12), and the backup
tools this service reads from. Nothing else is installed.

The service sees a copy or a full read check as running only when it runs inside a
backup's unit named by `unit` in the settings. If you run the tool itself, or run it from
another unit, the service doesn't see it, so **Back up now** would not be refused.

Each backup's timer needs `Persistent=true`. With it, systemd remembers across a restart
when the timer last started a backup, which is how the service notices one that a power
cut ended. Without it, the screen would show the backup before it, as if nothing had
happened. This should answer `Persistent=yes`:

```bash
systemctl show -p Persistent <timer>
```

Find these values. They go in the settings file, and in no repository.

| Setting | Where to find it |
|---|---|
| `status_file`, `records_folder` | where your tools write `status.json`, `last-<id>.json` and `scrub-<id>.json` |
| `source_id` | each drive's `id` in `status.json` |
| `unit`, `timer` | `systemctl list-timers` shows each backup's timer and the unit it starts |
| `mount` | `findmnt` shows where each backup drive is mounted |
| `marker` | the file your backup setup puts on a drive it has prepared. Its first word must be that drive's `source_id`, or the drive shows as not connected |
| `[reasons]` | words from your backup tool's own failure messages |
| `[[apps]]` | a unit for each app, or an address on this machine that answers without signing in |

## Install

From your copy of this repository, copy the folder to the server:

```bash
scp -r server/hub-api <you>@<server>:hub-api-install
```

Then, on the server:

```bash
cd ~/hub-api-install

# The user the service runs as. It can't log in.
sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin hub-api

# The folders. Only the service writes the spool; only root writes the checker's notes.
sudo install -d -m 755 /usr/local/lib/hub-api /var/lib/hub-api
sudo install -d -m 700 -o hub-api -g hub-api /var/lib/hub-api/spool
sudo install -d -m 700 /var/lib/hub-api/checker
sudo install -d -m 750 -g hub-api /etc/hub-api

# The program and its three units.
sudo install -m 644 *.py /usr/local/lib/hub-api/
sudo install -m 644 systemd/hub-api.service systemd/hub-api-request.service \
  systemd/hub-api-request.path /etc/systemd/system/

# The settings. Replace every made-up value.
sudo install -m 640 -g hub-api config.example.toml /etc/hub-api/config.toml
sudoedit /etc/hub-api/config.toml
```

The settings file must belong to root: the checker runs as root and refuses one owned by
another user. The `sudo install` line above creates it that way.

**Make the token**, the secret that lets Rook in. It is written straight to its file,
so it is never on a command line or in your shell's history:

```bash
sudo install -m 400 -o hub-api -g hub-api /dev/null /etc/hub-api/token
python3 -c 'import secrets; print(secrets.token_urlsafe(32))' | sudo tee /etc/hub-api/token >/dev/null
```

**Check that the service's user can read what it needs**, with your own paths. A record it
can't read shows in Rook as unknown; a marker it can't read makes the whole drives answer
`unavailable`.

```bash
sudo -u hub-api cat <records-folder>/status.json >/dev/null && echo readable
sudo -u hub-api cat <records-folder>/last-<source-id>.json >/dev/null && echo readable
sudo -u hub-api cat <mount>/<marker> >/dev/null && echo readable
```

**Start it:**

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now hub-api.service hub-api-request.path
```

## Check it

```bash
systemctl is-active hub-api.service hub-api-request.path   # "active" twice
journalctl -u hub-api -n 20 --no-pager                     # "serving the hub server API"
ss -ltn 'sport = :8470'                                    # 127.0.0.1 only
curl -sS -i http://127.0.0.1:8470/api/v1/drives            # 401: no token, no answer
```

Then read with the token. It goes to `curl` through a pipe, not the command line.
Compare the answer with what you know about your drives; `drives` can be replaced by
`server` or `apps`.

```bash
printf 'header = "Authorization: Bearer %s"\n' "$(sudo cat /etc/hub-api/token)" |
  curl -sS -K - http://127.0.0.1:8470/api/v1/drives | python3 -m json.tool
```

These checks start nothing. **Back up now** starts a real backup, so its first press is
a step of its own (#167).

## Put it on your private network

Any TLS proxy on the server will do, if it:

- forwards the path unchanged to `http://127.0.0.1:8470` and keeps the `Authorization` header;
- is reachable from your private network only, never from the internet;
- adds no headers that let websites read the answers, and doesn't cache or redirect;
- doesn't log the `Authorization` header;
- gives this API **its own address or port**, because some apps on a hub use
  `/api/v1/` paths too.

With Tailscale, for example (`serve` stays inside your network; never use `funnel`,
which publishes to the internet):

```bash
sudo tailscale serve --bg --https=8443 http://127.0.0.1:8470
tailscale serve status
```

Then, from the PC Rook runs on, paste the token when the first line waits for it:

```bash
read -rs TOKEN
printf 'header = "Authorization: Bearer %s"\n' "$TOKEN" | curl -sS -K - https://<name>:8443/api/v1/drives
unset TOKEN
```

The address for Rook's **Connect a server** screen is `https://<name>:8443`. Rook checks
the certificate, so `<name>` must be the exact name the certificate was made for, not an
IP address or a short name. With Tailscale, use the server's full name ending in
`.ts.net`, as `tailscale serve status` shows it. The token is what
`sudo cat /etc/hub-api/token` shows on the server.

## What the drives screen can't tell apart

- **A read check that was cut short** shows as errors found. The record only says whether
  the check succeeded, so the service takes the cautious side. A later check that
  succeeds clears it.
- **An unplugged drive** usually shows no kept copies: your tools leave those figures out
  once they see the drive is gone.
- **A swapped drive**, mounted where another belongs, shows the configured drive as not
  connected.
- **A run cut off by a power cut** writes no record. The service notices this for runs
  the daily timer started, by comparing the timer's last start with the last record, and
  shows the last run as unknown. A run started by hand or by **Back up now** and then cut
  off is not noticed: the screen shows the run before it.

## Apps: what can and can't be seen

The service has no access to the container engine (Docker or Podman), because that
access amounts to control of the server. So it sees only what you point it at:

- **A health address** is the better check. A `2xx` answer is `healthy`, nothing
  listening is `stopped`, and anything else, including a redirect to a sign-in page, is
  `unknown`. A container's published port can stay open after the app inside has
  stopped answering, which also shows as `unknown`.
- **A unit** shows whether systemd thinks the service runs, not whether the app works.
  A unit that only starts containers and exits stays `healthy` if they crash later.

## Only if you need it

Changes to the service go in a *drop-in*, a small file that adds to a unit:
`sudo systemctl edit hub-api`, then `sudo systemctl restart hub-api`.

**A private `listen_address`**, instead of loopback, needs:

```ini
[Service]
IPAddressAllow=<your private network>
```

**An NVIDIA card** (`source = "nvidia"`) stays unread without this. The service is shut
off from all devices (`PrivateDevices=yes`), and `nvidia-smi` needs the driver's two. This
opens those two and keeps the rest shut (an AMD card needs nothing):

```ini
[Service]
PrivateDevices=no
DevicePolicy=closed
DeviceAllow=/dev/nvidiactl rw
DeviceAllow=/dev/nvidia0 rw
```

The units hide `/home` (`ProtectHome=yes`). If your records or drives are under it, move
them or relax that line in both services.

## If something is wrong

`journalctl -u hub-api` says why the service won't start or answers `unavailable`, and
`journalctl -u hub-api-request` says what the checker did with each request. If the
checker itself couldn't start, for example after a mistake in the settings, systemd
gives up and **Back up now** answers `unavailable`. Fix the cause, then:

```bash
sudo systemctl reset-failed hub-api-request.service hub-api-request.path
sudo systemctl restart hub-api-request.path
```

**The drives stay `unavailable` and the journal says "the time of the last request can't
be read"** (or "the request file can't be read"): a file in the spool is damaged or has
the wrong owner. Removing it loses nothing but a five-minute wait, since the checker keeps
its own note:

```bash
sudo rm /var/lib/hub-api/spool/last-<drive-id>      # the id in your settings, such as backup-a
sudo rm -f /var/lib/hub-api/spool/request.json
```

If `journalctl -u hub-api-request` says the same, remove
`/var/lib/hub-api/checker/last-<drive-id>` instead.

The service reads the settings and the token when it starts, so restart it after
changing either: `sudo systemctl restart hub-api`.

**To update**, remove the old copy on the server first. `scp -r` into a folder that
already exists puts the new copy inside it, so the install would use the old files
again. On the server:

```bash
rm -r ~/hub-api-install
```

From your copy of this repository, copy the folder again:

```bash
scp -r server/hub-api <you>@<server>:hub-api-install
```

Then, on the server, install the new files:

```bash
cd ~/hub-api-install
sudo install -m 644 *.py /usr/local/lib/hub-api/
sudo install -m 644 systemd/hub-api.service systemd/hub-api-request.service \
  systemd/hub-api-request.path /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl restart hub-api.service hub-api-request.path
```

Your settings and token stay.

## Remove it

This removes only what the steps above made. Your backups and their tools are untouched.

```bash
sudo tailscale serve --https=8443 off     # only if you added it
sudo systemctl disable --now hub-api.service hub-api-request.path
sudo rm /etc/systemd/system/hub-api.service /etc/systemd/system/hub-api-request.service \
  /etc/systemd/system/hub-api-request.path
sudo rm -r /etc/systemd/system/hub-api.service.d          # only if it was made
sudo rm -r /etc/systemd/system/hub-api-request.service.d  # only if it was made
sudo systemctl daemon-reload
sudo rm -r /usr/local/lib/hub-api /etc/hub-api /var/lib/hub-api
sudo userdel hub-api
rm -r ~/hub-api-install
```

## What has not been tested

`tests/walled tests/hub-api` checks the service against made-up files, a stand-in for
`systemctl` and the machine's own loopback. **It has never been installed on a server**,
so none of the following has been tried:

- the three units, including whether their restrictions let the service and the checker
  do their work;
- what a real `systemctl show` answers, and the path unit noticing a request;
- the files your real tools write. The service was written to their format (times as
  ISO 8601 with a zone, or unix seconds in scrub records; `oldest` and `newest` as
  snapshot names, `2000-01-31_2359` in UTC; sizes in bytes; a marker holding the source id
  and the filesystem's UUID) but has not read the real ones;
- the commands on this page, a TLS proxy, and either kind of graphics card;
- a failing drive that stops answering, which could stall the check of its marker.
