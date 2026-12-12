#!/usr/bin/env bash
# Parity gate: run the old PowerShell CLI and the Rust CLI over the
# same inputs into two output directories, then diff SHA-256
# manifests (relative path + hash) of the two trees.
#
# Required environment variables (script refuses to run if any is
# empty or unset):
#   TJA_BASE_DIR     folder containing the .tja songs to convert
#   GAME_ROOT        Steam game install root (BepInEx, TekaSongs, ...)
#   BRIDGE_DLL       path to the built .NET bridge (Bridge.dll)
#   BASE_READASSETS  Switch base readassets folder (musicdata.unity3d)
#
# Optional:
#   PARITY_LIMIT     -Limit passed to both CLIs (default: 1)
#   PARITY_OUT       output root (default: /tmp/tja_parity in Git Bash)
#   PS_SCRIPT        PowerShell CLI to run
#                    (default: <repo>/tja_to_switch.ps1; note the PS
#                    script derives the game root by walking up from
#                    its own location, so it must live under the game
#                    install tree, e.g. the original checkout at
#                    <GAME_ROOT>/ESEManager/tja_to_switch/)
#   RUST_EXE         Rust CLI binary (default: first existing of
#                    target/release/tja-to-switch.exe, target/debug/...)
#
# Example (Git Bash, this machine's layout):
#   export TJA_BASE_DIR='F:/SteamLibrary/steamapps/common/Taiko no Tatsujin Rhythm Festival/TekaSongs/TJAsongs'
#   export GAME_ROOT='F:/SteamLibrary/steamapps/common/Taiko no Tatsujin Rhythm Festival'
#   export BASE_READASSETS='F:/SteamLibrary/steamapps/common/Taiko no Tatsujin Rhythm Festival/ESEManager/tja_to_switch/switch_base_readassets'
#   export BRIDGE_DLL="$PWD/crates/bridge/bin/Release/net8.0/Bridge.dll"
#   export PS_SCRIPT='F:/SteamLibrary/steamapps/common/Taiko no Tatsujin Rhythm Festival/ESEManager/tja_to_switch/tja_to_switch.ps1'
#   bash scripts/parity.sh

set -u

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"

fail() {
    echo "parity: error: $*" >&2
    exit 1
}

missing=0
for v in TJA_BASE_DIR GAME_ROOT BRIDGE_DLL BASE_READASSETS; do
    if [ -z "${!v:-}" ]; then
        echo "parity: error: required environment variable $v is empty or unset" >&2
        missing=1
    fi
done
if [ "$missing" -ne 0 ]; then
    echo "parity: refusing to run. Set TJA_BASE_DIR, GAME_ROOT, BRIDGE_DLL and BASE_READASSETS first." >&2
    exit 2
fi

# Convert Windows paths to the form Git Bash tools accept, when
# cygpath is available (forward-slash paths also work as-is).
winpath() {
    if command -v cygpath >/dev/null 2>&1; then
        cygpath -u "$1" 2>/dev/null || printf '%s' "$1"
    else
        printf '%s' "$1"
    fi
}

# Windows-form path for passing to pwsh / the Rust exe (a bare
# Git Bash path like /tmp/... does not resolve in Windows binaries).
winpath_w() {
    if command -v cygpath >/dev/null 2>&1; then
        cygpath -w "$1" 2>/dev/null || printf '%s' "$1"
    else
        printf '%s' "$1"
    fi
}

TJA_BASE_DIR_U="$(winpath "$TJA_BASE_DIR")"
GAME_ROOT_U="$(winpath "$GAME_ROOT")"
BASE_READASSETS_U="$(winpath "$BASE_READASSETS")"
BRIDGE_DLL_U="$(winpath "$BRIDGE_DLL")"
TJA_BASE_DIR_W="$(winpath_w "$TJA_BASE_DIR")"
GAME_ROOT_W="$(winpath_w "$GAME_ROOT")"
BASE_READASSETS_W="$(winpath_w "$BASE_READASSETS")"
BRIDGE_DLL_W="$(winpath_w "$BRIDGE_DLL")"

[ -d "$TJA_BASE_DIR_U" ] || fail "TJA_BASE_DIR is not a directory: $TJA_BASE_DIR"
[ -d "$GAME_ROOT_U" ] || fail "GAME_ROOT is not a directory: $GAME_ROOT"
[ -d "$BASE_READASSETS_U" ] || fail "BASE_READASSETS is not a directory: $BASE_READASSETS"
[ -f "$BASE_READASSETS_U/musicdata.unity3d" ] || fail "BASE_READASSETS does not contain musicdata.unity3d: $BASE_READASSETS"
[ -f "$BRIDGE_DLL_U" ] || fail "BRIDGE_DLL is not a file: $BRIDGE_DLL"

