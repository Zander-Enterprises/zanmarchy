# 1. Full-disk encryption: LUKS on Linux, BitLocker on any Windows partition.
# Read-only. Sourced by bin/security-audit, which calls run_check.

run_check() {
  section "1. Disk encryption"

  # The device / is mounted from, e.g. "/dev/mapper/omarchy_root[/@]" (the
  # bracket is the btrfs subvolume). `lsblk -s` lists the layers beneath it;
  # one of them is "crypt" when LUKS is in use.
  local root_dev
  root_dev=$(findmnt -no SOURCE / | sed 's/\[.*\]$//')
  if lsblk -nso TYPE "$root_dev" 2>/dev/null | grep -qx crypt; then
    result PASS luks-root "Linux root filesystem is encrypted with LUKS ($root_dev)"

    # LUKS version and key-derivation settings are only readable as root.
    local luks_part
    luks_part=$(lsblk -nslpo NAME,FSTYPE "$root_dev" | awk '$2 == "crypto_LUKS" { print $1; exit }')
    if ! is_root; then
      result SKIP luks-version "LUKS version and key settings (needs sudo)"
    elif [[ -n $luks_part ]]; then
      local dump version pbkdf
      # --disable-locks: reading the header needs no lock, and the timer's
      # sandbox can't create one (/run is read-only there).
      dump=$(cryptsetup --disable-locks luksDump "$luks_part" 2>/dev/null)
      version=$(awk '/^Version:/ { print $2; exit }' <<<"$dump")
      pbkdf=$(awk '/PBKDF:/ { print $2; exit }' <<<"$dump")
      if [[ -z $version ]]; then
        result SKIP luks-version "Couldn't read the LUKS header of $luks_part"
      elif [[ $version == 2 && $pbkdf == argon2id ]]; then
        result PASS luks-version "LUKS2 with argon2id (modern, slow to brute-force)"
      else
        result WARN luks-version "LUKS version ${version:-?}, key derivation ${pbkdf:-?}" \
          "LUKS2 with argon2id resists passphrase guessing far better"
      fi
    fi
  elif [[ $REQUIRE_LUKS_ROOT == yes ]]; then
    result FAIL luks-root "Linux root filesystem is NOT encrypted ($root_dev)" \
      "Anyone holding the disk can read everything. Fixing this means reinstalling with encryption."
  fi

  # Swap holds copies of memory. zram lives in RAM (gone at power-off); a swap
  # file or partition must sit on an encrypted device.
  local swap_dev backing
  while read -r swap_dev; do
    [[ -z $swap_dev || $swap_dev == /dev/zram* ]] && continue
    backing=$swap_dev
    if [[ -f $swap_dev ]]; then
      backing=$(findmnt -no SOURCE -T "$swap_dev" | sed 's/\[.*\]$//')
    fi
    if lsblk -nso TYPE "$backing" 2>/dev/null | grep -qx crypt; then
      result PASS swap "Swap $swap_dev is encrypted"
    else
      result FAIL swap "Swap $swap_dev is not encrypted" \
        "Memory contents (including passwords) can land on disk in the clear"
    fi
  done < <(swapon --show=NAME --noheadings 2>/dev/null)

  # Windows partitions. BitLocker volumes show up with filesystem "BitLocker";
  # a plain "ntfs" partition is readable by anyone with the disk. NTFS
  # partitions under WINDOWS_MIN_SIZE_GB are Windows' recovery partition.
  local name fstype size found=no partitions
  if ! partitions=$(lsblk -bnrpo NAME,FSTYPE,SIZE 2>/dev/null) || [[ -z $partitions ]]; then
    result SKIP bitlocker "Couldn't list the partitions to look for Windows"
    return
  fi
  while read -r name fstype size; do
    if [[ $fstype == BitLocker ]]; then
      found=yes
      result PASS bitlocker "Windows partition $name is BitLocker-encrypted"
    elif [[ $fstype == ntfs ]] && ((size >= WINDOWS_MIN_SIZE_GB * 1024 ** 3)); then
      found=yes
      result FAIL bitlocker "Windows partition $name ($((size / 1024 ** 3)) GB) is NOT encrypted" \
        "Turn on BitLocker from Windows (docs/runbooks/secure-boot-bitlocker.md). Linux can currently read all of it."
    fi
  done <<<"$partitions"
  if [[ $found == no ]]; then
    result INFO bitlocker "No Windows partition on this machine"
  fi
}
