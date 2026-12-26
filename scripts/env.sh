# Usage: source scripts/env.sh
# Points this shell at the project-local toolchain when it exists; otherwise a system-wide install is used.
_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -W 2>/dev/null || pwd)"
if [ -d "$_root/.toolchain/cargo" ]; then
  export RUSTUP_HOME="$_root/.toolchain/rustup" CARGO_HOME="$_root/.toolchain/cargo"
  _posix="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  export PATH="$_posix/.toolchain/cargo/bin:$_posix/.toolchain/nasm:$PATH"
fi
