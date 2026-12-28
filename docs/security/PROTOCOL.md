# Security Protocol

One inventory serves four layers in Rook. Layers 1–3 live in
`rook/security/` as command-line tools and timers that work on a headless
machine. Rook displays results and asks for approvals. The tools enforce
the same rules with or without Rook. **Nothing is deleted automatically.**
The one automatic action is quarantining a confirmed ClamAV match, which
can be undone (P-D22 in the plan).

The only privileged installation path is the owner-run `bin/install-zempire`,
separate from `zanmarchy apply`. The installed root audit service runs the
reviewed copy under `/usr/local/lib/zempire/`. Updating the checkout does
not update that copy. Rook never uses pkexec, sudo or a polkit rule.

## Inventory

Paths below are relative to [rook/security](../../rook/security/).
Layer 1, its optional Wall and layer 2's folder scan exist today. Issue references follow
the [plan](../plans/zanmarchy.md) (S1, #9).

### 1. Baseline audit

- **Today** — `BASELINE.md` describes the policy. `bin/security-audit` loads
  `baseline.conf`, optional `local.conf`, then the matching machine file in
  `~/.config/zanmarchy/security/` for users or installed `machines/` for root.
  Root in a checkout skips the machine file.
  Numbered scripts in `checks/` read system state, app lists and review or
  backup timestamps. They cover disk encryption, hardware keys, passwords,
  updates, packages, the boot chain, backups and networking. The audit
  prints a report and optionally writes JSON. Offline mode skips network
  checks. The checks make no repairs.
- **Installed today** — `zempire-audit.timer` runs after boot and daily.
  The service writes the latest root report, then runs `bin/security-report`.
  Separately, the weekly desktop user timer `zempire-update.timer` runs
  `bin/zempire-update-reminder`. Pending updates produce a notification.
  Starting the updater takes a click.
- **Planned** — S2 (#26) hardens the installer
  and adds redacted output to the service. S4 (#36) shows that output
  in Rook. If unavailable, Rook runs the user audit and shows root-only
  checks as SKIP.

### Wall — optional view of layer 1

Today an empty `STATUS_REPO` disables reporting. When enrolled,
`bin/security-report` signs and pushes the full audit JSON and detached
signature to a private repository. The latest local file can be replaced
while earlier reports remain in Git history. There is no separate Wall timer.

`bin/zempire-wall` and `lib/wall.sh` verify signatures and the host inside
each report against `allowed_signers` beside the machine file. They flag missing or
stale reports and preserve evidence of rewritten history. The generated
`STATUS.md` is only a convenience. S9 (#53) keeps Rook's Wall off until
enrollment and trusts only the root-owned installed signer list.

### 2. Scanning

**Today** (S5, #18) — `scan/scan-folder` scans one owner-named folder with
`clamscan`, shows the signature date and age, and prints what it found.
ClamAV never moves or removes files. The scan lists the files itself, skips
symlinks, and refuses names with control characters (reported as unscanned).
It passes the list to ClamAV and reads the output only for the exact paths it
passed. It never takes a path from ClamAV's text. The
[security README](../../rook/security/README.md#scan-a-folder) lists what
makes a result "couldn't tell". The owner installs ClamAV and runs freshclam.
It has only been tested with a stand-in; the same README lists the steps that
prove it against a real ClamAV.

**Planned** — S5 still has to write finding records and hand confirmed matches
to layer 3, and no Rook screen starts a scan. S6 (#27) adds quick and full
scans through `systemd/user/` timers with the same output. Both S5 and S6 hand
confirmed signature matches to layer 3, which quarantines them without asking
(P-D22 in the plan). Activation of freshclam and clamd belongs to the owner.
S10 (#29) evaluates PRX-SD on disposable files only.

### 3. Response — planned

S7a (#135) adds `respond/`, and S7b (#37) shows it in Rook. A finding can
raise an alert for review.

- **What is quarantined without asking.** A confirmed ClamAV match, from an
  on-demand (S5) or a scheduled (S6) scan. Confirmed is an allowlist: a
  signature from ClamAV's official signed `main`, `daily` or `bytecode`
  databases, with no `.UNOFFICIAL` suffix and no `Heuristics.`, `PUA.` or
  `YARA.` prefix. Every other match only raises an alert.
- **How the move works.** The code works on file descriptors, never on a path
  read twice:
  - Open the scanned folder, walk down with
    `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, and open the file with
    `O_NOFOLLOW`.
  - Require a regular file owned by the user, with `st_nlink == 1`, on the
    quarantine's filesystem.
  - Hash that descriptor and rescan the same descriptor with ClamAV. Require
    a confirmed signature and an unchanged `st_ctime`.
  - Move with `renameat2(..., RENAME_NOREPLACE)`, and check the stored
    entry's device and inode afterwards.
- **What is never moved.** A hard-linked file or one on another filesystem,
  where a move becomes copy plus unlink, raises an alert instead. With
  approval it can be locked in place (`fchmod` to 0, old mode recorded).
  Refuse root-owned files with an explanation.
- **What needs approval.** Every other quarantine, and every restore. Each
  produces an updated record. Keep the isolated file non-executable.
- **Restore.** It never overwrites and never follows a symlink. If the
  original place is unsafe or taken, the file goes to
  `$XDG_DATA_HOME/rook/restored/` instead. It records the file's hash as
  released, so a later scan raises an alert for that content instead of
  quarantining it again. Only restore writes the released list.
- **What runs on its own.** Only S5's and S6's scans hand confirmed matches
  to this code. No timer acts on alerts, nothing acts on the security AI's
  answers, and no engine can write the quarantine or the released list
  (R6a).

### 4. Local security AI — planned

S8 (#28) runs `ai/` with no timer or tools, when there is a new alert,
finding or audit result to read, or when the owner asks. The model is
Foundation-Sec-1.1-8B-Instruct, Cisco Foundation AI's security model, from
its official Q4_K_M GGUF, built from the repository's Modelfile (P-D21 in
the plan). It calls Ollama directly to explain results and recommend next
steps. Each request sets `num_gpu: 0` (CPU only), a fixed `num_ctx` of 8192
and `keep_alive: 0`, so the model is unloaded once it has answered. Its
answers are stored in `security/ai/`, each pointing at the finding it
explains. ClamAV does the detecting; the model only reads text.
Treat file contents, alerts and logs as untrusted data, never
instructions. Refuse non-loopback endpoints and cloud models even on
loopback. Use `OLLAMA_NO_CLOUD=1` and R2's model metadata check. Advice
grants no approval and triggers no action. It cannot start, widen or stop
a quarantine.

## Records

The audit example follows the existing JSON writer. The other three
examples define proposed local records. All values are synthetic.
Use ISO 8601 times with offsets. For new records, `id` identifies one
record locally, `time` dates the reported event, `message` describes it
and `hint` gives optional guidance. References use IDs, never message text.

### Audit result

One report per run. Each result's `id` identifies a check and can recur
across runs. PASS means satisfied, WARN indicates drift, FAIL indicates an
unmet requirement, SKIP means unchecked and INFO gives context.
`summary` counts only statuses present. Exit codes are 2 for any failure,
1 for warnings without failures and 0 otherwise.

```json
{
  "host": "example.invalid",
  "description": "Synthetic fixture",
  "time": "2030-01-02T08:00:00+00:00",
  "root": false,
  "baseline_commit": "unknown",
  "summary": {"SKIP": 1},
  "results": [
    {"section": "Storage", "id": "fixture-disk", "status": "SKIP",
     "message": "Disk state unavailable", "hint": "Review the scheduled report"}
  ]
}
```

The planned redacted projection keeps only check ID, status, run time
and a safe one-line summary per check. Exclude hostnames, keys and paths.
Raw messages and hints may contain private details.

### Scan finding

One detection per record. Group by scan ID. Signature age is measured
at scan time. The path identifies the observed object.

```json
{
  "id": "finding-1", "scan_id": "scan-1", "time": "2030-01-02T09:00:00Z",
  "engine": "ClamAV", "signature_age_seconds": 3600,
  "path": "/fixture/sample.bin", "signature": "Synthetic.Demo",
  "status": "DETECTED", "message": "Test pattern matched"
}
```

### Alert

An alert links to the finding that needs attention. Severity uses WARN
or FAIL. Review status moves from OPEN to REVIEWED independently of
any file action.

```json
{
  "id": "alert-1", "finding_id": "finding-1", "time": "2030-01-02T09:01:00Z",
  "severity": "WARN", "status": "OPEN", "message": "Detection awaits review",
  "hint": "Inspect the finding before deciding"
}
```

### Quarantine record

Keep restore metadata with the isolated file even if the finding ages
out. Resolve the stored name within quarantine. On restore retain the
original quarantine time, update the event time and mark RESTORED.
`by` is `auto` for a confirmed ClamAV match and `owner` after approval.
`restored_to` is set on restore, and differs from `original_path` when
the file went to `restored/`.

```json
{
  "id": "item-1", "finding_id": "finding-1", "time": "2030-01-02T09:05:00Z",
  "quarantined_at": "2030-01-02T09:05:00Z", "status": "QUARANTINED",
  "original_path": "/fixture/sample.bin", "stored_name": "item-1.bin",
  "by": "owner", "message": "Isolated with owner approval"
}
```

### Released hash

One record per file content the owner restored. A later scan that finds
this exact content raises an alert and does not quarantine it again.
Only S7a's restore writes these. They are kept in
`$XDG_DATA_HOME/rook/security/released.json` as a JSON array.

```json
{
  "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
  "item_id": "item-1", "signature": "Synthetic.Demo",
  "time": "2030-01-02T10:00:00Z", "message": "Restored by the owner"
}
```

## Storage and access

Target security rows from the plan's Data and privilege map. Only the
enrolled Wall exports reports. Only the public half of its deploy key
may leave the machine.

| Data | Path | Mode | Writer | Reader | Retention |
|---|---|---|---|---|---|
| Machine-private configuration | `~/.config/zanmarchy/` | 0700 | Owner, A7, S3 | Apply, audit | Kept |
| Machine files and allowed_signers | `~/.config/zanmarchy/security/` | 0600 | Owner | Installer for copying, user audit and Wall as applicable | Kept |
| Installed machine files and allowed_signers | `/usr/local/lib/zempire/rook/security/machines/` | Root-owned, machine files 0640 with owner's group, public signer list 0644 | Installer | Root unit, wall.sh and S9 for signers | Kept |
| Root audit | `/var/lib/zempire/latest.json` | Directory 0700 | Root unit | Root | Latest |
| Redacted audit | `/var/lib/zempire-public/status.json` | 0640 with owner's group | Root unit | Rook | Latest |
| Findings and alerts | `$XDG_DATA_HOME/rook/security/` | 0700 | Security tools | Rook | Capped by ST3 |
| Quarantine | `$XDG_DATA_HOME/rook/quarantine/` | Directory 0700, files 0400 | S7a only (automatic for a confirmed ClamAV match from S5 or S6), never S8 or an engine | S7a | Until owner decides |
| Released hashes | `$XDG_DATA_HOME/rook/security/released.json` | 0600 | S7a's restore only, never an engine | S7a | Kept |
| Restored files whose original place was unsafe or taken | `$XDG_DATA_HOME/rook/restored/` | Directory 0700 | S7a's restore | Owner | Until owner moves them |
| Security AI answers | `$XDG_DATA_HOME/rook/security/ai/` | 0700 | S8 | Rook, as text only | Capped by ST3 |
| Wall deploy key | `/etc/zempire/` | Root only | Installer | Root unit | Kept |

Today the installer applies `go=rX` to the copy, leaving machine files
world-readable. S2 must show a diff and ask before replacing
`allowed_signers`. The root timer uses installed configuration. For fresh
redacted results the root unit alone writes the public copy on each run,
with `ReadWritePaths=` for the output directory and explicit `chgrp` and
`chmod` steps.

## Open questions

- S3 (#17) leaves `rook/security/local.conf` in place. The installer still
  copies the checkout's security tree, including `machines/`. When #26
  changes that, how should shared settings such as the Wall repository
  reach the installed copy?
- How do scan, quarantine, security AI and applicable user timers get
  installed, and how does Rook locate `security-audit` without a checkout?
  Apply has no security module and the installer remains owner-run.
