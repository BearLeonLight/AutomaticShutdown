#!/usr/bin/env bash
# Unpacks clang-cl and llvm-rc from the Ubuntu archive into .toolchain/,
# without root and without installing anything system-wide.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${LLVM_VERSION:-21}
work=$(mktemp -d "$PWD/.toolchain-download.XXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p .toolchain/bin
(cd "$work" && apt-get download "clang-$version" "llvm-$version" "libclang-cpp$version" \
    "libclang-common-$version-dev" "libllvm$version")
for deb in "$work"/*.deb; do dpkg-deb -x "$deb" .toolchain; done
rm -f .toolchain/bin/*
for tool in clang-cl:clang llvm-rc:llvm-rc; do
    cat > ".toolchain/bin/${tool%%:*}" <<EOF
#!/usr/bin/env bash
root=\$(cd "\$(dirname "\${BASH_SOURCE[0]}")/.." && pwd)
export LD_LIBRARY_PATH="\$root/usr/lib/x86_64-linux-gnu:\$root/usr/lib/llvm-$version/lib\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
exec -a "${tool%%:*}" "\$root/usr/lib/llvm-$version/bin/${tool##*:}" "\$@"
EOF
    chmod +x ".toolchain/bin/${tool%%:*}"
done
.toolchain/bin/clang-cl --version | head -1
