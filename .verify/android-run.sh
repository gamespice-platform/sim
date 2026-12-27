#!/bin/bash
set -x
run() {
    adb uninstall net.gamespice.gssimcheck >/dev/null 2>&1
    adb install "$1" || exit 1
    adb logcat -c
    adb shell monkey -p net.gamespice.gssimcheck -c android.intent.category.LAUNCHER 1
    for _ in $(seq 40); do adb logcat -d | grep -q GSSIM_CHECK && break; sleep 3; done
    adb logcat -d > "$2"
    grep -E 'GSSIM_CHECK| (godot|Godot|GodotEngine|AndroidRuntime|DEBUG|linker|libc|nativeloader) *:' "$2" | head -150
}
run "$2" "$RUNNER_TEMP/control.logcat"
run "$1" "$RUNNER_TEMP/check.logcat"
grep -E 'GSSIM_CHECK classes=[1-9][0-9]* instantiated=true' "$RUNNER_TEMP/check.logcat"
