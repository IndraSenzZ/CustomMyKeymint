#!/system/bin/sh
# Block ROM-level Play Integrity spoof engines (PixelPropsUtils / pihooks / entryhooks).
#
# Custom ROMs ship their own pixel-prop / pihook / entryhook spoofers that fight the module's PIF
# spoof: they re-set Build.* on every boot, corrupt the attestation chain, and the extra hooks can
# be detected. This switches the ROM engines off so only one fingerprint spoof is active.
#
# Ported from AlwaysStrong (module/rom_spoof_block.sh, GPL-3.0). Differences from the original:
# the switch is stored in /data/adb/omk/rom_spoof_block.conf (Tools -> Block ROM spoof), off by default, every
# value that is overwritten is backed up first, and turning the switch off (or removing the
# module) puts the ROM's own values back.
#
# Usage: rom_spoof_block.sh [props|settings|restore|get|set 0|1]
#   props     (default) from post-fs-data: disable the prop based engines with resetprop
#   settings  after boot_completed: clear the Settings.Secure spoof config (ProjectInfinity-X A16/A17)
#   restore   put the ROM's own values back (switch off, or module removal)
#   get       print 1 or 0
#   set 0|1   save the switch and apply it now; a reboot completes the change

OMK_DIR="${OMK_DIR:-/data/adb/omk}"
FLAG="$OMK_DIR/rom_spoof_block.conf"
BK_PROPS="$OMK_DIR/rom_prop_backup"
BK_SECURE="$OMK_DIR/rom_secure_backup"
GMS_PROPS_FILE="${GMS_PROPS_FILE:-/data/system/gms_certified_props.json}"

RP=""
for _b in /data/adb/ksu/bin/resetprop /data/adb/magisk/resetprop /data/adb/ap/bin/resetprop; do
  [ -x "$_b" ] && { RP="$_b"; break; }
done
[ -n "$RP" ] || RP=$(command -v resetprop 2>/dev/null)

# Off unless the file says 1: the switch must be turned on on purpose.
is_on() { [ "$(head -n 1 "$FLAG" 2>/dev/null)" = "1" ]; }

prop_listed() { "$RP" 2>/dev/null | grep -qF "[$1]:"; }
prop_val() { "$RP" "$1" 2>/dev/null; }

# The toggles to force off and the value that means "off". On Infinity-X they read with a default
# of TRUE, so an ABSENT prop means the ROM spoof is ON: they must be SET, never deleted.
# persist.sys.pixelprops.gms is the master switch (GMS Build spoof + keybox attestation hooks),
# persist.sys.pixelprops the general Pixel-props spoof, .all the Android 15 master switch.
rom_props() {
  cat <<'EOF'
persist.sys.pihooks.disable.gms_props true
persist.sys.pihooks.disable.gms_key_attestation_block true
persist.sys.entryhooks_enabled false
persist.sys.spoof.gms false
persist.sys.pixelprops false
persist.sys.pixelprops.gms false
persist.sys.pixelprops.gapps false
persist.sys.pixelprops.google false
persist.sys.pixelprops.pi false
persist.sys.pixelprops.qsb false
persist.sys.pixelprops.all false
persist.sys.pixelprops.gphotos false
persist.sys.gameprops.enabled false
persist.sys.pixelprops.vending false
persist.sys.pp.gms false
persist.sys.pp.finsky false
EOF
}

# Only act when a ROM spoof engine (or a spoofing custom ROM) is present. The prop/version list
# follows PlayIntegrityFork's common_setup.sh (osm0sis).
rom_gate() {
  [ -n "$RP" ] || return 1
  "$RP" 2>/dev/null | grep -qE 'persist\.sys\.(pihooks|entryhooks|spoof|pixelprops|pp)' && return 0
  [ -n "$("$RP" ro.aospa.version 2>/dev/null)" ] && return 0
  [ -n "$("$RP" net.pixelos.version 2>/dev/null)" ] && return 0
  [ -n "$("$RP" ro.afterlife.version 2>/dev/null)" ] && return 0
  [ -f "$GMS_PROPS_FILE" ] && return 0
  # ProjectInfinity-X bakes PixelPropsUtils into the framework; its switches default to ON when the
  # prop is absent, so a fresh boot shows no spoof prop to match. Detect the ROM by its identity.
  for _rp in ro.build.display.id ro.build.version.incremental ro.infinity.version; do
    case "$("$RP" "$_rp" 2>/dev/null)" in *[Ii]nfinity*) return 0 ;; esac
  done
  return 1
}

set_persist() {
  # Back up the ROM's own value once, so switching off restores it exactly.
  if [ ! -f "$BK_PROPS/$1" ]; then
    mkdir -p "$BK_PROPS" 2>/dev/null
    if prop_listed "$1"; then
      printf '%s' "$(prop_val "$1")" > "$BK_PROPS/$1"
    else
      printf '%s' "__ABSENT__" > "$BK_PROPS/$1"
    fi
  fi
  "$RP" -n -p "$1" "$2" 2>/dev/null
}

