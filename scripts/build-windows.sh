#!/usr/bin/env bash
# Cross-compiles the Windows executables from WSL.
#   build-windows.sh           release build into dist/
#   build-windows.sh --driver  debug build with scripted UI testing, in target/
# Needs cargo-xwin, plus clang-cl and llvm-rc from PATH or scripts/setup-toolchain.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PWD/.toolchain/bin:$PATH"
for tool in cargo-xwin clang-cl llvm-rc; do
    command -v "$tool" >/dev/null || { echo "$tool not found, see README.md" >&2; exit 1; }
done
target=x86_64-pc-windows-msvc

# GPUI needs compiled shaders. The compiler is a Windows library, so this step
# runs a Windows program through WSL.
hlsl=$(cargo metadata --format-version 1 --filter-platform "$target" | python3 -I -c '
import json, pathlib, sys
packages = json.load(sys.stdin)["packages"]
manifest = next(p["manifest_path"] for p in packages if p["name"] == "gpui_renderer_d3d11")
print(pathlib.Path(manifest).parent / "src/shaders.hlsl")')
shaders="$PWD/target/shaders/$(sha256sum "$hlsl" | cut -c1-16)"
if [ ! -f "$shaders/done" ]; then
    cargo xwin build --target "$target" -p compile-shaders
    mkdir -p "$shaders"
    "target/$target/debug/compile-shaders.exe" "$(wslpath -w "$hlsl")" "$(wslpath -w "$shaders")"
    touch "$shaders/done"
fi
export GPUI_SHADERS_DIR=$shaders

if [ "${1:-}" = --driver ]; then
    exec cargo xwin build --target "$target" -p autoshutdown-app -p autoshutdown-service \
        --features autoshutdown-app/driver
fi
cargo xwin build --release --target "$target" -p autoshutdown-app -p autoshutdown-service
mkdir -p dist
# Replace instead of overwrite: writing into the file of a running program
# crashes it.
for exe in AutomaticShutdown.exe autoshutdown-service.exe; do
    cp "target/$target/release/$exe" "dist/$exe.new"
    mv -f "dist/$exe.new" "dist/$exe"
done
ls -lh dist
