#!/bin/bash
set -x
adb install "$1" || exit 1
adb logcat -c
adb shell monkey -p net.gamespice.gssimcheck -c android.intent.category.LAUNCHER 1
for _ in $(seq 40); do adb logcat -d | grep -q GSSIM_CHECK && break; sleep 3; done
adb logcat -d | grep -E 'GSSIM_CHECK|godot|FATAL|dlopen|gs_sim' | head -40
adb logcat -d | grep -E 'GSSIM_CHECK classes=[1-9][0-9]* instantiated=true'
