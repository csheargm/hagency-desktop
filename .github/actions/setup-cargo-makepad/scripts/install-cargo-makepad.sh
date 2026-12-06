#!/usr/bin/env bash
# Build cargo-makepad as an isolated workspace from the pinned .sources/makepad
# checkout, then restore the checkout so no temporary manifest or lockfile stays behind.
set -euo pipefail

root=$(cd "$(dirname "${1:-Cargo.lock}")" && pwd)
bash "$root/.jit/sources.sh" --check
makepad="$root/.sources/makepad"
tool="$makepad/tools/cargo_makepad"
backup="$(mktemp)"
cp "$tool/Cargo.toml" "$backup"
had_lock=0
[[ -e "$tool/Cargo.lock" ]] && had_lock=1
# Leave Cargo's checkout exactly as it was once cargo-makepad is installed.
restore() {
  cp "$backup" "$tool/Cargo.toml"
  rm -f "$backup"
  [[ "$had_lock" == 1 ]] || rm -f "$tool/Cargo.lock"
}
trap restore EXIT
printf '\n[workspace]\n' >> "$tool/Cargo.toml"

echo "Installing cargo-makepad from $tool"
CARGO_TARGET_DIR="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/cargo-makepad-target" \
  cargo install --force --path "$tool"
