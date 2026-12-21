#!/system/bin/sh
# Fix Boot Hash: keep ro.boot.vbmeta.digest and OMK's [trust].vb_hash on the same value.
#
# The TEE probe (boot_hash.dex) and the resolution order are ported from Specter
# (features/boot_hash.sh, GPL-3.0, see THIRD_PARTY_LICENSES). Differences from the original:
# the value is also written to config.toml so attestation and the property always agree, no
# random hash is ever generated, and switching the option off puts the previous vb_hash back.
#
# Usage: boot_hash.sh status | set 0|1 [hex] | refresh | clear-cache | boot | restore
#   set      save the switch and the optional custom hash (empty = auto), then apply
#   refresh  probe the TEE again; apply the result when the switch is on and auto
#   boot     after boot_completed: follow a changed hash (OTA update) when on and auto
#   restore  put the previous vb_hash back (module removal)

MODDIR=${0%/*}
OMK_DIR="${OMK_DIR:-/data/adb/omk}"
CONFIG="${OMK_CONFIG:-/data/misc/keystore/omk/config.toml}"
FLAG="$OMK_DIR/boot_hash.conf"
CUSTOM="$OMK_DIR/boot_hash.custom"
CACHE="$OMK_DIR/boot_hash.cache"
ORIGINAL="$OMK_DIR/boot_hash.original"
APPLIED="$OMK_DIR/boot_hash.applied"
DEX="$MODDIR/boot_hash.dex"
APP_PROCESS="${APP_PROCESS:-/system/bin/app_process}"

if [ -z "$RP" ]; then
  for _b in /data/adb/ksu/bin/resetprop /data/adb/magisk/resetprop /data/adb/ap/bin/resetprop; do
    [ -x "$_b" ] && { RP="$_b"; break; }
  done
  [ -n "$RP" ] || RP=$(command -v resetprop 2>/dev/null)
fi

fail() { echo "$1" >&2; exit 1; }
clean() { printf '%s' "$1" | tr -d ' \r\n\t' | tr '[:upper:]' '[:lower:]'; }

# 64 hex characters.
is_hex64() {
  [ "${#1}" -eq 64 ] || return 1
  case "$1" in *[!0-9a-f]*) return 1 ;; esac
  return 0
}
# A real hash: not all zero.
is_hash() {
  is_hex64 "$1" || return 1
  case "$1" in *[!0]*) return 0 ;; esac
  return 1
}

read_file() { [ -f "$1" ] && clean "$(head -n 1 "$1" 2>/dev/null)"; }
is_on() { [ "$(read_file "$FLAG")" = "1" ]; }
active_prop() { clean "$(getprop ro.boot.vbmeta.digest 2>/dev/null)"; }

save() {
  mkdir -p "$OMK_DIR" 2>/dev/null
  printf '%s\n' "$2" > "$1" || fail "Cannot write $1"
  chmod 0600 "$1" 2>/dev/null
}

probe_tee() {
  [ -f "$DEX" ] && [ -x "$APP_PROCESS" ] || return 1
  if command -v timeout >/dev/null 2>&1; then
    _out=$(CLASSPATH="$DEX" timeout 30 "$APP_PROCESS" / com.dpejoh.specter.Main 2>/dev/null)
  else
    _out=$(CLASSPATH="$DEX" "$APP_PROCESS" / com.dpejoh.specter.Main 2>/dev/null)
  fi
  _out=$(clean "$_out")
  is_hash "$_out" || return 1
  save "$CACHE" "$_out"
  printf '%s' "$_out"
}

config_vb_hash() {
  awk '
    /^[[:space:]]*\[/ { in_trust = ($0 ~ /^[[:space:]]*\[trust\][[:space:]]*(#.*)?$/); next }
    in_trust && /^[[:space:]]*vb_hash[[:space:]]*=/ {
      v = $0; sub(/^[^=]*=[[:space:]]*"/, "", v); sub(/".*/, "", v); print v; exit
    }
  ' "$CONFIG" 2>/dev/null
}

