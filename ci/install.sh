#!/bin/bash
# Build the native library for one platform and install it where the addon loads it.
#   ci/install.sh [--platform P] [--profile release|debug] [--no-build] [--gdextension-only]
# P is a row of ci/targets.tsv (default: this machine's). Writes
#   addons/gs_sim/bin/<platform>/<library file>
#   addons/gs_sim/gs_sim.gdextension      (every platform whose library is present)
# Both are gitignored: the build is an artifact, never a commit. Without the library the
# addon runs its GDScript twins, so a missing or failed build is never fatal to a game.
# --no-build installs a library already built under rust/target (or $CARGO_TARGET_DIR when set, as cargo does). Cross builds need the rust
# target installed (rustup target add); the workflows do that. Exit 3: no rust/ crate yet.
# macos-universal is one fat dylib: both Apple targets (the row's rust target column lists them, comma
# separated) joined with lipo or llvm-lipo. The workflows pass --no-build and join the libraries the two
# per-arch jobs built; without it both are compiled here, one after the other (macOS only). The .gdextension then points macos.universal and,
# where no per-arch library is installed, macos.arm64 and macos.x86_64 at it.
# --gdextension-only rewrites the .gdextension from what is installed and builds nothing (ci/web.sh).
# The cargo step is the only heavy one: run this under `heavy` (or on a box with cargo).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
PLATFORM=""; PROFILE=release; BUILD=1; INSTALL=1
while [ $# -gt 0 ]; do
    case $1 in
        --platform) PLATFORM="${2:?}"; shift 2 ;;
        --profile) PROFILE="${2:?}"; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --gdextension-only) BUILD=0; INSTALL=0; shift ;;
        *) echo "install.sh: unknown argument '$1'" >&2; exit 2 ;;
    esac
done
case $PROFILE in release|debug) ;; *) echo "install.sh: profile must be release or debug" >&2; exit 2 ;; esac

host_platform() {
    local os arch
    os="$(uname -s)"; arch="$(uname -m)"
    case "$os/$arch" in
        Linux/x86_64) echo linux-x86_64 ;;
        Linux/aarch64|Linux/arm64) echo linux-arm64 ;;
        Darwin/arm64) echo macos-arm64 ;;
        Darwin/x86_64) echo macos-x86_64 ;;
        MINGW*/*|MSYS*/*|CYGWIN*/*) echo windows-x86_64 ;;
        *) echo "install.sh: no platform for $os/$arch" >&2; return 1 ;;
    esac
}

# The linker and flags a phone target needs, exported for cargo. Android: the NDK (ANDROID_NDK_HOME, as
# GitHub's Ubuntu runners set it) at API 24, and 16 KB pages, which Android 15 devices may require.
# iOS: an @rpath install name, so the exported app finds the library inside its own bundle.
phone_env() {
    local t="$1" u ndk bin
    u="$(printf %s "${t//-/_}" | tr "[:lower:]" "[:upper:]")"   # macOS bash is 3.2
    case $t in
        *-linux-android)
            ndk="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-${ANDROID_NDK_ROOT:-}}}"
            [ -d "$ndk" ] || { echo "install.sh: $t needs the Android NDK (set ANDROID_NDK_HOME)" >&2; exit 1; }
            bin="$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)"
            export "CARGO_TARGET_${u}_LINKER=$bin/${t}24-clang"
            export "CARGO_TARGET_${u}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384"
            export "CC_${t//-/_}=$bin/${t}24-clang" "AR_${t//-/_}=$bin/llvm-ar" ;;
        *-apple-ios*)
            export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-14.0}"
            export "CARGO_TARGET_${u}_RUSTFLAGS=-Clink-arg=-Wl,-install_name,@rpath/lib$CRATE.dylib" ;;
    esac
}

# The library's file stem: [lib] name if set, else the package name, dashes to underscores.
# In a workspace (rust/Cargo.toml has [workspace]) it is read from the crate building the cdylib.
crate_name() {
    local n m=rust/Cargo.toml
    if grep -q '^\[workspace\]' "$m"; then
        m="$(grep -l 'cdylib' rust/crates/*/Cargo.toml | head -n 1)"
        [ -n "$m" ] || { echo "install.sh: no cdylib crate under rust/crates" >&2; return 1; }
    fi
    n="$(awk '/^\[/{s=$0} s=="[lib]" && $1=="name"{gsub(/[" ]/,"",$3); print $3; exit}' "$m")"
    [ -n "$n" ] || n="$(awk '/^\[/{s=$0} s=="[package]" && $1=="name"{gsub(/[" ]/,"",$3); print $3; exit}' "$m")"
    [ -n "$n" ] || { echo "install.sh: no crate name in rust/Cargo.toml" >&2; return 1; }
    echo "${n//-/_}"
}

