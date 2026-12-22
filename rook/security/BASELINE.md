# Security baseline

Every machine should meet these. The threats that matter most here are
**account theft** (someone gets into Stripe, GitHub, Vercel, Supabase, DNS) and
**supply-chain attacks** (a malicious package or script runs on your machine
and steals your logins). Classic viruses matter less.

Settings for each rule live in `baseline.conf`; machine differences in `~/.config/zanmarchy/security/`.

## 1. Full-disk encryption
**Rule:** The Linux system is on a LUKS-encrypted disk. Any Windows partition is
BitLocker-encrypted. Swap is encrypted or in RAM.
**Why:** A stolen or discarded machine gives up nothing without the passphrase,
including the browser sessions and tokens that unlock your accounts.
**Checked:** `checks/01-disk-encryption.sh`

## 2. Hardware security keys
**Rule:** FIDO2 tooling is installed. SSH and commit signing use a key that lives
on a YubiKey (type `sk-…`). Every critical account has two security keys
registered (one kept off-site) and no SMS fallback.
**Why:** A security key can't be phished or copied by malware. It's the single
strongest protection against account theft.
**Checked:** `checks/02-security-keys.sh` plus `docs/checklists/accounts.md` (manual)

## 3. Password manager and unique passwords
**Rule:** All passwords live in one password manager, each unique. Recovery codes
are stored offline. The accounts checklist is reviewed at least every 90 days.
**Why:** One leaked password must not unlock a second account.
**Checked:** Manual (`docs/checklists/`); the audit only checks the review date.

## 4. Updates
**Rule:** Full system upgrade at least weekly (WARN after 7 days, FAIL after 21),
run by an automatic weekly routine. Reboot after kernel updates.
**Why:** Most real-world attacks use bugs that already have a fix.
**Checked:** `checks/04-updates.sh`

## 5. Package discipline
**Rule:** pacman verifies package signatures. Only the core, extra, multilib and
omarchy repositories are used. Everything installed is in `dotfiles/.config/apps`, and
every AUR package is a deliberate, reviewed choice. Unfamiliar code runs in a
throwaway container, not on the host.
**Why:** AUR packages and project install scripts run with your permissions (or
root). This is how supply-chain attacks get in.
**Checked:** `checks/05-packages.sh` plus `docs/workflows/`

## 6. Boot chain
**Rule:** Secure Boot is on with your own keys. Firmware has an admin password.
The boot partition is readable by root only.
**Why:** Without these, someone with a few minutes of physical access can replace
the bootloader and capture your disk passphrase the next time you type it.
On dual-boot machines it also stops Windows-side malware from tampering with Linux's boot.
**Checked:** `checks/06-boot-chain.sh`

## 7. Encrypted backups
**Rule:** Daily encrypted backup to a location off this machine; restore tested
monthly.
**Why:** Recovery from theft, disk failure or ransomware. An untested backup is a guess.
**Checked:** `checks/07-backups.sh` (reads the dates the backup routine records)

## 8. Network and monitoring
**Rule:** Firewall on and blocking incoming by default. Nothing listens on the
network unless it's on the machine's allowlist. OpenSSH server off unless needed
(keys only). Tailscale SSH only where expected. Results reported centrally.
**Why:** Fewer open doors; and drift on any machine gets noticed.
**Checked:** `checks/08-network.sh`
