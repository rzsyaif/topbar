#!/bin/bash
# Type-checks the Windows build from this Mac (no Windows app is produced).
# The C code in dependencies (ring) and the .exe icon resource need Windows
# tools, so stand-ins that write empty files are used: fine for `cargo check`,
# which never links. A real Windows build still happens in release.yml.
set -euo pipefail
cd "$(dirname "$0")/../../src-tauri"
rustup target add x86_64-pc-windows-msvc >/dev/null 2>&1 || true

STUBS=$(mktemp -d)
trap 'rm -rf "$STUBS"' EXIT
cat > "$STUBS/fake-cc" <<'EOF'
#!/bin/bash
shopt -s nocasematch
prev=""
for a in "$@"; do
  case "$a" in -Fo*|/Fo*) touch "${a:3}";; /OUT:*|-OUT:*) touch "${a:5}";; esac
  [ "$prev" = "-o" ] && touch "$a"; prev="$a"
done
exit 0
EOF
cat > "$STUBS/llvm-rc" <<'EOF'
#!/bin/bash
for a in "$@"; do [ "$a" = "/?" ] && { echo "OVERVIEW: Resource Converter"; echo "  /no-preprocess"; exit 0; }; done
prev=""
for a in "$@"; do [ "$prev" = "/fo" ] && touch "$a"; prev="$a"; done
exit 0
EOF
chmod +x "$STUBS/fake-cc" "$STUBS/llvm-rc"

PATH="$STUBS:$PATH" \
CC_x86_64_pc_windows_msvc="$STUBS/fake-cc" \
CXX_x86_64_pc_windows_msvc="$STUBS/fake-cc" \
AR_x86_64_pc_windows_msvc="$STUBS/fake-cc" \
  cargo check --target x86_64-pc-windows-msvc "$@" 2>&1 | grep -v "^warning: ring@"
