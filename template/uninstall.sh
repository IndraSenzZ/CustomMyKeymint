#!/system/bin/sh

# KernelSU runs this script before removing the module directory. Keep the
# cleanup limited to OMK's two persistent roots; disabling a module must not
# remove data.
# Hand the ROM's own spoof settings back (PixelProps / pihooks / entryhooks) before anything is
# removed: the backup lives under /data/adb/omk. Safe on every manager, so it runs first.
if [ -f "${0%/*}/rom_spoof_block.sh" ]; then
  sh "${0%/*}/rom_spoof_block.sh" restore >/dev/null 2>&1 || true
fi

# Put the previous vb_hash back (matters on Magisk, where OMK's data directory is kept).
if [ -f "${0%/*}/boot_hash.sh" ]; then
  sh "${0%/*}/boot_hash.sh" restore >/dev/null 2>&1 || true
fi

case "${KSU:-}" in
  true|1) ;;
  *) exit 0 ;;
esac

remove_omk_directory() {
  target="$1"
  case "$target" in
    /data/adb/omk|/data/misc/keystore/omk|/data/adb/rkp_mfr_auto) ;;
    *)
      echo "[oh_my_keymint] refusing unexpected cleanup path: $target" >&2
      return 1
      ;;
  esac

  if [ -e "$target" ] || [ -L "$target" ]; then
    if ! rm -rf "$target"; then
      echo "[oh_my_keymint] failed to remove $target" >&2
      return 1
    fi
  fi
}

status=0
remove_omk_directory /data/adb/omk || status=1
remove_omk_directory /data/misc/keystore/omk || status=1
remove_omk_directory /data/adb/rkp_mfr_auto || status=1
exit "$status"
