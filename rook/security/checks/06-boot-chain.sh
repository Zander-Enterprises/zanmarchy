# 6. Secure Boot and boot-chain protection.
# Read-only. Sourced by bin/security-audit, which calls run_check.

# Reads a one-byte UEFI variable (the first 4 bytes are attributes).
efi_var() {
  od -An -t u1 -j4 -N1 "/sys/firmware/efi/efivars/$1-8be4df61-93ca-11d2-aa0d-00e098032b8c" 2>/dev/null | tr -d ' '
}

run_check() {
  section "6. Boot chain"

  if [[ ! -d /sys/firmware/efi ]]; then
    result SKIP secure-boot "Not booted in UEFI mode (legacy BIOS); Secure Boot unavailable"
    return
  fi

  # Secure Boot: the firmware only starts a bootloader signed with a trusted key,
  # so a tampered bootloader (which could steal the LUKS passphrase) won't run.
  if [[ $(efi_var SecureBoot) == 1 ]]; then
    result PASS secure-boot "Secure Boot is on"
  elif [[ $REQUIRE_SECURE_BOOT == yes ]]; then
    result FAIL secure-boot "Secure Boot is off" \
      "Someone with a few minutes at the machine could swap the bootloader. See docs/runbooks/secure-boot-bitlocker.md"
  fi

  # Setup Mode means the firmware will accept anyone's keys.
  if [[ $(efi_var SetupMode) == 1 ]]; then
    result WARN setup-mode "Firmware is in Secure Boot Setup Mode (accepts new keys from anyone)"
  fi

  # Limine checks the boot images against checksums in limine.conf; only with
  # config enrollment does it also refuse an edited limine.conf.
  if [[ -f /etc/default/limine ]]; then
    if grep -Eq '^[[:space:]]*ENABLE_ENROLL_LIMINE_CONFIG="?yes"?[[:space:]]*$' /etc/default/limine; then
      result PASS limine-config "Limine refuses an edited limine.conf (config checksum enrolled)"
    else
      result WARN limine-config "Limine would boot an edited limine.conf" "setup-secure-boot prepare turns this on"
    fi
  fi

  # Once our keys are in charge, the firmware only starts Limine and the
  # kernel images (UKIs in EFI/Linux, chainloaded by Limine) if they're still
  # signed. sbctl lists every EFI file; Microsoft's and Limine's unused
  # fallback copy (EFI/BOOT/BOOTX64.EFI) are expected to show as not signed.
  if command -v sbctl >/dev/null && [[ -d /var/lib/sbctl/keys ]]; then
    if ! is_root; then
      result SKIP limine-signed "Limine and kernel image signatures (needs sudo)"
    else
      local verify unsigned_ukis
      verify=$(sbctl verify 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g')
      if grep -qiF 'limine/limine_x64.efi is signed' <<<"$verify"; then
        result PASS limine-signed "Limine is signed with this machine's Secure Boot key"
      else
        result FAIL limine-signed "Limine is NOT signed: with Secure Boot on, Linux won't start" \
          "sudo limine-update (or run setup-secure-boot prepare)"
      fi
      unsigned_ukis=$(grep -i '/EFI/Linux/.* is not signed$' <<<"$verify" | sed 's|^[^/]*||; s| is not signed$||' | paste -sd' ' || true)
      if [[ -n $unsigned_ukis ]]; then
        result FAIL uki-signed "Kernel images NOT signed (won't start with Secure Boot on): $unsigned_ukis" \
          "sudo limine-update (rebuilds and signs them), then sudo sbctl verify"
      elif grep -qi '/EFI/Linux/.* is signed$' <<<"$verify"; then
        result PASS uki-signed "Kernel images (UKIs) are signed with this machine's Secure Boot key"
      fi
    fi
  fi

  # The boot partition holds the kernel and initramfs; nobody but root should read it.
  if findmnt -no OPTIONS /boot 2>/dev/null | grep -q 'fmask=0077'; then
    result PASS esp-permissions "Boot partition is readable by root only"
  elif findmnt /boot &>/dev/null; then
    result WARN esp-permissions "Boot partition is readable by all users" "Mount it with fmask=0077,dmask=0077"
  fi

  if [[ -e /dev/tpmrm0 ]]; then
    result INFO tpm "TPM2 chip present (can later tie disk unlocking to an untampered boot)"
  fi

  if efibootmgr 2>/dev/null | grep -i 'Windows Boot Manager' >/dev/null; then
    result INFO dual-boot "Dual-boot with Windows: Windows can write to the shared boot partition" \
      "Secure Boot + BitLocker on Windows protect both sides: docs/runbooks/secure-boot-bitlocker.md"
  fi

  result INFO firmware-password "Set a firmware (BIOS) admin password; can't be checked from Linux" \
    "Without it, anyone at the keyboard can turn Secure Boot off"
}