# Rewrite only the vb_hash line of [trust]; the copy keeps the file's owner and mode.
write_config() {
  [ -f "$CONFIG" ] || fail "config.toml not found; let OMK start once, then try again"
  grep -Eq '^[[:space:]]*\[trust\]' "$CONFIG" || fail "config.toml has no [trust] section"
  _tmp="$CONFIG.boothash.$$"
  cp -p "$CONFIG" "$_tmp" || fail "Cannot copy config.toml"
  if awk -v value="$1" '
    function emit() { print "vb_hash = \"" value "\""; done = 1 }
    /^[[:space:]]*\[/ {
      if (in_trust && !done) emit()
      in_trust = ($0 ~ /^[[:space:]]*\[trust\][[:space:]]*(#.*)?$/)
      print; next
    }
    in_trust && /^[[:space:]]*vb_hash[[:space:]]*=/ { if (!done) emit(); next }
    { print }
    END { if (in_trust && !done) emit() }
  ' "$CONFIG" > "$_tmp" && [ -s "$_tmp" ]; then
    mv -f "$_tmp" "$CONFIG" || { rm -f "$_tmp"; fail "Cannot replace config.toml"; }
  else
    rm -f "$_tmp"
    fail "Cannot update config.toml"
  fi
}

apply_hash() {
  [ -n "$RP" ] || fail "resetprop not found"
  _previous=$(config_vb_hash)
  # Remember the value from before the switch was turned on, once.
  [ -f "$ORIGINAL" ] || save "$ORIGINAL" "${_previous:-auto}"
  [ "$_previous" = "$1" ] || write_config "$1"
  save "$APPLIED" "$1"
  "$RP" -n ro.boot.vbmeta.digest "$1" >/dev/null 2>&1
  [ "$(active_prop)" = "$1" ] || fail "resetprop could not set ro.boot.vbmeta.digest"
}

do_restore() {
  if [ -f "$ORIGINAL" ] && [ -f "$CONFIG" ]; then
    # Leave a value alone when something else changed it since.
    if [ "$(config_vb_hash)" = "$(read_file "$APPLIED")" ]; then
      write_config "$(read_file "$ORIGINAL")"
    fi
  fi
  rm -f "$ORIGINAL" "$APPLIED"
}

# Sets HASH and SOURCE for the auto mode. A fresh TEE answer wins over the cache.
resolve_auto() {
  HASH=$(probe_tee) && { SOURCE=tee; return 0; }
  HASH=$(read_file "$CACHE")
  is_hash "$HASH" && { SOURCE=cache; return 0; }
  HASH=$(active_prop)
  is_hash "$HASH" && { SOURCE=property; return 0; }
  return 1
}

case "${1:-}" in
  status)
    if is_on; then echo "enabled=1"; else echo "enabled=0"; fi
    echo "custom=$(read_file "$CUSTOM")"
    echo "active=$(active_prop)"
    echo "cached=$(read_file "$CACHE")"
    ;;
  set)
    case "${2:-}" in 0|1) ;; *) fail "usage: $0 set 0|1 [hex]" ;; esac
    _custom=$(clean "${3:-}")
    [ -z "$_custom" ] || is_hex64 "$_custom" || fail "Boot hash must be 64 hex characters"
    if [ "$2" = "1" ]; then
      if [ -n "$_custom" ]; then
        HASH=$_custom; SOURCE=custom
      else
        resolve_auto || fail "Boot hash unavailable: the TEE returned none and there is no existing value"
      fi
      apply_hash "$HASH"
    else
      SOURCE=off
      do_restore
    fi
    save "$CUSTOM" "$_custom"
    save "$FLAG" "$2"
    echo "ok $SOURCE"
    ;;
  refresh)
    HASH=$(probe_tee) || fail "The TEE did not return a boot hash"
    if is_on && [ -z "$(read_file "$CUSTOM")" ]; then apply_hash "$HASH"; fi
    echo "ok tee"
    ;;
  clear-cache)
    rm -f "$CACHE"
    echo ok
    ;;
  boot)
    is_on || exit 0
    [ -z "$(read_file "$CUSTOM")" ] || exit 0
    HASH=$(probe_tee) || exit 0
    [ "$HASH" = "$(config_vb_hash)" ] && exit 0
    apply_hash "$HASH"
    echo "boot hash changed; attestation follows after the next reboot"
    ;;
  restore)
    do_restore
    ;;
  *)
    fail "usage: $0 status|set|refresh|clear-cache|boot|restore"
    ;;
esac
exit 0
