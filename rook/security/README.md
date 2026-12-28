# Zempire security

This folder is the security "desired state" for every machine. It checks each
machine against a written baseline (`BASELINE.md`) and reports drift.

## Run the audit

```bash
rook/security/bin/security-audit            # what your user can see
sudo rook/security/bin/security-audit       # everything (some checks need root)
rook/security/bin/security-audit --json -   # machine-readable results
```

The audit is **read-only**: it never installs, removes, starts, stops or edits
anything. Exit code 0 = all pass, 1 = warnings, 2 = failures.

| Result | Meaning |
|---|---|
| PASS | Meets the baseline |
| WARN | Drift or weaker than ideal: look at it |
| FAIL | A baseline requirement is not met |
| SKIP | Couldn't check (needs sudo, unsupported OS, offline) |
| INFO | Context, or a manual step a script can't verify |

## Scan a folder

```bash
rook/security/scan/scan-folder ~/Downloads    # one folder; -- FOLDER if it starts with a dash
```

It runs ClamAV's `clamscan` as you. Install it first, yourself:
`omarchy pkg add clamav`, then `sudo freshclam` for the virus signatures.
Nothing in the folder is moved, removed or changed, and nothing is saved: the
result is printed. Links are not followed, unless one is swapped in during the
scan.

| Exit code | Result |
|---|---|
| 0 | Clean: `clamscan` answered for every file |
| 1 | Found something |
| 2 | Couldn't tell |

"Couldn't tell" covers no scanner, no signatures, signatures more than 7 days
old, an empty folder, a file that was not scanned (unreadable, a control
character in its name, a path over 1000 bytes, over 100 MB, too large or
encrypted to look inside, not an ordinary file), a folder that changed during
the scan, a stopped scan, one over an hour, and anything unexpected from
`clamscan`. Clean cannot speak for what `clamscan` could not unpack, such as
a damaged archive.

**Not yet tried with a real ClamAV.** The tests use a stand-in, so what
`clamscan` prints is assumed. To prove it, after installing:

1. Make a disposable folder with your own EICAR test file, a password-protected
   zip, a symlink, a file with a non-ASCII name and an empty file.
2. Scan it. Expect the EICAR file found, the zip not scanned, one link not
   followed and no line that was "not understood".
3. Delete the EICAR file and the zip, and scan again. Expect exit code 0.
4. Add a file over 100 MB. Expect "couldn't tell".
5. Keep the output of `clamscan --version` and of `clamscan` run on the step 1
   folder, so a difference can be fixed from what it really printed.

## Private settings

Run `rook/security/bin/security-machine create` as your normal user.
It copies `machines/_template.conf` to
`~/.config/zanmarchy/security/<hostname>.conf` (lowercase, mode `0600`, folder
`0700`) and exits. It refuses root and existing files. Keep only differences
from the baseline. Review the file before using it because Bash runs it.

**Moving existing files.** Create `~/.config/zanmarchy/security/` with mode
`0700`. Move your machine file and any `allowed_signers` there yourself from
`rook/security/machines/`, keeping their names and setting both to `0600`.
Leave only `_template.conf` behind. The scripts never move or delete old files.

Root uses baseline defaults in a checkout. The installed root commands read
private files from `/usr/local/lib/zempire/rook/security/machines/`.
`local.conf` stays beside `baseline.conf`. **Until #26**, `install-zempire`
still sources the old machine path and copies the checkout's security tree.
It does not pick up files moved to your private folder. Keep the installed
copy and do not reinstall until #26.

## Layout

| Path | What |
|---|---|
| `BASELINE.md` | The rules in plain English |
| `baseline.conf` | The same rules as settings the scripts read |
| `local.conf` | Your choices for every machine, e.g. `STATUS_REPO` (ignored by git) |
| `machines/_template.conf` | Starting point for a private machine file |
| `checks/NN-*.sh` | One read-only check per baseline item |
| `bin/security-audit` | Runs the checks, prints the report |
| `scan/scan-folder` | ClamAV scan of one folder you name; reads only |
| `bin/security-report` | Signs and pushes the report to zempire-wall; checks everyone else's |
| `bin/zempire-wall` | **Your verified view** of every machine |
| `bin/install-zempire` | Sets up the timers on a machine (run with sudo; asks first) |
| `bin/setup-secure-boot` | Turns on Secure Boot with your own keys, Windows still boots (sudo; asks first) |
| `bin/setup-yubikey` | YubiKey PIN, an SSH key that lives on it, and adding it to GitHub (asks first) |
| `bin/zempire-update-reminder` | Weekly "updates ready, click to install" notification |
| `lib/wall.sh` | Signature and history checks shared by the two above |
| `systemd/` | `zempire-audit` (daily audit + report) and `zempire-update` (weekly reminder) |
| `docs/checklists/` | Manual items (accounts, password manager, GitHub plan) |
| `docs/workflows/` | How to review AUR packages and run unfamiliar code safely |
| `docs/runbooks/` | Step-by-step changes, e.g. Secure Boot + BitLocker |

Coming in later phases: signed commits and verification, backups, and the
Windows audit (`windows/`).

## Zempire Wall (central reporting)

Every machine audits itself daily and pushes the result to the private repo
you name in `STATUS_REPO` (in `local.conf`). Without one, audits stay local. Run `bin/zempire-wall` to see all machines.

**Each machine's key.** The installer creates a key pair in `/etc/zempire/`
(readable by root only). Its public half is registered in two places:

- as a **deploy key** on zempire-wall, which lets that machine push to that one
  repo and nothing else (unlike your `gh` login, which reaches every repo), and
- in `~/.config/zanmarchy/security/allowed_signers`, so its reports can be checked as really coming from it.

It's a file rather than a YubiKey because the audit runs unattended. Lose a
machine? Delete its deploy key on GitHub and its line in `allowed_signers`.

**What stops a hacked machine lying about the others** (GitHub free plan):

| Attack | What happens |
|---|---|
| Edits another machine's report | Signature check fails: shows **FORGED**, every honest machine reports a FAIL |
| Re-uploads an old genuine report | Its signed date gives it away: shown as **stale** after 2 days |
| Rewrites or wipes the history (force-push) | Every machine and your viewer notice their last-seen commit is gone, keep the old history locally (`refs/witness/…`) and FAIL until you clear `/var/lib/zempire/tamper-alert` |
| Adds a fake machine or swaps a key | Can't: `allowed_signers` lives on your machines, not in zempire-wall |
| Stops reporting | Shown as **stale** / **never reported** |

A hacked machine can still lie about **itself**. That's why the other
protections (signed commits, disk encryption, Secure Boot) matter.
`STATUS.md` on GitHub is rebuilt by whichever machine reported last, so treat
`bin/zempire-wall` as the source of truth.

## Rules for this folder

- **No secrets, ever.** No keys, tokens or passwords in any file here.
- Checks must stay read-only. Anything that changes the system belongs in a
  `bin/setup-*` script that says what it will do and asks first.
