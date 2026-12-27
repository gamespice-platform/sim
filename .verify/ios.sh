#!/bin/bash
set -euo pipefail
exec > >(tee "$RUNNER_TEMP/step-$1.log") 2>&1
MODE="$1"; P="$RUNNER_TEMP/ios-$MODE"; G="$RUNNER_TEMP/Godot.app/Contents/MacOS/Godot"
bash .verify/project.sh "$P"
if [ "$MODE" = simulator ]; then
    # The shipped entry is the device dylib; a simulator needs its own slice, so this check packs both.
    x="$P/addons/gs_sim/bin/gs_sim.xcframework"
    xcodebuild -create-xcframework -library addons/gs_sim/bin/ios-arm64/libgs_sim.dylib -library rust/target/x86_64-apple-ios/release/libgs_sim.dylib -output "$x"
    sed -i '' -E 's#^(ios[^=]*= *)"[^"]*"#\1"res://addons/gs_sim/bin/gs_sim.xcframework"#' "$P/addons/gs_sim/gs_sim.gdextension"
    grep ios "$P/addons/gs_sim/gs_sim.gdextension"
fi
perl -e 'alarm 300; exec @ARGV' "$G" --headless --path "$P" --import || true
mkdir -p "$P-out"
perl -e 'alarm 600; exec @ARGV' "$G" --headless --path "$P" --export-debug iOS "$P-out/check.ipa"
ls "$P-out"
sdk=iphoneos; arch=arm64
[ "$MODE" = simulator ] && { sdk=iphonesimulator; arch=x86_64; }
xcodebuild -project "$P-out/check.xcodeproj" -scheme check -sdk "$sdk" -configuration Debug CODE_SIGNING_ALLOWED=NO ARCHS="$arch" -derivedDataPath "$P-dd" build > "$P.log" 2>&1 || { grep -E 'error|warning: ignoring' "$P.log" | head -30; tail -20 "$P.log"; exit 1; }
app="$(find "$P-dd" -name '*.app' -type d | head -1)"
find "$app" | grep -i gs_sim | head
otool -L "$app/check" | grep -i gs_sim || true
if [ "$MODE" = device ]; then echo DEVICE_BUILD_OK; exit 0; fi
udid="$(xcrun simctl list devices available | grep -m1 'iPhone' | grep -oE '[0-9A-F-]{36}')"
xcrun simctl boot "$udid"; xcrun simctl bootstatus "$udid" -b >/dev/null
xcrun simctl install "$udid" "$app"
xcrun simctl launch --console-pty "$udid" net.gamespice.gssimcheck > "$P.run" 2>&1 &
# Godot's print() on iOS does not reach the launch console, so the scene also writes the line to user://.
data="$(xcrun simctl get_app_container "$udid" net.gamespice.gssimcheck data)"
for _ in $(seq 60); do find "$data" -name gssim.txt | grep -q . && break; sleep 3; done
sleep 3
find "$data" -name gssim.txt -exec cat {} + >> "$P.run" || true
xcrun simctl io "$udid" screenshot "$RUNNER_TEMP/sim.png" || true
grep -E 'GSSIM_CHECK|ERROR|gs_sim|Godot Engine' "$P.run" | head -30 || true
grep -E 'GSSIM_CHECK classes=[1-9][0-9]* instantiated=true' "$P.run"