PS_SCRIPT="${PS_SCRIPT:-$REPO_ROOT/tja_to_switch.ps1}"
PS_SCRIPT_U="$(winpath "$PS_SCRIPT")"
PS_SCRIPT_W="$(winpath_w "$PS_SCRIPT")"
[ -f "$PS_SCRIPT_U" ] || fail "PowerShell CLI not found: $PS_SCRIPT"

if [ -n "${RUST_EXE:-}" ]; then
    RUST_EXE_U="$(winpath "$RUST_EXE")"
else
    RUST_EXE_U=""
    for cand in "$REPO_ROOT/target/release/tja-to-switch.exe" "$REPO_ROOT/target/debug/tja-to-switch.exe" "$REPO_ROOT/target/release/tja-to-switch" "$REPO_ROOT/target/debug/tja-to-switch"; do
        if [ -f "$(winpath "$cand")" ]; then
            RUST_EXE_U="$(winpath "$cand")"
            break
        fi
    done
fi
[ -n "$RUST_EXE_U" ] && [ -f "$RUST_EXE_U" ] || fail "Rust CLI not found (set RUST_EXE or build with: cargo build --release --workspace)"
command -v pwsh >/dev/null 2>&1 || fail "pwsh not found in PATH"
command -v dotnet >/dev/null 2>&1 || fail "dotnet not found in PATH"
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum not found in PATH"

LIMIT="${PARITY_LIMIT:-1}"
PARITY_OUT="${PARITY_OUT:-/tmp/tja_parity}"
PS_OUT="$PARITY_OUT/ps"
RUST_OUT="$PARITY_OUT/rust"

rm -rf "$PS_OUT" "$RUST_OUT"
mkdir -p "$PS_OUT" "$RUST_OUT" || fail "cannot create output directories under $PARITY_OUT"

echo "parity: TJA_BASE_DIR=$TJA_BASE_DIR"
echo "parity: GAME_ROOT=$GAME_ROOT"
echo "parity: BASE_READASSETS=$BASE_READASSETS"
echo "parity: BRIDGE_DLL=$BRIDGE_DLL"
echo "parity: LIMIT=$LIMIT"
echo "parity: outputs: $PS_OUT (PowerShell) vs $RUST_OUT (Rust)"

PS_OUT_W="$(winpath_w "$PS_OUT")"
RUST_OUT_W="$(winpath_w "$RUST_OUT")"

echo "parity: running PowerShell CLI ..."
if ! GAME_ROOT="$GAME_ROOT_W" pwsh -NoProfile -File "$PS_SCRIPT_W" \
        -SourceDir "$TJA_BASE_DIR_W" \
        -BaseReadAssetsDir "$BASE_READASSETS_W" \
        -OutputDir "$PS_OUT_W" \
        -Limit "$LIMIT" -Reset -Force; then
    fail "PowerShell CLI exited non-zero"
fi

echo "parity: running Rust CLI ..."
if ! GAME_ROOT="$GAME_ROOT_W" BRIDGE_DLL="$BRIDGE_DLL_W" "$RUST_EXE_U" \
        --source-dir "$TJA_BASE_DIR_W" \
        --base-read-assets-dir "$BASE_READASSETS_W" \
        --output-dir "$RUST_OUT_W" \
        --limit "$LIMIT" --reset --force; then
    fail "Rust CLI exited non-zero"
fi

make_manifest() {
    local root="$1" file="$2"
    : > "$file"
    (
        cd "$root" || exit 1
        find . -type f -print0 | LC_ALL=C sort -z | while IFS= read -r -d '' f; do
            h="$(sha256sum -- "$f" | cut -d' ' -f1)"
            printf '%s  %s\n' "$h" "${f#./}"
        done
    ) > "$file"
}

PS_MANIFEST="$PARITY_OUT/ps.manifest"
RUST_MANIFEST="$PARITY_OUT/rust.manifest"
make_manifest "$PS_OUT" "$PS_MANIFEST"
make_manifest "$RUST_OUT" "$RUST_MANIFEST"

if [ ! -s "$PS_MANIFEST" ] || [ ! -s "$RUST_MANIFEST" ]; then
    fail "one side produced no output files (ps.manifest bytes: $(wc -c < "$PS_MANIFEST"), rust.manifest bytes: $(wc -c < "$RUST_MANIFEST"))"
fi

if diff -u "$PS_MANIFEST" "$RUST_MANIFEST" > "$PARITY_OUT/parity.diff"; then
    echo "parity: PASS - manifests equal ($(wc -l < "$PS_MANIFEST") files)"
    echo "parity: manifests: $PS_MANIFEST vs $RUST_MANIFEST"
    exit 0
else
    echo "parity: FAIL - manifests differ:" >&2
    cat "$PARITY_OUT/parity.diff" >&2
    echo "parity: manifests: $PS_MANIFEST vs $RUST_MANIFEST" >&2
    exit 1
fi