[ -f rust/Cargo.toml ] || { echo "install.sh: rust/Cargo.toml not found; nothing to build (the addon runs on GDScript)" >&2; exit 3; }
CRATE="$(crate_name)"
# cargo writes to $CARGO_TARGET_DIR when it is set (a relative one is taken from here, the repo root, as cargo does).
TDIR="${CARGO_TARGET_DIR:-rust/target}"
if [ "$INSTALL" = 1 ]; then
    [ -n "$PLATFORM" ] || PLATFORM="$(host_platform)"
    R="$(awk -F'\t' -v p="$PLATFORM" '$0!~/^#/ && $1==p {print; exit}' ci/targets.tsv)"
    [ -n "$R" ] || { echo "install.sh: '$PLATFORM' is not in ci/targets.tsv" >&2; exit 2; }
    IFS=$'\t' read -r _ TARGET _ PATTERN _ <<<"$R"
    # The web side module needs the pinned nightly, -Zbuild-std and emsdk: ci/web.sh builds it, then installs
    # it through here with --no-build.
    case $PLATFORM in web-*) [ "$BUILD" = 0 ] || { echo "install.sh: build $PLATFORM with ci/web.sh" >&2; exit 2; } ;; esac
    FILE="${PATTERN//\{crate\}/$CRATE}"

    if [ "$BUILD" = 1 ]; then
        for t in ${TARGET//,/ }; do
            flags=(--manifest-path rust/Cargo.toml --target "$t" --locked)
            [ "$PROFILE" = release ] && flags+=(--release)
            phone_env "$t"
            cargo build "${flags[@]}"
        done
    fi
    SRC="$TDIR/$TARGET/$PROFILE/$FILE"
    if [ "$PLATFORM" = macos-universal ]; then
        # lipo is a macOS tool (llvm-lipo also works); fail loudly rather than install one architecture as "universal".
        LIPO="$(command -v lipo || command -v llvm-lipo || true)"
        [ -n "$LIPO" ] || { echo "install.sh: macos-universal needs lipo (macOS) or llvm-lipo" >&2; exit 1; }
        SRC="$TDIR/universal-apple-darwin/$PROFILE/$FILE"
        PARTS=()
        for t in ${TARGET//,/ }; do
            [ -f "$TDIR/$t/$PROFILE/$FILE" ] || { echo "install.sh: $TDIR/$t/$PROFILE/$FILE not found (build it, or drop --no-build)" >&2; exit 1; }
            PARTS+=("$TDIR/$t/$PROFILE/$FILE")
        done
        mkdir -p "$(dirname "$SRC")"
        "$LIPO" -create "${PARTS[@]}" -output "$SRC"
    fi
    # The threaded side module is built in its own target dir and comes out under the crate's plain name.
    [ "$PLATFORM" != web-wasm32-threads ] || SRC="rust/target/web-threads/$TARGET/$PROFILE/$CRATE.wasm"
    [ -f "$SRC" ] || { echo "install.sh: $SRC not found (build it, or drop --no-build)" >&2; exit 1; }
    DEST="addons/gs_sim/bin/$PLATFORM"
    mkdir -p "$DEST"
    cp "$SRC" "$DEST/$FILE"
fi

# Regenerate the .gdextension from what is installed, so a partial install is still valid.
OUT=addons/gs_sim/gs_sim.gdextension
{
    echo "[configuration]"
    echo "entry_symbol = \"gdext_rust_init\""
    echo "compatibility_minimum = 4.1"
    echo "reloadable = false"
    echo
    echo "[libraries]"
    awk -F'\t' '$0!~/^#/ && NF>=5 {print $1"\t"$4"\t"$5}' ci/targets.tsv | while IFS=$'\t' read -r plat pat key; do
        f="${pat//\{crate\}/$CRATE}"
        if [ -f "addons/gs_sim/bin/$plat/$f" ]; then echo "$key = \"res://addons/gs_sim/bin/$plat/$f\""; fi
    done
    # A universal library also serves each Apple architecture that has no library of its own.
    uf="lib$CRATE.dylib"
    if [ -f "addons/gs_sim/bin/macos-universal/$uf" ]; then
        for a in arm64 x86_64; do
            [ -f "addons/gs_sim/bin/macos-$a/$uf" ] || echo "macos.$a = \"res://addons/gs_sim/bin/macos-universal/$uf\""
        done
    fi
} > "$OUT"
[ "$INSTALL" = 1 ] && echo "installed $DEST/$FILE" || echo "wrote $OUT"
