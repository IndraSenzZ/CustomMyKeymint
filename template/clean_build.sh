#!/system/bin/sh
# Clean Build Type: strip userdebug/eng traces from ro.build.flavor and ro.build.fingerprint,
# and the -dirty suffix from build strings.
#
# Ported from Specter (lib/props.sh spoof_build_props, GPL-3.0, see THIRD_PARTY_LICENSES).
# The original only trimmed a trailing "userdebug"/"eng"; in a fingerprint the build type sits
# in the middle (...:userdebug/test-keys), so it is replaced there instead.
#
# Usage: clean_build.sh apply | get | set 0|1
# The changes are made with resetprop -n (memory only): switching off and rebooting undoes them.

OMK_DIR="${OMK_DIR:-/data/adb/omk}"
FLAG="$OMK_DIR/clean_build.conf"

if [ -z "$RP" ]; then
  for _b in /data/adb/ksu/bin/resetprop /data/adb/magisk/resetprop /data/adb/ap/bin/resetprop; do
    [ -x "$_b" ] && { RP="$_b"; break; }
  done
  [ -n "$RP" ] || RP=$(command -v resetprop 2>/dev/null)
fi

is_on() { [ "$(head -n 1 "$FLAG" 2>/dev/null)" = "1" ]; }

# $1 = property, $2 = new value
put() {
  [ -n "$2" ] && [ "$(getprop "$1" 2>/dev/null)" != "$2" ] && "$RP" -n "$1" "$2" >/dev/null 2>&1
}

apply() {
  [ -n "$RP" ] || { echo "resetprop not found" >&2; return 1; }

  _v=$(getprop ro.build.flavor 2>/dev/null)
  case "$_v" in
    *-userdebug) put ro.build.flavor "${_v%-userdebug}-user" ;;
    *-eng) put ro.build.flavor "${_v%-eng}-user" ;;
  esac

  _v=$(getprop ro.build.fingerprint 2>/dev/null)
  case "$_v" in
    *:userdebug/*|*:eng/*)
      put ro.build.fingerprint "$(printf '%s' "$_v" | sed 's#:userdebug/#:user/#; s#:eng/#:user/#')"
      ;;
  esac

  for _p in ro.build.display.id ro.build.description ro.build.version.incremental \
      ro.bootimage.build.version.incremental ro.system.build.version.incremental \
      ro.vendor.build.version.incremental ro.odm.build.version.incremental \
      ro.product.build.version.incremental ro.system_ext.build.version.incremental; do
    _v=$(getprop "$_p" 2>/dev/null)
    case "$_v" in *-dirty) put "$_p" "${_v%-dirty}" ;; esac
  done
  return 0
}

case "${1:-apply}" in
  get)
    if is_on; then echo 1; else echo 0; fi
    ;;
  set)
    case "${2:-}" in 0|1) ;; *) echo "usage: $0 set 0|1" >&2; exit 2 ;; esac
    mkdir -p "$OMK_DIR" 2>/dev/null
    printf '%s\n' "$2" > "$FLAG" || exit 1
    chmod 0600 "$FLAG" 2>/dev/null
    if [ "$2" = "1" ]; then apply || exit 1; fi
    echo ok
    ;;
  apply)
    if is_on; then apply || exit 1; fi
    ;;
  *)
    echo "usage: $0 apply|get|set 0|1" >&2
    exit 2
    ;;
esac
exit 0