phase_props() {
  rom_props | while read -r p v; do
    [ -n "$p" ] && set_persist "$p" "$v"
  done

  # Wipe LEFTOVER pihook/pixelprops props that were not set above, so the prop table holds no
  # spoof-engine identity markers (e.g. persist.sys.pihooks_MODEL with a spoofed value). The
  # switches set above are skipped: deleting them would drop them back to enabled-by-default.
  KEEP=" $(rom_props | while read -r p _; do printf '%s ' "$p"; done)"
  getprop 2>/dev/null | grep -E '(pihook|pixelprops)' | sed 's/^\[\(.*\)\]:.*/\1/' | \
  while IFS= read -r prop; do
    [ -z "$prop" ] && continue
    case "$KEEP" in *" $prop "*) continue ;; esac
    "$RP" -p --delete "$prop" 2>/dev/null || true
  done
}

# ProjectInfinity-X Android 16/17 moved the spoof to Settings.Secure (PlayIntegritySpoofService /
# AxSpoofManagerService), which resetprop cannot reach. Elsewhere every get is null: a no-op.
phase_settings() {
  command -v settings >/dev/null 2>&1 || return 0

  # Master kill switch of the A16 schema. Its default when the key is ABSENT is "enabled" on
  # non-Pixel devices, so it must be SET to 0, never deleted (a delete re-enables the spoof). The
  # Play Store spoof is the spoofVendingBuild field inside spoof_pif_config and defaults to TRUE.
  _pe=$(settings get secure spoof_pif_enabled 2>/dev/null)
  case "$_pe" in
    0) : ;;
    *)
      mkdir -p "$BK_SECURE" 2>/dev/null
      if [ ! -f "$BK_SECURE/spoof_pif_enabled" ]; then
        case "$_pe" in ''|null) printf '%s' "__ABSENT__" ;; *) printf '%s' "$_pe" ;; esac \
          > "$BK_SECURE/spoof_pif_enabled"
      fi
      settings put secure spoof_pif_enabled 0 2>/dev/null
      ;;
  esac

  # Clear the ROM's spoof config blobs (real keys only), backing up each non-empty value once.
  for k in spoof_pif_config spoof_pif_photos spoof_pif_netflix \
           spoof_pif_snapchat spoof_gameprops_config spoof_trickystore_target \
           spoof_trickystore_keybox spoof_trickystore_patch; do
    v=$(settings get secure "$k" 2>/dev/null)
    [ "$v" = "null" ] && v=""
    [ -n "$v" ] || continue
    mkdir -p "$BK_SECURE" 2>/dev/null
    [ -f "$BK_SECURE/$k" ] || printf '%s' "$v" > "$BK_SECURE/$k"
    settings delete secure "$k" 2>/dev/null
  done
}

# Put the ROM's own values back. A prop is only touched while it still holds the exact "off" value
# written here, so a value the ROM or the user changed since is never clobbered.
do_restore() {
  if [ -d "$BK_PROPS" ] && [ -n "$RP" ]; then
    rom_props | while read -r p v; do
      [ -f "$BK_PROPS/$p" ] || continue
      if [ "$(prop_val "$p")" = "$v" ]; then
        old=$(cat "$BK_PROPS/$p")
        if [ "$old" = "__ABSENT__" ]; then
          "$RP" -p --delete "$p" 2>/dev/null
        else
          "$RP" -n -p "$p" "$old" 2>/dev/null
        fi
      fi
      rm -f "$BK_PROPS/$p"
    done
    rmdir "$BK_PROPS" 2>/dev/null
  fi
  if [ -d "$BK_SECURE" ] && command -v settings >/dev/null 2>&1; then
    for f in "$BK_SECURE"/*; do
      [ -f "$f" ] || continue
      _k="$(basename "$f")"
      _v="$(cat "$f")"
      # "__ABSENT__" marks a key that was unset: restore = delete, so the ROM default returns.
      if [ "$_v" = "__ABSENT__" ]; then
        settings delete secure "$_k" 2>/dev/null
      else
        settings put secure "$_k" "$_v" 2>/dev/null
      fi
      rm -f "$f"
    done
    rmdir "$BK_SECURE" 2>/dev/null
  fi
  return 0
}

MODE="${1:-props}"
case "$MODE" in
  get)
    if is_on; then echo 1; else echo 0; fi
    exit 0
    ;;
  set)
    case "$2" in
      0|1) ;;
      *) echo "usage: $0 set 0|1" >&2; exit 2 ;;
    esac
    mkdir -p "$OMK_DIR" 2>/dev/null
    printf '%s\n' "$2" > "$FLAG"
    chmod 0600 "$FLAG" 2>/dev/null
    if [ "$2" = "1" ]; then
      if rom_gate; then
        phase_props
        phase_settings
      fi
    else
      do_restore
    fi
    echo ok
    exit 0
    ;;
  restore)
    do_restore
    exit 0
    ;;
  props|settings)
    if ! is_on; then
      # Switched off by editing the file by hand: still hand the ROM its own values back.
      if [ -d "$BK_PROPS" ] || [ -d "$BK_SECURE" ]; then do_restore; fi
      exit 0
    fi
    rom_gate || exit 0
    if [ "$MODE" = "settings" ]; then phase_settings; else phase_props; fi
    exit 0
    ;;
  *)
    echo "usage: $0 [props|settings|restore|get|set 0|1]" >&2
    exit 2
    ;;
esac
