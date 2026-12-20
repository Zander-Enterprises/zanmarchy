# Secure Boot + BitLocker

**Why:** the boot files (Limine, kernel, initramfs) sit on an unencrypted
partition. Someone with a few minutes at the PC could swap one for a copy that
records your disk passphrase. Secure Boot makes the firmware refuse anything
not signed by you (or, for Windows, Microsoft). BitLocker encrypts the Windows
partition, which today anyone can read by booting a USB stick.

**Order matters:** Secure Boot first, BitLocker second. BitLocker records the
Secure Boot setup when it's turned on; changing Secure Boot afterwards makes
Windows ask for the recovery key.

The BIOS menu names below are from an ASUS ROG board; other makers use similar
ones. Time: about 30 minutes, two restarts.

## 1. In Linux, before restarting

```
sudo rook/security/bin/setup-secure-boot prepare
```

Installs `sbctl`, creates your keys, backs up the boot files to
`/var/lib/zempire/boot-backup/<time>/`, turns on Limine's config protection,
rebuilds the boot entries and signs Limine. Near the end it must show:

```
✓ /boot/EFI/limine/limine_x64.efi is signed
✓ /boot/EFI/Linux/omarchy_linux.efi is signed      (one line per kernel image)
This boot came from: Boot000X* Limine ... \EFI\limine\limine_x64.efi ...
Ready for the BIOS. Next: ...
```

If it prints a `Problem:` line or `Don't go into the BIOS yet`, stop and ask:
nothing in the firmware has changed yet. (Omarchy's kernel images are started
by the firmware's own signature check, so every one in `EFI/Linux` must be
signed; and only `limine_x64.efi` is signed, not Limine's fallback copy
`EFI/BOOT/BOOTX64.EFI`, so the PC must boot through the Limine entry.)

## 2. In the BIOS (restart, press Delete, then F7 for Advanced Mode)

1. **Boot → Secure Boot → OS Type:** `Windows UEFI mode`
2. **Boot → Secure Boot → Key Management → Clear Secure Boot Keys:** Yes.
   This puts the firmware in *Setup Mode*: it accepts the next keys it's given.
3. **Main → Security → Administrator Password:** set one and store it in your
   password manager. Without it, anyone at the keyboard can switch Secure Boot
   off again. (Forgotten? Clearing the CMOS resets it on this board.)
4. **F10** to save. Boot into Linux.

## 3. In Linux again

```
sudo rook/security/bin/setup-secure-boot enroll
```

It first re-checks the same three things (Limine signed, kernel images signed,
booted through `limine_x64.efi`) and refuses if any fails. Then it hands the
firmware your keys plus Microsoft's and prints `sbctl status`
(`Setup Mode: ✓ Disabled`). Restart, boot Linux once, then:

```
sudo rook/security/bin/setup-secure-boot status
```

It should show `Secure Boot: on`, `Setup Mode: no`, and `✓` for Limine and
every `EFI/Linux` file (`✗` on `EFI/Microsoft/*` and `EFI/BOOT/BOOTX64.EFI`
is expected). Then start Windows from the Limine menu and check
Win+R → `msinfo32` → **Secure Boot State: On**.

## 4. In Windows: BitLocker

Check the edition first: Settings → System → About → **Edition**. BitLocker
needs **Pro**. On Home, stop and ask (the options are a Pro upgrade or
VeraCrypt).

1. Start Windows the way you'll always start it: **from the Limine menu**.
   BitLocker remembers the boot path; switching between Limine and the BIOS
   boot menu (F8) later makes it ask for the recovery key.
2. Control Panel → **BitLocker Drive Encryption** → C: → **Turn on BitLocker**.
3. Recovery key: choose **Save to your Microsoft account**, and also copy the
   48-digit key into your password manager. Never save it as a file on this PC.
4. **Encrypt entire drive**, **New encryption mode**, run the system check, restart.
5. Encryption carries on in the background; the PC is usable meanwhile.

## 5. Back in Linux: confirm

```
sudo systemctl start zempire-audit.service
rook/security/bin/zempire-wall
```

`secure-boot` and `bitlocker` should no longer be in the failing list.

## If something goes wrong

| What you see | What to do |
|---|---|
| Linux won't start, "Security violation" / red screen | BIOS → Boot → Secure Boot → OS Type `Other OS` (turns Secure Boot off). Boot, run `sudo setup-secure-boot status`: any `✗` on Limine or an `EFI/Linux` file is the cause; `sudo limine-update` rebuilds and re-signs them. Ask before turning Secure Boot back on. |
| Linux won't start even with Secure Boot off | Boot a snapshot from the Limine menu, or the Omarchy USB. The files from before `prepare` are in `/var/lib/zempire/boot-backup/<time>/` with their full paths: `sudo cp -a /var/lib/zempire/boot-backup/<time>/. /` puts them back, then `sudo limine-update`. Last resort; ask first. |
| `enroll` says "isn't in Setup Mode" | If you already ran `enroll`, that's expected: restart. Otherwise clear the keys in the BIOS again (step 2.2). |
| Limine says the config checksum doesn't match | Someone (or something) edited `limine.conf` without re-enrolling. If it was you: boot with Secure Boot off as above, run `sudo limine-update`. If not, treat it as tampering. |
| Black screen, no BIOS picture | The graphics card's firmware was rejected. Clear the CMOS (board manual), which resets Secure Boot keys. |
| Windows asks for the BitLocker recovery key | Expected once after a BIOS or boot-path change. Enter it from your password manager. If it asks again after a Limine update, that's likely BitLocker tying itself to Limine's exact file (it can't use Microsoft's Secure Boot binding when Limine is in the chain): note when it happens and ask. |

## Afterwards

- Kernel and Limine updates sign themselves: limine-update re-enrolls the
  config checksum and signs Limine; sbctl's mkinitcpio hook signs each new
  kernel image. `boot-branding` (the boot logo) rebuilds the initramfs through
  the same hooks. The daily audit checks Limine and the kernel images are
  still signed (`limine-signed`, `uki-signed`); after the first kernel update,
  run `sudo setup-secure-boot status` once to see it for yourself.
- Snapshot boot entries (limine-snapper-sync) made before `prepare` may not be
  signed. Not checked yet on the real machine: if `prepare` lists snapshot
  images as unsigned, stop and ask. To boot an unsigned one later, turn Secure
  Boot off first.
- Editing `limine.conf` by hand breaks booting under Secure Boot. Edit
  `/etc/default/limine` instead and run `sudo limine-update`.
